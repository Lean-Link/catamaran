// Files > Encode File: what will be written (the rules of core/src/codec.rs). No DOM here.

/** [format for Rust, label, extension of the written file, bytes per line, characters per line]. */
export const ENCODINGS = [
  ["mime", "MIME (Base64)", "b64", 57, 78],
  ["uue", "UUE", "uue", 45, 63],
  ["xxe", "XXE", "xxe", 45, 63],
];
export const MAX_PARTS = 999;

/** A count typed in "Lines per file" / "Bytes per file": null when empty, NaN when it isn't one. */
export function parseCount(text) {
  const t = text.trim().replace(/[.,\s](?=\d{3}\b)/g, "");
  return !t ? null : /^\d+$/.test(t) && Number(t) > 0 ? Number(t) : NaN;
}

/** How many files `size` bytes make as `format` with at most `lines` / `bytes` of text each; 0: too small. */
export function partCount(size, format, { lines = null, bytes = null } = {}) {
  const [, , , perLine, text] = ENCODINGS.find(([f]) => f === format);
  const limits = [];
  if (lines != null) limits.push(lines);
  if (bytes != null) limits.push(Math.floor(Math.max(bytes - (format === "mime" ? 0 : 8), 0) / text));
  if (!limits.length) return 1;
  const most = Math.min(...limits);
  return most ? Math.max(1, Math.ceil(size / (most * perLine))) : 0;
}

/** The name of part `n` of `total` (one part: the plain name). */
export function partName(name, format, n, total) {
  const ext = ENCODINGS.find(([f]) => f === format)[2];
  return total > 1 ? `${name}.${String(n).padStart(3, "0")}.${ext}` : `${name}.${ext}`;
}
