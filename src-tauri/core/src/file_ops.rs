//! Copy, move, delete, rename and new-folder operations.
//!
//! Each operation runs on a blocking thread so the window stays responsive. A problem with one
//! item (locked file, access denied, name clash…) is recorded in the summary and the rest of the
//! items are still processed; only problems that make the whole request meaningless (target
//! folder missing, source and target the same) fail the call.

use crate::journal::{Recorder, Replaced};
use crate::op_extra::{self, Extra};
use crate::oplog::Kind;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

// ---------- Errors ----------

#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ErrorKind {
    Busy,
    NotFound,
    Denied,
    Exists,
    InUse,
    SameFolder,
    InvalidName,
    /// An archive or a server needs a password, or got a wrong one.
    Password,
    /// A server's certificate isn't trusted; the message is its fingerprint and, on a new line, why.
    Certificate,
    Other,
}

/// Error returned to the frontend as `{ kind, message }`.
#[derive(Serialize, Debug)]
pub struct OpError {
    pub kind: ErrorKind,
    pub message: String,
}

impl OpError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }

    pub fn io(path: &Path, e: &io::Error) -> Self {
        Self::new(kind_of(e), format!("{}: {}", path.display(), describe(e)))
    }
}

fn kind_of(e: &io::Error) -> ErrorKind {
    // ERROR_SHARING_VIOLATION (32) / ERROR_LOCK_VIOLATION (33): another program holds the file.
    if cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33)) {
        return ErrorKind::InUse;
    }
    match e.kind() {
        io::ErrorKind::NotFound => ErrorKind::NotFound,
        io::ErrorKind::PermissionDenied => ErrorKind::Denied,
        io::ErrorKind::AlreadyExists => ErrorKind::Exists,
        _ => ErrorKind::Other,
    }
}

/// Short, readable reason for an I/O error.
pub fn describe(e: &io::Error) -> String {
    match kind_of(e) {
        ErrorKind::NotFound => "not found".into(),
        ErrorKind::Denied => "access denied".into(),
        ErrorKind::Exists => "already exists".into(),
        ErrorKind::InUse => "in use by another program".into(),
        _ => e.to_string(),
    }
}

/// Moving across drives can't be a rename; those moves fall back to copy + delete.
pub(crate) fn is_cross_device(e: &io::Error) -> bool {
    // ERROR_NOT_SAME_DEVICE (17) on Windows, EXDEV (18) on Unix.
    matches!(e.raw_os_error(), Some(17) if cfg!(windows)) || matches!(e.raw_os_error(), Some(18) if cfg!(unix))
}

// ---------- Results and progress ----------

const MAX_ERRORS: usize = 50;

/// What an operation did. Shown to the user when it finishes.
#[derive(Serialize, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    /// Items left alone: existing targets kept, linked folders not followed.
    pub skipped: u64,
    pub errors: Vec<String>,
    /// Errors beyond the first `MAX_ERRORS`.
    pub more_errors: u64,
    pub cancelled: bool,
    /// Top-level sources (as given) that weren't done completely: skipped, failed in part, or not
    /// reached before a cancel. The UI keeps these marked and unmarks the rest.
    pub incomplete: Vec<String>,
}

impl Summary {
    pub fn note(&mut self, message: String) {
        if self.errors.len() < MAX_ERRORS {
            self.errors.push(message);
        } else {
            self.more_errors += 1;
        }
    }

    pub fn fail(&mut self, path: &Path, e: &io::Error) {
        self.note(format!("{}: {}", path.display(), describe(e)));
    }

    pub fn problems(&self) -> u64 {
        self.errors.len() as u64 + self.more_errors + self.skipped
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub files: u64,
    pub bytes: u64,
    pub current: String,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Copy,
    Move,
}

/// What to do when a file with the same name already exists in the target.
#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Overwrite {
    /// Ask for each clash (the default from the UI).
    Ask,
    Skip,
    Replace,
    /// Replace only when the existing file is older than the one being copied.
    Older,
    /// Write under the first free "name (2).ext", "name (3).ext"… (Decode's auto-rename).
    Rename,
}

/// The first "stem (n).ext" (n ≥ 2) next to `target` that doesn't exist yet.
pub fn free_name(target: &Path) -> PathBuf {
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // As the Rename suggestion in the UI: the number goes before the extension, not into ".profile".
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name.as_str(), ""),
    };
    (2u32..)
        .map(|n| target.with_file_name(format!("{stem} ({n}){ext}")))
        .find(|p| fs::symlink_metadata(p).is_err())
        .expect("a free name")
}

/// One name clash, sent to the UI as `op-conflict` so it can ask the user.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Conflict {
    pub source: String,
    pub target: String,
    pub source_size: u64,
    pub source_modified: Option<i64>,
    pub target_size: u64,
    pub target_modified: Option<i64>,
    /// Why the existing file is protected ("read-only"), when Options wants that asked.
    pub protected: Option<&'static str>,
    /// Whether the replaced file would be kept for Undo (Options > Journal); false: replacing
    /// it can't be undone.
    pub kept: bool,
}

/// The user's answer to a clash. The `…All` answers apply to the rest of the operation.
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Answer {
    Overwrite,
    OverwriteAll,
    Skip,
    SkipAll,
    OverwriteOlderAll,
    /// Write the new file under this name instead (same folder).
    Rename { name: String },
    Cancel,
}

/// Where a file should go after clash handling.
pub enum Decision {
    Write(PathBuf),
    Skip,
}

/// Milliseconds since the Unix epoch, as the UI shows dates.
pub fn modified_ms(meta: &fs::Metadata) -> Option<i64> {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
}

/// State shared by the steps of one operation.
pub struct Job<'a> {
    overwrite: Overwrite,
    cancel: &'a AtomicBool,
    report: &'a mut dyn FnMut(&Progress),
    ask: &'a mut dyn FnMut(&Conflict) -> Answer,
    last_report: Instant,
    pub summary: Summary,
    /// Targets that got another name in the clash question (Rename): (asked for, written to).
    pub renamed: Vec<(PathBuf, PathBuf)>,
    /// What Options adds: verifying, folder dates, questions about protected files, the log.
    pub extra: Extra,
    /// Writes down what the operation does, for the journal and its Undo (journal.rs). Off
    /// unless the caller puts a recorder of a journal here.
    pub journal: Recorder,
    /// With `track_written`: every target `resolve` said to write, and what was there before
    /// (size and date), for operations that write their files themselves.
    written: Option<Vec<(PathBuf, Option<(u64, Option<i64>)>)>>,
}

impl<'a> Job<'a> {
    pub fn new(
        overwrite: Overwrite,
        cancel: &'a AtomicBool,
        report: &'a mut dyn FnMut(&Progress),
        ask: &'a mut dyn FnMut(&Conflict) -> Answer,
    ) -> Self {
        Self { overwrite, cancel, report, ask, last_report: Instant::now(), summary: Summary::default(), renamed: Vec::new(), extra: Extra::default(), journal: Recorder::default(), written: None }
    }

    /// Writes a line about something done to the log file, if there is one.
    pub fn log(&mut self, kind: Kind, text: impl FnOnce() -> String) {
        if let Some(log) = &mut self.extra.log {
            log.done(kind, &text());
        }
    }

