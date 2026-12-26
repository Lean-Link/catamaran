// Folder tree: Commands > CD Tree (Alt+F10) as a dialog, Show > Tree (Ctrl+F8) inside a panel and
// Show > Separate Tree (Ctrl+Shift+F8) beside the panels. Folders are read as they are opened
// (list_dir, folders only), starting from the drive root with the path to the current folder
// already open. Only the rows in sight are in the page, so a folder of thousands opens at once.
//
// Keys: Up/Down, PgUp/PgDn, Home/End move; Right opens a folder (or goes to its first
// subfolder); Left closes it (or goes to the parent); Enter picks; letters jump to the next
// visible folder starting with what was typed.

import { el } from "./dialog.js";

/** Rows drawn above and below the ones in sight. */
const OVERSCAN = 20;
const INDENT = 16;
let treeIds = 0;

/** The nodes in view, in order: a node, then what it holds when it is open. */
export function visibleRows(root) {
  const rows = [];
  const stack = [root]; // no recursion: a tree can be deep and wide
  while (stack.length) {
    const n = stack.pop();
    rows.push(n);
    if (n.open && n.kids) for (let i = n.kids.length - 1; i >= 0; i--) stack.push(n.kids[i]);
  }
  return rows;
}

// A folder as a key: Windows paths in lower case; Unix paths as written (the root is the empty text).
const unix = (path) => path.startsWith("/");
const bare = (path) => (unix(path) ? path.replace(/\/+$/, "") : path.toLowerCase().replace(/\\+$/, ""));
/** `path` lies below the folder `above` (both as `bare` gives them). */
const below = (path, above, sep) => path.startsWith(above + sep);

/**
 * Child nodes of `node` for a folder listing. Nodes that were there keep what is open below them.
 * The result is `node.kids` itself when the same folders are there.
 */
export function kidsFrom(node, entries, hidden) {
  const had = new Map((node.kids ?? []).map((k) => [k.name, k]));
  const mark = unix(node.path) ? "/" : "\\";
  const sep = node.path.endsWith(mark) ? "" : mark;
  const kids = entries.filter((e) => e.isDir && (hidden || (!e.hidden && !e.system)))
    .map((e) => had.get(e.name) ?? { path: node.path + sep + e.name, name: e.name, depth: node.depth + 1, open: false, kids: null, link: e.kind === "link" });
  return node.kids && kids.length === node.kids.length && kids.every((k, i) => k === node.kids[i]) ? node.kids : kids;
}

/**
 * Builds a tree.
 * - call: the command bridge; root: drive root (`C:\`); current: folder to open down to
 * - showHidden(): whether hidden and system folders are listed
 * - onPick(path): Enter or double-click; onMove(path): the user moved the cursor to another folder
 * - onFocus(): the user clicked into the tree; onEscape(): Esc was pressed in it
 * Returns { el, ready (Promise), focus(), path(), reveal(path), learn(path, entries), hasFocus(), destroy() }.
 */
