// Menu bar with dropdowns, driven by a plain data description.
//
// menus: [{ label, mnemonic, right?: true, items: array or () => array (built each time it opens) }]
// item:  "-" (separator) or { label, key?, run?, enabled?: bool | () => bool, checked?: () => bool, sub?: true,
//        mnemonic?, items?: array or () => array (a submenu) }
// Items without `run` (or with enabled false) are shown greyed out: planned, not built yet.
//
// Keyboard, as in Windows menu bars: F10 or a tap on Alt highlights the bar without opening a menu
// (Left/Right move, a letter or Down opens). Alt+letter opens a menu directly, also while another
// is open. In an open menu, an item's underlined letter runs it; when several items share the
// letter, pressing it again moves between them and Enter runs the highlighted one. A submenu opens
// under the mouse, or with Right or Enter; Left or Escape goes back to the menu it hangs from.

import { menuText, t } from "./i18n.js";

const isEnabled = (item) => (item.run || item.items) && (typeof item.enabled === "function" ? item.enabled() : item.enabled !== false);

/** Index of an item's access letter in its label: the given mnemonic, else the first letter or digit. */
function accessIndex(item, label, at) {
  if (at >= 0) return at; // the translation says which
  if (item.mnemonic) {
    const at = label.toLowerCase().indexOf(item.mnemonic.toLowerCase());
    if (at !== -1) return at;
  }
  return label.search(/[a-z0-9]/i);
}

/** `text` with the character at `at` underlined (no underline when `at` is -1). */
function underlined(text, at) {
  if (at < 0) return [text];
  return [text.slice(0, at), Object.assign(document.createElement("u"), { textContent: text[at] }), text.slice(at + 1)];
}

