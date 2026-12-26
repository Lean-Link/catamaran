//! The Windows network as Explorer sees it: computers nearby and their shared folders (the
//! drive list's Net entry, `\\server` in a panel), and the Net menu's network items. Connecting,
//! disconnecting and sharing are Windows' own dialogs.

use serde::Serialize;

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub name: String,
    /// `\\server` or `\\server\share`.
    pub path: String,
}

/// The computers Windows finds on the network. May take some seconds.
#[tauri::command]
pub async fn net_computers() -> Result<Vec<Place>, String> {
    children("::{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}".into()).await // Explorer's Network folder
}

/// The shared folders of `server` (`\\server`); with `admin` also the hidden ones that Windows makes
/// for administrators (`C$`), which only they can open.
#[tauri::command]
pub async fn net_shares(server: String, admin: bool) -> Result<Vec<Place>, String> {
    #[cfg(windows)]
    {
        let name = server.clone();
        if let Ok(Ok(found)) = tauri::async_runtime::spawn_blocking(move || imp::shares(&name, admin)).await {
            return Ok(found);
        }
    }
    let _ = admin;
    children(server).await
}

/// Net > Network Connections: Windows' dialog that connects a drive letter to a shared folder.
#[tauri::command]
pub async fn net_connect_dialog(window: tauri::WebviewWindow) -> Result<bool, String> {
    on_window(window, imp::connect_dialog).await
}

/// Net > Disconnect Network Drives.
#[tauri::command]
pub async fn net_disconnect_dialog(window: tauri::WebviewWindow) -> Result<bool, String> {
    on_window(window, imp::disconnect_dialog).await
}

/// Net > Share Current Directory: Windows' wizard, which asks with whom.
#[tauri::command]
pub async fn net_share_folder(window: tauri::WebviewWindow, path: String) -> Result<bool, String> {
    if !std::path::Path::new(&path).is_dir() {
        return Err(format!("{path} isn't a folder"));
    }
    on_window(window, move |owner| imp::share_dialog(owner, &path)).await
}

/// Runs a dialog owned by `window` on a thread of its own.
async fn on_window(window: tauri::WebviewWindow, dialog: impl FnOnce(isize) -> Result<bool, String> + Send + 'static) -> Result<bool, String> {
    #[cfg(windows)]
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    #[cfg(not(windows))]
    let owner = {
        let _ = window;
        0
    };
    tauri::async_runtime::spawn_blocking(move || std::thread::spawn(move || dialog(owner)).join().unwrap_or_else(|_| Err("The dialog failed".into())))
        .await
        .map_err(|e| e.to_string())?
}

/// A folder of this PC that is shared: the share's name and the folder.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct Shared {
    pub name: String,
    pub path: String,
}

/// Net > Unshare Directory: what this PC shares (without the hidden administrator shares).
#[tauri::command]
pub fn net_shared() -> Result<Vec<Shared>, String> {
    imp::shared()
}

/// Ends a share. Only administrators can: Windows asks for that (User Account Control).
#[tauri::command]
pub fn net_unshare(name: String) -> Result<(), String> {
    if !imp::shared()?.iter().any(|s| s.name == name) {
        return Err(format!("There is no share named {name}"));
    }
    imp::unshare(&name)
}

#[cfg(not(windows))]
mod imp {
    use super::Shared;
    const NO: &str = "This is only available on Windows";
    pub fn connect_dialog(_: isize) -> Result<bool, String> {
        Err(NO.into())
    }
    pub fn disconnect_dialog(_: isize) -> Result<bool, String> {
        Err(NO.into())
    }
    pub fn share_dialog(_: isize, _: &str) -> Result<bool, String> {
        Err(NO.into())
    }
    pub fn shared() -> Result<Vec<Shared>, String> {
        Err(NO.into())
    }
    pub fn unshare(_: &str) -> Result<(), String> {
        Err(NO.into())
    }
}

