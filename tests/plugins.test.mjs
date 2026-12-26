import assert from "node:assert/strict";
import { test } from "node:test";
import { isArchiveName, setPluginExtensions, splitArchivePath } from "../src/archives.js";
import { PROTECTED } from "../src/automation-schema.js";
import { compileSet, isWindowSort, parseContent, setPluginFields, sortable } from "../src/columns.js";
import { cleanConnections, ftpShown, ftpTyped } from "../src/ftp.js";
import * as plugins from "../src/plugins.js";

const sum = "0".repeat(64);
const list = [
  { path: "C:\\p\\Iso.wcx64", kind: "wcx", sha256: sum, extensions: ["ISO", "*.img"], pack: true },
  { path: "C:\\p\\Media Info.wdx64", kind: "wdx", sha256: sum, fields: [{ name: "Length", units: ["min", "s"], type: 1 }, { name: "Title", units: [], type: 11 }, { name: "Text", units: [], type: 9 }] },
  { path: "C:\\p\\Registry (x).wfx64", kind: "wfx", sha256: sum },
];

test("a plugin list from the settings is checked, and off unless it says on", () => {
  const p = plugins.cleanPlugins({ on: true, list: [...list, list[0], { path: "C:\\x.wcx64", kind: "wcx", sha256: "short" }, { path: "C:\\x.exe", kind: "exe", sha256: sum }, null] });
  assert.deepEqual(p.list.map((q) => q.name), ["iso", "mediainfo", "Registry x"]);
  assert.deepEqual(p.list[0].extensions, ["iso", "img"]);
  assert.equal(plugins.cleanPlugins(undefined).on, false);
  assert.equal(plugins.cleanPlugins({ on: "yes", list }).on, false);
  assert.deepEqual(plugins.cleanPlugins(p), p);
  assert.deepEqual(Object.keys(plugins.forRust(p).list[0]), ["path", "kind", "sha256", "extensions", "pack"]);
  assert.ok(PROTECTED.includes("plugins")); // not for AI control
});

test("extensions from a detect string and from typing", () => {
  assert.deepEqual(plugins.detectExtensions('MULTIMEDIA & (EXT="TXT" | ext = "md") | EXT="*"'), ["txt", "md"]);
  assert.deepEqual(plugins.typedExtensions("*.Iso, .img  ;iso a/b"), ["iso", "img"]);
});

test("archives of a plugin open like folders, but only while plugins are on", () => {
  const p = plugins.cleanPlugins({ on: true, list });
  setPluginExtensions(plugins.packerExtensions(p));
  assert.ok(isArchiveName("Disk.ISO") && isArchiveName("a.zip") && isArchiveName("a.7z.001"));
  assert.deepEqual(splitArchivePath("C:\\d.iso\\a\\b"), { file: "C:\\d.iso", inner: "a/b" });
  assert.deepEqual(plugins.packFormats(p), [["iso", "ISO (iso)"], ["img", "IMG (iso)"]]);
  assert.deepEqual(plugins.packFormats({ ...p, on: false }), []);
  setPluginExtensions(plugins.packerExtensions({ ...p, on: false }));
  assert.ok(!isArchiveName("Disk.ISO") && isArchiveName("a.rar"));
});

test("fields of a plugin work in custom columns", () => {
  const p = plugins.cleanPlugins({ on: true, list });
  setPluginFields(plugins.pluginFields(p));
  assert.deepEqual(parseContent("[=MediaInfo.Length.s] s, [=mediainfo.Text][=size.k]"), [{ field: "mediainfo.length.s", format: "" }, " s, [=mediainfo.Text]", { field: "size", format: "k" }]);
  const set = compileSet({ name: "x", columns: [{ title: "T", content: "[=mediainfo.Title]" }] });
  assert.deepEqual([set.extras, set.columns[0].sort], [["mediainfo.title"], "col:mediainfo.title"]);
  assert.ok(isWindowSort("col:mediainfo.title") && !isWindowSort("col:other.title"));
  setPluginFields(plugins.pluginFields({ ...p, on: false }));
  assert.deepEqual(parseContent("[=mediainfo.Title]"), ["[=mediainfo.Title]"]);
});

test("values of a plugin as text and to sort by", () => {
  const as = { number: (n) => `#${n}`, date: (ms, day) => `${day ? "day" : "at"} ${ms}` };
  const text = (v) => plugins.valueText(v, as);
  assert.deepEqual([null, 5, 1.23456, true, "a\r\nb", { ms: 1 }, { utc: 2 }].map(text), ["", "#5", "1.235", "Yes", "a b", "day 1", "at 2"]);
  assert.deepEqual([sortable("x", { ms: 7 }), sortable("x", false), sortable("x", null)], [7, 0, null]);
});

test("places of plugins have paths of their own", () => {
  assert.equal(ftpShown("::ftp\\@Registry\\HKLM\\Software"), "\\\\\\Registry\\HKLM\\Software");
  assert.equal(ftpTyped("\\\\\\registry\\HKLM", ["nas", "@Registry"]), "::ftp\\@Registry\\HKLM");
  assert.equal(ftpTyped("\\\\server\\share", ["@server"]), null);
  assert.equal(cleanConnections([{ name: "@Registry", host: "h" }])[0].name, "Registry");
});
