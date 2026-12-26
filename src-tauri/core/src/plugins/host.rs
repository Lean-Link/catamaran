//! The process that loads one plugin (`catamaran.exe --plugin-host`) and works for Catamaran over its
//! standard input and output. Everything here may crash: that is what this process is for.
//!
//! The structures are those of the public plugin interfaces, read and written by offset. Where a
//! plugin has the wide-character form of a function, that one is used.

use serde_json::{json, Value};
use std::ffi::c_void;
use std::fs::File;
use std::io::{BufRead, Write};
use std::os::windows::io::FromRawHandle;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::{FILETIME, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Globalization::{MultiByteToWideChar, WideCharToMultiByte, CP_ACP};
use windows_sys::Win32::Storage::FileSystem::{WIN32_FIND_DATAA, WIN32_FIND_DATAW};
use windows_sys::Win32::System::Console::{GetStdHandle, SetStdHandle, STD_OUTPUT_HANDLE};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR};
use windows_sys::Win32::System::Ole::OleInitialize;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

static OUT: OnceLock<Mutex<File>> = OnceLock::new();

fn say(v: &Value) {
    if let Some(out) = OUT.get() {
        let mut out = out.lock().unwrap_or_else(|e| e.into_inner());
        if writeln!(out, "{v}").and_then(|()| out.flush()).is_err() {
            std::process::exit(0); // Catamaran is gone
        }
    }
}

fn hear() -> Value {
    let mut line = String::new();
    match std::io::stdin().lock().read_line(&mut line) {
        Ok(n) if n > 0 => serde_json::from_str(&line).unwrap_or(Value::Null),
        _ => std::process::exit(0),
    }
}

// ---------- Text ----------

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn from_wide(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())])
}

/// In the PC's own code page, for functions without a wide form.
fn ansi(s: &str) -> Vec<u8> {
    let w = wide(s);
    unsafe {
        let n = WideCharToMultiByte(CP_ACP, 0, w.as_ptr(), -1, std::ptr::null_mut(), 0, std::ptr::null(), std::ptr::null_mut());
        let mut out = vec![0u8; n.max(1) as usize];
        WideCharToMultiByte(CP_ACP, 0, w.as_ptr(), -1, out.as_mut_ptr(), n, std::ptr::null(), std::ptr::null_mut());
        out
    }
}

fn from_ansi(b: &[u8]) -> String {
    let b = &b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())];
    if b.is_empty() {
        return String::new();
    }
    unsafe {
        let n = MultiByteToWideChar(CP_ACP, 0, b.as_ptr(), b.len() as i32, std::ptr::null_mut(), 0);
        let mut w = vec![0u16; n as usize];
        MultiByteToWideChar(CP_ACP, 0, b.as_ptr(), b.len() as i32, w.as_mut_ptr(), n);
        String::from_utf16_lossy(&w)
    }
}

unsafe fn text_at_w(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let n = (0..32768).take_while(|&i| *p.add(i) != 0).count();
    String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
}

unsafe fn text_at_a(p: *const u8) -> String {
    if p.is_null() {
        return String::new();
    }
    let n = (0..32768).take_while(|&i| *p.add(i) != 0).count();
    from_ansi(std::slice::from_raw_parts(p, n))
}

/// A buffer that is aligned for every structure.
struct Bytes(Vec<u64>);

impl Bytes {
    fn new(len: usize) -> Self {
        Self(vec![0; len.div_ceil(8)])
    }
    fn ptr(&mut self) -> *mut u8 {
        self.0.as_mut_ptr().cast()
    }
    fn all(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.0.as_ptr().cast(), self.0.len() * 8) }
    }
    fn i32(&self, at: usize) -> i32 {
        i32::from_ne_bytes(self.all()[at..at + 4].try_into().unwrap())
    }
    fn u16(&self, at: usize) -> u16 {
        u16::from_ne_bytes(self.all()[at..at + 2].try_into().unwrap())
    }
    fn i64(&self, at: usize) -> i64 {
        i64::from_ne_bytes(self.all()[at..at + 8].try_into().unwrap())
    }
    fn wide(&self, at: usize, chars: usize) -> String {
        from_wide(&self.all()[at..at + chars * 2].chunks_exact(2).map(|c| u16::from_ne_bytes([c[0], c[1]])).collect::<Vec<_>>())
    }
    fn ansi(&self, at: usize, len: usize) -> String {
        from_ansi(&self.all()[at..at + len])
    }
    fn put(&mut self, at: usize, bytes: &[u8]) {
        unsafe { std::slice::from_raw_parts_mut(self.ptr(), self.0.len() * 8)[at..at + bytes.len()].copy_from_slice(bytes) }
    }
}

