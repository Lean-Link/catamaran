//! F3 on pictures (src/viewer.rs, src/system.rs): image files are recognised by extension and
//! signature before any text is read, routed straight to image mode, and served from a granted
//! URL on a worker thread, never through a command on the main thread.
//!
//! The freeze these guard against: F3 on a .jpg hung Catamaran, because the viewer window was
//! built from a synchronous command (which Tauri runs on the main thread, where building a
//! window waits for the event loop it blocks).

use catamaran_lib::viewer::{self, ImageGrants, SNIFF};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("catamaran-image-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A real 1×1 PNG (the smallest valid one).
const PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00,
    0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00,
    0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF,
    0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

#[test]
fn files_on_disk_route_by_extension_and_signature() {
    let dir = temp_dir("route");
    let files: [(&str, &[u8], &str, Option<&str>); 10] = [
        ("dot.png", PNG_1X1, "image", Some("image/png")),
        ("photo.JPG", &[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10, b'J', b'F', b'I', b'F'], "image", Some("image/jpeg")),
        ("photo.jpeg", &[0xFF, 0xD8, 0xFF, 0xDB, 0, 0x43], "image", Some("image/jpeg")),
        ("anim.gif", b"GIF89a\x01\0\x01\0\x80\0\0", "image", Some("image/gif")),
        ("pic.webp", b"RIFF\x1a\0\0\0WEBPVP8L\x0d\0\0\0", "image", Some("image/webp")),
        ("old.bmp", b"BM\x3a\0\0\0\0\0\0\0\x36\0\0\0", "image", Some("image/bmp")),
        ("logo.svg", b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"8\"/>", "image", Some("image/svg+xml")),
        ("readme.txt", b"just text\r\n", "text", None),
        ("broken.png", b"not really a png", "binary", None),
        ("program.exe", b"MZ\x90\0\x03\0\0\0", "binary", None),
    ];
    for (name, bytes, kind, mime) in files {
        let path = dir.join(name);
        fs::write(&path, bytes).unwrap();
        let v = viewer::route_path(path.to_str().unwrap()).unwrap();
        assert_eq!((v.kind, v.mime), (kind, mime), "{name}");
        assert_eq!(v.size, bytes.len() as u64, "{name}");
    }
    assert!(viewer::route_path(dir.to_str().unwrap()).is_err(), "a folder isn't viewable");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_large_image_routes_instantly_from_its_head() {
    // 64 MB picture: routing must not read it (only the first SNIFF bytes).
    let dir = temp_dir("large");
    let path = dir.join("huge.png");
    let mut bytes = PNG_1X1.to_vec();
    bytes.resize(64 * 1024 * 1024, 0);
    fs::write(&path, &bytes).unwrap();
    drop(bytes);

    let started = Instant::now();
    let v = viewer::route_path(path.to_str().unwrap()).unwrap();
    let took = started.elapsed();
    assert_eq!(v.kind, "image");
    assert_eq!(v.size, 64 * 1024 * 1024);
    // Reading 64 MB would take far longer than reading 8 KB; generous for a slow disk.
    assert!(took < Duration::from_millis(500), "routing took {took:?}");
    assert!(SNIFF <= 8 * 1024);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn view_commands_run_off_the_calling_thread() {
    // The commands the viewer calls are async and do their file work on the blocking pool, so
    // the thread that awaits them (in the app, the event loop's IPC) never reads a file itself.
    let dir = temp_dir("async");
    let path = dir.join("dot.png");
    fs::write(&path, PNG_1X1).unwrap();
    let p = path.to_str().unwrap().to_string();

    let opened = tauri::async_runtime::block_on(viewer::view_open(p.clone())).unwrap();
    assert_eq!((opened.kind, opened.mime), ("image", Some("image/png")));

    let text = dir.join("a.txt");
    fs::write(&text, "hello").unwrap();
    let opened = tauri::async_runtime::block_on(viewer::view_open(text.to_str().unwrap().into())).unwrap();
    assert_eq!(opened.kind, "text");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn granted_image_is_served_with_its_type() {
    let dir = temp_dir("serve");
    let path = dir.join("dot.png");
    fs::write(&path, PNG_1X1).unwrap();
    let grants = ImageGrants::default();
    let token = grants.grant(path.to_str().unwrap(), "image/png");

    let response = viewer::serve_image(&grants, &format!("/{token}"));
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["Content-Type"], "image/png");
    assert_eq!(response.body().as_slice(), PNG_1X1);

    // Gone from disk after the grant: 404, no panic.
    fs::remove_file(&path).unwrap();
    assert_eq!(viewer::serve_image(&grants, &format!("/{token}")).status(), 404);
    // Unknown token: 404 (only granted files are reachable).
    assert_eq!(viewer::serve_image(&grants, "/../../Windows/win.ini").status(), 404);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn viewer_window_command_is_async() {
    // Regression guard for the F3 freeze: a synchronous #[tauri::command] runs on the main
    // thread, and building a window there deadlocks on Windows. The window command must stay
    // async, and no command may hand a whole image to the page.
    let system = include_str!("../src/system.rs").replace('\r', ""); // CRLF checkouts
    assert!(system.contains("#[tauri::command]\npub async fn open_viewer_window("), "open_viewer_window must be async");
    let lib = include_str!("../src/lib.rs");
    assert!(lib.contains("viewer::view_image_url"));
    assert!(!lib.contains("viewer::view_image,"), "images load by URL, not as a command payload");
    assert!(lib.contains("register_asynchronous_uri_scheme_protocol(viewer::IMAGE_SCHEME"));
    let viewer_js = include_str!("../../src/viewer.js");
    assert!(viewer_js.contains("call(\"view_image_url\""));
    assert!(!viewer_js.contains("btoa("), "no base64 image payloads");
}
