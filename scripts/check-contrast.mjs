// Checks every text/background pair the UI draws, in Light and Dark, against WCAG contrast
// minimums: 4.5:1 for text, 3:1 for icons, focus rings and disabled items. Reads the tokens from
// src/styles.css (each `--name: light-dark(<light>, <dark>)`), so it checks what ships.
//   node scripts/check-contrast.mjs        exits 1 if any pair is too low
import { readFileSync } from "node:fs";

const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
const block = css.slice(css.indexOf(":root {"), css.indexOf(":root[data-theme=\"light\"]"));
const raw = Object.fromEntries([...block.matchAll(/(--[\w-]+):\s*([^;]+);/g)].map((m) => [m[1], m[2].trim()]));

/** A token's value in one mode ("light" = 0, "dark" = 1), following var() references. */
function resolve(name, mode, seen = new Set()) {
  if (seen.has(name)) throw new Error(`cycle at ${name}`);
  seen.add(name);
  let v = raw[name];
  if (v == null) throw new Error(`unknown token ${name}`);
  const ld = /^light-dark\((.+)\)$/.exec(v);
  if (ld) {
    const parts = splitTop(ld[1]);
    v = parts[mode].trim();
  }
  const ref = /^var\((--[\w-]+)\)$/.exec(v);
  return ref ? resolve(ref[1], mode, seen) : v;
}
function splitTop(s) {
  let depth = 0, cut = -1;
  for (let i = 0; i < s.length; i++) {
    if (s[i] === "(") depth++;
    else if (s[i] === ")") depth--;
    else if (s[i] === "," && depth === 0) { cut = i; break; }
  }
  return [s.slice(0, cut), s.slice(cut + 1)];
}
function rgba(c) {
  let m = /^#([0-9a-f]{6})$/i.exec(c);
  if (m) return [0, 2, 4].map((i) => parseInt(m[1].slice(i, i + 2), 16)).concat(1);
  m = /^rgb\(\s*(\d+)\s+(\d+)\s+(\d+)\s*(?:\/\s*([\d.]+))?\s*\)$/.exec(c);
  if (m) return [+m[1], +m[2], +m[3], m[4] == null ? 1 : +m[4]];
  throw new Error(`can't read colour ${c}`);
}
const over = (top, under) => top.slice(0, 3).map((v, i) => v * top[3] + under[i] * (1 - top[3])).concat(1);
const lum = ([r, g, b]) => {
  const lin = (v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
};
const ratio = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p); return (x + 0.05) / (y + 0.05); };