// ---------- The plugin ----------

struct Dll {
    module: *mut c_void,
    path: String,
}

type Done<T = Value> = Result<T, String>;

/// `call!(dll, "Name", (types) -> type, args…)`: None when the plugin has no such function.
macro_rules! call {
    ($dll:expr, $name:literal, ($($t:ty),*) -> $r:ty $(, $a:expr)*) => {
        GetProcAddress($dll.module, concat!($name, "\0").as_ptr())
            .map(|f| (std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn($($t),*) -> $r>(f))($($a),*))
    };
}

impl Dll {
    fn load(path: &str) -> Done<Self> {
        let w = wide(path);
        let module = unsafe { LoadLibraryExW(w.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) };
        if module.is_null() {
            return Err(format!("Windows can't load it: {}", std::io::Error::last_os_error()));
        }
        Ok(Self { module, path: path.into() })
    }

    fn has(&self, name: &str) -> bool {
        let name = [name.as_bytes(), b"\0"].concat();
        unsafe { GetProcAddress(self.module, name.as_ptr()).is_some() }
    }

    fn has_either(&self, name: &str) -> bool {
        self.has(name) || self.has(&format!("{name}W"))
    }

    /// `{ size, version low, version high, ini path }`, what the ...SetDefaultParams functions get.
    fn defaults(&self, ini: &str) -> Bytes {
        let mut b = Bytes::new(12 + 260);
        b.put(0, &272i32.to_ne_bytes());
        b.put(4, &10u32.to_ne_bytes());
        b.put(8, &2u32.to_ne_bytes());
        let ini = ansi(ini);
        b.put(12, &ini[..ini.len().min(259)]);
        b
    }

    fn info(&self, kind: &str, ini: &str) -> Done {
        let need: &[&str] = match kind {
            "wcx" => &["OpenArchive", "ProcessFile", "CloseArchive"],
            "wdx" => &["ContentGetSupportedField", "ContentGetValue"],
            "wlx" => &["ListLoad"],
            "wfx" => &["FsInit", "FsFindFirst", "FsFindNext", "FsFindClose"],
            _ => return Err(format!("{kind}: not a kind of plugin")),
        };
        if let Some(gone) = need.iter().find(|n| !self.has_either(n)) {
            return Err(format!("This isn't a {} plugin: it has no function {gone}", kind.to_uppercase()));
        }
        let mut p = self.defaults(ini);
        unsafe {
            Ok(match kind {
                "wcx" => {
                    call!(self, "PackSetDefaultParams", (*mut u8) -> (), p.ptr());
                    let caps = call!(self, "GetPackerCaps", () -> i32).unwrap_or(0);
                    json!({ "caps": caps, "pack": caps & 1 != 0 && self.has_either("PackFiles"), "configure": self.has("ConfigurePacker") })
                }
                "wdx" => {
                    call!(self, "ContentSetDefaultParams", (*mut u8) -> (), p.ptr());
                    json!({ "fields": self.fields(), "detect": self.detect("ContentGetDetectString") })
                }
                "wlx" => {
                    call!(self, "ListSetDefaultParams", (*mut u8) -> (), p.ptr());
                    json!({ "detect": self.detect("ListGetDetectString") })
                }
                _ => {
                    call!(self, "FsSetDefaultParams", (*mut u8) -> (), p.ptr());
                    let mut root = Bytes::new(264);
                    call!(self, "FsGetDefRootName", (*mut u8, i32) -> (), root.ptr(), 260);
                    let r = call!(self, "FsInitW", (i32, ProgressW, LogW, RequestW) -> i32, 0, fs_progress_w, fs_log_w, fs_request_w)
                        .or_else(|| call!(self, "FsInit", (i32, ProgressA, LogA, RequestA) -> i32, 0, fs_progress_a, fs_log_a, fs_request_a));
                    if r != Some(0) {
                        return Err(format!("The plugin couldn't start (error {})", r.unwrap_or(-1)));
                    }
                    json!({ "root": root.ansi(0, 260), "put": self.has_either("FsPutFile"), "delete": self.has_either("FsDeleteFile") })
                }
            })
        }
    }

    unsafe fn detect(&self, name: &str) -> String {
        let mut b = Bytes::new(2048);
        let name = [name.as_bytes(), b"\0"].concat();
        if let Some(f) = GetProcAddress(self.module, name.as_ptr()) {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(*mut u8, i32)>(f)(b.ptr(), 2047);
        }
        b.ansi(0, 2048)
    }
}

// ---------- WCX: packers ----------

