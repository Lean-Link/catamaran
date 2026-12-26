//! Commands > Search (Alt+F7) and Show > Branch View (Ctrl+B): a recursive walk from a start
//! folder that matches names against file masks (`*.rs;*.toml | target\`), optional size and
//! date limits, and optionally the files' contents ("Find text").
//!
//! The walk runs on one thread (walkdir); when text is searched, the files whose names match go
//! to a small pool of worker threads that read each file in chunks and stop at the first hit, so
//! a big file without the text is read once and a file with it only up to the hit. Hits stream
//! to the UI in batches (`search-hits`) while the walk goes on; Cancel stops it between entries.
//!
//! `search` does the work without Tauri, so `tests/search.rs` drives it on real folders.

mod attributes;
mod same;

pub use attributes::Attributes;
pub use same::Same;

use crate::archive::{is_archive_name, look_inside, Inside};
use crate::fs_ops::{self, Entry};
use aho_corasick::AhoCorasick;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

/// What to search for. Every limit is optional; an empty mask means every name.
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchSpec {
    /// Start folder.
    pub root: String,
    /// File masks separated by `;`; masks after `|` leave names out (`*.* | *.bak`), and an
    /// excluded mask ending in `\` leaves out whole folders (`| .git\ target\`). A mask without
    /// `*` or `?` matches anywhere in the name, as in the original (`foo` = `*foo*`).
    pub mask: String,
    /// Text to find inside files; empty = names only. Folders never match a text search.
    pub text: String,
    pub case_sensitive: bool,
    /// Also look for the text encoded as UTF-16 (little endian), as Windows text files often are.
    pub utf16: bool,
    /// Text the item's comment (`descript.ion`) must contain, in any case; empty = no matter.
    pub comment: String,
    /// How many folder levels below the start folder to enter: None = all, Some(0) = only the
    /// start folder's own entries.
    pub depth: Option<usize>,
    /// "files", "dirs" or anything else for both.
    pub kind: String,
    /// Size limits in bytes, inclusive. With either set, folders don't match.
    pub min_size: Option<u64>,
    pub max_size: Option<u64>,
    /// Modified-time limits in ms since the Unix epoch, inclusive.
    pub newer_than: Option<i64>,
    pub older_than: Option<i64>,
    /// Also look inside archives (zip, 7z, rar without a password). Not together with a comment,
    /// attributes or duplicates, which files in archives don't have.
    pub archives: bool,
    pub attributes: Attributes,
    /// Only files that are there more than once; hits then come in groups at the end.
    pub duplicates: Same,
    /// Stop after this many hits (default 100 000).
    pub max_results: Option<usize>,
}

/// One hit: the entry as a panel shows it, with `name` holding the path below the start folder
/// (`src\main` + ext `rs`), so a result list fed to a panel shows where each file is.
#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    /// Full path.
    pub path: String,
    /// Path below the start folder, e.g. `src\main.rs`.
    pub rel: String,
    #[serde(flatten)]
    entry: Entry,
    /// Duplicates: which group it belongs to, from 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<u32>,
    /// It is inside an archive: `path` goes on into it (`C:\\x\\a.zip\\docs\\f.txt`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub in_archive: bool,
}

impl Hit {
    pub fn is_dir(&self) -> bool {
        self.entry.is_dir
    }
}

#[derive(Serialize, Debug, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SearchProgress {
    pub dirs: u64,
    pub files: u64,
    pub found: u64,
    pub current: String,
}

#[derive(Serialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct SearchSummary {
    /// Folders entered and files looked at.
    pub dirs: u64,
    pub files: u64,
    pub found: u64,
    /// Folders or files that couldn't be read (access denied…).
    pub unreadable: u64,
    pub cancelled: bool,
    /// Stopped at `max_results`.
    pub truncated: bool,
    pub millis: u64,
}

// ---------- Masks ----------

/// Parsed file masks: names must match one `include` and no `exclude`; folders matching a
/// `skip_dirs` mask are not entered.
#[derive(Debug, Clone)]
pub struct Mask {
    include: Vec<Vec<char>>,
    exclude: Vec<Vec<char>>,
    skip_dirs: Vec<Vec<char>>,
}

