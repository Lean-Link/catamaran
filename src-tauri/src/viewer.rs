//! Tauri commands over `catamaran_core::viewer`: the window's side of it. The work itself is
//! in the core crate (no Tauri), re-exported here so `catamaran_lib::viewer::…` keeps working.

pub use catamaran_core::viewer::*;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

/// Answers a `dpimg` request (see `image_reply`) as an HTTP response. Blocking: run it on a
/// worker thread.
pub fn serve_image(grants: &ImageGrants, uri_path: &str) -> tauri::http::Response<Vec<u8>> {
    let reply = image_reply(grants, uri_path);
    tauri::http::Response::builder()
        .status(reply.status)
        .header("Content-Type", reply.mime)
        .header("Cache-Control", "no-store")
        .body(reply.body)
        .expect("valid response")
}

/// F3: size, kind and encoding of the file (reads its first 8 KB).
#[tauri::command]
pub async fn view_open(path: String) -> Result<FileView, String> {
    blocking(move || route_path(&path)).await
}

/// Text mode: `count` lines from `offset`, highlighting `mark_start..+mark_len` if given.
#[tauri::command]
pub async fn view_lines(
    path: String,
    offset: u64,
    count: usize,
    encoding: Option<Enc>,
    mark_start: Option<u64>,
    mark_len: Option<u64>,
) -> Result<Lines, String> {
    blocking(move || {
        let (mut file, size) = open(&path)?;
        let mark = mark_start.map(|m| (m, mark_len.unwrap_or(0)));
        lines_from(&mut file, size, offset, count.min(500), encoding.unwrap_or_default(), mark)
            .map_err(|e| e.to_string())
    })
    .await
}

/// Text mode: the line start `count` lines before `offset` (Up, PgUp, End), or with `count` 0
/// the start of the line holding `offset` (a scroll-bar position).
#[tauri::command]
pub async fn view_back(
    path: String,
    offset: u64,
    count: usize,
    floor: u64,
    encoding: Option<Enc>,
) -> Result<u64, String> {
    blocking(move || {
        let (mut file, size) = open(&path)?;
        let enc = encoding.unwrap_or_default();
        let r = if count == 0 {
            line_start_at(&mut file, size, offset, floor, enc)
        } else {
            back_lines(&mut file, size, offset, count.min(500), floor, enc)
        };
        r.map_err(|e| e.to_string())
    })
    .await
}

/// Text mode: a window of lines around a byte offset or (indexed files) a line number; see
/// `window`. Files up to INDEX_LIMIT are indexed on first use, so line numbers are exact.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn view_window(
    path: String,
    offset: Option<u64>,
    line: Option<u64>,
    before: usize,
    after: usize,
    floor: u64,
    encoding: Option<Enc>,
    mark_start: Option<u64>,
    mark_len: Option<u64>,
    indexes: tauri::State<'_, LineIndexes>,
) -> Result<Window, String> {
    let indexes = indexes.inner().clone();
    blocking(move || {
        let (mut file, size) = open(&path)?;
        let enc = encoding.unwrap_or_default();
        let index = indexes.get(&path, &mut file, size, floor, enc).map_err(|e| e.to_string())?;
        let anchor = match (line, index.is_some()) {
            (Some(l), true) => Anchor::Line(l),
            _ => Anchor::Offset(offset.unwrap_or(floor)),
        };
        let mark = mark_start.map(|m| (m, mark_len.unwrap_or(0)));
        window(&mut file, size, floor, enc, anchor, before, after, index.as_deref(), mark).map_err(|e| e.to_string())
    })
    .await
}

/// Binary and hex modes: `count` rows of `width` bytes from row `row`, as binary.
#[tauri::command]
pub async fn view_rows(path: String, row: u64, count: u64, width: u64) -> Result<tauri::ipc::Response, String> {
    blocking(move || {
        let (mut file, size) = open(&path)?;
        let bytes = read_rows(&mut file, size, row, count, width.max(1)).map_err(|e| e.to_string())?;
        Ok(tauri::ipc::Response::new(bytes))
    })
    .await
}

