// Custom View Modes and Auto Switch Mode (src/viewmodes.js) and the masks they share (src/masks.js).
import { test } from "node:test";
import assert from "node:assert/strict";
import { cleanModes, cleanRules, filesMatch, pickMode, switchStep } from "../src/viewmodes.js";
import { folderMatches, maskRegex } from "../src/masks.js";

test("file masks", () => {
  assert.ok(maskRegex("*.*").test("README"));
  assert.ok(maskRegex("*.jpg;*.png").test("A.PNG"));
  assert.ok(!maskRegex("*.jpg").test("a.jpgx"));
  assert.ok(!maskRegex("*.* | *.bak").test("a.bak"));
  assert.ok(maskRegex("| *.bak").test("a.txt"));
});

test("folder masks", () => {
  assert.ok(folderMatches("C:\\Photos", "c:\\photos"));
  assert.ok(folderMatches("C:\\Photos\\", "c:\\photos"));
  assert.ok(!folderMatches("C:\\Photos", "C:\\Photos\\2026"));
  assert.ok(folderMatches("C:\\Photos\\*", "C:\\Photos"));
  assert.ok(folderMatches("D:\\x; C:\\Photos\\*", "C:\\Photos\\2026\\May"));
  assert.ok(!folderMatches("C:\\Photos\\*", "C:\\Photos2"));
  assert.ok(folderMatches("*\\music\\*", "D:\\My\\Music\\Live"));
  assert.ok(folderMatches("C:\\", "C:\\"));
  assert.ok(!folderMatches("", "C:\\"));
});

test("cleanModes and cleanRules keep only what is valid", () => {
  assert.ok(cleanModes(null).length > 0);
  assert.deepEqual(cleanModes([]), []);
  const [m, ...rest] = cleanModes([{ name: " A ", view: "nope", sort: "size", desc: 1, font: "#AABBCC", background: "red" }, { name: "A" }, { view: "full" }, null]);
  assert.deepEqual(m, { name: "A", view: "", set: "", sort: "size", desc: true, filter: "", font: "#aabbcc", background: "" });
  assert.equal(rest.length, 0);
  assert.deepEqual(cleanRules([{ mode: "A", percent: 900 }, 5]), [{ mode: "A", folder: "", files: "", percent: 100 }]);
  assert.deepEqual(cleanRules(undefined), []);
});

const entries = ["a.jpg", "b.JPG", "c.txt", "d"].map((n) => ({ n, isDir: n === "d" }));
const nameOf = (it) => it.n;

test("the first rule whose conditions all hold picks the mode", () => {
  assert.ok(filesMatch(entries, "*.jpg", 60, nameOf)); // 2 of 3: the folder doesn't count
  assert.ok(!filesMatch(entries, "*.jpg", 70, nameOf));
  assert.ok(!filesMatch([], "*.*", 1, nameOf));
  const modes = cleanModes([{ name: "Pics" }, { name: "Work" }]);
  const rules = cleanRules([
    { mode: "Gone", folder: "*" }, { mode: "Work" }, // no such mode; no condition: never fits
    { mode: "Work", folder: "C:\\work\\*", files: "*.rs" },
    { mode: "Pics", files: "*.jpg", percent: 50 },
    { mode: "Work", folder: "C:\\work\\*" },
  ]);
  assert.equal(pickMode(rules, modes, { path: "C:\\work", entries, nameOf }), "Pics");
  assert.equal(pickMode(rules, modes, { path: "C:\\work", entries: [], nameOf }), "Work");
  assert.equal(pickMode(rules, modes, { path: "D:\\", entries: [], nameOf }), "");
});

test("switchStep applies, restores, and leaves the user's own choice alone", () => {
  assert.equal(switchStep("", "", ""), null);
  assert.equal(switchStep("", "", "Pics"), "apply");
  assert.equal(switchStep("Pics", "Pics", "Pics"), null);
  assert.equal(switchStep("Pics", "", "Pics"), null); // changed by hand, still among pictures
  assert.equal(switchStep("Pics", "Pics", "Work"), "apply");
  assert.equal(switchStep("Pics", "Pics", ""), "restore");
  assert.equal(switchStep("Pics", "", ""), null);
});
