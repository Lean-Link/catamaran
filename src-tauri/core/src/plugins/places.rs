//! Folders that a file system plugin (WFX) shows: the same work as ftp/ops.rs, without the
//! connection. Paths have `/` here and `\` for the plugin.

use super::{Host, Next};
use crate::file_ops::{self, check_part, modified_ms, Answer, Conflict, Decision, ErrorKind, Job, OpError, Overwrite};
use crate::ftp::list::Item;
use crate::ftp::ops::{join, local_name, moment, place, Remote};
use crate::oplog::Kind;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::{self, File};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};


/// Asks the user what the plugin wants to know: kind of question, title, text, suggestion.
pub type Ask = Box<dyn FnMut(&Value) -> Option<String> + Send>;

pub struct Place {
    host: Host,
    path: String,
    ask: Ask,
}

/// What is in the folders written to: path -> its items.
type Known = HashMap<String, HashMap<String, Item>>;

fn theirs(path: &str) -> String {
    path.replace('/', "\\")
}

impl Place {
    /// Opens the plugin `path`; also gives the name that it wants to have.
    pub fn open(path: &str, ask: Ask) -> Result<(Self, String), OpError> {
        let (host, info) = Host::open(path)?;
        let name = info["root"].as_str().unwrap_or("").to_string();
        Ok((Self { host, path: path.into(), ask }, name))
    }

    fn call(&mut self, request: Value, cancel: &AtomicBool, percent: &mut dyn FnMut(u64)) -> Result<Value, OpError> {
        if !self.host.alive() {
            self.host = Host::open(&self.path)?.0; // after a cancel or a crash
        }
        let ask = &mut self.ask;
        self.host.call(&request, None, &mut || cancel.load(Ordering::Relaxed), &mut |v| {
            if let Some(q) = v.get("ask") {
                return Next::Answer(ask(q).map_or(Value::Null, Value::String));
            }
            percent(v["percent"].as_u64().unwrap_or(0).min(100));
            Next::On
        })
    }

