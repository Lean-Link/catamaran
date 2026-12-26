//! Tauri commands over `catamaran_core::archive`: the window's side of it. The work itself is
//! in the core crate (no Tauri), re-exported here so `catamaran_lib::archive::…` keeps working.
//!
//! `password` is what the window remembers for an archive until the app closes; an error of kind
//! "password" makes it ask for one and try again.

pub use catamaran_core::archive::*;

use crate::file_ops::{self, Answer, Conflict, ErrorKind, Job, OpError, Overwrite, Summary};
use crate::fs_ops;
use crate::journal;
use catamaran_core::oplog::Kind;
use catamaran_core::packers;
use serde::Deserialize;
use std::path::Path;
use tauri::AppHandle;

/// How to pack, from the Pack dialog and Options > Zip packer / 7-Zip packer.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PackOptions {
    level: Option<i64>,
    password: Option<String>,
    volume: Option<u64>,
    solid: bool,
    encrypt_names: bool,
}

impl From<PackOptions> for Options {
    fn from(o: PackOptions) -> Self {
        Self { level: o.level, password: o.password, volume: o.volume, solid: o.solid, encrypt_names: o.encrypt_names }
    }
}

/// Lists one folder level inside `archive`; `inner` is the folder ("" for the top, `a/b` below).
/// `modified` is the local wall-clock time encoded as if it were UTC (zips have no time zone);
/// the UI shows it as is.
#[tauri::command]
pub async fn list_archive(
    archive: String,
    inner: String,
    sort: Option<fs_ops::SortSpec>,
    password: Option<String>,
) -> Result<ArchiveListing, OpError> {
    background(move || read_archive(Path::new(&archive), &inner, sort.unwrap_or_default(), password.as_deref())).await
}

async fn background<T: Send + 'static>(work: impl FnOnce() -> Result<T, OpError> + Send + 'static) -> Result<T, OpError> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| OpError::new(ErrorKind::Other, e.to_string()))?
}

/// Enter / F3 on a file inside an archive: extracts it to a temp folder and returns its path.
#[tauri::command]
pub async fn extract_to_temp(archive: String, inner: String, password: Option<String>) -> Result<String, OpError> {
    background(move || temp_copy(Path::new(&archive), &inner, password.as_deref())).await
}

/// Checks the password of an archive before it is added to, or read in the background.
#[tauri::command]
pub async fn unlock_archive(archive: String, password: Option<String>) -> Result<(), OpError> {
    background(move || unlock(Path::new(&archive), password.as_deref())).await
}

/// Runs `work` and writes one line about it to the log file (Options > Log file).
fn logged(what: &str, work: impl FnOnce(&mut Job) -> Result<(), OpError>, mut job: Job) -> Result<Summary, OpError> {
    if let Err(e) = work(&mut job) {
        if let Some(log) = &mut job.extra.log {
            log.error(&format!("{what}: {}", e.message));
        }
        return Err(e);
    }
    let (files, dirs, bytes, cancelled) = (job.summary.files, job.summary.dirs, job.summary.bytes, job.summary.cancelled);
    if !cancelled {
        job.log(Kind::Archives, || format!("{what}: {files} file(s), {dirs} folder(s), {bytes} bytes"));
    }
    Ok(job.finish())
}

/// Runs an operation that asks nothing: what it replaces, the window asked before.
async fn quiet(app: AppHandle, what: String, work: impl FnOnce(&mut Job) -> Result<(), OpError> + Send + 'static) -> Result<Summary, OpError> {
    file_ops::run_exclusive(app, move |app, state| {
        let mut report = file_ops::emitter(app);
        let mut ask = |_: &Conflict| Answer::Cancel;
        let mut job = Job::new(Overwrite::Replace, &state.cancel, &mut report, &mut ask);
        job.extra = file_ops::extra(app);
        (job.extra.ask_readonly, job.extra.ask_hidden) = (false, false); // nobody would answer
        logged(&what, work, job)
    })
    .await
}

/// Runs an operation that asks about name clashes like a normal copy.
async fn asking(app: AppHandle, what: String, background: bool, overwrite: Overwrite, work: impl FnOnce(&mut Job) -> Result<(), OpError> + Send + 'static) -> Result<Summary, OpError> {
    file_ops::run_in(app, background, move |app, state| {
        let mut report = file_ops::emitter_in(app, background);
        let mut ask = file_ops::asker_in(app, state, background);
        let mut job = Job::new(overwrite, &state.cancel, &mut report, &mut ask);
        job.extra = file_ops::extra(app);
        logged(&what, work, job)
    })
    .await
}

/// F5 out of an archive: extracts `items` (paths inside the archive, files or folders) into
/// `dest_dir`. With `take` (F6) they are then deleted from the archive, if all came out.
#[tauri::command]
pub async fn extract(
    app: AppHandle,
    archive: String,
    items: Vec<String>,
    dest_dir: String,
    overwrite: Overwrite,
    password: Option<String>,
    take: Option<bool>,
    background: Option<bool>,
) -> Result<Summary, OpError> {
    let what = format!("{}: {archive} -> {dest_dir}", if take == Some(true) { "Moved out of" } else { "Unpacked" });
    let handle = app.clone();
    asking(app, what, background.unwrap_or(false), overwrite, move |job| {
        let entry = format!("{} from {}", journal::describe(&items), journal::describe(&[&archive]));
        journal::recorded(&handle, job, journal::Kind::Unpack, entry, &dest_dir, items.len() as u64, |job| {
            let archive = Path::new(&archive);
            if take == Some(true) {
                job.journal.keep_nothing(); // what comes out can't be undone: see below
            }
            extract_items(archive, &items, Path::new(&dest_dir), password.as_deref(), job)?;
            if take == Some(true) && !job.cancelled() {
                if job.summary.problems() > 0 {
                    job.summary.note("Not everything came out: nothing was deleted from the archive".into());
                } else {
                    let files = job.summary.files;
                    delete_entries(archive, &items, password.as_deref(), job)?;
                    job.summary.files = files;
                    // The archive no longer holds them: Undo must not remove the only copy.
                    job.journal.seal("moved out of an archive");
                }
            }
            Ok(())
        })
    })
    .await
}

