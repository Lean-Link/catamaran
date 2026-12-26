import test from "node:test";
import assert from "node:assert/strict";
import { advancedInUse, archivesIgnored, cleanSearches, completeForm, DEFAULT_FORM, describeForm, saveSearch, specOf } from "../src/searchform.js";

test("an untouched form searches every name", () => {
  const spec = specOf({ ...DEFAULT_FORM, root: ' "C:\\My files" ' });
  assert.equal(spec.root, "C:\\My files");
  assert.deepEqual([spec.mask, spec.text, spec.depth, spec.minSize, spec.newerThan, spec.archives], ["*", "", null, null, null, false]);
  assert.deepEqual(spec.duplicates, { name: false, size: false, contents: false });
  assert.ok(Object.values(spec.attributes).every((v) => v === null));
  assert.deepEqual(advancedInUse(DEFAULT_FORM), []);
});

test("sizes, days, attributes and duplicates", () => {
  const form = { ...DEFAULT_FORM, minSize: "1,5", minUnit: "m", maxSize: "x", after: "2026-01-02", before: "2026-01-02", hidden: "yes", readonly: "no", dup: true, depth: "2", text: "abc" };
  const spec = specOf(form);
  assert.equal(spec.minSize, 1.5 * 1024 * 1024);
  assert.equal(spec.maxSize, null);
  assert.equal(spec.olderThan - spec.newerThan, 24 * 3600 * 1000 - 1);
  assert.deepEqual([spec.attributes.hidden, spec.attributes.readonly, spec.attributes.system], [true, false, null]);
  assert.deepEqual(spec.duplicates, { name: false, size: true, contents: true });
  assert.equal(spec.depth, 2);
  assert.equal(spec.text, "", "the text counts only while its box is ticked");
  assert.deepEqual(advancedInUse(form), ["size", "date", "attributes", "duplicates"]);
});

test("archives can't be searched for everything", () => {
  assert.equal(archivesIgnored({ ...DEFAULT_FORM, dup: true }), "");
  assert.equal(archivesIgnored({ ...DEFAULT_FORM, archives: true }), "");
  assert.equal(archivesIgnored({ ...DEFAULT_FORM, archives: true, dup: true, comment: "x" }), "Archives are not searched together with comments and duplicates.");
});

test("saved searches: one per name, damaged ones dropped", () => {
  let list = saveSearch([], "Big", { ...DEFAULT_FORM, minSize: "10" });
  list = saveSearch(list, "all", DEFAULT_FORM);
  list = saveSearch(list, " big ", { ...DEFAULT_FORM, minSize: "20" });
  assert.deepEqual(list.map((s) => [s.name, s.form.minSize]), [["all", ""], ["big", "20"]]);
  assert.deepEqual(cleanSearches([{ name: "x", form: { mask: 5, text: "t", evil: 1 } }, { name: " " }, null]), [{ name: "x", form: { ...DEFAULT_FORM, text: "t" } }]);
  assert.deepEqual(completeForm(null), DEFAULT_FORM);
});

test("titles", () => {
  assert.equal(describeForm({ ...DEFAULT_FORM, mask: "*.rs", useText: true, text: "fn" }), 'Search results: *.rs containing "fn"');
});
