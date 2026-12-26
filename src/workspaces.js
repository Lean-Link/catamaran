// Workspaces (Commands > Workspaces, Ctrl+Alt+1…9): the whole working state under a name.
// A workspace holds what the panels save for the next start (settings.panels: each panel's
// tabs with their folders, sort, filter, history, locks and cursor, its view and view mode)
// and the active side. Pure: main.js takes the snapshot and puts one back; this module keeps
// the list in order. The list is settings.workspaces, stored in settings.toml.

/** Most workspaces kept; the first nine have a key. */
export const MAX_WORKSPACES = 30;
export const MAX_NAME = 60;

const SIDES = ["left", "right"];
const text = (v) => (typeof v === "string" ? v : "");

/** A copy with only what can be stored: no undefined, no null (TOML has neither), no functions. */
function plain(value) {
  if (Array.isArray(value)) return value.map(plain).filter((v) => v !== undefined);
  if (value && typeof value === "object") {
    const out = {};
    for (const [k, v] of Object.entries(value)) {
      const p = plain(v);
      if (p !== undefined) out[k] = p;
    }
    return out;
  }
  return value === null || typeof value === "function" ? undefined : value;
}

/** A name as it is stored: trimmed, single spaces, at most MAX_NAME characters. */
export function cleanName(name) {
  return text(name).replace(/\s+/g, " ").trim().slice(0, MAX_NAME);
}

const sameName = (a, b) => cleanName(a).toLowerCase() === cleanName(b).toLowerCase();

/**
 * The state to keep, from settings.panels (after main.js's snapshotPanels) and the active
 * side. A panel without a folder is left out.
 */
export function takeSnapshot(panels, activeSide) {
  const out = { activeSide: activeSide === "right" ? "right" : "left", panels: {} };
  for (const side of SIDES) {
    const p = panels?.[side];
    if (p && text(p.path)) out.panels[side] = plain(p);
  }
  return out;
}

/** What is put back into settings.panels: a copy, so that later changes don't reach the list. */
export function panelsOf(workspace) {
  return plain(workspace?.panels ?? {});
}

/** The list as read from the settings file: only well-formed entries, names unique. */
export function readWorkspaces(raw) {
  const out = [];
  for (const w of Array.isArray(raw) ? raw : []) {
    const name = cleanName(w?.name);
    if (!name || out.some((x) => sameName(x.name, name)) || typeof w.panels !== "object" || !w.panels) continue;
    const snap = takeSnapshot(w.panels, w.activeSide);
    if (!Object.keys(snap.panels).length) continue;
    out.push({ name, ...snap });
    if (out.length === MAX_WORKSPACES) break;
  }
  return out;
}

/** Index of the workspace called `name` (case doesn't matter), or -1. */
export function indexOfWorkspace(list, name) {
  return list.findIndex((w) => sameName(w.name, name));
}

/**
 * Saves `snapshot` under `name`: over the workspace of that name (it keeps its place and so
 * its key), else as a new one at the end. Returns { list } or { error }.
 */
export function saveWorkspace(list, name, snapshot) {
  const clean = cleanName(name);
  if (!clean) return { error: "A workspace needs a name." };
  if (!Object.keys(snapshot?.panels ?? {}).length) return { error: "There is nothing to save yet." };
  const entry = { name: clean, ...takeSnapshot(snapshot.panels, snapshot.activeSide) };
  const at = indexOfWorkspace(list, clean);
  if (at >= 0) return { list: list.map((w, i) => (i === at ? entry : w)) };
  if (list.length >= MAX_WORKSPACES) return { error: `There can be at most ${MAX_WORKSPACES} workspaces. Delete one first.` };
  return { list: [...list, entry] };
}

/** Renames the workspace at `index`. Returns { list } or { error }. */
export function renameWorkspace(list, index, name) {
  const clean = cleanName(name);
  if (!list[index]) return { error: "No such workspace." };
  if (!clean) return { error: "A workspace needs a name." };
  const other = indexOfWorkspace(list, clean);
  if (other >= 0 && other !== index) return { error: `There already is a workspace called "${list[other].name}".` };
  return { list: list.map((w, i) => (i === index ? { ...w, name: clean } : w)) };
}

/** The list without the workspace at `index`. */
export function deleteWorkspace(list, index) {
  return list.filter((_, i) => i !== index);
}

/** Moves the workspace at `index` one place up (-1) or down (1): the first nine have keys. */
export function moveWorkspace(list, index, dir) {
  const to = index + dir;
  if (!list[index] || to < 0 || to >= list.length) return list;
  const out = [...list];
  [out[index], out[to]] = [out[to], out[index]];
  return out;
}

/** "Ctrl+Alt+3" for the first nine, else "". */
export function keyOf(index) {
  return index >= 0 && index < 9 ? `Ctrl+Alt+${index + 1}` : "";
}

/** One line on what a workspace holds: "docs + src (3 tabs) | Photos". */
export function describe(workspace) {
  const last = (path) => text(path).replace(/[\\/]+$/, "").split(/[\\/]/).pop() || text(path);
  return SIDES.map((side) => {
    const p = workspace.panels?.[side];
    if (!p) return "–";
    const tabs = Array.isArray(p.tabs) && p.tabs.length ? p.tabs : [{ path: p.path }];
    const current = tabs[Math.min(Math.max(0, p.tabIndex | 0), tabs.length - 1)];
    return tabs.length > 1 ? `${last(current.path)} (${tabs.length} tabs)` : last(current.path);
  }).join("  |  ");
}
