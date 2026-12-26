//! Search for duplicates: files with the same name, size or contents, in groups.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// What must be the same; with nothing chosen it isn't a duplicate search.
#[derive(Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Same {
    pub name: bool,
    pub size: bool,
    /// The bytes themselves (which includes the size).
    pub contents: bool,
}

impl Same {
    pub fn wanted(&self) -> bool {
        self.name || self.size || self.contents
    }
}

/// Files that differ mostly do so early: this much is compared before a file is read in full.
const START: u64 = 64 * 1024;

/// Splits `files` into groups of at least two that are the same, ordered by their first path.
/// Files that can't be read are counted and left out. Stops early when `cancel` is set, with the
/// groups known by then.
pub fn groups(files: Vec<PathBuf>, same: Same, cancel: &AtomicBool, tick: &mut dyn FnMut(&Path)) -> (Vec<Vec<PathBuf>>, u64) {
    let mut unreadable = 0;
    let mut by_key: HashMap<(String, u64), Vec<PathBuf>> = HashMap::new();
    for path in files {
        let name = if same.name { path.file_name().unwrap_or_default().to_string_lossy().to_lowercase() } else { String::new() };
        let size = if same.size || same.contents {
            match std::fs::symlink_metadata(&path) {
                Ok(m) => m.len(),
                Err(_) => {
                    unreadable += 1;
                    continue;
                }
            }
        } else {
            0
        };
        by_key.entry((name, size)).or_default().push(path);
    }
    let mut out = Vec::new();
    for ((_, size), group) in by_key.into_iter().filter(|(_, g)| g.len() > 1) {
        if !same.contents || size == 0 {
            out.push(group);
            continue;
        }
        for likely in split(group, Some(START), cancel, tick, &mut unreadable) {
            if size <= START {
                out.push(likely);
            } else {
                out.extend(split(likely, None, cancel, tick, &mut unreadable));
            }
        }
    }
    for g in &mut out {
        g.sort_by_key(|p| p.to_string_lossy().to_lowercase());
    }
    out.sort_by_key(|g| g[0].to_string_lossy().to_lowercase());
    (out, unreadable)
}

/// `group` by the hash of the first `limit` bytes (all with None); only groups of two and more.
fn split(group: Vec<PathBuf>, limit: Option<u64>, cancel: &AtomicBool, tick: &mut dyn FnMut(&Path), unreadable: &mut u64) -> Vec<Vec<PathBuf>> {
    let mut by_hash: HashMap<[u8; 32], Vec<PathBuf>> = HashMap::new();
    for path in group {
        if cancel.load(Ordering::Relaxed) {
            return Vec::new(); // half a group would be a wrong answer
        }
        tick(&path);
        match hash(&path, limit, cancel) {
            Ok(Some(h)) => by_hash.entry(h).or_default().push(path),
            Ok(None) => return Vec::new(),
            Err(_) => *unreadable += 1,
        }
    }
    by_hash.into_values().filter(|g| g.len() > 1).collect()
}

fn hash(path: &Path, limit: Option<u64>, cancel: &AtomicBool) -> io::Result<Option<[u8; 32]>> {
    let mut file = File::open(path)?.take(limit.unwrap_or(u64::MAX));
    let mut sha = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        match file.read(&mut buf)? {
            0 => return Ok(Some(sha.finalize().into())),
            n => sha.update(&buf[..n]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn groups_by_name_size_and_contents() {
        let dir = std::env::temp_dir().join(format!("catamaran-same-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub")).unwrap();
        let big = vec![7u8; START as usize + 10];
        let mut late = big.clone();
        *late.last_mut().unwrap() = 8; // differs only after the part compared first
        for (name, data) in [("a.txt", &b"same"[..]), ("b.txt", b"same"), ("c.txt", b"diff"), ("sub/A.TXT", b"longer"), ("big1", &big), ("big2", &big), ("big3", &late), ("e1", b""), ("e2", b"")] {
            fs::write(dir.join(name), data).unwrap();
        }
        let files: Vec<PathBuf> = ["a.txt", "b.txt", "c.txt", "sub/A.TXT", "big1", "big2", "big3", "e1", "e2", "gone"].iter().map(|n| dir.join(n)).collect();
        let cancel = AtomicBool::new(false);
        let run = |same: Same| {
            let (g, bad) = groups(files.clone(), same, &cancel, &mut |_| {});
            let names: Vec<Vec<String>> = g.iter().map(|g| g.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect()).collect();
            (names, bad)
        };
        assert_eq!(run(Same { contents: true, ..Same::default() }), (vec![vec!["a.txt".into(), "b.txt".into()], vec!["big1".into(), "big2".into()], vec!["e1".into(), "e2".into()]], 1));
        assert_eq!(run(Same { size: true, ..Same::default() }).0.len(), 3);
        assert_eq!(run(Same { size: true, ..Same::default() }).0[0], ["a.txt", "b.txt", "c.txt"]);
        assert_eq!(run(Same { name: true, ..Same::default() }).0, [["a.txt", "A.TXT"]]);
        assert!(run(Same { name: true, size: true, ..Same::default() }).0.is_empty());
        cancel.store(true, Ordering::SeqCst);
        assert!(groups(files, Same { contents: true, ..Same::default() }, &cancel, &mut |_| {}).0.iter().all(|g| fs::metadata(&g[0]).unwrap().len() == 0));
        fs::remove_dir_all(&dir).unwrap();
    }
}
