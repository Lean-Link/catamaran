// The review pane: Quick View's review mode (Show > Review Panel, Ctrl+Shift+V). The other
// panel shows the item under the cursor the way it is meant to be read:
// - Markdown rendered (markdown.js), or its source with line numbers;
// - pictures, fitted to the pane or zoomed;
// - text and code with line numbers;
// - folders: what is in them and their biggest items;
// - PDFs: their pages, drawn by pdf.js (review-pdf.js), or what the file says about itself;
// - Differences: against the file of the same name in the folder this panel showed before.
//
// It never takes the keyboard: the arrow keys stay in the file panel, and what the pane can do
// is on its buttons and in commands (main.js: reviewdiff, reviewsource, reviewzoomin, …).
// Nothing of a previewed file runs: text goes onto the page as text, Markdown through
// markdown.js's fixed tags, pictures through <img> (which runs no script, also not an SVG's),
// a PDF's pages as pixels on canvases (review-pdf.js says why no script of it can run), and
// no file is put into a frame.
//
// createReview() returns the same { root, load, message, focus, destroy } as the Lister, so
// that main.js's Quick View code drives either, plus folder() and act().

import { el } from "./dialog.js";
import { fitZoom, zoomStep } from "./listerselect.js";
import { renderMarkdown } from "./markdown.js";
import { openPdf } from "./review-pdf.js";
import { MAX_LINES, baseName, diffRows, diffVerdict, folderRows, folderText, kindOf, numbered, pdfLines, pdfMeta, pdfPlan, pdfProblem, zoomText } from "./review-text.js";

/** A button that never takes the keyboard from the file panel. */
function tool(text, title, onClick) {
  const b = el("button", { type: "button", className: "rv-tool", textContent: text, title, tabIndex: -1 });
  b.addEventListener("click", onClick);
  return b;
}

/**
 * - call: the command bridge (Tauri invoke or the demo backend)
 * - options(): { maxKb, seconds, top, markdown, wrap, pdfPages, pdfMb } from Options > Review Panel
 * - formatSize(bytes): "1.2 MB"
 * - onState(): the pane's buttons changed (main.js updates its menu ticks)
 */
