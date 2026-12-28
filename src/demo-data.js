import { demoPdf } from "./demo-pdf.js";
import { partCount, partName } from "./encoding.js";
import { planCounts, planTree } from "./plan-text.js";
// Fake file system for styling work. Used when the page runs outside Tauri (plain browser)
// or with ?demo in the URL. Mirrors the shapes returned by the Rust commands.

const now = Date.now();
const DAY = 86_400_000;
const KB = 1024;
const MB = 1024 * KB;
const GB = 1024 * MB;

const dir = (name, daysAgo, extra = {}) => ({
  name, ext: "", kind: "dir", isDir: true, size: 0, modified: now - daysAgo * DAY,
  readonly: false, archive: false, hidden: false, system: false, ...extra,
});

const file = (fullName, size, daysAgo, extra = {}) => {
  const i = fullName.lastIndexOf(".");
  const [name, ext] = i > 0 ? [fullName.slice(0, i), fullName.slice(i + 1)] : [fullName, ""];
  return {
    name, ext, kind: "file", isDir: false, size, modified: now - daysAgo * DAY,
    readonly: false, archive: true, hidden: false, system: false, ...extra,
  };
};

/** What every demo archive holds, by folder. */
const IN_ARCHIVE = {
  "": [dir("Day 1", 0), dir("Day 2", 0), file("index.html", 6_120, 0)],
  "Day 1": [file("beach.jpg", 3 * MB, 0), file("harbour.jpg", 2 * MB, 0)],
  "Day 2": [file("castle.jpg", 4 * MB, 0)],
};

// Hidden + system, like Windows' own housekeeping files.
const SYS = { hidden: true, system: true };

const photos = Array.from({ length: 36 }, (_, n) =>
  file(`IMG_${String(n + 1).padStart(4, "0")}.jpg`, 2 * MB + ((n * 7919) % (5 * MB)), 40 - n),
);

/** Options > Language: files made in the demo; `window.demoLanguage` is what reading one gives. */
const demoLanguages = [];

/** Options > Plugins in the demo: `window.demoPick` is the file that Add… chooses. */
let demoPlugins = { on: false, list: [] };
// Phone link: the demo shares nothing; it only shows the dialog and the chip.
let demoShare = null;

/**
 * A picture that looks like a QR code (three corner squares, the rest from the text's
 * characters). Nothing can scan it: the demo has no server to reach.
 */
function demoQr(text) {
  const size = 33;
  const grid = Array.from({ length: size }, () => new Array(size).fill("0"));
  let seed = 7;
  for (const ch of text) seed = (seed * 31 + ch.charCodeAt(0)) >>> 0;
  for (let y = 0; y < size; y += 1) {
    for (let x = 0; x < size; x += 1) {
      seed = (seed * 1103515245 + 12345) >>> 0;
      grid[y][x] = (seed >>> 16) & 1 ? "1" : "0";
    }
  }
  for (const [cx, cy] of [[0, 0], [size - 7, 0], [0, size - 7]]) {
    for (let y = -1; y < 8; y += 1) {
      for (let x = -1; x < 8; x += 1) {
        const [gx, gy] = [cx + x, cy + y];
        if (gx < 0 || gy < 0 || gx >= size || gy >= size) continue;
        const ring = Math.max(Math.abs(x - 3), Math.abs(y - 3));
        grid[gy][gx] = ring === 4 || ring === 2 ? "0" : "1";
      }
    }
  }
  return { size, rows: grid.map((row) => row.join("")) };
}
const demoPlugin = (path) => {
  const kind = /\.(w[cdfl]x)64$/i.exec(path)?.[1].toLowerCase();
  if (!kind) throw opError("other", "The name must end in .wcx64, .wfx64, .wlx64 or .wdx64");
  return {
    kind, sha256: "a".repeat(64),
    info: { wcx: { pack: true, configure: true }, wdx: { fields: [{ name: "Words", units: [], type: 1 }, { name: "Shout", units: [], type: 8 }] }, wlx: { detect: 'EXT="MD" | EXT="TXT"' }, wfx: { root: "Demo place" } }[kind],
  };
};

/** The folders of the demo's FTP server. */
const demoLogins = { exists: true, open: false, master: "demo demo", names: ["Old server"] };

const demoServer = {
  "/": [dir("pub", 3)],
  "/pub": [dir("incoming", 1), file("notes.txt", 1_830, 2), file("release.zip", 12 * MB, 9), file(".profile", 60, 90)],
  "/pub/incoming": [],
};
let demoStampNo = 0;
/** Changes when the page sets `window.demoEdited`: as if an editor had saved the file. */
const demoStamp = () => String(globalThis.demoEdited ? ++demoStampNo : demoStampNo);

const tree = {
  "C:\\": [
    dir("Program Files", 120), dir("Program Files (x86)", 120), dir("Projects", 2), dir("Temp", 0.2),
    dir("Users", 300), dir("Windows", 4), dir("$Recycle.Bin", 30, SYS), dir("ProgramData", 40, { hidden: true }),
    file("pagefile.sys", 8 * GB, 0.5, SYS), file("swapfile.sys", 256 * MB, 0.5, SYS),
    file("StopProc.bat", 66, 900),
  ],
  "C:\\Projects": [
    dir("catamaran", 0.1), dir("legacy-tools", 410), dir("shared-drive", 5, { kind: "link" }), dir("website", 64),
    file("ideas.md", 3_412, 9), file("roadmap.xlsx", 48_210, 21),
  ],
  "C:\\Projects\\catamaran": [
    dir(".git", 0.1, { hidden: true }), dir("node_modules", 1), dir("src", 0.1), dir("src-tauri", 0.1),
    file(".gitignore", 44, 1, { hidden: true }), file("package.json", 251, 1), file("package-lock.json", 1_882, 1),
    file("README.md", 1_204, 0.1), file("LICENSE", 1_071, 1, { readonly: true }),
  ],
  // Holds a README.md too: the review panel's Differences has something to compare.
  "C:\\Projects\\website": [
    dir("assets", 30), dir("pages", 12),
    file("index.html", 2_310, 12), file("README.md", 1_150, 30), file("logo.svg", 3_072, 64), file("style.css", 5_204, 12),
  ],
  "C:\\Projects\\catamaran\\src": [
    file("demo-data.js", 4_310, 0), file("index.html", 1_620, 0), file("main.js", 7_940, 0), file("styles.css", 4_102, 0),
  ],
  "C:\\Projects\\catamaran\\src-tauri": [
    dir("capabilities", 1), dir("icons", 1), dir("src", 1), dir("target", 0.1),
    file("build.rs", 39, 1), file("Cargo.lock", 142_880, 1), file("Cargo.toml", 512, 1), file("tauri.conf.json", 742, 1),
  ],
  "D:\\": [dir("Backup", 14), dir("Big folder (50 000 files)", 1), dir("Media", 3), dir("System Volume Information", 400, SYS), file("autorun.inf", 120, 2000, { readonly: true })],
  "D:\\Media": [dir("Music", 50), dir("Photos", 3), dir("Video", 18), file("index.db", 12 * MB, 3)],
  "D:\\Media\\Photos": [
    dir("2024", 200), dir("2025", 90), dir("Holiday – Lisbon (family, best of)", 75), dir("Raw exports", 33),
    ...photos,
    file("Panorama_harbour_sunset_stitched_from_14_frames_final_v3.tiff", 412 * MB, 70),
    file("album.zip", Math.round(1.4 * GB), 12), file("captions.txt", 2_048, 5), file("captions (2).txt", 2_048, 5), file("desktop.ini", 282, 300, SYS),
    file("Thumbs.db", 96 * KB, 2, SYS), file("license-terms.pdf", 184_320, 400, { readonly: true }),
  ],
  "E:\\": [dir("Installers", 600), file("readme.txt", 512, 600)],
};

// A folder of 50 000 files for checking that big folders open and scroll fast (made on first use).
const BIG = "D:\\Big folder (50 000 files)";
const BIG_EXTS = ["dll", "exe", "txt", "jpg", "json", "sys", "mui", "log"];
let bigFolder = null;
const big = () =>
  (bigFolder ??= Array.from({ length: 50_000 }, (_, n) =>
    file(`file_${String((n * 7919) % 50_000).padStart(5, "0")}.${BIG_EXTS[n % BIG_EXTS.length]}`, (n * 131) % (8 * MB), n % 900)));

function generic(path) {
  if (path === BIG) return big();
  // Any folder not listed above gets a small made-up listing.
  const seed = [...path].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7);
  return [
    dir("archive", (seed % 200) + 10), dir("shared", (seed % 50) + 1),
    file("notes.txt", (seed % 9000) + 100, (seed % 30) + 1),
    file("report.docx", (seed % 400) * KB + 12_000, (seed % 60) + 2),
    file("data.csv", (seed % 80) * MB + 5_000, (seed % 15) + 1),
    file("setup.exe", 38 * MB, (seed % 300) + 30),
  ];
}

function parentOf(path) {
  if (/^[A-Z]:\\$/i.test(path)) return null;
  const trimmed = path.replace(/\\$/, "");
  const cut = trimmed.lastIndexOf("\\");
  const parent = trimmed.slice(0, cut);
  return parent.endsWith(":") ? parent + "\\" : parent;
}

function normalize(path) {
  return /^[A-Z]:$/i.test(path) ? path + "\\" : path;
}

const sortKey = (e) => [e.isDir ? 0 : 1, e.name.toLowerCase(), e.ext.toLowerCase()];
function compare(a, b) {
  const ka = sortKey(a), kb = sortKey(b);
  for (let i = 0; i < ka.length; i++) if (ka[i] !== kb[i]) return ka[i] < kb[i] ? -1 : 1;
  return 0;
}

export const DEMO_START = ["C:\\Projects\\catamaran", "D:\\Media\\Photos"];

// ---------- In-memory file operations (nothing on disk is touched) ----------

const fullName = (e) => (e.ext ? `${e.name}.${e.ext}` : e.name);
const same = (a, b) => a.toLowerCase() === b.toLowerCase();
const join = (dir, name) => (dir.endsWith("\\") ? dir + name : `${dir}\\${name}`);
const nameOf = (path) => path.slice(path.replace(/\\$/, "").lastIndexOf("\\") + 1);
const opError = (kind, message) => Object.assign(new Error(message), { kind });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** The listing of `path`, created on first use so later changes stick. */
function entriesOf(path) {
  path = normalize(path);
  tree[path] ??= generic(path);
  return tree[path];
}

function find(path) {
  const parent = parentOf(path);
  return parent ? entriesOf(parent).find((e) => same(fullName(e), nameOf(path))) : null;
}

