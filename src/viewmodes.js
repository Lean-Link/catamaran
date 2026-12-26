// Show > Custom View Modes: named combinations of a view, a sort order, a file filter and list
// colours; and Options > View Mode > Auto Switch Mode: rules that pick a mode when a folder opens.
// Pure logic, no DOM (tests/viewmodes.test.mjs); main.js puts a mode on screen.
import { folderMatches, maskRegex } from "./masks.js";

/** Views a mode can ask for; "" leaves the panel's view as it is. */
export const MODE_VIEWS = { "": "(as it is)", full: "Full", brief: "Brief", comments: "Comments", custom: "Custom columns", thumbs: "Thumbnails" };
export const MODE_SORTS = { "": "(as it is)", name: "Name", ext: "Extension", time: "Time", size: "Size", comment: "Comment", none: "Unsorted" };

/** What a fresh setup offers. */
const EXAMPLES = [
  { name: "Newest first", view: "full", sort: "time" },
  { name: "Pictures", view: "thumbs" },
  { name: "Picture details", view: "custom", set: "Pictures" },
];

const text = (v) => (typeof v === "string" ? v : "");
const hex = (v) => (/^#[0-9a-f]{6}$/i.test(v) ? v.toLowerCase() : "");

/** Stored modes made complete: known values only, each name once. null = the examples. */
export function cleanModes(list) {
  const seen = new Set();
  return (Array.isArray(list) ? list : EXAMPLES)
    .filter((m) => m && typeof m === "object" && text(m.name).trim())
    .map((m) => ({
      name: m.name.trim(),
      view: m.view in MODE_VIEWS ? m.view : "",
      set: text(m.set),
      sort: m.sort in MODE_SORTS ? m.sort : "",
      desc: !!m.desc,
      filter: text(m.filter).trim(),
      font: hex(m.font),
      background: hex(m.background),
    }))
    .filter((m) => !seen.has(m.name) && seen.add(m.name));
}

/** Stored rules made complete. */
export const cleanRules = (list) => (Array.isArray(list) ? list : [])
  .filter((r) => r && typeof r === "object")
  .map((r) => ({
    mode: text(r.mode),
    folder: text(r.folder).trim(),
    files: text(r.files).trim(),
    percent: Math.min(100, Math.max(1, Math.round(Number(r.percent)) || 50)),
  }));

/** Whether at least `percent` % of the files (folders don't count) match `mask`. */
export function filesMatch(entries, mask, percent, nameOf) {
  const re = maskRegex(mask);
  let files = 0, hits = 0;
  for (const it of entries) {
    if (it.isDir) continue;
    files++;
    if (re.test(nameOf(it))) hits++;
  }
  return files > 0 && hits * 100 >= files * percent;
}

/** The mode name of the first rule that fits the folder, or "". A rule needs all its conditions. */
export function pickMode(rules, modes, { path, entries, nameOf }) {
  const rule = rules.find((r) => (r.folder || r.files) && modes.some((m) => m.name === r.mode)
    && (!r.folder || folderMatches(r.folder, path))
    && (!r.files || filesMatch(entries, r.files, r.percent, nameOf)));
  return rule?.mode ?? "";
}

/**
 * What a folder change does to a panel. `auto` is the mode a rule put on, or ""; `current` the mode
 * the panel has now (another one, or none, when the user changed the view since).
 * "apply" the found mode, "restore" what was there before the rules took over, or null.
 */
export function switchStep(auto, current, found) {
  if (found === auto) return null;
  if (found) return "apply";
  return current === auto ? "restore" : null;
}
