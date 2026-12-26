// The file lists' columns on screen: widths (dragged at the header's borders), the user's own
// column sets (Custom Columns Mode) and the values those need from the disk. The rules without
// DOM are in columns.js; main.js owns the panels and calls in here.

import {
  STANDARD, cellText, cleanSets, cleanWidths, compileSet, dragBorder, fieldOf, formatFixedSize, formatPattern,
  gridTemplate, isWindowSort, rowWidth, sortExtra, sortable, widthFor,
} from "./columns.js";
import { valueText } from "./plugins.js";

/** Pixels each side of a border where the header takes hold of it. */
const GRIP = 4;
/** Rows asked for at once, and items per request when a whole folder is sorted by a disk value. */
const ROW_BATCH = 100;
const SORT_BATCH = 2000;

/**
 * app: { settings, call, panels, pathOf(p, it), fullName(it), sizeLabel(p, it), itemBytes(p, it),
 * dynamicSize(bytes), number(n), formatDate(ms), attrLabel(it), commentOf(p, it), updateRow(p, i),
 * resort(p), setView(p, view), saveSettings() }
 */
export function createColumnView(app) {
  const { settings } = app;
  const widths = () => (settings.columns = { fit: settings.columns.fit !== false, ...cleanWidths(settings.columns) });
  /** The width of a standard column on screen: a default one grows with the list's type size. */
  // `app.minAttr()`: macOS and Linux, where the Attr column holds `rwxr-xr-x` and not `rahs`.
  const shown = (key, w) => Math.max(widthFor(key, w[key], settings.font.list_size), key === "attr" ? app.minAttr?.() ?? 0 : 0);
  let checkedSets = null;
  /** The user's sets. Checked once per change, so the set a panel shows stays the stored one (dragging edits it). */
  const sets = () => {
    if (settings.customColumns.sets !== checkedSets || !checkedSets) checkedSets = settings.customColumns.sets = cleanSets(settings.customColumns.sets);
    return checkedSets;
  };

  // ---------- Sets and widths ----------

  /** Puts the set `name` (else the first one) into panel `p`; false when there is none. */
  function choose(p, name) {
    const list = sets();
    const set = list.find((s) => s.name === name) ?? list[0];
    p.custom = set ? { ...compileSet(set), set } : null;
    p.customName = set?.name ?? null;
    return !!set;
  }

  /** The widths after the name column, for the view `p` shows; null: the column takes the rest. */
  function columnWidths(p, w = settings.columns) {
    const ext = settings.display.extColumn;
    if (p.view === "custom" && p.custom) return [...(ext ? [shown("ext", w)] : []), ...p.custom.set.columns.map((c) => c.width)];
    const names = STANDARD[p.view] ?? STANDARD.full;
    return names.filter((k) => ext || k !== "ext").map((k) => (k === "comment" && w.fit ? null : shown(k, w)));
  }

  /** Column widths and "fit to the window" from the settings, on screen at once. */
  function apply() {
    const w = widths();
    const root = document.documentElement.style;
    for (const key of ["name", "ext", "size", "date", "attr", "comment"]) root.setProperty(`--w-${key}`, `${shown(key, w)}px`);
    document.body.classList.toggle("fixed-cols", !w.fit);
    for (const p of Object.values(app.panels)) applyPanel(p);
  }

  function applyPanel(p) {
    const w = settings.columns;
    const cols = columnWidths(p);
    if (p.view === "custom") p.root.style.setProperty("--custom-cols", gridTemplate(cols, w.fit ? null : w.name));
    // Columns wider than the panel: the list scrolls sideways and the header follows it.
    if (p.vbody && p.view !== "brief" && p.view !== "thumbs") p.vbody.style.minWidth = w.fit ? "" : `${rowWidth(w.name, cols, settings.display.icons ? settings.display.iconSize : 0)}px`;
    p.colsEl.scrollLeft = p.listEl.scrollLeft;
  }

  /** After Options: sets may have been renamed, changed or deleted. */
  function refresh() {
    for (const p of Object.values(app.panels)) if (p.view === "custom" && !choose(p, p.customName)) app.setView(p, "full");
    apply();
  }

  // ---------- Header ----------

  /** The header's titles for the view `p` shows. */
  function header(p) {
    p.standardCols ??= [...p.colsEl.children];
    const custom = p.view === "custom" && p.custom ? p.custom : null;
    if (p.headerFor === custom) return;
    p.headerFor = custom;
    const cells = custom ? custom.columns.map((c) => {
      const s = document.createElement("span");
      s.textContent = c.title;
      s.className = `cc${c.align === "right" ? " num" : ""}`;
      if (c.sort) {
        s.dataset.sort = c.sort;
        s.title = `Sort by ${c.title || fieldOf(c.parts.find((x) => typeof x === "object").field).label}`;
      } else s.title = c.title;
      return s;
    }) : [];
    p.colsEl.replaceChildren(...(custom ? p.standardCols.slice(0, 3).concat(cells) : p.standardCols));
  }

  /** Dragging a border between two titles changes the columns beside it, in both panels. */
  function attach(p) {
    let drag = null;
    let swallowClick = false;
    const shown = () => [...p.colsEl.children].filter((c) => !c.classList.contains("fi") && c.offsetWidth > 0);
    /** Index of the title whose right border is under `x`, or -1. */
    const borderAt = (x) => {
      const cells = shown();
      return cells.findIndex((c, i) => {
        // In a fitted list the last border is the window's edge: nothing to drag there.
        if (settings.columns.fit && i === cells.length - 1) return false;
        return Math.abs(c.getBoundingClientRect().right + 3 - x) <= GRIP; // 3: half the column gap
      });
    };
    p.colsEl.addEventListener("pointermove", (e) => {
      if (!drag) {
        p.colsEl.classList.toggle("grip", borderAt(e.clientX) !== -1);
        return;
      }
      setWidths(p, dragBorder(drag.widths, drag.i, e.clientX - drag.x, settings.columns.fit));
      apply();
    });
    p.colsEl.addEventListener("pointerdown", (e) => {
      swallowClick = false;
      const i = e.button === 0 ? borderAt(e.clientX) : -1;
      if (i === -1) return;
      e.preventDefault();
      p.colsEl.setPointerCapture(e.pointerId);
      const w = settings.columns;
      drag = { x: e.clientX, i, widths: [w.fit ? null : w.name, ...columnWidths(p)] };
      swallowClick = true; // letting go of a border isn't a click on the title
    });
    const end = () => {
      if (!drag) return;
      drag = null;
      app.saveSettings();
    };
    p.colsEl.addEventListener("pointerup", end);
    p.colsEl.addEventListener("pointercancel", end);
    p.colsEl.addEventListener("click", (e) => {
      if (!swallowClick) return;
      swallowClick = false;
      e.stopImmediatePropagation();
    });
    p.listEl.addEventListener("scroll", () => {
      if (!settings.columns.fit) p.colsEl.scrollLeft = p.listEl.scrollLeft;
    }, { passive: true });
  }

  /** Stores [name, …columns] as the view of `p` lays them out. */
  function setWidths(p, [name, ...rest]) {
    const w = settings.columns;
    if (name !== null) w.name = name;
    const ext = settings.display.extColumn;
    if (p.view === "custom" && p.custom) {
      if (ext) w.ext = rest.shift();
      rest.forEach((v, i) => (p.custom.set.columns[i].width = v));
      return;
    }
    (STANDARD[p.view] ?? STANDARD.full).filter((k) => ext || k !== "ext").forEach((k, i) => {
      if (rest[i] !== null) w[k] = rest[i];
    });
  }

  // ---------- Cells ----------

  /** The cells of a row after name and extension. Values from the disk come in later (updateRow). */
  function cells(p, it, i) {
    return p.custom.columns.map((c) => {
      const s = document.createElement("span");
      const text = cellText(c, (field, format) => (!it.up ? fieldText(p, it, i, field, format) : field === "size" ? app.sizeLabel(p, it) : ""));
      s.className = `cc${c.align === "right" ? " num" : ""}`;
      s.textContent = text;
      return s;
    });
  }

  const dateText = (ms, format) => (ms == null ? "" : format ? formatPattern(ms, format) : app.formatDate(ms));

  function fieldText(p, it, i, field, format) {
    switch (field) {
      case "size": {
        if (it.isDir && !app.itemBytes(p, it)) return app.sizeLabel(p, it); // <DIR> until it is counted
        const bytes = app.itemBytes(p, it);
        return format.toLowerCase() === "dynamic" ? app.dynamicSize(bytes) : formatFixedSize(bytes, format, app.number) ?? app.sizeLabel(p, it);
      }
      case "modified": return dateText(it.modified, format);
      case "created":
      case "accessed": return dateText(extra(p, it, i, field), format);
      case "attr": return app.attrLabel(it);
      case "comment": return app.commentOf(p, it).replace(/\s*\r?\n\s*/g, " ");
      case "name": return it.name;
      case "ext": return it.isDir ? "" : it.ext;
      case "fullname": return app.fullName(it);
      case "namelength": return app.number(app.fullName(it).length);
      default: {
        const value = extra(p, it, i, field);
        return fieldOf(field)?.plugin ? valueText(value, { number: app.number, date: (ms, day) => (day ? formatPattern(ms + new Date(ms).getTimezoneOffset() * 60_000, "yyyy-MM-dd") : app.formatDate(ms)) }) : value ?? "";
      }
    }
  }

  // ---------- Values from the disk ----------

  /** Forgets the values read so far: after each listing, so a refresh rereads them. */
  function reset(p) {
    p.extras = new Map(); // full name -> { field: value }
    p.extrasWanted = new Set(); // rows on screen that wait for values
    p.sortFetched = null;
  }

  /** A value read from the disk; asks for it (once, with the other rows on screen) when it isn't there yet. */
  function extra(p, it, i, field) {
    if (p.arc || (!p.feed && p.path?.startsWith("::"))) return null; // nothing on the disk to ask
    const have = p.extras.get(app.fullName(it));
    if (have && field in have) return have[field];
    p.extrasWanted.add(i);
    p.extrasTimer ??= setTimeout(() => {
      p.extrasTimer = null;
      fetchRows(p);
    }, 30);
    return null;
  }

  async function fetchRows(p) {
    const store = p.extras;
    const fields = p.custom?.extras ?? [];
    // Rows that were scrolled past meanwhile are left out: they ask again when they come back.
    const rows = [...p.extrasWanted].filter((i) => p.rows?.has(i) && p.items[i]);
    p.extrasWanted.clear();
    if (!fields.length) return;
    for (let k = 0; k < rows.length; k += ROW_BATCH) {
      const part = rows.slice(k, k + ROW_BATCH).map((i) => [i, p.items[i]]);
      await fetchValues(p, part.map(([, it]) => it), fields);
      if (p.extras !== store) return; // another listing
      for (const [i, it] of part) if (p.items[i] === it) app.updateRow(p, i);
    }
  }

  async function fetchValues(p, items, fields) {
    const store = p.extras;
    const paths = items.map((it) => app.pathOf(p, it));
    const values = items.map(() => fields.map(() => null));
    /** Asks once for all the fields `which` (indexes into `fields`). */
    const read = async (which, command, args) => {
      if (!which.length) return;
      try {
        (await app.call(command, { paths, ...args })).forEach((row, n) => which.forEach((k, at) => (values[n][k] = row[at])));
      } catch (err) {
        console.warn("No column values:", err);
      }
    };
    const own = [];
    const byPlugin = new Map();
    fields.forEach((f, k) => {
      const plugin = fieldOf(f)?.plugin;
      if (!plugin) own.push(k);
      else byPlugin.set(plugin.path, [...(byPlugin.get(plugin.path) ?? []), k]);
    });
    await Promise.all([
      read(own, "column_values", { fields: own.map((k) => fields[k]) }),
      ...[...byPlugin].map(([plugin, which]) => read(which, "plugin_values", { plugin, fields: which.map((k) => [fieldOf(fields[k]).plugin.index, fieldOf(fields[k]).plugin.unit]) })),
    ]);
    items.forEach((it, n) => {
      const key = app.fullName(it);
      const have = store.get(key) ?? {};
      fields.forEach((f, k) => (have[f] = values[n]?.[k] ?? null)); // null too, or it would be asked for again
      store.set(key, have);
    });
  }

  /** The columns after the name as titles and texts for all of `items` (Files > Print). */
  async function texts(p, items) {
    const { columns } = p.custom;
    const fields = p.custom.extras;
    const missing = fields.length && !p.arc ? items.filter((it) => fields.some((f) => !(f in (p.extras.get(app.fullName(it)) ?? {})))) : [];
    for (let k = 0; k < missing.length; k += SORT_BATCH) await fetchValues(p, missing.slice(k, k + SORT_BATCH), fields);
    return {
      titles: columns.map((c) => ({ title: c.title, align: c.align })),
      rows: items.map((it) => columns.map((c) => cellText(c, (field, format) => fieldText(p, it, -1, field, format)))),
    };
  }

  // ---------- Sorting ----------

  /** `value` for sortItems when `p` is sorted by a comment or a custom column, else undefined. */
  function sortValue(p) {
    const { by } = p.sort;
    if (!isWindowSort(by)) return undefined;
    if (by === "comment") return (it) => app.commentOf(p, it) || null;
    const field = by.slice(4);
    if (fieldOf(field).extra) return (it) => sortable(field, p.extras.get(app.fullName(it))?.[field]);
    return (it) => (field === "namelength" ? app.fullName(it).length : fieldText(p, it, 0, field, "") || null);
  }

  /** Reads the values a sort needs for the whole folder, then has it sorted; the list shows meanwhile. */
  async function loadSortValues(p) {
    const field = sortExtra(p.sort.by);
    if (!field || p.arc || p.sortFetched === field) return;
    p.sortFetched = field;
    const store = p.extras;
    const items = p.entries.filter((it) => !(field in (store.get(app.fullName(it)) ?? {})));
    for (let k = 0; k < items.length; k += SORT_BATCH) {
      await fetchValues(p, items.slice(k, k + SORT_BATCH), [field]);
      if (p.extras !== store || sortExtra(p.sort.by) !== field) {
        if (p.extras === store) p.sortFetched = null; // sorted by something else meanwhile
        return;
      }
    }
    app.resort(p);
  }

  return { apply, applyPanel, refresh, choose, sets, header, attach, cells, texts, reset, sortValue, loadSortValues };
}
