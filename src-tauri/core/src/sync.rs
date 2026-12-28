//! Commands > Synchronize Dirs: compares two folder trees, then copies (or deletes) the items the
//! user picked so both sides match.
//!
//! The scan pairs names case-insensitively. A file on both sides is "equal" when the sizes match
//! and the dates are within two seconds (FAT keeps 2-second times), or, with "by content", when
//! the bytes match. A folder on one side only is one row (copied as a whole); folders on both
//! sides are entered when "subfolders" is on.

use crate::file_ops::{copy_any, Answer, Conflict, Job, Overwrite, Progress, Summary};
use crate::search::Mask;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// Dates closer than this count as the same (FAT, network shares).
const DATE_SLACK_MS: i64 = 2000;
/// At most this many rows are sent to the window.
const ROW_LIMIT: usize = 100_000;

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SyncOptions {
    /// Enter folders found on both sides.
    pub subdirs: bool,
    /// Files with the same size but other dates: compare the bytes before calling them different.
    pub by_content: bool,
    /// Compare sizes (and content) only, not dates.
    pub ignore_date: bool,
    /// File masks (`*.txt;*.md | *.bak`); empty = all files.
    pub mask: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Side {
    pub size: u64,
    pub modified: Option<i64>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncRow {
    /// Path below the two roots, with `\` between parts.
    pub rel: String,
    pub is_dir: bool,
    pub left: Option<Side>,
    pub right: Option<Side>,
    /// "equal", "leftNewer", "rightNewer", "differ" (same date, other content or size),
    /// "leftOnly", "rightOnly".
    pub status: &'static str,
    /// Suggested action: "toRight", "toLeft" or "none".
    pub action: &'static str,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct SyncScan {
    pub rows: Vec<SyncRow>,
    pub truncated: bool,
    /// Folders that couldn't be read.
    pub errors: Vec<String>,
}

pub fn scan(left: &Path, right: &Path, options: &SyncOptions) -> Result<SyncScan, String> {
    for root in [left, right] {
        if !root.is_dir() {
            return Err(format!("{} is not a folder", root.display()));
        }
    }
    let mask = Mask::parse(if options.mask.trim().is_empty() { "*" } else { &options.mask });
    let mut out = SyncScan::default();
    walk(left, right, "", options, &mask, &mut out);
    Ok(out)
}

struct Entry {
    name: String,
    is_dir: bool,
    size: u64,
    modified: Option<i64>,
}

fn list(dir: &Path, errors: &mut Vec<String>) -> BTreeMap<String, Entry> {
    let mut map = BTreeMap::new();
    match fs::read_dir(dir) {
        Ok(entries) => {
            for e in entries.flatten() {
                let Ok(meta) = e.metadata() else { continue };
                let name = e.file_name().to_string_lossy().into_owned();
                map.insert(
                    name.to_lowercase(),
                    Entry { name, is_dir: meta.is_dir(), size: if meta.is_dir() { 0 } else { meta.len() }, modified: crate::file_ops::modified_ms(&meta) },
                );
            }
        }
        Err(e) => errors.push(format!("{}: {e}", dir.display())),
    }
    map
}

/// A row's path below the compared folders, with this system's separator: `apply_actions` joins
/// it to both folders as it is.
fn join_rel(rel: &str, name: &str) -> String {
    if rel.is_empty() {
        name.to_string()
    } else {
        format!("{rel}{}{name}", std::path::MAIN_SEPARATOR)
    }
}

fn walk(left: &Path, right: &Path, rel: &str, options: &SyncOptions, mask: &Mask, out: &mut SyncScan) {
    let l = list(left, &mut out.errors);
    let r = list(right, &mut out.errors);
    let mut keys: Vec<&String> = l.keys().chain(r.keys()).collect();
    keys.sort();
    keys.dedup();
    let mut subdirs = Vec::new();
    for key in keys {
        let (le, re) = (l.get(key), r.get(key));
        let name = le.or(re).map(|e| e.name.as_str()).unwrap_or(key);
        let row_rel = join_rel(rel, name);
        let side = |e: &Entry| Side { size: e.size, modified: e.modified };
        match (le, re) {
            (Some(a), Some(b)) if a.is_dir && b.is_dir => {
                if options.subdirs && !mask.skips_dir(name) {
                    subdirs.push((a.name.clone(), b.name.clone(), row_rel));
                }
            }
            (Some(a), Some(b)) if a.is_dir != b.is_dir => {
                // A file on one side, a folder of the same name on the other: shown, never copied.
                push(out, SyncRow { rel: row_rel, is_dir: a.is_dir, left: Some(side(a)), right: Some(side(b)), status: "differ", action: "none" });
            }
            (Some(a), Some(b)) => {
                if !mask.matches(name) {
                    continue;
                }
                let status = compare(a, b, &left.join(&a.name), &right.join(&b.name), options);
                let action = match status {
                    "leftNewer" => "toRight",
                    "rightNewer" => "toLeft",
                    _ => "none",
                };
                push(out, SyncRow { rel: row_rel, is_dir: false, left: Some(side(a)), right: Some(side(b)), status, action });
            }
            (Some(a), None) => {
                if a.is_dir && mask.skips_dir(name) || !a.is_dir && !mask.matches(name) {
                    continue;
                }
                push(out, SyncRow { rel: row_rel, is_dir: a.is_dir, left: Some(side(a)), right: None, status: "leftOnly", action: "toRight" });
            }
            (None, Some(b)) => {
                if b.is_dir && mask.skips_dir(name) || !b.is_dir && !mask.matches(name) {
                    continue;
                }
                push(out, SyncRow { rel: row_rel, is_dir: b.is_dir, left: None, right: Some(side(b)), status: "rightOnly", action: "toLeft" });
            }
            (None, None) => {}
        }
    }
    for (ln, rn, sub_rel) in subdirs {
        if out.truncated {
            return;
        }
        walk(&left.join(ln), &right.join(rn), &sub_rel, options, mask, out);
    }
}

fn push(out: &mut SyncScan, row: SyncRow) {
    if out.rows.len() < ROW_LIMIT {
        out.rows.push(row);
    } else {
        out.truncated = true;
    }
}

fn compare(a: &Entry, b: &Entry, pa: &Path, pb: &Path, options: &SyncOptions) -> &'static str {
    let dt = match (a.modified, b.modified) {
        (Some(x), Some(y)) => x - y,
        _ => 0,
    };
    let same_date = options.ignore_date || dt.abs() <= DATE_SLACK_MS;
    if a.size == b.size && same_date && !options.by_content {
        return "equal";
    }
    if a.size == b.size && options.by_content && same_bytes(pa, pb) {
        return "equal";
    }
    if same_date {
        return "differ";
    }
    if dt > 0 {
        "leftNewer"
    } else {
        "rightNewer"
    }
}

fn same_bytes(a: &Path, b: &Path) -> bool {
    let (Ok(mut fa), Ok(mut fb)) = (fs::File::open(a), fs::File::open(b)) else { return false };
    let (mut ba, mut bb) = (vec![0u8; 1 << 16], vec![0u8; 1 << 16]);
    loop {
        let (Ok(na), Ok(nb)) = (read_full(&mut fa, &mut ba), read_full(&mut fb, &mut bb)) else { return false };
        if na != nb || ba[..na] != bb[..nb] {
            return false;
        }
        if na == 0 {
            return true;
        }
    }
}

fn read_full(f: &mut fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

// ---------- Applying ----------

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SyncAction {
    pub rel: String,
    /// "toRight", "toLeft", "deleteLeft" or "deleteRight" (deletes go to the Recycle Bin).
    pub action: String,
}

/// `sync_apply` without the window (tests).
pub fn apply_with(left: &Path, right: &Path, actions: &[SyncAction]) -> Summary {
    let cancel = AtomicBool::new(false);
    let mut report = |_: &Progress| {};
    let mut never = |_: &Conflict| Answer::Overwrite;
    let mut job = Job::new(Overwrite::Replace, &cancel, &mut report, &mut never);
    apply_actions(left, right, actions, &mut job);
    job.summary
}

pub fn apply_actions(left: &Path, right: &Path, actions: &[SyncAction], job: &mut Job) {
    for a in actions {
        if job.cancelled() {
            break;
        }
        // Only plain names below the two folders: no `..`, no root, no drive (`C:x` would
        // replace the folder in Path::join).
        if a.rel.split(['\\', '/']).any(|part| part.is_empty() || part == "." || part == ".." || part.contains(':')) {
            job.summary.note(format!("{}: not a path below the compared folders", a.rel));
            continue;
        }
        let (l, r) = (left.join(&a.rel), right.join(&a.rel));
        match a.action.as_str() {
            "toRight" => copy_over(&l, &r, job),
            "toLeft" => copy_over(&r, &l, job),
            "deleteLeft" => delete(&l, job),
            "deleteRight" => delete(&r, job),
            other => job.summary.note(format!("{}: unknown action {other}", a.rel)),
        }
    }
}

fn copy_over(src: &Path, target: &Path, job: &mut Job) {
    if let Some(parent) = target.parent() {
        if let Err(e) = job.journal.make_dirs(parent) {
            return job.summary.fail(parent, &e);
        }
    }
    copy_any(src, target, job, true, false);
}

fn delete(path: &Path, job: &mut Job) {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) => return job.summary.fail(path, &e),
    };
    job.tick(path);
    let gone = crate::op_extra::to_trash(path);
    if gone.is_ok() {
        job.journal.trashed(path, meta.is_dir());
    }
    match gone {
        Ok(()) if meta.is_dir() => job.summary.dirs += 1,
        Ok(()) => job.summary.files += 1,
        Err(e) => job.summary.note(format!("{}: {e}", path.display())),
    }
}
