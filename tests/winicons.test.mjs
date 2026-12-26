import test from "node:test";
import assert from "node:assert/strict";
import { iconPixels, overlayBatch } from "../src/winicons.js";

test("icon pictures fit the size and the screen's scaling", () => {
  assert.equal(iconPixels(16, 1), 16);
  assert.equal(iconPixels(16, 1.25), 16); // as before: 16 px pictures up to 150 %
  assert.equal(iconPixels(16, 1.5), 32);
  assert.equal(iconPixels(24, 1), 32);
  assert.equal(iconPixels(32, 1), 32);
  assert.equal(iconPixels(48, 1), 48);
  assert.equal(iconPixels(48, 2), 48);
});

test("each file in sight is asked for once, in batches", () => {
  const asked = new Set(["b"]);
  assert.deepEqual(overlayBatch(["a", "b", "c", "d"], asked, 2), ["a", "c"]);
  assert.deepEqual(overlayBatch(["a", "b", "c", "d"], asked, 2), ["d"]);
  assert.deepEqual(overlayBatch(["a", "b", "c", "d"], asked, 2), []);
});
