// The command palette's matching and list (src/palette-match.js), on the real Options pages.
// Run: `npm.cmd test` (node --test).
import { test } from "node:test";
import assert from "node:assert/strict";
import { PAGES } from "../src/options.js";
import { COLOR_FIELDS } from "../src/colors.js";
import { buildSchema } from "../src/automation-schema.js";
import { fuzzyScore, matchEntry, rankEntries, buildEntries } from "../src/palette-match.js";

const commands = {
  swap: ["Swap panels", "Ctrl+U", () => {}],
  space: ["Calculate occupied space", "", () => {}],
  spacemap: ["Space Map panel: the other panel shows what takes the space in this folder", "Ctrl+Shift+Q", () => {}],
  spacemapin: ["Space Map: look inside the folder that holds the item under the cursor", "Ctrl+Shift+PageDown", () => {}],
  theme: ["Dark ↔ Normal", "", () => {}],
  hotlist: ["Directory hotlist", "Ctrl+D", () => {}],
  palette: ["Command palette", "Ctrl+Shift+P", () => {}],
};
const schema = buildSchema({ pages: PAGES, colorFields: COLOR_FIELDS, commands });
const entries = buildEntries({
  schema, hotlist: ["D:\\Media\\Photos", "C:\\Projects"], recentFolders: ["C:\\Projects", "C:\\Windows\\System32"],
  keys: { "Ctrl+Shift+A": "swap", "Ctrl+D": "" }, skip: ["palette"],
});
const labels = (query, options) => rankEntries(query, entries, options).map((r) => r.entry.label);
const ids = (query, options) => rankEntries(query, entries, options).map((r) => r.entry.id);

test("letters must appear in order", () => {
  assert.equal(fuzzyScore("abc", "a-b-c").positions.join(), "0,2,4");
  assert.equal(fuzzyScore("cab", "a-b-c"), null);
  assert.equal(fuzzyScore("longer than the text", "short"), null);
  assert.deepEqual(fuzzyScore("", "anything"), { score: 0, positions: [] });
});

test("case doesn't matter and the matched letters are reported", () => {
  const hit = fuzzyScore("SPA", "Space Map");
  assert.deepEqual(hit.positions, [0, 1, 2]);
  assert.deepEqual(fuzzyScore("sm", "Space Map").positions, [0, 6]);
});

test("word starts score higher than letters inside words", () => {
  assert.ok(fuzzyScore("sm", "Space Map").score > fuzzyScore("sm", "Costume").score);
  assert.ok(fuzzyScore("ft", "Folder tabs").score > fuzzyScore("ft", "After").score);
  assert.ok(fuzzyScore("nt", "newTab").score > fuzzyScore("nt", "intent").score, "a capital inside a word starts one");
});

test("letters together beat letters apart, and the start of the text beats a later word", () => {
  assert.ok(fuzzyScore("spa", "Space Map").score > fuzzyScore("spa", "Swap panels").score);
  assert.ok(fuzzyScore("spa", "Space Map").score > fuzzyScore("spa", "Calculate occupied space").score);
  assert.ok(fuzzyScore("tab", "Tab").score > fuzzyScore("tab", "Tabstops and data formats").score, "shorter wins");
});

test("every word of the query must match; the detail counts too, but less", () => {
  const entry = { label: "Photos", hint: "D:\\Media\\Photos" };
  assert.ok(matchEntry("photos media", entry));
  assert.equal(matchEntry("photos music", entry), null);
  assert.deepEqual(matchEntry("media", entry).positions, [], "nothing to highlight in the label");
  assert.ok(matchEntry("photos", entry).score > matchEntry("media", entry).score);
});

test("'spa' finds the Space Map commands first", () => {
  const top = ids("spa").slice(0, 2);
  assert.deepEqual(top.sort(), ["cmd:spacemap", "cmd:spacemapin"]);
  assert.ok(ids("spa").includes("cmd:space"));
});

test("'dark' finds the colour mode option, with its page", () => {
  const hits = rankEntries("dark", entries);
  const mode = hits.find((r) => r.entry.id === "opt:colors.mode");
  assert.ok(mode, "colors.mode is listed");
  assert.ok(hits.indexOf(mode) < 3, `colors.mode is near the top (at ${hits.indexOf(mode)})`);
  assert.equal(mode.entry.pageId, "color");
  assert.match(mode.entry.detail, /^Options > Color/);
});

test("planned options are listed as planned, below what can be used", () => {
  // A page of its own, so the test doesn't depend on which real rows are still to be built.
  const pages = [...PAGES, { id: "later", title: "Later", parent: null, groups: [{ title: "Later", items: [{ type: "planned", label: "Drive robots" }] }] }];
  const list = buildEntries({ schema: buildSchema({ pages, colorFields: COLOR_FIELDS, commands }), hotlist: [], recentFolders: [], keys: {}, skip: [] });
  const planned = list.filter((e) => e.kind === "planned");
  assert.ok(planned.some((e) => e.label === "Drive robots"));
  assert.ok(planned.every((e) => e.pageId && pages.some((p) => p.id === e.pageId)), "each knows its page");
  const hits = rankEntries("drive", list);
  assert.ok(hits.some((r) => r.entry.kind === "planned" && r.entry.label === "Drive robots"));
  assert.notEqual(hits[0].entry.kind, "planned");
});

test("folders: the hotlist, then recent folders that aren't in it", () => {
  const folders = entries.filter((e) => e.path);
  assert.deepEqual(folders.map((e) => [e.kind, e.label, e.path]), [
    ["hotlist", "Photos", "D:\\Media\\Photos"], ["hotlist", "Projects", "C:\\Projects"], ["folder", "System32", "C:\\Windows\\System32"],
  ]);
  assert.equal(labels("photos")[0], "Photos");
  assert.ok(ids("windows").includes("folder:C:\\Windows\\System32"), "found by its path");
});

test("commands show the user's own key; a key switched off isn't shown; skipped ones are left out", () => {
  const byId = Object.fromEntries(entries.map((e) => [e.id, e]));
  assert.equal(byId["cmd:swap"].detail, "Ctrl+Shift+A");
  assert.equal(byId["cmd:hotlist"].detail, "");
  assert.equal(byId["cmd:spacemap"].detail, "Ctrl+Shift+Q");
  assert.equal(byId["cmd:palette"], undefined);
  assert.equal(new Set(entries.map((e) => e.id)).size, entries.length, "ids are unique");
});

test("an empty box lists the recently used entries first, then everything", () => {
  const recent = ["opt:colors.mode", "gone:entry", "cmd:spacemap"];
  const all = ids("", { recent });
  assert.deepEqual(all.slice(0, 3), ["opt:colors.mode", "cmd:spacemap", "cmd:swap"]);
  assert.equal(all.length, entries.length);
  assert.equal(new Set(all).size, all.length);
  assert.equal(ids("   ", { recent })[0], "opt:colors.mode");
});

test("the limit caps the list", () => {
  assert.equal(rankEntries("o", entries, { limit: 5 }).length, 5);
});
