// The command palette (Ctrl+Shift+P): one box that finds commands, Options rows, hotlist folders
// and recent folders as you type. Up/Down move, Enter runs, Esc closes; closing gives the keys
// back to the file list (dialog.js). The list and the matching are in palette-match.js.

import { el, openModal, closeModal } from "./dialog.js";
import { rankEntries } from "./palette-match.js";

const SHOWN = 100; // rows drawn at most; typing narrows the list
const PAGE = 8; // rows PgUp / PgDn move

/** The label with the matched letters in <b>. */
function marked(label, positions) {
  if (!positions.length) return [label];
  const parts = [];
  let from = 0;
  let i = 0;
  while (i < positions.length) {
    let end = i;
    while (end + 1 < positions.length && positions[end + 1] === positions[end] + 1) end++;
    if (positions[i] > from) parts.push(label.slice(from, positions[i]));
    parts.push(el("b", { textContent: label.slice(positions[i], positions[end] + 1) }));
    from = positions[end] + 1;
    i = end + 1;
  }
  if (from < label.length) parts.push(label.slice(from));
  return parts;
}

/**
 * Opens the palette.
 * entries: from buildEntries (palette-match.js); recent: entry ids used lately, newest first
 * (shown first while the box is empty); onPick(entry): called after the box has closed, for
 * every kind but "planned" (those are listed, greyed, and do nothing).
 */
export function openPalette({ entries, recent = [], onPick }) {
  const input = el("input", { type: "text", spellcheck: false, autocomplete: "off", placeholder: "Find a command, an option or a folder" });
  const list = el("div", { className: "pal-list", id: "pal-list" });
  const count = el("span", { className: "pal-count" });
  const dlg = el("dialog", { className: "modal palette" },
    input, list,
    el("div", { className: "pal-foot" }, el("span", { textContent: "↑↓ move   Enter run   Esc close" }), count));
  dlg.setAttribute("aria-label", "Command palette");
  input.setAttribute("role", "combobox");
  input.setAttribute("aria-label", "Find a command, an option or a folder");
  input.setAttribute("aria-expanded", "true");
  input.setAttribute("aria-controls", list.id);
  input.setAttribute("aria-autocomplete", "list");
  list.setAttribute("role", "listbox");

  let rows = []; // [{ entry, node }]
  let hot = -1;

  function highlight(i) {
    rows[hot]?.node.setAttribute("aria-selected", "false");
    hot = rows.length ? Math.min(Math.max(i, 0), rows.length - 1) : -1;
    const node = rows[hot]?.node;
    node?.setAttribute("aria-selected", "true");
    node?.scrollIntoView({ block: "nearest" });
    if (node) input.setAttribute("aria-activedescendant", node.id);
    else input.removeAttribute("aria-activedescendant");
  }

  function fill() {
    const hits = rankEntries(input.value, entries, { recent, limit: SHOWN });
    const recentIds = input.value.trim() ? null : new Set(recent);
    rows = hits.map(({ entry, positions }, i) => {
      const node = el("div", { className: `pal-row pal-${entry.kind}`, id: `pal-row-${i}` },
        el("span", { className: "pal-kind", textContent: recentIds?.has(entry.id) ? "Recent" : entry.kindLabel }),
        el("span", { className: "pal-label" }, ...marked(entry.label, positions)),
        el("span", { className: "pal-detail", textContent: entry.detail ?? "" }));
      node.setAttribute("role", "option");
      node.setAttribute("aria-selected", "false");
      node.title = entry.kind === "planned" ? `${entry.label}: planned, not available yet` : [entry.label, entry.detail].filter(Boolean).join("\n");
      if (entry.kind === "planned") node.setAttribute("aria-disabled", "true");
      node.addEventListener("click", () => {
        highlight(i);
        pick();
      });
      return { entry, node };
    });
    list.replaceChildren(...rows.map((r) => r.node));
    if (!rows.length) list.append(el("div", { className: "pal-none", textContent: "Nothing found" }));
    count.textContent = rows.length === SHOWN ? `first ${SHOWN}` : rows.length === 1 ? "1 result" : `${rows.length} results`;
    list.scrollTop = 0;
    hot = -1;
    highlight(0);
  }

  const close = () => closeModal(dlg);
  function pick() {
    const entry = rows[hot]?.entry;
    if (!entry || entry.kind === "planned") return input.focus(); // planned: listed, does nothing
    close();
    onPick(entry);
  }

  input.addEventListener("input", fill);
  dlg.addEventListener("cancel", (e) => {
    e.preventDefault();
    close();
  });
  dlg.addEventListener("keydown", (e) => {
    const mods = e.ctrlKey || e.altKey || e.metaKey;
    const move = mods || e.shiftKey ? undefined : { ArrowDown: 1, ArrowUp: -1, PageDown: PAGE, PageUp: -PAGE }[e.key];
    if (move !== undefined) {
      e.preventDefault();
      // Up on the first row goes to the last, Down on the last to the first.
      const to = hot + move;
      highlight(Math.abs(move) === 1 && rows.length ? (to + rows.length) % rows.length : to);
    } else if (e.ctrlKey && !e.altKey && !e.shiftKey && (e.key === "Home" || e.key === "End")) {
      e.preventDefault();
      highlight(e.key === "Home" ? 0 : rows.length - 1);
    } else if (e.key === "Enter" && !mods) {
      // The box closes before this key is over: it must not reach the file list as well.
      e.preventDefault();
      e.stopPropagation();
      pick();
    } else if (e.key === "Tab") {
      e.preventDefault(); // the keys stay in the box
    } else if (e.ctrlKey && e.shiftKey && !e.altKey && e.key.toLowerCase() === "p") {
      e.preventDefault(); // the palette's own key closes it again (and must not open it once more)
      e.stopPropagation();
      close();
    } else if (/^F\d+$/.test(e.key)) {
      e.preventDefault(); // F-keys must not reach the webview
    }
  });
  // A click beside the box closes it; one inside keeps the keys in the field.
  dlg.addEventListener("mousedown", (e) => {
    if (e.target === dlg) {
      const r = dlg.getBoundingClientRect();
      if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom) close();
    } else if (e.target !== input) {
      e.preventDefault();
    }
  });

  fill();
  openModal(dlg);
  input.focus();
}
