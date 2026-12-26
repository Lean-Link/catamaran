// The Pack dialog (Alt+F5) and the question for an archive's password.
import { el, openModal, closeModal } from "./dialog.js";
import { parseSize, withFormat } from "./archives.js";

/** Shows `dlg` and resolves with what `finish` is given; Escape gives null. */
export function modal(build) {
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

const VOLUMES = ["", "10 MB", "25 MB", "100 MB", "700 MB", "4 GB"];

/**
 * heading: node or text; dest: the suggested path; formats: [[ext, label]], zip and 7z first;
 * format: the one suggested; settings: settings.packer.
 * Resolves with { dest, format, level, volume, password, encryptNames, take, each } or null.
 */
export function packDialog({ heading, detail, dest, formats, format, settings, several }) {
  return modal((finish) => {
    const field = el("input", { type: "text", value: dest, spellcheck: false, autocomplete: "off", ariaLabel: "Archive" });
    field.dataset.first = "";
    const kind = el("select", { ariaLabel: "Format" }, ...formats.map(([v, label]) => new Option(label, v)));
    kind.value = format;
    const level = el("select", { ariaLabel: "Compression level" }, new Option("as in Options", ""),
      ...[["0", "0 (store)"], ["1", "1 (fastest)"], ["3", "3"], ["5", "5"], ["6", "6"], ["7", "7"], ["9", "9 (smallest)"]].map(([v, l]) => new Option(l, v)));
    const sizes = el("datalist", { id: "pack-volumes" }, ...VOLUMES.slice(1).map((v) => new Option(v)));
    const volume = el("input", { type: "text", placeholder: "no, one file", spellcheck: false, autocomplete: "off", ariaLabel: "Split into files of" });
    volume.setAttribute("list", "pack-volumes");
    const secret = () => el("input", { type: "password", autocomplete: "new-password" });
    const password = Object.assign(secret(), { ariaLabel: "Password", placeholder: "none" });
    const again = Object.assign(secret(), { ariaLabel: "Password again", placeholder: "again" });
    const check = (label, checked = false) => {
      const box = el("input", { type: "checkbox", checked });
      return [box, el("label", { className: "pack-check" }, box, label)];
    };
    const [names, namesRow] = check("Hide the file names too (7z)", settings.encryptNames);
    const [take, takeRow] = check("Move to the archive: delete the originals afterwards");
    const [each, eachRow] = check("One archive for each selected item");
    const problem = el("p", { className: "pack-problem", role: "alert" });
    const row = (label, ...nodes) => el("div", { className: "pack-row" }, el("span", { textContent: label }), ...nodes);

    function update() {
      const own = ["zip", "7z"].includes(kind.value);
      for (const n of [level, volume, password, again]) n.disabled = !own;
      again.disabled ||= !password.value;
      names.disabled = kind.value !== "7z" || !password.value;
      take.disabled = !own;
      problem.textContent = "";
    }
    kind.addEventListener("change", () => {
      field.value = withFormat(field.value, kind.value, formats.map(([v]) => v));
      update();
    });
    field.addEventListener("input", () => {
      const typed = /\.([^.\\/]+)"?\s*$/.exec(field.value)?.[1].toLowerCase();
      if (formats.some(([v]) => v === typed)) kind.value = typed;
      update();
    });
    password.addEventListener("input", update);

    const form = el("form", { method: "dialog" },
      el("h2", { textContent: "Pack files" }),
      typeof heading === "string" ? el("p", { textContent: heading }) : heading,
      field,
      detail?.length ? el("ul", { className: "detail" }, ...detail.map((line) => el("li", { textContent: line }))) : null,
      row("Format:", kind, el("span", { textContent: "Compression:" }), level),
      row("Split into files of:", volume, sizes),
      row("Password:", password, again),
      namesRow, takeRow, several ? eachRow : null, problem,
      el("div", { className: "buttons" },
        el("button", { type: "submit", className: "primary", textContent: "Pack" }),
        el("button", { type: "button", textContent: "Cancel", onclick: () => finish(null) })));
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      const stop = (text, node) => {
        problem.textContent = text;
        node.focus();
      };
      const own = !volume.disabled;
      const bytes = own && volume.value.trim() ? parseSize(volume.value) : null;
      if (!field.value.trim()) return stop("Type the name of the archive.", field);
      if (own && volume.value.trim() && !(bytes >= 65536)) return stop("The size of a part is a number with KB, MB or GB, 64 KB at least.", volume);
      if (own && password.value !== (password.value ? again.value : "")) return stop("The two passwords aren't the same.", again);
      finish({
        dest: field.value.trim(), format: kind.value, level: own && level.value ? Number(level.value) : null, volume: bytes,
        password: own && password.value ? password.value : null, encryptNames: !names.disabled && names.checked,
        take: own && take.checked, each: several && each.checked,
      });
    });
    update();
    return el("dialog", { className: "modal pack" }, form);
  });
}

/** Asks for the password of `archive`; `wrong`: the last one didn't work. Null for none. */
export function passwordDialog(archive, wrong, note = "") {
  return modal((finish) => {
    const field = el("input", { type: "password", autocomplete: "off", ariaLabel: "Password" });
    field.dataset.first = "";
    const form = el("form", { method: "dialog" },
      el("h2", { textContent: "Password" }),
      el("p", { textContent: `${wrong ? "That password doesn't work (or the archive is damaged). " : ""}Password for ${archive}:` }),
      field,
      el("p", { className: "opt-note", textContent: `${note}Kept in memory until Catamaran closes; never saved.` }),
      el("div", { className: "buttons" },
        el("button", { type: "submit", className: "primary", textContent: "OK" }),
        el("button", { type: "button", textContent: "Cancel", onclick: () => finish(null) })));
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      finish(field.value || null);
    });
    return el("dialog", { className: "modal" }, form);
  });
}
