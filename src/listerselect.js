// Selecting in the Lister (viewer.js), which only holds the rows on screen. A place is
// { at, col }: the byte offset of a line and a column in it (UTF-16 units); in the binary and hex
// modes `at` is the byte itself and col 0. No DOM here. Also the steps of the image zoom.

export const comparePlaces = (p, q) => p.at - q.at || p.col - q.col;

/** [first, last] of a selection made in either direction; null when nothing is selected. */
export function ordered(sel) {
  if (!sel) return null;
  const d = comparePlaces(sel.a, sel.b);
  return d === 0 ? null : d < 0 ? [sel.a, sel.b] : [sel.b, sel.a];
}

/** The part of a text line (starting at byte `at`, `length` long) that is selected: [from, to] or null. */
export function lineRange(sel, at, length) {
  const range = ordered(sel);
  if (!range || range[0].at > at || range[1].at < at) return null;
  const from = range[0].at === at ? Math.min(range[0].col, length) : 0;
  const to = range[1].at === at ? Math.min(range[1].col, length) : length;
  // An empty line inside the selection still shows (it has a character without a width).
  return from < to || (length === 0 && range[1].at > at) ? [from, to] : null;
}

/**
 * Cuts `text` at the ends of the ranges [{ from, to, cls }]: [{ text, cls }], cls holding the
 * classes of every range that covers the piece.
 */
export function pieces(text, ranges) {
  const inside = ranges.map((r) => ({ ...r, from: Math.max(0, r.from), to: Math.min(text.length, r.to) })).filter((r) => r.from < r.to);
  const cuts = [...new Set([0, text.length, ...inside.flatMap((r) => [r.from, r.to])])].sort((a, b) => a - b);
  return cuts.slice(0, -1).map((from, i) => ({
    text: text.slice(from, cuts[i + 1]),
    cls: inside.filter((r) => r.from <= from && r.to >= cuts[i + 1]).map((r) => r.cls).join(" "),
  }));
}

/** [from, to] of the word around column `col`, or of the one character there. */
export function wordAt(text, col) {
  const word = /[\p{L}\p{N}_]/u;
  let from = Math.min(col, text.length);
  let to = from;
  while (from > 0 && word.test(text[from - 1])) from--;
  while (to < text.length && word.test(text[to])) to++;
  return from === to ? [from, Math.min(text.length, from + 1)] : [from, to];
}

// ---------- Hex rows: "00000010  48 65 …  6F 20 …   Hello wo…" ----------

/** Column of byte `i`'s two digits after the offset and its two blanks. */
const hexCol = (i) => i * 3 + (i >= 8 ? 1 : 0);

/** The hex part of a row of `width` bytes, blank where the file has ended. */
export function hexText(buf, from, to, width, digits) {
  let out = "";
  for (let i = 0; i < width; i++) out += (from + i < to ? digits[buf[from + i]] : "  ") + (i === 7 ? "  " : " ");
  return out;
}

/** Bytes [from, to) of a row as a range of columns in its hex part. */
export const hexRange = ({ from, to, cls }, width) => ({
  from: hexCol(Math.max(0, from)), to: from < to ? hexCol(Math.min(width, to) - 1) + 2 : 0, cls,
});

/** Which byte of the row a place in the whole row's text is before (0..width). */
export function hexByte(col, offsetDigits, width) {
  const c = col - offsetDigits - 2;
  const chars = width * 3 + 2; // where the characters start
  if (c >= chars) return Math.min(width, c - chars);
  return Math.min(width, Math.max(0, Math.round((c > 24 ? c - 1 : c) / 3)));
}

// ---------- Image zoom ----------

const STEPS = [0.05, 0.1, 0.16, 0.25, 0.33, 0.5, 0.67, 0.75, 1, 1.25, 1.5, 2, 3, 4, 6, 8, 12, 16];

/** The next step up (dir 1) or down (dir -1) from any zoom. */
export function zoomStep(zoom, dir) {
  const next = dir > 0 ? STEPS.find((s) => s > zoom * 1.01) : STEPS.findLast((s) => s < zoom * 0.99);
  return next ?? zoom;
}

/** The scale at which a picture fits the page; never larger than its own size unless `enlarge`. */
export function fitZoom(width, height, pageWidth, pageHeight, enlarge = false) {
  if (!width || !height) return 1;
  const fit = Math.min(pageWidth / width, pageHeight / height);
  return enlarge ? fit : Math.min(1, fit);
}
