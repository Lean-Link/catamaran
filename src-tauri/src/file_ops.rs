//! Tauri commands over `catamaran_core::file_ops`: the window's side of it. The work itself is
//! in the core crate (no Tauri), re-exported here so `catamaran_lib::file_ops::…` keeps working.

pub use catamaran_core::file_ops::*;

use catamaran_core::op_extra::Extra;
use crate::journal::Kind as Entry;
use catamaran_core::oplog::Kind;
use std::path::Path;
use tauri::{AppHandle, Emitter, Manager};

// ---------- Glue between the core's operations and the window ----------

/// The second lane, for the Background Transfer Manager: one operation at a time here too, beside
/// one started from the panels. The window sees to it that the two work on different files
/// (lanes.js). Its events are `bg-progress` and `bg-conflict`.
#[derive(Default)]
pub struct BackgroundOps(OpState);

fn lane(app: &AppHandle, background: bool) -> &OpState {
    if background { &app.state::<BackgroundOps>().inner().0 } else { app.state::<OpState>().inner() }
}

/// Builds the `ask` callback for a running operation: emits `op-conflict` and waits for
/// `resolve_conflict`. Cancel (or the window going away) counts as Cancel.
pub(crate) fn asker<'a>(app: &'a AppHandle, state: &'a OpState) -> impl FnMut(&Conflict) -> Answer + 'a {
    asker_in(app, state, false)
}

pub(crate) fn asker_in<'a>(app: &'a AppHandle, state: &'a OpState, background: bool) -> impl FnMut(&Conflict) -> Answer + 'a {
    state.asker(move |conflict| {
        let _ = app.emit(if background { "bg-conflict" } else { "op-conflict" }, conflict);
    })
}

/// Runs `work` on a blocking thread while holding the one-operation-at-a-time lock.
pub(crate) async fn run_exclusive<T: Send + 'static>(
    app: AppHandle,
    work: impl FnOnce(&AppHandle, &OpState) -> Result<T, OpError> + Send + 'static,
) -> Result<T, OpError> {
    run_in(app, false, work).await
}

/// `run_exclusive` in the panels' lane or the background one.
pub(crate) async fn run_in<T: Send + 'static>(
    app: AppHandle,
    background: bool,
    work: impl FnOnce(&AppHandle, &OpState) -> Result<T, OpError> + Send + 'static,
) -> Result<T, OpError> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = lane(&app, background);
        let _guard = state.begin()?;
        work(&app, state)
    })
    .await
    .map_err(|e| OpError::new(ErrorKind::Other, e.to_string()))?
}

/// The progress callback for a running operation: emits `op-progress`.
pub(crate) fn emitter(app: &AppHandle) -> impl FnMut(&Progress) + '_ {
    emitter_in(app, false)
}

pub(crate) fn emitter_in(app: &AppHandle, background: bool) -> impl FnMut(&Progress) + '_ {
    move |p: &Progress| {
        let _ = app.emit(if background { "bg-progress" } else { "op-progress" }, p);
    }
}

/// What Options adds to an operation (core/src/op_extra.rs). A log file that can't be written is
/// told once per operation (`log-problem`); the operation goes on.
pub(crate) fn extra(app: &AppHandle) -> Extra {
    let settings = crate::settings::config_dir(app).and_then(|dir| crate::settings::read_settings(&dir)).unwrap_or_default();
    let (extra, problem) = Extra::from_settings(&settings);
    if let Some(problem) = problem {
        let _ = app.emit("log-problem", problem);
    }
    extra
}

/// A line in the log file for something done outside an operation (a new folder, a rename).
fn log_one(app: &AppHandle, kind: Kind, done: &Result<String, OpError>, text: impl FnOnce(&str) -> String) {
    if let Some(mut log) = extra(app).log {
        match done {
            Ok(name) => log.done(kind, &text(name)),
            Err(e) => log.error(&e.message),
        }
    }
}

// ---------- Commands ----------

/// The user's answer to the clash question shown for `op-conflict` (or `bg-conflict`).
#[tauri::command]
pub fn resolve_conflict(app: AppHandle, answer: Answer, background: Option<bool>) {
    lane(&app, background.unwrap_or(false)).answer(answer);
}

/// Copies or moves `sources` into `dest_dir`. With one source, `target_name` gives the copy a
/// new name (Shift+F5 "copy as", or a new name typed in the F5/F6 target). With `comments`
/// (Options > Operation, on unless sent false) their `descript.ion` comments go along. With
/// `background` it runs in the background lane.
#[tauri::command]
pub async fn transfer(
    app: AppHandle,
    sources: Vec<String>,
    dest_dir: String,
    mode: Mode,
    overwrite: Overwrite,
    target_name: Option<String>,
    comments: Option<bool>,
    background: Option<bool>,
) -> Result<Summary, OpError> {
    let background = background.unwrap_or(false);
    run_in(app, background, move |app, state| {
        let mut report = emitter_in(app, background);
        let mut ask = asker_in(app, state, background);
        let mut job = Job::new(overwrite, &state.cancel, &mut report, &mut ask);
        job.extra = extra(app);
        let kind = if mode == Mode::Move { Entry::Move } else { Entry::Copy };
        let what = crate::journal::describe(&sources);
        crate::journal::recorded(app, &mut job, kind, what, &dest_dir, sources.len() as u64, |job| {
            transfer_items(&sources, Path::new(&dest_dir), mode, target_name.as_deref(), job)
        })?;
        if comments.unwrap_or(true) {
            comments_follow(&sources, Path::new(&dest_dir), mode, target_name.as_deref(), &mut job);
        }
        Ok(job.finish())
    })
    .await
}

