// Tests for src/review-text.js: the review pane's pure helpers.
import test from "node:test";
import assert from "node:assert/strict";
import { baseName, diffRows, diffVerdict, folderRows, folderText, kindOf, numbered, pdfLines, zoomText } from "../src/review-text.js";

const size = (n) => `${n} B`;

test("each file gets its kind of preview", () => {
  assert.equal(kindOf("a.pdf", { kind: "binary" }), "pdf");
  assert.equal(kindOf("A.PDF", null), "pdf");
  assert.equal(kindOf("a.png", { kind: "image" }), "image");
  assert.equal(kindOf("README.md", { kind: "text" }), "markdown");
  assert.equal(kindOf("notes.MARKDOWN", { kind: "text" }), "markdown");
  assert.equal(kindOf("broken.md", { kind: "binary" }), "binary", "a .md that isn't text is not rendered");
  assert.equal(kindOf("main.rs", { kind: "text" }), "text");
  assert.equal(kindOf("a.exe", { kind: "binary" }), "binary");
  assert.equal(kindOf("a.txt", null), "binary");
});

test("text is cut into numbered lines", () => {
  assert.deepEqual(numbered("a\r\nb\nc\n"), { lines: ["a", "b", "c"], cut: false });
  assert.deepEqual(numbered("a\n\n"), { lines: ["a", ""], cut: false });
  assert.deepEqual(numbered(""), { lines: [""], cut: false });
  assert.deepEqual(numbered("1\n2\n3\n4", 2), { lines: ["1", "2"], cut: true });
});

test("a comparison reads like a patch: this file's lines, then the other's", () => {
  const rows = [
    { kind: "same", left: "a", right: "a", leftLine: 1, rightLine: 1 },
    { kind: "change", left: "b1", right: "B1", leftLine: 2, rightLine: 2 },
    { kind: "change", left: "b2", right: "B2", leftLine: 3, rightLine: 3 },
    { kind: "left", left: "only here", right: null, leftLine: 4, rightLine: null },
    { kind: "same", left: "c", right: "c", leftLine: 5, rightLine: 4 },
    { kind: "right", left: null, right: "only there", leftLine: null, rightLine: 5 },
  ];
  assert.deepEqual(diffRows(rows).map((r) => `${r.kind}:${r.mine ?? "-"}:${r.theirs ?? "-"}:${r.text}`), [
    "same:1:1:a", "mine:2:-:b1", "mine:3:-:b2", "mine:4:-:only here", "theirs:-:2:B1", "theirs:-:3:B2", "same:5:4:c", "theirs:-:5:only there",
  ]);
  assert.deepEqual(diffRows([]), []);
});

test("the verdict of a comparison", () => {
  assert.equal(diffVerdict({ identical: true }, size), "The two files are identical.");
  assert.equal(diffVerdict({ identical: false, text: true, changes: 1, truncated: false }, size), "1 difference.");
  assert.equal(diffVerdict({ identical: false, text: true, changes: 3, truncated: true }, size), "3 differences. Only the first 20,000 lines are shown.");
  assert.match(diffVerdict({ identical: false, text: false, firstDifference: 1234, leftSize: 5, rightSize: 7 }, size), /first at byte 1,234 \(5 B here, 7 B there\)/);
});

test("a folder in numbers and bars", () => {
  const s = { files: 1234, folders: 1, bytes: 99, hidden: 0, unreadable: 0, partial: false, items: [{ name: "big", dir: true, size: 80, files: 3 }, { name: "a.txt", dir: false, size: 20, files: 0 }, { name: "empty", dir: true, size: 0, files: 0 }] };
  assert.equal(folderText(s, size), "1,234 files, 1 folder, 99 B.");
  assert.equal(folderText({ ...s, files: 1, partial: true, hidden: 2, unreadable: 1 }, size), "At least 1 file, 1 folder, 99 B; 2 hidden items not counted; 1 item couldn't be read.");
  assert.deepEqual(folderRows(s).map((r) => r.share), [1, 0.25, 0]);
  assert.deepEqual(folderRows({ items: [{ name: "x", size: 0 }] }).map((r) => r.share), [0], "an empty folder doesn't divide by zero");
});

test("a PDF's facts", () => {
  assert.deepEqual(pdfLines({ size: 10, version: "1.7", pages: 12, encrypted: false }, size), ["PDF document, version 1.7", "10 B", "12 pages"]);
  assert.deepEqual(pdfLines({ size: 10, version: "2.0", pages: 1, encrypted: true }, size), ["PDF document, version 2.0", "10 B", "1 page", "Protected (password or usage rights)"]);
  assert.deepEqual(pdfLines({ size: 10, version: "1.4", pages: null, encrypted: false }, size), ["PDF document, version 1.4", "10 B"]);
  assert.deepEqual(pdfLines({ size: 3, version: null, pages: null, encrypted: false }, size), ["The file doesn't start like a PDF.", "3 B"]);
});

test("zoom label and names", () => {
  assert.equal(zoomText(0.4321, true), "Fit (43 %)");
  assert.equal(zoomText(1.25, false), "125 %");
  assert.equal(baseName("C:\\a\\b.md"), "b.md");
  assert.equal(baseName("archive.zip\\docs/readme.md"), "readme.md");
  assert.equal(baseName("C:\\folder\\"), "folder");
});
