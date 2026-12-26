//! Options > Plugins: the window's side of `catamaran_core::plugins` (docs/plugins-design.md).
//! Folders of file system plugins answer to the same requests as FTP servers (ftp.rs).

use crate::file_ops::{self, ErrorKind, Job, OpError, Overwrite, Summary};
use crate::fs_ops::{self, Entry, SortSpec};
use catamaran_core::ftp::ops::Remote;
use catamaran_core::plugins::places::Place;
use catamaran_core::plugins::{self, Inspected, Plugin};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Default)]
pub struct Places {
    open: Mutex<HashMap<u32, Arc<Mutex<Place>>>>,
    last: AtomicU32,
    /// Where the answer to a plugin's question goes.
    question: Mutex<Option<Sender<Option<String>>>>,
}

impl Places {
    fn get(&self, id: u32) -> Result<Arc<Mutex<Place>>, OpError> {
        self.open.lock().unwrap().get(&id).cloned().ok_or_else(|| OpError::new(ErrorKind::Other, "This plugin is closed"))
    }
}

/// What `catamaran.exe --plugin-host` is; true when it was that and is done.
pub fn host() -> bool {
    if std::env::args().nth(1).as_deref() != Some("--plugin-host") {
        return false;
    }
    #[cfg(windows)]
    plugins::host::main();
    true
}

pub fn setup(app: &AppHandle) {
    if let (Ok(exe), Ok(dir)) = (std::env::current_exe(), crate::settings::config_dir(app)) {
        plugins::set_host(exe, vec!["--plugin-host".into()], &dir.join("plugins.ini"));
    }
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, OpError> + Send + 'static) -> Result<T, OpError> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| OpError::new(ErrorKind::Other, e.to_string()))?
}

/// The switch and the list, at the start and after Options.
#[tauri::command]
pub fn plugins_configure(on: bool, list: Vec<Plugin>) {
    plugins::configure(on, list);
}

/// Looks at a plugin that the user has just chosen. This runs it.
#[tauri::command]
pub async fn plugin_inspect(path: String) -> Result<Inspected, OpError> {
    blocking(move || plugins::inspect(Path::new(&path))).await
}

/// The checksums of the files now; null for one that can't be read.
#[tauri::command]
pub async fn plugin_sums(paths: Vec<String>) -> Result<Vec<Option<String>>, OpError> {
    blocking(move || Ok(paths.iter().map(|p| plugins::sha256(Path::new(p)).ok()).collect())).await
}

#[tauri::command]
pub async fn plugin_settings(path: String) -> Result<(), OpError> {
    blocking(move || plugins::settings_of(&path)).await
}

/// Values for custom columns: one list per path, in the order of `fields` ([index, unit]).
#[tauri::command]
pub async fn plugin_values(plugin: String, paths: Vec<String>, fields: Vec<(i32, i32)>) -> Result<Value, OpError> {
    blocking(move || plugins::values(&plugin, &paths, &fields)).await
}

/// The Lister plugin for a file, or null.
#[tauri::command]
pub fn plugin_viewer_for(path: String) -> Option<String> {
    plugins::viewer_for(Path::new(&path)).map(|p| p.path)
}

#[tauri::command]
pub async fn plugin_show(plugin: String, path: String, title: String) -> Result<(), OpError> {
    blocking(move || plugins::show(&plugin, &path, &title)).await
}

// ---------- File system plugins ----------

#[derive(Serialize)]
pub struct Opened {
    id: u32,
    home: String,
}

/// Opens the plugin `path` as a place in the panels.
#[tauri::command]
pub async fn place_connect(app: AppHandle, path: String) -> Result<Opened, OpError> {
    blocking(move || {
        let asker = app.clone();
        let ask = Box::new(move |q: &Value| {
            let (tx, rx) = channel();
            *asker.state::<Places>().question.lock().unwrap() = Some(tx);
            asker.emit("plugin-ask", q).ok()?;
            rx.recv().ok().flatten()
        });
        let (place, _) = Place::open(&path, ask)?;
        let all = app.state::<Places>();
        let id = all.last.fetch_add(1, Ordering::SeqCst) + 1;
        all.open.lock().unwrap().insert(id, Arc::new(Mutex::new(place)));
        Ok(Opened { id, home: "/".into() })
    })
    .await
}

