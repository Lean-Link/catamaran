// Configuration > Import from Total Commander: what Catamaran takes from what the backend
// found in a Total Commander settings file or button bar file (core/src/tcimport.rs), and
// what it leaves out and why. Pure: no page, no backend; tested in tests/tcimport.test.mjs.
// The dialog is tcimportdialog.js.

import { hotlistEntries, hotlistFolders, hotlistToSettings } from "./hotlist.js";
import { cleanEntries } from "./startmenu.js";

/**
 * Total Commander's names for its own commands (as users write them in their menus, bars
 * and shortcuts), lower case, and Catamaran's command for the same thing. A name that isn't
 * here has no counterpart, or none I am sure of: such an entry is left out and counted.
 */
export const TC_COMMANDS = {
  cm_rereadsource: "reread", cm_gotoparent: "updir", cm_gotopreviousdir: "back", cm_gotonextdir: "forward",
  cm_exchange: "swap", cm_matchsrc: "target", cm_opennewtab: "newtab", cm_switchhidsys: "hidden",
  cm_directoryhistory: "history", cm_directoryhotlist: "hotlist", cm_comparedirs: "compare",
  cm_saveselectiontofile: "saveselfile", cm_loadselectionfromfile: "loadselfile", cm_getfilespace: "space",
  cm_executedos: "terminal", cm_srcshort: "brief", cm_srclong: "full", cm_srctree: "tree", cm_srccomments: "comments",
  cm_srcquickview: "quickview", cm_packfiles: "pack", cm_unpackfiles: "unpack", cm_testarchive: "testarchive",
  cm_focuscmdline: "cmdline", cm_searchfor: "search", cm_searchstandalone: "searchwindow",
  cm_multirenamefiles: "multirename", cm_setattrib: "attributes", cm_versioninfo: "properties",
  cm_comparefilesbycontent: "comparefiles", cm_crccreate: "checksums", cm_crccheck: "verifysums",
  cm_split: "split", cm_combine: "combine", cm_encode: "encode", cm_decode: "decode",
  cm_associate: "associate", cm_internalassociate: "internalassoc",
  cm_printdir: "printlist", cm_printdirsub: "printtree", cm_printfile: "printfiles",
  cm_filesync: "sync", cm_directbranchview: "branch", cm_cdtree: "cdtree", cm_config: "options",
  cm_opendesktop: "desktop", cm_keyboard: "help", cm_list: "view", cm_edit: "edit", cm_copy: "copy", cm_renmov: "move",
  cm_mkdir: "mkdir", cm_delete: "delete", cm_renameonly: "rename", cm_editnewfile: "newfile",
  cm_spreadselection: "selectgroup", cm_shrinkselection: "unselectgroup", cm_selectall: "selectall",
  cm_clearall: "unselectall", cm_exchangeselection: "invert", cm_selectcurrentextension: "sameext",
  cm_netconnect: "netconnect", cm_netdisconnect: "netdisconnect",
  cm_ftpconnect: "ftpconnect", cm_ftpnew: "ftpnew", cm_ftpdisconnect: "ftpdisconnect", cm_ftpdownloadlist: "ftplist",
  cm_copytoclipboard: "clipcopy", cm_cuttoclipboard: "clipcut", cm_pastefromclipboard: "clippaste",
  cm_copynamestoclip: "copynames", cm_copyfullnamestoclip: "copypaths",
  cm_srcbyname: "sortname", cm_srcbyext: "sortext", cm_srcbydatetime: "sorttime", cm_srcbysize: "sortsize",
  cm_srcthumbs: "thumbnails", cm_switchseparatetree: "separatetree", cm_verticalpanels: "vertical",
  cm_closecurrenttab: "closetab", cm_togglelockcurrenttab: "locktab", cm_togglelockdcacurrenttab: "locktabdirs",
  cm_editpath: "editpath", cm_sysinfo: "sysinfo", cm_configsavepos: "saveposition",
  cm_configsavesettings: "savesettings", cm_exit: "quit", cm_editcomment: "editcomment", cm_volumeid: "volumelabel",
};

