// The Space Map pane (Show > Space Map Panel, Ctrl+Shift+Q): a treemap of what takes the space
// below a folder, shown in the panel beside the file panel it follows.
//
// Rust keeps the scanned tree (spacemap.rs); this asks for pruned views of it (`spacemap_view`)
// while the scan runs and after, lays them out (treemap.js) and draws them on a canvas. The
// pane never takes the keyboard: clicks leave the focus in the file panel.
//
// After a delete, copy or move the window tells it which folder changed (`changed`): Rust
// rereads that folder (`spacemap_refresh`) and the blocks glide to their new places.

import { el } from "./dialog.js";
import { fileKind } from "./icons.js";
import { layoutMap, blockAt, blockFor, relativeNames } from "./treemap.js";

/** Items smaller than this share of the shown folder are summed up per folder. */
const MIN_SHARE = 0.0004;
const MAX_NODES = 3000;
/** While scanning, the picture is redrawn at most this often. */
const REFRESH_MS = 400;
/** How long the blocks take to glide to their new places after a change. */
const REFLOW_MS = 280;
/** Options "by top-level folder": this many colours, used in turn (--map-c0 … in styles.css). */
const FOLDER_COLORS = 8;

const MEDIA = new Set(("mp4 mkv avi mov wmv webm m4v mpg mpeg flv vob m2ts 3gp " + "mp3 flac wav ogg m4a aac wma opus aiff mid").split(" "));

/** The colour group of a file name: "media", or icons.js's "exe", "archive", "image", "text", "file". */
export function blockKind(name) {
  const dot = name.lastIndexOf(".");
  const ext = dot > 0 ? name.slice(dot + 1).toLowerCase() : "";
  return MEDIA.has(ext) ? "media" : fileKind({ isDir: false, ext });
}

const LEGEND = [["media", "Video, audio"], ["image", "Pictures"], ["archive", "Archives"], ["exe", "Programs"], ["text", "Text, code"], ["file", "Other"]];
const COLOR_KEYS = ["folder", "media", "image", "archive", "exe", "text", "file", "rest", "free", "line", "fg", "cursor", "hover",
  ...Array.from({ length: FOLDER_COLORS }, (_, i) => `c${i}`)];

/** What a block is across two layouts: its place in the tree. */
const keyOf = (b) => (b.kind === "rest" ? "rest\u0000" : b.kind === "free" ? "free\u0000" : "") + b.path.join("\u0000");
const isDriveRoot = (path) => /^[A-Za-z]:[\\/]?$/.test(path) || path === "/";

let scanSeq = Math.floor(Math.random() * 1e6) * 100;

/**
 * Makes the pane. `onPick(folder, name)`: a block was clicked: show `folder` in the file panel
 * with the cursor on `name` (null: just the folder). `onRescan()`: scan the file panel's folder
 * again. `onClose()`: the close button. `options()`: { freeSpace, colorBy: "kind" | "folder",
 * countHidden: whether hidden and system items count } (Options > Space Map). Returns { root, scan, follow, changed, zoomToCursor, zoomOut,
 * relayout, message, destroy }.
 */
