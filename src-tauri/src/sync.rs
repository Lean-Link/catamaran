//! Tauri commands over `catamaran_core::sync`: the window's side of it. The work itself is
//! in the core crate (no Tauri), re-exported here so `catamaran_lib::sync::…` keeps working.

pub use catamaran_core::sync::*;

use crate::file_ops::{emitter, run_exclusive, Answer, Conflict, Job, OpError, Overwrite, Summary};
use std::path::Path;

#[tauri::command]
pub async fn sync_scan(left: String, right: String, options: SyncOptions) -> Result<SyncScan, String> {
    tauri::async_runtime::spawn_blocking(move || scan(Path::new(&left), Path::new(&right), &options))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn sync_apply(app: tauri::AppHandle, left: String, right: String, actions: Vec<SyncAction>) -> Result<Summary, OpError> {
    run_exclusive(app, move |app, state| {
        let mut report = emitter(app);
        let mut never = |_: &Conflict| Answer::Overwrite;
        let mut job = Job::new(Overwrite::Replace, &state.cancel, &mut report, &mut never);
        job.extra = crate::file_ops::extra(app);
        (job.extra.ask_readonly, job.extra.ask_hidden) = (false, false); // the dialog showed what is replaced
        let what = format!("Synchronize with {right}");
        crate::journal::recorded(app, &mut job, crate::journal::Kind::Sync, what, &left, actions.len() as u64, |job| {
            apply_actions(Path::new(&left), Path::new(&right), &actions, job);
        });
        Ok(job.finish())
    })
    .await
}
