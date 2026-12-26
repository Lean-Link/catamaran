// The window's side of the control channel (src-tauri/src/control.rs, docs/mcp-server-design.md):
// answers the MCP server's requests with the window's own functions, so a change made by an AI
// tool is the same as one made by hand: options go through applySettings (OK in the Options
// dialog), folders open through load(), commands run as their buttons do.
//
// The checks (option values, key names, command ids) are made by the MCP server before it asks
// for a change; this side still refuses settings it must never touch (`automation`), keeps the
// settings as they were before each change for Undo, and shows every change with an Undo button.
//
// Requests: permission, snapshot, status, commands, apply, undo, command, panel.go,
// panel.select, panel.view, plan.show, plan.status. A plan is only ever shown: no request
// applies one (that is the user's Enter in the plan pane, planpane.js).

import { ask, el } from "./dialog.js";
import { PAGES } from "./options.js";
import { COLOR_FIELDS, defaultColors } from "./colors.js";
import { buildSchema, NOT_RUNNABLE, PROTECTED } from "./automation-schema.js";

const UNDO_DEPTH = 20;
/** Top-level settings an `apply` may change besides the options. */
const OTHER_KEYS = ["buttonBar", "buttonBar2", "hotlist"];

let app = null;
const undoStack = []; // [{ summary, saved: { key: value } }]
const connections = new Map(); // conn → client name, for the "AI control" marker
let marker = null;
let note = null;
let noteTimer = 0;
let question = null; // the open "Allow AI control?" question, shared by connections that wait for it
/** Closes an unanswered question before control.rs stops waiting for it (PERMISSION_WAIT, 180 s). */
const QUESTION_WAIT = 170_000;
const QUESTION_TITLE = "Allow AI control?";

/**
 * Starts answering control requests. `deps` comes from main.js: settings, defaults, optionKeys,
 * commands, keyHelp, menuSpec, defaultBars, panels, getActiveSide, activate, load, newTab,
 * setView, setSort, setCursor, setMark, rebuild, currentName, fullName, samePath,
 * applySettings, buildButtonBars, syncButtons, saveSettings, dialogOpen, call, listen, version,
 * showPlan, planStatus.
 */
export async function initAutomation(deps) {
  app = deps;
  app.settings.automation ??= { allow: "ask" };
  await app.listen("control-request", ({ payload }) => handle(payload));
  await app.listen("control-connection", ({ payload }) => connectionChanged(payload));
  await app.call("control_ready");
  // For changes made while Catamaran is closed: the options of this version.
  app.call("control_write_schema", { schema: schema() }).catch(() => {});
}

async function handle({ id, conn, method, params }) {
  let ok = true;
  let value;
  try {
    const fn = METHODS[method];
    if (!fn) throw fail("bad_request", `Unknown request "${method}"`);
    value = (await fn(params ?? {}, conn)) ?? {};
  } catch (e) {
    ok = false;
    value = { kind: e.kind ?? "failed", message: e.message ?? String(e) };
  }
  app.call("control_reply", { id, ok, value }).catch(() => {});
}

function fail(kind, message) {
  return Object.assign(new Error(message), { kind });
}

const METHODS = {
  permission,
  snapshot: () => ({ schema: schema(), state: state() }),
  status,
  commands: () => ({
    running: true,
    commands: Object.entries(app.commands).map(([id, [title, key, , pressed]]) => ({
      id, title, key: key ?? "", pressed: pressed ? !!pressed() : null, runnable: !NOT_RUNNABLE.has(id), notRunnableWhy: NOT_RUNNABLE.get(id) ?? null,
    })),
  }),
  apply,
  undo,
  command: runCommand,
  "panel.go": panelGo,
  "panel.select": panelSelect,
  "panel.view": panelView,
  "plan.show": (params, conn) => app.showPlan({ ...params, client: connections.get(conn) ?? "" }),
  "plan.status": () => app.planStatus(),
};

// ---------- Permission ----------

async function permission({ client }) {
  const allow = app.settings.automation?.allow ?? "ask";
  if (allow === "always") return { allowed: true };
  if (allow === "never") return { allowed: false };
  question ??= askPermission(client).finally(() => {
    question = null;
  });
  return question;
}

