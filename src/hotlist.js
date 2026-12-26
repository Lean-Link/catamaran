// The directory hotlist (Ctrl+D, the * button): favourite folders, with titles, submenus and
// separators. In settings.toml it is `hotlist`: a list of folder paths while that is all it
// holds, and otherwise a list of entries like the Start menu's (startmenu.js), where `depth`
// says how far in an entry stands:
//   { path, title?, target?, depth? }   a folder; `target` is a folder for the other panel
//   { title, depth? }                   a submenu: the deeper entries after it are inside it
//   { sep: true, depth? }               a separator
// No DOM here; the dialog is in hotlistdialog.js.

import { baseName, samePath } from "./paths.js";
import { parseTitle, toMenu } from "./startmenu.js";

export const MAX_DEPTH = 3;

const text = (v) => (typeof v === "string" ? v.trim() : "");

/**
 * The stored list as entries, each with its depth:
 * { path, title, target, depth } (a folder), { title, depth } (a submenu) or { sep, depth }.
 * Only a submenu can have deeper entries after it.
 */
export function hotlistEntries(list) {
  const out = [];
  for (const e of Array.isArray(list) ? list : []) {
    if (typeof e === "string") {
      if (e.trim()) out.push({ path: e.trim(), title: "", target: "", depth: 0 });
      continue;
    }
    if (!e || typeof e !== "object") continue;
    const before = out.at(-1);
    const limit = before ? before.depth + (before.sep || before.path ? 0 : 1) : 0;
    const depth = Math.min(Math.max(0, Math.trunc(Number(e.depth) || 0)), limit, MAX_DEPTH);
    if (e.sep) out.push({ sep: true, depth });
    else if (text(e.path)) out.push({ path: text(e.path), title: text(e.title), target: text(e.target), depth });
    else if (text(e.title)) out.push({ title: text(e.title), depth });
  }
  return out;
}

/** What goes into the settings: plain paths if that says it all, else every entry as a table. */
export function hotlistToSettings(entries) {
  const list = hotlistEntries(entries).map((e) => (e.path && e.title === baseName(e.path) ? { ...e, title: "" } : e));
  if (list.every((e) => e.path && !e.title && !e.target && !e.depth)) return list.map((e) => e.path);
  return list.map((e) => {
    const entry = e.sep ? { sep: true } : e.path
      ? { path: e.path, ...(e.title ? { title: e.title } : {}), ...(e.target ? { target: e.target } : {}) }
      : { title: e.title };
    return e.depth ? { ...entry, depth: e.depth } : entry;
  });
}

const plainTitle = (title) => parseTitle(title).label;

/** What an entry is called in the menu: its title, or its folder's name. */
export function hotlistTitle(entry, nameOf = baseName) {
  if (entry.sep) return "";
  return entry.title ? plainTitle(entry.title) : nameOf(entry.path) || entry.path;
}

/** The folders of the list, in order, whatever submenu they are in. */
export const hotlistFolders = (list) => hotlistEntries(list).filter((e) => e.path);

export const inHotlist = (list, path) => hotlistFolders(list).some((e) => samePath(e.path, path));

/** The list with `path` added at its end (not inside the last submenu). */
export const hotlistWith = (list, path) => hotlistToSettings([...hotlistEntries(list), { path, depth: 0 }]);

/** The list without the entries of `path`. */
export const hotlistWithout = (list, path) => hotlistToSettings(hotlistEntries(list).filter((e) => !(e.path && samePath(e.path, path))));

/** The folder entry called `name` (its title or its folder's name, case ignored), or undefined. */
export function hotlistFind(list, name) {
  const want = String(name ?? "").trim().toLowerCase();
  if (!want) return undefined;
  return hotlistFolders(list).find((e) => hotlistTitle(e).toLowerCase() === want || baseName(e.path).toLowerCase() === want);
}

/**
 * The list as nested menu items: `make(entry)` gives the item of a folder or of a submenu
 * (which then gets `items`: what is inside it, possibly nothing). Separators at the start or
 * the end of a menu, and a second one in a row, are not shown.
 */
export function hotlistMenu(list, make) {
  const tidy = (items) => items
    .filter((item, i) => item !== "-" || (i > 0 && items[i - 1] !== "-" && items.slice(i + 1).some((x) => x !== "-")))
    .map((item) => (item.items ? { ...item, items: tidy(item.items) } : item));
  return tidy(toMenu(hotlistEntries(list), (entry) => (entry.path ? make(entry) : { ...make(entry), items: [] })));
}

/** The folder typed into a field: the path, also as "cd C:\\Folder" or in quotes. */
export function folderOfCommand(command) {
  let path = String(command ?? "").trim().replace(/^cd\s+/i, "").trim();
  path = path.replace(/^"(.*)"$/, "$1").trim();
  return path.length > 3 ? path.replace(/[\\/]+$/, "") : path;
}
