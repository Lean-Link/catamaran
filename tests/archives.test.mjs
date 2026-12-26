import test from "node:test";
import assert from "node:assert/strict";
import { cleanPackers, createPasswords, isArchiveName, packerFor, parseSize, splitArchivePath, withFormat } from "../src/archives.js";

test("which names are archives, and paths into them", () => {
  for (const n of ["a.zip", "A.7Z", "x.part2.rar", "x.7z.001", "x.zip.001"]) assert.ok(isArchiveName(n), n);
  for (const n of ["a.zipx", "x.7z.002", "zip", "a.txt.001"]) assert.ok(!isArchiveName(n), n);
  assert.deepEqual(splitArchivePath("C:\\x\\a.7z\\docs\\img\\"), { file: "C:\\x\\a.7z", inner: "docs/img" });
  assert.deepEqual(splitArchivePath("C:\\x\\a.7z.001\\b"), { file: "C:\\x\\a.7z.001", inner: "b" });
  assert.deepEqual(splitArchivePath("C:\\a.zip"), { file: "C:\\a.zip", inner: "" });
  assert.equal(splitArchivePath("C:\\x\\zip\\a.txt"), null);
});

test("sizes of the parts of a split archive", () => {
  assert.equal(parseSize("100 MB"), 100 * 1024 ** 2);
  assert.equal(parseSize("4,7gb"), Math.round(4.7 * 1024 ** 3));
  assert.equal(parseSize("65536"), 65536);
  assert.equal(parseSize("64 KiB"), 65536);
  for (const s of ["", "big", "10 XB", "-1 MB"]) assert.equal(parseSize(s), null, s);
});

test("external packers and formats", () => {
  const list = [{ ext: ".RAR", pack: "rar a", unpack: "" }, { ext: "rar", pack: "x" }, { ext: "", pack: "y" }, { ext: "arj", unpack: "7z x" }];
  assert.deepEqual(cleanPackers(list), [{ ext: "rar", pack: "rar a", unpack: "" }, { ext: "arj", pack: "", unpack: "7z x" }]);
  assert.equal(packerFor(list, "C:\\a.b\\x.rar", "pack").pack, "rar a");
  assert.equal(packerFor(list, "x.rar", "unpack"), null);
  assert.equal(packerFor(undefined, "x.rar", "pack"), null);
  assert.equal(withFormat("C:\\a\\b.zip", "7z", ["zip", "7z"]), "C:\\a\\b.7z");
  assert.equal(withFormat("C:\\a\\v1.2", "7z", ["zip", "7z"]), "C:\\a\\v1.2.7z");
});

test("passwords are asked for until one works, and remembered", async () => {
  const answers = ["bad", "good", null];
  const asked = [];
  const p = createPasswords(async (archive, wrong) => (asked.push(wrong), answers.shift()));
  const work = async (password) => {
    if (password !== "good") throw { kind: "password" };
    return "in";
  };
  assert.equal(await p.run("C:\\A.zip", work), "in");
  assert.equal(await p.run("c:\\a.zip", work), "in");
  assert.deepEqual(asked, [false, true]);
  assert.equal(await p.run("C:\\b.zip", work), null);
  await assert.rejects(p.run("C:\\b.zip", async () => { throw { kind: "other" }; }));
});
