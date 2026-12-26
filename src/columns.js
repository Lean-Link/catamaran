// Columns of the file lists: the widths of the standard ones (Options > Tabstops/Data Formats)
// and the user's own column sets (Show > Custom Columns Mode, Shift+F1; Options > Custom columns).
// Pure: no DOM, so tests/columns.test.mjs runs it as it is.
//
// A set is { name, columns: [{ title, content, width, align }] }. Name and extension always come
// first and aren't part of it. `content` is text with fields in it: "[=size.k]", "[=created.dd/MM/yyyy]",
// "[=attr] [=comment]". A field is [=name] or [=name.format].

import { valueKey } from "./plugins.js";

/**
 * What a field shows. sort: the built-in sort it equals; extra: read from the disk only for the
 * rows on screen (core/src/columns.rs), so opening a folder never waits for it; align: the usual
 * side; formats: what may follow the dot (for the picker's hints).
 */
export const FIELDS = {
  size: { label: "Size", sort: "size", align: "right", width: 92, kind: "size" },
  modified: { label: "Modified", sort: "time", width: 122, kind: "date" },
  created: { label: "Created", extra: true, width: 122, kind: "date" },
  accessed: { label: "Last opened", extra: true, width: 122, kind: "date" },
  attr: { label: "Attributes", width: 40 },
  comment: { label: "Comment", width: 180 },
  dimensions: { label: "Picture size", extra: true, align: "right", width: 90 },
  shortname: { label: "Short (8.3) name", extra: true, width: 100 },
  target: { label: "Link target", extra: true, width: 200 },
  name: { label: "Name", sort: "name", width: 140 },
  ext: { label: "Extension", sort: "ext", width: 48 },
  fullname: { label: "Name with extension", sort: "name", width: 180 },
  namelength: { label: "Length of the name", align: "right", width: 60 },
};
/** Fields of column plugins (plugins.js), under `plugin.field` in lower case. */
let pluginFields = {};
export const setPluginFields = (fields) => (pluginFields = fields);
export const pluginFieldList = () => Object.values(pluginFields);
/** What is known about a field, or undefined. */
export const fieldOf = (id) => (Object.hasOwn(FIELDS, id) ? FIELDS[id] : Object.hasOwn(pluginFields, id) ? pluginFields[id] : undefined);

export const SIZE_FORMATS = ["bytes", "k", "m", "g", "dynamic"];

export const COLUMN_MIN = 20;
export const COLUMN_MAX = 1000;
export const DEFAULT_WIDTHS = { name: 260, ext: 48, size: 80, date: 102, attr: 34, comment: 300 };

/** The columns of the standard views after the name, in their order (widths: settings.columns). */
export const STANDARD = { full: ["ext", "size", "date", "attr"], comments: ["ext", "comment"] };

const clamp = (n, d) => (Number.isFinite(n) ? Math.min(COLUMN_MAX, Math.max(COLUMN_MIN, Math.round(n))) : d);

/** Before the lists got their 11.5 px type; a settings file that still has both never changed them. */
const OLD_DEFAULTS = { size: 92, date: 122 };

/** Complete, sane widths from whatever settings.toml holds. */
export function cleanWidths(stored) {
  return Object.fromEntries(Object.entries(DEFAULT_WIDTHS).map(([k, d]) => [k, clamp(stored?.[k], d)]));
}

/** Size and Date from an older settings.toml: the defaults of then become the ones of now. */
export const upgradeWidths = (stored) => (Object.entries(OLD_DEFAULTS).every(([k, v]) => stored?.[k] === v)
  ? { ...stored, size: DEFAULT_WIDTHS.size, date: DEFAULT_WIDTHS.date } : stored);

/** A width for a list in another type size than the 11.5 px the defaults are made for. */
export const widthFor = (key, width, listFont) => (width === DEFAULT_WIDTHS[key] && key !== "name" && key !== "comment" && listFont > 11.5
  ? Math.round((width * listFont) / 11.5) : width);

/** `content` as parts: strings and { field, format }. An unknown field stays as the text it is. */
export function parseContent(content) {
  const parts = [];
  const re = /\[=([a-z0-9]+)(?:\.([^\]]*))?\]/gi;
  const text = String(content ?? "");
  let from = 0;
  for (let m; (m = re.exec(text)); ) {
    const field = m[1].toLowerCase();
    const own = Object.hasOwn(FIELDS, field);
    const plugin = own ? null : `${field}.${m[2] ?? ""}`.toLowerCase();
    if (!own && !fieldOf(plugin)) continue;
    if (m.index > from) parts.push(text.slice(from, m.index));
    parts.push(own ? { field, format: m[2] ?? "" } : { field: plugin, format: "" });
    from = re.lastIndex;
  }
  if (from < text.length) parts.push(text.slice(from));
  return parts;
}

const pad = (n, w = 2) => String(n).padStart(w, "0");
/** A date by a pattern of yyyy yy MM dd hh mm ss; anything else is literal. */
export function formatPattern(ms, pattern) {
  const d = new Date(ms);
  const by = {
    yyyy: () => d.getFullYear(), yy: () => pad(d.getFullYear() % 100), MM: () => pad(d.getMonth() + 1), dd: () => pad(d.getDate()),
    hh: () => pad(d.getHours()), mm: () => pad(d.getMinutes()), ss: () => pad(d.getSeconds()),
  };
  return pattern.replace(/yyyy|yy|MM|dd|hh|mm|ss/g, (t) => by[t]());
}