/// Bytes since the last word to Catamaran; every step would be a flood.
static MOVED: Mutex<i64> = Mutex::new(0);

fn moved(size: i32) {
    if size > 0 {
        let mut m = MOVED.lock().unwrap_or_else(|e| e.into_inner());
        *m += size as i64;
        if *m >= 1 << 20 {
            say(&json!({ "progress": *m }));
            *m = 0;
        }
    }
}

unsafe extern "system" fn data_w(_name: *const u16, size: i32) -> i32 {
    moved(size);
    1
}
unsafe extern "system" fn data_a(_name: *const u8, size: i32) -> i32 {
    moved(size);
    1
}
/// The next volume: there when the plugin only tells (mode 1), can't be asked for (mode 0).
unsafe extern "system" fn volume_w(_name: *mut u16, mode: i32) -> i32 {
    mode
}
unsafe extern "system" fn volume_a(_name: *mut u8, mode: i32) -> i32 {
    mode
}

fn wcx_error(code: i32) -> String {
    let what = match code {
        11 => "not enough memory",
        12 => "the data is damaged",
        13 => "the archive is damaged",
        14 => "the plugin doesn't know this format",
        15 => "a file can't be opened",
        16 => "a file can't be created",
        17 => "a file can't be closed",
        18 => "it can't be read",
        19 => "it can't be written",
        20 => "a buffer was too small",
        21 => "stopped by the plugin",
        22 => "there are no files",
        23 => "too many files",
        24 => "the plugin can't do this",
        _ => return format!("the plugin's error {code}"),
    };
    what.into()
}

struct Header {
    name: String,
    size: u64,
    attr: i32,
    time: i32,
}

struct Archive<'a> {
    dll: &'a Dll,
    handle: HANDLE,
}

impl<'a> Archive<'a> {
    fn open(dll: &'a Dll, path: &str, mode: i32) -> Done<Self> {
        let (w, a) = (wide(path), ansi(path));
        // { name, mode, result, comment buffer and its three numbers }
        let mut data = Bytes::new(48);
        let has_wide = dll.has("OpenArchiveW");
        let name = if has_wide { w.as_ptr() as usize } else { a.as_ptr() as usize };
        data.put(0, &name.to_ne_bytes());
        data.put(8, &mode.to_ne_bytes());
        unsafe {
            let handle = if has_wide { call!(dll, "OpenArchiveW", (*mut u8) -> HANDLE, data.ptr()) } else { call!(dll, "OpenArchive", (*mut u8) -> HANDLE, data.ptr()) };
            let handle = handle.unwrap_or(std::ptr::null_mut());
            let result = data.i32(12);
            if handle.is_null() || handle == INVALID_HANDLE_VALUE || result != 0 {
                return Err(wcx_error(if result == 0 { 13 } else { result }));
            }
            call!(dll, "SetChangeVolProcW", (HANDLE, unsafe extern "system" fn(*mut u16, i32) -> i32) -> (), handle, volume_w);
            call!(dll, "SetChangeVolProc", (HANDLE, unsafe extern "system" fn(*mut u8, i32) -> i32) -> (), handle, volume_a);
            call!(dll, "SetProcessDataProcW", (HANDLE, unsafe extern "system" fn(*const u16, i32) -> i32) -> (), handle, data_w);
            call!(dll, "SetProcessDataProc", (HANDLE, unsafe extern "system" fn(*const u8, i32) -> i32) -> (), handle, data_a);
            Ok(Self { dll, handle })
        }
    }

    fn next(&self) -> Done<Option<Header>> {
        let mut b = Bytes::new(8192);
        unsafe {
            // Name and numbers behind two names of 1024 (wide or not), or of 260 in the oldest form.
            let (code, name, at, high) = if let Some(c) = call!(self.dll, "ReadHeaderExW", (HANDLE, *mut u8) -> i32, self.handle, b.ptr()) {
                (c, b.wide(2048, 1024), 4096, true)
            } else if let Some(c) = call!(self.dll, "ReadHeaderEx", (HANDLE, *mut u8) -> i32, self.handle, b.ptr()) {
                (c, b.ansi(1024, 1024), 2048, true)
            } else if let Some(c) = call!(self.dll, "ReadHeader", (HANDLE, *mut u8) -> i32, self.handle, b.ptr()) {
                (c, b.ansi(260, 260), 520, false)
            } else {
                return Err("The plugin has no ReadHeader".into());
            };
            match code {
                0 => {}
                10 => return Ok(None),
                c => return Err(wcx_error(c)),
            }
            let n = |i: usize| b.i32(at + i * 4);
            let (size, rest) = if high { (n(3) as u32 as u64 | (n(4) as u32 as u64) << 32, 5) } else { (n(2) as u32 as u64, 3) };
            // Then: host system, CRC, time, version, method, attributes.
            Ok(Some(Header { name, size, time: n(rest + 2), attr: n(rest + 5) }))
        }
    }

