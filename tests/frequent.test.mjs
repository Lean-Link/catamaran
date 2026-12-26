import test from "node:test";
import assert from "node:assert/strict";
import { cleanFrequent, mostUsed, onDrive, visit } from "../src/frequent.js";

const DAY = 24 * 3600 * 1000;

test("the most used folders come first, single visits don't count", () => {
  const list = [];
  for (const p of ["C:\\a", "C:\\b", "C:\\a\\", "c:\\A", "C:\\b", "C:\\once"]) visit(list, p, 1000);
  assert.deepEqual(mostUsed(list, 10, 1000).map((p) => p.toLowerCase()), ["c:\\a", "c:\\b"]);
  assert.equal(mostUsed(list, 1, 1000).length, 1);
});

test("old visits fade", () => {
  const list = [];
  for (let i = 0; i < 5; i++) visit(list, "C:\\old", 0);
  for (let i = 0; i < 3; i++) visit(list, "C:\\new", 60 * DAY);
  assert.deepEqual(mostUsed(list, 10, 60 * DAY), ["C:\\new", "C:\\old"]);
});

test("the list stays short and keeps the newest", () => {
  const list = [];
  for (let i = 0; i < 260; i++) visit(list, `C:\\${i}`, i);
  assert.equal(list.length, 200);
  assert.equal(list.at(-1).path, "C:\\259");
});

test("a damaged list in the settings is cleaned", () => {
  assert.deepEqual(cleanFrequent([{ path: "C:\\", n: 2, last: 5, x: 1 }, { path: "" }, null, { path: "D:\\", n: "a", last: 1 }]), [{ path: "C:\\", n: 2, last: 5 }]);
  assert.deepEqual(cleanFrequent("x"), []);
});

test("drives left out of the refresh", () => {
  assert.equal(onDrive("Z:\\x", "z: q:"), true);
  assert.equal(onDrive("q:\\", "ZQ"), true);
  assert.equal(onDrive("C:\\x", "z, q"), false);
  assert.equal(onDrive("\\\\nas\\share", "n"), false);
  assert.equal(onDrive("C:\\x", ""), false);
});
