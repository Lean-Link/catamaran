// Configuration > Button Bar… / Button Bar 2 (Vertical)…: edit which commands a bar shows and
// in what order. And the shortcut editor for Options > Misc > Keyboard.

import { el, openModal, closeModal } from "./dialog.js";

/**
 * Opens the bar editor.
 * - title: dialog title
 * - commands: { id: [title, shortcut, ...] } (the app's command registry)
 * - icon(id): an <svg> for the command, or null
 * - current: the bar's ids ("-" = separator); defaults: the bar's default ids
 * Resolves with the new list of ids, or null when cancelled.
 */
export function openBarEditor({ title, commands, icon, current, defaults }) {
  return new Promise((resolve) => {
    let bar = [...current].filter((id) => id === "-" || commands[id]);
    let sel = bar.length ? 0 : -1;

    const label = (id) => (id === "-" ? "──── separator ────" : commands[id][0] + (commands[id][1] ? `  (${commands[id][1]})` : ""));
    const barList = el("ul", { className: "be-list", tabIndex: 0, ariaLabel: "Buttons on the bar" });
    const pool = el("select", { className: "be-pool", size: 14, ariaLabel: "Available commands" });
    for (const id of Object.keys(commands).sort((a, b) => commands[a][0].localeCompare(commands[b][0]))) {
      pool.append(new Option(label(id), id));
    }
    pool.selectedIndex = 0;

    function draw() {
      barList.replaceChildren(...bar.map((id, i) => {
        const li = el("li", { className: (i === sel ? "sel " : "") + (id === "-" ? "sep" : "") },
          id === "-" ? null : el("span", { className: "be-icon" }, icon(id) ?? icon("generic")),
          el("span", { textContent: label(id) }));
        li.addEventListener("click", () => { sel = i; draw(); });
        return li;
      }));
      barList.children[sel]?.scrollIntoView({ block: "nearest" });
      for (const b of [up, down, remove]) b.disabled = sel < 0;
      up.disabled ||= sel === 0;
      down.disabled ||= sel === bar.length - 1;
    }
    const btn = (text, fn, title2) => {
      const b = el("button", { type: "button", textContent: text, title: title2 ?? "" });
      b.addEventListener("click", () => { fn(); draw(); barList.focus(); });
      return b;
    };
    const insert = (id) => { bar.splice(sel + 1, 0, id); sel += 1; };
    const add = btn("Add →", () => pool.value && insert(pool.value), "Put the command chosen on the left after the selected button");
    const addSep = btn("Add separator", () => insert("-"));
    const remove = btn("Remove", () => { bar.splice(sel, 1); sel = Math.min(sel, bar.length - 1); });
    const up = btn("Move up", () => { [bar[sel - 1], bar[sel]] = [bar[sel], bar[sel - 1]]; sel -= 1; });
    const down = btn("Move down", () => { [bar[sel + 1], bar[sel]] = [bar[sel], bar[sel + 1]]; sel += 1; });
    const reset = btn("Default", () => { bar = [...defaults]; sel = bar.length ? 0 : -1; }, "Put the default buttons back");
    pool.addEventListener("dblclick", () => { add.click(); });
    barList.addEventListener("keydown", (e) => {
      if (e.key === "ArrowDown" && sel < bar.length - 1) sel += 1;
      else if (e.key === "ArrowUp" && sel > 0) sel -= 1;
      else if (e.key === "Delete") return remove.click();
      else return;
      e.preventDefault();
      draw();
    });

    const ok = el("button", { type: "button", className: "primary", textContent: "OK" });
    const cancel = el("button", { type: "button", textContent: "Cancel" });
    const dlg = el("dialog", { className: "modal bar-editor" },
      el("h2", { textContent: title }),
      el("div", { className: "be-body" },
        el("div", { className: "be-col" }, el("small", { textContent: "Commands" }), pool),
        el("div", { className: "be-mid" }, add, addSep),
        el("div", { className: "be-col" }, el("small", { textContent: "On the bar, in order" }), barList),
        el("div", { className: "be-mid" }, up, down, remove, reset)),
      el("div", { className: "buttons" }, ok, cancel));
    const finish = (value) => { closeModal(dlg); resolve(value); };
    ok.addEventListener("click", () => finish(bar));
    cancel.addEventListener("click", () => finish(null));
    dlg.addEventListener("cancel", (e) => { e.preventDefault(); finish(null); });
    openModal(dlg);
    draw();
    barList.focus();
  });
}