    fn process(&self, operation: i32, target: Option<&str>) -> i32 {
        let (w, a) = (target.map(wide), target.map(ansi));
        unsafe {
            call!(self.dll, "ProcessFileW", (HANDLE, i32, *const u16, *const u16) -> i32, self.handle, operation, std::ptr::null(), w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()))
                .or_else(|| call!(self.dll, "ProcessFile", (HANDLE, i32, *const u8, *const u8) -> i32, self.handle, operation, std::ptr::null(), a.as_ref().map_or(std::ptr::null(), |v| v.as_ptr())))
                .unwrap_or(24)
        }
    }
}

impl Drop for Archive<'_> {
    fn drop(&mut self) {
        unsafe { call!(self.dll, "CloseArchive", (HANDLE) -> i32, self.handle) };
    }
}

impl Dll {
    fn wcx_list(&self, archive: &str) -> Done {
        let a = Archive::open(self, archive, 0)?;
        let mut items = Vec::new();
        while let Some(h) = a.next()? {
            items.push(json!({ "name": h.name, "size": h.size, "time": h.time, "dir": h.attr & 0x10 != 0 || h.name.ends_with(['\\', '/']) }));
            match a.process(0, None) {
                0 => {}
                c => return Err(wcx_error(c)),
            }
        }
        Ok(Value::Array(items))
    }

    /// Unpacks the entries `files` ([[index, target]…], in order) and tells after each.
    fn wcx_unpack(&self, archive: &str, files: &[Value]) -> Done {
        let a = Archive::open(self, archive, 1)?;
        let mut files = files.iter().peekable();
        let mut i = 0;
        while let Some(want) = files.peek() {
            if a.next()?.is_none() {
                return Err("the archive has changed".into());
            }
            if want[0].as_u64() == Some(i) {
                let code = a.process(2, want[1].as_str());
                say(&json!({ "file": i, "err": if code == 0 { Value::Null } else { json!(wcx_error(code)) } }));
                files.next();
            } else {
                a.process(0, None);
            }
            i += 1;
        }
        Ok(Value::Null)
    }

    fn wcx_pack(&self, archive: &str, from: &str, names: &[Value]) -> Done {
        let from = format!("{}\\", from.trim_end_matches('\\'));
        let list: Vec<&str> = names.iter().filter_map(Value::as_str).collect();
        unsafe {
            call!(self, "SetProcessDataProcW", (HANDLE, unsafe extern "system" fn(*const u16, i32) -> i32) -> (), INVALID_HANDLE_VALUE, data_w);
            call!(self, "SetProcessDataProc", (HANDLE, unsafe extern "system" fn(*const u8, i32) -> i32) -> (), INVALID_HANDLE_VALUE, data_a);
            const SAVE_PATHS: i32 = 2;
            let code = if self.has("PackFilesW") {
                let all: Vec<u16> = list.iter().flat_map(|n| wide(n)).chain([0]).collect();
                call!(self, "PackFilesW", (*const u16, *const u16, *const u16, *const u16, i32) -> i32, wide(archive).as_ptr(), std::ptr::null(), wide(&from).as_ptr(), all.as_ptr(), SAVE_PATHS)
            } else {
                let all: Vec<u8> = list.iter().flat_map(|n| ansi(n)).chain([0]).collect();
                call!(self, "PackFiles", (*const u8, *const u8, *const u8, *const u8, i32) -> i32, ansi(archive).as_ptr(), std::ptr::null(), ansi(&from).as_ptr(), all.as_ptr(), SAVE_PATHS)
            };
            match code {
                Some(0) => Ok(Value::Null),
                c => Err(wcx_error(c.unwrap_or(24))),
            }
        }
    }

    fn configure(&self) -> Done {
        unsafe { call!(self, "ConfigurePacker", (HWND, *mut c_void) -> (), std::ptr::null_mut(), self.module) }.map(|()| Value::Null).ok_or("This plugin has no settings of its own".into())
    }

    // ---------- WDX: columns ----------

    unsafe fn fields(&self) -> Value {
        let mut list = Vec::new();
        for i in 0..1000 {
            let (mut name, mut units) = (Bytes::new(2048), Bytes::new(8192));
            let kind = call!(self, "ContentGetSupportedField", (i32, *mut u8, *mut u8, i32) -> i32, i, name.ptr(), units.ptr(), 2047).unwrap_or(0);
            if kind <= 0 {
                break;
            }
            let units: Vec<String> = units.ansi(0, 8192).split('|').filter(|u| !u.is_empty() && kind != 7).map(Into::into).collect();
            list.push(json!({ "name": name.ansi(0, 2048), "units": units, "type": kind }));
        }
        Value::Array(list)
    }

