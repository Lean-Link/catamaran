// Comments view helpers (src/comments.js): the one-line form for the Comment column and the
// lookup by name, which must agree with Rust (core/src/comments.rs): any case, the first wins.
import { test } from "node:test";
import assert from "node:assert/strict";
import { commentKey, commentLine, commentMap, folderComments, foldersOf } from "../src/comments.js";

test("commentLine puts a comment on one line", () => {
  assert.equal(commentLine(""), "");
  assert.equal(commentLine(undefined), "");
  assert.equal(commentLine("plain"), "plain");
  assert.equal(commentLine("one\ntwo\r\nthree"), "one · two · three");
  assert.equal(commentLine("  spaced   out \n\n  last  "), "spaced out · last");
});

test("commentMap finds names in any case and keeps the first", () => {
  const map = commentMap([["README.md", "first"], ["readme.MD", "second"], ["My File.txt", "x"]]);
  assert.equal(map.get("readme.md"), "first");
  assert.equal(map.get("my file.txt"), "x");
  assert.equal(map.size, 2);
  assert.equal(commentMap(null).size, 0);
});

test("comments of items from many folders", () => {
  assert.deepEqual(commentKey("C:\\Docs\\Sub\\A.txt"), ["c:\\docs\\sub", "a.txt"]);
  assert.deepEqual(foldersOf(["C:\\Docs\\a", "c:\\docs\\b", "C:\\x.txt", "D:\\y\\z"]), ["C:\\Docs", "C:\\", "D:\\y"]);
  const folders = folderComments([["C:\\", [["X.txt", "root file"]]], ["C:\\Docs", [["a", "one"]]]]);
  const at = (path) => { const [dir, name] = commentKey(path); return folders.get(dir)?.get(name); };
  assert.equal(at("C:\\x.TXT"), "root file");
  assert.equal(at("c:\\DOCS\\A"), "one");
  assert.equal(at("C:\\Docs\\b"), undefined);
  assert.equal(folderComments(null).size, 0);
});
