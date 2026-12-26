//! Tauri commands over `catamaran_core::settings` (the settings file, checked and written in the
//! core crate so the MCP server can use it too), re-exported so `crate::settings::…` keeps working.

pub use catamaran_core::settings::*;

use serde_json::Value;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

pub(crate) fn config_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_config_dir().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn load_settings(app: AppHandle) -> Result<Value, String> {
    read_settings(&config_dir(&app)?).map(Value::Object)
}

#[tauri::command]
pub fn save_settings(app: AppHandle, settings: Value) -> Result<(), String> {
    write_settings(&config_dir(&app)?, &settings)
}

/// For Configuration > Change Settings Files Directly: the file's path (written with the
/// current or default settings first if it doesn't exist yet).
#[tauri::command]
pub fn settings_path(app: AppHandle) -> Result<String, String> {
    let dir = config_dir(&app)?;
    let path = dir.join(FILE_NAME);
    if !path.exists() {
        let current = read_settings(&dir)?;
        write_settings(&dir, &Value::Object(current))?;
    }
    Ok(path.display().to_string())
}

