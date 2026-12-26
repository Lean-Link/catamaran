// Folder tabs: titles and locked tabs. No DOM here, so it can be tested alone.
//
// A tab object is { path, sort, mask, back, fwd, cursor, locked?, root? }:
//   locked "yes"  - the tab stays on `root`; opening another folder there makes a new tab
//   locked "dirs" - folder changes are allowed; choosing the tab again goes back to `root`

export const LOCKS = ["yes", "dirs"];

/** What a tab keeps when its folder, sort or cursor is written anew: its lock. */
export const lockOf = (tab) => (LOCKS.includes(tab?.locked) && tab.root ? { locked: tab.locked, root: tab.root } : {});

/** A lock read from settings.toml: only a known kind, with a folder to go back to. */
export const readLock = (tab) => (LOCKS.includes(tab?.locked) ? { locked: tab.locked, root: typeof tab.root === "string" && tab.root ? tab.root : tab.path } : {});

/** Whether opening `path` in this tab has to happen in a new one. */
export const staysPut = (tab, path) => tab?.locked === "yes" && !!tab.root && !sameFolder(tab.root, path);

/** The folder a tab shows when it is chosen: a "dirs" lock goes back to its own (if wanted). */
export const pathOnChoose = (tab, { lockedReturn }) => (tab.locked === "dirs" && lockedReturn && tab.root ? tab.root : tab.path);

const plain = (p) => p.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase();
export const sameFolder = (a, b) => plain(a) === plain(b);

/** Options > Folder Tabs: `*` before a locked tab's name, long names cut with `…`. */
export function tabTitle(name, tab, { limitTitle, titleMax, lockedStar }) {
  const letters = [...name];
  const max = Math.max(1, titleMax | 0);
  const text = limitTitle && letters.length > max ? `${letters.slice(0, max - 1).join("")}…` : name;
  return (lockedStar && LOCKS.includes(tab?.locked) ? "*" : "") + text;
}
