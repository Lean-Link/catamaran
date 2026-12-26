// Options > View Mode (the user's named view modes) and Options > View Mode > Auto Switch Mode
// (the rules that pick one). Edits go to the dialog's draft, so Cancel drops them.

import { el } from "./dialog.js";
import { cleanSets, freeName } from "./columns.js";
import { MODE_SORTS, MODE_VIEWS, cleanModes, cleanRules } from "./viewmodes.js";

const button = (textContent, title, run) => {
  const b = el("button", { type: "button", textContent, title });
  b.addEventListener("click", run);
  return b;
};
const select = (pairs, value, ariaLabel, change) => {
  const s = el("select", { ariaLabel }, ...pairs.map(([v, label]) => new Option(label, v)));
  s.value = value;
  s.addEventListener("change", () => change(s.value));
  return s;
};
const input = (props, change) => {
  const i = el("input", { type: "text", spellcheck: false, ...props });
  i.addEventListener("input", () => change(i.value));
  return i;
};
const move = (list, i, by) => list.splice(i + by, 0, ...list.splice(i, 1));

export function viewModesEditor({ draft, markDirty }) {
  draft.viewModes ??= { list: null };
  const modes = (draft.viewModes.list = cleanModes(draft.viewModes.list));
  const sets = cleanSets(draft.customColumns?.sets).map((s) => s.name);
  let sel = modes.length ? 0 : -1;
  const list = el("select", { className: "cs-list", size: 5, ariaLabel: "View modes" });
  const editor = el("div", { className: "cs-editor vm-editor" });
  const taken = (skip) => modes.filter((_, i) => i !== skip).map((m) => m.name);

  function changed(redraw = true) {
    markDirty();
    if (redraw) draw();
  }
  const add = (mode) => {
    modes.push(mode);
    sel = modes.length - 1;
    changed();
    editor.querySelector("input")?.select();
  };
  const blank = { view: "full", set: "", sort: "", desc: false, filter: "", font: "", background: "" };
  const create = button("New", "A new view mode", () => add({ ...blank, name: freeName("New view mode", taken()) }));
  const copy = button("Copy", "A copy of the selected mode", () => add({ ...modes[sel], name: freeName(modes[sel].name, taken()) }));
  const remove = button("Delete", "Delete the selected mode", () => {
    modes.splice(sel, 1);
    sel = Math.min(sel, modes.length - 1);
    changed();
  });
  const up = button("▲", "Move up", () => { move(modes, sel--, -1); changed(); });
  const down = button("▼", "Move down", () => { move(modes, sel++, 1); changed(); });
  list.addEventListener("change", () => {
    sel = Number(list.value);
    draw();
  });

  function drawList() {
    list.replaceChildren(...modes.map((m, i) => new Option(m.name, i)));
    list.value = sel;
    copy.disabled = remove.disabled = sel < 0;
    up.disabled = sel <= 0;
    down.disabled = sel < 0 || sel === modes.length - 1;
  }

  /** A colour that can also be "as the theme": a tick box and a picker. */
  function color(m, key, fallback) {
    const pick = el("input", { type: "color", value: m[key] || fallback, disabled: !m[key], ariaLabel: `${key} color` });
    const on = el("input", { type: "checkbox", checked: !!m[key], ariaLabel: `Own ${key} color` });
    const set = () => {
      pick.disabled = !on.checked;
      m[key] = on.checked ? pick.value : "";
      changed(false);
    };
    on.addEventListener("change", set);
    pick.addEventListener("input", set);
    return [on, pick];
  }

  function draw() {
    drawList();
    editor.replaceChildren();
    const m = modes[sel];
    if (!m) return;
    const name = el("input", { type: "text", value: m.name, spellcheck: false, ariaLabel: "Name of the mode" });
    name.addEventListener("change", () => {
      const old = m.name;
      m.name = name.value = freeName(name.value.trim() || "New view mode", taken(sel));
      for (const r of draft.autoSwitch?.rules ?? []) if (r.mode === old) r.mode = m.name;
      changed(false);
      drawList();
    });
    const row = (label, ...controls) => el("div", { className: "vm-row" }, el("span", { textContent: label }), ...controls);
    const desc = el("input", { type: "checkbox", checked: m.desc, disabled: !m.sort || m.sort === "none" });
    desc.addEventListener("change", () => { m.desc = desc.checked; changed(false); });
    editor.append(
      row("Name", name),
      row("View", select(Object.entries(MODE_VIEWS), m.view, "View", (v) => {
        m.view = v;
        if (v === "custom" && !sets.includes(m.set)) m.set = sets[0] ?? "";
        changed();
      }), m.view === "custom" && select(sets.map((s) => [s, s]), m.set, "Column set", (v) => { m.set = v; changed(false); })),
      row("Sort by", select(Object.entries(MODE_SORTS), m.sort, "Sort by", (v) => { m.sort = v; changed(); }),
        el("label", {}, desc, " Reversed")),
      row("Show only", input({ value: m.filter, placeholder: "(as it is)   *.jpg;*.png | *.tmp", ariaLabel: "File filter" }, (v) => { m.filter = v; changed(false); })),
      row("Colors", el("label", {}, "Font ", ...color(m, "font", "#1a1a1a")), el("label", {}, "Background ", ...color(m, "background", "#ffffff"))));
  }

  draw();
  return [
    el("div", { className: "cs-top" }, list, el("div", { className: "cs-buttons" }, create, copy, remove, el("div", { className: "vm-updown" }, up, down))),
    editor,
    el("div", { className: "opt-note", textContent: "Pick a mode in the Show menu (Custom View Modes). Choosing Full, Brief or another view leaves the mode and its colors." }),
  ];
}

