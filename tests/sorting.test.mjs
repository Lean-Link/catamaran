// Sorting of file lists (src/sorting.js): same order as the plain version it replaced, which
// mirrored Rust's natural_cmp, on fixed cases and on many generated names.
import { test } from "node:test";
import assert from "node:assert/strict";
import { naturalCompare, sortItems, sortKey } from "../src/sorting.js";

// The previous implementation (main.js before the speed-up), kept as the reference.
function plainCompare(x, y) {
  const a = x.toLowerCase(), b = y.toLowerCase();
  const fold = (s) => s.normalize("NFD").replace(/\p{M}/gu, "");
  return plainChars(fold(a), fold(b)) || plainChars(a, b);
}
function plainChars(x, y) {
  const a = Array.from(x), b = Array.from(y);
  const digit = (c) => c >= "0" && c <= "9";
  let i = 0, j = 0;
  while (i < a.length && j < b.length) {
    if (digit(a[i]) && digit(b[j])) {
      const si = i, sj = j;
      while (i < a.length && digit(a[i])) i++;
      while (j < b.length && digit(b[j])) j++;
      const da = a.slice(si, i).join("").replace(/^0+/, ""), db = b.slice(sj, j).join("").replace(/^0+/, "");
      const ord = da.length - db.length || (da < db ? -1 : da > db ? 1 : 0) || (i - si) - (j - sj);
      if (ord) return Math.sign(ord);
    } else {
      if (a[i] !== b[j]) return a[i].codePointAt(0) < b[j].codePointAt(0) ? -1 : 1;
      i++;
      j++;
    }
  }
  return Math.sign((a.length - i) - (b.length - j));
}

test("fixed cases", () => {
  const sorted = (names) => [...names].sort(naturalCompare);
  assert.deepEqual(sorted(["file10", "file2", "File1"]), ["File1", "file2", "file10"]);
  assert.deepEqual(sorted(["a010", "a10", "a9"]), ["a9", "a10", "a010"]); // fewer leading zeros first
  assert.deepEqual(sorted(["éa", "eb", "ea"]), ["ea", "éa", "eb"]); // accents only break ties
  assert.deepEqual(sorted(["0", "00", "000"]), ["0", "00", "000"]);
  assert.deepEqual(sorted(["x_", "x-", "x"]), ["x", "x-", "x_"]);
  assert.equal(naturalCompare("Résumé", "resume"), 1);
  assert.equal(naturalCompare("ABC", "abc"), 0);
  assert.equal(naturalCompare("😀1", "😀01"), -1); // astral characters count as one
});

test("same order as the plain version on generated names", () => {
  let seed = 12345;
  const rand = (n) => ((seed = (seed * 1103515245 + 12345) & 0x7fffffff) % n);
  const alphabet = ["a", "B", "z", "é", "E", "ñ", "0", "1", "007", "9", "42", " ", "-", "_", ".", "ü", "Ü", "ß", "😀", "\uFB01", "가", "Ω", "ω"];
  const names = [];
  for (let k = 0; k < 3000; k++) {
    let s = "";
    for (let n = 1 + rand(6); n > 0; n--) s += alphabet[rand(alphabet.length)];
    names.push(s);
  }
  for (let k = 0; k < 20000; k++) {
    const x = names[rand(names.length)], y = names[rand(names.length)];
    assert.equal(naturalCompare(x, y), plainCompare(x, y), `${JSON.stringify(x)} vs ${JSON.stringify(y)}`);
  }
});

test("sortItems: groups, directions, folder rules", () => {
  const e = (name, ext, extra = {}) => ({ name, ext, isDir: false, size: 0, modified: 0, ...extra });
  const up = { name: "..", ext: "", isDir: true, up: true };
  const list = [e("b", "txt", { size: 5, modified: 2 }), e("a", "md", { size: 9, modified: 1 }), e("D", "", { isDir: true }), up, e("c", "", { isDir: true })];
  const names = (l) => l.map((x) => (x.up ? ".." : x.name));
  assert.deepEqual(names(sortItems(list, { by: "name", desc: false, dirsByName: true })), ["..", "c", "D", "a", "b"]);
  assert.deepEqual(names(sortItems(list, { by: "name", desc: true, dirsByName: true })), ["..", "D", "c", "b", "a"]);
  assert.deepEqual(names(sortItems(list, { by: "size", desc: false, dirsByName: true })), ["..", "c", "D", "a", "b"]);
  assert.deepEqual(names(sortItems(list, { by: "time", desc: false, dirsByName: true })), ["..", "c", "D", "b", "a"]);
  assert.deepEqual(names(sortItems(list, { by: "ext", desc: false, dirsByName: true })), ["..", "c", "D", "a", "b"]);
  assert.deepEqual(names(sortItems(list, { by: "none", desc: false, dirsByName: true })), ["..", "D", "c", "b", "a"]);
  assert.notEqual(sortKey({ by: "name", desc: false, dirsByName: true }), sortKey({ by: "name", desc: true, dirsByName: true }));
});

test("entries stay plain data", () => {
  const list = [{ name: "b", ext: "", isDir: false }, { name: "a", ext: "", isDir: false }];
  sortItems(list, { by: "name", desc: false, dirsByName: true });
  assert.deepEqual(Object.keys(list[0]), ["name", "ext", "isDir"]);
});

test("sorting by a value from outside the listing (comments, custom columns)", () => {
  const e = (name, isDir = false) => ({ name, ext: "", isDir, size: 0, modified: 0 });
  const values = { a: "Beta 10", b: null, c: "beta 2", d: "Zulu", dir1: "x", dir2: "a" };
  const list = [e("a"), e("b"), e("c"), e("dir2", true), e("dir1", true)];
  const names = (spec) => sortItems(list, { by: "comment", value: (x) => values[x.name], ...spec }).map((x) => x.name).join(" ");
  assert.equal(names({ desc: false, dirsByName: true }), "dir1 dir2 c a b");
  assert.equal(names({ desc: true, dirsByName: false }), "dir1 dir2 a c b"); // without a comment: last either way
  assert.equal(names({ desc: false, dirsByName: false }), "dir2 dir1 c a b");
  const sizes = { a: 5, b: 7, c: null };
  assert.equal(sortItems(list.slice(0, 3), { by: "col:dimensions", desc: false, value: (x) => sizes[x.name] }).map((x) => x.name).join(""), "bac"); // largest first
});