    /// The end of the operation: its problems go to the log file too.
    pub fn finish(mut self) -> Summary {
        if let Some(log) = &mut self.extra.log {
            for e in &self.summary.errors {
                log.error(e);
            }
            if self.summary.more_errors > 0 {
                log.error(&format!("{} more", self.summary.more_errors));
            }
            if self.summary.cancelled {
                log.error("cancelled by the user");
            }
        }
        self.summary
    }

    pub fn cancelled(&mut self) -> bool {
        if self.cancel.load(Ordering::Relaxed) {
            self.summary.cancelled = true;
        }
        self.summary.cancelled
    }

    /// The rule for name clashes, for targets that aren't files here (ftp.rs decides itself).
    pub fn policy(&self) -> Overwrite {
        self.overwrite
    }

    pub fn set_policy(&mut self, overwrite: Overwrite) {
        self.overwrite = overwrite;
    }

    pub fn ask_about(&mut self, conflict: &Conflict) -> Answer {
        (self.ask)(conflict)
    }

    /// The flag that cancels this job, for work that watches it itself.
    pub fn cancel_flag(&self) -> &'a AtomicBool {
        self.cancel
    }

    /// For an operation that writes its files itself (split, combine, encode, decode, checksum
    /// files) under a journal: from here on every target `resolve` says to write is noted, and
    /// `record_written` writes the ones that were made into the journal. Such an operation keeps
    /// no replaced files, and the clash question says so.
    pub fn track_written(&mut self) {
        if self.journal.is_on() {
            self.written = Some(Vec::new());
        }
    }

    /// See `track_written`. A target that is as it was before wasn't written and is left out.
    pub fn record_written(&mut self) {
        for (path, before) in self.written.take().unwrap_or_default() {
            let Ok(meta) = fs::symlink_metadata(&path) else { continue };
            if meta.is_dir() || before == Some((meta.len(), modified_ms(&meta))) {
                continue;
            }
            self.journal.created(&path, if before.is_some() { Replaced::Lost } else { Replaced::Nothing });
        }
    }

    /// Decides what happens when a file is about to be written to `target`: write there, write
    /// under a new name, or skip. Asks the user when the policy is `Ask` and the target exists.
    pub fn resolve(&mut self, source: &str, size: u64, modified: Option<i64>, target: &Path) -> Decision {
        let decision = self.decide(source, size, modified, target);
        if let (Decision::Write(t), Some(written)) = (&decision, &mut self.written) {
            let before = fs::symlink_metadata(t).ok().map(|m| (m.len(), modified_ms(&m)));
            written.push((t.clone(), before));
        }
        if let Decision::Write(t) = &decision {
            if t != target {
                self.renamed.push((target.to_path_buf(), t.clone()));
            }
        } else if !self.summary.cancelled {
            if let Some(log) = &mut self.extra.log {
                log.skipped(&format!("{source} -> {}", target.display()));
            }
        }
        decision
    }

    fn decide(&mut self, source: &str, size: u64, modified: Option<i64>, target: &Path) -> Decision {
        let mut target = target.to_path_buf();
        loop {
            let Ok(existing) = fs::symlink_metadata(&target) else {
                return Decision::Write(target);
            };
            if existing.is_dir() {
                self.summary.note(format!("{}: a folder with this name already exists", target.display()));
                return Decision::Skip;
            }
            let existing_modified = modified_ms(&existing);
            // Options > Misc: replacing a read-only (hidden, system) file is a question of its own.
            let protected = self.extra.guard(&existing);
            let guarded = protected.is_some() && self.overwrite != Overwrite::Ask && self.extra.guard_all != Some(true);
            match self.overwrite {
                Overwrite::Replace | Overwrite::Older if guarded && self.extra.guard_all == Some(false) => {
                    self.summary.skipped += 1;
                    return Decision::Skip;
                }
                Overwrite::Replace if guarded => {}
                Overwrite::Older if guarded && existing_modified.unwrap_or(i64::MIN) < modified.unwrap_or(i64::MIN) => {}
                Overwrite::Replace => return Decision::Write(target),
                Overwrite::Skip => {
                    self.summary.skipped += 1;
                    return Decision::Skip;
                }
                Overwrite::Older => {
                    if existing_modified.unwrap_or(i64::MIN) < modified.unwrap_or(i64::MIN) {
                        return Decision::Write(target);
                    }
                    self.summary.skipped += 1;
                    return Decision::Skip;
                }
                Overwrite::Rename => return Decision::Write(free_name(&target)),
                Overwrite::Ask => {}
            }
            let answer = (self.ask)(&Conflict {
                source: source.to_string(),
                target: target.display().to_string(),
                source_size: size,
                source_modified: modified,
                target_size: existing.len(),
                target_modified: existing_modified,
                protected,
                kept: self.written.is_none() && self.journal.would_keep(existing.len()),
            });
            match answer {
                // About protected files only: the rule for the other files stays.
                Answer::OverwriteAll if guarded => {
                    self.extra.guard_all = Some(true);
                    return Decision::Write(target);
                }
                Answer::SkipAll if guarded => {
                    self.extra.guard_all = Some(false);
                    self.summary.skipped += 1;
                    return Decision::Skip;
                }
                Answer::OverwriteOlderAll if guarded => {
                    self.overwrite = Overwrite::Older;
                    self.extra.guard_all = Some(true); // decide again
                }
                Answer::Overwrite => return Decision::Write(target),
                Answer::OverwriteAll => {
                    self.overwrite = Overwrite::Replace;
                    return Decision::Write(target);
                }
                Answer::Skip => {
                    self.summary.skipped += 1;
                    return Decision::Skip;
                }
                Answer::SkipAll => {
                    self.overwrite = Overwrite::Skip;
                    self.summary.skipped += 1;
                    return Decision::Skip;
                }
                Answer::OverwriteOlderAll => self.overwrite = Overwrite::Older, // decide again
                Answer::Rename { name } => match check_part(name.trim()) {
                    Ok(()) => target = target.with_file_name(name.trim()), // asks again if that exists too
                    Err(msg) => {
                        self.summary.note(format!("{}: {msg}", target.display()));
                        return Decision::Skip;
                    }
                },
                Answer::Cancel => {
                    self.summary.cancelled = true;
                    self.cancel.store(true, Ordering::SeqCst);
                    return Decision::Skip;
                }
            }
        }
    }

    /// Reports progress at most every 100 ms.
    pub fn tick(&mut self, current: &Path) {
        if self.last_report.elapsed() >= Duration::from_millis(100) {
            self.last_report = Instant::now();
            (self.report)(&Progress {
                files: self.summary.files,
                bytes: self.summary.bytes,
                current: current.display().to_string(),
            });
        }
    }
}

// ---------- One operation at a time ----------

/// Stops two file operations from overlapping, and lets the caller cancel the running one and
/// answer its clash questions. The app keeps one in Tauri state; the MCP server keeps its own.
#[derive(Default)]
pub struct OpState {
    busy: AtomicBool,
    /// Set to stop the running operation after the current file (also ends a waiting question).
    pub cancel: AtomicBool,
    /// Where [`OpState::answer`] sends an answer while an operation waits for it.
    answers: Mutex<Option<mpsc::Sender<Answer>>>,
}

/// Holds the one-operation-at-a-time lock until dropped.
pub struct BusyGuard<'a>(&'a OpState);

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.0.busy.store(false, Ordering::SeqCst);
    }
}

