//! Files > Associate With: which program Windows opens a file type with, for this user only.
//!
//! Catamaran writes a type of its own (`Catamaran.<ext>`) under HKEY_CURRENT_USER\Software\Classes
//! and points the extension at it, keeping what stood there so it can be put back. It never
//! touches the machine-wide types, nor the choice the user made in Windows' settings
//! (`UserChoice`, which Windows protects and prefers): the window says so and opens those settings.

use serde::Serialize;

/// Types that programs and Windows itself depend on: never changed from here.
const PROTECTED: &[&str] = &["exe", "com", "bat", "cmd", "lnk", "url", "dll", "sys", "msi", "msc", "cpl", "scr", "reg", "ps1", "inf", "pif"];

#[derive(Serialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Association {
    /// The program's own name and its path, when Windows has one for the type.
    pub name: Option<String>,
    pub program: Option<String>,
    /// The user chose a program in Windows' settings: that choice wins over ours.
    pub user_choice: bool,
    /// The association was made here and can be taken back.
    pub ours: bool,
}

/// `.TXT` or `txt` -> `txt`; Err for what can't be an extension or mustn't be changed.
fn checked_ext(ext: &str) -> Result<String, String> {
    let ext = ext.trim().trim_start_matches('.').to_lowercase();
    if ext.is_empty() || !crate::file_icons::safe_key(&ext) {
        return Err("Type an extension, for example txt".into());
    }
    if PROTECTED.contains(&ext.as_str()) {
        return Err(format!("Windows itself needs .{ext}: it can't be changed here"));
    }
    Ok(ext)
}

/// The command line to register for what the user typed: a program alone gets `"%1"`.
fn open_command(typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err("Choose a program".into());
    }
    if typed.contains("%1") {
        return Ok(typed.to_string());
    }
    // A path with spaces, typed without quotes.
    if !typed.starts_with('"') && std::path::Path::new(typed).is_file() {
        return Ok(format!("\"{typed}\" \"%1\""));
    }
    Ok(format!("{typed} \"%1\""))
}

