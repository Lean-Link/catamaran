//! Space Map: the sizes of everything below a folder, kept as a tree, and pruned views of it
//! for drawing a treemap (the window's Space Map pane; later an MCP tool).
//!
//! A scan keeps every file and folder (`Node`). The window never gets the whole tree: it asks
//! for a `View` of one folder, which holds only the items big enough to be seen, with the rest
//! of each folder summed up. Sizes are the files' lengths, as in the Size column. Links and
//! junctions aren't followed and take no space, as in `fs_ops::measure`.
//!
//! After a scan, `SpaceMap::refresh` rereads one folder of the map (after a delete, copy or
//! move there), so the map follows without a new scan.
//!
//! Two ways to scan: `scan` does it in one go; `SpaceMap::shallow` + `scan_folder` +
//! `SpaceMap::fill` do it one top-level folder at a time, so a view can be drawn while the
//! rest is still being read.

use serde::Serialize;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// A file or folder of the scanned tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub name: Box<str>,
    /// A file's length, or the sum of all files below a folder.
    pub size: u64,
    pub is_dir: bool,
    /// Files below a folder; 1 for a file.
    pub files: u64,
    /// A folder's items, biggest first (then by name).
    pub children: Vec<Node>,
}

impl Node {
    fn file(name: Box<str>, size: u64) -> Node {
        Node { name, size, is_dir: false, files: 1, children: Vec::new() }
    }

    fn folder(name: Box<str>, mut children: Vec<Node>) -> Node {
        sort(&mut children);
        let size = children.iter().map(|c| c.size).sum();
        let files = children.iter().map(|c| c.files).sum();
        Node { name, size, is_dir: true, files, children }
    }

    fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| &*c.name == name)
    }

    /// Size and file count again from the items, which are put back in order.
    fn sum_up(&mut self) {
        sort(&mut self.children);
        self.size = self.children.iter().map(|c| c.size).sum();
        self.files = self.children.iter().map(|c| c.files).sum();
    }

    fn count_dirs(&self) -> u64 {
        self.children.iter().filter(|c| c.is_dir).map(|c| 1 + c.count_dirs()).sum()
    }
}

fn sort(nodes: &mut [Node]) {
    nodes.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
}

/// What a scan has counted so far.
#[derive(Serialize, Clone, Default, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    /// Folders and items that couldn't be read (access denied…), left out of the sizes.
    pub unreadable: u64,
    /// Hidden and system items left out because the panels hide them (each counted once: what
    /// is inside a hidden folder isn't read).
    pub hidden: u64,
}

/// Whether the panels would hide this item: Windows' Hidden or System attribute, elsewhere a
/// name that starts with a dot (the same rule as `fs_ops`).
pub(crate) fn is_hidden(item: &std::fs::DirEntry) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // On Windows the attributes come with the folder read: no extra call per item.
        item.metadata().is_ok_and(|m| m.file_attributes() & 0x6 != 0)
    }
    #[cfg(not(windows))]
    {
        item.file_name().to_string_lossy().starts_with('.')
    }
}

/// A scanned folder tree.
#[derive(Debug)]
pub struct SpaceMap {
    pub root: PathBuf,
    pub tree: Node,
    pub totals: Totals,
    /// False while top-level folders are still being read, and after a cancelled scan.
    pub finished: bool,
    /// The scan left hidden and system items out; `refresh` keeps doing so.
    pub skip_hidden: bool,
}

/// One item of a view. `rest_*` sum up the items of a folder that are too small to show.
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewNode {
    pub name: String,
    pub size: u64,
    pub dir: bool,
    pub files: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<ViewNode>,
    #[serde(skip_serializing_if = "is_zero")]
    pub rest_size: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub rest_count: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// A folder of the map, pruned for drawing.
#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct View {
    /// The scanned folder.
    pub root: String,
    /// The shown folder, as names below `root` (empty: the root itself).
    pub path: Vec<String>,
    pub node: ViewNode,
    pub totals: Totals,
    pub finished: bool,
}