impl OpState {
    /// Takes the lock for a new operation and clears the cancel flag; `Busy` if one is running.
    pub fn begin(&self) -> Result<BusyGuard<'_>, OpError> {
        if self.busy.swap(true, Ordering::SeqCst) {
            return Err(OpError::new(ErrorKind::Busy, "Another file operation is still running"));
        }
        self.cancel.store(false, Ordering::SeqCst);
        Ok(BusyGuard(self))
    }

    /// Asks the running operation to stop after the current file.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// Answers the clash question the running operation is waiting on (ignored if none is).
    pub fn answer(&self, answer: Answer) {
        if let Ok(slot) = self.answers.lock() {
            if let Some(tx) = slot.as_ref() {
                let _ = tx.send(answer);
            }
        }
    }

    /// Builds the `ask` callback for a running operation: calls `notify` with the clash (the
    /// window shows its question) and waits for [`OpState::answer`]. Cancel counts as Cancel.
    pub fn asker<'a>(&'a self, notify: impl Fn(&Conflict) + 'a) -> impl FnMut(&Conflict) -> Answer + 'a {
        move |conflict: &Conflict| {
            let (tx, rx) = mpsc::channel();
            if let Ok(mut slot) = self.answers.lock() {
                *slot = Some(tx);
            }
            notify(conflict);
            let answer = loop {
                match rx.recv_timeout(Duration::from_millis(200)) {
                    Ok(answer) => break answer,
                    Err(mpsc::RecvTimeoutError::Timeout) if !self.cancel.load(Ordering::SeqCst) => continue,
                    Err(_) => break Answer::Cancel,
                }
            };
            if let Ok(mut slot) = self.answers.lock() {
                *slot = None;
            }
            answer
        }
    }
}

// ---------- Without the window ----------

/// The F5 / F6 work without Tauri: copies or moves `sources` into `dest_dir`, asking `ask`
/// about each name clash when `overwrite` is `Ask`. The `transfer` command runs the same steps,
/// with `ask` showing the clash question in the window. Used by the integration tests.
pub fn transfer_with(
    sources: &[String],
    dest_dir: &Path,
    mode: Mode,
    overwrite: Overwrite,
    target_name: Option<&str>,
    cancel: &AtomicBool,
    ask: &mut dyn FnMut(&Conflict) -> Answer,
) -> Result<Summary, OpError> {
    let mut report = |_: &Progress| {};
    let mut job = Job::new(overwrite, cancel, &mut report, ask);
    transfer_items(sources, dest_dir, mode, target_name, &mut job)?;
    Ok(job.summary)
}

/// Comments (`descript.ion`) follow the items `transfer_items` copied or moved in full: each
/// top-level source's comment goes to where it landed (under its new name, if it got one). Items
/// it didn't finish keep theirs where they were. Problems are added to the summary.
pub fn comments_follow(sources: &[String], dest_dir: &Path, mode: Mode, target_name: Option<&str>, job: &mut Job) {
    let incomplete: std::collections::HashSet<&str> = job.summary.incomplete.iter().map(String::as_str).collect();
    let target_name = target_name.map(str::trim).filter(|n| !n.is_empty());
    let pairs: Vec<(PathBuf, PathBuf)> = sources
        .iter()
        .filter(|s| !incomplete.contains(s.as_str()))
        .filter_map(|s| {
            let src = PathBuf::from(s);
            let asked = dest_dir.join(target_name.map(std::ffi::OsStr::new).or(src.file_name())?);
            let landed = job.renamed.iter().find(|(a, _)| *a == asked).map(|(_, t)| t.clone()).unwrap_or(asked);
            Some((src, landed))
        })
        .collect();
    for problem in crate::comments::follow(&pairs, mode == Mode::Move) {
        job.summary.note(problem);
    }
}

/// Folders among `paths` that contain anything, for the "delete non-empty folder?" question.
pub fn non_empty_dirs(paths: Vec<String>) -> Vec<String> {
    paths
        .into_iter()
        .filter(|p| {
            let path = Path::new(p);
            fs::symlink_metadata(path).map(|m| m.is_dir() && !m.file_type().is_symlink()).unwrap_or(false)
                && fs::read_dir(path).map(|mut r| r.next().is_some()).unwrap_or(false)
        })
        .collect()
}

/// The F8 / Shift+F8 work without Tauri (see `delete_entries`).
pub fn delete_with(paths: &[String], to_trash: bool, cancel: &AtomicBool) -> Summary {
    delete_items(paths, to_trash, cancel, &mut |_| {})
}

// ---------- Copy and move ----------

pub fn transfer_items(
    sources: &[String],
    dest_dir: &Path,
    mode: Mode,
    target_name: Option<&str>,
    job: &mut Job,
) -> Result<(), OpError> {
    let dest_meta = fs::metadata(dest_dir).map_err(|e| OpError::io(dest_dir, &e))?;
    if !dest_meta.is_dir() {
        return Err(OpError::new(ErrorKind::NotFound, format!("{} is not a folder", dest_dir.display())));
    }
    let dest_real = fs::canonicalize(dest_dir).map_err(|e| OpError::io(dest_dir, &e))?;

    let target_name = target_name.map(str::trim).filter(|n| !n.is_empty());
    if let Some(name) = target_name {
        if sources.len() != 1 {
            return Err(OpError::new(ErrorKind::InvalidName, "A new name only works for a single item"));
        }
        check_part(name).map_err(|m| OpError::new(ErrorKind::InvalidName, m))?;
    }

    // Every source comes from the same panel; refuse up front if that panel is the target,
    // unless the item gets a different name there (copy as…).
    for src in sources.iter().map(Path::new) {
        let renamed = target_name.is_some_and(|n| src.file_name().is_some_and(|f| f != std::ffi::OsStr::new(n)));
        if renamed {
            continue;
        }
        if let Some(parent) = src.parent().and_then(|p| fs::canonicalize(p).ok()) {
            if parent == dest_real {
                return Err(OpError::new(
                    ErrorKind::SameFolder,
                    "Source and target folder are the same. Pick a different target folder, or give the copy a new name (Shift+F5).",
                ));
            }
        }
    }

    for (i, source) in sources.iter().enumerate() {
        if job.cancelled() {
            job.summary.incomplete.extend(sources[i..].iter().cloned());
            break;
        }
        let problems_before = job.summary.problems();
        transfer_one(Path::new(source), dest_dir, &dest_real, mode, target_name, job);
        if job.summary.problems() > problems_before || job.summary.cancelled {
            job.summary.incomplete.push(source.clone());
        }
    }
    Ok(())
}

/// One top-level source of `transfer_items`; problems go to the summary.
fn transfer_one(src: &Path, dest_dir: &Path, dest_real: &Path, mode: Mode, target_name: Option<&str>, job: &mut Job) {
    let Some(name) = src.file_name() else {
        return job.summary.note(format!("{}: a drive root can't be copied or moved", src.display()));
    };
    if let Err(e) = fs::symlink_metadata(src) {
        return job.summary.fail(src, &e);
    }
    if lands_inside_itself(src, dest_real) {
        return job.summary.note(format!("{}: can't put a folder inside itself", src.display()));
    }
    let target = dest_dir.join(target_name.map(std::ffi::OsStr::new).unwrap_or(name));
    match mode {
        Mode::Copy => copy_any(src, &target, job, true, false),
        Mode::Move => move_any(src, &target, job),
    }
}

