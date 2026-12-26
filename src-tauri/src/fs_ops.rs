//! Tauri commands over `catamaran_core::fs_ops`: the window's side of it. The work itself is
//! in the core crate (no Tauri), re-exported here so `catamaran_lib::fs_ops::…` keeps working.

pub use catamaran_core::fs_ops::*;

use std::path::Path;
use tauri::Manager;

#[tauri::command]
pub async fn list_dir(path: String, sort: Option<SortSpec>) -> Result<Listing, String> {
    tauri::async_runtime::spawn_blocking(move || read_listing(&path, sort.unwrap_or_default()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn home_dir(app: tauri::AppHandle) -> Result<String, String> {
    app.path()
        .home_dir()
        .map(|p| p.display().to_string())
        .map_err(|e| e.to_string())
}

/// "dir", "file" or "missing": lets F5/F6 tell a target folder from a new name.
#[tauri::command]
pub fn path_kind(path: String) -> &'static str {
    match std::fs::metadata(normalize(&path)) {
        Ok(m) if m.is_dir() => "dir",
        Ok(_) => "file",
        Err(_) => "missing",
    }
}

/// Folders given on the command line (`catamaran <left> [right]`), so the panels can start there.
#[tauri::command]
pub fn start_dirs() -> Vec<String> {
    std::env::args()
        .skip(1)
        .filter(|a| !a.starts_with('-') && Path::new(a).is_dir())
        .take(2)
        .collect()
}

#[tauri::command]
pub async fn list_drives() -> Vec<Drive> {
    tauri::async_runtime::spawn_blocking(drives).await.unwrap_or_default()
}

/// Free and total space of the volume holding `path`. Runs on a blocking thread because an
/// offline network drive can take seconds to answer.
#[tauri::command]
pub async fn drive_space(path: String) -> Result<Space, String> {
    tauri::async_runtime::spawn_blocking(move || space(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

/// Opens a file with its default program.
#[tauri::command]
pub fn open_path(app: tauri::AppHandle, path: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_path(path, None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn dir_size(paths: Vec<String>) -> Result<Occupied, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut total = Occupied::default();
        for p in &paths {
            measure(Path::new(p), &mut total);
        }
        total
    })
    .await
    .map_err(|e| e.to_string())
}

/// Options > Display > Short (8.3) names: full name -> short name, for the entries that have one.
#[tauri::command]
pub async fn short_names(path: String) -> Result<std::collections::HashMap<String, String>, String> {
    tauri::async_runtime::spawn_blocking(move || catamaran_core::shortnames::short_names(std::path::Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}
