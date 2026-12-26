import test from "node:test";
import assert from "node:assert/strict";
import { copyNames, dropPlan, sharedFolder } from "../src/dragdrop.js";

test("a drop copies, and moves with Shift", () => {
  const sources = ["C:\\a\\x.txt", "C:\\a\\sub"];
  assert.deepEqual(dropPlan({ sources, dest: "D:\\b" }), { effect: "copy", sources });
  assert.equal(dropPlan({ sources, dest: "D:\\b", shift: true }).effect, "move");
  assert.equal(dropPlan({ sources, dest: "D:\\b", shift: true, ctrl: true }).effect, "copy");
});

test("nothing happens on the files' own folder, on themselves or below themselves", () => {
  const sources = ["C:\\a\\x.txt", "C:\\a\\sub"];
  for (const dest of ["C:\\a", "c:\\A\\", "C:\\a\\sub", "C:\\a\\SUB\\deep", null, ""]) assert.equal(dropPlan({ sources, dest }).effect, "none", String(dest));
  assert.equal(dropPlan({ sources, dest: "C:\\a\\subway" }).effect, "copy");
  assert.equal(dropPlan({ sources: ["C:\\x.txt"], dest: "C:\\" }).effect, "none");
});

test("files that are there already are left out", () => {
  assert.deepEqual(dropPlan({ sources: ["C:\\a\\x", "C:\\b\\y"], dest: "C:\\a" }), { effect: "copy", sources: ["C:\\b\\y"] });
});

test("the other program's limits count", () => {
  const at = { sources: ["C:\\a\\x"], dest: "C:\\b" };
  assert.equal(dropPlan({ ...at, shift: true, move: false }).effect, "none");
  assert.equal(dropPlan({ ...at, copy: false }).effect, "none");
});

test("sharedFolder", () => {
  assert.equal(sharedFolder(["C:\\a\\b\\x", "C:\\A\\c\\y"]), "C:\\a");
  assert.equal(sharedFolder(["C:\\x"]), "C:\\");
  assert.equal(sharedFolder(["C:\\x", "D:\\y"]), "");
});

test("copies in the same folder get free names", () => {
  assert.deepEqual(copyNames([{ name: "a.txt" }, { name: "v1.0", isDir: true }, { name: ".env" }], ["a.txt", "A (2).txt", "v1.0", ".env"]),
    ["a (3).txt", "v1.0 (2)", ".env (2)"]);
});