#[tauri::command]
pub async fn association_get(ext: String) -> Result<Association, String> {
    let ext = checked_ext(&ext)?;
    tauri::async_runtime::spawn_blocking(move || imp::get(&ext)).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn association_set(ext: String, command: String) -> Result<Association, String> {
    let ext = checked_ext(&ext)?;
    let command = open_command(&command)?;
    tauri::async_runtime::spawn_blocking(move || {
        imp::set(imp::CLASSES, &ext, &command)?;
        imp::announce();
        Ok(imp::get(&ext))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn association_remove(ext: String) -> Result<Association, String> {
    let ext = checked_ext(&ext)?;
    tauri::async_runtime::spawn_blocking(move || {
        imp::remove(imp::CLASSES, &ext)?;
        imp::announce();
        Ok(imp::get(&ext))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Windows' own page for default apps.
#[tauri::command]
pub fn open_default_apps(app: tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    app.opener().open_url("ms-settings:defaultapps", None::<&str>).map_err(|e| e.to_string())
}

/// Windows' Open dialog for one file; None when the user cancels.
#[tauri::command]
pub async fn pick_file(window: tauri::WebviewWindow, title: String, programs: Option<bool>) -> Result<Option<String>, String> {
    #[cfg(windows)]
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    #[cfg(not(windows))]
    let owner = {
        let _ = window;
        0
    };
    // A thread of its own: the dialog wants a single-threaded COM apartment.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || tx.send(imp::pick(owner, &title, programs.unwrap_or(false))));
    tauri::async_runtime::spawn_blocking(move || rx.recv().unwrap_or(Ok(None))).await.map_err(|e| e.to_string())?
}

#[cfg(windows)]
mod imp {
    use super::Association;
    use windows::core::{w, HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HWND, WIN32_ERROR};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW, RegDeleteKeyW, RegDeleteTreeW, RegGetValueW, RegOpenKeyExW, RegQueryInfoKeyW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        AssocQueryStringW, FileOpenDialog, IFileOpenDialog, SHChangeNotify, ASSOCF_NOTRUNCATE, ASSOCSTR, ASSOCSTR_EXECUTABLE,
        ASSOCSTR_FRIENDLYAPPNAME, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SIGDN_FILESYSPATH,
    };

    pub const CLASSES: &str = r"Software\Classes";
    /// Where the extension's earlier type is kept while ours is in place.
    const PREVIOUS: &str = "Catamaran.Previous";
    /// The same two names from before the program was renamed (it was DualPane): an association
    /// made then is still ours, so it can be changed and taken back.
    const OLD_PREVIOUS: &str = "DualPane.Previous";

    fn type_name(ext: &str) -> String {
        format!("Catamaran.{ext}")
    }

    fn old_type_name(ext: &str) -> String {
        format!("DualPane.{ext}")
    }

    fn names_ours(name: &str, ext: &str) -> bool {
        name.eq_ignore_ascii_case(&type_name(ext)) || name.eq_ignore_ascii_case(&old_type_name(ext))
    }

    /// A text value under HKEY_CURRENT_USER; "" is the key's default value.
    pub fn read(key: &str, value: &str) -> Option<String> {
        let (key, value) = (HSTRING::from(key), HSTRING::from(value));
        let mut buf = vec![0u16; 2048];
        let mut size = (buf.len() * 2) as u32;
        let ok = unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, &value, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) };
        (ok == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]))
    }

    fn done(code: WIN32_ERROR, key: &str) -> Result<(), String> {
        if code == ERROR_SUCCESS || code == ERROR_FILE_NOT_FOUND { Ok(()) } else { Err(format!("HKEY_CURRENT_USER\\{key}: {}", code.to_hresult().message())) }
    }

    pub fn write(key: &str, value: &str, text: &str) -> Result<(), String> {
        let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
        let bytes: Vec<u8> = wide.iter().flat_map(|c| c.to_le_bytes()).collect();
        unsafe {
            let mut handle = HKEY::default();
            done(
                RegCreateKeyExW(HKEY_CURRENT_USER, &HSTRING::from(key), None, None, REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut handle, None),
                key,
            )?;
            let set = RegSetValueExW(handle, &HSTRING::from(value), None, REG_SZ, Some(&bytes));
            let _ = RegCloseKey(handle);
            done(set, key)
        }
    }

    fn delete_value(key: &str, value: &str) -> Result<(), String> {
        done(unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(value)) }, key)
    }

    pub fn delete_tree(key: &str) -> Result<(), String> {
        done(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) }, key)
    }

    /// Deletes a key that holds nothing at all.
    fn delete_if_empty(key: &str) {
        let name = HSTRING::from(key);
        let (mut handle, mut keys, mut values) = (HKEY::default(), 0, 0);
        unsafe {
            if RegOpenKeyExW(HKEY_CURRENT_USER, &name, None, KEY_READ, &mut handle) != ERROR_SUCCESS {
                return;
            }
            let known = RegQueryInfoKeyW(handle, None, None, None, Some(&mut keys), None, None, Some(&mut values), None, None, None, None);
            let _ = RegCloseKey(handle);
            if known == ERROR_SUCCESS && keys == 0 && values == 0 {
                let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &name);
            }
        }
    }

    pub fn is_ours(classes: &str, ext: &str) -> bool {
        read(&format!(r"{classes}\.{ext}"), "").is_some_and(|t| names_ours(&t, ext))
    }

    pub fn set(classes: &str, ext: &str, command: &str) -> Result<(), String> {
        let (dot, ours) = (format!(r"{classes}\.{ext}"), type_name(ext));
        // The type first, so the extension never points at nothing.
        write(&format!(r"{classes}\{ours}\shell\open\command"), "", command)?;
        let now = read(&dot, "").filter(|t| !t.is_empty());
        if !is_ours(classes, ext) {
            if let Some(before) = &now {
                write(&dot, PREVIOUS, before)?;
            }
        }
        // Also when it pointed at our type under the earlier name, whose command stays as it was.
        if now.as_deref().is_none_or(|t| !t.eq_ignore_ascii_case(&ours)) {
            write(&dot, "", &ours)?;
        }
        Ok(())
    }

    pub fn remove(classes: &str, ext: &str) -> Result<(), String> {
        let dot = format!(r"{classes}\.{ext}");
        if !is_ours(classes, ext) {
            return Err(format!("The association of .{ext} wasn't made here"));
        }
        match read(&dot, PREVIOUS).or_else(|| read(&dot, OLD_PREVIOUS)) {
            Some(before) => write(&dot, "", &before)?,
            None => delete_value(&dot, "")?,
        }
        delete_value(&dot, PREVIOUS)?;
        delete_value(&dot, OLD_PREVIOUS)?;
        delete_if_empty(&dot); // a type nobody else knows leaves nothing behind
        delete_tree(&format!(r"{classes}\{}", type_name(ext)))?;
        delete_tree(&format!(r"{classes}\{}", old_type_name(ext)))
    }

    /// Tells Explorer and other programs that types changed.
    pub fn announce() {
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    }

    fn query(ext: &str, what: ASSOCSTR) -> Option<String> {
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = unsafe { AssocQueryStringW(ASSOCF_NOTRUNCATE, what, &HSTRING::from(format!(".{ext}")), w!("open"), Some(PWSTR(buf.as_mut_ptr())), &mut len) };
        ok.is_ok().then(|| String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1)])).filter(|s| !s.is_empty())
    }

    pub fn get(ext: &str) -> Association {
        let choice = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.{ext}\UserChoice");
        Association {
            name: query(ext, ASSOCSTR_FRIENDLYAPPNAME),
            program: query(ext, ASSOCSTR_EXECUTABLE),
            user_choice: read(&choice, "ProgId").is_some_and(|t| !names_ours(&t, ext)),
            ours: is_ours(CLASSES, ext),
        }
    }

    pub fn pick(owner: isize, title: &str, programs: bool) -> Result<Option<String>, String> {
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let picked = (|| -> windows::core::Result<Option<String>> {
                let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
                dialog.SetTitle(&HSTRING::from(title))?;
                dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST)?;
                if programs {
                    dialog.SetFileTypes(&[
                        COMDLG_FILTERSPEC { pszName: w!("Programs"), pszSpec: w!("*.exe;*.com;*.bat;*.cmd") },
                        COMDLG_FILTERSPEC { pszName: w!("All files"), pszSpec: w!("*.*") },
                    ])?;
                }
                if let Err(e) = dialog.Show(Some(HWND(owner as _))) {
                    return if e.code() == ERROR_CANCELLED.to_hresult() { Ok(None) } else { Err(e) };
                }
                let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
                let path = name.to_string().ok();
                CoTaskMemFree(Some(PCWSTR(name.0).0.cast()));
                Ok(path)
            })();
            if com {
                CoUninitialize();
            }
            picked.map_err(|e| e.message())
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Association;
    pub const CLASSES: &str = "";
    const NOT_HERE: &str = "File types can only be changed on Windows";
    pub fn get(_ext: &str) -> Association {
        Association::default()
    }
    pub fn set(_classes: &str, _ext: &str, _command: &str) -> Result<(), String> {
        Err(NOT_HERE.into())
    }
    pub fn remove(_classes: &str, _ext: &str) -> Result<(), String> {
        Err(NOT_HERE.into())
    }
    pub fn announce() {}
    pub fn pick(_owner: isize, _title: &str, _programs: bool) -> Result<Option<String>, String> {
        Err("There is no file dialog here yet: type the path".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_and_commands_are_checked() {
        assert_eq!(checked_ext(" .TXT ").unwrap(), "txt");
        for bad in ["", ".", "a\\b", "a.b", "exe", ".LNK"] {
            assert!(checked_ext(bad).is_err(), "{bad}");
        }
        assert_eq!(open_command("notepad.exe").unwrap(), r#"notepad.exe "%1""#);
        assert_eq!(open_command(r#""C:\a b\x.exe" /r %1"#).unwrap(), r#""C:\a b\x.exe" /r %1"#);
        assert!(open_command("  ").is_err());
        let here = std::env::current_exe().unwrap().display().to_string();
        assert_eq!(open_command(&here).unwrap(), format!("\"{here}\" \"%1\""));
    }

    /// In a key of its own, never in the user's real file types.
    #[cfg(windows)]
    #[test]
    fn an_association_is_made_and_taken_back() {
        let root = format!(r"Software\CatamaranTest-{}", std::process::id());
        let ext = "catamarantest";
        let dot = format!(r"{root}\.{ext}");
        imp::write(&dot, "", "Other.Type").unwrap();
        imp::set(&root, ext, r#"notepad.exe "%1""#).unwrap();
        imp::set(&root, ext, r#"write.exe "%1""#).unwrap(); // changed again: the first type is still kept
        assert!(imp::is_ours(&root, ext));
        assert_eq!(imp::read(&format!(r"{root}\Catamaran.{ext}\shell\open\command"), "").as_deref(), Some(r#"write.exe "%1""#));
        imp::remove(&root, ext).unwrap();
        assert_eq!(imp::read(&dot, "").as_deref(), Some("Other.Type"));
        assert_eq!(imp::read(&dot, "Catamaran.Previous"), None);
        // An extension that wasn't there before is gone again, unless something else is in it.
        let keys = |root: &str| std::process::Command::new("reg").args(["query", &format!(r"HKCU\{root}")]).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap();
        for ext in ["catamarantest1", "catamarantest2"] {
            imp::set(&root, ext, r#"notepad.exe "%1""#).unwrap();
        }
        imp::write(&format!(r"{root}\.catamarantest2"), "Content Type", "text/plain").unwrap();
        for ext in ["catamarantest1", "catamarantest2"] {
            imp::remove(&root, ext).unwrap();
        }
        let left = keys(&root);
        assert!(!left.contains("catamarantest1") && left.contains(".catamarantest2"), "{left}");
        assert_eq!(imp::read(&format!(r"{root}\Catamaran.{ext}\shell\open\command"), ""), None);
        assert!(imp::remove(&root, ext).is_err(), "not ours any more");
        // An extension nobody had: nothing is left pointing anywhere.
        imp::set(&root, "catamarantest2", "x.exe").unwrap();
        imp::remove(&root, "catamarantest2").unwrap();
        assert_eq!(imp::read(&format!(r"{root}\.catamarantest2"), ""), None);
        imp::delete_tree(&root).unwrap();
        assert_eq!(imp::read(&dot, ""), None);
    }

    /// What the program wrote while it was called DualPane is still taken back, and changed.
    #[cfg(windows)]
    #[test]
    fn an_association_made_under_the_earlier_name_is_ours() {
        let root = format!(r"Software\CatamaranTest-earlier-{}", std::process::id());
        let made_before = |ext: &str| {
            let dot = format!(r"{root}\.{ext}");
            imp::write(&dot, "DualPane.Previous", "Other.Type").unwrap();
            imp::write(&dot, "", &format!("DualPane.{ext}")).unwrap();
            imp::write(&format!(r"{root}\DualPane.{ext}\shell\open\command"), "", r#"notepad.exe "%1""#).unwrap();
            dot
        };
        // Taken back as it is.
        let dot = made_before("one");
        assert!(imp::is_ours(&root, "one"));
        imp::remove(&root, "one").unwrap();
        assert_eq!(imp::read(&dot, "").as_deref(), Some("Other.Type"));
        assert_eq!(imp::read(&dot, "DualPane.Previous"), None);
        assert_eq!(imp::read(&format!(r"{root}\DualPane.one\shell\open\command"), ""), None);
        // Changed first: the extension moves to the new type, and the type from before both is kept.
        let dot = made_before("two");
        imp::set(&root, "two", r#"write.exe "%1""#).unwrap();
        assert_eq!(imp::read(&dot, "").as_deref(), Some("Catamaran.two"));
        imp::remove(&root, "two").unwrap();
        assert_eq!(imp::read(&dot, "").as_deref(), Some("Other.Type"));
        assert_eq!(imp::read(&format!(r"{root}\DualPane.two\shell\open\command"), ""), None);
        assert_eq!(imp::read(&format!(r"{root}\Catamaran.two\shell\open\command"), ""), None);
        imp::delete_tree(&root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_knows_a_program_for_text_files() {
        let txt = imp::get("txt");
        assert!(txt.program.is_some(), "{txt:?}");
        assert!(!txt.ours);
    }
}
