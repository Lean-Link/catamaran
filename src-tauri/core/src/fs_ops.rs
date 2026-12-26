//! File-system commands called from the frontend.
//! Directory reads run on a blocking thread so a slow disk never freezes the UI.

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// What an entry is. A link that points to a folder also has `is_dir` set, so it opens like one.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    File,
    Dir,
    /// Symbolic link or junction.
    Link,
}

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// Name without the extension (full name for directories).
    pub name: String,
    /// Extension without the dot; empty for directories and files without one.
    pub ext: String,
    pub kind: Kind,
    pub is_dir: bool,
    pub size: u64,
    /// Last modified time in milliseconds since the Unix epoch.
    pub modified: Option<i64>,
    /// Attribute flags, shown in the Attr column as `rahs`. On Unix, hidden means a dot name
    /// and archive/system are always false.
    pub readonly: bool,
    pub archive: bool,
    pub hidden: bool,
    pub system: bool,
    /// macOS and Linux only: the permission bits (`0o755`), which the Attr column shows as
    /// `rwxr-xr-x` in place of `rahs`. Left out on Windows and for entries inside archives.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    path: String,
    parent: Option<String>,
    entries: Vec<Entry>,
}

/// A drive for the drive list: root (`C:\`), volume label and kind
/// ("fixed", "removable", "network", "cdrom", "ram" or "unknown").
#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    root: String,
    label: String,
    kind: &'static str,
}

/// Volume label and space for the drive row: `[label]  free k of total k free`.
#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Space {
    root: String,
    label: String,
    free: u64,
    total: u64,
}

/// `C:\Users\x` -> `C:\`, `\\server\share\x` -> `\\server\share\`, `/home/x` -> `/`.
fn volume_root(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut root = PathBuf::new();
    for c in path.components() {
        match c {
            Component::Prefix(_) | Component::RootDir => root.push(c.as_os_str()),
            _ => break,
        }
    }
    if root.as_os_str().is_empty() {
        path.to_path_buf()
    } else {
        root
    }
}

/// Total size of files and folders, for "Calculate occupied space" and Space on a folder.
#[derive(Serialize, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Occupied {
    files: u64,
    dirs: u64,
    bytes: u64,
    /// Items that couldn't be read (access denied…), left out of the totals.
    unreadable: u64,
}

pub fn measure(path: &Path, total: &mut Occupied) {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        total.unreadable += 1;
        return;
    };
    if meta.is_dir() {
        total.dirs += 1;
        match std::fs::read_dir(path) {
            Ok(entries) => entries.filter_map(Result::ok).for_each(|e| measure(&e.path(), total)),
            Err(_) => total.unreadable += 1,
        }
    } else if !meta.file_type().is_symlink() {
        total.files += 1;
        total.bytes += meta.len();
    }
}

pub fn read_listing(path: &str, sort: SortSpec) -> Result<Listing, String> {
    let dir = normalize(path);
    let read = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;

    let mut entries: Vec<Entry> = read
        .filter_map(Result::ok)
        .filter_map(|item| {
            let full_name = item.file_name().to_string_lossy().into_owned();
            // `DirEntry::metadata` doesn't follow links; follow them so linked dirs open as dirs.
            // A broken link keeps its own metadata.
            let own = item.metadata().ok()?;
            let is_link = own.file_type().is_symlink();
            let target = if is_link { std::fs::metadata(item.path()).ok() } else { None };
            // Type and size come from the target; attributes from the link itself, so a hidden
            // junction such as "Documents and Settings" counts as hidden.
            Some(make_entry(full_name, target.as_ref().unwrap_or(&own), &own, is_link))
        })
        .collect();

    sort_entries(&mut entries, sort);

    Ok(Listing {
        path: dir.display().to_string(),
        parent: dir.parent().map(|p| p.display().to_string()),
        entries,
    })
}

