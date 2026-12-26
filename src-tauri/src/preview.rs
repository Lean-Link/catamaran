//! Lister mode 8: the preview Windows Explorer shows for a file (Office, PDF, mail…), drawn by the
//! preview handler registered for its type.
//!
//! A handler is a COM object that Windows runs in a process of its own (prevhost.exe) and that
//! draws into a window we give it. Each preview has its own thread here, with a message loop and a
//! child window over the Lister's page area, so a slow handler never holds up the app:
//! - `preview_show` starts it (one per window; the one before is closed) and waits until it is
//!   drawn or has failed;
//! - `preview_move` follows the page area, `preview_hide` ends it;
//! - keys pressed in the preview that belong to the Lister (Esc, N, P, the mode numbers) come back
//!   as the event `preview-key`.

use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Where the preview goes: CSS pixels from the top left of the page.
#[derive(Deserialize, Clone, Copy, Debug)]
#[cfg_attr(not(windows), allow(dead_code))] // used by the Windows code only
pub struct Place {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Place {
    /// Left, top, width, height in physical pixels.
    #[cfg_attr(not(windows), allow(dead_code))] // used by the Windows code only
    pub fn physical(&self, scale: f64) -> (i32, i32, i32, i32) {
        let p = |v: f64| (v * scale).round() as i32;
        (p(self.x), p(self.y), p(self.width).max(1), p(self.height).max(1))
    }
}

/// The preview of each window (by label): a number that goes up with every change, and its
/// child window once there is one.
#[derive(Default, Clone)]
pub struct Previews {
    current: Arc<Mutex<HashMap<String, (u64, isize)>>>,
}

impl Previews {
    /// Starts a new number for `label`; returns it and the window to close.
    fn next(&self, label: &str) -> (u64, isize) {
        let mut map = self.current.lock().unwrap_or_else(|e| e.into_inner());
        let slot = map.entry(label.to_string()).or_default();
        let old = std::mem::take(&mut slot.1);
        slot.0 += 1;
        (slot.0, old)
    }

    /// Records the window of number `n`; false when that preview isn't wanted any more.
    #[cfg_attr(not(windows), allow(dead_code))] // used by the Windows code only
    fn opened(&self, label: &str, n: u64, hwnd: isize) -> bool {
        let mut map = self.current.lock().unwrap_or_else(|e| e.into_inner());
        match map.get_mut(label) {
            Some(slot) if slot.0 == n => {
                slot.1 = hwnd;
                true
            }
            _ => false,
        }
    }

    fn window(&self, label: &str) -> isize {
        self.current.lock().unwrap_or_else(|e| e.into_inner()).get(label).map_or(0, |s| s.1)
    }
}

#[tauri::command]
pub async fn preview_show(window: tauri::WebviewWindow, state: tauri::State<'_, Previews>, path: String, place: Place) -> Result<(), String> {
    let previews = state.inner().clone();
    let label = window.label().to_string();
    let (n, old) = previews.next(&label);
    #[cfg(windows)]
    {
        imp::close(old);
        let parent = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
        let at = place.physical(window.scale_factor().map_err(|e| e.to_string())?);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || imp::run(window, previews, n, parent, path, at, tx));
        tauri::async_runtime::spawn_blocking(move || rx.recv().unwrap_or_else(|_| Err("The preview ended unexpectedly".into())))
            .await
            .map_err(|e| e.to_string())?
    }
    #[cfg(not(windows))]
    {
        let _ = (window, path, place, n, old, previews);
        Err("Explorer previews are only available on Windows".into())
    }
}

#[tauri::command]
pub fn preview_move(window: tauri::WebviewWindow, state: tauri::State<'_, Previews>, place: Place) {
    let hwnd = state.window(window.label());
    #[cfg(windows)]
    if hwnd != 0 {
        imp::place(hwnd, place.physical(window.scale_factor().unwrap_or(1.0)));
    }
    #[cfg(not(windows))]
    let _ = (hwnd, place);
}

#[tauri::command]
pub fn preview_hide(window: tauri::WebviewWindow, state: tauri::State<'_, Previews>) {
    let (_, old) = state.next(window.label());
    #[cfg(windows)]
    imp::close(old);
    #[cfg(not(windows))]
    let _ = old;
}

