// Files > Multi-Rename Tool (Ctrl+M, also on the button bar): renames the marked files (or the
// cursor file) by a pattern, with a live preview of every new name before anything changes.
//
// Name and extension patterns: [N] name, [N2-5] characters 2 to 5 of it, [E] extension, [C]
// counter, [P] parent folder, [YMD] / [hms] the file's date and time; then search and replace
// (plain text or regular expression) and a case change. Start renames; Undo puts the old names
// back while the dialog is open.

import { el, openModal, closeModal } from "./dialog.js";

const BAD = /[<>:"/\\|?*\u0000-\u001f]/;
const pad2 = (n) => String(n).padStart(2, "0");

/**
 * Opens the tool.
 * - call: the command bridge
 * - items: [{ dir, name, ext, isDir, modified }] where dir is the folder holding the item
 * - onDone(): rename finished (refresh panels)
 */
export function openMultiRename({ call, items, onDone }) {
  return new Promise((resolve) => {
    const input = (value, props = {}) => el("input", { type: "text", value, spellcheck: false, autocomplete: "off", ...props });
    const nameMask = input("[N]");
    const extMask = input("[E]");
    const search = input("");
    const replace = input("");
    const regex = el("input", { type: "checkbox" });
    const matchCase = el("input", { type: "checkbox" });
    const caseSel = el("select", {},
      new Option("Unchanged", "keep"), new Option("lowercase", "lower"), new Option("UPPERCASE", "upper"),
      new Option("First letter uppercase", "first"), new Option("First Of Each Word", "words"));
    const counterStart = input("1", { className: "num-in", inputMode: "numeric" });
    const counterStep = input("1", { className: "num-in", inputMode: "numeric" });
    const counterDigits = el("select", {}, ...[1, 2, 3, 4, 5, 6].map((d) => new Option(String(d), String(d))));
    const insert = (field, text) => () => {
      field.setRangeText(text, field.selectionStart ?? field.value.length, field.selectionEnd ?? field.value.length, "end");
      field.focus();
      update();
    };
    const chip = (text, field, title) => el("button", { type: "button", className: "chip", textContent: text, title, onclick: insert(field, text) });

    const table = el("table", { className: "mr-preview" });
    const status = el("p", { className: "find-status", role: "status" });
    const startBtn = el("button", { type: "button", className: "primary", textContent: "Start!" });
    const undoBtn = el("button", { type: "button", textContent: "Undo", disabled: true });
    const closeBtn = el("button", { type: "button", textContent: "Close" });
    const row = (label, ...controls) => el("label", { className: "find-row" }, el("span", { textContent: label }), ...controls);

    const dlg = el("dialog", { className: "modal multirename" },
      el("h2", { textContent: `Multi-Rename: ${items.length} item(s)` }),
      el("div", { className: "find-cols" },
        el("fieldset", { className: "opt-group" }, el("legend", { textContent: "Rename mask: file name" }),
          nameMask,
          el("div", { className: "chips" }, chip("[N]", nameMask, "Name"), chip("[N1-3]", nameMask, "Characters 1 to 3 of the name"),
            chip("[C]", nameMask, "Counter"), chip("[P]", nameMask, "Parent folder"), chip("[YMD]", nameMask, "Date"), chip("[hms]", nameMask, "Time"))),
        el("fieldset", { className: "opt-group" }, el("legend", { textContent: "Extension" }),
          extMask,
          el("div", { className: "chips" }, chip("[E]", extMask, "Extension"), chip("[C]", extMask, "Counter")))),
      el("div", { className: "find-cols" },
        el("fieldset", { className: "opt-group" }, el("legend", { textContent: "Search and replace" }),
          row("Search for:", search), row("Replace with:", replace),
          el("div", { className: "find-cols" }, el("label", {}, regex, " Regular expression"), el("label", {}, matchCase, " Match case"))),
        el("fieldset", { className: "opt-group" }, el("legend", { textContent: "Counter [C] and case" }),
          el("div", { className: "find-cols" }, row("Start at:", counterStart), row("Step:", counterStep), row("Digits:", counterDigits)),
          row("Upper / lower case:", caseSel))),
      el("div", { className: "mr-wrap" }, table),
      status,
      el("div", { className: "buttons" }, startBtn, undoBtn, closeBtn),
    );

    // ---------- New names ----------

    function fill(mask, it, index) {
      const start = parseInt(counterStart.value, 10) || 0;
      const step = parseInt(counterStep.value, 10) || 1;
      const counter = String(start + index * step).padStart(Number(counterDigits.value), "0");
      const d = it.modified != null ? new Date(it.modified) : null;
      const parent = it.dir.replace(/[\\/]+$/, "").split(/[\\/]/).pop() ?? "";
      return mask.replace(/\[(N)(\d+)?(?:-(\d+))?\]|\[E\]|\[C\]|\[P\]|\[YMD\]|\[hms\]/g, (m, n, from, to) => {
        if (n) {
          if (!from) return it.name;
          const a = Number(from) - 1;
          return it.name.slice(a, to ? Number(to) : a + 1);
        }
        switch (m) {
          case "[E]": return it.ext;
          case "[C]": return counter;
          case "[P]": return parent;
          case "[YMD]": return d ? `${d.getFullYear()}${pad2(d.getMonth() + 1)}${pad2(d.getDate())}` : "";
          case "[hms]": return d ? `${pad2(d.getHours())}${pad2(d.getMinutes())}${pad2(d.getSeconds())}` : "";
          default: return m;
        }
      });
    }

    function changeCase(text) {
      switch (caseSel.value) {
        case "lower": return text.toLowerCase();
        case "upper": return text.toUpperCase();
        case "first": return text.charAt(0).toUpperCase() + text.slice(1).toLowerCase();
        case "words": return text.toLowerCase().replace(/(^|[\s_\-.(])(\p{L})/gu, (m, a, b) => a + b.toUpperCase());
        default: return text;
      }
    }

    /** [{ it, from, to, error }] for the current settings. */
    function plan() {
      let re = null;
      let error = "";
      if (search.value) {
        try {
          re = regex.checked
            ? new RegExp(search.value, matchCase.checked ? "g" : "gi")
            : new RegExp(search.value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), matchCase.checked ? "g" : "gi");
        } catch (err) {
          error = `Regular expression: ${err.message}`;
        }
      }
      const out = items.map((it, i) => {
        const from = it.ext ? `${it.name}.${it.ext}` : it.name;
        const base = fill(nameMask.value, it, i);
        const ext = it.isDir ? "" : fill(extMask.value, it, i);
        let to = ext ? `${base}.${ext}` : base;
        if (re) to = to.replace(re, replace.value);
        to = changeCase(to).trim();
        let problem = "";
        if (!to) problem = "empty name";
        else if (BAD.test(to)) problem = "character not allowed in names";
        else if (/[. ]$/.test(to)) problem = "names can't end with a dot or space";
        return { it, from, to, problem };
      });
      // Two items may not end up with the same name in the same folder.
      const seen = new Map();
      for (const p of out) {
        const key = p.it.dir.startsWith("/") ? `${p.it.dir}/${p.to}` : `${p.it.dir}\\${p.to}`.toLowerCase();
        if (seen.has(key) && !p.problem) p.problem = "same new name as another item";
        seen.set(key, p);
      }
      return { out, error };
    }

    let current = plan();
    function update() {
      current = plan();
      const shown = current.out.slice(0, 500);
      table.replaceChildren(
        el("tr", {}, el("th", { textContent: "Old name" }), el("th", { textContent: "New name" })),
        ...shown.map((p) => el("tr", { className: p.problem ? "bad" : p.from === p.to ? "same" : "" },
          el("td", { textContent: p.from }),
          el("td", { textContent: p.problem ? `${p.to}  — ${p.problem}` : p.to }))),
      );
      const changing = current.out.filter((p) => p.from !== p.to).length;
      const bad = current.out.filter((p) => p.problem).length;
      status.textContent = current.error || (bad ? `${bad} name(s) can't be used; fix the pattern first.` : `${changing} of ${items.length} item(s) get a new name.`);
      startBtn.disabled = !!current.error || bad > 0 || changing === 0;
    }

    // ---------- Renaming ----------

    let done = []; // [{ path (new full path), old }] for Undo
    const joinDir = (dir, name) => {
      const sep = dir.startsWith("/") ? "/" : "\\";
      return dir.endsWith(sep) ? dir + name : dir + sep + name;
    };

    /**
     * Renames in two steps when needed: an item whose new name is another item's old name (a↔b,
     * or a counter that shifts names) first gets a temporary name.
     */
    async function apply(pairs, label) {
      // One number for the whole run: the journal keeps its renames as one entry.
      const batch = Date.now();
      const olds = new Set(pairs.map((p) => joinDir(p.dir, p.from).toLowerCase()));
      const failures = [];
      const finished = [];
      const temp = [];
      for (const p of pairs) {
        const clash = olds.has(joinDir(p.dir, p.to).toLowerCase()) && p.from.toLowerCase() !== p.to.toLowerCase();
        const target = clash ? `${p.to}.~mr${Math.random().toString(36).slice(2, 8)}` : p.to;
        try {
          const got = await call("rename_entry", { path: joinDir(p.dir, p.from), newName: target, batch, label });
          if (clash) temp.push({ ...p, tmp: got });
          else finished.push({ dir: p.dir, from: got, to: p.from });
        } catch (err) {
          failures.push(`${p.from}: ${err?.message ?? err}`);
        }
      }
      for (const p of temp) {
        try {
          const got = await call("rename_entry", { path: joinDir(p.dir, p.tmp), newName: p.to, batch, label });
          finished.push({ dir: p.dir, from: got, to: p.from });
        } catch (err) {
          failures.push(`${p.to}: ${err?.message ?? err} (left as ${p.tmp})`);
        }
      }
      return { finished, failures };
    }

    startBtn.addEventListener("click", async () => {
      const pairs = current.out.filter((p) => p.from !== p.to).map((p) => ({ dir: p.it.dir, from: p.from, to: p.to }));
      startBtn.disabled = true;
      status.textContent = "Renaming…";
      const { finished, failures } = await apply(pairs, `${pairs.length} item(s)`);
      done = finished;
      // The items now carry their new names, so a second pattern starts from them.
      for (const p of current.out) {
        if (finished.some((f) => f.dir === p.it.dir && f.from === p.to)) {
          const cut = p.it.isDir ? -1 : p.to.lastIndexOf(".");
          p.it.name = cut > 0 ? p.to.slice(0, cut) : p.to;
          p.it.ext = cut > 0 ? p.to.slice(cut + 1) : "";
        }
      }
      undoBtn.disabled = !finished.length;
      onDone?.();
      update();
      status.textContent = `Renamed ${finished.length} item(s).` + (failures.length ? ` ${failures.length} failed: ${failures.slice(0, 3).join("; ")}` : "");
    });

    undoBtn.addEventListener("click", async () => {
      undoBtn.disabled = true;
      const { finished, failures } = await apply(done, `${done.length} name(s) put back`);
      for (const f of finished) {
        const it = items.find((x) => x.dir === f.dir && (x.ext ? `${x.name}.${x.ext}` : x.name) === f.to);
        if (it) {
          const cut = it.isDir ? -1 : f.from.lastIndexOf(".");
          it.name = cut > 0 ? f.from.slice(0, cut) : f.from;
          it.ext = cut > 0 ? f.from.slice(cut + 1) : "";
        }
      }
      done = [];
      onDone?.();
      update();
      status.textContent = `Undone: ${finished.length} name(s) restored.` + (failures.length ? ` ${failures.length} failed: ${failures.slice(0, 3).join("; ")}` : "");
    });

    const finish = () => {
      closeModal(dlg);
      resolve();
    };
    closeBtn.addEventListener("click", finish);
    dlg.addEventListener("cancel", (e) => {
      e.preventDefault();
      finish();
    });
    dlg.addEventListener("input", update);
    dlg.addEventListener("change", update);
    dlg.addEventListener("keydown", (e) => e.stopPropagation());

    openModal(dlg);
    update();
    nameMask.focus();
    nameMask.select();
  });
}
