// node --test tests/hotlist.test.mjs
import test from "node:test";
import assert from "node:assert/strict";

import {
  folderOfCommand, hotlistEntries, hotlistFind, hotlistFolders, hotlistMenu, hotlistTitle, hotlistToSettings,
  hotlistWith, hotlistWithout, inHotlist,
} from "../src/hotlist.js";

const RICH = [
  { path: "C:\\Projects", title: "&Work" },
  { title: "Photos" },
  { path: "D:\\Media\\Photos\\2025", depth: 1 },
  { path: "D:\\Media\\Photos\\2024", depth: 1, target: "E:\\Backup\\2024" },
  { sep: true, depth: 1 },
  { title: "Old", depth: 1 },
  { path: "D:\\Old", depth: 2 },
  { sep: true },
  { path: "C:\\Users\\Ann\\Downloads" },
];

test("a list of plain paths, as older settings have it, is a list of folders", () => {
  assert.deepEqual(hotlistEntries(["C:\\", " D:\\Projects ", "", 5, null]), [
    { path: "C:\\", title: "", target: "", depth: 0 },
    { path: "D:\\Projects", title: "", target: "", depth: 0 },
  ]);
  assert.deepEqual(hotlistEntries(undefined), []);
  assert.deepEqual(hotlistToSettings(["C:\\", "D:\\Projects"]), ["C:\\", "D:\\Projects"], "and it is stored as it was");
});

test("only a submenu can have deeper entries after it", () => {
  const got = hotlistEntries([
    { path: "C:\\a", depth: 2 },          // nothing before it: depth 0
    { path: "C:\\b", depth: 1 },          // after a folder: not deeper than that folder
    { title: "Sub" },
    { path: "C:\\c", depth: 5 },          // one step into the submenu, not five
    { sep: true, depth: 3 },              // after a folder at 1: at most 1
    { title: "  " },                      // no title and no folder: nothing
    { depth: 1 },
  ]);
  assert.deepEqual(got.map((e) => e.depth), [0, 0, 0, 1, 1]);
  assert.deepEqual(got.map((e) => (e.sep ? "-" : e.path || `[${e.title}]`)), ["C:\\a", "C:\\b", "[Sub]", "C:\\c", "-"]);
});

test("a list with titles, submenus or targets is stored as tables, with nothing empty in them", () => {
  assert.deepEqual(hotlistToSettings(RICH), [
    { path: "C:\\Projects", title: "&Work" },
    { title: "Photos" },
    { path: "D:\\Media\\Photos\\2025", depth: 1 },
    { path: "D:\\Media\\Photos\\2024", target: "E:\\Backup\\2024", depth: 1 },
    { sep: true, depth: 1 },
    { title: "Old", depth: 1 },
    { path: "D:\\Old", depth: 2 },
    { sep: true },
    { path: "C:\\Users\\Ann\\Downloads" },
  ]);
  assert.deepEqual(hotlistEntries(hotlistToSettings(RICH)), hotlistEntries(RICH), "and reads back the same");
});

test("a title that only repeats the folder's name isn't stored; one with an access key is", () => {
  assert.deepEqual(hotlistToSettings([{ path: "C:\\Projects", title: "Projects" }, { path: "D:\\x" }]), ["C:\\Projects", "D:\\x"]);
  assert.deepEqual(hotlistToSettings([{ path: "C:\\Projects", title: "Projects" }, { path: "D:\\x", title: "&x" }]), [{ path: "C:\\Projects" }, { path: "D:\\x", title: "&x" }]);
});

test("titles: the entry's own, without the & of its access letter, else the folder's name", () => {
  const [work, photos, y2025] = hotlistEntries(RICH);
  assert.equal(hotlistTitle(work), "Work");
  assert.equal(hotlistTitle(photos), "Photos");
  assert.equal(hotlistTitle(y2025), "2025");
  assert.equal(hotlistTitle({ path: "C:\\", title: "" }), "C:");
  assert.equal(hotlistTitle(y2025, (p) => `<${p}>`), "<D:\\Media\\Photos\\2025>", "the caller's own way of naming a folder");
});

