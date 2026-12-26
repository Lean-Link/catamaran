// Commands > Workspaces: the list of saved working states (workspaces.js). Up/Down move,
// Enter switches to the selected one and closes, F2 renames, Del deletes (after a question),
// Alt+Up / Alt+Down move it in the list (the first nine have Ctrl+Alt+1…9), Esc closes.

import { el, openModal, closeModal } from "./dialog.js";
import { deleteWorkspace, describe, indexOfWorkspace, keyOf, moveWorkspace, renameWorkspace, saveWorkspace } from "./workspaces.js";

/**
 * Asks for a name and saves the current state under it. Returns the new list, or null when
 * the user said no. `suggest`: the name in the field.
 */
export async function saveAsDialog({ list, snapshot, ask, suggest }) {
  let name = suggest ?? `Workspace ${list.length + 1}`;
  for (;;) {
    name = await ask({
      title: "Save workspace",
      message: "Both panels' tabs, folders, sorting and views are saved under this name:",
      input: name,
      buttons: [{ label: "Save", value: true, kind: "primary" }, { label: "Cancel", value: null }],
    });
    if (name == null) return null;
    const at = indexOfWorkspace(list, name);
    if (at >= 0) {
      const sure = await ask({
        title: "Save workspace",
        message: el("p", { raw: true, textContent: `"${list[at].name}" already exists. Replace it with the current state?` }),
        buttons: [{ label: "Replace", value: true, kind: "primary" }, { label: "Cancel", value: null }],
      });
      if (!sure) continue;
    }
    const res = saveWorkspace(list, name, snapshot());
    if (res.list) return res.list;
    await ask({ title: "Save workspace", message: res.error });
  }
}

/**
 * Opens the list.
 * - list(): the workspaces; change(list): store them; snapshot(): the current state
 * - go(index): switch to one (the dialog closes first)
 * - ask: the window's question dialog
 */
export function openWorkspaces({ list, change, snapshot, go, ask }) {
  const rowsEl = el("div", { className: "ws-list" });
  rowsEl.setAttribute("role", "listbox");
  rowsEl.tabIndex = 0;
  const switchBtn = el("button", { type: "button", className: "primary", textContent: "Switch" });
  const saveBtn = el("button", { type: "button", textContent: "Save Current As…" });
  const renameBtn = el("button", { type: "button", textContent: "Rename…", title: "F2" });
  const deleteBtn = el("button", { type: "button", textContent: "Delete", title: "Del" });
  const upBtn = el("button", { type: "button", textContent: "Up", title: "Alt+Up" });
  const downBtn = el("button", { type: "button", textContent: "Down", title: "Alt+Down" });
  const closeBtn = el("button", { type: "button", textContent: "Close" });
  const dlg = el("dialog", { className: "modal workspaces" },
    el("h2", { textContent: "Workspaces" }),
    rowsEl,
    el("p", { className: "ws-hint", textContent: "A workspace keeps both panels' tabs, folders, sorting and views. Switching away doesn't change it: save again under the same name to update it." }),
    el("div", { className: "buttons" }, switchBtn, saveBtn, renameBtn, deleteBtn, upBtn, downBtn, closeBtn));

  let hot = 0;
  let rows = [];

  function show() {
    const all = list();
    hot = Math.min(Math.max(hot, 0), Math.max(0, all.length - 1));
    rows = all.map((w, i) => {
      const node = el("div", { className: "ws-row" },
        el("span", { raw: true, className: "ws-key", textContent: keyOf(i) }),
        el("span", { raw: true, className: "ws-name", textContent: w.name }),
        el("span", { raw: true, className: "ws-what", textContent: describe(w) }));
      node.setAttribute("role", "option");
      node.setAttribute("aria-selected", String(i === hot));
      node.addEventListener("click", () => { hot = i; show(); });
      node.addEventListener("dblclick", () => { hot = i; doSwitch(); });
      return node;
    });
    rowsEl.replaceChildren(...(rows.length ? rows : [el("div", { className: "ws-none", textContent: "No workspaces yet. \"Save Current As…\" keeps the tabs and folders you have open now." })]));
    rows[hot]?.scrollIntoView({ block: "nearest" });
    for (const b of [switchBtn, renameBtn, deleteBtn]) b.disabled = !all.length;
    upBtn.disabled = !all.length || hot === 0;
    downBtn.disabled = !all.length || hot === all.length - 1;
  }

  const close = () => closeModal(dlg);

  function doSwitch() {
    if (!list()[hot]) return;
    close();
    go(hot);
  }

  async function doSave() {
    const next = await saveAsDialog({ list: list(), snapshot, ask });
    if (next) {
      change(next);
      hot = next.length === list().length ? hot : next.length - 1;
    }
    show();
    rowsEl.focus();
  }

  async function doRename() {
    const w = list()[hot];
    if (!w) return;
    let name = w.name;
    for (;;) {
      name = await ask({ title: "Rename workspace", message: "New name:", input: name, buttons: [{ label: "Rename", value: true, kind: "primary" }, { label: "Cancel", value: null }] });
      if (name == null) break;
      const res = renameWorkspace(list(), hot, name);
      if (res.list) { change(res.list); break; }
      await ask({ title: "Rename workspace", message: res.error });
    }
    show();
    rowsEl.focus();
  }

  async function doDelete() {
    const w = list()[hot];
    if (!w) return;
    const sure = await ask({
      title: "Delete workspace",
      message: el("p", { raw: true, textContent: `Delete the workspace "${w.name}"? No folder or file is touched.` }),
      buttons: [{ label: "Delete", value: true, kind: "danger" }, { label: "Cancel", value: null }],
    });
    if (sure) change(deleteWorkspace(list(), hot));
    show();
    rowsEl.focus();
  }

  function doMove(dir) {
    const next = moveWorkspace(list(), hot, dir);
    if (next === list()) return;
    change(next);
    hot += dir;
    show();
  }

  switchBtn.addEventListener("click", doSwitch);
  saveBtn.addEventListener("click", doSave);
  renameBtn.addEventListener("click", doRename);
  deleteBtn.addEventListener("click", doDelete);
  upBtn.addEventListener("click", () => doMove(-1));
  downBtn.addEventListener("click", () => doMove(1));
  closeBtn.addEventListener("click", close);
  dlg.addEventListener("cancel", (e) => {
    e.preventDefault();
    close();
  });
  dlg.addEventListener("keydown", (e) => {
    e.stopPropagation(); // the file list gets none of these keys
    const plain = !e.ctrlKey && !e.altKey && !e.shiftKey;
    const step = plain ? { ArrowDown: 1, ArrowUp: -1, PageDown: 10, PageUp: -10, Home: -1e9, End: 1e9 }[e.key] : undefined;
    if (step !== undefined && rows.length) {
      e.preventDefault();
      hot += step;
      show();
    } else if (e.altKey && !e.ctrlKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
      e.preventDefault();
      doMove(e.key === "ArrowUp" ? -1 : 1);
    } else if (plain && e.key === "Enter" && (e.target === rowsEl || e.target === switchBtn)) {
      e.preventDefault();
      doSwitch();
    } else if (plain && e.key === "F2") {
      e.preventDefault();
      doRename();
    } else if (plain && e.key === "Delete" && e.target === rowsEl) {
      e.preventDefault();
      doDelete();
    } else if (/^F\d+$/.test(e.key)) {
      e.preventDefault();
    }
  });

  openModal(dlg);
  show();
  rowsEl.focus();
}
