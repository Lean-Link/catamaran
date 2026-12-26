// The plan pane's words and sums (src/plan-text.js). The tree and the counts must agree with
// core/src/plan.rs: the first test below is the same plan as its test
// `sorting_into_folders_passes_and_makes_the_folders_on_the_way`.
import test from "node:test";
import assert from "node:assert/strict";
import { parentOf, planCounts, planTree, resultText, rowClass, rowNote, stepsToRun, summaryText, whoText, whyNotApply } from "../src/plan-text.js";

const step = (index, kind, source, target, more = {}) => ({ index, off: false, kind, source, target, dir: false, implied: [], problem: null, label: "", ...more });

test("the tree shows what changes under the folders it lies in, folders first", () => {
  const steps = [
    step(0, "moved", "C:\\p\\a.jpg", "C:\\p\\2021\\a.jpg", { implied: ["C:\\p\\2021"] }),
    step(1, "moved", "C:\\p\\b.jpg", "C:\\p\\2021\\b.jpg"),
    step(2, "moved", "C:\\p\\c.jpg", "C:\\p\\2020\\c.jpg"),
    step(3, "deleted", "C:\\p\\notes.txt", null),
  ];
  const { rows, base } = planTree(steps);
  assert.equal(base, "C:\\p");
  assert.deepEqual(rows.map((r) => [r.depth, r.name, r.kind, r.op]), [
    [0, "2020", "folder", null],
    [1, "c.jpg", "moved", 2],
    [0, "2021", "new", null],
    [1, "a.jpg", "moved", 0],
    [1, "b.jpg", "moved", 1],
    [0, "notes.txt", "deleted", 3],
  ]);
  assert.equal(rows[1].from, "C:\\p\\c.jpg");
  assert.equal(rows[5].from, null);
  assert.deepEqual(planCounts(steps), { moved: 3, copied: 0, renamed: 0, deleted: 1, newFolders: 1, off: 0, problems: 0 });
});

test("new folders nest, and steps without a place come last", () => {
  const steps = [
    step(0, "new", null, "C:\\p\\new\\deep", { dir: true, implied: ["C:\\p\\new"] }),
    step(1, "moved", "C:\\p\\a.jpg", "C:\\p\\new\\deep\\a.jpg"),
    step(2, "copied", "C:\\p\\b.jpg", "C:\\p\\new\\b copy.jpg"),
    step(3, "renamed", "C:\\p\\notes.txt", "C:\\p\\Notes.txt"),
    step(4, "deleted", null, null, { problem: "a path is missing", label: "Delete" }),
    step(5, "deleted", "C:\\p\\gone.tmp", null, { off: true }),
  ];
  const { rows } = planTree(steps);
  assert.deepEqual(rows.map((r) => [r.depth, r.name, r.kind]), [
    [0, "new", "new"], [1, "deep", "new"], [2, "a.jpg", "moved"], [1, "b copy.jpg", "copied"],
    [0, "gone.tmp", "deleted"], [0, "Notes.txt", "renamed"], [0, "Delete", "deleted"],
  ]);
  assert.equal(rows.at(-1).problem, "a path is missing");
  assert.equal(rows[4].off, true);
  assert.deepEqual(planCounts(steps), { moved: 1, copied: 1, renamed: 1, deleted: 0, newFolders: 2, off: 1, problems: 1 });
});

test("steps on two drives have no common folder", () => {
  const { rows, base } = planTree([step(0, "deleted", "C:\\p\\a.jpg", null), step(1, "new", null, "D:\\x", { dir: true })]);
  assert.equal(base, "");
  assert.deepEqual(rows.map((r) => [r.depth, r.name]), [[0, "C:\\"], [1, "p"], [2, "a.jpg"], [0, "D:\\"], [1, "x"]]);
  assert.equal(parentOf("C:\\"), null);
  assert.equal(parentOf("C:\\p"), "C:\\");
  assert.equal(parentOf("C:\\p\\q"), "C:\\p");
});

