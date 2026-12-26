import test from "node:test";
import assert from "node:assert/strict";
import { DENSITIES, EXPLORER_KEYS, SETUP_KEYS, densityOf, keyPresetOf, registrationLine, setupBackup, setupChange, setupState, withKeyPreset } from "../src/setup.js";

const fresh = () => ({
  keys: {},
  operation: { driveRoot: false, mouseSelect: "left", clickRename: true },
  colors: { mode: "system", light: { fg: "#000" }, dark: { fg: "#fff" } },
  density: { row_height: 17, bar_height: 20 },
  quickSearch: { mode: "ctrlAlt", prefix: true },
  setupDone: false,
  hotlist: ["C:\\a"],
});

/** Applies a change the way the window does: whole keys replaced. */
const apply = (settings, change) => Object.assign(settings, change);

test("a fresh install shows the defaults as chosen", () => {
  assert.deepEqual(setupState(fresh()), { keys: "tc", mouse: "left", theme: "system", density: "compact", quickSearch: "ctrlAlt" });
});

test("each choice lands in the settings and nowhere else", () => {
  const s = fresh();
  apply(s, setupChange(s, "keys", "explorer"));
  assert.deepEqual(s.keys, EXPLORER_KEYS);
  apply(s, setupChange(s, "mouse", "right"));
  assert.deepEqual(s.operation, { driveRoot: false, mouseSelect: "right", clickRename: true });
  apply(s, setupChange(s, "theme", "dark"));
  assert.deepEqual(s.colors, { mode: "dark", light: { fg: "#000" }, dark: { fg: "#fff" } });
  apply(s, setupChange(s, "density", "roomy"));
  assert.deepEqual(s.density, { row_height: 26, bar_height: 28 });
  apply(s, setupChange(s, "quickSearch", "typeahead"));
  assert.deepEqual(s.quickSearch, { mode: "typeahead", prefix: true });
  assert.deepEqual(setupState(s), { keys: "explorer", mouse: "right", theme: "dark", density: "roomy", quickSearch: "typeahead" });
  assert.deepEqual(s.hotlist, ["C:\\a"]);
  assert.equal(s.setupDone, false);
});

test("a choice returns only keys the assistant may change, and doesn't touch the settings itself", () => {
  const s = fresh();
  const before = structuredClone(s);
  for (const [what, value] of [["keys", "explorer"], ["mouse", "right"], ["theme", "light"], ["density", "comfortable"], ["quickSearch", "off"]]) {
    const change = setupChange(s, what, value);
    assert.ok(Object.keys(change).every((key) => SETUP_KEYS.includes(key)), what);
  }
  assert.deepEqual(s, before);
});

test("an unknown choice changes nothing", () => {
  const s = fresh();
  for (const [what, value] of [["keys", "vim"], ["mouse", "middle"], ["theme", "pink"], ["density", "custom"], ["quickSearch", "x"], ["language", "de"], ["setupDone", true]]) {
    assert.equal(setupChange(s, what, value), null, what);
  }
});

test("the Explorer keys go on and off without touching the user's own shortcuts", () => {
  const mine = { "Ctrl+Shift+A": "selectall", F2: "reread" };
  const on = withKeyPreset(mine, "explorer");
  assert.deepEqual(on, { "Ctrl+Shift+A": "selectall", ...EXPLORER_KEYS });
  assert.equal(keyPresetOf(on), "explorer");
  assert.deepEqual(mine, { "Ctrl+Shift+A": "selectall", F2: "reread" }); // a copy, not the same object
  // Off: only what the preset set goes. The user's own F2 is kept as it is.
  assert.deepEqual(withKeyPreset(on, "tc"), { "Ctrl+Shift+A": "selectall" });
  assert.deepEqual(withKeyPreset(mine, "tc"), mine);
  assert.equal(keyPresetOf(mine), "tc");
  assert.equal(keyPresetOf(null), "tc");
  assert.deepEqual(withKeyPreset(undefined, "explorer"), EXPLORER_KEYS);
});

test("a density that is none of the choices is custom", () => {
  assert.equal(densityOf({ row_height: 19, bar_height: 20 }), "custom");
  assert.equal(densityOf(undefined), "custom");
  for (const [id, , d] of DENSITIES) assert.equal(densityOf(d), id);
});

test("Cancel: the backup puts everything back, whatever was chosen meanwhile", () => {
  const s = fresh();
  const before = structuredClone(s);
  const backup = setupBackup(s);
  for (const [what, value] of [["keys", "explorer"], ["mouse", "right"], ["theme", "dark"], ["density", "roomy"], ["quickSearch", "off"]]) {
    apply(s, setupChange(s, what, value));
  }
  assert.notDeepEqual(s, before);
  apply(s, structuredClone(backup));
  assert.deepEqual(s, before);
  // The backup is a copy: later changes to the settings don't reach it.
  s.colors.light.fg = "#123";
  assert.equal(backup.colors.light.fg, "#000");
});

test("the registration line quotes the path", () => {
  assert.equal(registrationLine("C:\\Program Files\\Catamaran\\catamaran-mcp.exe"), 'claude mcp add catamaran -- "C:\\Program Files\\Catamaran\\catamaran-mcp.exe"');
  assert.equal(registrationLine('C:\\a"b\\x.exe'), 'claude mcp add catamaran -- "C:\\ab\\x.exe"');
});
