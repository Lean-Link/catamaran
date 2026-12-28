//! Plans: a list of file operations somebody proposes (an AI client through `catamaran-mcp`),
//! checked as a whole and shown as the tree that would result, before anything touches the
//! disk. The user applies a plan in the window; it then runs step by step through the journal,
//! so one Undo takes it back.
//!
//! The rules are strict on purpose, so the tree on screen is exactly what happens:
//! - every path is a full path without `.` or `..`, inside the allowed folders;
//! - a source exists; a target doesn't (a plan never writes over anything);
//! - a plan doesn't touch what it made, moved or deleted in an earlier step, and doesn't move,
//!   copy or delete a folder in which an earlier step changes something;
//! - folders missing on the way to a target are made, and shown as new;
//! - Delete goes to the Recycle Bin.

use crate::file_ops::{self, Answer, Conflict, Job, Mode, Overwrite, Progress, Summary};
use crate::journal::{self, Recorder};
use crate::op_extra::Extra;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// The most steps one plan may have.
pub const MAX_OPS: usize = 2000;

/// One step of a plan. `to` is the item's full new path, not the folder it goes into.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Op {
    Move {
        from: String,
        to: String,
    },
    Copy {
        from: String,
        to: String,
    },
    Rename {
        path: String,
        #[serde(rename = "newName")]
        new_name: String,
    },
    Delete {
        path: String,
    },
    NewFolder {
        path: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub title: String,
    pub ops: Vec<Op>,
}

/// Why a plan, or one step of it (`op`, counted from 0), can't run.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Problem {
    pub op: Option<usize>,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RowKind {
    /// A folder that is there already and only holds changed items.
    Folder,
    New,
    Moved,
    Copied,
    Renamed,
    Deleted,
}

/// One line of the resulting tree.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    /// Where the item will be (a deleted one: where it is).
    pub path: String,
    pub name: String,
    /// Levels below `Checked::base`.
    pub depth: u32,
    pub dir: bool,
    pub kind: RowKind,
    /// Moved, copied and renamed items: where they come from.
    pub from: Option<String>,
    /// The step this line belongs to; none for folders that are only shown or made on the way.
    pub op: Option<usize>,
    /// The step is left out (unticked).
    pub off: bool,
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub moved: u32,
    pub copied: u32,
    pub renamed: u32,
    pub deleted: u32,
    /// New-folder steps and the folders made on the way to a target.
    pub new_folders: u32,
    /// Steps left out.
    pub off: u32,
    pub problems: u32,
}

/// A plan after checking: what is wrong with it, and the tree it would leave.
#[derive(Clone, Debug, Serialize)]
pub struct Checked {
    pub problems: Vec<Problem>,
    pub rows: Vec<Row>,
    pub counts: Counts,
    /// The folder everything the tree shows lies in ("" when that is on different drives).
    pub base: String,
}

impl Checked {
    pub fn is_ok(&self) -> bool {
        self.problems.is_empty()
    }
}

// ---------- Checking ----------

/// Checks `plan` against the disk. Steps in `skip` are left out (they still get a row).
/// `roots`: the folders everything must lie in; empty = anywhere.
pub fn check(plan: &Plan, skip: &[usize], roots: &[String]) -> Checked {
    check_with(plan, skip, roots, &|p| std::fs::symlink_metadata(p).ok().map(|m| m.is_dir()))
}

/// `check` over any picture of the disk: `disk(path)` says whether a path exists and is a folder.
pub fn check_with(plan: &Plan, skip: &[usize], roots: &[String], disk: &dyn Fn(&Path) -> Option<bool>) -> Checked {
    let mut problems = Vec::new();
    let mut whole = |message: &str| problems.push(Problem { op: None, message: message.into() });
    if plan.title.trim().is_empty() {
        whole("The plan needs a title that says what it does");
    }
    if plan.ops.is_empty() {
        whole("The plan has no steps");
    }
    if plan.ops.len() > MAX_OPS {
        whole(&format!("The plan has {} steps; {MAX_OPS} is the most", plan.ops.len()));
        return Checked { problems, rows: Vec::new(), counts: Counts::default(), base: String::new() };
    }
    let roots: Vec<String> = roots.iter().filter(|r| !r.trim().is_empty()).map(|r| key(&tidy(r))).collect();
    let mut state = State::default();
    let steps: Vec<Step> = plan.ops.iter().enumerate().map(|(i, op)| step(i, op, skip.contains(&i), &roots, &mut state, disk)).collect();
    problems.extend(steps.iter().filter_map(|s| s.problem.clone().map(|message| Problem { op: Some(s.index), message })));
    let (rows, base) = tree(&steps);
    Checked { problems, rows, counts: count(&steps), base }
}

#[derive(Clone, Copy, PartialEq)]
enum Made {
    /// A new, empty folder: later steps may put things into it.
    Folder,
    /// A folder that arrives with its contents, or a file.
    Whole,
}

#[derive(Default)]
struct State {
    /// What earlier steps moved away or deleted.
    gone: Vec<(String, usize)>,
    /// What earlier steps put somewhere.
    made: HashMap<String, (usize, Made)>,
    /// Every path an earlier step read, took or made.
    touched: Vec<(String, usize)>,
}

