// Configuration > Import from Total Commander…: pick Total Commander's settings file, see
// what Catamaran can take from it, tick the kinds wanted, Import. What is taken and what is
// left out is decided in tcimport.js; the file is read by core/src/tcimport.rs.
//
// A file is read only when the user presses a Read button, and only the file whose path is
// in the field beside that button. The field starts empty: the usual place is shown as a
// line with a "Use" button, which fills the field and reads nothing. Nothing is ever written
// to the file, and Catamaran's settings change only with the Import button.

import { el, openModal, closeModal } from "./dialog.js";
import { foundNotes, foundText, importChanges } from "./tcimport.js";

/**
 * Opens the dialog.
 * - read(path): the backend's answer for a file (tc_import_read); rejects with a message
 * - usual: where Total Commander usually keeps its settings file ("" when unknown)
 * - pick(title): Windows' Open dialog, resolves with a path or null
 * - plan(found): the kinds an import of `found` offers (tcimport.js planImport)
 * - formatSize(bytes), errText(err)
 * Resolves with the settings to change ({ hotlist, startMenu, … }), or null when closed.
 */
export function openTcImport({ read, usual, pick, plan, formatSize, errText }) {
  return new Promise((resolve) => {
    let found = null; // the settings file's answer (or a bar file's, picked as the main file)
    let barFound = null; // the button bar file's answer, read separately
    let kinds = [];
    const ticks = {};

    const field = el("input", { type: "text", spellcheck: false, autocomplete: "off", placeholder: "wincmd.ini, or a button bar file (*.bar)", ariaLabel: "Total Commander's settings file" });
    const browse = el("button", { type: "button", textContent: "Browse…" });
    const readBtn = el("button", { type: "button", className: "primary", textContent: "Read" });
    const usualRow = el("p", { className: "tci-usual" });
    const result = el("div", { className: "tci-result" });
    const importBtn = el("button", { type: "button", textContent: "Import", disabled: true });
    const closeBtn = el("button", { type: "button", textContent: "Close" });

    const barField = el("input", { type: "text", spellcheck: false, autocomplete: "off", placeholder: "the button bar file (*.bar)", ariaLabel: "Total Commander's button bar file" });
    const barBrowse = el("button", { type: "button", textContent: "Browse…" });
    const barRead = el("button", { type: "button", textContent: "Read" });
    const barMsg = el("p", { className: "tci-note" });

    if (usual) {
      const use = el("button", { type: "button", className: "tci-use", textContent: "Use" });
      use.title = "Puts this path into the field. Nothing is read until you press Read.";
      use.addEventListener("click", () => {
        field.value = usual;
        field.focus();
      });
      usualRow.append(el("span", { textContent: "Usual place:" }), " ", el("span", { raw: true, className: "tci-path", textContent: usual }), " ", use);
    }

    const dlg = el("dialog", { className: "modal tcimport" },
      el("h2", { textContent: "Import from Total Commander" }),
      el("p", { textContent: "Catamaran can take the folder hotlist, the Start menu, the button bar and your own shortcuts from Total Commander's settings file. The file is only read, and only when you press Read; nothing is written to it, and nothing changes here until you press Import." }),
      el("div", { className: "tci-row" }, field, browse, readBtn),
      usualRow,
      result,
      el("div", { className: "buttons" }, importBtn, closeBtn));

    const finish = (value) => {
      closeModal(dlg);
      resolve(value);
    };

    function syncImport() {
      const any = kinds.some((k) => ticks[k.id] && !k.empty);
      importBtn.disabled = !any;
      importBtn.classList.toggle("primary", any);
      readBtn.classList.toggle("primary", !any);
    }

    /** The list of kinds with their ticks, below the line about the file. */
    function show() {
      const merged = { ...found, bar: barFound?.bar?.length ? barFound.bar : found.bar };
      kinds = plan(merged);
      for (const k of kinds) ticks[k.id] ??= k.on;
      const nodes = [el("p", { raw: true, className: "tci-found", textContent: foundText(found, formatSize(found.size)) })];
      for (const k of kinds) {
        const box = el("input", { type: "checkbox", checked: !!ticks[k.id] && !k.empty, disabled: !!k.empty });
        box.addEventListener("change", () => {
          ticks[k.id] = box.checked;
          syncImport();
        });
        nodes.push(el("div", { className: "tci-kind" },
          el("label", { raw: true }, box, " ", el("span", { raw: true, textContent: k.label })),
          k.lines.length ? el("ul", { className: "tci-lines" }, ...k.lines.map((line) => el("li", { raw: true, textContent: line }))) : null,
          k.note ? el("p", { raw: true, className: "tci-note", textContent: k.note }) : null));
      }
      if (!kinds.length) nodes.push(el("p", { className: "tci-note", textContent: found.kind === "unknown" ? "Nothing in it that Catamaran can take. Total Commander's settings file is usually called wincmd.ini." : "Nothing in it that Catamaran doesn't have already." }));
      for (const note of foundNotes(found)) nodes.push(el("p", { raw: true, className: "tci-note", textContent: note }));
      if (found.kind === "settings") {
        // The button bar is a file of its own; the settings file only names it.
        if (!barField.value && found.barFile) barField.value = found.barFile;
        nodes.push(el("div", { className: "tci-bar" },
          el("p", { textContent: "Button bar: Total Commander keeps it in a file of its own. Read that file too to take its buttons:" }),
          el("div", { className: "tci-row" }, barField, barBrowse, barRead),
          /%COMMANDER_PATH%/i.test(barField.value) ? el("p", { className: "tci-note", textContent: "%COMMANDER_PATH% stands for Total Commander's program folder: put that folder in its place, or pick the file with Browse." }) : null,
          barMsg));
      }
      nodes.push(el("p", { className: "tci-note", textContent: "Not taken: colours, fonts, window layout, plugins, FTP connections and passwords, saved searches, file associations." }));
      result.replaceChildren(...nodes);
      syncImport();
    }

    async function doRead() {
      const path = field.value.trim();
      if (!path) {
        result.replaceChildren(el("p", { className: "tci-error", textContent: "Type the file's path or pick it with Browse first." }));
        return field.focus();
      }
      readBtn.disabled = true;
      result.replaceChildren(el("p", { className: "tci-note", textContent: "Reading…" }));
      try {
        found = await read(path);
        barFound = null;
        barMsg.textContent = "";
        for (const key of Object.keys(ticks)) delete ticks[key];
        show();
      } catch (err) {
        found = null;
        kinds = [];
        result.replaceChildren(el("p", { raw: true, className: "tci-error", textContent: errText(err) }));
        syncImport();
      }
      readBtn.disabled = false;
    }

    async function doReadBar() {
      const path = barField.value.trim();
      if (!path) return barField.focus();
      if (/%[A-Za-z_]+%/.test(path)) {
        barMsg.className = "tci-error";
        barMsg.textContent = "Replace the %…% part with the real folder first, or pick the file with Browse.";
        return barField.focus();
      }
      barRead.disabled = true;
      try {
        const answer = await read(path);
        if (!answer.bar?.length) throw "No buttons in that file: it is not a button bar file.";
        barFound = answer;
        delete ticks.buttonBar;
        delete ticks.barPrograms;
        show();
        barMsg.className = "tci-note";
        barMsg.textContent = `Read: ${answer.bar.filter((b) => !b.sep).length} buttons.`;
      } catch (err) {
        barMsg.className = "tci-error";
        barMsg.textContent = errText(err);
      }
      barRead.disabled = false;
    }

    const browseInto = (input, title) => async () => {
      const path = await pick(title);
      if (path) input.value = path;
      input.focus();
    };
    browse.addEventListener("click", browseInto(field, "Choose Total Commander's settings file (wincmd.ini)"));
    barBrowse.addEventListener("click", browseInto(barField, "Choose Total Commander's button bar file (*.bar)"));
    readBtn.addEventListener("click", doRead);
    barRead.addEventListener("click", doReadBar);
    importBtn.addEventListener("click", () => finish(importChanges(kinds, ticks)));
    closeBtn.addEventListener("click", () => finish(null));
    dlg.addEventListener("cancel", (e) => {
      e.preventDefault();
      finish(null);
    });
    dlg.addEventListener("keydown", (e) => {
      e.stopPropagation(); // the file list gets none of these keys
      if (e.key !== "Enter" || e.ctrlKey || e.altKey) return;
      // Enter in a path field reads that file; it never imports.
      if (e.target === field) {
        e.preventDefault();
        doRead();
      } else if (e.target === barField) {
        e.preventDefault();
        doReadBar();
      }
    });

    openModal(dlg);
    field.focus();
  });
}