/// Deletes `paths`, to the Recycle Bin when `to_trash` is set, otherwise permanently. With
/// `comments` (on unless sent false) the deleted items' comments leave `descript.ion`.
#[tauri::command]
pub async fn delete_entries(app: AppHandle, paths: Vec<String>, to_trash: bool, comments: Option<bool>) -> Result<Summary, OpError> {
    run_exclusive(app, move |app, state| {
        let mut report = emitter(app);
        let mut recorder = crate::journal::recorder(app);
        let mut summary = delete_recorded(&paths, to_trash, &state.cancel, &mut report, extra(app), &mut recorder);
        let place = paths.first().map(|p| crate::journal::folder_of(p)).unwrap_or_default();
        crate::journal::add(app, Entry::Delete, crate::journal::describe(&paths), &place, paths.len() as u64, recorder, None);
        if comments.unwrap_or(true) {
            let gone: Vec<std::path::PathBuf> = paths.iter().map(std::path::PathBuf::from).collect();
            for problem in crate::comments::forget(&gone) {
                summary.note(problem);
            }
        }
        Ok(summary)
    })
    .await
}

/// Shift+F4: creates an empty file `name` in `parent` (an existing file is left as it is, so
/// it simply opens in the editor). Returns the name for the cursor.
#[tauri::command]
pub fn create_file(app: AppHandle, parent: String, name: String) -> Result<String, OpError> {
    let mut recorder = crate::journal::recorder(&app);
    let done = crate::journal::make_file(Path::new(&parent), &name, &mut recorder);
    crate::journal::add(&app, Entry::NewFile, name.trim().to_string(), &parent, 1, recorder, None);
    log_one(&app, Kind::Folders, &done, |_| format!("New file: {}", Path::new(&parent).join(&name).display()));
    done
}

/// Folders among `paths` that contain anything, for the "delete non-empty folder?" question.
#[tauri::command]
pub fn non_empty_dirs(paths: Vec<String>) -> Vec<String> {
    catamaran_core::file_ops::non_empty_dirs(paths)
}

/// Asks the running operation to stop after the current file (also ends a waiting question).
#[tauri::command]
pub fn cancel_op(app: AppHandle, background: Option<bool>) {
    lane(&app, background.unwrap_or(false)).cancel();
}

/// Creates `name` inside `parent`. `name` may contain `\` or `/` to create nested folders.
/// Returns the first path part, so the UI can put the cursor on it.
#[tauri::command]
pub fn create_folder(app: AppHandle, parent: String, name: String) -> Result<String, OpError> {
    let mut recorder = crate::journal::recorder(&app);
    let done = crate::journal::make_folder(Path::new(&parent), &name, &mut recorder);
    crate::journal::add(&app, Entry::NewFolder, name.trim().to_string(), &parent, 1, recorder, None);
    log_one(&app, Kind::Folders, &done, |_| format!("New folder: {}", Path::new(&parent).join(&name).display()));
    done
}

/// Renames the item at `path` to `new_name` (same folder); its comment, if any, goes along
/// (unless `comments` is sent false). A comment that can't be moved doesn't undo the rename.
/// Renames sent with the same `batch` number (Multi-Rename) are one entry in the journal,
/// named `label`.
#[tauri::command]
pub fn rename_entry(app: AppHandle, path: String, new_name: String, comments: Option<bool>, batch: Option<u64>, label: Option<String>) -> Result<String, OpError> {
    let path = Path::new(&path);
    let old_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut recorder = crate::journal::recorder(&app);
    let done = crate::journal::rename_item(path, &new_name, &mut recorder);
    let kind = if batch.is_some() { Entry::MultiRename } else { Entry::Rename };
    let what = match label.filter(|_| batch.is_some()) {
        Some(label) => label,
        None if batch.is_some() => "Multi-Rename".to_string(),
        None => format!("{old_name} -> {}", new_name.trim()),
    };
    crate::journal::add(&app, kind, what, &crate::journal::folder_of(&path.display().to_string()), 1, recorder, batch);
    log_one(&app, Kind::Copy, &done, |name| format!("Renamed: {} -> {name}", path.display()));
    let done = done?;
    if comments.unwrap_or(true) {
        if let Some(dir) = path.parent() {
            if let Err(e) = crate::comments::rename(dir, &old_name, &done) {
                eprintln!("comment not moved with {}: {e}", path.display());
            }
        }
    }
    Ok(done)
}