/// Binary and hex modes: raw bytes at `offset`, sent as binary (no JSON number arrays).
#[tauri::command]
pub async fn view_bytes(path: String, offset: u64, len: usize) -> Result<tauri::ipc::Response, String> {
    blocking(move || {
        let (mut file, _) = open(&path)?;
        let bytes = read_at(&mut file, offset, len).map_err(|e| e.to_string())?;
        Ok(tauri::ipc::Response::new(bytes))
    })
    .await
}

/// Each window's running search in a file, by its cancel flag; a new one there ends the old one.
#[derive(Default)]
pub struct Finds(Mutex<HashMap<String, Arc<AtomicBool>>>);

impl Finds {
    /// Ends the window's search and, for a new one, gives back its flag.
    fn replace(&self, window: &str) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        if let Some(old) = self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(window.to_string(), flag.clone()) {
            old.store(true, Ordering::Relaxed);
        }
        flag
    }
}

/// Esc while a search runs.
#[tauri::command]
pub fn view_find_cancel(window: tauri::WebviewWindow, finds: tauri::State<'_, Finds>) {
    finds.replace(window.label());
}

/// Ctrl+C: the text between two places of the Lister (a byte offset and a column in UTF-16 units).
#[tauri::command]
pub async fn view_text(path: String, from: (u64, usize), to: (u64, usize), encoding: Option<Enc>) -> Result<String, String> {
    blocking(move || {
        let (mut file, size) = open(&path)?;
        copy::text_between(&mut file, size, from, to, encoding.unwrap_or_default())
            .map_err(|e| e.to_string())?
            .map_err(|n| format!("The selection is too large to copy ({} MB; at most {} MB)", n >> 20, copy::MAX_COPY >> 20))
    })
    .await
}

/// Ctrl+F / F7, then F3 / Shift+F3: the next (or previous) match of `needle` from `from`.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn view_find(
    window: tauri::WebviewWindow,
    finds: tauri::State<'_, Finds>,
    path: String,
    from: u64,
    needle: String,
    ignore_case: bool,
    backwards: bool,
    encoding: Option<Enc>,
) -> Result<Option<u64>, String> {
    let cancel = finds.replace(window.label());
    blocking(move || {
        let (mut file, size) = open(&path)?;
        let bytes = encoding.unwrap_or_default().encode(&needle);
        find_until(&mut file, size, from, &bytes, ignore_case, backwards, &cancel).map_err(|e| e.to_string())
    })
    .await
}

/// Image mode: checks that the file is an image the viewer can show and not over the size
/// limit, and returns the URL to load it from. Reads only the file's first bytes.
#[tauri::command]
pub async fn view_image_url(path: String, grants: tauri::State<'_, ImageGrants>) -> Result<String, String> {
    let checked = path.clone();
    let view = blocking(move || route_path(&checked)).await?;
    let Some(mime) = view.mime.filter(|_| view.kind == "image") else {
        return Err("Not an image this viewer can show (PNG, JPEG, GIF, WebP, BMP, ICO or SVG).".into());
    };
    if view.size > MAX_IMAGE {
        return Err(format!("The image is too large to preview ({} MB)", view.size >> 20));
    }
    Ok(image_url(&grants.grant(&path, mime)))
}

/// Mode 5 (HTML): the URL that the page's own pictures and style sheets are loaded from. Nothing
/// else of its folder is served, and the page itself is shown without scripts (htmlview.js).
#[tauri::command]
pub fn view_page_url(path: String, grants: tauri::State<'_, ImageGrants>) -> String {
    let folder = std::path::Path::new(&path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    format!("{}/", image_url(&grants.grant_folder(&folder)))
}

/// The 256 characters of the Windows or the DOS charset, for the binary and hex columns.
#[tauri::command]
pub fn view_charset(dos: bool) -> String {
    charset::table(dos)
}
