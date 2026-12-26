//! Files dragged between Catamaran and other programs, and files on the Windows clipboard.
//!
//! - **Out**: `drag_files` hands the files to Windows' own drag loop (`SHDoDragDrop`, with the
//!   Shell's data object, so every program gets what Explorer would give it). The loop runs on the
//!   main thread, which owns the window; it keeps handling messages meanwhile.
//! - **In**: `listen` puts a drop target of ours on the main window. It only reports (event `dnd`:
//!   enter, over, leave, drop, with the point and the keys held); the page decides what lies under
//!   the mouse and answers with `drag_answer`, which sets the mouse pointer's copy / move / no sign.
//!   The page then does the copying itself, with its questions, progress and undo of marks. So the
//!   program the files come from is never told "moved": it would delete them a second time.
//! - **Clipboard**: plain file names (CF_HDROP) with Explorer's "Preferred DropEffect", which says
//!   copy or cut.

use serde::Serialize;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

const COPY: u32 = 1;
const MOVE: u32 = 2;

/// What the page wants to happen under the mouse (0 = nothing), for the drop target.
#[derive(Default, Clone)]
pub struct Answer(Arc<AtomicU32>);

impl Answer {
    pub fn set(&self, effect: &str) {
        self.0.store(match effect { "copy" => COPY, "move" => MOVE, _ => 0 }, Ordering::Relaxed);
    }
}

/// A drag over the main window, for the page.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Drag {
    /// "enter", "over", "leave" or "drop".
    pub kind: &'static str,
    /// The files (enter and drop only; "over" would send them again and again).
    pub paths: Vec<String>,
    /// CSS pixels in the page.
    pub x: f64,
    pub y: f64,
    pub shift: bool,
    pub ctrl: bool,
    /// What the other program allows.
    pub copy: bool,
    pub r#move: bool,
}

/// The files on the clipboard.
#[derive(Serialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct Clipped {
    pub paths: Vec<String>,
    /// Which of them are folders.
    pub folders: Vec<bool>,
    /// Cut (they move when pasted) rather than copied.
    pub cut: bool,
    /// Windows' number for this content, to clear only this one after a move.
    pub sequence: u32,
}

/// Which of `paths` are folders.
#[tauri::command]
pub async fn folders_among(paths: Vec<String>) -> Vec<bool> {
    folders(&paths)
}

fn folders(paths: &[String]) -> Vec<bool> {
    paths.iter().map(|p| std::path::Path::new(p).is_dir()).collect()
}

#[tauri::command]
pub fn drag_answer(state: tauri::State<'_, Answer>, effect: String) {
    state.set(&effect);
}

/// Drags `paths` with the mouse until the button is let go. True when they were dropped somewhere.
#[tauri::command]
pub async fn drag_files(window: tauri::WebviewWindow, paths: Vec<String>) -> Result<bool, String> {
    #[cfg(windows)]
    {
        let hwnd = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
        let (tx, rx) = std::sync::mpsc::channel();
        window
            .run_on_main_thread(move || {
                let _ = tx.send(imp::drag(hwnd, &paths));
            })
            .map_err(|e| e.to_string())?;
        tauri::async_runtime::spawn_blocking(move || rx.recv().unwrap_or_else(|_| Err("The drag ended unexpectedly".into())))
            .await
            .map_err(|e| e.to_string())?
    }
    #[cfg(not(windows))]
    {
        let _ = (window, paths);
        Err("Dragging to other programs is only available on Windows".into())
    }
}

#[tauri::command]
pub async fn clipboard_put_files(window: tauri::WebviewWindow, paths: Vec<String>, cut: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        imp::put(window.hwnd().map_err(|e| e.to_string())?.0 as isize, &paths, cut)
    }
    #[cfg(not(windows))]
    {
        let _ = (window, paths, cut);
        Err("Files on the clipboard are only available on Windows".into())
    }
}

#[tauri::command]
pub async fn clipboard_files() -> Result<Clipped, String> {
    #[cfg(windows)]
    {
        let mut found = imp::get()?;
        found.folders = folders(&found.paths);
        Ok(found)
    }
    #[cfg(not(windows))]
    Err("Files on the clipboard are only available on Windows".into())
}