impl State {
    /// The step that took `k` away, or something `k` lies in.
    fn gone_at(&self, k: &str) -> Option<usize> {
        self.gone.iter().find(|(g, _)| within(k, g)).map(|(_, n)| *n)
    }
}

/// One step, worked out: where its row goes and what is wrong with it.
struct Step {
    index: usize,
    off: bool,
    kind: RowKind,
    source: Option<PathBuf>,
    target: Option<PathBuf>,
    /// The item is a folder.
    dir: bool,
    /// Folders made on the way to the target, deepest first.
    implied: Vec<PathBuf>,
    problem: Option<String>,
    /// What to show when the step has no usable path.
    label: String,
}

/// Separators made uniform, a trailing one dropped.
fn tidy(raw: &str) -> PathBuf {
    Path::new(raw.trim()).components().collect()
}

/// A path of a plan: full, without `.` and `..`, and not a drive itself.
fn clean(raw: &str) -> Result<PathBuf, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("a path is missing".into());
    }
    if raw.split(['/', '\\']).any(|part| part == "." || part == "..") {
        return Err(format!("{raw}: write the path without . and .."));
    }
    let path = tidy(raw);
    if !path.is_absolute() {
        return Err(format!("{raw}: give the full path, from the drive on"));
    }
    if path.parent().is_none() || path.file_name().is_none() {
        return Err(format!("{raw}: a drive can't be a step of a plan"));
    }
    Ok(path)
}

/// A path for comparing: Windows and macOS don't tell upper from lower case.
fn key(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(any(windows, target_os = "macos")) {
        text.to_lowercase()
    } else {
        text.into_owned()
    }
}

/// `k` is `folder` or lies in it.
fn within(k: &str, folder: &str) -> bool {
    Path::new(k).starts_with(Path::new(folder))
}

fn show(path: &Path) -> String {
    path.display().to_string()
}

fn step(index: usize, op: &Op, off: bool, roots: &[String], state: &mut State, disk: &dyn Fn(&Path) -> Option<bool>) -> Step {
    let (kind, from, to, label) = match op {
        Op::Move { from, to } => (RowKind::Moved, Some(clean(from)), Some(clean(to)), format!("Move {from} to {to}")),
        Op::Copy { from, to } => (RowKind::Copied, Some(clean(from)), Some(clean(to)), format!("Copy {from} to {to}")),
        Op::Rename { path, new_name } => {
            let source = clean(path);
            let target = match (&source, file_ops::check_part(new_name.trim())) {
                (Ok(p), Ok(())) => Ok(p.with_file_name(new_name.trim())),
                (_, Err(why)) => Err(format!("{}: {why}", new_name.trim())),
                (Err(why), _) => Err(why.clone()),
            };
            (RowKind::Renamed, Some(source), Some(target), format!("Rename {path} to {new_name}"))
        }
        Op::Delete { path } => (RowKind::Deleted, Some(clean(path)), None, format!("Delete {path}")),
        Op::NewFolder { path } => (RowKind::New, None, Some(clean(path)), format!("New folder {path}")),
    };
    let mut s = Step { index, off, kind, source: None, target: None, dir: kind == RowKind::New, implied: Vec::new(), problem: None, label };
    for (slot, parsed) in [(&mut s.source, from), (&mut s.target, to)] {
        match parsed {
            Some(Ok(path)) => *slot = Some(path),
            Some(Err(why)) => s.problem = s.problem.take().or(Some(why)),
            None => {}
        }
    }
    let on_disk = s.source.as_deref().and_then(disk);
    if let Some(dir) = on_disk {
        s.dir = dir;
    }
    if off {
        s.problem = None;
        return s;
    }
    if s.problem.is_none() {
        match find_problem(&s, on_disk, roots, state, disk) {
            Ok(implied) => s.implied = implied,
            Err(why) => s.problem = Some(why),
        }
    }
    if s.problem.is_some() {
        return s;
    }
    // The step counts: later steps see what it leaves.
    let takes = matches!(kind, RowKind::Moved | RowKind::Renamed | RowKind::Deleted);
    if let Some(source) = &s.source {
        if takes {
            state.gone.push((key(source), index));
        }
        state.touched.push((key(source), index));
    }
    if let Some(target) = &s.target {
        let made = if kind == RowKind::New { Made::Folder } else { Made::Whole };
        state.made.insert(key(target), (index, made));
        state.touched.push((key(target), index));
    }
    s
}

