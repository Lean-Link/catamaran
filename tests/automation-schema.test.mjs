// The options schema the MCP server checks changes against (src/automation-schema.js), built from
// the real Options pages. Run: `npm.cmd test` (node --test), also run by `cargo test` through
// src-tauri/tests/frontend_js.rs.
import { test } from "node:test";
import assert from "node:assert/strict";
import { PAGES } from "../src/options.js";
import { COLOR_FIELDS } from "../src/colors.js";
import { buildSchema, NOT_RUNNABLE } from "../src/automation-schema.js";

const defaults = {
  layout: { status: true }, font: { size: 11.5 }, quickSearch: { mode: "ctrlAlt" }, automation: { allow: "ask" },
};
const commands = { reread: ["Reread both panels", "Ctrl+R", () => {}], delete: ["Delete", "F8", () => {}], search: ["Search", "Alt+F7", () => {}] };
const schema = buildSchema({
  pages: PAGES, colorFields: COLOR_FIELDS, colorDefaults: { light: { mark: "#c00000" }, dark: {} }, defaults, commands,
  keyHelp: [["Tab", "Switch panel"]],
  menus: [{ label: "Files", items: [{ label: "Pack…", key: "Alt+F5", run: () => {} }, "-", { label: "Print", key: "" }] }],
  defaultBars: { buttonBar: ["reread"], buttonBar2: [] },
});

test("every option has a path, a page and a type the server knows", () => {
  assert.ok(schema.options.length > 50, `only ${schema.options.length} options`);
  for (const o of schema.options) {
    assert.match(o.path, /^[a-zA-Z]+(\.[a-zA-Z_0-9]+)*$/, o.path);
    assert.ok(o.page && o.pageId && o.label, o.path);
    assert.ok(["bool", "choice", "number", "text", "color"].includes(o.type), `${o.path}: ${o.type}`);
    if (o.type === "choice") assert.ok(o.choices.length > 1 && o.choices.every((c) => c.label), o.path);
    if (o.type === "number") assert.ok(o.min <= o.max, o.path);
  }
  const paths = schema.options.map((o) => o.path);
  assert.equal(new Set(paths).size, paths.length, "a path is listed twice");
});

test("nested options and defaults are found", () => {
  const status = schema.options.find((o) => o.path === "layout.status");
  assert.equal(status?.type, "bool");
  assert.equal(status.default, true);
  assert.equal(schema.options.find((o) => o.path === "font.size")?.type, "number");
  assert.deepEqual(schema.planned, []); // every row of the dialog works
});

test("whether AI may control Catamaran is never an option it can change", () => {
  assert.ok(!schema.options.some((o) => o.path.startsWith("automation")));
});

test("each colour of each mode is its own option", () => {
  const mark = schema.options.find((o) => o.path === "colors.light.mark");
  assert.equal(mark?.type, "color");
  assert.equal(mark.default, "#c00000");
  assert.equal(schema.options.filter((o) => o.type === "color").length, COLOR_FIELDS.length * 2);
});

test("commands, menus and keys are described", () => {
  assert.deepEqual(schema.commands.find((c) => c.id === "search"), {
    id: "search", title: "Search", key: "Alt+F7", dialog: true, runnable: true, notRunnableWhy: null,
  });
  assert.equal(schema.commands.find((c) => c.id === "delete").runnable, false);
  assert.ok(NOT_RUNNABLE.has("terminal"));
  assert.deepEqual(schema.menus, [
    { path: "Files > Pack", key: "Alt+F5", enabled: true },
    { path: "Files > Print", key: "", enabled: false },
  ]);
  assert.deepEqual(schema.builtinKeys, [{ keys: "Tab", what: "Switch panel" }]);
  assert.deepEqual(schema.defaults.buttonBar, ["reread"]);
});
