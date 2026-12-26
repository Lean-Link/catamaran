// Configuration > Import from Total Commander: what is taken from what the backend found
// (src/tcimport.js). The "found" objects are written here, in the shape core/src/tcimport.rs
// sends; no real settings file is involved.
import assert from "node:assert/strict";
import { test } from "node:test";
import { TC_COMMANDS, foundNotes, foundText, hotlistFolder, hotlistImport, importChanges, leftOut, menuCommand, menuEntries, ownCommand, planImport, tcKey } from "../src/tcimport.js";

// A cut of the app's registry: id -> [title, key].
const COMMANDS = {
  reread: ["Reread both panels", "Ctrl+R"], hotlist: ["Directory hotlist", "Ctrl+D"], search: ["Search for files and text", "Alt+F7"],
  pack: ["Pack files", "Alt+F5"], view: ["View", "F3"], rename: ["Rename", "F2"], thumbnails: ["Thumbnails", ""], desktop: ["Desktop folder", ""], quit: ["Quit", "Alt+F4"],
};
const item = (title, command = "", more = {}) => ({ title, depth: 0, command, params: "", dir: "", sep: false, submenu: false, ...more });
const sep = (depth = 0) => ({ title: "", depth, command: "", params: "", dir: "", sep: true, submenu: false });
const head = (title, depth = 0) => ({ title, depth, command: "", params: "", dir: "", sep: false, submenu: true });
const base = { kind: "settings", size: 100, sections: 3, hotlist: [], startMenu: [], bar: [], barFile: "", shortcuts: [], commandLines: [], showHidden: null, elsewhere: [], cut: 0 };
const kind = (kinds, id) => kinds.find((k) => k.id === id);

test("every mapped command name is lower case and names a string", () => {
  for (const [name, id] of Object.entries(TC_COMMANDS)) {
    assert.match(name, /^cm_[a-z]+$/, name);
    assert.match(id, /^[a-z]+$/, id);
  }
  assert.equal(ownCommand("cm_SearchFor", COMMANDS), "search");
  assert.equal(ownCommand(" CM_LIST ", COMMANDS), "view");
  assert.equal(ownCommand("cm_SrcComments", COMMANDS), null, "mapped, but this registry has no such command");
  assert.equal(ownCommand("cm_NoSuchThing", COMMANDS), null);
  assert.equal(ownCommand("constructor", COMMANDS), null);
});

test("shortcut names", () => {
  assert.equal(tcKey("C+D"), "Ctrl+D");
  assert.equal(tcKey("CS+F5"), "Ctrl+Shift+F5");
  assert.equal(tcKey("SC+F5"), "Ctrl+Shift+F5", "the order of the letters doesn't matter");
  assert.equal(tcKey("CAS+F12"), "Ctrl+Alt+Shift+F12");
  assert.equal(tcKey("a+f3"), "Alt+F3");
  assert.equal(tcKey("F2"), "F2");
  assert.equal(tcKey("C+NUM +"), "Ctrl+NumpadAdd");
  assert.equal(tcKey("NUM *"), "NumpadMultiply");
  assert.equal(tcKey("S+DEL"), "Shift+Delete");
  assert.equal(tcKey("A+PGDN"), "Alt+PageDown");
  assert.equal(tcKey("C+1"), "Ctrl+1");
  assert.equal(tcKey("W+E"), null, "the Windows key belongs to Windows");
  assert.equal(tcKey("X"), null, "a bare letter is typing");
  assert.equal(tcKey("C+TAB"), null);
  assert.equal(tcKey("ESC"), null);
  assert.equal(tcKey("C+OEM_US`~"), null);
  assert.equal(tcKey("F13"), null);
  assert.equal(tcKey(""), null);
});

test("a hotlist entry's folder", () => {
  assert.deepEqual(hotlistFolder("cd c:\\Projects\\"), { path: "c:\\Projects" });
  assert.deepEqual(hotlistFolder('CD "d:\\Work\\Reports 2026"'), { path: "d:\\Work\\Reports 2026" });
  assert.deepEqual(hotlistFolder("cd c:\\"), { path: "c:\\" }, "a drive's root keeps its backslash");
  assert.deepEqual(hotlistFolder("cd \\\\server\\share\\docs\\"), { path: "\\\\server\\share\\docs" });
  assert.deepEqual(hotlistFolder("cd %USERPROFILE%\\x"), { why: "uses a variable" });
  assert.deepEqual(hotlistFolder("cm_OpenDesktop"), { why: "not a folder" });
  assert.deepEqual(hotlistFolder("cd ::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"), { why: "not a folder on a disk" });
  assert.deepEqual(hotlistFolder("cd \\\\\\Network"), { why: "not a folder on a disk" });
  assert.deepEqual(hotlistFolder("cd ftp://example.org/pub"), { why: "not a folder on a disk" });
  assert.deepEqual(hotlistFolder("cd ..\\other"), { why: "not a full path" });
  assert.deepEqual(hotlistFolder("cd  "), { why: "not a folder" });
});