/// The first thing that keeps a step from running; fills in `implied` on the way.
fn find_problem(s: &Step, on_disk: Option<bool>, roots: &[String], state: &mut State, disk: &dyn Fn(&Path) -> Option<bool>) -> Result<Vec<PathBuf>, String> {
    let n = |step: usize| step + 1; // steps are counted from 1 for people
    let takes = matches!(s.kind, RowKind::Moved | RowKind::Renamed | RowKind::Deleted);
    let allowed = |path: &Path| roots.is_empty() || roots.iter().any(|r| within(&key(path), r));
    for path in [&s.source, &s.target].into_iter().flatten() {
        if !allowed(path) {
            return Err(format!("{}: outside the allowed folders", show(path)));
        }
    }

    if let Some(source) = &s.source {
        let k = key(source);
        if takes && roots.iter().any(|r| *r == k) {
            return Err(format!("{}: an allowed folder itself stays where it is", show(source)));
        }
        if let Some((step, _)) = state.made.iter().find(|(made, _)| within(&k, made)).map(|(_, v)| *v) {
            return Err(format!("{}: step {} of this plan puts it there; a plan doesn't change what it made", show(source), n(step)));
        }
        if let Some(step) = state.gone_at(&k) {
            return Err(format!("{}: step {} already moves or deletes it", show(source), n(step)));
        }
        if let Some((_, step)) = state.touched.iter().find(|(t, _)| *t != k && within(t, &k)) {
            return Err(format!("{}: step {} changes something inside this folder, so the folder itself stays", show(source), n(*step)));
        }
        if on_disk.is_none() {
            return Err(format!("{}: doesn't exist", show(source)));
        }
    }

    let Some(target) = &s.target else {
        return Ok(Vec::new());
    };
    let k = key(target);
    let source_key = s.source.as_deref().map(key);
    // A rename that only changes upper and lower case: the "existing" target is the item itself.
    let case_only = source_key.as_deref() == Some(k.as_str());
    if case_only && s.source.as_deref() == Some(target.as_path()) {
        return Err(format!("{}: it has this name already", show(target)));
    }
    if let Some(name) = target.file_name().and_then(|f| f.to_str()) {
        file_ops::check_part(name).map_err(|why| format!("{}: {why}", show(target)))?;
    }
    if let Some((step, made)) = state.made.get(&k) {
        let what = if *made == Made::Folder { "already makes this folder" } else { "already puts something there" };
        return Err(format!("{}: step {} {what}", show(target), n(*step)));
    }
    if !case_only {
        if let Some(step) = state.gone_at(&k) {
            return Err(format!("{}: that place is only free after step {}; a plan doesn't reuse a place", show(target), n(step)));
        }
        if let Some(sk) = &source_key {
            if within(&k, sk) {
                return Err(format!("{}: a folder can't go into itself", show(target)));
            }
        }
        if disk(target).is_some() {
            return Err(format!("{}: already exists (a plan never writes over anything)", show(target)));
        }
    }

    // The folders above the target: there, made by an earlier step, or made on the way.
    let mut implied = Vec::new();
    let mut up = target.parent();
    loop {
        let Some(folder) = up else {
            return Err(format!("{}: there is no such drive or folder", show(target)));
        };
        let fk = key(folder);
        match state.made.get(&fk) {
            Some((_, Made::Folder)) => break,
            Some((step, Made::Whole)) => return Err(format!("{}: lies inside what step {} puts there", show(target), n(*step))),
            None => {}
        }
        if let Some(step) = state.gone_at(&fk) {
            return Err(format!("{}: its folder is moved or deleted by step {}", show(target), n(step)));
        }
        match disk(folder) {
            Some(true) => break,
            Some(false) => return Err(format!("{}: is a file, not a folder", show(folder))),
            None => {
                if !allowed(folder) {
                    return Err(format!("{}: the allowed folder doesn't exist", show(target)));
                }
                if let Some(name) = folder.file_name().and_then(|f| f.to_str()) {
                    file_ops::check_part(name).map_err(|why| format!("{}: {why}", show(folder)))?;
                }
                implied.push(folder.to_path_buf());
                up = folder.parent();
            }
        }
    }
    for folder in &implied {
        state.made.insert(key(folder), (s.index, Made::Folder));
    }
    Ok(implied)
}

fn count(steps: &[Step]) -> Counts {
    let mut c = Counts::default();
    for s in steps {
        if s.off {
            c.off += 1;
            continue;
        }
        if s.problem.is_some() {
            c.problems += 1;
            continue;
        }
        c.new_folders += s.implied.len() as u32;
        match s.kind {
            RowKind::Moved => c.moved += 1,
            RowKind::Copied => c.copied += 1,
            RowKind::Renamed => c.renamed += 1,
            RowKind::Deleted => c.deleted += 1,
            RowKind::New => c.new_folders += 1,
            RowKind::Folder => {}
        }
    }
    c
}

// ---------- The resulting tree ----------

struct Node {
    path: PathBuf,
    name: String,
    dir: bool,
    kind: RowKind,
    from: Option<String>,
    op: Option<usize>,
    off: bool,
    problem: Option<String>,
}

