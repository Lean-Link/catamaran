// Path bar breadcrumbs (src/breadcrumb.js). Run: `npm.cmd test` (node --test), also run by
// `cargo test` through src-tauri/tests/frontend_js.rs.
import { test } from "node:test";
import assert from "node:assert/strict";
import { pathRoot, pathSegments, segmentTarget, maskSuffix } from "../src/breadcrumb.js";

const labels = (path) => pathSegments(path).map((s) => s.label);
const targets = (path) => pathSegments(path).map((s) => s.path);

test("drive root is one part", () => {
  assert.deepEqual(pathSegments("C:\\"), [{ label: "C:\\", path: "C:\\" }]);
  assert.deepEqual(pathSegments("c:\\"), [{ label: "c:\\", path: "c:\\" }]);
  assert.deepEqual(pathSegments("C:"), [{ label: "C:\\", path: "C:\\" }]);
  assert.equal(pathRoot("D:\\Media"), "D:\\");
});

test("nested folders: one part per folder, each opening its own folder", () => {
  const path = "C:\\Users\\Ann\\AppData\\Local\\Temp";
  assert.deepEqual(labels(path), ["C:\\", "Users", "Ann", "AppData", "Local", "Temp"]);
  assert.deepEqual(targets(path), [
    "C:\\",
    "C:\\Users",
    "C:\\Users\\Ann",
    "C:\\Users\\Ann\\AppData",
    "C:\\Users\\Ann\\AppData\\Local",
    "C:\\Users\\Ann\\AppData\\Local\\Temp",
  ]);
});

test("rebuilding the last part gives the path back", () => {
  for (const path of ["C:\\a", "C:\\Program Files (x86)\\Common Files", "\\\\srv\\share\\x\\y", "\\\\srv\\share\\x\\"]) {
    const parts = pathSegments(path);
    assert.equal(parts[parts.length - 1].path, path.replace(/\\$/, ""));
  }
  // A root alone comes back with its separator, which is how list_dir wants it.
  for (const path of ["C:\\", "C:", "\\\\srv\\share", "\\\\srv\\share\\"]) {
    const parts = pathSegments(path);
    assert.equal(parts.length, 1);
    assert.equal(parts[0].path, pathRoot(path));
    assert.ok(parts[0].path.endsWith("\\"));
  }
});

test("trailing and doubled separators and forward slashes are ignored", () => {
  assert.deepEqual(targets("C:\\Users\\"), ["C:\\", "C:\\Users"]);
  assert.deepEqual(targets("C:\\Users\\\\Ann"), ["C:\\", "C:\\Users", "C:\\Users\\Ann"]);
  assert.deepEqual(targets("C:/Users/Ann"), ["C:\\", "C:\\Users", "C:\\Users\\Ann"]);
});

test("names with spaces, dots and brackets stay whole", () => {
  const path = "C:\\Program Files (x86)\\My App 2.0\\[old] data";
  assert.deepEqual(labels(path), ["C:\\", "Program Files (x86)", "My App 2.0", "[old] data"]);
  assert.equal(segmentTarget(path, 2), "C:\\Program Files (x86)\\My App 2.0");
  assert.deepEqual(labels("C:\\ lead and trail \\x"), ["C:\\", " lead and trail ", "x"]);
});

test("UNC: server and share form the root part", () => {
  const path = "\\\\server\\share\\folder\\sub dir";
  assert.equal(pathRoot(path), "\\\\server\\share\\");
  assert.deepEqual(labels(path), ["\\\\server\\share\\", "folder", "sub dir"]);
  assert.deepEqual(targets(path), [
    "\\\\server\\share\\",
    "\\\\server\\share\\folder",
    "\\\\server\\share\\folder\\sub dir",
  ]);
  assert.deepEqual(targets("\\\\server\\share"), ["\\\\server\\share\\"]);
  assert.deepEqual(targets("\\\\server\\share\\"), ["\\\\server\\share\\"]);
});

test("long-path prefixes keep their root", () => {
  assert.deepEqual(targets("\\\\?\\C:\\very\\deep"), ["\\\\?\\C:\\", "\\\\?\\C:\\very", "\\\\?\\C:\\very\\deep"]);
  assert.deepEqual(labels("\\\\?\\UNC\\srv\\share\\x"), ["\\\\?\\UNC\\srv\\share\\", "x"]);
});

test("a long path gives every part, nothing dropped", () => {
  const names = Array.from({ length: 40 }, (_, i) => `level ${i}`);
  const path = `C:\\${names.join("\\")}`;
  const parts = pathSegments(path);
  assert.equal(parts.length, 41);
  assert.equal(parts[40].path, path);
  assert.equal(parts[20].path, `C:\\${names.slice(0, 20).join("\\")}`);
});

test("zip paths are parts like folders", () => {
  assert.deepEqual(targets("C:\\x\\a.zip\\docs"), ["C:\\", "C:\\x", "C:\\x\\a.zip", "C:\\x\\a.zip\\docs"]);
});

test("non-Windows and relative paths", () => {
  assert.deepEqual(targets("/home/me"), ["/", "/home", "/home/me"]);
  assert.deepEqual(targets("a\\b"), ["a", "a\\b"]);
  assert.deepEqual(pathSegments(""), []);
  assert.deepEqual(pathSegments(null), []);
  assert.equal(segmentTarget("C:\\a", 5), null);
});

test("mask suffix: no doubled separator after a root", () => {
  assert.equal(maskSuffix("C:\\", "*.*"), "*.*");
  assert.equal(maskSuffix("C:\\Users", "*.*"), "\\*.*");
  assert.equal(maskSuffix("\\\\srv\\share", "*.txt"), "*.txt");
  assert.equal(maskSuffix("\\\\srv\\share\\x", "*.txt"), "\\*.txt");
  assert.equal(maskSuffix("/home", "*"), "/*");
  assert.equal(maskSuffix("C:\\x", ""), "");
});