test("the summary counts what would run and what is left out", () => {
  assert.equal(summaryText({ moved: 3, copied: 0, renamed: 1, deleted: 2, newFolders: 1, off: 2, problems: 0 }), "3 moved · 1 renamed · 1 new folder(s) · 2 to the Recycle Bin · 2 left out");
  assert.equal(summaryText({ moved: 0, copied: 0, renamed: 0, deleted: 0, newFolders: 0, off: 0, problems: 0 }), "Nothing to do");
  assert.equal(summaryText({ moved: 1, copied: 0, renamed: 0, deleted: 0, newFolders: 0, off: 0, problems: 2 }), "1 moved · 2 can't run");
  assert.equal(stepsToRun({ moved: 1, copied: 2, renamed: 3, deleted: 4, newFolders: 5, off: 6, problems: 7 }), 15);
  assert.equal(whoText("Claude Desktop"), "Proposed by Claude Desktop");
  assert.equal(whoText(""), "Proposed by an AI tool");
});

test("each line says where the item comes from or what happens to it", () => {
  const row = (kind, more = {}) => ({ path: "C:\\p\\x", name: "x", depth: 0, dir: false, kind, from: null, op: 0, off: false, problem: null, ...more });
  assert.equal(rowNote(row("moved", { from: "C:\\p\\old\\x" })), "moved from C:\\p\\old\\x");
  assert.equal(rowNote(row("copied", { from: "C:\\p\\x0" })), "copy of C:\\p\\x0");
  assert.equal(rowNote(row("renamed", { from: "C:\\p\\y.txt" })), "was y.txt");
  assert.equal(rowNote(row("deleted")), "goes to the Recycle Bin");
  assert.equal(rowNote(row("new")), "new folder");
  assert.equal(rowNote(row("new", { op: null })), "new folder, made on the way");
  assert.equal(rowNote(row("folder", { op: null })), "");
  assert.equal(rowNote(row("moved", { problem: "C:\\p\\x: already exists" })), "C:\\p\\x: already exists");
  assert.equal(rowClass(row("deleted", { off: true })), "pl-row pl-deleted pl-off");
  assert.equal(rowClass(row("folder", { op: null })), "pl-row pl-folder pl-plain");
  assert.equal(rowClass(row("moved", { problem: "x" })), "pl-row pl-moved pl-bad");
});

test("Enter applies only a plan that can run", () => {
  const counts = { moved: 2, copied: 0, renamed: 0, deleted: 0, newFolders: 0, off: 0, problems: 0 };
  assert.equal(whyNotApply({ problems: [], counts }), "");
  assert.match(whyNotApply({ problems: [{ op: 1, message: "x" }], counts: { ...counts, problems: 1 } }), /can't run/);
  assert.match(whyNotApply({ problems: [], counts: { ...counts, moved: 0, off: 2 } }), /nothing to apply/);
});

test("the result says what was done and how to take it back", () => {
  assert.deepEqual(resultText({ done: 4, total: 4, stoppedAt: null, error: null, cancelled: false }), { ok: true, text: "Plan applied: 4 step(s). Ctrl+Shift+Z takes it back.", detail: [] });
  const stopped = resultText({ done: 2, total: 4, stoppedAt: 2, error: "C:\\p\\b.jpg: in use", cancelled: false });
  assert.equal(stopped.ok, false);
  assert.equal(stopped.text, "The plan stopped at step 3: 2 of 4 step(s) are done.");
  assert.deepEqual(stopped.detail, ["C:\\p\\b.jpg: in use", "What was done is in the Journal (Commands > Journal) and can be undone there."]);
  const none = resultText({ done: 0, total: 4, stoppedAt: 0, error: "no", cancelled: false });
  assert.equal(none.detail[1], "Nothing was changed.");
  assert.match(resultText({ done: 1, total: 4, stoppedAt: 1, error: null, cancelled: true }).text, /was stopped at step 2/);
});
