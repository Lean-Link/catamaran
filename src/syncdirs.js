// Commands > Synchronize Dirs: compares the two panels' folders (optionally with their
// subfolders), shows every file that differs with a suggested action, and copies (or deletes)
// what the user leaves selected so both sides match.
//
// The action column: → copy to the right, ← copy to the left, ✕ delete on its only side (to the
// Recycle Bin), blank = leave. A click on it (or Space on the selected row) steps through the
// actions that make sense for the row.

import { el, openModal, closeModal, ask } from "./dialog.js";

const SYMBOL = { toRight: "→", toLeft: "←", deleteLeft: "✕", deleteRight: "✕", none: "" };
const TITLE = {
  toRight: "Copy to the right", toLeft: "Copy to the left",
  deleteLeft: "Delete on the left (Recycle Bin)", deleteRight: "Delete on the right (Recycle Bin)", none: "Leave as it is",
};
const STATUS = {
  equal: "=", differ: "≠", leftNewer: "newer left", rightNewer: "newer right", leftOnly: "left only", rightOnly: "right only",
};
/** Rows drawn at once; more are counted but not drawn. */
const DRAW_LIMIT = 5000;

function choices(row) {
  if (row.isDir && row.left && row.right) return ["none"]; // a file and a folder with one name
  if (!row.right) return ["toRight", "deleteLeft", "none"];
  if (!row.left) return ["toLeft", "deleteRight", "none"];
  return ["toRight", "toLeft", "none"];
}

/**
 * Opens the dialog.
 * - call: the command bridge; left / right: the panels' folders
 * - apply(left, right, actions): runs sync_apply with progress, resolves with { ok, value | error }
 * - formatSize(bytes), formatDate(ms): the panels' formats
 * - onDone(): refresh the panels after a synchronization
 */