impl Mask {
    pub fn parse(text: &str) -> Mask {
        let (inc, exc) = text.split_once('|').unwrap_or((text, ""));
        let pattern = |p: &str| -> Vec<char> {
            let p = p.trim().to_lowercase();
            if p.contains(['*', '?']) { p.chars().collect() } else { format!("*{p}*").chars().collect() }
        };
        let parts = |s: &str| tokens(s);
        let mut include: Vec<Vec<char>> = parts(inc).iter().map(|p| pattern(p)).collect();
        if include.is_empty() {
            include.push(vec!['*']);
        }
        let mut exclude = Vec::new();
        let mut skip_dirs = Vec::new();
        for p in parts(exc) {
            match p.strip_suffix(['\\', '/']) {
                Some(dir) if !dir.is_empty() => skip_dirs.push(pattern(dir)),
                _ => exclude.push(pattern(&p)),
            }
        }
        Mask { include, exclude, skip_dirs }
    }

    pub fn matches(&self, name: &str) -> bool {
        let name: Vec<char> = name.to_lowercase().chars().collect();
        self.include.iter().any(|p| glob(p, &name)) && !self.exclude.iter().any(|p| glob(p, &name))
    }

    pub fn skips_dir(&self, name: &str) -> bool {
        if self.skip_dirs.is_empty() {
            return false;
        }
        let name: Vec<char> = name.to_lowercase().chars().collect();
        self.skip_dirs.iter().any(|p| glob(p, &name))
    }
}