    /// One value of one file: a number, text, `{ "ms": … }` for a date (as wall-clock time), or null.
    fn value(&self, path: &str, field: i32, unit: i32) -> Value {
        const LEN: usize = 8192;
        let mut b = Bytes::new(LEN + 8);
        let kind = unsafe {
            call!(self, "ContentGetValueW", (*const u16, i32, i32, *mut u8, i32, i32) -> i32, wide(path).as_ptr(), field, unit, b.ptr(), LEN as i32, 0)
                .or_else(|| call!(self, "ContentGetValue", (*const u8, i32, i32, *mut u8, i32, i32) -> i32, ansi(path).as_ptr(), field, unit, b.ptr(), LEN as i32, 0))
        };
        match kind.unwrap_or(-1) {
            1 => json!(b.i32(0)),
            2 => json!(b.i64(0)),
            3 => match b.ansi(8, 256) {
                t if t.is_empty() => json!(f64::from_bits(b.i64(0) as u64)),
                t => json!(t), // the plugin's own way to write the number
            },
            4 => {
                // Wall-clock time, as in archives.
                json!({ "ms": crate::archive::times::civil_ms([b.u16(0) as i64, b.u16(2) as i64, b.u16(4) as i64, 0, 0, 0]) })
            }
            5 => json!(format!("{:02}:{:02}:{:02}", b.u16(0), b.u16(2), b.u16(4))),
            6 => json!(b.i32(0) != 0),
            7 | 8 => json!(b.ansi(0, LEN)),
            10 => {
                // Hundreds of nanoseconds since 1601, UTC; shown in local time like every date.
                json!({ "utc": b.i64(0) / 10_000 - 11_644_473_600_000 })
            }
            11 => json!(b.wide(0, LEN / 2)),
            _ => Value::Null,
        }
    }

    // ---------- WLX: Lister ----------

    /// Shows `file` in a window of this process until the user closes it.
    fn show(&self, file: &str, title: &str) -> Done {
        unsafe {
            let class = wide("CatamaranPluginView");
            let instance = GetModuleHandleW(std::ptr::null());
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(view_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: instance,
                hIcon: std::ptr::null_mut(),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                hbrBackground: 6 as _, // COLOR_WINDOW + 1
                lpszMenuName: std::ptr::null(),
                lpszClassName: class.as_ptr(),
            };
            RegisterClassW(&wc);
            let frame = CreateWindowExW(0, class.as_ptr(), wide(title).as_ptr(), WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 900, 640, std::ptr::null_mut(), std::ptr::null_mut(), instance, std::ptr::null());
            if frame.is_null() {
                return Err(std::io::Error::last_os_error().to_string());
            }
            const FIT: i32 = 2;
            let child = call!(self, "ListLoadW", (HWND, *const u16, i32) -> HWND, frame, wide(file).as_ptr(), FIT)
                .or_else(|| call!(self, "ListLoad", (HWND, *const u8, i32) -> HWND, frame, ansi(file).as_ptr(), FIT))
                .unwrap_or(std::ptr::null_mut());
            if child.is_null() {
                DestroyWindow(frame);
                return Err("The plugin can't show this file".into());
            }
            SetWindowLongPtrW(frame, GWLP_USERDATA, child as isize);
            ShowWindow(frame, SW_SHOW);
            SetForegroundWindow(frame);
            fit_child(frame);
            say(&json!({ "shown": true }));
            let mut msg: MSG = std::mem::zeroed();
            while IsWindow(frame) != 0 && GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                let closing = (msg.message == WM_KEYDOWN && msg.wParam == 0x1B) || (msg.message == WM_CLOSE && msg.hwnd == frame);
                if closing {
                    if call!(self, "ListCloseWindow", (HWND) -> (), child).is_none() {
                        DestroyWindow(child);
                    }
                    DestroyWindow(frame);
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        Ok(Value::Null)
    }
}

unsafe fn fit_child(frame: HWND) {
    let child = GetWindowLongPtrW(frame, GWLP_USERDATA) as HWND;
    let mut r = std::mem::zeroed();
    if !child.is_null() && GetClientRect(frame, &mut r) != 0 {
        MoveWindow(child, 0, 0, r.right, r.bottom, 1);
    }
}

unsafe extern "system" fn view_proc(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            fit_child(window);
            0
        }
        // The X button sends this straight here: back into the queue, where show() sees it.
        WM_CLOSE => {
            PostMessageW(window, WM_CLOSE, 0, 0);
            0
        }
        _ => DefWindowProcW(window, msg, w, l),
    }
}

