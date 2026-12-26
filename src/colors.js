// Options > Color: the colour config (settings.colors, typed and checked in Rust: settings.rs)
// and how it reaches the screen. Each colour replaces one theme token from styles.css with
// light-dark(<Light set>, <Dark set>), so System mode still switches with Windows live, and
// Light and Dark keep their own colours.

/** Field → [CSS token it replaces, label in Options]. Same fields and tokens as ColorSet in settings.rs. */
export const COLOR_FIELDS = [
  ["font", "--list-fg", "Font color"],
  ["background", "--list-bg", "Background"],
  ["background2", "--list-bg2", "Background 2"],
  ["mark", "--mark-fg", "Mark color"],
  ["cursor", "--cursor-bg", "Cursor color"],
  ["cursor_font", "--cursor-fg", "Cursor font"],
  ["title_active_text", "--path-active-fg", "Active side: text"],
  ["title_active_background", "--path-active-bg", "Active side: background"],
  ["title_inactive_text", "--path-fg", "Inactive side: text"],
  ["title_inactive_background", "--path-bg", "Inactive side: background"],
];

/** Options > Color > Other colors: settings.otherColors = { light: {}, dark: {} }, only what was changed. */
export const OTHER_FIELDS = [
  ["viewer_font", "--viewer-fg", "Lister: text"],
  ["viewer_background", "--viewer-bg", "Lister: background"],
  ["compare_changed", "--diff-change-bg", "Compare: changed lines"],
  ["compare_left", "--diff-left-bg", "Compare: only on the left"],
  ["compare_right", "--diff-right-bg", "Compare: only on the right"],
  ["hint_text", "--hint-fg", "Hint windows: text"],
  ["hint_background", "--hint-bg", "Hint windows: background"],
];

const HEX = /^#[0-9a-f]{6}$/;

/** "#ABC" / "#AABBCC" → "#aabbcc"; anything else → null (as normalize_hex in settings.rs). */
export function normalizeHex(text) {
  const m = /^#?([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(String(text ?? "").trim());
  if (!m) return null;
  const h = m[1].length === 3 ? [...m[1]].map((c) => c + c).join("") : m[1];
  return `#${h.toLowerCase()}`;
}

/** WCAG contrast ratio of two #rrggbb colours, 1 … 21. */
export function contrast(a, b) {
  const lum = (hex) => {
    const lin = (v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
    const [r, g, bl] = [1, 3, 5].map((i) => lin(parseInt(hex.slice(i, i + 2), 16)));
    return 0.2126 * r + 0.7152 * g + 0.0722 * bl;
  };
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
}

/** "light" or "dark": the mode on screen for a colour mode ("system" follows Windows). */
export const effectiveMode = (mode) =>
  mode === "light" || mode === "dark" ? mode : matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";

function toHex(css) {
  const m = /rgba?\(\s*(\d+)[,\s]+(\d+)[,\s]+(\d+)/.exec(css);
  return m ? `#${m.slice(1, 4).map((v) => Number(v).toString(16).padStart(2, "0")).join("")}` : null;
}

/**
 * The theme's own colours for both modes, read from the stylesheet (so styles.css is the one
 * place they are written; a Rust test checks settings.rs's defaults against it). A colour set
 * by applyColors is taken off for the moment of reading.
 */
export function defaultColors(fields = COLOR_FIELDS) {
  const root = document.documentElement.style;
  const saved = [...COLOR_FIELDS, ...OTHER_FIELDS].map(([, token]) => [token, root.getPropertyValue(token)]);
  for (const [token] of saved) root.removeProperty(token);
  const windowsCursor = document.documentElement.classList.contains("cursor-windows");
  document.documentElement.classList.remove("cursor-windows"); // it replaces the cursor colours
  const result = {};
  for (const mode of ["light", "dark"]) {
    const probe = document.body.appendChild(document.createElement("span"));
    probe.hidden = true;
    probe.style.colorScheme = mode;
    result[mode] = {};
    for (const [field, token] of fields) {
      probe.style.color = `var(${token})`;
      result[mode][field] = toHex(getComputedStyle(probe).color) ?? "#808080";
    }
    probe.remove();
  }
  for (const [token, value] of saved) if (value) root.setProperty(token, value);
  if (windowsCursor) document.documentElement.classList.add("cursor-windows");
  return result;
}

/** A complete colour config: what's valid in `stored`, defaults for the rest. */
export function completeColors(stored) {
  const d = defaultColors();
  const s = stored && typeof stored === "object" ? stored : {};
  const set = (mode) => Object.fromEntries(COLOR_FIELDS.map(([f]) => [f, normalizeHex(s[mode]?.[f]) ?? d[mode][f]]));
  return {
    mode: ["system", "light", "dark"].includes(s.mode) ? s.mode : "system",
    inverted_cursor: typeof s.inverted_cursor === "boolean" ? s.inverted_cursor : true,
    windows_cursor: s.windows_cursor === true,
    inverted_selection: typeof s.inverted_selection === "boolean" ? s.inverted_selection : false,
    light: set("light"),
    dark: set("dark"),
  };
}

/** The CSS for a config: token values and the classes on <html> for the cursor and selection styles. */
function colorCss(c, other) {
  const vars = {};
  for (const [field, token] of COLOR_FIELDS) {
    const l = c.light[field], d = c.dark[field];
    if (HEX.test(l) && HEX.test(d)) vars[token] = `light-dark(${l}, ${d})`;
  }
  // Changed in only one mode: the other keeps the theme's own colour.
  const changed = OTHER_FIELDS.filter(([field]) => normalizeHex(other?.light?.[field]) || normalizeHex(other?.dark?.[field]));
  const d = changed.length ? defaultColors(OTHER_FIELDS) : null;
  for (const [field, token] of changed) {
    vars[token] = `light-dark(${normalizeHex(other.light?.[field]) ?? d.light[field]}, ${normalizeHex(other.dark?.[field]) ?? d.dark[field]})`;
  }
  const classes = [];
  if (c.windows_cursor) classes.push("cursor-windows");
  else if (!c.inverted_cursor) classes.push("cursor-frame");
  if (c.inverted_selection) classes.push("inverted-selection");
  return { vars, classes };
}

/** Puts a colour config on screen, and keeps it for theme-boot.js so the next start paints it at once. */
export function applyColors(c, other = null) {
  const css = colorCss(c, other);
  const root = document.documentElement;
  for (const [, token] of [...COLOR_FIELDS, ...OTHER_FIELDS]) root.style.removeProperty(token);
  for (const [token, value] of Object.entries(css.vars)) root.style.setProperty(token, value);
  for (const cls of ["cursor-windows", "cursor-frame", "inverted-selection"]) root.classList.toggle(cls, css.classes.includes(cls));
  try {
    localStorage.setItem("catamaran.bootColors", JSON.stringify(css));
  } catch {
    // Only a start-up hint; settings.toml stays the real setting.
  }
}