/// Files > Pack (Alt+F5): packs `sources` (files and folders, with everything inside) into a new
/// archive `dest`, replacing an existing file of that name (the UI asks first). The extension
/// says the format, `.7z` or zip. With `take` the originals are deleted afterwards.
#[tauri::command]
pub async fn pack(app: AppHandle, sources: Vec<String>, dest: String, options: PackOptions, take: Option<bool>) -> Result<Summary, OpError> {
    let handle = app.clone();
    quiet(app, format!("Packed: {dest}"), move |job| {
        let entry = format!("{} into {}", journal::describe(&sources), journal::describe(&[&dest]));
        journal::recorded(&handle, job, journal::Kind::Pack, entry, &journal::folder_of(&dest), sources.len() as u64, |job| {
            let (dest, options) = (Path::new(&dest), options.into());
            if take == Some(true) { pack_and_take(&sources, dest, &options, job) } else { pack_items(&sources, dest, &options, job) }
        })
    })
    .await
}

/// Files > Unpack Specific Files (Alt+F9) on a whole archive: extracts every entry into
/// `dest_dir`, keeping the folders inside, asking about name clashes.
#[tauri::command]
pub async fn unpack(app: AppHandle, archive: String, dest_dir: String, overwrite: Overwrite, password: Option<String>) -> Result<Summary, OpError> {
    let handle = app.clone();
    asking(app, format!("Unpacked: {archive} -> {dest_dir}"), false, overwrite, move |job| {
        journal::recorded(&handle, job, journal::Kind::Unpack, journal::describe(&[&archive]), &dest_dir, 1, |job| {
            unpack_all(Path::new(&archive), Path::new(&dest_dir), password.as_deref(), job)
        })
    })
    .await
}

/// F8 inside an archive: removes `items` (files, or folders with everything inside).
/// The archive is rewritten; the other entries are copied as they are.
#[tauri::command]
pub async fn archive_delete(app: AppHandle, archive: String, items: Vec<String>, password: Option<String>) -> Result<Summary, OpError> {
    quiet(app, format!("Deleted from: {archive}"), move |job| delete_entries(Path::new(&archive), &items, password.as_deref(), job)).await
}

/// F5 / F6 (`take`) into an archive: adds `sources` (files and folders) under the folder `inner`
/// (`""` = the top). Entries of the same name are replaced (the UI asks first).
#[tauri::command]
pub async fn archive_add(
    app: AppHandle,
    archive: String,
    inner: String,
    sources: Vec<String>,
    options: PackOptions,
    take: Option<bool>,
) -> Result<Summary, OpError> {
    quiet(app, format!("Added to: {archive}"), move |job| add_entries(Path::new(&archive), &inner, &sources, &options.into(), take == Some(true), job)).await
}

/// F5 from one archive into another: `password` is that of the source, `options` has the target's.
#[tauri::command]
pub async fn archive_copy(
    app: AppHandle,
    archive: String,
    items: Vec<String>,
    password: Option<String>,
    dest: String,
    inner: String,
    options: PackOptions,
) -> Result<Summary, OpError> {
    quiet(app, format!("Copied: {archive} -> {dest}"), move |job| copy_between(Path::new(&archive), &items, password.as_deref(), Path::new(&dest), &inner, &options.into(), job)).await
}

/// Files > Test Archive(s) (Alt+Shift+F9): reads every entry and checks it against its stored
/// checksum. Problems are listed per entry; nothing is written.
#[tauri::command]
pub async fn test_archive(app: AppHandle, archive: String, password: Option<String>) -> Result<Summary, OpError> {
    quiet(app, format!("Tested: {archive}"), move |job| test_one(Path::new(&archive), password.as_deref(), job)).await
}

/// Packs or unpacks with an external program (Options > Packer), run in `folder`: for packing the
/// folder that `names` are in, for unpacking the target.
#[tauri::command]
pub async fn run_packer(app: AppHandle, command: String, archive: String, names: Vec<String>, folder: String) -> Result<Summary, OpError> {
    quiet(app, format!("Packer: {command} {archive}"), move |job| {
        let other = |m: String| OpError::new(ErrorKind::Other, m);
        let list = std::env::temp_dir().join(format!("catamaran-pack-{}.txt", std::process::id()));
        let args = packers::expand(&command, &archive, &list.display().to_string(), &folder).map_err(other)?;
        std::fs::write(&list, names.iter().map(|n| format!("{n}\r\n")).collect::<String>()).map_err(|e| OpError::io(&list, &e))?;
        job.tick(Path::new(&archive));
        let done = packers::run(&args, Path::new(&folder), job.cancel_flag());
        let _ = std::fs::remove_file(&list);
        if done.map_err(other)? {
            job.summary.files = names.len().max(1) as u64;
        } else {
            job.cancelled();
        }
        Ok(())
    })
    .await
}