/** Copies the listings below `src` so they appear below `target`. */
function cloneSubtree(src, target, s) {
  const lists = [[src, tree[src] ?? generic(src)]];
  for (const key of Object.keys(tree)) if (key.toLowerCase().startsWith(src.toLowerCase() + "\\")) lists.push([key, tree[key]]);
  for (const [key, list] of lists) {
    tree[target + key.slice(src.length)] = list.map((e) => ({ ...e }));
    s.files += list.filter((e) => !e.isDir).length;
    s.bytes += list.reduce((n, e) => n + (e.isDir ? 0 : e.size), 0);
    s.dirs += 1;
  }
}

function removeSubtree(path) {
  for (const key of Object.keys(tree)) {
    if (same(key, path) || key.toLowerCase().startsWith(path.toLowerCase() + "\\")) delete tree[key];
  }
}

// ---------- Events and name clashes (the demo's version of Rust's Job::resolve) ----------

const listeners = new Map();

/** Stand-in for Tauri's `event.listen`: resolves with the function that stops listening. */
export function demoListen(event, handler) {
  if (!listeners.has(event)) listeners.set(event, new Set());
  listeners.get(event).add(handler);
  return Promise.resolve(() => listeners.get(event).delete(handler));
}

const emit = (event, payload) => { for (const h of listeners.get(event) ?? []) h({ payload }); };

/** Settles the clash question the running demo operation waits on (resolve_conflict / cancel_op). */
const answerClash = { front: null, background: null };
const laneOf = (args) => (args.background ? "background" : "front");

/**
 * A file `e` (from `src`) is about to land in `destDir`: returns the name to write it under, or
 * null to leave it. `job.overwrite` is "ask" | "skip" | "replace" | "older"; the …All answers
 * change it for the rest of the operation, as in the desktop app.
 */
let confirmWanted = {}; // Options > Misc, as last saved
async function resolveClash(job, src, e, destDir, s) {
  let name = fullName(e);
  for (;;) {
    const clash = entriesOf(destDir).find((x) => same(fullName(x), name));
    if (!clash) return name;
    if (clash.isDir) return s.errors.push(`${join(destDir, name)}: a folder with this name already exists`), null;
    const guarded = (confirmWanted.readonly && clash.readonly && "read-only") || (confirmWanted.hidden && (clash.hidden || clash.system) && "a hidden or system file") || null;
    const asks = guarded && job.overwrite !== "ask" && job.guardAll !== true;
    if (asks && job.guardAll === false) return s.skipped++, null;
    if (job.overwrite === "replace" && !asks) return name;
    if (job.overwrite === "skip") return s.skipped++, null;
    if (job.overwrite === "rename") {
      const [base, ext] = splitName(name, false);
      for (let n = 2; ; n++) {
        const free = `${base} (${n})${ext && "."}${ext}`;
        if (!entriesOf(destDir).some((x) => same(fullName(x), free))) return free;
      }
    }
    if (job.overwrite === "older" && !(asks && (clash.modified ?? 0) < (e.modified ?? 0))) return (clash.modified ?? 0) < (e.modified ?? 0) ? name : (s.skipped++, null);
    const answer = await new Promise((resolve) => {
      answerClash[job.lane] = resolve;
      emit(job.lane === "background" ? "bg-conflict" : "op-conflict", {
        source: src, target: join(destDir, name),
        sourceSize: e.size, sourceModified: e.modified, targetSize: clash.size, targetModified: clash.modified, protected: guarded,
        kept: clash.size <= 1024 * MB, // as the real journal with its 1 GB holding folder
      });
    });
    answerClash[job.lane] = null;
    switch (answer?.kind) {
      case "overwrite": return name;
      case "overwriteAll": if (asks) job.guardAll = true; else job.overwrite = "replace"; return name;
      case "skip": return s.skipped++, null;
      case "skipAll": if (asks) job.guardAll = false; else job.overwrite = "skip"; return s.skipped++, null;
      case "overwriteOlderAll": job.overwrite = "older"; if (asks) job.guardAll = true; break; // decide again
      case "rename": name = answer.name.trim(); break; // asks again if that exists too
      default: s.cancelled = job.cancelled = true; return null;
    }
  }
}

/** Puts a copy of file `e` into `destDir` as `name`, replacing a file of that name. */
function placeFile(e, destDir, name, s) {
  const list = entriesOf(destDir);
  const old = list.findIndex((x) => same(fullName(x), name));
  if (old !== -1) list.splice(old, 1);
  const [base, ext] = splitName(name, false);
  list.push({ ...e, name: base, ext });
  s.files++;
  s.bytes += e.size;
}

/** Copies `src` into `destDir`. Resolves true when everything arrived (so a move may remove it). */
async function copyOne(src, destDir, job, s) {
  const e = find(src);
  if (!e) return s.errors.push(`${src}: not found`), false;
  const list = entriesOf(destDir);
  const target = join(destDir, fullName(e));
  const existing = list.find((x) => same(fullName(x), fullName(e)));
  if (e.isDir) {
    if (existing?.isDir) {
      // Merge: one level is enough for the demo.
      let complete = true;
      for (const child of [...entriesOf(src)]) {
        if (job.cancelled) return false;
        if (child.isDir) {
          const into = entriesOf(target);
          if (!into.some((x) => same(fullName(x), fullName(child)))) into.push({ ...child });
          continue;
        }
        const name = await resolveClash(job, join(src, fullName(child)), child, target, s);
        if (name) placeFile(child, target, name, s);
        else complete = false;
      }
      s.dirs++;
      return complete;
    }
    if (existing) return s.errors.push(`${target}: a file with this name already exists`), false;
    list.push({ ...e });
    cloneSubtree(normalize(src), target, s);
    return true;
  }
  const name = await resolveClash(job, src, e, destDir, s);
  if (!name) return false;
  placeFile(e, destDir, name, s);
  return true;
}

function removeOne(path) {
  const list = entriesOf(parentOf(path));
  const i = list.findIndex((x) => same(fullName(x), nameOf(path)));
  if (i !== -1) list.splice(i, 1);
  removeSubtree(path);
}

