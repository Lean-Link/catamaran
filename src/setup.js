// The setup assistant's choices (Help > Setup Assistant, and once at the very first start).
// Pure: what each choice means in terms of the settings. The dialog is setupdialog.js.

/** The keys "Explorer-like" adds on top of the built-in ones: combination -> command id. */
export const EXPLORER_KEYS = { F2: "rename", "Ctrl+Shift+N": "mkdir", "Alt+ArrowUp": "updir" };

/** What the keys page shows under the choice: [what, Total Commander keys, Explorer-like]. */
export const KEY_TABLE = [
  ["Rename", "Shift+F6", "F2 or Shift+F6"],
  ["New folder", "F7", "Ctrl+Shift+N or F7"],
  ["Parent folder", "Backspace", "Alt+Up or Backspace"],
  ["Copy / Move to the other panel", "F5 / F6", "F5 / F6"],
  ["Delete", "F8 or Del", "Del or F8"],
];

/** Density choices: [id, label, { row_height, bar_height }]. The first is the default. */
export const DENSITIES = [
  ["compact", "Compact: as many rows as fit", { row_height: 17, bar_height: 20 }],
  ["comfortable", "Comfortable", { row_height: 21, bar_height: 24 }],
  ["roomy", "Roomy: easy to hit with a finger", { row_height: 26, bar_height: 28 }],
];

export const THEMES = [["system", "Follow Windows"], ["light", "Light"], ["dark", "Dark"]];

export const MOUSE = [
  ["left", "Left button selects; right button opens the context menu (Windows standard)"],
  ["right", "Right button marks files; holding it opens the context menu (as Total Commander)"],
];

/** The settings the assistant can change: Cancel puts exactly these back. */
export const SETUP_KEYS = ["keys", "operation", "colors", "density", "quickSearch"];

const plain = (v) => v !== null && typeof v === "object" && !Array.isArray(v);

/** "explorer" when every Explorer key is set as the preset sets it, else "tc". */
export function keyPresetOf(keys) {
  const k = plain(keys) ? keys : {};
  return Object.entries(EXPLORER_KEYS).every(([combo, id]) => k[combo] === id) ? "explorer" : "tc";
}

/** The user's shortcuts with the preset put on or taken off. Their own other keys stay. */
export function withKeyPreset(keys, preset) {
  const next = { ...(plain(keys) ? keys : {}) };
  for (const [combo, id] of Object.entries(EXPLORER_KEYS)) {
    if (preset === "explorer") next[combo] = id;
    else if (next[combo] === id) delete next[combo];
  }
  return next;
}

/** The density choice that matches, or "custom". */
export function densityOf(density) {
  const hit = DENSITIES.find(([, , d]) => d.row_height === density?.row_height && d.bar_height === density?.bar_height);
  return hit ? hit[0] : "custom";
}

/** What the pages show as chosen. */
export function setupState(settings) {
  return {
    keys: keyPresetOf(settings.keys),
    mouse: settings.operation?.mouseSelect === "right" ? "right" : "left",
    theme: THEMES.some(([id]) => id === settings.colors?.mode) ? settings.colors.mode : "system",
    density: densityOf(settings.density),
    quickSearch: settings.quickSearch?.mode ?? "ctrlAlt",
  };
}

/**
 * One choice as the part of the settings to apply: `what` is a key of setupState().
 * null when the value isn't one of the choices (nothing changes).
 */
export function setupChange(settings, what, value) {
  switch (what) {
    case "keys":
      return value === "tc" || value === "explorer" ? { keys: withKeyPreset(settings.keys, value) } : null;
    case "mouse":
      return MOUSE.some(([id]) => id === value) ? { operation: { ...settings.operation, mouseSelect: value } } : null;
    case "theme":
      return THEMES.some(([id]) => id === value) ? { colors: { ...settings.colors, mode: value } } : null;
    case "density": {
      const hit = DENSITIES.find(([id]) => id === value);
      return hit ? { density: { ...settings.density, ...hit[2] } } : null;
    }
    case "quickSearch":
      return ["ctrlAlt", "alt", "letters", "typeahead", "off"].includes(value) ? { quickSearch: { ...settings.quickSearch, mode: value } } : null;
    default:
      return null;
  }
}

/** A copy of everything the assistant can change, for Cancel. */
export function setupBackup(settings) {
  return Object.fromEntries(SETUP_KEYS.map((key) => [key, structuredClone(settings[key])]));
}

/** The line that registers Catamaran's MCP server with an MCP client (here: Claude Code). */
export function registrationLine(path) {
  return `claude mcp add catamaran -- "${String(path ?? "").replaceAll('"', "")}"`;
}
