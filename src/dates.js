// The Date column's "Windows setting": the order of day, month and year and the separator
// between them come from the user's Windows short-date pattern; the parts are always numbers
// (two-digit day and month, four-digit year) and the time is 24-hour hh:mm.

/**
 * Order and separator from a Windows short-date pattern such as "dd-MMM-yy" or "M/d/yyyy":
 * `{ order: "dmy", sep: "-" }`. Null when the pattern doesn't name all three parts.
 */
export function dateStyle(pattern) {
  const p = String(pattern ?? "").replace(/'[^']*'/g, ""); // quoted text is literal
  let order = "";
  for (const c of p) {
    const k = { d: "d", M: "m", y: "y" }[c];
    if (k && !order.includes(k)) order += k;
  }
  const sep = p.match(/[dMy]+([^dMyg]+?)[dMy]/)?.[1];
  if (order.length !== 3 || !sep) return null;
  return { order, sep: sep.trim() || " " };
}

/** "21-12-2026 17:18" for the given parts in the given style. */
export function formatWithStyle(d, style) {
  const pad2 = (n) => String(n).padStart(2, "0");
  const parts = { d: pad2(d.getDate()), m: pad2(d.getMonth() + 1), y: String(d.getFullYear()) };
  const date = [...style.order].map((k) => parts[k]).join(style.sep);
  return `${date} ${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
}