/** Catamaran's command for one of Total Commander's, or null. `commands`: the app's registry. */
export function ownCommand(name, commands) {
  const id = TC_COMMANDS[String(name).trim().toLowerCase()];
  return id && commands[id] ? id : null;
}

const KEY_NAMES = {
  DEL: "Delete", DELETE: "Delete", INS: "Insert", INSERT: "Insert", HOME: "Home", END: "End",
  PGUP: "PageUp", PGDN: "PageDown", PAGEUP: "PageUp", PAGEDOWN: "PageDown",
  UP: "ArrowUp", DOWN: "ArrowDown", LEFT: "ArrowLeft", RIGHT: "ArrowRight",
  ENTER: "Enter", RETURN: "Enter", SPACE: "Space", BACKSPACE: "Backspace", BS: "Backspace",
  "NUM +": "NumpadAdd", "NUM -": "NumpadSubtract", "NUM *": "NumpadMultiply", "NUM /": "NumpadDivide",
};

/**
 * A shortcut as Total Commander's file writes it ("CS+F5": Ctrl+Shift+F5, "A+F3", "F2",
 * "C+NUM +") as Catamaran names it ("Ctrl+Shift+F5"); null for a key Catamaran can't bind
 * (the Windows key, Tab, Esc, or a name it doesn't know).
 */
export function tcKey(written) {
  const text = String(written).trim().toUpperCase();
  const plus = text.indexOf("+");
  let mods = "";
  let key = text;
  if (plus > 0 && /^[CASW]+$/.test(text.slice(0, plus)) && plus < text.length - 1) {
    mods = text.slice(0, plus);
    key = text.slice(plus + 1);
  }
  if (mods.includes("W")) return null;
  let name = null;
  if (/^F([1-9]|1[0-2])$/.test(key) || /^[A-Z0-9]$/.test(key)) name = key;
  else if (KEY_NAMES[key]) name = KEY_NAMES[key];
  if (!name) return null;
  if (!mods && /^[A-Z0-9]$/.test(name)) return null; // a bare letter is typing, not a shortcut
  return (mods.includes("C") ? "Ctrl+" : "") + (mods.includes("A") ? "Alt+" : "") + (mods.includes("S") ? "Shift+" : "") + name;
}