    pub fn list(&mut self, dir: &str, cancel: &AtomicBool) -> Result<Vec<Item>, OpError> {
        let list = self.call(json!({ "op": "fs_list", "path": theirs(dir) }), cancel, &mut |_| {})?;
        Ok(list
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| Item { name: v["name"].as_str().unwrap_or("").into(), is_dir: v["dir"] == true, link: false, size: v["size"].as_u64().unwrap_or(0), modified: v["ms"].as_i64() })
            .collect())
    }

    pub fn make_folder(&mut self, path: &str) -> Result<(), OpError> {
        self.call(json!({ "op": "fs_mkdir", "path": theirs(path) }), &AtomicBool::new(false), &mut |_| {}).map(|_| ())
    }

    pub fn rename(&mut self, from: &str, to: &str, is_dir: bool) -> Result<(), OpError> {
        self.call(json!({ "op": "fs_rename", "from": theirs(from), "to": theirs(to), "dir": is_dir }), &AtomicBool::new(false), &mut |_| {}).map(|_| ())
    }

    fn remove(&mut self, path: &str, is_dir: bool, job: &mut Job) -> Result<(), OpError> {
        self.call(json!({ "op": "fs_delete", "path": theirs(path), "dir": is_dir }), job.cancel_flag(), &mut |_| {}).map(|_| ())
    }

    fn children(&mut self, item: &Remote, job: &mut Job) -> Option<Vec<Remote>> {
        match self.list(&item.path, job.cancel_flag()) {
            Ok(list) => Some(list.into_iter().map(|f| item.child(f)).collect()),
            Err(e) => {
                note(job, &item.path, &e);
                None
            }
        }
    }

    // ---------- From the plugin ----------

    pub fn download(&mut self, items: &[Remote], dest: &Path, name: Option<&str>, take: bool, job: &mut Job) -> Result<(), OpError> {
        fs::create_dir_all(dest).map_err(|e| OpError::io(dest, &e))?;
        for item in items {
            let own = name.map_or_else(|| local_name(item.name()), |n| check_part(n).map(|()| n.to_string()));
            let whole = match own {
                Ok(own) => self.fetch(item, &dest.join(own), take, job),
                Err(why) => {
                    job.summary.note(format!("{}: {why}", item.path));
                    false
                }
            };
            if !whole {
                job.summary.incomplete.push(item.path.clone());
            }
        }
        Ok(())
    }

    fn fetch(&mut self, item: &Remote, target: &Path, take: bool, job: &mut Job) -> bool {
        if job.cancelled() {
            return false;
        }
        let mut whole = true;
        if item.is_dir {
            let Some(children) = self.children(item, job) else { return false };
            if !target.is_dir() {
                if let Err(e) = fs::create_dir_all(target) {
                    job.summary.fail(target, &e);
                    return false;
                }
                job.summary.dirs += 1;
            }
            for child in children {
                whole &= match local_name(child.name()) {
                    Ok(name) => self.fetch(&child, &target.join(name), take, job),
                    Err(why) => {
                        job.summary.note(format!("{}: {why}", child.path));
                        false
                    }
                };
            }
        } else {
            let Decision::Write(target) = job.resolve(&item.path, item.size, item.modified, target) else { return false };
            let mut part = target.file_name().unwrap_or_default().to_os_string();
            part.push(".catamaran.part");
            let part = target.with_file_name(part);
            let before = job.summary.bytes;
            let shown = Path::new(&item.path).to_path_buf();
            let got = self.call(json!({ "op": "fs_get", "remote": theirs(&item.path), "local": part, "size": item.size }), job.cancel_flag(), &mut |p| {
                job.summary.bytes = before + item.size * p / 100;
                job.tick(&shown);
            });
            job.summary.bytes = before;
            let placed = got.and_then(|_| {
                let place = || {
                    let f = File::options().write(true).open(&part)?;
                    if let Some(ms) = item.modified {
                        let _ = f.set_modified(moment(ms));
                    }
                    let bytes = f.metadata()?.len();
                    drop(f);
                    file_ops::make_writable(&target);
                    fs::rename(&part, &target).map(|()| bytes)
                };
                place().map_err(|e| OpError::io(&target, &e))
            });
            match placed {
                Ok(bytes) => {
                    job.summary.files += 1;
                    job.summary.bytes += bytes;
                    job.log(Kind::Copy, || format!("{} -> {}", item.path, target.display()));
                }
                Err(e) => {
                    let _ = fs::remove_file(&part);
                    note(job, &item.path, &e);
                    return false;
                }
            }
        }
        if take && whole {
            if let Err(e) = self.remove(&item.path, item.is_dir, job) {
                note(job, &item.path, &e);
                return false;
            }
        }
        whole
    }

    /// One file in a temp folder, for F3 and Enter.
    pub fn temp_copy(&mut self, item: &Remote, cancel: &AtomicBool, report: &mut dyn FnMut(&file_ops::Progress)) -> Result<String, OpError> {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (&self.path, &item.path).hash(&mut hasher);
        let dir = crate::archive::temp_root().join(format!("fs-{:016x}", hasher.finish()));
        let name = local_name(item.name()).map_err(|e| OpError::new(ErrorKind::InvalidName, e))?;
        let mut ask = |_: &Conflict| Answer::Cancel;
        let mut job = Job::new(Overwrite::Replace, cancel, report, &mut ask);
        self.download(std::slice::from_ref(item), &dir, Some(&name), false, &mut job)?;
        if job.summary.cancelled {
            return Err(OpError::new(ErrorKind::Other, "Cancelled"));
        }
        match job.summary.errors.pop() {
            Some(e) => Err(OpError::new(ErrorKind::Other, e)),
            None => Ok(dir.join(name).display().to_string()),
        }
    }

    // ---------- To the plugin ----------

    pub fn upload(&mut self, sources: &[String], dir: &str, name: Option<&str>, take: bool, job: &mut Job) -> Result<(), OpError> {
        let mut known = Known::new();
        for source in sources {
            let path = Path::new(source);
            let own = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if !self.send(path, dir, name.unwrap_or(&own), take, &mut known, job) {
                job.summary.incomplete.push(source.clone());
            }
        }
        Ok(())
    }

    fn send(&mut self, source: &Path, dir: &str, name: &str, take: bool, known: &mut Known, job: &mut Job) -> bool {
        if job.cancelled() {
            return false;
        }
        let meta = match fs::symlink_metadata(source) {
            Ok(m) => m,
            Err(e) => {
                job.summary.fail(source, &e);
                return false;
            }
        };
        if meta.is_symlink() {
            job.summary.note(format!("{}: links aren't copied", source.display()));
            return false;
        }
        if !known.contains_key(dir) {
            match self.list(dir, job.cancel_flag()) {
                Ok(list) => known.insert(dir.to_string(), list.into_iter().map(|i| (i.name.clone(), i)).collect()),
                Err(e) => {
                    note(job, dir, &e);
                    return false;
                }
            };
        }
        let there = known.get_mut(dir).expect("just put there");
        let mut whole = true;
        if meta.is_dir() {
            let target = join(dir, name);
            match there.get(name) {
                Some(old) if old.is_dir => {}
                Some(_) => {
                    job.summary.note(format!("{target}: a file with this name already exists"));
                    return false;
                }
                None => {
                    if let Err(e) = self.make_folder(&target) {
                        note(job, &target, &e);
                        return false;
                    }
                    there.insert(name.into(), Item { name: name.into(), is_dir: true, link: false, size: 0, modified: None });
                    job.summary.dirs += 1;
                }
            }
            let children = match fs::read_dir(source) {
                Ok(d) => d,
                Err(e) => {
                    job.summary.fail(source, &e);
                    return false;
                }
            };
            for child in children.flatten() {
                whole &= self.send(&child.path(), &target, &child.file_name().to_string_lossy(), take, known, job);
            }
        } else {
            let from = source.display().to_string();
            let over = there.contains_key(name);
            let Some(name) = place(&from, meta.len(), modified_ms(&meta), dir, name, there, job) else { return false };
            let target = join(dir, &name);
            let before = job.summary.bytes;
            let sent = self.call(json!({ "op": "fs_put", "local": source, "remote": theirs(&target), "over": over }), job.cancel_flag(), &mut |p| {
                job.summary.bytes = before + meta.len() * p / 100;
                job.tick(source);
            });
            job.summary.bytes = before;
            if let Err(e) = sent {
                note(job, &target, &e);
                return false;
            }
            job.summary.files += 1;
            job.summary.bytes += meta.len();
            job.log(Kind::Copy, || format!("{from} -> {target}"));
        }
        if take && whole {
            let done = if meta.is_dir() { fs::remove_dir(source) } else { fs::remove_file(source) };
            if let Err(e) = done {
                job.summary.fail(source, &e);
                return false;
            }
        }
        whole
    }

    pub fn delete(&mut self, items: &[Remote], job: &mut Job) -> Result<(), OpError> {
        for item in items {
            self.clear(item, job);
        }
        Ok(())
    }

    fn clear(&mut self, item: &Remote, job: &mut Job) -> bool {
        if job.cancelled() {
            return false;
        }
        job.tick(Path::new(&item.path));
        if item.is_dir {
            let Some(children) = self.children(item, job) else { return false };
            if !children.iter().fold(true, |all, c| self.clear(c, job) && all) {
                return false;
            }
        }
        match self.remove(&item.path, item.is_dir, job) {
            Ok(()) => {
                *(if item.is_dir { &mut job.summary.dirs } else { &mut job.summary.files }) += 1;
                job.log(Kind::Delete, || item.path.clone());
                true
            }
            Err(e) => {
                note(job, &item.path, &e);
                false
            }
        }
    }
}

fn note(job: &mut Job, what: &str, e: &OpError) {
    if e.message == "Cancelled" {
        job.summary.cancelled = true;
    } else {
        job.summary.note(format!("{what}: {}", e.message));
    }
}