export function autoSwitchEditor({ draft, markDirty }) {
  draft.autoSwitch ??= { on: false, rules: [] };
  const rules = (draft.autoSwitch.rules = cleanRules(draft.autoSwitch.rules));
  draft.viewModes ??= { list: null };
  const names = (draft.viewModes.list = cleanModes(draft.viewModes.list)).map((m) => m.name);
  const table = el("table", { className: "cs-table vm-rules" });

  function draw() {
    table.replaceChildren(
      el("tr", {}, ...["Folder", "Files", "At least %", "View mode", ""].map((t) => el("th", { textContent: t }))),
      ...rules.map((r, i) => {
        const set = (key) => (v) => { r[key] = v; markDirty(); };
        const percent = el("input", { type: "number", min: 1, max: 100, value: r.percent, ariaLabel: "At least this % of the files" });
        percent.addEventListener("change", () => {
          r.percent = percent.value = Math.min(100, Math.max(1, Math.round(Number(percent.value)) || 50));
          markDirty();
        });
        const act = (fn) => () => { fn(); markDirty(); draw(); };
        const up = button("▲", "Earlier", act(() => move(rules, i, -1)));
        const down = button("▼", "Later", act(() => move(rules, i, 1)));
        up.disabled = i === 0;
        down.disabled = i === rules.length - 1;
        const options = names.includes(r.mode) ? names : [r.mode, ...names];
        return el("tr", {},
          el("td", {}, input({ value: r.folder, placeholder: "any", ariaLabel: "Folder masks" }, set("folder"))),
          el("td", {}, input({ value: r.files, placeholder: "any", ariaLabel: "File masks" }, set("files"))),
          el("td", {}, percent),
          el("td", {}, select(options.map((n) => [n, n || "(choose)"]), r.mode, "View mode", set("mode"))),
          el("td", { className: "cs-move" }, up, down, button("✕", "Remove this rule", act(() => rules.splice(i, 1)))));
      }));
  }
  const add = button("Add rule", "A new rule at the end", () => {
    rules.push({ mode: names[0] ?? "", folder: "", files: "", percent: 50 });
    markDirty();
    draw();
  });
  draw();
  return [
    table,
    el("div", { className: "cs-buttons vm-add" }, add),
    el("div", { className: "opt-note", textContent: "The first rule that fits an opened folder sets the view mode; when none fits, the panel goes back to the view it had. "
      + "Folder: C:\\Photos is that folder, C:\\Photos\\* also everything below, *\\music\\* any folder named music; several with ;. "
      + "Files: masks that at least the given part of the folder's files must match. A rule with both needs both." }),
  ];
}
