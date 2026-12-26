// Show > Thumbnail View (Ctrl+Shift+F1): the grid's geometry and the pictures in it. Rust
// (src-tauri/src/thumbs.rs) asks Windows for each picture; only cells on screen ask for one.
// The rules without DOM come first (tests/thumbs.test.mjs).

export const THUMB_MIN = 32;
export const THUMB_MAX = 512;
/** Space around a picture in its cell, and the lines of text below it. */
const PAD = 6;
const TEXT_LINES = 2;
/** Cells drawn above and below the ones in sight, as rows of the grid. */
const OVERSCAN_ROWS = 2;

export const cleanSize = (n) => Math.min(THUMB_MAX, Math.max(THUMB_MIN, Math.round(Number(n)) || 128));

/** The grid for a list `width` px wide: columns, cell size, and the place of the picture. */
export function gridLayout(width, { width: tw, height: th }, lineH) {
  const cellW = cleanSize(tw) + 2 * PAD + 8;
  const cellH = cleanSize(th) + 2 * PAD + TEXT_LINES * lineH + 4;
  return { cols: Math.max(1, Math.floor(width / cellW)), w: cellW, h: cellH };
}

/** Rows of cells for `n` items. */
export const gridRows = (n, { cols }) => Math.ceil(n / cols);

/** First and last (exclusive) item to draw for a scroll place. */
export function gridRange(n, { cols, h }, top, height) {
  const first = Math.max(0, Math.floor(top / h) - OVERSCAN_ROWS) * cols;
  const last = Math.min(n, (Math.ceil((top + height) / h) + OVERSCAN_ROWS) * cols);
  return [first, last];
}

/** Up and down keep the column; past the last row the cursor goes to the last item. */
export function gridStep(i, rows, n, { cols }) {
  const to = i + rows * cols;
  if (to < 0) return i % cols;
  if (to < n) return to;
  return Math.floor(i / cols) < Math.floor((n - 1) / cols) ? n - 1 : i;
}

/** The pictures in Rust's answer: { width, height, data } or null for each item. */
export function readPictures(buffer, count) {
  const bytes = buffer instanceof ArrayBuffer ? buffer : new Uint8Array(buffer).buffer;
  const view = new DataView(bytes);
  const out = [];
  for (let at = 0; out.length < count && at + 8 <= bytes.byteLength; ) {
    const width = view.getUint32(at, true), height = view.getUint32(at + 4, true);
    const size = width * height * 4;
    out.push(size && at + 8 + size <= bytes.byteLength ? { width, height, data: new Uint8ClampedArray(bytes, at + 8, size) } : null);
    at += 8 + size;
  }
  while (out.length < count) out.push(null);
  return out;
}

// ---------- The pictures ----------

const BATCH = 6; // pictures per request, so the first ones show soon
const AT_ONCE = 3; // requests under way
const KEEP_BYTES = 64 * 1024 * 1024; // pictures kept for scrolling back

/**
 * app: { call, settings, pathOf(p, it), cellOf(p, i) (the drawn cell of item i, or null) }.
 * fill(p, it, i, box) puts the picture into `box` now, or later when it has been read.
 */
export function createThumbs(app) {
  const cache = new Map(); // key -> canvas or null (no picture); oldest first
  let held = 0;
  let wanted = []; // { p, it, i, key, path }
  let running = 0;
  let timer = 0;
  const dpr = () => Math.max(1, window.devicePixelRatio || 1);
  const pixels = () => Math.min(512, Math.round(Math.max(cleanSize(app.settings.thumbs.width), cleanSize(app.settings.thumbs.height)) * dpr()));

  function fill(p, it, i, box) {
    if (it.up || p.arc) return; // no file to ask about: the cell keeps its icon
    const path = app.pathOf(p, it);
    const key = `${pixels()}|${app.settings.thumbs.source}|${it.modified}|${path.toLowerCase()}`;
    if (cache.has(key)) {
      const canvas = cache.get(key);
      cache.delete(key); // used last
      cache.set(key, canvas);
      show(box, canvas);
      return;
    }
    wanted.push({ p, it, i, key, path });
    timer ||= setTimeout(() => {
      timer = 0;
      pump();
    }, 15);
  }

  function show(box, canvas) {
    if (!canvas) return;
    // A canvas can stand in one place only: a second panel on the same folder gets a copy.
    let c = canvas;
    if (canvas.isConnected && canvas.parentNode !== box) {
      c = document.createElement("canvas");
      c.width = canvas.width;
      c.height = canvas.height;
      c.getContext("2d").drawImage(canvas, 0, 0);
      c.style.cssText = canvas.style.cssText;
    }
    box.replaceChildren(c);
    box.classList.add("has-pic");
  }

  function pump() {
    while (running < AT_ONCE && wanted.length) {
      // Cells scrolled away meanwhile ask again when they come back.
      wanted = wanted.filter((w) => app.cellOf(w.p, w.i) && w.p.items[w.i] === w.it);
      const batch = wanted.splice(0, BATCH);
      if (batch.length) fetchBatch(batch);
    }
  }

  async function fetchBatch(batch) {
    running++;
    let pics = [];
    const size = pixels();
    try {
      const answer = await app.call("thumbnails", { paths: batch.map((w) => w.path), size, picturesOnly: app.settings.thumbs.source === "pictures" });
      pics = readPictures(answer, batch.length);
    } catch (err) {
      console.warn("No thumbnails:", err);
    }
    running--;
    batch.forEach((w, n) => {
      const canvas = pics[n] ? toCanvas(pics[n]) : null;
      keep(w.key, canvas);
      if (w.p.items[w.i] !== w.it) return;
      const box = app.cellOf(w.p, w.i)?.querySelector(".thumb");
      if (box) show(box, canvas);
    });
    pump();
  }

  function toCanvas({ width, height, data }) {
    const c = document.createElement("canvas");
    c.width = width;
    c.height = height;
    c.getContext("2d").putImageData(new ImageData(data, width, height), 0, 0);
    // Never larger than its box, never larger than it is.
    const { width: bw, height: bh } = app.settings.thumbs;
    const scale = Math.min(1 / dpr(), cleanSize(bw) / width, cleanSize(bh) / height);
    c.style.width = `${Math.round(width * scale)}px`;
    c.style.height = `${Math.round(height * scale)}px`;
    return c;
  }

  const bytesOf = (c) => (c ? c.width * c.height * 4 : 64);
  function keep(key, canvas) {
    if (cache.has(key)) held -= bytesOf(cache.get(key));
    cache.set(key, canvas);
    held += bytesOf(canvas);
    for (const [k, c] of cache) {
      if (held <= KEEP_BYTES) break;
      held -= bytesOf(c);
      cache.delete(k);
    }
  }

  /** After Options: other sizes, so every picture is made anew. */
  function clear() {
    cache.clear();
    held = 0;
    wanted = [];
  }

  return { fill, clear };
}
