// F3 viewer, the original's "Lister". It only ever holds the rows on screen: each page is read
// from the Rust side (viewer.rs) by byte offset, so a 500 MB file opens as fast as a small one.
//
// createLister() builds one viewer; it is shown three ways:
// - "window": in an OS window of its own (viewer.html / viewer-window.js), the default for F3;
// - "overlay": over the main window (openViewer below), for the browser demo, which has no
//   windows, and as a fallback when a window can't be opened;
// - "quick": inside the other panel (Show > Quick View Panel, Ctrl+Q), following the cursor.
//
// Keys: 1 text, 2 binary (fixed line length), 3 hex, 4 image, 5 web page without scripts
// (htmlview.js), 6 text as UTF-16, 7 text as UTF-8, 8 Explorer's preview (preview.rs, only in the
// Lister's own window); A Windows charset, S DOS charset (again: as found); W wrap; F, + and -
// image size; Ctrl+C copy, Ctrl+A select all, Ctrl+P print; F10 or Alt+letter the menu; Ctrl+F or
// F7 find, F3 / Shift+F3 next / previous hit; N / P next / previous file; arrows, PgUp/PgDn, Home/End,
// Ctrl+Home/End, the wheel and the scroll bar move; Esc or Q closes.
//
// Scrolling:
// - Text (mode 1) keeps a window of lines around the screen (viewer.rs `view_window`) and
//   slides it as it moves, reading more above or below before it is needed, so going past a
//   read chunk never shows. Files up to 10 MB are indexed in Rust, so the scroll bar maps exact
//   line numbers; larger ones map it to byte offsets, snapped to the start of a line.
// - Binary and hex (2, 3) count rows: ceil(size / bytes per row), exact for any size.
// - The scroll bar covers the whole file: drag the thumb (the page follows live), click the
//   track to page (held: repeats), and it follows the keys and the wheel.
// - The wheel: a mouse notch scrolls Options > Edit/View "lines per notch" (3; 0 = the Windows
//   setting), touchpads scroll by their pixels. Moves queue up and are never dropped.

import { el, openModal, closeModal } from "./dialog.js";
import { charsetOf, linkTarget, pageSource } from "./htmlview.js";
import { fitZoom, hexByte, hexRange, hexText, lineRange, ordered, pieces, wordAt, zoomStep } from "./listerselect.js";
import { createMenuBar } from "./menu.js";
import { showPopup } from "./popup.js";
import { MAX_LINES, printNow, printSheet, readText } from "./printing.js";
import { platformOf, unavailableCommands } from "./platform.js";

/** Off Windows: why mode 8 (Explorer's preview) can't be chosen. */
const NO_PREVIEW = unavailableCommands(platformOf(navigator.userAgent)).explorerpreview;

const MODE_NAMES = { 1: "Text", 2: "Binary", 3: "Hex", 4: "Image", 5: "HTML", 6: "Unicode", 7: "UTF-8", 8: "Preview" };
const MODES = Object.keys(MODE_NAMES).map(Number);
const HTML_MAX = 8 * 1024 * 1024; // of a web page, this much is shown
const BINARY_WIDTH = 80; // bytes per row in binary mode (the original's fixed line length)
const HEX_WIDTH = 16;
const ansi = new TextDecoder("windows-1252");

/** The 256 bytes as printable characters for the binary and hex columns, from a charset's own. */
const printable = (chars) => Array.from(chars, (c, b) => (b < 0x20 || b === 0x7f || c === "\uFFFD" || /\p{Cc}/u.test(c) ? "." : c));
const ANSI_CHARS = printable(ansi.decode(Uint8Array.from({ length: 256 }, (_, b) => b)));
let dosChars = null; // asked for once: it depends on the PC (view_charset)
const HEX = Array.from({ length: 256 }, (_, b) => b.toString(16).toUpperCase().padStart(2, "0"));

const fmtSize = (n) => n.toLocaleString("en-US").replace(/,/g, "'") + " bytes";

// Development builds (served from localhost) show how long the first page and each search
// took, so speed can be checked in the running app; release builds don't.
const DEV_TIMING = !!window.__TAURI__ && /^(localhost|127\.0\.0\.1)$/.test(location.hostname);

/**
 * Builds a viewer.
 * - call: the command bridge (Tauri invoke or the demo backend)
 * - file: { path, title } (path is what's read; title is shown, e.g. the path inside a zip)
 * - navigate(dir): N / P, resolves to the next / previous { path, title } in the panel, or null
 * - onClose(): Esc / Q / the Close button
 * - onTitle(title): the shown file changed (the window puts it in its title bar)
 * - listen: Tauri's event listener, for keys pressed inside an Explorer preview (window only)
 * - variant: "window" | "overlay" | "quick"
 * Returns { root, load(file), focus(), destroy() }; nothing is read until load() or start().
 */