/// `meta` describes what the entry is (the link target for links); `own` is the entry itself.
pub fn make_entry(full_name: String, meta: &Metadata, own: &Metadata, is_link: bool) -> Entry {
    let is_dir = meta.is_dir();
    let (name, ext) = match full_name.rfind('.') {
        Some(i) if !is_dir && i > 0 => (full_name[..i].to_string(), full_name[i + 1..].to_string()),
        _ => (full_name.clone(), String::new()),
    };
    let kind = match (is_link, is_dir) {
        (true, _) => Kind::Link,
        (false, true) => Kind::Dir,
        (false, false) => Kind::File,
    };
    let attrs = attributes(&full_name, own);
    Entry {
        archive: attrs.archive,
        hidden: attrs.hidden,
        system: attrs.system,
        mode: attrs.mode,
        name,
        ext,
        kind,
        is_dir,
        size: if is_dir { 0 } else { meta.len() },
        modified: meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64),
        readonly: own.permissions().readonly(),
    }
}

/// An entry inside an archive (archive.rs): no attributes, `modified` as given by the archive.
pub fn archive_entry(full_name: &str, is_dir: bool, size: u64, modified: Option<i64>) -> Entry {
    let (name, ext) = match full_name.rfind('.') {
        Some(i) if !is_dir && i > 0 => (full_name[..i].to_string(), full_name[i + 1..].to_string()),
        _ => (full_name.to_string(), String::new()),
    };
    Entry {
        name,
        ext,
        kind: if is_dir { Kind::Dir } else { Kind::File },
        is_dir,
        size: if is_dir { 0 } else { size },
        modified,
        readonly: false,
        archive: false,
        hidden: false,
        system: false,
        mode: None,
    }
}

/// Sort column of a panel: Ctrl+F3 name, Ctrl+F4 extension, Ctrl+F5 time, Ctrl+F6 size,
/// Ctrl+F7 unsorted (the order the file system lists them in).
#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum SortBy {
    #[default]
    Name,
    Ext,
    Time,
    Size,
    None,
}

/// How a panel is sorted, sent with each listing request. `dirs_by_name` is Options > Display
/// "Sorting directories: always by name" (the default); off, folders sort like files.
#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct SortSpec {
    pub by: SortBy,
    pub desc: bool,
    pub dirs_by_name: bool,
}

impl Default for SortSpec {
    fn default() -> Self {
        SortSpec { by: SortBy::Name, desc: false, dirs_by_name: true }
    }
}

/// Case- and accent-insensitive natural order: runs of digits compare by value, so `file2` <
/// `file10`, and `é` sorts with `e` (letters compared without their accents first, then with
/// them to break ties). With equal values a digit run with fewer leading zeros comes first.
/// `main.js` (`naturalCompare`) does exactly the same, so a panel re-sorted in the UI keeps
/// the order this produces.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    NatKey::new(a).cmp(&NatKey::new(b))
}

/// A name made ready for [`natural_cmp`] once: lower-cased, and lower-cased without accents.
/// Sorting builds one per entry instead of two per comparison (25 000 names: 0.9 s → ~40 ms).
#[derive(PartialEq, Eq)]
struct NatKey {
    folded: Vec<char>,
    lower: Vec<char>,
}

impl NatKey {
    fn new(s: &str) -> Self {
        use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};
        let lower = s.to_lowercase();
        let folded = if lower.is_ascii() {
            lower.chars().collect()
        } else {
            lower.nfd().filter(|c| !is_combining_mark(*c)).collect()
        };
        NatKey { folded, lower: lower.chars().collect() }
    }
}

impl Ord for NatKey {
    fn cmp(&self, other: &Self) -> Ordering {
        natural_chars(&self.folded, &other.folded).then_with(|| natural_chars(&self.lower, &other.lower))
    }
}