/** The folder of a hotlist command ("cd c:\\dir\\" -> "c:\\dir"), or a reason it isn't one. */
export function hotlistFolder(command) {
  const cd = /^cd\s+(.+)$/i.exec(String(command).trim());
  if (!cd) return { why: "not a folder" };
  let path = cd[1].trim().replace(/^"(.*)"$/, "$1").trim();
  if (!path) return { why: "not a folder" };
  if (path.includes("%")) return { why: "uses a variable" };
  if (path.startsWith("::") || path.startsWith("\\\\\\") || /^[a-z]+:\/\//i.test(path)) return { why: "not a folder on a disk" };
  if (!/^[a-z]:[\\/]|^\\\\[^\\]/i.test(path)) return { why: "not a full path" };
  if (path.length > 3) path = path.replace(/[\\/]+$/, "");
  return { path };
}

const PLACEHOLDER = /%([A-Za-z%])/g;

/**
 * A Start menu command line from Total Commander's command and parameters, or a reason why
 * the entry is left out. Catamaran's own commands are "@id", folders "cd <folder>", programs
 * their line with %P %N %T %M %S (launch.rs knows those).
 */
export function menuCommand(command, params, commands) {
  const cmd = String(command).trim();
  if (!cmd) return { why: "has no command" };
  if (/^cm_/i.test(cmd)) {
    const id = ownCommand(cmd, commands);
    return id ? { command: `@${id}` } : { why: "a command Catamaran doesn't have" };
  }
  if (/^em_/i.test(cmd)) return { why: "a user-defined command (kept in another file)" };
  if (/^cd\s/i.test(cmd)) {
    const f = hotlistFolder(cmd);
    return f.path ? { command: `cd ${f.path}` } : { why: f.why };
  }
  if (/%COMMANDER_/i.test(cmd) || /%COMMANDER_/i.test(params)) return { why: "uses Total Commander's own folder (%COMMANDER_PATH%)" };
  const rest = String(params).trim().replace(/^\?/, "").trim();
  for (const [, letter] of rest.matchAll(PLACEHOLDER)) {
    if (!"PNTMS%".includes(letter)) return { why: "uses a placeholder Catamaran doesn't have" };
  }
  const program = /\s/.test(cmd) && !cmd.startsWith('"') ? `"${cmd}"` : cmd;
  return { command: rest ? `${program} ${rest}` : program };
}

/** "3 left out: 2 not a folder, 1 uses a variable", or "" when nothing was. */
export function leftOut(reasons) {
  const count = new Map();
  for (const r of reasons) count.set(r, (count.get(r) ?? 0) + 1);
  if (!count.size) return "";
  return `${reasons.length} left out: ${[...count].map(([why, n]) => `${n} ${why}`).join(", ")}`;
}

/** A menu's items (MenuItem of tcimport.rs) as Start menu entries; submenus left empty go. */
export function menuEntries(items, commands) {
  const out = [];
  const reasons = [];
  for (const item of items ?? []) {
    const depth = Math.max(0, Number(item.depth) || 0);
    if (item.sep) out.push({ sep: true, depth });
    else if (item.submenu) out.push({ title: String(item.title || "Menu"), depth, command: "", dir: "", key: "", head: true });
    else {
      const made = menuCommand(item.command, item.params, commands);
      if (made.command) out.push({ title: String(item.title || item.command), depth, command: made.command, dir: made.command.startsWith("@") || /^cd /.test(made.command) ? "" : String(item.dir ?? ""), key: "" });
      else reasons.push(made.why);
    }
  }
  prune(out);
  return { entries: cleanEntries(out), reasons };
}

/** From the end: a submenu with nothing below it, and separators that separate nothing, go. */
function prune(out) {
  let changed = true;
  while (changed) {
    changed = false;
    for (let i = out.length - 1; i >= 0; i--) {
      const e = out[i];
      const next = out[i + 1];
      const before = out[i - 1];
      const emptyHead = e.head && !(next && next.depth > e.depth);
      const idleSep = e.sep && (!before || before.depth < e.depth || !next || next.depth < e.depth || (next.sep && next.depth === e.depth));
      if (emptyHead || idleSep) {
        out.splice(i, 1);
        changed = true;
      }
    }
  }
}

/**
 * A hotlist's items (MenuItem of tcimport.rs) as hotlist entries (hotlist.js), with their titles,
 * submenus, separators and folders for the other panel. Folders in `have` are left out.
 * Returns { entries, added (the new folders), known (how many `have` already holds), reasons }.
 */
export function hotlistImport(items, have = []) {
  const out = [];
  const added = [];
  const reasons = [];
  let known = 0;
  for (const item of items ?? []) {
    const depth = Math.max(0, Number(item.depth) || 0);
    if (item.sep) out.push({ sep: true, depth });
    else if (item.submenu) out.push({ title: String(item.title || "Menu"), depth, head: true });
    else {
      const f = hotlistFolder(item.command);
      if (!f.path) reasons.push(f.why);
      else if ([...have, ...added].some((p) => same(p, f.path))) known++;
      else {
        added.push(f.path);
        const target = String(item.dir ?? "").trim() ? hotlistFolder(`cd ${item.dir}`).path ?? "" : "";
        out.push({ path: f.path, title: String(item.title ?? ""), target, depth });
      }
    }
  }
  prune(out);
  return { entries: hotlistEntries(out), added, known, reasons };
}

const same = (a, b) => String(a).toLowerCase() === String(b).toLowerCase();
const sample = (list, max = 6) => (list.length > max ? [...list.slice(0, max), `… and ${list.length - max} more`] : list);
const plural = (n, one, many = `${one}s`) => `${n.toLocaleString("en-US")} ${n === 1 ? one : many}`;

/**
 * What an import would do. `found`: the settings file's answer, with `bar` replaced by the
 * button bar file's buttons when that was read too. `current`: Catamaran's settings (hotlist,
 * startMenu, buttonBar, keys, cmdHistory, showHidden). `commands`: the app's registry.
 *
 * Returns the kinds that have something to take, each
 * { id, label, lines (a sample of what comes), note (what is left out, or what it replaces),
 *   on (ticked at first), change (the settings it sets) }.
 */
export function planImport(found, current, commands) {
  const kinds = [];

  // Directory hotlist: folders only, with their titles and submenus, behind what is there.
  {
    const have = hotlistEntries(current.hotlist);
    const { entries, added, known, reasons } = hotlistImport(found.hotlist, hotlistFolders(have).map((e) => e.path));
    if (added.length || reasons.length || known) {
      const notes = [known ? `${plural(known, "folder")} already in your hotlist` : "", leftOut(reasons)].filter(Boolean);
      kinds.push({
        id: "hotlist", label: `Directory hotlist: ${plural(added.length, "folder")} to add`, lines: sample(added),
        note: notes.join("; "),
        on: added.length > 0, empty: !added.length, change: { hotlist: hotlistToSettings([...have, ...entries]) },
      });
    }
  }

  // Start menu: programs, folders and Catamaran's own commands, with their submenus.
  const haveMenu = cleanEntries(current.startMenu);
  const isNew = (e) => e.sep || !e.command || !haveMenu.some((h) => !h.sep && same(h.title, e.title) && same(h.command, e.command));
  {
    const { entries, reasons } = menuEntries(found.startMenu, commands);
    const fresh = entries.filter(isNew);
    const real = fresh.filter((e) => !e.sep && e.command);
    if (real.length || reasons.length) {
      kinds.push({
        id: "startMenu", label: `Start menu: ${plural(real.length, "entry", "entries")} to add`,
        lines: sample(real.map((e) => `${e.title.replace(/&(.)/g, "$1")}  →  ${e.command}`)),
        note: leftOut(reasons), on: real.length > 0, empty: !real.length,
        change: { startMenu: cleanEntries([...haveMenu, ...(haveMenu.length && real.length ? [{ sep: true, depth: 0 }] : []), ...(real.length ? fresh : [])]) },
      });
    }
  }

  // Button bar: Catamaran's bars hold its own commands only. Those become the bar; programs
  // and folders on the bar go to the Start menu, in a submenu of their own.
  if ((found.bar ?? []).length) {
    const ids = [];
    const reasons = [];
    const programs = [];
    for (const b of found.bar) {
      if (b.sep) ids.push("-");
      else if (/^cm_/i.test(b.command.trim())) {
        const id = ownCommand(b.command, commands);
        if (id) ids.push(id);
        else reasons.push("a command Catamaran doesn't have");
      } else programs.push(b);
    }
    const bar = ids.filter((id, i) => id !== "-" || (i > 0 && ids[i - 1] !== "-")); // no double or leading separators
    while (bar.at(-1) === "-") bar.pop();
    const buttons = bar.filter((id) => id !== "-");
    if (buttons.length || reasons.length) {
      kinds.push({
        id: "buttonBar", label: `Button bar: ${plural(buttons.length, "button")} (replaces the bar you have now)`,
        lines: sample(buttons.map((id) => commands[id][0])),
        note: [leftOut(reasons), "Configuration > Button Bar… > Default brings Catamaran's own bar back"].filter(Boolean).join("; "),
        on: false, empty: !buttons.length, change: { buttonBar: bar },
      });
    }
    const made = menuEntries(programs.map((b) => ({ title: b.tip || b.command.replace(/^.*[\\/]/, ""), depth: 0, command: b.command, params: b.params, dir: b.dir })), commands);
    const fresh = made.entries.filter(isNew).map((e) => ({ ...e, depth: 1 }));
    if (fresh.length || made.reasons.length) {
      kinds.push({
        id: "barPrograms", label: `Programs and folders on the button bar: ${plural(fresh.length, "entry", "entries")}, as a "Button bar" submenu of the Start menu`,
        lines: sample(fresh.map((e) => `${e.title.replace(/&(.)/g, "$1")}  →  ${e.command}`)),
        note: [leftOut(made.reasons), "Catamaran's button bars hold its own commands only"].filter(Boolean).join("; "),
        on: fresh.length > 0, empty: !fresh.length, base: haveMenu, menu: [{ title: "Button bar", depth: 0, command: "", dir: "", key: "" }, ...fresh],
      });
    }
  }

  // Keyboard shortcuts.
  {
    const keys = {};
    const reasons = [];
    const lines = [];
    for (const s of found.shortcuts ?? []) {
      const combo = tcKey(s.key);
      const id = /^cm_/i.test(s.command.trim()) ? ownCommand(s.command, commands) : null;
      if (!combo) reasons.push("a key Catamaran can't bind");
      else if (!id) reasons.push("a command Catamaran doesn't have");
      else if (commands[id][1] === combo && !(combo in (current.keys ?? {}))) continue; // Catamaran's own key already
      else if ((current.keys ?? {})[combo] === id) continue;
      else {
        keys[combo] = id;
        lines.push(`${combo}  →  ${commands[id][0]}`);
      }
    }
    const n = Object.keys(keys).length;
    if (n || reasons.length) {
      kinds.push({
        id: "keys", label: `Keyboard shortcuts: ${plural(n, "key")}`, lines: sample(lines), note: leftOut(reasons),
        on: n > 0, empty: !n, change: { keys: { ...(current.keys ?? {}), ...keys } },
      });
    }
  }

  // Command line history: behind the lines Catamaran already has.
  {
    const have = [...(current.cmdHistory ?? [])];
    const added = [];
    for (const line of found.commandLines ?? []) {
      if (line && ![...have, ...added].includes(line)) added.push(line);
    }
    const room = Math.max(0, 30 - have.length);
    if (added.length && room) {
      const take = added.slice(0, room);
      kinds.push({
        id: "cmdHistory", label: `Command line history: ${plural(take.length, "line")}`, lines: sample(take),
        note: added.length > take.length ? `${added.length - take.length} more don't fit (the history keeps 30)` : "",
        on: false, empty: false, change: { cmdHistory: [...have, ...take] },
      });
    }
  }

  // Hidden and system files.
  const hidden = found.showHidden;
  if (typeof hidden === "boolean" && hidden !== !!current.showHidden) {
    kinds.push({
      id: "showHidden", label: `Hidden and system files: ${hidden ? "shown" : "not shown"}, as in Total Commander`, lines: [],
      note: `Catamaran ${current.showHidden ? "shows" : "hides"} them now`, on: false, empty: false, change: { showHidden: hidden },
    });
  }
  return kinds;
}

/**
 * The settings an import sets: of each ticked kind its change; the two kinds that add to the
 * Start menu are joined. `ticks`: { kindId: boolean }.
 */
export function importChanges(kinds, ticks) {
  const out = {};
  const picked = kinds.filter((k) => ticks[k.id] && !k.empty);
  for (const k of picked) Object.assign(out, k.change ?? {});
  const bar = picked.find((k) => k.id === "barPrograms");
  if (bar) {
    const base = out.startMenu ?? bar.base;
    out.startMenu = cleanEntries([...base, ...bar.menu]);
  }
  return out;
}

/** What the file is, as the dialog's first line. */
export function foundText(found, sizeText) {
  const what = found.kind === "bar" ? "A button bar file" : found.kind === "settings" ? "A Total Commander settings file" : "Not a Total Commander settings file, as far as it shows";
  return `${what}: ${plural(found.sections, "section")}, ${sizeText}.`;
}

/** Lines about what the file keeps elsewhere and what this import never takes. */
export function foundNotes(found) {
  const notes = [];
  for (const e of found.elsewhere ?? []) notes.push(`The section [${e.section}] is kept in another file (${e.file}), which is not opened.`);
  if (found.cut) notes.push(`${plural(found.cut, "entry", "entries")} past the first 2,000 of a kind were not read.`);
  return notes;
}