async function askPermission(client) {
  if (!app.demo) {
    const win = window.__TAURI__.window.getCurrentWindow();
    win.unminimize().catch(() => {});
    win.setFocus().catch(() => {});
  }
  const who = String(client || "An AI tool");
  let unanswered = false;
  const timer = setTimeout(() => {
    unanswered = true;
    // The same as Escape: the question closes and counts as "don't allow".
    const dlg = [...document.querySelectorAll("dialog.modal")].find((d) => d.querySelector("h2")?.textContent === QUESTION_TITLE);
    dlg?.dispatchEvent(new Event("cancel"));
  }, QUESTION_WAIT);
  const answer = await ask({
    title: QUESTION_TITLE,
    message: `${who[0].toUpperCase()}${who.slice(1)} wants to control Catamaran: find things, change options, layout and shortcuts, open folders and run Catamaran's own commands. It can't run other programs or change files. Every change shows here with an Undo button.`,
    detail: ["You can change this later in Configuration > Options > Misc > AI control."],
    buttons: [
      { label: "Allow this time", value: "once" },
      { label: "Always allow", value: "always" },
      { label: "Don't allow", value: "no" },
    ],
  });
  clearTimeout(timer);
  if (answer === "always") {
    app.settings.automation = { ...app.settings.automation, allow: "always" };
    app.saveSettings();
  }
  return { allowed: answer === "once" || answer === "always", unanswered };
}

function connectionChanged({ conn, state: what, client }) {
  if (what === "allowed") connections.set(conn, client);
  else connections.delete(conn);
  if (!connections.size) {
    marker?.remove();
    marker = null;
    return;
  }
  if (!marker) {
    marker = el("button", { type: "button", className: "ai-control" });
    Object.assign(marker.style, {
      position: "fixed", right: "8px", bottom: "4px", zIndex: 50, font: "inherit", fontSize: "11px",
      padding: "1px 8px", borderRadius: "9px", border: "1px solid var(--accent)", background: "var(--accent)",
      color: "var(--accent-fg)", cursor: "pointer",
    });
    marker.addEventListener("click", () => app.call("control_disconnect").catch(() => {}));
    document.body.append(marker);
  }
  marker.textContent = "AI control";
  marker.title = `Controlled by: ${[...connections.values()].join(", ")}. Click to disconnect.`;
}

// ---------- What the server reads ----------

function schema() {
  return buildSchema({
    pages: PAGES,
    colorFields: COLOR_FIELDS,
    colorDefaults: defaultColors(),
    defaults: app.defaults,
    commands: app.commands,
    keyHelp: app.keyHelp,
    menus: app.menuSpec(),
    defaultBars: app.defaultBars,
    version: app.version ?? "",
  });
}

/** The settings as settings.toml holds them, without the window state (panels, history…). */
function state() {
  const out = {};
  for (const key of [...app.optionKeys, ...OTHER_KEYS, ...PROTECTED]) {
    if (app.settings[key] !== undefined) out[key] = structuredClone(app.settings[key]);
  }
  return out;
}

function panelInfo(p) {
  return {
    side: p.side,
    path: p.path,
    view: p.view,
    columnSet: p.view === "custom" ? p.customName : undefined,
    viewMode: p.viewMode || undefined,
    sort: p.sort,
    cursor: app.currentName(p),
    marked: [...p.marked].slice(0, 200),
    markedCount: p.marked.size,
    items: p.items.filter((it) => !it.up).length,
    tabs: p.tabs.map((t) => t.path),
    tabIndex: p.tabIndex,
    insideArchive: !!p.arc,
  };
}

function status() {
  return {
    activeSide: app.getActiveSide(),
    left: panelInfo(app.panels.left),
    right: panelInfo(app.panels.right),
    version: app.version ?? "",
  };
}

// ---------- Changes and Undo ----------

const setPath = (obj, path, value) => {
  const keys = path.split(".");
  const last = keys.pop();
  const parent = keys.reduce((o, k) => (o[k] = o[k] && typeof o[k] === "object" ? o[k] : {}), obj);
  parent[last] = value;
};

