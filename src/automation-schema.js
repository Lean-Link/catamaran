// The schema the MCP server checks changes against (src-tauri/mcp/src/model.rs): every option of
// Configuration > Options (from PAGES in options.js), the colours, the commands, the built-in
// keys of the F1 list and the menu items. The window sends it with each `snapshot` and writes it
// to options-schema.json at every start, for changes made while Catamaran is closed.
// No DOM here, so tests/automation-schema.test.mjs runs it on the real option pages.

/** Settings the MCP server may never change: whether AI may control Catamaran is the user's call. */
export const PROTECTED = ["automation", "plugins"];

/** Commands that open a dialog in the window instead of acting at once. */
export const OPENS_DIALOG = new Set([
  "history", "frequent", "hotlist", "hotlistedit", "customcolumns", "viewmodes", "space", "pack", "unpack", "testarchive", "bgmanager", "search", "searchwindow", "multirename", "attributes",
  "properties", "comparefiles", "sync", "cdtree", "options", "palette", "journal", "workspaces", "workspacesave", "setup", "tcimport", "help", "editpath", "volumelabel", "sysinfo", "checksums", "verifysums", "split", "combine", "encode", "decode", "saveselfile", "loadselfile", "printlist", "printtree", "printfiles", "associate", "internalassoc", "changestartmenu", "changemainmenu", "netconnect", "netdisconnect", "ftpconnect", "ftpnew", "ftplist",
]);

/**
 * Commands `command_run` won't run, and why: AI control finds things, changes Catamaran's own
 * settings and moves around; it doesn't start programs, change files or close the window.
 */
export const NOT_RUNNABLE = new Map([
  ["terminal", "starts a command prompt"],
  ["edit", "starts the editor"],
  ["quit", "closes Catamaran"],
  ["phoneshare", "opens a folder to other devices on the network"],
  ["tcimport", "reads another program's settings file that the user picks"],
  ...["netconnect", "netdisconnect"].map((id) => [id, "opens Windows' dialog for network drives"]),
  ...["ftpconnect", "ftpnew", "ftplist", "ftpdisconnect"].map((id) => [id, "works with other computers, under the user's name"]),
  ...["printlist", "printtree", "printfiles"].map((id) => [id, "opens Windows' print dialog"]),
  ...["copy", "move", "mkdir", "delete", "rename", "newfile", "pack", "unpack", "multirename", "attributes", "sync", "volumelabel", "checksums", "split", "combine", "encode", "decode", "saveselfile", "editcomment", "clipcut", "clippaste", "journal", "undolast"]
    .map((id) => [id, "changes files (file tools aren't part of AI control yet)"]),
]);

const getPath = (obj, path) => path.split(".").reduce((o, k) => (o == null ? undefined : o[k]), obj);

/** What an Options item is, for the schema; null for items that aren't a value (notes, editors). */
function describe(item) {
  switch (item.type) {
    case "check":
      return { type: "bool" };
    case "radio":
    case "select":
      return { type: "choice", choices: item.choices.map(([value, label]) => ({ value, label })) };
    case "number":
      return { type: "number", min: item.min, max: item.max, step: item.step ?? 1, unit: item.unit || null };
    case "text":
    case "area":
      return { type: "text" };
    default:
      return null;
  }
}

/**
 * pages: PAGES from options.js; colorFields: COLOR_FIELDS from colors.js; colorDefaults:
 * defaultColors() ({ light: {...}, dark: {...} }); defaults: the settings before anything was
 * loaded; commands: COMMANDS (id → [title, key, run, pressed?]); keyHelp: KEY_HELP ([keys, what]);
 * menus: menuSpec(); defaultBars: { buttonBar, buttonBar2 }.
 */
export function buildSchema({ pages, colorFields = [], colorDefaults = {}, defaults = {}, commands = {}, keyHelp = [], menus = [], defaultBars = {}, version = "" }) {
  const options = [];
  const planned = [];
  const walk = (items, page, group) => {
    for (const item of items ?? []) {
      if (item.type === "planned") {
        planned.push({ label: item.label, page: page.title, pageId: page.id, group: group.title });
      } else if (item.key && !PROTECTED.includes(item.key.split(".")[0])) {
        const kind = describe(item);
        if (kind) {
          options.push({
            path: item.key,
            label: item.label || group.title || page.title,
            page: page.title,
            pageId: page.id,
            group: group.title || page.title,
            default: getPath(defaults, item.key) ?? null,
            ...kind,
          });
        }
      }
      walk(item.children, page, group);
    }
  };
  for (const page of pages) for (const group of page.groups ?? []) walk(group.items, page, group);

  // The colour pickers are one custom editor; each colour is its own option here.
  const colorPage = pages.find((p) => (p.groups ?? []).some((g) => (g.items ?? []).some((i) => i.key === "colors.mode")));
  for (const mode of ["light", "dark"]) {
    for (const [field, , label] of colorFields) {
      options.push({
        path: `colors.${mode}.${field}`,
        label: `${label} (${mode === "light" ? "Light" : "Dark"} colours)`,
        page: colorPage?.title ?? "Color",
        pageId: colorPage?.id ?? "color",
        group: "Colors",
        type: "color",
        default: colorDefaults?.[mode]?.[field] ?? null,
      });
    }
  }

  const menuItems = [];
  const walkMenu = (items, trail) => {
    for (const item of items ?? []) {
      if (!item || typeof item !== "object" || !item.label) continue;
      const path = [...trail, item.label.replace(/…$/, "")].join(" > ");
      if (item.items) walkMenu(typeof item.items === "function" ? item.items() : item.items, [...trail, item.label]);
      else menuItems.push({ path, key: item.key ?? "", enabled: typeof item.run === "function" });
    }
  };
  for (const top of menus) walkMenu(typeof top.items === "function" ? top.items() : top.items, [top.label]);

  return {
    version,
    options,
    planned,
    commands: Object.entries(commands).map(([id, [title, key]]) => ({
      id, title, key: key ?? "", dialog: OPENS_DIALOG.has(id), runnable: !NOT_RUNNABLE.has(id), notRunnableWhy: NOT_RUNNABLE.get(id) ?? null,
    })),
    builtinKeys: keyHelp.map(([keys, what]) => ({ keys, what })),
    menus: menuItems,
    defaults: { buttonBar: defaultBars.buttonBar ?? [], buttonBar2: defaultBars.buttonBar2 ?? [] },
  };
}
