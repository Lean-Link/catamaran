// File masks of the panels' filter, Num +/- and the view mode rules ("*.jpg;*.png", "*.* | *.bak").

const glob = (m) => m.replace(/[.+^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*").replace(/\?/g, ".");

const maskCache = new Map();
/**
 * A file mask as a case-insensitive RegExp: "*.pdf", "*.jpg;*.png", and as in the original,
 * masks after "|" are left out: "*.* | *.bak *.tmp" is everything except backups and temp files.
 * "*.*" and "*" match everything, also names without a dot.
 */
export function maskRegex(mask) {
  if (!maskCache.has(mask)) {
    const alternatives = (text) => {
      const parts = text.split(/[;\s]+/).filter(Boolean);
      if (!parts.length || parts.some((m) => m === "*" || m === "*.*")) return ".*";
      return parts.map(glob).join("|");
    };
    const [include, exclude = ""] = mask.split("|");
    const keep = alternatives(include);
    const skip = exclude.trim() ? `(?!(?:${alternatives(exclude)})$)` : "";
    maskCache.set(mask, !skip && keep === ".*" ? /^/ : new RegExp(`^${skip}(?:${keep})$`, "i"));
  }
  return maskCache.get(mask);
}

/**
 * Whether a folder matches folder masks separated by ";": `C:\Photos` is that folder, `C:\Photos\*`
 * the folder and everything below, `*\music\*` any folder named music and what's in it.
 */
export function folderMatches(masks, path) {
  if (path.startsWith("/")) {
    // A Unix folder: `/` between folders, and the case of its names counts.
    const unix = path.replace(/\/+$/, "");
    return masks.split(";").map((m) => m.trim()).filter(Boolean)
      .some((m) => new RegExp(`^${glob(m.replace(/([^/])\/+$/, "$1"))}$`).test(m.endsWith("*") ? `${unix}/` : unix));
  }
  const own = path.replace(/\//g, "\\").replace(/\\+$/, "");
  return masks.split(";").map((m) => m.trim().replace(/\//g, "\\")).filter(Boolean)
    .some((m) => new RegExp(`^${glob(m.replace(/([^\\])\\+$/, "$1"))}$`, "i").test(m.endsWith("*") ? `${own}\\` : own));
}