#[cfg(windows)]
mod imp {
    use super::Previews;
    use std::cell::RefCell;
    use std::sync::mpsc::Sender;
    use tauri::Emitter;
    use windows::core::{implement, w, Interface, GUID, HSTRING, PWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, S_FALSE, WPARAM};
    use windows::Win32::System::Com::{CLSIDFromString, CoCreateInstance, CLSCTX_LOCAL_SERVER, STGM_READ, STGM_SHARE_DENY_NONE};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Ole::{IObjectWithSite, OleInitialize, OleUninitialize};
    use windows::Win32::UI::Shell::PropertiesSystem::{IInitializeWithFile, IInitializeWithStream};
    use windows::Win32::UI::Shell::{
        AssocQueryStringW, IInitializeWithItem, IPreviewHandler, IPreviewHandlerFrame, IPreviewHandlerFrame_Impl, IShellItem,
        SHCreateItemFromParsingName, SHCreateStreamOnFileEx, ASSOCF_INIT_DEFAULTTOSTAR, ASSOCSTR_SHELLEXTENSION, PREVIEWHANDLERFRAMEINFO,
    };
    use windows::Win32::UI::WindowsAndMessaging::*;

    thread_local! {
        /// The handler of this thread's preview, for its window's messages.
        static HANDLER: RefCell<Option<IPreviewHandler>> = const { RefCell::new(None) };
    }

    /// The preview handler registered for files with this extension, as Explorer looks it up.
    pub fn handler_for(path: &str) -> Option<GUID> {
        let ext = std::path::Path::new(path).extension()?.to_string_lossy().into_owned();
        let mut out = [0u16; 64];
        let mut len = out.len() as u32;
        let wanted = HSTRING::from(format!("{{{:?}}}", IPreviewHandler::IID));
        unsafe {
            AssocQueryStringW(ASSOCF_INIT_DEFAULTTOSTAR, ASSOCSTR_SHELLEXTENSION, &HSTRING::from(format!(".{ext}")), &wanted, Some(PWSTR(out.as_mut_ptr())), &mut len)
                .ok()
                .ok()?;
            CLSIDFromString(&HSTRING::from_wide(&out[..(len as usize).saturating_sub(1)])).ok()
        }
    }

    /// Keys pressed inside the preview: the Lister's own go back to it.
    #[implement(IPreviewHandlerFrame)]
    struct Frame {
        window: tauri::WebviewWindow,
    }

    impl IPreviewHandlerFrame_Impl for Frame_Impl {
        fn GetWindowContext(&self) -> windows::core::Result<PREVIEWHANDLERFRAMEINFO> {
            Ok(PREVIEWHANDLERFRAMEINFO::default())
        }

        fn TranslateAccelerator(&self, msg: *const MSG) -> windows::core::Result<()> {
            let msg = unsafe { *msg };
            let key = match msg.wParam.0 as u8 {
                0x1B => Some("Escape".to_string()),
                k @ (b'1'..=b'8' | b'N' | b'P' | b'Q') => Some((k as char).to_ascii_lowercase().to_string()),
                _ => None,
            };
            match key.filter(|_| msg.message == WM_KEYDOWN) {
                Some(key) => {
                    let _ = self.window.emit_to(self.window.label(), "preview-key", key);
                    Ok(())
                }
                None => Err(S_FALSE.into()),
            }
        }
    }

    pub fn close(hwnd: isize) {
        if hwnd != 0 {
            let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }

    pub fn place(hwnd: isize, (x, y, w, h): (i32, i32, i32, i32)) {
        let _ = unsafe { SetWindowPos(HWND(hwnd as *mut _), Some(HWND_TOP), x, y, w, h, SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) };
    }

    /// The preview's thread: window, handler, message loop until the window closes.
    pub fn run(window: tauri::WebviewWindow, previews: Previews, n: u64, parent: isize, path: String, at: (i32, i32, i32, i32), done: Sender<Result<(), String>>) {
        let label = window.label().to_string();
        unsafe {
            let _ = OleInitialize(None);
            match child_window(HWND(parent as *mut _), at) {
                Err(e) => drop(done.send(Err(e.message()))),
                Ok(hwnd) if !previews.opened(&label, n, hwnd.0 as isize) => {
                    let _ = DestroyWindow(hwnd);
                    let _ = done.send(Ok(())); // closed or replaced meanwhile
                }
                Ok(hwnd) => {
                    match start(window, hwnd, &path) {
                        Ok(handler) => {
                            HANDLER.with(|h| *h.borrow_mut() = Some(handler));
                            let _ = ShowWindow(hwnd, SW_SHOWNA);
                            let _ = done.send(Ok(()));
                        }
                        Err(e) => {
                            let _ = done.send(Err(e));
                            let _ = DestroyWindow(hwnd);
                        }
                    }
                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }
            OleUninitialize();
        }
    }

    unsafe fn child_window(parent: HWND, (x, y, w, h): (i32, i32, i32, i32)) -> windows::core::Result<HWND> {
        let instance = GetModuleHandleW(None)?;
        let class = w!("CatamaranPreview");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: instance.into(), lpszClassName: class, ..Default::default() });
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!(""), WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN, x, y, w, h, Some(parent), None, Some(instance.into()), None)?;
        let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        // The web page fills the whole window beside ours, and without this it is painted over us.
        let mut page = GetWindow(parent, GW_CHILD);
        while let Ok(other) = page {
            if other != hwnd {
                let style = GetWindowLongPtrW(other, GWL_STYLE);
                if style & WS_CLIPSIBLINGS.0 as isize == 0 {
                    SetWindowLongPtrW(other, GWL_STYLE, style | WS_CLIPSIBLINGS.0 as isize);
                    let _ = SetWindowPos(other, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
                }
            }
            page = GetWindow(other, GW_HWNDNEXT);
        }
        Ok(hwnd)
    }