export function createTree({ call, root, current, showHidden = () => false, onPick, onMove, onFocus, onEscape }) {
  const id = `tree${++treeIds}`;
  const body = el("div", { className: "vbody", role: "presentation" });
  const box = el("div", { className: "tree", tabIndex: 0, role: "tree" }, body);
  box.setAttribute("aria-label", "Folders");
  const rootNode = { path: root, name: unix(root) ? root : root.replace(/\\$/, ""), depth: 0, open: false, kids: null };
  const SEP = unix(root) ? "/" : "\\";
  let rows = [rootNode]; // visible nodes in order
  let drawn = new Map(); // index -> row element
  let cursor = 0;
  let rowH = 17;
  let typed = "";
  let typedTimer = 0;
  let seek = 0; // the newest reveal() wins

  async function children(node) {
    if (node.kids) return node.kids;
    try {
      const listing = await call("list_dir", { path: node.path, sort: { by: "name", desc: false, dirsByName: true } });
      node.kids = kidsFrom(node, listing.entries, showHidden());
    } catch {
      node.kids = []; // unreadable (access denied…): shown as empty
    }
    return node.kids;
  }

  function makeRow(n, i) {
    const twisty = n.kids && !n.kids.length ? "" : n.open ? "▾" : "▸";
    const row = el("div", { className: "tree-row" + (i === cursor ? " cursor" : "") + (n.link ? " link" : ""), title: n.path, id: `${id}-${i}` },
      el("span", { className: "twisty", textContent: twisty }),
      el("span", { className: "fi folder" }),
      el("span", { className: "tree-name", textContent: n.name }));
    row.dataset.i = i;
    row.style.paddingLeft = `${4 + n.depth * INDENT}px`;
    row.style.top = `${i * rowH}px`;
    row.setAttribute("role", "treeitem");
    row.setAttribute("aria-level", String(n.depth + 1));
    row.setAttribute("aria-selected", String(i === cursor));
    if (!n.kids || n.kids.length) row.setAttribute("aria-expanded", String(n.open));
    return row;
  }

  /** Puts the rows in sight into the page and drops the others. */
  function drawSight() {
    const first = Math.max(0, Math.floor(box.scrollTop / rowH) - OVERSCAN);
    const last = Math.min(rows.length, Math.ceil((box.scrollTop + box.clientHeight) / rowH) + OVERSCAN);
    for (const [i, row] of drawn) {
      if (i < first || i >= last) {
        row.remove();
        drawn.delete(i);
      }
    }
    const frag = document.createDocumentFragment();
    for (let i = first; i < last; i++) {
      if (drawn.has(i)) continue;
      const row = makeRow(rows[i], i);
      drawn.set(i, row);
      frag.append(row);
    }
    body.append(frag);
  }

  /** After folders were opened, closed or read: all rows anew, the cursor on `node`. */
  function redraw(node = rows[cursor]) {
    rows = visibleRows(rootNode);
    let at = rows.indexOf(node);
    // Its folder was closed or is gone: the nearest one above it that still shows.
    if (at === -1) at = Math.max(0, rows.findLastIndex((r) => below(bare(node.path), bare(r.path), SEP)));
    cursor = at;
    rowH = parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--row-h")) || 17;
    body.style.height = `${rows.length * rowH}px`;
    for (const row of drawn.values()) row.remove();
    drawn = new Map();
    drawSight();
  }

  function showCursor() {
    const top = cursor * rowH, bottom = top + rowH;
    if (top < box.scrollTop) box.scrollTop = top;
    else if (bottom > box.scrollTop + box.clientHeight) box.scrollTop = bottom - box.clientHeight;
    drawSight();
    box.setAttribute("aria-activedescendant", `${id}-${cursor}`);
  }

  function setCursor(i) {
    const mark = (on) => {
      const row = drawn.get(cursor);
      row?.classList.toggle("cursor", on);
      row?.setAttribute("aria-selected", String(on));
    };
    mark(false);
    cursor = Math.min(Math.max(i, 0), rows.length - 1);
    showCursor();
    mark(true);
  }

  /** The user moves the cursor. */
  function move(i) {
    const before = rows[cursor];
    seek++;
    setCursor(i);
    if (rows[cursor] !== before) onMove?.(rows[cursor].path);
  }

  async function toggle(n, open = !n.open) {
    if (open) await children(n);
    n.open = open && n.kids.length > 0;
    const before = rows[cursor];
    redraw();
    showCursor();
    if (rows[cursor] !== before) onMove?.(rows[cursor].path);
  }

  /** Opens the folders down to `path` and puts the cursor on it (or as near as they exist). */
  async function reveal(path) {
    const mine = ++seek;
    const lower = bare(path);
    let node = rootNode;
    while (bare(node.path) !== lower) {
      const kids = await children(node);
      if (mine !== seek) return;
      const next = kids.find((k) => lower === bare(k.path) || below(lower, bare(k.path), SEP));
      if (!next) break;
      node.open = true;
      node = next;
    }
    redraw(node);
    showCursor();
  }

  /** A folder was listed elsewhere (a panel): its subfolders here follow, without reading it again. */
  function learn(path, entries) {
    const lower = bare(path);
    let node = rootNode;
    while (node && bare(node.path) !== lower) node = node.kids?.find((k) => lower === bare(k.path) || below(lower, bare(k.path), SEP));
    if (!node) return;
    const kids = kidsFrom(node, entries, showHidden());
    if (kids === node.kids) return;
    node.kids = kids;
    if (!kids.length) node.open = false;
    redraw();
  }

  const pageRows = () => Math.max(1, Math.floor(box.clientHeight / rowH) - 1);
  const at = (e) => {
    const row = e.target.closest(".tree-row");
    return row ? Number(row.dataset.i) : -1;
  };
  box.addEventListener("mousedown", (e) => {
    const i = at(e);
    if (i === -1 || e.button !== 0) return;
    e.preventDefault();
    onFocus?.();
    box.focus({ preventScroll: true });
    if (e.target.classList.contains("twisty")) toggle(rows[i]);
    else move(i);
  });
  box.addEventListener("dblclick", (e) => {
    const i = at(e);
    if (i !== -1 && !e.target.classList.contains("twisty")) onPick?.(rows[i].path);
  });
  box.addEventListener("scroll", drawSight, { passive: true });
  const sizes = new ResizeObserver(drawSight);
  sizes.observe(box);

  box.addEventListener("keydown", async (e) => {
    const n = rows[cursor];
    const nav = {
      ArrowDown: () => move(cursor + 1),
      ArrowUp: () => move(cursor - 1),
      PageDown: () => move(cursor + pageRows()),
      PageUp: () => move(cursor - pageRows()),
      Home: () => move(0),
      End: () => move(rows.length - 1),
      ArrowRight: async () => {
        if (!n.open) await toggle(n, true);
        else if (n.kids?.length) move(cursor + 1);
      },
      ArrowLeft: () => {
        if (n.open) return toggle(n, false);
        for (let i = cursor - 1; i >= 0; i--) if (rows[i].depth === n.depth - 1) return move(i);
      },
      Enter: () => onPick?.(n.path),
      "+": () => toggle(n, true),
      "-": () => toggle(n, false),
      ...(onEscape && { Escape: onEscape }),
    }[e.key];
    if (nav && !e.altKey && !e.ctrlKey) {
      e.preventDefault();
      e.stopPropagation();
      return nav();
    }
    if (e.key.length === 1 && !e.ctrlKey && !e.altKey && !e.metaKey && e.key !== " ") {
      // Type-ahead among the visible folders.
      e.preventDefault();
      e.stopPropagation();
      clearTimeout(typedTimer);
      typed += e.key.toLowerCase();
      typedTimer = setTimeout(() => { typed = ""; }, 900);
      const start = typed.length === 1 ? cursor + 1 : cursor;
      for (let k = 0; k < rows.length; k++) {
        const i = (start + k) % rows.length;
        if (rows[i].name.toLowerCase().startsWith(typed)) return move(i);
      }
    }
  });

  const ready = reveal(current ?? root);
  return {
    el: box,
    ready,
    focus: () => box.focus({ preventScroll: true }),
    hasFocus: () => document.activeElement === box,
    path: () => rows[cursor]?.path ?? root,
    reveal,
    learn,
    redraw: () => { redraw(); showCursor(); },
    destroy: () => { sizes.disconnect(); box.remove(); },
  };
}
