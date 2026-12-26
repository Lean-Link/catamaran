//! Windows Explorer's own context menu on the file panels (right-click, Shift+F10, the Menu key).
//!
//! The menu is the Shell's: `IShellFolder::GetUIObjectOf` gives the `IContextMenu` of the chosen
//! items (in one folder; items from several folders go through `IShellItemArray`), `IShellFolder::CreateViewObject` the folder background's menu (New,
//! Paste, Open in Terminal, Properties…). Shell extensions (7-Zip, Open with, Send to…) add their
//! own entries, and Shift asks for the extended verbs (Copy as path…).
//!
//! It all runs on one long-lived thread of its own, started on first use:
//! - the Shell's menus are COM objects that want a single-threaded apartment, and Cut / Copy put
//!   data on the OLE clipboard that must stay valid after the menu closes, so the thread calls
//!   `OleInitialize` once and keeps running (with a message loop) for the life of the app;
//! - `TrackPopupMenuEx` runs a modal loop; on this thread it never blocks the window's event loop
//!   (Tauri's main thread) or the webview;
//! - the hidden window it owns receives the menu's messages, and passes the ones that draw and
//!   fill submenus (New, Send to, Open with) on to `IContextMenu2/3`, or those would stay empty.
//!
//! Rename is handled by the panel (inline, like F2 / Shift+F6), since the Shell's own "rename"
//! verb needs an Explorer view to edit in. Everything else is invoked as Explorer would.

use serde::Serialize;

/// How the menu ended, for the panel: refresh, rename inline, or nothing.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MenuOutcome {
    /// "none" (closed without a choice), "invoked" (Windows ran the command), "rename" (the
    /// panel renames the item inline), "refresh" (our own Refresh item on the background menu),
    /// "view" and "pack" (our own items on files).
    pub action: &'static str,
    /// The Shell's verb of the chosen item when it has one ("delete", "properties", "copy"…).
    pub verb: Option<String>,
}

/// One entry of a menu as Windows built it (for tests and diagnostics).
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct MenuEntry {
    pub label: String,
    pub verb: Option<String>,
    pub submenu: bool,
}

/// `name` inside `folder` (`C:\` + `a` = `C:\a`, `C:\x` + `a` = `C:\x\a`).
///
/// A name that is a whole path already (search results from several folders) stays as it is.
pub fn join(folder: &str, name: &str) -> String {
    if name.starts_with("\\\\") || name.as_bytes().get(1) == Some(&b':') {
        name.to_string()
    } else if folder.ends_with('\\') || folder.ends_with('/') {
        format!("{folder}{name}")
    } else {
        format!("{folder}\\{name}")
    }
}

/// A point in the webview (CSS pixels from the client area's top left) on the screen, given
/// where the client area is (physical pixels) and the window's scale factor.
pub fn screen_point(client_origin: (i32, i32), scale: f64, x: f64, y: f64) -> (i32, i32) {
    (client_origin.0 + (x * scale).round() as i32, client_origin.1 + (y * scale).round() as i32)
}

/// Opens the Shell's context menu at (x, y) in the window (CSS pixels): for `names` in `folder`
/// (whole paths when they are of several folders), or for the folder's background when `names` is
/// empty. `own`: which of our own items it gets ("view", "pack"). Resolves when the menu has
/// closed and the chosen command has run.
#[tauri::command]
pub async fn shell_context_menu(
    window: tauri::WebviewWindow,
    folder: String,
    names: Vec<String>,
    x: f64,
    y: f64,
    extended: bool,
    own: Vec<String>,
) -> Result<MenuOutcome, String> {
    let origin = window.inner_position().map_err(|e| e.to_string())?;
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    let (sx, sy) = screen_point((origin.x, origin.y), scale, x, y);
    #[cfg(windows)]
    {
        let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
        let req = imp::Request { owner, folder, names, x: sx, y: sy, extended, own, verb: None };
        tauri::async_runtime::spawn_blocking(move || imp::show_on_shell_thread(req))
            .await
            .map_err(|e| e.to_string())?
    }
    #[cfg(not(windows))]
    {
        let _ = (folder, names, extended, own, sx, sy);
        Err("The system context menu is only available on Windows".into())
    }
}

