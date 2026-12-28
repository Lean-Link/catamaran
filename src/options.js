// Configuration > Options: one dialog with the page tree of Total Commander's Options on the left and
// the selected page on the right. Options Catamaran can honour are live; the rest are shown
// greyed out so the structure matches, like the menus. Edits go to a draft; Apply (or OK)
// hands the draft back, Cancel drops it.

import { el, openModal, closeModal } from "./dialog.js";
import { t } from "./i18n.js";
import { languageEditor } from "./languageeditor.js";
import { loginsEditor } from "./logins.js";
import { pluginsEditor } from "./pluginseditor.js";
import { COLOR_FIELDS, contrast, defaultColors, effectiveMode, normalizeHex } from "./colors.js";
import { fileColorsEditor, otherColorsEditor } from "./coloreditors.js";
import { keysEditor } from "./bareditor.js";
import { columnSetsEditor } from "./columneditor.js";
import { packersEditor } from "./packereditor.js";
import { autoSwitchEditor, viewModesEditor } from "./viewmodeeditor.js";

// ---------- Page content (control descriptions) ----------

const check = (key, label, extra = {}) => ({ type: "check", key, label, ...extra });
const radio = (key, label, choices) => ({ type: "radio", key, label, choices });
const select = (key, label, choices) => ({ type: "select", key, label, choices });
const number = (key, label, min, max, unit = "", step = 1) => ({ type: "number", key, label, min, max, unit, step });
const text = (key, label, placeholder = "", hint = "") => ({ type: "text", key, label, placeholder, hint });
const custom = (render) => ({ type: "custom", render });
const area = (key, label, placeholder = "") => ({ type: "area", key, label, placeholder });
const note = (textContent) => ({ type: "note", text: textContent });
const group = (title, ...items) => ({ title, items });
const page = (id, title, parent, ...groups) => ({ id, title, parent, groups });

