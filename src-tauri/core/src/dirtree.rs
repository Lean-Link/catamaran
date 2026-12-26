//! The folders of a whole drive, kept in a file so that the CD Tree dialog (Alt+F10) finds any
//! folder by a part of its name at once. Names only, no files and no sizes: a list of (depth,
//! name) in tree order. Links are listed but not entered.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// First line of the file; another version is read as "no list yet".
const MAGIC: &str = "Catamaran folder list 1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    /// Levels below the root, from 1.
    pub depth: u16,
    pub name: Box<str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirTree {
    /// Where it starts, usually a drive (`C:\`).
    pub root: String,
    /// When it was read, in ms since 1970.
    pub scanned: i64,
    /// Every folder below the root: a folder, then what it holds, by name.
    pub folders: Vec<Folder>,
}

/// Reads every folder below `root`. `tick` gets the number of folders so far, from several threads
/// at a time. None when it was cancelled.
pub fn scan(root: &Path, now_ms: i64, cancel: &AtomicBool, tick: &(dyn Fn(u64) + Sync)) -> io::Result<Option<DirTree>> {
    let count = std::sync::atomic::AtomicU64::new(0);
    let top = subfolders(root)?;
    // The folders at the top are shared out: a drive has a few big ones, so they are also split
    // one level further down.
    let mut jobs: Vec<Vec<(PathBuf, u16, Box<str>, bool)>> = Vec::new();
    for (name, enter) in top {
        let path = root.join(&*name);
        jobs.push(vec![(path.clone(), 1, name, false)]);
        if enter {
            for (name, enter) in subfolders(&path).unwrap_or_default() {
                jobs.push(vec![(path.join(&*name), 2, name, enter)]);
            }
        }
    }
    let done: Vec<Mutex<Vec<Folder>>> = jobs.iter().map(|_| Mutex::new(Vec::new())).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(job) = jobs.get(i) else { break };
                let mut out = Vec::new();
                for (path, depth, name, enter) in job {
                    out.push(Folder { depth: *depth, name: name.clone() });
                    if *enter {
                        walk(path, depth + 1, cancel, &count, tick, &mut out);
                    }
                }
                *done[i].lock().unwrap_or_else(|e| e.into_inner()) = out;
            });
        }
    });
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let folders = done.into_iter().flat_map(|m| m.into_inner().unwrap_or_else(|e| e.into_inner())).collect();
    Ok(Some(DirTree { root: root.display().to_string(), scanned: now_ms, folders }))
}