export function createSpaceMap({ call, listen, fmtBytes, onPick, onClose, onRescan, options = () => ({ freeSpace: true, colorBy: "kind", countHidden: true }) }) {
  const button = (text, title, fn) => {
    const b = el("button", { type: "button", className: "sm-btn", textContent: text, title });
    b.addEventListener("click", fn);
    return b;
  };
  const upBtn = button("↑ Up", "Show the folder above in the map", () => zoomOut());
  const title = el("span", { className: "sm-title" });
  const info = el("span", { className: "sm-info" });
  const head = el("div", { className: "sm-head" }, upBtn, title, info,
    button("Rescan", "Read the file panel's folder again", () => onRescan()),
    button("✕", "Close the Space Map (Ctrl+Shift+Q)", () => onClose()));
  const base = el("canvas", { className: "sm-base" });
  const over = el("canvas", { className: "sm-over" });
  const note = el("div", { className: "sm-note", hidden: true });
  const tip = el("div", { className: "sm-tip", hidden: true });
  const body = el("div", { className: "sm-body" }, base, over, note, tip);
  const hint = el("span", { className: "sm-hint" });
  const legend = el("span", { className: "sm-legend" },
    ...LEGEND.map(([kind, label]) => el("span", { className: "sm-key" }, el("i", { style: `background: var(--map-${kind})` }), label)));
  const foot = el("div", { className: "sm-foot" }, hint, legend);
  const probe = el("span", { hidden: true });
  const root = el("div", { className: "spacemap-pane" }, head, body, foot, probe);

  let id = 0; // the scan the pane shows; events and answers of older ones are dropped
  let rootPath = null; // the scanned folder
  let zoom = []; // names from it down to the shown folder
  let view = null;
  let blocks = [];
  let hover = -1;
  let scanning = false;
  let progress = null;
  let folder = null; // the file panel's folder and cursor item (follow)
  let cursorPath = null;
  let dead = false;
  let refreshTimer = 0, lastRefresh = 0, frame = 0, anim = 0;
  let size = { w: 0, h: 0 };
  let free = 0; // free bytes of the drive when its root is mapped, else 0
  let timing = { start: 0, first: 0, done: 0 }; // of the scan: when it began, showed its first blocks, ended
  let folderColor = new Map(); // top-level folder -> its colour number (colours by folder)
  const colors = {};
  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)");

  const sepOf = (path) => (path.includes("\\") || !path.includes("/") ? "\\" : "/");
  const join = (dir, name) => (dir.endsWith(sepOf(dir)) ? dir + name : dir + sepOf(dir) + name);
  const absOf = (names) => names.reduce(join, rootPath);
  const errText = (err) => String(err?.message ?? err);

  function setNote(text) {
    note.textContent = text;
    note.hidden = !text;
  }

  /** Scans `path` and shows it; an earlier scan is dropped. */
  async function scan(path) {
    const mine = (id = ++scanSeq);
    rootPath = path;
    zoom = [];
    view = null;
    blocks = [];
    hover = -1;
    scanning = true;
    progress = null;
    free = 0;
    timing = { start: performance.now(), first: 0, done: 0 };
    tip.hidden = true;
    setNote(`Reading ${path}…`);
    paint();
    updateText();
    loadFree(mine);
    try {
      await call("spacemap_scan", { id: mine, path, countHidden: options().countHidden !== false });
      if (mine !== id || dead) return;
      scanning = false;
      timing.done = performance.now();
      await refresh();
    } catch (err) {
      if (mine !== id || dead) return;
      scanning = false;
      view = null;
      blocks = [];
      setNote(errText(err));
      paint();
      updateText();
    }
  }

  /** A mapped drive root also shows the drive's free space (Options > Space Map). */
  async function loadFree(mine) {
    if (!rootPath || !isDriveRoot(rootPath)) return;
    try {
      const s = await call("drive_space", { path: rootPath });
      if (mine !== id || dead || s.free === free) return;
      free = s.free;
      if (view) layout();
    } catch {
      // no free-space block
    }
  }

  /**
   * Something changed in folder `dir` (the window reread it after a delete, copy, move, or a
   * change by another program): the map rereads that folder and the blocks glide into place.
   */
  async function changed(dir) {
    if (!rootPath || scanning || !view?.finished || dead) return;
    const trim = (s) => s.replace(/[\\/]+$/, "").toLowerCase();
    const names = trim(dir) === trim(rootPath) ? [] : relativeNames(rootPath, dir);
    if (!names) return;
    const mine = id;
    try {
      const did = await call("spacemap_refresh", { id: mine, path: names });
      if (mine !== id || dead || !did) return;
      loadFree(mine);
      await refresh(true);
    } catch {
      // the map stays as it was; Rescan brings it up to date
    }
  }

  /** Shows a text instead of a map (the file panel isn't in a folder on disk). */
  function message(text) {
    id = ++scanSeq;
    rootPath = null;
    view = null;
    blocks = [];
    scanning = false;
    tip.hidden = true;
    call("spacemap_close").catch(() => {});
    setNote(text);
    paint();
    updateText();
  }

  async function refresh(glide = false) {
    clearTimeout(refreshTimer);
    refreshTimer = 0;
    if (!rootPath || dead) return;
    const mine = id;
    lastRefresh = performance.now();
    try {
      const v = await call("spacemap_view", { id: mine, path: zoom, minShare: MIN_SHARE, maxNodes: MAX_NODES });
      if (mine !== id || dead) return;
      view = v;
      setNote(v.node.size > 0 ? "" : scanning ? `Reading ${rootPath}…` : "Nothing in this folder takes any space.");
      layout(glide);
    } catch (err) {
      if (mine !== id || dead) return;
      if (zoom.length) {
        zoom = []; // the shown folder is gone from the map: back to the top
        return refresh();
      }
      setNote(errText(err));
    }
  }

  function scheduleRefresh() {
    if (refreshTimer) return;
    refreshTimer = setTimeout(() => refresh(), Math.max(0, REFRESH_MS - (performance.now() - lastRefresh)));
  }

  /** Lays the view out again; `glide`: the blocks move from where they were to where they go. */
  function layout(glide = false) {
    const w = body.clientWidth, h = body.clientHeight;
    const dpr = window.devicePixelRatio || 1;
    const before = glide && !reduced.matches && w === size.w && h === size.h ? new Map(blocks.map((b) => [keyOf(b), b])) : null;
    size = { w, h };
    for (const c of [base, over]) {
      c.width = Math.max(1, Math.round(w * dpr));
      c.height = Math.max(1, Math.round(h * dpr));
    }
    const o = options();
    const showFree = o.freeSpace && free > 0 && !zoom.length;
    blocks = view && view.node.size > 0 ? layoutMap(view.node, w, h, showFree ? { free } : {}) : [];
    if (blocks.length > 1 && !timing.first) timing.first = performance.now();
    folderColor = new Map(blocks.filter((b) => b.kind === "dir" && b.depth === 1).map((b, i) => [b.path[0], i % FOLDER_COLORS]));
    root.classList.toggle("by-folder", o.colorBy === "folder");
    hover = -1;
    tip.hidden = true;
    cancelAnimationFrame(anim);
    if (before?.size) reflow(before);
    else paint();
    updateText();
  }

  /** Draws the blocks on their way from the old layout to the new one. New ones grow from their middle. */
  function reflow(before) {
    const from = blocks.map((b) => before.get(keyOf(b)) ?? { x: b.x + b.w / 2, y: b.y + b.h / 2, w: 0, h: 0 });
    const start = performance.now();
    readColors();
    const step = (now) => {
      if (dead) return;
      const t = Math.min(1, (now - start) / REFLOW_MS);
      if (t >= 1) return paint();
      const e = 1 - (1 - t) ** 3; // fast first, settling at the end
      paint(blocks.map((b, i) => {
        const f = from[i];
        return { ...b, x: f.x + (b.x - f.x) * e, y: f.y + (b.y - f.y) * e, w: f.w + (b.w - f.w) * e, h: f.h + (b.h - f.h) * e };
      }), false);
      anim = requestAnimationFrame(step);
    };
    anim = requestAnimationFrame(step);
  }

  /** The fill of a block: by kind of file, or (Options) by the top-level folder it is in. */
  function colorOf(b) {
    if (b.kind !== "file") return colors[b.kind === "dir" ? "folder" : b.kind];
    if (options().colorBy !== "folder") return colors[blockKind(b.node.name)];
    return b.path.length > 1 ? colors[`c${folderColor.get(b.path[0]) ?? 0}`] : colors.file;
  }

  function readColors() {
    probe.hidden = false;
    for (const key of COLOR_KEYS) {
      probe.style.color = `var(--map-${key})`;
      colors[key] = getComputedStyle(probe).color; // light-dark() resolved for the current theme
    }
    probe.hidden = true;
  }

  const context = (canvas) => {
    const g = canvas.getContext("2d");
    const dpr = window.devicePixelRatio || 1;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, size.w, size.h);
    return g;
  };

  /** `text` cut with "…" to fit `width`, or "" when not even two letters fit. */
  function fit(g, text, width) {
    if (g.measureText(text).width <= width) return text;
    let lo = 0, hi = text.length;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (g.measureText(text.slice(0, mid) + "…").width <= width) lo = mid;
      else hi = mid - 1;
    }
    return lo >= 2 ? text.slice(0, lo) + "…" : "";
  }

  /** Draws `list` (the blocks, or blocks on their way during a reflow) and the outlines. */
  function paint(list = blocks, fresh = true) {
    if (fresh) readColors();
    const g = context(base);
    const style = getComputedStyle(root);
    g.font = `${style.fontSize} ${style.fontFamily}`;
    g.textBaseline = "middle";
    g.fillStyle = colors.line;
    g.fillRect(0, 0, size.w, size.h);
    for (const b of list) {
      if (b.depth === 0 || !(b.w > 0 && b.h > 0)) continue;
      const thin = b.w <= 2 || b.h <= 2; // too thin for a gap around it
      const x = thin ? b.x : b.x + 0.5, y = thin ? b.y : b.y + 0.5, w = thin ? b.w : b.w - 1, h = thin ? b.h : b.h - 1;
      g.fillStyle = colorOf(b);
      g.fillRect(x, y, w, h);
      g.fillStyle = colors.fg;
      if (b.kind === "dir") {
        if (!b.head) continue;
        const sizeText = fmtBytes(b.node.size);
        const sizeW = g.measureText(sizeText).width;
        const room = b.w - 10;
        const withSize = room > sizeW + 60;
        const name = fit(g, b.node.name, withSize ? room - sizeW - 8 : room);
        if (name) g.fillText(name, b.x + 5, b.y + 9);
        if (withSize) g.fillText(sizeText, b.x + b.w - 5 - sizeW, b.y + 9);
      } else if (b.w >= 54 && b.h >= 18) {
        const two = b.h >= 34;
        const label = b.kind === "rest" ? `${(b.node.restCount ?? 0).toLocaleString()} smaller` : b.node.name;
        const name = fit(g, label, b.w - 10);
        if (name) g.fillText(name, b.x + 5, b.y + (two ? b.h / 2 - 7 : b.h / 2));
        if (two) {
          g.globalAlpha = 0.75;
          g.fillText(fit(g, fmtBytes(b.kind === "rest" ? b.node.restSize : b.node.size), b.w - 10), b.x + 5, b.y + b.h / 2 + 7);
          g.globalAlpha = 1;
        }
      }
    }
    if (list === blocks) paintOver();
    else context(over); // on the way: no outlines
  }

  /** The outlines: the file panel's cursor item and the block under the mouse. */
  function paintOver() {
    const g = context(over);
    const frameOf = (b, color, width) => {
      g.strokeStyle = color;
      g.lineWidth = width;
      const half = width / 2;
      g.strokeRect(b.x + half, b.y + half, Math.max(0, b.w - width), Math.max(0, b.h - width));
    };
    const at = cursorBlock();
    if (at > 0) {
      const b = blocks[at];
      frameOf(b, colors.line, 4); // a light edge under the ring, so it shows on any block colour
      frameOf(b, colors.cursor, 2);
    }
    if (hover > 0 && hover !== at) frameOf(blocks[hover], colors.hover, 1.5);
  }

  function cursorBlock() {
    if (!rootPath || !cursorPath || !blocks.length) return -1;
    const names = relativeNames(absOf(zoom), cursorPath);
    return names ? blockFor(blocks, names) : -1;
  }

  function updateText() {
    upBtn.disabled = !zoom.length;
    const shown = rootPath ? absOf(zoom) : "Space Map";
    title.textContent = `\u200e${shown}\u200e`; // cut at its start when long (styles.css)
    title.title = shown;
    if (!rootPath) info.textContent = "";
    else if (scanning && progress) {
      info.textContent = `Reading… ${progress.done} of ${progress.of} folders · ${fmtBytes(progress.bytes)} · ${progress.files.toLocaleString()} files`;
    } else if (view) {
      const bad = view.totals.unreadable, left = view.totals.hidden ?? 0;
      info.textContent = `${fmtBytes(view.node.size)} · ${view.node.files.toLocaleString()} files` + (bad ? ` · ${bad.toLocaleString()} unreadable` : "")
        + (left ? ` · ${left.toLocaleString()} hidden left out` : "")
        + (view.finished || scanning ? "" : " · scan stopped");
    } else info.textContent = "";
    const secs = (ms) => `${(ms / 1000).toFixed(ms < 10000 ? 1 : 0)} s`;
    info.title = [
      timing.done && !scanning ? `Read in ${secs(timing.done - timing.start)}` + (timing.first ? ` (first picture after ${secs(timing.first - timing.start)}).` : ".") : "",
      view?.totals.hidden ? "Hidden and system items are left out, as in the file panels. Ctrl+H shows them; Options > Space Map can always count them." : "",
    ].filter(Boolean).join("\n");
    const trim = (s) => s.replace(/[\\/]+$/, "").toLowerCase();
    const outside = !!rootPath && !!folder && trim(folder) !== trim(rootPath) && !relativeNames(rootPath, folder);
    hint.textContent = !rootPath ? ""
      : outside ? `The map shows ${rootPath}. Rescan maps the file panel's folder.`
      : "Click: go to the item · Double-click: look inside a folder";
    hint.title = outside || !rootPath ? "" : "From the keyboard: Ctrl+Shift+PgDn looks inside the folder that holds the cursor item, Ctrl+Shift+PgUp goes back.";
    hint.classList.toggle("warn", outside);
  }

  /** The file panel is in `dir` (null: not a folder on disk) with its cursor on `path`. */
  function follow(dir, path) {
    folder = dir;
    cursorPath = path;
    paintOver();
    updateText();
  }

  function zoomOut() {
    if (!zoom.length) return false;
    zoom = zoom.slice(0, -1);
    refresh();
    return true;
  }

  /** The map shows the top-level folder that holds the file panel's cursor item (or is it). */
  function zoomToCursor() {
    if (!rootPath) return false;
    const shown = absOf(zoom);
    const names = relativeNames(shown, cursorPath ?? "") ?? relativeNames(shown, folder ?? "");
    const b = names && blocks.find((x) => x.kind === "dir" && x.depth === 1 && x.path[0].toLowerCase() === names[0].toLowerCase());
    if (!b) return false;
    zoom = [...zoom, b.path[0]];
    refresh();
    return true;
  }

  /** Options changed (free space, colours): same view, drawn again. */
  function relayout() {
    if (view) layout();
  }

  /** Double-click: the map shows the top-level folder under the mouse. */
  function zoomIn(b) {
    const first = b.path[0];
    if (first == null || !blocks.some((x) => x.kind === "dir" && x.depth === 1 && x.path[0] === first)) return;
    zoom = [...zoom, first];
    refresh();
  }

  function pick(b) {
    if (b.kind === "free") return;
    const names = [...zoom, ...b.path];
    if (b.kind === "rest") onPick(absOf(names), null);
    else if (names.length) onPick(absOf(names.slice(0, -1)), names.at(-1));
  }

  function showTip(b, x, y) {
    const share = view.node.size ? (100 * (b.kind === "rest" ? b.node.restSize : b.node.size)) / view.node.size : 0;
    const pct = `${share >= 10 ? share.toFixed(0) : share.toFixed(1)} % of this map`;
    const where = [...zoom, ...b.path].join(sepOf(rootPath));
    const lines = b.kind === "free" ? [`Free space on ${rootPath}`, fmtBytes(b.node.size)]
      : b.kind === "rest"
      ? [`${(b.node.restCount ?? 0).toLocaleString()} smaller items in ${where || rootPath}`, `${fmtBytes(b.node.restSize)} · ${pct}`]
      : [where, `${fmtBytes(b.node.size)} · ${pct}` + (b.kind === "dir" ? ` · ${b.node.files.toLocaleString()} files` : "")];
    tip.replaceChildren(...lines.map((text, i) => el("div", { className: i ? "sm-tip-sub" : "", textContent: text })));
    tip.hidden = false;
    const tw = tip.offsetWidth, th = tip.offsetHeight;
    tip.style.left = `${Math.max(2, Math.min(x + 14, size.w - tw - 2))}px`;
    tip.style.top = `${Math.max(2, y + 18 + th > size.h ? y - th - 8 : y + 18)}px`;
  }

  const pointed = (e) => {
    const r = over.getBoundingClientRect();
    const x = e.clientX - r.left, y = e.clientY - r.top;
    return { x, y, at: blockAt(blocks, x, y) };
  };

  over.addEventListener("mousemove", (e) => {
    const { x, y, at } = pointed(e);
    const now = at > 0 ? at : -1;
    if (now !== hover) {
      hover = now;
      paintOver();
    }
    if (hover > 0) showTip(blocks[hover], x, y);
    else tip.hidden = true;
  });
  over.addEventListener("mouseleave", () => {
    hover = -1;
    tip.hidden = true;
    paintOver();
  });
  over.addEventListener("click", (e) => {
    const { at } = pointed(e);
    if (at > 0) pick(blocks[at]);
  });
  over.addEventListener("dblclick", (e) => {
    const { at } = pointed(e);
    if (at > 0) zoomIn(blocks[at]);
  });
  // The keys stay with the file panel: a click here neither takes the focus nor makes this
  // side the active panel.
  root.addEventListener("mousedown", (e) => {
    e.preventDefault();
    e.stopPropagation();
  });

  const resized = new ResizeObserver(() => {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(() => {
      if (!dead && (body.clientWidth !== size.w || body.clientHeight !== size.h)) layout();
    });
  });
  resized.observe(body);
  // Light / Dark switched (Configuration menu, Options, or Windows itself): same blocks, new colours.
  const themed = new MutationObserver(() => !dead && paint());
  themed.observe(document.documentElement, { attributes: true });
  const scheme = window.matchMedia("(prefers-color-scheme: dark)");
  const onScheme = () => !dead && paint();
  scheme.addEventListener("change", onScheme);

  let unlisten = null;
  Promise.resolve(listen("spacemap-progress", ({ payload }) => {
    if (payload.id !== id || dead) return;
    progress = payload;
    updateText();
    scheduleRefresh();
  })).then((off) => (dead ? off() : (unlisten = off)));

  function destroy() {
    dead = true;
    clearTimeout(refreshTimer);
    cancelAnimationFrame(frame);
    cancelAnimationFrame(anim);
    resized.disconnect();
    themed.disconnect();
    scheme.removeEventListener("change", onScheme);
    unlisten?.();
    call("spacemap_close").catch(() => {});
  }

  return { root, scan, follow, changed, zoomToCursor, zoomOut, relayout, message, destroy };
}
