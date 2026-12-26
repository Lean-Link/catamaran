// Drop-down lists anchored to a button: the folder history (*) and the hotlist (▾).
// While one is open it owns the keyboard: Up/Down, Home/End, Enter, Escape.

let current = null;

export const popupOpen = () => current !== null;

/**
 * Shows a list under `anchor`, right-aligned to it (align "left": left edges lined up).
 * items: "-" (separator) or { label, detail?, run, disabled? }
 */
export function showPopup(anchor, items, align = "right") {
  closePopup();
  const box = document.createElement("div");
  box.className = "menu-pop popup";
  box.setAttribute("role", "menu");

  const rows = [];
  for (const item of items) {
    if (item === "-") {
      box.append(Object.assign(document.createElement("div"), { className: "sep", role: "separator" }));
      continue;
    }
    const row = document.createElement("div");
    row.className = "menu-item" + (item.disabled ? " disabled" : "");
    row.setAttribute("role", "menuitem");
    row.title = item.detail ?? item.label;
    row.append(span("check", ""), span("label", item.label), span("key", item.detail ?? ""));
    const index = rows.length;
    row.addEventListener("mouseenter", () => highlight(index));
    row.addEventListener("click", () => pick(index));
    rows.push({ row, item });
    box.append(row);
  }
  (anchor.closest?.("dialog[open]") ?? document.body).append(box); // (over a dialog only from inside it)

  // Below the button, right edges lined up, kept inside the window.
  const r = anchor.getBoundingClientRect();
  const left = Math.min(Math.max(8, align === "left" ? r.left : r.right - box.offsetWidth), window.innerWidth - box.offsetWidth - 8);
  box.style.left = `${left}px`;
  box.style.top = `${Math.min(r.bottom + 2, window.innerHeight - box.offsetHeight - 8)}px`;

  let hot = -1;
  function highlight(i) {
    rows[hot]?.row.classList.remove("hot");
    hot = i;
    rows[hot]?.row.classList.add("hot");
    rows[hot]?.row.scrollIntoView({ block: "nearest" });
  }
  function move(dir) {
    for (let step = 1; step <= rows.length; step++) {
      const i = (((hot + dir * step) % rows.length) + rows.length) % rows.length;
      if (!rows[i].item.disabled) return highlight(i);
    }
  }
  function pick(i) {
    const entry = rows[i];
    if (!entry || entry.item.disabled) return;
    closePopup();
    entry.item.run();
  }
  function onKey(e) {
    if (e.key === "Alt") return;
    e.preventDefault();
    e.stopPropagation();
    switch (e.key) {
      case "Escape": return closePopup();
      case "ArrowDown": return move(1);
      case "ArrowUp": return move(-1);
      case "Home": hot = -1; return move(1);
      case "End": hot = 0; return move(-1);
      case "Enter":
      case " ": return pick(hot);
    }
  }
  function onDown(e) {
    if (!box.contains(e.target)) closePopup();
  }

  document.addEventListener("keydown", onKey, true);
  document.addEventListener("mousedown", onDown, true);
  current = {
    close() {
      document.removeEventListener("keydown", onKey, true);
      document.removeEventListener("mousedown", onDown, true);
      box.remove();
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