/// True if `dest_real` is `src` or somewhere inside it (also through a link at `src`).
fn lands_inside_itself(src: &Path, dest_real: &Path) -> bool {
    let unresolved = src
        .parent()
        .and_then(|p| fs::canonicalize(p).ok())
        .zip(src.file_name())
        .map(|(parent, name)| parent.join(name));
    let resolved = fs::canonicalize(src).ok();
    [unresolved, resolved].into_iter().flatten().any(|s| dest_real.starts_with(s))
}

fn move_any(src: &Path, target: &Path, job: &mut Job) {
    if job.cancelled() {
        return;
    }
    let src_meta = match fs::symlink_metadata(src) {
        Ok(m) => m,
        Err(e) => return job.summary.fail(src, &e),
    };
    let src_is_dir = src_meta.is_dir();
    let mut target = target.to_path_buf();

    if let Ok(target_meta) = fs::symlink_metadata(&target) {
        let target_is_dir = target_meta.is_dir();
        if src_is_dir && target_is_dir {
            // Folder onto an existing folder: merge by moving each child.
            return merge_dir(src, &target, job);
        }
        if src_is_dir {
            return job.summary.note(format!("{}: a file with this name already exists", target.display()));
        }
        // File onto an existing file (or folder): ask, skip, replace or rename.
        let source = src.display().to_string();
        match job.resolve(&source, src_meta.len(), modified_ms(&src_meta), &target) {
            Decision::Skip => return,
            Decision::Write(t) => target = t,
        }
        make_writable(&target);
    }

    job.tick(src);
    // A file that is replaced goes to the journal's holding folder first.
    let replaced = if src_is_dir { Replaced::Nothing } else { job.journal.before_write(&target) };
    let moved = fs::rename(src, &target);
    if moved.is_err() {
        job.journal.put_back(&target, replaced);
    } else {
        job.journal.moved(src, &target, src_is_dir, replaced);
    }
    match moved {
        Ok(()) => {
            job.log(Kind::Copy, || format!("Moved: {} -> {}", src.display(), target.display()));
            if src_is_dir {
                job.summary.dirs += 1;
            } else {
                job.summary.files += 1;
                job.summary.bytes += src_meta.len();
            }
        }
        // Across drives: copy and delete. A file's clash was already settled above.
        Err(e) if is_cross_device(&e) && src_is_dir => copy_any(src, &target, job, true, true),
        Err(e) if is_cross_device(&e) => copy_file_to(src, &target, job, true),
        Err(e) => job.summary.fail(src, &e),
    }
}

fn merge_dir(src: &Path, target: &Path, job: &mut Job) {
    let entries = match fs::read_dir(src) {
        Ok(r) => r,
        Err(e) => return job.summary.fail(src, &e),
    };
    for entry in entries {
        match entry {
            Ok(entry) => move_any(&entry.path(), &target.join(entry.file_name()), job),
            Err(e) => job.summary.fail(src, &e),
        }
        if job.cancelled() {
            return;
        }
    }
    remove_dir_if_empty(src, job);
    if fs::symlink_metadata(src).is_err() {
        job.journal.removed_dir(src);
    }
}

/// Copies a file or a whole folder. With `remove_source`, each file is deleted after it was
/// copied (a move across drives), so anything skipped or failed stays where it was.
pub fn copy_any(src: &Path, target: &Path, job: &mut Job, top: bool, remove_source: bool) {
    if job.cancelled() {
        return;
    }
    let link_meta = match fs::symlink_metadata(src) {
        Ok(m) => m,
        Err(e) => return job.summary.fail(src, &e),
    };

    if link_meta.file_type().is_symlink() {
        if remove_source {
            // Copy what the link points to, but only ever delete the link itself, never its target.
            let before = job.summary.problems();
            copy_any(src, target, job, top, false);
            if job.summary.problems() == before && !job.cancelled() {
                match remove_link(src) {
                    Ok(()) => job.journal.lost(src, "link"),
                    Err(e) => job.summary.fail(src, &e),
                }
            }
            return;
        }
        match fs::metadata(src) {
            // Only the item the user picked is followed; links deeper down could loop forever.
            Ok(m) if m.is_dir() && !top => {
                job.summary.skipped += 1;
                job.summary.note(format!("{}: linked folder not copied", src.display()));
                return;
            }
            Ok(_) => {}
            Err(e) => return job.summary.fail(src, &e),
        }
    }

    if fs::metadata(src).map(|m| m.is_dir()).unwrap_or(false) {
        copy_dir(src, target, job, remove_source);
    } else {
        copy_file(src, target, job, remove_source);
    }
}

fn copy_dir(src: &Path, target: &Path, job: &mut Job, remove_source: bool) {
    // Read first: a move takes the files out of the source, which changes its date.
    let mut date = None;
    match fs::symlink_metadata(target) {
        Ok(m) if !m.is_dir() => {
            return job.summary.note(format!("{}: a file with this name already exists", target.display()));
        }
        Ok(_) => {} // existing folder: merge into it
        Err(_) => {
            if let Err(e) = fs::create_dir(target) {
                return job.summary.fail(target, &e);
            }
            job.journal.made_dir(target);
            date = job.extra.folder_dates.then(|| fs::metadata(src).ok()).flatten();
        }
    }
    job.summary.dirs += 1;

    let entries = match fs::read_dir(src) {
        Ok(r) => r,
        Err(e) => return job.summary.fail(src, &e),
    };
    for entry in entries {
        match entry {
            Ok(entry) => copy_any(&entry.path(), &target.join(entry.file_name()), job, false, remove_source),
            Err(e) => job.summary.fail(src, &e),
        }
        if job.cancelled() {
            return;
        }
    }
    if let Some(meta) = date {
        if let Err(e) = op_extra::keep_folder_date(target, &meta) {
            job.summary.fail(target, &e);
        }
    }
    if remove_source {
        remove_dir_if_empty(src, job);
        if fs::symlink_metadata(src).is_err() {
            job.journal.removed_dir(src);
        }
    }
}

fn copy_file(src: &Path, target: &Path, job: &mut Job, remove_source: bool) {
    let meta = match fs::metadata(src) {
        Ok(m) => m,
        Err(e) => return job.summary.fail(src, &e),
    };
    let source = src.display().to_string();
    match job.resolve(&source, meta.len(), modified_ms(&meta), target) {
        Decision::Skip => {}
        Decision::Write(t) => copy_file_to(src, &t, job, remove_source),
    }
}

/// Copies one file to `target`, replacing what's there (the clash was settled by the caller).
fn copy_file_to(src: &Path, target: &Path, job: &mut Job, remove_source: bool) {
    make_writable(target);
    job.tick(src);
    // A file that is replaced goes to the journal's holding folder first.
    let replaced = job.journal.before_write(target);
    match op_extra::copy_with_date(src, target) {
        Ok(bytes) => {
            if job.extra.verify && !verified(src, target, job) {
                job.journal.created(target, replaced);
                return; // reported; with a move the source stays
            }
            job.log(Kind::Copy, || {
                format!("{}: {} -> {} ({bytes} bytes)", if remove_source { "Moved" } else { "Copied" }, src.display(), target.display())
            });
            job.summary.files += 1;
            job.summary.bytes += bytes;
            if !remove_source {
                job.journal.created(target, replaced);
            } else if let Err(e) = remove_file_forced(src) {
                job.summary.fail(src, &e);
                job.journal.created(target, replaced); // the source stayed: a copy
            } else {
                job.journal.moved(src, target, false, replaced);
            }
        }
        Err(e) => {
            job.journal.put_back(target, replaced);
            job.summary.fail(src, &e);
        }
    }
}