/// Reads the items of `dir` and everything below them. A cancelled scan returns what it has.
/// `tick` is called after every folder, with the running totals.
pub fn scan_folder(dir: &Path, cancel: &AtomicBool, totals: &mut Totals, tick: &mut dyn FnMut(&Totals)) -> Vec<Node> {
    scan_folder_with(dir, false, cancel, totals, tick)
}

/// `scan_folder`; with `skip_hidden`, hidden and system items are left out and counted in
/// `totals.hidden`.
pub fn scan_folder_with(dir: &Path, skip_hidden: bool, cancel: &AtomicBool, totals: &mut Totals, tick: &mut dyn FnMut(&Totals)) -> Vec<Node> {
    let Ok(read) = std::fs::read_dir(dir) else {
        totals.unreadable += 1;
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in read {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let Ok(item) = item else {
            totals.unreadable += 1;
            continue;
        };
        let Ok(kind) = item.file_type() else {
            totals.unreadable += 1;
            continue;
        };
        if kind.is_symlink() {
            continue;
        }
        if skip_hidden && is_hidden(&item) {
            totals.hidden += 1;
            continue;
        }
        let name = item.file_name().to_string_lossy().into_owned().into_boxed_str();
        if kind.is_dir() {
            totals.dirs += 1;
            let children = scan_folder_with(&item.path(), skip_hidden, cancel, totals, tick);
            out.push(Node::folder(name, children));
        } else {
            // On Windows the size comes with the folder read: no extra call per file.
            let Ok(meta) = item.metadata() else {
                totals.unreadable += 1;
                continue;
            };
            totals.files += 1;
            totals.bytes += meta.len();
            out.push(Node::file(name, meta.len()));
        }
    }
    tick(totals);
    out
}

/// One of the biggest files of a map: its path below the scanned folder, and its size.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BigFile {
    pub path: String,
    pub size: u64,
}

/// Scans `root` in one go.
pub fn scan(root: &Path, cancel: &AtomicBool, tick: &mut dyn FnMut(&Totals)) -> Result<SpaceMap, String> {
    scan_with(root, false, cancel, tick)
}

/// `scan`; with `skip_hidden`, without hidden and system items.
pub fn scan_with(root: &Path, skip_hidden: bool, cancel: &AtomicBool, tick: &mut dyn FnMut(&Totals)) -> Result<SpaceMap, String> {
    let (mut map, folders) = SpaceMap::shallow_with(root, skip_hidden)?;
    let mut totals = map.totals.clone();
    for name in &folders {
        let children = scan_folder_with(&root.join(name), skip_hidden, cancel, &mut totals, tick);
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        map.fill(name, children);
    }
    map.totals = totals;
    map.finished = !cancel.load(Ordering::Relaxed);
    Ok(map)
}

impl SpaceMap {
    /// The first step of a scan: `root`'s own items, its folders still empty. Returns the map
    /// and the names of those folders, each to be read with `scan_folder` and given to `fill`.
    pub fn shallow(root: &Path) -> Result<(SpaceMap, Vec<String>), String> {
        SpaceMap::shallow_with(root, false)
    }