/// The folders in `dir` by name, each with whether to enter it (links aren't).
fn subfolders(dir: &Path) -> io::Result<Vec<(Box<str>, bool)>> {
    let mut list: Vec<(String, Box<str>, bool)> = fs::read_dir(dir)?
        .flatten()
        .filter_map(|e| {
            let kind = e.file_type().ok()?;
            let link = kind.is_symlink();
            if !kind.is_dir() && !(link && e.path().is_dir()) {
                return None;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            Some((name.to_lowercase(), name.into_boxed_str(), !link))
        })
        .collect();
    list.sort();
    Ok(list.into_iter().map(|(_, name, enter)| (name, enter)).collect())
}

fn walk(dir: &Path, depth: u16, cancel: &AtomicBool, count: &std::sync::atomic::AtomicU64, tick: &(dyn Fn(u64) + Sync), out: &mut Vec<Folder>) {
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    let list = subfolders(dir).unwrap_or_default(); // no access: nothing below it
    tick(count.fetch_add(list.len() as u64, Ordering::Relaxed) + list.len() as u64);
    for (name, enter) in list {
        let path = enter.then(|| dir.join(&*name));
        out.push(Folder { depth, name });
        if let Some(path) = path {
            walk(&path, depth + 1, cancel, count, tick, out);
        }
    }
}

impl DirTree {
    /// Folders whose name holds `text`, in any case; `a\b` looks for `b` directly in a folder whose
    /// name ends in `a`. Names that begin with the text come first, then by depth, then in tree order.
    /// At most `max`, and how many there are in all.
    pub fn find(&self, text: &str, max: usize) -> (Vec<String>, usize) {
        let text = text.trim().to_lowercase().replace('/', "\\");
        let parts: Vec<&str> = text.split('\\').filter(|p| !p.is_empty()).collect();
        let Some((last, above)) = parts.split_last() else { return (Vec::new(), 0) };
        let mut trail: Vec<usize> = Vec::new(); // the open folders above the current one
        let mut hits: Vec<(bool, u16, usize, String)> = Vec::new();
        let mut total = 0;
        for (i, f) in self.folders.iter().enumerate() {
            trail.truncate(f.depth.saturating_sub(1) as usize);
            trail.push(i);
            let name = f.name.to_lowercase();
            let Some(at) = name.find(last) else { continue };
            // The folders above, nearest first, against the parts before the last one.
            let fits = above.len() < trail.len()
                && above.iter().rev().zip(trail.iter().rev().skip(1)).enumerate().all(|(n, (part, &k))| {
                    let up = self.folders[k].name.to_lowercase();
                    if n + 1 == above.len() { up.ends_with(part) } else { up == *part }
                });
            if fits {
                total += 1;
                hits.push((at != 0, f.depth, i, self.path(&trail)));
            }
        }
        hits.sort_unstable_by(|a, b| (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)));
        hits.truncate(max);
        (hits.into_iter().map(|h| h.3).collect(), total)
    }

    fn path(&self, trail: &[usize]) -> String {
        let sep = std::path::MAIN_SEPARATOR;
        let mut path = self.root.trim_end_matches(sep).to_string();
        for &k in trail {
            path.push(sep);
            path.push_str(&self.folders[k].name);
        }
        path
    }

    /// Writes the list: a line per folder, one tab per level and the name.
    pub fn save(&self, file: &Path) -> io::Result<()> {
        let mut text = format!("{MAGIC}\n{}\n{}\n", self.root, self.scanned);
        for f in &self.folders {
            text.extend(std::iter::repeat_n('\t', f.depth as usize));
            text.push_str(&f.name);
            text.push('\n');
        }
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir)?;
        }
        let part = file.with_extension("part");
        fs::write(&part, text)?;
        fs::rename(&part, file)
    }

    /// The saved list; None when there is none for `root`.
    pub fn load(file: &Path, root: &str) -> Option<DirTree> {
        let text = fs::read_to_string(file).ok()?;
        let mut lines = text.lines();
        if lines.next()? != MAGIC || !lines.next()?.eq_ignore_ascii_case(root) {
            return None;
        }
        let scanned = lines.next()?.parse().ok()?;
        let folders = lines
            .map(|l| {
                let name = l.trim_start_matches('\t');
                Folder { depth: (l.len() - name.len()) as u16, name: name.into() }
            })
            .collect();
        Some(DirTree { root: root.to_string(), scanned, folders })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("catamaran-dirtree-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for d in ["b/inner/deep", "A/src", "c/my src files", "c/src/old"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        fs::write(dir.join("c/src.txt"), "not a folder").unwrap();
        dir
    }

    #[test]
    fn scans_saves_loads_and_finds() {
        let dir = sample("scan");
        let never = AtomicBool::new(false);
        let tree = scan(&dir, 42, &never, &|_| {}).unwrap().unwrap();
        let shown: Vec<String> = tree.folders.iter().map(|f| format!("{}{}", f.depth, f.name)).collect();
        assert_eq!(shown, ["1A", "2src", "1b", "2inner", "3deep", "1c", "2my src files", "2src", "3old"]);

        let file = dir.join("lists/x.txt");
        tree.save(&file).unwrap();
        assert_eq!(DirTree::load(&file, &tree.root), Some(tree.clone()));
        assert_eq!(DirTree::load(&file, "Q:\\"), None);
        assert_eq!(DirTree::load(&dir.join("none"), &tree.root), None);

        let rel = |text: &str| -> Vec<String> {
            tree.find(text, 10).0.iter().map(|p| p[tree.root.len() + 1..].replace('\\', "/")).collect()
        };
        assert_eq!(rel("SRC"), ["A/src", "c/src", "c/my src files"]); // names that begin with it first
        assert_eq!(rel("c\\sr"), ["c/src", "c/my src files"]);
        assert_eq!(rel("b/inner/de"), ["b/inner/deep"]);
        assert!(rel("x\\src").is_empty() && rel("").is_empty() && rel("txt").is_empty());
        assert_eq!(tree.find("src", 1).1, 3);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_cancelled_scan_gives_nothing() {
        let dir = sample("cancel");
        assert_eq!(scan(&dir, 0, &AtomicBool::new(true), &|_| {}).unwrap(), None);
        assert!(scan(&dir.join("none"), 0, &AtomicBool::new(false), &|_| {}).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