test("folders are found in every submenu; adding and removing keep the rest as it is", () => {
  assert.deepEqual(hotlistFolders(RICH).map((e) => e.path), ["C:\\Projects", "D:\\Media\\Photos\\2025", "D:\\Media\\Photos\\2024", "D:\\Old", "C:\\Users\\Ann\\Downloads"]);
  assert.ok(inHotlist(RICH, "d:\\media\\photos\\2024\\"), "case and a trailing backslash don't matter");
  assert.ok(!inHotlist(RICH, "D:\\Media\\Photos"));

  assert.deepEqual(hotlistWith(["C:\\"], "D:\\New"), ["C:\\", "D:\\New"]);
  const added = hotlistWith([{ title: "Sub" }, { path: "C:\\in", depth: 1 }], "D:\\New");
  assert.deepEqual(added.at(-1), { path: "D:\\New" }, "a new folder goes to the end of the menu, not into its last submenu");

  const without = hotlistWithout(RICH, "D:\\OLD");
  assert.deepEqual(without.map((e) => e.title ?? e.path ?? "-"), ["&Work", "Photos", "D:\\Media\\Photos\\2025", "D:\\Media\\Photos\\2024", "-", "Old", "-", "C:\\Users\\Ann\\Downloads"]);
  assert.deepEqual(hotlistWithout(["C:\\", "D:\\x"], "d:\\X"), ["C:\\"]);
});

test("an entry is found by its title or by its folder's name", () => {
  assert.equal(hotlistFind(RICH, "work").path, "C:\\Projects");
  assert.equal(hotlistFind(RICH, "Projects").path, "C:\\Projects");
  assert.equal(hotlistFind(RICH, "2024").path, "D:\\Media\\Photos\\2024");
  assert.equal(hotlistFind(RICH, "Photos"), undefined, "a submenu is not a folder");
  assert.equal(hotlistFind(RICH, " "), undefined);
});

test("the menu: submenus hold their entries, an empty one holds nothing", () => {
  const menu = hotlistMenu([...RICH, { title: "Empty" }], (e) => ({ label: hotlistTitle(e), path: e.path }));
  assert.deepEqual(menu.map((m) => (m === "-" ? "-" : m.label)), ["Work", "Photos", "-", "Downloads", "Empty"]);
  const photos = menu[1];
  assert.deepEqual(photos.items.map((m) => (m === "-" ? "-" : m.label)), ["2025", "2024", "-", "Old"]);
  assert.deepEqual(photos.items[3].items.map((m) => m.path), ["D:\\Old"]);
  assert.deepEqual(menu[4].items, []);
  assert.equal(menu[0].items, undefined, "a folder is no submenu");

  const idle = hotlistMenu([{ sep: true }, { path: "C:\\a" }, { sep: true }, { sep: true }, { title: "Sub" }, { path: "C:\\b", depth: 1 }, { sep: true, depth: 1 }, { sep: true }],
    (e) => ({ label: hotlistTitle(e) }));
  assert.deepEqual(idle.map((m) => (m === "-" ? "-" : m.label)), ["a", "-", "Sub"], "separators that separate nothing are not shown");
  assert.deepEqual(idle[2].items.map((m) => (m === "-" ? "-" : m.label)), ["b"]);
});

test("a folder field takes the path, also with cd before it or in quotes", () => {
  assert.equal(folderOfCommand("cd C:\\Projects\\"), "C:\\Projects");
  assert.equal(folderOfCommand('CD "D:\\My Files"'), "D:\\My Files");
  assert.equal(folderOfCommand("D:\\Plain"), "D:\\Plain", "the folder alone is enough");
  assert.equal(folderOfCommand("cd C:\\"), "C:\\", "a drive's root keeps its backslash");
  assert.equal(folderOfCommand("  "), "");
});
