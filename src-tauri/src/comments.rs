//! Tauri commands over `catamaran_core::comments`: Files > Edit Comment and Show > Comments.

pub use catamaran_core::comments::*;

use std::path::Path;

/// The comments of `dir`'s items as `[name, comment]` pairs (none without a `descript.ion`).
#[tauri::command]
pub async fn read_comments(dir: String) -> Result<Vec<(String, String)>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        Descript::read(Path::new(&dir))
            .map(|d| d.entries())
            .map_err(|e| format!("{}: {e}", Path::new(&dir).join(FILE_NAME).display()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The comments of several folders (result lists, Branch View): only folders that have any.
#[tauri::command]
pub async fn read_comments_of(dirs: Vec<String>) -> Vec<(String, Vec<(String, String)>)> {
    tauri::async_runtime::spawn_blocking(move || of_folders(&dirs)).await.unwrap_or_default()
}

/// Sets the comment of `name` in `dir`; an empty comment removes it.
#[tauri::command]
pub fn set_item_comment(dir: String, name: String, comment: String) -> Result<(), String> {
    catamaran_core::comments::set_comment(Path::new(&dir), &name, &comment)
        .map_err(|e| format!("{}: {e}", Path::new(&dir).join(FILE_NAME).display()))
}