/// Options > Copy/Delete > Verify after copying: reads the copy back and compares it.
fn verified(src: &Path, target: &Path, job: &mut Job) -> bool {
    let same = op_extra::same_contents(src, target, || {
        job.tick(src);
        !job.cancelled()
    });
    match same {
        Ok(Some(true)) => return true,
        Ok(Some(false)) => job.summary.note(format!("{}: the copy is not the same as the original", target.display())),
        Ok(None) => job.summary.note(format!("{}: copied, but not checked to the end", target.display())),
        Err(e) => job.summary.note(format!("{}: copied, but it couldn't be checked: {}", target.display(), describe(&e))),
    }
    false
}

// ---------- Delete ----------

pub fn delete_items(
    paths: &[String],
    to_trash: bool,
    cancel: &AtomicBool,
    report: &mut dyn FnMut(&Progress),
) -> Summary {
    delete_logged(paths, to_trash, cancel, report, Extra::default())
}

/// `delete_items` with the log file (Options > Log file).
pub fn delete_logged(paths: &[String], to_trash: bool, cancel: &AtomicBool, report: &mut dyn FnMut(&Progress), extra: Extra) -> Summary {
    delete_recorded(paths, to_trash, cancel, report, extra, &mut Recorder::default())
}

/// `delete_logged`, written down for the journal: what went to the Recycle Bin (which Undo can
/// restore) and what was deleted for good (which it can't).
pub fn delete_recorded(paths: &[String], to_trash: bool, cancel: &AtomicBool, report: &mut dyn FnMut(&Progress), extra: Extra, recorder: &mut Recorder) -> Summary {
    let mut never_asked = |_: &Conflict| Answer::Skip; // deleting has no name clashes
    let mut job = Job::new(Overwrite::Skip, cancel, report, &mut never_asked);
    job.extra = extra;
    job.journal = std::mem::take(recorder);
    for path in paths.iter().map(Path::new) {
        if job.cancelled() {
            break;
        }
        let meta = match fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(e) => {
                job.summary.fail(path, &e);
                continue;
            }
        };
        if path.file_name().is_none() {
            job.summary.note(format!("{}: a drive root can't be deleted", path.display()));
            continue;
        }
        job.tick(path);
        if to_trash {
            let gone = crate::op_extra::to_trash(path);
            if gone.is_ok() {
                job.log(Kind::Delete, || format!("Moved to the Recycle Bin: {}", path.display()));
                job.journal.trashed(path, meta.is_dir());
            }
            match gone {
                Ok(()) if meta.is_dir() => job.summary.dirs += 1,
                Ok(()) => {
                    job.summary.files += 1;
                    job.summary.bytes += meta.len();
                }
                Err(e) => job.summary.note(format!("{}: {}", path.display(), trash_reason(e))),
            }
        } else {
            delete_tree(path, &mut job);
            if fs::symlink_metadata(path).is_err() {
                job.journal.lost(path, "deleted");
            }
        }
    }
    *recorder = std::mem::take(&mut job.journal);
    job.finish()
}

fn trash_reason(e: trash::Error) -> String {
    match e {
        trash::Error::CouldNotAccess { .. } => "access denied".into(),
        other => other.to_string(),
    }
}

fn delete_tree(path: &Path, job: &mut Job) {
    if job.cancelled() {
        return;
    }
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) => return job.summary.fail(path, &e),
    };
    job.tick(path);
    if meta.file_type().is_symlink() {
        // Remove the link only; what it points to stays.
        match remove_link(path) {
            Ok(()) => {
                job.log(Kind::Delete, || format!("Deleted: {} (link)", path.display()));
                job.summary.files += 1;
            }
            Err(e) => job.summary.fail(path, &e),
        }
    } else if meta.is_dir() {
        match fs::read_dir(path) {
            Ok(entries) => {
                for entry in entries {
                    match entry {
                        Ok(entry) => delete_tree(&entry.path(), job),
                        Err(e) => job.summary.fail(path, &e),
                    }
                    if job.cancelled() {
                        return;
                    }
                }
            }
            Err(e) => return job.summary.fail(path, &e),
        }
        remove_dir_if_empty(path, job);
        if fs::symlink_metadata(path).is_err() {
            job.log(Kind::Delete, || format!("Deleted: {}\\", path.display()));
            job.summary.dirs += 1;
        }
    } else {
        match remove_file_forced(path) {
            Ok(()) => {
                job.log(Kind::Delete, || format!("Deleted: {}", path.display()));
                job.summary.files += 1;
                job.summary.bytes += meta.len();
            }
            Err(e) => job.summary.fail(path, &e),
        }
    }
}

// ---------- Small helpers ----------

/// Clears the read-only flag so the item can be replaced or removed.
#[allow(clippy::permissions_set_readonly_false)]
pub fn make_writable(path: &Path) {
    if let Ok(meta) = fs::symlink_metadata(path) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
        }
    }
}

fn remove_file_forced(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            make_writable(path);
            fs::remove_file(path)
        }
        other => other,
    }
}

/// Removes a symbolic link or junction, whether it points to a file or a folder.
fn remove_link(path: &Path) -> io::Result<()> {
    fs::remove_file(path).or_else(|_| fs::remove_dir(path))
}

/// Removes a folder whose contents were moved or deleted. If something stayed behind
/// (skipped or failed, already reported), the folder stays too, silently.
fn remove_dir_if_empty(path: &Path, job: &mut Job) {
    let result = fs::remove_dir(path).or_else(|e| {
        if e.kind() == io::ErrorKind::PermissionDenied {
            make_writable(path);
            fs::remove_dir(path)
        } else {
            Err(e)
        }
    });
    if let Err(e) = result {
        let still_has_items = fs::read_dir(path).map(|mut r| r.next().is_some()).unwrap_or(false);
        if !still_has_items {
            job.summary.fail(path, &e);
        }
    }
}

// ---------- Names ----------

#[cfg(windows)]
const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
    "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Checks one file or folder name (no separators).
pub fn check_part(part: &str) -> Result<(), String> {
    if part.is_empty() || part == "." || part == ".." {
        return Err("Enter a name".into());
    }
    if part.contains(['/', '\\']) || part.chars().any(char::is_control) {
        return Err(format!("\"{part}\" contains characters that aren't allowed"));
    }
    #[cfg(windows)]
    {
        if let Some(c) = part.chars().find(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*')) {
            return Err(format!("Names can't contain {c}"));
        }
        if part.ends_with(['.', ' ']) {
            return Err("Names can't end with a dot or a space".into());
        }
        let stem = part.split('.').next().unwrap_or("").trim_end();
        if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem)) {
            return Err(format!("\"{part}\" is reserved by Windows"));
        }
    }
    Ok(())
}

/// Validates a relative name that may contain separators, and returns it as a path.
fn check_relative(name: &str) -> Result<PathBuf, OpError> {
    let invalid = |msg: String| OpError::new(ErrorKind::InvalidName, msg);
    let name = name.trim();
    if name.is_empty() {
        return Err(invalid("Enter a name".into()));
    }
    let mut out = PathBuf::new();
    for part in name.split(['/', '\\']).filter(|p| !p.is_empty()) {
        check_part(part).map_err(invalid)?;
        out.push(part);
    }
    // Rejects drive letters or roots smuggled in, e.g. "C:" on Windows.
    if out.as_os_str().is_empty() || out.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(invalid("Enter a folder name, not a full path".into()));
    }
    Ok(out)
}