impl PartialOrd for NatKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn natural_chars(a: &[char], b: &[char]) -> Ordering {
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < a.len() && a[i].is_ascii_digit() {
                i += 1;
            }
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let trim = |run: &[char]| -> usize { run.iter().take_while(|c| **c == '0').count() };
            let (da, db) = (&a[si + trim(&a[si..i])..i], &b[sj + trim(&b[sj..j])..j]);
            let by_value = da.len().cmp(&db.len()).then_with(|| da.cmp(db));
            let ord = by_value.then_with(|| (i - si).cmp(&(j - sj)));
            if ord != Ordering::Equal {
                return ord;
            }
        } else {
            if a[i] != b[j] {
                return a[i].cmp(&b[j]);
            }
            i += 1;
            j += 1;
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}

/// The parent entry. Listings don't contain one (the panel adds `[..]`), but if one is
/// sorted it always stays on top.
fn is_up(e: &Entry) -> bool {
    e.is_dir && e.name == ".."
}

/// What one entry sorts by, built once per entry (see [`NatKey`]).
struct SortKey {
    group: u8,
    is_dir: bool,
    name: NatKey,
    ext: NatKey,
    modified: i64,
    size: u64,
}

impl SortKey {
    fn by_name(&self, o: &Self) -> Ordering {
        self.name.cmp(&o.name).then_with(|| self.ext.cmp(&o.ext))
    }

    /// Ascending order for a column. Time and size start with the newest / largest, as in the
    /// original; ties fall back to the name.
    fn by_column(&self, o: &Self, by: SortBy) -> Ordering {
        match by {
            SortBy::Name | SortBy::None => self.by_name(o),
            SortBy::Ext => self.ext.cmp(&o.ext).then_with(|| self.by_name(o)),
            SortBy::Time => o.modified.cmp(&self.modified).then_with(|| self.by_name(o)),
            SortBy::Size => o.size.cmp(&self.size).then_with(|| self.by_name(o)),
        }
    }
}

/// The original's sort rules: `..` first, then folders, then files, whatever the column and
/// direction. Folders sort by name (reversed only when the name column itself is reversed)
/// unless `dirs_by_name` is off; they have no extension or size, so those columns keep them in
/// name order anyway. Unsorted keeps the listing order inside each group (reversed when
/// descending).
pub fn sort_entries(entries: &mut [Entry], spec: SortSpec) {
    let group = |e: &Entry| if is_up(e) { 0 } else if e.is_dir { 1 } else { 2 };
    if spec.by == SortBy::None {
        entries.sort_by_key(group); // stable: listing order inside each group
        if spec.desc {
            let dirs_start = entries.iter().take_while(|e| group(e) == 0).count();
            let files_start = entries.iter().take_while(|e| group(e) < 2).count();
            entries[dirs_start..files_start].reverse();
            entries[files_start..].reverse();
        }
        return;
    }
    let direction = |o: Ordering| if spec.desc { o.reverse() } else { o };
    let keys: Vec<SortKey> = entries
        .iter()
        .map(|e| SortKey {
            group: group(e),
            is_dir: e.is_dir,
            name: NatKey::new(&e.name),
            ext: NatKey::new(&e.ext),
            modified: e.modified.unwrap_or(0),
            size: e.size,
        })
        .collect();
    let mut order: Vec<usize> = (0..entries.len()).collect();
    order.sort_by(|&i, &j| {
        let (a, b) = (&keys[i], &keys[j]);
        a.group.cmp(&b.group).then_with(|| {
            if a.is_dir && (spec.dirs_by_name || matches!(spec.by, SortBy::Ext | SortBy::Size)) {
                let o = a.by_name(b);
                return if spec.by == SortBy::Name { direction(o) } else { o };
            }
            direction(a.by_column(b, spec.by))
        })
    });
    apply_order(entries, &order);
}