// ---------- WFX: file systems ----------

type ProgressW = unsafe extern "system" fn(i32, *const u16, *const u16, i32) -> i32;
type ProgressA = unsafe extern "system" fn(i32, *const u8, *const u8, i32) -> i32;
type LogW = unsafe extern "system" fn(i32, i32, *const u16);
type LogA = unsafe extern "system" fn(i32, i32, *const u8);
type RequestW = unsafe extern "system" fn(i32, i32, *const u16, *const u16, *mut u16, i32) -> i32;
type RequestA = unsafe extern "system" fn(i32, i32, *const u8, *const u8, *mut u8, i32) -> i32;

fn percent(p: i32) -> i32 {
    say(&json!({ "percent": p }));
    0
}
unsafe extern "system" fn fs_progress_w(_: i32, _: *const u16, _: *const u16, p: i32) -> i32 {
    percent(p)
}
unsafe extern "system" fn fs_progress_a(_: i32, _: *const u8, _: *const u8, p: i32) -> i32 {
    percent(p)
}
unsafe extern "system" fn fs_log_w(_: i32, _: i32, _: *const u16) {}
unsafe extern "system" fn fs_log_a(_: i32, _: i32, _: *const u8) {}

/// The plugin asks the user something; None: cancelled.
fn request(kind: i32, title: String, text: String, given: String) -> Option<String> {
    say(&json!({ "ask": { "kind": kind, "title": title, "text": text, "value": given } }));
    hear()["answer"].as_str().map(Into::into)
}
unsafe extern "system" fn fs_request_w(_: i32, kind: i32, title: *const u16, text: *const u16, back: *mut u16, max: i32) -> i32 {
    let Some(answer) = request(kind, text_at_w(title), text_at_w(text), text_at_w(back)) else { return 0 };
    if !back.is_null() && max > 0 {
        let w: Vec<u16> = answer.encode_utf16().take(max as usize - 1).chain([0]).collect();
        std::ptr::copy_nonoverlapping(w.as_ptr(), back, w.len());
    }
    1
}
unsafe extern "system" fn fs_request_a(_: i32, kind: i32, title: *const u8, text: *const u8, back: *mut u8, max: i32) -> i32 {
    let Some(answer) = request(kind, text_at_a(title), text_at_a(text), text_at_a(back)) else { return 0 };
    if !back.is_null() && max > 0 {
        let mut a = ansi(&answer);
        a.truncate(max as usize - 1);
        a.push(0);
        std::ptr::copy_nonoverlapping(a.as_ptr(), back, a.len());
    }
    1
}

fn fs_result(code: Option<i32>) -> Done {
    Err(match code {
        Some(0) => return Ok(Value::Null),
        Some(1 | 7) => "exists".into(), // the caller asks and comes back with `over`
        Some(2) => "it isn't there".into(),
        Some(3) => "it can't be read".into(),
        Some(4) => "it can't be written".into(),
        Some(5) => "cancelled".into(),
        None | Some(6) => "the plugin can't do this".into(),
        Some(c) => format!("the plugin's error {c}"),
    })
}

impl Dll {
    fn fs_list(&self, dir: &str) -> Done {
        let mut items = Vec::new();
        let mut add = |name: String, attr: u32, high: u32, low: u32, time: FILETIME| {
            if name != "." && name != ".." && !name.is_empty() {
                let t = (time.dwHighDateTime as i64) << 32 | time.dwLowDateTime as i64;
                // No date is written as zero, or as all bits but the lowest.
                let ms = (t > 0 && time.dwHighDateTime < 0x7FFF_FFFF).then(|| t / 10_000 - 11_644_473_600_000);
                items.push(json!({ "name": name, "dir": attr & 0x10 != 0, "size": (high as u64) << 32 | low as u64, "ms": ms }));
            }
        };
        unsafe {
            if self.has("FsFindFirstW") {
                let mut d: WIN32_FIND_DATAW = std::mem::zeroed();
                let h = call!(self, "FsFindFirstW", (*const u16, *mut WIN32_FIND_DATAW) -> HANDLE, wide(dir).as_ptr(), &mut d).unwrap_or(INVALID_HANDLE_VALUE);
                self.found(h)?;
                while h != INVALID_HANDLE_VALUE {
                    add(from_wide(&d.cFileName), d.dwFileAttributes, d.nFileSizeHigh, d.nFileSizeLow, d.ftLastWriteTime);
                    d = std::mem::zeroed();
                    if call!(self, "FsFindNextW", (HANDLE, *mut WIN32_FIND_DATAW) -> i32, h, &mut d).unwrap_or(0) == 0 {
                        call!(self, "FsFindClose", (HANDLE) -> i32, h);
                        break;
                    }
                }
            } else {
                let mut d: WIN32_FIND_DATAA = std::mem::zeroed();
                let h = call!(self, "FsFindFirst", (*const u8, *mut WIN32_FIND_DATAA) -> HANDLE, ansi(dir).as_ptr(), &mut d).unwrap_or(INVALID_HANDLE_VALUE);
                self.found(h)?;
                while h != INVALID_HANDLE_VALUE {
                    let name: Vec<u8> = d.cFileName.iter().map(|&c| c as u8).collect();
                    add(from_ansi(&name), d.dwFileAttributes, d.nFileSizeHigh, d.nFileSizeLow, d.ftLastWriteTime);
                    d = std::mem::zeroed();
                    if call!(self, "FsFindNext", (HANDLE, *mut WIN32_FIND_DATAA) -> i32, h, &mut d).unwrap_or(0) == 0 {
                        call!(self, "FsFindClose", (HANDLE) -> i32, h);
                        break;
                    }
                }
            }
        }
        Ok(Value::Array(items))
    }

