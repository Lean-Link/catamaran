// What the Search dialog's fields mean: form values -> the search Rust runs (search.rs), and the
// saved searches in settings.toml. No DOM here.

export const UNITS = { b: 1, k: 1024, m: 1024 ** 2, g: 1024 ** 3 };

/** The attributes of the Advanced page: key -> label. Values: "" (no matter) | "yes" | "no". */
export const ATTRIBUTES = [
  ["readonly", "Read-only"], ["archive", "Archive"], ["hidden", "Hidden"], ["system", "System"],
  ["compressed", "Compressed"], ["encrypted", "Encrypted"],
];

export const DEFAULT_FORM = {
  mask: "*", root: "", depth: "all", kind: "all", archives: false,
  text: "", useText: false, matchCase: false, utf16: false,
  minSize: "", minUnit: "k", maxSize: "", maxUnit: "k", after: "", before: "", comment: "",
  ...Object.fromEntries(ATTRIBUTES.map(([key]) => [key, ""])),
  dup: false, dupName: false, dupSize: true, dupContents: true,
};

/** A form with every field and nothing else: from settings.toml or an earlier version. */
export function completeForm(form) {
  const out = { ...DEFAULT_FORM };
  for (const key of Object.keys(out)) if (typeof form?.[key] === typeof out[key]) out[key] = form[key];
  return out;
}

const size = (text, unit) => {
  const n = parseFloat(String(text).replace(",", "."));
  return Number.isFinite(n) && n >= 0 ? Math.round(n * (UNITS[unit] ?? 1)) : null;
};
const time = (day, clock) => (/^\d{4}-\d\d-\d\d$/.test(day) ? new Date(`${day}T${clock}`).getTime() : null);
const tri = (v) => (v === "yes" ? true : v === "no" ? false : null);

export const cleanRoot = (root) => root.trim().replace(/^"(.*)"$/, "$1");

/** The search for Rust's `search_start`. */
export function specOf(f) {
  const attributes = Object.fromEntries(ATTRIBUTES.map(([key]) => [key, tri(f[key])]));
  return {
    root: cleanRoot(f.root),
    mask: f.mask.trim(),
    text: f.useText ? f.text : "",
    caseSensitive: f.matchCase,
    utf16: f.utf16,
    depth: f.depth === "all" ? null : Number(f.depth),
    kind: f.kind,
    minSize: size(f.minSize, f.minUnit),
    maxSize: size(f.maxSize, f.maxUnit),
    newerThan: time(f.after, "00:00:00"),
    olderThan: time(f.before, "23:59:59.999"),
    comment: f.comment.trim(),
    archives: f.archives,
    attributes,
    duplicates: { name: f.dup && f.dupName, size: f.dup && f.dupSize, contents: f.dup && f.dupContents },
  };
}

/** Why "Search archives" has no effect with this search, or "". */
export function archivesIgnored(f) {
  if (!f.archives) return "";
  const why = [f.comment.trim() && "comments", ATTRIBUTES.some(([key]) => f[key]) && "attributes", f.dup && "duplicates"].filter(Boolean);
  return why.length ? `Archives are not searched together with ${why.join(" and ")}.` : "";
}

/** The conditions of the Advanced page that are on, so none is forgotten there. */
export function advancedInUse(f) {
  return [
    (f.minSize || f.maxSize) && "size", (f.after || f.before) && "date", f.comment.trim() && "comment",
    ATTRIBUTES.some(([key]) => f[key]) && "attributes", f.dup && "duplicates",
  ].filter(Boolean);
}

/** The title of a result list fed to a panel. */
export function describeForm(f) {
  return `Search results: ${f.mask.trim() || "*"}${f.useText && f.text ? ` containing "${f.text}"` : ""}`
    + (f.comment.trim() ? ` with "${f.comment.trim()}" in the comment` : "") + (f.dup ? " (duplicates)" : "");
}

/** settings.searches: [{ name, form }], by name; a saved form keeps its folder. */
export const cleanSearches = (list) => (Array.isArray(list) ? list : [])
  .filter((s) => typeof s?.name === "string" && s.name.trim())
  .map((s) => ({ name: s.name.trim(), form: completeForm(s.form) }));

export function saveSearch(list, name, form) {
  const same = (s) => s.name.toLowerCase() === name.trim().toLowerCase();
  return [...list.filter((s) => !same(s)), { name: name.trim(), form: completeForm(form) }]
    .sort((a, b) => a.name.localeCompare(b.name));
}
