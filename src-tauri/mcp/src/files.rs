//! The file tools (docs/mcp-server-design.md, "File tools"): Catamaran's file engine
//! (`catamaran-core`) without its window, limited to the roots.
//!
//! What the window gives and the server replaces: name clashes follow `on_conflict` instead of
//! a dialog; progress goes out as `notifications/progress` when the request has a progress
//! token; `notifications/cancelled` stops an operation after the current file (the protocol
//! then drops the reply, so `operation_status` keeps the partial summary); one operation that
//! changes files runs at a time (core `OpState`), a second gets `busy`; listings and results
//! are capped and say `truncated`; reads are chunked.

use crate::server::{Catamaran, ToolResult};
use catamaran_core::file_ops::{self, Answer, Conflict, Job, Mode, OpError, Overwrite, Progress, Summary};
use catamaran_core::journal::{self, Journal, Kind, Recorder};
use catamaran_core::{archive, comments, fs_ops, search, spacemap, sync, tools, viewer};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, ProgressNotificationParam};
use rmcp::service::RequestContext;
use rmcp::{schemars, tool, tool_router, ErrorData, RoleServer};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// File tools that change files; `--read-only` leaves them out.
pub const FILE_WRITE_TOOLS: &[&str] = &[
    "create_folder", "create_file", "rename", "copy", "move", "delete", "pack", "unpack", "archive_add", "archive_delete",
    "set_attributes", "set_comment", "sync_apply", "journal_undo", "plan_propose",
];

/// Search hits that get their first matching line, and the most characters of a line shown.
const MATCH_LINES: usize = 200;
const LINE_SHOWN: usize = 300;

/// Most bytes `read_bytes` returns in one call.
const MAX_BYTES: usize = 64 * 1024;
/// Most lines and characters `read_text` returns in one call.
const MAX_LINES: usize = 1000;
const MAX_TEXT: usize = 256 * 1024;

// ---------- Results ----------

/// A structured result with a one-line summary first (the JSON follows as text too).
fn ok(summary: impl Into<String>, value: Value) -> ToolResult {
    let mut r = CallToolResult::structured(value);
    r.content.insert(0, ContentBlock::text(summary.into()));
    Ok(r)
}

fn fail(kind: &str, message: impl Into<String>) -> ToolResult {
    Ok(CallToolResult::structured_error(json!({ "kind": kind, "message": message.into() })))
}

fn op_failed(e: OpError) -> ToolResult {
    let kind = serde_json::to_value(e.kind).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_else(|| "other".into());
    fail(&kind, e.message)
}

fn internal(e: impl std::fmt::Display) -> ErrorData {
    ErrorData::internal_error(e.to_string(), None)
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, ErrorData> {
    tokio::task::spawn_blocking(f).await.map_err(internal)
}

/// Checks a path argument against the roots, or returns the refusal from the tool.
macro_rules! checked {
    ($self:ident, $arg:expr) => {
        match $self.roots.check(&$arg) {
            Ok(p) => p,
            Err(why) => return fail("path", why),
        }
    };
}

fn text(p: &Path) -> String {
    p.display().to_string()
}

fn size_text(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{:.1} KB", b as f64 / 1024.0),
        b => format!("{b} bytes"),
    }
}

/// "Copied 12 files, 2 folders (3.4 MB); 1 skipped; 2 problems; cancelled".
fn describe(verb: &str, s: &Summary) -> String {
    let mut out = format!("{verb} {} file{}", s.files, if s.files == 1 { "" } else { "s" });
    if s.dirs > 0 {
        out += &format!(", {} folder{}", s.dirs, if s.dirs == 1 { "" } else { "s" });
    }
    if s.bytes > 0 {
        out += &format!(" ({})", size_text(s.bytes));
    }
    if s.skipped > 0 {
        out += &format!("; {} skipped (already in the target and kept, or a linked folder not followed)", s.skipped);
    }
    let errors = s.errors.len() as u64 + s.more_errors;
    if errors > 0 {
        out += &format!("; {errors} problem{}", if errors == 1 { "" } else { "s" });
    }
    if s.cancelled {
        out += "; cancelled before the end";
    }
    out
}

/// An operation's summary as the tools return it. `incomplete` is renamed `notFullyDone`, and
/// both it and `skipped` say what they mean, so a kept file doesn't read as a failure.
fn summary_value(s: &Summary) -> Value {
    json!({
        "files": s.files, "dirs": s.dirs, "bytes": s.bytes,
        "skipped": s.skipped,
        "errors": s.errors, "moreErrors": s.more_errors, "cancelled": s.cancelled,
        "notFullyDone": s.incomplete,
        "meaning": "skipped: items left alone (a file of the same name already in the target, kept by on_conflict skip; or a linked folder not followed). notFullyDone: the sources given that were skipped, failed in part, or not reached before a cancel.",
    })
}

/// What to do with a name clash, from `on_conflict`: the policy, and whether to stop at the first.
fn conflict_policy(on_conflict: Option<&str>) -> Result<(Overwrite, bool), String> {
    match on_conflict.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") | Some("skip") => Ok((Overwrite::Skip, false)),
        Some("overwrite") | Some("replace") => Ok((Overwrite::Replace, false)),
        Some("overwrite_older") | Some("older") => Ok((Overwrite::Older, false)),
        Some("fail") | Some("stop") => Ok((Overwrite::Ask, true)),
        Some(other) => Err(format!("on_conflict \"{other}\": use skip, overwrite, overwrite_older or fail")),
    }
}

/// Entries from the engine carry `name` without the extension. For the tools, `name` is the
/// whole name (what rename, read_text and the rest expect at the end of a path) and `stem` the
/// part before the extension.
fn whole_names(value: &mut Value, key: &str) {
    let Some(items) = value.get_mut(key).and_then(Value::as_array_mut) else {
        return;
    };
    for e in items {
        let (Some(stem), ext) = (e["name"].as_str().map(String::from), e["ext"].as_str().unwrap_or("").to_string()) else {
            continue;
        };
        e["name"] = json!(if ext.is_empty() { stem.clone() } else { format!("{stem}.{ext}") });
        e["stem"] = json!(stem);
    }
}

/// Gives each item of `value[key]` that has a comment (`descript.ion` in its folder) a `comment`
/// field. `path_of` says where an item is.
fn add_comments(value: &mut Value, key: &str, path_of: impl Fn(&Value) -> Option<PathBuf>) {
    let mut reader = comments::Reader::default();
    for e in value.get_mut(key).and_then(Value::as_array_mut).into_iter().flatten() {
        let found = path_of(e).and_then(|p| reader.comment(&p).map(str::to_string));
        if let Some(c) = found {
            e["comment"] = json!(c);
        }
    }
}

