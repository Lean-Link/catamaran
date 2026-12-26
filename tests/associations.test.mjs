import test from "node:test";
import assert from "node:assert/strict";
import { cleanAssociations, commandFor } from "../src/associations.js";

test("the first internal association with a command for the key counts", () => {
  const list = [{ masks: "*.log; *.txt", edit: "ed.exe" }, { masks: "*.txt", open: "o.exe", edit: "never.exe" }, { masks: "", open: "x" }, null];
  assert.equal(commandFor(list, "A.TXT", "edit"), "ed.exe");
  assert.equal(commandFor(list, "a.txt", "open"), "o.exe");
  assert.equal(commandFor(list, "a.txt", "view"), null);
  assert.equal(commandFor(list, "a.md", "edit"), null);
  assert.equal(commandFor(undefined, "a.txt", "open"), null);
  assert.equal(cleanAssociations(list).length, 2);
});