/// Rearranges `items` so that `items[i]` becomes the old `items[order[i]]`, swapping along each
/// cycle of the permutation.
fn apply_order<T>(items: &mut [T], order: &[usize]) {
    let mut done = vec![false; items.len()];
    for start in 0..items.len() {
        if done[start] {
            continue;
        }
        let mut cur = start;
        loop {
            done[cur] = true;
            let next = order[cur];
            if next == start {
                break;
            }
            items.swap(cur, next);
            cur = next;
        }
    }
}

struct Attrs {
    archive: bool,
    hidden: bool,
    system: bool,
    mode: Option<u32>,
}

/// Turns a bare drive like `C:` into `C:\` so it lists the drive root, not its current dir.
pub fn normalize(path: &str) -> PathBuf {
    if cfg!(windows) && path.len() == 2 && path.ends_with(':') {
        return PathBuf::from(format!("{path}\\"));
    }
    Path::new(path).to_path_buf()
}

#[cfg(windows)]
fn attributes(_name: &str, meta: &Metadata) -> Attrs {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    const ARCHIVE: u32 = 0x20;
    let a = meta.file_attributes();
    Attrs { archive: a & ARCHIVE != 0, hidden: a & HIDDEN != 0, system: a & SYSTEM != 0, mode: None }
}

#[cfg(unix)]
fn attributes(name: &str, meta: &Metadata) -> Attrs {
    use std::os::unix::fs::MetadataExt;
    Attrs { archive: false, hidden: name.starts_with('.'), system: false, mode: Some(meta.mode() & 0o7777) }
}

#[cfg(not(any(windows, unix)))]
fn attributes(name: &str, _meta: &Metadata) -> Attrs {
    Attrs { archive: false, hidden: name.starts_with('.'), system: false, mode: None }
}

#[cfg(windows)]
fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.encode_wide().chain(Some(0)).collect()
}

#[cfg(windows)]
pub fn drives() -> Vec<Drive> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    // One bit per drive letter.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| {
            let root = format!("{}:\\", (b'A' + i) as char);
            let w = wide(std::ffi::OsStr::new(&root));
            let kind = match unsafe { GetDriveTypeW(w.as_ptr()) } {
                2 => "removable",
                3 => "fixed",
                4 => "network",
                5 => "cdrom",
                6 => "ram",
                _ => "unknown",
            };
            // An offline network drive can stall for seconds; its label comes later via drive_space.
            let label = if kind == "network" { String::new() } else { volume_label(&w).unwrap_or_default() };
            Drive { root, label, kind }
        })
        .collect()
}

/// Label of the volume whose root is `root_w` (NUL-terminated UTF-16); None if not ready (empty CD drive…).
#[cfg(windows)]
fn volume_label(root_w: &[u16]) -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationW;
    use std::ptr::null_mut;
    let mut name = [0u16; 261];
    // Only the label is wanted; serial number, limits, flags and file-system name are skipped.
    let ok = unsafe {
        GetVolumeInformationW(
            root_w.as_ptr(),
            name.as_mut_ptr(),
            name.len() as u32,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            0,
        )
    };
    if ok == 0 {
        return None;
    }
    let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    Some(String::from_utf16_lossy(&name[..len]))
}

#[cfg(windows)]
pub fn space(path: &Path) -> Result<Space, String> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let root = volume_root(path);
    let w = wide(root.as_os_str());
    let (mut free, mut total) = (0u64, 0u64);
    if unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) } == 0 {
        return Err(format!("{}: {}", root.display(), std::io::Error::last_os_error()));
    }
    Ok(Space { root: root.display().to_string(), label: volume_label(&w).unwrap_or_default(), free, total })
}

/// macOS and Linux: the mount points that are disks, sticks, discs and network folders
/// (mounts.rs), the root first.
#[cfg(unix)]
pub fn drives() -> Vec<Drive> {
    use crate::mounts;
    let list: Vec<Drive> = mounts::volumes(&mounts::mounts()).into_iter().map(|v| Drive { root: v.root, label: v.label, kind: v.kind }).collect();
    if list.is_empty() {
        vec![Drive { root: "/".to_string(), label: String::new(), kind: "fixed" }]
    } else {
        list
    }
}

