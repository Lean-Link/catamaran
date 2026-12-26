//! Net > FTP: the window's side of `catamaran_core::ftp`. Connections live here under a number;
//! saved passwords are in the Windows Credential Manager, and the window never gets them back.

use crate::file_ops::{self, ErrorKind, Job, OpError, Overwrite, Summary};
use crate::fs_ops::{self, Entry, SortSpec};
use catamaran_core::ftp::ops::{self, Remote};
use catamaran_core::ftp::{Client, Fail, Server, Session};
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Default)]
pub struct Connections {
    open: Mutex<HashMap<u32, Arc<Mutex<Session>>>>,
    last: AtomicU32,
    /// Cancels the connecting that is under way.
    connecting: Mutex<Arc<AtomicBool>>,
}

impl Connections {
    fn get(&self, id: u32) -> Result<Arc<Mutex<Session>>, OpError> {
        self.open.lock().unwrap().get(&id).cloned().ok_or_else(|| OpError::new(ErrorKind::Other, "This FTP connection is closed"))
    }
}

#[derive(Serialize)]
pub struct Connected {
    id: u32,
    /// The folder the server begins in.
    home: String,
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, OpError> + Send + 'static) -> Result<T, OpError> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| OpError::new(ErrorKind::Other, e.to_string()))?
}

/// Connects and logs in. `saved`: the name under which the password was saved, if none was typed.
/// Attempts after the first are told as `ftp-wait`.
#[tauri::command]
pub async fn ftp_connect(app: AppHandle, mut server: Server, saved: Option<String>) -> Result<Connected, OpError> {
    let cancel = Arc::new(AtomicBool::new(false));
    std::mem::replace(&mut *app.state::<Connections>().connecting.lock().unwrap(), cancel.clone()).store(true, Ordering::SeqCst);
    blocking(move || {
        if server.log.as_deref().is_some_and(|p| p.trim().is_empty()) {
            server.log = crate::settings::config_dir(&app).ok().map(|d| d.join("ftp.log").display().to_string());
        }
        if let (true, Some(name)) = (server.password.is_empty(), saved) {
            server.password = secrets::read(&name).unwrap_or_default();
        }
        let mut wait = |attempt: u32, why: &str| {
            let _ = app.emit("ftp-wait", (attempt, why));
        };
        let mut session = Session::connect(server, &cancel, &mut wait)?;
        let home = session.run(&cancel, Client::home)?;
        let all = app.state::<Connections>();
        let id = all.last.fetch_add(1, Ordering::SeqCst) + 1;
        all.open.lock().unwrap().insert(id, Arc::new(Mutex::new(session)));
        Ok(Connected { id, home })
    })
    .await
}

#[tauri::command]
pub fn ftp_cancel_connect(app: AppHandle) {
    app.state::<Connections>().connecting.lock().unwrap().store(true, Ordering::SeqCst);
}

#[tauri::command]
pub async fn ftp_disconnect(app: AppHandle, id: u32) -> Result<(), OpError> {
    let session = app.state::<Connections>().open.lock().unwrap().remove(&id);
    blocking(move || {
        if let Some(s) = session {
            s.lock().unwrap().close();
        }
        Ok(())
    })
    .await
}

/// Runs `work` on connection `id`.
async fn on<T: Send + 'static>(app: AppHandle, id: u32, work: impl FnMut(&mut Client) -> Result<T, Fail> + Send + 'static) -> Result<T, OpError> {
    let session = app.state::<Connections>().get(id)?;
    blocking(move || Ok(session.lock().unwrap().run(&AtomicBool::new(false), work)?)).await
}

/// The folder `dir`, sorted like any other. `hidden`: with the names that begin with a dot.
#[tauri::command]
pub async fn ftp_list(app: AppHandle, id: u32, dir: String, sort: Option<SortSpec>, hidden: bool) -> Result<Vec<Entry>, OpError> {
    let session = app.state::<Connections>().get(id)?;
    blocking(move || {
        let no = AtomicBool::new(false);
        let mut s = session.lock().unwrap();
        s.show_hidden(hidden);
        let items = s.run(&no, |c| c.list(&dir, &no))?;
        let mut entries: Vec<Entry> = items
            .into_iter()
            .map(|i| {
                let mut e = fs_ops::archive_entry(&i.name, i.is_dir, i.size, i.modified);
                if i.link && !i.is_dir {
                    e.kind = fs_ops::Kind::Link;
                    // Most links on servers lead to folders; going into one that doesn't is an error.
                    e.is_dir = !i.name.contains('.');
                }
                e
            })
            .collect();
        fs_ops::sort_entries(&mut entries, sort.unwrap_or_default());
        Ok(entries)
    })
    .await
}

