// Commands > Journal: every change to files, the window's and an AI client's, newest first.
// Up/Down move, Enter or the Undo button reverses the selected operation (after a question that
// says what that does), Esc closes. The texts are in journal-text.js, the journal itself in
// core/src/journal.rs.

import { el, openModal, closeModal } from "./dialog.js";
import { canUndo, detailLines, reportText, stateLabel, undoQuestion, whatText, whoLabel } from "./journal-text.js";

/**
 * Asks, undoes entry `e` and says what stayed. Resolves with the report, or null when the user
 * said no or it failed. `call`, `ask`: the window's; `after(report)`: reread the panels.
 */
export async function undoEntry(e, { call, ask, after }) {
  const sure = await ask({
    title: "Undo",
    message: el("div", { className: "jr-ask" },
      el("p", { raw: true, textContent: `${whatText(e)}${e.place ? `  ·  ${e.place}` : ""}` }),
      el("p", { textContent: undoQuestion(e) })),
    buttons: [{ label: "Undo", value: true, kind: "primary" }, { label: "Cancel", value: null }],
  });
  if (!sure) return null;
  let report;
  try {
    report = await call("journal_undo", { id: e.id });
  } catch (err) {
    await ask({ title: "Couldn't undo", message: String(err?.message ?? err) });
    return null;
  }
  await after?.(report);
  const text = reportText(report);
  if (text.detail) await ask({ title: text.title, message: text.message, detail: text.detail });
  return report;
}

/** Opens the list. `formatDate(ms)`: the window's date format. */
export async function openJournal({ call, ask, after, formatDate }) {
  const list = el("div", { className: "jr-list" });
  const detail = el("div", { className: "jr-detail" });
  const undoBtn = el("button", { type: "button", className: "primary", textContent: "Undo" });
  const closeBtn = el("button", { type: "button", textContent: "Close" });
  const dlg = el("dialog", { className: "modal journal" },
    el("h2", { textContent: "Journal" }),
    el("div", { className: "jr-head" }, el("span", { textContent: "When" }), el("span", { textContent: "Who" }), el("span", { textContent: "What" }), el("span", { textContent: "Where" }), el("span", { textContent: "Undo" })),
    list, detail,
    el("div", { className: "buttons" }, undoBtn, closeBtn));
  list.setAttribute("role", "listbox");
  list.tabIndex = 0;

  let entries = [];
  let rows = [];
  let hot = 0;
  let busy = false;

  function show() {
    rows.forEach((node, i) => node.setAttribute("aria-selected", String(i === hot)));
    rows[hot]?.scrollIntoView({ block: "nearest" });
    const e = entries[hot];
    detail.replaceChildren(...(e ? detailLines(e).map((line) => el("div", { raw: true, textContent: line })) : []));
    undoBtn.disabled = busy || !e || !canUndo(e);
  }

  async function load(keepId = null) {
    try {
      entries = await call("journal_list");
    } catch (err) {
      entries = [];
      list.replaceChildren(el("div", { className: "jr-none", raw: true, textContent: String(err?.message ?? err) }));
    }
    rows = entries.map((e, i) => {
      const node = el("div", { className: `jr-row jr-${e.state}${canUndo(e) ? "" : " jr-closed"}` },
        el("span", { raw: true, textContent: formatDate(e.time) }),
        el("span", { textContent: whoLabel(e.who) }),
        el("span", { raw: true, textContent: whatText(e) }),
        el("span", { raw: true, textContent: e.place }),
        el("span", { textContent: stateLabel(e) }));
      node.setAttribute("role", "option");
      node.title = [whatText(e), e.place].filter(Boolean).join("\n");
      node.addEventListener("click", () => {
        hot = i;
        show();
      });
      node.addEventListener("dblclick", undo);
      return node;
    });
    if (entries.length) list.replaceChildren(...rows);
    else if (!list.querySelector(".jr-none")) list.replaceChildren(el("div", { className: "jr-none", textContent: "Nothing yet. Every copy, move, rename, delete, new folder, pack and unpack will be listed here." }));
    const kept = keepId == null ? -1 : entries.findIndex((e) => e.id === keepId);
    hot = kept >= 0 ? kept : 0;
    show();
  }

  async function undo() {
    const e = entries[hot];
    if (busy || !e || !canUndo(e)) return;
    busy = true;
    show();
    await undoEntry(e, { call, ask, after });
    busy = false;
    await load(e.id);
    list.focus();
  }

  const close = () => closeModal(dlg);
  undoBtn.addEventListener("click", undo);
  closeBtn.addEventListener("click", close);
  dlg.addEventListener("cancel", (ev) => {
    ev.preventDefault();
    close();
  });
  dlg.addEventListener("keydown", (ev) => {
    ev.stopPropagation(); // the file list gets none of these keys
    const move = ev.ctrlKey || ev.altKey || ev.shiftKey ? undefined : { ArrowDown: 1, ArrowUp: -1, PageDown: 10, PageUp: -10, Home: -1e9, End: 1e9 }[ev.key];
    if (move !== undefined && rows.length) {
      ev.preventDefault();
      hot = Math.min(Math.max(hot + move, 0), rows.length - 1);
      show();
    } else if (ev.key === "Enter" && ev.target !== closeBtn) {
      ev.preventDefault();
      undo();
    } else if (/^F\d+$/.test(ev.key)) {
      ev.preventDefault();
    }
  });

  openModal(dlg);
  await load();
  list.focus();
}
