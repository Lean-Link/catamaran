//! Runs the frontend's pure-JS unit tests (`tests/*.test.mjs` at the repo root, e.g. the path
//! bar breadcrumbs in `src/breadcrumb.js`) with Node's built-in test runner, so `cargo test`
//! covers them too. Needs `node` (18+) on PATH; without it the test says so and passes.

use std::path::Path;
use std::process::Command;

#[test]
fn frontend_unit_tests_pass() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("repo root");
    let tests: Vec<String> = std::fs::read_dir(repo.join("tests"))
        .expect("tests folder")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.to_string_lossy().ends_with(".test.mjs"))
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    assert!(!tests.is_empty(), "no tests/*.test.mjs found");

    let out = match Command::new("node").arg("--test").args(&tests).current_dir(repo).output() {
        Ok(out) => out,
        Err(err) => {
            eprintln!("skipped: node isn't available ({err}); run `npm test` where it is");
            return;
        }
    };
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "node --test failed:\n{text}");
    assert!(text.contains("fail 0"), "unexpected node --test output:\n{text}");
}
