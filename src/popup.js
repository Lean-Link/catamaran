// Drop-down lists anchored to a button: the directory hotlist (*) and the folder history (▾).
// While one is open it owns the keyboard: Up/Down, Home/End, Enter, Escape; Right and Left
// open and close a submenu, and an item's access key picks it.

let current = null;

export const popupOpen = () => current !== null;

/**
 * Shows a list under `anchor`, right-aligned to it (align "left": left edges lined up).
 * items: "-" (separator) or { label, detail?, run, disabled?, mark?, mnemonic?, items? }
 * - mark: a sign before the label (a check mark, or the access key when it isn't in the label)
 * - mnemonic: the access key; underlined in the label when it is a letter of it
 * - items: a submenu (then `run` is not used); an empty one shows "(empty)"
 */
export function showPopup(anchor, items, align = "right") {
  closePopup();
  const host = anchor.closest?.("dialog[open]") ?? document.body; // (over a dialog only from inside it)
  const levels = []; // { box, rows: [{ row, item }], hot }

  function addLevel(list) {
    const depth = levels.length;
    const box = document.createElement("div");
    box.className = "menu-pop popup";
    box.setAttribute("role", "menu");
    const level = { box, rows: [], hot: -1 };
    for (const item of list.length ? list : [{ label: "(empty)", disabled: true }]) {
      if (item === "-") {
        box.append(Object.assign(document.createElement("div"), { className: "sep", role: "separator" }));
        continue;
      }
      const row = document.createElement("div");
      row.className = "menu-item" + (item.disabled ? " disabled" : "");
      row.setAttribute("role", "menuitem");
      if (item.items) row.setAttribute("aria-haspopup", "true");
      row.title = item.detail ?? item.label;
      const label = span("label", "");
      const at = item.mnemonic ? item.label.toLowerCase().indexOf(item.mnemonic.toLowerCase()) : -1;
      if (at < 0) label.textContent = item.label;
      else label.append(item.label.slice(0, at), Object.assign(document.createElement("u"), { textContent: item.label[at] }), item.label.slice(at + 1));
      row.append(span("check", item.mark ?? ""), label, span("key", item.items ? "▸" : item.detail ?? ""));
      const index = level.rows.length;
      row.addEventListener("mouseenter", () => {
        if (level.hot === index && levels.length > depth + 1) return; // its submenu is open
        closeFrom(depth + 1);
        highlight(index);
        if (item.items && !item.disabled) openSub();
      });
      row.addEventListener("click", () => pick(index, depth));
      level.rows.push({ row, item });
      box.append(row);
    }
    levels.push(level);
    host.append(box);
    return level;
  }

  /** Closes the submenus from `depth` on. */
  function closeFrom(depth) {
    for (const level of levels.splice(depth)) level.box.remove();
    const last = levels.at(-1);
    last?.rows[last.hot]?.row.removeAttribute("aria-expanded");
  }

  /** Opens the highlighted item's submenu beside it (on its left when the right has no room). */
  function openSub(fromKeyboard = false) {
    const level = levels.at(-1);
    const entry = level.rows[level.hot];
    if (!entry?.item.items || entry.item.disabled) return false;
    entry.row.setAttribute("aria-expanded", "true");
    const { box } = addLevel(entry.item.items);
    const r = entry.row.getBoundingClientRect();
    const left = r.right + box.offsetWidth <= window.innerWidth - 8 ? r.right - 3 : Math.max(8, r.left - box.offsetWidth + 3);
    box.style.left = `${left}px`;
    box.style.top = `${Math.max(8, Math.min(r.top - 3, window.innerHeight - box.offsetHeight - 8))}px`;
    if (fromKeyboard) move(1);
    return true;
  }

  /** Highlights row `i` of the innermost level. */
  function highlight(i) {
    const level = levels.at(-1);
    level.rows[level.hot]?.row.classList.remove("hot");
    level.hot = i;
    level.rows[i]?.row.classList.add("hot");
    level.rows[i]?.row.scrollIntoView({ block: "nearest" });
  }
  function move(dir) {
    const { rows, hot } = levels.at(-1);
    for (let step = 1; step <= rows.length; step++) {
      const i = (((hot + dir * step) % rows.length) + rows.length) % rows.length;
      if (!rows[i].item.disabled) return highlight(i);
    }
  }
  function pick(i, depth = levels.length - 1) {
    const entry = levels[depth]?.rows[i];
    if (!entry || entry.item.disabled) return;
    if (entry.item.items) {
      closeFrom(depth + 1);
      highlight(i);
      return void openSub(true);
    }
    closePopup();
    entry.item.run();
  }
  /** The access key: picks the one item that has it, or moves on among several. */
  function access(key) {
    const { rows, hot } = levels.at(-1);
    const hits = rows.map((r, i) => i).filter((i) => !rows[i].item.disabled && rows[i].item.mnemonic?.toLowerCase() === key.toLowerCase());
    if (hits.length === 1) pick(hits[0]);
    else if (hits.length) highlight(hits.find((i) => i > hot) ?? hits[0]);
  }
  function onKey(e) {
    if (e.key === "Alt") return;
    e.preventDefault();
    e.stopPropagation();
    switch (e.key) {
      case "Escape": return levels.length > 1 ? closeFrom(levels.length - 1) : closePopup();
      case "ArrowDown": return move(1);
      case "ArrowUp": return move(-1);
      case "Home": levels.at(-1).hot = -1; return move(1);
      case "End": levels.at(-1).hot = 0; return move(-1);
      case "ArrowRight": return void openSub(true);
      case "ArrowLeft": return levels.length > 1 ? closeFrom(levels.length - 1) : undefined;
      case "Enter":
      case " ": return pick(levels.at(-1).hot);
      default: if (e.key.length === 1 && !e.ctrlKey && !e.altKey && !e.metaKey) access(e.key);
    }
  }
  function onDown(e) {
    if (!levels.some((level) => level.box.contains(e.target))) closePopup();
  }

  // Below the button, right edges lined up, kept inside the window.
  const { box } = addLevel(items);
  const r = anchor.getBoundingClientRect();
  const left = Math.min(Math.max(8, align === "left" ? r.left : r.right - box.offsetWidth), window.innerWidth - box.offsetWidth - 8);
  box.style.left = `${left}px`;
  box.style.top = `${Math.min(r.bottom + 2, window.innerHeight - box.offsetHeight - 8)}px`;

  document.addEventListener("keydown", onKey, true);
  document.addEventListener("mousedown", onDown, true);
  current = {
    close() {
      document.removeEventListener("keydown", onKey, true);
      document.removeEventListener("mousedown", onDown, true);
      closeFrom(0);
    },
  };
  move(1);
}

export function closePopup() {
  current?.close();
  current = null;
}

function span(cls, text) {
  return Object.assign(document.createElement("span"), { className: cls, textContent: text });
}