/** Bytes in a fixed unit; null when `format` names none (the panel's own size format then applies). */
export function formatFixedSize(bytes, format, number = (n) => String(n)) {
  const f = format.toLowerCase();
  if (f === "bytes") return number(bytes);
  if (f === "k") return `${number(Math.ceil(bytes / 1024))} k`;
  if (f === "m") return `${number(Math.round((bytes / 1024 ** 2) * 10) / 10)} M`;
  if (f === "g") return `${number(Math.round((bytes / 1024 ** 3) * 100) / 100)} G`;
  return null;
}

/**
 * A set ready for drawing: per column its parts, the disk fields it needs, and what a click on
 * its title sorts by (its only field; none for a mix).
 */
export function compileSet(set) {
  const columns = set.columns.map((c) => {
    const parts = parseContent(c.content);
    const fields = parts.filter((p) => typeof p === "object");
    const only = fields.length === 1 ? fields[0].field : null;
    return { ...c, parts, sort: only ? fieldOf(only).sort ?? (only === "comment" ? "comment" : `col:${only}`) : null };
  });
  const used = new Set(columns.flatMap((c) => c.parts.filter((p) => typeof p === "object").map((p) => p.field)));
  return { name: set.name, columns, extras: [...used].filter((f) => fieldOf(f).extra), comments: used.has("comment") };
}

/** One cell's text. `value(field, format)` gives a field's text ("" when it has none). */
export function cellText(column, value) {
  const texts = column.parts.map((p) => (typeof p === "string" ? p : value(p.field, p.format)));
  // Text around fields that are all empty would leave "×" or "()" behind.
  if (column.parts.some((p) => typeof p === "object") && column.parts.every((p, i) => typeof p === "string" || !texts[i])) return "";
  return texts.join("");
}

/** The grid template of a set (icon column in front, as in styles.css). `fixed`: every width after the name. */
export function gridTemplate(fixed, name) {
  return ["var(--ic-col)", name === null ? "minmax(100px, 1fr)" : `${name}px`, ...fixed.map((w) => `${w}px`)].join(" ");
}

/** What a row needs in px when no column stretches: the columns, the gaps between them, the padding. */
export const rowWidth = (name, fixed, icon = 16, gap = 6) =>
  (icon ? icon + gap : 0) + name + fixed.reduce((a, b) => a + b + gap, 0) + 8;

export const DEFAULT_SETS = [
  { name: "All dates", columns: [
    { title: "Size", content: "[=size]", width: 80, align: "right" },
    { title: "Modified", content: "[=modified]", width: 110, align: "left" },
    { title: "Created", content: "[=created]", width: 110, align: "left" },
  ] },
  { name: "Pictures", columns: [
    { title: "Size", content: "[=size.k]", width: 70, align: "right" },
    { title: "Pixels", content: "[=dimensions]", width: 84, align: "right" },
    { title: "Modified", content: "[=modified]", width: 110, align: "left" },
  ] },
];

/** The stored sets, with anything malformed dropped or repaired and every name used once. */
export function cleanSets(stored) {
  if (!Array.isArray(stored)) return structuredClone(DEFAULT_SETS);
  const out = [];
  for (const s of stored) {
    if (!s || typeof s !== "object" || typeof s.name !== "string" || !s.name.trim()) continue;
    const columns = (Array.isArray(s.columns) ? s.columns : [])
      .filter((c) => c && typeof c === "object" && typeof c.content === "string")
      .map((c) => ({ title: String(c.title ?? ""), content: c.content, width: clamp(c.width, 100), align: c.align === "right" ? "right" : "left" }));
    out.push({ name: freeName(s.name.trim(), out.map((o) => o.name)), columns });
  }
  return out;
}

/** `name`, or `name (2)`, `name (3)`… when it is taken. */
export function freeName(name, taken) {
  const used = new Set(taken.map((n) => n.toLowerCase()));
  if (!used.has(name.toLowerCase())) return name;
  for (let i = 2; ; i++) if (!used.has(`${name} (${i})`.toLowerCase())) return `${name} (${i})`;
}

/**
 * Widths after the border right of column `i` moved by `dx`. In a list fitted to the window the
 * name column takes the rest, so what one side gains the other gives; else only the left one
 * changes. null in `widths`: a column that takes the rest. Returns new widths.
 */
export function dragBorder(widths, i, dx, fit) {
  const next = [...widths];
  const at = (k) => next[k] !== null && next[k] !== undefined;
  const left = i, right = i + 1;
  if (fit && at(right)) {
    let move = Math.min(dx, next[right] - COLUMN_MIN);
    if (at(left)) move = Math.max(move, COLUMN_MIN - next[left]);
    else move = Math.max(move, next[right] - COLUMN_MAX);
    if (at(left)) next[left] = clamp(next[left] + move);
    next[right] = clamp(next[right] - move);
  } else if (at(left) && (!fit || next[right] === null)) {
    next[left] = clamp(next[left] + dx);
  }
  return next;
}

// ---------- Sorting by a column Rust doesn't sort by ----------

/** Sorts done in the window: "comment", or "col:<field>" for a custom column. */
export const isWindowSort = (by) => by === "comment" || (typeof by === "string" && by.startsWith("col:") && !!fieldOf(by.slice(4)));
/** The field a window sort needs from the disk, or null. */
export const sortExtra = (by) => (isWindowSort(by) && by !== "comment" && fieldOf(by.slice(4)).extra ? by.slice(4) : null);

/** A field's value as something to compare: numbers for times, lengths and picture sizes (pixels). */
export function sortable(field, value) {
  if (value == null || value === "") return null;
  if (field === "dimensions") {
    const [w, h] = String(value).split(" x ").map(Number);
    return w * h;
  }
  return valueKey(value);
}
