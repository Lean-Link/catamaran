//! Integration tests for Files > Change Attributes and Files > Compare By Content (src/tools.rs)
//! on real temporary files.

use catamaran_lib::tools::{compare_paths, set_attributes_with, AttrChange};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("catamaran-tools-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Read-only files can't be removed on Windows: clear it first.
        for entry in walkdir_like(&self.0) {
            if let Ok(meta) = fs::metadata(&entry) {
                let mut perms = meta.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                perms.set_readonly(false);
                let _ = fs::set_permissions(&entry, perms);
            }
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn walkdir_like(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out = vec![dir.to_path_buf()];
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            out.extend(walkdir_like(&e.path()));
        }
    }
    out
}

#[test]
fn sets_read_only_and_dates_recursively() {
    let s = Scratch::new("attrs");
    let top = s.0.join("top.txt");
    let inner = s.0.join("folder").join("inner.txt");
    fs::create_dir_all(inner.parent().unwrap()).unwrap();
    fs::write(&top, "t").unwrap();
    fs::write(&inner, "i").unwrap();

    // 2024-03-05 14:30:00 UTC.
    let when = 1_709_649_000_000_i64;
    let change = AttrChange { readonly: Some(true), modified: Some(when), recursive: true, ..Default::default() };
    let paths = [top.display().to_string(), s.0.join("folder").display().to_string()];
    let summary = set_attributes_with(&paths, &change);
    assert!(summary.errors.is_empty(), "{:?}", summary.errors);
    for file in [&top, &inner] {
        let meta = fs::metadata(file).unwrap();
        assert!(meta.permissions().readonly(), "{}", file.display());
        let modified = meta.modified().unwrap().duration_since(UNIX_EPOCH).unwrap();
        assert_eq!(modified, Duration::from_millis(when as u64), "{}", file.display());
    }

    // Not recursive: only the folder itself; the file inside keeps read-only.
    let clear = AttrChange { readonly: Some(false), ..Default::default() };
    set_attributes_with(&[s.0.join("folder").display().to_string()], &clear);
    assert!(fs::metadata(&inner).unwrap().permissions().readonly());
    // Leaving an attribute alone (None) keeps it.
    let other = AttrChange { archive: Some(true), ..Default::default() };
    set_attributes_with(&[top.display().to_string()], &other);
    assert!(fs::metadata(&top).unwrap().permissions().readonly());

    let missing = set_attributes_with(&[s.0.join("nope").display().to_string()], &clear);
    assert_eq!(missing.errors.len(), 1);
}

#[test]
fn compares_text_and_binary_files() {
    let s = Scratch::new("compare");
    let (a, b, c) = (s.0.join("a.txt"), s.0.join("b.txt"), s.0.join("c.txt"));
    fs::write(&a, "one\ntwo\nthree\n").unwrap();
    fs::write(&b, "one\nTWO\nthree\nfour\n").unwrap();
    fs::write(&c, "one\ntwo\nthree\n").unwrap();

    let same = compare_paths(&a, &c).unwrap();
    assert!(same.identical && same.text);

    let diff = compare_paths(&a, &b).unwrap();
    assert!(!diff.identical && diff.text);
    assert_eq!(diff.changes, 2, "a changed line and an added one: {:?}", diff.rows);
    assert!(diff.rows.iter().any(|r| r.kind == "change" && r.left.as_deref() == Some("two") && r.right.as_deref() == Some("TWO")));
    assert!(diff.rows.iter().any(|r| r.kind == "right" && r.right.as_deref() == Some("four")));

    let (x, y) = (s.0.join("x.bin"), s.0.join("y.bin"));
    fs::write(&x, [0u8, 1, 2, 3, 4, 5]).unwrap();
    fs::write(&y, [0u8, 1, 2, 9, 4, 5]).unwrap();
    let bin = compare_paths(&x, &y).unwrap();
    assert!(!bin.identical && !bin.text);
    assert_eq!(bin.first_difference, Some(3));

    assert!(compare_paths(&a, &s.0.join("missing.txt")).is_err());
}
