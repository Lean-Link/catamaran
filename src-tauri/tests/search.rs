//! Integration tests for Commands > Search (src/search.rs) on real temporary folders: file
//! masks through several folder levels, content search ("Find text"), size / date / depth
//! limits, excluded folders, cancelling, and the result names a panel shows when the results
//! are fed to it. Also Files > Pack / Unpack (src/archive.rs) as a round trip.

use catamaran_lib::archive::{pack_with, unpack_with};
use catamaran_lib::search::{search, Hit, SearchSpec, SearchSummary, TextFinder};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// A fresh folder, removed again when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("catamaran-search-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, rel: &str, content: impl AsRef<[u8]>) {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn root(&self) -> String {
        self.0.display().to_string()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A small source tree three levels deep.
fn tree(tag: &str) -> Scratch {
    let s = Scratch::new(tag);
    s.write("Cargo.toml", "[package]\nname = \"demo\"\n");
    s.write("README.md", "Demo project. Uses a Needle in the docs.\n");
    s.write("src/main.rs", "fn main() {\n    println!(\"hello\");\n}\n");
    s.write("src/lib.rs", "pub fn needle() -> u32 { 42 }\n");
    s.write("src/util/strings.rs", "// nothing to see\n");
    s.write("src/util/deep/inner.rs", "const NEEDLE: &str = \"x\";\n");
    s.write("target/debug/build.rs", "fn needle() {}\n");
    s.write("docs/notes.txt", "plain text\n");
    s.write("docs/backup.bak", "needle\n");
    s
}

fn run(spec: SearchSpec) -> (Vec<Hit>, SearchSummary) {
    let cancel = AtomicBool::new(false);
    let mut hits = Vec::new();
    let summary = search(&spec, &cancel, &mut |h| hits.push(h), &mut |_| {}).expect("search runs");
    (hits, summary)
}

