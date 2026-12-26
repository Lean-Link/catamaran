// A PDF's pages for the review pane (review.js), drawn by pdf.js onto canvases.
//
// pdf.js is vendored in src/vendor/pdfjs (Apache-2.0, see its README) and loaded only when
// the first PDF is shown, so nothing here costs anything until then.
//
// Nothing of a PDF runs:
// - a PDF's own JavaScript needs pdf.js's scripting engine (pdf.sandbox, quickjs), which is
//   not shipped, and the viewer that would drive it isn't either;
// - the pages are pixels on a canvas: no link, form field or other element of the file gets
//   onto the page (annotations are painted as they look, nothing more);
// - XFA forms are off, WebAssembly is off (the app's content security policy forbids it and
//   eval alike), and the bytes are handed over: pdf.js fetches nothing of the file itself;
// - the PDF is read in a worker that is thrown away with the document, so a file that makes
//   it spin ends with the next move of the cursor.

import { el } from "./dialog.js";
import { zoomStep } from "./listerselect.js";
import { PDF_MAX_PAGES, pdfCanvas, pdfFitScale, zoomText } from "./review-text.js";

const VENDOR = new URL("./vendor/pdfjs/", import.meta.url).href;

let library = null;
/** pdf.js, loaded on first use. */
async function pdfjs() {
  if (!library) {
    const lib = await import("./vendor/pdfjs/pdf.min.mjs");
    lib.GlobalWorkerOptions.workerSrc = `${VENDOR}pdf.worker.min.mjs`;
    library = lib;
  }
  return library;
}

/**
 * Opens a PDF from its bytes and lays its pages out in `body`; a page is drawn when it comes
 * near the visible part and dropped again when it is far away. Throws what pdf.js throws
 * (PasswordException, InvalidPDFException…) when the file can't be opened.
 *
 * `alive()` says whether this PDF is still the one to show: when the cursor has moved on
 * meanwhile, nothing is put into `body` and null comes back.
 *
 * Returns { pages, more, act(what), label(), page(), destroy() }:
 * - pages: the document's page count; more: how many of them are not laid out;
 * - act("zoomin" | "zoomout" | "fit"): as for pictures; "fit" switches between the pane's
 *   width and 100 %;
 * - label(): the zoom for the head ("Fit (83 %)");
 * - page(): the number of the first page in view;
 * - onChange(): called when the page in view or the zoom changed.
 */
