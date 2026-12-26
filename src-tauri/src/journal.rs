//! Tauri commands over `catamaran_core::journal`: the window's side of the operation journal.
//! The journal itself (what is written down, Undo) is in the core crate, shared with
//! `catamaran-mcp`.

pub use catamaran_core::journal::*;

use crate::file_ops::{run_exclusive, ErrorKind, Job, OpError};
use tauri::{AppHandle, Emitter};

/// Who the window's entries are from.
pub(crate) const WINDOW: &str = "window";

fn open(app: &AppHandle) -> Option<Journal> {
    crate::settings::config_dir(app).ok().map(|dir| Journal::open(&dir))
}

/// A recorder for an operation the window starts (off when there is no config folder).
pub(crate) fn recorder(app: &AppHandle) -> Recorder {
    open(app).map(|j| j.recorder()).unwrap_or_default()
}

/// Adds what an operation wrote down as one entry and tells the window (`journal-changed`).
pub(crate) fn add(app: &AppHandle, kind: Kind, what: String, place: &str, items: u64, recorder: Recorder, batch: Option<u64>) {
    if recorder.is_empty() {
        return;
    }
    if open(app).and_then(|j| j.add(kind, WINDOW, what, place, items, recorder, batch)).is_some() {
        let _ = app.emit("journal-changed", ());
    }
}

/// `add` for an entry that is somebody else's (a plan an AI client proposed): its id.
pub(crate) fn add_as(app: &AppHandle, who: &str, kind: Kind, what: String, place: &str, items: u64, recorder: Recorder) -> Option<u64> {
    if recorder.is_empty() {
        return None;
    }
    let id = open(app)?.add(kind, who, what, place, items, recorder, None)?;
    let _ = app.emit("journal-changed", ());
    Some(id)
}

/// Runs `work` with a recorder on `job`, then adds what it wrote down as one entry: also when
/// `work` failed or was stopped half way, since what it did until then is done. A `Kind::Tool`
/// operation writes its files itself: there the targets `Job::resolve` handed out are noted.
pub(crate) fn recorded<T>(app: &AppHandle, job: &mut Job, kind: Kind, what: String, place: &str, items: u64, work: impl FnOnce(&mut Job) -> T) -> T {
    job.journal = recorder(app);
    if kind == Kind::Tool {
        job.track_written();
    }
    let out = work(job);
    job.record_written();
    add(app, kind, what, place, items, std::mem::take(&mut job.journal), None);
    out
}

/// The folder an item is in, as text (an entry's "where").
pub(crate) fn folder_of(path: &str) -> String {
    std::path::Path::new(path).parent().map(|p| p.display().to_string()).unwrap_or_default()
}

/// Commands > Journal: the entries, newest first.
#[tauri::command]
pub fn journal_list(app: AppHandle) -> Vec<Info> {
    open(&app).map(|j| j.list()).unwrap_or_default()
}

/// Undoes entry `id`, or without one the newest entry that can still be undone. It runs like
/// an operation of its own: never beside another one from the panels.
#[tauri::command]
pub async fn journal_undo(app: AppHandle, id: Option<u64>) -> Result<UndoReport, OpError> {
    run_exclusive(app, move |app, _state| {
        let other = |text: String| OpError::new(ErrorKind::Other, text);
        let journal = open(app).ok_or_else(|| other("The journal's folder can't be found.".into()))?;
        let id = id.or_else(|| journal.last_undoable()).ok_or_else(|| other("There is nothing to undo.".into()))?;
        let report = journal.undo(id).map_err(other)?;
        let _ = app.emit("journal-changed", ());
        Ok(report)
    })
    .await
}
