import test from "node:test";
import assert from "node:assert/strict";
import { baseName, driveText, isUnixPath, joinPath, parentDir, resolvePath, samePath, sepOf, volumeRootOf } from "../src/paths.js";

// What main.js did before paths.js, word for word: Windows paths must give the same.
const old = {
  joinPath(dir, name) {
    const sep = dir.includes("\\") ? "\\" : "/";
    return dir.endsWith(sep) ? dir + name : dir + sep + name;
  },
  parentDir(path) {
    const trimmed = path.replace(/[\\/]+$/, "");
    const cut = trimmed.lastIndexOf("\\");
    const parent = cut === -1 ? trimmed : trimmed.slice(0, cut);
    return /^[a-z]:$/i.test(parent) ? `${parent}\\` : parent;
  },
  samePath(a, b) {
    const norm = (s) => (s ?? "").replace(/[\\/]+$/, "").toLowerCase();
    return norm(a) === norm(b);
  },
  resolvePath(base, arg, rootOf) {
    let path;
    if (/^[a-z]:/i.test(arg)) path = arg.length === 2 ? `${arg}\\` : arg;
    else if (arg.startsWith("\\\\")) path = arg;
    else if (/^[\\/]/.test(arg)) path = rootOf(base) + arg.slice(1);
    else path = old.joinPath(base, arg);
    const root = /^([a-z]:[\\/]|\\\\[^\\]+\\[^\\]+\\?)/i.exec(path)?.[1] ?? "";
    const out = [];
    for (const part of path.slice(root.length).split(/[\\/]+/)) {
      if (!part || part === ".") continue;
      if (part === "..") out.pop();
      else out.push(part);
    }
    const fixedRoot = root.replace(/\//g, "\\").replace(/^[a-z]:/, (d) => d.toUpperCase());
    return fixedRoot + out.join("\\") || base;
  },
};

const WINDOWS = ["C:\\", "C:\\Users", "C:\\Users\\me\\", "c:\\users\\ME", "D:\\a\\b\\c.txt", "C:", "\\\\server\\share", "\\\\server\\share\\dir\\", "\\\\Computer", "ftp://host/dir", "C:/mixed/slashes", "relative\\x"];
const driveRoot = (path) => (/^[a-z]:/i.test(path) ? `${path.slice(0, 2).toUpperCase()}\\` : "C:\\");

test("Windows paths: every helper gives what main.js gave before", () => {
  for (const path of WINDOWS) {
    assert.equal(parentDir(path), old.parentDir(path), `parentDir ${path}`);
    assert.equal(joinPath(path, "name.txt"), old.joinPath(path, "name.txt"), `joinPath ${path}`);
    for (const other of WINDOWS) assert.equal(samePath(path, other), old.samePath(path, other), `samePath ${path} / ${other}`);
  }
  const args = ["..", "..\\..", ".", "sub", "sub\\deeper\\..\\x", "\\Windows", "/Windows", "d:", "D:\\other\\.\\y", "e:/fwd/slash", "\\\\nas\\media\\films", "a/b", "..\\..\\..\\..", ""];
  for (const base of ["C:\\Users\\me", "C:\\", "D:\\a\\b", "\\\\server\\share\\dir"]) {
    for (const arg of args) assert.equal(resolvePath(base, arg, driveRoot), old.resolvePath(base, arg, driveRoot), `resolvePath ${base} + ${arg}`);
  }
  assert.equal(samePath(null, ""), true);
  assert.equal(samePath("C:\\A", "c:\\a\\"), true);
});

test("Unix paths are told from Windows ones", () => {
  for (const path of ["/", "/home/me", "/mnt/data/"]) assert.equal(isUnixPath(path), true, path);
  for (const path of ["C:\\", "C:/x", "\\\\server\\share", "relative", "", null, undefined]) assert.equal(isUnixPath(path), false, String(path));
  assert.equal(sepOf("/home/me"), "/");
  assert.equal(sepOf("C:\\Users"), "\\");
  assert.equal(sepOf("\\\\server\\share"), "\\");
});

test("Unix paths: the parent folder, up to the root and no further", () => {
  assert.equal(parentDir("/home/me/Pictures"), "/home/me");
  assert.equal(parentDir("/home/me/"), "/home");
  assert.equal(parentDir("/home"), "/");
  assert.equal(parentDir("/"), "/");
  assert.equal(parentDir("///"), "/");
  assert.equal(parentDir("/a b/c\\d"), "/a b", "a backslash is a plain character in a Unix name");
});

test("Unix paths: joined with a forward slash", () => {
  assert.equal(joinPath("/home/me", "x.txt"), "/home/me/x.txt");
  assert.equal(joinPath("/", "etc"), "/etc");
  assert.equal(joinPath("/home/me/", "x"), "/home/me/x");
});

test("Unix paths keep their case; a trailing slash doesn't matter", () => {
  assert.equal(samePath("/home/me", "/home/me/"), true);
  assert.equal(samePath("/home/Me", "/home/me"), false);
  assert.equal(samePath("/", "/"), true);
  assert.equal(samePath("/", "//"), true);
  assert.equal(samePath("/home", "C:\\home"), false);
  assert.equal(samePath("/home", null), false);
});

test("Unix paths: cd resolves absolute, relative, . and ..", () => {
  const never = () => { throw new Error("no drive root on Unix"); };
  assert.equal(resolvePath("/home/me", "Pictures", never), "/home/me/Pictures");
  assert.equal(resolvePath("/home/me", "..", never), "/home");
  assert.equal(resolvePath("/home/me", "../..", never), "/");
  assert.equal(resolvePath("/home/me", "../../../..", never), "/");
  assert.equal(resolvePath("/home/me", "/etc/./ssh/../hosts", never), "/etc/hosts");
  assert.equal(resolvePath("/home/me", "./a//b/", never), "/home/me/a/b");
  assert.equal(resolvePath("/", "tmp", never), "/tmp");
  assert.equal(resolvePath("/home/me", "", never), "/home/me");
  assert.equal(resolvePath("/home/me", ".", never), "/home/me");
});

test("the last name of a path", () => {
  assert.equal(baseName("C:\\Users\\me\\file.txt"), "file.txt");
  assert.equal(baseName("/home/me/file.txt"), "file.txt");
  assert.equal(baseName("/home/me/"), "me");
  assert.equal(baseName("C:\\dir\\"), "dir");
});

test("the root a path lies on: the drive on Windows, the nearest mount point on Unix", () => {
  const drives = ["C:\\", "D:\\"];
  // As main.js did: the first drive the path begins with, whatever the case.
  const before = (path) => drives.find((d) => path.toUpperCase().startsWith(d.toUpperCase()));
  for (const path of ["C:\\Users\\me", "c:\\x", "D:\\", "E:\\none", "\\\\server\\share"]) assert.equal(volumeRootOf(path, drives), before(path), path);
  const mounts = ["/", "/home", "/media/me/USB STICK", "/mnt/films"];
  assert.equal(volumeRootOf("/home/me/Pictures", mounts), "/home");
  assert.equal(volumeRootOf("/home", mounts), "/home");
  assert.equal(volumeRootOf("/homework", mounts), "/", "a name that only begins the same isn't inside");
  assert.equal(volumeRootOf("/media/me/USB STICK/a", mounts), "/media/me/USB STICK");
  assert.equal(volumeRootOf("/etc", mounts), "/");
  assert.equal(volumeRootOf("/etc", []), undefined);
});

test("what the drive list calls a root", () => {
  assert.equal(driveText("C:\\"), "[-c-]");
  assert.equal(driveText("d:\\", "Data"), "[-d-]");
  assert.equal(driveText("\\\\server\\share\\"), "\\\\server\\share", "as main.js wrote it before");
  assert.equal(driveText("/"), "[-/-]");
  assert.equal(driveText("/media/me/USB STICK", "USB STICK"), "[-USB STICK-]");
  assert.equal(driveText("/mnt/films"), "[-films-]");
});
