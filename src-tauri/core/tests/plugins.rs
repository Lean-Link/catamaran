//! A plugin of all four kinds (examples/testplugin.rs) in a real host process (examples/plughost.rs).
#![cfg(windows)]

use catamaran_core::archive;
use catamaran_core::file_ops::{Answer, Conflict, Job, Overwrite, Progress, Summary};
use catamaran_core::ftp::ops::Remote;
use catamaran_core::plugins::{self, places::Place, Kind, Plugin};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// Builds the plugin and its host, which `cargo test` doesn't do by itself: (plughost.exe, testplugin.dll).
fn examples() -> (PathBuf, PathBuf) {
    let out = std::process::Command::new(env!("CARGO"))
        .args(["build", "--example", "plughost", "--example", "testplugin", "--message-format=json", "-j", "2"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let files: Vec<PathBuf> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .flat_map(|v| v["filenames"].as_array().cloned().unwrap_or_default())
        .filter_map(|f| f.as_str().map(PathBuf::from))
        .collect();
    let find = |name: &str| files.iter().find(|f| f.ends_with(name)).unwrap_or_else(|| panic!("no {name} in {files:?}")).clone();
    (find("plughost.exe"), find("testplugin.dll"))
}

fn job(work: impl FnOnce(&mut Job)) -> Summary {
    let cancel = AtomicBool::new(false);
    let (mut report, mut ask) = (|_: &Progress| {}, |_: &Conflict| Answer::Overwrite);
    let mut job = Job::new(Overwrite::Ask, &cancel, &mut report, &mut ask);
    work(&mut job);
    job.finish()
}

fn read(p: impl AsRef<Path>) -> String {
    fs::read_to_string(p).unwrap()
}

// One test: the list of plugins is the whole program's.
#[test]
fn all_four_kinds() {
    let dir = std::env::temp_dir().join(format!("catamaran-plugins-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("out")).unwrap();
    fs::create_dir_all(dir.join("place/sub")).unwrap();
    std::env::set_var("CATAMARAN_TEST_FS", dir.join("place"));
    let (host, dll) = examples();
    plugins::set_host(host, vec![], &dir.join("plugins.ini"));
    let file = |ext: &str| {
        let p = dir.join(format!("test.{ext}"));
        fs::copy(&dll, &p).unwrap();
        p
    };
    let (wcx, wdx, wlx, wfx) = (file("wcx64"), file("wdx64"), file("wlx64"), file("wfx64"));

    // Off: nothing is loaded, not even to look at it.
    assert!(plugins::inspect(&wcx).unwrap_err().message.contains("switched off"));
    plugins::configure(true, vec![]);
    let seen = plugins::inspect(&wcx).unwrap();
    assert_eq!((seen.kind, &seen.info["pack"], &seen.info["configure"]), (Kind::Wcx, &json!(true), &json!(false)));
    let fields = plugins::inspect(&wdx).unwrap().info["fields"].clone();
    assert_eq!(fields[0], json!({ "name": "Length", "units": ["letters", "bytes"], "type": 1 }));
    assert_eq!(fields.as_array().unwrap().len(), 4);
    assert_eq!(plugins::inspect(&wlx).unwrap().info["detect"], "EXT=\"TXT\" | EXT=\"MD\"");
    fs::write(dir.join("text.wcx64"), "not a program").unwrap();
    assert!(plugins::inspect(&dir.join("text.wcx64")).unwrap_err().message.contains("isn't a plugin"));
    assert!(plugins::Host::open(wcx.to_str().unwrap()).err().unwrap().message.contains("isn't among"));

    let entry = |p: &Path, kind, extensions: &[&str]| Plugin {
        path: p.display().to_string(),
        kind,
        sha256: plugins::sha256(p).unwrap(),
        extensions: extensions.iter().map(|e| e.to_string()).collect(),
        pack: true,
    };
    let list = vec![entry(&wcx, Kind::Wcx, &["dpt"]), entry(&wdx, Kind::Wdx, &[]), entry(&wlx, Kind::Wlx, &["txt"]), entry(&wfx, Kind::Wfx, &[])];
    plugins::configure(true, list.clone());

    // Packer: list, unpack with a broken and an evil entry, a crash, pack.
    let arc = dir.join("a.dpt");
    fs::write(&arc, "docs\\|\ndocs\\één.txt|hello\nbad|x\n..\\evil.txt|no\ntop.txt|top\n").unwrap();
    assert!(archive::is_archive_name("X.DPT"));
    let top = archive::read_archive(&arc, "", Default::default(), None).unwrap();
    assert_eq!(top.entries.len(), 3);
    assert!(top.fixed.is_some());
    let s = job(|j| archive::unpack_all(&arc, &dir.join("out"), None, j).unwrap());
    assert_eq!(read(dir.join("out/docs/één.txt")), "hello");
    assert_eq!(read(dir.join("out/top.txt")), "top");
    assert!(!dir.join("evil.txt").exists());
    assert_eq!((s.files, s.errors.len()), (2, 2), "{:?}", s.errors);
    assert_eq!(read(archive::temp_copy(&arc, "docs/één.txt", None).unwrap()), "hello");
    fs::write(dir.join("c.dpt"), "a.txt|a\ncrash|\nz.txt|z\n").unwrap();
    let cancel = AtomicBool::new(false);
    let (mut report, mut ask) = (|_: &Progress| {}, |_: &Conflict| Answer::Cancel);
    let mut j = Job::new(Overwrite::Replace, &cancel, &mut report, &mut ask);
    let e = archive::unpack_all(&dir.join("c.dpt"), &dir.join("out"), None, &mut j).unwrap_err();
    assert!(e.message.contains("has crashed"), "{}", e.message);
    let sources: Vec<String> = ["docs", "top.txt"].iter().map(|n| dir.join("out").join(n).display().to_string()).collect();
    let s = job(|j| archive::pack_items(&sources, &dir.join("new.dpt"), &Default::default(), j).unwrap());
    assert_eq!((s.files, s.dirs), (2, 1));
    assert_eq!(read(dir.join("new.dpt")), "docs\\|\ndocs\\één.txt|hello\ntop.txt|top\n");

    // Columns.
    let v = plugins::values(wdx.to_str().unwrap(), &[r"C:\één.txt".into(), r"C:\ab".into()], &[(0, 0), (0, 1), (1, 0), (2, 0), (3, 0), (9, 0)]).unwrap();
    assert_eq!(v, json!([[7, 9, 3.5, "ÉÉN.TXT", { "ms": 1_709_164_800_000i64 }, null], [2, 2, 1.0, "AB", { "ms": 1_709_164_800_000i64 }, null]]));

    // File system, both ways, with a question of the plugin.
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = asked.clone();
    let (mut place, name) = Place::open(wfx.to_str().unwrap(), Box::new(move |q| {
        seen.lock().unwrap().push(q.clone());
        Some("sesame".into())
    })).unwrap();
    assert_eq!(name, "Test place");
    assert!(place.list("/sub", &cancel).unwrap().is_empty());
    assert!(place.list("/nowhere", &cancel).is_err());
    fs::create_dir(dir.join("place/ask")).unwrap();
    assert!(place.list("/ask", &cancel).unwrap().is_empty());
    let question = asked.lock().unwrap()[0].clone();
    assert_eq!((&question["kind"], &question["title"]), (&json!(2), &json!("Say it")));
    let s = job(|j| place.upload(&sources, "/sub", None, false, j).unwrap());
    assert_eq!((s.files, s.dirs, s.errors.len()), (2, 1, 0));
    assert_eq!(read(dir.join("place/sub/docs/één.txt")), "hello");
    fs::write(dir.join("out/top.txt"), "newer").unwrap();
    let s = job(|j| place.upload(&sources[1..], "/sub", None, true, j).unwrap());
    assert_eq!((s.files, read(dir.join("place/sub/top.txt"))), (1, "newer".into()));
    assert!(!dir.join("out/top.txt").exists());
    let item = |path: &str, is_dir| Remote { path: path.into(), is_dir, size: 5, modified: None };
    fs::create_dir(dir.join("back")).unwrap();
    let s = job(|j| place.download(&[item("/sub", true)], &dir.join("back"), None, true, j).unwrap());
    assert_eq!((s.files, s.errors.len(), read(dir.join("back/sub/docs/één.txt"))), (2, 0, "hello".into()));
    assert!(!dir.join("place/sub").exists());
    place.make_folder("/new").unwrap();
    place.rename("/new", "/other", true).unwrap();
    fs::write(dir.join("place/other/f"), "x").unwrap();
    let s = job(|j| place.delete(&[item("/other", true)], j).unwrap());
    assert_eq!((s.files, s.dirs, dir.join("place/other").exists()), (1, 1, false));

    // Lister: shown, and refused.
    assert!(plugins::viewer_for(Path::new("A.TXT")).is_some() && plugins::viewer_for(Path::new("a.jpg")).is_none());
    plugins::show(wlx.to_str().unwrap(), dir.join("a.dpt").to_str().unwrap(), "A").unwrap();
    assert!(plugins::show(wlx.to_str().unwrap(), "x.no", "A").unwrap_err().message.contains("can't show"));

    // Another file under the same name isn't the plugin that was added.
    let mut bytes = fs::read(&wcx).unwrap();
    bytes.push(0);
    fs::write(&wcx, bytes).unwrap();
    assert!(plugins::Host::open(wcx.to_str().unwrap()).err().unwrap().message.contains("has changed"));
    plugins::configure(false, list);
    assert!(!archive::is_archive_name("X.DPT"));
    assert!(plugins::values(wdx.to_str().unwrap(), &[], &[]).is_err());
    let _ = fs::remove_dir_all(&dir);
}
