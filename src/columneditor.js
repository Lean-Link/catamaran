// Options > Custom columns: the user's column sets (New / Edit / Copy / Delete) as a custom block
// of the Options page. Edits go to draft.customColumns.sets, so Cancel drops them.

import { el } from "./dialog.js";
import { FIELDS, COLUMN_MAX, COLUMN_MIN, SIZE_FORMATS, cleanSets, fieldOf, freeName, parseContent, pluginFieldList } from "./columns.js";

const button = (textContent, title, run) => {
  const b = el("button", { type: "button", textContent, title });
  b.addEventListener("click", run);
  return b;
};

/** Ready-made contents offered for each field: the plain field, then its formats. */
const CHOICES = Object.entries(FIELDS).flatMap(([id, f]) => [
  [`[=${id}]`, f.label],
  ...(f.kind === "size" ? SIZE_FORMATS.map((x) => [`[=${id}.${x}]`, `${f.label}: ${{ bytes: "bytes", k: "kilobytes", m: "megabytes", g: "gigabytes", dynamic: "fitting unit" }[x]}`]) : []),
  ...(f.kind === "date" ? ["dd/MM/yyyy", "yyyy-MM-dd hh:mm:ss"].map((x) => [`[=${id}.${x}]`, `${f.label}: ${x}`]) : []),
]);

export function columnSetsEditor({ draft, markDirty }) {
  draft.customColumns ??= { sets: null };
  const sets = (draft.customColumns.sets = cleanSets(draft.customColumns.sets));
  let sel = sets.length ? 0 : -1;

  const list = el("select", { className: "cs-list", size: 5, ariaLabel: "Column sets" });
  const editor = el("div", { className: "cs-editor" });
  const taken = (skip) => sets.filter((_, i) => i !== skip).map((s) => s.name);

  function drawList() {
    list.replaceChildren(...sets.map((s, i) => new Option(s.name, i)));
    list.value = sel;
    copy.disabled = remove.disabled = sel < 0;
  }

  function add(set) {
    sets.push(set);
    sel = sets.length - 1;
    markDirty();
    draw();
    editor.querySelector("input")?.select();
  }
  const create = button("New", "A new, empty column set", () => add({ name: freeName("New columns", taken()), columns: [] }));
  const copy = button("Copy", "A copy of the selected set", () => add({ ...structuredClone(sets[sel]), name: freeName(sets[sel].name, taken()) }));
  const remove = button("Delete", "Delete the selected set", () => {
    sets.splice(sel, 1);
    sel = Math.min(sel, sets.length - 1);
    markDirty();
    draw();
  });
  list.addEventListener("change", () => {
    sel = Number(list.value);
    draw();
  });

  function draw() {
    drawList();
    editor.replaceChildren();
    const set = sets[sel];
    if (!set) return;
    const name = el("input", { type: "text", value: set.name, spellcheck: false, ariaLabel: "Name of the set" });
    name.addEventListener("change", () => {
      set.name = name.value = freeName(name.value.trim() || "New columns", taken(sel));
      markDirty();
      drawList();
    });
    const table = el("table", { className: "cs-table" },
      el("tr", {}, ...["Title", "Shows", "Width", "Right", ""].map((t) => el("th", { textContent: t }))),
      ...set.columns.map((c, i) => columnRow(set, c, i)));
    const pick = el("select", { className: "cs-pick", ariaLabel: "Add a column" }, new Option("Add a column…", ""),
      ...CHOICES.map(([value, label]) => new Option(label, value)), ...pluginFieldList().map((f) => new Option(f.label, `[=${f.id}]`)));
    pick.addEventListener("change", () => {
      const f = fieldOf(parseContent(pick.value)[0].field);
      set.columns.push({ title: f.label, content: pick.value, width: f.width, align: f.align ?? "left" });
      markDirty();
      draw();
    });
    editor.append(el("label", { className: "cs-name" }, el("span", { textContent: "Name" }), name), table, pick);
  }

  function columnRow(set, c, i) {
    const field = (props, key) => {
      const input = el("input", { type: "text", value: c[key], spellcheck: false, ...props });
      input.addEventListener("input", () => {
        c[key] = input.value;
        markDirty();
      });
      return input;
    };
    const width = el("input", { type: "number", min: COLUMN_MIN, max: COLUMN_MAX, value: c.width, ariaLabel: "Width in px" });
    width.addEventListener("change", () => {
      c.width = width.value = Math.min(COLUMN_MAX, Math.max(COLUMN_MIN, Math.round(Number(width.value)) || 100));
      markDirty();
    });
    const right = el("input", { type: "checkbox", checked: c.align === "right", ariaLabel: "Aligned right" });
    right.addEventListener("change", () => {
      c.align = right.checked ? "right" : "left";
      markDirty();
    });
    const change = (fn) => () => {
      fn();
      markDirty();
      draw();
    };
    const up = button("▲", "Move left", change(() => set.columns.splice(i - 1, 0, ...set.columns.splice(i, 1))));
    const down = button("▼", "Move right", change(() => set.columns.splice(i + 1, 0, ...set.columns.splice(i, 1))));
    up.disabled = i === 0;
    down.disabled = i === set.columns.length - 1;
    return el("tr", {},
      el("td", {}, field({ ariaLabel: "Column title" }, "title")),
      el("td", {}, field({ ariaLabel: "What the column shows", className: "cs-content" }, "content")),
      el("td", {}, width), el("td", {}, right),
      el("td", { className: "cs-move" }, up, down, button("✕", "Remove this column", change(() => set.columns.splice(i, 1)))));
  }

  draw();
  return [
    el("div", { className: "cs-top" }, list, el("div", { className: "cs-buttons" }, create, copy, remove)),
    editor,
    el("div", { className: "opt-note", textContent: "Name and extension always come first. A column shows text with fields in it, for example [=size.k] or "
      + "[=attr] [=comment]. Dates take a pattern of yyyy yy MM dd hh mm ss: [=created.dd.MM.yy hh:mm]. A column with one field sorts the list when you click its title." }),
  ];
}
