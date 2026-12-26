// Options > Packer > External packers: the command lines for formats Catamaran doesn't pack or
// unpack itself. Edits go to the dialog's draft, so Cancel drops them.
import { el } from "./dialog.js";

const FIELDS = [
  ["ext", "Extension", "rar"],
  ["pack", "Pack command", '"C:\\Program Files\\WinRAR\\Rar.exe" a -r -scUL "%A" "@%L"'],
  ["unpack", "Unpack command", '"C:\\Program Files\\7-Zip\\7z.exe" x "%A" "-o%D" -y'],
];

export function packersEditor({ draft, markDirty }) {
  draft.packer ??= {};
  // Rows being typed may be incomplete: they are cleaned when they are used.
  const list = (draft.packer.external = Array.isArray(draft.packer.external) ? draft.packer.external.map((p) => ({ ...p })) : []);
  const body = el("tbody");
  const draw = () => {
    body.replaceChildren(...list.map((p, i) => el("tr", {},
      ...FIELDS.map(([key, label, placeholder]) => {
        const field = el("input", { type: "text", value: p[key] ?? "", placeholder, spellcheck: false, ariaLabel: `${label} ${i + 1}`, className: `pk-${key}` });
        field.addEventListener("input", () => {
          p[key] = field.value;
          markDirty();
        });
        return el("td", {}, field);
      }),
      el("td", {}, el("button", {
        type: "button", textContent: "✕", title: "Remove this packer",
        onclick: () => {
          list.splice(i, 1);
          markDirty();
          draw();
        },
      })))));
  };
  draw();
  return [el("div", { className: "pk-editor" },
    el("table", {}, el("thead", {}, el("tr", {}, ...FIELDS.map(([, label]) => el("th", { textContent: label })), el("th"))), body),
    el("button", {
      type: "button", textContent: "Add",
      onclick: () => {
        list.push({ ext: "", pack: "", unpack: "" });
        markDirty();
        draw();
        body.lastElementChild.querySelector("input").focus();
      },
    }),
    el("p", { className: "opt-note", textContent: "In a command, %A is the archive, %L a text file with the names to pack (UTF-8, one per line) and %D the folder to unpack into. Packing runs in the folder of the files. Leave a command empty if the program can't do it." }))];
}

