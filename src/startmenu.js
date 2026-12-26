// The user's own menus: the Start menu's entries and a changed main menu. Both are flat lists in
// settings.toml; `depth` says how far in an entry stands, and an entry followed by deeper ones is
// a submenu:
//   { title, depth, command, dir, key }  a program (or @id: one of Catamaran's own commands,
//                                         or `cd <folder>`)
//   { ref, depth, title? }                one of the built-in menus or items (main menu only)
//   { sep: true, depth }                  a separator
// No DOM here; the dialog is in menueditor.js.

export const MAX_DEPTH = 3;

/** Only what an entry may hold, and each one at most one step deeper than the submenu it is in. */
export function cleanEntries(list) {
  const out = [];
  for (const e of Array.isArray(list) ? list : []) {
    if (!e || typeof e !== "object") continue;
    const before = out.at(-1);
    // Below a separator, a command or a reference that isn't a menu nothing can hang; the caller
    // sees that as a submenu of the entry before, so only the step is limited here.
    const depth = Math.min(Math.max(0, Math.trunc(Number(e.depth) || 0)), before ? before.depth + (before.sep ? 0 : 1) : 0, MAX_DEPTH);
    if (e.sep) out.push({ sep: true, depth });
    else if (e.ref) out.push({ ref: String(e.ref), depth, ...(e.title ? { title: String(e.title) } : {}) });
    else if (String(e.title ?? "").trim() || String(e.command ?? "").trim()) {
      const text = (k) => String(e[k] ?? "").trim();
      out.push({ title: text("title") || text("command"), depth, command: text("command"), dir: text("dir"), key: text("key") });
    }
  }
  return out;
}

/** "&Copy to C&&A" -> { label: "Copy to C&A", mnemonic: "C" }. */
export function parseTitle(title) {
  let label = "";
  let mnemonic;
  for (let i = 0; i < title.length; i++) {
    if (title[i] !== "&") label += title[i];
    else if (title[i + 1] === "&") label += title[i++];
    else if (i + 1 < title.length) mnemonic ??= title[i + 1];
  }
  return mnemonic ? { label, mnemonic } : { label };
}

/** An item's title with "&" before its access letter, as the editor shows it. */
export function titleOf({ label, mnemonic }) {
  const text = label.replace(/&/g, "&&");
  const at = mnemonic ? text.toLowerCase().indexOf(mnemonic.toLowerCase()) : -1;
  return at < 0 ? text : `${text.slice(0, at)}&${text.slice(at)}`;
}

/** The flat list as nested menu items. `make(entry)`: the item of one entry, or null to leave it out. */
export function toMenu(list, make) {
  const build = (from, depth) => {
    const items = [];
    let i = from;
    while (i < list.length && list[i].depth >= depth) {
      const entry = list[i++];
      let items2 = [];
      if (i < list.length && list[i].depth > entry.depth) [items2, i] = build(i, entry.depth + 1);
      if (entry.sep) {
        items.push("-");
        continue;
      }
      const item = make(entry);
      if (!item) continue;
      items.push(items2.length ? { ...item, run: undefined, items: items2 } : item);
    }
    return [items, i];
  };
  return build(0, 0)[0];
}

/** The built-in menus: every entry by its name ("Files > Pack…"), and as a flat list. */
export function flattenMenus(menus) {
  const items = new Map();
  const list = [];
  const walk = (item, depth, trail) => {
    if (item === "-") return void list.push({ sep: true, depth });
    const ref = [...trail, item.id ?? item.label].join(" > ");
    items.set(ref, item);
    list.push({ ref, depth });
    // Lists that depend on settings (view modes, the Start entries) stay whole.
    const inside = item.fixed ? null : depth === 0 && typeof item.items === "function" ? item.items() : item.items;
    if (Array.isArray(inside)) for (const x of inside) walk(x, depth + 1, [...trail, item.id ?? item.label]);
  };
  for (const menu of menus) walk(menu, 0, []);
  return { items, list };
}

/**
 * The main menu the user made out of `list`; `spec()` gives the built-in menus and `make(entry)`
 * an item for an entry of the user's own. An empty list, or one without any menu left: built-in.
 */
export function customMenus(list, spec, make) {
  const entries = cleanEntries(list);
  if (!entries.length) return spec();
  const build = () => {
    const { items } = flattenMenus(spec());
    return toMenu(entries, (e) => {
      if (!e.ref) return make(e);
      const item = items.get(e.ref);
      if (!item) return null; // from another version of Catamaran
      const kept = item.fixed || typeof item.items === "function" ? item : { ...item, ...(Array.isArray(item.items) ? { items: [] } : {}) };
      return e.title ? { ...kept, mnemonic: undefined, ...parseTitle(e.title) } : kept;
    }).filter((m) => m !== "-");
  };
  const top = build();
  if (!top.length) return spec();
  // Built again each time a menu opens, as the built-in ones: some items come and go.
  return top.map((m, i) => ({ label: m.label, mnemonic: m.mnemonic ?? /[a-z0-9]/i.exec(m.label)?.[0], right: m.right, items: () => {
    const now = build()[i]?.items ?? [];
    return typeof now === "function" ? now() : now;
  } }));
}