/// The hits as relative paths with `/`, sorted, so the expectations read the same on any OS.
fn rels(hits: &[Hit]) -> BTreeSet<String> {
    hits.iter().map(|h| h.rel.replace('\\', "/")).collect()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn spec(root: &str, mask: &str) -> SearchSpec {
    SearchSpec { root: root.into(), mask: mask.into(), ..Default::default() }
}

#[test]
fn file_mask_finds_files_in_every_folder_level() {
    let t = tree("mask");
    let (hits, summary) = run(spec(&t.root(), "*.rs"));
    assert_eq!(
        rels(&hits),
        set(&["src/main.rs", "src/lib.rs", "src/util/strings.rs", "src/util/deep/inner.rs", "target/debug/build.rs"])
    );
    assert_eq!(summary.found, 5);
    assert!(!summary.cancelled && !summary.truncated);
    assert!(summary.files >= 9, "every file was looked at: {summary:?}");
    assert!(hits.iter().all(|h| Path::new(&h.path).is_file()));
}

#[test]
fn mask_without_wildcards_matches_inside_names_and_finds_folders() {
    let t = tree("plain");
    // "util" has no wildcard, so it means *util*: the folder itself matches.
    let (hits, _) = run(spec(&t.root(), "util"));
    assert_eq!(rels(&hits), set(&["src/util"]));
    assert!(hits[0].is_dir());
    // Several masks, case ignored.
    let (hits, _) = run(spec(&t.root(), "*.TOML;readme*"));
    assert_eq!(rels(&hits), set(&["Cargo.toml", "README.md"]));
}

#[test]
fn excluded_names_and_folders_are_left_out() {
    let t = tree("exclude");
    let (hits, _) = run(spec(&t.root(), "*.rs | target\\"));
    assert!(!rels(&hits).iter().any(|r| r.starts_with("target/")), "{:?}", rels(&hits));
    assert_eq!(hits.len(), 4);
    let (hits, _) = run(spec(&t.root(), "*.* | *.bak"));
    assert!(!rels(&hits).contains("docs/backup.bak"));
    assert!(rels(&hits).contains("docs/notes.txt"));
}

#[test]
fn content_search_finds_text_in_matching_files_only() {
    let t = tree("text");
    // Case ignored by default: needle, Needle and NEEDLE all count.
    let (hits, summary) = run(SearchSpec { text: "needle".into(), ..spec(&t.root(), "*.rs | target\\") });
    assert_eq!(rels(&hits), set(&["src/lib.rs", "src/util/deep/inner.rs"]));
    assert!(hits.iter().all(|h| !h.is_dir()), "folders never match a text search");
    assert_eq!(summary.found, 2);

    // Match case.
    let (hits, _) = run(SearchSpec { text: "NEEDLE".into(), case_sensitive: true, ..spec(&t.root(), "") });
    assert_eq!(rels(&hits), set(&["src/util/deep/inner.rs"]));

    // Every file, any type.
    let (hits, _) = run(SearchSpec { text: "needle".into(), ..spec(&t.root(), "*.*") });
    assert_eq!(
        rels(&hits),
        set(&["README.md", "src/lib.rs", "src/util/deep/inner.rs", "target/debug/build.rs", "docs/backup.bak"])
    );

    // Text that isn't anywhere.
    let (hits, _) = run(SearchSpec { text: "not in any file".into(), ..spec(&t.root(), "") });
    assert!(hits.is_empty());
}

#[test]
fn content_search_finds_a_hit_across_chunk_borders_and_in_utf16() {
    let s = Scratch::new("chunks");
    // 256 KB chunks: put the text right across the first border, and at the very end.
    let mut big = vec![b'.'; 256 * 1024 - 3];
    big.extend_from_slice(b"BORDERLINE");
    big.extend(std::iter::repeat_n(b'-', 300_000));
    big.extend_from_slice(b"tail-marker");
    s.write("big.log", &big);
    let utf16: Vec<u8> = "\u{feff}Hello Wide World".encode_utf16().flat_map(u16::to_le_bytes).collect();
    s.write("wide.txt", &utf16);

    let cancel = AtomicBool::new(false);
    let path = s.0.join("big.log");
    assert!(TextFinder::new("borderline", false, false).unwrap().file_contains(&path, &cancel).unwrap());
    assert!(TextFinder::new("tail-marker", true, false).unwrap().file_contains(&path, &cancel).unwrap());
    assert!(!TextFinder::new("Tail-Marker", true, false).unwrap().file_contains(&path, &cancel).unwrap());

    let (hits, _) = run(SearchSpec { text: "wide world".into(), ..spec(&s.root(), "") });
    assert!(hits.is_empty(), "UTF-16 text isn't found unless asked for");
    let (hits, _) = run(SearchSpec { text: "wide world".into(), utf16: true, ..spec(&s.root(), "") });
    assert_eq!(rels(&hits), set(&["wide.txt"]));
}

#[test]
fn size_date_depth_and_kind_limits() {
    let t = tree("limits");
    t.write("big.bin", vec![0u8; 10_000]);

    let (hits, _) = run(SearchSpec { min_size: Some(5_000), ..spec(&t.root(), "") });
    assert_eq!(rels(&hits), set(&["big.bin"]));
    let (hits, _) = run(SearchSpec { max_size: Some(20), kind: "files".into(), ..spec(&t.root(), "") });
    assert_eq!(rels(&hits), set(&["docs/notes.txt", "docs/backup.bak", "src/util/strings.rs", "target/debug/build.rs"]));

    // Only the start folder itself, then one level below it.
    let (hits, _) = run(SearchSpec { depth: Some(0), ..spec(&t.root(), "*.rs") });
    assert!(hits.is_empty());
    let (hits, _) = run(SearchSpec { depth: Some(1), ..spec(&t.root(), "*.rs") });
    assert_eq!(rels(&hits), set(&["src/main.rs", "src/lib.rs"]));

    // Folders only.
    let (hits, _) = run(SearchSpec { kind: "dirs".into(), ..spec(&t.root(), "") });
    assert_eq!(rels(&hits), set(&["src", "src/util", "src/util/deep", "target", "target/debug", "docs"]));

    // Modified in the future: nothing. Modified since an hour ago: everything.
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let (hits, _) = run(SearchSpec { newer_than: Some(now + 3_600_000), ..spec(&t.root(), "*.rs") });
    assert!(hits.is_empty());
    let (hits, _) = run(SearchSpec { newer_than: Some(now - 3_600_000), ..spec(&t.root(), "*.rs") });
    assert_eq!(hits.len(), 5);
    let (hits, _) = run(SearchSpec { older_than: Some(now - 3_600_000), ..spec(&t.root(), "*.rs") });
    assert!(hits.is_empty());
}

#[test]
fn hits_carry_the_name_a_fed_panel_shows() {
    let t = tree("names");
    let (hits, _) = run(spec(&t.root(), "inner.rs"));
    assert_eq!(hits.len(), 1);
    let json = serde_json::to_value(&hits[0]).unwrap();
    let sep = std::path::MAIN_SEPARATOR;
    // Name = path below the start folder without the extension; ext separate, as in a listing.
    assert_eq!(json["name"], format!("src{sep}util{sep}deep{sep}inner"));
    assert_eq!(json["ext"], "rs");
    assert_eq!(json["isDir"], false);
    assert_eq!(json["path"], t.0.join("src").join("util").join("deep").join("inner.rs").display().to_string());
    assert!(json["modified"].as_i64().is_some());
}

#[test]
fn max_results_and_cancel_stop_the_search() {
    let t = tree("stop");
    let (hits, summary) = run(SearchSpec { max_results: Some(2), ..spec(&t.root(), "*.rs") });
    assert_eq!(hits.len(), 2);
    assert!(summary.truncated);

    // Cancelled from the first progress report or hit on: the walk stops early.
    let s = Scratch::new("cancel");
    for i in 0..3000 {
        s.write(&format!("d{}/f{i}.txt", i % 30), "needle");
    }
    let cancel = AtomicBool::new(false);
    let mut found = 0;
    let summary = search(
        &SearchSpec { text: "needle".into(), ..spec(&s.root(), "") },
        &cancel,
        &mut |_| {
            found += 1;
            cancel.store(true, Ordering::SeqCst);
        },
        &mut |_| cancel.store(true, Ordering::SeqCst),
    )
    .unwrap();
    assert!(summary.cancelled);
    assert!(found < 3000, "found {found}");
}

#[test]
fn a_missing_start_folder_is_an_error() {
    let cancel = AtomicBool::new(false);
    let err = search(&spec("Z:\\no\\such\\folder-xyz", "*"), &cancel, &mut |_| {}, &mut |_| {}).unwrap_err();
    assert!(err.contains("not a folder"), "{err}");
}

#[test]
fn pack_and_unpack_round_trip() {
    let t = tree("pack");
    let out = Scratch::new("pack-out");
    let zip = out.0.join("bundle.zip");
    let cancel = AtomicBool::new(false);
    let sources = vec![t.0.join("src").display().to_string(), t.0.join("Cargo.toml").display().to_string()];
    let summary = pack_with(&sources, &zip, &cancel).unwrap();
    assert_eq!(summary.files, 5, "{summary:?}");
    assert!(summary.errors.is_empty(), "{summary:?}");
    assert!(zip.is_file() && !out.0.join("bundle.zip.part").exists());

    let dest = out.0.join("unpacked");
    fs::create_dir_all(&dest).unwrap();
    let summary = unpack_with(&zip, &dest, &cancel).unwrap();
    assert_eq!(summary.files, 5, "{summary:?}");
    assert_eq!(fs::read_to_string(dest.join("src/util/deep/inner.rs")).unwrap(), "const NEEDLE: &str = \"x\";\n");
    assert_eq!(fs::read_to_string(dest.join("Cargo.toml")).unwrap(), "[package]\nname = \"demo\"\n");

    // The unpacked tree searches like the original.
    let (hits, _) = run(SearchSpec { text: "needle".into(), ..spec(&dest.display().to_string(), "*.rs") });
    assert_eq!(rels(&hits), set(&["src/lib.rs", "src/util/deep/inner.rs"]));
}

#[test]
fn search_by_comment() {
    use catamaran_lib::comments::set_comment;
    let s = tree("comment");
    set_comment(&s.0, "README.md", "Lees mij: Überblick").unwrap();
    set_comment(&s.0.join("src"), "lib.rs", "the library\nsecond line, needle inside").unwrap();
    set_comment(&s.0.join("src"), "util", "helpers with a needle").unwrap();
    let rels = |comment: &str, mask: &str, text: &str| -> Vec<String> {
        let spec = SearchSpec { root: s.root(), comment: comment.into(), mask: mask.into(), text: text.into(), ..Default::default() };
        let mut rels: Vec<String> = run(spec).0.into_iter().map(|h| h.rel.replace('\\', "/")).collect();
        rels.sort();
        rels
    };
    assert_eq!(rels("NEEDLE", "", ""), ["src/lib.rs", "src/util"]); // folders have comments too
    assert_eq!(rels("überblick", "", ""), ["README.md"]);
    assert_eq!(rels("needle", "*.rs", "fn needle"), ["src/lib.rs"]); // together with a mask and a text
    assert!(rels("nowhere", "", "").is_empty());
}

#[test]
fn finds_files_in_archives() {
    use std::sync::atomic::AtomicBool;
    let s = tree("archives");
    let cancel = AtomicBool::new(false);
    for name in ["src.zip", "src.7z"] {
        let sources = [s.0.join("src").display().to_string()];
        catamaran_lib::archive::pack_with(&sources, &s.0.join(name), &cancel).unwrap();
    }
    std::fs::write(s.0.join("broken.zip"), b"not a zip at all").unwrap();
    let rels = |spec: SearchSpec| -> (Vec<String>, SearchSummary) {
        let (hits, summary) = run(SearchSpec { archives: true, ..spec });
        let mut rels: Vec<String> = hits.iter().filter(|h| h.in_archive).map(|h| h.rel.replace('\\', "/")).collect();
        rels.sort();
        (rels, summary)
    };
    let (found, summary) = rels(spec(&s.root(), "lib.rs"));
    assert_eq!(found, ["src.7z/src/lib.rs", "src.zip/src/lib.rs"]);
    assert_eq!(summary.unreadable, 1, "the damaged archive");
    assert_eq!(rels(SearchSpec { text: "fn needle".into(), ..spec(&s.root(), "*.rs") }).0.iter().filter(|r| r.ends_with("lib.rs")).count(), 2);
    assert!(rels(SearchSpec { text: "not in any file".into(), ..spec(&s.root(), "") }).0.is_empty());
    assert!(rels(spec(&s.root(), "*.rs | src\\")).0.is_empty(), "folders left out count in archives too");
    assert!(rels(SearchSpec { depth: Some(0), ..spec(&s.root(), "lib.rs") }).0.is_empty());
    assert!(rels(SearchSpec { depth: Some(1), ..spec(&s.root(), "lib.rs") }).0.is_empty(), "one level: only what is at the archive's top");
    assert_eq!(rels(SearchSpec { depth: Some(2), ..spec(&s.root(), "lib.rs") }).0.len(), 2);
    let hour = 3_600_000;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    assert_eq!(rels(SearchSpec { newer_than: Some(now - hour), older_than: Some(now + hour), ..spec(&s.root(), "lib.rs") }).0.len(), 2, "dates are the same moment as on the disk");
    let (hits, _) = run(spec(&s.root(), "lib.rs"));
    assert!(hits.iter().all(|h| !h.in_archive), "only when asked");
}

#[test]
fn finds_by_attributes_and_duplicates() {
    use catamaran_lib::search::{Attributes, Same};
    let s = tree("same");
    let copy = s.0.join("src").join("copy.md");
    std::fs::copy(s.0.join("README.md"), &copy).unwrap();
    let mut p = std::fs::metadata(&copy).unwrap().permissions();
    p.set_readonly(true);
    std::fs::set_permissions(&copy, p).unwrap();
    let readonly = |on: bool| SearchSpec { attributes: Attributes { readonly: Some(on), ..Default::default() }, ..spec(&s.root(), "*.md") };
    let names = |spec: SearchSpec| -> Vec<String> { run(spec).0.into_iter().map(|h| h.rel.replace('\\', "/")).collect() };
    assert_eq!(names(readonly(true)), ["src/copy.md"]);
    assert_eq!(names(readonly(false)), ["README.md"]);
    let (hits, _) = run(SearchSpec { duplicates: Same { contents: true, ..Default::default() }, ..spec(&s.root(), "*.md") });
    assert_eq!(hits.iter().map(|h| h.group).collect::<Vec<_>>(), [Some(1), Some(1)]);
    let mut p = std::fs::metadata(&copy).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    p.set_readonly(false);
    std::fs::set_permissions(&copy, p).unwrap();
}
