//! The operation journal: every change to files in one list, each with a way back.
//!
//! An operation writes down what it does while it runs (`Recorder`, carried by `file_ops::Job`):
//! files it made, folders it made, items it moved, items it sent to the Recycle Bin, and what it
//! could not keep (a permanent delete, a replaced file that wasn't kept). When it ends, the caller
//! (the window or `catamaran-mcp`) adds that as one `Entry` to `journal.jsonl` in the config
//! folder. The file is only ever appended to; it is rewritten when old entries leave it.
//!
//! Undo walks an entry's actions backwards and reverses each one as far as that is safe:
//! - a file that was made goes, if it is still as it was made (size and date);
//! - a folder that was made goes, if it is empty;
//! - a moved or renamed item goes back, if its old place is free;
//! - an item in the Recycle Bin is restored, if its place is free;
//! - a replaced file comes back from the holding folder, if it is still kept.
//!
//! What can't be reversed stays as it is and is named in the report; what could not be reversed
//! *yet* (something is in the way) stays open, so Undo can be tried again.
//!
//! Replaced files are kept in `holding/<entry id>/` beside the journal, up to a size and an age
//! (Options > Journal). Without that, a replaced file is written down as lost.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// More actions than this in one operation aren't written down (they are counted).
pub const MAX_ACTIONS: usize = 50_000;

const FILE: &str = "journal.jsonl";
const HOLDING: &str = "holding";

/// What kind of operation an entry is.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Copy,
    Move,
    Rename,
    Delete,
    NewFolder,
    NewFile,
    MultiRename,
    Pack,
    Unpack,
    Sync,
    /// Split, combine, encode, decode, checksum files: files made beside the originals.
    Tool,
    /// A plan proposed by an AI client and applied by the user (plan.rs).
    Plan,
}

/// One step of an operation, with what undoing it needs.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "t", rename_all = "camelCase")]
pub enum Action {
    /// A file that was written (a copy, an unpacked file, a new file, an archive). `held`: the
    /// file it replaced, kept in the holding folder.
    #[serde(rename_all = "camelCase")]
    Created {
        path: String,
        size: u64,
        modified: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        held: Option<String>,
    },
    /// A folder that was made.
    MadeDir { path: String },
    /// A file or folder that went from one place to another (a move, a rename).
    #[serde(rename_all = "camelCase")]
    Moved {
        from: String,
        to: String,
        #[serde(default)]
        dir: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        held: Option<String>,
    },
    /// A folder that was removed after everything in it was moved away.
    RemovedDir { path: String },
    /// An item sent to the Recycle Bin.
    Trashed {
        path: String,
        #[serde(default)]
        dir: bool,
    },
    /// Something that can't come back: deleted for good, or replaced without a kept copy.
    Lost { path: String, why: String },
}

impl Action {
    fn can_undo(&self) -> bool {
        !matches!(self, Action::Lost { .. })
    }

    /// The paths this action touched, for callers that must check where an undo would write.
    pub fn paths(&self) -> Vec<&str> {
        match self {
            Action::Created { path, .. } | Action::MadeDir { path } | Action::RemovedDir { path } | Action::Trashed { path, .. } | Action::Lost { path, .. } => vec![path],
            Action::Moved { from, to, .. } => vec![from, to],
        }
    }
}

/// One operation in the journal.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: u64,
    /// Milliseconds since 1970.
    pub time: i64,
    pub kind: Kind,
    /// Who did it: "window", or an AI client through catamaran-mcp ("mcp: <name>").
    pub who: String,
    /// What it was about, for the list ("report.txt and 2 more").
    pub what: String,
    /// Where: the target folder, or the folder it happened in.
    pub place: String,
    /// How many items were asked for (top level).
    pub items: u64,
    pub actions: Vec<Action>,
    /// Actions beyond `MAX_ACTIONS`, not written down.
    #[serde(default)]
    pub dropped: u64,
    /// Operations with the same batch number are one entry (Multi-Rename's renames).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch: Option<u64>,
}

/// The lines of journal.jsonl.
#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
enum Line {
    Entry(Entry),
    /// More actions of an entry that is already there (a batch).
    More { id: u64, actions: Vec<Action>, items: u64 },
    /// An undo of entry `id`: the actions (by number) that are still open, and what was said.
    Undone { id: u64, time: i64, left: Vec<usize>, notes: Vec<String> },
}

/// How far an entry has been undone.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Undone {
    time: i64,
    left: Vec<usize>,
    notes: Vec<String>,
}

struct Record {
    entry: Entry,
    undone: Option<Undone>,
}

impl Record {
    /// The actions an undo would still try, by number.
    fn open(&self) -> Vec<usize> {
        match &self.undone {
            Some(u) => u.left.clone(),
            None => (0..self.entry.actions.len()).filter(|&i| self.entry.actions[i].can_undo()).collect(),
        }
    }
}

/// An entry as the list shows it (without its actions).
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub id: u64,
    pub time: i64,
    pub kind: Kind,
    pub who: String,
    pub what: String,
    pub place: String,
    pub items: u64,
    /// Steps written down.
    pub steps: u64,
    /// Steps that can't be undone (deleted for good, replaced without a kept copy).
    pub lost: u64,
    /// "done", "undone", or "partly" (undone as far as it was safe; the rest can be tried again).
    pub state: &'static str,
    /// Steps an undo would try now.
    pub open: u64,
    /// When it was undone, and what was left and why.
    pub undone_at: Option<i64>,
    pub notes: Vec<String>,
}

/// What an undo did.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UndoReport {
    pub id: u64,
    /// Steps reversed.
    pub undone: u64,
    /// Steps still open: something is in the way. Undo can be tried again.
    pub left: u64,
    /// What stayed as it is, and why.
    pub notes: Vec<String>,
    /// Folders whose contents changed, for the window to read again.
    pub places: Vec<String>,
}

/// Options > Journal.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// Entries older than this many days leave the journal (0: never).
    pub keep_days: u32,
    /// Keep replaced files in the holding folder.
    pub hold: bool,
    pub hold_bytes: u64,
    pub hold_days: u32,
}

impl Default for Options {
    fn default() -> Self {
        Options { keep_days: 30, hold: true, hold_bytes: 1 << 30, hold_days: 7 }
    }
}

impl Options {
    /// From settings.toml's `[journal]`: keepDays, hold, holdMb, holdDays.
    pub fn from_settings(settings: &Map<String, Value>) -> Options {
        let mut o = Options::default();
        let Some(j) = settings.get("journal") else { return o };
        let num = |key: &str| j.get(key).and_then(Value::as_f64).filter(|n| n.is_finite() && *n >= 0.0);
        if let Some(n) = num("keepDays") {
            o.keep_days = n as u32;
        }
        if let Some(b) = j.get("hold").and_then(Value::as_bool) {
            o.hold = b;
        }
        if let Some(n) = num("holdMb") {
            o.hold_bytes = (n * 1024.0 * 1024.0) as u64;
        }
        if let Some(n) = num("holdDays") {
            o.hold_days = n as u32;
        }
        o
    }
}

// ---------- Writing down what an operation does ----------

/// What became of the file that was in the way of a write.
#[derive(Debug, PartialEq, Eq)]
pub enum Replaced {
    /// There was no file there.
    Nothing,
    /// It is in the holding folder, at this path.
    Held(PathBuf),
    /// It is not kept: the write destroys it.
    Lost,
}

struct Hold {
    /// `holding/<entry id>`, made when the first file goes in.
    dir: PathBuf,
    /// The holding folder may grow to this.
    max: u64,
    /// What it holds now.
    used: u64,
    seq: u32,
}