#[tauri::command]
pub async fn ftp_make_folder(app: AppHandle, id: u32, path: String) -> Result<(), OpError> {
    on(app, id, move |c| c.make_folder(&path)).await
}

#[tauri::command]
pub async fn ftp_rename(app: AppHandle, id: u32, from: String, to: String) -> Result<(), OpError> {
    on(app, id, move |c| c.rename(&from, &to)).await
}

/// Copies a file here to look at it (F3, Enter), with progress and Cancel.
#[tauri::command]
pub async fn ftp_temp_copy(app: AppHandle, id: u32, item: Remote) -> Result<String, OpError> {
    let session = app.state::<Connections>().get(id)?;
    file_ops::run_exclusive(app, move |app, state| {
        let mut report = file_ops::emitter(app);
        ops::temp_copy(&mut session.lock().unwrap(), &item, &state.cancel, &mut report)
    })
    .await
}

/// Runs a job on connection `id`; in the background it gets a connection of its own, so that the
/// panel stays usable.
async fn job(
    app: AppHandle,
    id: u32,
    background: bool,
    overwrite: Overwrite,
    work: impl FnOnce(&mut Session, &mut Job) -> Result<(), OpError> + Send + 'static,
) -> Result<Summary, OpError> {
    let shared = app.state::<Connections>().get(id)?;
    file_ops::run_in(app, background, move |app, state| {
        let mut report = file_ops::emitter_in(app, background);
        let mut ask = file_ops::asker_in(app, state, background);
        let mut job = Job::new(overwrite, &state.cancel, &mut report, &mut ask);
        job.extra = file_ops::extra(app);
        if background {
            let server = shared.lock().unwrap().server.clone();
            let mut own = Session::connect(server, &state.cancel, &mut |_, _| {})?;
            work(&mut own, &mut job)?;
            own.close();
        } else {
            work(&mut shared.lock().unwrap(), &mut job)?;
        }
        Ok(job.finish())
    })
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn ftp_download(app: AppHandle, id: u32, items: Vec<Remote>, dest_dir: String, target_name: Option<String>, overwrite: Overwrite, take: bool, background: bool) -> Result<Summary, OpError> {
    job(app, id, background, overwrite, move |s, job| ops::download(s, &items, Path::new(&dest_dir), target_name.as_deref(), take, job)).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn ftp_upload(app: AppHandle, id: u32, sources: Vec<String>, dir: String, target_name: Option<String>, overwrite: Overwrite, take: bool, background: bool) -> Result<Summary, OpError> {
    job(app, id, background, overwrite, move |s, job| ops::upload(s, &sources, &dir, target_name.as_deref(), take, job)).await
}

#[tauri::command]
pub async fn ftp_delete(app: AppHandle, id: u32, items: Vec<Remote>) -> Result<Summary, OpError> {
    job(app, id, false, Overwrite::Skip, move |s, job| ops::delete(s, &items, job)).await
}

/// Size and date of a file here, as one text: whether an editor has saved it since.
#[tauri::command]
pub fn ftp_file_stamp(path: String) -> Result<String, String> {
    let m = std::fs::metadata(&path).map_err(|e| format!("{path}: {}", file_ops::describe(&e)))?;
    Ok(format!("{} {:?}", m.len(), file_ops::modified_ms(&m)))
}

/// A list of addresses to download, a text file of at most 1 MB.
#[tauri::command]
pub fn ftp_read_list(path: String) -> Result<String, String> {
    let size = std::fs::metadata(&path).map_err(|e| format!("{path}: {}", file_ops::describe(&e)))?.len();
    if size > 1 << 20 {
        return Err(format!("{path} is too big for a list of addresses"));
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("{path}: {}", file_ops::describe(&e)))?;
    Ok(String::from_utf8_lossy(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes)).into_owned())
}

/// Saves the password of the connection `name`; an empty one takes it away.
#[tauri::command]
pub fn ftp_save_password(name: String, password: String) -> Result<(), String> {
    if password.is_empty() { secrets::forget(&name) } else { secrets::write(&name, &password) }
}

/// Moves a saved password along when its connection gets another name.
#[tauri::command]
pub fn ftp_rename_password(from: String, to: String) -> Result<(), String> {
    let Some(password) = secrets::read(&from) else { return Ok(()) };
    secrets::write(&to, &password)?;
    secrets::forget(&from)
}

/// The Windows Credential Manager: encrypted for this Windows account, visible to the user under
/// Control Panel > Credential Manager as "Catamaran FTP: <name>". A password saved before the
/// program was renamed stands there as "DualPane FTP: <name>": it is still found, and it goes
/// when the password is forgotten or its connection renamed.
#[cfg(windows)]
mod secrets {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND};
    use windows_sys::Win32::Security::Credentials::{CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn target(name: &str) -> Vec<u16> {
        wide(&format!("Catamaran FTP: {name}"))
    }

    fn old_target(name: &str) -> Vec<u16> {
        wide(&format!("DualPane FTP: {name}"))
    }

    pub fn read(name: &str) -> Option<String> {
        read_at(&target(name)).or_else(|| read_at(&old_target(name)))
    }

    fn read_at(target: &[u16]) -> Option<String> {
        let mut found: *mut CREDENTIALW = std::ptr::null_mut();
        unsafe {
            if CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) == 0 {
                return None;
            }
            let c = &*found;
            let text = (c.CredentialBlobSize > 0)
                .then(|| std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec())
                .and_then(|bytes| String::from_utf8(bytes).ok());
            CredFree(found as *const _);
            text
        }
    }

    pub fn write(name: &str, password: &str) -> Result<(), String> {
        write_at(target(name), password)
    }

    fn write_at(mut target: Vec<u16>, password: &str) -> Result<(), String> {
        let mut user = wide("Catamaran");
        let mut secret = password.as_bytes().to_vec();
        let mut c: CREDENTIALW = unsafe { std::mem::zeroed() };
        c.Type = CRED_TYPE_GENERIC;
        c.TargetName = target.as_mut_ptr();
        c.UserName = user.as_mut_ptr();
        c.CredentialBlob = secret.as_mut_ptr();
        c.CredentialBlobSize = secret.len() as u32;
        c.Persist = CRED_PERSIST_LOCAL_MACHINE;
        if unsafe { CredWriteW(&c, 0) } == 0 {
            return Err(format!("Windows couldn't save the password: {}", std::io::Error::last_os_error()));
        }
        Ok(())
    }

    pub fn forget(name: &str) -> Result<(), String> {
        for target in [target(name), old_target(name)] {
            if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 && unsafe { GetLastError() } != ERROR_NOT_FOUND {
                return Err(format!("Windows couldn't delete the saved password: {}", std::io::Error::last_os_error()));
            }
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn a_password_is_kept_and_forgotten() {
            let name = format!("test {}", std::process::id());
            assert_eq!(super::read(&name), None);
            super::write(&name, "sécret").unwrap();
            assert_eq!(super::read(&name).as_deref(), Some("sécret"));
            super::forget(&name).unwrap();
            assert_eq!(super::read(&name), None);
            super::forget(&name).unwrap(); // nothing there is fine
        }

        #[test]
        fn a_password_saved_under_the_earlier_name_is_found_and_forgotten() {
            let name = format!("earlier test {}", std::process::id());
            super::write_at(super::old_target(&name), "before").unwrap();
            assert_eq!(super::read(&name).as_deref(), Some("before"));
            super::write(&name, "after").unwrap(); // the new entry wins
            assert_eq!(super::read(&name).as_deref(), Some("after"));
            super::forget(&name).unwrap();
            assert_eq!(super::read(&name), None, "both entries are gone");
        }
    }
}

#[cfg(not(windows))]
mod secrets {
    pub fn read(_name: &str) -> Option<String> {
        None
    }
    pub fn write(_name: &str, _password: &str) -> Result<(), String> {
        Err("Passwords can only be saved on Windows; leave the field empty to be asked each time".into())
    }
    pub fn forget(_name: &str) -> Result<(), String> {
        Ok(())
    }
}