/** Page tree, in the original's order (parent = the page it's indented under). */
export const PAGES = [
  page("layout", "Layout", null,
    group("Screen layout",
      check("layout.buttonBar", "Button bar"),
      check("layout.buttonBar2", "Button bar 2 (vertical, between the panels)"),
      check("layout.driveButtons", "Drive buttons", {
        children: [check("layout.driveButtons2", "Two bars, one for each panel (off: one, for the active panel)")],
      }),
      check("layout.driveCombo", "Drive list"),
      check("layout.folderTabs", "Folder tabs"),
      check("layout.path", "Current folder", {
        children: [
          check("layout.breadcrumbs", "Clickable path parts (breadcrumbs)", {
            children: [check("layout.crumbHover", "Open on hover: resting the mouse on a part lists its folders")],
          }),
          check("layout.pathButtons", "History and hotlist buttons"),
        ],
      }),
      check("layout.columns", "Column titles (tabstop header)"),
      check("layout.status", "Status bar"),
      check("layout.cmdline", "Command line"),
      check("layout.fkeys", "Function key buttons"),
      check("layout.vertical", "Panels one above the other (Show > Vertical Arrangement)"),
      select("layout.separateTree", "Separate tree", [[0, "None"], [1, "One, for the active panel"], [2, "One for each panel"]])),
    group("Look", check("layout.flat", "Flat interface (off: buttons and bars with raised edges)"), note("Light or dark colours: Display > Color."))),

  page("display", "Display", null,
    group("File display",
      check("showHidden", "Show hidden and system files"),
      check("display.dirBrackets", "Square brackets around folder names"),
      check("display.rootUp", "[..] in drive roots too: it opens the list of drives"),
      check("display.shortNames", "Short (8.3) names, where Windows keeps them", {
        children: [check("display.shortLower", "In lower case")],
      })),
    group("Sorting folders",
      radio("display.dirSort", "", [["name", "Always by name"], ["files", "Like files (by the sort column)"]])),
    group("Help texts", check("display.nameHints", "Show the whole name of a file when it is cut off in the list and the mouse rests on it"))),
  page("icons", "Icons", "display",
    group("File list", check("display.icons", "Show icons for files and folders"),
      radio("display.iconSource", "Pictures", [
        ["windows", "Windows' icon for each file type (as in Explorer)"],
        ["builtin", "Catamaran's own simple drawings"]]),
      note("With Windows' icons, programs and shortcuts (.exe, .lnk, .ico, .url…) show their own picture."),
      select("display.iconSize", "Icon size", [[16, "16 × 16"], [20, "20 × 20"], [24, "24 × 24"], [32, "32 × 32"], [48, "48 × 48"]]),
      check("display.overlayIcons", "Overlay icons: the marks of cloud, version control and share tools"),
      note("Rows grow with the icons. Overlay icons are asked from Windows for the files in sight, a moment after the list stands still; not on network drives."))),
  page("review", "Review Panel", "display",
    group("Review panel (Show menu, Ctrl+Shift+V)",
      check("review.onCtrlQ", "Ctrl+Q opens the review panel instead of the plain Quick View"),
      check("review.markdown", "Show Markdown files rendered (off: as written, with line numbers)"),
      check("review.wrap", "Wrap long lines of text"),
      number("review.maxKb", "Read at most", 16, 4096, "KB of a text file"),
      number("review.seconds", "Count a folder for at most", 1, 60, "seconds"),
      number("review.top", "Show a folder's", 5, 100, "biggest items"),
      check("review.pdfPages", "Draw the pages of PDF files (off: only what the file says about itself)"),
      number("review.pdfMb", "Draw a PDF's pages up to", 1, 512, "MB"),
      note("The review panel shows the item under the cursor in the other panel: Markdown rendered, pictures fitted or zoomed (Ctrl + wheel, double click), text with line numbers, folders with their biggest items, and with Ctrl+Shift+X the differences against the file of the same name in the folder that panel showed before. It never takes the keyboard, and nothing of a previewed file runs: links don't open, a Markdown file's pictures aren't loaded, and a PDF's pages are drawn as pictures, so a script, form or link in it does nothing."))),
  page("spacemap", "Space Map", "display",
    group("Space Map panel (Show menu, Ctrl+Shift+Q)",
      radio("spaceMap.colorBy", "Colour the blocks by", [
        ["kind", "Kind of file (video and audio, pictures, archives, programs, text)"],
        ["folder", "Top-level folder (each folder of the map its own colour)"]]),
      check("spaceMap.freeSpace", "Show the drive's free space as a block when a drive's root folder is mapped"),
      check("spaceMap.hidden", "Count hidden and system files even while the panels hide them"),
      note("Otherwise the map counts what the panels show: hidden and system files only with Display > Show hidden and system files (Ctrl+H). What is left out is named above the map."),
      note("Ctrl+Shift+PgDn looks inside the folder that holds the cursor item, Ctrl+Shift+PgUp goes back."))),
  page("font", "Font", "display",
    group("Main window, menus and dialogs",
      text("font.family", "Font", "Segoe UI", "A font installed in Windows, for example Segoe UI, Tahoma or Verdana. Letters, digits, spaces, - _ . only; anything else uses Segoe UI."),
      number("font.size", "Font size", 9, 20, "px", 0.5)),
    group("File list",
      number("font.list_size", "Font size", 9, 24, "px", 0.5)),
    group("Density",
      number("density.row_height", "File list row height", 14, 40, "px"),
      number("density.bar_height", "Bar height (menu, path, column titles, status, command line, F-keys)", 16, 40, "px"),
      note("Defaults: 11.5 px type, 17 px rows, 20 px bars, which fit as many rows as the original. Rows and bars never get lower than their font needs. Saved in settings.toml, [font] and [density]."))),
  page("color", "Color", "display",
    group("Mode",
      select("colors.mode", "Dark mode", [["system", "Follow Windows (dark when Windows apps are dark)"], ["light", "Always off (Light)"], ["dark", "Always on (Dark)"]]),
      note("Also in the Configuration menu. Light and Dark each keep their own colours below; changing one never changes the other.")),
    group("Colors", custom(colorEditor)),
    group("Cursor and selection",
      check("colors.windows_cursor", "Use the Windows theme for the cursor (Windows' own selection colours)"),
      check("colors.inverted_cursor", "Use inverted cursor (a filled bar with the cursor font; off: an outline in the cursor color)"),
      check("colors.inverted_selection", "Use inverted selection (marked files on the mark color)")),
    group("Colors by file type", check("fileColors.on", "Define colors by file type"), custom(fileColorsEditor)),
    group("Other colors", custom(otherColorsEditor))),
  page("tabstops", "Tabstops/Data Formats", "display",
    group("Extension", radio("display.extColumn", "", [[true, "In its own column"], [false, "Directly after the name"]])),
    group("Formats",
      select("display.dateFormat", "Date", [["system", "Windows date order, 24-hour"], ["dmy", "dd/mm/yyyy hh:mm"], ["ymd", "yyyy-mm-dd hh:mm"], ["mdy", "mm/dd/yyyy hh:mm"]]),
      select("display.sizeFormat", "File size", [["bytes", "Bytes (1,234,567)"], ["k", "Kilobytes (1,206 k)"], ["dynamic", "Dynamic (1.2 MB)"]])),
    group("Column widths",
      check("columns.fit", "Fit columns to the window (the name takes what the others leave; off: every width is fixed and the list scrolls sideways)"),
      number("columns.name", "Name (when not fitted)", 20, 1000, "px"),
      number("columns.ext", "Ext", 20, 1000, "px"),
      number("columns.size", "Size", 20, 1000, "px"),
      number("columns.date", "Date", 20, 1000, "px"),
      number("columns.attr", "Attr", 20, 1000, "px"),
      number("columns.comment", "Comment (Comments view, when not fitted)", 20, 1000, "px"),
      note("Or drag the borders between the column titles above a list."))),
  page("foldertabs", "Folder Tabs", "display",
    group("Folder tabs",
      check("tabs.alwaysShow", "Show the tab header even with only one tab"),
      check("tabs.dblClickClose", "Double-click on a tab closes it"),
      check("tabs.ctrlUpForeground", "Ctrl+Up opens the new tab in front"),
      check("tabs.nearCurrent", "Open new tabs next to the current one"),
      check("tabs.limitTitle", "Limit the length of the titles", {
        children: [number("tabs.titleMax", "Letters", 3, 200)],
      }),
      check("tabs.lockedStar", "Mark locked tabs with an asterisk (*)"),
      check("tabs.lockedReturn", "A tab locked with folder changes allowed goes back to its folder when you choose it again"),
      note("Right-click a tab to lock it."))),
  page("customcols", "Custom columns", "display", group("Column sets (Show > Custom Columns Mode, Shift+F1)", custom(columnSetsEditor))),
  page("viewmode", "View Mode", "display", group("Custom view modes (Show menu)", custom(viewModesEditor))),
  page("autoswitch", "Auto Switch Mode", "viewmode", 
    group("Rules",
      check("autoSwitch.on", "Switch the view mode when a folder opens (also in the Show menu, Custom View Modes)"),
      custom(autoSwitchEditor))),
  page("language", "Language", "display", group("Language", custom(languageEditor))),

  page("operation", "Operation", null,
    group("Main program",
      check("operation.driveRoot", "Go to the drive root when changing drives (else back to the last folder used there)"),
      check("operation.singleInstance", "Allow only one copy of Catamaran (starting it again shows the running one)"),
      check("operation.minimizeToTray", "Minimize to the notification area")),
    group("Mouse selection",
      radio("operation.mouseSelect", "", [
        ["left", "Windows standard: left button selects (Ctrl/Shift+click to mark), right button opens the context menu"],
        ["right", "Right button marks files; hold it to open the context menu"]]),
      check("operation.clickRename", "Click the name under the cursor once more (slowly, not a double-click) to rename it"),
      check("operation.copyComments", "Copy, move, rename and delete file comments (descript.ion) with their files")),
    group("Selecting with Num +",
      radio("operation.numPlusDirs", "", [[false, "Files only"], [true, "Files and folders"]])),
    group("Save on exit", check("operation.saveDirs", "Folders and tabs of both panels"))),
  page("editview", "Edit/View", "operation",
    group("F3 view", text("edit.viewer", "Viewer", "Built-in viewer", "Leave empty for the built-in viewer, or give a program, e.g. C:\\Tools\\viewer.exe"),
      number("viewer.wheelLines", "Built-in viewer: lines per mouse-wheel notch (0 = Windows setting)", 0, 30)),
    group("F4 edit", text("edit.editor", "Editor", "notepad.exe", "Program that opens the file, e.g. notepad.exe or a full path"))),
  page("copydelete", "Copy/Delete", "operation",
    group("Delete", check("copy.toTrash", "F8 and Del move to the Recycle Bin (Shift+F8 deletes permanently)")),
    group("Copy", 
      check("copy.folderDates", "Copied folders keep their date"),
      check("copy.verify", "Verify after copying: read every copy back from the disk and compare it (takes about twice as long)"))),
  page("refresh", "Refresh", "operation",
    group("Refresh",
      check("refresh.watch", "Refresh a panel when files change on disk"),
      check("refresh.onFocus", "Reread both panels when switching back to Catamaran"),
      text("refresh.skipWatch", "Never refresh by itself on drives", "e.g. x z", "Drive letters, for slow network drives: these folders are read again only with Ctrl+R."),
      text("refresh.skipFocus", "Don't reread on switching back, on drives", "e.g. a e", "Drive letters, for example drives that would have to start turning first."))),
  page("quicksearch", "Quick Search", "operation",
    group("Start quick search with",
      radio("quickSearch.mode", "", [
        ["ctrlAlt", "Ctrl+Alt+letters"],
        ["alt", "Alt+letters (menus then open with F10 or a tap on Alt)"],
        ["letters", "Letters alone (click the command line to type there)"],
        ["typeahead", "Letters alone, without a search box: the cursor jumps as you type, a short pause starts over (Ctrl+E for the command line)"],
        ["off", "Off"],
      ])),
    group("Matching", check("quickSearch.prefix", "The beginning of the name must match"))),
  page("phone", "Phone Link", "operation",
    group("Net > Share with Phone",
      check("share.uploads", "Start with \"The phone may upload files\" ticked"),
      number("share.maxUploadMb", "Largest upload", 1, 65536, "MB"),
      number("share.idleMinutes", "Stop sharing after", 0, 1440, "minutes without a request (0: never)"),
      number("share.port", "Port", 0, 65535, "(0: any free port; a fixed one from 1024 up keeps one firewall rule)"),
      note("A share is never started by itself: only Start in the dialog does, for one folder, until you stop it or Catamaran closes. The phone reaches it only on the local network and only with the address in the QR code. Plain HTTP: use it on a network you trust.")),
    group("What the phone can do",
      note("Browse the shared folder and download files. With the tick in the dialog also upload files into it: a name that exists gets (2), (3)…, nothing is overwritten, and each upload is in Commands > Journal with Undo. It can never delete, rename or move anything. Hidden and system files are not shared."))),
  page("ftp", "FTP", "operation",
    group("Connecting",
      number("ftp.retries", "Attempts when a server is busy or a connection breaks", 1, 1000),
      number("ftp.delay", "Pause between them", 0, 3600, "s"),
      number("ftp.stall", "Reconnect and go on when no data comes for", 5, 3600, "s"),
      check("ftp.passive", "Passive mode by default (needed behind most routers and firewalls)")),
    group("Saved logins", custom(loginsEditor)),
    group("Transfers",
      radio("ftp.mode", "", [["binary", "Binary: files stay as they are"], ["text", "Text: line ends are converted"], ["auto", "By type: these as text, all others binary"]]),
      text("ftp.textFiles", "Text files", "*.txt; *.htm"),
      text("ftp.downloadTo", "Download lists to", "the active panel's folder", "The folder that Net > FTP Download From List suggests."),
      check("ftp.background", "Always copy in the background, over a connection of its own"),
      check("ftp.compress", "Compress transfers if the server can (MODE Z; not in the local network)"),
      check("edit.reupload", "Offer to send back files changed in the editor (F4)")),
    group("Without passive mode",
      number("ftp.portFrom", "Ports from", 1024, 65535),
      number("ftp.portTo", "to", 1024, 65535),
      text("ftp.external", "Address to give the server", "this PC's own", "The router's address on the internet, if the ports are forwarded to this PC.")),
    group("Log",
      check("ftp.log", "Write what the server and Catamaran say to each other to a file (never passwords)", {
        children: [text("ftp.logFile", "File", "ftp.log in the settings folder")],
      }))),
  page("plugins", "Plugins", "operation", group("Plugins", custom(pluginsEditor))),
  page("thumbnails", "Thumbnails", "operation", 
    group("Thumbnail View (Show menu, Ctrl+Shift+F1)",
      number("thumbs.width", "Width", 32, 512, "px"),
      number("thumbs.height", "Height", 32, 512, "px"),
      radio("thumbs.source", "Show previews of", [
        ["windows", "Every file Windows has a preview for (pictures, videos, PDF…)"],
        ["pictures", "Picture files only"]]),
      note("The previews come from Windows and its own thumbnail cache; other files show their large icon. Files kept only in the cloud are never downloaded for a preview."))),
  page("logfile", "Log file", "operation", 
    group("Log file",
      check("log.on", "Write a log file of what Catamaran does with files", {
        children: [
          text("log.path", "File", "%TEMP%\\catamaran.log", "Leave empty for catamaran.log in the temporary folder."),
          check("log.copy", "Copying, moving and renaming"),
          check("log.delete", "Deleting"),
          check("log.folders", "New folders and files"),
          check("log.archives", "Packing, unpacking and other work on archives"),
        ],
      })),
    group("What to write",
      check("log.success", "What was done"),
      check("log.errors", "Errors"),
      check("log.skipped", "Skipped files")),
    group("Start a new file",
      radio("log.rotate", "", [["never", "Never"], ["daily", "Every day"], ["size", "When it is bigger than the size below"]]),
      number("log.maxKb", "Size", 1, 1000000, "KB"),
      number("log.keep", "Old files kept (catamaran.1.log, catamaran.2.log…)", 1, 100))),
  page("journal", "Journal", "operation",
    group("Journal (Commands > Journal, Undo last: Ctrl+Shift+Z)",
      number("journal.keepDays", "Keep entries for", 0, 3650, "days (0: for ever)"),
      note("Every copy, move, rename, delete, new folder or file, pack and unpack is written down, the window's and an AI client's, so it can be undone.")),
    group("Files that an operation replaces",
      check("journal.hold", "Keep replaced files, so that overwriting can be undone", {
        children: [
          number("journal.holdMb", "Keep at most", 1, 1000000, "MB"),
          number("journal.holdDays", "Keep them for", 1, 365, "days"),
        ],
      }),
      note("They are kept in the folder \"holding\" beside Catamaran's settings. When the limit is reached the oldest ones go; a file bigger than the limit is not kept, and the overwrite question says so. Off: overwriting can't be undone."))),
  page("ignore", "Ignore list", "operation",
    group("Ignore list",
      check("ignore.enabled", "Hide the files and folders in this list"),
      area("ignore.list", "", "One name or pattern per line, for example:\nThumbs.db\ndesktop.ini\n*.tmp"))),
  page("history", "History", "operation",
    group("Folder history", number("history.size", "Folders remembered per panel", 5, 100), 
      check("history.frequent", "Remember the folders you use most", {
        children: [number("history.frequentSize", "Folders shown", 5, 100)],
      }),
      note("In the list of the ▾ button (Alt+Down), under \"Frequently used folders\"; also a command for the button bar and for a key."),
      custom(({ draft, markDirty }) => {
        const forget = el("button", { type: "button", textContent: "Forget them now", disabled: !draft.frequent.list.length });
        forget.addEventListener("click", () => {
          draft.frequent.list = [];
          forget.disabled = true;
          markDirty();
        });
        return [el("div", { className: "opt-row" }, forget)];
      }))),

  page("packer", "Packer", null,
    group("Archives",
      check("packer.archivesAsFolders", "Open archives (zip, 7z, rar) like folders with Enter"),
      note("Ctrl+PgDn always opens an archive like a folder. F5 and F6 into one add to it, F8 inside one deletes from it. RAR archives and split archives can only be read."),
      radio("packer.format", "The Pack dialog suggests", [["zip", "ZIP"], ["7z", "7-Zip (7z)"]])),
    group("External packers", custom(packersEditor))),
  page("zip", "Zip packer", "packer",
    group("Zip", number("packer.level", "Compression level (0 = store only, 9 = smallest)", 0, 9)),
    group("Password", note("A password is given in the Pack dialog (Alt+F5); the files are then encrypted with AES-256. Names and sizes stay readable: use 7z to hide the names too. Zips with the older encryption can be opened. Passwords are kept in memory until Catamaran closes, never saved."))),
  page("sevenzip", "7-Zip packer", "packer",
    group("7-Zip",
      number("packer.sevenLevel", "Compression level (0 = store only, 9 = smallest)", 0, 9),
      check("packer.solid", "Pack files together (solid): smaller, but reading one file takes longer"),
      check("packer.encryptNames", "With a password, hide the file names too"))),

  page("misc", "Misc.", null,
    group("Confirmations",
      check("confirm.nonEmpty", "Deleting folders that aren't empty"),
      check("confirm.overwrite", "Overwriting files (off: replace without asking)"),
      check("confirm.readonly", "Overwriting read-only files, also after \"Overwrite all\""),
      check("confirm.hidden", "Overwriting hidden and system files, also after \"Overwrite all\""),
      check("confirm.dragDrop", "Copying or moving files by drag and drop"),
      check("confirm.dropDelete", "Deleting files dropped on the F8 button")),
    group("AI control",
      radio("automation.allow", "An AI assistant (MCP client) may find things in Catamaran, change its options, layout and shortcuts, open folders and run its own commands. Every change shows an Undo button.", [
        ["ask", "Ask each time one connects"], ["always", "Always allow"], ["never", "Never allow"],
      ]),
      note("Set it up with catamaran-mcp.exe (next to catamaran.exe). It can't run other programs or change files.")),
    group("Keyboard", note("Your own shortcuts. They win over the built-in keys; a key set to nothing is switched off."),
      custom((ctx) => keysRenderer(ctx)))),
];