function checkName(part) {
  if (!part.trim() || part === "." || part === "..") throw opError("invalidName", "Enter a name");
  const bad = part.match(/[<>:"|?*]/);
  if (bad) throw opError("invalidName", `Names can't contain ${bad[0]}`);
}

function splitName(full, isDir) {
  const i = full.lastIndexOf(".");
  return isDir || i <= 0 ? [full, ""] : [full.slice(0, i), full.slice(i + 1)];
}

const summary = () => ({ files: 0, dirs: 0, bytes: 0, skipped: 0, errors: [], moreErrors: 0, cancelled: false });


// ---------- Search (the demo's version of search.rs) ----------

/** The demo's mask test: same rules as search.rs (`;` or spaces, `|` excludes, no wildcard = anywhere). */
function demoMask(text) {
  const [inc, exc = ""] = text.split("|");
  const parts = (s) => s.split(/[;\s]+/).map((p) => p.trim().toLowerCase()).filter(Boolean);
  const toRe = (p) => {
    if (p === "*.*") return /^/;
    const body = (/[*?]/.test(p) ? p : `*${p}*`).replace(/[.+^${}()[\]\\]/g, "\\$&").replace(/\*/g, ".*").replace(/\?/g, ".");
    return new RegExp(`^${body}$`, "i");
  };
  const include = parts(inc).map(toRe);
  const exclude = parts(exc).filter((p) => !/[\\/]$/.test(p)).map(toRe);
  const skipDirs = parts(exc).filter((p) => /[\\/]$/.test(p)).map((p) => toRe(p.slice(0, -1)));
  return {
    matches: (n) => (include.length ? include.some((r) => r.test(n)) : true) && !exclude.some((r) => r.test(n)),
    skips: (n) => skipDirs.some((r) => r.test(n)),
  };
}

const DEMO_TEXT = "demo file made-up text no real file is read alpha beta gamma delta lisbon café résumé naïve zürich señor the end";

async function demoSearch({ id, spec }) {
  const started = Date.now();
  const root = normalize(spec.root);
  if (find(root)?.isDir === false || (!tree[root] && !find(root) && !/^[A-Z]:\\$/i.test(root))) {
    throw new Error(`${root} is not a folder`);
  }
  const mask = demoMask(spec.mask ?? "");
  const text = (spec.text ?? "").toLowerCase();
  const s = { dirs: 0, files: 0, found: 0, unreadable: 0, cancelled: false, truncated: false, millis: 0 };
  let hits = [];
  demoSearchCancel = false;
  const same = spec.duplicates ?? {}, twins = same.name || same.size || same.contents;
  const inArchives = spec.archives && !spec.comment && !twins && Object.values(spec.attributes ?? {}).every((v) => v == null);
  const attrsOk = (e) => Object.entries(spec.attributes ?? {}).every(([k, v]) => v == null || !!e[k] === v);
  const walk = (path, depth) => {
    // Only folders the demo really lists are entered (made-up listings would never end).
    for (const e of tree[path] ?? (path === root ? entriesOf(path) : [])) {
      const full = join(path, fullName(e));
      const rel = full.slice(root.length).replace(/^\\/, "");
      if (e.isDir) {
        s.dirs++;
        if (mask.skips(fullName(e))) continue;
      } else {
        s.files++;
      }
      const kindOk = e.isDir ? spec.kind !== "files" && !text && spec.minSize == null && spec.maxSize == null : spec.kind !== "dirs";
      const sizeOk = e.isDir || ((spec.minSize == null || e.size >= spec.minSize) && (spec.maxSize == null || e.size <= spec.maxSize));
      const dateOk = (spec.newerThan == null || e.modified >= spec.newerThan) && (spec.olderThan == null || e.modified <= spec.olderThan);
      const textOk = !text || (!/\.(jpg|jpeg|png|gif|webp|svg|tiff?|zip|exe|dll|db|pdf|bin|iso|7z)$/i.test(fullName(e))
        && `${DEMO_TEXT} ${fullName(e).toLowerCase()}`.includes(text));
      const commentOk = !spec.comment || !!commentsOf(path).get(fullName(e).toLowerCase())?.[1].toLowerCase().includes(spec.comment.toLowerCase());
      if (inArchives && /\.(zip|7z|rar)$/i.test(fullName(e)) && !text && spec.kind !== "dirs") {
        for (const [folder, items] of Object.entries(IN_ARCHIVE)) {
          for (const e2 of items.filter((x) => !x.isDir && mask.matches(fullName(x)))) {
            const at = `${rel}\\${folder ? folder + "\\" : ""}`;
            hits.push({ ...e2, name: at + e2.name, path: join(root, at + fullName(e2)), rel: at + fullName(e2), inArchive: true });
          }
        }
      }
      if (attrsOk(e) && !(twins && e.isDir) && kindOk && sizeOk && dateOk && textOk && commentOk && mask.matches(fullName(e))) {
        const cut = rel.lastIndexOf("\\");
        hits.push({ ...e, name: cut === -1 ? e.name : `${rel.slice(0, cut)}\\${e.name}`, path: full, rel });
      }
      if (e.isDir && (spec.depth == null || depth < spec.depth)) walk(full, depth + 1);
    }
  };
  walk(root, 0);
  if (twins) {
    const key = (h) => [same.name && h.rel.split("\\").pop().toLowerCase(), (same.size || same.contents) && h.size].join("|");
    const groups = [...Map.groupBy(hits, key).values()].filter((g) => g.length > 1);
    hits = groups.flatMap((g, i) => g.map((h) => ({ ...h, group: i + 1 })));
  }
  for (let i = 0; i < hits.length; i += 20) {
    if (demoSearchCancel) { s.cancelled = true; break; }
    await sleep(40); // look like a real search: hits arrive in batches
    const batch = hits.slice(i, i + 20);
    s.found += batch.length;
    emit("search-progress", { id, dirs: s.dirs, files: s.files, found: s.found, current: batch[batch.length - 1].path });
    emit("search-hits", { id, hits: batch });
  }
  s.millis = Date.now() - started;
  return s;
}
let demoSearchCancel = false;

// ---------- Space Map (the demo's version of Rust's spacemap.rs) ----------

/** { id, root, node, ready, totals, finished }: the scanned tree; `ready` = top folders read so far. */
let demoMap = null;

/** The folders listed by hand above; the made-up ones (generic) would go on for ever. */
const LISTED = new Set(Object.keys(tree));

/**
 * A folder and everything below it, biggest first. Made-up folders go `made` levels deep.
 * `skip`: { n } leaves hidden and system items out and counts them; null takes everything.
 */
function mapNode(path, name, made, skip = null) {
  const children = [];
  for (const e of LISTED.has(path) || made > 0 ? entriesOf(path) : []) {
    if (e.kind === "link") continue; // links aren't followed
    if (skip && (e.hidden || e.system)) { skip.n++; continue; }
    const full = fullName(e), sub = join(path, full);
    children.push(e.isDir ? mapNode(sub, full, LISTED.has(sub) ? 2 : made - 1, skip) : { name: full, size: e.size, dir: false, files: 1, children: [] });
  }
  return mapFolder(name, children);
}

function mapFolder(name, children) {
  children.sort((a, b) => b.size - a.size || (a.name < b.name ? -1 : 1));
  return { name, dir: true, children, size: children.reduce((n, c) => n + c.size, 0), files: children.reduce((n, c) => n + c.files, 0) };
}

/** The tree as far as the scan has come: top-level folders not read yet are still empty. */
function mapSoFar(m) {
  if (m.finished) return m.node;
  return mapFolder(m.node.name, m.node.children.map((c) => (c.dir && !m.ready.has(c.name) ? mapFolder(c.name, []) : c)));
}

function mapTotals(node, t = { files: 0, dirs: 0, bytes: 0, unreadable: 0, hidden: 0 }) {
  for (const c of node.children) {
    if (c.dir) { t.dirs++; mapTotals(c, t); } else { t.files++; t.bytes += c.size; }
  }
  return t;
}

async function demoMapScan({ id, path, countHidden }) {
  path = normalize(path);
  if (!tree[path] && !find(path)?.isDir) throw `${path}: The system cannot find the path specified.`;
  const skip = countHidden === false ? { n: 0 } : null;
  const node = mapNode(path, path, 2, skip);
  const m = (demoMap = { id, root: path, node, ready: new Set(), totals: null, finished: false, skip: !!skip, left: skip?.n ?? 0 });
  const folders = node.children.filter((c) => c.dir).map((c) => c.name);
  const send = (done, finished) => {
    m.totals = { ...mapTotals(mapSoFar(m)), hidden: m.left };
    emit("spacemap-progress", { id, ...m.totals, done, of: folders.length, finished });
  };
  send(0, false);
  for (const [i, name] of folders.entries()) {
    await sleep(150); // look like a real scan: the folders arrive one by one
    if (demoMap !== m) return m.totals;
    m.ready.add(name);
    send(i + 1, false);
  }
  m.finished = true;
  send(folders.length, true);
  return m.totals;
}

function demoMapView({ id, path, minShare, maxNodes }) {
  const m = demoMap;
  if (!m || m.id !== id) throw "This Space Map scan is gone: scan the folder again.";
  let node = mapSoFar(m);
  for (const name of path) {
    node = node.children.find((c) => c.dir && c.name === name);
    if (!node) throw `${path.join("\\")}: not a folder of this map`;
  }
  let min = Math.max(1, Math.floor(node.size * minShare));
  const sizes = [];
  const collect = (n) => { for (const c of n.children) { if (c.size < min) break; sizes.push(c.size); collect(c); } };
  collect(node);
  if (sizes.length > maxNodes) min = sizes.sort((a, b) => b - a)[maxNodes] + 1;
  const prune = (n) => {
    const children = [];
    for (const c of n.children) { if (c.size < min) break; children.push(prune(c)); }
    const kept = children.reduce((sum, c) => sum + c.size, 0);
    return { name: n.name, size: n.size, dir: n.dir, files: n.files, children, restSize: n.size - kept, restCount: n.children.length - children.length };
  };
  return { root: m.root, path, node: { ...prune(node), name: path.length ? node.name : m.root }, totals: m.totals, finished: m.finished };
}

// ---------- Made-up file contents for the F3 viewer ----------

const demoFiles = new Map();

/**
 * A Markdown file for the review panel: every kind of block, a few things a file may try
 * (they must show as text), and some lines that depend on the folder, so that two files of
 * the same name in two folders differ.
 */
function demoMarkdown(name, folder) {
  const project = nameOf(folder) || "demo";
  const web = /website/i.test(folder);
  return [
    `# ${project}`,
    "",
    `Demo file **${name}**: made-up text, *no real file is read*. It lives in \`${folder}\`.`,
    "",
    "## What is here",
    "",
    web ? "- `index.html`: the start page" : "- `src`: the window (plain JavaScript)",
    web ? "- `pages`: one file per page" : "- `src-tauri`: the engine (Rust)",
    "- `README.md`: this file",
    "  - nested: lists can hold lists",
    "",
    "## To do",
    "",
    "- [x] Write the first version",
    web ? "- [x] Publish it" : "- [ ] Publish it",
    "- [ ] Translate it ~~by hand~~",
    "",
    "## Numbers",
    "",
    "| Part | Files | Size |",
    "|:-----|------:|-----:|",
    web ? "| pages | 12 | 48 KB |" : "| src | 4 | 18 KB |",
    "| docs | 3 | 9 KB |",
    "",
    "> A quote, with a [link](https://example.org/docs \"Links show their address, they don't open\")",
    "> and a picture: ![the logo](logo.svg)",
    "",
    "```js",
    "// Code keeps its spaces and its <tags>.",
    web ? "const site = build(\"pages\");" : "const app = start(\"catamaran\");",
    "```",
    "",
    "1. First",
    "2. Second",
    "",
    "---",
    "",
    "What a file may try, and what it gets: text.",
    "",
    "<script>document.title = \"SCRIPT RAN\"; window.scriptRan = true</script>",
    "",
    "<img src=\"https://example.org/tracker.png\" onerror=\"window.scriptRan = true\">",
    "",
    "[a link that would run code](javascript:window.scriptRan=true)",
    "",
    web ? "Last changed for the website." : "Last changed for the app.",
    "",
  ].join("\r\n");
}

/** Line-by-line rows for two texts, in the shape of the app's compare_files (tools.rs). */
function demoDiff(a, b) {
  const x = a.split(/\r?\n/), y = b.split(/\r?\n/);
  // Longest common subsequence, from the end.
  const lcs = Array.from({ length: x.length + 1 }, () => new Uint16Array(y.length + 1));
  for (let i = x.length - 1; i >= 0; i--) for (let j = y.length - 1; j >= 0; j--) lcs[i][j] = x[i] === y[j] ? lcs[i + 1][j + 1] + 1 : Math.max(lcs[i + 1][j], lcs[i][j + 1]);
  const rows = [];
  let changes = 0, i = 0, j = 0;
  while (i < x.length || j < y.length) {
    if (i < x.length && j < y.length && x[i] === y[j]) { rows.push({ kind: "same", left: x[i], right: y[j], leftLine: ++i, rightLine: ++j }); continue; }
    // A changed block: what only the left has, then what only the right has, paired up.
    const left = [], right = [];
    while (i < x.length || j < y.length) {
      if (i < x.length && j < y.length && x[i] === y[j]) break;
      if (j >= y.length || (i < x.length && lcs[i + 1][j] >= lcs[i][j + 1])) left.push([x[i], ++i]);
      else right.push([y[j], ++j]);
    }
    changes++;
    for (let k = 0; k < Math.max(left.length, right.length); k++) {
      const l = left[k], r = right[k];
      rows.push({ kind: l && r ? "change" : l ? "left" : "right", left: l?.[0] ?? null, right: r?.[0] ?? null, leftLine: l?.[1] ?? null, rightLine: r?.[1] ?? null });
    }
  }
  return { rows, changes };
}

/** Bytes of a demo file: text (5,000 lines), a picture (SVG) or binary data, by extension. */
function demoFile(path) {
  if (demoFiles.has(path)) return demoFiles.get(path);
  const name = nameOf(path);
  let f;
  if (/\.(jpg|jpeg|png|gif|webp|svg|tiff?)$/i.test(name)) {
    const hue = [...name].reduce((h, c) => h + c.charCodeAt(0), 0) % 360;
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="640" height="420" viewBox="0 0 640 420">
<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="hsl(${hue} 70% 60%)"/><stop offset="1" stop-color="hsl(${(hue + 80) % 360} 70% 35%)"/></linearGradient></defs>
<rect width="640" height="420" fill="url(#g)"/><circle cx="470" cy="120" r="56" fill="#fff8" />
<path d="M0 420 L180 230 L300 330 L420 210 L640 420Z" fill="#0005"/>
<text x="24" y="44" font-family="Segoe UI, sans-serif" font-size="22" fill="#fff">Demo picture: ${name.replace(/[<&]/g, "")}</text></svg>`;
    f = { bytes: new TextEncoder().encode(svg), kind: "image", mime: "image/svg+xml" };
  } else if (/\.(md|markdown)$/i.test(name)) {
    f = { bytes: new TextEncoder().encode(demoMarkdown(name, parentOf(path) ?? "")), kind: "text" };
  } else if (/\.html?$/i.test(name)) {
    // A page that tries what a page may not do, for looking at mode 5.
    const text = `<!doctype html><title>Demo</title><style>h1 { color: teal } p { max-width: 40em }</style>
<h1>Demo page ${name}</h1><p>Shown without scripts. <a href="#end">To the end</a> · <a href="https://example.org/">A link outside</a></p>
<script>document.body.innerHTML = "SCRIPT RAN"; top.scriptRan = true</script><p><img src="https://example.org/tracker.png" onerror="top.scriptRan = true" alt="(a picture from outside)">
<button onclick="top.scriptRan = true">A button</button></p>${Array.from({ length: 60 }, (_, i) => `<p>Paragraph ${i + 1}: café, señor.</p>`).join("\n")}<h2 id="end">The end</h2>`;
    f = { bytes: new TextEncoder().encode(text), kind: "text" };
  } else if (/\.pdf$/i.test(name)) {
    // A real PDF, so the review pane has pages to draw.
    f = { bytes: demoPdf(name, /terms/i.test(name) ? 12 : 3), kind: "binary" };
  } else if (/\.(zip|exe|dll|db|bin|iso|7z)$/i.test(name)) {
    const size = Math.min(find(path)?.size ?? 64 * 1024, 256 * 1024);
    const bytes = new Uint8Array(size);
    for (let i = 0; i < size; i++) bytes[i] = (i * 37 + (i >> 8) * 11) & 0xff;
    bytes.set(new TextEncoder().encode("PK\u0003\u0004 demo archive header "), 0);
    f = { bytes, kind: "binary" };
  } else {
    const words = ["alpha", "beta", "gamma", "delta", "Lisbon", "café", "résumé", "naïve", "Zürich", "señor"];
    const lines = [`Demo file ${name}: made-up text, no real file is read.`, ""];
    for (let i = 1; i <= 5000; i++) {
      lines.push(`${String(i).padStart(5)}  ${words[i % words.length]} line ${i} of ${name}${i % 97 === 0 ? "  " + "long ".repeat(60) : ""}`);
    }
    lines.push("", "The end.");
    f = { bytes: new TextEncoder().encode(lines.join("\r\n")), kind: "text" };
  }
  // Line starts (and the end), for the text commands.
  const starts = [0];
  f.bytes.forEach((b, i) => { if (b === 10) starts.push(i + 1); });
  if (starts[starts.length - 1] !== f.bytes.length) starts.push(f.bytes.length + 1);
  f.starts = starts;
  demoFiles.set(path, f);
  return f;
}

/** Index of the line holding byte `offset` (starts is sorted). */
function lineIndexAt(starts, offset) {
  let lo = 0, hi = starts.length - 2;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (starts[mid] <= offset) lo = mid;
    else hi = mid - 1;
  }
  return Math.max(0, lo);
}

// Comments (descript.ion) per folder, kept only while the page is open. Copy, move and delete
// in the demo leave them alone; rename takes them along.
const demoComments = new Map([
  ["c:\\projects\\catamaran", new Map([
    ["readme.md", ["README.md", "Start here: what Catamaran is and how to run it"]],
    ["src", ["src", "The window: plain HTML, CSS and JavaScript"]],
    ["src-tauri", ["src-tauri", "Rust: file engine (core), app commands, MCP server\nBuilt with cargo"]],
  ])],
]);
const commentsOf = (dir) => {
  const key = normalize(dir).toLowerCase();
  if (!demoComments.has(key)) demoComments.set(key, new Map());
  return demoComments.get(key);
};

/** Demo archives with "secret" in their name want the password "demo". */
function demoPassword({ archive, password, options }) {
  password ??= options?.password;
  if (/secret/i.test(archive) && password !== "demo") throw opError("password", `${archive}: ${password ? "wrong password" : "the files in it are protected with a password"}`);
}

let demoClip = { paths: [], folders: [], cut: false, sequence: 0 }; // files on the made-up clipboard
let demoFolders = null; // CD Tree's list of a drive's folders

// ---------- Operation journal (journal.js), over the made-up files ----------
// The real one is core/src/journal.rs. Here every step carries its own way back.

const demoJournal = []; // oldest first: { id, time, kind, who, what, place, items, steps, state, notes, undoneAt }

const manyNames = (paths) => (paths.length > 1 ? `${nameOf(paths[0])} and ${paths.length - 1} more` : nameOf(paths[0] ?? ""));

/** Moves the entry at `from` to the free place `to`, with everything below it. */
function moveEntry(from, to) {
  const e = find(from);
  const list = entriesOf(parentOf(from));
  list.splice(list.indexOf(e), 1);
  const [name, ext] = splitName(nameOf(to), e.isDir);
  entriesOf(parentOf(to)).push({ ...e, name, ext });
  const [a, b] = [normalize(from), normalize(to)];
  for (const key of Object.keys(tree)) {
    if (same(key, a) || key.toLowerCase().startsWith(a.toLowerCase() + "\\")) {
      tree[b + key.slice(a.length)] = tree[key];
      delete tree[key];
    }
  }
}

/** What is at `path` and below, to put back later. */
function takeCopy(path) {
  const below = {};
  for (const key of Object.keys(tree)) {
    if (same(key, path) || key.toLowerCase().startsWith(path.toLowerCase() + "\\")) below[key] = tree[key].map((e) => ({ ...e }));
  }
  return { entry: { ...find(path) }, below };
}

// A step's `undo` returns nothing when it is done, or a text when the item stays ({ never }: for good).
const goBack = (to, from) => ({ undo() {
  if (!find(to)) return { never: `${to}: no longer there, so it can't go back to ${from}` };
  if (find(from)) return `${from}: something else is there now, so ${to} stays where it is`;
  moveEntry(to, from);
} });
const unmake = (path, made, old) => ({ undo() {
  const now = find(path);
  if (!now) return;
  if (!now.isDir && (now.size !== made.size || now.modified !== made.modified)) return `${path}: changed since, left as it is`;
  if (now.isDir && !made.isDir) return `${path}: changed since, left as it is`;
  removeOne(path);
  if (old) entriesOf(parentOf(path)).push(old); // the replaced file was kept
} });
const restore = (path, kept) => ({ undo() {
  if (find(path)) return `${path}: something else is there now, so the deleted item stays in the Recycle Bin`;
  entriesOf(parentOf(path)).push(kept.entry);
  Object.assign(tree, kept.below);
} });

/** Before a command runs: what to look at afterwards. Returns that look, or null. */
function journalBefore(cmd, args) {
  const add = (kind, what, place, items, steps) => {
    if (!steps.length) return;
    demoJournal.push({ id: Date.now() * 1000 + (demoJournal.length % 1000), time: Date.now(), kind, who: "window", what, place, items, steps, state: "done", notes: [], undoneAt: null });
    emit("journal-changed", null);
  };
  switch (cmd) {
    case "transfer": {
      const dest = normalize(args.destDir);
      const plan = args.sources.map((src) => {
        const target = join(dest, args.targetName && args.sources.length === 1 ? args.targetName : nameOf(src));
        const old = find(target);
        return { src, target, old: old && !old.isDir ? { ...old } : null, merged: !!old?.isDir };
      });
      return () => add(args.mode, manyNames(args.sources), dest, args.sources.length, plan.flatMap(({ src, target, old, merged }) => {
        const now = find(target);
        // (a folder merged into an existing one is not followed in the demo)
        if (!now || merged || (old && now.size === old.size && now.modified === old.modified && find(src))) return [];
        if (args.mode === "move" && !find(src)) return old ? [goBack(target, src), { undo() { entriesOf(parentOf(target)).push(old); } }].reverse() : [goBack(target, src)];
        return [unmake(target, { ...now }, old)];
      }));
    }
    case "delete_entries": {
      const kept = args.paths.filter((p) => find(p)).map((p) => [p, takeCopy(p)]);
      return () => add("delete", manyNames(args.paths), parentOf(args.paths[0] ?? "") ?? "", args.paths.length,
        kept.filter(([p]) => !find(p)).map(([p, copy]) => (args.toTrash ? restore(p, copy) : { lost: true })));
    }
    case "create_folder": {
      const first = join(normalize(args.parent), args.name.split(/[\\/]/).filter(Boolean)[0] ?? "");
      const was = !!find(first);
      return () => add("newFolder", args.name.trim(), args.parent, 1, was ? [] : [{ undo() {
        if (find(first) && entriesOf(first).length) return `${first}: not empty, left as it is`;
        removeOne(first);
      } }]);
    }
    case "create_file": {
      const path = join(normalize(args.parent), args.name.trim());
      const was = !!find(path);
      return () => add("newFile", args.name.trim(), args.parent, 1, was || !find(path) ? [] : [unmake(path, { ...find(path) }, null)]);
    }
    case "rename_entry": {
      const from = normalize(args.path);
      return (newName) => {
        const to = join(parentOf(from), newName);
        const step = goBack(to, from);
        const batch = args.batch == null ? null : demoJournal.findLast((e) => e.batch === args.batch && e.state === "done");
        if (batch) {
          batch.steps.push(step);
          batch.items++;
          return;
        }
        add(args.batch == null ? "rename" : "multiRename", args.batch == null ? `${nameOf(from)} -> ${newName}` : args.label ?? "Multi-Rename", parentOf(from), 1, [step]);
        if (args.batch != null) demoJournal.at(-1).batch = args.batch;
      };
    }
    default:
      return null;
  }
}

const openSteps = (e) => e.steps.filter((s) => !s.done && !s.lost);

function journalList() {
  return demoJournal.map((e) => ({
    id: e.id, time: e.time, kind: e.kind, who: e.who, what: e.what, place: e.place, items: e.items,
    steps: e.steps.length, lost: e.steps.filter((s) => s.lost).length, state: e.state, open: openSteps(e).length, undoneAt: e.undoneAt, notes: e.notes,
  })).reverse();
}

async function journalUndo(id) {
  const e = id == null ? demoJournal.findLast((x) => x.state === "done" && openSteps(x).length) : demoJournal.find((x) => x.id === id);
  if (!e) throw opError("other", id == null ? "There is nothing to undo." : "This journal entry is gone.");
  if (!openSteps(e).length) throw opError("other", e.state === "done" ? "Nothing of this operation can be undone." : "This operation was already undone.");
  await sleep(200);
  const report = { id: e.id, undone: 0, left: 0, notes: [], places: [] };
  for (const step of openSteps(e).reverse()) {
    const stays = step.undo();
    if (!stays) {
      step.done = true;
      report.undone++;
      continue;
    }
    report.left++;
    report.notes.push(stays.never ?? stays);
    if (stays.never) step.lost = true;
  }
  e.state = report.left ? "partly" : "undone";
  e.undoneAt = Date.now();
  e.notes = report.notes;
  emit("journal-changed", null);
  return report;
}

// ---------- AI plans (planpane.js), over the made-up files ----------
// The real check is core/src/plan.rs; this one knows its main rules, and the tree and the
// counts are the same sums (plan-text.js).

/** `find` that never makes up a listing: an item in a folder that isn't there doesn't exist. */
function findReal(path) {
  const parent = parentOf(path);
  if (!parent || (parentOf(parent) && !findReal(parent))) return null;
  return find(path);
}

function planSteps(plan, skip) {
  const gone = new Map(); // path → the step that took it away
  const made = new Map(); // path → { step, folder }
  const k = (path) => normalize(path).toLowerCase();
  const n = (step) => step + 1;
  return plan.ops.map((op, index) => {
    const kind = { move: "moved", copy: "copied", rename: "renamed", delete: "deleted", newFolder: "new" }[op.op];
    const source = op.op === "newFolder" ? null : op.from ?? op.path ?? null;
    const target = op.to ?? (op.op === "rename" ? join(parentOf(op.path), op.newName) : op.op === "newFolder" ? op.path : null);
    const entry = source ? findReal(source) : null;
    const s = { index, off: skip.includes(index), kind, source, target, dir: kind === "new" || !!entry?.isDir, implied: [], problem: null, label: op.op };
    if (s.off) return s;
    if (source) {
      if (gone.has(k(source))) s.problem = `${source}: step ${n(gone.get(k(source)))} already moves or deletes it`;
      else if (made.has(k(source))) s.problem = `${source}: step ${n(made.get(k(source)).step)} of this plan puts it there; a plan doesn't change what it made`;
      else if (!entry) s.problem = `${source}: doesn't exist`;
    }
    if (!s.problem && target) {
      if (made.has(k(target))) s.problem = `${target}: step ${n(made.get(k(target)).step)} already puts something there`;
      else if (findReal(target)) s.problem = `${target}: already exists (a plan never writes over anything)`;
      else for (let up = parentOf(target); up && parentOf(up) && !findReal(up) && !made.get(k(up))?.folder; up = parentOf(up)) s.implied.push(up);
    }
    if (s.problem) return s;
    if (source && kind !== "copied") gone.set(k(source), index);
    if (target) made.set(k(target), { step: index, folder: kind === "new" });
    for (const folder of s.implied) made.set(k(folder), { step: index, folder: true });
    return s;
  });
}

function planCheck({ plan, skip }) {
  const steps = planSteps(plan, skip);
  const problems = steps.filter((s) => s.problem).map((s) => ({ op: s.index, message: s.problem }));
  if (!plan.title) problems.unshift({ op: null, message: "The plan needs a title that says what it does" });
  return { problems, ...planTree(steps), counts: planCounts(steps) };
}

/** The ticked steps through the demo's own commands; their journal entries become one. */
async function planApply({ plan, skip, client }) {
  const checked = planCheck({ plan, skip });
  if (checked.problems.length) return { problems: checked.problems, applied: null, journalEntry: null };
  const first = demoJournal.length;
  const applied = { done: 0, total: plan.ops.length - skip.length, stoppedAt: null, error: null, cancelled: false };
  const folder = async (path) => {
    if (!findReal(path)) await demoInvoke("create_folder", { parent: parentOf(path), name: nameOf(path) });
  };
  for (const [i, op] of plan.ops.entries()) {
    if (skip.includes(i)) continue;
    try {
      const target = op.to ?? op.path;
      const missing = [];
      for (let up = op.op === "newFolder" ? target : parentOf(target); op.op !== "delete" && op.op !== "rename" && up && parentOf(up) && !findReal(up); up = parentOf(up)) missing.unshift(up);
      for (const path of missing) await folder(path);
      if (op.op === "move" || op.op === "copy") await demoInvoke("transfer", { sources: [op.from], destDir: parentOf(op.to), mode: op.op, overwrite: "skip", targetName: nameOf(op.to) });
      else if (op.op === "rename") await demoInvoke("rename_entry", { path: op.path, newName: op.newName });
      else if (op.op === "delete") await demoInvoke("delete_entries", { paths: [op.path], toTrash: true });
      applied.done++;
    } catch (err) {
      applied.stoppedAt = i;
      applied.error = err?.message ?? String(err);
      break;
    }
  }
  const mine = demoJournal.splice(first);
  if (!mine.length) return { problems: [], applied, journalEntry: null };
  const entry = { ...mine[0], kind: "plan", who: client ? `mcp: ${client}` : "mcp", what: plan.title, place: checked.base, items: applied.total, steps: mine.flatMap((e) => e.steps) };
  demoJournal.push(entry);
  emit("journal-changed", null);
  return { problems: [], applied, journalEntry: entry.id };
}

export async function demoInvoke(cmd, args = {}) {
  if (cmd === "plan_check") return planCheck(args);
  if (cmd === "plan_apply") return planApply(args);
  if (cmd === "journal_list") return journalList();
  if (cmd === "journal_undo") return journalUndo(args.id);
  const after = journalBefore(cmd, args);
  const out = await demoRun(cmd, args);
  after?.(out);
  return out;
}

async function demoRun(cmd, args = {}) {
  switch (cmd) {
    case "column_values": {
      const byFolder = new Map(); // names of a folder, so 50 000 of them take one pass
      const lookUp = (path) => {
        const parent = parentOf(path) ?? "";
        if (!byFolder.has(parent)) byFolder.set(parent, new Map(parent ? entriesOf(parent).map((e) => [fullName(e).toLowerCase(), e]) : []));
        return byFolder.get(parent).get(nameOf(path).toLowerCase());
      };
      return args.paths.map((path) => {
        const e = lookUp(path);
        return args.fields.map((f) => (!e ? null : {
          created: e.modified - 3 * DAY, accessed: now - DAY, target: e.kind === "link" ? "D:\\Shared" : null,
          shortname: fullName(e).length > 12 ? `${e.name.replace(/[^a-z0-9]/gi, "").slice(0, 6)}~1${e.ext ? `.${e.ext.slice(0, 3)}` : ""}`.toUpperCase() : fullName(e),
          dimensions: /^(jpe?g|png|gif)$/i.test(e.ext) ? `${4000 - (e.size % 7) * 400} x ${3000 - (e.size % 7) * 300}` : null,
        }[f] ?? null));
      });
    }
    case "read_comments":
      return [...commentsOf(args.dir).values()];
    case "read_comments_of":
      return args.dirs.map((dir) => [dir, [...commentsOf(dir).values()]]).filter(([, list]) => list.length);
    case "set_item_comment": {
      const map = commentsOf(args.dir);
      const text = args.comment.replace(/\r\n?/g, "\n").trim();
      if (text) map.set(args.name.toLowerCase(), [args.name, text]);
      else map.delete(args.name.toLowerCase());
      return null;
    }
    case "list_drives":
      return [
        { root: "C:\\", label: "System", kind: "fixed" },
        { root: "D:\\", label: "Data", kind: "fixed" },
        { root: "E:\\", label: "USB Stick", kind: "removable" },
      ];
    case "drive_space": {
      const letter = normalize(args.path)[0].toUpperCase();
      const [label, free, total] = { C: ["System", 41 * GB, 476 * GB], D: ["Data", 802 * GB, 1863 * GB], E: ["USB Stick", 12 * GB, 29 * GB] }[letter]
        ?? ["", 0, 0];
      return { root: `${letter}:\\`, label, free, total };
    }
    case "load_settings":
      return { hotlist: ["D:\\Media\\Photos", "C:\\Projects"] }; // the demo always starts fresh, with two hotlist folders
    case "save_settings":
      confirmWanted = args.settings.confirm;
      return null;
    case "watch_dir":
      return null;
    case "home_dir":
      return DEMO_START[0];
    case "list_dir": {
      const path = normalize(args.path);
      if (find(path)?.isDir === false || /\.zip([\\/]|$)/i.test(path)) throw opError("other", `${path}: not a folder`);
      let entries = [...(tree[path] ?? generic(path))].sort(compare);
      // `?demo&platform=linux`: entries carry permission bits, as the macOS and Linux builds give them.
      if (["linux", "macos"].includes(new URLSearchParams(globalThis.location?.search ?? "").get("platform"))) {
        entries = entries.map((e) => ({ ...e, mode: e.isDir ? 0o755 : e.readonly ? 0o444 : /\.(exe|sh|bat|cmd)$/i.test(e.ext ? `.${e.ext}` : "") ? 0o755 : 0o644 }));
      }
      return { path, parent: parentOf(path), entries };
    }
    case "path_kind": {
      const e = find(normalize(args.path));
      return e ? (e.isDir ? "dir" : "file") : /^[A-Z]:\\?$/i.test(args.path) || tree[normalize(args.path)] ? "dir" : "missing";
    }
    case "list_archive": {
      // Every demo zip holds the same small tree; times are wall-clock values sent as UTC.
      const at = Date.UTC(2025, 6, 14, 18, 5);
      const list = IN_ARCHIVE[args.inner];
      demoPassword(args);
      if (!list) throw new Error(`${args.inner} isn't in ${args.archive}`);
      return { entries: list.map((e) => ({ ...e, modified: at, archive: false })), encrypted: /secret/i.test(args.archive), fixed: /\.rar$/i.test(args.archive) ? "RAR archives can only be read" : null };
    }
    case "extract": {
      await sleep(600);
      const s = summary();
      for (const item of args.items) {
        const isDir = !/\.\w+$/.test(item);
        const list = entriesOf(args.destDir);
        const name = item.split("/").pop();
        if (list.some((e) => same(fullName(e), name))) { s.skipped++; continue; }
        list.push(isDir ? dir_(name) : file(name, 3 * MB, 0));
        if (isDir) s.dirs++; else { s.files++; s.bytes += 3 * MB; }
      }
      return s;
    }
    case "overlay_icons": {
      // A made-up mark (a green dot, lower left) on .json files and node_modules.
      const marks = args.paths.map((p) => (/\.json$|node_modules$/i.test(p) ? 1 : 0));
      const n = args.px;
      const rgba = Array.from({ length: n * n }, (_, i) => (Math.hypot((i % n) - n * 0.25, Math.floor(i / n) - n * 0.75) < n * 0.25 ? [30, 160, 70, 255] : [0, 0, 0, 0])).flat();
      return { marks, pictures: marks.includes(1) && !args.known.includes(1) ? [{ key: "1", size: n, rgba }] : [] };
    }
    case "extract_to_temp":
      demoPassword(args);
      return `C:\\Temp\\catamaran-archives\\${args.inner.split("/").pop()}`;
    case "non_empty_dirs":
      return args.paths.filter((p) => (tree[normalize(p)] ?? generic(p)).length > 0);
    case "create_file": {
      checkName(args.name.trim());
      const list = entriesOf(args.parent);
      if (!list.some((e) => same(fullName(e), args.name.trim()))) list.push(file(args.name.trim(), 0, 0));
      return args.name.trim();
    }
    case "resolve_conflict":
      answerClash[laneOf(args)]?.(args.answer);
      return null;
    case "open_path":
      return `Demo: would open ${args.path}`;
    case "compare_files": {
      // Made-up contents: files of the same name count as identical.
      const [a, b] = [args.left, args.right].map((path) => find(path) ?? { size: 0 });
      // Markdown files have contents that depend on their folder (demoMarkdown).
      if (/\.(md|markdown)$/i.test(args.left) && /\.(md|markdown)$/i.test(args.right)) {
        const [ta, tb] = [args.left, args.right].map((path) => new TextDecoder().decode(demoFile(path).bytes));
        if (ta !== tb) return { identical: false, text: true, firstDifference: 0, leftSize: ta.length, rightSize: tb.length, truncated: false, ...demoDiff(ta, tb) };
      }
      return nameOf(args.left).toLowerCase() === nameOf(args.right).toLowerCase()
        ? { identical: true, text: false, leftSize: b.size || a.size, rightSize: b.size || a.size, rows: [], changes: 0 }
        : { identical: false, text: false, firstDifference: 0, leftSize: a.size, rightSize: b.size, rows: [], changes: 0 };
    }
    case "encode_files": {
      await sleep(400);
      const s = summary();
      const job = { overwrite: args.overwrite, cancelled: false, lane: "front" };
      for (const path of args.paths) {
        const e = find(path);
        const total = partCount(e.size, args.format, args.limit ?? {});
        for (let n = 1; n <= total && !job.cancelled; n++) {
          const [name, ext] = splitName(partName(fullName(e), args.format, n, total), false);
          const part = { ...e, name, ext, size: Math.ceil((e.size / total) * 1.37) + 200, encoded: { e: { ...e }, n, total } };
          const as = await resolveClash(job, path, part, normalize(args.destDir), s);
          if (as) placeFile(part, normalize(args.destDir), as, s);
        }
      }
      return s;
    }
    case "decode_files": {
      await sleep(400);
      const s = summary();
      const job = { overwrite: args.overwrite, cancelled: false, lane: "front" };
      const done = new Set();
      for (const path of args.paths) {
        const from = find(path)?.encoded;
        if (!from) { s.errors.push(`${path}: nothing encoded found (MIME / Base64, UUE, XXE or BinHex)`); continue; }
        const key = `${from.e.name}.${from.e.ext}/${from.total}`;
        if (job.cancelled || (from.total > 1 && done.has(key))) continue;
        done.add(key);
        const as = await resolveClash(job, path, { ...from.e, size: 0, modified: null }, normalize(args.destDir), s);
        if (as) placeFile(from.e, normalize(args.destDir), as, s);
      }
      return s;
    }
    case "decode_to_temp":
      return [`C:\\Temp\\catamaran-archives\\${fullName(find(args.path)?.encoded?.e ?? { name: "file", ext: "bin" })}`];
    case "transfer": {
      const dest = normalize(args.destDir);
      const renamed = args.targetName && args.sources.length === 1 && !same(nameOf(args.sources[0]), args.targetName);
      if (!renamed && args.sources.some((src) => same(parentOf(src) ?? "", dest))) {
        throw opError("sameFolder", "Source and target folder are the same. Pick a different target folder.");
      }
      await sleep(args.background ? 3000 : 700); // long enough to show the progress dialog
      const s = summary();
      // Existing files are asked about one by one (op-conflict), unless the confirmation is off.
      const job = { overwrite: args.overwrite, cancelled: false, lane: laneOf(args) };
      for (const src of args.sources) {
        if (job.cancelled) break;
        if (same(dest, src) || dest.toLowerCase().startsWith(src.toLowerCase() + "\\")) {
          s.errors.push(`${src}: can't put a folder inside itself`);
          continue;
        }
        if (renamed) {
          const e = find(src);
          const list = entriesOf(dest);
          if (list.some((x) => same(fullName(x), args.targetName))) { s.skipped++; continue; }
          const [name, ext] = splitName(args.targetName, e.isDir);
          list.push({ ...e, name, ext });
          if (e.isDir) s.dirs++; else { s.files++; s.bytes += e.size; }
          if (args.mode === "move") removeOne(src);
          continue;
        }
        const complete = await copyOne(src, dest, job, s);
        if (args.mode === "move" && complete) removeOne(src);
      }
      return s;
    }
    case "delete_entries": {
      await sleep(500);
      const s = summary();
      for (const path of args.paths) {
        const e = find(path);
        if (!e) { s.errors.push(`${path}: not found`); continue; }
        if (e.isDir) s.dirs++; else { s.files++; s.bytes += e.size; }
        removeOne(path);
      }
      return s;
    }
    case "cancel_op":
      answerClash[laneOf(args)]?.({ kind: "cancel" });
      return null;
    case "create_folder": {
      const parts = args.name.split(/[\\/]/).filter(Boolean);
      if (!parts.length) throw opError("invalidName", "Enter a name");
      parts.forEach(checkName);
      let dir = normalize(args.parent);
      if (entriesOf(dir).some((e) => same(fullName(e), parts[0])) && parts.length === 1) {
        throw opError("exists", `${join(dir, parts[0])} already exists`);
      }
      for (const part of parts) {
        const list = entriesOf(dir);
        if (!list.some((e) => same(fullName(e), part))) list.push(dir_(part));
        dir = join(dir, part);
        tree[dir] ??= [];
      }
      return parts[0];
    }
    case "rename_entry": {
      const newName = args.newName.trim();
      checkName(newName);
      if (/[\\/]/.test(newName)) throw opError("invalidName", `"${newName}" contains characters that aren't allowed`);
      const e = find(args.path);
      if (!e) throw opError("notFound", `${args.path}: not found`);
      const parent = parentOf(args.path);
      if (!same(fullName(e), newName) && entriesOf(parent).some((x) => same(fullName(x), newName))) {
        throw opError("exists", `${join(parent, newName)} already exists`);
      }
      const oldPath = normalize(args.path);
      const newPath = join(parent, newName);
      const notes = commentsOf(parent);
      const note = notes.get(fullName(e).toLowerCase());
      if (note && args.comments !== false) {
        notes.delete(fullName(e).toLowerCase());
        notes.set(newName.toLowerCase(), [newName, note[1]]);
      }
      for (const key of Object.keys(tree)) {
        if (same(key, oldPath) || key.toLowerCase().startsWith(oldPath.toLowerCase() + "\\")) {
          tree[newPath + key.slice(oldPath.length)] = tree[key];
          delete tree[key];
        }
      }
      [e.name, e.ext] = splitName(newName, e.isDir);
      return newName;
    }
    // F3 viewer: the same commands as viewer.rs, over made-up file contents.
    case "view_open": {
      const f = demoFile(args.path);
      return { size: f.bytes.length, kind: f.kind, mime: f.mime ?? null, textStart: 0, encoding: "utf8" };
    }
    case "view_lines": {
      const f = demoFile(args.path);
      const { starts } = f;
      let i = lineIndexAt(starts, args.offset);
      const lines = [];
      const dec = new TextDecoder({ ansi: "windows-1252", dos: "ibm866", utf16le: "utf-16le" }[args.encoding] ?? "utf-8");
      for (; i < starts.length - 1 && lines.length < args.count; i++) {
        const a = starts[i];
        let b = starts[i + 1] - 1; // without the '\n'
        if (b > a && f.bytes[b - 1] === 13) b--;
        let mark = null;
        if (args.markStart != null) {
          const ma = Math.max(args.markStart, a), mb = Math.min(args.markStart + args.markLen, b);
          if (ma < mb) mark = [dec.decode(f.bytes.subarray(a, ma)).length, dec.decode(f.bytes.subarray(a, mb)).length];
        }
        lines.push({ start: a, text: dec.decode(f.bytes.subarray(a, b)), mark });
      }
      const next = starts[i] ?? f.bytes.length;
      return { lines, next, eof: next >= f.bytes.length };
    }
    case "view_back": {
      const { starts } = demoFile(args.path);
      const i = lineIndexAt(starts, args.offset);
      if (args.count === 0) return starts[i];
      const at = starts[i] === args.offset ? i : i + 1;
      return starts[Math.max(0, at - args.count)];
    }
    case "view_window": {
      // Like viewer.rs's window over an indexed file: lines around an offset or a line number.
      const f = demoFile(args.path);
      const { starts } = f;
      const count = starts.length - 1; // the last entry is the end of the file
      const at = args.line != null ? Math.min(args.line, Math.max(0, count - 1)) : lineIndexAt(starts, Math.min(args.offset ?? 0, Math.max(0, f.bytes.length - 1)));
      const first = Math.max(0, at - args.before);
      const end = args.after ? Math.min(count, at + args.after) : at;
      const page = demoInvoke("view_lines", { ...args, offset: starts[first] ?? 0, count: Math.max(0, end - first) });
      return Promise.resolve(page).then((res) => ({
        lines: res.lines, anchor: at - first, firstLine: first, lineCount: count,
        bof: first === 0, eof: args.after ? end >= count : at >= count, next: starts[end] ?? f.bytes.length,
      }));
    }
    case "view_rows": {
      const f = demoFile(args.path);
      const from = Math.min(args.row * args.width, f.bytes.length);
      return f.bytes.slice(from, Math.min(f.bytes.length, from + args.count * args.width)).buffer;
    }
    case "wheel_scroll_lines":
      return 3;
    case "start_entry":
      return null;
    case "plugins_configure":
      demoPlugins = args;
      return null;
    case "plugin_inspect":
      if (!demoPlugins.on) throw opError("other", "Plugins are switched off (Options > Plugins)");
      return demoPlugin(args.path);
    case "plugin_sums":
      return args.paths.map((p) => (globalThis.demoPluginChanged ? "f" : "a").repeat(64));
    case "plugin_settings": case "plugin_answer": case "plugin_show": case "place_disconnect":
      return null;
    case "plugin_viewer_for":
      return demoPlugins.on ? demoPlugins.list.find((p) => p.kind === "wlx")?.path ?? null : null;
    case "plugin_values":
      await sleep(80);
      return args.paths.map((p) => args.fields.map(([i]) => (i === 0 ? nameOf(p).split(/[ _.-]+/).length : nameOf(p).toUpperCase())));
    case "place_connect":
      return { id: 1, home: "/" };
    case "place_list": case "place_make_folder": case "place_rename": case "place_delete": case "place_download": case "place_upload": case "place_temp_copy":
      return demoInvoke(cmd.replace("place", "ftp"), { ...args, hidden: true });
    case "language_files":
      return demoLanguages.map((f) => ({ path: f.path, language: JSON.parse(f.text).language }));
    case "language_read": {
      const f = demoLanguages.find((x) => same(x.path, args.path));
      if (!f) throw `${args.path}: file not found`;
      return globalThis.demoLanguage ?? f.text;
    }
    case "language_new": {
      const path = `C:\\Users\\demo\\languages\\${args.name}.json`;
      demoLanguages.push({ path, text: args.text });
      return path;
    }
    case "ftp_connect":
      await sleep(600);
      if (args.server.host === "down.example") throw opError("other", "FTP: the server doesn't answer");
      if (args.server.protocol === "s3" && !(args.server.user && (args.server.password || args.saved))) throw opError("password", "The store wants an access key and its secret key");
      if (args.server.protocol === "s3") return { id: 1, home: "/" };
      if (args.server.tls && !args.server.trusted) throw opError("certificate", "0D:A9:60:74:12:4B:82:D0\nit was issued by nobody Windows knows");
      if (args.server.protocol === "sftp" && !args.server.trusted) throw opError("certificate", "SHA256:Qm3xY0cT1f8kUuWv5nJr2hZp9sLdEa7Bg4Ni6Xo0Kt8\nIt isn't known yet (ssh-ed25519 key): somebody could be pretending to be this server. If its administrator gave you the fingerprint, compare the two");
      if (args.server.user && !args.server.password && !args.saved) throw opError("password", "The server refused the login: 530 wrong");
      return { id: 1, home: "/pub" };
    case "ftp_cancel_connect": case "ftp_disconnect": case "ftp_rename_password":
      return null;
    // The saved logins: the demo's master password is "demo demo".
    case "ftp_save_password":
      if (demoLogins.exists && !demoLogins.open) throw opError("other", "The saved logins are locked: they need the master password first");
      demoLogins.names = demoLogins.names.filter((n) => !same(n, args.name));
      if (args.password) demoLogins.names.push(args.name);
      return null;
    case "logins_state":
      return { exists: demoLogins.exists, open: demoLogins.open, has: demoLogins.open && demoLogins.names.some((n) => same(n, args.name ?? "")) };
    case "logins_unlock":
      await sleep(150);
      if (demoLogins.exists && args.master !== demoLogins.master) throw opError("password", "That isn't the master password");
      Object.assign(demoLogins, { exists: true, open: true, master: args.master });
      return null;
    case "logins_lock":
      demoLogins.open = false;
      return null;
    case "logins_names":
      return [...demoLogins.names];
    case "logins_change_master":
      if (args.old !== demoLogins.master) throw opError("password", "That isn't the master password");
      Object.assign(demoLogins, { open: true, master: args.new });
      return null;
    case "logins_delete_all":
      Object.assign(demoLogins, { exists: false, open: false, names: [] });
      return null;
    case "ftp_list": {
      await sleep(150);
      const list = demoServer[args.dir];
      if (!list) throw opError("notFound", `The server refused: 550 ${args.dir}: no such folder`);
      return list.filter((e) => args.hidden || !e.name.startsWith("."));
    }
    case "ftp_make_folder": {
      const at = args.path.lastIndexOf("/");
      (demoServer[args.path.slice(0, at) || "/"]).push(dir(args.path.slice(at + 1), 0));
      demoServer[args.path] = [];
      return null;
    }
    case "ftp_rename": {
      const at = args.from.lastIndexOf("/");
      const e = demoServer[args.from.slice(0, at) || "/"].find((x) => same(fullName(x), args.from.slice(at + 1)));
      [e.name, e.ext] = splitName(args.to.slice(at + 1), e.isDir);
      return null;
    }
    case "ftp_delete": {
      const s = summary();
      for (const it of args.items) {
        const at = it.path.lastIndexOf("/");
        const list = demoServer[it.path.slice(0, at) || "/"];
        list.splice(list.findIndex((x) => same(fullName(x), it.path.slice(at + 1))), 1);
        if (it.isDir) s.dirs++; else s.files++;
      }
      return s;
    }
    case "ftp_download": {
      await sleep(700);
      const s = summary();
      for (const it of args.items) {
        const [name, ext] = splitName(args.targetName ?? it.path.split("/").pop(), it.isDir);
        entriesOf(normalize(args.destDir)).push({ ...(it.isDir ? dir(name, 0) : file("x", it.size, 0)), name, ext, modified: it.modified });
        if (it.isDir) s.dirs++; else { s.files++; s.bytes += it.size; }
      }
      if (args.take) await demoInvoke("ftp_delete", { items: args.items });
      return s;
    }
    case "ftp_upload": {
      await sleep(700);
      const s = summary();
      for (const src of args.sources) {
        const e = find(src);
        const [name, ext] = splitName(args.targetName ?? nameOf(src), e?.isDir);
        const there = demoServer[args.dir];
        const at = there.findIndex((x) => x.name === name && x.ext === ext);
        there.splice(at < 0 ? there.length : at, 1, { ...(e ?? file("x", 100, 0)), name, ext });
        if (e?.isDir) s.dirs++; else { s.files++; s.bytes += e?.size ?? 100; }
        if (args.take) removeOne(src);
      }
      return s;
    }
    case "ftp_temp_copy":
      await sleep(400);
      return "C:\\Projects\\catamaran\\README.md";
    case "ftp_file_stamp":
      return demoStamp();
    case "ftp_read_list":
      return "ftp://ftp.example.org/pub/notes.txt\nhttp://not.ftp/x\n";
    case "net_connect_dialog": case "net_disconnect_dialog": case "net_share_folder":
      return false;
    case "net_shared":
      return [{ name: "Photos", path: "D:\\Media\\Photos" }];
    case "net_unshare":
      return null;
    case "net_computers":
      await sleep(600);
      return [{ name: "Home server", path: "\\\\HOMESERVER" }];
    case "net_shares":
      return [{ name: "media", path: `${args.server}\\media` }];
    case "folders_among":
      return args.paths.map((path) => !!find(path)?.isDir);
    case "clipboard_put_files":
      demoClip = { paths: args.paths, folders: args.paths.map((path) => !!find(path)?.isDir), cut: args.cut, sequence: (demoClip.sequence ?? 0) + 1 };
      return null;
    case "clipboard_files":
      return demoClip;
    case "clipboard_done":
      if (demoClip.sequence === args.sequence) demoClip = { ...demoClip, paths: [], folders: [], cut: false };
      return null;
    case "shell_context_menu":
      throw "The Windows context menu is only in the desktop app";
    case "view_bytes": {
      const f = demoFile(args.path);
      return f.bytes.slice(args.offset, args.offset + args.len).buffer;
    }
    case "view_text": {
      const { bytes } = demoFile(args.path);
      const place = ([at, col]) => at + new TextEncoder().encode(new TextDecoder().decode(bytes.subarray(at, at + 4096)).slice(0, col)).length;
      return new TextDecoder().decode(bytes.subarray(place(args.from), place(args.to)));
    }
    case "view_find_cancel":
      return null;
    case "view_find": {
      if (args.needle === "slow") await sleep(3000); // (for trying Esc while a search runs)
      const f = demoFile(args.path);
      const hay = new TextDecoder("latin1").decode(f.bytes);
      const needle = args.needle;
      const h = args.ignoreCase ? hay.toLowerCase() : hay;
      const n = args.ignoreCase ? needle.toLowerCase() : needle;
      const at = args.backwards ? h.lastIndexOf(n, args.from - 1) : h.indexOf(n, args.from);
      return at < 0 || (args.backwards && args.from === 0) ? null : at;
    }
    case "view_page_url":
      return "http://dpimg.localhost/demo/";
    case "view_charset":
      return "\0".repeat(128).replace(/\0/g, (_, i) => String.fromCharCode(i)) + "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜø£Ø×ƒáíóúñÑªº¿®¬½¼¡«»░▒▓│┤ÁÂÀ©╣║╗╝¢¥┐└┴┬├─┼ãÃ╚╔╩╦╠═╬¤ðÐÊËÈıÍÎÏ┘┌█▄¦Ì▀ÓßÔÒõÕµþÞÚÛÙýÝ¯´\u00AD±‗¾¶§÷¸°¨·¹³²■\u00A0";
    case "preview_show":
      throw "Explorer previews are only in the desktop app";
    // The review panel (review.js): the same commands as review.rs, over the made-up files.
    case "review_text": {
      const f = demoFile(args.path);
      if (f.kind !== "text") return { isText: false, text: "", size: f.bytes.length, truncated: false };
      const cut = f.bytes.length > args.maxBytes;
      let text = new TextDecoder().decode(f.bytes.subarray(0, args.maxBytes));
      if (cut) text = text.slice(0, text.lastIndexOf("\n") + 1);
      return { isText: true, text, size: f.bytes.length, truncated: cut };
    }
    case "review_folder": {
      await sleep(150);
      const path = normalize(args.path);
      const skip = args.skipHidden ? { n: 0 } : null;
      const node = mapNode(path, nameOf(path), 2, skip);
      const t = mapTotals(node);
      const items = node.children.map((c) => ({ name: c.name, dir: c.dir, size: c.size, files: c.dir ? c.files : 0 }));
      const rest = items.splice(args.top);
      return { files: t.files, folders: t.dirs, bytes: t.bytes, hidden: skip?.n ?? 0, unreadable: 0, partial: false, items, more: rest.length, moreBytes: rest.reduce((n, c) => n + c.size, 0) };
    }
    case "review_cancel":
      return null;
    case "share_addresses": // phone link: nothing listens in the demo
      return ["192.168.1.20", "127.0.0.1"];
    case "share_start":
      demoShare = { on: true, url: `http://${args.address ?? "192.168.1.20"}:49152/3f9c1e07a5b24d68c0e1f2a3b4c5d6e7/`, folder: args.path, uploads: args.uploads, devices: 0, sent: 0, received: 0, ended: false };
      return { ...demoShare, qr: demoQr(demoShare.url) };
    case "share_status":
      if (demoShare) demoShare.devices = 1; // a phone "connects" after the first look
      return demoShare ? { ...demoShare, qr: args.qr ? demoQr(demoShare.url) : null } : { on: false, ended: false };
    case "share_stop":
      demoShare = null;
      return null;
    case "tc_import_usual":
      return "C:\\Users\\demo\\AppData\\Roaming\\GHISLER\\wincmd.ini";
    case "tc_import_read": {
      // Made-up answers in the shape of core/src/tcimport.rs; no file is read.
      const path = String(args.path).trim().replace(/^"|"$/g, "");
      const none = { kind: "unknown", size: 0, sections: 0, hotlist: [], startMenu: [], bar: [], barFile: "", shortcuts: [], commandLines: [], showHidden: null, elsewhere: [], cut: 0 };
      const item = (title, command, more = {}) => ({ title, depth: 0, command, params: "", dir: "", sep: false, submenu: false, ...more });
      if (!path) throw "Type the file's path or pick it with Browse first.";
      if (/\.bar$/i.test(path)) {
        const b = (command, more = {}) => ({ command, params: "", dir: "", tip: "", sep: !command, ...more });
        return { ...none, kind: "bar", size: 612, sections: 1, bar: [
          b("cm_RereadSource", { tip: "Reread" }), b(""), b("cm_SrcShort"), b("cm_SrcLong"), b("cm_SrcThumbs"), b(""),
          b("C:\\Tools\\Editor\\editor.exe", { params: "%P%N", dir: "C:\\Tools\\Editor", tip: "My editor" }), b("cd D:\\Media\\Photos", { tip: "Photos" }),
          b("cm_PackFiles"), b("cm_UnpackFiles"), b("cm_FtpConnect"), b("cm_SwitchLongNames"), b("%COMMANDER_PATH%\\TcUsbRun.exe"),
        ] };
      }
      if (/wincmd.*\.ini$|\.ini$/i.test(path)) {
        return { ...none, kind: "settings", size: 18_432, sections: 23, showHidden: true, barFile: "%COMMANDER_PATH%\\DEFAULT.BAR",
          hotlist: [
            item("&Projects", "cd C:\\Projects\\"), item("&Website", "cd C:\\Projects\\website"),
            { ...item("Media", ""), submenu: true }, item("&Photos", "cd D:\\Media\\Photos", { depth: 1 }), item("&Music", "cd D:\\Media\\Music", { depth: 1 }),
            item("Desktop", "cm_OpenDesktop"), item("Home", "cd %USERPROFILE%"),
          ],
          startMenu: [
            item("&Notepad", "notepad.exe", { params: "%P%N" }),
            { ...item("Tools", ""), submenu: true }, item("&Calculator", "calc.exe", { depth: 1 }), item("Sync &list", "C:\\Tools\\sync.exe", { params: "%L", depth: 1 }),
            { ...item("", ""), sep: true }, item("&Search", "cm_SearchFor"),
          ],
          shortcuts: [{ key: "C+D", command: "cm_DirectoryHotlist" }, { key: "CS+F5", command: "cm_SrcThumbs" }, { key: "A+F3", command: "cm_List" }, { key: "W+E", command: "cm_ExecuteDOS" }, { key: "C+B", command: "cm_SwitchLongNames" }],
          commandLines: ["dir /s", "ping example.org"],
          elsewhere: [{ section: "Colors", file: "%COMMANDER_PATH%\\colors.ini" }],
        };
      }
      if (/\.(txt|md)$/i.test(path)) return { ...none, size: 2048, sections: 0 };
      throw `Couldn't open ${path}: The system cannot find the file specified. (os error 2)`;
    }
    case "mcp_program": // the setup assistant's last page
      return { path: "C:\\Program Files\\Catamaran\\catamaran-mcp.exe", exists: true };
    case "review_pdf": {
      const { bytes } = demoFile(args.path);
      const text = new TextDecoder("latin1").decode(bytes);
      return { size: bytes.length, version: "1.4", pages: Number(/\/Count (\d+)/.exec(text)?.[1] ?? 0) || null, encrypted: false };
    }
    case "view_image_url": {
      // The app serves pictures on its dpimg scheme; the demo hands out a blob URL instead.
      const f = demoFile(args.path);
      if (f.kind !== "image") throw "Not an image this viewer can show (PNG, JPEG, GIF, WebP, BMP, ICO or SVG).";
      return URL.createObjectURL(new Blob([f.bytes], { type: f.mime }));
    }
    case "dirtree_load":
      return demoFolders?.root === args.root ? demoFolders.info : null;
    case "dirtree_cancel":
      return null;
    case "dirtree_scan": {
      const paths = [];
      const walk = (path) => {
        for (const e of tree[path] ?? []) if (e.isDir) { paths.push(join(path, fullName(e))); walk(join(path, fullName(e))); }
      };
      walk(args.root);
      for (let n = 1; n < 4; n++) { await sleep(120); emit("dirtree-progress", Math.round((paths.length * n) / 4)); }
      demoFolders = { root: args.root, paths, info: { scanned: Date.now(), folders: paths.length } };
      return demoFolders.info;
    }
    case "dirtree_find": {
      const want = args.text.toLowerCase();
      const hits = (demoFolders?.paths ?? []).filter((p) => nameOf(p).toLowerCase().includes(want))
        .sort((a, b) => !nameOf(a).toLowerCase().startsWith(want) - !nameOf(b).toLowerCase().startsWith(want));
      return { paths: hits.slice(0, 500), total: hits.length };
    }
    case "thumbnails": {
      // Pictures as Rust sends them: width, height, RGBA. The demo paints a sky for each .jpg.
      const parts = args.paths.map((path) => {
        if (!/\.(jpe?g|png|webp)$/i.test(path)) return new Uint8Array(8);
        const w = args.size, h = Math.round(args.size * 0.66);
        const seed = [...path].reduce((n, c) => (n * 31 + c.charCodeAt(0)) % 360, 7);
        const cv = Object.assign(document.createElement("canvas"), { width: w, height: h });
        const g = cv.getContext("2d");
        g.fillStyle = `hsl(${seed} 60% 70%)`;
        g.fillRect(0, 0, w, h);
        g.fillStyle = `hsl(${(seed + 140) % 360} 45% 35%)`;
        g.fillRect(0, h * 0.62, w, h);
        const out = new Uint8Array(8 + w * h * 4);
        new DataView(out.buffer).setUint32(0, w, true);
        new DataView(out.buffer).setUint32(4, h, true);
        out.set(g.getImageData(0, 0, w, h).data, 8);
        return out;
      });
      await sleep(60);
      return new Blob(parts).arrayBuffer();
    }
    case "dir_size": {
      const total = { files: 0, dirs: 0, bytes: 0, unreadable: 0 };
      for (const path of args.paths) {
        const e = find(path);
        if (!e?.isDir) { total.files++; total.bytes += e?.size ?? 0; continue; }
        const s = summary();
        cloneSubtree(normalize(path), "\u0000measure", s); // reuse the counting, then drop the copy
        removeSubtree("\u0000measure");
        total.files += s.files; total.dirs += s.dirs; total.bytes += s.bytes;
      }
      return total;
    }
    case "spacemap_scan":
      return demoMapScan(args);
    case "spacemap_view":
      return demoMapView(args);
    case "spacemap_refresh": {
      // The demo rebuilds the whole tree; the app rereads only the folder that changed.
      const m = demoMap;
      if (!m || m.id !== args.id || !m.finished) return false;
      const was = JSON.stringify(m.node);
      m.node = mapNode(m.root, m.root, 2, m.skip ? { n: 0 } : null);
      m.totals = { ...mapTotals(m.node), hidden: m.left };
      return JSON.stringify(m.node) !== was;
    }
    case "spacemap_close":
      demoMap = null;
      return null;
    case "search_start":
      return demoSearch(args);
    case "search_cancel":
      demoSearchCancel = true;
      return null;
    case "search_restat":
      return args.paths.map((p) => {
        const e = find(p);
        if (!e) return null;
        const rel = p.slice(normalize(args.root).length).replace(/^\\/, "");
        const cut = rel.lastIndexOf("\\");
        return { ...e, name: cut === -1 ? e.name : `${rel.slice(0, cut)}\\${e.name}`, path: p, rel };
      }).filter(Boolean);
    case "pack": {
      await sleep(300);
      const [folder, name] = [parentOf(args.dest), nameOf(args.dest)];
      const list = entriesOf(folder);
      if (!list.some((e) => same(fullName(e), name))) list.push(file(name, 5 * MB, 0));
      return { ...summary(), files: args.sources.length, bytes: 5 * MB };
    }
    case "unpack":
    case "test_archive":
    case "archive_add":
    case "unlock_archive":
    case "archive_copy":
    case "archive_delete":
    case "run_packer":
      demoPassword(args);
      await sleep(200);
      return { ...summary(), files: 4, bytes: 9 * MB };
    case "set_volume_label":
      throw new Error("Demo: volume labels can't be changed in the demo");
    case "short_date_pattern":
      return "dd-MMM-yy";
    case "system_info":
      return { os: "Microsoft Windows [Version 10.0.19045] (demo)", computer: "DEMO-PC", user: "demo", cpu: "Demo CPU", cpus: 8, memoryTotal: 16 * GB, memoryFree: 9 * GB, uptimeSecs: 93_784 };
    case "association_get":
      return { name: "Notepad", program: "C:\\Windows\\System32\\notepad.exe", userChoice: /^\.?txt$/i.test(args.ext), ours: false };
    case "association_set":
      return { name: null, program: args.command, userChoice: false, ours: true };
    case "pick_file":
      return globalThis.demoPick ?? "C:\\Program Files\\Demo\\editor.exe";
    case "open_with_command":
      return `Demo: would start ${args.command} for ${nameOf(args.path)}`;
    case "edit_file":
      return `Demo: would open ${nameOf(args.path)} in Notepad`;
    case "run_command":
      return `Demo: would run "${args.line}" in ${args.cwd}${args.keepOpen ? " (window stays open)" : ""}`;
    case "open_terminal":
      return `Demo: would open a command prompt in ${args.path}`;
    case "special_dir":
      return "C:\\Users\\Demo\\Desktop";
    case "exit_app":
      return "Demo: the app would close now";
    default:
      throw new Error(`Demo mode has no command '${cmd}'`);
  }
}

const dir_ = (name) => dir(name, 0);
