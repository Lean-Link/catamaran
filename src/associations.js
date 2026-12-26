// Files > Internal Associations: programs Catamaran itself starts for some file types, whatever
// Windows has for them. settings.associations.list = [{ masks, open, view, edit }]: command
// lines for Enter, F3 and F4; the first line whose masks fit and that has a command counts.
// No DOM here except the two dialogs at the end.

import { el, openModal, closeModal } from "./dialog.js";
import { maskRegex } from "./masks.js";

export const cleanAssociations = (list) => (Array.isArray(list) ? list : []).map((a) => ({
  masks: String(a?.masks ?? "").trim(), open: String(a?.open ?? "").trim(), view: String(a?.view ?? "").trim(), edit: String(a?.edit ?? "").trim(),
})).filter((a) => a.masks && (a.open || a.view || a.edit));

/** The command line for `verb` ("open", "view", "edit") on a file of this name, or null. */
export function commandFor(list, name, verb) {
  return cleanAssociations(list).find((a) => a[verb] && maskRegex(a.masks).test(name))?.[verb] ?? null;
}

const button = (textContent, onclick, className = "") => el("button", { type: "button", textContent, onclick, className });

function show(build) {
  return new Promise((resolve) => {
    let dlg;
    const finish = (value) => {
      closeModal(dlg);
      resolve(value);
    };
    dlg = build(finish);
    dlg.addEventListener("cancel", (e) => {
      e.preventDefault();
      finish(null);
    });
    openModal(dlg);
    dlg.querySelector("[data-first]")?.focus();
  });
}

/** Files > Internal Associations: the whole list in a table. Resolves with the new list or null. */
export function internalAssociationsDialog(list, { pick, ext }) {
  const FIELDS = [["masks", "File masks", "*.log; *.txt"], ["open", "Open (Enter)", ""], ["view", "View (F3)", ""], ["edit", "Edit (F4)", '"C:\\Program Files\\…\\editor.exe" "%1"']];
  const rows = cleanAssociations(list).map((a) => ({ ...a }));
  if (!rows.length) rows.push({ masks: ext ? `*.${ext}` : "", open: "", view: "", edit: "" });
  return show((finish) => {
    const body = el("tbody");
    const draw = () => body.replaceChildren(...rows.map((row, i) => el("tr", {},
      ...FIELDS.map(([key, label, placeholder], k) => {
        const field = el("input", { type: "text", value: row[key], placeholder, spellcheck: false, ariaLabel: `${label} ${i + 1}` });
        if (!i && !k) field.dataset.first = "";
        field.addEventListener("input", () => { row[key] = field.value; });
        return el("td", {}, el("div", { className: "assoc-cell" }, field, k ? button("…", async () => {
          const path = await pick();
          if (path) field.value = row[key] = `"${path}" "%1"`;
          field.focus();
        }) : null));
      }),
      el("td", {}, button("✕", () => { rows.splice(i, 1); draw(); })))));
    draw();
    const form = el("form", { method: "dialog" },
      el("h2", { textContent: "Internal associations" }),
      el("p", { textContent: "Programs Catamaran starts for these files instead of Windows' own choice. %1 stands for the file; an empty field changes nothing. The first line that fits counts." }),
      el("div", { className: "assoc-wrap" }, el("table", { className: "assoc-table" },
        el("thead", {}, el("tr", {}, ...FIELDS.map(([, label]) => el("th", { textContent: label })), el("th"))), body)),
      button("Add", () => {
        rows.push({ masks: "", open: "", view: "", edit: "" });
        draw();
        body.lastElementChild.querySelector("input").focus();
      }, "assoc-add"),
      el("div", { className: "buttons" }, el("button", { type: "submit", className: "primary", textContent: "OK" }), button("Cancel", () => finish(null))));
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      finish(cleanAssociations(rows));
    });
    return el("dialog", { className: "modal assoc" }, form);
  });
}

/** Files > Associate With: the program Windows opens files of an extension with. */
export function associateDialog({ call, ext, pick, errText }) {
  return show((finish) => {
    const extField = el("input", { type: "text", value: ext, spellcheck: false, className: "assoc-ext", ariaLabel: "Extension" });
    const now = el("p", { className: "assoc-now" });
    const program = el("input", { type: "text", spellcheck: false, placeholder: "Program, for example notepad.exe", ariaLabel: "Program" });
    program.dataset.first = "";
    const note = el("p", { className: "opt-note" });
    const problem = el("p", { className: "pack-problem", role: "alert" });
    const undo = button("Take back", () => change("association_remove", {}));
    let asked = 0;
    const tell = (a) => {
      now.textContent = a.program ? `Opens now with: ${a.name ?? a.program}${a.name ? ` (${a.program})` : ""}` : "Windows has no program for it now.";
      note.textContent = a.userChoice ? "You chose this program in Windows' settings, and Windows keeps to that choice: change it there (Windows' default apps…)." : "Counts for your Windows user only.";
      undo.hidden = !a.ours;
    };
    async function look() {
      const mine = ++asked;
      problem.textContent = "";
      try {
        const a = await call("association_get", { ext: extField.value });
        if (mine === asked) tell(a);
      } catch (err) {
        if (mine !== asked) return;
        now.textContent = "";
        undo.hidden = true;
        note.textContent = errText(err);
      }
    }
    async function change(command, args) {
      problem.textContent = "";
      try {
        const a = await call(command, { ext: extField.value, ...args });
        if (command === "association_set" && !a.userChoice) return finish({ ext: extField.value, ...a });
        tell(a);
      } catch (err) {
        problem.textContent = errText(err);
      }
    }
    extField.addEventListener("input", look);
    look();
    const form = el("form", { method: "dialog" },
      el("h2", { textContent: "Associate with a program" }),
      el("div", { className: "pack-row" }, el("span", { textContent: "Files of type:" }), extField),
      now,
      el("div", { className: "pack-row" }, el("span", { textContent: "Open them with:" }), program, button("Browse…", async () => {
        const path = await pick();
        if (path) program.value = `"${path}" "%1"`;
        program.focus();
      })),
      note, problem,
      el("div", { className: "buttons" },
        undo, button("Windows' default apps…", () => call("open_default_apps").catch((err) => { problem.textContent = errText(err); })),
        el("button", { type: "submit", className: "primary", textContent: "Associate" }), button("Cancel", () => finish(null))));
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      change("association_set", { command: program.value });
    });
    return el("dialog", { className: "modal pack" }, form);
  });
}