export function createReview({ call, options, formatSize, onState = () => {} }) {
  const title = el("span", { className: "rv-title" });
  const meta = el("span", { className: "rv-meta" });
  const tools = el("span", { className: "rv-tools" });
  const body = el("div", { className: "rv-body" });
  const root = el("div", { className: "review-pane" }, el("div", { className: "rv-head" }, title, meta, tools), body);

  let token = 0; // bumped by every load: an answer that arrives late is dropped
  let closed = false;
  let current = null; // { file, kind } or { folder }
  let diff = false; // show the differences when the other folder has the file
  let source = false; // Markdown as its source
  let zoom = null; // pictures: null fits the pane, else the scale
  let picture = null; // { img, url, width, height }
  let pdf = null; // the open PDF (review-pdf.js), or null
  let counting = false;

  // Clicks must not move the keyboard out of the file panel; the scroll bars still work.
  root.addEventListener("mousedown", (e) => e.preventDefault());

  const say = (text, className = "rv-msg") => el("div", { className, textContent: text });
  const raw = (tag, className, text) => el(tag, { raw: true, className, textContent: text });

  function dropPicture() {
    if (picture?.url.startsWith("blob:")) URL.revokeObjectURL(picture.url);
    picture = null;
    pdf?.destroy();
    pdf = null;
  }

  function stopCount() {
    if (!counting) return;
    counting = false;
    Promise.resolve(call("review_cancel")).catch(() => {});
  }

  function begin(heading) {
    stopCount();
    dropPicture();
    title.textContent = heading;
    title.title = heading;
    meta.textContent = "";
    tools.replaceChildren();
    body.className = "rv-body";
    body.scrollTop = 0;
    body.scrollLeft = 0;
    return ++token;
  }

  function message(text, heading = "") {
    current = null;
    begin(heading);
    body.replaceChildren(say(text));
    onState();
  }

  /** The buttons for what is shown. */
  function showTools(kind, twin) {
    const list = [];
    if (kind === "markdown" || kind === "source") {
      const b = tool("Source", "Markdown as written, or rendered", () => act("source"));
      b.classList.toggle("on", kind === "source");
      list.push(b);
    }
    if (kind === "image" || kind === "pages") {
      list.push(tool("−", "Smaller", () => act("zoomout")));
      list.push(el("span", { className: "rv-zoom", textContent: kind === "pages" ? pdf?.label() ?? "" : "" }));
      list.push(tool("+", "Larger", () => act("zoomin")));
      const fit = kind === "pages"
        ? tool("Fit", "Fit the pages to the pane's width, or show them at their own size", () => act("fit"))
        : tool("Fit", "Fit the picture to the pane, or show it at its own size", () => act("fit"));
      fit.classList.add("rv-fit");
      fit.classList.toggle("on", kind === "pages" ? pdf?.fitted() ?? true : zoom === null);
      list.push(fit);
    }
    if (twin || kind === "diff") {
      const b = tool("Differences", "Differences against the file of the same name in the other folder", () => act("diff"));
      b.classList.toggle("on", kind === "diff");
      list.push(b);
    }
    tools.replaceChildren(...list);
  }

  /** Text with line numbers. */
  function numberedView(text, truncated) {
    const { lines, cut } = numbered(text);
    const wrap = options().wrap;
    const frag = document.createDocumentFragment();
    lines.forEach((line, i) => frag.append(el("div", { className: "rv-line" }, raw("span", "rv-ln", String(i + 1)), raw("span", "rv-tx", line))));
    const box = el("div", { className: wrap ? "rv-text wrap" : "rv-text" });
    box.style.setProperty("--ln", `${String(lines.length).length + 1}ch`);
    box.append(frag);
    const out = [box];
    if (cut || truncated) out.push(say(`Only the first ${lines.length.toLocaleString("en-US")} lines are shown. F3 shows the whole file.`, "rv-note"));
    return out;
  }

  function applyZoom() {
    if (!picture) return;
    const { img, width, height } = picture;
    const pad = 16;
    const scale = zoom ?? fitZoom(width, height, body.clientWidth - pad, body.clientHeight - pad);
    img.style.width = `${Math.max(1, Math.round(width * scale))}px`;
    img.style.height = `${Math.max(1, Math.round(height * scale))}px`;
    const label = tools.querySelector(".rv-zoom");
    if (label) label.textContent = zoomText(scale, zoom === null);
    picture.scale = scale;
  }

  const fitter = new ResizeObserver(() => { if (zoom === null) applyZoom(); });
  fitter.observe(body);

  // Ctrl + wheel zooms a picture; a double click switches between fitted and its own size.
  body.addEventListener("wheel", (e) => {
    if (!(picture || pdf) || !e.ctrlKey) return;
    e.preventDefault();
    act(e.deltaY < 0 ? "zoomin" : "zoomout");
  }, { passive: false });
  body.addEventListener("dblclick", () => { if (picture || pdf) act("fit"); });
  // Dragging moves a picture, or a PDF's pages, larger than the pane.
  body.addEventListener("pointerdown", (e) => {
    if (e.button !== 0 || !(picture ? e.target === picture.img : pdf && e.target.closest?.(".rv-page"))) return;
    const from = { x: e.clientX, y: e.clientY, left: body.scrollLeft, top: body.scrollTop };
    const move = (m) => {
      body.scrollLeft = from.left - (m.clientX - from.x);
      body.scrollTop = from.top - (m.clientY - from.y);
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  });

  async function showDiff(file, my) {
    showTools("diff", true);
    body.replaceChildren(say("Comparing…"));
    const result = await call("compare_files", { left: file.path, right: file.twin });
    if (my !== token) return;
    const where = file.twin.slice(0, file.twin.length - baseName(file.twin).length);
    const head = el("div", { className: "rv-diffhead" },
      el("div", {}, say(diffVerdict(result, formatSize), "rv-verdict")),
      el("div", { className: "rv-legend" }, el("span", { className: "rv-mine", textContent: "This file" }), " ", el("span", { className: "rv-theirs", textContent: "The file in" }), " ", raw("span", "rv-where", where)));
    const out = [head];
    if (result.text && !result.identical) {
      const rows = diffRows(result.rows);
      const box = el("div", { className: options().wrap ? "rv-text rv-diff wrap" : "rv-text rv-diff" });
      box.style.setProperty("--ln", `${String(rows.length).length + 1}ch`);
      const frag = document.createDocumentFragment();
      for (const r of rows.slice(0, MAX_LINES)) {
        frag.append(el("div", { className: `rv-line rv-${r.kind}` },
          raw("span", "rv-ln", r.mine == null ? "" : String(r.mine)), raw("span", "rv-ln", r.theirs == null ? "" : String(r.theirs)),
          raw("span", "rv-sign", r.kind === "mine" ? "−" : r.kind === "theirs" ? "+" : " "), raw("span", "rv-tx", r.text)));
      }
      box.append(frag);
      out.push(box);
      if (rows.length > MAX_LINES) out.push(say(`Only the first ${MAX_LINES.toLocaleString("en-US")} lines are shown. Files > Compare By Content shows all of them.`, "rv-note"));
    }
    body.replaceChildren(...out);
    // Start at the first difference.
    body.querySelector(".rv-mine, .rv-theirs")?.scrollIntoView({ block: "center" });
  }

  /**
   * Shows a file. `file`: { path (what is read), title (what is shown), twin (the path of the
   * file of the same name in the other folder, or null) }.
   */
  async function load(file) {
    current = { file, kind: null };
    const name = baseName(file.title);
    const my = begin(file.title);
    body.replaceChildren();
    try {
      if (diff && file.twin) {
        current.kind = "diff";
        onState();
        return await showDiff(file, my);
      }
      const view = /\.pdf$/i.test(name) ? null : await call("view_open", { path: file.path });
      if (my !== token) return;
      const kind = kindOf(name, view);
      current.kind = kind === "markdown" && (source || !options().markdown) ? "source" : kind;
      onState();
      if (view) meta.textContent = formatSize(view.size);

      if (kind === "pdf") {
        const info = await call("review_pdf", { path: file.path });
        if (my !== token) return;
        showTools("pdf", file.twin);
        meta.textContent = formatSize(info.size);
        // What the file says about itself: shown while the pages load, and when they can't be drawn.
        const facts = (note) => body.replaceChildren(el("div", { className: "rv-facts" },
          ...pdfLines(info, formatSize).map((line, i) => say(line, i ? "rv-fact" : "rv-fact rv-first")),
          note ? say(note, "rv-note") : null));
        const plan = pdfPlan(info, options());
        if (!plan.draw) return facts(plan.note);
        facts("Opening the pages…");
        try {
          const bytes = await call("view_bytes", { path: file.path, offset: 0, len: info.size });
          if (my !== token) return;
          const sizeText = formatSize(info.size);
          const opened = await openPdf({
            bytes: new Uint8Array(bytes),
            body,
            alive: () => my === token,
            onChange: () => {
              if (my !== token || !pdf) return;
              meta.textContent = pdfMeta(pdf.page(), pdf.pages, sizeText);
              const label = tools.querySelector(".rv-zoom");
              if (label) label.textContent = pdf.label();
              tools.querySelector(".rv-fit")?.classList.toggle("on", pdf.fitted());
            },
          });
          if (!opened) return;
          pdf = opened;
          current.kind = "pages";
          showTools("pages", file.twin);
          meta.textContent = pdfMeta(pdf.page(), pdf.pages, sizeText);
          onState();
        } catch (err) {
          if (my === token) facts(pdfProblem(err));
        }
        return;
      }

      if (kind === "image") {
        const url = await call("view_image_url", { path: file.path });
        if (my !== token) {
          if (url.startsWith("blob:")) URL.revokeObjectURL(url);
          return;
        }
        const img = el("img", { className: "rv-img", alt: "", draggable: false });
        img.addEventListener("load", () => {
          if (my !== token) return;
          picture = { img, url, width: img.naturalWidth, height: img.naturalHeight };
          meta.textContent = `${img.naturalWidth} × ${img.naturalHeight} · ${formatSize(view.size)}`;
          showTools("image", file.twin);
          applyZoom();
        });
        img.addEventListener("error", () => { if (my === token) body.replaceChildren(say("The picture can't be shown.")); });
        picture = { img, url, width: 0, height: 0 };
        body.classList.add("rv-picture");
        body.replaceChildren(img);
        img.src = url;
        return;
      }

      if (kind === "binary") {
        showTools("binary", file.twin);
        body.replaceChildren(say("Not text and not a picture. F3 shows it in the Lister (binary or hex)."));
        return;
      }

      const head = await call("review_text", { path: file.path, maxBytes: Math.max(16, options().maxKb) * 1024 });
      if (my !== token) return;
      if (!head.isText) {
        showTools("binary", file.twin);
        body.replaceChildren(say("Not text and not a picture. F3 shows it in the Lister (binary or hex)."));
        return;
      }
      showTools(current.kind, file.twin);
      if (current.kind === "markdown") {
        const out = [renderMarkdown(head.text)];
        if (head.truncated) out.push(say("Only the start of the file is shown. F3 shows the whole file.", "rv-note"));
        body.replaceChildren(...out);
      } else {
        body.replaceChildren(...numberedView(head.text, head.truncated));
      }
    } catch (err) {
      if (my === token) body.replaceChildren(say(typeof err === "string" ? err : err?.message ?? String(err)));
    }
  }

  /** Shows a folder: its numbers and biggest items. `skipHidden`: as the panels show it. */
  async function folder(path, skipHidden) {
    current = { folder: path };
    const my = begin(path);
    onState();
    body.replaceChildren(say("Counting…"));
    counting = true;
    try {
      const o = options();
      const summary = await call("review_folder", { path, skipHidden, top: o.top, seconds: o.seconds });
      if (my !== token) return;
      counting = false;
      meta.textContent = formatSize(summary.bytes);
      const rows = folderRows(summary).map((r) => {
        const bar = el("span", { className: "rv-bar" });
        bar.style.width = `${Math.round(r.share * 100)}%`;
        return el("div", { className: r.dir ? "rv-item rv-dir" : "rv-item" },
          raw("span", "rv-name", r.dir ? `[${r.name}]` : r.name),
          el("span", { className: "rv-size", textContent: formatSize(r.size) }),
          el("span", { className: "rv-track" }, bar));
      });
      const out = [say(folderText(summary, formatSize), "rv-verdict")];
      if (summary.partial) out.push(say(`Counting stopped after ${o.seconds} s (Options > Review Panel); the Space Map (Ctrl+Shift+Q) counts everything.`, "rv-note"));
      if (rows.length) out.push(el("div", { className: "rv-items" }, ...rows));
      else out.push(say("The folder is empty.", "rv-note"));
      if (summary.more) out.push(say(`… and ${summary.more.toLocaleString("en-US")} smaller item(s), together ${formatSize(summary.moreBytes)}.`, "rv-note"));
      body.replaceChildren(...out);
    } catch (err) {
      if (my === token) body.replaceChildren(say(typeof err === "string" ? err : err?.message ?? String(err)));
    }
  }

  /**
   * A command from a button or from main.js: "diff", "source", "fit", "zoomin", "zoomout",
   * "down", "up". Returns false when it doesn't apply to what is shown.
   */
  function act(what) {
    if (closed) return false;
    const file = current?.file;
    switch (what) {
      case "diff":
        diff = !diff;
        if (file) load(file);
        onState();
        return true;
      case "source":
        source = !source;
        if (file && (current.kind === "markdown" || current.kind === "source")) load(file);
        onState();
        return true;
      case "fit":
        if (pdf) return pdf.act("fit");
        if (!picture?.width) return false;
        zoom = zoom === null ? 1 : null;
        showTools("image", file?.twin);
        applyZoom();
        return true;
      case "zoomin":
      case "zoomout": {
        if (pdf) return pdf.act(what);
        if (!picture?.width) return false;
        zoom = zoomStep(picture.scale ?? 1, what === "zoomin" ? 1 : -1);
        showTools("image", file?.twin);
        applyZoom();
        return true;
      }
      case "down":
      case "up":
        body.scrollBy({ top: (what === "down" ? 1 : -1) * Math.max(40, body.clientHeight - 40) });
        return true;
      default:
        return false;
    }
  }

  return {
    root,
    load,
    message,
    folder,
    act,
    /** { diff, source }: what the commands' ticks show. */
    state: () => ({ diff, source, kind: current?.kind ?? (current?.folder ? "folder" : null) }),
    focus() {}, // the keyboard stays in the file panel
    destroy() {
      closed = true;
      token++;
      stopCount();
      dropPicture();
      fitter.disconnect();
    },
  };
}
