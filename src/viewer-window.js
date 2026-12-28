// The F3 viewer window (viewer.html). Rust opened it with the file to show (open_viewer_window);
// this asks for that file once, then runs the same Lister as everywhere else (viewer.js).
//
// N / P ask the main window for the next / previous file of the panel it came from
// (`viewer-step` → `viewer-file`, see viewerWindows in main.js). Esc / Q close only this window;
// Rust then gives the main window the keyboard back.

import { localize } from "./i18n.js";
import { altLettersOnMac, platformOf } from "./platform.js";
import { createLister } from "./viewer.js";

altLettersOnMac(window, platformOf(navigator.userAgent)); // Option+F means Alt+F there; before every other key handler

const { invoke } = window.__TAURI__.core;
const { emitTo, listen } = window.__TAURI__.event;
const win = window.__TAURI__.window.getCurrentWindow();

// Theme: the same Light / Dark / System choice as the main window (theme-boot.js covers the
// first frame; this follows later changes made while the window is open).
function applyTheme(value) {
  const valid = value === "light" || value === "dark" ? value : null;
  if (valid) document.documentElement.dataset.theme = valid;
  else delete document.documentElement.dataset.theme;
  win.setTheme(valid).catch(() => {}); // title bar in the same colours
}
try {
  applyTheme(localStorage.getItem("catamaran.bootTheme"));
} catch {
  // No storage: follow Windows.
}
window.addEventListener("storage", (e) => {
  if (e.key === "catamaran.bootTheme") applyTheme(e.newValue);
  if (e.key === "catamaran.bootColors") applyBootColors(e.newValue); // Options > Color, changed meanwhile
});

let bootTokens = [...document.documentElement.style].filter((t) => /-(bg|fg|bg2)$/.test(t));
function applyBootColors(stored) {
  const root = document.documentElement.style;
  for (const token of bootTokens) root.removeProperty(token);
  const vars = JSON.parse(stored ?? "null")?.vars ?? {};
  bootTokens = Object.keys(vars);
  for (const [token, value] of Object.entries(vars)) root.setProperty(token, value);
}

let stepId = 0;
const waiting = new Map(); // request id -> resolve
listen("viewer-file", ({ payload }) => {
  if (payload.label !== win.label) return; // meant for another viewer window
  const done = waiting.get(payload.id);
  if (!done) return;
  waiting.delete(payload.id);
  done(payload.file ?? null);
});

/** N / P: the main window answers with the neighbouring file, or null at the end of the list. */
function navigate(dir) {
  const id = ++stepId;
  return new Promise((resolve) => {
    waiting.set(id, resolve);
    emitTo("main", "viewer-step", { label: win.label, id, dir, title: lister.file?.title ?? null })
      .catch(() => {
        waiting.delete(id);
        resolve(null);
      });
    // The main window may be busy with a dialog; don't wait forever.
    setTimeout(() => {
      if (waiting.delete(id)) resolve(null);
    }, 3000);
  });
}

// Options > Edit/View: lines per mouse-wheel notch (0 = Windows' setting).
const stored = await invoke("load_settings").catch(() => null);
const wheelLines = Number.isFinite(stored?.viewer?.wheelLines) ? stored.viewer.wheelLines : 3;

const lister = createLister({
  call: invoke,
  listen,
  wheelLines,
  file: null,
  navigate,
  variant: "window",
  onClose: () => win.close(),
  onTitle: (title) => {
    document.title = `Lister - [${title}]`;
    win.setTitle(document.title).catch(() => {});
    remember(lister.file);
  },
});

// Rust hands the file out once. If the page loads again (the dev server's live reload, or the
// webview recovering), show the file this window last showed instead of nothing.
const SHOWN_KEY = "catamaran.listerFile";
function remember(shown) {
  try {
    if (shown?.path) sessionStorage.setItem(SHOWN_KEY, JSON.stringify({ path: shown.path, title: shown.title }));
  } catch {
    // No storage: a reload shows "Nothing to show." as before.
  }
}
function lastShown() {
  try {
    const shown = JSON.parse(sessionStorage.getItem(SHOWN_KEY) ?? "null");
    return typeof shown?.path === "string" ? shown : null;
  } catch {
    return null;
  }
}

// Block the webview's own shortcuts (F5 reload, Ctrl+P…) that the Lister doesn't use.
document.addEventListener("keydown", (e) => {
  if (/^F([1-9]|1[0-2])$/.test(e.key) && !(e.altKey && e.key === "F4")) e.preventDefault();
});
document.addEventListener("contextmenu", (e) => {
  if (!e.target.closest("input, .lister-lines")) e.preventDefault();
});

document.body.append(lister.root);
const file = (await invoke("viewer_window_file")) ?? lastShown();
if (file) {
  lister.focus();
  lister.load(file);
} else {
  lister.root.append(Object.assign(document.createElement("p"), { className: "lister-msg", textContent: "Nothing to show." }));
  // Nothing loaded means the Lister's own keys aren't listening: Esc / Q still close the window.
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" || e.key === "q" || e.key === "Q") win.close();
  });
}
localize(document.body);
