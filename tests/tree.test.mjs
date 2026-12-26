// The folder tree's rows (src/tree.js) and the window layout with trees (src/panellayout.js).
import { test } from "node:test";
import assert from "node:assert/strict";
import { kidsFrom, visibleRows } from "../src/tree.js";
import { panelGrid } from "../src/panellayout.js";

const dir = (name, more = {}) => ({ name, isDir: true, kind: "dir", ...more });

test("visibleRows lists open folders in order", () => {
  const root = { path: "C:\\", name: "C:", depth: 0, open: true, kids: null };
  root.kids = kidsFrom(root, [dir("a"), dir("b"), { name: "file", isDir: false }, dir("h", { hidden: true })], false);
  assert.deepEqual(root.kids.map((k) => k.path), ["C:\\a", "C:\\b"]);
  const a = root.kids[0];
  a.kids = kidsFrom(a, [dir("x"), dir("y")], false);
  assert.deepEqual(visibleRows(root).map((r) => r.name), ["C:", "a", "b"]);
  a.open = true;
  assert.deepEqual(visibleRows(root).map((r) => `${r.depth}${r.name}`), ["0C:", "1a", "2x", "2y", "1b"]);
});

test("a reread folder keeps what is open below it", () => {
  const root = { path: "C:\\", name: "C:", depth: 0, open: true, kids: null };
  root.kids = kidsFrom(root, [dir("a"), dir("b")], false);
  root.kids[1].open = true;
  assert.equal(kidsFrom(root, [dir("a"), dir("b")], false), root.kids); // nothing new: the same array
  const next = kidsFrom(root, [dir("b"), dir("c")], false);
  assert.equal(next[0], root.kids[1]);
  assert.deepEqual(next.map((k) => k.name), ["b", "c"]);
  assert.equal(kidsFrom(root, [dir("h", { system: true })], true).length, 1);
});

test("panelGrid places trees, bar and panels", () => {
  const at = (o) => panelGrid({ trees: 0, treeWidth: 200, vertical: false, vbar: true, ...o });
  assert.equal(at({}).areas, '"left sp vb right"');
  assert.equal(at({ vbar: false }).areas, '"left sp right"');
  assert.equal(at({ trees: 1 }).areas, '"tl left sp vb right"');
  assert.equal(at({ trees: 2 }).areas, '"tl left sp vb tr right"');
  assert.equal(at({ trees: 2, treeWidth: 5 }).columns, "100px minmax(0, 1fr) 4px 28px 100px minmax(0, 1fr)");
  assert.equal(at({ vertical: true, vbar: false }).areas, '"left" "sp" "right"');
  assert.equal(at({ vertical: true, trees: 1 }).areas, '"vb tl left" "vb tl sp" "vb tl right"');
  assert.equal(at({ vertical: true, trees: 2 }).areas, '"vb tl left" "vb sp sp" "vb tr right"');
  assert.equal(at({ trees: 7 }).areas, '"left sp vb right"');
});