export function createLister({ call, listen, file, navigate, onClose, onTitle, variant = "window", wheelLines = 3 }) {
  {
    let info = null; // view_open result
    let mode = 1;
    let wrap = false;
    let charset = "auto"; // text and binary: "auto" (as found), "ansi" or "dos"
    let top = 0; // byte offset of the first row on screen
    let mark = null; // { start, len }: the current search hit
    // Text mode: lines read so far around the screen, and which of them is at the top.
    // { lines, firstLine, lineCount (both null when not indexed), bof, eof, next }
    let win = null;
    let topIdx = 0;
    // Binary / hex: the top row, and rows read around it ({ row, width, buf }).
    let topRow = 0;
    let rowCache = null;
    let gen = 0; // bumped by every jump: a read started before it is dropped
    let systemWheelLines = 3; // Windows' lines per notch (asked once, below)
    let search = { text: "", ignoreCase: true };
    let imageUrl = null;
    let renderToken = 0;
    let sel = null; // the selection { a, b } (listerselect.js): a is where it began
    let finding = 0; // number of the search that runs, 0 when none does
    let zoom = null; // image: null fits the page (never enlarged), "fit" also enlarges, or a scale

    const title = el("h2", { className: "lister-title" });
    const meta = el("span", { className: "info" });
    const pos = el("span", { className: "lister-pos", title: "Position in the file" });
    const modeButtons = MODES.map((m) =>
      el("button", { type: "button", tabIndex: -1, innerHTML: `<kbd>${m}</kbd> ${MODE_NAMES[m]}`, onclick: () => setMode(m) }));
    // Only when a Lister plugin wants this kind of file (Options > Plugins).
    const pluginButton = el("button", { type: "button", tabIndex: -1, innerHTML: "<kbd>9</kbd> Plugin", hidden: true, onclick: () => showInPlugin() });
    let plugin = null;
    async function showInPlugin() {
      if (plugin) await call("plugin_show", { plugin, path: file.path, title: `Lister – ${file.title}` }).catch((err) => (meta.textContent = err?.message ?? String(err)));
    }
    const wrapButton = el("button", { type: "button", tabIndex: -1, innerHTML: "<kbd>W</kbd> Wrap", onclick: () => toggleWrap() });
    const findButton = el("button", { type: "button", tabIndex: -1, innerHTML: "<kbd>F7</kbd> Find", onclick: () => openFind() });
    const closeButton = el("button", { type: "button", tabIndex: -1, innerHTML: "<kbd>Esc</kbd> Close", onclick: () => finish() });
    const lines = el("div", { className: "lister-lines" });
    const image = el("div", { className: "lister-image", hidden: true }); // also the web page
    const thumb = el("div", { className: "lister-thumb" });
    const track = el("div", { className: "lister-track" }, thumb);
    track.setAttribute("aria-hidden", "true");
    const body = el("div", { className: "lister-body", tabIndex: 0 }, lines, image, track);
    const findInput = el("input", { type: "text", spellcheck: false, autocomplete: "off", placeholder: "Find text" });
    const caseBox = el("input", { type: "checkbox" });
    const findStatus = el("span", { className: "lister-find-status" });
    const findBar = el(
      "form",
      { className: "lister-find", hidden: true },
      el("label", {}, "Find: "), findInput,
      el("label", { className: "lister-case" }, caseBox, " Match case"),
      el("button", { type: "submit", textContent: "Next (F3)" }),
      el("button", { type: "button", textContent: "Previous (Shift+F3)", onclick: () => runFind(true) }),
      findStatus,
    );
    const nav = el("nav", { className: "menubar lister-menu", hidden: variant === "quick" });
    const dlg = el(
      variant === "overlay" ? "dialog" : "div",
      { className: `lister ${variant === "overlay" ? "modal" : variant}` },
      el("header", { className: "lister-head" }, title, meta, pos),
      nav,
      el("nav", { className: "lister-modes" }, ...modeButtons, pluginButton, wrapButton, findButton, el("span", { className: "spacer" }), closeButton),
      body,
      findBar,
    );

    // ---------- Opening and closing ----------

    let openedAt = performance.now(); // F3 (or N / P): for the development timing note
    let timing = "";

    async function load(next) {
      openedAt = performance.now();
      timing = "";
      file = next;
      title.textContent = variant === "quick" ? `Quick View – ${file.title}` : `Lister – ${file.title}`;
      title.title = file.title;
      onTitle?.(file.title);
      mark = null;
      sel = null;
      stopFind();
      try {
        // A viewer window gets the file already routed by Rust (`view`, first 8 KB only), so an
        // image starts in image mode without another round trip; otherwise ask now.
        info = next.view ?? (await call("view_open", { path: file.path }));
      } catch (err) {
        info = null;
        lines.replaceChildren(el("div", { className: "lister-msg", textContent: String(err) }));
        return;
      }
      plugin = null;
      pluginButton.hidden = true;
      call("plugin_viewer_for", { path: file.path }).then((found) => {
        if (file !== next) return;
        plugin = found ?? null;
        pluginButton.hidden = !plugin;
      }, () => {});
      mode = 1;
      top = info.textStart;
      win = null;
      rowCache = null;
      topRow = 0;
      setMode(info.kind === "image" ? 4 : info.kind === "binary" ? 3 : 1, true);
    }

    let closed = false;
    function finish() {
      if (closed) return;
      if (variant === "quick") return onClose?.(); // the Quick View stays; keys go back to the panel
      destroy();
      onClose?.();
    }

    /** A note instead of a file (Quick View on a folder or the [..] entry). */
    function message(text, heading) {
      info = null;
      mark = null;
      renderToken++;
      dropImage();
      title.textContent = heading;
      meta.textContent = "";
      pos.textContent = "";
      hidePreview();
      lines.hidden = false;
      image.hidden = true;
      lines.replaceChildren(el("div", { className: "lister-msg", textContent: text }));
    }

    function destroy() {
      closed = true;
      stopFind();
      menuBar?.destroy();
      gen++;
      pending = 0;
      dropImage();
      hidePreview();
      resizeObserver.disconnect();
      renderToken++;
    }

    function dropImage() {
      if (imageUrl?.startsWith("blob:")) URL.revokeObjectURL(imageUrl); // the browser demo's
      imageUrl = null;
      frame = null;
      image.replaceChildren();
    }

    /** Text in rows (1, or 6 and 7 with a charset of their own); pages of rows also in 2 and 3. */
    const isText = () => mode === 1 || mode === 6 || mode === 7;
    const hasRows = () => isText() || mode === 2 || mode === 3;

    /** The charset that text is read with, and where it starts (after a byte order mark). */
    function reading() {
      const own = { encoding: info.encoding, floor: info.textStart };
      const wide = info.encoding !== "utf8";
      if (mode === 6) return wide ? own : { encoding: "utf16le", floor: 0 };
      if (mode === 7) return { encoding: "utf8only", floor: wide ? 0 : info.textStart };
      return charset === "auto" ? own : { encoding: charset, floor: 0 };
    }

    /** A / S: the Windows or DOS charset; the same key again: as found. */
    async function setCharset(want) {
      if (!info || mode === 4 || mode === 5 || mode === 8) return;
      charset = charset === want ? "auto" : want;
      sel = null; // its columns were counted in the other charset
      if (charset === "dos" && !dosChars) dosChars = printable(await call("view_charset", { dos: true }));
      setMode(isText() ? 1 : mode);
    }

    // ---------- Modes ----------

    function setMode(m, fresh = false) {
      if (!info) return;
      if (m === 8 && NO_PREVIEW) return flashMeta(NO_PREVIEW);
      if (m !== mode) sel = null; // places are counted differently in each mode
      mode = m;
      modeButtons.forEach((b, i) => b.setAttribute("aria-pressed", String(i + 1 === m)));
      wrapButton.setAttribute("aria-pressed", String(wrap));
      wrapButton.disabled = !isText();
      dlg.classList.toggle("wrap", wrap && isText());
      lines.hidden = track.hidden = !hasRows();
      image.hidden = hasRows();
      if (m !== 8) hidePreview();
      if (!hasRows() && !findBar.hidden && m !== 5) closeFind();
      if (m === 4) return showImage();
      if (m === 5) return showPage();
      if (m === 8) return showPreview();
      dropImage();
      renderToken++;
      // Keep the same place in the file when switching between text, binary and hex.
      if (fresh) top = isText() ? reading().floor : 0;
      if (isText()) jumpText({ offset: top });
      else jumpRow(Math.floor(top / width()));
    }

    function toggleWrap() {
      if (!isText()) return;
      wrap = !wrap;
      setMode(mode);
    }

    const width = () => (mode === 2 ? BINARY_WIDTH : HEX_WIDTH);
    const rowsFit = () => Math.max(1, Math.floor(body.clientHeight / rowHeight()));
    const rowHeight = () => parseFloat(getComputedStyle(lines).lineHeight) || 18;
    /** Binary / hex: rows in the file (the last may be partial), and the last top row. */
    const totalRows = () => Math.ceil(info.size / width());
    const maxTopRow = () => Math.max(0, totalRows() - rowsFit());

    function updateMeta() {
      const enc = { utf8: "UTF-8 / ANSI", utf8only: "UTF-8", utf16le: "UTF-16 LE", utf16be: "UTF-16 BE", ansi: "Windows charset", dos: "DOS charset" };
      const kind = isText() ? `${enc[reading().encoding]}${wrap ? " · wrapped" : ""}`
        : MODE_NAMES[mode] + (mode < 4 && charset === "dos" ? " · DOS charset" : "");
      meta.textContent = `${fmtSize(info.size)} · ${kind}${timing}`;
      const { frac } = scrollState();
      pos.textContent = !hasRows() ? "" : `${Math.min(100, Math.floor(frac * 100))} %`;
      updateThumb();
    }

    /**
     * Where the screen is in the whole file: frac 0..1 (top of the file .. last page) and the
     * share of the file on screen (the thumb's length).
     */
    function scrollState() {
      const rows = rowsFit();
      if (!info || !hasRows()) return { frac: 0, shown: 1 };
      if (!isText()) {
        const max = maxTopRow();
        return { frac: max ? topRow / max : 0, shown: totalRows() ? Math.min(1, rows / totalRows()) : 1 };
      }
      if (!win) return { frac: 0, shown: 1 };
      if (win.lineCount != null) {
        const max = Math.max(0, win.lineCount - rows);
        const line = win.firstLine + topIdx;
        return { frac: max ? Math.min(1, line / max) : 0, shown: win.lineCount ? Math.min(1, rows / win.lineCount) : 1 };
      }
      // Not indexed (over 10 MB): by bytes; the last page is the end.
      const { floor } = reading();
      const span = Math.max(1, info.size - floor);
      const atEnd = win.eof && topIdx >= win.lines.length - rows;
      const end = win.lines[topIdx + rows]?.start ?? win.next;
      return {
        frac: atEnd ? 1 : Math.min(1, (top - floor) / span),
        shown: Math.min(1, Math.max(0, end - top) / span),
      };
    }

    const MIN_THUMB = 18;
    let dragging = false; // the thumb is being dragged: it follows the pointer, not the page

    function updateThumb() {
      if (dragging) return;
      const { frac, shown } = scrollState();
      const h = track.clientHeight;
      const size = Math.min(h, Math.max(MIN_THUMB, shown * h));
      thumb.style.height = `${size}px`;
      thumb.style.top = `${frac * Math.max(0, h - size)}px`;
      track.classList.toggle("all-shown", shown >= 1);
    }

    // ---------- Drawing the page ----------

    /** Draws the rows at the current position from what has been read (no reading here). */
    function draw() {
      if (!info || !hasRows()) return;
      const rows = rowsFit();
      if (isText()) {
        if (!win) return;
        const shown = win.lines.slice(topIdx, topIdx + rows);
        top = shown[0]?.start ?? reading().floor;
        lines.replaceChildren(...shown.map((l, i) => textRow(l, topIdx + i)));
      } else {
        const w = width();
        top = topRow * w;
        const from = (topRow - (rowCache?.row ?? 0)) * w;
        const buf = rowCache ? rowCache.buf.subarray(Math.max(0, from), Math.max(0, from) + rows * w) : new Uint8Array();
        const out = [];
        for (let r = 0; r * w < buf.length; r++) out.push(mode === 2 ? binaryRow(buf, r, w) : hexRow(buf, r, w));
        lines.replaceChildren(...out);
      }
      if (DEV_TIMING && !timing) timing = ` · first page in ${Math.round(performance.now() - openedAt)} ms (dev)`;
      updateMeta();
    }

    function showError(err) {
      lines.replaceChildren(el("div", { className: "lister-msg", textContent: String(err) }));
    }

    /** `text` with ranges [{ from, to, cls }] marked: a search hit ("hit"), the selection ("sel"). */
    const marked = (text, ranges) => pieces(text, ranges).map((p) => (!p.cls ? p.text
      : el(p.cls.includes("hit") ? "mark" : "span", { className: p.cls, textContent: p.text })));

    function textRow(line, index) {
      const row = el("div", { className: "l" });
      row.dataset.i = index;
      const picked = lineRange(sel, line.start, line.text.length);
      if (!line.text) {
        row.append(el("span", { className: picked ? "sel" : "", textContent: "\u200B" })); // keeps empty lines one row high
        return row;
      }
      const ranges = [];
      if (line.mark) ranges.push({ from: line.mark[0], to: line.mark[1], cls: "hit" });
      if (picked) ranges.push({ from: picked[0], to: picked[1], cls: "sel" });
      row.append(...marked(line.text, ranges));
      return row;
    }

    /** The hit and the selection as ranges of bytes in the row at `at`. */
    function byteRanges(at) {
      const out = [];
      if (mark) out.push({ from: mark.start - at, to: mark.start + mark.len - at, cls: "hit" });
      const range = ordered(sel);
      if (range) out.push({ from: range[0].at - at, to: range[1].at - at, cls: "sel" });
      return out;
    }

    const charsOf = (buf, from, to) => {
      const chars = charset === "dos" && dosChars ? dosChars : ANSI_CHARS;
      return Array.from(buf.subarray(from, to), (b) => chars[b]).join("");
    };

    function binaryRow(buf, r, w) {
      const from = r * w;
      const row = el("div", { className: "l" }, ...marked(charsOf(buf, from, Math.min(buf.length, from + w)), byteRanges(top + from)));
      row.dataset.i = r;
      return row;
    }

    const offsetDigits = () => (info.size > 0xffffffff ? 12 : 8);
    const offsetText = (at) => at.toString(16).toUpperCase().padStart(offsetDigits(), "0") + "  ";

    function hexRow(buf, r, w) {
      const from = r * w;
      const to = Math.min(buf.length, from + w);
      const ranges = byteRanges(top + from).map((x) => ({ ...x, to: Math.min(x.to, to - from) }));
      const row = el("div", { className: "l" }, el("span", { className: "off", textContent: offsetText(top + from) }),
        ...marked(hexText(buf, from, to, w, HEX), ranges.map((x) => hexRange(x, w))), " ", ...marked(charsOf(buf, from, to), ranges));
      row.dataset.i = r;
      return row;
    }

    // ---------- Selecting and copying ----------

    /** The place in the file under a point on the screen (or the nearest one). */
    function placeAt(x, y) {
      const box = lines.getBoundingClientRect();
      const rows = [...lines.children].filter((r) => r.dataset.i);
      if (!rows.length) return null;
      const px = Math.min(Math.max(x, box.left + 1), box.right - 1);
      let py = Math.min(Math.max(y, box.top + 1), box.bottom - 1);
      let row = rows.find((r) => r.getBoundingClientRect().bottom > py);
      if (!row) {
        row = rows.at(-1);
        py = row.getBoundingClientRect().bottom - 2;
      }
      const hit = document.caretPositionFromPoint?.(px, py) ?? document.caretRangeFromPoint?.(px, py);
      const node = hit?.offsetNode ?? hit?.startContainer;
      let col = Infinity;
      if (node && row.contains(node)) {
        const before = document.createRange();
        before.setStart(row, 0);
        before.setEnd(node, hit.offset ?? hit.startOffset);
        col = before.toString().length;
      }
      const i = Number(row.dataset.i);
      if (isText()) return { at: win.lines[i].start, col: Math.min(col, win.lines[i].text.length), line: win.lines[i] };
      const w = width();
      const byte = mode === 2 ? Math.min(col, w) : hexByte(Math.min(col, 1e6), offsetDigits(), w);
      return { at: Math.min(info.size, top + i * w + byte), col: 0 };
    }

    lines.addEventListener("mousedown", (e) => {
      if (e.button !== 0 || !info || !hasRows()) return;
      e.preventDefault(); // the browser's own selection only knows the rows on screen
      body.focus();
      const at = placeAt(e.clientX, e.clientY);
      if (!at) return;
      if (e.detail === 2 && at.line) {
        const [from, to] = wordAt(at.line.text, at.col);
        sel = { a: { at: at.at, col: from }, b: { at: at.at, col: to } };
        return draw();
      }
      if (e.detail === 3 && at.line) {
        sel = { a: { at: at.at, col: 0 }, b: { at: at.at, col: at.line.text.length } };
        return draw();
      }
      sel = { a: e.shiftKey && sel ? sel.a : at, b: at };
      draw();
      let last = e;
      const follow = () => {
        const to = placeAt(last.clientX, last.clientY);
        if (to && sel) sel.b = to;
        draw();
      };
      const move = (ev) => {
        last = ev;
        follow();
      };
      // Held beyond the top or bottom edge: the page goes on, faster further out.
      const timer = setInterval(async () => {
        const r = lines.getBoundingClientRect();
        const out = last.clientY < r.top ? last.clientY - r.top : last.clientY > r.bottom ? last.clientY - r.bottom : 0;
        if (!out) return;
        scrollBy(Math.sign(out) * Math.ceil(Math.abs(out) / 20));
        await chain;
        follow();
      }, 50);
      const up = () => {
        clearInterval(timer);
        window.removeEventListener("mousemove", move);
        window.removeEventListener("mouseup", up);
        window.removeEventListener("blur", up);
      };
      window.addEventListener("mousemove", move);
      window.addEventListener("mouseup", up);
      window.addEventListener("blur", up);
    });

    function selectAll() {
      if (mode === 5) return frame?.contentDocument?.execCommand("selectAll");
      if (!info || !hasRows()) return;
      sel = { a: { at: isText() ? reading().floor : 0, col: 0 }, b: { at: info.size, col: 0 } };
      draw();
    }

    const COPY_BYTES = 4 * 1024 * 1024; // of binary and hex rows

    /** Ctrl+C: the selection, or else the search hit. */
    async function copy() {
      let text;
      try {
        if (mode === 5) {
          text = frame?.contentWindow?.getSelection()?.toString();
        } else {
          const range = ordered(sel) ?? (mark && [{ at: mark.start, col: 0 }, { at: mark.start + mark.len, col: 0 }]);
          if (!info || !hasRows() || !range) return flashMeta("Nothing is selected");
          const [from, to] = range;
          if (isText()) {
            text = await call("view_text", { path: file.path, from: [from.at, from.col], to: [to.at, to.col], encoding: reading().encoding });
          } else {
            if (to.at - from.at > COPY_BYTES) return flashMeta(`Too much to copy here (at most ${COPY_BYTES >> 20} MB)`);
            const bytes = new Uint8Array(await call("view_bytes", { path: file.path, offset: from.at, len: to.at - from.at }));
            text = mode === 2 ? charsOf(bytes, 0, bytes.length) : Array.from(bytes, (b) => HEX[b]).join(" ");
          }
        }
        if (!text) return flashMeta("Nothing is selected");
        await navigator.clipboard.writeText(text);
        flashMeta(`Copied ${text.length.toLocaleString("en-US").replace(/,/g, "'")} characters`);
      } catch (err) {
        flashMeta(`Couldn't copy: ${err?.message ?? err}`);
      }
    }

    body.addEventListener("contextmenu", (e) => {
      if (variant === "window" || dlg.contains(e.target)) e.preventDefault();
      if (!info || !hasRows()) return;
      showPopup({ getBoundingClientRect: () => new DOMRect(e.clientX, e.clientY, 0, 0), closest: (s) => dlg.closest(s) }, [
        { label: "Copy", detail: "Ctrl+C", disabled: !ordered(sel) && !mark, run: () => copy() },
        { label: "Select all", detail: "Ctrl+A", run: () => selectAll() },
        "-",
        { label: "Find…", detail: "F7", run: () => openFind() },
      ], "left");
    });

    // ---------- Printing (printing.js) ----------

    /** Ctrl+P: the file as this mode shows it, through Windows' print dialog. */
    async function print() {
      if (!info) return;
      if (mode === 8) return flashMeta("Explorer's preview can't be printed from here");
      flashMeta("Preparing to print…");
      try {
        const count = MAX_LINES.toLocaleString("en-US").replace(/,/g, "'");
        const part = {};
        if (mode === 4) {
          if (info.kind !== "image") return flashMeta("There is no picture to print");
          part.image = await call("view_image_url", { path: file.path });
        } else if (mode === 5) {
          part.text = frame?.contentDocument?.body?.innerText ?? "";
          part.note = "The text of the page.";
        } else if (isText()) {
          const { encoding, floor } = reading();
          const { text, more } = await readText(call, file.path, { textStart: floor, encoding });
          part.text = text;
          if (more) part.note = `Only the first ${count} lines are printed.`;
        } else {
          const w = width();
          const rows = Math.min(MAX_LINES, totalRows());
          const buf = new Uint8Array(await call("view_rows", { path: file.path, row: 0, count: rows, width: w }));
          part.text = Array.from({ length: Math.ceil(buf.length / w) }, (_, r) => {
            const [from, to] = [r * w, Math.min(buf.length, (r + 1) * w)];
            return mode === 2 ? charsOf(buf, from, to) : `${offsetText(from)}${hexText(buf, from, to, w, HEX)} ${charsOf(buf, from, to)}`;
          }).join("\n");
          if (rows < totalRows()) part.note = `Only the first ${count} rows are printed.`;
        }
        await printNow(printSheet(file.title, [part]), () => call("show_print_dialog"));
        updateMeta();
      } catch (err) {
        flashMeta(`Couldn't print: ${err?.message ?? err}`);
      }
    }

    // ---------- Menu bar (not in the Quick View) ----------

    const menuBar = variant === "quick" ? null : createMenuBar(nav, listerMenu(), {
      onOpen: () => { if (previewing) call("preview_move", { place: { x: 0, y: 0, width: 1, height: 1 } }).catch(() => {}); },
      onClose: () => {
        if (previewing) call("preview_move", { place: previewPlace() }).catch(() => {});
        body.focus();
      },
    });

    function listerMenu() {
      const item = (label, key, run, extra = {}) => ({ label, key, run, enabled: () => !!info, ...extra });
      const modeItem = (m, label) => item(label, String(m), () => setMode(m), { checked: () => mode === m, mnemonic: String(m) });
      const rows = () => !!info && hasRows();
      const picture = () => mode === 4 && info?.kind === "image";
      const cs = (label, key, value) => item(label, key, () => setCharset(value), {
        enabled: () => rows(), checked: () => charset === value && mode !== 6 && mode !== 7,
      });
      return [
        { label: "File", mnemonic: "F", items: [
          item("Next file", "N", () => step(1), { enabled: () => !!navigate }),
          item("Previous file", "P", () => step(-1), { enabled: () => !!navigate }),
          "-",
          item("Print…", "Ctrl+P", () => print(), { mnemonic: "r", enabled: () => !!info && mode !== 8 }),
          "-",
          item("Close", "Esc", () => finish(), { enabled: true }),
        ] },
        { label: "Edit", mnemonic: "E", items: [
          item("Copy", "Ctrl+C", () => copy(), { enabled: () => mode === 5 || (rows() && !!(ordered(sel) || mark)) }),
          item("Select all", "Ctrl+A", () => selectAll(), { enabled: () => mode === 5 || rows() }),
          "-",
          item("Find…", "F7", () => openFind(), { enabled: () => mode === 5 || rows() }),
          item("Find next", "F3", () => runFind(false), { mnemonic: "n", enabled: () => mode === 5 || rows() }),
          item("Find previous", "Shift+F3", () => runFind(true), { mnemonic: "p", enabled: () => mode === 5 || rows() }),
        ] },
        { label: "View", mnemonic: "V", items: [
          modeItem(1, "Text"), modeItem(2, "Binary (80 bytes a line)"), modeItem(3, "Hex"), modeItem(4, "Image"),
          modeItem(5, "Web page, without scripts"), modeItem(6, "Text as Unicode (UTF-16)"), modeItem(7, "Text as UTF-8"), NO_PREVIEW ? { label: "Explorer's preview", key: "8", title: NO_PREVIEW } : modeItem(8, "Explorer's preview"),
          "-",
          item("Wrap long lines", "W", () => toggleWrap(), { checked: () => wrap, enabled: () => !!info && isText() }),
          "-",
          item("Fit image to window", "F", () => setZoom(zoom === "fit" ? null : "fit"), { checked: () => zoom === "fit", enabled: picture }),
          item("Original size", "Ctrl+0", () => setZoom(1), { checked: () => zoom === 1, enabled: picture }),
          item("Larger", "+", () => zoomBy(1), { enabled: picture }),
          item("Smaller", "-", () => zoomBy(-1), { enabled: picture }),
        ] },
        { label: "Encoding", mnemonic: "c", items: [
          cs("As found", "", "auto"), cs("Windows (ANSI)", "A", "ansi"), cs("DOS", "S", "dos"),
        ] },
      ];
    }

    // ---------- Moving ----------
    //
    // Every read that changes the window or the position runs through `serial`, one at a time
    // and in order; moves asked for meanwhile add up in `pending` and run as one.

    let chain = Promise.resolve();
    function serial(job) {
      const run = chain.then(job).catch(showError);
      chain = run;
      return run;
    }

    const W_BUF = 200; // text lines kept read above and below the screen
    const W_CHUNK = 300; // lines read at a time when the window slides
    const W_KEEP = 3000; // most lines held; the far end is dropped beyond that

    const fetchWindow = (anchor, before, after) =>
      call("view_window", {
        path: file.path, offset: anchor.offset ?? null, line: anchor.line ?? null, before, after,
        ...reading(), markStart: mark?.start ?? null, markLen: mark?.len ?? null,
      });

    /** Text: a fresh window, with the anchor line `back` rows below the top of the screen. */
    function jumpText(anchor, back = 0) {
      const g = ++gen;
      pending = 0;
      return serial(async () => {
        const rows = rowsFit();
        const w = await fetchWindow(anchor, W_BUF + back, W_BUF + rows);
        if (g !== gen) return;
        win = w;
        topIdx = Math.max(0, w.anchor - back);
        await settleText();
        draw();
        prefetch();
      });
    }

    /** Text: keep the last page full at the end of the file. */
    async function settleText() {
      const rows = rowsFit();
      if (win.eof && topIdx > win.lines.length - rows) {
        while (win.lines.length - topIdx < rows && !win.bof && topIdx === 0) await extendUp();
        topIdx = Math.max(0, Math.min(topIdx, win.lines.length - rows));
      }
    }

    /** Reads the lines after the window; returns how many came. */
    async function extendDown() {
      if (!win || win.eof) return 0;
      const g = gen;
      const w = await fetchWindow({ offset: win.next }, 0, W_CHUNK);
      if (g !== gen || !win) return 0;
      const add = w.lines.slice(w.anchor);
      win.lines.push(...add);
      win.next = w.next;
      win.eof = w.eof || !add.length;
      if (win.lines.length > W_KEEP && topIdx > W_BUF * 2) {
        const drop = topIdx - W_BUF * 2;
        win.lines.splice(0, drop);
        topIdx -= drop;
        if (win.firstLine != null) win.firstLine += drop;
        win.bof = false;
      }
      return add.length;
    }

    /** Reads the lines before the window; returns how many came (topIdx moves by as many). */
    async function extendUp() {
      if (!win || win.bof || !win.lines.length) return 0;
      const g = gen;
      const w = await fetchWindow({ offset: win.lines[0].start }, W_CHUNK, 0);
      if (g !== gen || !win) return 0;
      const add = w.lines.slice(0, w.anchor);
      win.lines.unshift(...add);
      topIdx += add.length;
      win.bof = w.bof || !add.length;
      if (w.firstLine != null) win.firstLine = w.firstLine;
      const keep = topIdx + rowsFit() + W_BUF * 2;
      if (win.lines.length > W_KEEP && win.lines.length > keep) {
        win.next = win.lines[keep].start;
        win.lines.length = keep;
        win.eof = false;
      }
      return add.length;
    }

    /** Reads ahead in the background when the screen comes near either end of the window. */
    let prefetching = false;
    function prefetch() {
      if (!isText() || !win || prefetching) return;
      const rows = rowsFit();
      const down = !win.eof && win.lines.length - (topIdx + rows) < W_BUF / 2;
      const up = !win.bof && topIdx < W_BUF / 2;
      if (!down && !up) return;
      prefetching = true;
      serial(async () => {
        if (down) await extendDown();
        if (up) await extendUp();
      }).finally(() => {
        prefetching = false;
      });
    }

    async function moveText(n) {
      if (!win) return;
      const rows = rowsFit();
      let target = topIdx + n;
      while (target + rows > win.lines.length && !win.eof) {
        if (!(await extendDown())) break;
      }
      while (target < 0 && !win.bof) {
        const added = await extendUp();
        if (!added) break;
        target += added;
      }
      const max = win.eof ? Math.max(0, win.lines.length - rows) : Math.max(0, win.lines.length - 1);
      topIdx = Math.max(0, Math.min(target, max));
      draw();
      prefetch();
    }

    /** Binary / hex: makes sure the rows on screen have been read (and some around them). */
    async function readRows() {
      const rows = rowsFit();
      const w = width();
      const c = rowCache;
      const have = c && c.width === w ? Math.ceil(c.buf.length / w) : 0;
      if (c && have && topRow >= c.row && (topRow + rows <= c.row + have || c.row + have >= totalRows())) return;
      const from = Math.max(0, topRow - rows * 2);
      const buf = new Uint8Array(await call("view_rows", { path: file.path, row: from, count: rows * 5, width: w }));
      rowCache = { row: from, width: w, buf };
    }

    function jumpRow(row) {
      const g = ++gen;
      pending = 0;
      return serial(async () => {
        topRow = Math.max(0, Math.min(row, maxTopRow()));
        await readRows();
        if (g === gen) draw();
      });
    }

    async function moveRows(n) {
      topRow = Math.max(0, Math.min(topRow + n, maxTopRow()));
      await readRows();
      draw();
    }

    let pending = 0; // rows asked for and not yet moved
    let moving = false;
    /** Moves by n rows (+ down); keeps up with key repeat and the wheel without dropping any. */
    function scrollBy(n) {
      if (mode === 5) return frame?.contentWindow?.scrollBy(0, n * rowHeight());
      if (!info || !hasRows() || !n) return;
      pending += n;
      if (moving) return;
      moving = true;
      serial(async () => {
        try {
          while (pending) {
            const k = pending;
            pending = 0;
            await (isText() ? moveText(k) : moveRows(k));
          }
        } finally {
          moving = false;
        }
      });
    }

    const pageRows = () => rowsFit();

    function jump(toEnd) {
      if (mode === 5) return frame?.contentWindow?.scrollTo(0, toEnd ? 1e9 : 0);
      if (!info || !hasRows()) return;
      if (isText()) return toEnd ? jumpText({ offset: info.size }, rowsFit() - 1) : jumpText({ offset: reading().floor });
      return jumpRow(toEnd ? maxTopRow() : 0);
    }

    /** The scroll bar at `frac` (0 = top, 1 = the last page). */
    function seekNow(frac) {
      if (!info || !hasRows()) return Promise.resolve();
      if (!isText()) return jumpRow(Math.round(frac * maxTopRow()));
      if (win?.lineCount != null) {
        const line = Math.round(frac * Math.max(0, win.lineCount - rowsFit()));
        return jumpText({ line });
      }
      if (frac >= 1) return jump(true);
      const { floor } = reading();
      return jumpText({ offset: floor + Math.floor(frac * (info.size - floor)) });
    }

    // Dragging the thumb asks for many positions; only the newest one waits, one runs.
    let seekWanted = null;
    let seeking = null;
    function seek(frac) {
      seekWanted = frac;
      if (seeking) return seeking;
      seeking = (async () => {
        while (seekWanted != null) {
          const f = seekWanted;
          seekWanted = null;
          await seekNow(f);
        }
        seeking = null;
      })();
      return seeking;
    }

    // ---------- Image mode ----------

    async function showImage() {
      dropImage();
      updateMeta();
      if (info.kind !== "image") {
        image.append(el("p", { className: "lister-msg", textContent: "Not an image this viewer can show (PNG, JPEG, GIF, WebP, BMP, ICO or SVG)." }));
        return;
      }
      // The picture loads from a URL (Rust's dpimg scheme reads it on a worker thread), so no
      // image bytes pass through a command and the page keeps answering keys while it loads.
      const token = ++renderToken;
      zoom = null;
      try {
        const url = await call("view_image_url", { path: file.path });
        if (token !== renderToken || mode !== 4) return; // closed, N/P or another mode meanwhile
        imageUrl = url;
        const img = el("img", { src: imageUrl, alt: file.title, decoding: "async" });
        img.addEventListener("load", () => applyZoom());
        img.addEventListener("error", () => {
          image.replaceChildren(el("p", { className: "lister-msg", textContent: "This image couldn't be shown (damaged, or a format the viewer can't draw)." }));
        });
        image.append(img);
      } catch (err) {
        image.append(el("p", { className: "lister-msg", textContent: String(err) }));
      }
    }

    /** The picture's scale now, for `zoom`. */
    function zoomNow(img) {
      if (typeof zoom === "number") return zoom;
      return fitZoom(img.naturalWidth, img.naturalHeight, image.clientWidth, image.clientHeight, zoom === "fit");
    }

    function applyZoom() {
      const img = image.querySelector("img");
      if (mode !== 4 || !img?.naturalWidth) return;
      const z = zoomNow(img);
      image.classList.toggle("zoomed", zoom !== null);
      img.style.width = zoom === null ? "" : `${img.naturalWidth * z}px`;
      img.style.height = zoom === null ? "" : `${img.naturalHeight * z}px`;
      meta.textContent = `${fmtSize(info.size)} · Image · ${img.naturalWidth} × ${img.naturalHeight} · ${Math.round(z * 100)} %`;
    }

    /** Sets the zoom; the point (x, y) of the page (its middle by default) stays where it is. */
    function setZoom(next, x = image.clientWidth / 2, y = image.clientHeight / 2) {
      const img = image.querySelector("img");
      if (mode !== 4 || !img?.naturalWidth) return;
      const before = img.getBoundingClientRect();
      const page = image.getBoundingClientRect();
      const [fx, fy] = [(page.left + x - before.left) / before.width, (page.top + y - before.top) / before.height];
      zoom = next;
      applyZoom();
      const after = img.getBoundingClientRect();
      image.scrollLeft += after.left + fx * after.width - page.left - x;
      image.scrollTop += after.top + fy * after.height - page.top - y;
    }

    function zoomBy(dir, x, y) {
      const img = image.querySelector("img");
      if (img?.naturalWidth) setZoom(zoomStep(zoomNow(img), dir), x, y);
    }

    // A picture larger than the page is dragged around.
    image.addEventListener("pointerdown", (e) => {
      if (e.button !== 0 || mode !== 4 || zoom === null) return;
      e.preventDefault();
      body.focus();
      let [x, y] = [e.clientX, e.clientY];
      image.setPointerCapture(e.pointerId);
      const move = (ev) => {
        image.scrollLeft -= ev.clientX - x;
        image.scrollTop -= ev.clientY - y;
        [x, y] = [ev.clientX, ev.clientY];
      };
      image.addEventListener("pointermove", move);
      image.addEventListener("lostpointercapture", () => image.removeEventListener("pointermove", move), { once: true });
    });

    // ---------- Web page (mode 5, htmlview.js) ----------

    let frame = null;

    async function showPage() {
      dropImage();
      updateMeta();
      const token = ++renderToken;
      try {
        const bytes = new Uint8Array(Math.min(info.size, HTML_MAX));
        for (let at = 0; at < bytes.length;) {
          const part = new Uint8Array(await call("view_bytes", { path: file.path, offset: at, len: Math.min(bytes.length - at, 2 ** 20) }));
          if (token !== renderToken) return;
          if (!part.length) break;
          bytes.set(part, at);
          at += part.length;
        }
        const base = await call("view_page_url", { path: file.path });
        if (token !== renderToken || mode !== 5) return;
        const page = el("iframe", { className: "lister-page", title: file.title });
        page.setAttribute("sandbox", "allow-same-origin"); // no scripts, forms, pop-ups or plugins
        page.srcdoc = pageSource(new TextDecoder(charsetOf(bytes)).decode(bytes), base);
        page.addEventListener("load", () => {
          const doc = page.contentDocument;
          doc?.addEventListener("keydown", onKey);
          doc?.addEventListener("click", followLink);
          doc?.addEventListener("auxclick", (e) => e.preventDefault());
        });
        frame = page;
        image.append(page);
        if (info.size > HTML_MAX) meta.textContent += ` · the first ${HTML_MAX >> 20} MB`;
      } catch (err) {
        if (token === renderToken) image.append(el("p", { className: "lister-msg", textContent: String(err) }));
      }
    }

    /** Links lead to places in the page; for any other the address is shown, and nothing opens. */
    function followLink(e) {
      const link = e.target.closest?.("a[href], area[href]");
      if (!link) return;
      e.preventDefault();
      const { place, address } = linkTarget(link.getAttribute("href"));
      if (place === null) return flashMeta(`Link: ${address}`);
      const doc = link.ownerDocument;
      const target = place && (doc.getElementById(place) ?? doc.getElementsByName(place)[0]);
      if (target) target.scrollIntoView();
      else doc.defaultView.scrollTo(0, 0);
    }

    // ---------- Explorer preview (mode 8, preview.rs): a window of Windows' over the page area ----------

    let previewing = false;

    const previewPlace = () => {
      const r = body.getBoundingClientRect();
      return { x: r.left, y: r.top, width: r.width, height: r.height };
    };

    async function showPreview() {
      dropImage();
      updateMeta();
      const token = ++renderToken;
      const note = el("p", { className: "lister-msg", textContent: "Loading the preview…" });
      image.append(note);
      if (variant === "quick") {
        note.textContent = "Explorer previews are shown in the Lister's own window (F3, then 8).";
        return;
      }
      previewing = true;
      try {
        await call("preview_show", { path: file.path, place: previewPlace() });
        if (token === renderToken) note.textContent = "";
      } catch (err) {
        if (token === renderToken) {
          previewing = false;
          note.textContent = String(err);
        }
      }
    }

    function hidePreview() {
      if (!previewing) return;
      previewing = false;
      call("preview_hide").catch(() => {});
    }

    // Keys pressed while the preview has the keyboard.
    if (variant === "window") {
      listen?.("preview-key", ({ payload: key }) => {
        if (previewing) onKey(new KeyboardEvent("keydown", { key }));
      });
    }

    // ---------- Search (streamed in Rust) ----------

    function openFind() {
      if (!info || !(hasRows() || mode === 5)) return;
      findBar.hidden = false;
      findInput.value = search.text;
      caseBox.checked = !search.ignoreCase;
      findInput.focus();
      findInput.select();
    }

    function closeFind() {
      findBar.hidden = true;
      body.focus();
    }

    let findCount = 0;

    /** Ends a search that is still running; says whether there was one. */
    function stopFind() {
      if (!finding) return false;
      finding = 0;
      call("view_find_cancel").catch(() => {});
      findStatus.textContent = "Search stopped";
      if (info) flashMeta("Search stopped");
      return true;
    }

    const byteLength = (text) =>
      ({ utf8: () => new TextEncoder().encode(text).length, utf8only: () => new TextEncoder().encode(text).length,
        utf16le: () => text.length * 2, utf16be: () => text.length * 2 }[reading().encoding] ?? (() => text.length))();

    async function runFind(backwards = false) {
      if (!findBar.hidden) search = { text: findInput.value, ignoreCase: !caseBox.checked };
      if (!search.text) return openFind();
      if (mode === 5) return findInPage(backwards);
      if (!info || !hasRows()) return;
      const from = mark ? (backwards ? mark.start : mark.start + 1) : backwards ? top : top;
      const own = (finding = ++findCount);
      const shown = findBar.hidden ? meta : findStatus;
      // Only a search that takes a while says so (and how to stop it).
      const slow = setTimeout(() => { if (finding === own) shown.textContent = "Searching… (Esc stops)"; }, 200);
      const searchStart = performance.now();
      let hit;
      try {
        hit = await call("view_find", {
          path: file.path, from, needle: search.text, ignoreCase: search.ignoreCase, backwards, encoding: reading().encoding,
        });
      } catch (err) {
        if (finding === own) flashMeta(String(err));
        hit = undefined;
      } finally {
        clearTimeout(slow);
      }
      if (finding !== own) return; // stopped, or another search meanwhile
      finding = 0;
      if (hit === undefined) return;
      if (hit == null) {
        findStatus.textContent = `"${search.text}" not found ${backwards ? "before" : "after"} this point`;
        if (findBar.hidden) flashMeta(findStatus.textContent);
        return;
      }
      findStatus.textContent = "";
      if (DEV_TIMING) timing = ` · found in ${Math.round(performance.now() - searchStart)} ms (dev)`;
      sel = null;
      mark = { start: hit, len: byteLength(search.text) };
      // Show the hit a few rows below the top.
      const context = Math.min(3, Math.floor(rowsFit() / 3));
      if (isText()) jumpText({ offset: hit }, context);
      else jumpRow(Math.floor(hit / width()) - context);
      if (!findBar.hidden) closeFind();
    }

    /** The browser's own search in the page's text. */
    function findInPage(backwards) {
      const hit = frame?.contentWindow?.find(search.text, !search.ignoreCase, backwards);
      findStatus.textContent = hit ? "" : `"${search.text}" not found ${backwards ? "before" : "after"} this point`;
      if (!hit && findBar.hidden) flashMeta(findStatus.textContent);
    }

    function flashMeta(text) {
      const old = meta.textContent;
      meta.textContent = text;
      setTimeout(() => updateMeta(), 2500, old);
    }

    findBar.addEventListener("submit", (e) => {
      e.preventDefault();
      runFind(false);
    });

    // ---------- Keys, wheel, scroll bar ----------

    dlg.addEventListener("cancel", (e) => {
      e.preventDefault(); // Esc (overlay): handled in keydown (closes the find bar first)
    });

    dlg.addEventListener("keydown", onKey);
    function onKey(e) {
      if (e.altKey && e.key === "F4") return; // let the window close
      // The Quick View lets Tab (other panel) and Ctrl+Q (close it) through to the panels.
      if (variant === "quick" && (e.key === "Tab" || (e.ctrlKey && e.key.toLowerCase() === "q"))) return;
      // The viewer owns the keyboard while it has focus: a key that closes it (Esc, Q) must not
      // go on to the panels, which would e.g. type the Q into the command line.
      e.stopPropagation();
      const inFind = e.target === findInput || e.target === caseBox;
      const plain = !e.ctrlKey && !e.altKey && !e.metaKey;
      const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
      if (e.key === "Escape") {
        e.preventDefault();
        if (stopFind()) return;
        return inFind || !findBar.hidden ? closeFind() : finish();
      }
      if (key === "F3" || (key === "f" && e.ctrlKey) || key === "F7") {
        e.preventDefault();
        if (key === "F3") return runFind(e.shiftKey);
        return openFind();
      }
      if (inFind) return; // typing in the find field
      if (menuBar && (key === "F10" || (e.altKey && !e.ctrlKey && /^[a-z]$/.test(key)))) {
        e.preventDefault();
        return key === "F10" ? menuBar.focusBar(0) : menuBar.openByMnemonic(key);
      }
      const ctrl = e.ctrlKey && !e.altKey && { c: copy, Insert: copy, a: selectAll, p: print, 0: () => setZoom(1) }[key];
      if (ctrl) {
        e.preventDefault();
        return ctrl();
      }
      // A picture larger than the page moves with the keys.
      const pan = mode === 4 && zoom !== null && plain && {
        ArrowDown: [0, 60], ArrowUp: [0, -60], ArrowRight: [60, 0], ArrowLeft: [-60, 0], PageDown: [0, image.clientHeight], PageUp: [0, -image.clientHeight],
      }[key];
      if (pan) {
        e.preventDefault();
        return image.scrollBy(...pan);
      }
      const act = {
        q: () => finish(),
        ...Object.fromEntries(MODES.map((m) => [m, () => setMode(m)])),
        9: () => showInPlugin(),
        a: () => setCharset("ansi"), s: () => setCharset("dos"),
        w: () => toggleWrap(),
        f: () => setZoom(zoom === "fit" ? null : "fit"), "+": () => zoomBy(1), "-": () => zoomBy(-1),
        n: () => step(1), p: () => step(-1),
        ArrowDown: () => scrollBy(1), ArrowUp: () => scrollBy(-1),
        PageDown: () => scrollBy(pageRows()), PageUp: () => scrollBy(-pageRows()),
        " ": () => scrollBy(pageRows()),
        Home: () => jump(false), End: () => jump(true),
        ArrowRight: () => { lines.scrollLeft += 64; }, ArrowLeft: () => { lines.scrollLeft -= 64; },
      }[key];
      if (act && (plain || ["Home", "End"].includes(key))) {
        e.preventDefault();
        act();
      } else if (/^F\d+$/.test(e.key) || plain) {
        e.preventDefault(); // nothing else reaches the panels behind
      }
    }

    async function step(dir) {
      if (!navigate) return;
      const next = await navigate(dir);
      if (next) await load(next);
    }

    // The wheel. A mouse notch (wheelDelta a multiple of 120) scrolls `wheelLines` lines (0: as
    // many as Windows says); touchpads and fine-grained wheels scroll by their pixels. Parts
    // of a line add up, so slow touchpad moves still scroll and fast ones don't overshoot.
    let wheelRest = 0;
    body.addEventListener("wheel", (e) => {
      if (mode === 4 && !e.ctrlKey && zoom !== null) return; // a picture larger than the page scrolls itself
      e.preventDefault(); // no page scrolling or bounce under the Lister's own
      if (mode === 4 && e.deltaY) {
        const r = image.getBoundingClientRect();
        return zoomBy(e.deltaY < 0 ? 1 : -1, e.clientX - r.left, e.clientY - r.top);
      }
      if (e.ctrlKey || !info || !(hasRows() || mode === 5)) return;
      if (e.deltaX && !e.deltaY) {
        lines.scrollLeft += e.deltaMode === 1 ? e.deltaX * 8 : e.deltaX;
        return;
      }
      // systemWheelLines < 0: Windows is set to scroll one screen per notch.
      const perNotch = wheelLines > 0 ? wheelLines : systemWheelLines < 0 ? pageRows() : systemWheelLines;
      let n;
      if (e.deltaMode === 2) n = e.deltaY * pageRows();
      else if (e.wheelDeltaY && e.wheelDeltaY % 120 === 0) n = (-e.wheelDeltaY / 120) * perNotch;
      else if (e.deltaMode === 1) n = (e.deltaY / Math.max(1, systemWheelLines)) * perNotch;
      else n = e.deltaY / rowHeight();
      if (Math.sign(n) !== Math.sign(wheelRest)) wheelRest = 0; // turned round: start afresh
      wheelRest += n;
      const whole = Math.trunc(wheelRest);
      wheelRest -= whole;
      scrollBy(whole);
    }, { passive: false });
    call("wheel_scroll_lines").then((n) => {
      // u32::MAX means "one screen at a time" in Windows' mouse settings.
      systemWheelLines = n > 1000 ? -1 : n || 3;
    }).catch(() => {});

    // The scroll bar: drag the thumb, or press on the track to page towards the pointer
    // (repeating while held, as Windows scroll bars do).
    track.addEventListener("pointerdown", (e) => {
      if (e.button !== 0 || !info || !hasRows()) return;
      e.preventDefault();
      body.focus();
      track.setPointerCapture(e.pointerId);
      const t = thumb.getBoundingClientRect();
      if (e.clientY >= t.top && e.clientY <= t.bottom) {
        dragging = true;
        const grab = e.clientY - t.top;
        const move = (ev) => {
          const r = track.getBoundingClientRect();
          const span = Math.max(0, r.height - thumb.offsetHeight);
          const y = Math.min(span, Math.max(0, ev.clientY - r.top - grab));
          thumb.style.top = `${y}px`;
          seek(span ? y / span : 0);
        };
        const up = (ev) => {
          move(ev);
          track.removeEventListener("pointermove", move);
          track.removeEventListener("pointerup", up);
          track.removeEventListener("pointercancel", up);
          // The release position is the last one asked for; the thumb lets go once it's shown.
          (seeking ?? Promise.resolve()).then(() => {
            dragging = false;
            updateThumb();
          });
        };
        track.addEventListener("pointermove", move);
        track.addEventListener("pointerup", up);
        track.addEventListener("pointercancel", up);
        return;
      }
      let y = e.clientY;
      const dir = y < t.top ? -1 : 1;
      let timer = 0;
      const step = () => {
        const th = thumb.getBoundingClientRect();
        if (dir < 0 ? y < th.top : y > th.bottom) scrollBy(dir * pageRows());
      };
      const follow = (ev) => { y = ev.clientY; };
      const stop = () => {
        clearTimeout(timer);
        track.removeEventListener("pointermove", follow);
        track.removeEventListener("pointerup", stop);
        track.removeEventListener("pointercancel", stop);
      };
      step();
      timer = setTimeout(function again() {
        step();
        timer = setTimeout(again, 60);
      }, 350);
      track.addEventListener("pointermove", follow);
      track.addEventListener("pointerup", stop);
      track.addEventListener("pointercancel", stop);
    });

    // Redraw when the viewer changes size (window resized, panel splitter, maximise): more or
    // fewer rows, and the last page must stay full.
    let resizeTimer = 0;
    let lastHeight = -1;
    const resizeObserver = new ResizeObserver(() => {
      if (previewing) call("preview_move", { place: previewPlace() }).catch(() => {});
      if (mode === 4 && info) applyZoom();
      if (body.clientHeight === lastHeight) return;
      lastHeight = body.clientHeight;
      clearTimeout(resizeTimer);
      resizeTimer = setTimeout(() => {
        if (!info || !hasRows()) return;
        if (isText()) {
          serial(async () => {
            if (!win) return;
            await moveText(0);
            await settleText();
            draw();
          });
        } else {
          serial(async () => {
            await moveRows(0);
          });
        }
      }, 60);
    });
    resizeObserver.observe(body);

    if (variant === "quick") closeButton.hidden = true;
    return {
      root: dlg,
      load: (next) => load(next),
      focus: () => body.focus(),
      destroy,
      message,
      /** The file on screen, { path, title }. */
      get file() { return file; },
    };
  }
}

/**
 * The viewer over the main window (browser demo, or when a window can't be opened). Resolves
 * when it closes; focus then returns to the panel.
 */
export function openViewer({ call, file, navigate, wheelLines }) {
  return new Promise((resolve) => {
    const lister = createLister({
      call,
      file,
      navigate,
      wheelLines,
      variant: "overlay",
      onClose: () => {
        closeModal(lister.root); // focus returns to the active panel's cursor row
        resolve();
      },
    });
    openModal(lister.root);
    lister.focus();
    lister.load(file);
  });
}
