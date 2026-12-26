// Column widths and custom column sets (src/columns.js).
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  parseContent, cellText, compileSet, cleanSets, cleanWidths, gridTemplate, rowWidth, dragBorder, isWindowSort, sortExtra, sortable, formatPattern, formatFixedSize,
  freeName, upgradeWidths, widthFor, DEFAULT_SETS, DEFAULT_WIDTHS, FIELDS,
} from "../src/columns.js";

test("content is split into text and fields", () => {
  assert.deepEqual(parseContent("[=size.k]"), [{ field: "size", format: "k" }]);
  assert.deepEqual(parseContent("a [=attr] - [=created.dd/MM/yyyy hh:mm]!"), [
    "a ", { field: "attr", format: "" }, " - ", { field: "created", format: "dd/MM/yyyy hh:mm" }, "!"]);
  assert.deepEqual(parseContent("[=nothing] [=SIZE]"), ["[=nothing] ", { field: "size", format: "" }]);
  assert.deepEqual(parseContent("[=constructor]"), ["[=constructor]"]);
  assert.deepEqual(parseContent(null), []);
});

test("a cell joins its parts, and is empty when every field is", () => {
  const { columns: [c] } = compileSet({ name: "x", columns: [{ title: "", content: "([=attr], [=comment])", width: 50, align: "left" }] });
  assert.equal(cellText(c, (f) => ({ attr: "r---", comment: "hi" })[f]), "(r---, hi)");
  assert.equal(cellText(c, () => ""), "");
  const { columns: [plain] } = compileSet({ name: "x", columns: [{ title: "", content: "fixed", width: 50 }] });
  assert.equal(cellText(plain, () => ""), "fixed");
});

test("a compiled set knows what it needs and what its titles sort by", () => {
  const set = compileSet({ name: "x", columns: ["[=size]", "[=created]", "[=comment]", "[=name] [=ext]", "text"].map((content) => ({ title: "", content, width: 50 })) });
  assert.deepEqual(set.columns.map((c) => c.sort), ["size", "col:created", "comment", null, null]);
  assert.deepEqual(set.extras, ["created"]);
  assert.equal(set.comments, true);
  assert.deepEqual(compileSet(DEFAULT_SETS[0]).extras, ["created"]);
});

test("dates and sizes by format", () => {
  const ms = new Date(2026, 11, 5, 7, 8, 9).getTime();
  assert.equal(formatPattern(ms, "dd.MM.yy hh:mm:ss"), "05.12.26 07:08:09");
  assert.equal(formatPattern(ms, "yyyy-MM"), "2026-12");
  assert.equal(formatFixedSize(1025, "k"), "2 k");
  assert.equal(formatFixedSize(1.5 * 1024 ** 2, "M"), "1.5 M");
  assert.equal(formatFixedSize(5, "bytes"), "5");
  assert.equal(formatFixedSize(5, ""), null);
});

test("stored sets and widths are repaired", () => {
  assert.deepEqual(cleanSets(undefined), DEFAULT_SETS);
  assert.deepEqual(cleanSets([]), []); // deleting every set is a choice
  assert.deepEqual(cleanSets([null, { name: " " }, { name: "A", columns: [{ content: "[=size]", width: 5 }, { title: "no content" }] }, { name: "a" }]), [
    { name: "A", columns: [{ title: "", content: "[=size]", width: 20, align: "left" }] },
    { name: "a (2)", columns: [] },
  ]);
  assert.deepEqual(cleanWidths({ size: 60.4, date: "x", attr: 5000 }), { ...DEFAULT_WIDTHS, size: 60, attr: 1000 });
  assert.equal(freeName("A", ["a", "A (2)"]), "A (3)");
  for (const [id, f] of Object.entries(FIELDS)) assert.ok(f.label && f.width >= 20 && /^[a-z]+$/.test(id), id);
});

test("grid template and full width", () => {
  assert.equal(gridTemplate([48, 80], null), "var(--ic-col) minmax(100px, 1fr) 48px 80px");
  assert.equal(gridTemplate([80], 260), "var(--ic-col) 260px 80px");
  assert.equal(rowWidth(260, [80, 100]), 16 + 6 + 260 + 6 + 80 + 6 + 100 + 8);
  assert.equal(rowWidth(260, [], 0), 268);
  assert.equal(rowWidth(260, [], 32), 32 + 6 + 268);
});

test("sorts done in the window", () => {
  assert.ok(isWindowSort("comment") && isWindowSort("col:created"));
  assert.ok(!isWindowSort("name") && !isWindowSort("col:nothing") && !isWindowSort("col:toString") && !isWindowSort(null));
  assert.deepEqual([sortExtra("col:created"), sortExtra("col:attr"), sortExtra("comment"), sortExtra("size")], ["created", null, null, null]);
  assert.equal(sortable("dimensions", "30 x 20"), 600);
  assert.equal(sortable("created", 5), 5);
  assert.equal(sortable("target", ""), null);
});

test("dragging a border", () => {
  // Fitted: the name (null) takes the rest, so only its right neighbour changes.
  assert.deepEqual(dragBorder([null, 48, 92], 0, 10, true), [null, 38, 92]);
  assert.deepEqual(dragBorder([null, 48, 92], 1, 10, true), [null, 58, 82]);
  assert.deepEqual(dragBorder([null, 48, 92], 1, 500, true), [null, 120, 20]); // the neighbour keeps its minimum
  assert.deepEqual(dragBorder([null, 48, 92], 1, -500, true), [null, 20, 120]);
  assert.deepEqual(dragBorder([null, 48, 92], 2, 30, true), [null, 48, 92]); // the window's edge
  assert.deepEqual(dragBorder([null, 48, null], 1, 30, true), [null, 78, null]); // a stretching neighbour gives way
  // Fixed widths: only the column left of the border.
  assert.deepEqual(dragBorder([260, 48, 92], 0, 40, false), [300, 48, 92]);
  assert.deepEqual(dragBorder([260, 48, 92], 2, -500, false), [260, 48, 20]);
});

test("old default widths become the new ones, chosen ones stay", () => {
  assert.deepEqual(upgradeWidths({ size: 92, date: 122, ext: 48 }), { size: 80, date: 102, ext: 48 });
  assert.deepEqual(upgradeWidths({ size: 92, date: 130 }), { size: 92, date: 130 });
  assert.equal(widthFor("date", 102, 11.5), 102);
  assert.equal(widthFor("date", 102, 14), 124);
  assert.equal(widthFor("date", 90, 14), 90);
});