export function createMenuBar(nav, menus, { onClose, onOpen }) {
  const ends = new AbortController(); // ends the listeners on the page (destroy)
  let openIndex = -1;
  let barFocus = -1; // title highlighted from the keyboard while no menu is open
  // The open menu and the submenus hanging from it, outermost first: { pop, nodes, hot }.
  let levels = [];

  nav.replaceChildren();
  nav.setAttribute("role", "menubar");
  const titles = menus.map((menu, i) => {
    if (menu.right) nav.append(Object.assign(document.createElement("span"), { className: "spacer" }));
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "menu-title";
    btn.tabIndex = -1;
    btn.setAttribute("role", "menuitem");
    btn.setAttribute("aria-haspopup", "true");
    // Underline the mnemonic letter (Alt+letter opens the menu).
    const { text, at } = menuText(menu.label);
    const letter = at < 0 ? text.toLowerCase().indexOf(menu.mnemonic.toLowerCase()) : at;
    menu.letter = (text[letter] ?? menu.mnemonic).toLowerCase();
    btn.append(...underlined(text, letter));
    btn.addEventListener("click", () => (openIndex === i ? close() : open(i)));
    btn.addEventListener("mouseenter", () => {
      if (openIndex !== -1 && openIndex !== i) open(i);
    });
    nav.append(btn);
    return btn;
  });

  function open(i, fromKeyboard = false) {
    removePopup();
    openIndex = i;
    barFocus = -1;
    onOpen?.();
    const menu = menus[i];
    titles[i].classList.add("open");
    titles[i].setAttribute("aria-expanded", "true");

    const pop = addLevel(typeof menu.items === "function" ? menu.items() : menu.items);
    // Under its title; the right-aligned Help menu lines up with its right edge.
    const t = titles[i];
    if (menu.right) {
      pop.style.right = `${nav.clientWidth - t.offsetLeft - t.offsetWidth}px`;
    } else {
      pop.style.left = `${t.offsetLeft}px`;
    }
    if (fromKeyboard) move(1);
  }

  /** Builds the popup for `items` as the innermost level and returns its element. */
  function addLevel(items) {
    const depth = levels.length;
    const level = { pop: document.createElement("div"), nodes: [], hot: -1 };
    level.pop.className = "menu-pop";
    level.pop.setAttribute("role", "menu");
    for (const item of items) {
      if (item === "-") {
        level.pop.append(Object.assign(document.createElement("div"), { className: "sep", role: "separator" }));
        continue;
      }
      const row = document.createElement("div");
      const enabled = !!isEnabled(item);
      row.className = "menu-item" + (enabled ? "" : " disabled");
      row.setAttribute("role", "menuitem");
      if (!enabled) {
        row.setAttribute("aria-disabled", "true");
        row.title = t(item.title ?? "Not available yet");
      }
      if (item.items) row.setAttribute("aria-haspopup", "true");
      const checked = item.checked?.() ?? false;
      row.append(
        span("check", checked ? "✓" : ""),
        span("label", ""), // filled below, with the access letter underlined
        span("key", item.items ? `${item.key ?? ""} ▸`.trim() : item.sub ? "▸" : item.key ?? ""),
      );
      const own = menuText(item.label);
      const at = accessIndex(item, own.text, own.at);
      row.querySelector(".label").append(...underlined(own.text, at));
      const index = level.nodes.length;
      row.addEventListener("mouseenter", () => {
        if (levels[depth] === level && level.hot === index && levels.length > depth + 1) return; // its submenu is open
        setHighlight(index, depth);
        if (item.items && enabled) openSub();
      });
      row.addEventListener("click", () => {
        if (!item.items) return activate(index, depth);
        if (levels.length === depth + 1) {
          setHighlight(index, depth);
          openSub();
        }
      });
      level.nodes.push({ row, item, enabled, letter: at < 0 ? "" : own.text[at].toLowerCase() });
      level.pop.append(row);
    }
    levels.push(level);
    nav.append(level.pop);
    return level.pop;
  }

  /** Opens the highlighted item's submenu beside it (on its left when the right has no room). */
  function openSub(fromKeyboard = false) {
    const level = levels.at(-1);
    const entry = level?.nodes[level.hot];
    if (!entry?.enabled || !entry.item.items) return false;
    const items = typeof entry.item.items === "function" ? entry.item.items() : entry.item.items;
    entry.row.setAttribute("aria-expanded", "true");
    const pop = addLevel(items);
    const r = entry.row.getBoundingClientRect();
    const bar = nav.getBoundingClientRect();
    const left = r.right + pop.offsetWidth <= window.innerWidth ? r.right - 3 : Math.max(0, r.left - pop.offsetWidth + 3);
    const top = Math.max(0, Math.min(r.top - 3, window.innerHeight - pop.offsetHeight - 4));
    pop.style.left = `${left - bar.left}px`;
    pop.style.top = `${top - bar.top}px`;
    if (fromKeyboard) move(1);
    return true;
  }

  /** Closes the levels from `depth` on. */
  function closeFrom(depth) {
    for (const level of levels.splice(depth)) level.pop.remove();
    const last = levels.at(-1);
    last?.nodes[last.hot]?.row.removeAttribute("aria-expanded");
  }

  function span(cls, text) {
    return Object.assign(document.createElement("span"), { className: cls, textContent: text });
  }

  function setHighlight(index, depth = levels.length - 1) {
    closeFrom(depth + 1);
    const level = levels[depth];
    level.nodes[level.hot]?.row.classList.remove("hot");
    level.hot = index;
    level.nodes[index]?.row.classList.add("hot");
    level.nodes[index]?.row.scrollIntoView({ block: "nearest" });
  }

  /** Moves the highlight to the next enabled item in `dir` (wrapping), from `from`. */
  function move(dir, from = levels.at(-1).hot) {
    const { nodes } = levels.at(-1);
    const n = nodes.length;
    for (let step = 1; step <= n; step++) {
      const i = (((from + dir * step) % n) + n) % n;
      if (nodes[i].enabled) return setHighlight(i);
    }
  }

  /** A letter typed in an open menu: run the only enabled item with that access letter, or move to the next one. */
  function accessKey(letter) {
    const { nodes, hot } = levels.at(-1);
    const matches = nodes.map((n, i) => (n.enabled && n.letter === letter ? i : -1)).filter((i) => i !== -1);
    if (matches.length === 1) {
      setHighlight(matches[0]);
      return activate(matches[0]);
    }
    if (matches.length > 1) setHighlight(matches.find((i) => i > hot) ?? matches[0]);
  }

  function activate(index, depth = levels.length - 1) {
    const entry = levels[depth]?.nodes[index];
    if (!entry?.enabled) return;
    if (entry.item.items) return openSub(true);
    close();
    entry.item.run();
  }

  function removePopup() {
    closeFrom(0);
    titles.forEach((t) => {
      t.classList.remove("open", "bar-focus");
      t.removeAttribute("aria-expanded");
    });
  }

  /** Highlights menu title `i` without opening it (F10, Alt tap). */
  function focusBar(i) {
    removePopup();
    openIndex = -1;
    barFocus = i;
    titles[i].classList.add("bar-focus");
  }

  function close() {
    if (openIndex === -1 && barFocus === -1) return;
    removePopup();
    openIndex = -1;
    barFocus = -1;
    onClose();
  }

  const mnemonicIndex = (letter) => menus.findIndex((m) => m.letter === letter.toLowerCase());
  const isLetter = (e) => /^[a-z0-9]$/i.test(e.key) && !e.ctrlKey && !e.metaKey;

  // While a menu is open it owns the keyboard (Alt is left alone so tapping it closes the menu).
  document.addEventListener(
    "keydown",
    (e) => {
      if ((openIndex === -1 && barFocus === -1) || e.key === "Alt") return;
      if (e.altKey && e.key === "F4") return; // let the window close
      e.preventDefault();
      e.stopPropagation();
      const n = menus.length;
      if (barFocus !== -1) {
        switch (e.key) {
          case "Escape": case "F10": return close();
          case "ArrowRight": return focusBar((barFocus + 1) % n);
          case "ArrowLeft": return focusBar((barFocus - 1 + n) % n);
          case "ArrowDown": case "ArrowUp": case "Enter": case " ": return open(barFocus, true);
        }
        if (isLetter(e) && mnemonicIndex(e.key) !== -1) open(mnemonicIndex(e.key), true);
        return;
      }
      if (isLetter(e)) {
        // Alt+letter switches to another menu; a plain letter picks an item in this one.
        if (e.altKey) {
          if (mnemonicIndex(e.key) !== -1) open(mnemonicIndex(e.key), true);
          return;
        }
        return accessKey(e.key.toLowerCase());
      }
      switch (e.key) {
        case "F10": return close();
        case "Escape": return levels.length > 1 ? closeFrom(levels.length - 1) : close();
        case "ArrowDown": return move(1);
        case "ArrowUp": return move(-1);
        case "ArrowRight": return openSub(true) || open((openIndex + 1) % n, true);
        case "ArrowLeft": return levels.length > 1 ? closeFrom(levels.length - 1) : open((openIndex - 1 + n) % n, true);
        case "Home": return move(1, -1);
        case "End": return move(-1, 0);
        case "Enter":
        case " ": return activate(levels.at(-1).hot);
      }
    },
    { capture: true, signal: ends.signal },
  );
  document.addEventListener("mousedown", (e) => {
    if ((openIndex !== -1 || barFocus !== -1) && !nav.contains(e.target)) close();
  }, { signal: ends.signal });
  window.addEventListener("blur", close, { signal: ends.signal });

  return {
    open,
    close,
    focusBar,
    destroy: () => ends.abort(),
    isOpen: () => openIndex !== -1 || barFocus !== -1,
    /** Opens the menu whose mnemonic is `letter`; returns false if there is none. */
    openByMnemonic(letter) {
      const i = mnemonicIndex(letter);
      if (i === -1) return false;
      open(i, true);
      return true;
    },
  };
}
