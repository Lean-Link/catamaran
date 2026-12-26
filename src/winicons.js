// Windows' icons in the file lists (Options > Icons): file types, programs' own icons, overlays.
//
// Each file type (extension, or folders) gets a short class name (w0, w1…) the first time a row
// shows it; its picture arrives a moment later as one CSS rule, so rows never wait for icons and
// a folder of thousands of files asks Windows once per type. Until then, and for any type Windows
// has no icon for, the built-in drawing shows.
// Programs, shortcuts and icon files show their own picture instead (as in the original), asked
// for by path: file_icons.rs OWN_ICON_EXTS. Shortcuts get Windows' arrow overlay.
// Overlays (the small marks of cloud, version control and share tools) belong to single files:
// they are asked for only for rows in sight, when the list has stood still for a moment.

const OWN_ICON_EXTS = new Set(["exe", "lnk", "ico", "cur", "ani", "url", "scr", "cpl", "appref-ms"]);
const OVERLAY_WAIT = 200;
const OVERLAY_BATCH = 60;

/** Pixels to ask Windows for: sharp at the screen's scaling, never enlarged. */
export const iconPixels = (size, ratio) => [16, 32, 48].find((px) => px >= Math.round(size * ratio * 0.75)) ?? 48;

/**
 * The next paths to ask overlays for: the files in sight that haven't been asked since the
 * folder was read. `rows`: paths, in order; `asked`: a Set, filled here.
 */
export function overlayBatch(rows, asked, max = OVERLAY_BATCH) {
  const out = [];
  for (const path of rows) {
    if (out.length >= max) break;
    if (asked.has(path)) continue;
    asked.add(path);
    out.push(path);
  }
  return out;
}

/**
 * app: { call, demo, settings, joinPath, fullName, isNetwork(path), builtinOnly }
 * (`builtinOnly`: macOS and Linux, where Windows' icons and overlay marks don't exist)
 */
