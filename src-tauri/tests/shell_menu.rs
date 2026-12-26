//! The Shell context menu (src/shell_menu.rs) on real files: Windows builds the menus here
//! exactly as for a right-click, but nothing is shown or run.

#![cfg(windows)]

use catamaran_lib::shell_menu;
use std::path::PathBuf;

fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("catamaran-menu-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.txt"), "a").unwrap();
    std::fs::write(dir.join("b.txt"), "b").unwrap();
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    dir
}

fn verbs(entries: &[shell_menu::MenuEntry]) -> Vec<String> {
    entries.iter().filter_map(|e| e.verb.clone()).map(|v| v.to_ascii_lowercase()).collect()
}

#[test]
fn item_menus_have_the_explorer_commands() {
    let dir = folder("items");
    let d = dir.to_string_lossy().into_owned();
    let one = shell_menu::menu_entries(&d, &["a.txt".into()], false, &[]).unwrap();
    let v = verbs(&one);
    for verb in ["open", "cut", "copy", "delete", "rename", "properties"] {
        assert!(v.iter().any(|x| x == verb), "{verb} missing from {one:?}");
    }
    // Several items (of one folder) and a folder item get a menu too.
    let many = shell_menu::menu_entries(&d, &["a.txt".into(), "b.txt".into(), "sub".into()], false, &[]).unwrap();
    assert!(verbs(&many).iter().any(|x| x == "delete"));
    // Shift: the extended menu has at least what the normal one has.
    let ext = shell_menu::menu_entries(&d, &["a.txt".into()], true, &[]).unwrap();
    assert!(ext.len() >= one.len(), "extended {ext:?}\nnormal {one:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn background_menu_has_new_and_our_refresh() {
    let dir = folder("background");
    let entries = shell_menu::menu_entries(&dir.to_string_lossy(), &[], false, &[]).unwrap();
    assert_eq!(entries[0].label, "Refresh");
    assert!(entries.iter().any(|e| e.submenu), "no submenu (New) in {entries:?}");
    assert!(verbs(&entries).iter().any(|x| x == "properties"), "{entries:?}");
    // A drive root works too.
    assert!(!shell_menu::menu_entries("C:\\", &[], false, &[]).unwrap().is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_missing_file_is_an_error_not_a_crash() {
    let err = shell_menu::menu_entries("C:\\", &["no such file 9f3a.txt".into()], false, &[]).unwrap_err();
    assert!(!err.is_empty());
}

#[test]
fn our_own_items_come_after_the_first_group() {
    let dir = folder("own");
    let d = dir.to_string_lossy().into_owned();
    let entries = shell_menu::menu_entries(&d, &["a.txt".into()], false, &["view".into(), "pack".into()]).unwrap();
    let at = |label: &str| entries.iter().position(|e| e.label == label).unwrap_or_else(|| panic!("no {label} in {entries:?}"));
    assert!(at("View (Lister)") > 0, "{entries:?}");
    assert_eq!(at("Pack files…"), at("View (Lister)") + 1);
    assert!(at("Pack files…") < entries.len() - 1, "{entries:?}");
    let plain = shell_menu::menu_entries(&d, &["a.txt".into()], false, &[]).unwrap();
    assert!(!plain.iter().any(|e| e.label.contains("Lister")));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn items_of_several_folders_share_one_menu() {
    let dir = folder("mixed");
    std::fs::write(dir.join("sub").join("c.txt"), "c").unwrap();
    let path = |p: &str| dir.join(p).to_string_lossy().into_owned();
    let entries = shell_menu::menu_entries(&dir.to_string_lossy(), &[path("a.txt"), path("sub\\c.txt")], false, &[]).unwrap();
    let v = verbs(&entries);
    for verb in ["copy", "cut", "delete", "properties"] {
        assert!(v.iter().any(|x| x == verb), "{verb} missing from {entries:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
