// Start > Change Start Menu… and Change Main Menu…: one dialog for both lists (startmenu.js).

import { comboName } from "./bareditor.js";
import { el, openModal, closeModal } from "./dialog.js";
import { cleanEntries, titleOf, MAX_DEPTH } from "./startmenu.js";

/**
 * - entries: the flat list; builtIn (main menu only): { items: Map ref -> item, list } to put
 *   built-in items back, and what "Default" goes back to
 * - commands: { id: [title, …] }; pick(): a program from the file dialog, or null
 * Resolves with the new list ([] = the built-in main menu), or null when cancelled.
 */
export function menuDialog({ title, note, entries, builtIn = null, commands, pick }) {
  return new Promise((resolve) => {
    let list = entries.map((e) => ({ ...e }));
    let sel = list.length ? 0 : -1;
    let isDefault = false;

    const nameOf = (e) => (e.sep ? "────────" : e.title || (e.ref ? titleOf(builtIn.items.get(e.ref) ?? { label: `${e.ref} (not in this version)` }) : e.command));
    const box = el("ul", { className: "be-list me-list", tabIndex: 0, ariaLabel: "Menu, in order" });
    const field = (props = {}) => el("input", { type: "text", spellcheck: false, ...props });
    const titleIn = field();
    const commandIn = field({ placeholder: '"C:\\Program Files\\…\\program.exe" %P\\%N' });
    const dirIn = field({ placeholder: "the active panel's folder" });
    const keyIn = field({ readOnly: true, placeholder: "press the keys here (Delete: none)" });
    const own = el("select", {}, new Option("(a program)", ""),
      ...Object.keys(commands).sort((a, b) => commands[a][0].localeCompare(commands[b][0])).map((id) => new Option(commands[id][0], `@${id}`)));
    const browse = el("button", { type: "button", textContent: "…", title: "Choose a program" });

    const changed = () => { isDefault = false; };
    function draw(keepFields = false) {
      list.forEach((e, i) => { e.depth = Math.min(e.depth, i ? list[i - 1].depth + (list[i - 1].sep ? 0 : 1) : 0, MAX_DEPTH); });
      sel = Math.min(sel, list.length - 1);
      box.replaceChildren(...list.map((e, i) => {
        const li = el("li", { className: (i === sel ? "sel " : "") + (e.sep ? "sep" : ""), textContent: nameOf(e) });
        li.style.paddingLeft = `${6 + e.depth * 18}px`;
        li.addEventListener("mousedown", () => { sel = i; draw(); });
        return li;
      }));
      box.children[sel]?.scrollIntoView({ block: "nearest" });
      const e = list[sel];
      const mine = !!e && !e.sep && !e.ref;
      remove.disabled = !e;
      up.disabled = !e || sel === 0;
      down.disabled = !e || blockEnd(sel) >= list.length;
      inward.disabled = !e || sel === 0 || e.depth >= MAX_DEPTH || e.depth > list[sel - 1].depth - (list[sel - 1].sep ? 1 : 0);
      outward.disabled = !e || e.depth === 0;
      titleIn.disabled = !e || !!e.sep;
      for (const x of [commandIn, dirIn, keyIn, own, browse]) x.disabled = !mine;
      if (keepFields) return;
      titleIn.value = !e || e.sep ? "" : nameOf(e);
      commandIn.value = mine ? e.command : "";
      dirIn.value = mine ? e.dir : "";
      keyIn.value = mine ? e.key : "";
      own.value = mine && /^@/.test(e.command) ? e.command : "";
    }
    /** An entry and everything below it move together. */
    const blockEnd = (i) => {
      let end = i + 1;
      while (end < list.length && list[end].depth > list[i].depth) end++;
      return end;
    };
    const button = (text, fn, hint = "") => {
      const b = el("button", { type: "button", textContent: text, title: hint });
      b.addEventListener("click", () => { fn(); changed(); draw(); });
      return b;
    };
    const insert = (entry) => {
      const at = sel < 0 ? 0 : sel + 1;
      list.splice(at, 0, { ...entry, depth: sel < 0 ? 0 : list[sel].depth });
      sel = at;
    };
    const blank = { title: "", command: "", dir: "", key: "" };
    const add = button("Add item", () => { insert({ ...blank, title: "New item" }); setTimeout(() => titleIn.select()); });
    const addMenu = button("Add submenu", () => {
      insert({ ...blank, title: "New menu" });
      list.splice(sel + 1, 0, { ...blank, title: "New item", depth: Math.min(list[sel].depth + 1, MAX_DEPTH) });
      setTimeout(() => titleIn.select());
    }, "A menu with an item in it; items after it are moved in and out with → and ←");
    const addSep = button("Add separator", () => insert({ sep: true }));
    const remove = button("Remove", () => list.splice(sel, blockEnd(sel) - sel), "With everything in it");
    const up = button("Move up", () => {
      const block = list.splice(sel, blockEnd(sel) - sel);
      let at = sel - 1;
      while (at > 0 && list[at].depth > block[0].depth) at--;
      list.splice(at, 0, ...block);
      sel = at;
    });
    const down = button("Move down", () => {
      const block = list.splice(sel, blockEnd(sel) - sel);
      const at = list[sel].depth < block[0].depth ? sel + 1 : blockEnd(sel);
      list.splice(at, 0, ...block);
      sel = at;
    });
    const shift = (by) => () => { for (let i = blockEnd(sel) - 1; i >= sel; i--) list[i].depth += by; };
    const inward = button("→ In", shift(1), "Into the menu above it");
    const outward = button("← Out", shift(-1), "Out of its menu");

    titleIn.addEventListener("input", () => { list[sel].title = titleIn.value; changed(); draw(true); });
    commandIn.addEventListener("input", () => { list[sel].command = commandIn.value; own.value = ""; changed(); draw(true); });
    dirIn.addEventListener("input", () => { list[sel].dir = dirIn.value; changed(); });
    keyIn.addEventListener("keydown", (e) => {
      if (e.key === "Tab" && !e.ctrlKey && !e.altKey) return;
      e.preventDefault();
      e.stopPropagation();
      const name = e.key === "Delete" || e.key === "Backspace" ? "" : comboName(e);
      if (name === null) return;
      list[sel].key = keyIn.value = name;
      changed();
    });
    own.addEventListener("change", () => {
      const e = list[sel];
      if (own.value && (!e.title || e.title === "New item")) e.title = commands[own.value.slice(1)][0].split(":")[0];
      e.command = own.value;
      changed();
      draw();
    });
    browse.addEventListener("click", async () => {
      const at = sel;
      const path = await pick();
      if (!path) return;
      list[at].command = /\s/.test(path) ? `"${path}"` : path;
      if (!list[at].title || list[at].title === "New item") list[at].title = path.split(/[\\/]/).pop().replace(/\.\w+$/, "");
      changed();
      draw();
    });
    box.addEventListener("keydown", (e) => {
      const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
      if (step) sel = Math.min(Math.max(sel + step, 0), list.length - 1);
      else if (e.key === "Delete") return remove.click();
      else return;
      e.preventDefault();
      draw();
    });

    let pool = null;
    if (builtIn) {
      pool = el("select", { ariaLabel: "Built-in items" }, ...[...builtIn.items.keys()].map((ref) => new Option(ref, ref)));
    }
    const back = pool && button("Add built-in", () => insert({ ref: pool.value }), "Put a built-in menu or item after the selected one");
    const reset = pool && button("Default", () => { list = builtIn.list.map((e) => ({ ...e })); sel = 0; }, "The built-in main menu");
    reset?.addEventListener("click", () => { isDefault = true; });

    const row = (label, ...nodes) => el("label", { className: "me-row" }, el("span", { textContent: label }), ...nodes);
    const ok = el("button", { type: "button", className: "primary", textContent: "OK" });
    const cancel = el("button", { type: "button", textContent: "Cancel" });
    const dlg = el("dialog", { className: "modal bar-editor menu-editor" },
      el("h2", { textContent: title }),
      el("p", { className: "opt-note", textContent: note }),
      el("div", { className: "me-body" }, box,
        el("div", { className: "be-mid" }, add, addMenu, addSep, up, down, inward, outward, remove, reset)),
      pool && el("div", { className: "me-row" }, el("span", { textContent: "Built-in:" }), pool, back),
      row("Title:", titleIn),
      row("Command:", commandIn, browse),
      row("or Catamaran's:", own),
      row("Start in:", dirIn),
      row("Shortcut:", keyIn),
      el("p", { className: "opt-note", textContent: "& before a letter underlines it. %P folder, %N name under the cursor, %S marked names, %T folder and %M name in the other panel; \"cd C:\\folder\" opens a folder." }),
      el("div", { className: "buttons" }, ok, cancel));
    const finish = (value) => { closeModal(dlg); resolve(value); };
    ok.addEventListener("click", () => finish(isDefault ? [] : cleanEntries(list)));
    cancel.addEventListener("click", () => finish(null));
    dlg.addEventListener("cancel", (e) => { e.preventDefault(); finish(null); });
    openModal(dlg);
    draw();
    box.focus();
  });
}
