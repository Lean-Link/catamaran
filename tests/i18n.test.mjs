import assert from "node:assert/strict";
import { afterEach, test } from "node:test";
import { menuText, parseLanguage, t, useTexts } from "../src/i18n.js";
import { collect, isText, literals } from "../scripts/strings.mjs";
import strings from "../src/strings.js";

afterEach(() => useTexts(null));

test("a language file: empty texts stay English, wrong placeholders are refused", () => {
  const f = parseLanguage('\uFEFF{"language":"Nederlands","texts":{"Copy":"Kopiëren","Move":"","{1} of {2}":"{2}: {1}","Up {1}":"Omhoog","x":5}}');
  assert.deepEqual(f, { language: "Nederlands", texts: { Copy: "Kopiëren", "{1} of {2}": "{2}: {1}" }, bad: ["Up {1}"] });
  for (const bad of ["[]", "null", '{"texts":[]}', "no json"]) assert.throws(() => parseLanguage(bad));
});

test("texts, also with something filled in, in any order", () => {
  assert.equal(t("Copy"), "Copy");
  useTexts({ Copy: "Kopiëren", 'Copy "{1}" to:': '"{1}" kopiëren naar:', "Copied {1} file(s) ({2})": "({2}) {1} gekopieerd", "Copied {1}": "{1} klaar", "{1} k": "{1} kB" });
  assert.equal(t("Copy"), "Kopiëren");
  assert.equal(t('Copy "a $& (1).txt" to:'), '"a $& (1).txt" kopiëren naar:');
  assert.equal(t("Copied 3 file(s) (1 KB)"), "(1 KB) 3 gekopieerd"); // the most exact pattern
  assert.equal(t("5 k"), "5 k"); // too little text to be sure
  assert.deepEqual(["constructor", "", null, 5].map(t), ["constructor", "", null, 5]);
});

test("the underlined letter of a translated menu text", () => {
  useTexts({ Files: "&Bestanden", Mark: "Selectie", "A & B": "C & D" });
  assert.deepEqual(menuText("Files"), { text: "Bestanden", at: 0 });
  assert.equal(t("Files"), "Bestanden"); // the same text outside a menu
  assert.deepEqual(menuText("Mark"), { text: "Selectie", at: -1 });
  assert.deepEqual(menuText("A & B"), { text: "C & D", at: -1 });
  assert.deepEqual(menuText("Show"), { text: "Show", at: -1 });
});

test("texts are found in code", () => {
  const code = 'import x from "./Not this.js"; const re = /"not"/; // "nor this"\nask({ title: "Copy", message: `Copy "${n ? `${n} files` : "it"}" to:` + "\\nNow" }); a.className = "big box";';
  const found = literals(code).filter(isText).map((l) => l.text);
  assert.ok(found.includes("Copy") && found.includes('Copy "{1}" to:\nNow'), JSON.stringify(found));
  assert.ok(!found.some((f) => /not|nor|big box/i.test(f)), JSON.stringify(found));
});

test("src/strings.js is up to date (node scripts/strings.mjs)", () => {
  assert.deepEqual(strings, collect());
  for (const s of ["Files", "Use plugins", "New Folder", "OK", 'Copy {1} to:', "files"]) assert.ok(strings.includes(s), s);
});
