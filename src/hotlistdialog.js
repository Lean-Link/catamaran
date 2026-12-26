// The directory hotlist's "Configure…": its folders, submenus and separators in one list
// (hotlist.js says what an entry holds).

import { el, openModal, closeModal, withTree } from "./dialog.js";
import { MAX_DEPTH, folderOfCommand, hotlistEntries, hotlistTitle, hotlistToSettings } from "./hotlist.js";

/**
 * - list: settings.hotlist; current: the active panel's folder ("" when it can't be kept);
 *   nameOf(path): what a folder is called; pickFolder(text): a folder from the tree, or null
 * Resolves with the new list for the settings, or null when cancelled.
 */
export function hotlistDialog({ list: stored, current, nameOf, pickFolder }) {
  return new Promise((resolve) => {
    // In here every entry says what it is, so a folder may be without its path for a moment.
    let list = hotlistEntries(stored).map((e) => ({ kind: e.sep ? "sep" : e.path ? "folder" : "menu", title: e.title ?? "", path: e.path ?? "", target: e.target ?? "", depth: e.depth }));
    let sel = list.length ? 0 : -1;

    const box = el("ul", { className: "be-list me-list hl-list", tabIndex: 0, ariaLabel: "Directory hotlist, in order" });
    const field = (props = {}) => el("input", { type: "text", spellcheck: false, ...props });
    const titleIn = field();
    const pathIn = field();
    const targetIn = field({ placeholder: "stays as it is" });

    const blockEnd = (i) => {
      let end = i + 1;
      while (end < list.length && list[end].depth > list[i].depth) end++;
      return end;
    };
    const room = (i) => (i ? list[i - 1].depth + (list[i - 1].kind === "menu" ? 1 : 0) : 0); // how deep entry i may stand

    function draw(keepFields = false) {
      list.forEach((e, i) => { e.depth = Math.min(e.depth, room(i), MAX_DEPTH); });
      sel = Math.min(sel, list.length - 1);
      box.replaceChildren(...list.map((e, i) => {
        const name = e.kind === "sep" ? "────────" : e.kind === "menu" ? `${hotlistTitle(e) || "(no title)"}  ▸` : hotlistTitle(e, nameOf) || "(no folder)";
        const li = el("li", { className: (i === sel ? "sel " : "") + (e.kind === "sep" ? "sep" : "") },
          el("span", { className: "hl-name", textContent: name }), el("span", { className: "hl-path", textContent: e.kind === "folder" ? e.path : "" }));
        li.style.paddingLeft = `${6 + e.depth * 18}px`;
        li.addEventListener("mousedown", () => { sel = i; draw(); });
        return li;
      }));
      box.children[sel]?.scrollIntoView({ block: "nearest" });
      const e = list[sel];
      remove.disabled = !e;
      up.disabled = !e || sel === 0;
      down.disabled = !e || blockEnd(sel) >= list.length;
      inward.disabled = !e || sel === 0 || e.depth >= MAX_DEPTH || e.depth >= room(sel);
      outward.disabled = !e || e.depth === 0;
      titleIn.disabled = !e || e.kind === "sep";
      for (const x of [pathIn, targetIn, ...pathRow.querySelectorAll("button"), ...targetRow.querySelectorAll("button")]) x.disabled = e?.kind !== "folder";
      if (keepFields) return;
      titleIn.value = !e || e.kind === "sep" ? "" : e.title;
      titleIn.placeholder = e?.kind === "folder" ? nameOf(e.path) : "";
      pathIn.value = e?.kind === "folder" ? e.path : "";
      targetIn.value = e?.kind === "folder" ? e.target : "";
    }
    const button = (text, fn, hint = "") => {
      const b = el("button", { type: "button", textContent: text, title: hint });
      b.addEventListener("click", () => { fn(); draw(); });
      return b;
    };
    /** After the selected entry; into the selected submenu, as its first entry. */
    const insert = (entry) => {
      const into = list[sel]?.kind === "menu";
      const at = sel < 0 ? 0 : sel + 1;
      list.splice(at, 0, { title: "", path: "", target: "", ...entry, depth: sel < 0 ? 0 : Math.min(list[sel].depth + (into ? 1 : 0), MAX_DEPTH) });
      sel = at;
    };
    const add = button("Add current folder", () => { insert({ kind: "folder", path: current }); setTimeout(() => (current ? titleIn : pathIn).focus()); }, current || "Then type the folder");
    const addMenu = button("Add submenu", () => { insert({ kind: "menu", title: "New menu" }); setTimeout(() => titleIn.select()); }, "Entries added while it is selected go into it");
    const addSep = button("Add separator", () => insert({ kind: "sep" }));
    const remove = button("Remove", () => list.splice(sel, blockEnd(sel) - sel), "A submenu goes with everything in it");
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
    const inward = button("→ In", () => { for (let i = blockEnd(sel) - 1; i >= sel; i--) list[i].depth++; }, "Into the submenu above it");
    const outward = button("← Out", () => {
      // Behind its submenu, so what follows it in there stays in there.
      let parent = sel - 1;
      while (parent >= 0 && list[parent].depth >= list[sel].depth) parent--;
      const block = list.splice(sel, blockEnd(sel) - sel);
      for (const e of block) e.depth--;
      const at = parent < 0 ? sel : blockEnd(parent);
      list.splice(at, 0, ...block);
      sel = at;
    }, "Out of its submenu, behind it");

    titleIn.addEventListener("input", () => { list[sel].title = titleIn.value; draw(true); });
    pathIn.addEventListener("input", () => { list[sel].path = folderOfCommand(pathIn.value); titleIn.placeholder = nameOf(list[sel].path); draw(true); });
    targetIn.addEventListener("input", () => { list[sel].target = folderOfCommand(targetIn.value); });
    box.addEventListener("keydown", (e) => {
      const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
      if (step) sel = Math.min(Math.max(sel + step, 0), list.length - 1);
      else if (e.key === "Home") sel = Math.min(0, list.length - 1);
      else if (e.key === "End") sel = list.length - 1;
      else if (e.key === "Delete") return remove.click();
      else return;
      e.preventDefault();
      draw();
    });

    const row = (label, node) => el("label", { className: "me-row" }, el("span", { textContent: label }), node);
    const pathRow = row("Folder:", withTree(pathIn, pickFolder));
    const targetRow = row("Other panel:", withTree(targetIn, pickFolder));
    const ok = el("button", { type: "button", className: "primary", textContent: "OK" });
    const cancel = el("button", { type: "button", textContent: "Cancel" });
    const dlg = el("dialog", { className: "modal bar-editor menu-editor hotlist-editor" },
      el("h2", { textContent: "Directory hotlist" }),
      el("p", { className: "opt-note", textContent: "The folders of the * button (Ctrl+D), in the order of its menu." }),
      el("div", { className: "me-body" }, box,
        el("div", { className: "be-mid" }, add, addMenu, addSep, up, down, inward, outward, remove)),
      row("Title:", titleIn),
      pathRow,
      targetRow,
      el("p", { className: "opt-note", textContent: "Without a title, an entry is called as its folder. & before a letter makes it the entry's key in the menu. \"Other panel\": a folder that opens there at the same time." }),
      el("div", { className: "buttons" }, ok, cancel));
    const finish = (value) => { closeModal(dlg); resolve(value); };
    ok.addEventListener("click", () => finish(hotlistToSettings(list.filter((e) => e.kind !== "folder" || e.path).map((e) => (
      e.kind === "sep" ? { sep: true, depth: e.depth } : e.kind === "menu" ? { title: e.title.trim() || "Menu", depth: e.depth } : { path: e.path, title: e.title, target: e.target, depth: e.depth })))));
    cancel.addEventListener("click", () => finish(null));
    dlg.addEventListener("cancel", (e) => { e.preventDefault(); finish(null); });
    openModal(dlg);
    draw();
    box.focus();
  });
}
