//! Integration tests for Commands > Synchronize Dirs (src/sync.rs) on real temporary folders:
//! what the comparison finds, and copying in both directions. (Deleting goes to the Recycle Bin,
//! so it isn't exercised here.)

use catamaran_lib::sync::{apply_with, scan, SyncAction, SyncOptions};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("catamaran-sync-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("L")).unwrap();
        fs::create_dir_all(dir.join("R")).unwrap();
        Self(dir)
    }
    fn left(&self) -> PathBuf {
        self.0.join("L")
    }
    fn right(&self) -> PathBuf {
        self.0.join("R")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Writes `body` to `path` with its modified time `age_s` seconds ago.
fn write(path: &Path, body: &str, age_s: u64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
    let f = fs::File::options().write(true).open(path).unwrap();
    f.set_modified(SystemTime::now() - Duration::from_secs(age_s)).unwrap();
}

fn status_of<'a>(rows: &'a [catamaran_lib::sync::SyncRow], rel: &str) -> (&'a str, &'a str) {
    let row = rows.iter().find(|r| r.rel == rel).unwrap_or_else(|| panic!("no row {rel}: {rows:?}"));
    (row.status, row.action)
}

#[test]
fn finds_newer_missing_equal_and_different_files() {
    let s = Scratch::new("scan");
    let (l, r) = (s.left(), s.right());
    write(&l.join("same.txt"), "same", 3600);
    write(&r.join("same.txt"), "same", 3600);
    write(&l.join("newer-left.txt"), "new", 60);
    write(&r.join("newer-left.txt"), "old", 7200);
    write(&l.join("newer-right.txt"), "old", 7200);
    write(&r.join("newer-right.txt"), "new!", 60);
    write(&l.join("only-left.txt"), "x", 10);
    write(&r.join("Only-Right.TXT"), "y", 10);
    write(&l.join("sub").join("deep.txt"), "deep", 10);
    write(&l.join("SAME-date.txt"), "aaaa", 3600);
    write(&r.join("same-DATE.txt"), "bbbbbb", 3600); // same date, other size: can't tell which is right
    fs::create_dir_all(r.join("sub")).unwrap();

    let opts = SyncOptions { subdirs: true, ..Default::default() };
    let found = scan(&l, &r, &opts).unwrap();
    assert!(found.errors.is_empty(), "{:?}", found.errors);
    assert_eq!(status_of(&found.rows, "same.txt"), ("equal", "none"));
    assert_eq!(status_of(&found.rows, "newer-left.txt"), ("leftNewer", "toRight"));
    assert_eq!(status_of(&found.rows, "newer-right.txt"), ("rightNewer", "toLeft"));
    assert_eq!(status_of(&found.rows, "only-left.txt"), ("leftOnly", "toRight"));
    assert_eq!(status_of(&found.rows, "Only-Right.TXT"), ("rightOnly", "toLeft"));
    assert_eq!(status_of(&found.rows, &Path::new("sub").join("deep.txt").display().to_string()), ("leftOnly", "toRight"), "subfolders are compared");
    assert_eq!(status_of(&found.rows, "SAME-date.txt"), ("differ", "none"), "names pair up ignoring case");

    // Without subfolders, sub\deep.txt isn't looked at; a mask limits the files.
    let flat = scan(&l, &r, &SyncOptions { subdirs: false, mask: "newer*".into(), ..Default::default() }).unwrap();
    let rels: Vec<&str> = flat.rows.iter().map(|r| r.rel.as_str()).collect();
    assert_eq!(rels, ["newer-left.txt", "newer-right.txt"]);

    // By content: same size and date but other bytes is "differ", not "equal".
    write(&l.join("twin.txt"), "abcd", 3600);
    write(&r.join("twin.txt"), "abce", 3600);
    let by_date = scan(&l, &r, &opts).unwrap();
    assert_eq!(status_of(&by_date.rows, "twin.txt").0, "equal");
    let by_content = scan(&l, &r, &SyncOptions { by_content: true, ..opts }).unwrap();
    assert_eq!(status_of(&by_content.rows, "twin.txt").0, "differ");

    assert!(scan(&l, &s.0.join("missing"), &SyncOptions::default()).is_err());
}

#[test]
fn copies_both_ways_and_refuses_paths_outside() {
    let s = Scratch::new("apply");
    let (l, r) = (s.left(), s.right());
    write(&l.join("a.txt"), "left a", 10);
    write(&r.join("a.txt"), "right a (older)", 7200);
    write(&r.join("b.txt"), "right b", 10);
    write(&l.join("dir").join("c.txt"), "left c", 10);
    write(&s.0.join("outside.txt"), "keep", 10);

    let action = |rel: &str, action: &str| SyncAction { rel: rel.into(), action: action.into() };
    let summary = apply_with(&l, &r, &[
        action("a.txt", "toRight"),
        action("b.txt", "toLeft"),
        action("dir", "toRight"),
        action("..\\outside.txt", "toLeft"),
        action("C:outside.txt", "toLeft"),
        action("\\outside.txt", "toLeft"),
        action("../outside.txt", "toLeft"),
        action("/outside.txt", "toLeft"),
        action("dir/../../outside.txt", "toLeft"),
    ]);
    assert_eq!(fs::read_to_string(r.join("a.txt")).unwrap(), "left a");
    assert_eq!(fs::read_to_string(l.join("b.txt")).unwrap(), "right b");
    assert_eq!(fs::read_to_string(r.join("dir").join("c.txt")).unwrap(), "left c");
    assert!(!l.join("outside.txt").exists() && !r.join("outside.txt").exists());
    assert_eq!(summary.errors.len(), 6, "the six paths outside are refused: {:?}", summary.errors);
    assert!(summary.files >= 3, "{summary:?}");
    // A copy keeps its original's date (on Unix the system's own copy doesn't).
    let date = |p: &Path| fs::metadata(p).unwrap().modified().unwrap();
    assert_eq!(date(&r.join("a.txt")), date(&l.join("a.txt")));

    // A file in a subfolder, by the path a comparison gives it.
    write(&l.join("dir").join("d.txt"), "left d", 10);
    let found = scan(&l, &r, &SyncOptions { subdirs: true, ..Default::default() }).unwrap();
    let row = found.rows.iter().find(|row| row.rel.ends_with("d.txt")).expect("the new file is found");
    assert_eq!((row.status, row.action), ("leftOnly", "toRight"));
    let summary = apply_with(&l, &r, &[action(&row.rel, "toRight")]);
    assert!(summary.errors.is_empty(), "{:?}", summary.errors);
    assert_eq!(fs::read_to_string(r.join("dir").join("d.txt")).unwrap(), "left d");

    // After the copies, a new comparison finds both sides equal.
    let again = scan(&l, &r, &SyncOptions { subdirs: true, ..Default::default() }).unwrap();
    assert!(again.rows.iter().all(|row| row.status == "equal"), "{:?}", again.rows);
}