/// Runs the Shell verb `verb` ("properties" for Alt+Enter) on `names` in `folder`, as the
/// context menu's item would, without showing the menu. Several names open one dialog for all.
#[tauri::command]
pub async fn shell_invoke_verb(window: tauri::WebviewWindow, folder: String, names: Vec<String>, verb: String) -> Result<MenuOutcome, String> {
    #[cfg(windows)]
    {
        let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
        let req = imp::Request { owner, folder, names, x: 0, y: 0, extended: false, own: Vec::new(), verb: Some(verb) };
        tauri::async_runtime::spawn_blocking(move || imp::show_on_shell_thread(req))
            .await
            .map_err(|e| e.to_string())?
    }
    #[cfg(not(windows))]
    {
        let _ = (window, folder, names, verb);
        Err("Properties are only available on Windows".into())
    }
}

/// Lines one notch of the mouse wheel scrolls in Windows (Mouse settings; 3 by default).
/// `u32::MAX` means "one screen at a time".
#[tauri::command]
pub fn wheel_scroll_lines() -> u32 {
    #[cfg(windows)]
    {
        imp::wheel_scroll_lines()
    }
    #[cfg(not(windows))]
    {
        3
    }
}

/// The entries Windows puts in the menu of `names` in `folder` (or of the folder's background),
/// without showing it. Runs on a thread of its own.
#[cfg(windows)]
pub fn menu_entries(folder: &str, names: &[String], extended: bool, own: &[String]) -> Result<Vec<MenuEntry>, String> {
    let (folder, names, own) = (folder.to_string(), names.to_vec(), own.to_vec());
    std::thread::spawn(move || imp::entries(&folder, &names, extended, &own))
        .join()
        .map_err(|_| "the menu thread panicked".to_string())?
}

