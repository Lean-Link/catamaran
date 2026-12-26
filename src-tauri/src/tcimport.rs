//! Configuration > Import from Total Commander (`src/tcimportdialog.js`): reading the one
//! file the user picked. Read-only; what is taken from it is decided in the window.

use catamaran_core::tcimport::{self, Found};
use std::path::PathBuf;

/// What the Total Commander settings file or button bar file at `path` holds.
#[tauri::command]
pub async fn tc_import_read(path: String) -> Result<Found, String> {
    let path = path.trim().trim_matches('"').to_string();
    if path.is_empty() {
        return Err("Type the file's path or pick it with Browse first.".into());
    }
    tauri::async_runtime::spawn_blocking(move || tcimport::read(&PathBuf::from(path))).await.map_err(|e| e.to_string())?
}

/// Where Total Commander keeps its settings file unless told otherwise, as a text for the
/// dialog. Nothing is looked up on disk: the place may not exist.
#[tauri::command]
pub fn tc_import_usual() -> String {
    match std::env::var("APPDATA") {
        Ok(dir) if !dir.is_empty() => format!("{dir}\\GHISLER\\wincmd.ini"),
        _ => String::new(),
    }
}
