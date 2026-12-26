//! Tauri command over `catamaran_core::columns`: values for custom columns.

use catamaran_core::columns::{values, Field, Value};
use std::path::Path;

/// For each path, the values of `fields` in their order.
#[tauri::command]
pub async fn column_values(paths: Vec<String>, fields: Vec<Field>) -> Vec<Vec<Value>> {
    tauri::async_runtime::spawn_blocking(move || paths.iter().map(|p| values(Path::new(p), &fields)).collect())
        .await
        .unwrap_or_default()
}
