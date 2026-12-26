//! Tauri commands over `catamaran_core::dirtree`: the search field of the CD Tree dialog. The list
//! of a drive's folders is kept in the app's local data folder and in memory while it is used.

use catamaran_core::dirtree::{scan, DirTree};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Default)]
pub struct DirTreeState {
    tree: Mutex<Option<Arc<DirTree>>>,
    cancel: Mutex<Option<Arc<AtomicBool>>>,
}

#[derive(Serialize)]
pub struct TreeInfo {
    /// When the list was read, in ms since 1970.
    scanned: i64,
    folders: usize,
}

#[derive(Serialize)]
pub struct TreeHits {
    paths: Vec<String>,
    total: usize,
}

/// Where the list for `root` is kept: `C:\` in `folders\C.txt`, others by a hash of the path.
fn list_file(app: &AppHandle, root: &str) -> Result<PathBuf, String> {
    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("folders");
    Ok(dir.join(file_name(root)))
}

fn file_name(root: &str) -> String {
    match root.as_bytes() {
        [letter, b':', rest @ ..] if letter.is_ascii_alphabetic() && rest.iter().all(|&b| b == b'\\') => {
            format!("{}.txt", letter.to_ascii_uppercase() as char)
        }
        _ => {
            let hash = root.to_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
            format!("share-{hash:016x}.txt")
        }
    }
}

fn info(tree: &DirTree) -> TreeInfo {
    TreeInfo { scanned: tree.scanned, folders: tree.folders.len() }
}

/// The saved list for `root`, read into memory; null when there is none yet.
#[tauri::command]
pub async fn dirtree_load(app: AppHandle, root: String) -> Result<Option<TreeInfo>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<DirTreeState>();
        let mut slot = state.tree.lock().map_err(|e| e.to_string())?;
        if slot.as_ref().is_none_or(|t| !t.root.eq_ignore_ascii_case(&root)) {
            *slot = DirTree::load(&list_file(&app, &root)?, &root).map(Arc::new);
        }
        Ok(slot.as_deref().map(info))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Reads all folders of `root` and saves the list. `dirtree-progress` events carry the number of
/// folders so far. Null when cancelled (the old list stays).
#[tauri::command]
pub async fn dirtree_scan(app: AppHandle, root: String) -> Result<Option<TreeInfo>, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    if let Some(old) = app.state::<DirTreeState>().cancel.lock().map_err(|e| e.to_string())?.replace(cancel.clone()) {
        old.store(true, Ordering::Relaxed);
    }
    tauri::async_runtime::spawn_blocking(move || {
        let last = Mutex::new(Instant::now());
        let tick = |n: u64| {
            if let Ok(mut at) = last.try_lock() {
                if at.elapsed() >= Duration::from_millis(150) {
                    *at = Instant::now();
                    let _ = app.emit("dirtree-progress", n);
                }
            }
        };
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        let Some(mut tree) = scan(Path::new(&root), now, &cancel, &tick).map_err(|e| format!("{root}: {e}"))? else { return Ok(None) };
        tree.root = root.clone();
        let tree = Arc::new(tree);
        *app.state::<DirTreeState>().tree.lock().map_err(|e| e.to_string())? = Some(tree.clone());
        if let Err(e) = tree.save(&list_file(&app, &root)?) {
            eprintln!("folder list of {root} not saved: {e}"); // it still works until the app closes
        }
        Ok(Some(info(&tree)))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn dirtree_cancel(state: State<'_, DirTreeState>) {
    if let Some(c) = state.cancel.lock().ok().and_then(|mut c| c.take()) {
        c.store(true, Ordering::Relaxed);
    }
}

/// Folders of the loaded list whose name holds `text`.
#[tauri::command]
pub async fn dirtree_find(app: AppHandle, text: String) -> Result<TreeHits, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let tree = app.state::<DirTreeState>().tree.lock().map_err(|e| e.to_string())?.clone();
        let (paths, total) = tree.map_or((Vec::new(), 0), |t| t.find(&text, 500));
        Ok(TreeHits { paths, total })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::file_name;

    #[test]
    fn each_drive_has_its_own_file() {
        assert_eq!(file_name("c:\\"), "C.txt");
        assert_eq!(file_name("D:"), "D.txt");
        let share = file_name("\\\\nas\\Photos\\");
        assert!(share.starts_with("share-") && !share.contains('\\'), "{share}");
        assert_eq!(share, file_name("\\\\NAS\\photos\\"));
    }
}
