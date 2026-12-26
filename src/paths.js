// Folder paths of both kinds: Windows (`C:\Users\me`, `\\server\share\x`) and Unix
// (`/home/me`), for the builds on macOS and Linux. Pure functions, tested by
// tests/paths.test.mjs: for Windows paths every result is what main.js gave before.

/** A Unix path: it starts at `/` (and isn't a Windows `\\server` or `C:` path). */
export const isUnixPath = (path) => typeof path === "string" && path.startsWith("/");

/** The separator a path is written with. */
export const sepOf = (path) => (isUnixPath(path) || (typeof path === "string" && !path.includes("\\") && path.includes("/")) ? "/" : "\\");

/** `dir` with `name` behind it. */
export function joinPath(dir, name) {
  const sep = dir.includes("\\") ? "\\" : "/";
  return dir.endsWith(sep) ? dir + name : dir + sep + name;
}

/** The folder above `path`; a root stays itself (`C:\`, `/`). */
export function parentDir(path) {
  if (isUnixPath(path)) {
    const trimmed = path.replace(/\/+$/, "");
    const cut = trimmed.lastIndexOf("/");
    return cut <= 0 ? "/" : trimmed.slice(0, cut);
  }
  const trimmed = path.replace(/[\\/]+$/, "");
  const cut = trimmed.lastIndexOf("\\");
  const parent = cut === -1 ? trimmed : trimmed.slice(0, cut);
  return /^[a-z]:$/i.test(parent) ? `${parent}\\` : parent;
}

/**
 * Whether two paths name the same folder. Windows paths ignore case and a trailing
 * separator; Unix paths keep their case (their file systems usually tell `A` from `a`).
 */
export function samePath(a, b) {
  if (isUnixPath(a) || isUnixPath(b)) {
    const norm = (s) => (s ?? "").replace(/\/+$/, "") || "/";
    return norm(a) === norm(b);
  }
  const norm = (s) => (s ?? "").replace(/[\\/]+$/, "").toLowerCase();
  return norm(a) === norm(b);
}

/**
 * Resolves what was typed after `cd` against the folder `base`: absolute, root-relative or
 * relative, with `.` and `..` folded. `rootOf(path)`: the drive root of a Windows path
 * (`C:\`), used for an argument that starts with one separator. Nothing left: `base`.
 */
export function resolvePath(base, arg, rootOf) {
  if (isUnixPath(base) && !/^[a-z]:/i.test(arg) && !arg.startsWith("\\\\")) {
    const path = arg.startsWith("/") ? arg : `${base}/${arg}`;
    const out = [];
    for (const part of path.split("/")) {
      if (!part || part === ".") continue;
      if (part === "..") out.pop();
      else out.push(part);
    }
    return `/${out.join("/")}`;
  }
  let path;
  if (/^[a-z]:/i.test(arg)) path = arg.length === 2 ? `${arg}\\` : arg;
  else if (arg.startsWith("\\\\")) path = arg;
  else if (/^[\\/]/.test(arg)) path = rootOf(base) + arg.slice(1);
  else path = joinPath(base, arg);
  const root = /^([a-z]:[\\/]|\\\\[^\\]+\\[^\\]+\\?)/i.exec(path)?.[1] ?? "";
  const out = [];
  for (const part of path.slice(root.length).split(/[\\/]+/)) {
    if (!part || part === ".") continue;
    if (part === "..") out.pop();
    else out.push(part);
  }
  const fixedRoot = root.replace(/\//g, "\\").replace(/^[a-z]:/, (d) => d.toUpperCase());
  return fixedRoot + out.join("\\") || base;
}

/**
 * Where the separator before a path's last name is (one at the very end doesn't count); -1
 * when there is none. A Unix path is cut at `/` only: `\` can be part of a name there.
 */
export function lastSep(path) {
  return isUnixPath(path) ? path.replace(/\/+$/, "").lastIndexOf("/") : path.replace(/[\\/]+$/, "").lastIndexOf("\\");
}

/** A path's last name as it is written: `C:\a\b.txt` and `/a/b.txt` give `b.txt`. */
export const lastName = (path) => path.slice(lastSep(path) + 1);

/** A path's folder and last name: `C:\a.txt` gives [`C:\`, `a.txt`], `/a.txt` gives [`/`, `a.txt`]. */
export function splitLast(path) {
  const cut = lastSep(path);
  let dir = path.slice(0, Math.max(cut, 0));
  if (isUnixPath(path)) dir ||= "/";
  else if (/^[a-z]:$/i.test(dir)) dir += "\\";
  return [dir, path.slice(cut + 1)];
}

/**
 * A path as a key for comparing folders. Windows: lower case, `\` for `/`, no separator at the
 * end (`C:\` is `c:`). Unix: as written, without a `/` at the end (the root is the empty text).
 */
export const pathKey = (path) => (isUnixPath(path) ? path.replace(/\/+$/, "") : path.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase());

/** Whether `path` is `folder` or lies somewhere below it. */
export function isWithin(path, folder) {
  const [p, f] = [pathKey(path), pathKey(folder)];
  return p === f || p.startsWith(f + (isUnixPath(folder) ? "/" : "\\"));
}

/** The last name of a path, whatever its separators. */
export const baseName = (path) => path.replace(/[\\/]+$/, "").split(/[\\/]/).pop();

/**
 * The root a path lies on, out of the drive list's `roots`. Windows: the drive whose root
 * the path begins with, whatever the case. Unix: the mount point that is the path or the
 * nearest folder above it (`/` when no other is). None: undefined.
 */
export function volumeRootOf(path, roots) {
  if (isUnixPath(path)) {
    const inside = (root) => root === "/" || path === root || path.startsWith(root.endsWith("/") ? root : `${root}/`);
    return roots.filter((root) => isUnixPath(root) && inside(root)).sort((a, b) => b.length - a.length)[0];
  }
  return roots.find((root) => path.toUpperCase().startsWith(root.toUpperCase()));
}

/**
 * What the drive list calls a root: `[-c-]` for `C:\`, `[-/-]` for the Unix root, a mount
 * point by its label or last folder name (`[-STICK-]`), anything else as it is written.
 */
export function driveText(root, label = "") {
  const letter = /^([a-z]):/i.exec(root);
  if (letter) return `[-${letter[1].toLowerCase()}-]`;
  if (root === "/") return "[-/-]";
  if (isUnixPath(root)) return `[-${label || baseName(root)}-]`;
  return root.replace(/\\$/, "");
}