/// macOS and Linux: free and total space of the file system `path` lies on, with its mount
/// point as the root and the mount point's name as the label.
#[cfg(unix)]
pub fn space(path: &Path) -> Result<Space, String> {
    use crate::mounts;
    let (free, total) = mounts::space(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let table = mounts::mounts();
    let root = mounts::mount_of(&path.to_string_lossy(), &table).map_or_else(|| volume_root(path).display().to_string(), |m| m.dir.clone());
    Ok(Space { label: mounts::label_of(&root), root, free, total })
}

#[cfg(not(any(windows, unix)))]
pub fn drives() -> Vec<Drive> {
    vec![Drive { root: "/".to_string(), label: String::new(), kind: "fixed" }]
}

#[cfg(not(any(windows, unix)))]
pub fn space(path: &Path) -> Result<Space, String> {
    Err(format!("{}: free space isn't available on this system yet", volume_root(path).display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str, modified: i64) -> Entry {
        archive_entry(name, true, 0, Some(modified))
    }
    fn file(full_name: &str, size: u64, modified: i64) -> Entry {
        archive_entry(full_name, false, size, Some(modified))
    }
    fn full(e: &Entry) -> String {
        if e.ext.is_empty() { e.name.clone() } else { format!("{}.{}", e.name, e.ext) }
    }
    fn sorted(by: SortBy, desc: bool) -> Vec<String> {
        // Deliberately shuffled, with `..` in the middle.
        let mut entries = vec![
            file("b.TXT", 300, 2_000),
            dir("zeta", 5_000),
            file("A10.md", 100, 4_000),
            dir("..", 0),
            file("a2.rs", 200, 1_000),
            dir("Alpha", 1_000),
            file("c", 400, 3_000),
        ];
        sort_entries(&mut entries, SortSpec { by, desc, dirs_by_name: true });
        entries.iter().map(full).collect()
    }

    #[test]
    fn natural_case_insensitive_name_order() {
        use std::cmp::Ordering::*;
        assert_eq!(natural_cmp("file2", "file10"), Less);
        assert_eq!(natural_cmp("File10", "file9"), Greater);
        assert_eq!(natural_cmp("apple", "Banana"), Less);
        assert_eq!(natural_cmp("Banana", "cherry"), Less);
        assert_eq!(natural_cmp("x007", "x7"), Greater); // same value: fewer leading zeros first
        assert_eq!(natural_cmp("abc", "ABC"), Equal);
        assert_eq!(natural_cmp("a", "a1"), Less);
        assert_eq!(natural_cmp("émile", "file"), Less); // accents sort with their letter
        assert_eq!(natural_cmp("Ärger", "alpha"), Greater);
        assert_eq!(natural_cmp("resume", "résumé"), Less); // then the accent breaks the tie
    }

    #[test]
    fn parent_first_then_folders_then_files_in_every_order() {
        for by in [SortBy::Name, SortBy::Ext, SortBy::Size, SortBy::Time, SortBy::None] {
            for desc in [false, true] {
                let got = sorted(by, desc);
                assert_eq!(got[0], "..", "{by:?} desc={desc}: {got:?}");
                let dirs: Vec<_> = got[1..3].to_vec();
                assert!(dirs.contains(&"Alpha".to_string()) && dirs.contains(&"zeta".to_string()), "{by:?} desc={desc}: {got:?}");
                assert!(got[3..].iter().all(|n| !["..", "Alpha", "zeta"].contains(&n.as_str())), "{by:?} desc={desc}: {got:?}");
            }
        }
    }

    #[test]
    fn each_column_sorts_files_and_reverses() {
        let files = |by, desc| sorted(by, desc)[3..].to_vec();
        // Name: natural and case-insensitive (a2 before A10); folders by name too.
        assert_eq!(sorted(SortBy::Name, false), ["..", "Alpha", "zeta", "a2.rs", "A10.md", "b.TXT", "c"]);
        assert_eq!(sorted(SortBy::Name, true), ["..", "zeta", "Alpha", "c", "b.TXT", "A10.md", "a2.rs"]);
        // Extension: no extension first, then md, rs, txt (case-insensitive).
        assert_eq!(files(SortBy::Ext, false), ["c", "A10.md", "a2.rs", "b.TXT"]);
        assert_eq!(files(SortBy::Ext, true), ["b.TXT", "a2.rs", "A10.md", "c"]);
        // Size: largest first, Ctrl+F6 again for smallest first.
        assert_eq!(files(SortBy::Size, false), ["c", "b.TXT", "a2.rs", "A10.md"]);
        assert_eq!(files(SortBy::Size, true), ["A10.md", "a2.rs", "b.TXT", "c"]);
        // Date: newest first, then oldest first.
        assert_eq!(files(SortBy::Time, false), ["A10.md", "c", "b.TXT", "a2.rs"]);
        assert_eq!(files(SortBy::Time, true), ["a2.rs", "b.TXT", "c", "A10.md"]);
        // Folders stay by name for the other columns (Options > Display default).
        assert_eq!(sorted(SortBy::Size, true)[1..3], ["Alpha", "zeta"]);
    }

    /// Same names, sizes and times as the UI's sortItems() was run on (Node, from main.js); the
    /// expected lists are its output, so Rust and the UI agree on spaces, leading zeros,
    /// underscores, accents, case and version-like names.
    #[test]
    fn same_order_as_the_ui_sort() {
        let files = [
            "a2.txt", "A10.txt", "a1.txt", "file 01.txt", "file1.txt", "résumé.txt", "_under.txt", "10.txt", "9.txt",
            "x.ZIP", "setup.exe", "pic.PNG", "readme", "Zebra.md", "émile.txt", "file001.txt", "v1.10.2.tar", "v1.9.tar",
        ];
        let make = || -> Vec<Entry> {
            let mut v: Vec<Entry> = files
                .iter()
                .enumerate()
                .map(|(k, f)| file(f, (k as u64 * 37) % 11, (k as i64 * 53) % 17))
                .collect();
            v.extend(["Dir10", "dir9", "alpha", "Ärger"].map(|d| dir(d, 0)));
            v
        };
        let run = |by, desc| {
            let mut v = make();
            sort_entries(&mut v, SortSpec { by, desc, dirs_by_name: true });
            v.iter().map(full).collect::<Vec<_>>()
        };
        assert_eq!(run(SortBy::Name, false), [
            "alpha", "Ärger", "dir9", "Dir10", "9.txt", "10.txt", "_under.txt", "a1.txt", "a2.txt", "A10.txt", "émile.txt",
            "file 01.txt", "file1.txt", "file001.txt", "pic.PNG", "readme", "résumé.txt", "setup.exe", "v1.9.tar",
            "v1.10.2.tar", "x.ZIP", "Zebra.md",
        ]);
        assert_eq!(run(SortBy::Ext, false), [
            "alpha", "Ärger", "dir9", "Dir10", "readme", "setup.exe", "Zebra.md", "pic.PNG", "v1.9.tar", "v1.10.2.tar",
            "9.txt", "10.txt", "_under.txt", "a1.txt", "a2.txt", "A10.txt", "émile.txt", "file 01.txt", "file1.txt",
            "file001.txt", "résumé.txt", "x.ZIP",
        ]);
        assert_eq!(run(SortBy::Size, true), [
            "alpha", "Ärger", "dir9", "Dir10", "pic.PNG", "a2.txt", "file 01.txt", "émile.txt", "v1.9.tar", "_under.txt",
            "x.ZIP", "readme", "A10.txt", "file001.txt", "file1.txt", "10.txt", "setup.exe", "Zebra.md", "a1.txt",
            "v1.10.2.tar", "résumé.txt", "9.txt",
        ]);
        assert_eq!(run(SortBy::Time, false), [
            "alpha", "Ärger", "dir9", "Dir10", "9.txt", "v1.10.2.tar", "10.txt", "file001.txt", "_under.txt", "émile.txt",
            "résumé.txt", "Zebra.md", "file1.txt", "readme", "file 01.txt", "pic.PNG", "a1.txt", "setup.exe", "A10.txt",
            "x.ZIP", "a2.txt", "v1.9.tar",
        ]);
    }

    #[test]
    fn folders_like_files_and_unsorted() {
        let mut entries = vec![dir("old", 1_000), file("x.txt", 1, 1), dir("new", 9_000), dir("..", 0)];
        sort_entries(&mut entries, SortSpec { by: SortBy::Time, desc: false, dirs_by_name: false });
        assert_eq!(entries.iter().map(full).collect::<Vec<_>>(), ["..", "new", "old", "x.txt"]);

        // Unsorted keeps the listing order inside each group; reversed reverses each group.
        let mut entries = vec![file("b", 1, 1), dir("z", 1), file("a", 1, 1), dir("..", 0), dir("y", 1)];
        sort_entries(&mut entries, SortSpec { by: SortBy::None, desc: false, dirs_by_name: true });
        assert_eq!(entries.iter().map(full).collect::<Vec<_>>(), ["..", "z", "y", "b", "a"]);
        sort_entries(&mut entries, SortSpec { by: SortBy::None, desc: true, dirs_by_name: true });
        assert_eq!(entries.iter().map(full).collect::<Vec<_>>(), ["..", "y", "z", "a", "b"]);
    }

    /// A fresh, empty temp folder unique to this test run.
    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("catamaran-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sorts_many_names_like_one_comparison_at_a_time() {
        // A pseudo-random mix of digits, cases and accents, sorted by each column, must come out
        // in the order the plain comparisons give, with every entry still there once.
        let mut seed = 12345u64;
        let mut rnd = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let parts = ["a", "B", "é", "E", "file", "File", "0", "7", "10", "007", " ", "-", "x"];
        let entries: Vec<Entry> = (0..2000)
            .map(|i| {
                let name: String = (0..1 + rnd(5)).map(|_| parts[rnd(parts.len() as u64) as usize]).collect();
                let mut e = archive_entry(&format!("{name}.{}", parts[rnd(4) as usize]), rnd(5) == 0, rnd(1000), Some(rnd(50) as i64));
                e.size += i; // tell apart entries with equal names
                e
            })
            .collect();
        for by in [SortBy::Name, SortBy::Ext, SortBy::Time, SortBy::Size] {
            for desc in [false, true] {
                let mut v = entries.clone();
                sort_entries(&mut v, SortSpec { by, desc, dirs_by_name: true });
                let mut sizes: Vec<u64> = v.iter().map(|e| e.size).collect();
                sizes.sort();
                let mut want: Vec<u64> = entries.iter().map(|e| e.size).collect();
                want.sort();
                assert_eq!(sizes, want, "an entry was lost or doubled");
                for w in v.windows(2) {
                    let (a, b) = (&w[0], &w[1]);
                    if a.is_dir != b.is_dir {
                        assert!(a.is_dir, "folders first");
                        continue;
                    }
                    let name = natural_cmp(&a.name, &b.name).then_with(|| natural_cmp(&a.ext, &b.ext));
                    let o = match by {
                        _ if a.is_dir => if by == SortBy::Name && desc { name.reverse() } else { name },
                        SortBy::Name => name,
                        SortBy::Ext => natural_cmp(&a.ext, &b.ext).then(name),
                        SortBy::Time => b.modified.cmp(&a.modified).then(name),
                        SortBy::Size => b.size.cmp(&a.size).then(name),
                        SortBy::None => unreachable!(),
                    };
                    let o = if desc && !a.is_dir { o.reverse() } else { o };
                    assert_ne!(o, Ordering::Greater, "{by:?} desc={desc}: {}.{} before {}.{}", a.name, a.ext, b.name, b.ext);
                }
            }
        }
    }

    #[test]
    fn lists_folders_first_then_files_by_name() {
        let dir = scratch("list");
        std::fs::create_dir(dir.join("beta")).unwrap();
        std::fs::create_dir(dir.join("Alpha")).unwrap();
        std::fs::write(dir.join("notes.txt"), b"hello").unwrap();
        std::fs::write(dir.join("README"), b"").unwrap();
        std::fs::write(dir.join(".env"), b"x=1").unwrap();

        let listing = read_listing(dir.to_str().unwrap(), SortSpec::default()).unwrap();
        let got: Vec<_> = listing
            .entries
            .iter()
            .map(|e| (e.name.as_str(), e.ext.as_str(), e.kind))
            .collect();
        assert_eq!(
            got,
            [
                ("Alpha", "", Kind::Dir),
                ("beta", "", Kind::Dir),
                (".env", "", Kind::File),
                ("notes", "txt", Kind::File),
                ("README", "", Kind::File),
            ]
        );

        let notes = listing.entries.iter().find(|e| e.name == "notes").unwrap();
        assert_eq!(notes.size, 5);
        assert!(notes.modified.is_some());
        assert!(!notes.is_dir);
        assert_eq!(listing.parent.as_deref(), dir.parent().and_then(|p| p.to_str()));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_folder_is_an_error() {
        let missing = std::env::temp_dir().join("catamaran-does-not-exist-7f3a");
        assert!(read_listing(missing.to_str().unwrap(), SortSpec::default()).is_err());
    }

    #[test]
    fn measures_folder_trees() {
        let dir = scratch("measure");
        std::fs::create_dir_all(dir.join("x/y")).unwrap();
        std::fs::write(dir.join("x/a"), [0u8; 10]).unwrap();
        std::fs::write(dir.join("x/y/b"), [0u8; 5]).unwrap();
        let mut total = Occupied::default();
        measure(&dir.join("x"), &mut total);
        assert_eq!((total.files, total.dirs, total.bytes, total.unreadable), (2, 2, 15, 0));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn reports_windows_attributes() {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{
            SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_SYSTEM,
        };
        let dir = scratch("attrs");
        let file = dir.join("secret.sys");
        std::fs::write(&file, b"x").unwrap();
        let wide: Vec<u16> = file.as_os_str().encode_wide().chain(Some(0)).collect();
        // Replaces the archive bit a new file gets, so archive must read false afterwards.
        assert_ne!(unsafe { SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) }, 0);

        let listing = read_listing(dir.to_str().unwrap(), SortSpec::default()).unwrap();
        let e = &listing.entries[0];
        assert!(e.hidden && e.system && !e.archive && !e.readonly);

        unsafe { SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_NORMAL) };
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn bare_drive_letter_means_drive_root() {
        assert_eq!(normalize("C:"), PathBuf::from("C:\\"));
        let c = drives().into_iter().find(|d| d.root.eq_ignore_ascii_case("C:\\")).expect("C: is listed");
        assert_eq!(c.kind, "fixed");
    }

    #[cfg(windows)]
    #[test]
    fn volume_roots_and_free_space() {
        assert_eq!(volume_root(Path::new(r"C:\Users\x")), PathBuf::from(r"C:\"));
        assert_eq!(volume_root(Path::new(r"\\server\share\dir")), PathBuf::from(r"\\server\share\"));
        let s = space(&std::env::temp_dir()).unwrap();
        assert!(s.total > 0 && s.free <= s.total, "{s:?}");
    }
}
