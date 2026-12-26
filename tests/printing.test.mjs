import test from "node:test";
import assert from "node:assert/strict";
import { readText, sections, totals } from "../src/printing.js";

const hit = (rel, isDir = false) => {
  const name = rel.split("\\").pop();
  const dot = isDir ? -1 : name.lastIndexOf(".");
  return { rel, isDir, name: dot > 0 ? rel.slice(0, rel.length - (name.length - dot)) : rel, ext: dot > 0 ? name.slice(dot + 1) : "", size: isDir ? 0 : 10 };
};

test("a list with subfolders is cut into folders, parents first", () => {
  const got = sections([hit("src\\img\\a.png"), hit("b.txt"), hit("src", true), hit("src-old\\x"), hit("src\\main.rs"), hit("src\\img", true)]);
  assert.deepEqual(got.map((s) => [s.folder, s.items.map((i) => [i.name, i.ext])]), [
    ["", [["b", "txt"], ["src", ""]]],
    ["src", [["main", "rs"], ["img", ""]]],
    ["src\\img", [["a", "png"]]],
    ["src-old", [["x", ""]]],
  ]);
  assert.deepEqual(totals([hit("a.x"), hit("b", true), hit("c")]), { files: 2, dirs: 1, bytes: 20 });
});

test("a file's text is read in pages, and long ones are cut", async () => {
  const total = 1200;
  const call = async (cmd, { offset, count }) => {
    const lines = Array.from({ length: Math.min(count, total - offset) }, (_, i) => ({ text: `line ${offset + i}` }));
    return { lines, next: offset + lines.length, eof: offset + lines.length >= total };
  };
  const { text, more } = await readText(call, "x", { textStart: 0, encoding: "utf8" });
  assert.equal(text.split("\n").length, total);
  assert.equal(text.split("\n").at(-1), "line 1199");
  assert.equal(more, false);
  const endless = await readText(async (c, { offset }) => ({ lines: Array(500).fill({ text: "x" }), next: offset + 500, eof: false }), "x", { textStart: 0 });
  assert.equal(endless.more, true);
});
