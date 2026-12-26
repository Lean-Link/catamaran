import test from "node:test";
import assert from "node:assert/strict";
import { dateStyle, formatWithStyle } from "../src/dates.js";

test("dateStyle reads order and separator from Windows short-date patterns", () => {
  assert.deepEqual(dateStyle("dd-MMM-yy"), { order: "dmy", sep: "-" });
  assert.deepEqual(dateStyle("M/d/yyyy"), { order: "mdy", sep: "/" });
  assert.deepEqual(dateStyle("yyyy-MM-dd"), { order: "ymd", sep: "-" });
  assert.deepEqual(dateStyle("dd.MM.yyyy"), { order: "dmy", sep: "." });
  assert.deepEqual(dateStyle("d MMM yyyy"), { order: "dmy", sep: " " });
  assert.deepEqual(dateStyle("yyyy/MM/dd"), { order: "ymd", sep: "/" });
});

test("dateStyle gives null when the pattern is unusable", () => {
  assert.equal(dateStyle(""), null);
  assert.equal(dateStyle(undefined), null);
  assert.equal(dateStyle("MMMM yyyy"), null);
  assert.equal(dateStyle("yyyy'年'M'月'd'日'"), null); // only quoted text between the parts
});

test("formatWithStyle writes numbers and a 24-hour time", () => {
  const d = new Date(2026, 11, 21, 17, 8);
  assert.equal(formatWithStyle(d, { order: "dmy", sep: "-" }), "21-12-2026 17:08");
  assert.equal(formatWithStyle(d, { order: "mdy", sep: "/" }), "12/21/2026 17:08");
  assert.equal(formatWithStyle(new Date(2026, 0, 5, 9, 3), { order: "ymd", sep: "." }), "2026.01.05 09:03");
});
