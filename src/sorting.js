// File-list sorting, the same rules as Rust's `sort_entries` / `natural_cmp` in fs_ops.rs (which
// has the unit tests for the rules themselves; tests/sorting.test.mjs checks this file against
// them and against the plain version below).
//
// Speed: a comparison sort calls the comparison about n·log2(n) times (1.7 million times for
// 100 000 names). The plain version lower-cased, accent-folded and split each name into
// characters on every call; here that is done once per name (`keysOf`, cached per entry), and
// digit runs are compared in place, so a comparison allocates nothing.

/** Case- and accent-insensitive natural order of two strings (`file2` before `file10`, `é` with `e`). */
export function naturalCompare(x, y) {
  const [fa, la] = naturalKey(x);
  const [fb, lb] = naturalKey(y);
  return compareCodes(fa, fb) || compareCodes(la, lb);
}

/** [accent-folded code points, lower-case code points]: letters without accents decide first. */
export function naturalKey(s) {
  const lower = s.toLowerCase();
  const folded = lower.normalize("NFD").replace(/\p{M}/gu, "");
  const codes = (t) => Array.from(t, (c) => c.codePointAt(0));
  const l = codes(lower);
  return [folded === lower ? l : codes(folded), l];
}

const isDigit = (c) => c >= 48 && c <= 57;

/** Natural order of two code-point arrays: digit runs by value, fewer leading zeros first when equal. */
export function compareCodes(a, b) {
  let i = 0, j = 0;
  while (i < a.length && j < b.length) {
    if (isDigit(a[i]) && isDigit(b[j])) {
      const si = i, sj = j;
      while (i < a.length && isDigit(a[i])) i++;
      while (j < b.length && isDigit(b[j])) j++;
      let za = si, zb = sj; // first digit that isn't a leading zero
      while (za < i && a[za] === 48) za++;
      while (zb < j && b[zb] === 48) zb++;
      const la = i - za, lb = j - zb;
      if (la !== lb) return la < lb ? -1 : 1;
      for (let k = 0; k < la; k++) if (a[za + k] !== b[zb + k]) return a[za + k] < b[zb + k] ? -1 : 1;
      const zeros = (i - si) - (j - sj);
      if (zeros) return zeros < 0 ? -1 : 1;
    } else {
      if (a[i] !== b[j]) return a[i] < b[j] ? -1 : 1;
      i++;
      j++;
    }
  }
  return Math.sign((a.length - i) - (b.length - j));
}

// Keys per entry, computed on first use. A WeakMap, so entries stay plain data (they are sent
// to the automation channel as they are) and keys go away with the listing.
const keys = new WeakMap();
function keysOf(e) {
  let k = keys.get(e);
  if (!k) {
    k = { name: naturalKey(e.name), ext: naturalKey(e.ext) };
    keys.set(e, k);
  }
  return k;
}
const cmpKey = (x, y) => compareCodes(x[0], y[0]) || compareCodes(x[1], y[1]);

/**
 * The original's sort rules, mirroring `sort_entries` in fs_ops.rs: `..` first, folders above
 * files in either direction, natural case-insensitive names. Returns a new array.
 * spec: { by: "name" | "ext" | "time" | "size" | "none", desc, dirsByName }
 * Any other `by` (comments, custom columns: columns.js) comes with value(entry): text in natural
 * order, numbers largest (newest) first, and entries without a value (null) last either way.
 */
export function sortItems(list, { by, desc, dirsByName, value }) {
  const group = (e) => (e.up ? 0 : e.isDir ? 1 : 2);
  if (by === "none") {
    // Unsorted: listing order inside each group, reversed when descending.
    const groups = [[], [], []];
    for (const e of list) groups[group(e)].push(e);
    if (desc) { groups[1].reverse(); groups[2].reverse(); }
    return groups.flat();
  }
  const dir = desc ? -1 : 1;
  const byName = (a, b) => {
    const ka = keysOf(a), kb = keysOf(b);
    return cmpKey(ka.name, kb.name) || cmpKey(ka.ext, kb.ext);
  };
  if (value) return sortByValue(list, value, { dir, dirsByName, group, byName });
  const compare = {
    name: byName,
    ext: (a, b) => cmpKey(keysOf(a).ext, keysOf(b).ext) || byName(a, b),
    time: (a, b) => Math.sign((b.modified ?? 0) - (a.modified ?? 0)) || byName(a, b), // newest first
    size: (a, b) => Math.sign(b.size - a.size) || byName(a, b), // largest first
  }[by];
  return [...list].sort((a, b) => {
    const g = group(a) - group(b);
    if (g) return g;
    // Options > Display: folders always by name, or like files. Folders have no extension or
    // size of their own, so those columns keep them in name order anyway.
    if (a.isDir && (dirsByName || by === "ext" || by === "size")) return (by === "name" ? dir : 1) * byName(a, b);
    return dir * compare(a, b);
  });
}

function sortByValue(list, valueOf, { dir, dirsByName, group, byName }) {
  const values = new Map(list.map((e) => {
    const v = valueOf(e);
    return [e, typeof v === "string" ? naturalKey(v) : v ?? null];
  }));
  return [...list].sort((a, b) => {
    const g = group(a) - group(b);
    if (g) return g;
    if (a.isDir && dirsByName) return byName(a, b);
    const x = values.get(a), y = values.get(b);
    if (x === null || y === null) return x === y ? byName(a, b) : x === null ? 1 : -1;
    return dir * ((typeof x === "number" ? y - x : cmpKey(x, y)) || byName(a, b));
  });
}

/** One string per sort, to tell whether a list is already in that order. */
export const sortKey = ({ by, desc, dirsByName }) => `${by}|${desc ? 1 : 0}|${dirsByName ? 1 : 0}`;
