//! Dragging (src/dragdrop.rs): the Shell's data object for real files, given to our drop target as
//! Windows would. Nothing is dragged on screen and the clipboard isn't touched.

#![cfg(windows)]

use catamaran_lib::dragdrop::{self, Answer, Drag};
use std::cell::RefCell;
use std::rc::Rc;
use windows::Win32::Foundation::POINTL;
use windows::Win32::System::Ole::{OleInitialize, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_MOVE, DROPEFFECT_NONE};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MK_SHIFT};

#[test]
fn files_of_several_folders_arrive_whole_and_a_move_is_never_told() {
    unsafe { OleInitialize(None) }.unwrap();
    let dir = std::env::temp_dir().join(format!("catamaran-drag-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("a.txt"), "a").unwrap();
    std::fs::write(dir.join("sub").join("ü.txt"), "b").unwrap();
    let paths: Vec<String> = ["a.txt", "sub\\ü.txt"].iter().map(|n| dir.join(n).to_string_lossy().into_owned()).collect();
    let data = dragdrop::data_for_tests(&paths).unwrap();
    let mut got = dragdrop::dropped_paths(&data);
    got.sort();
    assert_eq!(got, paths);

    let seen: Rc<RefCell<Vec<Drag>>> = Rc::default();
    let log = seen.clone();
    let answer = Answer::default();
    let page = answer.clone();
    let target = dragdrop::target(0, answer, move |d| {
        page.set(if d.shift { "move" } else { "copy" }); // what the page would answer
        log.borrow_mut().push(d);
    });
    let at = POINTL { x: 10, y: 20 };
    let all = DROPEFFECT_COPY | DROPEFFECT_MOVE;
    let step = |f: &dyn Fn(*mut DROPEFFECT)| {
        let mut effect = all;
        f(&mut effect);
        effect
    };
    unsafe {
        assert_eq!(step(&|e| target.DragEnter(&data, MK_LBUTTON, at, e).unwrap()), DROPEFFECT_COPY);
        assert_eq!(step(&|e| target.DragOver(MK_LBUTTON | MK_SHIFT, at, e).unwrap()), DROPEFFECT_MOVE);
        // A program that only allows copying.
        let mut only = DROPEFFECT_COPY;
        target.DragOver(MK_LBUTTON | MK_SHIFT, POINTL { x: 11, y: 20 }, &mut only).unwrap();
        assert_eq!(only, DROPEFFECT_NONE);
        assert_eq!(step(&|e| target.Drop(&data, MK_LBUTTON | MK_SHIFT, at, e).unwrap()), DROPEFFECT_NONE, "a move must not be told");
    }
    let seen = seen.borrow();
    assert_eq!(seen.iter().map(|d| d.kind).collect::<Vec<_>>(), ["enter", "over", "over", "drop"]);
    assert_eq!(seen[3].paths.len(), 2);
    assert!(seen[3].shift && seen[1].paths.is_empty() && !seen[2].r#move);
    std::fs::remove_dir_all(&dir).unwrap();
}