/** Set by openOptions: the shortcut editor needs the app's command list. */
let keysRenderer = () => el("p", { textContent: "Not available." });

// ---------- Draft helpers ----------

const getPath = (obj, path) => path.split(".").reduce((o, k) => (o == null ? undefined : o[k]), obj);
function setPath(obj, path, value) {
  const keys = path.split(".");
  const last = keys.pop();
  const parent = keys.reduce((o, k) => (o[k] ??= {}), obj);
  parent[last] = value;
}

const depthOf = (p) => {
  let depth = 0;
  for (let parent = p.parent; parent; parent = PAGES.find((x) => x.id === parent)?.parent) depth++;
  return depth;
};

// ---------- Color page ----------

const PICKERS = [
  ["File list", ["font", "background", "background2", "mark", "cursor", "cursor_font"]],
  ["Title bar for file panels (path bar)", ["title_active_text", "title_active_background", "title_inactive_text", "title_inactive_background"]],
];
const LABELS = Object.fromEntries(COLOR_FIELDS.map(([field, , label]) => [field, label]));
const MODE_NAME = { light: "Light", dark: "Dark" };

/**
 * Options > Color: the pickers of one colour set (Light or Dark, chosen with the two buttons;
 * at first the one on screen), with an Example drawn in the draft's colours. Edits go to
 * draft.colors like every other option, so Cancel drops them and Apply / OK applies them.
 */
