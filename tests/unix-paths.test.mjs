// The window's modules on Unix paths (`/home/me/a.txt`), for the builds on Linux and macOS:
// `/` alone separates folders, the case of a name counts, and the root is `/`.
// What the same modules do with Windows paths is in their own test files, unchanged.
import { test } from "node:test";
import assert from "node:assert/strict";
import { isWithin, lastName, lastSep, pathKey, splitLast } from "../src/paths.js";
import { commentKey, foldersOf, folderComments } from "../src/comments.js";
import { dropPlan, sharedFolder } from "../src/dragdrop.js";
import { clash, transferPaths } from "../src/lanes.js";
import { sameFolder, staysPut } from "../src/tabs.js";
import { visit, mostUsed } from "../src/frequent.js";
import { folderMatches } from "../src/masks.js";
import { parentOf, planTree } from "../src/plan-text.js";
import { sections } from "../src/printing.js";
import { kidsFrom } from "../src/tree.js";
import { driveName } from "../src/drivebar.js";

test("a path's last name and folder, for both kinds of path", () => {
  assert.equal(lastName("/home/me/a.txt"), "a.txt");
  assert.equal(lastName("/home/me/dir/"), "dir/");
  assert.equal(lastName("/a.txt"), "a.txt");
  assert.equal(lastName("/home/me/odd\\name.txt"), "odd\\name.txt", "a backslash is part of a Unix name");
  assert.equal(lastName("C:\\Users\\me\\a.txt"), "a.txt");
  assert.equal(lastSep("/"), -1);
  assert.deepEqual(splitLast("/home/me/a.txt"), ["/home/me", "a.txt"]);
  assert.deepEqual(splitLast("/a.txt"), ["/", "a.txt"]);
  assert.deepEqual(splitLast("C:\\a.txt"), ["C:\\", "a.txt"]);
  assert.deepEqual(splitLast("C:\\Users\\me\\a.txt"), ["C:\\Users\\me", "a.txt"]);
  assert.deepEqual(splitLast("\\\\server\\share\\a.txt"), ["\\\\server\\share", "a.txt"]);
});

test("folders are compared with their case on Unix, without it on Windows", () => {
  assert.equal(pathKey("/Home/Me/"), "/Home/Me");
  assert.equal(pathKey("/"), "");
  assert.equal(pathKey("C:\\Users\\"), "c:\\users");
  assert.ok(isWithin("/home/me/x", "/home/me") && isWithin("/home/me", "/home/me/") && isWithin("/etc", "/"));
  assert.ok(!isWithin("/home/meadow", "/home/me") && !isWithin("/home/Me/x", "/home/me"));
  assert.ok(isWithin("C:\\Users\\ME\\x", "c:\\users\\me") && !isWithin("C:\\Users2", "C:\\Users"));
});

test("comments: the folder and the name of a Unix path", () => {
  assert.deepEqual(commentKey("/home/Me/Readme.TXT"), ["/home/Me", "readme.txt"]);
  assert.deepEqual(commentKey("/Readme"), ["", "readme"]);
  assert.deepEqual(foldersOf(["/home/me/a", "/home/me/b", "/home/Me/c", "/top"]), ["/home/me", "/home/Me", "/"]);
  const map = folderComments([["/home/Me/", [["A.txt", "first"]]], ["/", [["top", "root"]]]]);
  assert.equal(map.get(commentKey("/home/Me/a.TXT")[0]).get("a.txt"), "first");
  assert.equal(map.get(commentKey("/top")[0]).get("top"), "root");
  assert.equal(map.get(commentKey("/home/me/a.txt")[0]), undefined, "another folder: its case differs");
});

test("drag and drop: a folder can't go into itself, files stay where they are", () => {
  const plan = (sources, dest, more = {}) => dropPlan({ sources, dest, ...more });
  assert.equal(plan(["/home/me/dir"], "/home/me/dir/sub").effect, "none");
  assert.equal(plan(["/home/me/dir"], "/home/me/dir").effect, "none");
  assert.deepEqual(plan(["/home/me/a.txt"], "/home/me/dir"), { effect: "copy", sources: ["/home/me/a.txt"] });
  assert.equal(plan(["/home/me/a.txt"], "/home/me").effect, "none", "it is there already");
  assert.equal(plan(["/home/me/a.txt"], "/home/Me").effect, "copy", "a folder of another case is another folder");
  assert.deepEqual(plan(["/home/me/dir2"], "/home/me/dir", { shift: true }), { effect: "move", sources: ["/home/me/dir2"] });
  assert.equal(sharedFolder(["/home/me/a.txt", "/home/me/b.txt"]), "/home/me");
  assert.equal(sharedFolder(["/home/me/a.txt", "/home/you/b.txt"]), "/home");
  assert.equal(sharedFolder(["/a.txt", "/home/b.txt"]), "/");
});

