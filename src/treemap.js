// Treemap layout for the Space Map pane (spacemap.js): pure functions, no page needed
// (tests/treemap.test.mjs).

/**
 * Squarified treemap (Bruls, Huizing, van Wijk): fills the rectangle with one block per size,
 * areas in proportion, blocks as square as they come. `sizes` should run biggest first.
 * Returns one { x, y, w, h } per size, in the same order (a size of 0 gets an empty block).
 */
export function squarify(sizes, x, y, w, h) {
  const n = sizes.length;
  const out = Array.from({ length: n }, () => ({ x, y, w: 0, h: 0 }));
  const total = sizes.reduce((a, b) => a + Math.max(0, b), 0);
  if (!(total > 0) || !(w > 0) || !(h > 0)) return out;
  const k = (w * h) / total; // screen area per unit of size
  let i = 0;
  while (i < n && sizes[i] > 0) {
    // Take items into a row along the shorter side for as long as that makes its worst block squarer.
    const side = Math.min(w, h);
    let sum = 0, min = Infinity, max = 0, best = Infinity, j = i;
    while (j < n && sizes[j] > 0) {
      const a = sizes[j] * k;
      const s = sum + a, lo = Math.min(min, a), hi = Math.max(max, a);
      const worst = Math.max((side * side * hi) / (s * s), (s * s) / (side * side * lo));
      if (j > i && worst > best) break;
      sum = s; min = lo; max = hi; best = worst;
      j++;
    }
    const thick = sum / side;
    let off = 0;
    for (let m = i; m < j; m++) {
      const len = (sizes[m] * k) / thick;
      out[m] = w >= h ? { x, y: y + off, w: thick, h: len } : { x: x + off, y, w: len, h: thick };
      off += len;
    }
    if (w >= h) { x += thick; w -= thick; } else { y += thick; h -= thick; }
    i = j;
  }
  return out;
}

export const MAP_DEFAULTS = {
  head: 15, // height of a folder's name strip
  pad: 2, // room around a folder's contents
  headMinW: 56, headMinH: 34, // a folder smaller than this shows no name strip
  minSide: 3, // contents aren't laid out inside anything thinner
  free: 0, // free space of the drive in bytes, as a block of its own (0: none)
};

/**
 * Lays a view of the space map (the `node` of Rust's spacemap::View) into a w × h rectangle.
 * Returns the blocks in painting order, a folder before its contents:
 *   { x, y, w, h, depth, kind: "dir" | "file" | "rest" | "free", head, path, node }
 * `path` holds the names from the view's folder down (empty for the folder itself; for a
 * "rest" block, its folder's path). `head` says whether a folder shows its name strip.
 * The view's own folder (depth 0) fills the rectangle and has no strip or padding.
 * `opts.free` (bytes): the drive's free space, shown as one more block beside the folder's
 * items (kind "free", node { name: "Free space", size }).
 */
export function layoutMap(node, w, h, opts = {}) {
  const o = { ...MAP_DEFAULTS, ...opts };
  const blocks = [];
  const place = (n, r, depth, path) => {
    const head = depth > 0 && r.w >= o.headMinW && r.h >= o.headMinH;
    blocks.push({ ...r, depth, kind: n.dir ? "dir" : "file", head, path, node: n });
    if (!n.dir) return;
    const pad = depth > 0 ? o.pad : 0;
    const inner = { x: r.x + pad, y: r.y + pad + (head ? o.head : 0), w: r.w - 2 * pad, h: r.h - 2 * pad - (head ? o.head : 0) };
    if (inner.w < o.minSide || inner.h < o.minSide) return;
    // The summed-up small items take their place among the shown ones by size.
    const items = (n.children ?? []).map((c) => ({ size: c.size, node: c }));
    if (n.restSize > 0) {
      const rest = { size: n.restSize, rest: true };
      const at = items.findIndex((it) => it.size < rest.size);
      items.splice(at === -1 ? items.length : at, 0, rest);
    }
    if (depth === 0 && o.free > 0) {
      const free = { size: o.free, free: true };
      const at = items.findIndex((it) => it.size < free.size);
      items.splice(at === -1 ? items.length : at, 0, free);
    }
    const rects = squarify(items.map((it) => it.size), inner.x, inner.y, inner.w, inner.h);
    items.forEach((it, i) => {
      const rect = rects[i];
      if (!(rect.w > 0 && rect.h > 0)) return;
      if (it.free) blocks.push({ ...rect, depth: 1, kind: "free", head: false, path: [], node: { name: "Free space", size: it.size } });
      else if (it.rest) blocks.push({ ...rect, depth: depth + 1, kind: "rest", head: false, path, node: n });
      else place(it.node, rect, depth + 1, [...path, it.node.name]);
    });
  };
  if (w > 0 && h > 0) place(node, { x: 0, y: 0, w, h }, 0, []);
  return blocks;
}

/** The index of the innermost block at a point, or -1 (blocks as `layoutMap` returns them). */
export function blockAt(blocks, x, y) {
  for (let i = blocks.length - 1; i >= 0; i--) {
    const b = blocks[i];
    if (x >= b.x && x < b.x + b.w && y >= b.y && y < b.y + b.h) return i;
  }
  return -1;
}

/**
 * The names from folder `root` down to `path`, or null when `path` isn't inside it (or is
 * it). Compares without case, with either separator.
 */
export function relativeNames(root, path) {
  const parts = (s) => (s ?? "").split(/[\\/]+/).filter(Boolean);
  const a = parts(root), b = parts(path);
  if (b.length <= a.length) return null;
  for (let i = 0; i < a.length; i++) if (a[i].toLowerCase() !== b[i].toLowerCase()) return null;
  return b.slice(a.length);
}

/**
 * The block that stands for the item at `names` (below the view's folder): the item's own
 * block, or the innermost shown folder that holds it. -1: none (not in this view).
 */
export function blockFor(blocks, names) {
  let found = -1, depth = 0;
  for (let i = 0; i < blocks.length; i++) {
    const b = blocks[i];
    if (b.kind === "rest" || b.kind === "free" || b.path.length <= depth || b.path.length > names.length) continue;
    if (b.path.every((name, k) => name.toLowerCase() === names[k].toLowerCase())) {
      found = i;
      depth = b.path.length;
    }
  }
  return found;
}