    unsafe fn start(window: tauri::WebviewWindow, hwnd: HWND, path: &str) -> Result<IPreviewHandler, String> {
        let clsid = handler_for(path).ok_or("Windows has no preview for this type of file.")?;
        let failed = |e: windows::core::Error| format!("Windows couldn't preview this file: {}", e.message());
        // Only out of process: a handler never runs inside Catamaran.
        let handler: IPreviewHandler = CoCreateInstance(&clsid, None, CLSCTX_LOCAL_SERVER).map_err(failed)?;
        let name = HSTRING::from(path);
        let mode = STGM_READ.0 | STGM_SHARE_DENY_NONE.0;
        let ready = if let Ok(with) = handler.cast::<IInitializeWithStream>() {
            SHCreateStreamOnFileEx(&name, mode, 0, false, None).and_then(|s| with.Initialize(&s, STGM_READ.0))
        } else if let Ok(with) = handler.cast::<IInitializeWithItem>() {
            SHCreateItemFromParsingName::<_, _, IShellItem>(&name, None).and_then(|item| with.Initialize(&item, STGM_READ.0))
        } else {
            handler.cast::<IInitializeWithFile>().and_then(|with| with.Initialize(&name, STGM_READ.0))
        };
        ready.map_err(failed)?;
        if let Ok(site) = handler.cast::<IObjectWithSite>() {
            let frame: IPreviewHandlerFrame = Frame { window }.into();
            let _ = site.SetSite(&frame);
        }
        let mut rect = RECT::default();
        let _ = GetClientRect(hwnd, &mut rect);
        handler.SetWindow(hwnd, &rect).and_then(|()| handler.DoPreview()).map_err(failed)?;
        let _ = handler.SetRect(&rect);
        Ok(handler)
    }

    extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe {
            match msg {
                WM_SIZE => {
                    let mut rect = RECT::default();
                    let _ = GetClientRect(hwnd, &mut rect);
                    if let Some(h) = HANDLER.with(|h| h.borrow().clone()) {
                        let _ = h.SetRect(&rect);
                    }
                }
                WM_DESTROY => {
                    if let Some(h) = HANDLER.with(|h| h.borrow_mut().take()) {
                        let _ = h.Unload();
                        if let Ok(site) = h.cast::<IObjectWithSite>() {
                            let _ = site.SetSite(None);
                        }
                    }
                    PostQuitMessage(0);
                }
                _ => {}
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn unknown_types_have_no_handler() {
            assert!(super::handler_for("C:\\x\\file.catamaran-nothing").is_none());
            assert!(super::handler_for("C:\\x\\noextension").is_none());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_preview_replaces_the_one_before() {
        let p = Previews::default();
        let (first, old) = p.next("viewer-1");
        assert_eq!(old, 0);
        assert!(p.opened("viewer-1", first, 77));
        assert_eq!(p.window("viewer-1"), 77);
        let (second, old) = p.next("viewer-1");
        assert_eq!(old, 77, "to be closed");
        assert!(!p.opened("viewer-1", first, 78), "too late");
        assert!(p.opened("viewer-1", second, 79));
        assert_eq!(p.window("other"), 0);
    }

    #[test]
    fn places_scale_with_the_screen() {
        assert_eq!(Place { x: 1.0, y: 10.4, width: 100.0, height: 0.0 }.physical(1.5), (2, 16, 150, 1));
    }
}
