//! Integration tests for batch F5 / F6 / F8 (src/file_ops.rs) on real temporary folders:
//! several marked items at once, and every answer to the "file already exists" question.
//!
//! `transfer_with` runs exactly the steps of the `transfer` command; here the clash question is
//! answered from a list instead of by the user, and every question asked is recorded.

use catamaran_lib::file_ops::{delete_with, transfer_with, Answer, Conflict, ErrorKind, Mode, OpError, Overwrite, Summary};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// A fresh folder with `src` and `dst` inside, removed again when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("catamaran-batch-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::create_dir_all(dir.join("dst")).unwrap();
        Self(dir)
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.path(rel)).unwrap()
    }

    fn exists(&self, rel: &str) -> bool {
        self.path(rel).exists()
    }

    /// Full paths of `names` inside `src`, as the panel sends its marked items.
    fn sources(&self, names: &[&str]) -> Vec<String> {
        names.iter().map(|n| self.path(&format!("src/{n}")).display().to_string()).collect()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Runs a batch copy or move into `dst`, answering clash questions from `answers` in order.
/// Returns the result and every clash that was asked about.
fn batch(
    s: &Scratch,
    names: &[&str],
    mode: Mode,
    overwrite: Overwrite,
    answers: Vec<Answer>,
) -> (Result<Summary, OpError>, Vec<Conflict>) {
    let cancel = AtomicBool::new(false);
    let mut asked = Vec::new();
    let mut answers = answers.into_iter();
    let mut ask = |c: &Conflict| {
        asked.push(c.clone());
        answers.next().unwrap_or_else(|| panic!("unexpected question about {}", c.target))
    };
    let result = transfer_with(&s.sources(names), &s.path("dst"), mode, overwrite, None, &cancel, &mut ask);
    (result, asked)
}

fn asked_names(asked: &[Conflict]) -> Vec<String> {
    asked
        .iter()
        .map(|c| Path::new(&c.target).file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn copies_several_files_and_a_folder_at_once() {
    let s = Scratch::new("copy-many");
    s.write("src/a.pdf", "aa");
    s.write("src/b.pdf", "bbb");
    s.write("src/c.txt", "c");
    s.write("src/docs/inner/deep.md", "deep");
    s.write("src/unmarked.txt", "stay");

    let (result, asked) = batch(&s, &["a.pdf", "b.pdf", "c.txt", "docs"], Mode::Copy, Overwrite::Ask, vec![]);
    let sum = result.unwrap();

    assert!(asked.is_empty(), "nothing existed, so nothing is asked");
    assert_eq!((sum.files, sum.dirs, sum.bytes, sum.skipped), (4, 2, 10, 0));
    assert!(sum.errors.is_empty(), "{:?}", sum.errors);
    assert_eq!(s.read("dst/a.pdf"), "aa");
    assert_eq!(s.read("dst/b.pdf"), "bbb");
    assert_eq!(s.read("dst/c.txt"), "c");
    assert_eq!(s.read("dst/docs/inner/deep.md"), "deep");
    assert!(!s.exists("dst/unmarked.txt"), "only the marked items are copied");
    for name in ["a.pdf", "b.pdf", "c.txt", "docs/inner/deep.md"] {
        assert!(s.exists(&format!("src/{name}")), "copy keeps {name}");
    }
}

#[test]
fn moves_several_files_and_a_folder_at_once() {
    let s = Scratch::new("move-many");
    s.write("src/one.txt", "1");
    s.write("src/two.txt", "22");
    s.write("src/folder/x.bin", "xyz");
    s.write("src/left-alone.txt", "keep");

    let (result, asked) = batch(&s, &["one.txt", "two.txt", "folder"], Mode::Move, Overwrite::Ask, vec![]);
    let sum = result.unwrap();

    assert!(asked.is_empty());
    assert!(sum.errors.is_empty(), "{:?}", sum.errors);
    assert_eq!((sum.files, sum.dirs), (2, 1), "a folder on the same drive moves in one step");
    assert_eq!(s.read("dst/one.txt"), "1");
    assert_eq!(s.read("dst/two.txt"), "22");
    assert_eq!(s.read("dst/folder/x.bin"), "xyz");
    assert!(!s.exists("src/one.txt") && !s.exists("src/two.txt") && !s.exists("src/folder"));
    assert_eq!(s.read("src/left-alone.txt"), "keep");
}

/// Three marked files, two of which already exist in the target.
fn with_two_clashes(tag: &str) -> Scratch {
    let s = Scratch::new(tag);
    for n in ["a", "b", "c"] {
        s.write(&format!("src/{n}.txt"), &format!("new {n}"));
    }
    s.write("dst/a.txt", "old a");
    s.write("dst/c.txt", "old c");
    s
}

const ABC: &[&str] = &["a.txt", "b.txt", "c.txt"];

#[test]
fn skip_keeps_the_existing_file_and_copies_the_rest() {
    let s = with_two_clashes("skip");
    let (result, asked) = batch(&s, ABC, Mode::Copy, Overwrite::Ask, vec![Answer::Skip, Answer::Skip]);
    let sum = result.unwrap();

    assert_eq!(asked_names(&asked), ["a.txt", "c.txt"], "asked once per clash, in order");
    assert_eq!(asked[0].target_size, 5); // "old a"
    assert_eq!(asked[0].source_size, 5); // "new a"
    assert!(asked[0].source.ends_with("a.txt"));
    assert_eq!((sum.files, sum.skipped), (1, 2));
    assert_eq!(s.read("dst/a.txt"), "old a");
    assert_eq!(s.read("dst/b.txt"), "new b");
    assert_eq!(s.read("dst/c.txt"), "old c");
}

#[test]
fn overwrite_replaces_only_the_file_it_answers() {
    let s = with_two_clashes("overwrite");
    let (result, asked) = batch(&s, ABC, Mode::Copy, Overwrite::Ask, vec![Answer::Overwrite, Answer::Skip]);
    let sum = result.unwrap();

    assert_eq!(asked.len(), 2);
    assert_eq!((sum.files, sum.skipped), (2, 1));
    assert_eq!(s.read("dst/a.txt"), "new a");
    assert_eq!(s.read("dst/b.txt"), "new b");
    assert_eq!(s.read("dst/c.txt"), "old c");
}

#[test]
fn overwrite_all_asks_once_and_replaces_every_clash() {
    let s = with_two_clashes("overwrite-all");
    let (result, asked) = batch(&s, ABC, Mode::Copy, Overwrite::Ask, vec![Answer::OverwriteAll]);
    let sum = result.unwrap();

    assert_eq!(asked.len(), 1);
    assert_eq!((sum.files, sum.skipped), (3, 0));
    for n in ["a", "b", "c"] {
        assert_eq!(s.read(&format!("dst/{n}.txt")), format!("new {n}"));
    }
}

#[test]
fn skip_all_asks_once_and_keeps_every_existing_file() {
    let s = with_two_clashes("skip-all");
    let (result, asked) = batch(&s, ABC, Mode::Copy, Overwrite::Ask, vec![Answer::SkipAll]);
    let sum = result.unwrap();

    assert_eq!(asked.len(), 1);
    assert_eq!((sum.files, sum.skipped), (1, 2));
    assert_eq!(s.read("dst/a.txt"), "old a");
    assert_eq!(s.read("dst/c.txt"), "old c");
}

#[test]
fn rename_writes_the_new_file_beside_the_old_one() {
    let s = with_two_clashes("rename");
    let answers = vec![Answer::Rename { name: "a (2).txt".into() }, Answer::Skip];
    let (result, _) = batch(&s, ABC, Mode::Copy, Overwrite::Ask, answers);
    let sum = result.unwrap();

    assert_eq!((sum.files, sum.skipped), (2, 1));
    assert_eq!(s.read("dst/a.txt"), "old a");
    assert_eq!(s.read("dst/a (2).txt"), "new a");
}

#[test]
fn cancel_stops_the_batch_at_the_question() {
    let s = with_two_clashes("cancel");
    let (result, asked) = batch(&s, ABC, Mode::Move, Overwrite::Ask, vec![Answer::Cancel]);
    let sum = result.unwrap();

    assert!(sum.cancelled);
    assert_eq!(asked.len(), 1);
    assert_eq!(sum.files, 0, "a.txt was the first item; nothing after it moves");
    for n in ["a", "b", "c"] {
        assert!(s.exists(&format!("src/{n}.txt")), "{n}.txt stays in the source");
    }
    assert_eq!(s.read("dst/a.txt"), "old a");
}

#[test]
fn move_with_skip_leaves_skipped_files_in_the_source() {
    let s = with_two_clashes("move-skip");
    let (result, _) = batch(&s, ABC, Mode::Move, Overwrite::Ask, vec![Answer::Overwrite, Answer::Skip]);
    let sum = result.unwrap();

    assert_eq!((sum.files, sum.skipped), (2, 1));
    assert!(!s.exists("src/a.txt") && !s.exists("src/b.txt"), "moved items leave the source");
    assert_eq!(s.read("src/c.txt"), "new c", "the skipped file is not lost");
    assert_eq!(s.read("dst/a.txt"), "new a");
    assert_eq!(s.read("dst/c.txt"), "old c");
}

#[test]
fn without_the_question_the_policy_decides() {
    // Options > Misc with the overwrite confirmation off sends Replace; Skip is also accepted.
    let s = with_two_clashes("policy");
    let (result, asked) = batch(&s, ABC, Mode::Copy, Overwrite::Skip, vec![]);
    assert_eq!((asked.len(), result.unwrap().skipped), (0, 2));
    assert_eq!(s.read("dst/a.txt"), "old a");

    let (result, asked) = batch(&s, ABC, Mode::Copy, Overwrite::Replace, vec![]);
    assert_eq!((asked.len(), result.unwrap().files), (0, 3));
    assert_eq!(s.read("dst/a.txt"), "new a");
}

#[test]
fn clashes_inside_a_copied_folder_are_asked_too() {
    let s = Scratch::new("folder-clash");
    s.write("src/proj/keep.txt", "new keep");
    s.write("src/proj/add.txt", "add");
    s.write("dst/proj/keep.txt", "old keep");

    let (result, asked) = batch(&s, &["proj"], Mode::Copy, Overwrite::Ask, vec![Answer::Skip]);
    let sum = result.unwrap();

    assert_eq!(asked_names(&asked), ["keep.txt"]);
    assert_eq!((sum.files, sum.skipped), (1, 1));
    assert_eq!(s.read("dst/proj/keep.txt"), "old keep");
    assert_eq!(s.read("dst/proj/add.txt"), "add");
}

#[test]
fn the_batch_refuses_its_own_folder_as_target() {
    let s = Scratch::new("same-folder");
    s.write("src/a.txt", "a");
    let cancel = AtomicBool::new(false);
    let err = transfer_with(&s.sources(&["a.txt"]), &s.path("src"), Mode::Copy, Overwrite::Ask, None, &cancel, &mut |_| {
        Answer::Cancel
    })
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::SameFolder);
}

#[test]
fn deletes_several_items_at_once() {
    let s = Scratch::new("delete-many");
    s.write("src/a.txt", "a");
    s.write("src/b.txt", "b");
    s.write("src/tree/sub/c.txt", "c");
    s.write("src/survivor.txt", "s");
    let cancel = AtomicBool::new(false);

    let sum = delete_with(&s.sources(&["a.txt", "b.txt", "tree"]), false, &cancel);

    assert!(sum.errors.is_empty(), "{:?}", sum.errors);
    assert_eq!((sum.files, sum.dirs), (3, 2));
    assert!(!s.exists("src/a.txt") && !s.exists("src/b.txt") && !s.exists("src/tree"));
    assert_eq!(s.read("src/survivor.txt"), "s");
}

/// Comments (`descript.ion`) follow copied and moved items, as the `transfer` command does with
/// `comments_follow`: under a name given in the clash question too, and not for skipped items.
#[test]
fn comments_follow_copied_moved_and_renamed_items() {
    use catamaran_lib::comments::{set_comment, Descript};
    use catamaran_lib::file_ops::{comments_follow, transfer_items, Job, Progress};

    let s = Scratch::new("comments");
    for (name, text) in [("a.txt", "A"), ("b.txt", "B"), ("c.txt", "C")] {
        s.write(&format!("src/{name}"), text);
        set_comment(&s.path("src"), name, &format!("about {name}")).unwrap();
    }
    s.write("dst/b.txt", "old b");
    s.write("dst/c.txt", "old c");
    set_comment(&s.path("dst"), "c.txt", "the old c").unwrap();

    // Copy all three: b clashes → renamed "b (2).txt", c clashes → skipped.
    let cancel = AtomicBool::new(false);
    let mut report = |_: &Progress| {};
    let mut answers = vec![Answer::Rename { name: "b (2).txt".into() }, Answer::Skip].into_iter();
    let mut ask = |_: &Conflict| answers.next().unwrap();
    let sources = s.sources(&["a.txt", "b.txt", "c.txt"]);
    let mut job = Job::new(Overwrite::Ask, &cancel, &mut report, &mut ask);
    transfer_items(&sources, &s.path("dst"), Mode::Copy, None, &mut job).unwrap();
    comments_follow(&sources, &s.path("dst"), Mode::Copy, None, &mut job);
    assert!(job.summary.errors.is_empty(), "{:?}", job.summary.errors);
    let dst = Descript::read(&s.path("dst")).unwrap();
    assert_eq!(dst.get("a.txt"), Some("about a.txt"));
    assert_eq!(dst.get("b (2).txt"), Some("about b.txt"));
    assert_eq!(dst.get("b.txt"), None);
    assert_eq!(dst.get("c.txt"), Some("the old c"), "skipped: the target keeps its comment");
    assert_eq!(Descript::read(&s.path("src")).unwrap().entries().len(), 3, "copying leaves the source's");

    // Move a under a new name ("move as"): the comment leaves src.
    let mut never = |_: &Conflict| Answer::Cancel;
    let sources = s.sources(&["a.txt"]);
    let mut job = Job::new(Overwrite::Ask, &cancel, &mut report, &mut never);
    transfer_items(&sources, &s.path("dst"), Mode::Move, Some("moved.txt"), &mut job).unwrap();
    comments_follow(&sources, &s.path("dst"), Mode::Move, Some("moved.txt"), &mut job);
    assert_eq!(Descript::read(&s.path("dst")).unwrap().get("moved.txt"), Some("about a.txt"));
    assert_eq!(Descript::read(&s.path("src")).unwrap().get("a.txt"), None);
    assert!(!s.exists("src/descript.ion.part"));
}