/** `set`: settings path → value, already checked by the MCP server. */
function apply({ set, summary }) {
  const entries = Object.entries(set ?? {});
  if (!entries.length) throw fail("bad_request", "Nothing to change");
  // The Options dialog keeps its own copy and would put the old values back on OK.
  if (app.dialogOpen()) throw fail("busy", "A dialog is open in Catamaran; ask the user to close it first");
  const tops = new Set(entries.map(([path]) => path.split(".")[0]));
  for (const top of tops) {
    if (PROTECTED.includes(top)) throw fail("not_allowed", "AI control and plugins can only be changed by Catamaran's user");
    if (!app.optionKeys.includes(top) && !OTHER_KEYS.includes(top)) throw fail("invalid", `"${top}" isn't a setting that can be changed`);
  }
  const saved = Object.fromEntries([...tops].map((top) => [top, structuredClone(app.settings[top])]));
  writeSettings(entries);
  undoStack.push({ summary: summary || "Changed by AI", saved });
  if (undoStack.length > UNDO_DEPTH) undoStack.shift();
  showNote(summary || "Changed by AI", true);
  return { ok: true, undo: "options_undo, or the Undo button in the window" };
}

/** Writes values through the same paths a user's change takes. */
function writeSettings(entries) {
  const next = {};
  let bars = false;
  for (const [path, value] of entries) {
    const top = path.split(".")[0];
    if (app.optionKeys.includes(top)) {
      next[top] ??= structuredClone(app.settings[top]);
      if (path === top) next[top] = structuredClone(value);
      else setPath(next, path, structuredClone(value));
    } else {
      app.settings[top] = structuredClone(value);
      bars ||= top.startsWith("buttonBar");
    }
  }
  if (Object.keys(next).length) app.applySettings(next); // redraws and saves
  if (bars) {
    app.buildButtonBars();
    app.syncButtons();
  }
  app.saveSettings();
}

function undo() {
  if (app.dialogOpen()) throw fail("busy", "A dialog is open in Catamaran; ask the user to close it first");
  const last = undoStack.pop();
  if (!last) throw fail("failed", "Nothing to undo: no change was made through MCP since Catamaran started");
  writeSettings(Object.entries(last.saved).map(([top, value]) => [top, value]));
  showNote(`Undone: ${last.summary}`, false);
  return { undone: last.summary, left: undoStack.length };
}

function showNote(text, canUndo) {
  note?.remove();
  clearTimeout(noteTimer);
  const undoBtn = canUndo ? el("button", { type: "button", textContent: "Undo" }) : null;
  const close = el("button", { type: "button", textContent: "×", title: "Close" });
  note = el("div", { className: "ai-note", role: "status" }, el("span", { textContent: text }), undoBtn, close);
  Object.assign(note.style, {
    position: "fixed", left: "50%", bottom: "40px", transform: "translateX(-50%)", zIndex: 60, display: "flex",
    gap: "10px", alignItems: "center", maxWidth: "80vw", padding: "6px 10px", borderRadius: "6px",
    background: "var(--chrome-bg)", color: "var(--app-fg)", border: "1px solid var(--border)", boxShadow: "var(--shadow)",
  });
  undoBtn?.addEventListener("click", () => {
    try {
      undo();
    } catch {
      // Nothing left to undo.
    }
  });
  close.addEventListener("click", () => note?.remove());
  document.body.append(note);
  noteTimer = setTimeout(() => note?.remove(), 10000);
}

// ---------- Commands and panels ----------

async function runCommand({ id }) {
  const command = app.commands[id];
  if (!command) throw fail("invalid", `No command "${id}" (commands_list lists them)`);
  if (NOT_RUNNABLE.has(id)) throw fail("refused", `"${id}" isn't available through AI control: it ${NOT_RUNNABLE.get(id)}`);
  if (id === "view" && app.settings.edit?.viewer) throw fail("refused", "\"view\" isn't available through AI control here: F3 starts an external viewer");
  await command[2]();
  return { ran: id, title: command[0], pressed: command[3] ? !!command[3]() : null };
}

