// Options > Color > Define colors by file type: the first rule whose masks fit gives a file its
// text colour. settings.fileColors = { on, rules: [{ masks, light, dark }] }. No DOM here.
import { maskRegex } from "./masks.js";
import { normalizeHex } from "./colors.js";

export const cleanFileColors = (rules) => (Array.isArray(rules) ? rules : []).map((r) => ({
  masks: String(r?.masks ?? "").trim(), light: normalizeHex(r?.light) ?? "#000000", dark: normalizeHex(r?.dark) ?? "#e6e8eb",
})).filter((r) => r.masks);

/**
 * (full name, is a folder) -> CSS colour or "". Compiled once per rule list and remembered by
 * extension where only the extension decides, so long lists scroll as fast as without rules.
 * A mask ending in a backslash is for folders (`*\` all of them).
 */
export function fileColorizer({ on, rules }) {
  if (!on) return () => "";
  const list = cleanFileColors(rules).map((r) => {
    const masks = r.masks.split(/[;\s]+/).filter(Boolean);
    const [dirs, files] = [masks.filter((m) => m.endsWith("\\")).map((m) => m.slice(0, -1) || "*"), masks.filter((m) => !m.endsWith("\\"))];
    return {
      color: `light-dark(${r.light}, ${r.dark})`,
      dir: dirs.length ? maskRegex(dirs.join(";")) : null,
      file: files.length ? maskRegex(files.join(";")) : null,
      byExt: files.every((m) => /^\*\.[^*?|.]+$/.test(m)),
    };
  });
  const known = list.every((r) => r.byExt) ? new Map() : null;
  const find = (name, isDir) => list.find((r) => (isDir ? r.dir : r.file)?.test(name))?.color ?? "";
  return (name, isDir) => {
    if (isDir || !known) return find(name, isDir);
    const dot = name.lastIndexOf(".");
    const ext = dot < 0 ? "" : name.slice(dot).toLowerCase();
    let color = known.get(ext);
    if (color === undefined) known.set(ext, color = find(name, false));
    return color;
  };
}