#[cfg(windows)]
mod imp {
    use super::{join, MenuEntry, MenuOutcome};
    use crate::shell_items::{parse, wide};
    use std::cell::RefCell;
    use std::sync::mpsc::{channel, sync_channel, Receiver, Sender};
    use std::sync::{Mutex, OnceLock};
    use windows::core::{w, Interface, PCSTR, PCWSTR, PSTR, PWSTR};
    use windows::Win32::Foundation::{ERROR_CANCELLED, HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Ole::OleInitialize;
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{
        IContextMenu, IContextMenu2, IContextMenu3, ILFindLastID, IShellFolder, SHBindToParent, SHGetDesktopFolder,
        CMF_CANRENAME, CMF_EXTENDEDVERBS, CMF_NORMAL, CMIC_MASK_PTINVOKE, CMIC_MASK_SHIFT_DOWN,
        CMINVOKECOMMANDINFO, CMINVOKECOMMANDINFOEX, GCS_VERBW,
    };
    use windows::Win32::UI::WindowsAndMessaging::*;

    /// First and last command id the Shell may use; our own items sit above.
    const ID_FIRST: u32 = 1;
    const ID_LAST: u32 = 0x7EFF;
    const ID_REFRESH: u32 = 0x7F00;
    const ID_VIEW: u32 = 0x7F01;
    const ID_PACK: u32 = 0x7F02;
    /// Posted to the hidden window when a request is waiting.
    const WM_JOB: u32 = WM_APP + 1;
    /// CMIC_MASK_UNICODE (= SEE_MASK_UNICODE): the W fields of CMINVOKECOMMANDINFOEX are set.
    const CMIC_MASK_UNICODE: u32 = 0x4000;

    pub struct Request {
        pub owner: isize,
        pub folder: String,
        pub names: Vec<String>,
        pub x: i32,
        pub y: i32,
        pub extended: bool,
        /// Our own items: "view", "pack".
        pub own: Vec<String>,
        /// Run this verb ("properties"…) on the items at once, without showing the menu.
        pub verb: Option<String>,
    }

    struct Job {
        req: Request,
        reply: Sender<Result<MenuOutcome, String>>,
    }

    /// The shell thread's job queue and its hidden window (0 if it couldn't start).
    static SHELL: OnceLock<(Mutex<Sender<Job>>, isize)> = OnceLock::new();

    thread_local! {
        /// The menu on screen, for the window procedure (submenus are filled on demand).
        static CURRENT: RefCell<Option<IContextMenu>> = const { RefCell::new(None) };
    }

    pub fn show_on_shell_thread(req: Request) -> Result<MenuOutcome, String> {
        let (queue, hwnd) = SHELL.get_or_init(|| {
            let (tx, rx) = channel();
            let (ready_tx, ready_rx) = sync_channel(1);
            let started = std::thread::Builder::new()
                .name("shell-menu".into())
                .spawn(move || run(rx, ready_tx))
                .is_ok();
            let hwnd = if started { ready_rx.recv().unwrap_or(0) } else { 0 };
            (Mutex::new(tx), hwnd)
        });
        if *hwnd == 0 {
            return Err("The system context menu couldn't start".into());
        }
        let (reply, answer) = channel();
        queue
            .lock()
            .map_err(|_| "The system context menu stopped".to_string())?
            .send(Job { req, reply })
            .map_err(|_| "The system context menu stopped".to_string())?;
        unsafe { PostMessageW(Some(HWND(*hwnd as _)), WM_JOB, WPARAM(0), LPARAM(0)) }.map_err(|e| e.message())?;
        answer.recv().map_err(|_| "The system context menu stopped".to_string())?
    }

    fn run(jobs: Receiver<Job>, ready: std::sync::mpsc::SyncSender<isize>) {
        unsafe {
            // STA + OLE: the Shell's menus and the OLE clipboard (Cut / Copy) need both.
            let _ = OleInitialize(None);
            let Ok(hwnd) = hidden_window() else {
                let _ = ready.send(0);
                return;
            };
            let _ = ready.send(hwnd.0 as isize);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                if msg.message == WM_JOB {
                    while let Ok(job) = jobs.try_recv() {
                        let result = show(hwnd, &job.req);
                        let _ = job.reply.send(result);
                    }
                    continue;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    unsafe fn hidden_window() -> windows::core::Result<HWND> {
        let instance = GetModuleHandleW(None)?;
        let class = w!("CatamaranShellMenu");
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
        RegisterClassW(&wc);
        // Never shown: it only owns the menu (a menu needs a window of the thread that tracks it).
        CreateWindowExW(WS_EX_TOOLWINDOW, class, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance.into()), None)
    }

    extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if matches!(msg, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR) {
            let menu = CURRENT.with(|c| c.borrow().clone());
            if let Some(menu) = menu {
                unsafe {
                    if let Ok(m3) = menu.cast::<IContextMenu3>() {
                        let mut result = LRESULT(0);
                        if m3.HandleMenuMsg2(msg, wp, lp, Some(&mut result)).is_ok() {
                            return result;
                        }
                    } else if let Ok(m2) = menu.cast::<IContextMenu2>() {
                        if m2.HandleMenuMsg(msg, wp, lp).is_ok() {
                            return LRESULT(0);
                        }
                    }
                }
            }
        }
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }

    /// The Shell's menu object for `names` in `folder`, or for the folder's background.
    fn context_menu(owner: HWND, folder: &str, names: &[String]) -> Result<IContextMenu, String> {
        unsafe {
            if names.is_empty() {
                let pidl = parse(folder)?;
                let desktop = SHGetDesktopFolder().map_err(|e| e.message())?;
                let empty = (*pidl.0).mkid.cb == 0; // the Desktop itself
                let folder_obj: IShellFolder = if empty { desktop } else { desktop.BindToObject(pidl.0, None).map_err(|e| e.message())? };
                return folder_obj.CreateViewObject(owner).map_err(|e| e.message());
            }
            let pidls = names.iter().map(|n| parse(&join(folder, n))).collect::<Result<Vec<_>, _>>()?;
            let folder_of = |n: &String| std::path::Path::new(&join(folder, n)).parent().map(|p| p.to_string_lossy().to_lowercase());
            if names[1..].iter().any(|n| folder_of(n) != folder_of(&names[0])) {
                // Whole id lists, seen from the desktop: that covers items of any folder.
                let all: Vec<*const ITEMIDLIST> = pidls.iter().map(|p| p.0 as *const _).collect();
                let desktop = SHGetDesktopFolder().map_err(|e| e.message())?;
                return desktop.GetUIObjectOf(owner, &all, None).map_err(|e| e.message());
            }
            let parent: IShellFolder = SHBindToParent(pidls[0].0, None).map_err(|e| e.message())?;
            let children: Vec<*const ITEMIDLIST> = pidls.iter().map(|p| ILFindLastID(p.0) as *const _).collect();
            let menu = parent.GetUIObjectOf(owner, &children, None).map_err(|e| e.message());
            drop(pidls);
            menu
        }
    }

    /// Builds the menu into `hmenu`; returns the menu object.
    fn fill(owner: HWND, hmenu: HMENU, folder: &str, names: &[String], extended: bool, own: &[String]) -> Result<IContextMenu, String> {
        let menu = context_menu(owner, folder, names)?;
        let mut flags = CMF_NORMAL;
        if !names.is_empty() {
            flags |= CMF_CANRENAME;
        }
        if extended {
            flags |= CMF_EXTENDEDVERBS;
        }
        unsafe { menu.QueryContextMenu(hmenu, 0, ID_FIRST, ID_LAST, flags) }.ok().map_err(|e| e.message())?;
        if names.is_empty() {
            // The folder background's menu from the Shell has no Refresh (Explorer's view adds
            // it); ours rereads the panel.
            unsafe {
                let _ = InsertMenuW(hmenu, 0, MF_BYPOSITION | MF_STRING, ID_REFRESH as usize, w!("Refresh"));
                let _ = InsertMenuW(hmenu, 1, MF_BYPOSITION | MF_SEPARATOR, 0, PCWSTR::null());
            }
        }
        add_own(hmenu, own);
        Ok(menu)
    }

    /// Our own items, after the menu's first group (Open, Edit…), so Open stays on top.
    fn add_own(hmenu: HMENU, own: &[String]) {
        let mut at = (0..unsafe { GetMenuItemCount(Some(hmenu)) }.max(0) as u32)
            .find(|&i| separator(hmenu, i))
            .unwrap_or(u32::MAX);
        let mut insert = |flags: MENU_ITEM_FLAGS, id: u32, text: PCWSTR| {
            // Past the end: at the end.
            let _ = unsafe { InsertMenuW(hmenu, at, MF_BYPOSITION | flags, id as usize, text) };
            at = at.saturating_add(1);
        };
        let has = |what: &str| own.iter().any(|o| o == what);
        if has("view") || has("pack") {
            insert(MF_SEPARATOR, 0, PCWSTR::null());
        }
        if has("view") {
            insert(MF_STRING, ID_VIEW, w!("&View (Lister)"));
        }
        if has("pack") {
            insert(MF_STRING, ID_PACK, w!("&Pack files…"));
        }
    }

    fn separator(hmenu: HMENU, i: u32) -> bool {
        let mut info = MENUITEMINFOW { cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_FTYPE, ..Default::default() };
        unsafe { GetMenuItemInfoW(hmenu, i, true, &mut info) }.is_ok() && info.fType.contains(MFT_SEPARATOR)
    }

    fn verb(menu: &IContextMenu, id: u32) -> Option<String> {
        let mut buf = [0u16; 128];
        unsafe { menu.GetCommandString((id - ID_FIRST) as usize, GCS_VERBW, None, PSTR(buf.as_mut_ptr() as *mut u8), buf.len() as u32) }.ok()?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let v = String::from_utf16_lossy(&buf[..len]);
        (!v.is_empty()).then_some(v)
    }

    fn show(hwnd: HWND, req: &Request) -> Result<MenuOutcome, String> {
        let owner = HWND(req.owner as _);
        let hmenu = unsafe { CreatePopupMenu() }.map_err(|e| e.message())?;
        let result = (|| {
            let menu = fill(owner, hmenu, &req.folder, &req.names, req.extended, &req.own)?;
            if let Some(verb) = &req.verb {
                // Alt+Enter (Properties) and the like: the item's own verb, no menu on screen.
                let (dir, verb_w) = (wide(&req.folder), wide(verb));
                let verb_a = std::ffi::CString::new(verb.as_str()).map_err(|e| e.to_string())?;
                let info = CMINVOKECOMMANDINFOEX {
                    cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
                    fMask: CMIC_MASK_UNICODE,
                    hwnd: owner,
                    lpVerb: PCSTR(verb_a.as_ptr() as *const u8),
                    lpVerbW: PCWSTR(verb_w.as_ptr()),
                    lpDirectoryW: PCWSTR(dir.as_ptr()),
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                };
                unsafe { let _ = SetForegroundWindow(owner); }
                return match unsafe { menu.InvokeCommand(&info as *const CMINVOKECOMMANDINFOEX as *const CMINVOKECOMMANDINFO) } {
                    Ok(()) => Ok(MenuOutcome { action: "invoked", verb: Some(verb.clone()) }),
                    Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(MenuOutcome { action: "none", verb: None }),
                    Err(e) => Err(e.message()),
                };
            }
            CURRENT.with(|c| *c.borrow_mut() = Some(menu.clone()));
            let cmd = unsafe {
                // A menu only closes on a click elsewhere if its window is in front.
                let _ = SetForegroundWindow(hwnd);
                let cmd = TrackPopupMenuEx(hmenu, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, req.x, req.y, hwnd, None).0 as u32;
                let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
                // Keys go back to Catamaran before the command runs, so a window it opens
                // (Properties, Open with…) comes up in front of it, not behind.
                let _ = SetForegroundWindow(owner);
                cmd
            };
            CURRENT.with(|c| *c.borrow_mut() = None);
            match cmd {
                0 => return Ok(MenuOutcome { action: "none", verb: None }),
                ID_REFRESH => return Ok(MenuOutcome { action: "refresh", verb: None }),
                ID_VIEW => return Ok(MenuOutcome { action: "view", verb: None }),
                ID_PACK => return Ok(MenuOutcome { action: "pack", verb: None }),
                id if !(ID_FIRST..=ID_LAST).contains(&id) => return Ok(MenuOutcome { action: "none", verb: None }),
                _ => {}
            }
            let verb = verb(&menu, cmd);
            if verb.as_deref().is_some_and(|v| v.eq_ignore_ascii_case("rename")) {
                return Ok(MenuOutcome { action: "rename", verb });
            }
            let dir = wide(&req.folder);
            let shift = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x10) } < 0;
            let offset = (cmd - ID_FIRST) as usize;
            let info = CMINVOKECOMMANDINFOEX {
                cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
                fMask: CMIC_MASK_UNICODE | CMIC_MASK_PTINVOKE | if shift { CMIC_MASK_SHIFT_DOWN } else { 0 },
                hwnd: owner,
                // A command offset in place of a verb string (MAKEINTRESOURCE).
                lpVerb: PCSTR(offset as *const u8),
                lpVerbW: PCWSTR(offset as *const u16),
                lpDirectoryW: PCWSTR(dir.as_ptr()),
                nShow: SW_SHOWNORMAL.0,
                ptInvoke: POINT { x: req.x, y: req.y },
                ..Default::default()
            };
            match unsafe { menu.InvokeCommand(&info as *const CMINVOKECOMMANDINFOEX as *const CMINVOKECOMMANDINFO) } {
                Ok(()) => Ok(MenuOutcome { action: "invoked", verb }),
                // The user said No in the command's own question (e.g. Delete).
                Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(MenuOutcome { action: "invoked", verb }),
                Err(e) => Err(e.message()),
            }
        })();
        CURRENT.with(|c| *c.borrow_mut() = None);
        unsafe {
            let _ = DestroyMenu(hmenu);
        }
        result
    }