/// The user's answer to a plugin's question; null: cancelled.
#[tauri::command]
pub fn plugin_answer(app: AppHandle, answer: Option<String>) {
    if let Some(tx) = app.state::<Places>().question.lock().unwrap().take() {
        let _ = tx.send(answer);
    }
}

#[tauri::command]
pub async fn place_disconnect(app: AppHandle, id: u32) -> Result<(), OpError> {
    let place = app.state::<Places>().open.lock().unwrap().remove(&id);
    blocking(move || {
        drop(place);
        Ok(())
    })
    .await
}

async fn on<T: Send + 'static>(app: AppHandle, id: u32, work: impl FnOnce(&mut Place) -> Result<T, OpError> + Send + 'static) -> Result<T, OpError> {
    let place = app.state::<Places>().get(id)?;
    blocking(move || work(&mut place.lock().unwrap())).await
}

#[tauri::command]
pub async fn place_list(app: AppHandle, id: u32, dir: String, sort: Option<SortSpec>) -> Result<Vec<Entry>, OpError> {
    on(app, id, move |p| {
        let mut entries: Vec<Entry> = p.list(&dir, &AtomicBool::new(false))?.into_iter().map(|i| fs_ops::archive_entry(&i.name, i.is_dir, i.size, i.modified)).collect();
        fs_ops::sort_entries(&mut entries, sort.unwrap_or_default());
        Ok(entries)
    })
    .await
}

#[tauri::command]
pub async fn place_make_folder(app: AppHandle, id: u32, path: String) -> Result<(), OpError> {
    on(app, id, move |p| p.make_folder(&path)).await
}

#[tauri::command]
pub async fn place_rename(app: AppHandle, id: u32, from: String, to: String, is_dir: bool) -> Result<(), OpError> {
    on(app, id, move |p| p.rename(&from, &to, is_dir)).await
}

#[tauri::command]
pub async fn place_temp_copy(app: AppHandle, id: u32, item: Remote) -> Result<String, OpError> {
    let place = app.state::<Places>().get(id)?;
    file_ops::run_exclusive(app, move |app, state| {
        let mut report = file_ops::emitter(app);
        place.lock().unwrap().temp_copy(&item, &state.cancel, &mut report)
    })
    .await
}

/// A plugin does one thing at a time, so a job in the background keeps the panel waiting.
async fn job(app: AppHandle, id: u32, background: bool, overwrite: Overwrite, work: impl FnOnce(&mut Place, &mut Job) -> Result<(), OpError> + Send + 'static) -> Result<Summary, OpError> {
    let place = app.state::<Places>().get(id)?;
    file_ops::run_in(app, background, move |app, state| {
        let mut report = file_ops::emitter_in(app, background);
        let mut ask = file_ops::asker_in(app, state, background);
        let mut job = Job::new(overwrite, &state.cancel, &mut report, &mut ask);
        job.extra = file_ops::extra(app);
        work(&mut place.lock().unwrap(), &mut job)?;
        Ok(job.finish())
    })
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn place_download(app: AppHandle, id: u32, items: Vec<Remote>, dest_dir: String, target_name: Option<String>, overwrite: Overwrite, take: bool, background: bool) -> Result<Summary, OpError> {
    job(app, id, background, overwrite, move |p, job| p.download(&items, Path::new(&dest_dir), target_name.as_deref(), take, job)).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn place_upload(app: AppHandle, id: u32, sources: Vec<String>, dir: String, target_name: Option<String>, overwrite: Overwrite, take: bool, background: bool) -> Result<Summary, OpError> {
    job(app, id, background, overwrite, move |p, job| p.upload(&sources, &dir, target_name.as_deref(), take, job)).await
}

#[tauri::command]
pub async fn place_delete(app: AppHandle, id: u32, items: Vec<Remote>) -> Result<Summary, OpError> {
    job(app, id, false, Overwrite::Skip, move |p, job| p.delete(&items, job)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use catamaran_core::plugins::Kind;
    use serde_json::json;

    #[test]
    fn the_windows_list_is_read() {
        let p: Plugin = serde_json::from_value(json!({ "path": "C:\\a.wcx64", "kind": "wcx", "name": "a", "sha256": "00", "extensions": ["dpt"], "pack": true, "fields": [] })).unwrap();
        assert_eq!((p.kind, p.extensions.len(), p.pack), (Kind::Wcx, 1, true));
    }
}