// [what, foreground token, background token, minimum, optional surface under a translucent bg]
const T = 4.5, UI = 3;
const PAIRS = [
  ["Window text", "--app-fg", "--app-bg", T],
  ["Secondary text on window", "--muted-fg", "--app-bg", T],
  ["Secondary text on bars", "--muted-fg", "--chrome-bg", T],
  ["Secondary text in dialogs", "--muted-fg", "--dialog-bg", T],
  ["Secondary text on subtle panels", "--muted-fg", "--subtle-bg", T],
  ["Menu bar", "--menubar-fg", "--menubar-bg", T],
  ["Menu bar, open title", "--menubar-hot-fg", "--menubar-hot-bg", T],
  ["Menu item", "--menu-fg", "--menu-bg", T],
  ["Menu item, highlighted", "--menu-hot-fg", "--menu-hot-bg", T],
  ["Menu shortcut", "--menu-key-fg", "--menu-bg", T],
  ["Menu item, disabled", "--menu-disabled-fg", "--menu-bg", UI],
  ["Menu item, disabled + highlighted", "--menu-disabled-fg", "--menu-disabled-hot-bg", UI],
  ["Button bar icons", "--toolbar-fg", "--toolbar-bg", UI],
  ["Button bar icons, hover", "--toolbar-fg", "--toolbar-hover-bg", UI],
  ["Button bar icons, pressed", "--toolbar-fg", "--toolbar-pressed-bg", UI],
  ["Button bar 2 icons", "--toolbar-fg", "--vbar-bg", UI],
  ["Small buttons", "--button-fg", "--button-bg", T],
  ["Small buttons, hover", "--button-fg", "--button-hover-bg", T],
  ["Text fields", "--input-fg", "--input-bg", T],
  ["Drive row text", "--app-fg", "--drive-bg", T],
  ["Drive free space", "--drive-info-fg", "--drive-bg", T],
  ["Path header, inactive panel", "--path-fg", "--path-bg", T],
  ["Path header, active panel", "--path-active-fg", "--path-active-bg", T],
  ["Path header button hover, inactive", "--path-fg", "--path-hover-bg", T, "--path-bg"],
  ["Path header button hover, active", "--path-active-fg", "--path-hover-bg", T, "--path-active-bg"],
  ["Folder tab", "--tab-fg", "--tab-bg", T],
  ["Column titles", "--cols-fg", "--cols-bg", T],
  ["Column titles, hover", "--cols-fg", "--cols-hover-bg", T],
  ["Sorted column title", "--cols-sorted-fg", "--cols-sorted-bg", T],
  ["Files", "--list-fg", "--list-bg", T],
  ["Folders", "--dir-fg", "--list-bg", T],
  ["Hidden/system files", "--hidden-fg", "--list-bg", T],
  ["Marked files", "--mark-fg", "--list-bg", T],
  ["Files, every second row", "--list-fg", "--list-bg2", T],
  ["Marked files, every second row", "--mark-fg", "--list-bg2", T],
  ["Marked files, inverted selection", "--list-bg", "--mark-fg", T],
  ["Cursor (active panel)", "--cursor-fg", "--cursor-bg", T],
  ["Marked file under the cursor", "--cursor-mark-fg", "--cursor-bg", T],
  ["Cursor (inactive panel), file", "--list-fg", "--cursor-inactive-bg", T],
  ["Cursor (inactive panel), folder", "--dir-fg", "--cursor-inactive-bg", T],
  ["Cursor (inactive panel), hidden", "--hidden-fg", "--cursor-inactive-bg", T],
  ["Cursor (inactive panel), marked", "--mark-fg", "--cursor-inactive-bg", T],
  ["Cursor outline (inactive panel)", "--cursor-inactive-border", "--list-bg", UI],
  ["Status bar", "--status-fg", "--status-bg", T],
  ["Status bar error", "--error-fg", "--status-bg", T],
  ["Command line prompt", "--cmd-prompt-fg", "--cmd-bg", T],
  ["Function keys", "--fkey-fg", "--fkey-bg", T],
  ["Function keys, hover", "--fkey-fg", "--fkey-hover-bg", T],
  ["Function keys, pressed", "--fkey-fg", "--fkey-active-bg", T],
  ["Function key caps", "--kbd-fg", "--kbd-bg", T],
  ["Dialog text", "--dialog-fg", "--dialog-bg", T],
  ["Dialog, newer file", "--link-fg", "--dialog-bg", T],
  ["Dialog, disabled option", "--disabled-fg", "--dialog-bg", UI],
  ["Primary button", "--accent-fg", "--accent", T],
  ["Delete button", "--danger-fg", "--danger", T],
  ["Focus ring on window", "--focus-ring", "--app-bg", UI],
  ["Focus ring on bars", "--focus-ring", "--chrome-bg", UI],
  ["Focus ring in dialogs", "--focus-ring", "--dialog-bg", UI],
  ["Demo badge", "--badge-fg", "--badge-bg", T],
  ["Viewer text", "--list-fg", "--list-bg", T],
  ["Viewer offsets (hex)", "--muted-fg", "--list-bg", T],
  ["Viewer search hit", "--find-fg", "--find-bg", T],
  ["Compare / sync: changed line", "--app-fg", "--diff-change-bg", T],
  ["Compare / sync: left-only line", "--app-fg", "--diff-left-bg", T],
  ["Compare / sync: right-only line", "--app-fg", "--diff-right-bg", T],
  ["Compare / sync: line numbers", "--muted-fg", "--diff-change-bg", T],
];

let failed = 0;
for (const [mode, name] of [[0, "Light"], [1, "Dark"]]) {
  console.log(`\n${name}`);
  for (const [what, fg, bg, min, under] of PAIRS) {
    let b = rgba(resolve(bg, mode));
    if (b[3] < 1) b = over(b, rgba(resolve(under ?? "--app-bg", mode)));
    const r = ratio(rgba(resolve(fg, mode)), b);
    const ok = r >= min;
    if (!ok) failed++;
    console.log(`  ${ok ? "ok  " : "LOW "} ${r.toFixed(2).padStart(5)}:1 (min ${min})  ${what}`);
  }
  const act = ratio(rgba(resolve("--path-active-bg", mode)), rgba(resolve("--path-bg", mode)));
  console.log(`  info  ${act.toFixed(2)}:1  active vs inactive path header (the original: 1.30:1 in Light)`);
}
console.log(failed ? `\n${failed} pair(s) below the minimum` : "\nAll pairs meet the minimum.");
process.exit(failed ? 1 : 0);
