// Files > Print: the file list, the list with its subfolders, and the contents of files.
// The page to print is built as a hidden sheet in the window; Windows' own print dialog (with
// its preview, "Microsoft Print to PDF" and page settings) prints what styles.css leaves
// visible under @media print: only the sheet.

import { el } from "./dialog.js";

/** Lines printed of one text file; the sheet says so when a file has more. */
export const MAX_LINES = 20_000;
/** Entries printed in one list. */
export const MAX_ROWS = 50_000;

/**
 * Search hits below a folder as sections, one per folder, in the order of their paths:
 * [{ folder: "" | "src\\img", items }]. Each item gets its own name back (hits carry the path).
 * `sep`: what stands between the folders of a hit's path (`/` below a Unix folder).
 */
export function sections(hits, sep = "\\") {
  const map = new Map();
  for (const hit of hits) {
    const rel = hit.rel;
    const cut = rel.lastIndexOf(sep);
    const folder = cut < 0 ? "" : rel.slice(0, cut);
    const own = rel.slice(cut + 1);
    const ext = hit.isDir ? "" : hit.ext;
    const item = { ...hit, name: ext ? own.slice(0, -ext.length - 1) : own };
    if (!map.has(folder)) map.set(folder, []);
    map.get(folder).push(item);
  }
  const key = (s) => s.toLowerCase().split(sep);
  return [...map].map(([folder, items]) => ({ folder, items })).sort((a, b) => {
    const [x, y] = [key(a.folder), key(b.folder)];
    for (let i = 0; i < Math.min(x.length, y.length); i++) if (x[i] !== y[i]) return x[i] < y[i] ? -1 : 1;
    return x.length - y.length;
  });
}

/** Files, folders and bytes of a list, for the line below it. */
export function totals(items) {
  const files = items.filter((it) => !it.isDir);
  return { files: files.length, dirs: items.length - files.length, bytes: files.reduce((n, it) => n + it.size, 0) };
}

/** columns: [{ title, align }]; rows: arrays of texts. */
function table(columns, rows) {
  const right = (i) => (columns[i].align === "right" ? "num" : "");
  return el("table", {},
    el("thead", {}, el("tr", {}, ...columns.map((c, i) => el("th", { textContent: c.title, className: right(i) })))),
    el("tbody", {}, ...rows.map((row) => el("tr", {}, ...row.map((text, i) => el("td", { textContent: text, className: right(i) }))))));
}

/**
 * parts: [{ title, columns, rows, names, footer }] (`names`: a list in several columns instead
 * of a table) or [{ title, text }], [{ title, image }], [{ title, note }].
 */
export function printSheet(heading, parts) {
  return el("div", { className: "print-sheet" },
    el("h1", { textContent: heading }),
    ...parts.map((part) => el("section", { className: part.text != null || part.image ? "print-file" : "" },
      part.title ? el("h2", { textContent: part.title }) : null,
      part.rows ? table(part.columns, part.rows) : null,
      part.names ? el("div", { className: "print-names" }, ...part.names.map((n) => el("div", { textContent: n }))) : null,
      part.text != null ? el("pre", { textContent: part.text }) : null,
      part.image ? el("img", { src: part.image, alt: "" }) : null,
      part.note ? el("p", { className: "print-note", textContent: part.note }) : null,
      part.footer ? el("p", { className: "print-total", textContent: part.footer }) : null)));
}

/** Puts the sheet in the page and opens the print dialog; `show()` does the latter. */
export async function printNow(sheet, show) {
  document.querySelector(".print-sheet")?.remove(); // one from a dialog that never told it closed
  document.body.append(sheet);
  await Promise.all([...sheet.querySelectorAll("img")].map((img) => img.decode().catch(() => {})));
  window.addEventListener("afterprint", () => sheet.remove(), { once: true });
  await show();
}

/** The whole text of a file, up to MAX_LINES, through the viewer's reader: { text, more }. */
export async function readText(call, path, view) {
  const lines = [];
  let offset = view.textStart;
  for (;;) {
    const part = await call("view_lines", { path, offset, count: 500, encoding: view.encoding });
    lines.push(...part.lines.map((l) => l.text));
    if (part.eof || !part.lines.length) return { text: lines.join("\n"), more: false };
    if (lines.length >= MAX_LINES) return { text: lines.join("\n"), more: true };
    offset = part.next;
  }
}

/**
 * app: { call, ask, flash, active, targets, isMarked, sortItems, sortSpec, itemTable, listing,
 *   tempCopy, itemFullPath, progress, fullName, fmtBytes, numFmt, errText, show, settings }
 */
