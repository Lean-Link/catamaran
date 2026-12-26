// Modal dialogs built on <dialog>: questions, text prompts and progress (the F3 viewer is in
// viewer.js and uses openModal / closeModal from here).
// While one is open, the panels ignore keys (see dialogOpen()).

import { t } from "./i18n.js";

let openCount = 0;
let restoreFocus = () => {};

export const dialogOpen = () => openCount > 0;

/** Called after every dialog closes, so keys go back to the active panel. */
export function setRestoreFocus(fn) {
  restoreFocus = fn;
}

/** Elements whose text is the program's own, so el() translates it (i18n.js). */
const OWN_TEXT = new Set(["button", "h2", "h3", "label", "legend", "th", "p"]);

/** An element. `raw`: its texts are names from a disk or typed by the user, never translated. */
export function el(tag, { raw = false, ...props } = {}, ...children) {
  if (!raw) {
    const own = OWN_TEXT.has(tag);
    if (own && props.textContent) props.textContent = t(props.textContent);
    if (own) children = children.map((c) => (typeof c === "string" ? t(c) : c));
    for (const a of ["title", "placeholder", "ariaLabel"]) if (props[a]) props[a] = t(props[a]);
  }
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children.filter((c) => c != null && c !== false));
  return node;
}

function mount(dlg) {
  document.body.append(dlg);
  openCount++;
  dlg.showModal();
}

function unmount(dlg) {
  dlg.close();
  dlg.remove();
  openCount--;
  if (!openCount) restoreFocus();
}

/**
 * A folder field with a "Tree…" button beside it: `pick(text)` resolves with the folder chosen
 * in a tree, or null. Without `pick`: the field alone.
 */
export function withTree(field, pick) {
  if (!pick) return field;
  const button = el("button", { type: "button", textContent: "Tree…", title: "Choose the folder in a tree" });
  button.addEventListener("click", async () => {
    const path = await pick(field.value);
    if (path) {
      field.value = path;
      field.dispatchEvent(new Event("input", { bubbles: true }));
    }
    field.focus();
  });
  return el("div", { className: "with-tree" }, field, button);
}

/** For larger dialogs built elsewhere (options.js): show / close with the same bookkeeping. */
export const openModal = mount;
export const closeModal = unmount;

/**
 * Shows a modal question.
 * - title, message (text or a node), detail (list of lines shown in a scroll box)
 * - input: default text for a one-line field; select: [start, end] of the text to pre-select;
 *   pickFolder: adds the "Tree…" button (withTree) to it
 * - buttons: [{ label, value, kind: "primary" | "danger", withInput, key }]
 *   withInput: the button resolves with { value, input } (its value and the field's text);
 *   key: a key that also clicks it (e.g. "F2", shown in its label by the caller).
 * Resolves with the clicked button's value (the field's text for the primary button when there
 * is a field), or null for Escape.
 * Focus starts in the field, else on the primary button, else on the last button, so Enter
 * never confirms a dangerous action by accident.
 */
export function ask({ title, message, detail, input, select, pickFolder, buttons, wide = false }) {
  buttons ??= [{ label: "OK", value: true, kind: "primary" }];
  return new Promise((resolve) => {
    const dlg = el("dialog", { className: "modal" + (wide ? " wide" : "") });
    const form = el("form", { method: "dialog" });
    let field = null;

    const finish = (value) => {
      unmount(dlg);
      resolve(value);
    };

    form.append(el("h2", { textContent: title }));
    if (message) form.append(typeof message === "string" ? el("p", { textContent: message }) : message);
    if (input != null) {
      field = el("input", { type: "text", value: input, spellcheck: false, autocomplete: "off" });
      form.append(withTree(field, pickFolder));
    }
    if (detail?.length) {
      form.append(el("ul", { className: "detail" }, ...detail.map((line) => el("li", { textContent: line }))));
    }

    const row = el("div", { className: "buttons" });
    const nodes = buttons.map((b) => {
      const btn = el("button", { type: "button", textContent: b.label, className: b.kind ?? "" });
      btn.addEventListener("click", () => finish(
        b.withInput ? { value: b.value, input: field?.value ?? "" } : b.kind === "primary" && field ? field.value : b.value));
      row.append(btn);
      return btn;
    });
    form.append(row);

    // Enter in the field (or on a focused button) submits the form; treat that as the primary button.
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      const primary = buttons.find((b) => b.kind === "primary");
      if (field && primary) finish(field.value);
    });
    dlg.addEventListener("cancel", (e) => {
      e.preventDefault();
      finish(null);
    });
    dlg.addEventListener("keydown", (e) => {
      const i = buttons.findIndex((b) => b.key && b.key === e.key && !e.ctrlKey && !e.altKey && !e.shiftKey);
      if (i < 0) return;
      e.preventDefault();
      nodes[i].click();
    });

    dlg.append(form);
    mount(dlg);
    if (field) {
      field.focus();
      const [start, end] = select ?? [0, field.value.length];
      field.setSelectionRange(start, end);
    } else {
      const primary = buttons.findIndex((b) => b.kind === "primary");
      nodes[primary >= 0 ? primary : nodes.length - 1]?.focus();
    }
  });
}

/**
 * Progress for a running operation. It appears only if the work takes longer than a moment,
 * so quick operations don't flash a dialog. Returns { update(text), close() }.
 */
export function progress(title, onCancel) {
  const text = el("p", { className: "progress-text", textContent: "Starting…" });
  const cancel = el("button", { type: "button", textContent: "Cancel" });
  const dlg = el(
    "dialog",
    { className: "modal" },
    el("h2", { textContent: title }),
    el("div", { className: "bar" }, el("span")),
    text,
    el("div", { className: "buttons" }, cancel),
  );
  let shown = false;
  let closed = false;
  cancel.addEventListener("click", () => {
    cancel.disabled = true;
    text.textContent = "Cancelling after the current file…";
    onCancel();
  });
  dlg.addEventListener("cancel", (e) => {
    e.preventDefault();
    cancel.click();
  });
  let timer = 0;
  const show = () => {
    if (closed) return;
    // A question (e.g. "file already exists") is up: don't cover it, try again shortly.
    if (openCount > 0) {
      timer = setTimeout(show, 300);
      return;
    }
    shown = true;
    mount(dlg);
    cancel.focus();
  };
  timer = setTimeout(show, 400);

  return {
    update(message) {
      if (!cancel.disabled) text.textContent = message;
    },
    close() {
      closed = true;
      clearTimeout(timer);
      if (shown) unmount(dlg);
    },
  };
}
