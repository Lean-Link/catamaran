// Pure helpers of the review pane (review.js): what kind of preview a file gets, and the
// lines and texts it shows. No page, no backend: tested in tests/review.test.mjs.

/** Files shown as rendered Markdown. */
export const MARKDOWN_NAME = /\.(md|markdown|mdown|mkd)$/i;

/** Most lines of a text the pane puts on the page. */
export const MAX_LINES = 5000;

/**
 * Which preview a file gets: "pdf", "image", "markdown", "text" or "binary".
 * `view` is the viewer's view_open result ({ kind: "text" | "binary" | "image" }).
 */
export function kindOf(name, view) {
  if (/\.pdf$/i.test(name)) return "pdf";
  if (view?.kind === "image") return "image";
  if (view?.kind !== "text") return "binary";
  return MARKDOWN_NAME.test(name) ? "markdown" : "text";
}

/** A text as lines for the numbered view: at most `max`; `cut` says that there were more. */
export function numbered(text, max = MAX_LINES) {
  const lines = String(text).split(/\r\n|\r|\n/);
  if (lines.length > 1 && lines[lines.length - 1] === "") lines.pop(); // the end of the last line
  return lines.length > max ? { lines: lines.slice(0, max), cut: true } : { lines, cut: false };
}

/**
 * The rows of a comparison (compare_files) as one column, like a patch: unchanged lines once,
 * and of each changed block first this file's lines, then the other file's.
 * Returns [{ kind: "same" | "mine" | "theirs", mine, theirs, text }] (line numbers or null).
 */
export function diffRows(rows) {
  const out = [];
  let mine = [], theirs = [];
  const flush = () => {
    out.push(...mine, ...theirs);
    mine = [];
    theirs = [];
  };
  for (const r of rows) {
    if (r.kind === "same") {
      flush();
      out.push({ kind: "same", mine: r.leftLine ?? null, theirs: r.rightLine ?? null, text: r.left ?? r.right ?? "" });
      continue;
    }
    if (r.left != null) mine.push({ kind: "mine", mine: r.leftLine ?? null, theirs: null, text: r.left });
    if (r.right != null) theirs.push({ kind: "theirs", mine: null, theirs: r.rightLine ?? null, text: r.right });
  }
  flush();
  return out;
}

/** One sentence on how two files differ; `size` formats a byte count. */
export function diffVerdict(result, size) {
  if (result.identical) return "The two files are identical.";
  if (!result.text) {
    const at = result.firstDifference != null ? `first at byte ${result.firstDifference.toLocaleString("en-US")}` : "in their content";
    return `The files differ, ${at} (${size(result.leftSize)} here, ${size(result.rightSize)} there). They aren't text, or too big for a line-by-line view.`;
  }
  return `${result.changes} difference${result.changes === 1 ? "" : "s"}.${result.truncated ? " Only the first 20,000 lines are shown." : ""}`;
}

/** A folder's numbers in one line. */
export function folderText(summary, size) {
  const n = (count, one, many) => `${count.toLocaleString("en-US")} ${count === 1 ? one : many}`;
  const parts = [n(summary.files, "file", "files"), n(summary.folders, "folder", "folders"), size(summary.bytes)];
  let text = (summary.partial ? "At least " : "") + parts.join(", ");
  if (summary.hidden) text += `; ${n(summary.hidden, "hidden item", "hidden items")} not counted`;
  if (summary.unreadable) text += `; ${n(summary.unreadable, "item", "items")} couldn't be read`;
  return text + ".";
}

/** The folder's items with their share of the biggest one (0..1), for the bars. */
export function folderRows(summary) {
  const most = Math.max(1, ...summary.items.map((i) => i.size));
  return summary.items.map((i) => ({ ...i, share: i.size / most }));
}

/** What a PDF says about itself, as lines. */
export function pdfLines(info, size) {
  if (!info.version) return ["The file doesn't start like a PDF.", size(info.size)];
  const lines = [`PDF document, version ${info.version}`, size(info.size)];
  if (info.pages != null) lines.push(`${info.pages.toLocaleString("en-US")} page${info.pages === 1 ? "" : "s"}`);
  if (info.encrypted) lines.push("Protected (password or usage rights)");
  return lines;
}

/** Most pages of a PDF the pane lays out; the rest is named in a note. */
export const PDF_MAX_PAGES = 500;

/** Most pixels of one page's canvas (about 64 MB of memory): larger pages are drawn coarser. */
export const PDF_MAX_PIXELS = 16_000_000;

/**
 * Whether a PDF's pages are drawn, and if not, why. `info`: review_pdf's facts; `o`: Options >
 * Review Panel ({ pdfPages, pdfMb }). Returns { draw: true } or { draw: false, note }.
 */
export function pdfPlan(info, o) {
  if (!info.version) return { draw: false, note: "" };
  const lister = "F3 shows it in the Lister (key 8: Explorer's preview).";
  if (o.pdfPages === false) return { draw: false, note: `Drawing a PDF's pages is switched off (Options > Review Panel). ${lister}` };
  const mb = Math.max(1, Number(o.pdfMb) || 64);
  if (info.size > mb * 1024 * 1024) return { draw: false, note: `The file is larger than ${mb} MB (Options > Review Panel), so its pages aren't drawn. ${lister}` };
  return { draw: true };
}

/** The scale at which a page `width` points wide fills a pane `paneWidth` pixels wide. */
export function pdfFitScale(width, paneWidth, pad = 24) {
  if (!(width > 0) || !(paneWidth > pad)) return 1;
  return Math.min(8, Math.max(0.1, (paneWidth - pad) / width));
}

/**
 * A page's size on the page (CSS pixels) and the factor its canvas is finer than that:
 * the screen's own (`dpr`), less when the canvas would pass PDF_MAX_PIXELS.
 */
export function pdfCanvas(width, height, scale, dpr = 1, maxPixels = PDF_MAX_PIXELS) {
  const css = { width: Math.max(1, Math.round(width * scale)), height: Math.max(1, Math.round(height * scale)) };
  const fine = Math.max(1, Math.min(3, dpr || 1));
  const ratio = Math.min(fine, Math.sqrt(maxPixels / (css.width * css.height)));
  return { css, ratio, pixels: { width: Math.max(1, Math.floor(css.width * ratio)), height: Math.max(1, Math.floor(css.height * ratio)) } };
}

/** Why pdf.js could not open or draw a PDF, as one line. */
export function pdfProblem(err) {
  const name = err?.name ?? "";
  if (name === "PasswordException") return "The PDF is protected by a password, so its pages can't be drawn here.";
  if (name === "InvalidPDFException" || name === "FormatError") return "The file is damaged or not a PDF, so its pages can't be drawn.";
  const text = typeof err === "string" ? err : err?.message ?? String(err);
  return `The pages can't be drawn: ${text}`;
}

/** "Page 3 of 12 · 1.2 MB" for the pane's head; `more` pages are not laid out. */
export function pdfMeta(page, pages, sizeText) {
  const count = `${pages.toLocaleString("en-US")} page${pages === 1 ? "" : "s"}`;
  return `${pages > 1 ? `Page ${page.toLocaleString("en-US")} of ${pages.toLocaleString("en-US")}` : count} · ${sizeText}`;
}

/** The zoom shown between the − and + buttons. */
export function zoomText(scale, fit) {
  const pct = `${Math.round(scale * 100)} %`;
  return fit ? `Fit (${pct})` : pct;
}

/** The name at the end of a path or of a title such as "archive.zip\\docs\\a.md". */
export function baseName(path) {
  return String(path).replace(/[\\/]+$/, "").split(/[\\/]/).pop() ?? "";
}