/// The tree a plan leaves, as lines: only what changes, under the folders it lies in.
/// Pure: it works from the checked steps alone.
fn tree(steps: &[Step]) -> (Vec<Row>, String) {
    let mut nodes: Vec<Node> = Vec::new();
    let mut strays: Vec<Row> = Vec::new();
    for s in steps {
        let place = s.target.as_ref().or(s.source.as_ref());
        let Some(place) = place else {
            strays.push(Row { path: String::new(), name: s.label.clone(), depth: 0, dir: false, kind: s.kind, from: None, op: Some(s.index), off: s.off, problem: s.problem.clone() });
            continue;
        };
        let from = if s.target.is_some() { s.source.as_deref().map(show) } else { None };
        nodes.push(Node { path: place.clone(), name: name_of(place), dir: s.dir, kind: s.kind, from, op: Some(s.index), off: s.off, problem: s.problem.clone() });
        for folder in &s.implied {
            nodes.push(Node { path: folder.clone(), name: name_of(folder), dir: true, kind: RowKind::New, from: None, op: None, off: false, problem: None });
        }
    }
    if nodes.is_empty() {
        return (strays, String::new());
    }

    // The deepest folder everything lies in.
    let mut base: Option<PathBuf> = nodes[0].path.parent().map(Path::to_path_buf);
    for node in &nodes[1..] {
        let parent = key(node.path.parent().unwrap_or(Path::new("")));
        while let Some(b) = &base {
            if within(&parent, &key(b)) {
                break;
            }
            base = b.parent().map(Path::to_path_buf);
        }
    }
    let base_key = base.as_deref().map(key).unwrap_or_default();

    // Folders between the base and each line, shown for the place alone.
    let mut folders: HashMap<String, ()> = nodes.iter().filter(|n| n.dir && n.problem.is_none()).map(|n| (key(&n.path), ())).collect();
    let mut context = Vec::new();
    for node in &nodes {
        let mut up = node.path.parent();
        while let Some(folder) = up {
            let fk = key(folder);
            if fk == base_key || folders.contains_key(&fk) {
                break;
            }
            folders.insert(fk, ());
            context.push(Node { path: folder.to_path_buf(), name: name_of(folder), dir: true, kind: RowKind::Folder, from: None, op: None, off: false, problem: None });
            up = folder.parent();
        }
    }
    nodes.extend(context);

    let mut children: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, node) in nodes.iter().enumerate() {
        children.entry(node.path.parent().map(key).unwrap_or_default()).or_default().push(i);
    }
    for list in children.values_mut() {
        list.sort_by_key(|&i| (!nodes[i].dir, nodes[i].name.to_lowercase(), nodes[i].op));
    }
    let mut rows = Vec::with_capacity(nodes.len() + strays.len());
    let mut seen = vec![false; nodes.len()];
    let mut stack: Vec<(usize, u32)> = children.get(&base_key).map(|list| list.iter().rev().map(|&i| (i, 0)).collect()).unwrap_or_default();
    while let Some((i, depth)) = stack.pop() {
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        let node = &nodes[i];
        rows.push(Row { path: show(&node.path), name: node.name.clone(), depth, dir: node.dir, kind: node.kind, from: node.from.clone(), op: node.op, off: node.off, problem: node.problem.clone() });
        // Only the line that stands for a folder carries what is in it.
        let first_of_folder = nodes.iter().position(|other| key(&other.path) == key(&node.path)) == Some(i) || node.kind != RowKind::Folder;
        if node.dir && first_of_folder {
            if let Some(list) = children.get(&key(&node.path)) {
                stack.extend(list.iter().rev().filter(|&&c| !seen[c]).map(|&c| (c, depth + 1)));
            }
        }
    }
    rows.extend(strays);
    (rows, base.as_deref().map(show).unwrap_or_default())
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| show(path))
}

// ---------- Applying ----------

/// What applying a plan did.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Applied {
    /// Steps carried out.
    pub done: usize,
    /// Steps that were to run (the ticked ones).
    pub total: usize,
    /// The step (counted from 0) at which it stopped, if it did.
    pub stopped_at: Option<usize>,
    pub error: Option<String>,
    pub cancelled: bool,
}

/// Carries out the ticked steps of `plan` in order, writing each down in `recorder`. The plan
/// is checked again first: with any problem nothing runs and the problems come back. `extra`
/// gives each step its options (verify, folder dates), as the window's own operations get. It stops
/// at the first step that fails; what was done until then stays done (and in the recorder).
pub fn apply(
    plan: &Plan,
    skip: &[usize],
    roots: &[String],
    cancel: &AtomicBool,
    report: &mut dyn FnMut(&Progress),
    extra: &dyn Fn() -> Extra,
    recorder: &mut Recorder,
) -> Result<Applied, Vec<Problem>> {
    let checked = check(plan, skip, roots);
    if !checked.is_ok() {
        return Err(checked.problems);
    }
    let mut applied = Applied { total: plan.ops.len() - plan.ops.iter().enumerate().filter(|(i, _)| skip.contains(i)).count(), ..Applied::default() };
    for (i, op) in plan.ops.iter().enumerate() {
        if skip.contains(&i) {
            continue;
        }
        if cancel.load(Ordering::Relaxed) {
            applied.cancelled = true;
            applied.stopped_at = Some(i);
            break;
        }
        if let Err(why) = run(op, cancel, report, extra, recorder) {
            applied.stopped_at = Some(i);
            applied.error = Some(why);
            break;
        }
        applied.done += 1;
    }
    Ok(applied)
}