/// Keeps the first `max` items of `value[key]` (an array) and says whether some were left out.
fn cap(value: &mut Value, key: &str, offset: usize, max: usize) -> (usize, bool) {
    let Some(items) = value.get_mut(key).and_then(Value::as_array_mut) else {
        return (0, false);
    };
    let total = items.len();
    let kept: Vec<Value> = items.drain(..).skip(offset).take(max).collect();
    let truncated = offset + kept.len() < total;
    *items = kept;
    (total, truncated)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { ABC[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}

fn encoding(name: Option<&str>) -> Result<Option<viewer::Enc>, String> {
    match name.map(|s| s.trim().to_ascii_lowercase().replace(['-', '_'], "")).as_deref() {
        None | Some("") | Some("auto") => Ok(None),
        Some("utf8") => Ok(Some(viewer::Enc::Utf8)),
        Some("utf16") | Some("utf16le") => Ok(Some(viewer::Enc::Utf16le)),
        Some("utf16be") => Ok(Some(viewer::Enc::Utf16be)),
        Some(other) => Err(format!("encoding \"{other}\": use auto, utf8, utf16le or utf16be")),
    }
}

/// Finds `wanted` in a file from `from` (forward), streaming it, and returns where: the byte
/// offset, the line number (files up to 10 MB) and the line, cut to LINE_SHOWN characters.
fn first_match(path: &Path, wanted: &str, ignore_case: bool, forced: Option<viewer::Enc>) -> Result<Option<Value>, String> {
    let (mut file, size) = viewer::open(&text(path))?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let view = viewer::route(&mut file, &name, size).map_err(|e| e.to_string())?;
    let enc = forced.unwrap_or(view.encoding);
    let needle = enc.encode(wanted);
    let Some(at) = viewer::find(&mut file, size, 0, &needle, ignore_case, false).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let floor = if enc == view.encoding { view.text_start } else { 0 };
    let index = if size <= viewer::INDEX_LIMIT { viewer::LineIndex::build(&mut file, size, floor, enc).ok() } else { None };
    let w = viewer::window(&mut file, size, floor, enc, viewer::Anchor::Offset(at), 0, 1, index.as_ref(), Some((at, needle.len() as u64)))
        .map_err(|e| e.to_string())?;
    let line = w.lines.first();
    let shown = line.map(|l| {
        let t = l.text.trim_end();
        if t.chars().count() > LINE_SHOWN { t.chars().take(LINE_SHOWN).collect::<String>() + "…" } else { t.to_string() }
    });
    Ok(Some(json!({ "offset": at, "line": w.first_line.map(|f| f + 1), "lineText": shown })))
}

// ---------- Running operations ----------

/// Sets `flag` when the request is cancelled (or the time limit passes, which also sets
/// `timed_out`). Abort the returned task when the work is done.
fn watch(ctx: &RequestContext<RoleServer>, flag: Arc<AtomicBool>, limit: Option<Duration>, timed_out: Arc<AtomicBool>) -> tokio::task::JoinHandle<()> {
    let ct = ctx.ct.clone();
    tokio::spawn(async move {
        let limit = limit.unwrap_or(Duration::from_secs(60 * 60 * 24 * 365));
        tokio::select! {
            _ = ct.cancelled() => {}
            _ = tokio::time::sleep(limit) => timed_out.store(true, Ordering::SeqCst),
        }
        flag.store(true, Ordering::SeqCst);
    })
}

/// Sends `notifications/progress` for the request (if it asked for them) from what the work
/// reports; finishes when the sender is dropped.
fn progress_sender(ctx: &RequestContext<RoleServer>) -> (tokio::sync::mpsc::UnboundedSender<(f64, String)>, tokio::task::JoinHandle<()>) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(f64, String)>();
    let token = ctx.meta.get_progress_token();
    let peer = ctx.peer.clone();
    let task = tokio::spawn(async move {
        while let Some((done, message)) = rx.recv().await {
            if let Some(token) = &token {
                let _ = peer.notify_progress(ProgressNotificationParam::new(token.clone(), done).with_message(message)).await;
            }
        }
    });
    (tx, task)
}

/// Who a journal entry of this client is from: "mcp: <the client's name>".
fn who(ctx: &RequestContext<RoleServer>) -> String {
    match ctx.peer.peer_info() {
        Some(info) if !info.client_info.name.trim().is_empty() => format!("mcp: {}", info.client_info.name.trim()),
        _ => "mcp".into(),
    }
}

/// A recorder of `journal` (off without one).
fn recorder(journal: &Option<Journal>) -> Recorder {
    journal.as_ref().map(Journal::recorder).unwrap_or_default()
}

/// Adds what an operation wrote down to the journal; the entry's id, if there is one.
fn written(journal: &Option<Journal>, kind: Kind, who: &str, what: String, place: &Path, items: usize, recorder: Recorder) -> Option<u64> {
    journal.as_ref()?.add(kind, who, what, &text(place), items as u64, recorder, None)
}

/// One file operation's work: gets the cancel flag and the progress callback, returns the
/// summary line and the result.
type Work = Box<dyn FnOnce(&AtomicBool, &mut dyn FnMut(&Progress)) -> Result<(String, Value), OpError> + Send>;

impl Catamaran {
    /// Runs a file operation on a blocking thread: one at a time when `exclusive` (anything that
    /// changes files), with progress, cancel, and its state kept for `operation_status`.
    async fn operation(&self, ctx: &RequestContext<RoleServer>, tool: &'static str, exclusive: bool, work: Work) -> ToolResult {
        let cancel = Arc::new(AtomicBool::new(false));
        let watcher = watch(ctx, cancel.clone(), None, Arc::new(AtomicBool::new(false)));
        let (tx, sender) = progress_sender(ctx);
        let ops = self.ops.clone();
        let status = self.status.clone();
        let flag = cancel.clone();
        let outcome = blocking(move || {
            let _guard = if exclusive { Some(ops.begin()?) } else { None };
            let started = Instant::now();
            if exclusive {
                *status.lock().unwrap() = json!({ "tool": tool, "running": true, "progress": null });
            }
            let mut report = |p: &Progress| {
                let message = format!("{} files, {}: {}", p.files, size_text(p.bytes), p.current);
                let _ = tx.send((p.files as f64, message));
                if exclusive {
                    if let Ok(mut s) = status.lock() {
                        s["progress"] = json!(p);
                    }
                }
            };
            let result = work(&flag, &mut report);
            if exclusive {
                let mut s = status.lock().unwrap();
                *s = match &result {
                    Ok((summary, value)) => json!({ "tool": tool, "running": false, "summary": summary, "result": value, "seconds": started.elapsed().as_secs_f64() }),
                    Err(e) => json!({ "tool": tool, "running": false, "error": { "kind": e.kind, "message": e.message } }),
                };
            }
            result
        })
        .await?;
        watcher.abort();
        let _ = sender.await; // progress notifications go out before the reply
        match outcome {
            Ok((summary, value)) => ok(summary, value),
            Err(e) => op_failed(e),
        }
    }

    /// Copy or move, with clashes following `on_conflict`.
    async fn transfer(&self, ctx: RequestContext<RoleServer>, mode: Mode, p: TransferParams) -> ToolResult {
        let (overwrite, stop_at_clash) = match conflict_policy(p.on_conflict.as_deref()) {
            Ok(x) => x,
            Err(why) => return fail("invalid", why),
        };
        if p.sources.is_empty() {
            return fail("invalid", "Give at least one source");
        }
        let (mut sources, mut commented) = (Vec::new(), Vec::new());
        for s in &p.sources {
            let path = checked!(self, s);
            if mode == Mode::Move && self.roots.is_root(&path) {
                return fail("denied", format!("{s} is one of the allowed folders itself and can't be moved"));
            }
            if !self.roots.is_root(&path) {
                commented.push(text(&path)); // the comment of a root itself lies outside it
            }
            sources.push(text(&path));
        }
        let dest = checked!(self, p.dest_dir);
        let new_name = p.new_name.clone();
        let (verb, tool) = if mode == Mode::Copy { ("Copied", "copy") } else { ("Moved", "move") };
        let (journal, who) = (self.journal(), who(&ctx));
        self.operation(
            &ctx,
            tool,
            true,
            Box::new(move |cancel, report| {
                let mut clash: Option<Conflict> = None;
                let mut ask = |c: &Conflict| {
                    clash = Some(c.clone());
                    Answer::Cancel
                };
                let mut job = Job::new(overwrite, cancel, report, &mut ask);
                job.journal = recorder(&journal);
                let done = file_ops::transfer_items(&sources, &dest, mode, new_name.as_deref(), &mut job);
                let kind = if mode == Mode::Copy { Kind::Copy } else { Kind::Move };
                let entry = written(&journal, kind, &who, journal::describe(&sources), &dest, sources.len(), std::mem::take(&mut job.journal));
                done?;
                file_ops::comments_follow(&commented, &dest, mode, new_name.as_deref(), &mut job);
                let summary = job.summary;
                let mut line = describe(verb, &summary);
                let mut value = summary_value(&summary);
                value["journalEntry"] = json!(entry);
                if stop_at_clash {
                    if let Some(c) = clash {
                        line = format!("{line}. Stopped at a name clash: {} already exists (on_conflict: fail)", c.target);
                        value["cancelled"] = json!(false);
                        value["stoppedAtConflict"] = json!(c);
                    }
                }
                value["dest"] = json!(text(&dest));
                Ok((line, value))
            }),
        )
        .await
    }

    /// For a request without `--allow-permanent-delete`.
    fn permanent_refused() -> ToolResult {
        fail(
            "notAllowed",
            "Permanent delete is switched off for this server: leave out permanent (items go to the Recycle Bin), or ask the user to start catamaran-mcp with --allow-permanent-delete",
        )
    }
}

// ---------- Parameters ----------

#[derive(Deserialize, schemars::JsonSchema)]
pub struct PlanStep {
    /// What the step does: move, copy, rename, delete or new_folder.
    pub op: String,
    /// move and copy: the item's full path as it is now.
    pub from: Option<String>,
    /// move and copy: the item's full new path (the item itself, not the folder it goes into). Folders missing on the way are made.
    pub to: Option<String>,
    /// rename and delete: the item's full path. new_folder: the full path of the folder to make.
    pub path: Option<String>,
    /// rename: the new name, without a folder.
    pub new_name: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct PlanProposeParams {
    /// What the plan does, in a few words. The user sees it above the preview and in the journal.
    pub title: String,
    /// The steps, in the order they run (at most 2000).
    pub steps: Vec<PlanStep>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct FolderSummaryParams {
    /// The folder, as a full path inside the allowed folders.
    pub path: String,
    /// How many of the biggest items to return (default 15, at most 200).
    pub top: Option<usize>,
    /// Count hidden and system items too (default false: as Catamaran's panels show the folder).
    pub include_hidden: Option<bool>,
    /// Stop counting after this many seconds and say so (default 5, at most 60).
    pub seconds: Option<f64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct JournalListParams {
    /// How many entries to return, newest first (default 50, at most 500).
    pub max: Option<usize>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct JournalUndoParams {
    /// The entry's id, from journal_list or from the journalEntry of a file tool's result.
    pub id: u64,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct PathParams {
    /// Absolute path inside one of the allowed folders.
    pub path: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct SpaceMapParams {
    /// Absolute path of a folder inside one of the allowed folders.
    pub path: String,
    /// How many of the folder's own items to list, biggest first (default 30, at most 200).
    pub max_items: Option<usize>,
    /// How many of the biggest files anywhere below the folder to list (default 20, at most 200; 0 for none).
    pub max_files: Option<usize>,
    /// Stop after this many seconds (default 60, at most 600).
    pub time_limit_seconds: Option<u64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct ListParams {
    /// Absolute path of a folder inside one of the allowed folders.
    pub path: String,
    /// Column to sort by: "name" (default), "ext", "time" (modified), "size" or "none" (as the
    /// file system gives them). Folders always come first, by name.
    pub sort: Option<String>,
    /// Reverse the sort order (default false: A to Z, oldest or smallest first).
    pub descending: Option<bool>,
    /// Skip this many entries (for paging through a large folder).
    pub offset: Option<usize>,
}

/// "r-h": read-only set, hidden not set.
fn attributes(text: &str) -> Result<search::Attributes, String> {
    let mut out = search::Attributes::default();
    let mut on = true;
    for c in text.to_lowercase().chars() {
        let slot = match c {
            '-' => {
                on = false;
                continue;
            }
            '+' | ' ' | ',' => continue,
            'r' => &mut out.readonly,
            'a' => &mut out.archive,
            'h' => &mut out.hidden,
            's' => &mut out.system,
            'c' => &mut out.compressed,
            'e' => &mut out.encrypted,
            _ => return Err(format!("attributes: \"{c}\" isn't one of r, a, h, s, c, e")),
        };
        *slot = Some(on);
        on = true;
    }
    Ok(out)
}

/// "name,size" for the duplicate search.
fn same(text: &str) -> Result<search::Same, String> {
    let mut out = search::Same::default();
    for part in text.split([',', ' ', ';']).filter(|p| !p.is_empty()) {
        match part.to_lowercase().as_str() {
            "name" => out.name = true,
            "size" => out.size = true,
            "contents" | "content" => out.contents = true,
            _ => return Err(format!("duplicates: \"{part}\" isn't name, size or contents")),
        }
    }
    Ok(out)
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct SearchParams {
    /// Folder to search in (and below).
    pub path: String,
    /// File masks separated by ";", e.g. "*.rs;*.toml"; after "|" names to leave out ("*.* | *.bak",
    /// "| .git\\ target\\" leaves out whole folders). A mask without * or ? matches anywhere in the
    /// name. Masks ignore case.
    pub mask: Option<String>,
    /// Text the files must contain (empty: names only). Each file hit then has `match`: the
    /// first matching line (line number, offset, text); find_in_file finds the next ones.
    pub text: Option<String>,
    /// Match `text` with its exact case (default false: ignore case). Masks always ignore case.
    pub case_sensitive: Option<bool>,
    /// Also find the text stored as UTF-16, as Windows text files often are.
    pub utf16: Option<bool>,
    /// Text the item's comment (descript.ion) must contain, in any case.
    pub comment: Option<String>,
    /// Folder levels below `path` to enter (0: only its own entries); all when left out.
    pub depth: Option<usize>,
    /// "files", "dirs" or "all" (default).
    pub kind: Option<String>,
    /// Size limits in bytes.
    pub min_size: Option<u64>,
    pub max_size: Option<u64>,
    /// Modified-time limits, milliseconds since 1970-01-01 UTC.
    pub newer_than: Option<i64>,
    pub older_than: Option<i64>,
    /// Also look inside zip, 7z and rar archives (their paths go on into the archive). Not
    /// together with comment, attributes or duplicates. Default false.
    pub archives: Option<bool>,
    /// Attributes that must be set ("r" read-only, "a" archive, "h" hidden, "s" system,
    /// "c" compressed, "e" encrypted), or must not be set after a "-": "h", "r-h".
    pub attributes: Option<String>,
    /// Only files that are there more than once, by "name", "size" or "contents", or several
    /// separated by commas ("name,size"). Each hit then has a `group` number.
    pub duplicates: Option<String>,
    /// Most hits (default and cap: the server's --max-entries).
    pub max_results: Option<usize>,
    /// Stop after this many seconds (default 60, at most 600).
    pub time_limit_seconds: Option<u64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct ReadTextParams {
    /// The file.
    pub path: String,
    /// 1-based line to start at (files up to 10 MB); or use `offset`.
    pub line: Option<u64>,
    /// Byte offset to start at (moved back to the start of its line); default the start of the file.
    pub offset: Option<u64>,
    /// Lines to return (default 200, at most 1000; at most 256 KB of text in all).
    pub count: Option<usize>,
    /// "auto" (default: from the byte order mark), "utf8", "utf16le" or "utf16be".
    pub encoding: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct ReadBytesParams {
    pub path: String,
    /// Byte offset (default 0).
    pub offset: Option<u64>,
    /// Bytes to read (default 4096, at most 65536).
    pub length: Option<usize>,
    /// "hex" (default) or "base64".
    pub format: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct FindParams {
    pub path: String,
    /// Text to find.
    pub text: String,
    /// Byte offset to search from (default 0; for backwards, the end of the file).
    pub from: Option<u64>,
    pub backwards: Option<bool>,
    /// Ignore the case of ASCII letters (default true).
    pub ignore_case: Option<bool>,
    /// "auto" (default), "utf8", "utf16le" or "utf16be".
    pub encoding: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct TwoPathParams {
    pub left: String,
    pub right: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct ArchiveListParams {
    /// The archive (zip, 7z or rar).
    pub archive: String,
    /// Folder inside the zip ("" or left out: its top level), e.g. "docs/img".
    pub folder: Option<String>,
    /// Also list everything inside the folders (default false: one level). Each entry then
    /// has its `path` inside the zip.
    pub recursive: Option<bool>,
    /// Password, if the archive has one.
    pub password: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct ArchiveParams {
    /// The archive (zip, 7z or rar).
    pub archive: String,
    /// Password, if the archive has one.
    pub password: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct SyncScanParams {
    pub left: String,
    pub right: String,
    /// Also compare the folders inside (default true).
    pub subdirs: Option<bool>,
    /// Same size but other date: compare the bytes before calling the files different.
    pub by_content: Option<bool>,
    /// Compare sizes (and content) only, not dates.
    pub ignore_date: Option<bool>,
    /// File masks ("*.txt;*.md | *.bak"); all files when left out.
    pub mask: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct NewItemParams {
    /// The folder to create it in.
    pub parent: String,
    /// Its name; create_folder also takes nested names ("a\\b\\c").
    pub name: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct RenameParams {
    pub path: String,
    /// The new name, in the same folder (no path).
    pub new_name: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct TransferParams {
    /// Files and folders to copy or move.
    pub sources: Vec<String>,
    /// The folder they go into.
    pub dest_dir: String,
    /// A new name in `dest_dir` (only with a single source).
    pub new_name: Option<String>,
    /// When a file with the same name exists in the target: "skip" (default, keep it),
    /// "overwrite", "overwrite_older" (only replace an older file) or "fail" (stop at the first
    /// clash; what was done before it stays done).
    pub on_conflict: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct DeleteParams {
    /// Files and folders to delete (folders with everything in them).
    pub paths: Vec<String>,
    /// Delete for good instead of moving to the Recycle Bin. Only works when the server was
    /// started with --allow-permanent-delete.
    pub permanent: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct PackParams {
    /// Files and folders to pack.
    pub sources: Vec<String>,
    /// The archive to write: .7z or .zip.
    pub dest: String,
    /// Compression level 0 (store) to 9 (smallest); default 6.
    pub level: Option<i64>,
    /// Replace `dest` if it exists (default false: refused).
    pub replace: Option<bool>,
    /// Encrypt the files with this password (AES-256).
    pub password: Option<String>,
    /// Split the archive into files of this many megabytes: x.z01, x.z02… x.zip, or x.7z.001…
    pub volume_mb: Option<f64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct UnpackParams {
    /// The archive (zip, 7z or rar).
    pub archive: String,
    /// The folder to extract into.
    pub dest_dir: String,
    /// Existing files: "skip" (default), "overwrite", "overwrite_older" or "fail".
    pub on_conflict: Option<String>,
    /// Password, if the archive has one.
    pub password: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct ArchiveAddParams {
    /// The zip or 7z file to add to (rewritten).
    pub archive: String,
    /// Files and folders to add.
    pub sources: Vec<String>,
    /// Folder inside the zip to put them in (default: the top level).
    pub folder: Option<String>,
    pub level: Option<i64>,
    /// Password, if the archive has one.
    pub password: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct ArchiveDeleteParams {
    /// The zip or 7z file (rewritten).
    pub archive: String,
    /// Entries to remove ("docs/readme.txt", or a folder "docs" with everything in it).
    pub entries: Vec<String>,
    /// Password, if the archive has one.
    pub password: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct AttributesParams {
    pub paths: Vec<String>,
    /// true sets, false clears, left out keeps.
    pub readonly: Option<bool>,
    pub hidden: Option<bool>,
    pub system: Option<bool>,
    pub archive: Option<bool>,
    /// New modified time, milliseconds since 1970-01-01 UTC.
    pub modified: Option<i64>,
    /// New creation time, same unit.
    pub created: Option<i64>,
    /// Also everything inside the folders given.
    pub recursive: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct CommentParams {
    /// The file or folder.
    pub path: String,
    /// Its new comment (may have several lines); empty removes it.
    pub comment: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct SyncActionParam {
    /// The row's `rel` from sync_scan.
    pub rel: String,
    /// "toRight", "toLeft", "deleteLeft" or "deleteRight" (deletes go to the Recycle Bin).
    pub action: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct SyncApplyParams {
    /// The same two folders as in sync_scan.
    pub left: String,
    pub right: String,
    /// What to do, usually the rows of sync_scan whose action isn't "none".
    pub actions: Vec<SyncActionParam>,
}

// ---------- Tools ----------

#[tool_router(router = file_router, vis = "pub(crate)")]
impl Catamaran {
    #[tool(
        description = "The folders the file tools may use (every path must lie inside one), and the limits: whether permanent delete is allowed and the cap on listed entries.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn allowed_folders(&self) -> ToolResult {
        let roots = self.roots.display();
        ok(
            format!("Allowed folders: {}", roots.join("; ")),
            json!({ "roots": roots, "permanentDelete": self.config.allow_permanent_delete, "maxEntries": self.config.max_entries, "readOnly": self.config.read_only }),
        )
    }

    #[tool(
        description = "List a folder: each entry's name (with extension; `stem` is the part before it), extension, kind (file, dir, link), size, modified time (ms since 1970), attributes and, if it has one, its `comment` (descript.ion). `parent` is the folder above, or null at an allowed folder (nothing above it can be used). Capped at the server's max entries; page with offset.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_dir(&self, Parameters(p): Parameters<ListParams>) -> ToolResult {
        let dir = checked!(self, p.path);
        let by = match p.sort.as_deref().map(str::to_ascii_lowercase).as_deref() {
            None | Some("") | Some("name") => fs_ops::SortBy::Name,
            Some("ext") | Some("extension") => fs_ops::SortBy::Ext,
            Some("time") | Some("date") | Some("modified") => fs_ops::SortBy::Time,
            Some("size") => fs_ops::SortBy::Size,
            Some("none") => fs_ops::SortBy::None,
            Some(other) => return fail("invalid", format!("sort \"{other}\": use name, ext, time, size or none")),
        };
        let spec = fs_ops::SortSpec { by, desc: p.descending.unwrap_or(false), dirs_by_name: true };
        let path = text(&dir);
        let listing = match blocking(move || fs_ops::read_listing(&path, spec)).await? {
            Ok(l) => l,
            Err(why) => return fail("notFound", why),
        };
        let mut value = serde_json::to_value(listing).map_err(internal)?;
        whole_names(&mut value, "entries");
        let offset = p.offset.unwrap_or(0);
        let (total, truncated) = cap(&mut value, "entries", offset, self.config.max_entries);
        let folder = dir.clone();
        let mut value = blocking(move || {
            add_comments(&mut value, "entries", |e| Some(folder.join(e["name"].as_str()?)));
            value
        })
        .await?;
        value["total"] = json!(total);
        value["offset"] = json!(offset);
        value["truncated"] = json!(truncated);
        if self.roots.is_root(&dir) {
            value["parent"] = Value::Null; // above a root is out of bounds
        }
        let more = if truncated { format!(" (showing {} from {offset}; page with offset)", value["entries"].as_array().map_or(0, Vec::len)) } else { String::new() };
        ok(format!("{}: {total} entries{more}", text(&dir)), value)
    }

    #[tool(description = "The drives that hold an allowed folder: root, label and kind (fixed, removable, network…).", annotations(read_only_hint = true, open_world_hint = false))]
    async fn list_drives(&self) -> ToolResult {
        let drives = blocking(fs_ops::drives).await?;
        let list: Vec<Value> = drives
            .into_iter()
            .filter_map(|d| serde_json::to_value(d).ok())
            .filter(|d| d["root"].as_str().is_some_and(|r| self.roots.any_on_drive(r)))
            .collect();
        ok(format!("{} drive(s)", list.len()), json!({ "drives": list }))
    }

    #[tool(description = "Free and total space of the drive that holds a path, with its label.", annotations(read_only_hint = true, open_world_hint = false))]
    async fn disk_space(&self, Parameters(p): Parameters<PathParams>) -> ToolResult {
        let path = checked!(self, p.path);
        match blocking(move || fs_ops::space(&path)).await? {
            Ok(space) => {
                let v = serde_json::to_value(space).map_err(internal)?;
                ok(format!("{}: {} free of {}", v["root"].as_str().unwrap_or(""), size_text(v["free"].as_u64().unwrap_or(0)), size_text(v["total"].as_u64().unwrap_or(0))), v)
            }
            Err(why) => fail("other", why),
        }
    }

    #[tool(description = "Size of a file or folder with everything in it: files, folders, bytes, and items that couldn't be read.", annotations(read_only_hint = true, open_world_hint = false))]
    async fn dir_size(&self, Parameters(p): Parameters<PathParams>) -> ToolResult {
        let path = checked!(self, p.path);
        let shown = text(&path);
        let total = blocking(move || {
            let mut total = fs_ops::Occupied::default();
            fs_ops::measure(&path, &mut total);
            total
        })
        .await?;
        let v = serde_json::to_value(total).map_err(internal)?;
        ok(format!("{shown}: {} in {} files", size_text(v["bytes"].as_u64().unwrap_or(0)), v["files"]), v)
    }

    #[tool(
        description = "What takes the space in a folder: its own items biggest first (each with its size, the files in it and its share of the folder), and the biggest files anywhere below it. To look deeper, call it again on one of the folders. Sizes are file lengths; links aren't followed. Progress is reported and it can be cancelled; at its time limit it reports what it has read so far (complete: false).",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn space_map(&self, ctx: RequestContext<RoleServer>, Parameters(p): Parameters<SpaceMapParams>) -> ToolResult {
        let root = checked!(self, p.path);
        let shown = text(&root);
        let max_items = p.max_items.unwrap_or(30).clamp(1, 200);
        let max_files = p.max_files.unwrap_or(20).min(200);
        let limit = Duration::from_secs(p.time_limit_seconds.unwrap_or(60).clamp(1, 600));
        let cancel = Arc::new(AtomicBool::new(false));
        let timed_out = Arc::new(AtomicBool::new(false));
        let watcher = watch(&ctx, cancel.clone(), Some(limit), timed_out.clone());
        let (tx, sender) = progress_sender(&ctx);
        let flag = cancel.clone();
        let outcome = blocking(move || {
            let mut last = Instant::now();
            let mut tick = |t: &spacemap::Totals| {
                if last.elapsed() >= Duration::from_millis(500) {
                    let _ = tx.send((t.files as f64, format!("{} files read, {}", t.files, size_text(t.bytes))));
                    last = Instant::now();
                }
            };
            let map = spacemap::scan(&root, &flag, &mut tick)?;
            let whole = map.tree.size;
            let share = |size: u64| if whole == 0 { 0.0 } else { (size as f64 / whole as f64 * 10_000.0).round() / 10_000.0 };
            let items: Vec<Value> = map.tree.children.iter().take(max_items)
                .map(|c| json!({ "name": &*c.name, "path": text(&root.join(&*c.name)), "isDir": c.is_dir, "size": c.size, "files": c.files, "share": share(c.size) }))
                .collect();
            let more = map.tree.children.iter().skip(max_items);
            let files: Vec<Value> = map.biggest_files(max_files).into_iter()
                .map(|f| json!({ "path": text(&root.join(&f.path)), "size": f.size, "share": share(f.size) }))
                .collect();
            Ok::<_, String>(json!({
                // What was read in full: a folder cut short by the time limit isn't counted.
                "bytes": whole, "files": map.tree.files, "dirs": map.totals.dirs, "unreadable": map.totals.unreadable,
                "complete": map.finished,
                "items": items,
                "moreItems": { "count": more.clone().count(), "bytes": more.map(|c| c.size).sum::<u64>() },
                "biggestFiles": files,
            }))
        })
        .await?;
        watcher.abort();
        let _ = sender.await;
        let mut v = match outcome {
            Ok(v) => v,
            Err(why) => return fail("notFound", why),
        };
        v["path"] = json!(shown);
        v["timedOut"] = json!(timed_out.load(Ordering::SeqCst));
        let top: Vec<String> = v["items"].as_array().into_iter().flatten().take(3)
            .map(|i| format!("{} ({})", i["name"].as_str().unwrap_or(""), size_text(i["size"].as_u64().unwrap_or(0))))
            .collect();
        let mut line = format!("{shown}: {} in {} files", size_text(v["bytes"].as_u64().unwrap_or(0)), v["files"]);
        if !top.is_empty() {
            line += &format!("; biggest: {}", top.join(", "));
        }
        if v["complete"] != json!(true) {
            line += "; not read to the end (time limit or cancelled): the sizes are of what was read";
        }
        ok(line, v)
    }

    #[tool(
        description = "Search a folder tree by name masks, and optionally for text inside files, with size and date limits. Each hit has its full path, name (with extension) and, for a text search, the first matching line. Results are capped and the search stops at its time limit; progress is reported and it can be cancelled.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn search(&self, ctx: RequestContext<RoleServer>, Parameters(p): Parameters<SearchParams>) -> ToolResult {
        let root = checked!(self, p.path);
        let max = p.max_results.unwrap_or(self.config.max_entries).clamp(1, self.config.max_entries);
        let spec = search::SearchSpec {
            root: text(&root),
            mask: p.mask.unwrap_or_default(),
            text: p.text.unwrap_or_default(),
            case_sensitive: p.case_sensitive.unwrap_or(false),
            utf16: p.utf16.unwrap_or(false),
            comment: p.comment.unwrap_or_default(),
            depth: p.depth,
            kind: p.kind.unwrap_or_default(),
            min_size: p.min_size,
            max_size: p.max_size,
            newer_than: p.newer_than,
            older_than: p.older_than,
            archives: p.archives.unwrap_or(false),
            attributes: match attributes(p.attributes.as_deref().unwrap_or("")) {
                Ok(a) => a,
                Err(why) => return fail("invalid", why),
            },
            duplicates: match same(p.duplicates.as_deref().unwrap_or("")) {
                Ok(d) => d,
                Err(why) => return fail("invalid", why),
            },
            max_results: Some(max),
        };
        let limit = Duration::from_secs(p.time_limit_seconds.unwrap_or(60).clamp(1, 600));
        let cancel = Arc::new(AtomicBool::new(false));
        let timed_out = Arc::new(AtomicBool::new(false));
        let watcher = watch(&ctx, cancel.clone(), Some(limit), timed_out.clone());
        let (tx, sender) = progress_sender(&ctx);
        let flag = cancel.clone();
        let wanted = spec.text.clone();
        let ignore_case = !spec.case_sensitive;
        let outcome = blocking(move || {
            let mut hits = Vec::new();
            let mut on_hit = |h: search::Hit| hits.push(h);
            let mut on_progress = |pr: &search::SearchProgress| {
                let _ = tx.send((pr.found as f64, format!("{} found, {} files looked at: {}", pr.found, pr.files, pr.current)));
            };
            let summary = search::search(&spec, &flag, &mut on_hit, &mut on_progress)?;
            let mut hits = serde_json::to_value(&hits).map_err(|e| e.to_string())?;
            // Where the text is: the first matching line of each file hit (the first MATCH_LINES).
            if !wanted.is_empty() {
                for h in hits.as_array_mut().into_iter().flatten().take(MATCH_LINES) {
                    if h["isDir"] == json!(true) || flag.load(Ordering::SeqCst) {
                        continue;
                    }
                    if let Some(path) = h["path"].as_str().map(String::from) {
                        if let Ok(Some(m)) = first_match(Path::new(&path), &wanted, ignore_case, None) {
                            h["match"] = m;
                        }
                    }
                }
            }
            let mut found = json!({ "hits": hits });
            add_comments(&mut found, "hits", |h| Some(PathBuf::from(h["path"].as_str()?)));
            let hits = found["hits"].take();
            Ok::<_, String>((hits, summary))
        })
        .await?;
        watcher.abort();
        let _ = sender.await;
        let (hits, summary) = match outcome {
            Ok(x) => x,
            Err(why) => return fail("notFound", why),
        };
        let timed_out = timed_out.load(Ordering::SeqCst);
        let mut v = serde_json::to_value(&summary).map_err(internal)?;
        v["timedOut"] = json!(timed_out);
        v["hits"] = hits;
        whole_names(&mut v, "hits");
        let mut line = format!("{} found ({} files and {} folders looked at)", summary.found, summary.files, summary.dirs);
        if summary.truncated {
            line += &format!("; stopped at {max} results");
        }
        if timed_out {
            line += &format!("; stopped at the time limit ({} s)", limit.as_secs());
        } else if summary.cancelled {
            line += "; cancelled";
        }
        ok(line, v)
    }

    #[tool(
        description = "Read lines of a text file from a line number or byte offset (never the whole file): each line with its byte offset (and line number for files up to 10 MB), plus where the next call should start.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn read_text(&self, Parameters(p): Parameters<ReadTextParams>) -> ToolResult {
        let path = checked!(self, p.path);
        let forced = match encoding(p.encoding.as_deref()) {
            Ok(e) => e,
            Err(why) => return fail("invalid", why),
        };
        let count = p.count.unwrap_or(200).clamp(1, MAX_LINES);
        let shown = text(&path);
        let outcome = blocking(move || -> Result<Value, String> {
            let (mut file, size) = viewer::open(&text(&path))?;
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let view = viewer::route(&mut file, &name, size).map_err(|e| e.to_string())?;
            if view.kind != "text" && forced.is_none() {
                return Err(format!("{} looks like a {} file; use read_bytes (or give an encoding to read it as text anyway)", text(&path), view.kind));
            }
            let enc = forced.unwrap_or(view.encoding);
            let floor = if enc == view.encoding { view.text_start } else { 0 };
            let index = if size <= viewer::INDEX_LIMIT { Some(viewer::LineIndex::build(&mut file, size, floor, enc).map_err(|e| e.to_string())?) } else { None };
            let anchor = match (p.line, p.offset) {
                (Some(line), _) if index.is_some() => viewer::Anchor::Line(line.max(1) - 1),
                (Some(_), _) => return Err("Line numbers work for files up to 10 MB; use offset (bytes) for larger files".into()),
                (None, offset) => viewer::Anchor::Offset(offset.unwrap_or(floor)),
            };
            let w = viewer::window(&mut file, size, floor, enc, anchor, 0, count, index.as_ref(), None).map_err(|e| e.to_string())?;
            let mut used = 0;
            let mut lines = Vec::new();
            let mut next = w.next;
            let mut eof = w.eof;
            for (i, l) in w.lines.iter().enumerate() {
                if used + l.text.len() > MAX_TEXT && !lines.is_empty() {
                    next = l.start;
                    eof = false;
                    break;
                }
                used += l.text.len();
                lines.push(json!({ "line": w.first_line.map(|f| f + i as u64 + 1), "offset": l.start, "text": l.text }));
            }
            Ok(json!({
                "path": text(&path), "size": size, "encoding": enc, "lineCount": w.line_count,
                "lines": lines, "eof": eof, "next": if eof { Value::Null } else { json!(next) },
            }))
        })
        .await?;
        match outcome {
            Ok(v) => {
                let n = v["lines"].as_array().map_or(0, Vec::len);
                let first = v["lines"][0]["line"].as_u64();
                let at = first.map(|f| format!("lines {f}–{}", f + n as u64 - 1)).unwrap_or_else(|| format!("{n} lines"));
                let more = if v["eof"] == json!(true) { " (to the end)".to_string() } else { format!("; continue with offset {}", v["next"]) };
                ok(format!("{shown}: {at}{more}"), v)
            }
            Err(why) => fail("other", why),
        }
    }

    #[tool(description = "Read bytes of a file at an offset, as hex or base64 (at most 64 KB a call).", annotations(read_only_hint = true, open_world_hint = false))]
    async fn read_bytes(&self, Parameters(p): Parameters<ReadBytesParams>) -> ToolResult {
        let path = checked!(self, p.path);
        let b64 = match p.format.as_deref().map(str::to_ascii_lowercase).as_deref() {
            None | Some("") | Some("hex") => false,
            Some("base64") => true,
            Some(other) => return fail("invalid", format!("format \"{other}\": use hex or base64")),
        };
        let offset = p.offset.unwrap_or(0);
        let len = p.length.unwrap_or(4096).clamp(1, MAX_BYTES);
        let shown = text(&path);
        let outcome = blocking(move || -> Result<(Vec<u8>, u64), String> {
            let (mut file, size) = viewer::open(&text(&path))?;
            Ok((viewer::read_at(&mut file, offset, len).map_err(|e| e.to_string())?, size))
        })
        .await?;
        match outcome {
            Ok((bytes, size)) => {
                let data = if b64 { base64(&bytes) } else { hex(&bytes) };
                let end = offset + bytes.len() as u64;
                ok(
                    format!("{shown}: {} bytes from offset {offset} of {size}", bytes.len()),
                    json!({ "size": size, "offset": offset, "length": bytes.len(), "format": if b64 { "base64" } else { "hex" }, "data": data, "eof": end >= size }),
                )
            }
            Err(why) => fail("other", why),
        }
    }

    #[tool(
        description = "Find text in a file, forward or backward from a byte offset, streaming the file in pieces. Returns the match's offset and the line it is on; call again from offset+1 for the next one.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn find_in_file(&self, Parameters(p): Parameters<FindParams>) -> ToolResult {
        let path = checked!(self, p.path);
        if p.text.is_empty() {
            return fail("invalid", "Give the text to find");
        }
        let forced = match encoding(p.encoding.as_deref()) {
            Ok(e) => e,
            Err(why) => return fail("invalid", why),
        };
        let shown = text(&path);
        let outcome = blocking(move || -> Result<Value, String> {
            let (mut file, size) = viewer::open(&text(&path))?;
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let view = viewer::route(&mut file, &name, size).map_err(|e| e.to_string())?;
            let enc = forced.unwrap_or(view.encoding);
            let needle = enc.encode(&p.text);
            let backwards = p.backwards.unwrap_or(false);
            let from = p.from.unwrap_or(if backwards { size } else { 0 });
            let hit = viewer::find(&mut file, size, from, &needle, p.ignore_case.unwrap_or(true), backwards).map_err(|e| e.to_string())?;
            let Some(at) = hit else {
                return Ok(json!({ "found": false }));
            };
            let floor = if enc == view.encoding { view.text_start } else { 0 };
            let index = if size <= viewer::INDEX_LIMIT { viewer::LineIndex::build(&mut file, size, floor, enc).ok() } else { None };
            let w = viewer::window(&mut file, size, floor, enc, viewer::Anchor::Offset(at), 0, 1, index.as_ref(), Some((at, needle.len() as u64)))
                .map_err(|e| e.to_string())?;
            let line = w.lines.first();
            Ok(json!({
                "found": true, "offset": at, "length": needle.len(),
                "line": w.first_line.map(|f| f + 1), "lineOffset": line.map(|l| l.start), "lineText": line.map(|l| l.text.clone()),
            }))
        })
        .await?;
        match outcome {
            Ok(v) if v["found"] == json!(true) => ok(format!("{shown}: found at offset {}{}", v["offset"], v["line"].as_u64().map(|l| format!(", line {l}")).unwrap_or_default()), v),
            Ok(v) => ok(format!("{shown}: not found"), v),
            Err(why) => fail("other", why),
        }
    }

    #[tool(
        description = "Compare two files by content: identical or not, the first differing byte, and for text files a line-by-line diff (rows capped).",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn compare_files(&self, Parameters(p): Parameters<TwoPathParams>) -> ToolResult {
        let (left, right) = (checked!(self, p.left), checked!(self, p.right));
        match blocking(move || tools::compare_paths(&left, &right)).await? {
            Ok(c) => {
                let line = if c.identical { "The files are identical".to_string() } else if c.text { format!("The files differ: {} changed part(s)", c.changes) } else { format!("The files differ from byte {}", c.first_difference.unwrap_or(0)) };
                let was_truncated = c.truncated;
                let mut v = serde_json::to_value(c).map_err(internal)?;
                let (_, cut) = cap(&mut v, "rows", 0, self.config.max_entries);
                v["truncated"] = json!(was_truncated || cut);
                ok(line, v)
            }
            Err(why) => fail("other", why),
        }
    }

    #[tool(
        description = "List what's in an archive (zip, 7z, rar): one folder level (default; folders inside have isDir true, list them with folder or recursive), or everything with recursive: true. Each entry has its name (with extension) and its path inside the zip.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_archive(&self, Parameters(p): Parameters<ArchiveListParams>) -> ToolResult {
        let archive = checked!(self, p.archive);
        let start = p.folder.unwrap_or_default().replace('\\', "/").trim_matches('/').to_string();
        let recursive = p.recursive.unwrap_or(false);
        let password = p.password;
        let max = self.config.max_entries;
        let outcome = blocking(move || -> Result<(Vec<Value>, bool), String> {
            let mut out = Vec::new();
            let mut folders = std::collections::VecDeque::from([start]);
            while let Some(folder) = folders.pop_front() {
                let listing = archive::read_archive(&archive, &folder, fs_ops::SortSpec::default(), password.as_deref()).map_err(|e| e.message)?;
                let mut v = serde_json::to_value(listing).map_err(|e| e.to_string())?;
                whole_names(&mut v, "entries");
                for mut e in v["entries"].as_array().cloned().unwrap_or_default() {
                    let name = e["name"].as_str().unwrap_or("").to_string();
                    let path = if folder.is_empty() { name } else { format!("{folder}/{name}") };
                    if recursive && e["isDir"] == json!(true) {
                        folders.push_back(path.clone());
                    }
                    e["path"] = json!(path);
                    if out.len() >= max {
                        return Ok((out, true));
                    }
                    out.push(e);
                }
                if !recursive {
                    break;
                }
            }
            Ok((out, false))
        })
        .await?;
        match outcome {
            Ok((entries, truncated)) => {
                let dirs = entries.iter().filter(|e| e["isDir"] == json!(true)).count();
                let mut line = format!("{} entries", entries.len());
                if truncated {
                    line += &format!(" (stopped at {max})");
                }
                if !recursive && dirs > 0 {
                    line += &format!("; {dirs} of them folders: list them with folder, or everything with recursive: true");
                }
                ok(line, json!({ "entries": entries, "total": entries.len(), "truncated": truncated, "recursive": recursive }))
            }
            Err(why) => fail("other", why),
        }
    }

    #[tool(
        description = "Test an archive (zip, 7z, rar): read every entry and check its checksum. Reports progress and can be cancelled.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn test_archive(&self, ctx: RequestContext<RoleServer>, Parameters(p): Parameters<ArchiveParams>) -> ToolResult {
        let archive = checked!(self, p.archive);
        let password = p.password;
        self.operation(
            &ctx,
            "test_archive",
            false,
            Box::new(move |cancel, report| {
                let mut never = |_: &Conflict| Answer::Skip;
                let mut job = Job::new(Overwrite::Skip, cancel, report, &mut never);
                archive::test_one(&archive, password.as_deref(), &mut job)?;
                let s = job.summary;
                let errors = s.errors.len() as u64 + s.more_errors;
                let line = if errors == 0 && !s.cancelled { format!("{}: all {} files OK", text(&archive), s.files) } else { format!("{}: {}", text(&archive), describe("tested", &s)) };
                let mut v = summary_value(&s);
                v["ok"] = json!(errors == 0);
                Ok((line, v))
            }),
        )
        .await
    }

    #[tool(
        description = "Compare two folders for synchronizing: one row per file or folder that is on either side, with its status (equal, leftNewer, rightNewer, differ, leftOnly, rightOnly) and the proposed action (toRight, toLeft, none). Pass the rows to sync_apply.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn sync_scan(&self, Parameters(p): Parameters<SyncScanParams>) -> ToolResult {
        let (left, right) = (checked!(self, p.left), checked!(self, p.right));
        let options = sync::SyncOptions {
            subdirs: p.subdirs.unwrap_or(true),
            by_content: p.by_content.unwrap_or(false),
            ignore_date: p.ignore_date.unwrap_or(false),
            mask: p.mask.unwrap_or_default(),
        };
        match blocking(move || sync::scan(&left, &right, &options)).await? {
            Ok(scan) => {
                let to_do = scan.rows.iter().filter(|r| r.action != "none").count();
                let was_truncated = scan.truncated;
                let mut v = serde_json::to_value(scan).map_err(internal)?;
                let (total, cut) = cap(&mut v, "rows", 0, self.config.max_entries);
                v["truncated"] = json!(was_truncated || cut);
                ok(format!("{total} rows, {to_do} with an action"), v)
            }
            Err(why) => fail("notFound", why),
        }
    }

    #[tool(
        description = "The running file operation's progress, or the result of the last one (also one that was cancelled: its partial summary).",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn operation_status(&self) -> ToolResult {
        let s = self.status.lock().map(|s| s.clone()).unwrap_or(Value::Null);
        let line = match (s["running"].as_bool(), s["tool"].as_str()) {
            (Some(true), Some(t)) => format!("{t} is running"),
            (Some(false), Some(t)) => format!("Last operation: {t}{}", s["summary"].as_str().map(|x| format!(": {x}")).unwrap_or_default()),
            _ => "No file operation has run yet".into(),
        };
        ok(line, if s.is_null() { json!({ "running": false }) } else { s })
    }

    #[tool(
        description = "What is in a folder and what takes the space: files, folders and bytes at any depth, and the biggest items directly inside it (a folder's size is everything below it), biggest first. Reads only. On a very big folder the count stops after `seconds` and the result says partial: true (every number is then \"at least\").",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn folder_summary(&self, Parameters(p): Parameters<FolderSummaryParams>) -> ToolResult {
        let dir = checked!(self, &p.path);
        let top = p.top.unwrap_or(15).clamp(1, 200);
        let budget = std::time::Duration::from_secs_f64(p.seconds.unwrap_or(5.0).clamp(0.1, 60.0));
        let skip_hidden = !p.include_hidden.unwrap_or(false);
        let never = std::sync::atomic::AtomicBool::new(false);
        match blocking(move || catamaran_core::review::folder_summary(&dir, skip_hidden, top, budget, &never)).await? {
            Ok(s) => {
                let line = format!("{}{} files, {} folders, {} bytes; the {} biggest items listed", if s.partial { "At least " } else { "" }, s.files, s.folders, s.bytes, s.items.len());
                ok(line, serde_json::to_value(&s).map_err(internal)?)
            }
            Err(e) => fail("other", e),
        }
    }

    #[tool(
        description = "The operation journal: what changed files inside the allowed folders, newest first, whoever did it (\"window\": the user in Catamaran; \"mcp: name\": an AI client). open says how many steps journal_undo could still reverse; lost how many can't be undone.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn journal_list(&self, Parameters(p): Parameters<JournalListParams>) -> ToolResult {
        let Some(journal) = self.journal() else {
            return fail("notAvailable", "Catamaran's config folder isn't known, so there is no journal (start catamaran-mcp with --config-dir)");
        };
        if self.roots.is_empty() {
            return fail("path", "No folders are open to the file tools (start catamaran-mcp with --root, or let the client share its roots)");
        }
        let roots = self.roots.clone();
        let max = p.max.unwrap_or(50).clamp(1, 500);
        let (shown, more, outside) = blocking(move || {
            // Entries that touched anything outside the allowed folders aren't shown: their
            // paths are none of this client's business.
            let paths: std::collections::HashMap<u64, Vec<String>> = journal.all_paths().into_iter().collect();
            let (mut shown, mut more, mut outside) = (Vec::new(), 0usize, 0usize);
            for info in journal.list() {
                let inside = paths.get(&info.id).is_some_and(|list| list.iter().all(|path| roots.check(path).is_ok()));
                match (inside, shown.len() < max) {
                    (true, true) => shown.push(info),
                    (true, false) => more += 1,
                    (false, _) => outside += 1,
                }
            }
            (shown, more, outside)
        })
        .await?;
        let line = format!("{} journal entries{}{}", shown.len(), if more > 0 { format!(" ({more} older ones not shown)") } else { String::new() }, if outside > 0 { format!("; {outside} more are outside the allowed folders") } else { String::new() });
        ok(line, json!({ "entries": shown, "moreEntries": more, "outsideAllowedFolders": outside }))
    }

    #[tool(
        description = "What became of the plan last proposed with plan_propose: shown (waiting for the user), applied (with the journal entry to undo it by), stopped at a step, dropped by the user, or replaced by a newer plan.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn plan_status(&self) -> ToolResult {
        match self.ask_window("plan.status", Value::Null).await {
            Ok(v) => ok(format!("Plan: {}", v.get("state").and_then(Value::as_str).unwrap_or("none")), v),
            Err(e) if e.kind == "not_running" => ok("Catamaran isn't running; no plan is shown", json!({ "state": "none", "running": false })),
            Err(e) => crate::server::failed(e),
        }
    }

    // ----- Tools that change files -----

    #[tool(
        description = "Propose a set of file operations to the user instead of running them. Catamaran shows the tree that would result beside the files (new items, moved ones with where they came from, deleted ones struck through); nothing touches the disk until the user presses Enter there. Esc drops the plan, and the user can untick single steps. No tool can apply a plan. The plan is checked first and refused with the reasons if any step can't run: every path a full path inside the allowed folders, sources exist, targets are free (a plan never writes over anything), and no step touches what an earlier step made, moved or deleted. Delete goes to the Recycle Bin. One Undo in Catamaran's journal takes an applied plan back. Catamaran must be running (app_open). Ask plan_status for the outcome.",
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn plan_propose(&self, Parameters(p): Parameters<PlanProposeParams>) -> ToolResult {
        use catamaran_core::plan::{self, Op, Plan, Problem};
        let mut problems: Vec<Problem> = Vec::new();
        let mut ops = Vec::with_capacity(p.steps.len());
        for (i, step) in p.steps.into_iter().enumerate() {
            // Every path goes through the same check as the file tools' arguments.
            let mut path = |name: &str, given: Option<String>| -> String {
                let Some(text) = given.filter(|t| !t.trim().is_empty()) else {
                    problems.push(Problem { op: Some(i), message: format!("{} needs {name}", step.op) });
                    return String::new();
                };
                match self.roots.check(&text) {
                    Ok(path) => path.display().to_string(),
                    Err(why) => {
                        problems.push(Problem { op: Some(i), message: why });
                        text
                    }
                }
            };
            ops.push(match step.op.trim().to_ascii_lowercase().replace('-', "_").as_str() {
                "move" => Op::Move { from: path("from", step.from), to: path("to", step.to) },
                "copy" => Op::Copy { from: path("from", step.from), to: path("to", step.to) },
                "rename" => Op::Rename { path: path("path", step.path), new_name: step.new_name.unwrap_or_default() },
                "delete" => Op::Delete { path: path("path", step.path) },
                "new_folder" | "newfolder" | "mkdir" => Op::NewFolder { path: path("path", step.path) },
                other => {
                    problems.push(Problem { op: Some(i), message: format!("\"{other}\": a step is move, copy, rename, delete or new_folder") });
                    Op::NewFolder { path: String::new() }
                }
            });
        }
        let plan = Plan { title: p.title.trim().chars().take(200).collect(), ops };
        let roots = self.roots.display();
        if problems.is_empty() {
            let (plan, roots) = (plan.clone(), roots.clone());
            problems = blocking(move || plan::check(&plan, &[], &roots).problems).await?;
        }
        if !problems.is_empty() {
            let lines: Vec<String> = problems.iter().take(20).map(|p| match p.op {
                Some(i) => format!("step {}: {}", i + 1, p.message),
                None => p.message.clone(),
            }).collect();
            let listed: Vec<Value> = problems.iter().map(|p| json!({ "step": p.op.map(|i| i + 1), "message": p.message })).collect();
            let message = format!("The plan was not shown: {} problem(s). Nothing was changed. {}", problems.len(), lines.join("; "));
            return Ok(CallToolResult::structured_error(json!({ "kind": "plan", "message": message, "problems": listed })));
        }
        let steps = plan.ops.len();
        match self.ask_window("plan.show", json!({ "title": plan.title, "ops": plan.ops, "roots": roots })).await {
            Ok(v) if v.get("shown").and_then(Value::as_bool) == Some(true) => ok(
                format!("The plan is shown in Catamaran ({steps} step(s)) and waits for the user: Enter there applies it, Esc drops it. Nothing has changed on disk. Ask plan_status for the outcome."),
                v,
            ),
            Ok(v) => Ok(CallToolResult::structured_error(json!({ "kind": "plan", "message": "Catamaran's own check refused the plan; nothing was changed", "problems": v.get("problems") }))),
            Err(e) if e.kind == "not_running" => fail("not_running", "Catamaran isn't running, so the plan can't be shown. Start it with app_open and propose the plan again. Nothing was changed."),
            Err(e) => crate::server::failed(e),
        }
    }

    #[tool(
        description = "Undo one entry of the operation journal (journal_list), as far as that is safe: copies and new files go only if unchanged since, moved and renamed items go back only to a free place, deleted items come back out of the Recycle Bin, replaced files come back if they were kept. Only entries that lie wholly inside the allowed folders. The result says what was left as it is.",
        annotations(read_only_hint = false, destructive_hint = true, open_world_hint = false)
    )]
    async fn journal_undo(&self, ctx: RequestContext<RoleServer>, Parameters(p): Parameters<JournalUndoParams>) -> ToolResult {
        let Some(journal) = self.journal() else {
            return fail("notAvailable", "Catamaran's config folder isn't known, so there is no journal (start catamaran-mcp with --config-dir)");
        };
        let Some(paths) = journal.paths_of(p.id) else {
            return fail("notFound", "No journal entry has this id (see journal_list)");
        };
        for path in &paths {
            if let Err(why) = self.roots.check(path) {
                return fail("denied", format!("This entry touched files outside the allowed folders, so it can only be undone in Catamaran's window (Commands > Journal). {why}"));
            }
        }
        self.operation(
            &ctx,
            "journal_undo",
            true,
            Box::new(move |_cancel, _report| {
                let report = journal.undo(p.id).map_err(|e| OpError::new(file_ops::ErrorKind::Other, e))?;
                let line = match (report.undone, report.left) {
                    (n, 0) => format!("Undone: {n} step(s)"),
                    (0, left) => format!("Nothing could be undone; {left} step(s) left as they are"),
                    (n, left) => format!("Undone: {n} step(s); {left} left as they are"),
                };
                Ok((line, json!(report)))
            }),
        )
        .await
    }

    #[tool(description = "Create a folder (nested names like \"a\\\\b\\\\c\" create every level). Refused if it exists.", annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false))]
    async fn create_folder(&self, ctx: RequestContext<RoleServer>, Parameters(p): Parameters<NewItemParams>) -> ToolResult {
        let parent = checked!(self, p.parent);
        let _ = checked!(self, text(&parent.join(p.name.trim())));
        let (journal, who) = (self.journal(), who(&ctx));
        let work = move || {
            let mut rec = recorder(&journal);
            let done = journal::make_folder(&parent, &p.name, &mut rec);
            written(&journal, Kind::NewFolder, &who, p.name.trim().to_string(), &parent, 1, rec);
            done.map(|first| (first, parent))
        };
        match blocking(work).await? {
            Ok((first, parent)) => ok(format!("Created {}", text(&parent.join(&first))), json!({ "created": text(&parent.join(first)) })),
            Err(e) => op_failed(e),
        }
    }

    #[tool(description = "Create an empty file. An existing file is left as it is.", annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    async fn create_file(&self, ctx: RequestContext<RoleServer>, Parameters(p): Parameters<NewItemParams>) -> ToolResult {
        let parent = checked!(self, p.parent);
        let target = checked!(self, text(&parent.join(p.name.trim())));
        let existed = target.exists();
        let (journal, who) = (self.journal(), who(&ctx));
        let work = move || {
            let mut rec = recorder(&journal);
            let done = journal::make_file(&parent, &p.name, &mut rec);
            written(&journal, Kind::NewFile, &who, p.name.trim().to_string(), &parent, 1, rec);
            done
        };
        match blocking(work).await? {
            Ok(_) if existed => ok(format!("{} already exists; left as it is", text(&target)), json!({ "path": text(&target), "created": false })),
            Ok(_) => ok(format!("Created {}", text(&target)), json!({ "path": text(&target), "created": true })),
            Err(e) => op_failed(e),
        }
    }

    #[tool(description = "Rename a file or folder in its folder. Refused if the new name exists.", annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false))]
    async fn rename(&self, ctx: RequestContext<RoleServer>, Parameters(p): Parameters<RenameParams>) -> ToolResult {
        let path = checked!(self, p.path);
        if self.roots.is_root(&path) {
            return fail("denied", format!("{} is one of the allowed folders itself and can't be renamed", text(&path)));
        }
        let shown = text(&path);
        let (journal, who) = (self.journal(), who(&ctx));
        let work = move || {
            let mut rec = recorder(&journal);
            let done = journal::rename_item(&path, &p.new_name, &mut rec)?;
            let old = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            written(&journal, Kind::Rename, &who, format!("{old} -> {done}"), path.parent().unwrap_or(Path::new("")), 1, rec);
            // Its comment goes along; one that can't be moved doesn't undo the rename.
            if let (Some(dir), Some(old)) = (path.parent(), path.file_name()) {
                let _ = comments::rename(dir, &old.to_string_lossy(), &done);
            }
            Ok::<_, OpError>(done)
        };
        match blocking(work).await? {
            Ok(name) => ok(format!("Renamed {shown} to {name}"), json!({ "renamed": shown, "newName": name })),
            Err(e) => op_failed(e),
        }
    }

    #[tool(
        description = "Copy files and folders into a folder. Name clashes follow on_conflict (default skip: existing files are kept). Reports progress; cancelling stops after the current file (operation_status then has the partial summary).",
        annotations(read_only_hint = false, destructive_hint = true, open_world_hint = false)
    )]
    async fn copy(&self, ctx: RequestContext<RoleServer>, Parameters(p): Parameters<TransferParams>) -> ToolResult {
        self.transfer(ctx, Mode::Copy, p).await
    }

    #[tool(
        name = "move",
        description = "Move files and folders into a folder (a rename on the same drive, copy and delete across drives). Name clashes follow on_conflict (default skip). Reports progress and can be cancelled.",
        annotations(read_only_hint = false, destructive_hint = true, open_world_hint = false)
    )]
    async fn move_items(&self, ctx: RequestContext<RoleServer>, Parameters(p): Parameters<TransferParams>) -> ToolResult {
        self.transfer(ctx, Mode::Move, p).await
    }

    #[tool(
        description = "Delete files and folders (with everything in them). They go to the Recycle Bin; permanent: true deletes for good only when the server allows it.",
        annotations(read_only_hint = false, destructive_hint = true, open_world_hint = false)
    )]
    async fn delete(&self, ctx: RequestContext<RoleServer>, Parameters(p): Parameters<DeleteParams>) -> ToolResult {
        let permanent = p.permanent.unwrap_or(false);
        if permanent && !self.config.allow_permanent_delete {
            return Self::permanent_refused();
        }
        if p.paths.is_empty() {
            return fail("invalid", "Give at least one path");
        }
        let mut paths = Vec::new();
        for s in &p.paths {
            let path = checked!(self, s);
            if self.roots.is_root(&path) {
                return fail("denied", format!("{s} is one of the allowed folders itself and can't be deleted"));
            }
            paths.push(text(&path));
        }
        let (journal, who) = (self.journal(), who(&ctx));
        self.operation(
            &ctx,
            "delete",
            true,
            Box::new(move |cancel, report| {
                let mut rec = recorder(&journal);
                let mut s = file_ops::delete_recorded(&paths, !permanent, cancel, report, Default::default(), &mut rec);
                let place = Path::new(&paths[0]).parent().unwrap_or(Path::new("")).to_path_buf();
                let entry = written(&journal, Kind::Delete, &who, journal::describe(&paths), &place, paths.len(), rec);
                for problem in comments::forget(&paths.iter().map(PathBuf::from).collect::<Vec<_>>()) {
                    s.note(problem);
                }
                let verb = if permanent { "Deleted for good" } else { "Moved to the Recycle Bin:" };
                let mut v = summary_value(&s);
                v["recycleBin"] = json!(!permanent);
                v["journalEntry"] = json!(entry);
                Ok((describe(verb, &s), v))
            }),
        )
        .await
    }

    #[tool(
        description = "Pack files and folders into a new zip or 7z file (level 0–9), optionally with a password or split into parts. Refused if the archive exists unless replace is true.",
        annotations(read_only_hint = false, destructive_hint = true, open_world_hint = false)
    )]
    async fn pack(&self, ctx: RequestContext<RoleServer>, Parameters(p): Parameters<PackParams>) -> ToolResult {
        let mut sources = Vec::new();
        for s in &p.sources {
            sources.push(text(&checked!(self, s)));
        }
        let dest = checked!(self, p.dest);
        if let Some(level) = p.level {
            if !(0..=9).contains(&level) {
                return fail("invalid", "level: 0 (store) to 9 (smallest)");
            }
        }
        if dest.exists() && !p.replace.unwrap_or(false) {
            return fail("exists", format!("{} already exists; give replace: true to write over it", text(&dest)));
        }
        if p.volume_mb.is_some_and(|mb| !(0.0625..=1e6).contains(&mb)) {
            return fail("invalid", "volume_mb: 0.0625 (64 KB) or more");
        }
        let options = archive::Options {
            level: p.level,
            password: p.password,
            volume: p.volume_mb.map(|mb| (mb * 1_048_576.0) as u64),
            solid: true,
            encrypt_names: false,
        };
        let (journal, who) = (self.journal(), who(&ctx));
        self.operation(
            &ctx,
            "pack",
            true,
            Box::new(move |cancel, report| {
                let mut never = |_: &Conflict| Answer::Cancel;
                let mut job = Job::new(Overwrite::Replace, cancel, report, &mut never);
                job.journal = recorder(&journal);
                let done = archive::pack_items(&sources, &dest, &options, &mut job);
                let what = format!("{} into {}", journal::describe(&sources), journal::describe(&[text(&dest)]));
                let entry = written(&journal, Kind::Pack, &who, what, dest.parent().unwrap_or(Path::new("")), sources.len(), std::mem::take(&mut job.journal));
                done?;
                let s = job.summary;
                let mut v = summary_value(&s);
                v["journalEntry"] = json!(entry);
                v["archive"] = json!(text(&dest));
                Ok((format!("{} into {}", describe("Packed", &s), text(&dest)), v))
            }),
        )
        .await
    }

    #[tool(
        description = "Extract a whole archive (zip, 7z, rar) into a folder. Existing files follow on_conflict (default skip). Entries that would land outside the folder are never written.",
        annotations(read_only_hint = false, destructive_hint = true, open_world_hint = false)
    )]
    async fn unpack(&self, ctx: RequestContext<RoleServer>, Parameters(p): Parameters<UnpackParams>) -> ToolResult {
        let (overwrite, stop_at_clash) = match conflict_policy(p.on_conflict.as_deref()) {
            Ok(x) => x,
            Err(why) => return fail("invalid", why),
        };
        let archive = checked!(self, p.archive);
        let dest = checked!(self, p.dest_dir);
        let password = p.password;
        let (journal, who) = (self.journal(), who(&ctx));
        self.operation(
            &ctx,
            "unpack",
            true,
            Box::new(move |cancel, report| {
                let mut clash: Option<Conflict> = None;
                let mut ask = |c: &Conflict| {
                    clash = Some(c.clone());
                    Answer::Cancel
                };
                let mut job = Job::new(overwrite, cancel, report, &mut ask);
                job.journal = recorder(&journal);
                let done = archive::unpack_all(&archive, &dest, password.as_deref(), &mut job);
                let entry = written(&journal, Kind::Unpack, &who, journal::describe(&[text(&archive)]), &dest, 1, std::mem::take(&mut job.journal));
                done?;
                let s = job.summary;
                let mut line = describe("Extracted", &s);
                let mut v = summary_value(&s);
                v["journalEntry"] = json!(entry);
                if let (true, Some(c)) = (stop_at_clash, clash) {
                    line = format!("{line}. Stopped at a name clash: {} already exists (on_conflict: fail)", c.target);
                    v["cancelled"] = json!(false);
                    v["stoppedAtConflict"] = json!(c);
                }
                Ok((line, v))
            }),
        )
        .await
    }

    #[tool(
        description = "Add files and folders to a zip or 7z file (into a folder inside it, optionally). The archive is rewritten; entries with the same names are replaced.",
        annotations(read_only_hint = false, destructive_hint = true, open_world_hint = false)
    )]
    async fn archive_add(&self, ctx: RequestContext<RoleServer>, Parameters(p): Parameters<ArchiveAddParams>) -> ToolResult {
        let archive = checked!(self, p.archive);
        let mut sources = Vec::new();
        for s in &p.sources {
            sources.push(text(&checked!(self, s)));
        }
        if let Some(level) = p.level {
            if !(0..=9).contains(&level) {
                return fail("invalid", "level: 0 (store) to 9 (smallest)");
            }
        }
        let folder = p.folder.unwrap_or_default();
        let options = archive::Options { level: p.level, password: p.password, solid: true, ..Default::default() };
        self.operation(
            &ctx,
            "archive_add",
            true,
            Box::new(move |cancel, report| {
                let mut never = |_: &Conflict| Answer::Cancel;
                let mut job = Job::new(Overwrite::Replace, cancel, report, &mut never);
                archive::add_entries(&archive, &folder, &sources, &options, false, &mut job)?;
                let s = job.summary;
                Ok((format!("{} to {}", describe("Added", &s), text(&archive)), summary_value(&s)))
            }),
        )
        .await
    }

    #[tool(
        description = "Remove entries (files, or folders with everything in them) from a zip or 7z file. The archive is rewritten.",
        annotations(read_only_hint = false, destructive_hint = true, open_world_hint = false)
    )]
    async fn archive_delete(&self, ctx: RequestContext<RoleServer>, Parameters(p): Parameters<ArchiveDeleteParams>) -> ToolResult {
        let archive = checked!(self, p.archive);
        let (entries, password) = (p.entries, p.password);
        self.operation(
            &ctx,
            "archive_delete",
            true,
            Box::new(move |cancel, report| {
                let mut never = |_: &Conflict| Answer::Cancel;
                let mut job = Job::new(Overwrite::Replace, cancel, report, &mut never);
                archive::delete_entries(&archive, &entries, password.as_deref(), &mut job)?;
                let s = job.summary;
                Ok((format!("Removed {} entries from {}", s.files, text(&archive)), summary_value(&s)))
            }),
        )
        .await
    }

    #[tool(
        description = "Set or clear the read-only, hidden, system and archive attributes and the modified or creation time of files and folders (optionally everything inside them).",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn set_attributes(&self, ctx: RequestContext<RoleServer>, Parameters(p): Parameters<AttributesParams>) -> ToolResult {
        let mut paths: Vec<PathBuf> = Vec::new();
        for s in &p.paths {
            paths.push(checked!(self, s));
        }
        let change = tools::AttrChange {
            readonly: p.readonly,
            archive: p.archive,
            hidden: p.hidden,
            system: p.system,
            modified: p.modified,
            created: p.created,
            recursive: p.recursive.unwrap_or(false),
        };
        if change == (tools::AttrChange { recursive: change.recursive, ..Default::default() }) {
            return fail("invalid", "Nothing to change: give readonly, hidden, system, archive, modified or created");
        }
        self.operation(
            &ctx,
            "set_attributes",
            true,
            Box::new(move |cancel, report| {
                let mut never = |_: &Conflict| Answer::Skip;
                let mut job = Job::new(Overwrite::Skip, cancel, report, &mut never);
                for path in &paths {
                    tools::change_tree(path, &change, &mut job);
                }
                let s = job.summary;
                Ok((describe("Changed", &s), summary_value(&s)))
            }),
        )
        .await
    }

    #[tool(
        description = "Set the comment of a file or folder (kept in its folder's descript.ion, as Catamaran's Edit Comment does); an empty comment removes it. list_dir and search show comments, and copy, move, rename and delete take them along.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn set_comment(&self, Parameters(p): Parameters<CommentParams>) -> ToolResult {
        let path = checked!(self, p.path);
        if self.roots.is_root(&path) {
            return fail("denied", format!("{} is one of the allowed folders itself: its comment would lie outside it", text(&path)));
        }
        let (Some(dir), Some(name)) = (path.parent().map(Path::to_path_buf), path.file_name().map(|n| n.to_string_lossy().into_owned())) else {
            return fail("invalid", "This path can't have a comment");
        };
        if !path.exists() {
            return fail("notFound", format!("{} doesn't exist", text(&path)));
        }
        let shown = text(&path);
        let removed = p.comment.trim().is_empty();
        match blocking(move || comments::set_comment(&dir, &name, p.comment.trim())).await? {
            Ok(()) => ok(format!("{} {shown}", if removed { "Removed the comment of" } else { "Set the comment of" }), json!({ "path": shown, "removed": removed })),
            Err(e) => fail("io", e.to_string()),
        }
    }

    #[tool(
        description = "Synchronize two folders: carry out actions (toRight, toLeft copy over the other side; deleteLeft, deleteRight go to the Recycle Bin) for rows from sync_scan. Reports progress and can be cancelled.",
        annotations(read_only_hint = false, destructive_hint = true, open_world_hint = false)
    )]
    async fn sync_apply(&self, ctx: RequestContext<RoleServer>, Parameters(p): Parameters<SyncApplyParams>) -> ToolResult {
        let (left, right) = (checked!(self, p.left), checked!(self, p.right));
        let actions: Vec<sync::SyncAction> = p.actions.into_iter().map(|a| sync::SyncAction { rel: a.rel, action: a.action }).collect();
        let (journal, who) = (self.journal(), who(&ctx));
        self.operation(
            &ctx,
            "sync_apply",
            true,
            Box::new(move |cancel, report| {
                let mut never = |_: &Conflict| Answer::Overwrite;
                let mut job = Job::new(Overwrite::Replace, cancel, report, &mut never);
                job.journal = recorder(&journal);
                sync::apply_actions(&left, &right, &actions, &mut job);
                let entry = written(&journal, Kind::Sync, &who, format!("Synchronize with {}", text(&right)), &left, actions.len(), std::mem::take(&mut job.journal));
                let s = job.summary;
                let mut v = summary_value(&s);
                v["journalEntry"] = json!(entry);
                Ok((describe("Synchronized", &s), v))
            }),
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_pads() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn on_conflict_names() {
        assert_eq!(conflict_policy(None).unwrap(), (Overwrite::Skip, false));
        assert_eq!(conflict_policy(Some("overwrite_older")).unwrap(), (Overwrite::Older, false));
        assert_eq!(conflict_policy(Some("fail")).unwrap(), (Overwrite::Ask, true));
        assert!(conflict_policy(Some("ask")).is_err());
    }

    #[test]
    fn caps_say_when_they_cut() {
        let mut v = json!({ "rows": [1, 2, 3, 4, 5] });
        assert_eq!(cap(&mut v, "rows", 1, 2), (5, true));
        assert_eq!(v["rows"], json!([2, 3]));
        let mut v = json!({ "rows": [1, 2] });
        assert_eq!(cap(&mut v, "rows", 0, 5), (2, false));
    }
}
