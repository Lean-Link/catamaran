//! Tauri commands over `catamaran_core::search`: the window's side of it. The work itself is
//! in the core crate (no Tauri), re-exported here so `catamaran_lib::search::…` keeps working.

pub use catamaran_core::search::*;

use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager, State, WebviewWindow};

/// Each window's running search, by its cancel flag; starting a new one there cancels the old one.
#[derive(Default)]
pub struct SearchState {
    current: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl SearchState {
    pub fn cancel(&self, window: &str) {
        if let Some(c) = self.current.lock().ok().and_then(|slots| slots.get(window).cloned()) {
            c.store(true, Ordering::SeqCst);
        }
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct HitBatch {
    id: u32,
    hits: Vec<Hit>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ProgressEvent {
    id: u32,
    #[serde(flatten)]
    progress: SearchProgress,
}

/// Starts a search; hits arrive as `search-hits` events ({ id, hits }) in batches, progress as
/// `search-progress`, and the summary is the result. `id` tells the events of one search apart.
#[tauri::command]
pub async fn search_start(window: WebviewWindow, state: State<'_, SearchState>, id: u32, spec: SearchSpec) -> Result<SearchSummary, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    let label = window.label().to_string();
    if let Ok(mut slots) = state.current.lock() {
        if let Some(old) = slots.insert(label.clone(), cancel.clone()) {
            old.store(true, Ordering::SeqCst);
        }
    }
    tauri::async_runtime::spawn_blocking(move || {
        let app = window.app_handle().clone();
        let mut batch: Vec<Hit> = Vec::new();
        let mut last_send = Instant::now();
        let send = |batch: &mut Vec<Hit>| {
            if !batch.is_empty() {
                let _ = app.emit_to(&label, "search-hits", HitBatch { id, hits: std::mem::take(batch) });
            }
        };
        let result = {
            let mut on_hit = |hit: Hit| {
                batch.push(hit);
                if batch.len() >= 500 || last_send.elapsed() >= Duration::from_millis(150) {
                    send(&mut batch);
                    last_send = Instant::now();
                }
            };
            let mut on_progress = |p: &SearchProgress| {
                let _ = app.emit_to(&label, "search-progress", ProgressEvent { id, progress: p.clone() });
            };
            search(&spec, &cancel, &mut on_hit, &mut on_progress)
        };
        send(&mut batch);
        result
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn search_cancel(window: WebviewWindow, state: State<'_, SearchState>) {
    state.cancel(window.label());
}

/// Rereads the entries of a result list fed to a panel (after a copy, delete…): the ones
/// still there, with fresh sizes and dates.
#[tauri::command]
pub async fn search_restat(root: String, paths: Vec<String>) -> Vec<Hit> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = PathBuf::from(root);
        paths.iter().filter_map(|p| hit_for(&root, Path::new(p))).collect()
    })
    .await
    .unwrap_or_default()
}
