import test from "node:test";
import assert from "node:assert/strict";
import { lockOf, pathOnChoose, readLock, staysPut, tabTitle } from "../src/tabs.js";

test("a locked tab stays on its folder", () => {
  const tab = { path: "C:\\Work", locked: "yes", root: "C:\\Work" };
  assert.equal(staysPut(tab, "c:\\work\\"), false, "the same folder, written differently");
  assert.equal(staysPut(tab, "C:\\Work\\src"), true);
  assert.equal(staysPut({ ...tab, locked: "dirs" }, "C:\\Work\\src"), false);
  assert.equal(staysPut({ path: "C:\\Work" }, "D:\\"), false);
  assert.equal(staysPut(undefined, "D:\\"), false);
});

test("a tab locked with folder changes allowed goes back when chosen", () => {
  const tab = { path: "C:\\Work\\src", locked: "dirs", root: "C:\\Work" };
  assert.equal(pathOnChoose(tab, { lockedReturn: true }), "C:\\Work");
  assert.equal(pathOnChoose(tab, { lockedReturn: false }), "C:\\Work\\src");
  assert.equal(pathOnChoose({ path: "D:\\" }, { lockedReturn: true }), "D:\\");
});

test("locks survive a restart, damaged ones don't", () => {
  assert.deepEqual(lockOf({ locked: "yes", root: "C:\\" }), { locked: "yes", root: "C:\\" });
  assert.deepEqual(lockOf({ path: "C:\\" }), {});
  assert.deepEqual(readLock({ path: "C:\\x", locked: "dirs" }), { locked: "dirs", root: "C:\\x" });
  assert.deepEqual(readLock({ path: "C:\\x", locked: "maybe", root: "C:\\" }), {});
});

test("titles: a star for locked tabs, long names cut", () => {
  const o = { limitTitle: true, titleMax: 8, lockedStar: true };
  assert.equal(tabTitle("Documents", {}, o), "Documen…");
  assert.equal(tabTitle("Pictures", { locked: "yes" }, o), "*Pictures");
  assert.equal(tabTitle("Documents", { locked: "yes" }, { ...o, limitTitle: false, lockedStar: false }), "Documents");
});