function colorEditor({ draft, markDirty, refreshers }) {
  const c = draft.colors;
  let which = effectiveMode(c.mode);
  let lastMode = c.mode;
  const inputs = {};

  const whichBtns = ["light", "dark"].map((mode) => {
    const b = el("button", { type: "button", textContent: `${MODE_NAME[mode]} colors` });
    b.setAttribute("role", "radio");
    b.addEventListener("click", () => {
      which = mode;
      paint();
    });
    return [mode, b];
  });
  const onScreen = el("span", { className: "opt-muted" });
  const switcher = el("div", { className: "color-which", role: "radiogroup" },
    el("span", { textContent: "Edit:" }), ...whichBtns.map(([, b]) => b), onScreen);
  switcher.setAttribute("aria-label", "Colour set to edit");

  const fields = el("div", { className: "color-fields" });
  for (const [title, names] of PICKERS) {
    fields.append(el("div", { className: "sub", textContent: title }));
    for (const field of names) {
      const id = `color-${field}`;
      const label = el("label", { htmlFor: id, textContent: LABELS[field] });
      const swatch = el("input", { type: "color", id });
      const hex = el("input", { type: "text", spellcheck: false, maxLength: 7 });
      hex.setAttribute("aria-label", `${LABELS[field]} (#rrggbb)`);
      const commit = (value) => {
        c[which][field] = value;
        markDirty(); // repaints through the refreshers
      };
      swatch.addEventListener("input", () => commit(swatch.value));
      hex.addEventListener("input", () => {
        hex.dataset.typing = "1"; // keep what is being typed until it is committed
        hex.classList.toggle("invalid", !normalizeHex(hex.value));
      });
      hex.addEventListener("change", () => {
        delete hex.dataset.typing;
        const v = normalizeHex(hex.value);
        if (v) commit(v);
        else hex.value = c[which][field]; // not a colour: back to the stored one
        hex.classList.remove("invalid");
      });
      hex.addEventListener("keydown", (e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          hex.dispatchEvent(new Event("change"));
        }
      });
      inputs[field] = { label, swatch, hex };
      fields.append(label, swatch, hex);
    }
  }

  const example = el("div", { className: "color-example" },
    el("div", { className: "cx-title", textContent: "c:\\Projects\\*.*" }),
    el("div", { className: "cx-rows" },
      ...[["[..]", "dir"], ["[src]", "dir"], ["Cargo.toml", "marked"], ["main.rs", "cursor"], ["notes.txt", ""],
        ["README.md", "marked"], ["todo.txt", ""]].map(([name, cls]) => el("div", { className: `cx-row ${cls}`, textContent: name }))),
    el("div", { className: "cx-title inactive", textContent: "d:\\*.*" }));
  example.setAttribute("aria-label", "Example of the chosen colours");
  example.setAttribute("role", "img");
  const reset = el("button", { type: "button", textContent: "Reset to defaults" });
  reset.addEventListener("click", () => {
    c[which] = { ...defaultColors()[which] };
    markDirty();
  });
  const warning = el("div", { className: "opt-note cx-warning", hidden: true,
    textContent: "The cursor outline is hard to see on this background: choose a stronger cursor color, or use the inverted cursor." });
  const side = el("div", { className: "color-side" },
    el("div", { className: "cx-caption", textContent: "Example" }), example, warning, reset);

  function paint() {
    if (c.mode !== lastMode) {
      // A new mode shows its own set right away.
      lastMode = c.mode;
      which = effectiveMode(c.mode);
    }
    const set = c[which];
    for (const [mode, b] of whichBtns) b.setAttribute("aria-checked", String(mode === which));
    onScreen.textContent = effectiveMode(c.mode) === which ? "(on screen now)" : "";
    for (const [field, { label, swatch, hex }] of Object.entries(inputs)) {
      swatch.value = set[field];
      if (!hex.dataset.typing) hex.value = set[field];
      const off = field === "cursor_font" && !c.inverted_cursor;
      swatch.disabled = hex.disabled = off;
      label.classList.toggle("disabled", off);
      label.title = off ? "Only used with the inverted cursor (below)" : "";
    }
    const vars = {
      "--cx-font": set.font, "--cx-bg": set.background, "--cx-bg2": set.background2, "--cx-mark": set.mark,
      "--cx-cursor": set.cursor, "--cx-cursor-fg": set.cursor_font,
      "--cx-title-fg": set.title_active_text, "--cx-title-bg": set.title_active_background,
      "--cx-title-inactive-fg": set.title_inactive_text, "--cx-title-inactive-bg": set.title_inactive_background,
    };
    for (const [k, v] of Object.entries(vars)) example.style.setProperty(k, v);
    example.classList.toggle("cursor-frame", !c.inverted_cursor);
    example.classList.toggle("inverted-selection", !!c.inverted_selection);
    // Without the inverted cursor the cursor is only an outline: warn when it would vanish.
    warning.hidden = c.inverted_cursor || Math.min(contrast(set.cursor, set.background), contrast(set.cursor, set.background2)) >= 3;
    reset.title = `Set the ${MODE_NAME[which]} colors back to the theme's own (the ${MODE_NAME[which === "light" ? "dark" : "light"]} colors stay as they are)`;
  }
  refreshers.push(paint);
  paint();

  const row = el("div", { className: "color-editor" }, switcher, fields, side);
  return [row];
}

