// Path bar breadcrumbs: splits a folder path into its clickable parts.
// Pure functions (no DOM), so `tests/breadcrumb.test.mjs` can check them with `node --test`.

/**
 * The root a path starts with, as shown in the bar (always ending in a separator):
 * `C:\`, `\\server\share\`, `\\?\C:\`, `\\?\UNC\server\share\`, `/`; "" when there is none.
 */
export function pathRoot(path) {
  const m =
    /^\\\\\?\\UNC\\[^\\/]+[\\/][^\\/]+(?:[\\/]|$)/i.exec(path) ?? // \\?\UNC\server\share
    /^\\\\\?\\[a-z]:(?:[\\/]|$)/i.exec(path) ?? // \\?\C:\
    /^\\\\[^\\/?]+[\\/][^\\/]+(?:[\\/]|$)/.exec(path) ?? // \\server\share
    /^[a-z]:(?:[\\/]|$)/i.exec(path) ?? // C:\ (or a bare C:)
    /^\//.exec(path); // /home (non-Windows)
  if (!m) return "";
  const sep = m[0] === "/" ? "/" : "\\";
  return m[0].replace(/[\\/]$/, "").replace(/\//g, "\\") + sep;
}

/**
 * Splits a folder path into breadcrumb parts, root first: `C:\Users\Ann` →
 * `[{ label: "C:\", path: "C:\" }, { label: "Users", path: "C:\Users" }, { label: "Ann", path: "C:\Users\Ann" }]`.
 * Each part's `path` is the folder a click on it opens. Repeated or trailing separators are
 * ignored; a UNC share (`\\server\share\`) is one root part, since `\\server` alone isn't a folder.
 * A path with no root (relative) starts with its first name.
 */
export function pathSegments(path) {
  if (typeof path !== "string" || !path) return [];
  const root = pathRoot(path);
  const sep = root === "/" ? "/" : "\\";
  const names = path.slice(root.length).split(/[\\/]+/).filter(Boolean);
  const parts = root ? [{ label: root, path: root }] : [];
  let at = root;
  for (const name of names) {
    at = at && !at.endsWith(sep) ? at + sep + name : at + name;
    parts.push({ label: name, path: at });
  }
  return parts;
}

/** The folder that breadcrumb part `index` of `path` opens (the same as `pathSegments(path)[index].path`). */
export const segmentTarget = (path, index) => pathSegments(path)[index]?.path ?? null;

/**
 * The text after the last part, as the bar shows it: `\*.*` after `C:\Users`, `*.*` after a
 * root that already ends in its separator (`C:\*.*`).
 */
export function maskSuffix(path, mask) {
  if (!mask) return "";
  const parts = pathSegments(path);
  const last = parts[parts.length - 1]?.label ?? "";
  const sep = pathRoot(path) === "/" ? "/" : "\\";
  return last.endsWith(sep) || !last ? mask : sep + mask;
}