/// Collects the actions of one operation. `Recorder::default()` is off: it writes nothing down
/// and keeps no replaced files, so an operation without a journal runs exactly as before.
#[derive(Default)]
pub struct Recorder {
    on: bool,
    id: u64,
    pub actions: Vec<Action>,
    pub dropped: u64,
    hold: Option<Hold>,
}

fn text(p: &Path) -> String {
    p.display().to_string()
}

fn modified_ms(meta: &fs::Metadata) -> Option<i64> {
    crate::file_ops::modified_ms(meta)
}

impl Recorder {
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Whether a file of this size that is about to be replaced would be kept.
    pub fn would_keep(&self, size: u64) -> bool {
        self.hold.as_ref().is_some_and(|h| size <= h.max)
    }

    fn push(&mut self, action: Action) {
        if !self.on {
            return;
        }
        if self.actions.len() < MAX_ACTIONS {
            self.actions.push(action);
        } else {
            self.dropped += 1;
        }
    }

    /// Call right before `target` is written or moved onto. A file that is there goes to the
    /// holding folder (or is noted as lost when nothing is kept). Folders are left alone.
    pub fn before_write(&mut self, target: &Path) -> Replaced {
        if !self.on {
            return Replaced::Nothing;
        }
        let Ok(meta) = fs::symlink_metadata(target) else { return Replaced::Nothing };
        if meta.is_dir() {
            return Replaced::Nothing;
        }
        let Some(hold) = &mut self.hold else { return Replaced::Lost };
        let size = meta.len();
        if size > hold.max {
            return Replaced::Lost;
        }
        if hold.used + size > hold.max {
            if let Some(root) = hold.dir.parent() {
                hold.used = make_room(root, hold.max.saturating_sub(size), Some(&hold.dir));
            }
            if hold.used + size > hold.max {
                return Replaced::Lost;
            }
        }
        if fs::create_dir_all(&hold.dir).is_err() {
            return Replaced::Lost;
        }
        hold.seq += 1;
        let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let kept = hold.dir.join(format!("{:04}_{name}", hold.seq));
        // The same drive: a rename. Another drive: a copy, and the write then replaces the file.
        let done = fs::rename(target, &kept).or_else(|_| crate::op_extra::copy_with_date(target, &kept).map(|_| ()));
        match done {
            Ok(()) => {
                hold.used += size;
                Replaced::Held(kept)
            }
            Err(_) => Replaced::Lost,
        }
    }

    /// The write didn't happen after all: the held file goes back.
    pub fn put_back(&mut self, target: &Path, replaced: Replaced) {
        if let Replaced::Held(kept) = replaced {
            if fs::symlink_metadata(target).is_ok() {
                let _ = fs::remove_file(&kept); // it was copied, and the file is still there
            } else if fs::rename(&kept, target).is_err() && crate::op_extra::copy_with_date(&kept, target).is_ok() {
                let _ = fs::remove_file(&kept);
            }
        }
    }

    fn held_text(&mut self, target: &Path, replaced: Replaced) -> Option<String> {
        match replaced {
            Replaced::Nothing => None,
            Replaced::Held(kept) => Some(text(&kept)),
            Replaced::Lost => {
                self.lost(target, "replaced");
                None
            }
        }
    }

    /// A file was written at `target` (after `before_write`).
    pub fn created(&mut self, target: &Path, replaced: Replaced) {
        if !self.on {
            return;
        }
        let held = self.held_text(target, replaced);
        let meta = fs::symlink_metadata(target).ok();
        self.push(Action::Created { path: text(target), size: meta.as_ref().map_or(0, fs::Metadata::len), modified: meta.as_ref().and_then(modified_ms), held });
    }

    /// An item went from `from` to `to` (after `before_write` for a file).
    pub fn moved(&mut self, from: &Path, to: &Path, dir: bool, replaced: Replaced) {
        if !self.on {
            return;
        }
        let held = self.held_text(to, replaced);
        self.push(Action::Moved { from: text(from), to: text(to), dir, held });
    }

    pub fn made_dir(&mut self, path: &Path) {
        self.push(Action::MadeDir { path: text(path) });
    }

    pub fn removed_dir(&mut self, path: &Path) {
        self.push(Action::RemovedDir { path: text(path) });
    }

    pub fn trashed(&mut self, path: &Path, dir: bool) {
        self.push(Action::Trashed { path: text(path), dir });
    }

    /// `path` is gone for good ("deleted", "replaced", "link").
    pub fn lost(&mut self, path: &Path, why: &str) {
        self.push(Action::Lost { path: text(path), why: why.to_string() });
    }

    /// `fs::create_dir_all`, writing down every level it makes.
    pub fn make_dirs(&mut self, path: &Path) -> io::Result<()> {
        if !self.on {
            return fs::create_dir_all(path);
        }
        let mut missing = Vec::new();
        let mut at = Some(path);
        while let Some(p) = at {
            if p.as_os_str().is_empty() || fs::symlink_metadata(p).is_ok() {
                break;
            }
            missing.push(p.to_path_buf());
            at = p.parent();
        }
        fs::create_dir_all(path)?;
        for p in missing.iter().rev() {
            self.made_dir(p);
        }
        Ok(())
    }

    /// From here on no replaced file is kept (they are written down as lost), and the clash
    /// question says so.
    pub fn keep_nothing(&mut self) {
        self.hold = None;
    }

    /// What the operation made must stay, because where it came from is gone (items moved out
    /// of an archive): its files and folders are written down as not undoable.
    pub fn seal(&mut self, why: &str) {
        for a in &mut self.actions {
            if let Action::Created { path, .. } | Action::MadeDir { path } = a {
                *a = Action::Lost { path: std::mem::take(path), why: why.to_string() };
            }
        }
    }

    /// Whether anything was written down.
    pub fn is_empty(&self) -> bool {
        self.actions.is_empty() && self.dropped == 0
    }
}

// ---------- The holding folder ----------

