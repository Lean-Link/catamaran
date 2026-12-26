import test from "node:test";
import assert from "node:assert/strict";
import { parseSize, PART_SIZES } from "../src/units.js";

test("parseSize reads numbers with units", () => {
  assert.equal(parseSize("1000"), 1000);
  assert.equal(parseSize("10 k"), 10240);
  assert.equal(parseSize("650 MB"), 650 * 1024 * 1024);
  assert.equal(parseSize("1,5 GB"), 1.5 * 1024 ** 3);
  assert.equal(parseSize("1.5g"), 1.5 * 1024 ** 3);
  assert.equal(parseSize("700 MB (CD)"), 700 * 1024 * 1024);
  assert.equal(parseSize("1 000 000"), 1_000_000);
  assert.equal(parseSize(" 42 b "), 42);
});

test("parseSize refuses what isn't a size", () => {
  for (const bad of ["", "0", "MB", "-5 MB", "10 TB", "ten", "0.5", null, undefined]) assert.equal(parseSize(bad), null, String(bad));
});

test("every preset is a valid size", () => {
  for (const p of PART_SIZES) assert.ok(parseSize(p) > 0, p);
});