// ---------- Dialog ----------

/**
 * Opens the Options dialog on a draft copy of `settings`.
 * onApply(draft) is called for Apply and OK. Resolves when the dialog closes.
 * startPage: the id of the page to open on; key: the settings path of a row on it to bring into
 * sight and put the keys on (the command palette opens options this way).
 */
export function openOptions({ settings, keys, onApply, startPage = "layout", key = null, commands = {}, unavailable = {} }) {
  keysRenderer = keysEditor(commands);
  return new Promise((resolve) => {
    const draft = structuredClone(Object.fromEntries(keys.map((k) => [k, settings[k]])));
    let dirty = false;
    let current = PAGES.find((p) => p.id === startPage) ?? PAGES[0];
    const refreshers = []; // re-evaluate enabled state of dependent rows

    const tree = el("ul", { className: "opt-tree", tabIndex: 0 });
    tree.setAttribute("role", "tree");
    tree.setAttribute("aria-label", "Options pages");
    const pageEl = el("div", { className: "opt-page" });
    const okBtn = el("button", { type: "button", textContent: "OK", className: "primary" });
    const cancelBtn = el("button", { type: "button", textContent: "Cancel" });
    const helpBtn = el("button", { type: "button", textContent: "Help", disabled: true, title: "No help pages yet" });
    const applyBtn = el("button", { type: "button", textContent: "Apply", disabled: true });
    const dlg = el("dialog", { className: "modal options" },
      el("div", { className: "opt-head", textContent: t("Configuration") }),
      el("div", { className: "opt-body" }, tree, pageEl),
      el("div", { className: "buttons opt-foot" }, okBtn, cancelBtn, helpBtn, applyBtn));

    const items = PAGES.map((p) => {
      const li = el("li", { textContent: t(p.title) });
      li.dataset.depth = depthOf(p);
      li.setAttribute("role", "treeitem");
      li.addEventListener("click", () => show(p));
      return li;
    });
    tree.append(...items);

    function markDirty() {
      dirty = true;
      applyBtn.disabled = false;
      for (const r of refreshers) r();
      greyOut();
    }

    /**
     * Rows this system can't offer (macOS and Linux; `unavailable` is empty on Windows):
     * switched off, with the reason as their tooltip. `key=value` is one radio choice.
     */
    function greyOut() {
      for (const [key, why] of Object.entries(unavailable)) {
        const [path, choice] = key.split("=");
        const row = [...pageEl.querySelectorAll(".opt-row")].find((r) => r.dataset.key === path);
        if (!row) continue;
        const inputs = [...row.querySelectorAll("input, select, textarea")].filter((i) => choice === undefined || i.id.endsWith(`-${choice}`));
        for (const input of inputs) {
          const box = input.closest(".opt-choice") ?? row;
          input.disabled = true;
          box.classList.add("disabled");
          box.title = t(why);
        }
      }
    }

    function show(p) {
      current = p;
      items.forEach((li, i) => {
        const on = PAGES[i] === p;
        li.classList.toggle("sel", on);
        li.setAttribute("aria-selected", String(on));
        if (on) li.scrollIntoView({ block: "nearest" });
      });
      refreshers.length = 0;
      pageEl.replaceChildren(
        el("div", { className: "opt-banner", textContent: t(p.title) }),
        ...p.groups.map((g) => {
          const box = el("fieldset", { className: "opt-group" });
          if (g.title) box.append(el("legend", { textContent: g.title }));
          for (const item of g.items) box.append(...renderItem(item, 0, () => true));
          return box;
        }));
      pageEl.scrollTop = 0;
      greyOut();
    }

    /** One control (and its children). `enabled()` says whether the parent allows it. */
    function renderItem(item, depth, enabled) {
      const row = el("div", { className: `opt-row opt-${item.type}` });
      row.style.setProperty("--depth", depth);
      const id = `opt-${Math.random().toString(36).slice(2)}`;
      const rows = [row];
      if (item.key) row.dataset.key = item.key;

      switch (item.type) {
        case "check": {
          const box = el("input", { type: "checkbox", id, checked: !!getPath(draft, item.key) });
          box.addEventListener("change", () => {
            setPath(draft, item.key, box.checked);
            markDirty();
          });
          row.append(box, el("label", { htmlFor: id, textContent: item.label }));
          const on = () => enabled() && box.checked;
          for (const child of item.children ?? []) rows.push(...renderItem(child, depth + 1, on));
          const refresh = () => {
            box.disabled = !enabled();
            row.classList.toggle("disabled", box.disabled);
          };
          refreshers.push(refresh);
          refresh();
          break;
        }
        case "radio": {
          row.classList.add("opt-radios");
          if (item.label) row.append(el("span", { textContent: t(item.label) }));
          const name = id;
          for (const [value, label] of item.choices) {
            const rid = `${id}-${String(value)}`;
            const input = el("input", { type: "radio", name, id: rid, checked: getPath(draft, item.key) === value });
            input.addEventListener("change", () => {
              if (!input.checked) return;
              setPath(draft, item.key, value);
              markDirty();
            });
            row.append(el("div", { className: "opt-choice" }, input, el("label", { htmlFor: rid, textContent: label })));
          }
          break;
        }
        case "select": {
          const sel = el("select", { id }, ...item.choices.map(([v, l]) => new Option(t(l), v)));
          sel.value = getPath(draft, item.key) ?? "";
          sel.addEventListener("change", () => {
            setPath(draft, item.key, item.choices[sel.selectedIndex][0]);
            markDirty();
          });
          row.append(el("label", { htmlFor: id, textContent: item.label }), sel);
          break;
        }
        case "number": {
          const step = item.step ?? 1;
          const input = el("input", { type: "number", id, min: item.min, max: item.max, step, value: getPath(draft, item.key) });
          input.addEventListener("change", () => {
            const n = Math.min(item.max, Math.max(item.min, Math.round((Number(input.value) || item.min) / step) * step));
            input.value = n;
            setPath(draft, item.key, n);
            markDirty();
          });
          row.append(el("label", { htmlFor: id, textContent: item.label }), input, ...(item.unit ? [el("span", { textContent: item.unit })] : []));
          break;
        }
        case "text": {
          const input = el("input", { type: "text", id, value: getPath(draft, item.key) ?? "", placeholder: item.placeholder, spellcheck: false });
          input.addEventListener("input", () => {
            setPath(draft, item.key, input.value);
            markDirty();
          });
          row.append(el("label", { htmlFor: id, textContent: item.label }), input);
          if (item.hint) rows.push(el("div", { className: "opt-note", textContent: t(item.hint) }));
          break;
        }
        case "custom":
          return item.render({ draft, markDirty, refreshers });
        case "area": {
          const input = el("textarea", { id, value: getPath(draft, item.key) ?? "", placeholder: item.placeholder, spellcheck: false });
          input.addEventListener("input", () => {
            setPath(draft, item.key, input.value);
            markDirty();
          });
          row.append(input);
          break;
        }
        case "note":
          row.className = "opt-note";
          row.textContent = t(item.text);
          break;
      }
      return rows;
    }

    const finish = () => {
      closeModal(dlg);
      resolve();
    };
    const apply = () => {
      if (!dirty) return;
      onApply(structuredClone(draft));
      dirty = false;
      applyBtn.disabled = true;
    };
    okBtn.addEventListener("click", () => {
      apply();
      finish();
    });
    cancelBtn.addEventListener("click", finish);
    applyBtn.addEventListener("click", apply);
    dlg.addEventListener("cancel", (e) => {
      e.preventDefault();
      finish();
    });
    // Up/Down/Home/End move through the page tree while it has focus.
    tree.addEventListener("keydown", (e) => {
      const i = PAGES.indexOf(current);
      const to = { ArrowDown: i + 1, ArrowUp: i - 1, Home: 0, End: PAGES.length - 1 }[e.key];
      if (to === undefined) return;
      e.preventDefault();
      show(PAGES[Math.min(Math.max(to, 0), PAGES.length - 1)]);
    });
    // Enter in a text field must not close anything; F-keys must not reach the webview.
    dlg.addEventListener("keydown", (e) => {
      if (/^F\d+$/.test(e.key)) e.preventDefault();
    });

    /** Scrolls the row of one option into sight, marks it and puts the keys on its control. */
    function reveal(path) {
      let row = [...pageEl.querySelectorAll("[data-key]")].find((r) => r.dataset.key === path);
      let control = row?.querySelector('input[type="radio"]:checked') ?? row?.querySelector("input, select, textarea");
      const color = /^colors\.(light|dark)\.(\w+)$/.exec(path);
      if (!row && color) {
        // One colour of the Color page's editor: show its set, then its picker.
        pageEl.querySelectorAll(".color-which button")[color[1] === "light" ? 0 : 1]?.click();
        control = pageEl.querySelector(`#color-${color[2]}`);
        row = control;
      }
      if (!row) return false;
      if (row !== control) row.classList.add("opt-found");
      row.scrollIntoView({ block: "center" });
      if (control && !control.disabled) control.focus({ preventScroll: true });
      else tree.focus();
      return true;
    }

    show(current);
    openModal(dlg);
    if (!(key && reveal(key))) tree.focus();
  });
}