pub fn make_file(parent: &Path, name: &str) -> Result<String, OpError> {
    let name = name.trim();
    check_part(name).map_err(|m| OpError::new(ErrorKind::InvalidName, m))?;
    let target = parent.join(name);
    match fs::symlink_metadata(&target) {
        Ok(m) if m.is_dir() => {
            Err(OpError::new(ErrorKind::Exists, format!("{} is a folder", target.display())))
        }
        Ok(_) => Ok(name.to_string()), // already there: it just opens
        Err(_) => fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map(|_| name.to_string())
            .map_err(|e| OpError::io(&target, &e)),
    }
}

pub fn make_folder(parent: &Path, name: &str) -> Result<String, OpError> {
    let rel = check_relative(name)?;
    let target = parent.join(&rel);
    if fs::symlink_metadata(&target).is_ok() {
        return Err(OpError::new(ErrorKind::Exists, format!("{} already exists", target.display())));
    }
    fs::create_dir_all(&target).map_err(|e| OpError::io(&target, &e))?;
    let first = rel.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned());
    Ok(first.unwrap_or_default())
}

pub fn rename_item(path: &Path, new_name: &str) -> Result<String, OpError> {
    let new_name = new_name.trim();
    check_part(new_name).map_err(|m| OpError::new(ErrorKind::InvalidName, m))?;
    let old_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if old_name == new_name {
        return Ok(old_name);
    }
    let parent = path
        .parent()
        .ok_or_else(|| OpError::new(ErrorKind::InvalidName, "A drive root can't be renamed"))?;
    let target = parent.join(new_name);
    // A case-only change ("readme" -> "README") is allowed where names ignore case: on Windows,
    // and elsewhere (a Mac's usual disk) when the new name already leads to this very file.
    let case_only = if cfg!(windows) { old_name.eq_ignore_ascii_case(new_name) } else { old_name.to_lowercase() == new_name.to_lowercase() && same_file(path, &target) };
    if !case_only && fs::symlink_metadata(&target).is_ok() {
        return Err(OpError::new(ErrorKind::Exists, format!("{} already exists", target.display())));
    }
    fs::rename(path, &target).map_err(|e| OpError::io(path, &e))?;
    Ok(new_name.to_string())
}

/// Two names for one file (not through a link): what a name in other letter case is on a disk
/// that ignores case.
#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    matches!((fs::symlink_metadata(a), fs::symlink_metadata(b)), (Ok(x), Ok(y)) if x.dev() == y.dev() && x.ino() == y.ino())
}

