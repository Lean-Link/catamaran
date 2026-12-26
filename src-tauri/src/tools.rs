//! Tauri commands over `catamaran_core::tools`: the window's side of it. The work itself is
//! in the core crate (no Tauri), re-exported here so `catamaran_lib::tools::…` keeps working.

pub use catamaran_core::tools::*;

use crate::file_ops::{emitter, run_exclusive, Job, OpError, Overwrite, Summary};
use crate::journal::describe;
use std::path::{Path, PathBuf};
use tauri::AppHandle;

/// Runs a tool that makes new files and adds them to the journal as one entry.
fn tool(app: &AppHandle, job: &mut Job, what: String, place: &str, work: impl FnOnce(&mut Job)) {
    crate::journal::recorded(app, job, crate::journal::Kind::Tool, what, place, 1, work)
}

/// Files > Change Attributes: applies `change` to `paths` (and their contents when recursive).
#[tauri::command]
pub async fn set_attributes(app: AppHandle, paths: Vec<String>, change: AttrChange) -> Result<Summary, OpError> {
    run_exclusive(app, move |app, state| {
        let mut report = emitter(app);
        let mut never = |_: &crate::file_ops::Conflict| crate::file_ops::Answer::Skip;
        let mut job = Job::new(Overwrite::Skip, &state.cancel, &mut report, &mut never);
        for path in &paths {
            if job.cancelled() {
                break;
            }
            change_tree(Path::new(path), &change, &mut job);
        }
        Ok(job.summary)
    })
    .await
}

/// Files > Compare By Content: are `left` and `right` the same, and if text, where they differ.
#[tauri::command]
pub async fn compare_files(left: String, right: String) -> Result<Comparison, String> {
    tauri::async_runtime::spawn_blocking(move || compare_paths(Path::new(&left), Path::new(&right)))
        .await
        .map_err(|e| e.to_string())?
}

/// Files > Create Checksum File(s): hashes the files and writes the checksum file(s), asking
/// before replacing one that exists (unless `overwrite` says otherwise).
#[tauri::command]
pub async fn create_checksums(
    app: AppHandle,
    req: catamaran_core::checksum::CreateChecksums,
    overwrite: Overwrite,
) -> Result<Summary, OpError> {
    run_exclusive(app, move |app, state| {
        let mut report = emitter(app);
        let mut ask = crate::file_ops::asker(app, state);
        let mut job = Job::new(overwrite, &state.cancel, &mut report, &mut ask);
        job.extra = crate::file_ops::extra(app);
        tool(app, &mut job, "Checksum file".into(), "", |job| catamaran_core::checksum::create_checksums(&req, job));
        Ok(job.finish())
    })
    .await
}

/// Files > Verify Checksums: checks the files each checksum file lists.
#[tauri::command]
pub async fn verify_checksums(app: AppHandle, files: Vec<String>) -> Result<catamaran_core::checksum::Verification, OpError> {
    run_exclusive(app, move |app, state| {
        let mut report = emitter(app);
        let mut never = |_: &crate::file_ops::Conflict| crate::file_ops::Answer::Skip;
        let mut job = Job::new(Overwrite::Skip, &state.cancel, &mut report, &mut never);
        Ok(catamaran_core::checksum::verify_checksums(&files, &mut job))
    })
    .await
}

/// Files > Split File: `path` into parts of `part_size` bytes in `dest_dir`, plus a `.crc` file.
#[tauri::command]
pub async fn split_file(app: AppHandle, path: String, dest_dir: String, part_size: u64, overwrite: Overwrite) -> Result<Summary, OpError> {
    run_exclusive(app, move |app, state| {
        let mut report = emitter(app);
        let mut ask = crate::file_ops::asker(app, state);
        let mut job = Job::new(overwrite, &state.cancel, &mut report, &mut ask);
        job.extra = crate::file_ops::extra(app);
        tool(app, &mut job, format!("Split {}", describe(&[&path])), &dest_dir, |job| catamaran_core::split::split_file(Path::new(&path), Path::new(&dest_dir), part_size, job));
        Ok(job.finish())
    })
    .await
}

/// Files > Combine Files: the parts `path` belongs to, joined into `dest_dir` and checked.
#[tauri::command]
pub async fn combine_files(app: AppHandle, path: String, dest_dir: String, overwrite: Overwrite) -> Result<Summary, OpError> {
    run_exclusive(app, move |app, state| {
        let mut report = emitter(app);
        let mut ask = crate::file_ops::asker(app, state);
        let mut job = Job::new(overwrite, &state.cancel, &mut report, &mut ask);
        job.extra = crate::file_ops::extra(app);
        tool(app, &mut job, format!("Combine {}", describe(&[&path])), &dest_dir, |job| catamaran_core::split::combine_files(Path::new(&path), Path::new(&dest_dir), job));
        Ok(job.finish())
    })
    .await
}

/// Files > Encode File: each of `paths` as MIME (Base64), UUE or XXE text in `dest_dir`.
#[tauri::command]
pub async fn encode_files(
    app: AppHandle,
    paths: Vec<String>,
    dest_dir: String,
    format: catamaran_core::codec::Format,
    limit: Option<catamaran_core::codec::Limit>,
    overwrite: Overwrite,
) -> Result<Summary, OpError> {
    run_exclusive(app, move |app, state| {
        let mut report = emitter(app);
        let mut ask = crate::file_ops::asker(app, state);
        let mut job = Job::new(overwrite, &state.cancel, &mut report, &mut ask);
        job.extra = crate::file_ops::extra(app);
        tool(app, &mut job, format!("Encode {}", describe(&paths)), &dest_dir, |job| {
            for path in &paths {
                if job.cancelled() {
                    break;
                }
                catamaran_core::codec::encode_file(Path::new(path), Path::new(&dest_dir), format, limit.unwrap_or_default(), job);
            }
        });
        Ok(job.finish())
    })
    .await
}

/// Files > Decode File: every file encoded in each of `paths` (MIME mail, Base64, UUE, XXE),
/// written to `dest_dir`.
#[tauri::command]
pub async fn decode_files(app: AppHandle, paths: Vec<String>, dest_dir: String, overwrite: Overwrite) -> Result<Summary, OpError> {
    run_exclusive(app, move |app, state| {
        let mut report = emitter(app);
        let mut ask = crate::file_ops::asker(app, state);
        let mut job = Job::new(overwrite, &state.cancel, &mut report, &mut ask);
        job.extra = crate::file_ops::extra(app);
        let what = format!("Decode {}", describe(&paths));
        let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        tool(app, &mut job, what, &dest_dir, |job| catamaran_core::codec::decode_files(&paths, Path::new(&dest_dir), job));
        Ok(job.finish())
    })
    .await
}

/// The clash question of Encode and Decode, Compare: what is in an encoded file, as plain files
/// in a temporary folder.
#[tauri::command]
pub async fn decode_to_temp(path: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || catamaran_core::codec::decode_to_temp(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
        .map(|files| files.iter().map(|f| f.display().to_string()).collect())
}

/// Mark > Save Selection to File.
#[tauri::command]
pub fn save_name_list(path: String, names: Vec<String>) -> Result<(), String> {
    write_names(Path::new(&path), &names).map_err(|e| format!("{path}: {e}"))
}

/// Mark > Load Selection from File.
#[tauri::command]
pub async fn load_name_list(path: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || read_names(Path::new(&path)).map_err(|e| format!("{path}: {e}")))
        .await
        .map_err(|e| e.to_string())?
}
