//! Watches the folder each panel shows and tells the frontend when its contents change,
//! so panels refresh when other programs create, delete or rename files.

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};

/// A burst of changes (an unzip, a build) becomes one refresh once it has been quiet this long.
const QUIET: Duration = Duration::from_millis(300);

struct Slot {
    path: PathBuf,
    _watcher: RecommendedWatcher, // dropping it stops the watch and ends its thread
}

/// One watcher per panel side ("left" / "right").
#[derive(Default)]
pub struct Watchers(Mutex<HashMap<String, Slot>>);

#[derive(Serialize, Clone)]
struct DirChanged {
    side: String,
    path: String,
}

/// Watches `path` for the panel on `side`, replacing what that side watched before. An empty path
/// only ends that (Options > Refresh leaves some drives out).
#[tauri::command]
pub fn watch_dir(app: AppHandle, state: State<'_, Watchers>, side: String, path: String) -> Result<(), String> {
    let mut slots = state.0.lock().map_err(|_| "watcher state is unavailable".to_string())?;
    if slots.get(&side).is_some_and(|s| s.path == Path::new(&path)) {
        return Ok(());
    }
    slots.remove(&side); // stop watching the old folder first
    if path.is_empty() {
        return Ok(());
    }
    let payload = DirChanged { side: side.clone(), path: path.clone() };
    let watcher = spawn_watch(Path::new(&path), move || {
        let _ = app.emit("dir-changed", payload.clone());
    })?;
    slots.insert(side, Slot { path: PathBuf::from(path), _watcher: watcher });
    Ok(())
}

/// Starts a non-recursive watch on `path`; `on_change` runs once per quiet-ended burst of changes.
pub(crate) fn spawn_watch(
    path: &Path,
    on_change: impl Fn() + Send + 'static,
) -> Result<RecommendedWatcher, String> {
    let (tx, rx) = mpsc::channel::<()>();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        // Reads (Access events) don't change the listing.
        if let Ok(event) = res {
            if !matches!(event.kind, EventKind::Access(_)) {
                let _ = tx.send(());
            }
        }
    })
    .map_err(|e| format!("Can't watch {}: {e}", path.display()))?;
    watcher
        .watch(path, RecursiveMode::NonRecursive)
        .map_err(|e| format!("Can't watch {}: {e}", path.display()))?;

    std::thread::spawn(move || {
        // Ends when the watcher (and with it the sender) is dropped.
        while rx.recv().is_ok() {
            loop {
                match rx.recv_timeout(QUIET) {
                    Ok(()) => continue,
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            on_change();
        }
    });
    Ok(watcher)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn reports_a_burst_of_changes_once() {
        let dir = std::env::temp_dir().join(format!("catamaran-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        let watcher = spawn_watch(&dir, move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();

        for i in 0..5 {
            std::fs::write(dir.join(format!("f{i}.txt")), b"x").unwrap();
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while count.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(QUIET * 3);
        assert_eq!(count.load(Ordering::SeqCst), 1, "five quick writes should give one refresh");

        drop(watcher);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_folder_is_an_error() {
        let missing = std::env::temp_dir().join("catamaran-watch-missing-9d2e");
        assert!(spawn_watch(&missing, || {}).is_err());
    }
}