test("a menu entry's command line", () => {
  assert.deepEqual(menuCommand("notepad.exe", "%P%N", COMMANDS), { command: "notepad.exe %P%N" });
  assert.deepEqual(menuCommand("C:\\Program Files\\Calc\\calc.exe", "", COMMANDS), { command: '"C:\\Program Files\\Calc\\calc.exe"' });
  assert.deepEqual(menuCommand('"C:\\Program Files\\x.exe"', "?/a %T", COMMANDS), { command: '"C:\\Program Files\\x.exe" /a %T' }, "the ask-first mark goes");
  assert.deepEqual(menuCommand("cm_SearchFor", "", COMMANDS), { command: "@search" });
  assert.deepEqual(menuCommand("cm_Whatever", "", COMMANDS), { why: "a command Catamaran doesn't have" });
  assert.deepEqual(menuCommand("em_mything", "", COMMANDS), { why: "a user-defined command (kept in another file)" });
  assert.deepEqual(menuCommand("cd d:\\Media\\", "", COMMANDS), { command: "cd d:\\Media" });
  assert.deepEqual(menuCommand("cd %TEMP%", "", COMMANDS), { why: "uses a variable" });
  assert.deepEqual(menuCommand("%COMMANDER_PATH%\\tools\\x.exe", "", COMMANDS), { why: "uses Total Commander's own folder (%COMMANDER_PATH%)" });
  assert.deepEqual(menuCommand("x.exe", "%L", COMMANDS), { why: "uses a placeholder Catamaran doesn't have" });
  assert.deepEqual(menuCommand("x.exe", "100%% %S", COMMANDS), { command: "x.exe 100%% %S" });
  assert.deepEqual(menuCommand("", "x", COMMANDS), { why: "has no command" });
  assert.equal(leftOut([]), "");
  assert.equal(leftOut(["a", "b", "a"]), "3 left out: 2 a, 1 b");
});

test("menus keep their submenus; empty ones and idle separators go", () => {
  const { entries, reasons } = menuEntries([
    sep(), item("&Notepad", "notepad.exe", { params: "%P%N", dir: "c:\\Temp" }),
    head("Tools"), item("Calc", "calc.exe", { depth: 1 }), sep(1), item("Gone", "cm_Nope", { depth: 1 }),
    head("Empty"), item("Also gone", "em_x", { depth: 1 }),
    sep(), sep(), item("Search", "cm_SearchFor"), sep(),
  ], COMMANDS);
  assert.deepEqual(entries, [
    { title: "&Notepad", depth: 0, command: "notepad.exe %P%N", dir: "c:\\Temp", key: "" },
    { title: "Tools", depth: 0, command: "", dir: "", key: "" },
    { title: "Calc", depth: 1, command: "calc.exe", dir: "", key: "" },
    { sep: true, depth: 0 },
    { title: "Search", depth: 0, command: "@search", dir: "", key: "" },
  ]);
  assert.deepEqual(reasons, ["a command Catamaran doesn't have", "a user-defined command (kept in another file)"]);
  assert.deepEqual(menuEntries(undefined, COMMANDS), { entries: [], reasons: [] });
});

test("the hotlist: new folders are added with their titles and submenus, known ones and non-folders counted", () => {
  const found = { ...base, hotlist: [
    item("&Projects", "cd c:\\Projects\\"), head("Work"), item("Reports", 'cd "d:\\Work\\Reports 2026"', { depth: 1 }), sep(1),
    item("Again", "cd C:\\PROJECTS", { depth: 1 }), item("Mine", "cd d:\\mine"), item("Desk", "cm_OpenDesktop"), item("Home", "cd %USERPROFILE%"),
  ] };
  const kinds = planImport(found, { hotlist: ["D:\\Mine"] }, COMMANDS);
  assert.deepEqual(kinds.map((k) => k.id), ["hotlist"]);
  const k = kinds[0];
  assert.equal(k.label, "Directory hotlist: 2 folders to add");
  assert.deepEqual(k.lines, ["c:\\Projects", "d:\\Work\\Reports 2026"]);
  assert.equal(k.note, "2 folders already in your hotlist; 2 left out: 1 not a folder, 1 uses a variable");
  assert.equal(k.on, true);
  assert.deepEqual(importChanges(kinds, { hotlist: true }), { hotlist: [
    { path: "D:\\Mine" }, { path: "c:\\Projects", title: "&Projects" },
    { title: "Work" }, { path: "d:\\Work\\Reports 2026", title: "Reports", depth: 1 }, // (the separator after it separated nothing)
  ] });
  assert.deepEqual(importChanges(kinds, { hotlist: false }), {}, "unticked: nothing changes");
  assert.deepEqual(importChanges(kinds, {}), {});
  // Everything known already: the kind shows, but can't be taken.
  const again = planImport(found, { hotlist: ["c:\\projects", "d:\\work\\reports 2026", "d:\\mine"] }, COMMANDS)[0];
  assert.equal(again.empty, true);
  assert.equal(again.on, false);
  assert.deepEqual(importChanges([again], { hotlist: true }), {});
});

