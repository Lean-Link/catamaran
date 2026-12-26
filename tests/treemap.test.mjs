import test from "node:test";
import assert from "node:assert/strict";
import { squarify, layoutMap, blockAt, blockFor, relativeNames } from "../src/treemap.js";

const area = (r) => r.w * r.h;
const near = (a, b, eps = 1e-6) => Math.abs(a - b) <= eps * Math.max(1, Math.abs(a), Math.abs(b));
const inside = (r, o, eps = 1e-6) => r.x >= o.x - eps && r.y >= o.y - eps && r.x + r.w <= o.x + o.w + eps && r.y + r.h <= o.y + o.h + eps;
const overlap = (a, b, eps = 1e-6) => a.x < b.x + b.w - eps && b.x < a.x + a.w - eps && a.y < b.y + b.h - eps && b.y < a.y + a.h - eps;

test("squarify: areas follow the sizes and fill the rectangle", () => {
  const sizes = [6, 6, 4, 3, 2, 2, 1];
  const rects = squarify(sizes, 10, 20, 600, 400);
  const total = sizes.reduce((a, b) => a + b);
  rects.forEach((r, i) => assert.ok(near(area(r), (sizes[i] / total) * 600 * 400), `block ${i}`));
  assert.ok(near(rects.reduce((a, r) => a + area(r), 0), 600 * 400));
  const box = { x: 10, y: 20, w: 600, h: 400 };
  rects.forEach((r) => assert.ok(inside(r, box)));
  for (let i = 0; i < rects.length; i++) for (let j = i + 1; j < rects.length; j++) assert.ok(!overlap(rects[i], rects[j]), `${i} over ${j}`);
});

test("squarify: equal sizes in a square give square blocks", () => {
  const rects = squarify([1, 1, 1, 1], 0, 0, 100, 100);
  rects.forEach((r) => assert.ok(near(r.w, 50) && near(r.h, 50)));
});

test("squarify: blocks stay reasonably square", () => {
  const sizes = Array.from({ length: 40 }, (_, i) => 100 - i * 2);
  const rects = squarify(sizes, 0, 0, 800, 500);
  const ratios = rects.map((r) => Math.max(r.w / r.h, r.h / r.w));
  assert.ok(Math.max(...ratios) < 4, `worst ratio ${Math.max(...ratios)}`);
});

test("squarify: nothing to lay out", () => {
  assert.deepEqual(squarify([], 0, 0, 10, 10), []);
  assert.ok(squarify([0, 0], 0, 0, 10, 10).every((r) => area(r) === 0));
  assert.ok(squarify([5], 0, 0, 0, 10).every((r) => area(r) === 0));
  const mixed = squarify([4, 0], 0, 0, 10, 10);
  assert.ok(near(area(mixed[0]), 100));
  assert.equal(area(mixed[1]), 0);
});

const view = {
  name: "C:\\data", size: 1000, dir: true, files: 9, restSize: 50, restCount: 3,
  children: [
    { name: "Video", size: 600, dir: true, files: 3, restSize: 100, restCount: 2, children: [{ name: "film.mkv", size: 500, dir: false, files: 1 }] },
    { name: "big.iso", size: 250, dir: false, files: 1 },
    { name: "Docs", size: 100, dir: true, files: 2 },
  ],
};

test("layoutMap: folders hold their contents, the rest gets a block", () => {
  const blocks = layoutMap(view, 800, 600);
  assert.deepEqual(blocks[0], { x: 0, y: 0, w: 800, h: 600, depth: 0, kind: "dir", head: false, path: [], node: view });
  const by = (name) => blocks.find((b) => b.kind !== "rest" && b.path.at(-1) === name);
  const video = by("Video"), film = by("film.mkv"), iso = by("big.iso");
  assert.ok(video.head, "a big folder shows its name strip");
  assert.ok(inside(film, video));
  assert.ok(film.y >= video.y + 15, "below the name strip");
  assert.deepEqual(film.path, ["Video", "film.mkv"]);
  assert.equal(film.depth, 2);
  assert.equal(iso.kind, "file");
  // The root has no padding: its items share its whole area by size.
  assert.ok(near(area(video), 0.6 * 800 * 600));
  assert.ok(near(area(iso), 0.25 * 800 * 600));
  const rests = blocks.filter((b) => b.kind === "rest");
  assert.equal(rests.length, 2);
  assert.ok(rests.some((b) => b.depth === 1 && b.path.length === 0 && near(area(b), 0.05 * 800 * 600)));
  assert.ok(rests.some((b) => b.depth === 2 && b.path[0] === "Video" && inside(b, video)));
  // A folder comes before what it holds.
  assert.ok(blocks.indexOf(video) < blocks.indexOf(film));
});