function sideOf(side) {
  const active = app.getActiveSide();
  switch (side ?? "active") {
    case "left":
    case "right":
      return side;
    case "active":
      return active;
    case "other":
      return active === "left" ? "right" : "left";
    default:
      throw fail("invalid", `No panel "${side}": use left, right, active or other`);
  }
}

/** A hotlist entry by its folder name, or the path as given. */
function resolveFolder(path) {
  const text = String(path ?? "").trim();
  if (!text) throw fail("invalid", "No folder given");
  if (/^([a-z]:|\\\\|\/)/i.test(text)) return text;
  const name = text.toLowerCase();
  const hit = (app.settings.hotlist ?? []).find((h) => h.replace(/[\\/]+$/, "").split(/[\\/]/).pop().toLowerCase() === name);
  if (hit) return hit;
  throw fail("invalid", `"${text}" is neither a full path nor a hotlist entry`);
}

async function panelGo({ path, side, select, newTab }) {
  const p = app.panels[sideOf(side)];
  const folder = resolveFolder(path);
  if (newTab) {
    app.newTab(p, folder);
  } else {
    const ok = await app.load(p, folder, { select: select ?? undefined });
    if (ok === false || !app.samePath(p.path, folder)) {
      if (!app.samePath(p.path, folder)) throw fail("failed", `Couldn't open ${folder} (missing, or no access)`);
    }
  }
  if (select) selectName(p, select);
  return panelInfo(p);
}

function findItem(p, name) {
  const want = String(name).toLowerCase();
  return p.items.findIndex((it) => !it.up && app.fullName(it).toLowerCase() === want);
}

function selectName(p, name) {
  const i = findItem(p, name);
  if (i >= 0) app.setCursor(p, i);
  return i >= 0;
}

function panelSelect({ side, cursor, mark, unmark, clear, focus }) {
  const s = sideOf(side);
  const p = app.panels[s];
  const notFound = [];
  if (clear) p.marked.clear();
  for (const [names, on] of [[mark, true], [unmark, false]]) {
    for (const name of names ?? []) {
      const i = findItem(p, name);
      if (i < 0) notFound.push(name);
      else app.setMark(p, p.items[i], on);
    }
  }
  const keep = cursor ?? app.currentName(p);
  app.rebuild(p, keep);
  if (cursor && !selectName(p, cursor)) notFound.push(cursor);
  if (focus) app.activate(s);
  return { ...panelInfo(p), notFound };
}

const VIEWS = ["brief", "full", "comments", "custom", "thumbs", "tree"];
const SORTS = ["name", "ext", "time", "size", "comment", "none"];

function panelView({ side, mode, view, column_set, sort, descending }) {
  const p = app.panels[sideOf(side)];
  if (mode != null) {
    const names = app.viewModes();
    if (!names.includes(mode)) throw fail("invalid", names.length ? `No view mode "${mode}": use ${names.join(", ")}` : "There are no custom view modes yet (Options > View Mode)");
    app.setViewMode(p, mode);
  }
  if (view != null) {
    if (!VIEWS.includes(view)) throw fail("invalid", `No view "${view}": use ${VIEWS.join(", ")}`);
    if (view === "custom") {
      const names = app.columnSets();
      if (!names.length) throw fail("invalid", "There are no column sets yet (Options > Custom columns)");
      const name = column_set ?? p.customName ?? names[0];
      if (!names.includes(name)) throw fail("invalid", `No column set "${name}": use ${names.join(", ")}`);
      app.setView(p, view, name);
    } else app.setView(p, view);
  }
  if (sort != null || descending != null) {
    const by = sort === "date" ? "time" : sort ?? p.sort.by;
    if (!SORTS.includes(by)) throw fail("invalid", `No sort "${by}": use ${SORTS.join(", ")}`);
    if (p.sort.by !== by) app.setSort(p, by); // a new column starts ascending
    if (descending != null && p.sort.desc !== !!descending) app.setSort(p, by); // the same column flips
  }
  return panelInfo(p);
}