    /// An empty folder is ERROR_NO_MORE_FILES; any other error says what is wrong.
    fn found(&self, h: HANDLE) -> Done<()> {
        let e = std::io::Error::last_os_error();
        if h == INVALID_HANDLE_VALUE && e.raw_os_error() != Some(18) {
            return Err(e.to_string());
        }
        Ok(())
    }

    fn fs_get(&self, r: &Value) -> Done {
        let (from, to) = (r["remote"].as_str().unwrap_or(""), r["local"].as_str().unwrap_or(""));
        let size = r["size"].as_u64().unwrap_or(0);
        // { size low, size high, time, attributes }
        let mut info = [size as u32, (size >> 32) as u32, 0, 0, 0];
        const OVER: i32 = 1;
        fs_result(unsafe {
            call!(self, "FsGetFileW", (*const u16, *mut u16, i32, *mut u32) -> i32, wide(from).as_ptr(), wide(to).as_mut_ptr(), OVER, info.as_mut_ptr())
                .or_else(|| call!(self, "FsGetFile", (*const u8, *mut u8, i32, *mut u32) -> i32, ansi(from).as_ptr(), ansi(to).as_mut_ptr(), OVER, info.as_mut_ptr()))
        })
    }

    fn fs_put(&self, r: &Value) -> Done {
        let (from, to) = (r["local"].as_str().unwrap_or(""), r["remote"].as_str().unwrap_or(""));
        let flags = i32::from(r["over"].as_bool().unwrap_or(false));
        fs_result(unsafe {
            call!(self, "FsPutFileW", (*const u16, *mut u16, i32) -> i32, wide(from).as_ptr(), wide(to).as_mut_ptr(), flags)
                .or_else(|| call!(self, "FsPutFile", (*const u8, *mut u8, i32) -> i32, ansi(from).as_ptr(), ansi(to).as_mut_ptr(), flags))
        })
    }

    fn fs_delete(&self, path: &str, dir: bool) -> Done {
        let done = unsafe {
            if dir {
                call!(self, "FsRemoveDirW", (*const u16) -> i32, wide(path).as_ptr()).or_else(|| call!(self, "FsRemoveDir", (*const u8) -> i32, ansi(path).as_ptr()))
            } else {
                call!(self, "FsDeleteFileW", (*const u16) -> i32, wide(path).as_ptr()).or_else(|| call!(self, "FsDeleteFile", (*const u8) -> i32, ansi(path).as_ptr()))
            }
        };
        yes(done, "it can't be deleted")
    }

    fn fs_mkdir(&self, path: &str) -> Done {
        yes(unsafe { call!(self, "FsMkDirW", (*const u16) -> i32, wide(path).as_ptr()).or_else(|| call!(self, "FsMkDir", (*const u8) -> i32, ansi(path).as_ptr())) }, "the folder can't be created")
    }

    fn fs_rename(&self, r: &Value) -> Done {
        let (from, to) = (r["from"].as_str().unwrap_or(""), r["to"].as_str().unwrap_or(""));
        let mut info = [0u32; 5];
        info[4] = if r["dir"].as_bool().unwrap_or(false) { 0x10 } else { 0x20 };
        fs_result(unsafe {
            call!(self, "FsRenMovFileW", (*const u16, *const u16, i32, i32, *mut u32) -> i32, wide(from).as_ptr(), wide(to).as_ptr(), 1, 0, info.as_mut_ptr())
                .or_else(|| call!(self, "FsRenMovFile", (*const u8, *const u8, i32, i32, *mut u32) -> i32, ansi(from).as_ptr(), ansi(to).as_ptr(), 1, 0, info.as_mut_ptr()))
        })
    }
}