test("the hotlist: plain folders stay a plain list; a folder for the other panel and separators are kept", () => {
  const plain = planImport({ ...base, hotlist: [item("Projects", "cd c:\\Projects"), item("", "cd d:\\Work")] }, { hotlist: ["D:\\Mine"] }, COMMANDS)[0];
  assert.deepEqual(plain.change, { hotlist: ["D:\\Mine", "c:\\Projects", "d:\\Work"] });

  const got = hotlistImport([
    item("Both", "cd c:\\Left", { dir: "d:\\Right\\" }), item("Odd", "cd c:\\Odd", { dir: "%TEMP%" }), sep(),
    head("Empty"), head("Known only"), item("Mine", "cd D:\\MINE", { depth: 1 }), sep(), item("Last", "cd e:\\Last"), sep(),
  ], ["d:\\mine"]);
  assert.deepEqual(got.entries, [
    { path: "c:\\Left", title: "Both", target: "d:\\Right", depth: 0 },
    { path: "c:\\Odd", title: "Odd", target: "", depth: 0 }, // a target Catamaran can't open is dropped, the entry stays
    { sep: true, depth: 0 },
    { path: "e:\\Last", title: "Last", target: "", depth: 0 }, // empty submenus and the separators around them are gone
  ]);
  assert.deepEqual(got.added, ["c:\\Left", "c:\\Odd", "e:\\Last"]);
  assert.equal(got.known, 1);
  assert.deepEqual(got.reasons, []);
});

test("the Start menu: added behind what is there, without what is there already", () => {
  const found = { ...base, startMenu: [item("&Notepad", "notepad.exe", { params: "%P%N" }), head("Tools"), item("Calc", "calc.exe", { depth: 1 }), item("Search", "cm_SearchFor"), item("Odd", "x.exe", { params: "%L" })] };
  const have = [{ title: "Mine", depth: 0, command: "mine.exe", dir: "", key: "Ctrl+Alt+M" }, { title: "&Notepad", depth: 0, command: "notepad.exe %P%N", dir: "", key: "" }];
  const kinds = planImport(found, { startMenu: have }, COMMANDS);
  const k = kind(kinds, "startMenu");
  assert.equal(k.label, "Start menu: 2 entries to add");
  assert.deepEqual(k.lines, ["Calc  →  calc.exe", "Search  →  @search"]);
  assert.equal(k.note, "1 left out: 1 uses a placeholder Catamaran doesn't have");
  assert.deepEqual(importChanges(kinds, { startMenu: true }).startMenu, [
    ...have, { sep: true, depth: 0 },
    { title: "Tools", depth: 0, command: "", dir: "", key: "" }, { title: "Calc", depth: 1, command: "calc.exe", dir: "", key: "" },
    { title: "Search", depth: 0, command: "@search", dir: "", key: "" },
  ]);
  assert.deepEqual(have.length, 2, "the settings' own list isn't touched");
});

