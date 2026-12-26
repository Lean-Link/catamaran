//! A plugin of all four kinds for tests/plugins.rs, against the public plugin interfaces.
//!
//! Packer: a text file, one entry a line: `name|contents`, folders as `name\|`. An entry `crash`
//! ends the process, `bad` can't be unpacked. File system: the folder in the environment variable
//! CATAMARAN_TEST_FS; opening `\ask` asks for a password first. Columns: Length, Half, Shout, Day.
//! Lister: an empty window that closes itself.
#![cfg(windows)]
#![allow(non_snake_case, clippy::missing_safety_doc)]

use std::ffi::c_void;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{SetLastError, HANDLE, HWND, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::WIN32_FIND_DATAW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

unsafe fn text(p: *const u16) -> String {
    let n = (0..).take_while(|&i| *p.add(i) != 0).count();
    String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
}
unsafe fn give(s: &str, to: *mut u16) {
    let w: Vec<u16> = s.encode_utf16().chain([0]).collect();
    std::ptr::copy_nonoverlapping(w.as_ptr(), to, w.len());
}
unsafe fn give_a(s: &str, to: *mut u8) {
    std::ptr::copy_nonoverlapping(s.as_ptr(), to, s.len());
    *to.add(s.len()) = 0;
}

// ---------- WCX ----------

struct Open {
    lines: Vec<(String, String)>,
    at: usize,
}

type Moved = unsafe extern "system" fn(*const u16, i32) -> i32;
static MOVED: Mutex<Option<Moved>> = Mutex::new(None);

#[no_mangle]
pub unsafe extern "system" fn OpenArchiveW(data: *mut u8) -> HANDLE {
    let name = text(data.cast::<*const u16>().read());
    let Ok(all) = fs::read_to_string(name) else {
        data.add(12).cast::<i32>().write(15);
        return std::ptr::null_mut();
    };
    println!("noise that must not reach Catamaran");
    let lines = all.lines().filter_map(|l| l.split_once('|')).map(|(a, b)| (a.into(), b.into())).collect();
    Box::into_raw(Box::new(Open { lines, at: 0 })).cast()
}

#[no_mangle]
pub unsafe extern "system" fn ReadHeaderExW(h: HANDLE, data: *mut u8) -> i32 {
    let a = &*h.cast::<Open>();
    let Some((name, contents)) = a.lines.get(a.at) else { return 10 };
    give(name.trim_end_matches('\\'), data.add(2048).cast());
    let n = data.add(4096).cast::<i32>();
    n.add(3).write(contents.len() as i32);
    n.add(7).write((2024 - 1980) << 25 | 2 << 21 | 29 << 16 | 13 << 11 | 30 << 5 | 10);
    n.add(10).write(if name.ends_with('\\') { 0x10 } else { 0x20 });
    0
}

#[no_mangle]
pub unsafe extern "system" fn ProcessFileW(h: HANDLE, operation: i32, _dir: *const u16, target: *const u16) -> i32 {
    let a = &mut *h.cast::<Open>();
    let (name, contents) = a.lines[a.at].clone();
    a.at += 1;
    if operation != 2 {
        return 0;
    }
    match name.as_str() {
        "crash" => std::process::abort(),
        "bad" => return 12,
        _ => {}
    }
    if let Some(f) = *MOVED.lock().unwrap() {
        f(target, contents.len() as i32);
    }
    if fs::write(text(target), contents).is_ok() { 0 } else { 16 }
}

#[no_mangle]
pub unsafe extern "system" fn CloseArchive(h: HANDLE) -> i32 {
    drop(Box::from_raw(h.cast::<Open>()));
    0
}

#[no_mangle]
pub extern "system" fn SetProcessDataProcW(_: HANDLE, f: Moved) {
    *MOVED.lock().unwrap() = Some(f);
}

#[no_mangle]
pub extern "system" fn GetPackerCaps() -> i32 {
    1 | 4
}

#[no_mangle]
pub unsafe extern "system" fn PackFilesW(archive: *const u16, _sub: *const u16, from: *const u16, mut list: *const u16, _flags: i32) -> i32 {
    let mut out = String::new();
    while *list != 0 {
        let name = text(list);
        list = list.add(name.encode_utf16().count() + 1);
        let contents = if name.ends_with('\\') { String::new() } else { fs::read_to_string(text(from) + &name).unwrap_or_default() };
        out += &format!("{name}|{contents}\n");
    }
    if fs::write(text(archive), out).is_ok() { 0 } else { 16 }
}

// ---------- WDX ----------

#[no_mangle]
pub unsafe extern "system" fn ContentGetSupportedField(i: i32, name: *mut u8, units: *mut u8, _max: i32) -> i32 {
    let (n, u, kind) = match i {
        0 => ("Length", "letters|bytes", 1),
        1 => ("Half", "", 3),
        2 => ("Shout", "", 11),
        3 => ("Day", "", 4),
        _ => return 0,
    };
    give_a(n, name);
    give_a(u, units);
    kind
}

#[no_mangle]
pub unsafe extern "system" fn ContentGetValueW(file: *const u16, field: i32, unit: i32, value: *mut u8, _max: i32, _flags: i32) -> i32 {
    let name = Path::new(&text(file)).file_name().unwrap_or_default().to_string_lossy().into_owned();
    let n = if unit == 1 { name.len() } else { name.chars().count() };
    match field {
        0 => value.cast::<i32>().write(n as i32),
        1 => value.cast::<f64>().write(n as f64 / 2.0),
        2 => give(&name.to_uppercase(), value.cast()),
        3 => value.cast::<[u16; 3]>().write([2024, 2, 29]),
        _ => return -1,
    }
    [1, 3, 11, 4][field as usize]
}

// ---------- WLX ----------

#[no_mangle]
pub unsafe extern "system" fn ListGetDetectString(to: *mut u8, _max: i32) {
    give_a("EXT=\"TXT\" | EXT=\"MD\"", to);
}

#[no_mangle]
pub unsafe extern "system" fn ListLoadW(parent: HWND, file: *const u16, _flags: i32) -> HWND {
    if text(file).ends_with(".no") {
        return std::ptr::null_mut();
    }
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    let child = CreateWindowExW(0, class.as_ptr(), file, WS_CHILD | WS_VISIBLE, 0, 0, 10, 10, parent, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null::<c_void>());
    PostMessageW(parent, WM_CLOSE, 0, 0);
    child
}

// ---------- WFX ----------

type Request = unsafe extern "system" fn(i32, i32, *const u16, *const u16, *mut u16, i32) -> i32;
static REQUEST: Mutex<Option<Request>> = Mutex::new(None);

unsafe fn local(p: *const u16) -> PathBuf {
    PathBuf::from(std::env::var("CATAMARAN_TEST_FS").unwrap_or_default()).join(text(p).trim_start_matches('\\'))
}

#[no_mangle]
pub extern "system" fn FsInitW(_: i32, _progress: *const c_void, _log: *const c_void, request: Request) -> i32 {
    *REQUEST.lock().unwrap() = Some(request);
    0
}

#[no_mangle]
pub unsafe extern "system" fn FsGetDefRootName(to: *mut u8, _max: i32) {
    give_a("Test place", to);
}

unsafe fn fill(d: *mut WIN32_FIND_DATAW, path: &Path) {
    let d = &mut *d;
    use std::os::windows::fs::MetadataExt;
    let meta = fs::metadata(path).unwrap();
    let name: Vec<u16> = path.file_name().unwrap().encode_wide().chain([0]).collect();
    d.cFileName[..name.len()].copy_from_slice(&name);
    d.dwFileAttributes = meta.file_attributes();
    d.nFileSizeLow = meta.len() as u32;
    d.ftLastWriteTime.dwLowDateTime = meta.last_write_time() as u32;
    d.ftLastWriteTime.dwHighDateTime = (meta.last_write_time() >> 32) as u32;
}

#[no_mangle]
pub unsafe extern "system" fn FsFindFirstW(dir: *const u16, d: *mut WIN32_FIND_DATAW) -> HANDLE {
    if text(dir) == "\\ask" {
        let title: Vec<u16> = "Say it\0".encode_utf16().collect();
        let mut back = [0u16; 64];
        let ok = (*REQUEST.lock().unwrap()).unwrap()(0, 2, title.as_ptr(), title.as_ptr(), back.as_mut_ptr(), 64);
        if ok == 0 || text(back.as_ptr()) != "sesame" {
            SetLastError(5);
            return INVALID_HANDLE_VALUE;
        }
    }
    let Ok(list) = fs::read_dir(local(dir)) else {
        SetLastError(3);
        return INVALID_HANDLE_VALUE;
    };
    let mut list: Vec<PathBuf> = list.flatten().map(|e| e.path()).collect();
    let Some(first) = list.pop() else {
        SetLastError(18);
        return INVALID_HANDLE_VALUE;
    };
    fill(d, &first);
    Box::into_raw(Box::new(list)).cast()
}

#[no_mangle]
pub unsafe extern "system" fn FsFindNextW(h: HANDLE, d: *mut WIN32_FIND_DATAW) -> i32 {
    let Some(next) = (*h.cast::<Vec<PathBuf>>()).pop() else { return 0 };
    fill(d, &next);
    1
}

#[no_mangle]
pub unsafe extern "system" fn FsFindClose(h: HANDLE) -> i32 {
    drop(Box::from_raw(h.cast::<Vec<PathBuf>>()));
    0
}

#[no_mangle]
pub unsafe extern "system" fn FsGetFileW(from: *const u16, to: *mut u16, _flags: i32, _info: *mut u32) -> i32 {
    if fs::copy(local(from), text(to)).is_ok() { 0 } else { 2 }
}

#[no_mangle]
pub unsafe extern "system" fn FsPutFileW(from: *const u16, to: *mut u16, flags: i32) -> i32 {
    if flags & 1 == 0 && local(to).exists() {
        return 1;
    }
    if fs::copy(text(from), local(to)).is_ok() { 0 } else { 4 }
}

#[no_mangle]
pub unsafe extern "system" fn FsDeleteFileW(path: *const u16) -> i32 {
    fs::remove_file(local(path)).is_ok().into()
}

#[no_mangle]
pub unsafe extern "system" fn FsRemoveDirW(path: *const u16) -> i32 {
    fs::remove_dir(local(path)).is_ok().into()
}

#[no_mangle]
pub unsafe extern "system" fn FsMkDirW(path: *const u16) -> i32 {
    fs::create_dir(local(path)).is_ok().into()
}

#[no_mangle]
pub unsafe extern "system" fn FsRenMovFileW(from: *const u16, to: *const u16, _move: i32, _over: i32, _info: *mut u32) -> i32 {
    if fs::rename(local(from), local(to)).is_ok() { 0 } else { 4 }
}