test("operations side by side: which paths a transfer touches, and when two clash", () => {
  assert.deepEqual(transferPaths(["/home/me/a.txt"], "/mnt/usb/"), ["/home/me/a.txt", "/mnt/usb/a.txt"]);
  assert.deepEqual(transferPaths(["/home/me/a.txt"], "/mnt/usb", "b.txt"), ["/home/me/a.txt", "/mnt/usb/b.txt"]);
  assert.ok(clash(["/home/me/dir"], ["/home/me/dir/x.txt"]));
  assert.ok(clash(["/home/me/dir/x.txt"], ["/home/me"]));
  assert.ok(!clash(["/home/me/dir"], ["/home/me/dir2"]));
  assert.ok(!clash(["/home/me/dir"], ["/home/me/DIR/x.txt"]), "another folder on Unix");
  assert.ok(clash(["C:\\a\\Dir"], ["c:\\a\\dir\\x.txt"]), "the same folder on Windows");
});

test("tabs and frequent folders tell Unix folders apart by their case", () => {
  assert.ok(sameFolder("/home/me/", "/home/me") && !sameFolder("/home/me", "/home/Me"));
  assert.ok(staysPut({ locked: "yes", root: "/home/me" }, "/home/me/dir"));
  assert.ok(!staysPut({ locked: "yes", root: "/home/me" }, "/home/me/"));
  const list = [];
  visit(list, "/home/me/", 1000);
  visit(list, "/home/me", 2000);
  visit(list, "/home/Me", 3000);
  assert.equal(list.length, 2, "the first two are one folder, the third is another");
  assert.deepEqual(mostUsed(list, 5, 3000), ["/home/me"]);
});

test("folder masks on Unix paths", () => {
  assert.ok(folderMatches("/home/me/Photos", "/home/me/Photos/"));
  assert.ok(!folderMatches("/home/me/Photos", "/home/me/Photos/2024"));
  assert.ok(folderMatches("/home/me/Photos/*", "/home/me/Photos/2024"));
  assert.ok(folderMatches("/home/me/Photos/*", "/home/me/Photos"));
  assert.ok(folderMatches("x; */music/*", "/mnt/disk/music/rock"));
  assert.ok(!folderMatches("*/music/*", "/mnt/disk/Music/rock"), "the case counts");
  assert.ok(folderMatches("*\\music\\*", "C:\\Disk\\Music\\Rock"), "and doesn't on Windows");
});

test("the plan's tree on Unix paths", () => {
  assert.equal(parentOf("/home/me/a"), "/home/me");
  assert.equal(parentOf("/home"), "/");
  assert.equal(parentOf("/"), null);
  const { rows, base } = planTree([
    { index: 0, kind: "copy", source: "/home/me/a.txt", target: "/mnt/usb/docs/a.txt", implied: ["/mnt/usb/docs"] },
    { index: 1, kind: "delete", source: "/mnt/usb/old.txt" },
  ]);
  assert.equal(base, "/mnt/usb");
  assert.deepEqual(rows.map((r) => [r.depth, r.name]), [[0, "docs"], [1, "a.txt"], [0, "old.txt"]]);
});

test("printing with subfolders: sections by the folder's separator", () => {
  const hits = [
    { rel: "b.txt", ext: "txt", isDir: false },
    { rel: "src/img/logo.png", ext: "png", isDir: false },
    { rel: "src/main.rs", ext: "rs", isDir: false },
  ];
  assert.deepEqual(sections(hits, "/").map((s) => [s.folder, s.items.map((i) => i.name)]), [["", ["b"]], ["src", ["main"]], ["src/img", ["logo"]]]);
});

test("the folder tree and the drive names below a Unix root", () => {
  const entries = [{ name: "home", isDir: true }, { name: "a.txt", isDir: false }];
  assert.deepEqual(kidsFrom({ path: "/", depth: 0, kids: null }, entries, false).map((k) => k.path), ["/home"]);
  assert.deepEqual(kidsFrom({ path: "/home", depth: 1, kids: null }, [{ name: "me", isDir: true }], false).map((k) => k.path), ["/home/me"]);
  assert.deepEqual(kidsFrom({ path: "C:\\", depth: 0, kids: null }, entries, false).map((k) => k.path), ["C:\\home"]);
  assert.equal(driveName("/"), "/");
  assert.equal(driveName("/media/me/STICK"), "STICK");
  assert.equal(driveName("C:\\"), "c");
});