test("a button bar: Catamaran's commands become the bar, programs a Start menu submenu", () => {
  const b = (command, more = {}) => ({ command, params: "", dir: "", tip: "", sep: !command, ...more });
  const found = { ...base, kind: "bar", bar: [
    b(""), b("cm_RereadSource", { tip: "Reread" }), b(""), b(""), b("c:\\Tools\\edit.exe", { params: "%P%N", dir: "c:\\Tools", tip: "My editor" }),
    b("cd d:\\Media"), b("cm_PackFiles"), b("cm_Unknown"), b("cm_Exit"), b(""), b("%COMMANDER_PATH%\\x.exe"),
  ] };
  const have = [{ title: "Mine", depth: 0, command: "mine.exe", dir: "", key: "" }];
  const kinds = planImport(found, { startMenu: have, buttonBar: ["view"] }, COMMANDS);
  assert.deepEqual(kinds.map((k) => k.id), ["buttonBar", "barPrograms"]);
  const bar = kind(kinds, "buttonBar");
  assert.equal(bar.label, "Button bar: 3 buttons (replaces the bar you have now)");
  assert.equal(bar.on, false, "replacing something is never ticked by itself");
  assert.deepEqual(bar.change, { buttonBar: ["reread", "-", "pack", "quit"] });
  assert.match(bar.note, /^1 left out: 1 a command Catamaran doesn't have; /);
  const programs = kind(kinds, "barPrograms");
  assert.deepEqual(programs.lines, ["My editor  →  c:\\Tools\\edit.exe %P%N", "Media  →  cd d:\\Media"]);
  assert.match(programs.note, /^1 left out: 1 uses Total Commander's own folder/);
  assert.deepEqual(importChanges(kinds, { barPrograms: true }), { startMenu: [
    ...have, { title: "Button bar", depth: 0, command: "", dir: "", key: "" },
    { title: "My editor", depth: 1, command: "c:\\Tools\\edit.exe %P%N", dir: "c:\\Tools", key: "" },
    { title: "Media", depth: 1, command: "cd d:\\Media", dir: "", key: "" },
  ] });
  assert.deepEqual(Object.keys(importChanges(kinds, { buttonBar: true, barPrograms: true })).sort(), ["buttonBar", "startMenu"]);
  // With the Start menu's own kind ticked too, both land in one list.
  const both = planImport({ ...found, startMenu: [item("Calc", "calc.exe")] }, { startMenu: have }, COMMANDS);
  assert.deepEqual(importChanges(both, { startMenu: true, barPrograms: true }).startMenu.map((e) => e.title ?? "-"), ["Mine", "-", "Calc", "Button bar", "My editor", "Media"]);
});

test("shortcuts, command lines and hidden files", () => {
  const found = { ...base, shortcuts: [
    { key: "C+D", command: "cm_DirectoryHotlist" }, // Catamaran's own key already
    { key: "CS+F5", command: "cm_SrcThumbs" }, { key: "A+F3", command: "cm_List" }, { key: "C+Q", command: "cm_Exit" },
    { key: "W+E", command: "cm_ExecuteDOS" }, { key: "C+B", command: "cm_Nope" }, { key: "C+E", command: "notepad.exe" },
  ], commandLines: ["dir /s", "ping example.org", "cd .."], showHidden: true };
  const kinds = planImport(found, { keys: { "Ctrl+Q": "quit", "Ctrl+K": "pack" }, cmdHistory: ["cd .."], showHidden: false }, COMMANDS);
  assert.deepEqual(kinds.map((k) => k.id), ["keys", "cmdHistory", "showHidden"]);
  const keys = kind(kinds, "keys");
  assert.equal(keys.label, "Keyboard shortcuts: 2 keys");
  assert.deepEqual(keys.lines, ["Ctrl+Shift+F5  →  Thumbnails", "Alt+F3  →  View"]);
  assert.equal(keys.note, "3 left out: 1 a key Catamaran can't bind, 2 a command Catamaran doesn't have");
  assert.deepEqual(keys.change, { keys: { "Ctrl+Q": "quit", "Ctrl+K": "pack", "Ctrl+Shift+F5": "thumbnails", "Alt+F3": "view" } });
  assert.deepEqual(kind(kinds, "cmdHistory").change, { cmdHistory: ["cd ..", "dir /s", "ping example.org"] });
  assert.equal(kind(kinds, "cmdHistory").on, false);
  assert.deepEqual(kind(kinds, "showHidden").change, { showHidden: true });
  assert.deepEqual(importChanges(kinds, { keys: true, cmdHistory: true, showHidden: true }), {
    keys: keys.change.keys, cmdHistory: ["cd ..", "dir /s", "ping example.org"], showHidden: true,
  });
  // The same setting as Catamaran's: nothing to offer. A full history: no room.
  assert.deepEqual(planImport({ ...base, showHidden: false }, { showHidden: false }, COMMANDS), []);
  assert.deepEqual(planImport({ ...base, commandLines: ["x"] }, { cmdHistory: Array.from({ length: 30 }, (_, i) => `l${i}`) }, COMMANDS), []);
});

test("a file with nothing to take, and the dialog's lines", () => {
  assert.deepEqual(planImport(base, {}, COMMANDS), []);
  assert.deepEqual(planImport({ kind: "unknown", size: 0, sections: 0 }, {}, COMMANDS), [], "fields may be missing");
  assert.equal(foundText({ ...base, sections: 12 }, "34 KB"), "A Total Commander settings file: 12 sections, 34 KB.");
  assert.equal(foundText({ ...base, kind: "bar", sections: 1 }, "2 KB"), "A button bar file: 1 section, 2 KB.");
  assert.match(foundText({ ...base, kind: "unknown", sections: 0 }, "0 B"), /^Not a Total Commander settings file/);
  assert.deepEqual(foundNotes({ ...base, elsewhere: [{ section: "Colors", file: "%COMMANDER_PATH%\\colors.ini" }], cut: 7 }), [
    "The section [Colors] is kept in another file (%COMMANDER_PATH%\\colors.ini), which is not opened.",
    "7 entries past the first 2,000 of a kind were not read.",
  ]);
  assert.deepEqual(foundNotes(base), []);
});
