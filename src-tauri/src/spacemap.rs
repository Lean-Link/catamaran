//! Tauri commands over `catamaran_core::spacemap`: the Space Map pane's side of it. The scanned
//! tree stays here; the window asks for pruned views of it while the scan goes on and after.

pub use catamaran_core::spacemap::*;

use catamaran_core::fs_ops::normalize;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};

/// One scan and its tree. A new scan, or closing the pane, cancels and drops it.
struct Running {
    id: u32,
    cancel: Arc<AtomicBool>,
    map: Arc<Mutex<SpaceMap>>,
}

#[derive(Default)]
pub struct SpaceMapState {
    current: Mutex<Option<Running>>,
}

/// `spacemap-progress`: the running totals, and how many of the top-level folders are read.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Progress {
    id: u32,
    #[serde(flatten)]
    totals: Totals,
    done: usize,
    of: usize,
    finished: bool,
}

/// Scans `path` for the Space Map. The folder's own items can be asked for (`spacemap_view`)
/// as soon as the first `spacemap-progress` event arrives; each top-level folder appears in the
/// views once it is read. The result is the totals; `id` tells the events of one scan apart.
/// `count_hidden` false leaves hidden and system items out, as a panel that hides them does
/// (they are counted in the totals' `hidden`); not given: everything counts.
#[tauri::command]
pub async fn spacemap_scan(app: AppHandle, state: State<'_, SpaceMapState>, id: u32, path: String, count_hidden: Option<bool>) -> Result<Totals, String> {
    let root = normalize(&path);
    let skip_hidden = count_hidden == Some(false);
    let cancel = Arc::new(AtomicBool::new(false));
    let first = root.clone();
    let (map, folders) = tauri::async_runtime::spawn_blocking(move || SpaceMap::shallow_with(&first, skip_hidden))
        .await
        .map_err(|e| e.to_string())??;
    let map = Arc::new(Mutex::new(map));
    if let Ok(mut slot) = state.current.lock() {
        if let Some(old) = slot.replace(Running { id, cancel: cancel.clone(), map: map.clone() }) {
            old.cancel.store(true, Ordering::SeqCst);
        }
    }
    tauri::async_runtime::spawn_blocking(move || {
        let of = folders.len();
        let mut totals = map.lock().map(|m| m.totals.clone()).unwrap_or_default();
        let send = |totals: &Totals, done: usize, finished: bool| {
            let _ = app.emit("spacemap-progress", Progress { id, totals: totals.clone(), done, of, finished });
        };
        send(&totals, 0, false);
        for (done, name) in folders.iter().enumerate() {
            let mut last = Instant::now();
            let children = scan_folder_with(&root.join(name), skip_hidden, &cancel, &mut totals, &mut |t| {
                if last.elapsed() >= Duration::from_millis(200) {
                    send(t, done, false);
                    last = Instant::now();
                }
            });
            // A half-read folder would show as smaller than it is: leave it out.
            if cancel.load(Ordering::SeqCst) {
                break;
            }
            if let Ok(mut m) = map.lock() {
                m.fill(name, children);
                m.totals = totals.clone();
            }
            send(&totals, done + 1, false);
        }
        let finished = !cancel.load(Ordering::SeqCst);
        if let Ok(mut m) = map.lock() {
            m.finished = finished;
        }
        send(&totals, of, finished);
        totals
    })
    .await
    .map_err(|e| e.to_string())
}

/// The folder at `path` (names below the scanned folder) of scan `id`, pruned for drawing:
/// items of at least `min_share` of its size, at most `max_nodes` of them.
#[tauri::command]
pub fn spacemap_view(state: State<'_, SpaceMapState>, id: u32, path: Vec<String>, min_share: f64, max_nodes: usize) -> Result<View, String> {
    let slot = state.current.lock().map_err(|e| e.to_string())?;
    let running = slot.as_ref().filter(|r| r.id == id).ok_or("This Space Map scan is gone: scan the folder again.")?;
    let map = running.map.lock().map_err(|e| e.to_string())?;
    map.view(&path, min_share, max_nodes).ok_or_else(|| format!("{}: not a folder of this map", path.join("\\")))
}

/// Rereads the folder at `path` of scan `id` after something changed there (a delete, copy
/// or move, or another program). True: the map changed, ask for the view again. A scan that
/// is still running, or was stopped, is left alone.
#[tauri::command]
pub async fn spacemap_refresh(state: State<'_, SpaceMapState>, id: u32, path: Vec<String>) -> Result<bool, String> {
    let (map, cancel) = {
        let slot = state.current.lock().map_err(|e| e.to_string())?;
        let running = slot.as_ref().filter(|r| r.id == id).ok_or("This Space Map scan is gone: scan the folder again.")?;
        (running.map.clone(), running.cancel.clone())
    };
    tauri::async_runtime::spawn_blocking(move || match map.lock() {
        Ok(mut m) => m.finished && m.refresh(&path, &cancel),
        Err(_) => false,
    })
    .await
    .map_err(|e| e.to_string())
}

/// Stops the scan and frees its tree (the pane was closed).
#[tauri::command]
pub fn spacemap_close(state: State<'_, SpaceMapState>) {
    if let Ok(mut slot) = state.current.lock() {
        if let Some(old) = slot.take() {
            old.cancel.store(true, Ordering::SeqCst);
        }
    }
}
