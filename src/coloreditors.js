// Options > Color: the colours by file type and the other colours (Lister, compare, hints), each
// with a value for Light and one for Dark. Parts of the Options dialog's draft like every row.
import { el } from "./dialog.js";
import { defaultColors, OTHER_FIELDS } from "./colors.js";

const swatch = (value, label, onInput) => {
  const input = el("input", { type: "color", value, ariaLabel: label, title: label });
  input.addEventListener("input", () => onInput(input.value));
  return input;
};
const button = (textContent, title, onclick) => el("button", { type: "button", textContent, title, ariaLabel: title, onclick });

/** draft.fileColors.rules: [{ masks, light, dark }]; the first that fits counts. */
export function fileColorsEditor({ draft, markDirty, refreshers }) {
  const c = draft.fileColors;
  const body = el("div", { className: "fc-rows" });
  const add = button("Add", "Add a rule", () => {
    c.rules.push({ masks: "", light: "#0057b8", dark: "#7db4f0" });
    markDirty();
    draw();
    body.lastElementChild?.querySelector("input")?.focus();
  });
  function draw() {
    body.replaceChildren(...c.rules.map((rule, i) => {
      const masks = el("input", { type: "text", value: rule.masks, placeholder: "*.zip; *.7z", spellcheck: false, ariaLabel: `Masks of rule ${i + 1}` });
      masks.addEventListener("input", () => { rule.masks = masks.value; markDirty(); });
      return el("div", { className: "fc-row" }, masks,
        ...["light", "dark"].map((mode) => swatch(rule[mode], `Color in ${mode} mode`, (v) => { rule[mode] = v; markDirty(); })),
        button("▲", "Move up", () => {
          if (!i) return;
          c.rules.splice(i - 1, 0, ...c.rules.splice(i, 1));
          markDirty();
          draw();
        }),
        button("✕", "Remove", () => { c.rules.splice(i, 1); markDirty(); draw(); }));
    }));
    sync();
  }
  function sync() {
    for (const node of [...body.querySelectorAll("input, button"), add]) node.disabled = !c.on;
  }
  refreshers.push(sync);
  draw();
  return [el("div", { className: "opt-row fc-editor" },
    el("div", { className: "fc-row fc-head" }, el("span", { textContent: "Files (masks; a \\ at the end: folders)" }), el("span", { textContent: "Light" }), el("span", { textContent: "Dark" })),
    body, add)];
}

/** draft.otherColors: { light: {}, dark: {} }, only the colours that were changed. */
export function otherColorsEditor({ draft, markDirty }) {
  const d = defaultColors(OTHER_FIELDS);
  const c = draft.otherColors;
  const grid = el("div", { className: "oc-grid" });
  const draw = () => grid.replaceChildren(el("span"), el("span", { textContent: "Light" }), el("span", { textContent: "Dark" }), el("span"),
    ...OTHER_FIELDS.flatMap(([field, , label]) => [
      el("span", { textContent: label }),
      ...["light", "dark"].map((mode) => swatch(c[mode]?.[field] ?? d[mode][field], `${label}, ${mode} mode`, (v) => {
        (c[mode] ??= {})[field] = v;
        markDirty();
      })),
      button("Default", `${label}: back to the theme's own`, () => {
        delete c.light?.[field];
        delete c.dark?.[field];
        markDirty();
        draw();
      }),
    ]));
  draw();
  return [el("div", { className: "opt-row" }, grid)];
}