#[cfg(not(unix))]
fn same_file(_a: &Path, _b: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("catamaran-ops-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("a")).unwrap();
        fs::create_dir_all(dir.join("b")).unwrap();
        dir
    }

    fn s(p: &Path) -> String {
        p.to_str().unwrap().to_string()
    }

    fn run(sources: &[&Path], dest: &Path, mode: Mode, overwrite: Overwrite) -> Result<Summary, OpError> {
        run_answering(sources, dest, mode, overwrite, None, vec![]).0
    }

    /// Runs a transfer that answers clash questions from `answers`, in order. Returns the
    /// summary and the clashes it was asked about.
    fn run_answering(
        sources: &[&Path],
        dest: &Path,
        mode: Mode,
        overwrite: Overwrite,
        target_name: Option<&str>,
        answers: Vec<Answer>,
    ) -> (Result<Summary, OpError>, Vec<Conflict>) {
        let cancel = AtomicBool::new(false);
        let sources: Vec<String> = sources.iter().map(|p| s(p)).collect();
        let mut asked = Vec::new();
        let mut answers = answers.into_iter();
        let result = {
            let mut report = |_: &Progress| {};
            let mut ask = |c: &Conflict| {
                asked.push(c.clone());
                answers.next().expect("asked more often than expected")
            };
            let mut job = Job::new(overwrite, &cancel, &mut report, &mut ask);
            transfer_items(&sources, dest, mode, target_name, &mut job).map(|()| job.summary)
        };
        (result, asked)
    }

    #[test]
    fn copies_a_file_and_keeps_the_source() {
        let dir = scratch("copy-file");
        fs::write(dir.join("a/note.txt"), b"hello").unwrap();
        let sum = run(&[&dir.join("a/note.txt")], &dir.join("b"), Mode::Copy, Overwrite::Skip).unwrap();
        assert_eq!((sum.files, sum.bytes), (1, 5));
        assert!(sum.errors.is_empty());
        assert_eq!(fs::read(dir.join("b/note.txt")).unwrap(), b"hello");
        assert!(dir.join("a/note.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn copies_a_folder_tree() {
        let dir = scratch("copy-tree");
        fs::create_dir_all(dir.join("a/proj/src/deep")).unwrap();
        fs::write(dir.join("a/proj/readme.md"), b"r").unwrap();
        fs::write(dir.join("a/proj/src/deep/x.rs"), b"xyz").unwrap();
        let sum = run(&[&dir.join("a/proj")], &dir.join("b"), Mode::Copy, Overwrite::Skip).unwrap();
        assert_eq!((sum.files, sum.dirs, sum.bytes), (2, 3, 4));
        assert_eq!(fs::read(dir.join("b/proj/src/deep/x.rs")).unwrap(), b"xyz");
        assert!(dir.join("a/proj/src/deep/x.rs").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn existing_files_are_skipped_or_replaced() {
        let dir = scratch("overwrite");
        fs::write(dir.join("a/f.txt"), b"new").unwrap();
        fs::write(dir.join("b/f.txt"), b"old").unwrap();
        // Read-only targets get replaced too when the user said so.
        let mut perms = fs::metadata(dir.join("b/f.txt")).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(dir.join("b/f.txt"), perms).unwrap();

        let src = dir.join("a/f.txt");
        let sum = run(&[&src], &dir.join("b"), Mode::Copy, Overwrite::Skip).unwrap();
        assert_eq!((sum.files, sum.skipped), (0, 1));
        assert_eq!(fs::read(dir.join("b/f.txt")).unwrap(), b"old");

        let sum = run(&[&src], &dir.join("b"), Mode::Copy, Overwrite::Replace).unwrap();
        assert_eq!((sum.files, sum.skipped), (1, 0), "{:?}", sum.errors);
        assert_eq!(fs::read(dir.join("b/f.txt")).unwrap(), b"new");
        make_writable(&dir.join("b/f.txt"));
        make_writable(&dir.join("a/f.txt"));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Sets a file's modified time to `secs` after the Unix epoch.
    fn set_mtime(path: &Path, secs: u64) {
        let f = fs::OpenOptions::new().write(true).open(path).unwrap();
        f.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
    }

    #[test]
    fn asks_per_file_and_follows_each_answer() {
        let dir = scratch("ask");
        for n in ["one", "two", "three"] {
            fs::write(dir.join(format!("a/{n}.txt")), format!("new {n}")).unwrap();
            fs::write(dir.join(format!("b/{n}.txt")), format!("old {n}")).unwrap();
        }
        let src: Vec<PathBuf> = ["one", "two", "three"].iter().map(|n| dir.join(format!("a/{n}.txt"))).collect();
        let refs: Vec<&Path> = src.iter().map(PathBuf::as_path).collect();
        let answers = vec![Answer::Overwrite, Answer::Skip, Answer::Rename { name: "three-copy.txt".into() }];
        let (sum, asked) = run_answering(&refs, &dir.join("b"), Mode::Copy, Overwrite::Ask, None, answers);
        let sum = sum.unwrap();
        assert_eq!(asked.len(), 3);
        assert_eq!(asked[0].target_size, 7); // "old one"
        assert!(asked[0].target.ends_with("one.txt"));
        assert_eq!((sum.files, sum.skipped), (2, 1));
        assert_eq!(fs::read_to_string(dir.join("b/one.txt")).unwrap(), "new one");
        assert_eq!(fs::read_to_string(dir.join("b/two.txt")).unwrap(), "old two");
        assert_eq!(fs::read_to_string(dir.join("b/three.txt")).unwrap(), "old three");
        assert_eq!(fs::read_to_string(dir.join("b/three-copy.txt")).unwrap(), "new three");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn all_answers_stop_the_questions() {
        let dir = scratch("ask-all");
        for n in ["x", "y", "z"] {
            fs::write(dir.join(format!("a/{n}")), "new").unwrap();
            fs::write(dir.join(format!("b/{n}")), "old").unwrap();
        }
        let src: Vec<PathBuf> = ["x", "y", "z"].iter().map(|n| dir.join(format!("a/{n}"))).collect();
        let refs: Vec<&Path> = src.iter().map(PathBuf::as_path).collect();

        let (sum, asked) = run_answering(&refs, &dir.join("b"), Mode::Copy, Overwrite::Ask, None, vec![Answer::SkipAll]);
        assert_eq!((asked.len(), sum.unwrap().skipped), (1, 3));

        let (sum, asked) =
            run_answering(&refs, &dir.join("b"), Mode::Copy, Overwrite::Ask, None, vec![Answer::OverwriteAll]);
        assert_eq!((asked.len(), sum.unwrap().files), (1, 3));
        assert_eq!(fs::read_to_string(dir.join("b/z")).unwrap(), "new");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn overwrite_older_only_replaces_older_targets() {
        let dir = scratch("older");
        fs::write(dir.join("a/old-there"), "src").unwrap();
        fs::write(dir.join("a/new-there"), "src").unwrap();
        fs::write(dir.join("b/old-there"), "dst").unwrap();
        fs::write(dir.join("b/new-there"), "dst").unwrap();
        set_mtime(&dir.join("a/old-there"), 2_000_000);
        set_mtime(&dir.join("b/old-there"), 1_000_000); // target older: replaced
        set_mtime(&dir.join("a/new-there"), 1_000_000);
        set_mtime(&dir.join("b/new-there"), 2_000_000); // target newer: kept
        let (a, b) = (dir.join("a/old-there"), dir.join("a/new-there"));
        let (sum, asked) =
            run_answering(&[&a, &b], &dir.join("b"), Mode::Copy, Overwrite::Ask, None, vec![Answer::OverwriteOlderAll]);
        let sum = sum.unwrap();
        assert_eq!(asked.len(), 1);
        assert_eq!((sum.files, sum.skipped), (1, 1));
        assert_eq!(fs::read_to_string(dir.join("b/old-there")).unwrap(), "src");
        assert_eq!(fs::read_to_string(dir.join("b/new-there")).unwrap(), "dst");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cancel_answer_stops_the_rest() {
        let dir = scratch("ask-cancel");
        for n in ["p", "q"] {
            fs::write(dir.join(format!("a/{n}")), "new").unwrap();
            fs::write(dir.join(format!("b/{n}")), "old").unwrap();
        }
        let (p, q) = (dir.join("a/p"), dir.join("a/q"));
        let (sum, asked) = run_answering(&[&p, &q], &dir.join("b"), Mode::Move, Overwrite::Ask, None, vec![Answer::Cancel]);
        let sum = sum.unwrap();
        assert!(sum.cancelled);
        assert_eq!(asked.len(), 1);
        assert!(dir.join("a/p").exists() && dir.join("a/q").exists(), "nothing moved after Cancel");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn copy_as_a_new_name_in_the_same_folder() {
        let dir = scratch("copy-as");
        fs::write(dir.join("a/report.txt"), "r").unwrap();
        let src = dir.join("a/report.txt");
        let (sum, _) = run_answering(&[&src], &dir.join("a"), Mode::Copy, Overwrite::Ask, Some("report (2).txt"), vec![]);
        assert_eq!(sum.unwrap().files, 1);
        assert_eq!(fs::read_to_string(dir.join("a/report (2).txt")).unwrap(), "r");
        // The same name in the same folder is still refused.
        let (err, _) = run_answering(&[&src], &dir.join("a"), Mode::Copy, Overwrite::Ask, Some("report.txt"), vec![]);
        assert_eq!(err.unwrap_err().kind, ErrorKind::SameFolder);
        // A new name with several items makes no sense.
        let (err, _) = run_answering(&[&src, &src], &dir.join("b"), Mode::Copy, Overwrite::Ask, Some("x"), vec![]);
        assert_eq!(err.unwrap_err().kind, ErrorKind::InvalidName);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn new_files_and_non_empty_folders() {
        let dir = scratch("newfile");
        let a = dir.join("a");
        assert_eq!(make_file(&a, " notes.txt ").unwrap(), "notes.txt");
        fs::write(a.join("notes.txt"), "keep").unwrap();
        assert_eq!(make_file(&a, "notes.txt").unwrap(), "notes.txt"); // existing: left alone
        assert_eq!(fs::read_to_string(a.join("notes.txt")).unwrap(), "keep");
        fs::create_dir(a.join("empty")).unwrap();
        assert_eq!(make_file(&a, "empty").unwrap_err().kind, ErrorKind::Exists);
        fs::create_dir(a.join("full")).unwrap();
        fs::write(a.join("full/x"), "x").unwrap();
        let got = non_empty_dirs(vec![s(&a.join("empty")), s(&a.join("full")), s(&a.join("notes.txt"))]);
        assert_eq!(got, [s(&a.join("full"))]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn moves_files_and_folders() {
        let dir = scratch("move");
        fs::write(dir.join("a/f.txt"), b"12").unwrap();
        fs::create_dir_all(dir.join("a/sub")).unwrap();
        fs::write(dir.join("a/sub/g.txt"), b"3").unwrap();
        let sum = run(&[&dir.join("a/f.txt"), &dir.join("a/sub")], &dir.join("b"), Mode::Move, Overwrite::Skip).unwrap();
        assert_eq!((sum.files, sum.dirs), (1, 1));
        assert!(!dir.join("a/f.txt").exists() && !dir.join("a/sub").exists());
        assert!(dir.join("b/f.txt").exists() && dir.join("b/sub/g.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn moving_onto_an_existing_folder_merges_and_keeps_skipped_files() {
        let dir = scratch("merge");
        fs::create_dir_all(dir.join("a/docs")).unwrap();
        fs::create_dir_all(dir.join("b/docs")).unwrap();
        fs::write(dir.join("a/docs/new.txt"), b"n").unwrap();
        fs::write(dir.join("a/docs/same.txt"), b"mine").unwrap();
        fs::write(dir.join("b/docs/same.txt"), b"theirs").unwrap();
        let sum = run(&[&dir.join("a/docs")], &dir.join("b"), Mode::Move, Overwrite::Skip).unwrap();
        assert_eq!((sum.files, sum.skipped), (1, 1));
        assert!(dir.join("b/docs/new.txt").exists());
        assert_eq!(fs::read(dir.join("b/docs/same.txt")).unwrap(), b"theirs");
        // The skipped file and its folder stay behind instead of being lost.
        assert_eq!(fs::read(dir.join("a/docs/same.txt")).unwrap(), b"mine");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn move_by_copy_deletes_only_what_was_copied() {
        // The path a move across drives takes.
        let dir = scratch("move-copy");
        fs::create_dir_all(dir.join("a/t")).unwrap();
        fs::create_dir_all(dir.join("b/t")).unwrap();
        fs::write(dir.join("a/t/one.txt"), b"1").unwrap();
        fs::write(dir.join("a/t/two.txt"), b"2").unwrap();
        fs::write(dir.join("b/t/two.txt"), b"keep").unwrap();
        let cancel = AtomicBool::new(false);
        let mut report = |_: &Progress| {};
        let mut ask = |_: &Conflict| -> Answer { unreachable!("Skip never asks") };
        let mut job = Job::new(Overwrite::Skip, &cancel, &mut report, &mut ask);
        copy_any(&dir.join("a/t"), &dir.join("b/t"), &mut job, true, true);
        assert!(!dir.join("a/t/one.txt").exists());
        assert!(dir.join("a/t/two.txt").exists());
        assert!(dir.join("b/t/one.txt").exists());
        assert_eq!(fs::read(dir.join("b/t/two.txt")).unwrap(), b"keep");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refuses_same_folder_missing_target_and_folder_into_itself() {
        let dir = scratch("refuse");
        fs::write(dir.join("a/f.txt"), b"x").unwrap();
        let err = run(&[&dir.join("a/f.txt")], &dir.join("a"), Mode::Copy, Overwrite::Skip).unwrap_err();
        assert_eq!(err.kind, ErrorKind::SameFolder);

        let err = run(&[&dir.join("a/f.txt")], &dir.join("nope"), Mode::Copy, Overwrite::Skip).unwrap_err();
        assert_eq!(err.kind, ErrorKind::NotFound);

        fs::create_dir_all(dir.join("a/inner")).unwrap();
        let sum = run(&[&dir.join("a")], &dir.join("a/inner"), Mode::Move, Overwrite::Skip).unwrap();
        assert_eq!(sum.errors.len(), 1);
        assert!(sum.errors[0].contains("inside itself"));
        assert!(dir.join("a/f.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn one_bad_item_does_not_stop_the_rest() {
        let dir = scratch("partial");
        fs::write(dir.join("a/ok.txt"), b"ok").unwrap();
        let missing = dir.join("a/missing.txt");
        let sum = run(&[&missing, &dir.join("a/ok.txt")], &dir.join("b"), Mode::Copy, Overwrite::Skip).unwrap();
        assert_eq!(sum.files, 1);
        assert_eq!(sum.errors.len(), 1);
        assert!(sum.errors[0].ends_with("not found"), "{}", sum.errors[0]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_locked_file_is_reported_as_in_use() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = scratch("locked");
        let path = dir.join("a/locked.txt");
        fs::write(&path, b"x").unwrap();
        // Share mode 0: nobody else may open the file while this handle is alive.
        let handle = fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
        let sum = run(&[&path], &dir.join("b"), Mode::Copy, Overwrite::Skip).unwrap();
        assert_eq!(sum.files, 0);
        assert!(sum.errors[0].ends_with("in use by another program"), "{}", sum.errors[0]);
        drop(handle);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cancel_stops_before_the_next_item() {
        let dir = scratch("cancel");
        fs::write(dir.join("a/f.txt"), b"x").unwrap();
        let cancel = AtomicBool::new(true);
        let mut report = |_: &Progress| {};
        let mut ask = |_: &Conflict| Answer::Skip;
        let mut job = Job::new(Overwrite::Skip, &cancel, &mut report, &mut ask);
        transfer_items(&[s(&dir.join("a/f.txt"))], &dir.join("b"), Mode::Copy, None, &mut job).unwrap();
        let sum = job.summary;
        assert!(sum.cancelled);
        assert_eq!(sum.files, 0);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn permanent_delete_removes_trees_with_read_only_files() {
        let dir = scratch("delete");
        fs::create_dir_all(dir.join("a/t/u")).unwrap();
        fs::write(dir.join("a/t/u/ro.txt"), b"ro").unwrap();
        let mut perms = fs::metadata(dir.join("a/t/u/ro.txt")).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(dir.join("a/t/u/ro.txt"), perms).unwrap();
        fs::write(dir.join("a/x.txt"), b"x").unwrap();
        let cancel = AtomicBool::new(false);
        let sum = delete_items(&[s(&dir.join("a/t")), s(&dir.join("a/x.txt"))], false, &cancel, &mut |_| {});
        assert!(sum.errors.is_empty(), "{:?}", sum.errors);
        assert_eq!((sum.files, sum.dirs), (2, 2));
        assert!(!dir.join("a/t").exists() && !dir.join("a/x.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_one_operation_at_a_time() {
        let state = OpState::default();
        let first = state.begin().unwrap();
        assert_eq!(state.begin().err().unwrap().kind, ErrorKind::Busy);
        drop(first);
        assert!(state.begin().is_ok());
    }

    #[test]
    fn new_folders_and_renames() {
        let dir = scratch("names");
        let a = dir.join("a");
        assert_eq!(make_folder(&a, "  Reports ").unwrap(), "Reports");
        assert!(a.join("Reports").is_dir());
        assert_eq!(make_folder(&a, "x/y\\z").unwrap(), "x");
        assert!(a.join("x/y/z").is_dir());
        assert_eq!(make_folder(&a, "Reports").unwrap_err().kind, ErrorKind::Exists);
        for bad in ["", "..", "../escape", "a/../b"] {
            assert_eq!(make_folder(&a, bad).unwrap_err().kind, ErrorKind::InvalidName, "{bad:?}");
        }
        #[cfg(windows)]
        for bad in ["what?", "con", "trailing.", "C:\\abs"] {
            assert_eq!(make_folder(&a, bad).unwrap_err().kind, ErrorKind::InvalidName, "{bad:?}");
        }

        fs::write(a.join("old.txt"), b"1").unwrap();
        assert_eq!(rename_item(&a.join("old.txt"), "new.txt").unwrap(), "new.txt");
        assert!(a.join("new.txt").exists() && !a.join("old.txt").exists());
        assert_eq!(rename_item(&a.join("new.txt"), "Reports").unwrap_err().kind, ErrorKind::Exists);
        assert_eq!(rename_item(&a.join("new.txt"), "sub/new.txt").unwrap_err().kind, ErrorKind::InvalidName);
        // Only the letter case changes: allowed, on a disk that ignores case (Windows, a Mac's
        // usual one) and on one that doesn't.
        assert_eq!(rename_item(&a.join("new.txt"), "NEW.txt").unwrap(), "NEW.txt");
        let names: Vec<String> = fs::read_dir(&a).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.eq_ignore_ascii_case("new.txt")).collect();
        assert_eq!(names, ["NEW.txt"]);
        fs::remove_dir_all(&dir).unwrap();
    }

}