/// The folders in a Shell folder that have a network path.
#[cfg(windows)]
async fn children(folder: String) -> Result<Vec<Place>, String> {
    // A thread of its own: the Shell wants a single-threaded apartment.
    tauri::async_runtime::spawn_blocking(move || {
        std::thread::spawn(move || imp::children(&folder)).join().unwrap_or_else(|_| Err("Reading the network failed".into()))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(not(windows))]
async fn children(_folder: String) -> Result<Vec<Place>, String> {
    Err("The network is only available on Windows".into())
}

#[cfg(windows)]
mod imp {
    use super::{Place, Shared};
    use crate::shell_items::{parse, wide};
    use windows::core::{s, w, HRESULT, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, HWND};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::Win32::System::Registry::{RegCloseKey, RegEnumValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows_sys::Win32::NetworkManagement::NetManagement::{NetApiBufferFree, MAX_PREFERRED_LENGTH};
    use windows_sys::Win32::NetworkManagement::WNet::{WNetConnectionDialog, WNetDisconnectDialog, RESOURCETYPE_DISK};
    use windows_sys::Win32::Storage::FileSystem::{NetShareEnum, SHARE_INFO_1, STYPE_DISKTREE, STYPE_MASK, STYPE_SPECIAL};
    use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, IEnumShellItems, IShellItem, SHCreateItemFromIDList, SIGDN, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY,
    };

    pub fn children(folder: &str) -> Result<Vec<Place>, String> {
        unsafe {
            let ole = OleInitialize(None).is_ok();
            let found = read(folder);
            if ole {
                OleUninitialize();
            }
            found
        }
    }

    /// What the server itself lists; needs no Shell, and knows the hidden shares.
    pub fn shares(server: &str, admin: bool) -> Result<Vec<Place>, String> {
        let name = wide(server);
        let (mut buf, mut count, mut total) = (std::ptr::null_mut::<u8>(), 0, 0);
        let error = unsafe { NetShareEnum(name.as_ptr(), 1, &mut buf, MAX_PREFERRED_LENGTH, &mut count, &mut total, std::ptr::null_mut()) };
        if error != 0 {
            return Err(std::io::Error::from_raw_os_error(error as i32).to_string());
        }
        let mut out = Vec::new();
        for i in 0..count as usize {
            let info = unsafe { &*(buf as *const SHARE_INFO_1).add(i) };
            let name = unsafe { PWSTR(info.shi1_netname).to_string() }.unwrap_or_default();
            let hidden = info.shi1_type & STYPE_SPECIAL != 0 || name.ends_with('$');
            if info.shi1_type & STYPE_MASK == STYPE_DISKTREE && !name.is_empty() && (admin || !hidden) {
                out.push(Place { path: format!("{}\\{name}", server.trim_end_matches('\\')), name });
            }
        }
        unsafe { NetApiBufferFree(buf as *const _) };
        out.sort_by_key(|p| p.name.to_lowercase());
        Ok(out)
    }

    /// 0: done; -1: closed without a choice; else an error of Windows, which it has shown.
    fn answered(result: u32) -> Result<bool, String> {
        match result as i32 {
            0 => Ok(true),
            -1 => Ok(false),
            e => Err(std::io::Error::from_raw_os_error(e).to_string()),
        }
    }

    pub fn connect_dialog(owner: isize) -> Result<bool, String> {
        answered(unsafe { WNetConnectionDialog(owner as _, RESOURCETYPE_DISK) })
    }

    pub fn disconnect_dialog(owner: isize) -> Result<bool, String> {
        answered(unsafe { WNetDisconnectDialog(owner as _, RESOURCETYPE_DISK) })
    }

    pub fn share_dialog(owner: isize, path: &str) -> Result<bool, String> {
        type Show = unsafe extern "system" fn(HWND, PCWSTR) -> HRESULT;
        let path = wide(path);
        unsafe {
            let ole = OleInitialize(None).is_ok();
            let show = LoadLibraryW(w!("ntshrui.dll")).ok().and_then(|lib| GetProcAddress(lib, s!("ShowShareFolderUIW")));
            let result = match show {
                Some(f) => std::mem::transmute::<unsafe extern "system" fn() -> isize, Show>(f)(HWND(owner as _), PCWSTR(path.as_ptr())).ok().map(|()| true).map_err(|e| e.message()),
                None => Err("This Windows has no dialog for sharing a folder".into()),
            };
            if ole {
                OleUninitialize();
            }
            result
        }
    }

    /// From the registry, where every user may read them (the network functions tell folders only
    /// to administrators).
    pub fn shared() -> Result<Vec<Shared>, String> {
        let mut key = HKEY::default();
        unsafe {
            RegOpenKeyExW(HKEY_LOCAL_MACHINE, w!("SYSTEM\\CurrentControlSet\\Services\\LanmanServer\\Shares"), None, KEY_READ, &mut key)
                .ok()
                .map_err(|e| e.message())?;
            let mut out = Vec::new();
            for index in 0.. {
                let (mut name, mut name_len) = ([0u16; 512], 512u32);
                let mut data = vec![0u8; 1 << 16];
                let mut len = data.len() as u32;
                let result = RegEnumValueW(key, index, Some(PWSTR(name.as_mut_ptr())), &mut name_len, None, None, Some(data.as_mut_ptr()), Some(&mut len));
                if result == ERROR_NO_MORE_ITEMS {
                    break;
                }
                if result != ERROR_SUCCESS {
                    continue;
                }
                let units: Vec<u16> = data[..len as usize].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                let text = String::from_utf16_lossy(&units);
                if let Some(path) = text.split('\0').find_map(|line| line.strip_prefix("Path=")) {
                    // Printers are "Path=name,LocalsplOnly".
                    if std::path::Path::new(path).is_absolute() {
                        out.push(Shared { name: String::from_utf16_lossy(&name[..name_len as usize]), path: path.to_string() });
                    }
                }
            }
            let _ = RegCloseKey(key);
            out.sort_by_key(|s| s.name.to_lowercase());
            Ok(out)
        }
    }

    pub fn unshare(name: &str) -> Result<(), String> {
        if name.contains('"') || name.starts_with('/') {
            return Err(format!("{name}: not the name of a share"));
        }
        let net = wide(&format!("{}\\System32\\net.exe", std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into())));
        let args = wide(&format!("share \"{name}\" /delete /y"));
        let started = unsafe { ShellExecuteW(None, w!("runas"), PCWSTR(net.as_ptr()), PCWSTR(args.as_ptr()), None, SW_HIDE) };
        // Up to 32 is an error; 5 is what a "no" to Windows' question gives.
        match started.0 as isize {
            33.. => Ok(()),
            5 => Err("Windows didn't allow it".into()),
            e => Err(std::io::Error::from_raw_os_error(e as i32).to_string()),
        }
    }

    unsafe fn read(folder: &str) -> Result<Vec<Place>, String> {
        let pidl = parse(folder)?;
        let item: IShellItem = SHCreateItemFromIDList(pidl.0).map_err(|e| e.message())?;
        let list: IEnumShellItems = item.BindToHandler(None, &BHID_EnumItems).map_err(|e| e.message())?;
        let mut out = Vec::new();
        loop {
            let mut next = [None];
            if list.Next(&mut next, None).is_err() {
                break;
            }
            let [Some(item)] = next else { break };
            // Printers, routers and media devices have no such path.
            if let Some(path) = text(&item, SIGDN_DESKTOPABSOLUTEPARSING).filter(|p| p.starts_with("\\\\")) {
                let name = text(&item, SIGDN_NORMALDISPLAY).unwrap_or_else(|| path.clone());
                out.push(Place { name, path });
            }
        }
        out.sort_by_key(|p| p.name.to_lowercase());
        Ok(out)
    }

    unsafe fn text(item: &IShellItem, form: SIGDN) -> Option<String> {
        let raw = item.GetDisplayName(form).ok()?;
        let text = raw.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(raw.0 as *const _));
        text
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::imp::children;

    #[test]
    fn only_items_with_a_network_path_are_listed() {
        let dir = std::env::temp_dir().join(format!("catamaran-network-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let found = children(&dir.to_string_lossy());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found.unwrap(), vec![]);
        assert!(children("Z:\\no such folder").is_err());
    }

    /// Needs the Windows Server service, so it is run by hand: this PC's own shares.
    #[test]
    #[ignore]
    fn shares_of_this_pc() {
        let shares = children("\\\\localhost").unwrap();
        println!("{shares:?}");
        assert!(shares.iter().all(|s| s.path.to_lowercase().starts_with("\\\\localhost\\")));
        let (seen, all) = (super::imp::shares("\\\\localhost", false).unwrap(), super::imp::shares("\\\\localhost", true).unwrap());
        println!("{seen:?} {all:?}\n{:?}", super::imp::shared());
        assert!(all.iter().any(|s| s.name == "C$") && !seen.iter().any(|s| s.name.ends_with('$')));
    }
}
