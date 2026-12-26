// Sizes typed by the user (Files > Split File's part size). No DOM, so tests/units.test.mjs runs it.

const UNITS = { "": 1, b: 1, k: 1024, kb: 1024, m: 1024 ** 2, mb: 1024 ** 2, g: 1024 ** 3, gb: 1024 ** 3 };

/**
 * "650 MB" → 681574400 bytes. A number with an optional unit (b, k/kb, m/mb, g/gb; 1 k = 1024,
 * case ignored, comma or dot for decimals, spaces and thousands separators "1 000 000" allowed).
 * Anything after the unit in brackets is ignored ("700 MB (CD)"). null if it isn't a size > 0.
 */
export function parseSize(text) {
  const t = String(text ?? "").replace(/\(.*\)\s*$/, "").trim().toLowerCase();
  const m = /^(\d[\d\s']*(?:[.,]\d+)?)\s*([a-z]*)$/.exec(t);
  if (!m || !(m[2] in UNITS)) return null;
  const n = Number(m[1].replace(/[\s']/g, "").replace(",", ".")) * UNITS[m[2]];
  return Number.isFinite(n) && n >= 1 ? Math.floor(n) : null;
}

/** Presets offered for the part size. */
export const PART_SIZES = ["10 MB", "100 MB", "650 MB (CD)", "700 MB (CD)", "1 GB", "4095 MB (FAT32 limit)", "4480 MB (DVD)"];