/** "Ctrl+Shift+F5" for a keydown event, as the main window names keys; null for a lone modifier. */
export function comboName(e) {
  if (["Control", "Shift", "Alt", "Meta", "AltGraph"].includes(e.key)) return null;
  let k = /^Numpad(Add|Subtract|Multiply|Divide)$/.test(e.code) ? e.code : e.key;
  if (k === " ") k = "Space";
  if (k.length === 1) k = k.toUpperCase();
  return (e.ctrlKey ? "Ctrl+" : "") + (e.altKey ? "Alt+" : "") + (e.shiftKey ? "Shift+" : "") + (e.metaKey ? "Meta+" : "") + k;
}

/**
 * Options > Misc > Keyboard (a custom block of the Options page): the user's own shortcuts.
 * `draft.keys` maps a key combination to a command id ("" = the built-in shortcut is off).
 */
export function keysEditor(commands) {
  return ({ draft, markDirty }) => {
    draft.keys ??= {};
    const list = el("table", { className: "keys-table" });
    const keyIn = el("input", { type: "text", readOnly: true, placeholder: "Click here, then press the keys", className: "keys-capture" });
    let captured = null;
    keyIn.addEventListener("keydown", (e) => {
      if (e.key === "Tab" && !e.ctrlKey && !e.altKey) return; // leave the field
      e.preventDefault();
      e.stopPropagation();
      const name = comboName(e);
      if (!name) return;
      captured = name;
      keyIn.value = name;
      const taken = draft.keys[name];
      hint.textContent = taken !== undefined
        ? `Now: ${taken ? commands[taken]?.[0] ?? taken : "switched off"}`
        : builtIn(name) ? `Built in: ${builtIn(name)}` : "";
    });
    const builtIn = (name) => Object.values(commands).find((c) => c[1] === name)?.[0] ?? "";
    const cmdSel = el("select", {}, new Option("(nothing: switch the key off)", ""),
      ...Object.keys(commands).sort((a, b) => commands[a][0].localeCompare(commands[b][0])).map((id) => new Option(commands[id][0], id)));
    const hint = el("small", { className: "keys-hint" });
    const add = el("button", { type: "button", textContent: "Set" });
    add.addEventListener("click", () => {
      if (!captured) return keyIn.focus();
      draft.keys[captured] = cmdSel.value;
      markDirty();
      draw();
    });
    function draw() {
      const entries = Object.entries(draft.keys).sort(([a], [b]) => a.localeCompare(b));
      list.replaceChildren(...(entries.length ? entries.map(([key, id]) => {
        const del = el("button", { type: "button", textContent: "Remove", className: "chip" });
        del.addEventListener("click", () => {
          delete draft.keys[key];
          markDirty();
          draw();
        });
        return el("tr", {}, el("td", { textContent: key }), el("td", { textContent: id ? commands[id]?.[0] ?? `${id} (unknown)` : "— off —" }), el("td", {}, del));
      }) : [el("tr", {}, el("td", { className: "keys-empty", textContent: "No shortcuts of your own yet." }))]));
    }
    draw();
    // The Options page takes a list of nodes from a custom block.
    return [el("div", { className: "keys-editor" },
      el("div", { className: "opt-row" }, el("span", { textContent: "Key:" }), keyIn, el("span", { textContent: "Command:" }), cmdSel, add),
      hint,
      list)];
  };
}
