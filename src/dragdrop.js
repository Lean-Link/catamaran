// Dragging files between the panels, onto folders, tabs and the F8 button, and to and from other
// programs. In the app Windows runs the drag (src-tauri/src/dragdrop.rs) and reports it here as
// `dnd` events, also for drags that start in Catamaran itself. In the demo, and for files inside
// archives (which Windows can't drag), the page follows the mouse itself. Both end in over() and
// drop() below, so the same rules hold.

import { isUnixPath, splitLast } from "./paths.js";

// Unix paths keep their case, and only `/` separates their folders.
const trim = (path) => (isUnixPath(path) ? path.replace(/\/+$/, "") : path.replace(/[\\/]+$/, "").toLowerCase());
const parent = (path) => (isUnixPath(path) ? trim(path).replace(/\/[^/]*$/, "") : trim(path).replace(/[\\/][^\\/]*$/, ""));

/**
 * What dropping `sources` on the folder (or archive) `dest` does: copy, or move with Shift. Files
 * that are in `dest` already are left out. `copy` / `move`: what the other program allows.
 * Returns { effect: "copy" | "move" | "none", sources }.
 */
export function dropPlan({ sources, dest, shift = false, ctrl = false, copy = true, move = true }) {
  const none = { effect: "none", sources: [] };
  if (!dest) return none;
  const to = trim(dest);
  // A folder can't go into itself or below itself.
  if (sources.some((s) => to === trim(s) || to.startsWith(trim(s) + (isUnixPath(s) ? "/" : "\\")))) return none;
  const rest = sources.filter((s) => parent(s) !== to);
  if (!rest.length) return none;
  const wanted = shift && !ctrl ? "move" : "copy";
  if (wanted === "move") return move ? { effect: "move", sources: rest } : none;
  return copy ? { effect: "copy", sources: rest } : none;
}

/** The folder all of `paths` lie in, or the longest one they share ("" when there is none). */
export function sharedFolder(paths) {
  if (paths.length && paths.every(isUnixPath)) {
    const dirs = paths.map((p) => splitLast(p)[0].split("/").filter(Boolean));
    let n = 0;
    while (n < dirs[0].length && dirs.every((x) => x[n] === dirs[0][n])) n++;
    return `/${dirs[0].slice(0, n).join("/")}`;
  }
  const parts = paths.map((p) => p.replace(/[\\/]+$/, "").split("\\").slice(0, -1));
  if (!parts.length) return "";
  let n = 0;
  while (n < parts[0].length && parts.every((x) => x[n]?.toLowerCase() === parts[0][n].toLowerCase())) n++;
  const folder = parts[0].slice(0, n).join("\\");
  return /^[a-z]:$/i.test(folder) ? `${folder}\\` : folder;
}

/** Free names in a folder for copies of files that are there already: "a.txt" -> "a (2).txt". */
export function copyNames(names, taken) {
  const used = new Set([...taken].map((n) => n.toLowerCase()));
  return names.map(({ name, isDir }) => {
    const dot = isDir ? -1 : name.lastIndexOf(".");
    const [stem, ext] = dot > 0 ? [name.slice(0, dot), name.slice(dot)] : [name, ""];
    let n = 2;
    while (used.has(`${stem} (${n})${ext}`.toLowerCase())) n++;
    const free = `${stem} (${n})${ext}`;
    used.add(free.toLowerCase());
    return free;
  });
}

const THRESHOLD = 6; // pixels the mouse moves with the button down before it is a drag
const EDGE = 24; // near a list's top or bottom edge, it scrolls

/**
 * app: { call, listen, native, panels, settings, pathOf(p, it), parentDir, isArchive(it), busy(), fixed(p), activate,
 *   dragged(p, it) -> items, flash, transfer(effect, given), remove(p, items) }
 */