fn run(op: &Op, cancel: &AtomicBool, report: &mut dyn FnMut(&Progress), extra: &dyn Fn() -> Extra, recorder: &mut Recorder) -> Result<(), String> {
    let first_problem = |summary: &Summary| match summary.errors.first() {
        Some(e) => Err(e.clone()),
        None if summary.cancelled => Err("stopped".into()),
        None if summary.skipped > 0 => Err("something was in the way and was left alone".into()),
        None => Ok(()),
    };
    match op {
        Op::Move { from, to } | Op::Copy { from, to } => {
            let (from, to) = (tidy(from), tidy(to));
            let (Some(folder), Some(name)) = (to.parent(), to.file_name().and_then(|n| n.to_str())) else {
                return Err(format!("{}: not a usable target", show(&to)));
            };
            recorder.make_dirs(folder).map_err(|e| format!("{}: {e}", show(folder)))?;
            let mode = if matches!(op, Op::Move { .. }) { Mode::Move } else { Mode::Copy };
            // The check found the target free; should something appear there meanwhile, it stays.
            let mut never = |_: &Conflict| Answer::Skip;
            let mut job = Job::new(Overwrite::Skip, cancel, report, &mut never);
            job.extra = extra();
            job.journal = std::mem::take(recorder);
            let done = file_ops::transfer_items(&[show(&from)], folder, mode, Some(name), &mut job);
            *recorder = std::mem::take(&mut job.journal);
            done.map_err(|e| e.message)?;
            first_problem(&job.summary)
        }
        Op::Rename { path, new_name } => journal::rename_item(&tidy(path), new_name, recorder).map(|_| ()).map_err(|e| e.message),
        Op::Delete { path } => {
            let summary = file_ops::delete_recorded(&[show(&tidy(path))], true, cancel, report, extra(), recorder);
            first_problem(&summary)
        }
        Op::NewFolder { path } => {
            let path = tidy(path);
            recorder.make_dirs(&path).map_err(|e| format!("{}: {e}", show(&path)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::{Journal, Kind, Options};
    use std::collections::HashMap as Map;
    use std::fs;

    /// A made-up disk: path → is it a folder.
    fn disk(items: &[(&str, bool)]) -> impl Fn(&Path) -> Option<bool> {
        let map: Map<String, bool> = items.iter().map(|(p, d)| (key(&tidy(&full(p))), *d)).collect();
        move |p: &Path| map.get(&key(p)).copied()
    }

    /// Test paths are written `/x/y` and mean a full path on this system.
    fn full(p: &str) -> String {
        if cfg!(windows) {
            format!("C:{}", p.replace('/', "\\"))
        } else {
            p.to_string()
        }
    }

    fn mv(from: &str, to: &str) -> Op {
        Op::Move { from: full(from), to: full(to) }
    }
    fn cp(from: &str, to: &str) -> Op {
        Op::Copy { from: full(from), to: full(to) }
    }
    fn del(path: &str) -> Op {
        Op::Delete { path: full(path) }
    }
    fn folder(path: &str) -> Op {
        Op::NewFolder { path: full(path) }
    }
    fn ren(path: &str, new_name: &str) -> Op {
        Op::Rename { path: full(path), new_name: new_name.into() }
    }
    fn plan(ops: Vec<Op>) -> Plan {
        Plan { title: "Test".into(), ops }
    }

    const PHOTOS: &[(&str, bool)] = &[
        ("/p", true),
        ("/p/a.jpg", false),
        ("/p/b.jpg", false),
        ("/p/c.jpg", false),
        ("/p/notes.txt", false),
        ("/p/old", true),
        ("/p/old/x.jpg", false),
        ("/p/2020", true),
        ("/p/2020/there.jpg", false),
        ("/q", true),
    ];

    fn checked(ops: Vec<Op>) -> Checked {
        check_with(&plan(ops), &[], &[full("/p")], &disk(PHOTOS))
    }

    fn problem_of(c: &Checked, op: usize) -> &str {
        c.problems.iter().find(|p| p.op == Some(op)).map(|p| p.message.as_str()).unwrap_or("")
    }

    #[test]
    fn a_plan_reads_and_writes_as_json() {
        let text = r#"{"title":"Sort","ops":[{"op":"move","from":"a","to":"b"},{"op":"copy","from":"a","to":"b"},{"op":"rename","path":"a","newName":"b"},{"op":"delete","path":"a"},{"op":"newFolder","path":"a"}]}"#;
        let p: Plan = serde_json::from_str(text).unwrap();
        assert_eq!(p.ops.len(), 5);
        assert_eq!(p.ops[2], Op::Rename { path: "a".into(), new_name: "b".into() });
        assert_eq!(serde_json::to_string(&p).unwrap(), text);
    }

    #[test]
    fn sorting_into_folders_passes_and_makes_the_folders_on_the_way() {
        let c = checked(vec![mv("/p/a.jpg", "/p/2021/a.jpg"), mv("/p/b.jpg", "/p/2021/b.jpg"), mv("/p/c.jpg", "/p/2020/c.jpg"), del("/p/notes.txt")]);
        assert!(c.is_ok(), "{:?}", c.problems);
        assert_eq!(c.counts, Counts { moved: 3, deleted: 1, new_folders: 1, ..Counts::default() });
        assert_eq!(c.base, full("/p"));
        let lines: Vec<(u32, &str, RowKind, Option<usize>)> = c.rows.iter().map(|r| (r.depth, r.name.as_str(), r.kind, r.op)).collect();
        assert_eq!(
            lines,
            [
                (0, "2020", RowKind::Folder, None),
                (1, "c.jpg", RowKind::Moved, Some(2)),
                (0, "2021", RowKind::New, None),
                (1, "a.jpg", RowKind::Moved, Some(0)),
                (1, "b.jpg", RowKind::Moved, Some(1)),
                (0, "notes.txt", RowKind::Deleted, Some(3)),
            ]
        );
        assert_eq!(c.rows[1].from.as_deref(), Some(full("/p/c.jpg").as_str()));
        assert_eq!(c.rows[5].from, None);
    }

    #[test]
    fn a_new_folder_can_be_filled_by_later_steps() {
        let c = checked(vec![folder("/p/new/deep"), mv("/p/a.jpg", "/p/new/deep/a.jpg"), cp("/p/b.jpg", "/p/new/b copy.jpg"), ren("/p/notes.txt", "Notes.txt")]);
        assert!(c.is_ok(), "{:?}", c.problems);
        assert_eq!(c.counts, Counts { moved: 1, copied: 1, renamed: 1, new_folders: 2, ..Counts::default() });
        let lines: Vec<(u32, &str, RowKind)> = c.rows.iter().map(|r| (r.depth, r.name.as_str(), r.kind)).collect();
        assert_eq!(lines, [(0, "new", RowKind::New), (1, "deep", RowKind::New), (2, "a.jpg", RowKind::Moved), (1, "b copy.jpg", RowKind::Copied), (0, "Notes.txt", RowKind::Renamed)]);
        assert_eq!(c.rows[4].from.as_deref(), Some(full("/p/notes.txt").as_str()), "a rename that only changes the case passes");
    }

    #[test]
    fn paths_must_be_full_clean_and_inside_the_allowed_folders() {
        let c = check_with(
            &plan(vec![
                mv("/p/a.jpg", "/q/a.jpg"),
                Op::Delete { path: "a.jpg".into() },
                Op::Delete { path: full("/p/old/../../q") },
                del("/q"),
                del("/p"),
                Op::NewFolder { path: if cfg!(windows) { "C:\\".into() } else { "/".into() } },
                Op::Move { from: String::new(), to: full("/p/z") },
            ]),
            &[],
            &[full("/p")],
            &disk(PHOTOS),
        );
        assert!(problem_of(&c, 0).ends_with("outside the allowed folders"), "{:?}", c.problems);
        assert!(problem_of(&c, 1).contains("full path"), "{:?}", c.problems);
        assert!(problem_of(&c, 2).contains("without . and .."), "{:?}", c.problems);
        assert!(problem_of(&c, 3).ends_with("outside the allowed folders"), "{:?}", c.problems);
        assert!(problem_of(&c, 4).contains("allowed folder itself"), "{:?}", c.problems);
        assert!(problem_of(&c, 5).contains("drive"), "{:?}", c.problems);
        assert!(problem_of(&c, 6).contains("missing"), "{:?}", c.problems);
        assert_eq!(c.counts.problems, 7);
        // Without allowed folders (the window's own check of a plan it trusts) /q is fine.
        let c = check_with(&plan(vec![mv("/p/a.jpg", "/q/a.jpg")]), &[], &[], &disk(PHOTOS));
        assert!(c.is_ok(), "{:?}", c.problems);
        assert_eq!(c.base, full("/q"), "the tree shows where things end up");
    }

    #[test]
    fn sources_must_exist_and_targets_must_be_free() {
        let c = checked(vec![
            mv("/p/nothing.jpg", "/p/x.jpg"),
            mv("/p/a.jpg", "/p/b.jpg"),
            cp("/p/a.jpg", "/p/2020/there.jpg"),
            folder("/p/old"),
            ren("/p/a.jpg", "b.jpg"),
            ren("/p/a.jpg", "a.jpg"),
            ren("/p/a.jpg", "a/b"),
            mv("/p/a.jpg", "/p/notes.txt/a.jpg"),
            mv("/p/old", "/p/old/inner/old"),
        ]);
        assert!(problem_of(&c, 0).ends_with("doesn't exist"), "{:?}", c.problems);
        for i in 1..=4 {
            assert!(problem_of(&c, i).contains("already exists"), "step {i}: {:?}", c.problems);
        }
        assert!(problem_of(&c, 5).contains("this name already"), "{:?}", c.problems);
        assert!(!problem_of(&c, 6).is_empty(), "{:?}", c.problems);
        assert!(problem_of(&c, 7).contains("is a file, not a folder"), "{:?}", c.problems);
        assert!(problem_of(&c, 8).contains("into itself"), "{:?}", c.problems);
        assert_eq!(c.counts.problems, 9);
    }

    #[test]
    fn steps_that_clash_with_each_other_are_refused() {
        let c = checked(vec![
            mv("/p/a.jpg", "/p/2021/a.jpg"),
            mv("/p/b.jpg", "/p/2021/a.jpg"),  // two things to one place
            del("/p/a.jpg"),                   // gone already
            cp("/p/2021/a.jpg", "/p/z.jpg"),   // made by this plan
            mv("/p/c.jpg", "/p/a.jpg"),        // a place that was just freed
            folder("/p/2021"),                 // made on the way already
            mv("/p/old/x.jpg", "/p/x.jpg"),
            del("/p/old"),                     // a folder an earlier step changed something in
            mv("/p/2020", "/p/years/2020"),
            mv("/p/notes.txt", "/p/years/2020/notes.txt"), // into a folder that arrives whole
            mv("/p/2020/there.jpg", "/p/t.jpg"),           // out of a folder that is moved away
        ]);
        assert!(c.problems.iter().all(|p| p.op != Some(0) && p.op != Some(6) && p.op != Some(8)), "{:?}", c.problems);
        assert!(problem_of(&c, 1).contains("step 1 already puts something there"), "{:?}", c.problems);
        assert!(problem_of(&c, 2).contains("step 1 already moves or deletes it"), "{:?}", c.problems);
        assert!(problem_of(&c, 3).contains("doesn't change what it made"), "{:?}", c.problems);
        assert!(problem_of(&c, 4).contains("only free after step 1"), "{:?}", c.problems);
        assert!(problem_of(&c, 5).contains("step 1 already makes this folder"), "{:?}", c.problems);
        assert!(problem_of(&c, 7).contains("step 7 changes something inside this folder"), "{:?}", c.problems);
        assert!(problem_of(&c, 9).contains("lies inside what step 9 puts there"), "{:?}", c.problems);
        assert!(problem_of(&c, 10).contains("step 9 already moves or deletes it"), "{:?}", c.problems);
        assert_eq!(c.counts.problems, 8);
        // The lines of refused steps carry their reason.
        assert!(c.rows.iter().filter(|r| r.problem.is_some()).count() == 8);
    }

    #[test]
    fn a_step_left_out_keeps_its_line_and_is_not_counted_or_checked() {
        let ops = vec![mv("/p/a.jpg", "/p/2021/a.jpg"), mv("/p/b.jpg", "/p/2021/b.jpg"), del("/p/nothing")];
        let c = check_with(&plan(ops.clone()), &[1, 2], &[full("/p")], &disk(PHOTOS));
        assert!(c.is_ok(), "the step that would fail is left out: {:?}", c.problems);
        assert_eq!(c.counts, Counts { moved: 1, new_folders: 1, off: 2, ..Counts::default() });
        let off: Vec<&str> = c.rows.iter().filter(|r| r.off).map(|r| r.name.as_str()).collect();
        assert_eq!(off, ["b.jpg", "nothing"]);
        // Leaving out a step another one builds on shows as that one's problem.
        let ops = vec![folder("/p/new"), mv("/p/a.jpg", "/p/new/a.jpg"), mv("/p/b.jpg", "/p/a.jpg")];
        let c = check_with(&plan(ops.clone()), &[], &[full("/p")], &disk(PHOTOS));
        assert_eq!(c.counts.problems, 1, "{:?}", c.problems);
        let c = check_with(&plan(ops), &[0], &[full("/p")], &disk(PHOTOS));
        assert_eq!(c.counts, Counts { moved: 1, new_folders: 1, off: 1, problems: 1, ..Counts::default() }, "the folder is then made on the way");
    }

    #[test]
    fn a_plan_needs_a_title_and_steps_and_not_too_many() {
        let c = check_with(&Plan { title: " ".into(), ops: vec![] }, &[], &[], &disk(PHOTOS));
        assert_eq!(c.problems.len(), 2);
        assert!(c.problems.iter().all(|p| p.op.is_none()));
        let many = plan((0..MAX_OPS + 1).map(|i| folder(&format!("/p/n{i}"))).collect());
        let c = check_with(&many, &[], &[], &disk(PHOTOS));
        assert_eq!(c.problems.len(), 1);
        assert!(c.rows.is_empty());
    }

    #[test]
    fn steps_on_two_drives_have_no_common_folder() {
        if !cfg!(windows) {
            return;
        }
        let items = disk(&[("/p", true), ("/p/a.jpg", false)]);
        let c = check_with(&Plan { title: "t".into(), ops: vec![Op::Delete { path: "C:\\p\\a.jpg".into() }, Op::NewFolder { path: "D:\\x".into() }] }, &[], &[], &|p| {
            if p == Path::new("D:\\") {
                Some(true)
            } else {
                items(p)
            }
        });
        assert!(c.is_ok(), "{:?}", c.problems);
        assert_eq!(c.base, "");
        let lines: Vec<(u32, &str)> = c.rows.iter().map(|r| (r.depth, r.name.as_str())).collect();
        assert_eq!(lines, [(0, "C:\\"), (1, "p"), (2, "a.jpg"), (0, "D:\\"), (1, "x")]);
    }

    // ----- On a real scratch folder -----

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("catamaran-plan-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("config")).unwrap();
        fs::create_dir_all(dir.join("root")).unwrap();
        dir
    }

    fn put(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn at(root: &Path, rel: &str) -> String {
        root.join(rel).display().to_string()
    }

    fn apply_to(plan: &Plan, skip: &[usize], root: &Path, journal: &Journal) -> (Result<Applied, Vec<Problem>>, Option<u64>) {
        let cancel = AtomicBool::new(false);
        let mut recorder = journal.recorder();
        let done = apply(plan, skip, &[show(root)], &cancel, &mut |_| {}, &Extra::default, &mut recorder);
        let id = journal.add(Kind::Plan, "mcp: test", plan.title.clone(), &show(root), plan.ops.len() as u64, recorder, None);
        (done, id)
    }

    #[test]
    fn a_plan_is_applied_step_by_step_and_one_undo_takes_it_back() {
        let dir = scratch("apply");
        let root = dir.join("root");
        for (name, text) in [("a.jpg", "a"), ("b.jpg", "b"), ("c.jpg", "c"), ("notes.txt", "notes"), ("old/x.txt", "x"), ("gone.tmp", "tmp")] {
            put(&root.join(name), text);
        }
        let journal = Journal::at(&dir.join("config"), Options::default());
        let p = Plan {
            title: "Sort by year".into(),
            ops: vec![
                Op::Move { from: at(&root, "a.jpg"), to: at(&root, "2021/a.jpg") },
                Op::Move { from: at(&root, "b.jpg"), to: at(&root, "2022/summer/b.jpg") },
                Op::Copy { from: at(&root, "c.jpg"), to: at(&root, "2022/c copy.jpg") },
                Op::Rename { path: at(&root, "notes.txt"), new_name: "Notes.md".into() },
                Op::NewFolder { path: at(&root, "empty/inside") },
                Op::Move { from: at(&root, "old"), to: at(&root, "archive/old") },
                Op::Delete { path: at(&root, "gone.tmp") },
                Op::Delete { path: at(&root, "c.jpg") },
            ],
        };
        // The last step is left out; the delete to the Recycle Bin runs.
        let (done, id) = apply_to(&p, &[7], &root, &journal);
        let done = done.expect("the plan passes its check");
        assert_eq!((done.done, done.total, done.stopped_at, done.error.as_deref()), (7, 7, None, None));
        assert_eq!(fs::read_to_string(root.join("2021/a.jpg")).unwrap(), "a");
        assert_eq!(fs::read_to_string(root.join("2022/summer/b.jpg")).unwrap(), "b");
        assert_eq!(fs::read_to_string(root.join("2022/c copy.jpg")).unwrap(), "c");
        assert_eq!(fs::read_to_string(root.join("Notes.md")).unwrap(), "notes");
        assert!(root.join("empty/inside").is_dir());
        assert_eq!(fs::read_to_string(root.join("archive/old/x.txt")).unwrap(), "x");
        assert!(!root.join("a.jpg").exists() && !root.join("old").exists() && !root.join("gone.tmp").exists() && !root.join("notes.txt").exists());
        assert!(root.join("c.jpg").exists(), "the step left out didn't run");

        let info = &journal.list()[0];
        assert_eq!((info.kind, info.who.as_str(), info.what.as_str()), (Kind::Plan, "mcp: test", "Sort by year"));
        let report = journal.undo(id.expect("one entry")).unwrap();
        // macOS gives nothing back out of its Trash: there the deleted file stays in it, and
        // the undo says so.
        let stays_binned = cfg!(target_os = "macos");
        assert_eq!(report.left, u64::from(stays_binned), "{:?}", report.notes);
        for (name, text) in [("a.jpg", "a"), ("b.jpg", "b"), ("c.jpg", "c"), ("notes.txt", "notes"), ("old/x.txt", "x"), ("gone.tmp", "tmp")] {
            if stays_binned && name == "gone.tmp" {
                assert!(!root.join(name).exists() && report.notes.iter().any(|n| n.contains("gone.tmp") && n.contains("Trash")), "{:?}", report.notes);
                continue;
            }
            assert_eq!(fs::read_to_string(root.join(name)).unwrap(), text, "{name} is back");
        }
        let mut left: Vec<String> = fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| !(stays_binned && n == "gone.tmp")).collect();
        left.sort();
        let was: Vec<&str> = ["a.jpg", "b.jpg", "c.jpg", "gone.tmp", "notes.txt", "old"].into_iter().filter(|n| !(stays_binned && *n == "gone.tmp")).collect();
        assert_eq!(left, was, "every folder the plan made is gone again");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_plan_that_no_longer_passes_runs_nothing() {
        let dir = scratch("stale");
        let root = dir.join("root");
        put(&root.join("a.txt"), "a");
        put(&root.join("b.txt"), "b");
        let journal = Journal::at(&dir.join("config"), Options::default());
        let p = Plan { title: "Stale".into(), ops: vec![Op::Move { from: at(&root, "a.txt"), to: at(&root, "x/a.txt") }, Op::Move { from: at(&root, "b.txt"), to: at(&root, "x/b.txt") }] };
        assert!(check(&p, &[], &[show(&root)]).is_ok());
        // Between the proposal and Enter, somebody puts a file where the plan wants to write.
        put(&root.join("x/b.txt"), "in the way");
        let (done, id) = apply_to(&p, &[], &root, &journal);
        let problems = done.expect_err("refused as a whole");
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].op, Some(1));
        assert_eq!(id, None, "nothing ran, so nothing is written down");
        assert!(root.join("a.txt").exists() && fs::read_to_string(root.join("x/b.txt")).unwrap() == "in the way");
        // Outside the allowed folder: refused too.
        let out = Plan { title: "Out".into(), ops: vec![Op::Move { from: at(&root, "a.txt"), to: dir.join("config/a.txt").display().to_string() }] };
        assert!(apply_to(&out, &[], &root, &journal).0.is_err());
        assert!(root.join("a.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