/// Empties the clipboard after its files were moved, unless something else was put there since.
#[tauri::command]
pub async fn clipboard_done(window: tauri::WebviewWindow, sequence: u32) -> Result<(), String> {
    #[cfg(windows)]
    imp::clear(window.hwnd().map_err(|e| e.to_string())?.0 as isize, sequence);
    #[cfg(not(windows))]
    let _ = (window, sequence);
    Ok(())
}

/// The content of CF_HDROP: a header, then the paths, each ending in a zero, and one more zero.
pub fn drop_files(paths: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    // DROPFILES: offset of the paths, a point and a flag we don't use, "the paths are UTF-16".
    for v in [20u32, 0, 0, 0, 1] {
        out.extend(v.to_le_bytes());
    }
    for unit in paths.iter().flat_map(|p| p.encode_utf16().chain([0])).chain([0]) {
        out.extend(unit.to_le_bytes());
    }
    out
}

#[cfg(windows)]
pub use imp::listen;
#[cfg(windows)]
#[doc(hidden)]
pub use crate::shell_items::data_object as data_for_tests;
#[cfg(windows)]
#[doc(hidden)]
pub use imp::{dropped_paths, target};

#[cfg(windows)]
mod imp {
    use super::{drop_files, Answer, Clipped, Drag, COPY, MOVE};
    use crate::shell_items::data_object;
    use std::cell::RefCell;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};
    use tauri::{Emitter, Manager};
    use windows::core::{implement, w, Ref, Result as WinResult, BOOL};
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM, POINT, POINTL};
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::System::Com::{CoCreateInstance, IDataObject, CLSCTX_INPROC_SERVER, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
        RegisterClipboardFormatW, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::{
        IDropSource, IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop, CF_HDROP, DROPEFFECT,
        DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE,
    };
    use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT, MODIFIERKEYS_FLAGS};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
    use windows::Win32::UI::Shell::{CLSID_DragDropHelper, DragQueryFileW, IDropTargetHelper, SHDoDragDrop, HDROP};
    use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetSystemMetrics, SM_SWAPBUTTON};

    // ---------- Out ----------

    pub fn drag(hwnd: isize, paths: &[String]) -> Result<bool, String> {
        let button = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 { VK_RBUTTON } else { VK_LBUTTON };
        // Let go already: the drag loop would drop at once, wherever the mouse is by now.
        if unsafe { GetAsyncKeyState(button.0 as i32) } >= 0 {
            return Ok(false);
        }
        let data = data_object(paths)?;
        let effects = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
        // Without a source of ours the Shell brings its own, with a picture of the files.
        let done = unsafe { SHDoDragDrop(Some(HWND(hwnd as _)), &data, None::<&IDropSource>, effects) }.map_err(|e| e.message())?;
        Ok(done != DROPEFFECT_NONE)
    }

    // ---------- In ----------

    /// The files in a dragged object; empty for anything else (text, a picture…).
    pub fn dropped_paths(data: &IDataObject) -> Vec<String> {
        let format = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
        unsafe {
            let Ok(mut medium) = data.GetData(&format) else { return Vec::new() };
            let paths = names(HDROP(medium.u.hGlobal.0));
            ReleaseStgMedium(&mut medium);
            paths
        }
    }

    unsafe fn names(drop: HDROP) -> Vec<String> {
        (0..DragQueryFileW(drop, u32::MAX, None))
            .map(|i| {
                let mut buf = vec![0u16; DragQueryFileW(drop, i, None) as usize + 1];
                let len = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
                String::from_utf16_lossy(&buf[..len])
            })
            .collect()
    }

    /// Puts our drop target on the main window, in place of the webview library's (which can only
    /// say "copy" and doesn't know the keys). On the main thread, once the window is there.
    pub fn listen(window: &tauri::WebviewWindow) {
        let Ok(top) = window.hwnd() else { return };
        let app = window.app_handle().clone();
        let answer = app.state::<Answer>().inner().clone();
        let scaled = window.clone();
        let target = target(top.0 as isize, answer, move |mut drag| {
            let scale = scaled.scale_factor().unwrap_or(1.0);
            (drag.x, drag.y) = (drag.x / scale, drag.y / scale);
            let _ = app.emit_to("main", "dnd", drag);
        });
        unsafe extern "system" fn each(hwnd: HWND, target: LPARAM) -> BOOL {
            let target = &*(target.0 as *const IDropTarget);
            // Only windows that took drops before; other processes' windows refuse this.
            if RevokeDragDrop(hwnd).is_ok() {
                let _ = RegisterDragDrop(hwnd, target);
            }
            true.into()
        }
        let place = LPARAM(&target as *const IDropTarget as isize);
        unsafe {
            let _ = each(top, place);
            let _ = EnumChildWindows(Some(top), Some(each), place);
        }
    }

    /// The drop target; `report` gets every step, with the point in physical client pixels.
    pub fn target(hwnd: isize, answer: Answer, report: impl Fn(Drag) + 'static) -> IDropTarget {
        let helper = unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok();
        Target { hwnd: HWND(hwnd as _), answer, helper, report: Box::new(report), files: RefCell::default(), last: RefCell::new(None) }.into()
    }

    #[implement(IDropTarget)]
    struct Target {
        hwnd: HWND,
        answer: Answer,
        /// Draws the picture of the dragged files over our window.
        helper: Option<IDropTargetHelper>,
        report: Box<dyn Fn(Drag)>,
        files: RefCell<Vec<String>>,
        /// The last point and keys told, and when.
        last: RefCell<Option<(i32, i32, u32, Instant)>>,
    }

    impl Target {
        fn tell(&self, kind: &'static str, paths: Vec<String>, at: &POINTL, keys: MODIFIERKEYS_FLAGS, allowed: DROPEFFECT) {
            let mut p = POINT { x: at.x, y: at.y };
            let _ = unsafe { ScreenToClient(self.hwnd, &mut p) };
            (self.report)(Drag {
                kind,
                paths,
                x: p.x as f64,
                y: p.y as f64,
                shift: keys.contains(MK_SHIFT),
                ctrl: keys.contains(MK_CONTROL),
                copy: allowed.contains(DROPEFFECT_COPY),
                r#move: allowed.contains(DROPEFFECT_MOVE),
            });
        }

        /// The page's answer, as far as the other program allows it.
        fn effect(&self, allowed: DROPEFFECT) -> DROPEFFECT {
            if self.files.borrow().is_empty() {
                return DROPEFFECT_NONE;
            }
            DROPEFFECT(self.answer.0.load(Ordering::Relaxed)) & allowed
        }
    }

    impl IDropTarget_Impl for Target_Impl {
        fn DragEnter(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> WinResult<()> {
            let allowed = unsafe { *effect };
            let paths = data.as_ref().map(dropped_paths).unwrap_or_default();
            self.answer.0.store(0, Ordering::Relaxed);
            *self.files.borrow_mut() = paths.clone();
            if !paths.is_empty() {
                self.tell("enter", paths, at, keys, allowed);
            }
            let now = self.effect(allowed);
            unsafe { *effect = now };
            if let (Some(helper), Some(data)) = (&self.helper, data.as_ref()) {
                let _ = unsafe { helper.DragEnter(self.hwnd, data, &POINT { x: at.x, y: at.y }, now) };
            }
            Ok(())
        }

        fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> WinResult<()> {
            let allowed = unsafe { *effect };
            if !self.files.borrow().is_empty() {
                // Windows asks again and again while the mouse rests: that is told ten times a
                // second at most (the page scrolls a list at its edge).
                let new = match *self.last.borrow() {
                    Some((x, y, k, when)) => (x, y, k) != (at.x, at.y, keys.0) || when.elapsed() > Duration::from_millis(100),
                    None => true,
                };
                if new {
                    *self.last.borrow_mut() = Some((at.x, at.y, keys.0, Instant::now()));
                    self.tell("over", Vec::new(), at, keys, allowed);
                }
            }
            let now = self.effect(allowed);
            unsafe { *effect = now };
            if let Some(helper) = &self.helper {
                let _ = unsafe { helper.DragOver(&POINT { x: at.x, y: at.y }, now) };
            }
            Ok(())
        }

        fn DragLeave(&self) -> WinResult<()> {
            if !self.files.take().is_empty() {
                self.tell("leave", Vec::new(), &POINTL::default(), MODIFIERKEYS_FLAGS(0), DROPEFFECT_NONE);
            }
            if let Some(helper) = &self.helper {
                let _ = unsafe { helper.DragLeave() };
            }
            Ok(())
        }

        fn Drop(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> WinResult<()> {
            let allowed = unsafe { *effect };
            let now = self.effect(allowed);
            if let (Some(helper), Some(data)) = (&self.helper, data.as_ref()) {
                let _ = unsafe { helper.Drop(data, &POINT { x: at.x, y: at.y }, now) };
            }
            let paths = self.files.take();
            if !paths.is_empty() {
                self.tell("drop", paths, at, keys, allowed);
            }
            // A move is done by Catamaran itself, so the other program must not delete anything:
            // it hears "nothing happened" (as Windows asks of such "optimized" moves).
            unsafe { *effect = if now == DROPEFFECT_COPY { now } else { DROPEFFECT_NONE } };
            Ok(())
        }
    }

    // ---------- Clipboard ----------

    /// The clipboard, open until dropped. Another program may hold it for a moment.
    struct Clipboard;

    impl Clipboard {
        fn open(owner: Option<isize>) -> Result<Clipboard, String> {
            for _ in 0..20 {
                if unsafe { OpenClipboard(owner.map(|h| HWND(h as _))) }.is_ok() {
                    return Ok(Clipboard);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err("The clipboard is in use by another program".into())
        }
    }

    impl Drop for Clipboard {
        fn drop(&mut self) {
            let _ = unsafe { CloseClipboard() };
        }
    }

    fn preferred() -> u32 {
        unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) }
    }

    /// Gives `bytes` to the clipboard, which then owns the memory.
    fn give(format: u32, bytes: &[u8]) -> WinResult<()> {
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
            let place = GlobalLock(memory) as *mut u8;
            if place.is_null() {
                let _ = GlobalFree(Some(memory));
                return Err(windows::core::Error::from_thread());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), place, bytes.len());
            let _ = GlobalUnlock(memory);
            if let Err(e) = SetClipboardData(format, Some(HANDLE(memory.0))) {
                let _ = GlobalFree(Some(memory));
                return Err(e);
            }
            Ok(())
        }
    }

    pub fn put(owner: isize, paths: &[String], cut: bool) -> Result<(), String> {
        let _open = Clipboard::open(Some(owner))?;
        unsafe { EmptyClipboard() }.map_err(|e| e.message())?;
        // Copy goes with "or a shortcut", as Explorer's does.
        let effect = if cut { MOVE } else { COPY | DROPEFFECT_LINK.0 };
        give(CF_HDROP.0 as u32, &drop_files(paths)).and_then(|()| give(preferred(), &effect.to_le_bytes())).map_err(|e| e.message())
    }

    pub fn get() -> Result<Clipped, String> {
        if unsafe { IsClipboardFormatAvailable(CF_HDROP.0 as u32) }.is_err() {
            return Ok(Clipped::default());
        }
        let _open = Clipboard::open(None)?;
        unsafe {
            let drop = GetClipboardData(CF_HDROP.0 as u32).map_err(|e| e.message())?;
            let paths = names(HDROP(drop.0));
            let effect = GetClipboardData(preferred()).ok().and_then(|h| {
                let memory = HGLOBAL(h.0);
                let place = GlobalLock(memory) as *const u32;
                let value = (!place.is_null() && GlobalSize(memory) >= 4).then(|| place.read_unaligned());
                let _ = GlobalUnlock(memory);
                value
            });
            let cut = effect.is_some_and(|e| e & MOVE != 0 && e & COPY == 0);
            Ok(Clipped { paths, folders: Vec::new(), cut, sequence: GetClipboardSequenceNumber() })
        }
    }

    pub fn clear(owner: isize, sequence: u32) {
        if let Ok(_open) = Clipboard::open(Some(owner)) {
            unsafe {
                if GetClipboardSequenceNumber() == sequence {
                    let _ = EmptyClipboard();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_files_hold_wide_paths_and_two_zeros_at_the_end() {
        let bytes = drop_files(&["C:\\é".into(), "D:\\b".into()]);
        assert_eq!(&bytes[..4], &20u32.to_le_bytes());
        assert_eq!(&bytes[16..20], &1u32.to_le_bytes());
        let units: Vec<u16> = bytes[20..].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        assert_eq!(String::from_utf16(&units).unwrap(), "C:\\é\0D:\\b\0\0");
    }
}