export function createDragDrop(app) {
  const { call, panels } = app;
  let own = null; // a drag that started here: { p, items, paths }
  let foreign = null; // the files another program drags over the window
  let lit = null; // the element that shows where the files would go
  let told = null; // the last answer

  const light = (el) => {
    if (lit === el) return;
    lit?.classList.remove("drop-target");
    lit = el;
    lit?.classList.add("drop-target");
  };
  const answer = (effect) => {
    if (told === effect) return;
    told = effect;
    if (app.native) call("drag_answer", { effect }).catch(() => {});
    if (own?.page) document.documentElement.dataset.drag = effect;
  };
  const end = () => {
    light(null);
    told = null;
    delete document.documentElement.dataset.drag;
  };

  /** What lies under the mouse: { p, el, path } or, on the F8 button, { el, remove: true }. */
  function targetAt(x, y) {
    if (app.busy()) return null;
    const at = document.elementFromPoint(x, y);
    if (!at) return null;
    const f8 = own && at.closest('.fkeys [data-key="F8"]');
    if (f8) return { el: f8, remove: true };
    for (const p of Object.values(panels)) {
      const tab = p.tabsEl.contains(at) && at.closest(".tab");
      if (tab) {
        const i = [...p.tabsEl.children].indexOf(tab);
        return { p, el: tab, path: i === p.tabIndex ? p.path : p.tabs[i]?.path };
      }
      if (p.pathEl.contains(at)) return p.feed ? null : { p, el: p.listEl, path: p.path };
      if (!p.listEl.contains(at)) continue;
      const row = at.closest(".row");
      const it = row && p.items[Number(row.dataset.i)];
      if (it?.up) return p.feed || app.fixed(p) ? null : { p, el: row, path: app.parentDir(p.path) };
      if (it?.isDir || (it && !p.arc && app.isArchive(it))) {
        // Over a dragged folder itself, the panel stays the target.
        const path = app.pathOf(p, it);
        if (!(own ?? foreign).paths.some((s) => trim(s) === trim(path))) return { p, el: row, path };
      }
      return p.feed || app.fixed(p) ? null : { p, el: p.listEl, path: p.path };
    }
    return null;
  }

  const plan = (target, keys) => {
    if (!target) return { effect: "none", sources: [] };
    const { paths } = own ?? foreign;
    return target.remove ? { effect: keys.move === false ? "none" : "move", sources: paths } : dropPlan({ sources: paths, dest: target.path, ...keys });
  };

  function over(x, y, keys) {
    if (!own && !foreign) return;
    const target = targetAt(x, y);
    const { effect } = plan(target, keys);
    light(effect === "none" ? null : target.el);
    answer(effect);
    for (const p of Object.values(panels)) {
      const r = p.listEl.getBoundingClientRect();
      if (x < r.left || x > r.right || y < r.top || y > r.bottom) continue;
      if (y < r.top + EDGE) p.listEl.scrollTop -= EDGE;
      else if (y > r.bottom - EDGE) p.listEl.scrollTop += EDGE;
    }
  }

  async function drop(x, y, keys) {
    const mine = own;
    const theirs = foreign;
    if (!mine && !theirs) return;
    const target = targetAt(x, y);
    const { effect, sources } = plan(target, keys);
    foreign = null;
    end();
    if (effect === "none") return;
    if (mine) {
      app.activate(mine.p);
      const items = mine.items.filter((_, i) => sources.includes(mine.paths[i]));
      return target.remove ? app.remove(items) : app.transfer(effect, { src: mine.p, note: mine.p, items, to: target.path });
    }
    app.activate(target.p);
    const { src, items } = await app.outside(sources);
    return app.transfer(effect, { src, note: target.p, items, to: target.path });
  }

  // ---------- Drags that start here ----------

  function start(p, items, e) {
    const paths = items.map((it) => app.pathOf(p, it));
    own = { p, items, paths, page: !app.native || !!p.arc };
    if (!own.page) {
      call("drag_files", { paths }).catch((err) => app.flash(p, err?.message ?? String(err), true)).finally(() => {
        own = null;
        end();
      });
      return;
    }
    const keysOf = (ev) => ({ shift: ev.shiftKey, ctrl: ev.ctrlKey });
    let at = [e.clientX, e.clientY];
    const move = (ev) => {
      at = [ev.clientX, ev.clientY];
      over(...at, keysOf(ev));
    };
    const stop = () => {
      window.removeEventListener("mousemove", move, true);
      window.removeEventListener("mouseup", up, true);
      window.removeEventListener("keydown", key, true);
      window.removeEventListener("keyup", key, true);
      own = null;
      end();
    };
    const up = (ev) => {
      // The click that follows belongs to the drag, not to the row it started or ended on.
      const swallow = (c) => { c.stopPropagation(); c.preventDefault(); };
      window.addEventListener("click", swallow, { capture: true, once: true });
      setTimeout(() => window.removeEventListener("click", swallow, true));
      const outside = ev.clientX < 0 || ev.clientY < 0 || ev.clientX >= innerWidth || ev.clientY >= innerHeight;
      if (outside && p.arc) app.flash(p, "To take files out of an archive to another program, copy them (F5) to a folder first", true);
      drop(ev.clientX, ev.clientY, keysOf(ev));
      stop();
    };
    const key = (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      if (ev.key === "Escape") return stop();
      over(...at, keysOf(ev)); // Shift pressed or let go
    };
    window.addEventListener("mousemove", move, true);
    window.addEventListener("mouseup", up, true);
    window.addEventListener("keydown", key, true);
    window.addEventListener("keyup", key, true);
    move(e);
  }

  /** Left button down on a row, then moved: a drag of the row's item, or of all marked ones. */
  function attach(p) {
    p.listEl.addEventListener("mousedown", (e) => {
      if (e.button !== 0 || e.target.closest("input")) return;
      const row = e.target.closest(".row");
      const it = row && p.items[Number(row.dataset.i)];
      if (!it || it.up) return;
      const move = (ev) => {
        if (!(ev.buttons & 1)) return stop();
        if (Math.hypot(ev.clientX - e.clientX, ev.clientY - e.clientY) < THRESHOLD) return;
        stop();
        if (p.items.includes(it) && !app.busy() && !app.fixed(p)) start(p, app.dragged(p, it), ev);
      };
      const stop = () => {
        window.removeEventListener("mousemove", move);
        window.removeEventListener("mouseup", stop);
      };
      window.addEventListener("mousemove", move);
      window.addEventListener("mouseup", stop);
    });
  }

  app.listen?.("dnd", ({ payload: d }) => {
    if (d.kind === "enter" && !own) foreign = { paths: d.paths };
    if (d.kind === "leave") {
      foreign = null;
      return end();
    }
    if (d.kind === "drop") return drop(d.x, d.y, d);
    over(d.x, d.y, d);
  });

  return { attach };
}