    /// `shallow`; with `skip_hidden`, without hidden and system items.
    pub fn shallow_with(root: &Path, skip_hidden: bool) -> Result<(SpaceMap, Vec<String>), String> {
        let read = std::fs::read_dir(root).map_err(|e| format!("{}: {e}", root.display()))?;
        let mut totals = Totals::default();
        let mut children = Vec::new();
        let mut folders = Vec::new();
        for item in read {
            let Ok(item) = item else {
                totals.unreadable += 1;
                continue;
            };
            let Ok(kind) = item.file_type() else {
                totals.unreadable += 1;
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            if skip_hidden && is_hidden(&item) {
                totals.hidden += 1;
                continue;
            }
            let name = item.file_name().to_string_lossy().into_owned();
            if kind.is_dir() {
                totals.dirs += 1;
                children.push(Node::folder(name.clone().into_boxed_str(), Vec::new()));
                folders.push(name);
            } else if let Ok(meta) = item.metadata() {
                totals.files += 1;
                totals.bytes += meta.len();
                children.push(Node::file(name.into_boxed_str(), meta.len()));
            } else {
                totals.unreadable += 1;
            }
        }
        let name = root.display().to_string().into_boxed_str();
        let map = SpaceMap { root: root.to_path_buf(), tree: Node::folder(name, children), totals, finished: folders.is_empty(), skip_hidden };
        Ok((map, folders))
    }

    /// Puts the scanned items of the top-level folder `name` into the map.
    pub fn fill(&mut self, name: &str, children: Vec<Node>) {
        let Some(at) = self.tree.children.iter().position(|c| c.is_dir && &*c.name == name) else { return };
        let filled = Node::folder(name.into(), children);
        self.tree.size += filled.size;
        self.tree.files += filled.files;
        self.tree.children[at] = filled;
        sort(&mut self.tree.children);
    }

    /// The folder at `path` (names below the root) for drawing: items of at least `min_share`
    /// of that folder's size, biggest first, the smaller ones summed up per folder. If that is
    /// more than `max_nodes` items, only the biggest of them stay. None: no such folder.
    pub fn view(&self, path: &[String], min_share: f64, max_nodes: usize) -> Option<View> {
        let mut node = &self.tree;
        for name in path {
            node = node.child(name).filter(|c| c.is_dir)?;
        }
        let mut min = ((node.size as f64 * min_share.clamp(0.0, 1.0)) as u64).max(1);
        // Too many: keep only the items bigger than the first one that doesn't fit. A folder is
        // never smaller than what it holds, so the kept items still form a tree.
        let cap = max_nodes.max(1);
        let mut sizes = Vec::new();
        sizes_shown(node, min, &mut sizes);
        if sizes.len() > cap {
            let (_, first_out, _) = sizes.select_nth_unstable_by(cap, |a, b| b.cmp(a));
            min = *first_out + 1;
        }
        let mut shown = prune(node, min);
        if path.is_empty() {
            shown.name = self.root.display().to_string();
        }
        Some(View { root: self.root.display().to_string(), path: path.to_vec(), node: shown, totals: self.totals.clone(), finished: self.finished })
    }

    /// Rereads the folder at `path` (names below the root, in any case) after something
    /// changed there: items that are gone leave the map, new ones come in (a new folder is
    /// scanned), files get their new size. Folders that were already there are taken as they
    /// are. Returns whether the map changed. Does nothing for a folder the map doesn't hold.
    pub fn refresh(&mut self, path: &[String], cancel: &AtomicBool) -> bool {
        let before = (self.tree.files, self.tree.size);
        let mut dirs: i64 = 0;
        let mut unreadable = 0;
        let root = self.root.clone();
        let skip = self.skip_hidden;
        let changed = refresh_at(&mut self.tree, &root, path, skip, cancel, &mut dirs, &mut unreadable);
        if changed {
            self.totals.files = self.totals.files + self.tree.files - before.0;
            self.totals.bytes = self.totals.bytes + self.tree.size - before.1;
            self.totals.dirs = (self.totals.dirs as i64 + dirs).max(0) as u64;
            self.totals.unreadable += unreadable;
        }
        changed
    }

    /// The `n` biggest files anywhere in the map, biggest first, with `/`-free paths below the
    /// root joined by the system's separator.
    pub fn biggest_files(&self, n: usize) -> Vec<BigFile> {
        let mut heap: BinaryHeap<Reverse<(u64, String)>> = BinaryHeap::new();
        if n > 0 {
            biggest_in(&self.tree, &mut Vec::new(), n, &mut heap);
        }
        let mut out: Vec<BigFile> = heap.into_iter().map(|Reverse((size, path))| BigFile { path, size }).collect();
        out.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
        out
    }
}

fn biggest_in<'a>(node: &'a Node, trail: &mut Vec<&'a str>, n: usize, heap: &mut BinaryHeap<Reverse<(u64, String)>>) {
    // Items come biggest first: once one can't make the list, none after it can.
    for c in &node.children {
        let full = heap.len() >= n;
        if full && heap.peek().is_some_and(|Reverse((least, _))| c.size <= *least) {
            break;
        }
        trail.push(&c.name);
        if c.is_dir {
            biggest_in(c, trail, n, heap);
        } else {
            if full {
                heap.pop();
            }
            heap.push(Reverse((c.size, trail.join(std::path::MAIN_SEPARATOR_STR))));
        }
        trail.pop();
    }
}