fn dir_size(dir: &Path) -> u64 {
    let Ok(read) = fs::read_dir(dir) else { return 0 };
    read.filter_map(Result::ok)
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => dir_size(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

/// The holding folder's sub-folders (one per entry), oldest first: (entry id, path, bytes).
fn held_folders(root: &Path) -> Vec<(u64, PathBuf, u64)> {
    let Ok(read) = fs::read_dir(root) else { return Vec::new() };
    let mut out: Vec<(u64, PathBuf, u64)> = read
        .filter_map(Result::ok)
        .filter_map(|e| {
            let id = e.file_name().to_string_lossy().parse::<u64>().ok()?;
            let path = e.path();
            let size = dir_size(&path);
            Some((id, path, size))
        })
        .collect();
    out.sort_by_key(|(id, _, _)| *id);
    out
}

/// Removes the oldest held folders until at most `max` bytes are held (never `keep`). Returns
/// what is held afterwards.
fn make_room(root: &Path, max: u64, keep: Option<&Path>) -> u64 {
    let folders = held_folders(root);
    let mut used: u64 = folders.iter().map(|(_, _, size)| size).sum();
    for (_, path, size) in &folders {
        if used <= max {
            break;
        }
        if keep == Some(path.as_path()) {
            continue;
        }
        if fs::remove_dir_all(path).is_ok() {
            used -= size;
        }
    }
    used
}

/// Drops held folders older than `days` (0: no age limit), then the oldest until `max` fits.
fn prune_holding(root: &Path, max: u64, days: u32, now: i64) -> u64 {
    if days > 0 {
        let oldest = now - i64::from(days) * 86_400_000;
        for (id, path, _) in held_folders(root) {
            if time_of(id) < oldest {
                let _ = fs::remove_dir_all(path);
            }
        }
    }
    make_room(root, max, None)
}

// ---------- The journal ----------

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

static LAST_ID: AtomicU64 = AtomicU64::new(0);

/// A new entry id: the time in milliseconds times 1000, plus a part that tells two programs
/// (the window and catamaran-mcp) and two entries of the same millisecond apart.
fn new_id() -> u64 {
    let fresh = now_ms().max(0) as u64 * 1000 + u64::from(std::process::id() % 1000);
    let mut last = LAST_ID.load(Ordering::SeqCst);
    loop {
        let next = fresh.max(last + 1);
        match LAST_ID.compare_exchange(last, next, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => return next,
            Err(seen) => last = seen,
        }
    }
}

fn time_of(id: u64) -> i64 {
    (id / 1000) as i64
}

/// "report.txt", or "report.txt and 2 more": the names of an operation's items, for the list.
pub fn describe<S: AsRef<str>>(paths: &[S]) -> String {
    let name = |p: &str| Path::new(p).file_name().map_or_else(|| p.to_string(), |n| n.to_string_lossy().into_owned());
    match paths {
        [] => String::new(),
        [one] => name(one.as_ref()),
        [first, rest @ ..] => format!("{} and {} more", name(first.as_ref()), rest.len()),
    }
}

/// The journal of one config folder.
pub struct Journal {
    dir: PathBuf,
    pub options: Options,
}

impl Journal {
    /// The journal in `config_dir`, with Options > Journal from settings.toml there.
    pub fn open(config_dir: &Path) -> Journal {
        let settings = crate::settings::read_settings(config_dir).unwrap_or_default();
        Journal { dir: config_dir.to_path_buf(), options: Options::from_settings(&settings) }
    }

    pub fn at(config_dir: &Path, options: Options) -> Journal {
        Journal { dir: config_dir.to_path_buf(), options }
    }

    fn file(&self) -> PathBuf {
        self.dir.join(FILE)
    }

    /// Where replaced files are kept.
    pub fn holding(&self) -> PathBuf {
        self.dir.join(HOLDING)
    }

    /// A recorder for a new operation. Old held files leave the holding folder first.
    pub fn recorder(&self) -> Recorder {
        let id = new_id();
        let root = self.holding();
        let hold = self.options.hold.then(|| {
            let used = prune_holding(&root, self.options.hold_bytes, self.options.hold_days, now_ms());
            Hold { dir: root.join(id.to_string()), max: self.options.hold_bytes, used, seq: 0 }
        });
        if hold.is_none() && root.is_dir() {
            prune_holding(&root, u64::MAX, self.options.hold_days, now_ms());
        }
        Recorder { on: true, id, actions: Vec::new(), dropped: 0, hold }
    }

    fn append(&self, line: &Line) -> Result<(), String> {
        let mut text = serde_json::to_string(line).map_err(|e| e.to_string())?;
        text.push('\n');
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let mut file = fs::OpenOptions::new().create(true).append(true).open(self.file()).map_err(|e| format!("{}: {e}", self.file().display()))?;
        file.write_all(text.as_bytes()).map_err(|e| e.to_string())
    }

    fn read(&self) -> Vec<Record> {
        let Ok(file) = fs::File::open(self.file()) else { return Vec::new() };
        let mut out: Vec<Record> = Vec::new();
        for line in io::BufReader::new(file).lines().map_while(Result::ok) {
            // A line that can't be read (cut off by a crash) is skipped.
            let Ok(line) = serde_json::from_str::<Line>(&line) else { continue };
            match line {
                Line::Entry(entry) => out.push(Record { entry, undone: None }),
                Line::More { id, mut actions, items } => {
                    if let Some(r) = out.iter_mut().find(|r| r.entry.id == id) {
                        r.entry.actions.append(&mut actions);
                        r.entry.items += items;
                    }
                }
                Line::Undone { id, time, left, notes } => {
                    if let Some(r) = out.iter_mut().find(|r| r.entry.id == id) {
                        r.undone = Some(Undone { time, left, notes });
                    }
                }
            }
        }
        out
    }

    /// Entries older than Options allows leave the file (it is written anew without them).
    fn trim(&self) {
        if self.options.keep_days == 0 {
            return;
        }
        let oldest = now_ms() - i64::from(self.options.keep_days) * 86_400_000;
        // Only the first line needs a look: the file is in order of time.
        let first_is_old = fs::File::open(self.file()).ok().and_then(|f| io::BufReader::new(f).lines().next()?.ok()).is_some_and(|line| {
            matches!(serde_json::from_str::<Line>(&line), Ok(Line::Entry(e)) if e.time < oldest)
        });
        if !first_is_old {
            return;
        }
        let mut text = String::new();
        for r in self.read().into_iter().filter(|r| r.entry.time >= oldest) {
            let id = r.entry.id;
            if let Ok(line) = serde_json::to_string(&Line::Entry(r.entry)) {
                text.push_str(&line);
                text.push('\n');
            }
            if let Some(u) = r.undone {
                if let Ok(line) = serde_json::to_string(&Line::Undone { id, time: u.time, left: u.left, notes: u.notes }) {
                    text.push_str(&line);
                    text.push('\n');
                }
            }
        }
        let part = self.dir.join(format!("{FILE}.part"));
        if fs::write(&part, text).is_ok() && fs::rename(&part, self.file()).is_err() {
            let _ = fs::remove_file(&part);
        }
    }

    /// Adds what `recorder` wrote down as one entry (or to the entry of the same `batch`).
    /// Nothing written down: no entry. Returns the entry's id.
    #[allow(clippy::too_many_arguments)]
    pub fn add(&self, kind: Kind, who: &str, what: String, place: &str, items: u64, recorder: Recorder, batch: Option<u64>) -> Option<u64> {
        if !recorder.on || recorder.is_empty() {
            return None;
        }
        self.trim();
        if let Some(b) = batch {
            let found = self.read().into_iter().rev().find(|r| r.entry.batch == Some(b) && r.undone.is_none()).map(|r| r.entry.id);
            if let Some(id) = found {
                self.append(&Line::More { id, actions: recorder.actions, items }).ok()?;
                return Some(id);
            }
        }
        let entry = Entry { id: recorder.id, time: now_ms(), kind, who: who.to_string(), what, place: place.to_string(), items, actions: recorder.actions, dropped: recorder.dropped, batch };
        let id = entry.id;
        self.append(&Line::Entry(entry)).ok()?;
        Some(id)
    }

    /// The entries, newest first.
    pub fn list(&self) -> Vec<Info> {
        let mut out: Vec<Info> = self
            .read()
            .iter()
            .map(|r| {
                let e = &r.entry;
                let open = r.open().len() as u64;
                let lost = e.actions.iter().filter(|a| !a.can_undo()).count() as u64 + e.dropped;
                Info {
                    id: e.id,
                    time: e.time,
                    kind: e.kind,
                    who: e.who.clone(),
                    what: e.what.clone(),
                    place: e.place.clone(),
                    items: e.items,
                    steps: e.actions.len() as u64 + e.dropped,
                    lost,
                    state: match &r.undone {
                        None => "done",
                        Some(u) if u.left.is_empty() => "undone",
                        Some(_) => "partly",
                    },
                    open,
                    undone_at: r.undone.as_ref().map(|u| u.time),
                    notes: r.undone.as_ref().map(|u| u.notes.clone()).unwrap_or_default(),
                }
            })
            .collect();
        out.reverse();
        out
    }

    /// The newest entry that an undo could still do something for.
    pub fn last_undoable(&self) -> Option<u64> {
        self.read().iter().rev().find(|r| r.undone.is_none() && !r.open().is_empty()).map(|r| r.entry.id)
    }

    /// Every entry's id with the paths it touched.
    pub fn all_paths(&self) -> Vec<(u64, Vec<String>)> {
        self.read().iter().map(|r| (r.entry.id, r.entry.actions.iter().flat_map(|a| a.paths()).map(str::to_string).collect())).collect()
    }

    /// Every path entry `id` touched (for a caller that must check where an undo would write).
    pub fn paths_of(&self, id: u64) -> Option<Vec<String>> {
        let records = self.read();
        let r = records.iter().find(|r| r.entry.id == id)?;
        Some(r.entry.actions.iter().flat_map(|a| a.paths()).map(str::to_string).collect())
    }

    /// Reverses entry `id` as far as that is safe (see the top of this file).
    pub fn undo(&self, id: u64) -> Result<UndoReport, String> {
        let records = self.read();
        let record = records.iter().find(|r| r.entry.id == id).ok_or("This journal entry is gone.")?;
        let open = record.open();
        if open.is_empty() {
            return Err(match &record.undone {
                Some(_) => "This operation was already undone.".into(),
                None => "Nothing of this operation can be undone.".into(),
            });
        }
        let mut report = UndoReport { id, ..UndoReport::default() };
        let mut left = Vec::new();
        let mut places: Vec<String> = Vec::new();
        let mut touched = |p: &str| {
            if let Some(parent) = Path::new(p).parent() {
                let parent = text(parent);
                if !places.contains(&parent) {
                    places.push(parent);
                }
            }
        };
        for &i in open.iter().rev() {
            let action = &record.entry.actions[i];
            match reverse(action, record.entry.time) {
                Outcome::Done => {
                    report.undone += 1;
                    action.paths().into_iter().for_each(&mut touched);
                }
                Outcome::Wait(note) => {
                    left.push(i);
                    report.notes.push(note);
                }
                Outcome::Never(note) => report.notes.push(note),
            }
        }
        left.reverse();
        if record.entry.dropped > 0 {
            report.notes.push(format!("{} more steps of this operation were not written down and stay as they are.", record.entry.dropped));
        }
        let lost = record.entry.actions.iter().filter(|a| !a.can_undo()).count();
        if lost > 0 && record.undone.is_none() {
            report.notes.push(format!("{lost} item(s) were deleted for good or replaced without a kept copy: they can't come back."));
        }
        report.left = left.len() as u64;
        report.places = places;
        // An emptied holding folder of this entry goes.
        let _ = fs::remove_dir(self.holding().join(id.to_string()));
        self.append(&Line::Undone { id, time: now_ms(), left, notes: report.notes.clone() })?;
        Ok(report)
    }
}

// ---------- Reversing one action ----------

enum Outcome {
    Done,
    /// Not now: something is in the way. The step stays open.
    Wait(String),
    /// Not ever: what it needs is gone.
    Never(String),
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    if fs::symlink_metadata(from)?.is_dir() {
        fs::create_dir(to)?;
        for item in fs::read_dir(from)? {
            let item = item?;
            copy_tree(&item.path(), &to.join(item.file_name()))?;
        }
        Ok(())
    } else {
        crate::op_extra::copy_with_date(from, to).map(|_| ())
    }
}

/// Moves `from` to the free place `to`, also across drives.
fn move_item(from: &Path, to: &Path) -> io::Result<()> {
    match fs::rename(from, to) {
        Err(e) if crate::file_ops::is_cross_device(&e) => {
            copy_tree(from, to)?;
            if fs::symlink_metadata(from)?.is_dir() {
                fs::remove_dir_all(from)
            } else {
                fs::remove_file(from)
            }
        }
        other => other,
    }
}

/// Two spellings of one place where names ignore letter case (Windows, macOS); never elsewhere.
fn same_but_for_case(a: &Path, b: &Path) -> bool {
    if !cfg!(any(windows, target_os = "macos")) {
        return false;
    }
    let low = |p: &Path| p.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect::<Vec<_>>();
    low(a) == low(b)
}

/// Brings a held file back to `path` (which must be free). The note says why not.
fn bring_back(held: &str, path: &Path) -> Option<String> {
    let kept = Path::new(held);
    if fs::symlink_metadata(kept).is_err() {
        return Some(format!("{}: the file that was replaced here is no longer kept", path.display()));
    }
    move_item(kept, path).err().map(|e| format!("{}: the replaced file couldn't be put back ({}); it is kept at {held}", path.display(), crate::file_ops::describe(&e)))
}

fn reverse(action: &Action, entry_time: i64) -> Outcome {
    match action {
        Action::Created { path, size, modified, held } => {
            let p = Path::new(path);
            let Ok(meta) = fs::symlink_metadata(p) else {
                // Already gone. A replaced file can still come back.
                return match held.as_deref().and_then(|h| bring_back(h, p)) {
                    Some(note) => Outcome::Never(note),
                    None => Outcome::Done,
                };
            };
            if meta.is_dir() || meta.len() != *size || modified_ms(&meta) != *modified {
                return Outcome::Wait(format!("{path}: changed since, left as it is"));
            }
            if let Some(h) = held {
                if fs::symlink_metadata(h).is_err() {
                    return Outcome::Never(format!("{path}: the file that was replaced here is no longer kept, so the new one stays"));
                }
            }
            crate::file_ops::make_writable(p);
            if let Err(e) = fs::remove_file(p) {
                return Outcome::Wait(format!("{path}: {}", crate::file_ops::describe(&e)));
            }
            match held.as_deref().and_then(|h| bring_back(h, p)) {
                Some(note) => Outcome::Never(note),
                None => Outcome::Done,
            }
        }
        Action::MadeDir { path } => match fs::remove_dir(path) {
            Ok(()) => Outcome::Done,
            Err(_) if fs::symlink_metadata(path).is_err() => Outcome::Done,
            Err(_) if fs::read_dir(path).is_ok_and(|mut r| r.next().is_some()) => Outcome::Wait(format!("{path}: not empty, left as it is")),
            Err(e) => Outcome::Wait(format!("{path}: {}", crate::file_ops::describe(&e))),
        },
        Action::Moved { from, to, held, .. } => {
            let (from_p, to_p) = (Path::new(from), Path::new(to));
            if fs::symlink_metadata(to_p).is_err() {
                return Outcome::Never(format!("{to}: no longer there, so it can't go back to {from}"));
            }
            // A change of letter case only ("readme" -> "README") finds itself at the old name.
            let same_item = same_but_for_case(from_p, to_p);
            if !same_item && fs::symlink_metadata(from_p).is_ok() {
                return Outcome::Wait(format!("{from}: something else is there now, so {to} stays where it is"));
            }
            if let Some(parent) = from_p.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Err(e) = move_item(to_p, from_p) {
                return Outcome::Wait(format!("{to}: {}", crate::file_ops::describe(&e)));
            }
            match held.as_deref().and_then(|h| bring_back(h, to_p)) {
                Some(note) => Outcome::Never(note),
                None => Outcome::Done,
            }
        }
        Action::RemovedDir { path } => match fs::create_dir_all(path) {
            Ok(()) => Outcome::Done,
            Err(e) => Outcome::Wait(format!("{path}: {}", crate::file_ops::describe(&e))),
        },
        Action::Trashed { path, .. } => {
            if fs::symlink_metadata(path).is_ok() {
                return Outcome::Wait(format!("{path}: something else is there now, so the deleted item stays in the Recycle Bin"));
            }
            match restore_from_bin(Path::new(path), entry_time) {
                Ok(true) => Outcome::Done,
                Ok(false) => Outcome::Never(format!("{path}: no longer in the Recycle Bin")),
                Err(e) => Outcome::Wait(format!("{path}: {e}")),
            }
        }
        Action::Lost { .. } => Outcome::Never(String::new()),
    }
}

/// Restores the item deleted from `path` around `deleted_ms` from the Recycle Bin. Ok(false):
/// it isn't there.
#[cfg(any(windows, all(unix, not(target_os = "macos"), not(target_os = "ios"), not(target_os = "android"))))]
fn restore_from_bin(path: &Path, deleted_ms: i64) -> Result<bool, String> {
    let items = trash::os_limited::list().map_err(|e| e.to_string())?;
    let same = |a: &Path, b: &Path| a == b || a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase();
    // Several deleted items may have had this path: the one deleted nearest to the entry's time.
    let wanted = deleted_ms / 1000;
    let best = items.into_iter().filter(|i| same(&i.original_path(), path)).min_by_key(|i| (i.time_deleted - wanted).abs());
    match best {
        Some(item) => trash::os_limited::restore_all([item]).map(|()| true).map_err(|e| e.to_string()),
        None => Ok(false),
    }
}

#[cfg(not(any(windows, all(unix, not(target_os = "macos"), not(target_os = "ios"), not(target_os = "android")))))]
fn restore_from_bin(_path: &Path, _deleted_ms: i64) -> Result<bool, String> {
    Err("items can't be taken back out of the Trash on this system: open the Trash and put it back from there".into())
}

// ---------- The small operations, written down ----------

/// `file_ops::make_folder`, written down: every level that was made.
pub fn make_folder(parent: &Path, name: &str, recorder: &mut Recorder) -> Result<String, crate::file_ops::OpError> {
    // The levels that are missing now are the ones the call makes.
    let mut missing = Vec::new();
    let mut at = parent.to_path_buf();
    for part in name.trim().split(['/', '\\']).filter(|p| !p.is_empty()) {
        at.push(part);
        if fs::symlink_metadata(&at).is_err() {
            missing.push(at.clone());
        }
    }
    let first = crate::file_ops::make_folder(parent, name)?;
    for p in &missing {
        if p.is_dir() {
            recorder.made_dir(p);
        }
    }
    Ok(first)
}

/// `file_ops::make_file`, written down when the file is new.
pub fn make_file(parent: &Path, name: &str, recorder: &mut Recorder) -> Result<String, crate::file_ops::OpError> {
    let target = parent.join(name.trim());
    let was_there = fs::symlink_metadata(&target).is_ok();
    let done = crate::file_ops::make_file(parent, name)?;
    if !was_there {
        recorder.created(&target, Replaced::Nothing);
    }
    Ok(done)
}

/// `file_ops::rename_item`, written down.
pub fn rename_item(path: &Path, new_name: &str, recorder: &mut Recorder) -> Result<String, crate::file_ops::OpError> {
    let dir = fs::symlink_metadata(path).is_ok_and(|m| m.is_dir());
    let done = crate::file_ops::rename_item(path, new_name)?;
    let to = path.with_file_name(&done);
    if to != path {
        recorder.moved(path, &to, dir, Replaced::Nothing);
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_ops::{delete_recorded, transfer_items, Answer, Conflict, Job, Mode, Overwrite, Progress};
    use crate::op_extra::Extra;
    use std::sync::atomic::AtomicBool;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("catamaran-journal-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("config")).unwrap();
        fs::create_dir_all(dir.join("a")).unwrap();
        fs::create_dir_all(dir.join("b")).unwrap();
        dir
    }

    fn journal(dir: &Path) -> Journal {
        Journal::at(&dir.join("config"), Options::default())
    }

    fn put(path: &Path, text: &str) {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p).unwrap();
        }
        fs::write(path, text).unwrap();
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    fn s(p: &Path) -> String {
        p.display().to_string()
    }

    fn read_bytes(path: &Path) -> Vec<u8> {
        fs::read(path).unwrap()
    }

    /// Copies or moves `sources` into `dest` with a recorder of `j`, and adds the entry.
    fn transfer(j: &Journal, sources: &[PathBuf], dest: &Path, mode: Mode, overwrite: Overwrite) -> u64 {
        let cancel = AtomicBool::new(false);
        let mut report = |_: &Progress| {};
        let mut ask = |_: &Conflict| Answer::Overwrite;
        let mut job = Job::new(overwrite, &cancel, &mut report, &mut ask);
        job.journal = j.recorder();
        let sources: Vec<String> = sources.iter().map(|p| s(p)).collect();
        transfer_items(&sources, dest, mode, None, &mut job).unwrap();
        assert!(job.summary.errors.is_empty(), "{:?}", job.summary.errors);
        let recorder = std::mem::take(&mut job.journal);
        let kind = if mode == Mode::Copy { Kind::Copy } else { Kind::Move };
        j.add(kind, "window", describe(&sources), &s(dest), sources.len() as u64, recorder, None).expect("an entry")
    }

    /// A job with a recorder of `j`, run through `work`; what it wrote down becomes an entry.
    fn with_job(j: &Journal, kind: Kind, overwrite: Overwrite, work: impl FnOnce(&mut Job)) -> Option<u64> {
        let cancel = AtomicBool::new(false);
        let mut report = |_: &Progress| {};
        let mut ask = |_: &Conflict| Answer::Overwrite;
        let mut job = Job::new(overwrite, &cancel, &mut report, &mut ask);
        job.journal = j.recorder();
        if kind == Kind::Tool {
            job.track_written();
        }
        work(&mut job);
        job.record_written();
        assert!(job.summary.errors.is_empty(), "{:?}", job.summary.errors);
        j.add(kind, "window", "test".into(), "", 1, std::mem::take(&mut job.journal), None)
    }

    #[test]
    fn packing_is_undone_by_removing_the_archive_and_unpacking_by_removing_the_files() {
        use crate::archive;
        let dir = scratch("pack");
        put(&dir.join("a/one.txt"), "one");
        put(&dir.join("a/sub/two.txt"), "two");
        put(&dir.join("b/old.zip"), "an older file of that name");
        let j = journal(&dir);
        let zip = dir.join("b/old.zip");
        let sources = [s(&dir.join("a/one.txt")), s(&dir.join("a/sub"))];
        let pack = with_job(&j, Kind::Pack, Overwrite::Replace, |job| archive::pack_items(&sources, &zip, &archive::Options::default(), job).unwrap()).unwrap();
        assert_ne!(read_bytes(&zip), b"an older file of that name");

        let out = dir.join("b/out");
        fs::create_dir_all(&out).unwrap();
        let unpack = with_job(&j, Kind::Unpack, Overwrite::Skip, |job| archive::unpack_all(&zip, &out, None, job).unwrap()).unwrap();
        assert_eq!(read(&out.join("sub/two.txt")), "two");

        let report = j.undo(unpack).unwrap();
        assert_eq!(report.left, 0, "{:?}", report.notes);
        assert!(fs::read_dir(&out).unwrap().next().is_none(), "the files and the folders that were made are gone");
        let report = j.undo(pack).unwrap();
        assert_eq!((report.undone, report.left), (1, 0), "{:?}", report.notes);
        assert_eq!(read(&zip), "an older file of that name", "the replaced file is back");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn moving_into_an_archive_can_never_be_undone() {
        use crate::archive;
        let dir = scratch("packtake");
        put(&dir.join("a/one.txt"), "one");
        let j = journal(&dir);
        let zip = dir.join("b/taken.zip");
        let sources = [s(&dir.join("a/one.txt"))];
        let id = with_job(&j, Kind::Pack, Overwrite::Replace, |job| archive::pack_and_take(&sources, &zip, &archive::Options::default(), job).unwrap()).unwrap();
        assert!(!dir.join("a/one.txt").exists() && zip.exists());
        let info = &j.list()[0];
        assert_eq!((info.open, info.lost), (0, 1), "the original is gone; the archive is the only copy");
        assert!(j.undo(id).is_err());
        assert_eq!(j.last_undoable(), None);
        assert!(zip.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_came_out_of_an_archive_for_good_is_sealed() {
        let dir = scratch("seal");
        let j = journal(&dir);
        put(&dir.join("b/there.txt"), "old");
        let mut r = j.recorder();
        r.keep_nothing();
        assert!(!r.would_keep(1));
        r.make_dirs(&dir.join("b/x")).unwrap();
        let replaced = r.before_write(&dir.join("b/there.txt"));
        assert_eq!(replaced, Replaced::Lost);
        put(&dir.join("b/there.txt"), "new");
        r.created(&dir.join("b/there.txt"), replaced);
        r.seal("moved out of an archive");
        let id = j.add(Kind::Unpack, "window", "x".into(), "", 1, r, None).unwrap();
        assert_eq!(j.list()[0].open, 0);
        assert!(j.undo(id).is_err());
        assert_eq!(read(&dir.join("b/there.txt")), "new");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn files_a_tool_makes_are_written_down_and_removed_by_undo() {
        let dir = scratch("tool");
        put(&dir.join("a/big.bin"), &"x".repeat(2500));
        put(&dir.join("b/big.bin.crc"), "an older crc file");
        let j = journal(&dir);
        let id = with_job(&j, Kind::Tool, Overwrite::Replace, |job| crate::split::split_file(&dir.join("a/big.bin"), &dir.join("b"), 1000, job)).unwrap();
        assert!(dir.join("b/big.bin.001").exists() && dir.join("b/big.bin.003").exists());
        let info = &j.list()[0];
        assert_eq!((info.steps, info.lost), (5, 1), "three parts and the crc file; the crc file that was there is lost");
        // One part is changed afterwards: it stays.
        put(&dir.join("b/big.bin.002"), "changed");
        let report = j.undo(id).unwrap();
        assert_eq!((report.undone, report.left), (3, 1), "{:?}", report.notes);
        assert!(!dir.join("b/big.bin.001").exists() && !dir.join("b/big.bin.crc").exists());
        assert_eq!(read(&dir.join("b/big.bin.002")), "changed");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_tool_target_that_was_not_written_is_left_out() {
        let dir = scratch("toolskip");
        put(&dir.join("b/kept.txt"), "as it was");
        let j = journal(&dir);
        // The tool asks where to write, then fails before writing: the old file is as it was.
        let id = with_job(&j, Kind::Tool, Overwrite::Replace, |job| {
            let _ = job.resolve("source", 1, None, &dir.join("b/kept.txt"));
            let _ = job.resolve("source", 1, None, &dir.join("b/never-made.txt"));
        });
        assert_eq!(id, None, "nothing was written, so there is no entry");
        assert_eq!(read(&dir.join("b/kept.txt")), "as it was");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_copy_is_undone_by_removing_the_copies() {
        let dir = scratch("copy");
        put(&dir.join("a/one.txt"), "one");
        put(&dir.join("a/tree/two.txt"), "two");
        put(&dir.join("a/tree/deep/three.txt"), "three");
        let j = journal(&dir);
        let id = transfer(&j, &[dir.join("a/one.txt"), dir.join("a/tree")], &dir.join("b"), Mode::Copy, Overwrite::Skip);

        let list = j.list();
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].kind, list[0].who.as_str(), list[0].what.as_str(), list[0].items, list[0].state), (Kind::Copy, "window", "one.txt and 1 more", 2, "done"));
        assert_eq!(list[0].steps, 5, "three files and two folders");
        assert_eq!(j.last_undoable(), Some(id));

        let report = j.undo(id).unwrap();
        assert_eq!((report.undone, report.left), (5, 0), "{:?}", report.notes);
        assert!(report.notes.is_empty());
        assert!(!dir.join("b/one.txt").exists() && !dir.join("b/tree").exists());
        assert!(report.places.contains(&s(&dir.join("b"))));
        // The originals are untouched.
        assert_eq!(read(&dir.join("a/tree/deep/three.txt")), "three");
        assert_eq!(j.list()[0].state, "undone");
        assert_eq!(j.last_undoable(), None);
        assert!(j.undo(id).is_err(), "already undone");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_copy_changed_since_stays_and_is_named() {
        let dir = scratch("changed");
        put(&dir.join("a/keep.txt"), "keep");
        put(&dir.join("a/tree/edit.txt"), "edit");
        put(&dir.join("a/tree/same.txt"), "same");
        let j = journal(&dir);
        let id = transfer(&j, &[dir.join("a/keep.txt"), dir.join("a/tree")], &dir.join("b"), Mode::Copy, Overwrite::Skip);
        // The user works on one copy and adds a file of their own beside it.
        put(&dir.join("b/tree/edit.txt"), "edited afterwards");
        put(&dir.join("b/tree/mine.txt"), "mine");

        let report = j.undo(id).unwrap();
        assert_eq!(report.undone, 2, "keep.txt and same.txt went: {:?}", report.notes);
        assert_eq!(report.left, 2, "the changed file and its folder stay open");
        assert!(report.notes.iter().any(|n| n.contains("edit.txt") && n.contains("changed since")));
        assert!(report.notes.iter().any(|n| n.contains("tree") && n.contains("not empty")));
        assert_eq!(read(&dir.join("b/tree/edit.txt")), "edited afterwards");
        assert!(dir.join("b/tree/mine.txt").exists() && !dir.join("b/tree/same.txt").exists() && !dir.join("b/keep.txt").exists());
        let info = &j.list()[0];
        assert_eq!((info.state, info.open), ("partly", 2));

        // Once the user's files are out of the way, a second undo finishes it.
        fs::remove_file(dir.join("b/tree/mine.txt")).unwrap();
        fs::remove_file(dir.join("b/tree/edit.txt")).unwrap();
        let again = j.undo(id).unwrap();
        assert_eq!((again.undone, again.left), (2, 0), "{:?}", again.notes);
        assert!(!dir.join("b/tree").exists());
        assert_eq!(j.list()[0].state, "undone");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_move_is_undone_by_moving_back() {
        let dir = scratch("move");
        put(&dir.join("a/one.txt"), "one");
        put(&dir.join("a/tree/two.txt"), "two");
        let j = journal(&dir);
        let id = transfer(&j, &[dir.join("a/one.txt"), dir.join("a/tree")], &dir.join("b"), Mode::Move, Overwrite::Skip);
        assert!(!dir.join("a/one.txt").exists() && dir.join("b/tree/two.txt").exists());
        // A moved file that was edited afterwards still goes back: nothing is lost by that.
        put(&dir.join("b/one.txt"), "one, edited");

        let report = j.undo(id).unwrap();
        assert_eq!(report.left, 0, "{:?}", report.notes);
        assert_eq!(read(&dir.join("a/one.txt")), "one, edited");
        assert_eq!(read(&dir.join("a/tree/two.txt")), "two");
        assert!(!dir.join("b/one.txt").exists() && !dir.join("b/tree").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_move_into_an_existing_folder_is_undone_file_by_file() {
        let dir = scratch("merge");
        put(&dir.join("a/tree/new.txt"), "new");
        put(&dir.join("a/tree/sub/deep.txt"), "deep");
        put(&dir.join("b/tree/old.txt"), "old");
        let j = journal(&dir);
        let id = transfer(&j, &[dir.join("a/tree")], &dir.join("b"), Mode::Move, Overwrite::Skip);
        assert!(!dir.join("a/tree").exists(), "the emptied source folder went");
        assert!(dir.join("b/tree/new.txt").exists() && dir.join("b/tree/sub/deep.txt").exists());

        let report = j.undo(id).unwrap();
        assert_eq!(report.left, 0, "{:?}", report.notes);
        assert_eq!(read(&dir.join("a/tree/new.txt")), "new");
        assert_eq!(read(&dir.join("a/tree/sub/deep.txt")), "deep");
        assert_eq!(read(&dir.join("b/tree/old.txt")), "old", "what was there before stays");
        assert!(!dir.join("b/tree/new.txt").exists() && !dir.join("b/tree/sub").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_moved_item_stays_when_its_old_place_is_taken_or_it_is_gone() {
        let dir = scratch("taken");
        put(&dir.join("a/one.txt"), "one");
        put(&dir.join("a/two.txt"), "two");
        let j = journal(&dir);
        let id = transfer(&j, &[dir.join("a/one.txt"), dir.join("a/two.txt")], &dir.join("b"), Mode::Move, Overwrite::Skip);
        put(&dir.join("a/one.txt"), "someone else's"); // the old place is taken
        fs::remove_file(dir.join("b/two.txt")).unwrap(); // the moved file is gone

        let report = j.undo(id).unwrap();
        assert_eq!((report.undone, report.left), (0, 1));
        assert!(report.notes.iter().any(|n| n.contains("one.txt") && n.contains("something else is there now")));
        assert!(report.notes.iter().any(|n| n.contains("two.txt") && n.contains("no longer there")));
        assert_eq!(read(&dir.join("a/one.txt")), "someone else's");
        assert_eq!(read(&dir.join("b/one.txt")), "one");
        assert_eq!(j.list()[0].state, "partly");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_replaced_file_is_kept_and_comes_back() {
        let dir = scratch("replace");
        put(&dir.join("a/doc.txt"), "the new text");
        put(&dir.join("b/doc.txt"), "the old text");
        put(&dir.join("a/gone.txt"), "moved over");
        put(&dir.join("b/gone.txt"), "was here");
        let j = journal(&dir);
        let copy = transfer(&j, &[dir.join("a/doc.txt")], &dir.join("b"), Mode::Copy, Overwrite::Replace);
        assert_eq!(read(&dir.join("b/doc.txt")), "the new text");
        let held: Vec<_> = fs::read_dir(j.holding().join(copy.to_string())).unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(held.len(), 1);
        assert_eq!(read(&held[0]), "the old text");
        assert_eq!(j.list()[0].lost, 0, "nothing was lost");

        let mv = transfer(&j, &[dir.join("a/gone.txt")], &dir.join("b"), Mode::Move, Overwrite::Replace);
        assert_eq!(read(&dir.join("b/gone.txt")), "moved over");

        let report = j.undo(mv).unwrap();
        assert_eq!(report.left, 0, "{:?}", report.notes);
        assert_eq!(read(&dir.join("a/gone.txt")), "moved over");
        assert_eq!(read(&dir.join("b/gone.txt")), "was here");

        let report = j.undo(copy).unwrap();
        assert_eq!((report.undone, report.left), (1, 0), "{:?}", report.notes);
        assert_eq!(read(&dir.join("b/doc.txt")), "the old text");
        assert!(!j.holding().join(copy.to_string()).exists(), "the emptied holding folder went");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn without_holding_a_replaced_file_is_written_down_as_lost() {
        let dir = scratch("nohold");
        put(&dir.join("a/doc.txt"), "the new text");
        put(&dir.join("b/doc.txt"), "the old text");
        let j = Journal::at(&dir.join("config"), Options { hold: false, ..Options::default() });
        assert!(!j.recorder().would_keep(1));
        let id = transfer(&j, &[dir.join("a/doc.txt")], &dir.join("b"), Mode::Copy, Overwrite::Replace);
        let info = &j.list()[0];
        assert_eq!((info.steps, info.lost), (2, 1));
        assert!(!j.holding().exists());
        // The undo removes the copy and says what can't come back.
        let report = j.undo(id).unwrap();
        assert_eq!(report.undone, 1);
        assert!(report.notes.iter().any(|n| n.contains("can't come back")), "{:?}", report.notes);
        assert!(!dir.join("b/doc.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_bigger_than_the_holding_limit_is_not_kept_and_old_ones_make_room() {
        let dir = scratch("limit");
        let j = Journal::at(&dir.join("config"), Options { hold_bytes: 10, ..Options::default() });
        put(&dir.join("b/big.txt"), "more than ten bytes");
        put(&dir.join("b/s1.txt"), "123456");
        put(&dir.join("b/s2.txt"), "abcdef");
        let mut r = j.recorder();
        assert!(r.would_keep(10) && !r.would_keep(11));
        assert_eq!(r.before_write(&dir.join("b/big.txt")), Replaced::Lost);
        assert!(dir.join("b/big.txt").exists(), "a file that isn't kept stays for the write to replace");
        let first = match r.before_write(&dir.join("b/s1.txt")) {
            Replaced::Held(p) => p,
            other => panic!("{other:?}"),
        };
        assert!(first.exists() && !dir.join("b/s1.txt").exists());
        // A later operation needs the room: the older held file goes.
        let mut later = j.recorder();
        assert!(matches!(later.before_write(&dir.join("b/s2.txt")), Replaced::Held(_)));
        assert!(!first.exists(), "the oldest held file made room");
        // Put back when the write didn't happen.
        put(&dir.join("b/s3.txt"), "xyz");
        let kept = later.before_write(&dir.join("b/s3.txt"));
        later.put_back(&dir.join("b/s3.txt"), kept);
        assert_eq!(read(&dir.join("b/s3.txt")), "xyz");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn held_files_past_their_age_leave_the_holding_folder() {
        let dir = scratch("age");
        let j = journal(&dir);
        let now = now_ms();
        let old = j.holding().join(((now - 8 * 86_400_000) as u64 * 1000).to_string());
        let fresh = j.holding().join(((now - 6 * 86_400_000) as u64 * 1000).to_string());
        put(&old.join("0001_a.txt"), "old");
        put(&fresh.join("0001_b.txt"), "fresh");
        let _ = j.recorder();
        assert!(!old.exists() && fresh.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_copy_whose_replaced_file_is_no_longer_kept_stays() {
        let dir = scratch("expired");
        put(&dir.join("a/doc.txt"), "the new text");
        put(&dir.join("b/doc.txt"), "the old text");
        let j = journal(&dir);
        let id = transfer(&j, &[dir.join("a/doc.txt")], &dir.join("b"), Mode::Copy, Overwrite::Replace);
        fs::remove_dir_all(j.holding()).unwrap(); // the kept copy expired
        let report = j.undo(id).unwrap();
        assert_eq!((report.undone, report.left), (0, 0));
        assert!(report.notes.iter().any(|n| n.contains("no longer kept")), "{:?}", report.notes);
        assert_eq!(read(&dir.join("b/doc.txt")), "the new text", "removing it would leave nothing");
        assert_eq!(j.list()[0].state, "undone", "nothing more can be done for it");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn new_folder_new_file_and_rename_are_undone() {
        let dir = scratch("small");
        let j = journal(&dir);
        let a = dir.join("a");

        let mut r = j.recorder();
        assert_eq!(make_folder(&a, "x\\y\\z", &mut r).unwrap(), "x");
        let folders = j.add(Kind::NewFolder, "window", "x\\y\\z".into(), &s(&a), 1, r, None).unwrap();
        assert_eq!(j.list()[0].steps, 3, "every level that was made");

        let mut r = j.recorder();
        assert_eq!(make_file(&a, "note.txt", &mut r).unwrap(), "note.txt");
        let file = j.add(Kind::NewFile, "window", "note.txt".into(), &s(&a), 1, r, None).unwrap();
        // An existing file is opened, not made: nothing to write down.
        let mut r = j.recorder();
        make_file(&a, "note.txt", &mut r).unwrap();
        assert!(j.add(Kind::NewFile, "window", "note.txt".into(), &s(&a), 1, r, None).is_none());

        put(&a.join("old name.txt"), "text");
        let mut r = j.recorder();
        assert_eq!(rename_item(&a.join("old name.txt"), "new name.txt", &mut r).unwrap(), "new name.txt");
        let rename = j.add(Kind::Rename, "mcp: test", "old name.txt".into(), &s(&a), 1, r, None).unwrap();
        assert_eq!(j.list()[0].who, "mcp: test");
        assert_eq!(j.last_undoable(), Some(rename));

        assert_eq!(j.undo(rename).unwrap().undone, 1);
        assert!(a.join("old name.txt").exists() && !a.join("new name.txt").exists());

        // The new file was written to since: it stays. The folders go only while they are empty.
        put(&a.join("note.txt"), "my notes");
        let report = j.undo(file).unwrap();
        assert_eq!((report.undone, report.left), (0, 1));
        assert_eq!(read(&a.join("note.txt")), "my notes");

        put(&a.join("x/y/kept.txt"), "kept");
        let report = j.undo(folders).unwrap();
        assert_eq!((report.undone, report.left), (1, 2), "z went; y and x hold a file: {:?}", report.notes);
        assert!(!a.join("x/y/z").exists() && a.join("x/y/kept.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_rename_that_only_changes_the_case_goes_back() {
        let dir = scratch("case");
        let j = journal(&dir);
        put(&dir.join("a/readme.txt"), "text");
        let mut r = j.recorder();
        rename_item(&dir.join("a/readme.txt"), "README.txt", &mut r).unwrap();
        let id = j.add(Kind::Rename, "window", "readme.txt".into(), &s(&dir.join("a")), 1, r, None).unwrap();
        let report = j.undo(id).unwrap();
        assert_eq!((report.undone, report.left), (1, 0), "{:?}", report.notes);
        let names: Vec<String> = fs::read_dir(dir.join("a")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["readme.txt"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn renames_of_one_batch_are_one_entry() {
        let dir = scratch("batch");
        let j = journal(&dir);
        let a = dir.join("a");
        for (old, new) in [("1.txt", "one.txt"), ("2.txt", "two.txt"), ("3.txt", "three.txt")] {
            put(&a.join(old), old);
            let mut r = j.recorder();
            rename_item(&a.join(old), new, &mut r).unwrap();
            j.add(Kind::MultiRename, "window", old.into(), &s(&a), 1, r, Some(77)).unwrap();
        }
        let list = j.list();
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].kind, list[0].items, list[0].steps), (Kind::MultiRename, 3, 3));
        let report = j.undo(list[0].id).unwrap();
        assert_eq!(report.undone, 3);
        assert!(a.join("1.txt").exists() && a.join("2.txt").exists() && a.join("3.txt").exists());
        // A later batch of the same number starts a new entry: the old one is undone.
        let mut r = j.recorder();
        rename_item(&a.join("1.txt"), "uno.txt", &mut r).unwrap();
        j.add(Kind::MultiRename, "window", "1.txt".into(), &s(&a), 1, r, Some(77)).unwrap();
        assert_eq!(j.list().len(), 2);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_permanent_delete_is_written_down_but_cannot_be_undone() {
        let dir = scratch("delete");
        put(&dir.join("a/gone.txt"), "gone");
        put(&dir.join("a/tree/x.txt"), "x");
        let j = journal(&dir);
        let cancel = AtomicBool::new(false);
        let mut r = j.recorder();
        let paths = [s(&dir.join("a/gone.txt")), s(&dir.join("a/tree"))];
        let summary = delete_recorded(&paths, false, &cancel, &mut |_| {}, Extra::default(), &mut r);
        assert!(summary.errors.is_empty());
        let id = j.add(Kind::Delete, "window", describe(&paths), &s(&dir.join("a")), 2, r, None).unwrap();
        let info = &j.list()[0];
        assert_eq!((info.steps, info.lost, info.open), (2, 2, 0));
        assert_eq!(j.last_undoable(), None);
        assert_eq!(j.undo(id).unwrap_err(), "Nothing of this operation can be undone.");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_delete_to_the_recycle_bin_is_restored() {
        let dir = scratch("trash");
        put(&dir.join("a/binned.txt"), "binned");
        put(&dir.join("a/binned dir/in.txt"), "in");
        put(&dir.join("a/stays out.txt"), "first");
        let j = journal(&dir);
        let cancel = AtomicBool::new(false);
        let mut r = j.recorder();
        let paths = [s(&dir.join("a/binned.txt")), s(&dir.join("a/binned dir")), s(&dir.join("a/stays out.txt"))];
        let summary = delete_recorded(&paths, true, &cancel, &mut |_| {}, Extra::default(), &mut r);
        assert!(summary.errors.is_empty(), "{:?}", summary.errors);
        assert!(!dir.join("a/binned.txt").exists() && !dir.join("a/binned dir").exists());
        let id = j.add(Kind::Delete, "window", describe(&paths), &s(&dir.join("a")), 3, r, None).unwrap();
        // Something new took the place of one of them.
        put(&dir.join("a/stays out.txt"), "second");

        let report = j.undo(id).unwrap();
        assert_eq!((report.undone, report.left), (2, 1), "{:?}", report.notes);
        assert_eq!(read(&dir.join("a/binned.txt")), "binned");
        assert_eq!(read(&dir.join("a/binned dir/in.txt")), "in");
        assert_eq!(read(&dir.join("a/stays out.txt")), "second");
        assert!(report.notes.iter().any(|n| n.contains("stays out.txt") && n.contains("Recycle Bin")));

        // With the place free again, the second undo restores the last one.
        fs::remove_file(dir.join("a/stays out.txt")).unwrap();
        let again = j.undo(id).unwrap();
        assert_eq!((again.undone, again.left), (1, 0), "{:?}", again.notes);
        assert_eq!(read(&dir.join("a/stays out.txt")), "first");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn old_entries_leave_the_journal_and_broken_lines_are_skipped() {
        let dir = scratch("trim");
        let j = Journal::at(&dir.join("config"), Options { keep_days: 2, ..Options::default() });
        let old = Entry { id: 5, time: now_ms() - 3 * 86_400_000, kind: Kind::Copy, who: "window".into(), what: "old".into(), place: "x".into(), items: 1, actions: vec![Action::MadeDir { path: "x".into() }], dropped: 0, batch: None };
        j.append(&Line::Entry(old)).unwrap();
        fs::OpenOptions::new().append(true).open(j.file()).unwrap().write_all(b"{\"entry\":{\"id\":7,\"time\n").unwrap();
        assert_eq!(j.list().len(), 1, "the cut-off line is skipped");
        put(&dir.join("a/f.txt"), "f");
        transfer(&j, &[dir.join("a/f.txt")], &dir.join("b"), Mode::Copy, Overwrite::Skip);
        let list = j.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].what, "f.txt");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn options_come_from_settings() {
        let settings: Map<String, Value> = serde_json::from_str(r#"{ "journal": { "keepDays": 90, "hold": false, "holdMb": 2, "holdDays": 1 } }"#).unwrap();
        assert_eq!(Options::from_settings(&settings), Options { keep_days: 90, hold: false, hold_bytes: 2 << 20, hold_days: 1 });
        assert_eq!(Options::from_settings(&Map::new()), Options { keep_days: 30, hold: true, hold_bytes: 1 << 30, hold_days: 7 });
    }

    #[test]
    fn a_recorder_that_is_off_writes_nothing_down() {
        let dir = scratch("off");
        put(&dir.join("b/doc.txt"), "old");
        let mut r = Recorder::default();
        assert_eq!(r.before_write(&dir.join("b/doc.txt")), Replaced::Nothing);
        r.created(&dir.join("b/doc.txt"), Replaced::Nothing);
        r.make_dirs(&dir.join("b/x/y")).unwrap();
        assert!(r.is_empty() && dir.join("b/x/y").is_dir());
        assert!(journal(&dir).add(Kind::Copy, "window", String::new(), "", 1, r, None).is_none());
        fs::remove_dir_all(&dir).unwrap();
    }
}
