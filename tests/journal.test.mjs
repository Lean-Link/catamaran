import test from "node:test";
import assert from "node:assert/strict";
import { canUndo, detailLines, kindLabel, reportText, stateLabel, undoQuestion, whatText, whoLabel } from "../src/journal-text.js";

const entry = (over = {}) => ({ id: 1, time: 0, kind: "copy", who: "window", what: "a.txt and 2 more", place: "D:\\Backup", items: 3, steps: 3, lost: 0, state: "done", open: 3, undoneAt: null, notes: [], ...over });

test("an entry says what it is and whose", () => {
  assert.equal(whatText(entry()), "Copy: a.txt and 2 more");
  assert.equal(whatText(entry({ kind: "newFolder", what: "" })), "New folder");
  assert.equal(kindLabel("somethingNew"), "somethingNew");
  assert.equal(whoLabel("window"), "You");
  assert.equal(whoLabel("mcp: Claude Desktop"), "AI (Claude Desktop)");
  assert.equal(whoLabel("mcp"), "AI");
  assert.equal(whoLabel(""), "?");
});

test("the last column says how far undo goes", () => {
  assert.equal(stateLabel(entry()), "");
  assert.equal(stateLabel(entry({ lost: 1 })), "Can be undone in part");
  assert.equal(stateLabel(entry({ open: 0, lost: 3 })), "Can't be undone");
  assert.equal(stateLabel(entry({ state: "undone", open: 0 })), "Undone");
  assert.equal(stateLabel(entry({ state: "partly", open: 2 })), "Undone in part");
  assert.equal(stateLabel(entry({ state: "partly", open: 0 })), "Undone in part, the rest can't be");
  assert.ok(canUndo(entry()));
  assert.ok(canUndo(entry({ state: "partly", open: 1 })));
  assert.ok(!canUndo(entry({ state: "undone", open: 0 })));
  assert.ok(!canUndo(entry({ open: 0 })));
});

test("the question before an undo says what it does, for every kind", () => {
  for (const kind of ["copy", "move", "rename", "multiRename", "delete", "newFolder", "newFile", "pack", "unpack", "sync", "tool", "plan"]) {
    const q = undoQuestion(entry({ kind }));
    assert.ok(q.length > 20 && !q.includes("undefined"), kind);
  }
  assert.match(undoQuestion(entry({ kind: "delete" })), /Recycle Bin/);
  assert.match(undoQuestion(entry({ lost: 2 })), /2 steps of it can't be undone\.$/);
  assert.match(undoQuestion(entry({ kind: "later" })), /as far as that is safe/);
});

test("the lines under the list", () => {
  assert.deepEqual(detailLines(entry()).length, 2);
  assert.match(detailLines(entry())[0], /^Copy: a\.txt and 2 more {2}· {2}D:\\Backup$/);
  assert.equal(detailLines(entry({ state: "undone", open: 0 }))[1], "Undone.");
  assert.match(detailLines(entry({ open: 0, lost: 1 }))[1], /^Nothing of it can be undone/);
  const partly = detailLines(entry({ state: "partly", open: 1, notes: ["D:\\Backup\\a.txt: changed since, left as it is"] }));
  assert.equal(partly[1], "Undone in part: 1 step can still be tried.");
  assert.equal(partly[2], "D:\\Backup\\a.txt: changed since, left as it is");
});

test("what an undo did", () => {
  assert.deepEqual(reportText({ undone: 3, left: 0, notes: [] }), { title: "Undone", message: "Undone: 3 steps.", detail: null });
  const part = reportText({ undone: 1, left: 2, notes: ["x: changed since, left as it is", ""] });
  assert.equal(part.title, "Undone in part");
  assert.equal(part.message, "Undone: 1 step. 2 steps left as they are:");
  assert.deepEqual(part.detail, ["x: changed since, left as it is"]);
  const none = reportText({ undone: 0, left: 1, notes: ["y: something else is there now"] });
  assert.equal(none.title, "Not undone");
  assert.equal(none.message, "Nothing could be undone; 1 step left as it is:");
});
