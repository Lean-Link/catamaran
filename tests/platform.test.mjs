import test from "node:test";
import assert from "node:assert/strict";
import { altLettersOnMac, attrText, contextMenuItems, iconSourceFor, macAltKey, modeText, platformOf, propertyLines, unavailableCommands, unavailableOptions } from "../src/platform.js";

test("the system is read from the web view's description of itself", () => {
  assert.equal(platformOf("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36 Edg/130.0"), "windows");
  assert.equal(platformOf("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)"), "macos");
  assert.equal(platformOf("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Safari/605.1.15"), "linux");
  assert.equal(platformOf(""), "windows");
  assert.equal(platformOf(undefined), "windows");
  assert.equal(platformOf("Mozilla/5.0 (Windows NT 10.0)", "linux"), "linux", "the demo's ?platform= wins");
  assert.equal(platformOf("Mozilla/5.0 (X11; Linux x86_64)", "amiga"), "linux", "an unknown name is ignored");
});

test("permission bits read like ls -l, as in the core's mode_text", () => {
  assert.equal(modeText(0o755), "rwxr-xr-x");
  assert.equal(modeText(0o644), "rw-r--r--");
  assert.equal(modeText(0), "---------");
  assert.equal(modeText(0o4755), "rwsr-xr-x");
  assert.equal(modeText(0o2644), "rw-r-Sr--");
  assert.equal(modeText(0o1777), "rwxrwxrwt");
  assert.equal(modeText(0o1776), "rwxrwxrwT");
});

test("the Attr column: rahs as before, permissions where an entry has them", () => {
  // What main.js wrote before: unchanged for every entry from Windows.
  const before = (it) => (it.readonly ? "r" : "-") + (it.archive ? "a" : "-") + (it.hidden ? "h" : "-") + (it.system ? "s" : "-");
  for (const r of [false, true]) for (const a of [false, true]) for (const h of [false, true]) for (const s of [false, true]) {
    const it = { readonly: r, archive: a, hidden: h, system: s };
    assert.equal(attrText(it), before(it));
  }
  assert.equal(attrText({ readonly: false, archive: false, hidden: true, system: false, mode: 0o600 }), "rw-------");
  assert.equal(attrText({ readonly: true, mode: null }), "r---");
});

test("the own context menu: one file, one folder, several, the background", () => {
  const ids = (items) => contextMenuItems(items).map((m) => (m === "-" ? "-" : m.id));
  assert.deepEqual(ids([{ isDir: false }]), ["open", "opendefault", "view", "pack", "-", "copypath", "rename", "delete", "-", "properties"]);
  assert.deepEqual(ids([{ isDir: true }]), ["open", "opendefault", "pack", "-", "copypath", "rename", "delete", "-", "properties"]);
  assert.deepEqual(ids([{ isDir: false }, { isDir: true }]), ["pack", "-", "copypath", "delete", "-", "properties"]);
  assert.deepEqual(ids([]), ["copypath", "-", "properties"]);
  assert.equal(contextMenuItems([{ isDir: true }])[1].label, "Open in the System's File Manager");
  assert.equal(contextMenuItems([{ isDir: false }])[1].label, "Open With the Default Program");
  assert.equal(contextMenuItems([{}, {}]).find((m) => m.id === "copypath").label, "Copy Paths");
});

test("the Properties box", () => {
  const fmt = { bytes: (n) => `${n} B`, date: (ms) => `day ${ms}` };
  const file = { path: "/home/me/a.txt", item: { name: "a", ext: "txt", isDir: false, size: 12, modified: 5, mode: 0o644 } };
  assert.deepEqual(propertyLines([file], fmt), [["Path", "/home/me/a.txt"], ["Kind", "File (.txt)"], ["Size", "12 B"], ["Modified", "day 5"], ["Permissions", "rw-r--r--"]]);
  const dir = { path: "C:\\Users", item: { name: "Users", ext: "", isDir: true, size: 0, modified: null, readonly: true } };
  assert.deepEqual(propertyLines([dir], fmt), [["Path", "C:\\Users"], ["Kind", "Folder"], ["Attributes", "r---"]]);
  assert.deepEqual(propertyLines([file, dir, { path: "/x", item: { isDir: false, size: 30 } }], fmt), [["Items", "2 file(s), 1 folder(s)"], ["Size of the files", "42 B"]]);
});