export function openSyncDirs({ call, left, right, apply, formatSize, formatDate, onDone }) {
  return new Promise((resolve) => {
    const leftIn = el("input", { type: "text", value: left, spellcheck: false });
    const rightIn = el("input", { type: "text", value: right, spellcheck: false });
    const swap = el("button", { type: "button", textContent: "⇄", title: "Swap left and right" });
    const subdirs = el("input", { type: "checkbox", checked: true });
    const byContent = el("input", { type: "checkbox" });
    const ignoreDate = el("input", { type: "checkbox" });
    const mask = el("input", { type: "text", value: "*.*", className: "num-in", spellcheck: false, title: "File masks, e.g. *.txt;*.md | *.bak" });
    const show = Object.fromEntries(["toRight", "equal", "differ", "toLeft", "singles"].map((k) => [k, el("input", { type: "checkbox", checked: k !== "equal" })]));
    const compareBtn = el("button", { type: "button", className: "primary", textContent: "Compare" });
    const syncBtn = el("button", { type: "button", textContent: "Synchronize…", disabled: true });
    const closeBtn = el("button", { type: "button", textContent: "Close" });
    const status = el("p", { className: "find-status", role: "status", textContent: "Press Compare to list the differences." });
    const body = el("tbody");
    const table = el("table", { className: "sync-table" },
      el("thead", {}, el("tr", {},
        ...["Left", "Size", "Date", "", "Date", "Size", "Right"].map((t, i) => el("th", { textContent: t, className: i === 3 ? "act" : "" })))),
      body);
    const wrap = el("div", { className: "sync-wrap", tabIndex: 0 }, table);

    let rows = [];
    let shown = [];
    let cursor = -1;
    let scannedLeft = left;
    let scannedRight = right;

    const visible = (r) => {
      if (r.status === "equal") return show.equal.checked;
      if (!r.left || !r.right) return show.singles.checked;
      if (r.status === "differ") return show.differ.checked;
      if (r.action === "toRight") return show.toRight.checked;
      if (r.action === "toLeft") return show.toLeft.checked;
      return show.differ.checked;
    };

    function summary() {
      const n = (a) => rows.filter((r) => r.action === a).length;
      const parts = [`${rows.length.toLocaleString()} item(s) differ or match`];
      const [tr, tl, dl, dr] = [n("toRight"), n("toLeft"), n("deleteLeft"), n("deleteRight")];
      if (tr) parts.push(`${tr} → right`);
      if (tl) parts.push(`${tl} → left`);
      if (dl + dr) parts.push(`${dl + dr} to delete`);
      syncBtn.disabled = !(tr + tl + dl + dr);
      return parts.join(", ");
    }

    function drawRow(r, i) {
      const side = (s, which) => s
        ? [el("td", { textContent: r.isDir ? "<DIR>" : formatSize(s.size), className: "num" }), el("td", { textContent: s.modified != null ? formatDate(s.modified) : "" })]
        : [el("td"), el("td")];
      const name = (s) => el("td", { className: "nm", textContent: s ? (r.isDir ? `[${r.rel}]` : r.rel) : "" });
      const act = el("td", { className: "act", textContent: SYMBOL[r.action], title: `${TITLE[r.action]} (${STATUS[r.status]}). Click to change.` });
      const [ls, ld] = side(r.left);
      const [rd, rs] = side(r.right).reverse();
      const tr = el("tr", { className: `st-${r.status}${i === cursor ? " cursor" : ""}` }, name(r.left), ls, ld, act, rd, rs, name(r.right));
      tr.dataset.i = i;
      return tr;
    }

    function draw() {
      shown = rows.map((r, i) => i).filter((i) => visible(rows[i]));
      body.replaceChildren(...shown.slice(0, DRAW_LIMIT).map((i) => drawRow(rows[i], i)));
      const more = shown.length > DRAW_LIMIT ? ` Showing the first ${DRAW_LIMIT.toLocaleString()} of ${shown.length.toLocaleString()}.` : "";
      status.textContent = `${summary()}.${more}`;
    }

    function cycle(i) {
      const r = rows[i];
      const list = choices(r);
      r.action = list[(list.indexOf(r.action) + 1) % list.length];
      const old = body.querySelector(`tr[data-i="${i}"]`);
      old?.replaceWith(drawRow(r, i));
      status.textContent = `${summary()}.`;
    }

    function setCursor(i) {
      body.querySelector("tr.cursor")?.classList.remove("cursor");
      cursor = i;
      const tr = body.querySelector(`tr[data-i="${i}"]`);
      tr?.classList.add("cursor");
      tr?.scrollIntoView({ block: "nearest" });
    }

    body.addEventListener("click", (e) => {
      const tr = e.target.closest("tr");
      if (!tr) return;
      const i = Number(tr.dataset.i);
      setCursor(i);
      if (e.target.closest(".act")) cycle(i);
    });
    wrap.addEventListener("keydown", (e) => {
      const at = shown.indexOf(cursor);
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        const next = shown[Math.min(Math.max(at + (e.key === "ArrowDown" ? 1 : -1), 0), Math.min(shown.length, DRAW_LIMIT) - 1)];
        if (next != null) setCursor(next);
      } else if ((e.key === " " || e.key === "Insert") && cursor >= 0) {
        e.preventDefault();
        cycle(cursor);
      }
    });
    for (const box of Object.values(show)) box.addEventListener("change", draw);

    async function compare() {
      compareBtn.disabled = syncBtn.disabled = true;
      status.textContent = "Comparing…";
      try {
        const res = await call("sync_scan", {
          left: leftIn.value.trim(), right: rightIn.value.trim(),
          options: { subdirs: subdirs.checked, byContent: byContent.checked, ignoreDate: ignoreDate.checked, mask: mask.value.trim() === "*.*" ? "" : mask.value.trim() },
        });
        scannedLeft = leftIn.value.trim();
        scannedRight = rightIn.value.trim();
        rows = res.rows;
        cursor = -1;
        draw();
        if (res.truncated) status.textContent += " The list was cut at 100,000 items.";
        if (res.errors.length) status.textContent += ` ${res.errors.length} folder(s) couldn't be read.`;
        wrap.focus();
        const first = shown[0];
        if (first != null) setCursor(first);
      } catch (err) {
        rows = [];
        body.replaceChildren();
        status.textContent = `Couldn't compare: ${err?.message ?? err}`;
      } finally {
        compareBtn.disabled = false;
      }
    }

    async function synchronize() {
      const actions = rows.filter((r) => r.action !== "none").map((r) => ({ rel: r.rel, action: r.action }));
      if (!actions.length) return;
      const n = (a) => actions.filter((x) => x.action === a).length;
      const lines = [
        n("toRight") && `Copy ${n("toRight")} item(s) to ${scannedRight}`,
        n("toLeft") && `Copy ${n("toLeft")} item(s) to ${scannedLeft}`,
        n("deleteLeft") && `Delete ${n("deleteLeft")} item(s) in ${scannedLeft} (Recycle Bin)`,
        n("deleteRight") && `Delete ${n("deleteRight")} item(s) in ${scannedRight} (Recycle Bin)`,
      ].filter(Boolean);
      const ok = await ask({
        title: "Synchronize",
        message: "Existing files are replaced without asking. Go ahead?",
        detail: lines,
        wide: true,
        buttons: [{ label: "Synchronize", value: true, kind: "primary" }, { label: "Cancel", value: null }],
      });
      if (!ok) return;
      const result = await apply(scannedLeft, scannedRight, actions);
      onDone?.();
      if (!result.ok) {
        await ask({ title: "Couldn't synchronize", message: result.error?.message ?? String(result.error) });
      } else if (result.value.errors.length) {
        const detail = result.value.moreErrors ? [...result.value.errors, `…and ${result.value.moreErrors} more`] : result.value.errors;
        await ask({ title: "Some items had problems", message: "These items were not synchronized:", detail, wide: true });
      }
      await compare();
    }

    compareBtn.addEventListener("click", compare);
    syncBtn.addEventListener("click", synchronize);
    swap.addEventListener("click", () => {
      [leftIn.value, rightIn.value] = [rightIn.value, leftIn.value];
      rows = [];
      body.replaceChildren();
      syncBtn.disabled = true;
      status.textContent = "Press Compare to list the differences.";
    });
    const check = (box, label) => el("label", {}, box, ` ${label}`);
    const dlg = el("dialog", { className: "modal sync" },
      el("h2", { textContent: "Synchronize directories" }),
      el("div", { className: "sync-paths" }, leftIn, swap, rightIn),
      el("div", { className: "find-cols" },
        check(subdirs, "Subfolders"), check(byContent, "By content"), check(ignoreDate, "Ignore dates"),
        el("label", { className: "find-row" }, el("span", { textContent: "Files:" }), mask),
        el("span", { className: "sync-show" }, "Show: ",
          check(show.toRight, "→"), check(show.equal, "="), check(show.differ, "≠"), check(show.toLeft, "←"), check(show.singles, "one side only"))),
      wrap,
      status,
      el("div", { className: "buttons" }, compareBtn, syncBtn, closeBtn));
    const finish = () => {
      closeModal(dlg);
      resolve();
    };
    closeBtn.addEventListener("click", finish);
    dlg.addEventListener("cancel", (e) => {
      e.preventDefault();
      finish();
    });
    openModal(dlg);
    compareBtn.focus();
  });
}