export async function openPdf({ bytes, body, alive = () => true, onChange = () => {} }) {
  const { getDocument, AnnotationMode, VerbosityLevel } = await pdfjs();
  const loading = getDocument({
    data: bytes,
    useWasm: false,
    wasmUrl: VENDOR,
    enableXfa: false,
    disableWorkerRendering: true,
    stopAtErrors: false,
    maxImageSize: 64 * 1024 * 1024,
    verbosity: VerbosityLevel.ERRORS,
  });
  let doc;
  try {
    doc = await loading.promise;
  } catch (err) {
    loading.destroy().catch(() => {});
    throw err;
  }

  let dead = false;
  let zoom = null; // null: the pane's width
  let scale = 1;
  const count = doc.numPages;
  const shown = Math.min(count, PDF_MAX_PAGES);
  let first;
  try {
    first = (await doc.getPage(1)).getViewport({ scale: 1 });
  } catch (err) {
    loading.destroy().catch(() => {});
    throw err;
  }

  if (!alive()) {
    loading.destroy().catch(() => {});
    return null;
  }

  const list = el("div", { className: "rv-pages" });
  const pages = Array.from({ length: shown }, (_, i) => {
    const box = el("div", { className: "rv-page" });
    box.dataset.page = String(i + 1);
    list.append(box);
    return { n: i + 1, box, width: first.width, height: first.height, near: false, run: 0, task: null, drawn: null };
  });
  const byBox = new Map(pages.map((p) => [p.box, p]));

  function size(p) {
    const { css } = pdfCanvas(p.width, p.height, scale);
    p.box.style.width = `${css.width}px`;
    p.box.style.height = `${css.height}px`;
  }

  function drop(p) {
    p.run++;
    p.task?.cancel();
    p.task = null;
    p.drawn = null;
    p.box.replaceChildren();
  }

  async function draw(p) {
    const my = ++p.run;
    p.task?.cancel();
    p.task = null;
    const want = scale;
    try {
      const page = await doc.getPage(p.n);
      if (dead || my !== p.run) return;
      const base = page.getViewport({ scale: 1 });
      if (base.width !== p.width || base.height !== p.height) {
        p.width = base.width;
        p.height = base.height;
        size(p);
      }
      const { css, ratio } = pdfCanvas(p.width, p.height, want, window.devicePixelRatio);
      const viewport = page.getViewport({ scale: want * ratio });
      const canvas = el("canvas", { className: "rv-canvas", width: Math.ceil(viewport.width), height: Math.ceil(viewport.height) });
      canvas.style.width = `${css.width}px`;
      canvas.style.height = `${css.height}px`;
      const task = page.render({ canvas, viewport, annotationMode: AnnotationMode.ENABLE, background: "#ffffff" });
      p.task = task;
      await task.promise;
      if (dead || my !== p.run) return;
      p.task = null;
      p.drawn = want;
      p.box.replaceChildren(canvas);
    } catch (err) {
      if (dead || my !== p.run || err?.name === "RenderingCancelledException") return;
      p.task = null;
      p.box.replaceChildren(el("div", { className: "rv-pagefail", textContent: "This page can't be drawn." }));
    }
  }

  const near = new IntersectionObserver((entries) => {
    for (const e of entries) {
      const p = byBox.get(e.target);
      if (!p || dead) continue;
      p.near = e.isIntersecting;
      if (p.near && p.drawn !== scale) draw(p);
      else if (!p.near) drop(p);
    }
  }, { root: body, rootMargin: "150% 0px" });

  /** Sizes every page for the zoom and draws the ones near the visible part again. */
  function layout() {
    const next = zoom ?? pdfFitScale(first.width, body.clientWidth);
    if (next === scale && pages[0].box.style.width) return;
    const at = body.scrollHeight > 0 ? body.scrollTop / body.scrollHeight : 0;
    scale = next;
    for (const p of pages) size(p);
    body.scrollTop = at * body.scrollHeight;
    for (const p of pages) if (p.near) draw(p);
    onChange();
  }

  let lastPage = 1;
  function page() {
    const top = body.scrollTop + body.clientHeight / 3;
    let lo = 0;
    let hi = pages.length - 1;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (pages[mid].box.offsetTop <= top) lo = mid;
      else hi = mid - 1;
    }
    return pages[lo]?.n ?? 1;
  }
  const onScroll = () => {
    const now = page();
    if (now === lastPage) return;
    lastPage = now;
    onChange();
  };

  let frame = 0;
  const fitter = new ResizeObserver(() => {
    if (zoom !== null || dead) return;
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(layout);
  });

  const out = [list];
  if (count > shown) out.push(el("div", { className: "rv-note", textContent: `Only the first ${shown.toLocaleString("en-US")} of ${count.toLocaleString("en-US")} pages are shown. F3 shows it in the Lister (key 8: Explorer's preview).` }));
  body.classList.add("rv-pdf");
  body.replaceChildren(...out);
  layout();
  for (const p of pages) near.observe(p.box);
  fitter.observe(body);
  body.addEventListener("scroll", onScroll, { passive: true });

  return {
    pages: count,
    more: count - shown,
    page,
    label: () => zoomText(scale, zoom === null),
    fitted: () => zoom === null,
    act(what) {
      if (dead) return false;
      if (what === "fit") zoom = zoom === null ? 1 : null;
      else if (what === "zoomin" || what === "zoomout") zoom = zoomStep(scale, what === "zoomin" ? 1 : -1);
      else return false;
      layout();
      onChange();
      return true;
    },
    destroy() {
      if (dead) return;
      dead = true;
      cancelAnimationFrame(frame);
      near.disconnect();
      fitter.disconnect();
      body.removeEventListener("scroll", onScroll);
      body.classList.remove("rv-pdf");
      for (const p of pages) p.task?.cancel();
      loading.destroy().catch(() => {});
    },
  };
}