    pub fn entries(folder: &str, names: &[String], extended: bool, own: &[String]) -> Result<Vec<MenuEntry>, String> {
        unsafe {
            let _ = OleInitialize(None);
            let hmenu = CreatePopupMenu().map_err(|e| e.message())?;
            let out = (|| {
                let menu = fill(HWND::default(), hmenu, folder, names, extended, own)?;
                let mut list = Vec::new();
                for i in 0..GetMenuItemCount(Some(hmenu)).max(0) as u32 {
                    let mut text = [0u16; 256];
                    let mut info = MENUITEMINFOW {
                        cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                        fMask: MIIM_ID | MIIM_STRING | MIIM_FTYPE | MIIM_SUBMENU,
                        dwTypeData: PWSTR(text.as_mut_ptr()),
                        cch: text.len() as u32,
                        ..Default::default()
                    };
                    if GetMenuItemInfoW(hmenu, i, true, &mut info).is_err() || info.fType.contains(MFT_SEPARATOR) {
                        continue;
                    }
                    let len = (info.cch as usize).min(text.len());
                    let label = String::from_utf16_lossy(&text[..len]).replace('&', "");
                    let verb = (ID_FIRST..=ID_LAST).contains(&info.wID).then(|| verb(&menu, info.wID)).flatten();
                    list.push(MenuEntry { label, verb, submenu: !info.hSubMenu.is_invalid() });
                }
                Ok(list)
            })();
            let _ = DestroyMenu(hmenu);
            out
        }
    }

    pub fn wheel_scroll_lines() -> u32 {
        let mut lines: u32 = 3;
        let ok = unsafe {
            SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, Some(&mut lines as *mut u32 as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
        };
        if ok.is_ok() { lines } else { 3 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_names_to_folders_and_roots() {
        assert_eq!(join("C:\\", "a.txt"), "C:\\a.txt");
        assert_eq!(join("C:\\x", "a.txt"), "C:\\x\\a.txt");
        assert_eq!(join("\\\\srv\\share\\", "b"), "\\\\srv\\share\\b");
        assert_eq!(join("C:\\x", "D:\\y\\b.txt"), "D:\\y\\b.txt");
        assert_eq!(join("C:\\x", "\\\\srv\\s\\b"), "\\\\srv\\s\\b");
    }

    #[test]
    fn webview_points_become_screen_points() {
        // A window whose client area starts at (100, 50) physical pixels, at 125 %.
        assert_eq!(screen_point((100, 50), 1.25, 0.0, 0.0), (100, 50));
        assert_eq!(screen_point((100, 50), 1.25, 200.0, 17.0), (350, 71));
        assert_eq!(screen_point((-1928, 0), 1.0, 10.4, 10.6), (-1918, 11)); // a monitor on the left
    }
}