test("layoutMap: small folders show no strip and tiny ones no contents", () => {
  const small = layoutMap(view, 90, 60);
  assert.ok(small.filter((b) => b.depth > 0 && b.kind === "dir").every((b) => !b.head));
  assert.deepEqual(layoutMap(view, 0, 100), []);
  const tiny = layoutMap(view, 6, 6);
  assert.ok(!tiny.some((b) => b.depth === 2), "nothing is laid out inside a 3 px folder");
});

test("layoutMap: the drive's free space is a block beside the folder's items", () => {
  const blocks = layoutMap(view, 800, 600, { free: 1000 });
  const free = blocks.filter((b) => b.kind === "free");
  assert.equal(free.length, 1);
  assert.deepEqual(free[0].node, { name: "Free space", size: 1000 });
  assert.ok(near(area(free[0]), 0.5 * 800 * 600), "as much free as used: half the map");
  const video = blocks.find((b) => b.path.at(-1) === "Video" && b.kind === "dir");
  assert.ok(near(area(video), 0.3 * 800 * 600));
  assert.ok(!overlap(free[0], video));
  assert.equal(blockFor(blocks, ["Video", "film.mkv"]) > 0, true);
  assert.ok(!layoutMap(view, 800, 600).some((b) => b.kind === "free"));
  // Only at the top: a folder further down gets none.
  assert.equal(blocks.filter((b) => b.kind === "free" && b.depth !== 1).length, 0);
});

test("blockAt finds the innermost block", () => {
  const blocks = layoutMap(view, 800, 600);
  const film = blocks.find((b) => b.path.at(-1) === "film.mkv");
  assert.equal(blocks[blockAt(blocks, film.x + film.w / 2, film.y + film.h / 2)], film);
  const video = blocks.find((b) => b.path.at(-1) === "Video" && b.kind === "dir");
  assert.equal(blocks[blockAt(blocks, video.x + 20, video.y + 5)], video, "the name strip is the folder");
  assert.equal(blockAt(blocks, -1, 5), -1);
  assert.equal(blockAt(blocks, 800, 5), -1);
});

test("relativeNames: the names below a folder", () => {
  assert.deepEqual(relativeNames("C:\\data", "c:\\DATA\\Video\\film.mkv"), ["Video", "film.mkv"]);
  assert.deepEqual(relativeNames("C:\\", "C:\\x"), ["x"]);
  assert.deepEqual(relativeNames("/home/me/", "/home/me/a/b"), ["a", "b"]);
  assert.equal(relativeNames("C:\\data", "C:\\data"), null);
  assert.equal(relativeNames("C:\\data", "C:\\database\\x"), null);
  assert.equal(relativeNames("C:\\data\\x", "C:\\data"), null);
  assert.equal(relativeNames("C:\\data", "D:\\data\\x"), null);
});

test("blockFor: an item's own block, or the innermost shown folder holding it", () => {
  const blocks = layoutMap(view, 800, 600);
  const name = (i) => (i === -1 ? null : blocks[i].path.join("/"));
  assert.equal(name(blockFor(blocks, ["Video", "film.mkv"])), "Video/film.mkv");
  assert.equal(name(blockFor(blocks, ["video", "FILM.MKV"])), "Video/film.mkv");
  assert.equal(name(blockFor(blocks, ["Video", "clip.mp4"])), "Video", "a file too small to show: its folder");
  assert.equal(name(blockFor(blocks, ["Docs", "deep", "x.txt"])), "Docs");
  assert.equal(blockFor(blocks, ["elsewhere.txt"]), -1);
  assert.equal(blockFor(blocks, []), -1);
});