fn yes(done: Option<i32>, no: &str) -> Done {
    match done {
        Some(0) => Err(no.into()),
        Some(_) => Ok(Value::Null),
        None => Err("the plugin can't do this".into()),
    }
}

// ---------- The process ----------

/// 64-bit x86 code, or why not. Read from the file, before anything of it runs.
pub fn check_machine(path: &Path) -> Result<(), String> {
    use std::io::{Read, Seek, SeekFrom};
    let machine = || -> std::io::Result<Option<u16>> {
        let mut f = File::open(path)?;
        let mut head = [0u8; 64];
        f.read_exact(&mut head)?;
        if &head[..2] != b"MZ" {
            return Ok(None);
        }
        f.seek(SeekFrom::Start(u32::from_le_bytes(head[60..64].try_into().unwrap()) as u64))?;
        let mut pe = [0u8; 6];
        f.read_exact(&mut pe)?;
        Ok((&pe[..4] == b"PE\0\0").then(|| u16::from_le_bytes([pe[4], pe[5]])))
    };
    let own = if cfg!(target_arch = "aarch64") { 0xAA64 } else { 0x8664 };
    match machine() {
        Ok(Some(m)) if m == own => Ok(()),
        Ok(Some(0x14C)) => Err("This is a 32-bit plugin. Catamaran is a 64-bit program and needs the 64-bit file (.wcx64, .wfx64, .wlx64 or .wdx64).".into()),
        Ok(Some(_)) => Err("This plugin was made for another kind of processor".into()),
        Ok(None) => Err("This file isn't a plugin".into()),
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Err("This file isn't a plugin".into()),
        Err(e) => Err(e.to_string()),
    }
}

/// Runs until Catamaran closes the pipe.
pub fn main() {
    unsafe {
        // What the plugin prints must not get between our lines.
        let out = GetStdHandle(STD_OUTPUT_HANDLE);
        SetStdHandle(STD_OUTPUT_HANDLE, std::ptr::null_mut());
        let _ = OUT.set(Mutex::new(File::from_raw_handle(out)));
        // No "stopped working" window: Catamaran tells it.
        use windows_sys::Win32::System::Diagnostics::Debug::{SetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX};
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
        OleInitialize(std::ptr::null());
    }
    let mut dll: Option<Dll> = None;
    loop {
        let r = hear();
        let text = |k: &str| r[k].as_str().unwrap_or("").to_string();
        let none = Vec::new();
        let list = |k: &str| r[k].as_array().unwrap_or(&none);
        let result = match (r["op"].as_str().unwrap_or(""), &dll) {
            ("load", _) => Dll::load(&text("path")).and_then(|d| {
                let info = d.info(&text("kind"), &text("ini"))?;
                dll = Some(d);
                Ok(info)
            }),
            (_, None) => Err("No plugin is loaded".into()),
            ("list", Some(d)) => d.wcx_list(&text("archive")),
            ("unpack", Some(d)) => d.wcx_unpack(&text("archive"), list("files")),
            ("pack", Some(d)) => d.wcx_pack(&text("archive"), &text("from"), list("names")),
            ("configure", Some(d)) => d.configure(),
            ("values", Some(d)) => Ok(Value::Array(
                list("paths")
                    .iter()
                    .map(|p| Value::Array(list("fields").iter().map(|f| d.value(p.as_str().unwrap_or(""), f[0].as_i64().unwrap_or(-1) as i32, f[1].as_i64().unwrap_or(0) as i32)).collect()))
                    .collect(),
            )),
            ("show", Some(d)) => d.show(&text("file"), &text("title")),
            ("fs_list", Some(d)) => d.fs_list(&text("path")),
            ("fs_get", Some(d)) => d.fs_get(&r),
            ("fs_put", Some(d)) => d.fs_put(&r),
            ("fs_delete", Some(d)) => d.fs_delete(&text("path"), r["dir"].as_bool().unwrap_or(false)),
            ("fs_mkdir", Some(d)) => d.fs_mkdir(&text("path")),
            ("fs_rename", Some(d)) => d.fs_rename(&r),
            (op, Some(d)) => Err(format!("{}: unknown request {op}", d.path)),
        };
        say(&match result {
            Ok(v) => json!({ "ok": v }),
            Err(e) => json!({ "err": e }),
        });
    }
}
