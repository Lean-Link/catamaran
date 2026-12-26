import test from "node:test";
import assert from "node:assert/strict";
import { parseCount, partCount, partName } from "../src/encoding.js";

test("counts typed for the parts", () => {
  assert.equal(parseCount(" "), null);
  assert.equal(parseCount("5,000"), 5000);
  assert.equal(parseCount("1.000.000"), 1000000);
  for (const bad of ["0", "x", "-3", "1.5"]) assert.ok(Number.isNaN(parseCount(bad)), bad);
});

test("the number of files is the one Rust writes", () => {
  // The same cases as the test in codec.rs.
  assert.equal(partCount(1000, "mime", { lines: 5 }), 4);
  assert.equal(partCount(1000, "uue", { bytes: 400 }), 4);
  assert.equal(partCount(1000, "xxe", { lines: 100, bytes: 1300 }), 2);
  assert.equal(partCount(1000, "uue", { lines: 23 }), 1);
  assert.equal(partCount(1000, "uue", { bytes: 10 }), 0);
  assert.equal(partCount(0, "mime", { lines: 1 }), 1);
  assert.equal(partCount(5e9, "mime"), 1);
  assert.equal(partName("a.bin", "uue", 2, 12), "a.bin.002.uue");
  assert.equal(partName("a.bin", "mime", 1, 1), "a.bin.b64");
});