/// Masks separated by `;` or spaces; a mask in double quotes may contain spaces.
fn tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in s.chars() {
        match c {
            '"' => quoted = !quoted,
            ';' | ' ' | '\t' if !quoted => {
                if !cur.trim().is_empty() {
                    out.push(cur.trim().to_string());
                }
                cur.clear();
            }
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// `*` (any run, also empty) and `?` (one character) wildcard match; both sides lower case.
/// `*.*` also matches names without a dot, as on Windows.
fn glob(pattern: &[char], name: &[char]) -> bool {
    if pattern == ['*', '.', '*'] {
        return true;
    }
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == name[n]) {
            p += 1;
            n += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, n));
            p += 1;
        } else if let Some((sp, sn)) = star {
            p = sp + 1;
            n = sn + 1;
            star = Some((sp, sn + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

// ---------- Content search ----------

const CHUNK: usize = 256 * 1024;

/// Finds the search text in files, reading each in chunks (overlapping by the pattern length,
/// so a hit across a chunk border is still found).
pub struct TextFinder {
    ac: AhoCorasick,
    longest: usize,
}

impl TextFinder {
    pub fn new(text: &str, case_sensitive: bool, utf16: bool) -> Option<TextFinder> {
        if text.is_empty() {
            return None;
        }
        let mut patterns: Vec<Vec<u8>> = vec![text.as_bytes().to_vec()];
        if utf16 {
            patterns.push(text.encode_utf16().flat_map(u16::to_le_bytes).collect());
        }
        let longest = patterns.iter().map(Vec::len).max().unwrap_or(1);
        // Ignoring case covers ASCII letters (the common case for code and logs); other
        // letters must match as typed.
        let ac = AhoCorasick::builder().ascii_case_insensitive(!case_sensitive).build(&patterns).ok()?;
        Some(TextFinder { ac, longest })
    }

    /// Whether `path` contains the text. Stops reading at the first hit or when `cancel` is set.
    pub fn file_contains(&self, path: &Path, cancel: &AtomicBool) -> io::Result<bool> {
        self.contains(&mut File::open(path)?, cancel)
    }

    fn contains(&self, file: &mut dyn Read, cancel: &AtomicBool) -> io::Result<bool> {
        let keep = self.longest.saturating_sub(1);
        let mut buf = vec![0u8; CHUNK + keep];
        let mut have = 0; // bytes carried over from the previous chunk
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Ok(false);
            }
            let n = read_full(file, &mut buf[have..])?;
            let end = have + n;
            if self.ac.find(&buf[..end]).is_some() {
                return Ok(true);
            }
            if n == 0 || end < buf.len() {
                return Ok(false); // end of file
            }
            let tail = keep.min(end);
            buf.copy_within(end - tail..end, 0);
            have = tail;
        }
    }
}

/// Reads until `buf` is full or the file ends.
fn read_full(file: &mut dyn Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut total = 0;
    while total < buf.len() {
        match file.read(&mut buf[total..]) {
            Ok(0) => break,
            Ok(n) => total += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(total)
}

// ---------- The walk ----------

/// The panel entry for `path`, with its name relative to `root` (see [`Hit`]).
pub fn hit_for(root: &Path, path: &Path) -> Option<Hit> {
    let own = std::fs::symlink_metadata(path).ok()?;
    let is_link = own.file_type().is_symlink();
    let target = if is_link { std::fs::metadata(path).ok() } else { None };
    let file_name = path.file_name()?.to_string_lossy().into_owned();
    let mut entry = fs_ops::make_entry(file_name, target.as_ref().unwrap_or(&own), &own, is_link);
    let rel_path = path.strip_prefix(root).unwrap_or(path);
    if let Some(parent) = rel_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        entry.name = format!("{}{}{}", parent.display(), std::path::MAIN_SEPARATOR, entry.name);
    }
    Some(Hit { path: path.display().to_string(), rel: rel_path.display().to_string(), entry, group: None, in_archive: false })
}

/// The entry of an archive that lies at `archive`, as a hit.
fn hit_inside(root: &Path, archive: &Path, item: &Inside) -> Hit {
    let inner = item.name.replace('/', std::path::MAIN_SEPARATOR_STR);
    let path = archive.join(&inner);
    let rel = path.strip_prefix(root).unwrap_or(&path).display().to_string();
    // Folders keep their dots; a file's name ends at its last one, unless it begins with it.
    let last = rel.rfind(std::path::MAIN_SEPARATOR).map_or(0, |i| i + 1);
    let dot = rel[last..].rfind('.').filter(|&d| d > 0 && !item.is_dir).map(|d| last + d);
    let entry = Entry {
        name: rel[..dot.unwrap_or(rel.len())].to_string(),
        ext: dot.map(|d| rel[d + 1..].to_string()).unwrap_or_default(),
        kind: if item.is_dir { fs_ops::Kind::Dir } else { fs_ops::Kind::File },
        is_dir: item.is_dir,
        size: if item.is_dir { 0 } else { item.size },
        modified: item.modified,
        readonly: false,
        archive: false,
        hidden: false,
        system: false,
        mode: None,
    };
    Hit { path: path.display().to_string(), rel, entry, group: None, in_archive: true }
}

/// What a worker reads: a file for its text, or an archive, `left` folder levels deep.
enum Task {
    Text(PathBuf),
    Archive(PathBuf, Option<usize>),
}

enum Found {
    File(PathBuf),
    Inside(Box<Hit>),
    Unreadable,
}

/// Runs a search. `on_hit` gets each hit as soon as it's known (from the calling thread);
/// `on_progress` about every 100 ms.
pub fn search(
    spec: &SearchSpec,
    cancel: &AtomicBool,
    on_hit: &mut dyn FnMut(Hit),
    on_progress: &mut dyn FnMut(&SearchProgress),
) -> Result<SearchSummary, String> {
    let started = Instant::now();
    let root = PathBuf::from(spec.root.trim());
    if !root.is_dir() {
        return Err(format!("{} is not a folder", root.display()));
    }
    let mask = Mask::parse(&spec.mask);
    let comment = spec.comment.trim().to_lowercase();
    let mut comments = crate::comments::Reader::default();
    let finder = TextFinder::new(&spec.text, spec.case_sensitive, spec.utf16);
    let want_files = spec.kind != "dirs";
    let twins = spec.duplicates.wanted();
    let want_dirs = spec.kind != "files" && finder.is_none() && spec.min_size.is_none() && spec.max_size.is_none() && !twins;
    let archives = spec.archives && comment.is_empty() && !spec.attributes.wanted() && !twins;
    let mut out = Collector {
        root: &root,
        max_results: spec.max_results.unwrap_or(100_000).max(1),
        summary: SearchSummary::default(),
        progress: SearchProgress::default(),
        last_report: Instant::now(),
        held: twins.then(Vec::new),
        on_hit,
        on_progress,
    };

    // Content checks run on worker threads; the walk hands them paths and gets hits back.
    let (job_tx, job_rx) = mpsc::sync_channel::<Task>(1024);
    let (hit_tx, hit_rx) = mpsc::channel::<Found>();
    let job_rx = Mutex::new(job_rx);
    std::thread::scope(|scope| {
        let mut workers = Vec::new();
        if finder.is_some() || archives {
            let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8);
            let (finder, mask, root) = (finder.as_ref(), &mask, &root);
            for _ in 0..n {
                let (rx, tx) = (&job_rx, hit_tx.clone());
                workers.push(scope.spawn(move || loop {
                    let next = rx.lock().ok().and_then(|r| r.recv().ok());
                    let Some(task) = next else { break };
                    if cancel.load(Ordering::Relaxed) {
                        continue; // drain the queue without reading
                    }
                    match task {
                        Task::Text(path) => match finder.map(|f| f.file_contains(&path, cancel)) {
                            Some(Ok(true)) => drop(tx.send(Found::File(path))),
                            Some(Err(_)) => drop(tx.send(Found::Unreadable)),
                            _ => {}
                        },
                        Task::Archive(path, left) => search_archive(spec, mask, finder, root, &path, left, cancel, &tx),
                    }
                }));
            }
        }
        drop(hit_tx);
        let drain = |out: &mut Collector| {
            while let Ok(r) = hit_rx.try_recv() {
                match r {
                    Found::File(path) => out.deliver(&path),
                    Found::Inside(hit) => out.send(*hit),
                    Found::Unreadable => out.summary.unreadable += 1,
                }
            }
        };

        let mut walker = walkdir::WalkDir::new(&root).min_depth(1).follow_links(false);
        if let Some(depth) = spec.depth {
            walker = walker.max_depth(depth + 1);
        }
        let mut it = walker.into_iter();
        while !out.summary.truncated {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let Some(next) = it.next() else { break };
            let entry = match next {
                Ok(e) => e,
                Err(_) => {
                    out.summary.unreadable += 1;
                    continue;
                }
            };
            let name = entry.file_name().to_string_lossy();
            let is_dir = entry.file_type().is_dir();
            if is_dir {
                out.summary.dirs += 1;
                if mask.skips_dir(&name) {
                    it.skip_current_dir();
                    continue;
                }
            } else {
                out.summary.files += 1;
            }
            let wanted = if is_dir { want_dirs } else { want_files };
            let comment_ok = |comments: &mut crate::comments::Reader| {
                comment.is_empty() || comments.comment(entry.path()).is_some_and(|c| c.to_lowercase().contains(&comment))
            };
            if archives && !is_dir && is_archive_name(&name) && spec.depth.is_none_or(|d| entry.depth() <= d) {
                let left = spec.depth.map(|d| d - entry.depth());
                if job_tx.send(Task::Archive(entry.path().to_path_buf(), left)).is_err() {
                    break;
                }
            }
            if wanted && mask.matches(&name) && passes_limits(spec, &entry, is_dir) && comment_ok(&mut comments) {
                if is_dir || finder.is_none() {
                    out.deliver(entry.path());
                } else if job_tx.send(Task::Text(entry.path().to_path_buf())).is_err() {
                    break;
                }
            }
            drain(&mut out);
            out.report(Some(entry.path()));
        }

        // Let the workers finish what's queued (they skip it when cancelled), then collect.
        drop(job_tx);
        while workers.iter().any(|w| !w.is_finished()) {
            drain(&mut out);
            out.report(None);
            std::thread::sleep(Duration::from_millis(5));
        }
        drain(&mut out);
    });

    if let Some(files) = out.held.take() {
        let (groups, unreadable) = same::groups(files, spec.duplicates, cancel, &mut |path| out.report(Some(path)));
        out.summary.unreadable += unreadable;
        for (n, group) in groups.iter().enumerate() {
            for path in group {
                if let Some(hit) = hit_for(&root, path) {
                    out.send(Hit { group: Some(n as u32 + 1), ..hit });
                }
            }
        }
    }

    let mut summary = out.summary;
    summary.cancelled = cancel.load(Ordering::Relaxed);
    summary.millis = started.elapsed().as_millis() as u64;
    Ok(summary)
}

/// The entries of one archive that fit; problems (a password, a damaged file) count as unreadable.
#[allow(clippy::too_many_arguments)]
fn search_archive(
    spec: &SearchSpec,
    mask: &Mask,
    finder: Option<&TextFinder>,
    root: &Path,
    archive: &Path,
    left: Option<usize>,
    cancel: &AtomicBool,
    tx: &mpsc::Sender<Found>,
) {
    let sized = spec.min_size.is_some() || spec.max_size.is_some();
    let pick = |item: &Inside| {
        let mut parts: Vec<&str> = item.name.split('/').filter(|p| !p.is_empty()).collect();
        let Some(name) = parts.pop() else { return false };
        let kind = if item.is_dir { spec.kind != "files" && finder.is_none() && !sized } else { spec.kind != "dirs" };
        kind && left.is_none_or(|l| parts.len() <= l)
            && !parts.iter().any(|dir| mask.skips_dir(dir))
            && mask.matches(name)
            && (item.is_dir || in_limits(spec.min_size, spec.max_size, Some(item.size)))
            && in_limits(spec.newer_than, spec.older_than, item.modified)
    };
    let mut each = |item: &Inside, data: Option<&mut dyn Read>| {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        let found = match (finder, data) {
            (Some(f), Some(data)) => f.contains(data, cancel).ok(),
            (Some(_), None) => None,
            (None, _) => Some(true),
        };
        match found {
            Some(true) => drop(tx.send(Found::Inside(Box::new(hit_inside(root, archive, item))))),
            Some(false) => {}
            None => drop(tx.send(Found::Unreadable)),
        }
        true
    };
    if look_inside(archive, finder.is_some(), &pick, &mut each).is_err() {
        let _ = tx.send(Found::Unreadable);
    }
}

/// Whether `value` is within both limits; without a value only when there are none.
fn in_limits<T: PartialOrd>(min: Option<T>, max: Option<T>, value: Option<T>) -> bool {
    match value {
        Some(v) => min.is_none_or(|m| v >= m) && max.is_none_or(|m| v <= m),
        None => min.is_none() && max.is_none(),
    }
}

/// Hands hits to the caller, counts them and reports progress.
struct Collector<'a> {
    root: &'a Path,
    max_results: usize,
    summary: SearchSummary,
    progress: SearchProgress,
    last_report: Instant,
    /// Search for duplicates: the files that fit so far, compared at the end.
    held: Option<Vec<PathBuf>>,
    on_hit: &'a mut dyn FnMut(Hit),
    on_progress: &'a mut dyn FnMut(&SearchProgress),
}

