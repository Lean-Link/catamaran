//! Commands of the review pane (Quick View's review mode, `src/review.js`). All of them only
//! read; the pictures and the differences come from the viewer's and the tools' own commands.

use catamaran_core::review::{self, FolderSummary, PdfInfo, TextHead};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::State;

/// The folder count that is running, so that the next one (the cursor moved on) stops it.
#[derive(Default)]
pub struct ReviewState {
    cancel: Mutex<Arc<AtomicBool>>,
}

impl ReviewState {
    /// Stops the running count and hands out the flag of a new one.
    fn next(&self) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut held) = self.cancel.lock() {
            held.store(true, Ordering::Relaxed);
            *held = flag.clone();
        }
        flag
    }
}

/// Most of a text file the review pane takes, whatever the window asks for.
const MAX_TEXT: usize = 4 * 1024 * 1024;

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| e.to_string())?
}

/// The start of a text file: at most `max_bytes`, ending with a whole line.
#[tauri::command]
pub async fn review_text(path: String, max_bytes: usize) -> Result<TextHead, String> {
    blocking(move || review::text_head(&PathBuf::from(path), max_bytes.min(MAX_TEXT))).await
}

/// A folder's numbers and its `top` biggest items. Gives up after `seconds` and says so; a
/// later call, or `review_cancel`, stops it at once.
#[tauri::command]
pub async fn review_folder(state: State<'_, ReviewState>, path: String, skip_hidden: bool, top: usize, seconds: f64) -> Result<FolderSummary, String> {
    let cancel = state.next();
    let budget = Duration::from_secs_f64(seconds.clamp(0.1, 60.0));
    blocking(move || review::folder_summary(&PathBuf::from(path), skip_hidden, top.clamp(1, 200), budget, &cancel)).await
}

/// The cursor moved on or the pane closed: a running folder count stops.
#[tauri::command]
pub fn review_cancel(state: State<'_, ReviewState>) {
    state.next();
}

/// A PDF's version, page count (when it says so in plain text) and whether it is protected.
#[tauri::command]
pub async fn review_pdf(path: String) -> Result<PdfInfo, String> {
    blocking(move || review::pdf_info(&PathBuf::from(path))).await
}
