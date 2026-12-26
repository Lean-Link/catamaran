import test from "node:test";
import assert from "node:assert/strict";
import { fitZoom, hexByte, hexRange, hexText, lineRange, ordered, pieces, wordAt, zoomStep } from "../src/listerselect.js";

const at = (at, col = 0) => ({ at, col });

test("a selection works in both directions", () => {
  const up = { a: at(20, 3), b: at(5, 2) };
  assert.deepEqual(ordered(up), [at(5, 2), at(20, 3)]);
  assert.equal(ordered({ a: at(5, 2), b: at(5, 2) }), null);
  assert.deepEqual(lineRange(up, 5, 10), [2, 10]);
  assert.deepEqual(lineRange(up, 12, 6), [0, 6]);
  assert.deepEqual(lineRange(up, 14, 0), [0, 0], "an empty line in between");
  assert.deepEqual(lineRange(up, 20, 10), [0, 3]);
  assert.equal(lineRange(up, 0, 5), null);
  assert.equal(lineRange(up, 30, 5), null);
  assert.equal(lineRange(null, 0, 5), null);
});

test("overlapping ranges cut a line into pieces", () => {
  assert.deepEqual(pieces("abcdef", [{ from: 1, to: 4, cls: "hit" }, { from: 3, to: 99, cls: "sel" }]),
    [{ text: "a", cls: "" }, { text: "bc", cls: "hit" }, { text: "d", cls: "hit sel" }, { text: "ef", cls: "sel" }]);
  assert.deepEqual(pieces("abc", []), [{ text: "abc", cls: "" }]);
  assert.deepEqual(pieces("", []), []);
});

test("words", () => {
  assert.deepEqual(wordAt("el señor_1 va", 5), [3, 10]);
  assert.deepEqual(wordAt("a  b", 2), [2, 3]);
  assert.deepEqual(wordAt("ab", 9), [0, 2]);
});

test("hex columns and bytes", () => {
  const digits = Array.from({ length: 256 }, (_, b) => b.toString(16).toUpperCase().padStart(2, "0"));
  const buf = Uint8Array.from({ length: 10 }, (_, i) => i);
  const text = hexText(buf, 0, 10, 16, digits);
  assert.equal(text.length, 49);
  assert.equal(text.slice(0, 32), "00 01 02 03 04 05 06 07  08 09  ");
  const r = hexRange({ from: 7, to: 9, cls: "x" }, 16);
  assert.equal(text.slice(r.from, r.to), "07  08");
  for (let i = 0; i < 16; i++) assert.equal(hexByte(10 + hexRange({ from: i, to: i + 1 }, 16).from, 8, 16), i);
  assert.equal(hexByte(0, 8, 16), 0);
  assert.equal(hexByte(10 + 50 + 4, 8, 16), 4, "in the characters");
  assert.equal(hexByte(999, 8, 16), 16);
});

test("image zoom", () => {
  assert.equal(zoomStep(1, 1), 1.25);
  assert.equal(zoomStep(1, -1), 0.75);
  assert.equal(zoomStep(0.42, 1), 0.5);
  assert.equal(zoomStep(16, 1), 16);
  assert.equal(fitZoom(2000, 1000, 500, 500), 0.25);
  assert.equal(fitZoom(100, 100, 500, 400), 1);
  assert.equal(fitZoom(100, 100, 500, 400, true), 4);
});
