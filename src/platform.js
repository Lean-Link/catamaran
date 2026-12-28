// What differs between Windows and the builds for macOS and Linux, as far as the window
// decides it: which system this is, the Attr column, the context menu that stands in for
// Explorer's, the Properties text, and the options that only Windows can offer.
// Pure functions, tested by tests/platform.test.mjs. On Windows nothing here changes anything.

/**
 * "windows", "macos" or "linux", from the web view's own description of itself.
 * `override` (the browser demo's `?platform=`) wins when it names one of the three.
 */
export function platformOf(userAgent, override = null) {
  if (["windows", "macos", "linux"].includes(override)) return override;
  const ua = String(userAgent ?? "");
  if (/Windows/i.test(ua)) return "windows";
  if (/Mac OS X|Macintosh/i.test(ua)) return "macos";
  if (/Linux|X11|BSD/i.test(ua)) return "linux";
  return "windows";
}

/**
 * On a Mac the Option key (Alt) with a letter or a digit types another character: Option+N
 * starts a "˜", Option+F is "ƒ". For the keys that mean Alt+letter (the menus' letters,
 * shortcuts, the quick search) this gives the letter or digit back, from the key's place on
 * the keyboard (as on a US keyboard). `null`: the key is left as it is.
 */
export function macAltKey(e) {
  if (!e.altKey || e.metaKey) return null;
  const m = /^(?:Key([A-Z])|Digit([0-9]))$/.exec(e.code ?? "");
  if (!m) return null;
  return m[2] ?? (e.shiftKey ? m[1] : m[1].toLowerCase());
}

/**
 * macOS only: every key press with Option reaches the window's key handlers as Alt+letter
 * (`macAltKey`), except in a text field, where Option goes on typing its characters as in
 * every Mac program. Call it before any other key handler is set up. Nothing happens elsewhere.
 */
export function altLettersOnMac(win, platform) {
  if (platform !== "macos") return;
  win.addEventListener(
    "keydown",
    (e) => {
      const t = e.target;
      if (t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName ?? ""))) return;
      const key = macAltKey(e);
      if (key !== null && key !== e.key) Object.defineProperty(e, "key", { value: key });
    },
    true,
  );
}

/** Permission bits as `ls -l` writes them: 0o755 -> `rwxr-xr-x` (with s / t for the special bits). */
export function modeText(mode) {
  let out = "";
  for (const [shift, special, mark] of [[6, 0o4000, "s"], [3, 0o2000, "s"], [0, 0o1000, "t"]]) {
    const bits = (mode >> shift) & 7;
    const on = (mode & special) !== 0;
    const x = (bits & 1) !== 0;
    out += (bits & 4 ? "r" : "-") + (bits & 2 ? "w" : "-") + (on ? (x ? mark : mark.toUpperCase()) : x ? "x" : "-");
  }
  return out;
}

/**
 * The Attr column. An entry with permission bits (macOS and Linux) shows them; any other
 * shows the original's `rahs`: r(ead-only) a(rchive) h(idden) s(ystem), "-" when off.
 */
export function attrText(it) {
  if (Number.isInteger(it.mode)) return modeText(it.mode);
  return (it.readonly ? "r" : "-") + (it.archive ? "a" : "-") + (it.hidden ? "h" : "-") + (it.system ? "s" : "-");
}

/**
 * The context menu where Explorer's doesn't exist: `items` are the files and folders it is
 * for (none: the folder's background). "-" is a separator line.
 */
export function contextMenuItems(items) {
  if (!items.length) {
    return [{ id: "copypath", label: "Copy Path" }, "-", { id: "properties", label: "Properties" }];
  }
  const one = items.length === 1;
  return [
    ...(one ? [{ id: "open", label: "Open" }] : []),
    ...(one ? [{ id: "opendefault", label: items[0].isDir ? "Open in the System's File Manager" : "Open With the Default Program" }] : []),
    ...(one && !items[0].isDir ? [{ id: "view", label: "View (Lister)" }] : []),
    { id: "pack", label: "Pack files…" },
    "-",
    { id: "copypath", label: one ? "Copy Path" : "Copy Paths" },
    ...(one ? [{ id: "rename", label: "Rename" }] : []),
    { id: "delete", label: "Delete" },
    "-",
    { id: "properties", label: "Properties" },
  ];
}

/**
 * The lines of our own Properties box. `entries`: `{ path, item }` for each file or folder;
 * `fmt`: `{ bytes(n), date(ms) }` from the window, so sizes and dates read as in the panels.
 */
export function propertyLines(entries, fmt) {
  if (entries.length === 1) {
    const { path, item } = entries[0];
    return [
      ["Path", path],
      ["Kind", item.isDir ? "Folder" : item.ext ? `File (.${item.ext})` : "File"],
      ...(item.isDir ? [] : [["Size", `${fmt.bytes(item.size)}`]]),
      ...(item.modified != null ? [["Modified", fmt.date(item.modified)]] : []),
      [Number.isInteger(item.mode) ? "Permissions" : "Attributes", attrText(item)],
    ];
  }
  const files = entries.filter((e) => !e.item.isDir);
  const folders = entries.length - files.length;
  return [
    ["Items", `${files.length} file(s), ${folders} folder(s)`],
    ["Size of the files", fmt.bytes(files.reduce((sum, e) => sum + (e.item.size || 0), 0))],
  ];
}

/** What Windows alone offers, and why it is switched off elsewhere. */
const WINDOWS_ONLY = {
  "display.iconSource=windows": "Windows' own icons exist on Windows only: Catamaran's drawings are used",
  "display.overlayIcons": "Overlay icons come from Windows' Explorer",
  "display.shortNames": "Short (8.3) names are kept by Windows only",
  "colors.windows_cursor": "The Windows theme exists on Windows only",
};

/**
 * Options to grey out on this system: `{ "display.iconSource=windows": reason, … }`. A key
 * with `=value` names one choice of a set of radio buttons. Empty on Windows.
 */
export function unavailableOptions(platform) {
  return platform === "windows" ? {} : { ...WINDOWS_ONLY };
}

/** Commands that only Windows can carry out, and what is said where they are greyed out. */
const WINDOWS_COMMANDS = {
  volumelabel: "Volume labels can be changed on Windows only",
  netconnect: "Network drives are connected by Windows. Here, mount the share with the system's own tools: it then shows in the drive list",
  netdisconnect: "Network drives are connected by Windows. Here, unmount the share with the system's own tools",
  netshare: "Sharing a folder on the network is done by Windows. Share with Phone works here",
  netunshare: "Sharing a folder on the network is done by Windows",
  adminshares: "Administrator shares exist on Windows only",
  net: "The list of computers on the network comes from Windows",
  associate: "File types are tied to programs by Windows. Internal Associations does it inside Catamaran",
  clipcopy: "Files on the clipboard work on Windows only so far",
  clipcut: "Files on the clipboard work on Windows only so far",
  clippaste: "Files on the clipboard work on Windows only so far",
  explorerpreview: "Explorer's preview exists on Windows only",
};

/**
 * Commands to grey out on this system: `{ id: reason }`, by the command's id (the ids of
 * main.js' command table, and a few that only the menus have). Empty on Windows.
 */
export function unavailableCommands(platform) {
  return platform === "windows" ? {} : { ...WINDOWS_COMMANDS };
}

/** Settings as this system can use them: off Windows, Windows' icons become the built-in drawings. */
export function iconSourceFor(platform, wanted) {
  return platform === "windows" ? wanted : "builtin";
}