export function createPrinting(app) {
  const { call, flash, numFmt } = app;
  const total = (items) => {
    const t = totals(items);
    return `${numFmt.format(t.files)} file(s), ${numFmt.format(t.dirs)} folder(s), ${numFmt.format(t.bytes)} bytes`;
  };
  const printed = (p, sheet) => printNow(sheet, app.show).catch((err) => flash(p, `Couldn't print: ${app.errText(err)}`, true));
  /** The marked entries, or all of them when none is marked. */
  const chosen = (p) => {
    const marked = p.items.filter((it) => !it.up && app.isMarked(p, it));
    return marked.length ? marked : p.items.filter((it) => !it.up);
  };
  const heading = (p) => (p.feed ? p.feed.title : app.shownPath(p));

  /** Files > Print > File List: what the panel shows, in its columns. */
  async function list() {
    const p = app.active();
    const items = chosen(p).slice(0, MAX_ROWS);
    if (!items.length) return flash(p, "Nothing to print here");
    const part = p.view === "brief" ? { names: items.map((it) => app.label(it)) } : await app.itemTable(p, items);
    return printed(p, printSheet(heading(p), [{ ...part, footer: total(items) }]));
  }

  /** File List With Subfolders: one table per folder. */
  async function tree() {
    const p = app.active();
    if (p.arc) return flash(p, "The list with subfolders works on folders, not inside archives");
    const root = p.feed ? p.feed.root : p.path;
    const marked = p.items.filter((it) => !it.up && app.isMarked(p, it)).map((it) => app.fullName(it).toLowerCase());
    let hits;
    const prog = app.progress(`Reading ${root}`, () => call("search_cancel").catch(() => {}));
    try {
      const found = await app.collectSearch({ root, mask: "*" });
      if (found.summary.cancelled) return flash(p, "Printing cancelled");
      hits = found.hits;
    } catch (err) {
      return flash(p, app.errText(err), true);
    } finally {
      prog.close();
    }
    if (!app.settings.showHidden) hits = hits.filter((h) => !h.hidden && !h.system);
    const sep = root.startsWith("/") ? "/" : "\\";
    if (marked.length) hits = hits.filter((h) => marked.some((m) => h.rel.toLowerCase() === m || h.rel.toLowerCase().startsWith(m + sep)));
    if (!hits.length) return flash(p, "Nothing to print here");
    const cut = hits.length > MAX_ROWS;
    hits = hits.slice(0, MAX_ROWS);
    const parts = [];
    for (const { folder, items } of sections(hits, sep)) {
      const sorted = app.sortItems(items);
      parts.push({ title: folder ? `${root.replace(/[\\/]$/, "")}${sep}${folder}` : root, ...app.plainTable(sorted), footer: total(sorted) });
    }
    parts.push({ title: "In all", footer: total(hits), note: cut ? `Only the first ${numFmt.format(MAX_ROWS)} entries are printed.` : "" });
    return printed(p, printSheet(`${root} with subfolders`, parts));
  }

  /** File Contents (Ctrl+F9): the text files and pictures among the marked files. */
  async function contents() {
    const p = app.active();
    const files = app.targets(p).filter((it) => !it.isDir);
    if (!files.length) return flash(p, "Put the cursor on a file (or mark some) to print it");
    if (files.length > 1 && !(await app.ask({
      title: "Print", message: `Print the contents of ${files.length} files?`, detail: files.slice(0, 20).map(app.fullName).concat(files.length > 20 ? [`…and ${files.length - 20} more`] : []),
      buttons: [{ label: "Print", value: true, kind: "primary" }, { label: "Cancel", value: null }],
    }))) return;
    const parts = [];
    let stop = false;
    const prog = app.progress("Reading the files to print", () => { stop = true; });
    try {
      for (const it of files) {
        if (stop) return flash(p, "Printing cancelled");
        const title = app.itemFullPath(p, it);
        prog.update(title);
        try {
          const path = p.arc ? await app.tempCopy(p, it) : title;
          if (!path) continue;
          parts.push({ title, ...(await filePart(path)) });
        } catch (err) {
          parts.push({ title, note: `Not printed: ${app.errText(err)}` });
        }
      }
    } finally {
      prog.close();
    }
    if (!parts.some((x) => x.text != null || x.image)) return flash(p, "Nothing to print: only text files and pictures can be printed", true);
    return printed(p, printSheet(files.length === 1 ? app.fullName(files[0]) : `${files.length} files`, parts));
  }

  async function filePart(path) {
    const view = await call("view_open", { path });
    if (view.kind === "image") return { image: await call("view_image_url", { path }) };
    if (view.kind !== "text") return { note: "Not printed: this isn't a text file or a picture." };
    const { text, more } = await readText(call, path, view);
    return { text, note: more ? `Only the first ${numFmt.format(MAX_LINES)} lines are printed.` : "" };
  }

  return { list, tree, contents, filePart };
}