fn same_name(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

fn refresh_at(node: &mut Node, dir: &Path, path: &[String], skip: bool, cancel: &AtomicBool, dirs: &mut i64, unreadable: &mut u64) -> bool {
    let changed = match path.split_first() {
        Some((name, rest)) => {
            let Some(child) = node.children.iter_mut().find(|c| c.is_dir && same_name(&c.name, name)) else { return false };
            let sub = dir.join(&*child.name);
            refresh_at(child, &sub, rest, skip, cancel, dirs, unreadable)
        }
        None => reread(node, dir, skip, cancel, dirs, unreadable),
    };
    if changed {
        node.sum_up();
    }
    changed
}

/// Brings `node`'s own items in line with what `dir` holds now.
fn reread(node: &mut Node, dir: &Path, skip: bool, cancel: &AtomicBool, dirs: &mut i64, unreadable: &mut u64) -> bool {
    let Ok(read) = std::fs::read_dir(dir) else { return false };
    // name -> Some(size) for a file, None for a folder
    let mut now: HashMap<String, Option<u64>> = HashMap::new();
    for item in read.filter_map(Result::ok) {
        let Ok(kind) = item.file_type() else { continue };
        if kind.is_symlink() || (skip && is_hidden(&item)) {
            continue;
        }
        let name = item.file_name().to_string_lossy().into_owned();
        if kind.is_dir() {
            now.insert(name, None);
        } else if let Ok(meta) = item.metadata() {
            now.insert(name, Some(meta.len()));
        }
    }
    let mut changed = false;
    let old = std::mem::take(&mut node.children);
    for mut c in old {
        match now.remove(&*c.name) {
            Some(None) if c.is_dir => node.children.push(c),
            Some(Some(size)) if !c.is_dir => {
                changed |= size != c.size;
                c.size = size;
                node.children.push(c);
            }
            other => {
                // Gone, or a file where a folder was (or the reverse): out, and in again below.
                changed = true;
                if c.is_dir {
                    *dirs -= 1 + c.count_dirs() as i64;
                }
                if let Some(kind) = other {
                    now.insert(c.name.to_string(), kind);
                }
            }
        }
    }
    for (name, kind) in now {
        changed = true;
        match kind {
            Some(size) => node.children.push(Node::file(name.into_boxed_str(), size)),
            None => {
                let mut found = Totals::default();
                let children = scan_folder_with(&dir.join(&name), skip, cancel, &mut found, &mut |_| {});
                *dirs += 1 + found.dirs as i64;
                *unreadable += found.unreadable;
                node.children.push(Node::folder(name.into_boxed_str(), children));
            }
        }
    }
    changed
}

/// The items of `node` that a view with this smallest size shows (they come biggest first).
fn shown(node: &Node, min: u64) -> impl Iterator<Item = &Node> {
    node.children.iter().take_while(move |c| c.size >= min)
}

fn sizes_shown(node: &Node, min: u64, out: &mut Vec<u64>) {
    for c in shown(node, min) {
        out.push(c.size);
        sizes_shown(c, min, out);
    }
}

fn prune(node: &Node, min: u64) -> ViewNode {
    let children: Vec<ViewNode> = shown(node, min).map(|c| prune(c, min)).collect();
    let kept: u64 = children.iter().map(|c| c.size).sum();
    ViewNode {
        name: node.name.to_string(),
        size: node.size,
        dir: node.is_dir,
        files: node.files,
        rest_size: node.size - kept,
        rest_count: (node.children.len() - children.len()) as u64,
        children,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("catamaran-spacemap-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// big/ (video 6000, sub/ (a 300, b 200), tiny 1), docs/ (x 1000, y 20), top 500, empty/
    fn sample(tag: &str) -> PathBuf {
        let dir = scratch(tag);
        let put = |name: &str, len: usize| std::fs::write(dir.join(name), vec![0u8; len]).unwrap();
        for d in ["big/sub", "docs", "empty"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        put("big/video", 6000);
        put("big/sub/a", 300);
        put("big/sub/b", 200);
        put("big/tiny", 1);
        put("docs/x", 1000);
        put("docs/y", 20);
        put("top", 500);
        dir
    }

    fn never() -> AtomicBool {
        AtomicBool::new(false)
    }

    fn names(nodes: &[Node]) -> Vec<&str> {
        nodes.iter().map(|n| &*n.name).collect()
    }

    #[test]
    fn scans_sizes_and_sorts_biggest_first() {
        let dir = sample("scan");
        let mut ticks = 0;
        let map = scan(&dir, &never(), &mut |_| ticks += 1).unwrap();
        assert!(map.finished);
        assert_eq!(map.totals, Totals { files: 7, dirs: 4, bytes: 8021, unreadable: 0, hidden: 0 });
        assert_eq!((map.tree.size, map.tree.files), (8021, 7));
        assert_eq!(names(&map.tree.children), ["big", "docs", "top", "empty"]);
        let big = &map.tree.children[0];
        assert_eq!((big.size, big.files, big.is_dir), (6501, 4, true));
        assert_eq!(names(&big.children), ["video", "sub", "tiny"]);
        assert_eq!(names(&big.children[1].children), ["a", "b"]);
        assert!(ticks >= 4, "one tick per folder read, got {ticks}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_map_filled_folder_by_folder_equals_a_full_scan() {
        let dir = sample("steps");
        let (mut map, mut folders) = SpaceMap::shallow(&dir).unwrap();
        folders.sort();
        assert_eq!(folders, ["big", "docs", "empty"]);
        assert!(!map.finished);
        // Before any folder is read: only the root's own file counts.
        assert_eq!((map.tree.size, map.tree.files), (500, 1));
        assert_eq!(names(&map.tree.children)[0], "top");
        let mut totals = map.totals.clone();
        for name in &folders {
            let children = scan_folder(&dir.join(name), &never(), &mut totals, &mut |_| {});
            map.fill(name, children);
        }
        let full = scan(&dir, &never(), &mut |_| {}).unwrap();
        assert_eq!(map.tree, full.tree);
        assert_eq!(totals, full.totals);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_view_keeps_big_items_and_sums_up_the_rest() {
        let dir = sample("view");
        let map = scan(&dir, &never(), &mut |_| {}).unwrap();
        // 5 % of 8021 = 401: big, big/video, big/sub, docs, docs/x and top stay.
        let view = map.view(&[], 0.05, 1000).unwrap();
        assert_eq!(view.node.name, dir.display().to_string());
        assert_eq!(view.node.size, 8021);
        let top: Vec<_> = view.node.children.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(top, ["big", "docs", "top"]);
        assert_eq!((view.node.rest_size, view.node.rest_count), (0, 1)); // the empty folder
        let big = &view.node.children[0];
        assert_eq!(big.children.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["video", "sub"]);
        assert_eq!((big.rest_size, big.rest_count), (1, 1)); // tiny
        let sub = &big.children[1];
        assert_eq!((sub.children.len(), sub.rest_size, sub.rest_count), (0, 500, 2)); // a and b
        let docs = &view.node.children[1];
        assert_eq!((docs.children.len(), docs.rest_size, docs.rest_count), (1, 20, 1));
        // Every folder's shown items and its rest add up to its size.
        fn adds_up(n: &ViewNode) {
            if n.dir {
                assert_eq!(n.children.iter().map(|c| c.size).sum::<u64>() + n.rest_size, n.size, "{}", n.name);
                n.children.iter().for_each(adds_up);
            }
        }
        adds_up(&view.node);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_view_of_a_subfolder_and_of_a_missing_one() {
        let dir = sample("sub");
        let map = scan(&dir, &never(), &mut |_| {}).unwrap();
        let path = vec!["big".to_string(), "sub".to_string()];
        let view = map.view(&path, 0.0, 1000).unwrap();
        assert_eq!((view.node.name.as_str(), view.node.size), ("sub", 500));
        assert_eq!(view.path, path);
        assert_eq!(view.node.children.len(), 2);
        assert!(map.view(&["nope".to_string()], 0.0, 1000).is_none());
        assert!(map.view(&["top".to_string()], 0.0, 1000).is_none(), "a file is not a folder to show");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_view_never_holds_more_than_the_asked_number_of_items() {
        let dir = scratch("cap");
        for i in 0..200 {
            std::fs::write(dir.join(format!("f{i:03}")), vec![0u8; 10 + i]).unwrap();
        }
        let map = scan(&dir, &never(), &mut |_| {}).unwrap();
        let all = map.view(&[], 0.0, 1000).unwrap();
        assert_eq!(all.node.children.len(), 200);
        let some = map.view(&[], 0.0, 50).unwrap();
        let n = some.node.children.len();
        assert_eq!(n, 50);
        assert_eq!(some.node.children[0].name, "f199", "the biggest stay");
        assert_eq!(some.node.rest_count as usize, 200 - n);
        assert_eq!(some.node.children.iter().map(|c| c.size).sum::<u64>() + some.node.rest_size, some.node.size);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_cancelled_scan_is_not_finished() {
        let dir = sample("cancel");
        let cancel = AtomicBool::new(true);
        let map = scan(&dir, &cancel, &mut |_| {}).unwrap();
        assert!(!map.finished);
        assert_eq!(map.tree.size, 500, "only the root's own file was read");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        let missing = std::env::temp_dir().join("catamaran-spacemap-missing-91c2");
        assert!(scan(&missing, &never(), &mut |_| {}).is_err());
    }

    #[test]
    fn refresh_follows_deletes_new_items_and_new_sizes() {
        let dir = sample("refresh");
        let mut map = scan(&dir, &never(), &mut |_| {}).unwrap();
        assert!(!map.refresh(&[], &never()), "nothing changed yet");
        assert!(!map.refresh(&["big".to_string()], &never()));

        // In big/: video goes, tiny grows, a new file and a new folder with a file arrive.
        std::fs::remove_file(dir.join("big/video")).unwrap();
        std::fs::write(dir.join("big/tiny"), vec![0u8; 50]).unwrap();
        std::fs::write(dir.join("big/new"), vec![0u8; 700]).unwrap();
        std::fs::create_dir_all(dir.join("big/fresh/deep")).unwrap();
        std::fs::write(dir.join("big/fresh/deep/f"), vec![0u8; 90]).unwrap();
        assert!(map.refresh(&["BIG".to_string()], &never()), "names match in any case");
        let fresh = scan(&dir, &never(), &mut |_| {}).unwrap();
        assert_eq!(map.tree, fresh.tree);
        assert_eq!(map.totals, fresh.totals);
        assert_eq!(names(&map.tree.children), ["big", "docs", "top", "empty"]);
        assert_eq!(names(&map.tree.children[0].children), ["new", "sub", "fresh", "tiny"]);

        // A whole folder goes; the root is told, not the folder itself.
        std::fs::remove_dir_all(dir.join("big")).unwrap();
        assert!(!map.refresh(&["big".to_string()], &never()), "a folder that is gone can't be reread");
        assert!(map.refresh(&[], &never()));
        let fresh = scan(&dir, &never(), &mut |_| {}).unwrap();
        assert_eq!(map.tree, fresh.tree);
        assert_eq!(map.totals, fresh.totals);
        assert_eq!(names(&map.tree.children), ["docs", "top", "empty"]);

        // A folder the map never held.
        assert!(!map.refresh(&["nope".to_string(), "x".to_string()], &never()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_replaced_by_a_folder_of_the_same_name() {
        let dir = sample("swap");
        let mut map = scan(&dir, &never(), &mut |_| {}).unwrap();
        std::fs::remove_file(dir.join("top")).unwrap();
        std::fs::create_dir(dir.join("top")).unwrap();
        std::fs::write(dir.join("top/inside"), vec![0u8; 40]).unwrap();
        assert!(map.refresh(&[], &never()));
        let fresh = scan(&dir, &never(), &mut |_| {}).unwrap();
        assert_eq!(map.tree, fresh.tree);
        assert_eq!(map.totals, fresh.totals);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_biggest_files_anywhere_in_the_map() {
        let dir = sample("biggest");
        let map = scan(&dir, &never(), &mut |_| {}).unwrap();
        let sep = std::path::MAIN_SEPARATOR_STR;
        let top: Vec<(String, u64)> = map.biggest_files(4).into_iter().map(|f| (f.path, f.size)).collect();
        assert_eq!(top, [(format!("big{sep}video"), 6000), (format!("docs{sep}x"), 1000), ("top".to_string(), 500), (format!("big{sep}sub{sep}a"), 300)]);
        assert_eq!(map.biggest_files(100).len(), 7);
        assert!(map.biggest_files(0).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Marks `path` hidden: the Hidden attribute on Windows. (Elsewhere the tests use dot names.)
    #[cfg(windows)]
    fn hide(path: &Path) {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN};
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        assert_ne!(unsafe { SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_HIDDEN) }, 0);
    }

    #[cfg(windows)]
    #[test]
    fn hidden_items_are_left_out_when_the_panels_hide_them() {
        let dir = sample("hidden");
        // A hidden folder (with a file inside), a hidden file at the top and one deeper down.
        hide(&dir.join("docs"));
        hide(&dir.join("top"));
        hide(&dir.join("big/sub/a"));
        let all = scan(&dir, &never(), &mut |_| {}).unwrap();
        assert_eq!((all.tree.size, all.totals.hidden), (8021, 0), "counted as before without the switch");

        let map = scan_with(&dir, true, &never(), &mut |_| {}).unwrap();
        assert_eq!(names(&map.tree.children), ["big", "empty"]);
        assert_eq!(map.tree.size, 6000 + 200 + 1);
        assert_eq!(map.totals, Totals { files: 3, dirs: 3, bytes: 6201, unreadable: 0, hidden: 3 });

        // The step-by-step scan agrees.
        let (mut stepped, folders) = SpaceMap::shallow_with(&dir, true).unwrap();
        let mut totals = stepped.totals.clone();
        for name in &folders {
            let children = scan_folder_with(&dir.join(name), true, &never(), &mut totals, &mut |_| {});
            stepped.fill(name, children);
        }
        assert_eq!(stepped.tree, map.tree);
        assert_eq!(totals, map.totals);

        // A refresh keeps the rule: a new hidden file stays out, a new plain one comes in.
        let mut map = map;
        std::fs::write(dir.join("big/ghost"), vec![0u8; 900]).unwrap();
        hide(&dir.join("big/ghost"));
        assert!(!map.refresh(&["big".to_string()], &never()), "only a hidden file arrived");
        std::fs::write(dir.join("big/plain"), vec![0u8; 40]).unwrap();
        assert!(map.refresh(&["big".to_string()], &never()));
        assert_eq!(map.tree.size, 6201 + 40);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dot_names_are_left_out_when_the_panels_hide_them() {
        let dir = sample("dot");
        std::fs::write(dir.join(".secret"), vec![0u8; 77]).unwrap();
        std::fs::create_dir(dir.join(".cache")).unwrap();
        std::fs::write(dir.join(".cache/x"), vec![0u8; 500]).unwrap();
        let map = scan_with(&dir, true, &never(), &mut |_| {}).unwrap();
        assert_eq!((map.tree.size, map.totals.hidden), (8021, 2));
        assert_eq!(scan(&dir, &never(), &mut |_| {}).unwrap().tree.size, 8021 + 577);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed() {
        let dir = sample("links");
        std::os::unix::fs::symlink(dir.join("big"), dir.join("docs/link")).unwrap();
        let map = scan(&dir, &never(), &mut |_| {}).unwrap();
        assert_eq!(map.tree.size, 8021);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