test("Windows-only options are greyed out elsewhere, with a reason, and never on Windows", () => {
  assert.deepEqual(unavailableOptions("windows"), {});
  for (const system of ["linux", "macos"]) {
    const off = unavailableOptions(system);
    assert.ok(off["display.iconSource=windows"] && off["display.overlayIcons"] && off["display.shortNames"] && off["colors.windows_cursor"]);
    for (const why of Object.values(off)) assert.ok(why.length > 20, why);
  }
  assert.equal(iconSourceFor("windows", "windows"), "windows");
  assert.equal(iconSourceFor("windows", "builtin"), "builtin");
  assert.equal(iconSourceFor("linux", "windows"), "builtin");
  assert.equal(iconSourceFor("macos", "builtin"), "builtin");
});

test("Windows-only commands are greyed out elsewhere, with a reason, and never on Windows", () => {
  assert.deepEqual(unavailableCommands("windows"), {});
  for (const system of ["linux", "macos"]) {
    const off = unavailableCommands(system);
    for (const id of ["volumelabel", "netconnect", "netdisconnect", "netshare", "netunshare", "adminshares", "net", "associate", "clipcopy", "clipcut", "clippaste", "explorerpreview"]) {
      assert.ok(off[id]?.length > 20, id);
    }
    // What works everywhere stays: the phone link, the internal associations, a terminal.
    for (const id of ["phoneshare", "internalassoc", "terminal", "sysinfo", "properties"]) assert.equal(off[id], undefined, id);
  }
});

test("on a Mac, Option with a letter or digit is Alt+letter again, outside text fields", () => {
  // What WebKit reports for Option+N, Option+F, Option+Shift+F and Option+5 on a US keyboard.
  assert.equal(macAltKey({ altKey: true, key: "Dead", code: "KeyN" }), "n");
  assert.equal(macAltKey({ altKey: true, key: "ƒ", code: "KeyF" }), "f");
  assert.equal(macAltKey({ altKey: true, shiftKey: true, key: "Ï", code: "KeyF" }), "F");
  assert.equal(macAltKey({ altKey: true, key: "∞", code: "Digit5" }), "5");
  assert.equal(macAltKey({ altKey: true, key: "F7", code: "F7" }), null, "other keys are left alone");
  assert.equal(macAltKey({ altKey: false, key: "n", code: "KeyN" }), null);
  assert.equal(macAltKey({ altKey: true, metaKey: true, key: "Dead", code: "KeyN" }), null, "Cmd+Option is the system's");

  // Installed on macOS only, and before the other handlers: they then read e.key as on Windows.
  const press = (platform, e) => {
    let handler = null;
    altLettersOnMac({ addEventListener: (type, fn, capture) => { assert.deepEqual([type, capture], ["keydown", true]); handler = fn; } }, platform);
    handler?.(e);
    return e.key;
  };
  assert.equal(press("macos", { altKey: true, key: "Dead", code: "KeyN", target: { tagName: "DIV" } }), "n");
  assert.equal(press("macos", { altKey: true, key: "@", code: "KeyL", target: { tagName: "INPUT" } }), "@", "typing in a field stays typing");
  assert.equal(press("macos", { altKey: true, key: "@", code: "KeyL", target: { tagName: "DIV", isContentEditable: true } }), "@");
  assert.equal(press("linux", { altKey: true, key: "Dead", code: "KeyN", target: { tagName: "DIV" } }), "Dead");
  assert.equal(press("windows", { altKey: true, key: "n", code: "KeyN", target: { tagName: "DIV" } }), "n");
});
