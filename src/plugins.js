// Plugins as settings.toml and the panels see them (docs/plugins-design.md). No DOM; the list of
// Options > Plugins is in pluginseditor.js, the loader in Rust.
//
// An entry is { path, kind, name, sha256, extensions, pack, configure, fields }.

export const KINDS = { wcx: "Packer", wdx: "Columns", wfx: "File system", wlx: "Lister" };
/** Panel names of file system plugins begin with this, so they never clash with FTP connections. */
export const PLACE = "@";

/** The extensions in a plugin's detect string: `EXT="TXT" | EXT="MD"` -> ["txt", "md"]. */
export const detectExtensions = (detect) => [...new Set([...String(detect ?? "").matchAll(/\bEXT\s*=\s*"([^"*?]+)"/gi)].map((m) => m[1].toLowerCase()))];

/** What was typed as extensions: "dpt, .iso" -> ["dpt", "iso"]. */
export const typedExtensions = (text) => [...new Set(String(text ?? "").toLowerCase().split(/[\s,;]+/).map((e) => e.replace(/^[*.]+/, "")).filter((e) => /^[a-z0-9_-]{1,16}$/.test(e)))];

/** A name for `[=name.Field]` and the drive list, from the file's: letters and digits, not used yet. */
export function pluginName(path, kind, taken = []) {
  const file = /([^\\/]+?)(?:\.[^.\\/]*)?$/.exec(path)?.[1] ?? "";
  const plain = kind === "wfx" ? file.replace(/[^\p{L}\p{N}_-]+/gu, " ").trim() : file.toLowerCase().replace(/[^a-z0-9]+/g, "");
  const name = plain || "plugin";
  const has = (n) => taken.some((t) => t.toLowerCase() === n.toLowerCase());
  if (!has(name)) return name;
  for (let i = 2; ; i++) if (!has(`${name}${i}`)) return `${name}${i}`;
}

export function cleanPlugins(stored) {
  const list = [];
  for (const p of Array.isArray(stored?.list) ? stored.list : []) {
    if (typeof p?.path !== "string" || !Object.hasOwn(KINDS, p.kind) || !/^[0-9a-f]{64}$/.test(p.sha256 ?? "")) continue;
    if (list.some((o) => o.path.toLowerCase() === p.path.toLowerCase())) continue;
    list.push({
      path: p.path, kind: p.kind, sha256: p.sha256, pack: p.pack === true, configure: p.configure === true,
      name: pluginName(typeof p.name === "string" && p.name ? p.name : p.path, p.kind, list.map((o) => o.name)),
      extensions: typedExtensions((Array.isArray(p.extensions) ? p.extensions : []).join(" ")),
      fields: (Array.isArray(p.fields) ? p.fields : []).filter((f) => typeof f?.name === "string" && Number.isInteger(f.type))
        .map((f) => ({ name: f.name, units: Array.isArray(f.units) ? f.units.map(String) : [], type: f.type })),
    });
  }
  return { on: stored?.on === true, list };
}

/** A list entry from what Rust found in the file. */
export function entryFor(path, { kind, sha256, info }, taken) {
  return {
    path, kind, sha256, name: pluginName(path, kind, taken), pack: info.pack === true, configure: info.configure === true,
    extensions: kind === "wcx" ? [] : detectExtensions(info.detect), fields: info.fields ?? [],
  };
}

const FULLTEXT = [9, 12];
const NUMBERS = [1, 2, 3];
/**
 * The fields of the column plugins for columns.js: `name.field` or `name.field.unit` in lower
 * case -> { label, width, align, extra, plugin: { path, index, unit } }.
 */
export function pluginFields({ on, list }) {
  const out = {};
  for (const p of on ? list.filter((q) => q.kind === "wdx") : []) {
    p.fields.forEach((f, index) => {
      if (FULLTEXT.includes(f.type) || /[\]]/.test(f.name)) return;
      const right = NUMBERS.includes(f.type);
      const add = (id, label, unit) => (out[id.toLowerCase()] = { id, label, width: right ? 70 : 120, ...(right ? { align: "right" } : {}), extra: true, plugin: { path: p.path, index, unit } });
      add(`${p.name}.${f.name}`, `${p.name}: ${f.name}`, 0);
      f.units.forEach((u, unit) => /[\]]/.test(u) || add(`${p.name}.${f.name}.${u}`, `${p.name}: ${f.name} (${u})`, unit));
    });
  }
  return out;
}

/** A value from a plugin as text. `date(ms, day)`: a moment, or with `day` only its date. */
export function valueText(value, { number, date }) {
  if (value == null) return "";
  if (typeof value === "number") return Number.isInteger(value) ? number(value) : String(Math.round(value * 1000) / 1000);
  if (typeof value === "boolean") return value ? "Yes" : "No";
  if (typeof value === "object") return "utc" in value ? date(value.utc, false) : date(value.ms, true);
  return String(value).replace(/\s*\r?\n\s*/g, " ");
}
/** The same to compare by. */
export const valueKey = (value) => (value && typeof value === "object" ? value.utc ?? value.ms : typeof value === "boolean" ? Number(value) : value);

export const packerExtensions = ({ on, list }) => (on ? list.filter((p) => p.kind === "wcx").flatMap((p) => p.extensions) : []);
/** Types that a plugin can also make, for the Pack dialog: [extension, label]. */
export const packFormats = ({ on, list }) => (on ? list.filter((p) => p.kind === "wcx" && p.pack).flatMap((p) => p.extensions.map((e) => [e, `${e.toUpperCase()} (${p.name})`])) : []);
export const placesOf = ({ on, list }) => (on ? list.filter((p) => p.kind === "wfx") : []);
/** What Rust needs to know. */
export const forRust = ({ on, list }) => ({ on, list: list.map(({ path, kind, sha256, extensions, pack }) => ({ path, kind, sha256, extensions, pack })) });
