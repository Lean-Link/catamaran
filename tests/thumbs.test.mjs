// Thumbnail View's grid and the picture bytes from Rust (src/thumbs.js).
import { test } from "node:test";
import assert from "node:assert/strict";
import { gridLayout, gridRange, gridRows, gridStep, readPictures } from "../src/thumbs.js";

test("the grid fits its columns to the width", () => {
  const g = gridLayout(700, { width: 100, height: 80 }, 15);
  assert.deepEqual(g, { cols: 5, w: 120, h: 126 });
  assert.equal(gridLayout(50, { width: 100, height: 80 }, 15).cols, 1);
  assert.equal(gridLayout(700, { width: "x", height: 9999 }, 15).w, 148);
  assert.equal(gridRows(11, g), 3);
  assert.equal(gridRows(0, g), 0);
});

test("only cells near the ones in sight are drawn", () => {
  const g = { cols: 5, w: 120, h: 100 };
  assert.deepEqual(gridRange(1000, g, 0, 300), [0, 25]);
  assert.deepEqual(gridRange(1000, g, 1000, 300), [40, 75]);
  assert.deepEqual(gridRange(12, g, 0, 300), [0, 12]);
});

test("up and down keep the column", () => {
  const g = { cols: 5 };
  assert.equal(gridStep(7, 1, 23, g), 12);
  assert.equal(gridStep(7, -1, 23, g), 2);
  assert.equal(gridStep(2, -1, 23, g), 2);
  assert.equal(gridStep(19, 1, 23, g), 22); // the last row is short
  assert.equal(gridStep(21, 1, 23, g), 21);
  assert.equal(gridStep(1, 10, 23, g), 22);
});

test("readPictures splits the answer", () => {
  const buf = new ArrayBuffer(8 + 8 + 8 + 4);
  const v = new DataView(buf);
  v.setUint32(8, 1, true);
  v.setUint32(12, 1, true); // 0x0, then 1x1, then nothing
  v.setUint32(16, 0xff0000ff, true);
  const [none, pic, missing] = readPictures(buf.slice(0, 20), 3);
  assert.equal(none, null);
  assert.deepEqual([pic.width, pic.height, ...pic.data], [1, 1, 255, 0, 0, 255]);
  assert.equal(missing, null);
  assert.deepEqual(readPictures([], 1), [null]); // cut short
});