export function createWinIcons(app) {
  const { call, settings, joinPath, fullName } = app;
  let classes = new Map(), files = new Map();
  const pending = new Set(), pendingFiles = new Set(), known = new Set();
  let timer = 0, sheet = null, px = 16, round = 0;
  const wanted = () => iconPixels(settings.display.iconSize, devicePixelRatio);

  /** The extra classes of an entry's icon ("" when Windows' icons are off). */
  function classOf(p, it) {
    const mark = overlayOf(p, it);
    if (app.demo || app.builtinOnly || it.up || settings.display.iconSource !== "windows") return mark;
    const key = it.isDir ? "/dir" : (it.ext ?? "").toLowerCase();
    if (key !== "/dir" && !/^[\p{L}\p{N}_\-+~$#]{0,32}$/u.test(key)) return mark;
    let cls = classes.get(key);
    if (!cls) {
      cls = `w${classes.size}`;
      classes.set(key, cls);
      pending.add(key);
      schedule();
    }
    // A program's own icon on top of its type icon (shown until the own one arrives, or if the
    // file has none). Not inside archives: there's no file to read it from.
    if (!it.isDir && OWN_ICON_EXTS.has(key) && !p.arc) {
      const path = joinPath(p.path, fullName(it));
      let own = files.get(path.toLowerCase());
      if (!own) {
        own = `f${files.size}`;
        files.set(path.toLowerCase(), own);
        pendingFiles.add(path);
        schedule();
      }
      return ` ${cls} ${own}${mark}`;
    }
    return ` ${cls}${mark}`;
  }

  function schedule() {
    clearTimeout(timer);
    timer = setTimeout(load, 20);
  }

  async function load() {
    const keys = [...pending];
    const paths = [...pendingFiles];
    pending.clear();
    pendingFiles.clear();
    px = wanted();
    const mine = round;
    if (keys.length) addRules(await fetchIcons("file_type_icons", { keys, px }), (key) => mine === round && classes.get(key));
    // Own icons read files (a shortcut's target may be on a slow drive): in batches, after the
    // type icons, so the list never waits for them.
    for (let i = 0; i < paths.length && mine === round; i += 100) {
      addRules(await fetchIcons("file_icons", { paths: paths.slice(i, i + 100), px }), (key) => mine === round && files.get(key.toLowerCase()));
    }
  }

  async function fetchIcons(command, args) {
    try {
      return await call(command, args);
    } catch (err) {
      console.warn("No Windows icons:", err);
      return [];
    }
  }

  function addRules(icons, classFor) {
    if (!icons.length) return;
    if (!sheet) {
      const style = document.createElement("style");
      style.id = "windows-icons";
      document.head.append(style); // after styles.css, so these rules win over the built-in ones
      sheet = style.sheet;
    }
    const canvas = document.createElement("canvas");
    const ctx = canvas.getContext("2d");
    for (const { key, size, rgba } of icons) {
      const cls = classFor(key);
      if (!cls) continue;
      canvas.width = canvas.height = size;
      ctx.putImageData(new ImageData(new Uint8ClampedArray(rgba), size, size), 0, 0);
      const url = `url("${canvas.toDataURL("image/png")}")`;
      // Own icons (f…) are more specific than type icons (w…), so they win on the same row;
      // overlays (o…) are a picture of their own on top.
      const rule = cls.startsWith("o") ? `.fi.${cls} { --ov: ${url}; }` : `${cls.startsWith("f") ? ".fi.fi" : ".fi"}.${cls} { --fi: ${url}; }`;
      sheet.insertRule(rule, sheet.cssRules.length);
    }
  }

  /** After Options: other sizes need other pictures. */
  function refresh() {
    if (wanted() === px) return;
    px = wanted();
    round++;
    classes = new Map();
    files = new Map();
    pending.clear();
    pendingFiles.clear();
    known.clear();
    while (sheet?.cssRules.length) sheet.deleteRule(0);
  }

  // ---- overlays ----

  const overlaysOn = (p) => !app.builtinOnly && settings.display.overlayIcons && settings.display.icons && !p.arc && p.path && !app.isNetwork(p.path);

  function overlayOf(p, it) {
    if (it.up || !p.overlays?.marks.size || !settings.display.overlayIcons) return "";
    const n = p.overlays.marks.get(joinPath(p.path, fullName(it)).toLowerCase());
    return n ? ` o${n}` : "";
  }

  /** The panel's folder was read (again): marks are asked for anew; the old ones stay until then. */
  function folderRead(p, sameFolder) {
    p.overlays = { asked: new Set(), marks: (sameFolder && p.overlays?.marks) || new Map(), timer: 0, busy: false };
  }

  /** Rows were drawn: asks for the marks of the ones in sight once the list stands still. */
  function rowsDrawn(p) {
    if (!overlaysOn(p)) return;
    p.overlays ?? folderRead(p, false);
    clearTimeout(p.overlayTimer);
    p.overlayTimer = setTimeout(() => askOverlays(p), OVERLAY_WAIT);
  }

  async function askOverlays(p) {
    const state = p.overlays;
    if (!overlaysOn(p) || state.busy) return;
    state.busy = true;
    try {
      while (p.overlays === state) {
        const inSight = [...p.rows.keys()].map((i) => p.items[i]).filter((it) => it && !it.up).map((it) => joinPath(p.path, fullName(it)));
        const paths = overlayBatch(inSight, state.asked);
        if (!paths.length) break;
        const { marks, pictures } = await call("overlay_icons", { paths, px: wanted(), known: [...known] });
        if (p.overlays !== state) break; // another folder by now
        for (const pic of pictures) known.add(Number(pic.key));
        addRules(pictures, (key) => `o${key}`);
        show(p, state, paths, marks);
      }
    } catch (err) {
      console.warn("No overlay icons:", err);
    } finally {
      state.busy = false;
    }
  }

  function show(p, state, paths, marks) {
    const changed = new Map();
    paths.forEach((path, i) => {
      const key = path.toLowerCase();
      if ((state.marks.get(key) ?? 0) === marks[i]) return;
      if (marks[i]) state.marks.set(key, marks[i]);
      else state.marks.delete(key);
      changed.set(key, marks[i]);
    });
    if (!changed.size) return;
    for (const [i, row] of p.rows) {
      const it = p.items[i];
      const mark = it && !it.up ? changed.get(joinPath(p.path, fullName(it)).toLowerCase()) : undefined;
      const icon = mark !== undefined && row.querySelector(".fi");
      if (!icon) continue;
      icon.className = icon.className.replace(/ o\d+/g, "") + (mark ? ` o${mark}` : "");
    }
  }

  return { classOf, refresh, folderRead, rowsDrawn };
}
