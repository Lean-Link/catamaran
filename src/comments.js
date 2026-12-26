// File comments (Files > Edit Comment, Ctrl+Z; Show > Comments, Ctrl+Shift+F2). The comments
// live in each folder's descript.ion, read and written by Rust (core/src/comments.rs).
import { el, openModal, closeModal } from "./dialog.js";

/** A comment on one line, for the Comment column: its lines joined with " · ", blank space squeezed. */
export function commentLine(text) {
  if (!text) return "";
  return text.split(/\r?\n/).map((l) => l.trim().replace(/\s+/g, " ")).filter(Boolean).join(" · ");
}

/** `[name, comment]` pairs from Rust as a Map by lower-case name (the first wins, as in Rust). */
export function commentMap(pairs) {
  const map = new Map();
  for (const [name, comment] of pairs ?? []) {
    const key = name.toLowerCase();
    if (!map.has(key)) map.set(key, comment);
  }
  return map;
}

/** `C:\a\b.txt` as [folder, name], both ready for lookups (lower case, no trailing backslash). */
export function commentKey(path) {
  const cut = path.lastIndexOf("\\");
  return [path.slice(0, cut).toLowerCase(), path.slice(cut + 1).toLowerCase()];
}

/** The folders the items at `paths` are in, each once. */
export function foldersOf(paths) {
  const seen = new Map();
  for (const path of paths) {
    const dir = path.slice(0, path.lastIndexOf("\\"));
    if (!seen.has(dir.toLowerCase())) seen.set(dir.toLowerCase(), /^[a-z]:$/i.test(dir) ? `${dir}\\` : dir);
  }
  return [...seen.values()];
}

/** `[folder, [name, comment] pairs]` from Rust as folder key -> comment map (see commentKey). */
export const folderComments = (list) => new Map((list ?? []).map(([dir, pairs]) => [dir.replace(/\\+$/, "").toLowerCase(), commentMap(pairs)]));

/**
 * The Edit Comment dialog for `name`. Enter saves, Shift+Enter or Ctrl+Enter starts a new line,
 * Esc cancels. Resolves with the new text (empty = remove the comment) or null when cancelled.
 */
export function editCommentDialog({ name, comment }) {
  return new Promise((resolve) => {
    const dlg = el("dialog", { className: "modal comment-dialog" });
    const field = el("textarea", { value: comment ?? "", rows: 4, spellcheck: true, className: "comment-text" });
    field.setAttribute("aria-label", `Comment for ${name}`);
    const finish = (value) => {
      closeModal(dlg);
      resolve(value);
    };
    const ok = el("button", { type: "button", className: "primary", textContent: "OK" });
    const cancel = el("button", { type: "button", textContent: "Cancel" });
    ok.addEventListener("click", () => finish(field.value));
    cancel.addEventListener("click", () => finish(null));
    field.addEventListener("keydown", (e) => {
      if (e.key !== "Enter") return;
      e.stopPropagation(); // the dialog is closed by the time it would reach the panels
      if (e.shiftKey || e.ctrlKey) {
        if (e.ctrlKey) {
          // Ctrl+Enter adds no line break by itself in a text field.
          e.preventDefault();
          field.setRangeText("\n", field.selectionStart, field.selectionEnd, "end");
        }
        return;
      }
      e.preventDefault();
      finish(field.value);
    });
    dlg.addEventListener("cancel", (e) => {
      e.preventDefault();
      finish(null);
    });
    dlg.append(
      el("h2", { textContent: "Edit comment" }),
      el("p", { raw: true, className: "comment-for", textContent: name }),
      field,
      el("p", { className: "hint", textContent: "Enter saves. Shift+Enter starts a new line. An empty comment is removed. Saved in this folder's descript.ion." }),
      el("div", { className: "buttons" }, ok, cancel),
    );
    openModal(dlg);
    field.focus();
    field.setSelectionRange(field.value.length, field.value.length);
  });
}