impl Collector<'_> {
    fn deliver(&mut self, path: &Path) {
        if let Some(held) = &mut self.held {
            held.push(path.to_path_buf());
        } else if let Some(hit) = hit_for(self.root, path) {
            self.send(hit);
        }
    }

    fn send(&mut self, hit: Hit) {
        if self.summary.found as usize >= self.max_results {
            self.summary.truncated = true;
            return;
        }
        self.summary.found += 1;
        (self.on_hit)(hit);
    }

    fn report(&mut self, current: Option<&Path>) {
        if self.last_report.elapsed() < Duration::from_millis(100) {
            return;
        }
        self.last_report = Instant::now();
        self.progress.dirs = self.summary.dirs;
        self.progress.files = self.summary.files;
        self.progress.found = self.summary.found;
        if let Some(c) = current {
            self.progress.current = c.display().to_string();
        }
        (self.on_progress)(&self.progress);
    }
}

fn passes_limits(spec: &SearchSpec, entry: &walkdir::DirEntry, is_dir: bool) -> bool {
    let needs_meta = spec.min_size.is_some() || spec.max_size.is_some() || spec.newer_than.is_some() || spec.older_than.is_some() || spec.attributes.wanted();
    if !needs_meta {
        return true;
    }
    let Ok(meta) = entry.metadata() else { return false };
    if !spec.attributes.fit(&meta) {
        return false;
    }
    if !is_dir {
        let size = meta.len();
        if spec.min_size.is_some_and(|m| size < m) || spec.max_size.is_some_and(|m| size > m) {
            return false;
        }
    }
    let modified = crate::file_ops::modified_ms(&meta);
    if let Some(t) = spec.newer_than {
        if modified.map_or(true, |m| m < t) {
            return false;
        }
    }
    if let Some(t) = spec.older_than {
        if modified.map_or(true, |m| m > t) {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(mask: &str, name: &str) -> bool {
        Mask::parse(mask).matches(name)
    }

    #[test]
    fn masks_match_like_the_original() {
        assert!(m("*.rs", "main.rs"));
        assert!(m("*.RS", "Main.rs"));
        assert!(!m("*.rs", "main.rsx"));
        assert!(m("foo", "my-foo-file.txt")); // no wildcard: anywhere in the name
        assert!(m("*.rs;*.toml", "Cargo.toml"));
        assert!(m("*.rs *.toml", "lib.rs"));
        assert!(m("", "anything"));
        assert!(m("*.*", "README")); // *.* also matches names without a dot
        assert!(m("a?c.txt", "abc.txt"));
        assert!(m("\"my file\".txt", "my file.txt"));
        assert!(!m("a?c.txt", "abbc.txt"));
        assert!(!m("*.* | *.bak", "old.bak"));
        assert!(m("*.* | *.bak", "old.txt"));
        assert!(m("*a*b*", "xxaYYbzz"));
    }

    #[test]
    fn excluded_folders_end_with_a_backslash() {
        let mask = Mask::parse("*.rs | target\\ .git\\");
        assert!(mask.skips_dir("target"));
        assert!(mask.skips_dir(".git"));
        assert!(!mask.skips_dir("src"));
        assert!(mask.matches("main.rs"));
    }
}
