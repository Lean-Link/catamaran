import { demoInvoke, demoListen, DEMO_START } from "./demo-data.js";
import { ask, progress, dialogOpen, setRestoreFocus, el } from "./dialog.js";
import { openViewer, createLister } from "./viewer.js";
import { openSearch } from "./finder.js";
import { cleanSearches } from "./searchform.js";
import { createTree } from "./tree.js";
import { cdTreeDialog } from "./cdtree.js";
import { createSeparateTrees } from "./separatetree.js";
import { openMultiRename } from "./multirename.js";
import { createMenuBar } from "./menu.js";
import { showPopup, popupOpen } from "./popup.js";
import { hotlistFolders, hotlistMenu, hotlistTitle, hotlistToSettings, hotlistWith, hotlistWithout, inHotlist } from "./hotlist.js";
import { hotlistDialog } from "./hotlistdialog.js";
import { icon, fileKind } from "./icons.js";
import { openOptions, PAGES } from "./options.js";
import { applyColors, completeColors, effectiveMode, COLOR_FIELDS } from "./colors.js";
import { pathRoot, pathSegments, maskSuffix } from "./breadcrumb.js";
import { changeAttributesDialog, showComparison, checksumDialog, showVerification, SUM_EXTS, splitDialog, encodeDialog, decodeDialog } from "./tools.js";
import { openSyncDirs } from "./syncdirs.js";
import { openBarEditor } from "./bareditor.js";
import { createQueue } from "./queue.js";
import { transferPaths } from "./lanes.js";
import { menuDialog } from "./menueditor.js";
import { ftpParts, ftpPath, ftpShown, isFtp, protocolOf } from "./ftp.js";
import { createFtp } from "./ftpui.js";
import { COMPUTER, NET, isPlace, placeListing, placeTitle } from "./places.js";
import { cleanEntries, customMenus, flattenMenus, parseTitle, toMenu } from "./startmenu.js";
import { copyNames as freeNames, createDragDrop, sharedFolder } from "./dragdrop.js";
import { initAutomation } from "./automation.js";
import { sortItems, sortKey } from "./sorting.js";
import { dateStyle, formatWithStyle } from "./dates.js";
import { createArchiveOps } from "./archiveops.js";
import { isArchiveName, setPluginExtensions, splitArchivePath } from "./archives.js";
import { chooseTexts, localize, parseLanguage, t } from "./i18n.js";
import { setLanguageHost } from "./languageeditor.js";
import { cleanPlugins, forRust, packerExtensions, pluginFields } from "./plugins.js";
import { setPluginHost } from "./pluginseditor.js";
import { setLoginsHost } from "./logins.js";
import { setPluginFields } from "./columns.js";
import { associateDialog, commandFor, internalAssociationsDialog } from "./associations.js";
import { cleanFrequent, mostUsed, onDrive, visit } from "./frequent.js";
import { createDriveBars, driveName } from "./drivebar.js";
import { lockOf, pathOnChoose, readLock, sameFolder, staysPut, tabTitle } from "./tabs.js";
import { fileColorizer } from "./filecolors.js";
import { attachNameHints } from "./hints.js";
import { createPrinting } from "./printing.js";
import { createWinIcons } from "./winicons.js";
import { createThumbs, gridLayout, gridRange, gridRows, gridStep } from "./thumbs.js";
import { maskRegex } from "./masks.js";
import { cleanModes, cleanRules, pickMode, switchStep } from "./viewmodes.js";
import { commentKey, commentLine, commentMap, editCommentDialog, folderComments, foldersOf } from "./comments.js";
import { createSpaceMap } from "./spacemap.js";
import { createColumnView } from "./columnview.js";
import { DEFAULT_WIDTHS, isWindowSort, upgradeWidths } from "./columns.js";
import { buildSchema } from "./automation-schema.js";
import { buildEntries } from "./palette-match.js";
import { openPalette } from "./palette.js";
import { openJournal, undoEntry } from "./journal.js";
import { createPlanPane } from "./planpane.js";
import { createReview } from "./review.js";
import { keyOf, panelsOf, readWorkspaces, takeSnapshot } from "./workspaces.js";
import { openWorkspaces, saveAsDialog } from "./workspacesdialog.js";
import { setupBackup, setupChange, setupState } from "./setup.js";
import { openSetup } from "./setupdialog.js";
import { planImport } from "./tcimport.js";
import { openTcImport } from "./tcimportdialog.js";
import { chipText, chipTitle, cleanShare } from "./share-text.js";
import { openShare } from "./sharedialog.js";
import { resultText } from "./plan-text.js";
import { driveText, isUnixPath, joinPath, lastName, parentDir, resolvePath as resolveTyped, samePath, splitLast, volumeRootOf } from "./paths.js";
import { altLettersOnMac, attrText, contextMenuItems, platformOf, propertyLines, unavailableCommands, unavailableOptions } from "./platform.js";

// Outside Tauri (plain browser) or with ?demo, use fake data so the layout can be styled without the backend.
const DEMO = !window.__TAURI__ || new URLSearchParams(location.search).has("demo");
const call = DEMO ? demoInvoke : window.__TAURI__.core.invoke;
/** "windows", "macos" or "linux" (platform.js); the demo can pretend with `?platform=linux`. */
const PLATFORM = platformOf(navigator.userAgent, DEMO ? new URLSearchParams(location.search).get("platform") : null);
altLettersOnMac(window, PLATFORM); // Option+N means Alt+N there, as on Windows; before every other key handler
/** What only Windows can do, by command id, with the reason (platform.js). Empty on Windows. */
const NOT_HERE = unavailableCommands(PLATFORM);
const listen = DEMO ? demoListen : window.__TAURI__.event.listen;

/** Date order and separator from the Windows short-date pattern (read at start); dd/mm/yyyy if unreadable. */
let windowsDate = { order: "dmy", sep: "/" };
const numFmt = new Intl.NumberFormat();

const PROGRAMS = "*.exe;*.com;*.bat;*.cmd;*.ps1;*.msi;*.lnk";
const PAGE = 20;

const panels = {};
let activeSide = "left";
let drives = [];
let menuBar;
let savedSelection = null;
let quick = null; // open quick search: { p, box, input, last }
let rightPaint = null; // marking by dragging with the right mouse button: { p, on }
let opBusy = false; // a copy/move/delete is running; its own refresh follows when it ends
const cmd = { input: null, prompt: null, list: null };
// Saved to settings.toml in the app's config folder (Rust: settings.rs) and restored at start.
const settings = {
  showHidden: false,
  // Options > Color: { mode: "system" | "light" | "dark", inverted_cursor, inverted_selection,
  // light: {...}, dark: {...} } (fields: COLOR_FIELDS in colors.js). Rust checks it and always
  // sends a complete one; completeColors() fills it in when there is no backend (demo).
  colors: null,
  activeSide: "left",
  customMask: "", // the last mask typed in Show > Custom…: an item of its own in that menu
  panels: {}, // side -> { path, sort, mask, history }
  hotlist: [], // Ctrl+D: folder paths, or entries with titles and submenus (hotlist.js)
  searches: [], // saved searches: { name, form }, searchform.js
  startMenu: [], // the Start menu's own entries, and a changed main menu ([]: built-in): startmenu.js
  mainMenu: [],
  cmdHistory: [], // newest first
  paletteRecent: [], // command palette: ids of the entries used lately, newest first
  // Configuration > Save Position: { x, y, width, height, maximized } in physical pixels; Rust
  // (system::restore_window) puts the window there at start. null = the default place.
  window: null,
  listerWindow: null, // where the last Lister window was closed
  // Options > Misc > Keyboard: user shortcuts, key combination ("Ctrl+Shift+A") -> command id
  // from COMMANDS ("" turns the built-in shortcut off). They win over the built-in keys.
  keys: {},
  // Button bars: command ids from COMMANDS, "-" for a separator. Editable in settings.toml.
  // The horizontal bar follows the original's default layout (see DEFAULT_BUTTON_BAR).
  buttonBar: null,
  buttonBarVersion: 0,
  buttonBar2: null, // null = DEFAULT_BUTTON_BAR2
  // Everything below is edited in Configuration > Options (options.js). Nested groups are
  // merged key by key with what's stored, so new options get their defaults.
  layout: {
    buttonBar: true, buttonBar2: true, driveCombo: true, folderTabs: true, path: true,
    breadcrumbs: true, pathButtons: true, columns: true, status: true, cmdline: true, fkeys: true,
    separateTree: 0, treeWidth: 220, // Show > Separate Tree: 0 none, 1 for the active panel, 2 one each
    driveButtons: false, driveButtons2: false, // a bar of drive buttons; one for each panel
    crumbHover: false, // resting the mouse on a part of the path lists its folders
    flat: true, // off: raised edges on buttons and bars
    vertical: false, // Show > Vertical Arrangement: the panels one above the other
  },
  display: {
    icons: true, // icon column at the left of the file lists
    iconSize: 16, // px: 16, 20, 24, 32 or 48; rows grow with it
    overlayIcons: false, // the marks of cloud, version control and share tools
    iconSource: "windows", // "windows": each file type's Windows icon; "builtin": Catamaran's own drawings
    dirBrackets: true,
    rootUp: false, // [..] in drive roots: opens the list of drives
    shortNames: false, shortLower: false, // 8.3 names (shown only; everything works with the real ones)
    nameHints: false, // the whole name of a cut-off file under the mouse (hints.js)
    dirSort: "name", // "name": folders always by name; "files": like files
    extColumn: true, // extension in its own column, else straight after the name
    dateFormat: "system", // "system" | "dmy" | "ymd" | "mdy"
    sizeFormat: "bytes", // "bytes" | "k" | "dynamic"
  },
  // Options > Color > Colors by file type (filecolors.js) and Other colors (colors.js OTHER_FIELDS).
  fileColors: { on: false, rules: [] },
  otherColors: { light: {}, dark: {} },
  // Options > Font, settings.toml [font] (checked in settings.rs): one family, sizes in px
  // (half steps) for the window (menus, bars, headers, dialogs) and the file lists.
  font: { family: "Segoe UI", size: 11.5, list_size: 11.5 },
  // Options > Font > Density, settings.toml [density]: file list rows and bars in px, never
  // lower than the font needs. Defaults fit as many rows as the original at the same size.
  density: { row_height: 17, bar_height: 20 },
  tabs: { alwaysShow: false, dblClickClose: true, ctrlUpForeground: false, nearCurrent: true,
    limitTitle: false, titleMax: 32, lockedStar: true, lockedReturn: true }, // titles and locks: tabs.js
  // mouseSelect "left": Windows standard (right-click opens the Windows context menu);
  // "right": the right button marks files, and holding it opens the context menu.
  // clickRename: a second, slow click on the name under the cursor renames it in place.
  // copyComments: descript.ion comments go along with copied, moved, renamed and deleted items.
  operation: { driveRoot: false, mouseSelect: "left", numPlusDirs: false, saveDirs: true, clickRename: true, copyComments: true },
  associations: { list: [] }, // Files > Internal Associations: [{ masks, open, view, edit }] (associations.js)
  edit: { editor: "notepad.exe", viewer: "", reupload: true }, // viewer "" = built-in F3 viewer; reupload: files edited on a server (ftpui.js)
  // F3 Lister: lines per mouse-wheel notch; 0 follows Windows' own setting (as the original).
  viewer: { wheelLines: 3 },
  copy: { toTrash: true, folderDates: false, verify: false }, // read by Rust too: op_extra.rs
  refresh: { watch: true, onFocus: true, skipWatch: "", skipFocus: "" }, // skip…: drive letters
  // mode: "ctrlAlt" | "alt" | "letters" (with a search box) | "typeahead" (letters, no box) | "off"
  quickSearch: { mode: "ctrlAlt", prefix: true },
  ignore: { enabled: false, list: "" },
  history: { size: 20, frequent: true, frequentSize: 30 },
  frequent: { list: [] }, // [{ path, n, last }], frequent.js
  // Options > Log file; Rust writes it (oplog.rs).
  log: { on: false, path: "", copy: true, delete: true, folders: true, archives: true, success: true, errors: true, skipped: true, rotate: "never", maxKb: 1024, keep: 5 },
  // level: zip deflate level 0 (store) – 9 (smallest), Options > Zip packer.
  // format: the one the Pack dialog suggests. sevenLevel, solid, encryptNames: 7z. external:
  // [{ ext, pack, unpack }], command lines of other packers (archives.js, packereditor.js).
  packer: { archivesAsFolders: true, format: "zip", level: 6, sevenLevel: 5, solid: true, encryptNames: false, external: [] },
  confirm: { nonEmpty: true, overwrite: true, readonly: false, hidden: false, dragDrop: true, dropDelete: true },
  // Options > Misc > AI control: whether an MCP client (catamaran-mcp) may control this window.
  // "ask" each time one connects, "always", or "never" (docs/mcp-server-design.md).
  automation: { allow: "ask" },
  // Options > Space Map: freeSpace shows a mapped drive's free space as a block; colorBy
  // "kind" (video, pictures, archives…) or "folder" (each top-level folder its own colour);
  // hidden: count hidden and system items even while the panels hide them.
  spaceMap: { freeSpace: true, colorBy: "kind", hidden: false },
  // Options > Journal: entries older than keepDays leave the list (0: never); hold keeps the
  // files an operation replaces for Undo, up to holdMb megabytes and holdDays days.
  journal: { keepDays: 30, hold: true, holdMb: 1024, holdDays: 7 },
  // Options > Review Panel (review.js): onCtrlQ makes Ctrl+Q open the review panel instead of
  // the plain Quick View; maxKb of a text are read; a folder is counted for at most `seconds`
  // and shows its `top` biggest items; markdown: rendered (off: as written); wrap long lines.
  review: { onCtrlQ: false, maxKb: 512, seconds: 3, top: 15, markdown: true, wrap: true, pdfPages: true, pdfMb: 64 },
  // Commands > Workspaces (workspaces.js): [{ name, activeSide, panels }], each a saved copy of
  // `panels` below. The first nine switch with Ctrl+Alt+1…9.
  workspaces: [],
  // Options > Phone Link (Net > Share with Phone): the upload tick's start value, a fixed port
  // (0: any free one), the largest upload and the idle time after which a share stops itself.
  share: { uploads: false, port: 0, maxUploadMb: 2048, idleMinutes: 30 },
  // The setup assistant (Help > Setup Assistant) was shown or isn't wanted: it opens by itself
  // only at the very first start, when there is no settings file yet.
  setupDone: false,
  // Column widths in px (Options > Tabstops, or drag a border in the header). fit: the name
  // column takes what the others leave; off: every width is fixed and the list scrolls sideways.
  columns: { fit: true, ...DEFAULT_WIDTHS },
  // Net > FTP (ftp.js); passwords are in the Windows Credential Manager. mode: "binary", "text" or
  // "auto" (textFiles as text). stall: seconds without data before a transfer reconnects.
  ftp: {
    connections: [], last: "", lastAddress: "", hidden: false, passive: true, mode: "binary", textFiles: "*.txt; *.htm; *.html; *.css; *.js; *.xml; *.csv; *.ini",
    retries: 10, delay: 5, stall: 30, downloadTo: "", background: false, compress: false, portFrom: 10000, portTo: 11000, external: "", log: false, logFile: "",
  },
  language: { file: "" }, // Options > Language: a language file (i18n.js); "" = English
  plugins: { on: false, list: [] }, // Options > Plugins (plugins.js): only what is listed is ever loaded
  network: { adminShares: false }, // Net > Show Admin Shares
  // Show > Custom Columns Mode: the user's column sets (columns.js); null = the examples.
  customColumns: { sets: null },
  // Show > Custom View Modes: named views (viewmodes.js), null = the examples; and the rules that
  // pick one when a folder opens (Options > View Mode > Auto Switch Mode).
  viewModes: { list: null },
  // Show > Thumbnail View: picture size in px; source "windows": every file Explorer has a preview
  // for, "pictures": picture files only.
  thumbs: { width: 128, height: 128, source: "windows" },
  autoSwitch: { on: false, rules: [] },
};
/**
 * The original's default horizontal button bar, in its order: reread; view modes; compare;
 * back / forward; pack / unpack; search and multi-rename; then the file commands and the
 * configuration (its FTP buttons are left out until FTP exists).
 */
const DEFAULT_BUTTON_BAR = ["reread", "-", "brief", "full", "tree", "quickview", "spacemap", "-", "compare", "-", "back", "forward", "-",
  "pack", "unpack", "-", "search", "multirename", "-", "view", "edit", "copy", "move", "delete", "-", "options"];
/** Raised when DEFAULT_BUTTON_BAR changes, so a stored older default is replaced once. */
const BUTTON_BAR_VERSION = 4;
/**
 * Earlier default bars. A stored bar equal to one of them is a default, not the user's own
 * choice, and becomes the current default whatever version number it carries: an older build
 * left running writes its own default back with the newer version number it read from the
 * file (that is how the bar without Search survived the version 2 upgrade).
 */
const OLD_DEFAULT_BUTTON_BARS = [
  ["reread", "back", "forward", "-", "swap", "target", "newtab", "-", "hidden", "history", "hotlist", "-",
    "compare", "space", "-", "terminal", "desktop", "-", "theme", "help"],
  // Version 3: before the Space Map got its button.
  ["reread", "-", "brief", "full", "tree", "quickview", "-", "compare", "-", "back", "forward", "-",
    "pack", "unpack", "-", "search", "multirename", "-", "view", "edit", "copy", "move", "delete", "-", "options"],
];
const sameBar = (a, b) => Array.isArray(a) && a.length === b.length && a.every((id, i) => id === b[i]);
/** Whether a stored horizontal bar should be replaced by the current default. */
function isStaleDefaultBar(stored) {
  if (!Array.isArray(stored.buttonBar)) return true;
  if (OLD_DEFAULT_BUTTON_BARS.some((old) => sameBar(stored.buttonBar, old))) return true;
  // Versions 1 and 2 stored whatever bar they had; a bar from before version 2 is a default
  // unless it was edited (then it is kept).
  return typeof stored.buttonBarVersion !== "number";
}
settings.buttonBar = [...DEFAULT_BUTTON_BAR];
settings.buttonBarVersion = BUTTON_BAR_VERSION;
const DEFAULT_BUTTON_BAR2 = ["view", "edit", "copy", "move", "mkdir", "delete", "-", "rename", "newfile"];
settings.buttonBar2 = [...DEFAULT_BUTTON_BAR2];

/** The settings the Options dialog edits (the rest is window state). */
const OPTION_KEYS = ["showHidden", "colors", "fileColors", "otherColors", "viewer", "log", "frequent", "font", "density", "layout", "display", "tabs", "operation", "edit", "copy",
  "refresh", "quickSearch", "ignore", "history", "packer", "confirm", "keys", "automation", "spaceMap", "journal", "review", "share", "columns", "customColumns", "viewModes", "autoSwitch", "thumbs", "ftp", "plugins", "language"];
const PLACES = [["home", "Home"], ["desktop", "Desktop"], ["downloads", "Downloads"]];

const active = () => panels[activeSide];

/** Column widths, custom column sets and their values (columnview.js). */
const columnView = createColumnView({
  settings, panels, call: (...args) => call(...args), fullName, sizeLabel, itemBytes: (p, it) => itemBytes(p, it), attrLabel, commentOf, formatDate, updateRow,
  pathOf: (p, it) => it.path ?? joinPath(p.path, fullName(it)),
  dynamicSize: fmtBytes, number: (n) => numFmt.format(n), setView, saveSettings,
  minAttr: () => (PLATFORM === "windows" ? 0 : Math.round((76 * settings.font.list_size) / 11.5)),
  resort(p) {
    p.entries.sortedBy = null;
    rebuild(p, currentName(p), p.cursor);
  },
});
/** Show > Separate Tree and Vertical Arrangement (separatetree.js). */
const separateTrees = createSeparateTrees({
  settings, panels, box: document.querySelector(".panels"), call: (...args) => call(...args), load, activate, focusPanel,
  activePanel: active, realDir: (p) => realDir(p), rootOf: (path) => rootOf(path), saveSettings,
});
/** The pictures of Thumbnail View (thumbs.js). */
const thumbs = createThumbs({
  settings, call: (...args) => call(...args),
  pathOf: (p, it) => it.path ?? joinPath(p.path, fullName(it)),
  cellOf: (p, i) => (p.view === "thumbs" ? rowEl(p, i) : null),
});
/** Options > Layout > Drive buttons (drivebar.js). */
const driveBars = createDriveBars({
  settings, drives: () => drives, rootOf: (path) => rootOf(path),
  panel: (side) => (side === "both" ? active() : panels[side]),
  open: (p, root) => {
    activate(p.side);
    changeDrive(p, root);
  },
});
/** Text colour by file type (filecolors.js); made anew when the options change. */
let fileColor = () => "";
const other = () => panels[activeSide === "left" ? "right" : "left"];

// ---------- Panels ----------

function createPanel(side) {
  const root = document.getElementById(side);
  root.append(document.getElementById("panel-template").content.cloneNode(true));
  const p = {
    side,
    root,
    driveSel: root.querySelector(".drive"),
    driveInfoEl: root.querySelector(".drive-info"),
    tabsEl: root.querySelector(".tabs"),
    pathEl: root.querySelector(".path"),
    histBtn: root.querySelector(".hist"),
    hotBtn: root.querySelector(".hot"),
    colsEl: root.querySelector(".cols"),
    listEl: root.querySelector(".list"),
    statusEl: root.querySelector(".status"),
    path: "",
    parent: null,
    entries: [], // as listed by the backend
    items: [], // after filter and sort, with a ".." row when there is a parent
    cursor: 0,
    marked: new Set(), // full names
    sizes: new Map(), // full name -> bytes, for folders whose size was calculated
    sort: { by: "name", desc: false },
    mask: "*.*",
    onlySelected: false,
    hideSame: null, // Mark Newer, Hide Same Files: lower-case names hidden, until the folder changes
    back: [],
    fwd: [],
    summary: "",
    flashTimer: 0,
    flashing: false,
    loadToken: 0, // only the newest load may update the panel
    spaceToken: 0, // same for the free-space text
    lastDir: {}, // drive root -> last folder shown on that drive
    arc: null, // { file, inner } while the panel shows the inside of a zip
    tabs: [], // folder tabs: { path, sort, mask, back, fwd, cursor }; the current one is tabIndex
    tabIndex: 0,
    // Search results or Branch View shown in the panel instead of a folder ("feed to listbox"):
    // { root, title, branch }. Entries then carry their path below root in `name`.
    feed: null,
    view: "full", // "full" | "brief" | "tree" (Show menu, Ctrl+F2 / Ctrl+F1 / Ctrl+F8)
    tree: null, // the folder tree while view is "tree"
    briefRows: 1, // rows per column in Brief view
    pathInput: null, // the path header's text field while it is being edited
    custom: null, // Custom Columns Mode: the column set in use (columnview.js), and its name
    customName: null,
  };
  columnView.reset(p);
  columnView.attach(p);
  p.listEl.setAttribute("aria-label", `${side === "left" ? "Left" : "Right"} panel files`);

  p.driveSel.addEventListener("change", () => {
    activate(side); // keys go back to the file list, not the drive picker
    changeDrive(p, p.driveSel.value);
  });
  p.histBtn.addEventListener("click", () => showHistory(p));
  p.hotBtn.addEventListener("click", () => showHotlist(p));
  p.driveSel.addEventListener("keydown", (e) => {
    if (e.key === "Escape") activate(activeSide); // leaving the drive list without a choice
  });
  // Right mouse button marks, as in the original's right-button selection mode; dragging
  // with it held marks (or unmarks) every row it passes.
  // Holding it (LONG_PRESS_MS) without moving to another row opens the Windows context menu
  // instead, and the mark goes back to what it was.
  // Rename on a second click: armed when the left button goes down on the row that already has
  // the cursor in the active panel; any other press (also the second press of a double-click)
  // cancels a rename that is waiting.
  p.listEl.addEventListener("mousedown", (e) => {
    if (inRenameBox(e)) return;
    cancelClickRename();
    const row = e.target.closest(".row");
    clickRenameArmed = e.button === 0 && e.detail === 1 && !!row && activeSide === side
      && Number(row.dataset.i) === p.cursor && !e.ctrlKey && !e.shiftKey && !e.altKey;
  });
  p.listEl.addEventListener("mousedown", (e) => {
    if (e.button !== 2 || inRenameBox(e)) return;
    const row = e.target.closest(".row");
    const i = row ? Number(row.dataset.i) : -1;
    if (settings.operation.mouseSelect !== "right") {
      if (row) setCursor(p, i); // Windows standard: the menu (contextmenu below) is for this row
      return;
    }
    cancelLongPress();
    const it = row ? p.items[i] : null;
    const was = it && !it.up ? isMarked(p, it) : null;
    const at = { x: e.clientX, y: e.clientY };
    longPress = {
      p, i,
      timer: setTimeout(() => {
        longPress = null;
        rightPaint = null;
        if (was !== null && isMarked(p, it) !== was) {
          setMark(p, it, was);
          updateRow(p, i);
          updateStatus(p);
        }
        shellMenu(p, it, at, e.shiftKey);
      }, LONG_PRESS_MS),
    };
    if (!row) return;
    setCursor(p, i);
    if (!it || it.up) return;
    rightPaint = { p, on: !isMarked(p, it) };
    setMark(p, it, rightPaint.on);
    updateRow(p, i);
    updateStatus(p);
  });
  // Windows standard mode: right-click opens the Windows context menu for the row (or for all
  // marked items when it is one of them), or for the folder on empty space. Shift: extended.
  p.listEl.addEventListener("contextmenu", (e) => {
    if (inRenameBox(e)) return; // the text field's own Cut/Copy/Paste menu
    e.preventDefault();
    if (e.button !== 2 || settings.operation.mouseSelect === "right") return; // keys: BINDINGS
    const row = e.target.closest(".row");
    const i = row ? Number(row.dataset.i) : -1;
    if (row) setCursor(p, i);
    shellMenu(p, row ? p.items[i] : null, { x: e.clientX, y: e.clientY }, e.shiftKey);
  });
  p.listEl.addEventListener("mouseover", (e) => {
    if (rightPaint?.p !== p || !(e.buttons & 2)) return;
    const row = e.target.closest(".row");
    if (!row) return;
    const i = Number(row.dataset.i);
    if (longPress && longPress.i !== i) cancelLongPress(); // dragging marks; no menu
    const it = p.items[i];
    setCursor(p, i);
    if (!it || it.up || isMarked(p, it) === rightPaint.on) return;
    setMark(p, it, rightPaint.on);
    updateRow(p, i);
    updateStatus(p);
  });
  root.querySelector(".go-root").addEventListener("click", () => goRoot(p));
  if (PLATFORM !== "windows") root.querySelector(".go-root").textContent = "/"; // the root's own name there
  root.querySelector(".go-up").addEventListener("click", () => goUp(p));
  // Path header: a click on a parent folder's part (breadcrumb) opens that folder and leaves the
  // keys on the file list; a click on the current folder's name, the mask (`\*.*`) or the empty
  // space to the right turns the header into a text field with the path selected.
  p.pathEl.addEventListener("mousedown", (e) => {
    if (e.target.closest(".crumb.link")) e.preventDefault(); // no text selection or focus change
  });
  let crumbTimer = 0;
  p.pathEl.addEventListener("mouseover", (e) => {
    clearTimeout(crumbTimer);
    const crumb = e.target.closest(".crumb.link");
    p.crumbUnder = crumb;
    if (crumb && settings.layout.crumbHover) crumbTimer = setTimeout(() => listCrumb(p, crumb), CRUMB_HOVER_MS);
  });
  for (const type of ["mouseleave", "mousedown"]) p.pathEl.addEventListener(type, () => {
    clearTimeout(crumbTimer);
    p.crumbUnder = null;
  });
  attachNameHints(p.listEl, { on: () => settings.display.nameHints, textOf: (i) => fullName(p.items[i]) });
  p.pathEl.addEventListener("click", (e) => {
    const crumb = e.target.closest(".crumb.link");
    if (!crumb) return editPath(p);
    e.stopPropagation();
    activate(side);
    // The cursor lands on the folder we came from, as with Backspace.
    const from = pathSegments(p.path)[Number(crumb.dataset.i) + 1]?.label;
    load(p, crumb.dataset.path, { select: from });
  });
  new ResizeObserver(() => fitPath(p)).observe(p.pathEl);
  root.addEventListener("mousedown", (e) => {
    if (inRenameBox(e)) return; // keep the focus in the rename field
    if (!e.target.closest(".path-edit, .lister, .tree")) activate(side);
    else if (activeSide !== side) activate(side, false);
  });
  // Brief view: the number of rows per column follows the panel's height (layoutBrief).
  new ResizeObserver(() => (p.view === "brief" ? layoutBrief(p) : p.view === "thumbs" ? layoutThumbs(p) : drawRows(p))).observe(p.listEl);
  p.listEl.addEventListener("scroll", () => drawRows(p), { passive: true });
  p.colsEl.addEventListener("click", (e) => {
    const col = e.target.closest("[data-sort]");
    if (col) setSort(p, col.dataset.sort);
  });
  p.listEl.addEventListener("click", (e) => {
    if (inRenameBox(e)) return;
    const row = e.target.closest(".row");
    if (!row) return;
    const i = Number(row.dataset.i);
    if (e.ctrlKey) toggleMark(p, i);
    else if (e.shiftKey) markRange(p, p.cursor, i);
    setCursor(p, i);
    // The second click was on the name: rename once it's clear no double-click follows.
    if (clickRenameArmed && settings.operation.clickRename && e.target.closest(".name")) {
      const it = p.items[i];
      clickRenameTimer = setTimeout(() => {
        clickRenameTimer = 0;
        if (p.items[i] === it && p.cursor === i && activeSide === side) renameInline(p, i);
      }, CLICK_RENAME_MS);
    }
    clickRenameArmed = false;
  });
  p.listEl.addEventListener("dblclick", (e) => {
    cancelClickRename();
    if (inRenameBox(e)) return;
    const row = e.target.closest(".row");
    if (row && !e.ctrlKey && !e.shiftKey) openItem(p, Number(row.dataset.i));
  });
  return p;
}

/**
 * Lists `path` in panel `p`.
 * select: name to put the cursor on; keepMarks: keep marks (refresh); history: record for Go Back.
 */
async function load(p, path, { select, keepMarks = false, history = true } = {}) {
  const token = ++p.loadToken;
  if (isPlace(path) && path !== COMPUTER) flash(p, "Looking on the network…");
  try {
    const { listing, arc } = await readFolder(path, listingSort(p));
    if (token !== p.loadToken) return false; // a newer navigation started meanwhile
    // Show > Comments: the folder's comments arrive with its listing.
    const comments = needsComments(p) && !arc && !offDisk(path) ? await fetchComments(p, listing.path) : null;
    if (token !== p.loadToken) return false;
    p.comments = comments;
    p.arc = arc;
    if (ahead?.p === p) endTypeAhead(); // a new folder: typing searches afresh
    const wasFeed = !!p.feed;
    p.feed = null;
    const moved = wasFeed || !samePath(listing.path, p.path);
    const cur = p.items[p.cursor];
    const prevName = cur ? (cur.up ? ".." : fullName(cur)) : null;
    if (moved && p.path && settings.layout.folderTabs && staysPut(p.tabs[p.tabIndex], listing.path)) {
      openBesideLocked(p);
    }
    if (moved) {
      if (history && p.path && !wasFeed) {
        p.back.push(p.path);
        if (p.back.length > 50) p.back.shift();
        p.fwd = [];
      }
      p.sizes.clear();
      p.hideSame = null;
    }
    if (moved || !keepMarks) p.marked.clear();
    winIcons.folderRead(p, samePath(p.path ?? "", listing.path));
    p.path = listing.path;
    p.parent = listing.parent;
    if (isPlace(p.path)) p.flashing = false; // "Looking on the network…" is over
    p.entries = listing.entries;
    // Rust sorted it this way (readFolder's `sort`); the demo's fake backend sorts by name only.
    if (!DEMO && !isPlace(p.path)) p.entries.sortedBy = sortKey(listingSort(p));
    columnView.reset(p);
    checkSortParity(p, p.entries);
    const names = new Set(p.entries.map(fullName));
    for (const n of p.marked) if (!names.has(n)) p.marked.delete(n);
    if (moved && settings.autoSwitch.on) autoSwitchMode(p);
    rebuild(p, select ?? (moved ? null : prevName), moved ? 0 : p.cursor);
    afterLoad(p, moved);
    if (settings.display.shortNames && !noDisk(p) && !DEMO) fetchShortNames(p, token);
    // The Space Map follows what changed in this folder (our own operations reread the panels).
    if (spaceMap && !arc) spaceMap.pane.changed(listing.path);
    return true;
  } catch (err) {
    if (token === p.loadToken) flash(p, errText(err), true);
    return false;
  }
}

/** Options > Display > Short (8.3) names: read after the folder is on screen, then shown. */
async function fetchShortNames(p, token) {
  const names = await call("short_names", { path: p.path }).catch(() => ({}));
  if (token !== p.loadToken) return;
  for (const it of p.entries) if (names[fullName(it)]) it.short = names[fullName(it)];
  rebuild(p, currentName(p), p.cursor);
}

/** Options > Layout > Open on hover: the folders inside a part of the path, to go to one. */
async function listCrumb(p, crumb) {
  const path = crumb.dataset.path;
  if (dialogOpen() || popupOpen()) return;
  const listing = await call("list_dir", { path, sort: { by: "name", desc: false, dirsByName: true } }).catch(() => null);
  if (!listing || p.crumbUnder !== crumb || dialogOpen() || popupOpen()) return;
  const dirs = listing.entries.filter((it) => it.isDir && (settings.showHidden || (!it.hidden && !it.system)));
  if (!dirs.length) return;
  showPopup(crumb, dirs.slice(0, 500).map((it) => ({ label: fullName(it), run: () => (activate(p.side), load(p, joinPath(path, fullName(it)))) })), "left");
}
const CRUMB_HOVER_MS = 500;

/**
 * Lists a real folder, or a folder inside an archive (`C:\x\a.zip\docs`), which then opens like a
 * folder (the original's "treat archives like directories"). Returns the listing and, for
 * archives, { file, inner, fixed } (`fixed`: why it can't be changed).
 */
async function readFolder(path, sort) {
  if (isPlace(path)) return { listing: await placeListing(path, { call, drives: () => drives, admin: settings.network.adminShares }), arc: null };
  if (isFtp(path)) return { listing: await ftp.list(path, sort), arc: null };
  try {
    return { listing: await call("list_dir", { path, sort }), arc: null };
  } catch (err) {
    const at = splitArchivePath(path);
    if (!at) throw err;
    const { file, inner } = at;
    const res = await archives.passwords.run(file, (password) => call("list_archive", { archive: file, inner, sort, password }));
    if (!res) throw new Error(`${file} needs a password`);
    const sep = isUnixPath(file) ? "/" : "\\";
    const winInner = inner.replace(/\//g, sep);
    const cut = winInner.lastIndexOf(sep);
    const parent = !inner ? parentDir(file) : cut === -1 ? file : `${file}${sep}${winInner.slice(0, cut)}`;
    // Zip times are wall-clock times without a zone (sent as if UTC): show them as written.
    const entries = res.entries.map((e) => ({ ...e, modified: e.modified == null ? null : wallClock(e.modified) }));
    return { listing: { path: inner ? `${file}${sep}${winInner}` : file, parent, entries }, arc: { file, inner, fixed: res.fixed ?? null } };
  }
}

function wallClock(ms) {
  const d = new Date(ms);
  return new Date(d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate(), d.getUTCHours(), d.getUTCMinutes(), d.getUTCSeconds()).getTime();
}

const refresh = (p, select) => (p.feed ? refreshFeed(p, select) : load(p, p.path, { select, keepMarks: true, history: false }));
const refreshAll = () => Promise.all([refresh(panels.left), refresh(panels.right)]);

/** Applies filter and sort, then redraws with the cursor on `selectName` (or at `fallback`). */
function rebuild(p, selectName, fallback = 0) {
  // Sort the entries themselves, once per sort order: listings arrive sorted from Rust (load()
  // records the order), so opening or refreshing a folder sorts nothing here; a column click
  // sorts once, and the filters below keep the order.
  const spec = sortSpec(p);
  if (p.entries.sortedBy !== sortKey(spec)) {
    p.entries = sortItems(p.entries, spec);
    p.entries.sortedBy = sortKey(spec);
  }
  const re = maskRegex(p.mask);
  let list = p.entries.filter((it) => it.isDir || re.test(fullName(it)));
  if (!settings.showHidden) list = list.filter((it) => !it.hidden && !it.system);
  if (settings.ignore.enabled) {
    const ignored = ignoreRegex(settings.ignore.list);
    if (ignored) list = list.filter((it) => !ignored.test(fullName(it)));
  }
  if (p.onlySelected) list = list.filter((it) => p.marked.has(fullName(it)));
  if (p.hideSame) list = list.filter((it) => it.isDir || !p.hideSame.has(fullName(it).toLowerCase()));
  p.items = p.parent || (settings.display.rootUp && !p.feed) ? [{ name: "..", ext: "", kind: "dir", isDir: true, up: true }, ...list] : list;
  let idx = selectName == null ? -1 : p.items.findIndex((it) => (it.up ? ".." : fullName(it)) === selectName);
  if (idx === -1) idx = Math.min(fallback, p.items.length - 1);
  p.cursor = Math.max(0, idx);
  render(p);
  columnView.loadSortValues(p); // sorted by a value from the disk: sorts once more when it is read
}

/** The panel's sort as sent to Rust with each listing (fs_ops.rs `SortSpec`). */
const listingSort = (p) => ({ ...(isWindowSort(p.sort.by) ? { by: "name", desc: false } : p.sort), dirsByName: settings.display.dirSort === "name" });
/** The panel's sort; comments and custom columns are sorted here, on top of a listing by name. */
const sortSpec = (p) => ({ ...p.sort, dirsByName: settings.display.dirSort === "name", value: columnView.sortValue(p) });

/**
 * Development check: the order Rust delivered must be the order sortItems() gives, or a column
 * click would reshuffle the list. Warns in the console (dev builds only, never in the demo).
 */
function checkSortParity(p, entries) {
  if (DEMO || !/^(localhost|127\.0\.0\.1)$/.test(location.hostname)) return;
  const mine = sortItems(entries, listingSort(p));
  const at = mine.findIndex((e, i) => e !== entries[i]);
  if (at !== -1) console.warn(`Sort mismatch in ${p.path} at ${at}: Rust ${fullName(entries[at])}, UI ${fullName(mine[at])}`);
}

let ignoreCache = { source: null, re: null };
/** Options > Ignore list: one name or wildcard pattern per line, as one case-insensitive regex. */
function ignoreRegex(source) {
  if (ignoreCache.source !== source) {
    const parts = source.split(/\r?\n/).map((l) => l.trim()).filter(Boolean)
      .map((m) => m.replace(/[.+^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*").replace(/\?/g, "."));
    ignoreCache = { source, re: parts.length ? new RegExp(`^(?:${parts.join("|")})$`, "i") : null };
  }
  return ignoreCache.re;
}

/**
 * The path header: `C:\` `Users` `\` `Ann` `\*.*`. Parent folders are clickable parts
 * (breadcrumbs, Options > Layout); the current folder, the mask and the empty space after them
 * open the text field (editPath). A path too long for the bar keeps its end and starts with "…".
 */
function renderPath(p) {
  const suffix = (p.onlySelected ? "  (selected files only)" : "") + (p.hideSame ? "  (same files hidden)" : "");
  const header = (p.feed ? p.feed.title : isPlace(p.path) ? placeTitle(p.path) : shownPath(joinPath(p.path, isFtp(p.path) && p.mask === "*.*" ? "" : p.mask))) + suffix;
  p.pathEl.title = header;
  const crumbs = el("span", { className: "crumbs" });
  const parts = p.feed || offDisk(p.path) || !settings.layout.breadcrumbs ? [] : pathSegments(p.path);
  if (!parts.length) {
    crumbs.append(el("span", { className: "crumb current", textContent: header }));
  } else {
    const sep = pathRoot(p.path) === "/" ? "/" : "\\";
    parts.forEach((part, i) => {
      if (i > 0 && !parts[i - 1].label.endsWith(sep)) crumbs.append(el("span", { className: "sep", textContent: sep }));
      const last = i === parts.length - 1;
      const label = i === 0 ? shownPath(part.label) : part.label;
      const node = el("span", { className: last ? "crumb current" : "crumb link", textContent: label });
      if (!last) {
        node.dataset.path = part.path;
        node.dataset.i = i;
        node.title = `Go to ${part.path}`;
      }
      crumbs.append(node);
    });
    const tail = maskSuffix(p.path, p.mask) + suffix;
    if (tail) crumbs.append(el("span", { className: "mask", textContent: tail }));
  }
  p.pathEl.replaceChildren(crumbs);
  fitPath(p);
}

/** Marks a header whose parts don't fit; CSS then keeps the end (current folder) in view. */
function fitPath(p) {
  const crumbs = p.pathEl.firstElementChild;
  if (!crumbs) return;
  p.pathEl.classList.remove("clipped");
  p.pathEl.classList.toggle("clipped", crumbs.scrollWidth > crumbs.clientWidth + 1);
}

function render(p) {
  if (inlineRename?.p === p) inlineRename.cancel(); // the rows are about to be replaced
  // Old rows out first: renderPath measures the path bar, and with the old rows still in the
  // page that would lay all of them out once more (seconds after Brief view of a big folder).
  p.listEl.replaceChildren();
  renderPath(p);

  columnView.header(p);
  for (const col of p.colsEl.querySelectorAll("[data-sort]")) {
    const on = col.dataset.sort === p.sort.by;
    col.classList.toggle("sorted", on);
    col.dataset.arrow = on ? (p.sort.desc ? "▼" : "▲") : "";
  }

  p.rows = new Map(); // index -> row element, for the rows in the page
  p.listEl.setAttribute("aria-setsize", String(p.items.length));
  // Both views: a body as large as all rows, holding only the rows in sight (drawRows), so a
  // folder of any size opens and scrolls in the same time. Full view stacks the rows; Brief view
  // flows them into columns (layoutBrief).
  p.rowH = rowHeight();
  p.vbody = el("div", { className: "vbody" });
  p.listEl.replaceChildren(p.vbody);
  p.colX = null;
  if (p.view !== "thumbs") p.grid = null;
  if (p.view === "brief") {
    measureBriefNames(p);
    p.briefRows = 0; // lay out afresh
    layoutBrief(p);
  } else if (p.view === "thumbs") {
    p.briefTextW = null;
    p.grid = null; // lay out afresh
    layoutThumbs(p);
  } else {
    p.briefTextW = null;
    p.vbody.style.height = `${p.items.length * p.rowH}px`;
    columnView.applyPanel(p);
    drawRows(p);
  }
  updateStatus(p);
  syncDrive(p);
  setCursor(p, p.cursor);
  if (p.side === activeSide) updatePrompt();
}

/** Rows drawn above and below the ones in sight, so scrolling a little shows no gap. */
const OVERSCAN = 30;

/** The list's row height in CSS px (Options > Font > Density). */
const rowHeight = () => parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--row-h")) || 17;

/** The page element of row `i`, or null when it isn't drawn (out of sight). */
const rowEl = (p, i) => p.rows?.get(i) ?? null;

/** Puts the rows in sight (plus OVERSCAN rows, or whole columns in Brief view) in the page and drops the others. */
function drawRows(p) {
  if (!p.vbody) return;
  let first, last;
  if (p.colX) {
    // Brief view: the columns in sight, plus enough columns each way to cover OVERSCAN rows.
    const R = p.briefRows, cols = p.colX.length - 1;
    const left = p.listEl.scrollLeft;
    const extra = Math.ceil(OVERSCAN / R);
    const c0 = Math.max(0, columnAt(p.colX, left) - extra);
    const c1 = Math.min(cols, columnAt(p.colX, left + p.listEl.clientWidth) + 1 + extra);
    first = c0 * R;
    last = Math.min(p.items.length, c1 * R);
  } else if (p.grid) {
    [first, last] = gridRange(p.items.length, p.grid, p.listEl.scrollTop, p.listEl.clientHeight);
  } else {
    if (p.view === "brief" || p.view === "thumbs") return; // not laid out yet
    const h = p.rowH;
    const top = p.listEl.scrollTop;
    first = Math.max(0, Math.floor(top / h) - OVERSCAN);
    last = Math.min(p.items.length, Math.ceil((top + p.listEl.clientHeight) / h) + OVERSCAN);
  }
  for (const [i, row] of p.rows) {
    if (i < first || i >= last) {
      row.remove();
      p.rows.delete(i);
    }
  }
  const frag = document.createDocumentFragment();
  for (let i = first; i < last; i++) {
    if (p.rows.has(i)) continue;
    const row = makeRow(p, p.items[i], i);
    p.rows.set(i, row);
    frag.append(row);
  }
  p.vbody.append(frag);
  winIcons.rowsDrawn(p);
}

/** Index of the Brief view column that holds x (colX: each column's left edge, then the total width). */
function columnAt(colX, x) {
  let lo = 0, hi = colX.length - 2;
  if (hi < 0) return 0;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (colX[mid] <= x) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

/** Rows a Page Up / Page Down moves: one screen, less one row (as the original); Brief view keeps PAGE. */
const pageRows = (p) => (p.grid ? Math.max(1, Math.floor(p.listEl.clientHeight / p.grid.h)) : p.vbody && !p.colX && p.listEl.clientHeight ? Math.max(1, Math.floor(p.listEl.clientHeight / p.rowH) - 1) : PAGE);

/** The item `n` lines below (or above) the cursor: a row, in Thumbnail View a row of pictures. */
const lineStep = (p, n) => (p.grid ? gridStep(p.cursor, n, p.items.length, p.grid) : p.cursor + n);

function makeRow(p, it, i) {
  const row = document.createElement("div");
  row.className = "row row-grid" + (it.isDir ? " dir" : "") + (it.hidden ? " hidden" : "")
    + (it.kind === "link" ? " link" : "") + (isMarked(p, it) ? " marked" : "")
    + (i % 2 ? " alt" : "") + (i === p.cursor ? " cursor" : "");
  row.dataset.i = i;
  row.id = `${p.side}-row-${i}`;
  row.setAttribute("role", "option");
  row.setAttribute("aria-selected", String(i === p.cursor));
  row.setAttribute("aria-posinset", String(i + 1));
  const color = it.up ? "" : fileColor(fullName(it), it.isDir);
  if (color) {
    row.classList.add("typed");
    row.style.setProperty("--type-fg", color);
  }
  if (p.colX) {
    const c = Math.floor(i / p.briefRows);
    row.style.top = `${(i - c * p.briefRows) * p.rowH}px`;
    row.style.left = `${p.colX[c]}px`;
    row.style.width = `${p.colX[c + 1] - p.colX[c]}px`;
  } else if (p.grid) {
    const { cols, w, h } = p.grid;
    row.style.cssText = `${color && `--type-fg:${color};`}top:${Math.floor(i / cols) * h}px;left:${(i % cols) * w}px;width:${w}px;height:${h}px`;
    const box = cell("", "thumb");
    box.append(cell("", `fi ${fileKind(it)}${winIcons.classOf(p, it)}`));
    row.append(box, cell(nameLabel(it, true), "name"));
    row.title = it.up ? "" : it.isDir ? fullName(it) : `${fullName(it)}\n${sizeLabel(p, it)}   ${formatDate(it.modified)}`;
    thumbs.fill(p, it, i, box);
    return row;
  } else if (p.vbody) row.style.top = `${i * p.rowH}px`;
  row.append(
    cell("", `fi ${fileKind(it)}${winIcons.classOf(p, it)}`), // icon column: the picture is a CSS background
    cell(nameLabel(it, p.view === "brief"), "name"),
    cell(settings.display.extColumn ? shownParts(it).ext : "", "ext"),
  );
  if (p.view === "custom" && p.custom) {
    row.append(...columnView.cells(p, it, i));
    return row;
  }
  row.append(
    cell(sizeLabel(p, it), "num"),
    cell(formatDate(it.modified), "date"),
    cell(it.up ? "" : attrLabel(it), "attr"),
  );
  if (p.view === "comments") {
    const text = commentOf(p, it);
    const c = cell(commentLine(text), "comment");
    if (text) c.title = text;
    row.append(c);
  }
  return row;
}

/** Attr column in the original's order: r(ead-only) a(rchive) h(idden) s(ystem), "-" when off. */
function attrLabel(it) {
  return attrText(it); // platform.js: permissions (rwxr-xr-x) for entries from macOS and Linux
}

/** Redraws one row, e.g. after marking it. */
function updateRow(p, i) {
  const old = rowEl(p, i);
  if (!old) return; // not drawn: it is made with its new state when it comes into sight
  const row = makeRow(p, p.items[i], i);
  old.replaceWith(row);
  p.rows.set(i, row);
}

/** Size column: byte count for files, calculated size or <DIR>/<LNK> for folders. */
/** Name column: folders in [brackets] (Options > Display), the extension too when it has no column. */
function nameLabel(it, brief = false) {
  const brackets = settings.display.dirBrackets;
  if (it.up) return brackets ? "[..]" : "..";
  const shown = shownParts(it);
  if (it.isDir) return brackets ? `[${shown.name}]` : shown.name;
  return settings.display.extColumn && !brief ? shown.name : fullName(shown); // Brief has no Ext column
}

/** The name and extension to show: the real ones, or the 8.3 name's (Options > Display). */
function shownParts(it) {
  const { shortNames, shortLower } = settings.display;
  if (!shortNames || (!it.short && !shortLower)) return it;
  const full = it.short ?? fullName(it);
  // Without a short name of its own the name is its own short name, or this drive makes none.
  const text = shortLower && (it.short || full === full.toUpperCase()) ? full.toLowerCase() : full;
  const dot = it.isDir ? -1 : text.lastIndexOf(".");
  return dot > 0 ? { name: text.slice(0, dot), ext: text.slice(dot + 1) } : { name: text, ext: "" };
}

const pad2 = (n) => String(n).padStart(2, "0");
/** Date column in the format chosen in Options > Tabstops/Data Formats. */
function formatDate(ms) {
  if (ms == null) return "";
  const d = new Date(ms);
  const [dd, mm, yyyy, time] = [pad2(d.getDate()), pad2(d.getMonth() + 1), d.getFullYear(), `${pad2(d.getHours())}:${pad2(d.getMinutes())}`];
  switch (settings.display.dateFormat) {
    case "dmy": return `${dd}/${mm}/${yyyy} ${time}`;
    case "ymd": return `${yyyy}-${mm}-${dd} ${time}`;
    case "mdy": return `${mm}/${dd}/${yyyy} ${time}`;
    default: return formatWithStyle(new Date(ms), windowsDate);
  }
}

/** A size in the format chosen in Options (bytes, kilobytes or dynamic). */
function formatSize(bytes) {
  switch (settings.display.sizeFormat) {
    case "k": return `${numFmt.format(Math.ceil(bytes / 1024))} k`;
    case "dynamic": return fmtBytes(bytes);
    default: return numFmt.format(bytes);
  }
}

function sizeLabel(p, it) {
  if (!it.isDir) return formatSize(it.size);
  const calculated = p.sizes.get(fullName(it));
  if (calculated != null) return formatSize(calculated);
  return it.kind === "link" ? "<LNK>" : "<DIR>";
}

function cell(text, cls) {
  const s = document.createElement("span");
  s.textContent = text;
  if (cls) s.className = cls;
  return s;
}

const itemBytes = (p, it) => (it.isDir ? p.sizes.get(fullName(it)) ?? 0 : it.size);
const kb = (bytes) => `${numFmt.format(Math.ceil(bytes / 1024))} k`;

/** Footer: "marked / total size in marked / total file(s), marked / total dir(s)". */
function updateStatus(p) {
  // One pass: this runs after every mark (Insert, Space), also in folders of 100 000 files.
  let files = 0, dirs = 0, markedFiles = 0, markedDirs = 0, bytes = 0, markedBytes = 0;
  const anyMarked = p.marked.size > 0; // isMarked builds each name: skip it when nothing is marked
  for (const it of p.items) {
    if (it.up) continue;
    const n = itemBytes(p, it);
    const marked = anyMarked && isMarked(p, it);
    bytes += n;
    if (it.isDir) dirs++;
    else files++;
    if (marked) {
      markedBytes += n;
      if (it.isDir) markedDirs++;
      else markedFiles++;
    }
  }
  p.summary = `${kb(markedBytes)} / ${kb(bytes)} in ${markedFiles} / ${files} file(s), ${markedDirs} / ${dirs} dir(s)`;
  if (!p.flashing) showStatus(p, p.summary);
}

function showStatus(p, text, isError = false) {
  p.statusEl.textContent = text;
  p.statusEl.classList.toggle("error", isError);
}

/** Shows a message in the panel's status line for a few seconds, then restores the summary. */
function flash(p, text, isError = false) {
  clearTimeout(p.flashTimer);
  p.flashing = true;
  showStatus(p, t(text), isError);
  p.flashTimer = setTimeout(() => {
    p.flashing = false;
    showStatus(p, p.summary);
  }, isError ? 6000 : 3500);
}

function setCursor(p, i) {
  if (!p.items.length) return;
  i = Math.min(Math.max(i, 0), p.items.length - 1);
  const old = rowEl(p, p.cursor);
  old?.classList.remove("cursor");
  old?.setAttribute("aria-selected", "false");
  p.cursor = i;
  const list = p.listEl;
  if (p.colX) {
    // Brief view: scroll sideways just enough to show row i's column.
    const c = Math.floor(i / p.briefRows);
    const left = p.colX[c], right = p.colX[c + 1];
    if (left < list.scrollLeft) list.scrollLeft = left;
    else if (right > list.scrollLeft + list.clientWidth) list.scrollLeft = Math.min(left, right - list.clientWidth);
    drawRows(p);
  } else if (p.vbody) {
    // Scroll just enough to show row i, then draw what is in sight.
    const h = p.grid?.h ?? p.rowH;
    const top = Math.floor(i / (p.grid?.cols ?? 1)) * h, bottom = top + h;
    if (top < list.scrollTop) list.scrollTop = top;
    else if (bottom > list.scrollTop + list.clientHeight) list.scrollTop = bottom - list.clientHeight;
    drawRows(p);
  }
  const row = rowEl(p, i);
  if (row) {
    row.classList.add("cursor");
    row.setAttribute("aria-selected", "true");
    p.listEl.setAttribute("aria-activedescendant", row.id);
    if (!p.vbody) row.scrollIntoView({ block: "nearest", inline: "nearest" });
  }
  if (quickView && p.side !== quickView.side) scheduleQuickView(p);
  if (spaceMap && p.side !== spaceMap.side) followSpaceMap(p);
}

/**
 * Makes one panel the target of all keys; the other keeps its cursor, shown outlined.
 * focus false: the click that activated it lands in a field of the panel (path, tree, viewer).
 */
function activate(side, focus = true) {
  if (spaceMap?.side === side || planView?.side === side) return; // the Space Map's or a plan's side is no file panel meanwhile
  if (quickView?.review && quickView.side === side) return; // the review panel never takes the keyboard
  closeQuickSearch(false);
  const changed = activeSide !== side;
  activeSide = side;
  for (const p of Object.values(panels)) p.root.classList.toggle("active", p.side === side);
  if (focus) focusPanel(panels[side]);
  updatePrompt();
  if (changed) syncButtons();
  driveBars.sync();
  if (changed) separateTrees.follow();
  if (settings.activeSide !== side) saveSettings();
}

/** Keyboard focus into a panel: its file list, its tree (Tree view) or the Quick View. */
function focusPanel(p) {
  if (quickView?.side === p.side) return quickView.lister.focus();
  (p.view === "tree" && p.tree ? p.tree : { focus: () => p.listEl.focus({ preventScroll: true }) }).focus();
}

const focusList = () => focusPanel(active());

async function openItem(p, i) {
  const it = p.items[i];
  if (!it) return;
  if (it.up) return goUp(p);
  const target = itemFullPath(p, it);
  if (it.isDir) return load(p, target);
  // Archives open like folders.
  if (!noDisk(p) && settings.packer.archivesAsFolders && isArchiveName(fullName(it))) return load(p, target);
  try {
    // A file inside an archive is extracted to a temp folder, then opened from there.
    const real = noDisk(p) ? await tempCopy(p, it) : target;
    if (!real) return;
    const own = commandFor(settings.associations.list, fullName(it), "open");
    const msg = own ? await call("open_with_command", { path: real, command: own }) : await call("open_path", { path: real });
    if (msg) flash(p, msg);
  } catch (err) {
    flash(p, errText(err), true);
  }
}

/** A copy of an archive's or a server's file in a temp folder; null when it needs a password and none is given. */
const tempCopy = (p, it) => isFtp(p.path) ? ftp.tempCopy(p, it) : archives.passwords.run(p.arc.file, (password) =>
  call("extract_to_temp", { archive: p.arc.file, inner: innerOf(p, it), password }));

/** Ctrl+PgDn: open the folder or archive under the cursor (Enter would run a file). */
function openContainer(p) {
  const it = p.items[p.cursor];
  if (it && !it.up && (it.isDir || isArchiveName(fullName(it)))) load(p, itemFullPath(p, it));
}

function goUp(p) {
  if (p.feed) return load(p, p.feed.root, { history: false }); // [..] leaves a result list
  if (!p.parent) return p.items[p.cursor]?.up ? openDrivePicker(p.side) : undefined; // [..] of a drive root
  const leaving = p.path.replace(/[\\/]+$/, "").split(/[\\/]/).pop();
  load(p, p.parent, { select: leaving });
}

const goRoot = (p) => load(p, rootOf(p.path));

function goBack(p) {
  const target = p.back.pop();
  if (target == null) return flash(p, "No earlier folder");
  p.fwd.push(p.path);
  load(p, target, { history: false });
}

function goForward(p) {
  const target = p.fwd.pop();
  if (target == null) return flash(p, "No later folder");
  p.back.push(p.path);
  load(p, target, { history: false });
}

function setSort(p, by) {
  const hadComments = needsComments(p);
  p.sort = { by, desc: p.sort.by === by ? !p.sort.desc : false };
  rebuild(p, currentName(p));
  if (!hadComments && needsComments(p)) refreshComments(p); // sorts again once they are read
  saveSettings();
}

function setMask(p, mask) {
  p.mask = mask.trim() || "*.*";
  p.onlySelected = false;
  p.hideSame = null;
  rebuild(p, currentName(p));
  saveSettings();
}

async function customFilter(p) {
  const mask = await ask({
    title: "Show files",
    message: "Show only files matching (separate patterns with ;):",
    input: p.mask,
    buttons: [{ label: "Show", kind: "primary" }, { label: "Cancel", value: null }],
  });
  if (mask == null) return;
  if (!["", "*", "*.*", PROGRAMS].includes(mask.trim())) settings.customMask = mask.trim();
  setMask(p, mask);
}

function toggleOnlySelected(p) {
  if (!p.onlySelected && !p.marked.size) return flash(p, "Mark some files first");
  p.onlySelected = !p.onlySelected;
  rebuild(p, currentName(p));
}

function currentName(p) {
  const it = p.items[p.cursor];
  return it ? (it.up ? ".." : fullName(it)) : null;
}

// ---------- Marking ----------

const isMarked = (p, it) => !it.up && p.marked.has(fullName(it));

function setMark(p, it, on) {
  if (it.up) return;
  if (on) p.marked.add(fullName(it));
  else p.marked.delete(fullName(it));
}

function toggleMark(p, i) {
  const it = p.items[i];
  if (!it || it.up) return;
  setMark(p, it, !isMarked(p, it));
  updateRow(p, i);
  updateStatus(p);
}

function markRange(p, from, to) {
  const [a, b] = from < to ? [from, to] : [to, from];
  for (let i = a; i <= b; i++) setMark(p, p.items[i], true);
  render(p);
}

function markWhere(p, test, on) {
  for (const it of p.items) if (!it.up && test(it)) setMark(p, it, on);
  render(p);
}

/** Space: mark or unmark; for a folder, also calculate its size. */
async function spaceMark(p) {
  const i = p.cursor;
  const it = p.items[i];
  if (!it || it.up) return;
  toggleMark(p, i);
  if (it.isDir && !noDisk(p) && isMarked(p, it) && !p.sizes.has(fullName(it))) {
    flash(p, `Calculating size of ${it.name}…`);
    try {
      const size = await call("dir_size", { paths: [joinPath(p.path, fullName(it))] });
      p.sizes.set(fullName(it), size.bytes);
      const at = p.items.indexOf(it);
      if (at !== -1) updateRow(p, at);
      p.flashing = false;
      updateStatus(p);
    } catch (err) {
      flash(p, errText(err), true);
    }
  }
}

/** The mask last used with Num + / Num -, offered again next time. */
let lastGroupMask = "*.*";

/** Num + / Num -: mark or unmark by mask, e.g. "*.pdf", "*.jpg;*.png", "*.* | *.bak". */
async function selectGroup(p, on) {
  const mask = await ask({
    title: on ? "Select group" : "Unselect group",
    message: `${on ? "Select" : "Unselect"} files matching:\n`
      + "Separate masks with ; and put masks to leave out after |, e.g. *.* | *.bak",
    input: lastGroupMask,
    buttons: [{ label: on ? "Select" : "Unselect", kind: "primary" }, { label: "Cancel", value: null }],
  });
  if (mask == null) return;
  lastGroupMask = mask.trim() || "*.*";
  const re = maskRegex(lastGroupMask);
  const withDirs = settings.operation.numPlusDirs; // Options > Operation: files only, or folders too
  const before = p.marked.size;
  markWhere(p, (it) => (withDirs || !it.isDir) && re.test(fullName(it)), on);
  if (p.marked.size === before) flash(p, `Nothing to ${on ? "select" : "unselect"} for ${lastGroupMask}`);
}

const selectAll = (p) => markWhere(p, () => true, true);
const unselectAll = (p) => markWhere(p, () => true, false);

function invertSelection(p) {
  for (const it of p.items) if (!it.up) setMark(p, it, !isMarked(p, it));
  render(p);
}

function selectSameExt(p) {
  const it = p.items[p.cursor];
  if (!it || it.up || it.isDir) return flash(p, "Put the cursor on a file first");
  const ext = it.ext.toLowerCase();
  markWhere(p, (x) => !x.isDir && x.ext.toLowerCase() === ext, true);
}

function saveSelection(p) {
  savedSelection = [...p.marked];
  flash(p, `Saved ${savedSelection.length} marked name(s)`);
}

function restoreSelection(p) {
  if (!savedSelection) return flash(p, "No saved selection yet");
  const names = new Set(savedSelection);
  markWhere(p, (it) => names.has(fullName(it)), true);
}

/** Marked items, or the item under the cursor when nothing is marked. */
function targets(p) {
  if (!p.feed && isPlace(p.path)) return []; // drives and computers are only opened
  const marked = p.items.filter((it) => isMarked(p, it));
  if (marked.length) return marked;
  const it = p.items[p.cursor];
  return it && !it.up ? [it] : [];
}

async function copyNames(p, withPath, details) {
  const items = targets(p);
  if (!items.length) return flash(p, "Nothing selected");
  const lines = items.map((it) => {
    const name = withPath ? itemFullPath(p, it) : fullName(it);
    if (!details) return name;
    const date = formatDate(it.modified);
    return [name, it.isDir ? "<DIR>" : it.size, date].join("\t");
  });
  try {
    await navigator.clipboard.writeText(lines.join("\r\n"));
    flash(p, `Copied ${lines.length} name(s) to the clipboard`);
  } catch (err) {
    flash(p, `Couldn't use the clipboard: ${errText(err)}`, true);
  }
}

/** Marks files that are missing or newer on the other side, in both panels. */
function compareDirs() {
  compareDirsWith(false);
}

/** Mark > Mark Newer, Hide Same Files: Compare Directories, and files equal on both sides (size, time) hidden. */
function markNewerHideSame() {
  compareDirsWith(true);
}

/** Shift+F2: marks the files missing or newer on the other side, in both panels. */
function compareDirsWith(hideSame) {
  const { left, right } = panels;
  for (const p of [left, right]) {
    if (p.hideSame) {
      p.hideSame = null; // compare everything again, hidden files too
      rebuild(p, currentName(p), p.cursor);
    }
  }
  const filesOf = (p) => new Map(p.items.filter((it) => !it.isDir).map((it) => [fullName(it).toLowerCase(), it]));
  const fl = filesOf(left);
  const fr = filesOf(right);
  // 2 s tolerance: FAT drives store times with 2-second precision.
  const newer = (a, b) => (a.modified ?? 0) > (b.modified ?? 0) + 2000;
  const same = (a, b) => a.size === b.size && !newer(a, b) && !newer(b, a);
  const markNewer = (p, mine, theirs) => {
    p.marked.clear();
    const hidden = new Set();
    for (const [key, it] of mine) {
      const o = theirs.get(key);
      if (!o || newer(it, o)) p.marked.add(fullName(it));
      else if (hideSame && same(it, o)) hidden.add(key);
    }
    if (hideSame) {
      p.hideSame = hidden;
      rebuild(p, currentName(p), Math.min(p.cursor, p.items.length - 1));
    } else {
      render(p);
    }
    flash(p, `${p.marked.size} file(s) missing or newer on the other side${hideSame ? `, ${hidden.size} identical hidden` : ""}`);
  };
  markNewer(left, fl, fr);
  markNewer(right, fr, fl);
}

/** Mark > Save Selection to File: the marked names, one per line. */
let selectionFile = "";
async function saveSelectionToFile(p) {
  const names = p.items.filter((it) => isMarked(p, it)).map(fullName);
  if (!names.length) return flash(p, "Mark some files first");
  const typed = (await ask({
    title: "Save selection to file",
    message: `Save the ${names.length === 1 ? "marked name" : `${numFmt.format(names.length)} marked names`} to the file:`,
    input: selectionFile || joinPath(realDir(p), "selection.txt"),
    buttons: [{ label: "Save", kind: "primary" }, { label: "Cancel", value: null }],
  }))?.trim();
  if (!typed) return;
  const path = resolvePath(realDir(p), typed.replace(/^"(.*)"$/, "$1"));
  if (DEMO) return flash(p, "Saving to a file needs the desktop app");
  if ((await call("path_kind", { path }).catch(() => "missing")) !== "missing") {
    const replace = await ask({
      title: "Save selection to file",
      message: `${path} already exists. Replace it?`,
      buttons: [{ label: "Replace", value: true, kind: "danger" }, { label: "Cancel", value: null }],
    });
    if (!replace) return;
  }
  try {
    await call("save_name_list", { path, names });
    selectionFile = path;
    await refreshAll();
    flash(p, `Saved ${numFmt.format(names.length)} name(s) to ${baseName(path)}`);
  } catch (err) {
    flash(p, `Couldn't save the selection: ${errText(err)}`, true);
  }
}

/** Mark > Load Selection from File: marks the items whose names are in the file (with or without a path). */
async function loadSelectionFromFile(p) {
  const typed = (await ask({
    title: "Load selection from file",
    message: "Mark the items named in the file (one name per line):",
    input: selectionFile || joinPath(realDir(p), "selection.txt"),
    buttons: [{ label: "Load", kind: "primary" }, { label: "Cancel", value: null }],
  }))?.trim();
  if (!typed) return;
  const path = resolvePath(realDir(p), typed.replace(/^"(.*)"$/, "$1"));
  if (DEMO) return flash(p, "Loading from a file needs the desktop app");
  let names;
  try {
    names = await call("load_name_list", { path });
  } catch (err) {
    return flash(p, `Couldn't read the selection: ${errText(err)}`, true);
  }
  selectionFile = path;
  // A line may be a name, a name below this folder (search results) or a full path.
  const exact = new Set(names.map((n) => n.toLowerCase()));
  const bare = new Set(names.map((n) => baseName(n).toLowerCase()));
  let found = 0;
  markWhere(p, (it) => {
    const name = fullName(it).toLowerCase();
    const hit = exact.has(name) || bare.has(baseName(name));
    if (hit) found++;
    return hit;
  }, true);
  flash(p, `Marked ${numFmt.format(found)} item(s) from ${baseName(path)} (${numFmt.format(names.length)} name(s) in the file)`);
}

// ---------- Command line ----------

function updatePrompt() {
  if (!cmd.prompt || !panels[activeSide]) return;
  const path = active().path;
  const text = path ? `${shownPath(path)}>` : "";
  cmd.prompt.textContent = text ? `‎${text}‎` : ""; // see .prompt in styles.css
  cmd.prompt.title = text;
}

/** Types text into the command line at the caret (at the end if it didn't have focus). */
function typeIntoCmd(text) {
  const input = cmd.input;
  if (document.activeElement !== input) {
    input.focus({ preventScroll: true });
    input.setSelectionRange(input.value.length, input.value.length);
  }
  input.setRangeText(text, input.selectionStart, input.selectionEnd, "end");
}

/** Ctrl+Enter / Ctrl+Shift+Enter: the cursor item's name or full path into the command line. */
function nameToCmd(p, withPath) {
  const it = p.items[p.cursor];
  if (!it || it.up) return;
  let text = withPath ? itemFullPath(p, it) : fullName(it);
  if (/\s/.test(text)) text = `"${text}"`;
  const before = cmd.input.value;
  typeIntoCmd((before && !before.endsWith(" ") ? " " : "") + text + " ");
}

function clearCmd() {
  cmd.input.value = "";
  focusList();
}

/** Enter in the command line: `cd …` and drive letters change the active panel, the rest runs in its folder. */
async function runCommandLine(keepOpen) {
  const p = active();
  const line = cmd.input.value.trim();
  if (!line) return openItem(p, p.cursor);
  rememberCommand(line);
  clearCmd();
  const cd = /^cd(?:\s+|(?=[\\/.]))(.*)$/i.exec(line) ?? (/^cd$/i.test(line) ? [line, ""] : null);
  if (cd) {
    const arg = cd[1].trim().replace(/^\/d\s+/i, "").replace(/^"(.*)"$/, "$1");
    return arg ? load(p, resolvePath(p.path, arg)) : flash(p, p.path);
  }
  if (/^[a-z]:$/i.test(line)) return load(p, `${line.toUpperCase()}\\`);
  try {
    const msg = await call("run_command", { cwd: realDir(p), line, keepOpen });
    flash(p, msg || `Started: ${line}`);
  } catch (err) {
    flash(p, errText(err), true);
  }
}

/** Resolves a `cd` argument against the panel's folder: absolute, \root-relative or relative, with . and .. folded. */
function resolvePath(base, arg) {
  return resolveTyped(base, arg, rootOf); // paths.js: Windows and Unix paths
}

function rememberCommand(line) {
  settings.cmdHistory = [line, ...settings.cmdHistory.filter((l) => l !== line)].slice(0, 30);
  saveSettings();
  fillCmdHistory();
}

function fillCmdHistory() {
  cmd.list.replaceChildren(...settings.cmdHistory.map((l) => new Option(l)));
}

// ---------- Quick search by letters, without a box (Options > Quick Search) ----------
// Letters typed in a panel move the cursor to the first name that matches them, as in Windows
// Explorer: no box covers the list, the status line shows the letters, and a short pause (or
// Enter, an arrow key, another folder) starts over. The same letter again goes to the next name
// starting with it. Space and Backspace edit the letters while they're shown.

let ahead = null; // { p, text, timer }
const AHEAD_PAUSE_MS = 1000;

function typeAhead(p, ch) {
  if (ahead && ahead.p !== p) endTypeAhead();
  const before = ahead?.text ?? "";
  let text = before + ch;
  const lower = (t) => t.toLowerCase();
  const matches = (t) => p.items.flatMap((it, i) => {
    const name = lower(fullName(it));
    return !it.up && (settings.quickSearch.prefix ? name.startsWith(lower(t)) : name.includes(lower(t))) ? [i] : [];
  });
  let hits = matches(text);
  let cycle = false;
  if (!hits.length && [...text].every((c) => lower(c) === lower(ch))) {
    // "d", "d", "d": each press goes to the next name starting with d.
    hits = matches(ch);
    cycle = true;
  }
  if (!hits.length) {
    text = before; // as in the original, a letter that matches nothing isn't taken
  } else if (cycle) {
    setCursor(p, hits.find((i) => i > p.cursor) ?? hits[0]);
  } else if (!hits.includes(p.cursor)) {
    setCursor(p, hits[0]);
  }
  if (!text) return endTypeAhead();
  clearTimeout(ahead?.timer);
  clearTimeout(p.flashTimer);
  p.flashing = true;
  showStatus(p, `Search: ${text}${hits.length ? "" : `   (nothing starts with "${before + ch}")`}`);
  ahead = { p, text, timer: setTimeout(endTypeAhead, AHEAD_PAUSE_MS) };
}

function endTypeAhead() {
  if (!ahead) return;
  const { p, timer } = ahead;
  clearTimeout(timer);
  ahead = null;
  p.flashing = false;
  showStatus(p, p.summary);
}

/** Ctrl+E: into the command line (letters go to the panel in the "letters, no box" mode). */
function focusCmd() {
  if (!settings.layout.cmdline) return flash(active(), "The command line is switched off (Options > Layout)", true);
  cmd.input.focus();
  cmd.input.setSelectionRange(cmd.input.value.length, cmd.input.value.length);
}

// ---------- Quick search (Ctrl+Alt+letters) ----------

function openQuickSearch(p, first) {
  closeQuickSearch(false);
  const input = el("input", { type: "text", spellcheck: false, autocomplete: "off", className: "qs-input" });
  const box = el("div", { className: "quicksearch" }, el("span", { textContent: "Search:" }), input);
  p.root.append(box);
  quick = { p, box, input, last: "" };
  input.addEventListener("keydown", onQuickKey);
  input.addEventListener("input", () => quickMatch(0, true));
  input.addEventListener("blur", () => setTimeout(() => {
    if (quick?.input === input && document.activeElement !== input) closeQuickSearch(false);
  }));
  input.focus();
  input.value = first;
  quickMatch(0, true);
}

function closeQuickSearch(refocus) {
  if (!quick) return;
  quick.box.remove();
  quick = null;
  if (refocus) focusList();
}

/**
 * Puts the cursor on a name starting with the typed text: the current item if it still
 * matches (dir 0), else the next (1) or previous (-1) match. As in the original, a typed
 * character that matches nothing is not accepted.
 */
function quickMatch(dir, typed = false) {
  const { p, input } = quick;
  const text = input.value.toLowerCase();
  if (!text) {
    quick.last = "";
    return;
  }
  const hits = [];
  p.items.forEach((it, i) => {
    // Options > Quick Search: the beginning must match, or the text may appear anywhere.
    const name = fullName(it).toLowerCase();
    if (!it.up && (settings.quickSearch.prefix ? name.startsWith(text) : name.includes(text))) hits.push(i);
  });
  if (!hits.length) {
    if (typed) {
      input.value = quick.last;
      input.setSelectionRange(input.value.length, input.value.length);
    }
    return;
  }
  quick.last = input.value;
  let target = hits[0];
  if (dir === 0) {
    if (hits.includes(p.cursor)) target = p.cursor;
  } else if (dir > 0) {
    target = hits.find((i) => i > p.cursor) ?? hits[0];
  } else {
    target = [...hits].reverse().find((i) => i < p.cursor) ?? hits[hits.length - 1];
  }
  setCursor(p, target);
}

function onQuickKey(e) {
  const { p } = quick;
  const plain = !e.ctrlKey && !e.altKey && !e.metaKey;
  const special = {
    Escape: () => closeQuickSearch(true),
    ArrowDown: () => quickMatch(1),
    ArrowUp: () => quickMatch(-1),
    Enter: () => {
      closeQuickSearch(true);
      openItem(p, p.cursor);
    },
  };
  if (plain && special[e.key]) {
    e.preventDefault();
    e.stopPropagation();
    special[e.key]();
    return;
  }
  // Letters typed with Ctrl+Alt (or Alt, in the Alt+letters mode) still held keep searching.
  if (e.altKey && !e.metaKey && /^[a-z0-9]$/i.test(e.key)) {
    e.preventDefault();
    e.stopPropagation();
    e.target.setRangeText(e.key, e.target.selectionStart, e.target.selectionEnd, "end");
    quickMatch(0, true);
    return;
  }
  const editing = isTypedChar(e) || e.key === "Dead"
    || (plain && ["Backspace", "Delete", "ArrowLeft", "ArrowRight", "Home", "End"].includes(e.key));
  if (editing) {
    e.stopPropagation(); // ordinary typing in the box
    return;
  }
  // Anything else (Tab, F-keys, PgUp…) closes the search and then works as usual.
  closeQuickSearch(true);
}

// ---------- Other panel, drives, hidden files ----------

/** Ctrl+Left / Ctrl+Right: the folder under the cursor (or this folder, on a file) in that panel. */
function openInPanel(p, side) {
  const it = p.items[p.cursor];
  let target = p.path;
  if (it?.up) target = p.parent ?? p.path;
  else if (it?.isDir) target = itemFullPath(p, it);
  load(panels[side], target);
}

/** Alt+F1 / Alt+F2: opens that panel's drive list. */
function openDrivePicker(side) {
  const sel = panels[side].driveSel;
  sel.focus();
  try {
    sel.showPicker();
  } catch {
    // Without showPicker the focused list still opens with Alt+Down or Space.
  }
}

/** Shift+Home/End/PgUp/PgDn: marks from the cursor to the new position. */
function markTo(p, to) {
  to = Math.min(Math.max(to, 0), p.items.length - 1);
  markRange(p, p.cursor, to);
  setCursor(p, to);
}

function toggleHidden() {
  settings.showHidden = !settings.showHidden;
  saveSettings();
  for (const p of Object.values(panels)) rebuild(p, currentName(p), p.cursor);
  syncButtons();
  recheckSpaceMap();
  flash(active(), settings.showHidden ? "Showing hidden and system files" : "Hiding hidden and system files");
}

// ---------- Drive row, watching, history, hotlist ----------

/** Watches the panel's folder, unless Options > Refresh leaves its drive out. */
const watchFolder = (p) => call("watch_dir", { side: p.side, path: offDisk(p.path) || onDrive(p.path, settings.refresh.skipWatch) ? "" : p.path }).catch(() => {});

/** After every successful listing: watch the folder, remember it per drive, update the drive row. */
function afterLoad(p, moved) {
  if (moved) {
    if (!DEMO && !p.arc && settings.refresh.watch) watchFolder(p);
    if (settings.history.frequent && !noDisk(p)) visit(settings.frequent.list, p.path, Date.now());
    if (!p.arc) p.lastDir[rootOf(p.path).toUpperCase()] = p.path;
    stashTab(p);
    renderTabs(p);
    saveSettings();
  }
  updateDriveInfo(p);
  separateTrees.follow(p);
}

/** The real folder behind a panel: the folder holding the zip when it shows an archive. */
const realDir = (p) => (p.arc ? parentDir(p.arc.file) : offDisk(p.path) ? lastRealDir(p) : p.path);
/** Computer, Net (places.js) and folders on an FTP server aren't on a disk here. */
const offDisk = (path) => isPlace(path) || isFtp(path);
/** Whether panel `p` shows something other than a folder on disk (or a result list). */
const noDisk = (p) => !!p.arc || (!p.feed && offDisk(p.path));
/** The last folder on disk that `p` showed, else the first drive. */
const lastRealDir = (p) => p.back.findLast((path) => !offDisk(path)) ?? drives[0]?.root ?? (PLATFORM === "windows" ? "C:\\" : "/");
/** Where files from `p` go by default: the folder of the other panel, if it shows one. */
const destDirOf = (p, o) => (o.feed || noDisk(o) ? realDir(p) : o.path);

/** `[label]  free k of total k free`, as in the original's drive row. */
async function updateDriveInfo(p) {
  const token = ++p.spaceToken;
  if (offDisk(p.path)) {
    p.driveInfoEl.textContent = p.driveInfoEl.title = isFtp(p.path) ? (ftpParts(p.path).name.startsWith("@") ? "Plugin" : protocolOf(ftpParts(p.path).name).toUpperCase()) : "";
    return;
  }
  try {
    const s = await call("drive_space", { path: realDir(p) });
    if (token !== p.spaceToken) return;
    const k = (n) => numFmt.format(Math.floor(n / 1024));
    // The label keeps its own case, as the original shows it (`[Windows-SSD]`).
    p.driveInfoEl.textContent = `[${s.label || "_none_"}]  ${k(s.free)} k of ${k(s.total)} k free`;
    p.driveInfoEl.title = `${s.root}: ${fmtBytes(s.free)} free of ${fmtBytes(s.total)}`;
  } catch {
    if (token === p.spaceToken) p.driveInfoEl.textContent = "";
  }
}

/** Drive picker: back to the last folder used on that drive (root if it's gone), or a place like Desktop. */
async function changeDrive(p, value) {
  if (value.startsWith("special:")) {
    try {
      await load(p, await call("special_dir", { name: value.slice(8) }));
    } catch (err) {
      flash(p, errText(err), true);
    }
    return syncDrive(p);
  }
  const last = settings.operation.driveRoot ? null : p.lastDir[value.toUpperCase()];
  if (!(last && (await load(p, last)))) await load(p, value);
  syncDrive(p);
}

async function refreshDrives() {
  try {
    drives = await call("list_drives");
    fillDrives();
  } catch {
    // Keep the current list.
  }
}

const folderName = (path) => isPlace(path) ? placeTitle(path) : isFtp(path) && ftpParts(path).dir === "/" ? ftpParts(path).name : path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || path;

/** ▾ button / Alt+Down: folders this panel visited, newest first. */
function showHistory(p) {
  activate(p.side);
  const seen = new Set([p.path.toLowerCase()]);
  const items = [];
  for (const path of [...p.back].reverse()) {
    if (seen.has(path.toLowerCase())) continue;
    seen.add(path.toLowerCase());
    items.push({ label: path, run: () => load(p, path) });
  }
  const frequent = settings.history.frequent && mostUsed(settings.frequent.list, 1, Date.now()).length > 0;
  if (!items.length && !frequent) return flash(p, "No folder history yet");
  const shown = items.slice(0, 20);
  // (after this list has closed, so the next one can open)
  if (frequent) shown.push("-", { label: "Frequently used folders…", run: () => setTimeout(() => showFrequent(p)) });
  showPopup(p.histBtn, shown[0] === "-" ? shown.slice(1) : shown);
}

/** The folders used most (Options > History), best first. */
function showFrequent(p) {
  activate(p.side);
  if (!settings.history.frequent) return flash(p, "Switched off (Configuration > Options > History)");
  const paths = mostUsed(settings.frequent.list, settings.history.frequentSize, Date.now()).filter((path) => !samePath(path, p.path));
  if (!paths.length) return flash(p, "No frequently used folders yet");
  showPopup(p.histBtn, paths.map((path) => ({ label: path, run: () => load(p, path) })));
}

/**
 * `*` button / Ctrl+D: the favourite folders in their submenus, then add or remove the current
 * one, and Configure… for the rest. The access keys: + (add), - (remove), * (configure), and
 * the letter after & in an entry's title.
 */
function showHotlist(p) {
  activate(p.side);
  const go = (e) => {
    if (e.target) load(panels[p.side === "left" ? "right" : "left"], e.target);
    load(p, e.path);
  };
  const items = hotlistMenu(settings.hotlist, (e) => (e.path
    ? { label: hotlistTitle(e, folderName), detail: e.target ? `${e.path}  |  ${e.target}` : e.path, mark: samePath(e.path, p.path) ? "✓" : "", mnemonic: parseTitle(e.title).mnemonic, run: () => go(e) }
    : { label: hotlistTitle(e), mnemonic: parseTitle(e.title).mnemonic }));
  const set = (list, note) => { settings.hotlist = list; saveSettings(); flash(p, note); };
  if (items.length) items.push("-");
  items.push(inHotlist(settings.hotlist, p.path)
    ? { label: "Remove current folder", detail: p.path, mark: "−", mnemonic: "-", run: () => set(hotlistWithout(settings.hotlist, p.path), "Removed from the hotlist") }
    : { label: "Add current folder", detail: p.path, mark: "+", mnemonic: "+", run: () => set(hotlistWith(settings.hotlist, p.path), "Added to the hotlist") },
  { label: "Configure…", mark: "*", mnemonic: "*", run: () => configureHotlist(p) });
  showPopup(p.hotBtn, items);
}

/** The hotlist's Configure…: titles, submenus, separators, the order, a folder for the other panel. */
async function configureHotlist(p = active()) {
  const list = await hotlistDialog({ list: settings.hotlist, current: p.path, nameOf: folderName, pickFolder });
  if (!list) return;
  settings.hotlist = list;
  saveSettings();
}

// ---------- Folder tabs ----------

/** Saves the panel's current folder, sort, filter, history and cursor into its current tab. */
function stashTab(p) {
  if (!p.path) return;
  p.tabs[p.tabIndex] = { path: p.path, sort: p.sort, mask: p.mask, back: p.back, fwd: p.fwd, cursor: currentName(p), ...lockOf(p.tabs[p.tabIndex]) };
}

/** Tab strip: hidden while a panel has one tab, as in the original's default. */
function renderTabs(p) {
  // Options > Folder Tabs: header even with one tab; Layout: folder tabs off hides it.
  p.tabsEl.hidden = !settings.layout.folderTabs || p.tabs.length < (settings.tabs.alwaysShow ? 1 : 2);
  if (p.tabsEl.hidden) return p.tabsEl.replaceChildren();
  p.tabsEl.replaceChildren(...p.tabs.map((t, i) => {
    const b = el("button", {
      raw: true, // a folder's name
      type: "button",
      className: "tab" + (i === p.tabIndex ? " current" : ""),
      textContent: tabTitle(folderName(t.path), t, settings.tabs),
      title: `${t.path}\n${t.locked ? "Locked. " : "Double-click or middle-click closes the tab. "}Right-click for more`,
    });
    b.setAttribute("role", "tab");
    b.setAttribute("aria-selected", String(i === p.tabIndex));
    b.addEventListener("click", () => switchTab(p, i));
    b.addEventListener("dblclick", () => settings.tabs.dblClickClose && closeTab(p, i));
    b.addEventListener("auxclick", (e) => e.button === 1 && closeTab(p, i));
    b.addEventListener("contextmenu", () => tabMenu(p, i, b));
    return b;
  }));
}

/** Right-click on a tab. */
function tabMenu(p, i, anchor) {
  const t = p.tabs[i];
  const others = p.tabs.some((x, k) => k !== i && !x.locked);
  showPopup(anchor, [
    { label: "New tab", run: () => newTab(p, t.path) },
    { label: "Close this tab", disabled: p.tabs.length < 2 || !!t.locked, run: () => closeTab(p, i) },
    { label: "Close all other tabs", detail: others ? "locked ones stay" : "", disabled: !others, run: () => closeOtherTabs(p, i) },
    "-",
    { label: t.locked === "yes" ? "Unlock this tab" : "Lock this tab", run: () => lockTab(p, i, "yes") },
    { label: t.locked === "dirs" ? "Unlock this tab (folder changes allowed)" : "Lock this tab, but allow folder changes", run: () => lockTab(p, i, "dirs") },
  ], "left");
}

/** Locks a tab on the folder it shows, or unlocks it when it has that lock already. */
function lockTab(p, i, kind) {
  if (!settings.layout.folderTabs) return flash(p, "Folder tabs are switched off (Configuration > Options > Layout)");
  stashTab(p);
  const { locked, root, ...tab } = p.tabs[i];
  p.tabs[i] = locked === kind ? tab : { ...tab, locked: kind, root: tab.path };
  renderTabs(p);
  saveSettings();
  flash(p, locked === kind ? "Tab unlocked" : kind === "yes" ? "Tab locked: other folders open in a new tab" : "Tab locked: choosing it again comes back to this folder");
}

function closeOtherTabs(p, i) {
  stashTab(p);
  const [keep, current] = [p.tabs[i], p.tabs[p.tabIndex]];
  p.tabs = p.tabs.filter((t) => t === keep || t.locked);
  if (p.tabs.includes(current)) {
    p.tabIndex = p.tabs.indexOf(current);
    renderTabs(p);
  } else {
    switchTab(p, p.tabs.indexOf(keep), false);
  }
  saveSettings();
}

/** A folder is opening in a locked tab: that tab stays as it is, a new one next to it goes on. */
function openBesideLocked(p) {
  stashTab(p);
  const at = settings.tabs.nearCurrent ? p.tabIndex + 1 : p.tabs.length;
  p.tabs.splice(at, 0, { path: p.path, sort: { ...p.sort }, mask: p.mask, back: [], fwd: [], cursor: null });
  p.tabIndex = at;
  p.sort = { ...p.sort };
  p.back = [...p.back];
  p.fwd = [...p.fwd];
}

/** Ctrl+T: a new tab next to the current one, on the same folder, and switch to it. */
function newTab(p, path = p.path, foreground = true) {
  if (!settings.layout.folderTabs) return flash(p, "Folder tabs are switched off (Configuration > Options > Layout)");
  stashTab(p);
  const tab = { path, sort: { ...p.sort }, mask: p.mask, back: [], fwd: [], cursor: null };
  // Options > Folder Tabs: next to the current tab, or at the end.
  const at = settings.tabs.nearCurrent ? p.tabIndex + 1 : p.tabs.length;
  p.tabs.splice(at, 0, tab);
  if (foreground) {
    switchTab(p, at, false);
  } else {
    renderTabs(p);
    flash(p, `Opened ${folderName(path)} in a new tab`);
  }
  saveSettings();
}

/** Ctrl+Up: the folder under the cursor in a new background tab. */
function openInNewTab(p) {
  const it = p.items[p.cursor];
  if (!it || it.up || !(it.isDir || isArchiveName(fullName(it)))) return flash(p, "Put the cursor on a folder first");
  newTab(p, itemFullPath(p, it), settings.tabs.ctrlUpForeground);
}

function switchTab(p, i, stash = true) {
  if (i < 0 || i >= p.tabs.length) return;
  activate(p.side);
  if (stash && i === p.tabIndex) {
    const back = pathOnChoose(p.tabs[i], settings.tabs);
    if (p.tabs[i].locked === "dirs" && !sameFolder(back, p.path)) load(p, back);
    return;
  }
  if (stash) stashTab(p);
  p.tabIndex = i;
  const t = p.tabs[i];
  p.sort = { ...t.sort };
  p.mask = t.mask;
  p.back = [...t.back];
  p.fwd = [...(t.fwd ?? [])];
  p.path = ""; // forces a fresh listing even when two tabs show the same folder
  load(p, stash ? pathOnChoose(t, settings.tabs) : t.path, { select: t.cursor, history: false });
  renderTabs(p);
}

/** Ctrl+W / double-click: closes a tab (never the last one). */
function closeTab(p, i = p.tabIndex) {
  if (p.tabs.length < 2) return flash(p, "This is the panel's only tab");
  if (p.tabs[i]?.locked) return flash(p, "This tab is locked: right-click it to unlock it first");
  stashTab(p);
  p.tabs.splice(i, 1);
  if (i < p.tabIndex) {
    p.tabIndex--;
    renderTabs(p);
  } else if (i === p.tabIndex) {
    switchTab(p, Math.min(i, p.tabs.length - 1), false);
  } else {
    renderTabs(p);
  }
  saveSettings();
}

const nextTab = (p, dir) => p.tabs.length > 1 && switchTab(p, (p.tabIndex + dir + p.tabs.length) % p.tabs.length);

// ---------- Path header: edit, copy or paste the folder path ----------

/**
 * Turns the path header into a text field holding the panel's folder, all selected, so Ctrl+C
 * copies it and typing or Ctrl+V replaces it. Enter goes there (a file: its folder with the
 * cursor on it; `C:\x\*.txt`: the folder with that filter); Esc or clicking elsewhere puts the
 * header back and the keys back on the file list. Click on the current folder, the mask or the
 * empty space of the header; Ctrl+L, Shift+F6 on [..], or Ctrl+Shift+D.
 */
function editPath(p) {
  if (p.pathInput) return p.pathInput.focus();
  if (!settings.layout.path) return;
  activate(p.side, false);
  const before = p.feed ? p.feed.root : p.path;
  const input = el("input", { type: "text", className: "path-edit", value: before, spellcheck: false, autocomplete: "off" });
  input.setAttribute("aria-label", `${p.side === "left" ? "Left" : "Right"} panel folder`);
  p.pathEl.hidden = true;
  p.pathEl.after(input);
  p.pathInput = input;
  input.focus();
  input.select();
  let done = false;
  const finish = (go) => {
    if (done) return;
    done = true;
    const typed = input.value.trim();
    p.pathInput = null;
    p.pathEl.hidden = false;
    if (p.side === activeSide) focusPanel(p);
    input.remove();
    if (go && typed) goToTyped(p, typed, before);
  };
  input.addEventListener("keydown", (e) => {
    e.stopPropagation(); // typing here never reaches the panels or the command line
    if (e.key === "Enter") {
      e.preventDefault();
      finish(true);
    } else if (e.key === "Escape" || e.key === "Tab") {
      e.preventDefault();
      finish(false);
    }
  });
  input.addEventListener("blur", () => finish(false));
}

/** Goes where a path typed into the path header points (relative paths start at `base`). */
async function goToTyped(p, text, base) {
  const target = resolvePath(base, text.replace(/^"(.*)"$/, "$1"));
  const name = lastName(target);
  if (/[*?]/.test(name)) {
    if (await load(p, parentDir(target))) setMask(p, name);
    return;
  }
  if (samePath(target, base) && !p.feed) return refresh(p);
  const kind = await call("path_kind", { path: target }).catch(() => "missing");
  // Not there: say so in the status line and stay where we are (paths inside an archive aren't on disk).
  if (kind === "missing" && !splitArchivePath(target)) return flash(p, `Path not found: ${target}`, true);
  if (kind === "file" && !(settings.packer.archivesAsFolders && isArchiveName(target))) {
    return load(p, parentDir(target), { select: name });
  }
  load(p, target);
}

// ---------- Result lists in a panel (Search > Feed to listbox, Branch View) ----------

/**
 * Shows `hits` (search.rs `Hit`s) in panel `p` instead of a folder. Each entry's name holds its
 * path below `root`, so every command that joins the panel path and a name (view, edit, copy,
 * move, delete, pack…) reaches the right file. [..] goes back to the folder `root`.
 */
function feedPanel(p, root, hits, title, branch = false) {
  if (p.view === "tree") setView(p, "full");
  ++p.loadToken; // a listing still on its way must not replace the results
  if (!p.feed && p.path) {
    p.back.push(p.path);
    p.fwd = [];
  }
  p.feed = { root, title, branch };
  p.arc = null;
  winIcons.folderRead(p, false);
  p.path = root;
  p.parent = root;
  p.entries = hits.map(({ rel, ...entry }) => entry);
  p.marked.clear();
  p.sizes.clear();
  p.onlySelected = false;
  p.hideSame = null;
  columnView.reset(p);
  rebuild(p, null, 0);
  refreshComments(p);
  updateDriveInfo(p);
  activate(p.side);
  syncButtons();
  flash(p, `${numFmt.format(hits.length)} item(s)${branch ? " in this folder and its subfolders" : " found"}`);
}

/** Ctrl+R or after an operation: the result list's entries that still exist, reread. */
async function refreshFeed(p, select) {
  const feed = p.feed;
  const paths = p.entries.map((e) => e.path ?? joinPath(feed.root, fullName(e)));
  const fresh = await call("search_restat", { root: feed.root, paths }).catch(() => null);
  if (!fresh || p.feed !== feed) return false;
  p.entries = fresh.map(({ rel, ...entry }) => entry);
  columnView.reset(p);
  const names = new Set(p.entries.map(fullName));
  for (const n of p.marked) if (!names.has(n)) p.marked.delete(n);
  rebuild(p, select ?? currentName(p), p.cursor);
  refreshComments(p);
  return true;
}

let searchSeq = 1000; // ids for searches started here; the Search dialog counts from 1

/** Runs a search to the end and returns every hit (Branch View). */
async function collectSearch(spec) {
  const id = ++searchSeq;
  const hits = [];
  const off = await listen("search-hits", ({ payload }) => {
    if (payload.id === id) hits.push(...payload.hits);
  });
  try {
    const summary = await call("search_start", { id, spec });
    const until = Date.now() + 1500; // the last batch can arrive just after the result
    while (hits.length < summary.found && Date.now() < until) await new Promise((r) => setTimeout(r, 20));
    return { hits, summary };
  } finally {
    off();
  }
}

/** Commands > Branch View (Ctrl+B): every file of this folder and all its subfolders in one list; again to leave it. */
async function branchView(p) {
  if (p.feed?.branch) return load(p, p.feed.root, { history: false });
  if (noDisk(p)) return flash(p, "Branch View works on folders on a disk");
  const root = p.feed ? p.feed.root : p.path;
  const prog = progress(`Branch View: reading ${root}`, () => call("search_cancel").catch(() => {}));
  try {
    const { hits, summary } = await collectSearch({ root, mask: "*", kind: "files" });
    prog.close();
    if (summary.cancelled) return flash(p, "Branch View cancelled");
    feedPanel(p, root, hits, `${joinPath(root, "*.*")}  (Branch View)`, true);
  } catch (err) {
    prog.close();
    flash(p, errText(err), true);
  }
}

// ---------- Files > Associate With, Internal Associations (associations.js) ----------

const pickProgram = () => call("pick_file", { title: "Choose a program", programs: true }).catch((err) => (flash(active(), errText(err), true), null));
const cursorExt = (p) => {
  const it = p.items[p.cursor];
  return it && !it.up && !it.isDir ? it.ext.toLowerCase() : "";
};

async function associateWith() {
  const p = active();
  const done = await associateDialog({ call, ext: cursorExt(p), pick: pickProgram, errText });
  if (done) flash(p, `.${done.ext.replace(/^\.+/, "")} files open with ${done.name ?? done.program ?? "the new program"} now`);
}

async function internalAssociations() {
  const list = await internalAssociationsDialog(settings.associations.list, { pick: pickProgram, ext: cursorExt(active()) });
  if (!list) return;
  settings.associations.list = list;
  saveSettings();
  flash(active(), `${list.length} internal association${list.length === 1 ? "" : "s"} saved`);
}

// ---------- Files > Print (printing.js) ----------

/** The columns of the Full view as texts. */
const plainTable = (p, items) => ({
  columns: [{ title: "Name" }, { title: "Ext" }, { title: "Size", align: "right" }, { title: "Date" }, { title: "Attr" }],
  rows: items.map((it) => [it.isDir ? nameLabel(it) : it.name, it.isDir ? "" : it.ext, sizeLabel(p, it), formatDate(it.modified), attrLabel(it)]),
});

const printing = createPrinting({
  call, ask, flash, active, targets, isMarked, fullName, collectSearch, progress, numFmt, settings,
  itemFullPath: (p, it) => itemFullPath(p, it), // (defined further down)
  errText: (err) => errText(err),
  shownPath: (p) => shownPath(p.path),
  label: (it) => nameLabel(it, true),
  sortItems: (items) => sortItems(items, { by: "name", desc: false, dirsByName: true }),
  tempCopy: (p, it) => tempCopy(p, it),
  plainTable: (items) => plainTable(active(), items),
  /** The panel's own columns for `items`. */
  async itemTable(p, items) {
    const plain = plainTable(p, items);
    if (p.view === "custom" && p.custom) {
      const more = await columnView.texts(p, items);
      return { columns: [...plain.columns.slice(0, 2), ...more.titles], rows: plain.rows.map((r, i) => [r[0], r[1], ...more.rows[i]]) };
    }
    if (p.view === "comments") {
      return { columns: [...plain.columns.slice(0, 2), { title: "Comment" }], rows: plain.rows.map((r, i) => [r[0], r[1], commentOf(p, items[i])]) };
    }
    return plain;
  },
  // The browser demo has no print dialog to show: it shows the sheet instead.
  show: () => (DEMO ? document.body.classList.toggle("print-preview", true) : call("show_print_dialog")),
});
if (DEMO) window.addEventListener("keydown", (e) => e.key === "Escape" && document.body.classList.remove("print-preview"), true);

// ---------- View modes: Full, Brief, Tree (Show menu, button bar) ----------

const otherOf = (p) => panels[p.side === "left" ? "right" : "left"];

/**
 * Ctrl+F2 Full, Ctrl+F1 Brief, Ctrl+F8 Tree (Ctrl+F8 again goes back to Full).
 * "custom" (Custom Columns Mode) takes the name of the column set in `set`.
 */
function setView(p, view, set) {
  if (view === "custom") {
    if (p.view === "custom" && set === p.customName && !p.viewMode) return;
    if (!columnView.choose(p, set)) return flash(p, "No column sets yet: Options > Custom columns makes one");
  } else if (p.view === view && !p.viewMode) {
    if (view !== "tree") return;
    view = "full";
  }
  if (quickView?.side === p.side) closeQuickView();
  if (spaceMap?.side === p.side) closeSpaceMap();
  if (planView?.side === p.side) closePlan("dropped");
  if (p.view === "tree") closeTreeView(p);
  p.view = view;
  p.viewMode = "";
  viewClasses(p);
  if (view === "tree") openTreeView(p);
  render(p); // Brief view lays out its columns there (layoutBrief)
  if (needsComments(p)) refreshComments(p);
  if (p.side === activeSide) focusPanel(p);
  syncButtons();
  saveSettings();
}

function viewClasses(p) {
  const { root, view } = p;
  const mode = p.viewMode && viewModes().find((m) => m.name === p.viewMode);
  const own = (token, value) => (value ? root.style.setProperty(token, value) : root.style.removeProperty(token));
  own("--list-fg", mode?.font);
  own("--list-bg", mode?.background);
  own("--list-bg2", mode?.background);
  root.classList.toggle("brief", view === "brief");
  root.classList.toggle("treeview", view === "tree");
  root.classList.toggle("commentsview", view === "comments");
  root.classList.toggle("customview", view === "custom");
  root.classList.toggle("thumbsview", view === "thumbs");
}

// ---------- Custom View Modes (viewmodes.js): Show menu, Options > View Mode, Auto Switch Mode ----------

const viewModes = () => cleanModes(settings.viewModes.list);

/** Gives panel `p` a mode's view, sort, filter and colours, without drawing. */
function takeMode(p, mode) {
  if (mode.view && !(mode.view === "custom" && !columnView.choose(p, mode.set))) p.view = mode.view;
  if (mode.sort) p.sort = { by: mode.sort, desc: mode.desc };
  if (mode.filter) p.mask = mode.filter;
  p.viewMode = mode.name;
  viewClasses(p);
}

function setViewMode(p, name) {
  const mode = viewModes().find((m) => m.name === name);
  if (!mode) return flash(p, `No view mode "${name}"`);
  if (quickView?.side === p.side) closeQuickView();
  if (spaceMap?.side === p.side) closeSpaceMap();
  if (planView?.side === p.side) closePlan("dropped");
  if (p.view === "tree") setView(p, "full");
  takeMode(p, mode);
  p.onlySelected = false;
  rebuild(p, currentName(p), p.cursor);
  if (needsComments(p)) refreshComments(p);
  if (p.side === activeSide) focusPanel(p);
  syncButtons();
  saveSettings();
}

/** A folder has been read into `p`: the first rule that fits it sets the mode (load draws it). */
function autoSwitchMode(p) {
  if (p.view === "tree") return;
  const modes = viewModes();
  const found = pickMode(cleanRules(settings.autoSwitch.rules), modes, { path: p.path, entries: p.entries, nameOf: fullName });
  const auto = p.autoMode ?? "";
  const step = switchStep(auto, p.viewMode ?? "", found);
  if (step === "apply") {
    if (!auto || (p.viewMode ?? "") !== auto) p.beforeAuto = { view: p.view, set: p.customName, sort: { ...p.sort }, mask: p.mask, viewMode: p.viewMode ?? "" };
    else Object.assign(p, { sort: { ...p.beforeAuto.sort }, mask: p.beforeAuto.mask });
    takeMode(p, modes.find((m) => m.name === found));
  } else if (step === "restore") {
    const { view, set, sort, mask, viewMode } = p.beforeAuto;
    if (view !== "custom" || columnView.choose(p, set)) p.view = view;
    Object.assign(p, { sort, mask, viewMode });
    viewClasses(p);
  }
  p.autoMode = found;
  if (step) {
    syncButtons();
    if (needsComments(p)) setTimeout(() => refreshComments(p));
  }
}

/** The Show menu's submenu and the "viewmodes" command's list. */
const viewModeItems = (p, extra = () => ({})) => [
  ...viewModes().map((m) => ({ label: m.name, run: () => setViewMode(p, m.name), ...extra(m) })),
  "-",
];
function toggleAutoSwitch() {
  settings.autoSwitch.on = !settings.autoSwitch.on;
  flash(active(), `Auto Switch Mode is ${settings.autoSwitch.on ? "on" : "off"}`);
  for (const p of Object.values(panels)) {
    if (!settings.autoSwitch.on || p.feed || !p.path) continue;
    autoSwitchMode(p);
    rebuild(p, currentName(p), p.cursor);
  }
  saveSettings();
}
function pickViewMode(p = active()) {
  showPopup(p.pathEl, [...viewModeItems(p, (m) => ({ detail: p.viewMode === m.name ? "in use" : "" })),
    { label: "Configure Custom View Modes…", run: () => showOptions("viewmode") }]);
}

/** Show > Vertical Arrangement: the panels one above the other, or side by side again. */
function toggleVertical() {
  settings.layout.vertical = !settings.layout.vertical;
  separateTrees.layout();
  saveSettings();
}

/** Shift+F1: a list of the column sets to pick from (also the submenu of the Show menu). */
const columnSetItems = (p, extra = () => ({})) => [
  ...columnView.sets().map((s) => ({ label: s.name, run: () => setView(p, "custom", s.name), ...extra(s) })),
  "-",
  { label: "Configure Custom Columns…", run: () => showOptions("customcols") },
];

function pickColumnSet(p = active()) {
  showPopup(p.pathEl, columnSetItems(p, (s) => ({ detail: p.view === "custom" && p.customName === s.name ? "in use" : "" })));
}

// ---------- Comments (descript.ion): Show > Comments, Files > Edit Comment ----------

/** The comments of folder `dir` as { dir, map } (map by lower-case name); none in archives. */
async function fetchComments(p, dir) {
  try {
    return { dir, map: commentMap(await call("read_comments", { dir })) };
  } catch (err) {
    flash(p, errText(err), true);
    return { dir, map: new Map() };
  }
}

/** Whether panel `p` shows or sorts by comments, so they are read with each listing. */
const needsComments = (p) => p.view === "comments" || p.sort.by === "comment" || (p.view === "custom" && !!p.custom?.comments);

/** Rereads the comments of the folder `p` shows and redraws, keeping the cursor. */
async function refreshComments(p) {
  if (!needsComments(p) || noDisk(p) || !p.path) return;
  const { feed, path: dir } = p;
  const comments = feed ? await fetchFeedComments(p) : await fetchComments(p, dir);
  if (!needsComments(p) || p.feed !== feed || (!feed && !samePath(p.path, dir))) return;
  p.comments = comments;
  if (p.sort.by !== "comment") return render(p);
  p.entries.sortedBy = null;
  rebuild(p, currentName(p), p.cursor);
}

/** The comments of a result list, whose items come from many folders: read after the list shows. */
async function fetchFeedComments(p) {
  const { feed } = p;
  try {
    const dirs = foldersOf(p.entries.map((it) => it.path ?? joinPath(feed.root, fullName(it))));
    return { feed, folders: folderComments(await call("read_comments_of", { dirs })) };
  } catch (err) {
    flash(p, errText(err), true);
    return { feed, folders: new Map() };
  }
}

/** An item's comment, once its folder's comments have been read (needsComments). */
function commentOf(p, it) {
  if (it.up || !p.comments) return "";
  if (p.feed) {
    if (p.comments.feed !== p.feed) return "";
    const [dir, name] = commentKey(it.path ?? joinPath(p.feed.root, fullName(it)));
    return p.comments.folders.get(dir)?.get(name) ?? "";
  }
  if (!p.comments.dir || !samePath(p.comments.dir, p.path)) return "";
  return p.comments.map.get(fullName(it).toLowerCase()) ?? "";
}

/** Files > Edit Comment (Ctrl+Z): the comment of the item under the cursor, kept in its folder's descript.ion. */
async function editComment(p = active()) {
  const it = p.items[p.cursor];
  if (!it || it.up) return flash(p, "Put the cursor on a file or folder first");
  if (readOnly(p, "Comments")) return;
  // Result lists keep the path below their start folder in the name.
  const full = it.path ?? joinPath(p.feed ? p.feed.root : p.path, fullName(it));
  const dir = parentDir(full);
  const name = lastName(full);
  let current = "";
  try {
    current = commentMap(await call("read_comments", { dir })).get(name.toLowerCase()) ?? "";
  } catch (err) {
    return ask({ title: "Couldn't read the comments", message: errText(err) });
  }
  const text = await editCommentDialog({ name, comment: current });
  if (text == null || text.trim() === current.trim()) return;
  try {
    await call("set_item_comment", { dir, name, comment: text });
  } catch (err) {
    return ask({ title: "Couldn't save the comment", message: errText(err) });
  }
  flash(p, text.trim() ? `Comment saved for ${name}` : `Comment removed from ${name}`);
  for (const q of Object.values(panels)) if (q.path && (q.feed || samePath(q.path, dir))) refreshComments(q);
}

/** Brief view column widths: as wide as the column's longest name, within these bounds (CSS px). */
const BRIEF_MIN_W = 140;
const BRIEF_MAX_W = 340;

/**
 * Text widths from per-character advances, measured once per character and font on a canvas.
 * Kerning only ever narrows text, so the sum never cuts a name short (at most a few px wider).
 * 50 000 names take ~30 ms this way; measuring each whole name took ~250 ms.
 */
const glyphs = { font: "", ctx: null, w: new Float32Array(65536) };

function useListFont(listEl) {
  const font = getComputedStyle(listEl).font;
  if (glyphs.font === font) return;
  glyphs.ctx ??= document.createElement("canvas").getContext("2d");
  glyphs.ctx.font = glyphs.font = font;
  glyphs.w.fill(-1);
}

/** Width of `s` in the list font, stopping once it reaches `cap`. */
function textWidth(s, cap) {
  const w = glyphs.w;
  let sum = 0;
  for (let k = 0; k < s.length && sum < cap; k++) {
    const code = s.charCodeAt(k);
    let a = w[code];
    if (a < 0) a = w[code] = glyphs.ctx.measureText(String.fromCharCode(code)).width;
    sum += a;
  }
  return sum;
}

/** Brief view: each name's width (once per render) and the room a row needs around its name. */
function measureBriefNames(p) {
  useListFont(p.listEl);
  const n = p.items.length;
  // Room around the name: padding, icon and gap, read from one row so CSS stays the only source.
  p.briefPad = 8;
  if (n) {
    const probe = makeRow(p, p.items[0], 0);
    probe.style.visibility = "hidden";
    p.vbody.append(probe);
    const name = probe.querySelector(".name");
    p.briefPad = name.offsetLeft + (parseFloat(getComputedStyle(probe).paddingRight) || 0);
    probe.remove();
  }
  const cap = BRIEF_MAX_W - p.briefPad;
  const widths = new Float32Array(n);
  for (let i = 0; i < n; i++) widths[i] = textWidth(nameLabel(p.items[i], true), cap);
  p.briefTextW = widths;
}

/**
 * Brief view: rows per column from the list's height, then each column's left edge (p.colX,
 * with the total width last). Names flow down and then into the next column. Called on render
 * and when the list changes size; redraws only the rows in sight.
 */
function layoutBrief(p) {
  if (p.view !== "brief" || !p.vbody || !p.briefTextW) return;
  const h = rowHeight();
  let changed = false;
  // Twice at most: a sideways scroll bar appearing or going changes the height left for rows.
  for (let pass = 0; pass < 2; pass++) {
    const rows = Math.max(1, Math.floor(p.listEl.clientHeight / h));
    if (rows === p.briefRows && h === p.rowH && p.colX) break;
    changed = true;
    if (inlineRename?.p === p) inlineRename.cancel(); // its row is about to move
    p.briefRows = rows;
    p.rowH = h;
    const n = p.items.length, cols = Math.ceil(n / rows);
    const colX = new Float64Array(cols + 1);
    const cap = BRIEF_MAX_W - p.briefPad;
    for (let c = 0; c < cols; c++) {
      let widest = 0;
      for (let i = c * rows, end = Math.min(n, i + rows); i < end && widest < cap; i++) {
        if (p.briefTextW[i] > widest) widest = p.briefTextW[i];
      }
      colX[c + 1] = colX[c] + Math.min(BRIEF_MAX_W, Math.max(BRIEF_MIN_W, Math.ceil(widest + p.briefPad + 2)));
    }
    p.colX = colX;
    p.vbody.style.width = `${colX[cols]}px`;
    p.vbody.style.height = `${rows * h}px`;
    for (const row of p.rows.values()) row.remove();
    p.rows.clear();
  }
  // New columns: bring the cursor's column into sight. Only wider or narrower: draw what shows.
  if (changed && p.items.length) setCursor(p, p.cursor);
  else drawRows(p);
}

/** Thumbnail View: as many pictures side by side as fit; redraws only when that changes. */
function layoutThumbs(p) {
  if (p.view !== "thumbs" || !p.vbody) return;
  const grid = gridLayout(p.listEl.clientWidth, settings.thumbs, rowHeight());
  if (p.grid && grid.cols === p.grid.cols && grid.h === p.grid.h && grid.w === p.grid.w) return drawRows(p);
  if (inlineRename?.p === p) inlineRename.cancel(); // its cell is about to move
  p.grid = grid;
  p.vbody.style.height = `${gridRows(p.items.length, grid) * grid.h}px`;
  p.vbody.style.setProperty("--thumb-h", `${settings.thumbs.height}px`);
  for (const row of p.rows.values()) row.remove();
  p.rows.clear();
  if (p.items.length) setCursor(p, p.cursor);
}

/**
 * Tree view: the panel shows the folder tree of its drive; the other panel follows the folder
 * under the tree's cursor, and Enter moves to that panel.
 */
function openTreeView(p) {
  let timer = 0;
  const target = () => otherOf(p);
  p.tree = createTree({
    call,
    root: rootOf(realDir(p)),
    current: realDir(p),
    showHidden: () => settings.showHidden,
    onMove: (path) => {
      clearTimeout(timer);
      timer = setTimeout(() => load(target(), path), 200);
    },
    onPick: (path) => {
      clearTimeout(timer);
      load(target(), path);
      activate(target().side);
    },
  });
  p.listEl.after(p.tree.el);
  p.tree.redraw();
}

function closeTreeView(p) {
  p.tree?.destroy();
  p.tree = null;
}

// ---------- Quick View panel (Ctrl+Q) ----------

/** { side, lister, timer, key }: the panel showing the file under the other panel's cursor. */
let quickView = null;

/** Ctrl+Q: the Quick View (the Lister), or the review panel when Options > Review Panel says so. */
function toggleQuickView() {
  quickPanel(!!settings.review.onCtrlQ);
}

/** Ctrl+Shift+V: the review panel (review.js), Quick View's review mode. */
function toggleReview() {
  quickPanel(true);
}

/** A command of the review panel ("diff", "source", "fit", "zoomin", "zoomout", "down", "up"); opens it first. */
function reviewAct(what) {
  if (!quickView?.review) quickPanel(true);
  if (quickView?.review && !quickView.lister.act(what)) flash(active(), "That is for a picture or a PDF in the Review Panel.");
}

function quickPanel(review) {
  if (quickView) {
    // The same key closes it; the other one switches between Quick View and review.
    const same = !!quickView.review === review;
    closeQuickView();
    if (same) return;
  }
  if (planView) return flash(active(), PLAN_FIRST);
  if (spaceMap) closeSpaceMap(); // one panel for both
  const target = other();
  if (target.view === "tree") setView(target, "full");
  const lister = review ? createReview({ call, options: () => settings.review, formatSize: fmtBytes, onState: () => syncButtons() }) : createLister({
    wheelLines: settings.viewer.wheelLines,
    call,
    file: null,
    variant: "quick",
    onClose: () => activate(otherOf(target).side), // Esc / Q: keys back to the file list
  });
  quickView = { side: target.side, lister, timer: 0, key: null, review };
  if (review && activeSide === target.side) activate(otherOf(target).side);
  target.root.classList.add("quick");
  target.root.append(lister.root);
  scheduleQuickView(active(), 0);
  syncButtons();
}

function closeQuickView() {
  const q = quickView;
  if (!q) return;
  quickView = null;
  clearTimeout(q.timer);
  q.lister.destroy();
  q.lister.root.remove();
  panels[q.side].root.classList.remove("quick");
  if (activeSide === q.side) focusPanel(panels[q.side]);
  syncButtons();
}

/** Shows the cursor item of `p` in the Quick View, shortly after the cursor stops moving. */
function scheduleQuickView(p, delay = 120) {
  const q = quickView;
  clearTimeout(q.timer);
  q.timer = setTimeout(async () => {
    if (quickView !== q) return;
    const it = p.items[p.cursor];
    const key = it && !it.up ? joinPath(p.path, fullName(it)) : null;
    if (key === q.key) return;
    q.key = key;
    if (!it || it.up) return q.lister.message("", q.review ? "Review Panel" : "Quick View");
    // Every file the cursor passes would be downloaded.
    if (isFtp(key)) return q.lister.message(it.isDir ? "Folder on the server." : "On a server: F3 downloads the file and shows it.", `Quick View – ${ftpShown(key)}`);
    if (it.isDir && q.review && !noDisk(p)) return q.lister.folder(key, !settings.showHidden);
    if (it.isDir) {
      const size = p.sizes.get(fullName(it));
      return q.lister.message(size != null ? `${numFmt.format(size)} bytes (${fmtBytes(size)}) in this folder.` : "Folder. Press Space in the other panel to calculate its size.", `Quick View – ${key}`);
    }
    try {
      const file = await viewTarget(p, it);
      if (q.review) {
        // The file of the same name in the folder this panel showed before the review: for Differences.
        const there = panels[q.side];
        const twin = !noDisk(there) && there.items.find((x) => !x.up && !x.isDir && fullName(x).toLowerCase() === fullName(it).toLowerCase());
        const path = twin ? joinPath(there.path, fullName(twin)) : null;
        file.twin = path && path.toLowerCase() !== key.toLowerCase() ? path : null;
      }
      if (quickView === q && q.key === key) q.lister.load(file);
    } catch (err) {
      q.lister.message(errText(err), `Quick View – ${key}`);
    }
  }, delay);
}

// ---------- Space Map panel (Ctrl+Shift+Q) ----------

// ---------- AI plans (planpane.js): proposed by an MCP client, applied only by the user ----------

/** { side, pane, plan, roots, client, id, busy }: the panel showing a proposed plan. */
let planView = null;
/** What became of the newest plan, for the client's plan_status. */
let lastPlan = { state: "none" };
const PLAN_FIRST = "A plan is shown in the other panel: apply it (Enter) or drop it (Esc) there first.";

/** A plan from the control channel (automation.js): checked, then shown in the other panel. */
async function showPlan({ title, ops, roots, client }) {
  const plan = { title: String(title ?? "").trim(), ops: Array.isArray(ops) ? ops : [] };
  const allowed = Array.isArray(roots) ? roots.map(String) : [];
  const checked = await call("plan_check", { plan, skip: [], roots: allowed });
  if (checked.problems.length) return { shown: false, problems: checked.problems };
  if (planView?.busy) throw Object.assign(new Error("A plan is being applied right now; propose the next one when it is done"), { kind: "busy" });
  if (planView) closePlan("replaced");
  if (quickView) closeQuickView();
  if (spaceMap) closeSpaceMap();
  const target = other();
  if (target.view === "tree") setView(target, "full");
  const files = otherOf(target);
  const id = Date.now();
  const pane = createPlanPane({
    plan,
    checked,
    client,
    check: (skip) => call("plan_check", { plan, skip, roots: allowed }),
    onApply: (skip) => applyPlan(skip),
    onDrop: () => {
      closePlan("dropped");
      focusPanel(active());
    },
    onLeave: () => focusPanel(active()),
  });
  planView = { side: target.side, pane, plan, roots: allowed, client, id, busy: false };
  lastPlan = { state: "shown", id, title: plan.title, steps: plan.ops.length };
  target.root.classList.add("mapped");
  target.root.append(pane.root);
  // The file panel shows the folder as it is now, beside the tree as it would be.
  if (checked.base && !samePath(files.path ?? "", checked.base)) load(files, checked.base).catch(() => {});
  flash(files, `Plan "${plan.title}" from ${client || "an AI tool"}: Tab goes to it; Enter there applies it, Esc drops it`);
  syncButtons();
  return { shown: true, id, steps: plan.ops.length };
}

function closePlan(state) {
  const v = planView;
  if (!v) return;
  planView = null;
  v.pane.root.remove();
  panels[v.side].root.classList.remove("mapped");
  if (lastPlan.id === v.id && lastPlan.state === "shown") lastPlan = { ...lastPlan, state };
  syncButtons();
}

/** Enter in the plan pane: the ticked steps run as one operation and one journal entry. */
async function applyPlan(skip) {
  const v = planView;
  if (!v || v.busy) return;
  v.busy = true;
  v.pane.setBusy(true);
  const result = await runOp(`Applying the plan "${v.plan.title}"…`, () => call("plan_apply", { plan: v.plan, skip, roots: v.roots, client: v.client ?? "" }));
  v.busy = false;
  if (planView !== v) return;
  v.pane.setBusy(false);
  if (!result.ok) return v.pane.say(errText(result.error), true);
  const { problems, applied, journalEntry } = result.value;
  if (problems.length) {
    // The files changed since the plan was shown: nothing ran; the lines say what is in the way.
    v.pane.update(await call("plan_check", { plan: v.plan, skip, roots: v.roots }));
    return v.pane.say("The files have changed since the plan was shown, so nothing was applied. The marked steps can't run.", true);
  }
  const said = resultText(applied);
  lastPlan = {
    ...lastPlan, state: said.ok ? "applied" : "stopped", done: applied.done, total: applied.total, leftOut: skip.length,
    stoppedAtStep: applied.stoppedAt == null ? null : applied.stoppedAt + 1, error: applied.error ?? null, journalEntry: journalEntry ?? null,
  };
  closePlan(lastPlan.state);
  await refreshAll();
  focusPanel(active());
  if (said.ok) flash(active(), said.text);
  else await ask({ title: "Plan stopped", message: said.text, detail: said.detail });
}

/** For plan_status: what became of the newest plan. */
const planStatus = () => ({ ...lastPlan });

/** Browser demo only: a made-up plan over the active folder, as an MCP client would send it. */
function demoPlan() {
  const p = active();
  const files = p.entries.filter((it) => !it.isDir && !it.hidden).slice(0, 6);
  if (files.length < 2) return flash(p, "Open a folder with a few files first");
  const at = (...parts) => parts.reduce((a, b) => joinPath(a, b), p.path);
  const ops = files.map((it, i) => {
    const name = fullName(it);
    if (i === files.length - 1 && files.length > 3) return { op: "delete", path: at(name) };
    if (i === 2) return { op: "copy", from: at(name), to: at("By type", "copies", name) };
    return { op: "move", from: at(name), to: at("By type", (it.ext || "other").toLowerCase(), name) };
  });
  ops.push({ op: "newFolder", path: at("By type", "empty") });
  showPlan({ title: "Sort these files into folders by type", ops, roots: [p.path], client: "the browser demo" })
    .then((r) => r.shown || flash(p, r.problems.map((x) => x.message).join("; "), true));
}

/** { side, pane, timer }: the panel showing what takes the space in the other panel's folder. */
let spaceMap = null;

function toggleSpaceMap() {
  if (spaceMap) return closeSpaceMap();
  if (planView) return flash(active(), PLAN_FIRST);
  if (quickView) closeQuickView(); // one panel for both
  const target = other();
  if (target.view === "tree") setView(target, "full");
  const files = otherOf(target);
  const pane = createSpaceMap({
    call,
    listen,
    fmtBytes,
    onPick: (folder, name) => load(files, folder, name ? { select: name } : {}),
    onRescan: () => scanSpaceMap(),
    onClose: () => closeSpaceMap(),
    // Hidden and system items count when the panels show them, or when the option says always.
    options: () => ({ ...settings.spaceMap, countHidden: settings.showHidden || settings.spaceMap.hidden }),
  });
  spaceMap = { side: target.side, pane, timer: 0, countHidden: settings.showHidden || settings.spaceMap.hidden };
  target.root.classList.add("mapped");
  target.root.append(pane.root);
  scanSpaceMap();
  syncButtons();
}

function closeSpaceMap() {
  const m = spaceMap;
  if (!m) return;
  spaceMap = null;
  clearTimeout(m.timer);
  m.pane.destroy();
  m.pane.root.remove();
  panels[m.side].root.classList.remove("mapped");
  syncButtons();
}

/** Maps the folder of the file panel beside the Space Map (again). */
function scanSpaceMap() {
  const p = otherOf(panels[spaceMap.side]);
  if (noDisk(p) || p.feed) spaceMap.pane.message("The Space Map shows folders on disk. Open one in the file panel, then press Rescan.");
  else spaceMap.pane.scan(p.path);
  spaceMap.countHidden = settings.showHidden || settings.spaceMap.hidden;
  followSpaceMap(p, 0);
}

/** After Ctrl+H or the options: a map made under the other rule for hidden items is read again. */
function recheckSpaceMap() {
  if (spaceMap && spaceMap.countHidden !== (settings.showHidden || settings.spaceMap.hidden)) scanSpaceMap();
}

/** Ctrl+Shift+PgDn / PgUp: the map looks inside the folder holding the cursor item, or goes back up. */
function zoomSpaceMap(inwards) {
  const p = active();
  if (!spaceMap) return flash(p, "Open the Space Map first (Show menu, Ctrl+Shift+Q).");
  if (inwards) {
    const it = p.items[p.cursor];
    const onDisk = !noDisk(p) && !p.feed;
    spaceMap.pane.follow(onDisk ? p.path : null, onDisk && it && !it.up ? joinPath(p.path, fullName(it)) : null);
  }
  const done = inwards ? spaceMap.pane.zoomToCursor() : spaceMap.pane.zoomOut();
  if (!done) flash(p, inwards ? "The Space Map has no folder to look inside for this item." : "The Space Map already shows its top folder.");
}

/** Tells the Space Map where the file panel is, shortly after its cursor stops moving. */
function followSpaceMap(p, delay = 60) {
  const m = spaceMap;
  clearTimeout(m.timer);
  m.timer = setTimeout(() => {
    if (spaceMap !== m) return;
    const it = p.items[p.cursor];
    const onDisk = !noDisk(p) && !p.feed;
    m.pane.follow(onDisk ? p.path : null, onDisk && it && !it.up ? joinPath(p.path, fullName(it)) : null);
  }, delay);
}

// ---------- F3 viewer windows ----------

/** Open viewer windows: label -> the panel side they came from (for N / P). */
const viewerWindows = new Map();

/** N / P in a viewer window: the next / previous file after the one it shows, in its panel. */
async function viewerStep({ label, id, dir, title }) {
  const p = panels[viewerWindows.get(label) ?? activeSide];
  let from = title ? p.items.findIndex((it) => !it.up && samePath(joinPath(p.path, fullName(it)), title)) : -1;
  if (from === -1) from = p.cursor;
  const file = await viewNeighbour(p, dir, from);
  window.__TAURI__.event.emitTo(label, "viewer-file", { label, id, file }).catch(() => {});
}

/** A Lister window closes: the next one opens at its place, in its size. */
function rememberLister(rect) {
  settings.listerWindow = rect.maximized && settings.listerWindow ? { ...settings.listerWindow, maximized: true } : rect;
  saveSettings();
}

// ---------- Commands menu ----------

/** Commands > Search (Alt+F7). */
function openSearchDialog() {
  const p = active();
  openSearch({
    call,
    listen,
    start: p.feed ? p.feed.root : realDir(p),
    onGoTo: (hit) => goToHit(active(), hit),
    onFeed: (root, hits, title) => feedPanel(active(), root, hits, title),
    searches: { list: () => settings.searches, set: setSearches },
  });
}

function setSearches(list) {
  settings.searches = cleanSearches(list);
  saveSettings();
}

/** Commands > Search in Separate Process (Alt+Shift+F7): the same dialog in its own window. */
async function openSearchWindow() {
  const p = active();
  if (DEMO) return openSearchDialog(); // (the page alone: search.html)
  runSimple(p, "open_search_window", { data: { folder: p.feed ? p.feed.root : realDir(p), searches: settings.searches } });
}

/** What a search window asks of the panels (search-window.js). */
function followSearchWindows() {
  const front = () => window.__TAURI__.window.getCurrentWindow().setFocus().catch(() => {});
  listen("search-saved", ({ payload }) => setSearches(payload.searches));
  listen("search-goto", ({ payload }) => {
    if (dialogOpen()) return;
    front();
    goToHit(active(), payload.hit);
  });
  listen("search-feed", ({ payload }) => {
    if (dialogOpen()) return;
    front();
    feedPanel(active(), payload.root, payload.hits, payload.title);
  });
}

/** Search > Go to file: the hit's folder in the panel, cursor on the hit. */
async function goToHit(p, hit) {
  const name = lastName(hit.path);
  if (await load(p, parentDir(hit.path), { select: name })) activate(p.side);
}

/** Commands > CD Tree (Alt+F10): pick a folder of this drive from a tree. */
async function cdTree() {
  const p = active();
  const dir = realDir(p);
  const path = await cdTreeDialog({ call, listen, formatDate, root: rootOf(dir), current: dir, showHidden: () => settings.showHidden });
  if (path) load(p, path);
}

/** The "Tree…" button beside a folder field: the folder in a tree, starting at what is typed. */
async function pickFolder(typed) {
  const here = realDir(active());
  const wanted = typed.trim() ? resolvePath(here, typed.trim().replace(/^"(.*)"$/, "$1")) : here;
  const current = (await call("path_kind", { path: wanted }).catch(() => "missing")) === "dir" ? wanted : here;
  return cdTreeDialog({
    call, listen, formatDate, root: rootOf(current), current, showHidden: () => settings.showHidden,
    title: "Choose a folder", hint: "Enter takes it",
  });
}

/** Commands > Volume Label: rename the drive of the active panel. */
async function volumeLabel() {
  const p = active();
  const dir = realDir(p);
  const root = rootOf(dir);
  let current = "";
  try {
    current = (await call("drive_space", { path: dir })).label;
  } catch {
    // No label known: start empty.
  }
  const label = await ask({
    title: "Volume label",
    message: `New label for drive ${root.replace(/\\$/, "")} (empty removes it):`,
    input: current,
    buttons: [{ label: "OK", kind: "primary" }, { label: "Cancel", value: null }],
  });
  if (label == null || label.trim() === current) return;
  try {
    await call("set_volume_label", { path: dir, label: label.trim() });
    await refreshDrives();
    updateDriveInfo(panels.left);
    updateDriveInfo(panels.right);
    flash(p, label.trim() ? `Drive ${root.replace(/\\$/, "")} is now labelled "${label.trim()}"` : "Label removed");
  } catch (err) {
    ask({ title: "Couldn't change the label", message: errText(err) });
  }
}

/** Commands > System Information: Windows, computer, processor, memory and every drive. */
async function systemInfo() {
  let info;
  try {
    info = await call("system_info");
  } catch (err) {
    return flash(active(), errText(err), true);
  }
  const days = Math.floor(info.uptimeSecs / 86400);
  const hours = Math.floor((info.uptimeSecs % 86400) / 3600);
  const minutes = Math.floor((info.uptimeSecs % 3600) / 60);
  const rows = [
    ["Windows", info.os],
    ["Computer", info.computer],
    ["User", info.user],
    ["Processor", `${info.cpu} — ${info.cpus} logical processor(s)`],
    ["Memory", `${fmtBytes(info.memoryFree)} free of ${fmtBytes(info.memoryTotal)}`],
    ["Running for", `${days ? `${days} day(s), ` : ""}${hours} h ${minutes} min`],
  ];
  const spaces = await Promise.all(drives.map((d) => call("drive_space", { path: d.root }).catch(() => null)));
  drives.forEach((d, i) => {
    const s = spaces[i];
    const what = `${d.kind}${d.label ? `, "${d.label}"` : ""}`;
    rows.push([`Drive ${d.root.replace(/\\$/, "")}`, s ? `${fmtBytes(s.free)} free of ${fmtBytes(s.total)} (${what})` : `not ready (${what})`]);
  });
  const table = el("table", { className: "keys" },
    ...rows.map(([k, v]) => el("tr", {}, el("th", { textContent: k }), el("td", { textContent: v }))));
  ask({ title: "System information", message: table, wide: true });
}

/** Commands > Target = Source (Ctrl+I): the other panel shows this panel's folder (or result list). */
function targetEqualsSource() {
  const src = active();
  const dst = other();
  if (src.feed) {
    feedPanel(dst, src.feed.root, src.entries.map((e) => ({ ...e })), src.feed.title, src.feed.branch);
    return activate(src.side);
  }
  load(dst, src.path);
}

/**
 * Commands > Source ↔ Target (Ctrl+U): the panels trade everything: folder (or result list),
 * tabs, sort, filter, history and view mode. The keyboard stays on the same side.
 */
function swapPanels() {
  const { left, right } = panels;
  if (quickView) closeQuickView();
  if (spaceMap) closeSpaceMap();
  if (planView) return flash(active(), PLAN_FIRST);
  stashTab(left);
  stashTab(right);
  const take = (p) => ({
    tabs: p.tabs, tabIndex: p.tabIndex, sort: p.sort, mask: p.mask, back: p.back, fwd: p.fwd,
    path: p.path, feed: p.feed, entries: p.entries, cursor: currentName(p), view: p.view === "tree" ? "full" : p.view, columnSet: p.customName, viewMode: p.viewMode,
  });
  const [l, r] = [take(left), take(right)];
  const put = (p, s) => {
    if (p.view === "tree") setView(p, "full");
    Object.assign(p, { tabs: s.tabs, tabIndex: s.tabIndex, sort: s.sort, mask: s.mask, fwd: s.fwd });
    if (s.view !== p.view || s.view === "custom") setView(p, s.view, s.columnSet);
    p.viewMode = s.viewMode;
    p.autoMode = "";
    viewClasses(p);
    p.feed = null;
    p.path = ""; // forces a fresh listing even if both showed the same folder
    if (s.feed) feedPanel(p, s.feed.root, s.entries, s.feed.title, s.feed.branch);
    else load(p, s.path, { select: s.cursor, history: false });
    p.back = s.back;
    renderTabs(p);
  };
  put(left, r);
  put(right, l);
  activate(activeSide);
}

// ---------- Files menu: Pack, Unpack, Multi-Rename ----------

/** Files > Multi-Rename Tool (Ctrl+M). */
async function multiRename() {
  const p = active();
  if (readOnly(p, "Renaming")) return;
  const list = targets(p);
  if (!list.length) return flash(p, "Put the cursor on a file or mark some files first");
  const items = list.map((it) => {
    const parts = it.name.split(/[\\/]/); // a result list keeps the path below its folder in the name
    const name = parts.pop();
    return { dir: parts.length ? joinPath(p.path, parts.join(isUnixPath(p.path) ? "/" : "\\")) : p.path, name, ext: it.ext, isDir: it.isDir, modified: it.modified };
  });
  // Comments go along with renamed items (Options > Operation), as with F6.
  const callWithComments = (cmd, args) => call(cmd, cmd === "rename_entry" ? { ...args, comments: settings.operation.copyComments } : args);
  await openMultiRename({ call: callWithComments, items, onDone: () => refreshAll() });
}

// ---------- Files menu: Change Attributes, Properties, Compare By Content ----------

/** Files > Change Attributes: r / a / h / s and the dates of the marked items (or the cursor item). */
async function changeAttributes() {
  const p = active();
  if (readOnly(p, "Changing attributes")) return;
  const items = targets(p);
  if (!items.length) return flash(p, "Put the cursor on a file or folder first");
  const change = await changeAttributesDialog({ items, title: `${describeItems(items)} in ${shownPath(p.path)}` });
  if (!change) return;
  const paths = items.map((it) => itemFullPath(p, it));
  const result = await runOp(`Changing attributes of ${describeItems(items)}…`, () => call("set_attributes", { paths, change }), paths);
  await refreshAll();
  await report(p, "Couldn't change the attributes", "Changed", result);
}

/** Files > Properties (Alt+Enter): Windows' own Properties window for the marked items (or the cursor item). */
async function showProperties(p = active()) {
  if (noDisk(p)) return flash(p, "Properties are only available for files on a disk", true);
  const items = targets(p);
  const it = p.items[p.cursor];
  if (!items.length && !it?.up) return flash(p, "Put the cursor on a file or folder first");
  if (PLATFORM !== "windows") { // no Windows Properties window there: our own box
    return void (await ownProperties(items.length ? items.map((item) => ({ path: itemFullPath(p, item), item })) : [{ path: p.path, item: { isDir: true, modified: null } }]));
  }
  // On [..] (or with nothing marked in an empty folder): the folder's own properties; for a drive
  // root, the drive's (through This PC, which holds the drives).
  const THIS_PC = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
  const [folder, names] = items.length
    ? groupFolder(p, items)
    : /^[a-z]:\\?$/i.test(p.path)
      ? [THIS_PC, [rootOf(p.path)]]
      : [parentDir(p.path), [baseName(p.path)]];
  if (!names.length) return;
  try {
    await call("shell_invoke_verb", { folder, names, verb: "properties" });
  } catch (err) {
    flash(p, `Couldn't open the properties: ${errText(err)}`, true);
  }
}

/** The folder and names for a shell call; search results from several folders use the cursor item's folder only. */
function groupFolder(p, items) {
  const paths = items.map((it) => itemFullPath(p, it));
  const folderOf = (path) => parentDir(path) ?? path;
  const folder = folderOf(paths[0]);
  return [folder, paths.filter((x) => samePath(folderOf(x), folder)).map(baseName)];
}

/**
 * Files > Compare By Content: two marked files in the active panel; otherwise the cursor file
 * here against the other panel's cursor file, or the file of the same name there.
 */
async function compareByContent() {
  const p = active();
  const o = other();
  if (noDisk(p) || noDisk(o)) return flash(p, "Compare By Content works on files on a disk, outside archives", true);
  const files = (panel) => targets(panel).filter((it) => !it.isDir);
  let pair;
  const marked = p.items.filter((it) => !it.isDir && isMarked(p, it));
  if (marked.length === 2) {
    pair = marked.map((it) => itemFullPath(p, it));
  } else {
    const mine = files(p)[0];
    if (!mine) return flash(p, "Put the cursor on a file (or mark two files) first");
    const theirs = o.items[o.cursor];
    const same = o.items.find((it) => !it.isDir && fullName(it).toLowerCase() === fullName(mine).toLowerCase());
    const pick = same ?? (theirs && !theirs.isDir && !theirs.up ? theirs : null);
    if (!pick) return flash(p, "Put the other panel's cursor on the file to compare with");
    pair = [itemFullPath(p, mine), itemFullPath(o, pick)];
    if (p.side === "right") pair.reverse();
  }
  await compareFiles(pair[0], pair[1], p);
}

async function compareFiles(left, right, p = active()) {
  try {
    const result = await call("compare_files", { left, right });
    await showComparison({ left, right, result, formatSize: (n) => `${numFmt.format(n)} bytes` });
  } catch (err) {
    await ask({ title: "Couldn't compare", message: errText(err) });
    if (p) focusPanel(p);
  }
}

/** Commands > Synchronize Dirs: the two panels' folders. */
async function syncDirs() {
  const [l, r] = [panels.left, panels.right];
  if (noDisk(l) || noDisk(r) || l.feed || r.feed) return flash(active(), "Synchronize works on two real folders", true);
  await openSyncDirs({
    call,
    left: l.path,
    right: r.path,
    apply: (left, right, actions) => runOp(`Synchronizing ${actions.length} item(s)…`, () => call("sync_apply", { left, right, actions })),
    formatSize,
    formatDate,
    onDone: () => refreshAll(),
  });
}

// ---------- Button bars ----------

/** Commands the button bars can show: id -> [title, shortcut, run, pressed?]. */
const COMMANDS = {
  reread: ["Reread both panels", "Ctrl+R", () => refreshAll()],
  updir: ["Go to the parent folder", "Backspace", () => goUp(active())],
  back: ["Back", "Alt+Left", () => goBack(active())],
  forward: ["Forward", "Alt+Right", () => goForward(active())],
  swap: ["Swap panels", "Ctrl+U", () => swapPanels()],
  target: ["Target = Source", "Ctrl+I", () => targetEqualsSource()],
  newtab: ["New folder tab", "Ctrl+T", () => newTab(active())],
  hidden: ["Show hidden and system files", "Ctrl+H", () => toggleHidden(), () => settings.showHidden],
  history: ["Folder history", "Alt+Down", () => showHistory(active())],
  frequent: ["Frequently used folders", "", () => showFrequent(active())],
  hotlist: ["Directory hotlist", "Ctrl+D", () => showHotlist(active())],
  hotlistedit: ["Directory hotlist: change its folders, titles, submenus and order", "", () => configureHotlist()],
  compare: ["Compare directories", "Shift+F2", () => compareDirs()],
  markhide: ["Mark newer, hide same files", "", () => markNewerHideSame()],
  saveselfile: ["Save selection to file", "", () => saveSelectionToFile(active())],
  loadselfile: ["Load selection from file", "", () => loadSelectionFromFile(active())],
  space: ["Calculate occupied space", "", () => calcSpace()],
  terminal: ["Command prompt in this folder", "", () => runSimple(active(), "open_terminal", { path: realDir(active()) })],
  brief: ["Brief: names only, in columns", "Ctrl+F1", () => setView(active(), "brief"), () => active()?.view === "brief"],
  full: ["Full: names with size, date and attributes", "Ctrl+F2", () => setView(active(), "full"), () => active()?.view === "full"],
  tree: ["Tree: folder tree in this panel (the other panel follows it)", "Ctrl+F8", () => setView(active(), "tree"), () => active()?.view === "tree"],
  comments: ["Comments: names with their comments (descript.ion)", "Ctrl+Shift+F2", () => setView(active(), "comments"), () => active()?.view === "comments"],
  customcolumns: ["Custom columns: pick one of your column sets", "Shift+F1", () => pickColumnSet(), () => active()?.view === "custom"],
  editcomment: ["Edit the comment of the item under the cursor (descript.ion)", "Ctrl+Z", () => editComment()],
  quickview: ["Quick View panel: the other panel shows the file under the cursor", "Ctrl+Q", () => toggleQuickView(), () => !!quickView],
  reviewpane: ["Review panel: the other panel shows the item under the cursor as it is meant to be read", "Ctrl+Shift+V", () => toggleReview(), () => !!quickView?.review],
  reviewdiff: ["Review panel: differences against the file of the same name in the other folder", "Ctrl+Shift+X", () => reviewAct("diff"), () => !!quickView?.review && quickView.lister.state().diff],
  reviewsource: ["Review panel: Markdown as written, or rendered", "", () => reviewAct("source"), () => !!quickView?.review && quickView.lister.state().source],
  reviewzoomin: ["Review panel: picture or PDF pages larger", "", () => reviewAct("zoomin")],
  reviewzoomout: ["Review panel: picture or PDF pages smaller", "", () => reviewAct("zoomout")],
  reviewfit: ["Review panel: fit the picture or the PDF's pages to the panel, or show them at their own size", "", () => reviewAct("fit")],
  reviewdown: ["Review panel: scroll down a page", "Ctrl+Shift+ArrowDown", () => reviewAct("down")],
  reviewup: ["Review panel: scroll up a page", "Ctrl+Shift+ArrowUp", () => reviewAct("up")],
  spacemap: ["Space Map panel: the other panel shows what takes the space in this folder", "Ctrl+Shift+Q", () => toggleSpaceMap(), () => !!spaceMap],
  spacemapin: ["Space Map: look inside the folder that holds the item under the cursor", "Ctrl+Shift+PageDown", () => zoomSpaceMap(true)],
  spacemapout: ["Space Map: back to the folder above", "Ctrl+Shift+PageUp", () => zoomSpaceMap(false)],
  pack: ["Pack files into an archive (zip, 7z)", "Alt+F5", () => archives.pack()],
  unpack: ["Unpack archives (zip, 7z, rar)", "Alt+F9", () => archives.unpack()],
  testarchive: ["Test archives", "Alt+Shift+F9", () => archives.test()],
  bgmanager: ["Background Transfer Manager", "", () => queue.openManager()],
  cmdline: ["Go to the command line", "Ctrl+E", () => focusCmd()],
  palette: ["Command palette: find and run a command, an option or a folder", "Ctrl+Shift+P", () => showPalette()],
  journal: ["Journal: every file operation, the window's and an AI client's, each with Undo", "", () => showJournal()],
  phoneshare: ["Share a folder with a phone on this network: QR code, the phone needs only its browser", "", () => showPhoneShare()],
  phonestop: ["Stop sharing with the phone", "", () => stopPhoneShare()],
  workspaces: ["Workspaces: both panels' tabs, folders, sorting and views under a name; switch, rename, delete", "", () => showWorkspaces()],
  workspacesave: ["Workspace: save the tabs and folders open now under a name", "", () => saveWorkspaceAs()],
  ...Object.fromEntries(Array.from({ length: 9 }, (_, i) => [`workspace${i + 1}`, [`Workspace ${i + 1}: switch to it`, `Ctrl+Alt+${i + 1}`, () => switchWorkspace(i)]])),
  undolast: ["Undo the last file operation (the newest entry of the Journal that can be undone)", "Ctrl+Shift+Z", () => undoLast()],
  search: ["Search for files and text", "Alt+F7", () => openSearchDialog()],
  searchwindow: ["Search in a window of its own", "Alt+Shift+F7", () => openSearchWindow()],
  multirename: ["Multi-Rename Tool", "Ctrl+M", () => multiRename()],
  attributes: ["Change attributes", "", () => changeAttributes()],
  properties: ["Properties", "Alt+Enter", () => showProperties()],
  comparefiles: ["Compare files by content", "", () => compareByContent()],
  checksums: ["Create checksum file(s)", "", () => createChecksums()],
  verifysums: ["Verify checksums", "", () => verifyChecksums()],
  split: ["Split file", "", () => splitFile()],
  combine: ["Combine files", "", () => combineFiles()],
  encode: ["Encode files as text (MIME / Base64, UUE, XXE)", "", () => encodeFiles()],
  decode: ["Decode files from text (MIME mail, Base64, UUE, XXE)", "", () => decodeFiles()],
  associate: ["Associate a file type with a program (Windows)", "", () => associateWith()],
  internalassoc: ["Internal associations: programs for file types in Catamaran", "", () => internalAssociations()],
  printlist: ["Print the file list", "", () => printing.list()],
  printtree: ["Print the file list with subfolders", "", () => printing.tree()],
  printfiles: ["Print the contents of files", "Ctrl+F9", () => printing.contents()],
  sync: ["Synchronize directories", "", () => syncDirs()],
  branch: ["Branch View: all files of this folder and its subfolders", "Ctrl+B", () => branchView(active()), () => !!active()?.feed?.branch],
  cdtree: ["CD Tree: pick a folder from a tree", "Alt+F10", () => cdTree()],
  changestartmenu: ["Change Start menu: your own programs and commands", "", () => changeStartMenu()],
  changemainmenu: ["Change main menu", "", () => changeMainMenu()],
  options: ["Configuration: Options", "", () => showOptions()],
  desktop: ["Desktop folder", "", () => openDesktop(active())],
  theme: ["Dark ↔ Normal", "", () => toggleTheme()],
  help: ["Keyboard", "F1", () => showKeys()],
  setup: ["Setup assistant: keys and mouse, theme, density, quick search, AI assistant", "", () => showSetup()],
  tcimport: ["Import from Total Commander: folder hotlist, Start menu, button bar and shortcuts from its settings file", "", () => showTcImport()],
  view: ["View", "F3", () => viewItem()],
  edit: ["Edit", "F4", () => editItem()],
  copy: ["Copy", "F5", () => transfer("copy")],
  move: ["Move", "F6", () => transfer("move")],
  mkdir: ["New folder", "F7", () => newFolder()],
  delete: ["Delete", "F8", () => deleteItems(!settings.copy.toTrash)],
  rename: ["Rename", "Shift+F6", () => renameItem()],
  newfile: ["New text file", "Shift+F4", () => newFile()],
  // Also for Options > Misc > Keyboard (any of these can get a shortcut).
  selectgroup: ["Select a group of files", "Num +", () => selectGroup(active(), true)],
  unselectgroup: ["Unselect a group of files", "Num -", () => selectGroup(active(), false)],
  selectall: ["Select all", "Ctrl+Num +", () => selectAll(active())],
  unselectall: ["Unselect all", "Ctrl+Num -", () => unselectAll(active())],
  invert: ["Invert selection", "Num *", () => invertSelection(active())],
  sameext: ["Select all with the same extension", "Alt+Num +", () => selectSameExt(active())],
  netconnect: ["Network connections: connect a drive", "", () => netDialog("net_connect_dialog")],
  netdisconnect: ["Disconnect network drives", "", () => netDialog("net_disconnect_dialog")],
  ftpconnect: ["FTP connect", "Ctrl+F", () => ftp.connectDialog()],
  ftpnew: ["FTP new connection", "Ctrl+N", () => ftp.quickDialog()],
  ftpdisconnect: ["FTP disconnect", "Ctrl+Shift+F", () => ftp.disconnect()],
  ftplist: ["FTP download from list", "", () => ftp.downloadList()],
  clipcopy: ["Copy files to the clipboard, for Catamaran or Explorer", "Ctrl+C", () => clipFiles(active(), false)],
  clipcut: ["Cut files: pasting moves them", "Ctrl+X", () => clipFiles(active(), true)],
  clippaste: ["Paste files from the clipboard into this folder", "Ctrl+V", () => pasteFiles(active())],
  copynames: ["Copy selected names to the clipboard", "", () => copyNames(active(), false, false)],
  copypaths: ["Copy names with path to the clipboard", "", () => copyNames(active(), true, false)],
  sortname: ["Sort by name", "Ctrl+F3", () => setSort(active(), "name")],
  sortext: ["Sort by extension", "Ctrl+F4", () => setSort(active(), "ext")],
  sorttime: ["Sort by date and time", "Ctrl+F5", () => setSort(active(), "time")],
  sortsize: ["Sort by size", "Ctrl+F6", () => setSort(active(), "size")],
  thumbnails: ["Thumbnails: small pictures of the files", "Ctrl+Shift+F1", () => setView(active(), "thumbs"), () => active()?.view === "thumbs"],
  separatetree: ["Separate tree: none, one, or one for each panel", "Ctrl+Shift+F8", () => separateTrees.set(), () => separateTrees.count() > 0],
  vertical: ["Vertical arrangement: panels one above the other", "", toggleVertical, () => settings.layout.vertical],
  viewmodes: ["Custom view modes: pick one of your named views", "", () => pickViewMode(), () => !!active()?.viewMode],
  autoswitch: ["Auto Switch Mode: pick the view mode by folder", "", toggleAutoSwitch, () => settings.autoSwitch.on],
  sortcomment: ["Sort by comment", "", () => setSort(active(), "comment")],
  closetab: ["Close folder tab", "Ctrl+W", () => closeTab(active())],
  locktab: ["Lock or unlock the folder tab: other folders open in a new tab", "", () => lockTab(active(), active().tabIndex, "yes")],
  locktabdirs: ["Lock or unlock the folder tab, folder changes allowed", "", () => lockTab(active(), active().tabIndex, "dirs")],
  editpath: ["Edit the folder path", "Ctrl+L", () => editPath(active())],
  volumelabel: ["Volume label", "", () => volumeLabel()],
  sysinfo: ["System information", "", () => systemInfo()],
  saveposition: ["Save the window position", "", () => savePosition()],
  savesettings: ["Save settings", "", () => saveSettingsNow()],
  quit: ["Quit", "Alt+F4", () => quit()],
};
// Off Windows, a command that needs Windows says so, from wherever it is called (a key, a
// button, the palette, a menu of the user's own).
for (const [id, reason] of Object.entries(NOT_HERE)) {
  if (COMMANDS[id]) COMMANDS[id] = [COMMANDS[id][0], COMMANDS[id][1], () => flash(active(), reason, true)];
}

function buildBar(container, ids) {
  container.replaceChildren(...ids.map((id) => {
    if (id === "-") return el("span", { className: "sep" });
    const cmd = COMMANDS[id];
    if (!cmd) return null; // unknown id in settings.toml: skipped
    const [english, key, run, pressed] = cmd;
    const title = t(english);
    const b = el("button", { type: "button", className: "tb", title: key ? `${title} (${key})` : title }, icon(id) ?? icon("generic"));
    b.dataset.cmd = id;
    if (pressed) b.setAttribute("aria-pressed", String(pressed()));
    b.setAttribute("aria-label", title);
    b.addEventListener("click", () => {
      run();
      syncButtons();
    });
    return b;
  }).filter(Boolean));
}

function buildButtonBars() {
  const bar = document.querySelector(".toolbar");
  const vbar = document.querySelector(".vbar");
  bar.hidden = settings.layout?.buttonBar === false;
  vbar.hidden = settings.layout?.buttonBar2 === false;
  separateTrees.layout();
  buildBar(bar, Array.isArray(settings.buttonBar) ? settings.buttonBar : []);
  buildBar(vbar, Array.isArray(settings.buttonBar2) ? settings.buttonBar2 : []);
}

/** Updates toggle buttons (e.g. hidden files) after something changed their state. */
function syncButtons() {
  for (const b of document.querySelectorAll(".tb[aria-pressed]")) {
    b.setAttribute("aria-pressed", String(COMMANDS[b.dataset.cmd][3]()));
  }
}

// ---------- Settings file ----------

const MOUSE_SELECT_VERSION = 1;

async function loadSettings() {
  let stored = {};
  try {
    stored = (await call("load_settings")) ?? {};
  } catch {
    // Unreadable: start from defaults (Rust keeps a damaged file as settings.toml.bad).
  }
  if (Object.keys(stored).every((k) => k === "colors")) {
    // First run with a settings file: take over what earlier versions kept in localStorage.
    try {
      const old = JSON.parse(localStorage.getItem("catamaran.settings") ?? "{}");
      if (old.showHidden) stored.showHidden = true;
      stored.cmdHistory = JSON.parse(localStorage.getItem("catamaran.cmdHistory") ?? "[]");
      const theme = localStorage.getItem("catamaran.theme");
      if ((theme === "light" || theme === "dark") && stored.colors?.mode === "system") stored.colors.mode = theme;
    } catch {
      // Nothing to take over.
    }
  }
  // An install from before the setup assistant has settings but no flag: it is never shown unasked.
  if (Object.keys(stored).some((k) => !["colors", "font", "density"].includes(k)) && typeof stored.setupDone !== "boolean") stored.setupDone = true;
  mergeSettings(settings, stored);
  try {
    windowsDate = dateStyle(await call("short_date_pattern")) ?? windowsDate;
  } catch {
    // Keep the default.
  }
  settings.colors = completeColors(settings.colors);
  settings.searches = cleanSearches(settings.searches);
  settings.startMenu = cleanEntries(settings.startMenu);
  settings.columns = upgradeWidths(settings.columns);
  settings.mainMenu = cleanEntries(settings.mainMenu);
  usePlugins();
  settings.frequent.list = cleanFrequent(settings.frequent.list);
  // A stored default bar (any earlier default) becomes the current default; a bar edited in
  // settings.toml stays as it is and only gets the current version number.
  if (isStaleDefaultBar(stored) || !Array.isArray(settings.buttonBar)) settings.buttonBar = [...DEFAULT_BUTTON_BAR];
  settings.buttonBarVersion = BUTTON_BAR_VERSION;
  // Before version 1 the right button could only mark ("right" was the default, with no context
  // menu to offer); the default is now Windows standard, like the original's on this machine.
  if (stored.mouseSelectVersion !== MOUSE_SELECT_VERSION && settings.operation.mouseSelect === "right") settings.operation.mouseSelect = "left";
  settings.mouseSelectVersion = MOUSE_SELECT_VERSION;
  settings.hotlist = hotlistToSettings(settings.hotlist);
  if (!Array.isArray(settings.cmdHistory)) settings.cmdHistory = [];
  settings.paletteRecent = Array.isArray(settings.paletteRecent) ? settings.paletteRecent.filter((id) => typeof id === "string") : [];
  if (typeof settings.panels !== "object" || !settings.panels) settings.panels = {};
  settings.workspaces = readWorkspaces(settings.workspaces);
  settings.share = cleanShare(settings.share);
}

const isPlainObject = (v) => v !== null && typeof v === "object" && !Array.isArray(v);

/**
 * Copies stored values over the defaults. Option groups (layout, display…) are merged key by
 * key, so options added in a later version keep their defaults; a stored value of the wrong
 * type is ignored.
 */
function mergeSettings(target, stored) {
  for (const [key, value] of Object.entries(stored ?? {})) {
    const current = target[key];
    if (isPlainObject(current) && isPlainObject(value) && key !== "panels") {
      for (const [k, v] of Object.entries(value)) {
        if (!(k in current) || typeof v === typeof current[k]) current[k] = v;
      }
    } else if (current === undefined || current === null || value === null || typeof value === typeof current) {
      target[key] = value;
    }
  }
}

/** Puts the panels' current state into `settings` (called right before saving). */
/** A panel's path for the next start, which connects to no server: the last folder that was on a disk. */
const kept = (path, back) => (isFtp(path) || (isPlace(path) && path !== COMPUTER) ? back.findLast((b) => !offDisk(b)) ?? drives[0]?.root ?? path : path);

function snapshotPanels() {
  settings.activeSide = activeSide;
  for (const p of Object.values(panels)) {
    if (!p.path) continue;
    stashTab(p);
    settings.panels[p.side] = {
      path: kept(p.path, p.back),
      sort: p.sort,
      mask: p.mask,
      history: p.back.slice(-settings.history.size),
      tabs: p.tabs.map((t) => ({ path: kept(t.path, t.back ?? []), sort: t.sort, mask: t.mask, back: (t.back ?? []).slice(-settings.history.size), cursor: t.cursor, ...lockOf(t) })),
      tabIndex: p.tabIndex,
      view: p.view,
      columnSet: p.customName,
      viewMode: p.viewMode ?? "",
    };
  }
}

let saveTimer = 0;
/** Saves shortly after the last change, so a burst of changes is one write. */
function saveSettings() {
  clearTimeout(saveTimer);
  saveTimer = setTimeout(flushSettings, 400);
}

async function flushSettings() {
  clearTimeout(saveTimer);
  snapshotPanels();
  try {
    await call("save_settings", { settings });
    return true;
  } catch (err) {
    console.warn("Couldn't save settings:", err);
    return false;
  }
}

/** Restores a panel's sort, filter and history from the settings file. */
function restorePanel(p) {
  const saved = settings.panels[p.side];
  if (!saved) return;
  const validSort = (s) => (["name", "ext", "time", "size", "none"].includes(s?.by) || isWindowSort(s?.by) ? { by: s.by, desc: !!s.desc } : null);
  const strings = (list) => (Array.isArray(list) ? list.filter((h) => typeof h === "string") : []);
  if (validSort(saved.sort)) p.sort = validSort(saved.sort);
  if (["full", "brief", "comments", "thumbs"].includes(saved.view)) p.view = saved.view; // Tree view starts as Full
  if (saved.view === "custom" && columnView.choose(p, saved.columnSet)) p.view = "custom";
  if (viewModes().some((m) => m.name === saved.viewMode)) p.viewMode = saved.viewMode;
  if (p.view !== "brief") viewClasses(p); // Brief is laid out once the folder is there (init)
  if (typeof saved.mask === "string" && saved.mask) p.mask = saved.mask;
  p.back = strings(saved.history);
  const tabs = Array.isArray(saved.tabs) ? saved.tabs.filter((t) => typeof t?.path === "string" && t.path) : [];
  if (tabs.length) {
    p.tabs = tabs.map((t) => ({
      path: t.path,
      sort: validSort(t.sort) ?? { by: "name", desc: false },
      mask: typeof t.mask === "string" && t.mask ? t.mask : "*.*",
      back: strings(t.back),
      fwd: [],
      cursor: typeof t.cursor === "string" ? t.cursor : null,
      ...readLock(t),
    }));
    p.tabIndex = Math.min(Math.max(0, saved.tabIndex | 0), p.tabs.length - 1);
    const t = p.tabs[p.tabIndex];
    p.sort = { ...t.sort };
    p.mask = t.mask;
    p.back = [...t.back];
  }
}

// ---------- Workspaces (workspaces.js): both panels' tabs, folders, sorting and views under a name ----------

/** The state a workspace keeps: what the panels would save for the next start. */
function workspaceSnapshot() {
  snapshotPanels();
  return takeSnapshot(settings.panels, activeSide);
}

const workspacesHost = () => ({
  list: () => settings.workspaces,
  change: (list) => { settings.workspaces = list; saveSettings(); },
  snapshot: workspaceSnapshot,
  go: switchWorkspace,
  ask,
});

function showWorkspaces() {
  openWorkspaces(workspacesHost());
}

async function saveWorkspaceAs() {
  const list = await saveAsDialog({ list: settings.workspaces, snapshot: workspaceSnapshot, ask });
  if (!list) return;
  const added = list.length > settings.workspaces.length;
  settings.workspaces = list;
  saveSettings();
  flash(active(), added && keyOf(list.length - 1) ? `Workspace saved. ${keyOf(list.length - 1)} switches to it.` : "Workspace saved.");
}

/** Puts workspace `index` back: each panel's tabs, folders, sorting and view, and the active side. */
async function switchWorkspace(index) {
  const ws = settings.workspaces[index];
  if (!ws) return flash(active(), `There is no workspace ${index + 1} yet (Commands > Workspaces).`);
  if (planView) return flash(active(), PLAN_FIRST);
  if (opBusy) return flash(active(), "A file operation is running: switch when it is done.");
  if (quickView) closeQuickView();
  if (spaceMap) closeSpaceMap();
  closeQuickSearch(false);
  const saved = panelsOf(ws);
  const sides = [panels.left, panels.right].filter((p) => saved[p.side]);
  for (const p of sides) {
    if (p.view !== "full" || p.viewMode) setView(p, "full"); // leave Tree, Thumbnails or a view mode the usual way
    settings.panels[p.side] = saved[p.side];
    p.fwd = [];
    restorePanel(p);
  }
  // A folder that is gone meanwhile: the panel stays where it is, and the status line says so.
  const wanted = sides.map((p) => p.tabs[p.tabIndex]?.path ?? saved[p.side].path);
  await Promise.all(sides.map((p, i) => openStart(p, wanted[i], p.path, p.tabs[p.tabIndex]?.cursor)));
  const gone = wanted.filter((path, i) => path && !samePath(path, sides[i].path));
  for (const p of sides) {
    renderTabs(p);
    if (p.view === "brief") {
      p.view = "full";
      setView(p, "brief");
    }
  }
  activate(ws.activeSide === "right" ? "right" : "left");
  syncButtons();
  saveSettings();
  flash(active(), gone.length ? `Workspace: ${ws.name}. Folder no longer there: ${gone.map(baseName).join(", ")}` : `Workspace: ${ws.name}`);
}

/** Opens `path`, or `fallback` if it no longer exists. */
async function openStart(p, path, fallback, select) {
  if (!(path && (await load(p, path, { history: false, select })))) await load(p, fallback, { history: false });
}

async function editSettingsFile() {
  try {
    await flushSettings();
    const path = await call("settings_path");
    await call("edit_file", { path });
    flash(active(), `Opened ${path}. Changes apply on the next start.`);
  } catch (err) {
    flash(active(), errText(err), true);
  }
}

// ---------- Windows' icons (Options > Icons): winicons.js ----------
const winIcons = createWinIcons({
  call, demo: DEMO, settings, joinPath, fullName,
  builtinOnly: PLATFORM !== "windows", // Windows' icons exist on Windows only
  isNetwork: (path) => path.startsWith("\\\\") || drives.find((d) => (path.startsWith("/") ? d.root === rootOf(path) : d.root[0].toLowerCase() === path[0].toLowerCase()))?.kind === "network",
});

/** Configuration > Save Position: the main window opens here from now on. */
async function savePosition() {
  if (DEMO) return flash(active(), "Save Position needs the desktop app");
  try {
    const rect = await call("window_rect");
    // Maximized: keep the last normal place and size, so un-maximizing after the next start
    // doesn't give a screen-sized window.
    settings.window = rect.maximized && settings.window ? { ...settings.window, maximized: true } : rect;
    const ok = await flushSettings();
    flash(active(), ok
      ? (settings.window.maximized ? "Saved: Catamaran starts maximized" : `Saved the window position (${settings.window.width} × ${settings.window.height})`)
      : "Couldn't save the window position", !ok);
  } catch (err) {
    flash(active(), `Couldn't save the window position: ${errText(err)}`, true);
  }
}

async function saveSettingsNow() {
  flash(active(), (await flushSettings()) ? "Settings saved" : "Couldn't save the settings", false);
}

// ---------- File operations ----------

/** The name for one item, else a count: "3 files and 2 folders". */
function describeItems(items) {
  if (items.length === 1) return `"${fullName(items[0])}"`;
  const files = items.filter((it) => !it.isDir).length;
  const dirs = items.length - files;
  const count = (n, one, many) => n && `${numFmt.format(n)} ${n === 1 ? one : many}`;
  return [count(files, t("file"), t("files")), count(dirs, t("folder"), t("folders"))].filter(Boolean).join(` ${t("and")} `);
}

/** Names listed under an F5 / F6 / F8 question that covers several items (the first 20). */
const nameList = (items) => (items.length > 1
  ? items.slice(0, 20).map(fullName).concat(items.length > 20 ? [`…and ${items.length - 20} more`] : [])
  : null);

/** Head of the F5 / F6 / F8 questions: what happens, then the folder the items come from. */
const opHead = (question, from) => el("div", { className: "op-head" },
  el("p", { textContent: question }),
  el("p", { className: "route" }, el("span", { textContent: "From" }), el("span", { className: "path", textContent: from })));
const errText = (err) => err?.message ?? String(err);

/** Background transfers (queue.js): F2 in the Copy / Move dialog, Commands > Background Transfer Manager. */
const queue = createQueue({
  call,
  listen,
  askConflict: (c) => askConflict(c, "File already exists (background transfer)"),
  chip: document.querySelector(".bg-chip"),
  describe: (payload) => `${numFmt.format(payload.files)} file(s), ${fmtBytes(payload.bytes)}: ${payload.current}`,
});

/**
 * Runs a backend operation with a progress dialog (shown only if it takes a moment).
 * Resolves with { ok: true, value } or { ok: false, error }. `paths`: the files and folders it
 * works on; a background transfer on other files goes on beside it. Without them it waits.
 * `compared`: the two files Compare shows in the clash question, when not simply both.
 */
async function runOp(title, work, paths = null, compared = null) {
  const ticket = await queue.enter(title, paths);
  if (!ticket) return { ok: false, error: "Not started: you stopped waiting for the background transfer." };
  const prog = progress(title, () => call("cancel_op").catch(() => {}));
  const unlisten = listen
    ? await listen("op-progress", ({ payload }) => {
      prog.update(`${numFmt.format(payload.files)} file(s), ${fmtBytes(payload.bytes)}\n${payload.current}`);
    })
    : null;
  // Name clashes are asked one by one while the operation waits (Rust: Job::resolve).
  const unlistenConflict = listen
    ? await listen("op-conflict", async ({ payload }) => {
      const answer = await askConflict(payload, undefined, compared);
      call("resolve_conflict", { answer }).catch(() => {});
    })
    : null;
  opBusy = true;
  try {
    return { ok: true, value: await work() };
  } catch (error) {
    return { ok: false, error };
  } finally {
    opBusy = false;
    unlisten?.();
    unlistenConflict?.();
    prog.close();
    queue.leave(ticket);
  }
}

/** "a.txt" -> "a (2).txt", the suggested name for Rename in the clash question. */
function suggestName(name) {
  const dot = name.lastIndexOf(".");
  return dot > 0 ? `${name.slice(0, dot)} (2)${name.slice(dot)}` : `${name} (2)`;
}

/**
 * The per-file question when a target already exists, as in the original: Overwrite,
 * Overwrite all, Skip, Skip all, Overwrite older, Rename, Cancel. Skip is the default
 * button, so a stray Enter never replaces a file. Resolves with an answer for Rust.
 */
async function askConflict(c, title = "File already exists", compared = null) {
  const side = (label, size, ms, newer) => el("tr", {},
    el("th", { textContent: label }),
    // (a file about to be decoded has no size and date yet)
    el("td", { textContent: size || ms != null ? `${numFmt.format(size)} bytes` : "size not known yet" }),
    el("td", { textContent: ms != null ? formatDate(ms) : "unknown date" }),
    el("td", { className: "newer", textContent: newer ? "newer" : "" }));
  const newerNew = (c.sourceModified ?? 0) > (c.targetModified ?? 0);
  const message = el("div", { className: "conflict" },
    el("p", { textContent: c.target }),
    c.protected && el("p", { className: "protected", textContent: `The existing file is ${c.protected}.` }),
    // (only operations on disk say whether the journal keeps the replaced file)
    c.kept != null && el("p", { className: "kept", textContent: c.kept
      ? "Overwriting can be undone: the existing file is kept for Undo (Commands > Journal)."
      : "Overwriting can't be undone: the existing file is not kept." }),
    el("table", {},
      side("Existing", c.targetSize, c.targetModified, !newerNew && c.targetModified !== c.sourceModified),
      side("New", c.sourceSize, c.sourceModified, newerNew)));
  const choice = await ask({
    title,
    message,
    wide: true,
    buttons: [
      { label: "Overwrite", value: { kind: "overwrite" } },
      { label: "Overwrite all", value: { kind: "overwriteAll" } },
      { label: "Skip", value: { kind: "skip" }, kind: "primary" },
      { label: "Skip all", value: { kind: "skipAll" } },
      { label: "Overwrite older", value: { kind: "overwriteOlderAll" } },
      { label: "Rename…", value: "rename" },
      { label: "Compare", value: "compare" },
      { label: "Cancel", value: { kind: "cancel" } },
    ],
  });
  if (choice === "compare") {
    // As in the original: look at both files' contents, then answer the same question.
    try {
      await compareFiles(...(compared ? await compared(c) : [c.target, c.source]), null);
    } catch (err) {
      await ask({ title: "Couldn't compare", message: errText(err) });
    }
    return askConflict(c, title, compared);
  }
  if (choice !== "rename") return choice ?? { kind: "cancel" }; // Escape = Cancel
  const base = c.target.split(/[\\/]/).pop();
  const name = await ask({
    title: "Rename copy",
    message: "Name for the new file:",
    input: suggestName(base),
    buttons: [{ label: "Rename", kind: "primary" }, { label: "Back", value: null }],
  });
  return name?.trim() ? { kind: "rename", name: name.trim() } : askConflict(c, title, compared);
}

/** Most changes inside archives aren't supported yet: says so and returns true when `p` shows one. */
function readOnly(p, what) {
  if (!p.feed && isFtp(p.path)) {
    flash(p, `${what} isn't available on a server: copy to a folder here first`, true);
    return true;
  }
  if (!p.feed && isPlace(p.path)) {
    flash(p, `${what}: open a drive or folder first, ${placeTitle(p.path)} is only a list`, true);
    return true;
  }
  if (!p.arc) return false;
  flash(p, `${what} isn't available inside archives yet`, true);
  return true;
}

/** Path of an item inside the archive panel `p`, as the archive names it (`a/b.txt`). */
const innerOf = (p, it) => (p.arc.inner ? `${p.arc.inner}/` : "") + fullName(it);

/** Tells the user how an operation went: a status-line note, or a dialog when something failed. */
async function report(p, failTitle, donePrefix, result) {
  if (!result.ok) {
    return ask({ title: failTitle, message: errText(result.error) });
  }
  const s = result.value;
  const parts = [];
  if (s.files) parts.push(`${numFmt.format(s.files)} file(s)`);
  if (s.dirs) parts.push(`${numFmt.format(s.dirs)} folder(s)`);
  let text = `${donePrefix} ${parts.join(", ") || "nothing"}`;
  if (s.bytes) text += ` (${fmtBytes(s.bytes)})`;
  if (s.skipped) text += `, ${s.skipped} skipped`;
  if (s.cancelled) text = `Cancelled. ${text}`;
  if (s.errors.length) {
    const detail = s.moreErrors ? [...s.errors, `…and ${s.moreErrors} more`] : s.errors;
    await ask({ title: "Some items had problems", message: `${text}. These items were not processed:`, detail, wide: true });
  } else {
    flash(p, text);
  }
}

const ftp = createFtp({
  call, settings, saveSettings, flash, active, other, load, refresh, refreshAll, fullName, describeItems, nameList, opHead, errText, runOp, report,
  listen, lastRealDir, realDir, fillDrives, pickFile: (options) => call("pick_file", options),
});

/** Tells Rust, the archives and the columns which plugins there are. */
function usePlugins() {
  settings.plugins = cleanPlugins(settings.plugins);
  setPluginExtensions(packerExtensions(settings.plugins));
  setPluginFields(pluginFields(settings.plugins));
  call("plugins_configure", forRust(settings.plugins)).catch((err) => console.warn("Plugins:", err));
}
setLanguageHost({ call, errText, edit: (path) => call("edit_file", { path, editor: settings.edit.editor }) });

/** Reads the chosen language file and puts its texts on the screen. */
async function applyLanguage() {
  let texts = null;
  if (settings.language.file) {
    try {
      ({ texts } = parseLanguage(await call("language_read", { path: settings.language.file })));
    } catch (err) {
      console.warn("Language file:", err);
      return false; // the texts of the last time stay
    }
  }
  chooseTexts(texts);
  localize(document.body);
  if (menuBar) {
    buildMenuBar();
    buildFKeyBar();
    buildButtonBars();
  }
  return true;
}
setPluginHost({ call, errText, isOn: () => settings.plugins.on });
setLoginsHost({ call, errText, settings, saveSettings: () => saveSettings() });

// ---------- Net menu ----------

/** Windows' own dialogs for network drives; the drive list may be another one afterwards. */
async function netDialog(command) {
  const p = active();
  try {
    if (await call(command)) await refreshDrives();
  } catch (err) {
    flash(p, errText(err), true);
  }
}

async function shareFolder() {
  const p = active();
  if (p.feed || noDisk(p)) return flash(p, "Open the folder on this PC that you want to share", true);
  runSimple(p, "net_share_folder", { path: p.path });
}

async function unshareFolder() {
  const p = active();
  let list;
  try {
    list = await call("net_shared");
  } catch (err) {
    return flash(p, errText(err), true);
  }
  if (!list.length) return ask({ title: "Unshare directory", message: "This PC shares no folders." });
  const here = p.path?.toLowerCase();
  showPopup(p.pathEl, list.map((s) => ({
    label: `${s.name}${s.path.toLowerCase() === here ? "  (this folder)" : ""}`, detail: s.path,
    run: async () => {
      const ok = await ask({
        title: "Unshare directory", message: `Stop sharing "${s.name}" (${s.path})? Others can't reach it any more; the files stay. Windows asks for an administrator's permission.`,
        buttons: [{ label: "Stop sharing", value: true, kind: "danger" }, { label: "Cancel", value: null }],
      });
      if (ok) runSimple(p, "net_unshare", { name: s.name }, `"${s.name}" is no longer shared`);
    },
  })), "left");
}

function toggleAdminShares() {
  settings.network.adminShares = !settings.network.adminShares;
  saveSettings();
  for (const p of Object.values(panels)) if (!p.feed && isPlace(p.path) && p.path !== COMPUTER && p.path !== NET) refresh(p);
  flash(active(), settings.network.adminShares ? "Computers under Net also show their administrator shares (C$)" : "Administrator shares are hidden");
}

const archives = createArchiveOps({
  call, ask, flash, settings, active, other, targets, fullName, joinPath, folderName, fullPath: (p, it) => itemFullPath(p, it), resolvePath, realDir, destDirOf, samePath,
  opHead, nameList, describeItems, runOp, report, refreshAll, errText, numFmt, fmtBytes, transfer,
  baseName: (path) => folderName(path),
});

/**
 * F5 / F6: copy or move the marked items (or the cursor item) to the other panel's folder.
 * As in the original, the target can be edited: with one item, a path that isn't an
 * existing folder means "under this new name". Shift+F5 (copyAs) copies one item within
 * the same folder under a new name. Out of an archive, F5 extracts; into one, it adds.
 * given (drag and drop, pasting): { src, note, items, to, sure }: the panel the items come from
 * (or a stand-in for files from another program), the panel whose status line reports, the
 * target, and whether to go ahead without the question. Resolves with the operation's result.
 */
async function transfer(mode, copyAs = false, given = null) {
  const src = given?.src ?? active();
  const note = given?.note ?? src;
  const items = given?.items ?? targets(src);
  const to = given?.to ?? (isPlace(other().path) ? "" : isFtp(other().path) ? ftpShown(other().path) : other().path); // empty: the dialog asks
  if (!items.length) return flash(note, "Put the cursor on a file or folder first");
  const verb = mode === "copy" ? "Copy" : "Move";
  if (mode === "move" && src.arc?.fixed) return flash(note, `Can't move out of here: ${src.arc.fixed}`, true);
  if (copyAs && readOnly(src, "Copy as")) return;

  let destDir;
  let targetName = null;
  let queued = false; // Queue (F2): runs in the background (queue.js)
  let server = null; // the target on an FTP server, as a panel path
  const fromServer = !src.feed && isFtp(src.path);
  if (copyAs) {
    if (items.length !== 1) return flash(note, "Shift+F5 copies a single item under a new name");
    const it = items[0];
    const full = fullName(it);
    const name = await ask({
      title: "Copy as",
      message: `Copy "${full}" in this folder as:`,
      input: suggestName(full),
      select: [0, it.isDir || !it.ext ? suggestName(full).length : suggestName(full).lastIndexOf(".")],
      buttons: [{ label: "Copy", kind: "primary" }, { label: "Cancel", value: null }],
    });
    if (!name?.trim() || name.trim() === full) return;
    destDir = src.path;
    targetName = name.trim();
  } else {
    let typed = given?.sure ? to : await ask({
      title: verb,
      message: opHead(mode === "copy" ? `Copy ${describeItems(items)} to:` : `Move ${describeItems(items)} to:`, shownPath(src.path)),
      input: to,
      pickFolder,
      detail: nameList(items),
      buttons: [
        { label: verb, kind: "primary" },
        { label: "Queue (F2)", value: "queue", withInput: true, key: "F2" },
        { label: "Cancel", value: null },
      ],
    });
    if (typed?.value === "queue") {
      queued = true;
      typed = typed.input;
    }
    typed = typed?.trim();
    if (!typed) return;
    server = ftp.typed(typed);
    if (server) {
      if (isFtp(src.path) && !src.feed) return flash(note, "From one server to another: copy to a folder here first", true);
      if (src.arc) return flash(note, "Extract to a folder here first, then copy to the server", true);
    }
    const target = server ?? resolvePath(fromServer ? realDir(src) : src.path, typed);
    const kind = server ? (items.length > 1 || typed === to || await ftp.isDir(server) ? "dir" : "missing") : await call("path_kind", { path: target }).catch(() => "missing");
    // Into an archive: one shown in the other panel, or any that exists (always in the foreground).
    const into = kind === "dir" || server ? null : splitArchivePath(target);
    if (into && (await call("path_kind", { path: into.file }).catch(() => "missing")) === "file") {
      if (fromServer) return flash(note, "Copy to a folder first, then into the archive", true);
      return archives.copyInto(src, items, into, mode === "move", note);
    }
    if (items.length === 1 && !samePath(target, to) && kind !== "dir") {
      [destDir, targetName] = splitLast(target);
    } else {
      destDir = target;
    }
    if (!targetName && samePath(destDir, src.path)) {
      // The backend refuses this too; saying it here is quicker.
      return ask({ title: mode === "copy" ? "Couldn't copy" : "Couldn't move", message: "Source and target folder are the same. Pick a different target folder, or use Shift+F5 to copy under a new name." });
    }
  }

  if (fromServer || server) queued ||= settings.ftp.background;
  const sources = items.map((it) => (fromServer ? ftp.remotePath(src, it) : itemFullPath(src, it)));
  // Options > Misc: with the overwrite confirmation off, existing files are replaced silently.
  const overwrite = settings.confirm.overwrite ? "ask" : "replace";
  const arcFile = src.arc?.file;
  const srcPath = src.path;
  const inner = src.arc && items.map((it) => innerOf(src, it));
  const work = fromServer ? ftp.download(src, items, destDir, targetName, overwrite, mode === "move", queued)
    : server ? ftp.upload(sources, destDir, targetName, overwrite, mode === "move", queued)
    : src.arc
    ? () => call("extract", { archive: arcFile, items: inner, destDir, overwrite, take: mode === "move", password: archives.passwords.get(arcFile), background: queued })
    : () => call("transfer", { sources, destDir, mode, overwrite, targetName, comments: settings.operation.copyComments, background: queued });
  const paths = arcFile ? [arcFile, ...transferPaths(inner, destDir).slice(inner.length)] : transferPaths(sources, destDir, targetName);
  const label = `${fromServer ? "Downloading" : server ? "Uploading" : src.arc ? "Extracting" : mode === "copy" ? "Copying" : "Moving"} ${describeItems(items)}`;
  const finish = async (result) => {
    // Items done in full are unmarked; skipped, failed or not reached (cancel) ones stay marked,
    // so the rest can be tried again. (Extracting reports no per-item result: there, marks clear
    // only when everything went well.) A queued job finishes later: by then the panel may show
    // another folder, and its marks are left alone.
    const sameFolder = samePath(src.path, srcPath) && src.arc?.file === arcFile;
    if (result.ok && sameFolder && arcFile) {
      if (!result.value.errors.length && !result.value.cancelled) for (const it of items) src.marked.delete(fullName(it));
    } else if (result.ok && sameFolder) {
      const incomplete = new Set((result.value.incomplete ?? []).map((path) => path.toLowerCase()));
      items.forEach((it, i) => {
        if (!incomplete.has(sources[i].toLowerCase())) src.marked.delete(fullName(it));
      });
    }
    await refreshAll();
    // A target typed into the dialog that no panel shows: the Space Map hears of it here.
    if (spaceMap && !fromServer && !server && !Object.values(panels).some((q) => samePath(q.path ?? "", destDir))) spaceMap.pane.changed(destDir);
    if (targetName && result.ok && result.value.files + result.value.dirs > 0 && samePath(destDir, src.path)) {
      await refresh(src, targetName); // Shift+F5: cursor on the new copy
    }
    await report(note, mode === "copy" ? "Couldn't copy" : "Couldn't move", arcFile ? "Extracted" : mode === "copy" ? "Copied" : "Moved", result);
  };
  if (queued) {
    // The background can't ask for a password: it is asked for now.
    try {
      if (arcFile && !await archives.unlock(arcFile)) return;
    } catch (err) {
      return flash(note, errText(err), true);
    }
    queue.add(label, work, finish, paths);
    return flash(note, queue.running ? `Queued: ${label}` : `${label} in the background`);
  }
  const result = arcFile ? await archives.runUnlocked(`${label}…`, arcFile, work, paths) : await runOp(`${label}…`, work, paths);
  if (result) await finish(result);
  return result;
}

/** Files from outside the panels (another program, the clipboard) as a stand-in for a panel and its items. */
async function outsideFiles(paths, folders = null) {
  folders ??= await call("folders_among", { paths });
  const items = paths.map((path, i) => ({ name: baseName(path), ext: "", path, isDir: folders[i] }));
  return { src: { path: sharedFolder(paths), arc: null, feed: null, marked: new Set() }, items };
}

const dragDrop = createDragDrop({
  call, listen, native: !DEMO && PLATFORM === "windows", panels, flash, parentDir,
  activate: (p) => activate(p.side),
  pathOf: (p, it) => itemFullPath(p, it),
  isArchive: (it) => settings.packer.archivesAsFolders && isArchiveName(fullName(it)),
  busy: () => dialogOpen() || popupOpen(),
  fixed: (p) => !p.feed && offDisk(p.path), // nothing that Explorer could take, or put here
  dragged: (p, it) => (isMarked(p, it) ? targets(p) : [it]),
  outside: outsideFiles,
  // Options > Misc > Confirmations: the F5 / F6 dialog first, or straight on.
  transfer: (mode, given) => transfer(mode, false, { ...given, sure: !settings.confirm.dragDrop }),
  remove: (items) => deleteItems(!settings.copy.toTrash, { items, sure: !settings.confirm.dropDelete }),
});

// ---------- Files on the Windows clipboard (Ctrl+C, Ctrl+X, Ctrl+V), shared with Explorer ----------

async function clipFiles(p, cut) {
  if (NOT_HERE.clipcopy) return flash(p, NOT_HERE.clipcopy, true);
  const items = targets(p);
  if (!items.length) return flash(p, "Put the cursor on a file or folder first");
  if (noDisk(p)) return flash(p, "To take files out of an archive or off a server, copy them (F5) to a folder first", true);
  try {
    await call("clipboard_put_files", { paths: items.map((it) => itemFullPath(p, it)), cut });
    flash(p, `${describeItems(items)} on the clipboard${cut ? ", to be moved" : ""}: Ctrl+V here or in Explorer`);
  } catch (err) {
    flash(p, errText(err), true);
  }
}

async function pasteFiles(p) {
  if (NOT_HERE.clippaste) return flash(p, NOT_HERE.clippaste, true);
  let got;
  try {
    got = await call("clipboard_files");
  } catch (err) {
    return flash(p, errText(err), true);
  }
  if (!got.paths.length) return flash(p, "There are no files on the clipboard");
  if (p.feed || offDisk(p.path)) return flash(p, "Open a folder on a disk to paste into first (F5 copies to a server)", true);
  const { src, items } = await outsideFiles(got.paths, got.folders);
  const here = p.arc ? [] : items.filter((it) => samePath(parentDir(it.path), p.path));
  const rest = items.filter((it) => !here.includes(it));
  if (here.length && got.cut && !rest.length) return flash(p, "The files are in this folder already");
  // Copies of files of this very folder: beside them, under free names.
  if (here.length && !got.cut) await duplicate(p, here);
  if (!rest.length) return;
  const result = await transfer(got.cut ? "move" : "copy", false, { src, note: p, items: rest, to: p.path, sure: true });
  if (got.cut && result?.ok && !result.value.cancelled) call("clipboard_done", { sequence: got.sequence }).catch(() => {});
}

async function duplicate(p, items) {
  const destDir = p.path;
  const names = freeNames(items.map((it) => ({ name: it.name, isDir: it.isDir })), p.entries.map(fullName));
  const paths = items.map((it) => it.path);
  const result = await runOp(`Copying ${describeItems(items)}…`, async () => {
    const total = { files: 0, dirs: 0, bytes: 0, skipped: 0, errors: [], moreErrors: 0, cancelled: false };
    for (let i = 0; i < items.length && !total.cancelled; i++) {
      const s = await call("transfer", { sources: [paths[i]], destDir, mode: "copy", overwrite: "ask", targetName: names[i], comments: settings.operation.copyComments, background: false });
      for (const k of ["files", "dirs", "bytes", "skipped", "moreErrors"]) total[k] += s[k] ?? 0;
      total.errors.push(...s.errors);
      total.cancelled = s.cancelled;
    }
    return total;
  }, [...paths, ...names.map((n) => joinPath(destDir, n))]);
  await refreshAll();
  if (result.ok && samePath(p.path, destDir)) await refresh(p, names[0]);
  await report(p, "Couldn't copy", "Copied", result);
}

// ---------- Files menu: Create Checksum File(s), Verify Checksums ----------

let lastSumAlgo = "sha256";

/** Files > Create Checksum File(s): one file for the marked items (folders: every file inside), or one per file. */
async function createChecksums() {
  const p = active();
  if (readOnly(p, "Creating checksums")) return;
  const items = targets(p);
  if (!items.length) return flash(p, "Put the cursor on a file or folder first");
  const from = p.feed ? p.feed.root : p.path;
  const base = items.length === 1 ? baseName(fullName(items[0])) : folderName(from);
  const choice = await checksumDialog({
    head: opHead(`Create checksums of ${describeItems(items)}`, from),
    dir: from, base, algo: lastSumAlgo, canEach: items.every((it) => !it.isDir), joinPath,
  });
  if (!choice) return;
  lastSumAlgo = choice.algo;
  const into = choice.into && resolvePath(from, choice.into);
  const paths = items.map((it) => itemFullPath(p, it));
  const overwrite = settings.confirm.overwrite ? "ask" : "replace";
  const result = await runOp(`Creating checksums of ${describeItems(items)}…`, () =>
    call("create_checksums", { req: { paths, algo: choice.algo, into }, overwrite }));
  await refreshAll();
  await report(p, "Couldn't create the checksums", "Checksums of", result);
}

/** Files > Verify Checksums: checks the files listed in the marked checksum files (or the cursor one). */
async function verifyChecksums() {
  const p = active();
  if (isFtp(p.path)) return void readOnly(p, "Verifying checksums");
  if (p.arc) return flash(p, "Verify the checksums outside the archive (unpack it first)", true);
  const files = targets(p).filter((it) => !it.isDir && SUM_EXTS.has((it.ext ?? "").toLowerCase())).map((it) => itemFullPath(p, it));
  if (!files.length) return flash(p, "Put the cursor on a checksum file (.md5, .sha1, .sha256, .sha512, .sfv) or mark some");
  const result = await runOp(`Verifying ${files.length === 1 ? baseName(files[0]) : `${files.length} checksum files`}…`, () =>
    call("verify_checksums", { files }));
  if (!result.ok) return ask({ title: "Couldn't verify", message: errText(result.error) });
  await showVerification({ v: result.value, title: `Verify checksums: ${files.length === 1 ? baseName(files[0]) : `${files.length} files`}` });
  focusPanel(p);
}

// ---------- Files menu: Split File, Combine Files ----------

let lastPartSize = "100 MB";

/** Files > Split File: the cursor file into numbered parts (name.001, …) and a .crc file, by default into the other panel. */
async function splitFile() {
  const p = active();
  if (readOnly(p, "Splitting")) return;
  const it = p.items[p.cursor];
  if (!it || it.up || it.isDir) return flash(p, "Put the cursor on the file to split");
  const o = other();
  const choice = await splitDialog({
    head: opHead(`Split "${fullName(it)}" (${fmtBytes(it.size)})`, p.feed ? p.feed.root : p.path),
    size: it.size,
    dest: destDirOf(p, o),
    partSize: lastPartSize, pickFolder,
    formatSize: fmtBytes,
  });
  if (!choice) return;
  lastPartSize = choice.typed;
  const destDir = resolvePath(realDir(p), choice.dest);
  const overwrite = settings.confirm.overwrite ? "ask" : "replace";
  const result = await runOp(`Splitting ${fullName(it)}…`, () =>
    call("split_file", { path: itemFullPath(p, it), destDir, partSize: choice.partSize, overwrite }));
  await refreshAll();
  await report(p, "Couldn't split the file", "Split into", result);
}

const PART_RE = /^(\d{3,}|crc)$/i;

/** Files > Combine Files: the parts the cursor file belongs to (name.001 … or name.crc), joined into the other panel's folder. */
async function combineFiles() {
  const p = active();
  if (readOnly(p, "Combining")) return;
  const it = p.items[p.cursor];
  if (!it || it.up || it.isDir || !PART_RE.test(it.ext ?? "")) {
    return flash(p, "Put the cursor on a part of a split file (name.001, name.002, … or name.crc)");
  }
  const o = other();
  const typed = (await ask({
    title: "Combine files",
    message: opHead(`Combine the parts of "${it.name}" into the folder:`, p.feed ? p.feed.root : p.path),
    input: destDirOf(p, o),
    pickFolder,
    buttons: [{ label: "Combine", kind: "primary" }, { label: "Cancel", value: null }],
  }))?.trim();
  if (!typed) return;
  const destDir = resolvePath(realDir(p), typed.replace(/^"(.*)"$/, "$1"));
  const overwrite = settings.confirm.overwrite ? "ask" : "replace";
  const result = await runOp(`Combining ${it.name}…`, () =>
    call("combine_files", { path: itemFullPath(p, it), destDir, overwrite }));
  await refreshAll();
  await report(p, "Couldn't combine the files", "Combined", result);
}

// ---------- Files menu: Encode File, Decode File ----------

let lastEncoding = { format: "mime", lines: "", bytes: "" };
let lastDecodeRename = false; // Decode's "Auto-rename decoded files" box, for this session

/**
 * Compare in the clash question of Encode and Decode: a file and its encoded text always
 * differ, so the encoded one is decoded first (into a temporary folder).
 */
const decodedPair = (encoding) => async (c) => {
  const plain = await call("decode_to_temp", { path: encoding ? c.target : c.source });
  const other = encoding ? c.source : c.target;
  const same = plain.find((path) => baseName(path).toLowerCase() === baseName(other).toLowerCase()) ?? (plain.length === 1 ? plain[0] : null);
  if (!same) throw new Error(`${encoding ? c.target : c.source} holds ${plain.length} files, none of them named ${baseName(other)}`);
  return encoding ? [same, other] : [other, same];
};

/** Files > Encode File: the marked files (or the cursor file) as MIME / Base64, UUE or XXE text, by default into the other panel. */
async function encodeFiles() {
  const p = active();
  if (readOnly(p, "Encoding")) return;
  const items = targets(p).filter((it) => !it.isDir);
  if (!items.length) return flash(p, "Put the cursor on a file to encode, or mark some (folders can't be encoded)");
  const o = other();
  const choice = await encodeDialog({
    head: opHead(`Encode ${describeItems(items)}`, p.feed ? p.feed.root : p.path),
    dest: destDirOf(p, o),
    ...lastEncoding, pickFolder,
    files: items.map((it) => ({ name: fullName(it), size: it.size })),
  });
  if (!choice) return;
  lastEncoding = { format: choice.format, lines: choice.lines, bytes: choice.bytes };
  const destDir = resolvePath(realDir(p), choice.dest);
  const overwrite = settings.confirm.overwrite ? "ask" : "replace";
  const result = await runOp(`Encoding ${describeItems(items)}…`, () =>
    call("encode_files", { paths: items.map((it) => itemFullPath(p, it)), destDir, format: choice.format, limit: choice.limit, overwrite }), null, decodedPair(true));
  if (result.ok && !result.value.cancelled && !result.value.errors.length) for (const it of items) p.marked.delete(fullName(it));
  await refreshAll();
  await report(p, "Couldn't encode", "Encoded", result);
}

/** Files > Decode File: every file encoded in the marked files (or the cursor file), by default into the other panel. */
async function decodeFiles() {
  const p = active();
  if (readOnly(p, "Decoding")) return;
  const items = targets(p).filter((it) => !it.isDir);
  if (!items.length) return flash(p, "Put the cursor on an encoded file (.b64, .uue, .xxe, a mail saved as .eml…), or mark some");
  const o = other();
  const choice = await decodeDialog({
    head: opHead(`Decode ${describeItems(items)} (MIME mail or Base64, UUE, XXE, BinHex)`, p.feed ? p.feed.root : p.path),
    dest: destDirOf(p, o),
    autoRename: lastDecodeRename, pickFolder,
  });
  if (!choice) return;
  lastDecodeRename = choice.autoRename;
  const destDir = resolvePath(realDir(p), choice.dest);
  const overwrite = choice.autoRename ? "rename" : settings.confirm.overwrite ? "ask" : "replace";
  const result = await runOp(`Decoding ${describeItems(items)}…`, () =>
    call("decode_files", { paths: items.map((it) => itemFullPath(p, it)), destDir, overwrite }), null, decodedPair(false));
  if (result.ok && !result.value.cancelled && !result.value.errors.length) for (const it of items) p.marked.delete(fullName(it));
  await refreshAll();
  await report(p, "Couldn't decode", "Decoded", result);
}

/** F8: to the Recycle Bin. Shift+F8: permanently, after a clearer warning. */
/** `given`: { items, sure }: these instead of the marked ones, and whether to skip the first question. */
async function deleteItems(permanent, given = null) {
  const p = active();
  const items = given?.items ?? targets(p);
  if (!items.length) return flash(p, "Put the cursor on a file or folder first");
  if (p.arc) return archives.remove(p, items);
  if (isFtp(p.path) && !p.feed) return ftp.remove(p, items);
  const what = describeItems(items);
  const ok = given?.sure || await ask({
    title: permanent ? "Delete permanently" : "Delete",
    message: opHead(permanent
      ? `Permanently delete ${what}? This can't be undone, not from the Journal either: nothing goes to the Recycle Bin.`
      : `Move ${what} to the Recycle Bin?`, p.path),
    detail: nameList(items),
    buttons: permanent
      ? [{ label: "Delete permanently", value: true, kind: "danger" }, { label: "Cancel", value: null }]
      : [{ label: "Delete", value: true, kind: "primary" }, { label: "Cancel", value: null }],
  });
  if (!ok) return;
  let paths = items.map((it) => joinPath(p.path, fullName(it)));

  // As in the original (Misc > Confirmations): folders with something inside get a second question.
  const dirPaths = items.filter((it) => it.isDir && it.kind !== "link").map((it) => joinPath(p.path, fullName(it)));
  const full = dirPaths.length && settings.confirm.nonEmpty
    ? await call("non_empty_dirs", { paths: dirPaths }).catch(() => [])
    : [];
  if (full.length) {
    const names = full.map((f) => f.split(/[\\/]/).pop());
    const choice = await ask({
      title: "Folders aren't empty",
      message: full.length === 1
        ? `"${names[0]}" isn't empty. Delete it with everything inside?`
        : `${full.length} folders aren't empty. Delete them with everything inside?`,
      detail: full.length > 1 ? names.slice(0, 20) : null,
      buttons: [
        { label: "Delete all", value: "all", kind: permanent ? "danger" : "primary" },
        { label: "Skip these folders", value: "skip" },
        { label: "Cancel", value: null },
      ],
    });
    if (!choice) return;
    if (choice === "skip") paths = paths.filter((path) => !full.includes(path));
    if (!paths.length) return flash(p, "Nothing deleted");
  }
  const result = await runOp(`Deleting ${what}…`, () => call("delete_entries", { paths, toTrash: !permanent, comments: settings.operation.copyComments }), paths);
  await refreshAll();
  await report(p, "Couldn't delete", permanent ? "Deleted" : "Moved to the Recycle Bin:", result);
}

/** F7 */
async function newFolder() {
  const p = active();
  if (isFtp(p.path) && !p.feed) return ftp.makeFolder(p);
  if (readOnly(p, "Creating folders")) return;
  const name = await ask({
    title: "New folder",
    message: `Create a folder in ${p.path}:`,
    input: "",
    buttons: [{ label: "Create", kind: "primary" }, { label: "Cancel", value: null }],
  });
  if (!name?.trim()) return;
  try {
    const first = await call("create_folder", { parent: p.path, name });
    await Promise.all([refresh(p, first), samePath(other().path, p.path) && refresh(other())]);
  } catch (err) {
    await ask({ title: "Couldn't create the folder", message: errText(err) });
  }
}

/** Shift+F4: new text file in the active folder, opened in the editor (an existing one just opens). */
async function newFile() {
  const p = active();
  if (readOnly(p, "Creating files")) return;
  const name = await ask({
    title: "New file",
    message: `Create (or open) a file in ${p.path}:`,
    input: "new.txt",
    select: [0, 3],
    buttons: [{ label: "Edit", kind: "primary" }, { label: "Cancel", value: null }],
  });
  if (!name?.trim()) return;
  try {
    const made = await call("create_file", { parent: p.path, name });
    await refresh(p, made);
    await call("edit_file", { path: joinPath(p.path, made), editor: settings.edit.editor });
  } catch (err) {
    await ask({ title: "Couldn't create the file", message: errText(err) });
  }
}

/** Shift+F6: renames in place, over the name (a dialog in result lists). */
async function renameItem() {
  const p = active();
  const it = p.items[p.cursor];
  if (it?.up) return editPath(p); // as in the original: Shift+F6 on [..] edits the folder path
  if (!isFtp(p.path) && readOnly(p, "Renaming")) return;
  if (!it) return flash(p, "Put the cursor on a file or folder first");
  if (!p.feed && renameInline(p, p.cursor)) return;
  const full = fullName(it);
  const newName = await ask({
    title: "Rename",
    message: `New name for "${full}":`,
    input: full,
    select: [0, it.isDir || !it.ext ? full.length : it.name.length],
    buttons: [{ label: "Rename", kind: "primary" }, { label: "Cancel", value: null }],
  });
  await applyRename(p, it, newName);
}

// ---------- Rename in place (Shift+F6, or a second click on the name) ----------

const CLICK_RENAME_MS = 500; // longer than a double-click, which then opens the item instead
let clickRenameArmed = false;
let clickRenameTimer = 0;
let inlineRename = null; // { p, cancel } while a rename field is open

function cancelClickRename() {
  clearTimeout(clickRenameTimer);
  clickRenameTimer = 0;
  clickRenameArmed = false;
}

const inRenameBox = (e) => !!e.target.closest?.(".inline-rename");

/**
 * Opens a text field over row `i`'s name (and extension column), with the name part selected.
 * Enter or clicking elsewhere renames, Esc cancels. Returns false when it can't be shown here.
 */
function renameInline(p, i) {
  const it = p.items[i];
  const row = rowEl(p, i);
  const nameCell = row?.querySelector(".name");
  if (!it || it.up || !nameCell || p.feed) return false;
  if (!isFtp(p.path) && readOnly(p, "Renaming")) return true;
  inlineRename?.cancel();
  const full = fullName(it);
  const extCell = row.querySelector(".ext");
  const right = p.view !== "brief" && extCell?.offsetWidth ? extCell.offsetLeft + extCell.offsetWidth : nameCell.offsetLeft + nameCell.offsetWidth;
  const input = el("input", { type: "text", className: "inline-rename", value: full, spellcheck: false, autocomplete: "off" });
  input.setAttribute("aria-label", `New name for ${full}`);
  input.style.left = `${nameCell.offsetLeft - 3}px`;
  if (p.grid) input.style.top = `${nameCell.offsetTop}px`;
  input.style.width = `${Math.max(right - nameCell.offsetLeft + 6, 120)}px`;
  row.classList.add("renaming");
  row.append(input);
  input.focus();
  input.setSelectionRange(0, it.isDir || !it.ext ? full.length : it.name.length);
  let done = false;
  const finish = (go) => {
    if (done) return;
    done = true;
    inlineRename = null;
    const typed = input.value;
    input.remove();
    row.classList.remove("renaming");
    if (p.side === activeSide) focusPanel(p);
    if (go) applyRename(p, it, typed);
  };
  inlineRename = { p, cancel: () => finish(false) };
  input.addEventListener("keydown", (e) => {
    e.stopPropagation(); // typing here never reaches the panels or the command line
    if (e.key === "Enter") {
      e.preventDefault();
      finish(true);
    } else if (e.key === "Escape") {
      e.preventDefault();
      finish(false);
    }
  });
  // Clicking elsewhere renames, as in Explorer; a field taken away by a redraw renames nothing.
  input.addEventListener("blur", () => finish(input.isConnected));
  return true;
}

/** Renames `it` in panel `p` to `newName` (nothing when empty or unchanged). */
async function applyRename(p, it, newName) {
  const full = fullName(it);
  if (!newName?.trim() || newName === full) return;
  try {
    const finalName = isFtp(p.path) && !p.feed ? await ftp.rename(p, it, newName.trim())
      : await call("rename_entry", { path: joinPath(p.path, full), newName, comments: settings.operation.copyComments });
    p.marked.delete(full);
    await Promise.all([refresh(p, finalName), samePath(other().path, p.path) && refresh(other())]);
  } catch (err) {
    await ask({ title: "Couldn't rename", message: errText(err) });
  }
}

/** F3: the built-in viewer (Lister), reading only what is on screen. */
async function viewItem() {
  const p = active();
  const it = p.items[p.cursor];
  if (!it || it.up) return;
  if (it.isDir) return flash(p, "F3 shows files. Press Enter to open a folder, or Space to see its size.");
  try {
    const file = await viewTarget(p, it);
    const own = commandFor(settings.associations.list, fullName(it), "view");
    if (own) return void (await call("open_with_command", { path: file.path, command: own }));
    // Options > Edit/View: only when an external viewer program is set; by default F3 uses
    // the built-in viewer (viewer.js), which starts no other program.
    if (settings.edit.viewer.trim()) {
      await call("edit_file", { path: file.path, editor: settings.edit.viewer });
      return flash(p, `Opened ${fullName(it)} in ${settings.edit.viewer.trim()}`);
    }
    // Its own window (several can be open; Alt+Tab between them and the panels). The browser
    // demo, which has no windows, shows it over the panels instead.
    if (!DEMO) {
      try {
        const label = await call("open_viewer_window", { file, place: settings.listerWindow });
        viewerWindows.set(label, p.side);
        return;
      } catch (err) {
        console.warn("Viewer window failed, showing the viewer over the panels:", err);
      }
    }
    await openViewer({ call, file, navigate: (dir) => viewNeighbour(p, dir), wheelLines: settings.viewer.wheelLines });
  } catch (err) {
    flash(p, errText(err), true);
  }
}

/** What F3 reads for an entry: the file itself, or inside a zip a copy extracted to a temp folder. */
async function viewTarget(p, it) {
  const whole = joinPath(p.path, fullName(it));
  const title = isFtp(whole) ? ftpShown(whole) : whole;
  const path = noDisk(p) ? await tempCopy(p, it) : title;
  if (!path) throw new Error(p.arc ? `${p.arc.file} needs a password` : "Cancelled");
  return { path, title };
}

/**
 * N / P in the viewer: the next / previous file in the panel. The panel cursor moves with it,
 * so closing the viewer leaves the cursor on the file last shown.
 */
async function viewNeighbour(p, dir, from = p.cursor) {
  for (let i = from + dir; i >= 0 && i < p.items.length; i += dir) {
    const it = p.items[i];
    if (it.up || it.isDir) continue;
    setCursor(p, i);
    try {
      return await viewTarget(p, it);
    } catch (err) {
      flash(p, errText(err), true);
      return null;
    }
  }
  return null;
}

/** F4: opens the file in the text editor. */
async function editItem() {
  const p = active();
  const it = p.items[p.cursor];
  if (!it || it.up || it.isDir) return flash(p, "Put the cursor on a file to edit it");
  if (!isFtp(p.path) && readOnly(p, "Editing")) return;
  try {
    const own = commandFor(settings.associations.list, fullName(it), "edit");
    const path = isFtp(p.path) ? await ftp.edit(p, it) : joinPath(p.path, fullName(it));
    if (!path) return;
    const msg = own ? await call("open_with_command", { path, command: own }) : await call("edit_file", { path, editor: settings.edit.editor });
    flash(p, msg || `Opened ${fullName(it)} in the editor`);
  } catch (err) {
    flash(p, errText(err), true);
  }
}

/** Files > Calculate Occupied Space: total size of the marked items (or the cursor item). */
async function calcSpace() {
  const p = active();
  if (readOnly(p, "Calculating space")) return;
  const items = targets(p);
  if (!items.length) return flash(p, "Nothing selected");
  flash(p, "Calculating occupied space…");
  try {
    let total = { files: 0, dirs: 0, bytes: 0, unreadable: 0 };
    for (const it of items) {
      const r = await call("dir_size", { paths: [joinPath(p.path, fullName(it))] });
      if (it.isDir) p.sizes.set(fullName(it), r.bytes);
      total = { files: total.files + r.files, dirs: total.dirs + r.dirs, bytes: total.bytes + r.bytes, unreadable: total.unreadable + r.unreadable };
    }
    p.flashing = false;
    render(p);
    await ask({
      title: "Occupied space",
      message: `${describeItems(items)}: ${numFmt.format(total.bytes)} bytes (${fmtBytes(total.bytes)}) in ${numFmt.format(total.files)} file(s) and ${numFmt.format(total.dirs)} folder(s).`
        + (total.unreadable ? ` ${total.unreadable} item(s) couldn't be read and aren't counted.` : ""),
    });
  } catch (err) {
    flash(p, errText(err), true);
  }
}

async function runSimple(p, cmd, args, ok) {
  try {
    const msg = await call(cmd, args);
    if (msg || ok) flash(p, msg || ok);
  } catch (err) {
    flash(p, errText(err), true);
  }
}

async function openDesktop(p) {
  try {
    load(p, await call("special_dir", { name: "desktop" }));
  } catch (err) {
    flash(p, errText(err), true);
  }
}

async function quit() {
  await flushSettings(); // panels and history are saved before the app closes
  runSimple(active(), "exit_app", {});
}

// ---------- Theme ----------

/** Theme, visible regions (Options > Layout), file-list font and colours (Options > Color). */
function applyAppearance() {
  applyTheme(settings.colors.mode);
  applyColors(settings.colors, settings.otherColors);
  fileColor = fileColorizer(settings.fileColors);
  const L = settings.layout;
  const b = document.body.classList;
  b.toggle("no-drive-combo", !L.driveCombo);
  b.toggle("raised", !L.flat);
  if (panels.left) driveBars.build();
  b.toggle("no-path", !L.path);
  b.toggle("no-path-buttons", !L.pathButtons);
  for (const p of Object.values(panels)) if (p.path || p.feed) renderPath(p); // breadcrumbs on or off
  b.toggle("no-columns", !L.columns);
  b.toggle("no-status", !L.status);
  b.toggle("no-cmdline", !L.cmdline);
  b.toggle("no-fkeys", !L.fkeys);
  b.toggle("no-ext", !settings.display.extColumn);
  b.toggle("no-icons", !settings.display.icons);
  winIcons.refresh();
  applyFont(settings.font, settings.density, settings.display.iconSize);
  columnView.refresh();
  for (const p of Object.values(panels)) if (p.view === "brief" && p.listEl) layoutBrief(p);
}

/**
 * Options > Font: the family and sizes from settings.toml [font] and the heights from
 * [density] become the CSS tokens every component uses (styles.css, top): by default 11.5 px
 * type, 17 px rows and 20 px bars, as compact as the original. Kept in localStorage too, so
 * theme-boot.js paints the first frame in the right size.
 */
function applyFont(font, density, iconSize) {
  const vars = fontVars(font, density, iconSize);
  const root = document.documentElement.style;
  for (const [token, value] of Object.entries(vars)) root.setProperty(token, value);
  try {
    localStorage.setItem("catamaran.bootFont", JSON.stringify(vars));
  } catch {
    // No storage: the defaults on the first frame.
  }
}

/**
 * The CSS tokens for the font and density settings (bad values: the defaults, as settings.rs
 * does). Rows and bars are never lower than their font and icons need; every bar follows the bar height.
 */
function fontVars(font = {}, density = {}, iconSize = 16) {
  const halfStep = (v, min, max, d) => (Number.isInteger(v * 2) && v >= min && v <= max ? v : d);
  const whole = (v, min, max, d) => (Number.isInteger(v) && v >= min && v <= max ? v : d);
  const size = halfStep(font?.size, 9, 20, 11.5);
  const list = halfStep(font?.list_size, 9, 24, 11.5);
  const family = typeof font?.family === "string" ? font.family.trim().replace(/\s+/g, " ") : "";
  const okFamily = family.length > 0 && family.length <= 64 && /^[\p{L}\p{N} ._-]+$/u.test(family);
  const icon = whole(iconSize, 16, 48, 16);
  const row = Math.max(whole(density?.row_height, 14, 40, 17), Math.ceil(list * 1.3), icon > 16 && settings.display.icons ? icon + 1 : 0);
  const bar = Math.max(whole(density?.bar_height, 16, 40, 20), Math.ceil(size * 1.5));
  return {
    "--ui-font-family": `${okFamily ? `"${family}", ` : ""}"Segoe UI", system-ui, sans-serif`,
    "--ui-font-size": `${size}px`,
    "--list-font": `${list}px`,
    "--row-h": `${row}px`,
    "--icon": `${icon}px`,
    "--bar-h": `${bar}px`,
    "--menubar-h": `${bar}px`,
    "--toolbar-h": `${bar + 6}px`,
    "--drive-h": `${bar + 2}px`,
  };
}

/** Apply / OK in the Options dialog: take the edited options and redraw everything they affect. */
/** keep false: only in the window, nothing written to the settings file (the setup assistant's preview). */
function applySettings(next, keep = true) {
  if (JSON.stringify(next.thumbs) !== JSON.stringify(settings.thumbs)) thumbs.clear();
  for (const key of OPTION_KEYS) if (key in next) settings[key] = next[key];
  if ("language" in next) {
    applyLanguage().then((ok) => ok || flash(active(), "The language file can't be read", true));
  }
  if ("plugins" in next) {
    usePlugins();
    ftp.pluginsChanged();
  }
  applyAppearance();
  buildButtonBars();
  for (const p of Object.values(panels)) {
    viewClasses(p);
    p.grid = null;
    if (settings.autoSwitch.on && !p.feed && p.path) autoSwitchMode(p);
    rebuild(p, currentName(p), p.cursor);
    renderTabs(p);
    if (settings.refresh.watch && !p.arc && !DEMO) watchFolder(p);
  }
  separateTrees.replant();
  spaceMap?.pane.relayout();
  recheckSpaceMap();
  syncButtons();
  updatePrompt();
  if (keep) saveSettings();
}

// ---------- Phone link (share-text.js, sharedialog.js; Rust share.rs) ----------

// The running share as the chip in the top bar shows it. A click on the chip stops it.
const phone = { chip: document.querySelector(".share-chip"), status: null, timer: null };

/** The share started, changed or stopped (null). ended: it stopped by itself. */
function phoneChanged(status, ended = false) {
  const was = !!phone.status;
  phone.status = status?.on ? status : null;
  phone.chip.hidden = !phone.status;
  phone.chip.textContent = chipText(phone.status);
  phone.chip.title = chipTitle(phone.status);
  if (!!phone.status !== was) {
    clearInterval(phone.timer);
    phone.timer = phone.status ? setInterval(phonePoll, 5000) : null;
  }
  if (ended && was) flash(active(), "Sharing with the phone stopped: no request for a while");
}

async function phonePoll() {
  try {
    const now = await call("share_status", { qr: false });
    phoneChanged(now.on ? now : null, now.ended);
  } catch {
    // Asked again at the next tick.
  }
}

/** Net > Share with Phone. */
async function showPhoneShare() {
  const p = active();
  let status = null;
  try {
    status = await call("share_status", { qr: true });
  } catch {
    // Shown as not sharing.
  }
  phoneChanged(status?.on ? status : null);
  openShare({ call, status, folder: p.feed || noDisk(p) ? "" : p.path, options: settings.share, pickFolder, onChange: phoneChanged });
}

async function stopPhoneShare() {
  if (!phone.status) return flash(active(), "Nothing is shared with a phone");
  try {
    await call("share_stop");
  } catch {
    // It is gone either way.
  }
  phoneChanged(null);
  flash(active(), "Sharing with the phone stopped");
}

phone.chip.addEventListener("click", stopPhoneShare);

// ---------- Setup assistant (setup.js, setupdialog.js) ----------

// While the assistant is open: puts back what it changed (the window closing counts as Cancel).
let setupUndo = null;

/** Help > Setup Assistant, and by itself at the very first start (firstRun). */
async function showSetup(firstRun = false) {
  if (setupUndo) return;
  const before = setupBackup(settings);
  setupUndo = () => Object.assign(settings, structuredClone(before));
  let mcp = null;
  try {
    mcp = await call("mcp_program");
  } catch {
    // The page then shows the bare program name.
  }
  const tcImport = { on: false };
  const kept = await openSetup({
    tcImport,
    state: () => setupState(settings),
    choose: (what, value) => {
      const change = setupChange(settings, what, value);
      if (change) applySettings(change, false); // shown at once, written only by Finish
    },
    mcp,
    firstRun,
  });
  setupUndo = null;
  if (!kept) applySettings(structuredClone(before), false);
  if (!kept && !firstRun) return; // Cancel: nothing changed, nothing written
  settings.setupDone = true; // the first start's Cancel only notes that it was shown
  saveSettings();
  if (kept && tcImport.on) showTcImport();
}

/**
 * Configuration > Import from Total Commander…: the user picks Total Commander's settings
 * file, sees what Catamaran can take from it (tcimport.js) and ticks what is wanted. The file
 * is read by the backend (core tcimport.rs) only when the dialog's Read button is pressed.
 */
async function showTcImport() {
  let usual = "";
  try {
    usual = await call("tc_import_usual");
  } catch {
    // The dialog then shows no usual place.
  }
  const changes = await openTcImport({
    read: (path) => call("tc_import_read", { path }),
    usual,
    pick: (title) => call("pick_file", { title }).catch((err) => (flash(active(), errText(err), true), null)),
    plan: (found) => planImport(found, settings, COMMANDS),
    formatSize: fmtBytes,
    errText,
  });
  if (!changes || !Object.keys(changes).length) return;
  const before = { hotlist: hotlistFolders(settings.hotlist).length, startMenu: settings.startMenu.filter((e) => e.command).length, keys: Object.keys(settings.keys ?? {}).length, cmdHistory: settings.cmdHistory.length };
  for (const key of ["hotlist", "startMenu", "buttonBar", "keys", "cmdHistory", "showHidden"]) if (key in changes) settings[key] = changes[key];
  if ("buttonBar" in changes) buildButtonBars();
  if ("cmdHistory" in changes) fillCmdHistory();
  if ("showHidden" in changes) {
    for (const p of Object.values(panels)) rebuild(p, currentName(p), p.cursor);
    recheckSpaceMap();
  }
  syncButtons();
  saveSettings();
  const done = [
    "hotlist" in changes ? `${hotlistFolders(settings.hotlist).length - before.hotlist} hotlist folders` : "",
    "startMenu" in changes ? `${settings.startMenu.filter((e) => e.command).length - before.startMenu} Start menu entries` : "",
    "buttonBar" in changes ? "the button bar" : "",
    "keys" in changes ? `${Object.keys(settings.keys).length - before.keys} shortcuts` : "",
    "cmdHistory" in changes ? `${settings.cmdHistory.length - before.cmdHistory} command lines` : "",
    "showHidden" in changes ? "hidden files setting" : "",
  ].filter(Boolean);
  flash(active(), `Imported from Total Commander: ${done.join(", ")}`);
}

/** page: the id of the page to open on; key: the settings path of a row to bring into sight. */
function showOptions(page, key) {
  openOptions({ settings, keys: OPTION_KEYS, onApply: applySettings, commands: COMMANDS, startPage: page, key, unavailable: unavailableOptions(PLATFORM) });
}

const PALETTE_RECENT = 10;

/**
 * Ctrl+Shift+P: one box that finds commands, Options rows, hotlist folders and the active
 * panel's recent folders (palette.js). The list is put together when the box opens.
 */
/** What the journal's dialogs need from the window. After an undo both panels are reread. */
const journalHost = () => ({ call, ask, formatDate, after: () => refreshAll() });

/** Commands > Journal: the list of file operations, each with Undo (journal.js). */
function showJournal() {
  return openJournal(journalHost());
}

/** Ctrl+Shift+Z: undoes the newest operation that can still be undone, after a question. */
async function undoLast() {
  let entries;
  try {
    entries = await call("journal_list");
  } catch (err) {
    return flash(active(), errText(err), true);
  }
  // (an entry undone in part stays in the list; the key goes for whole operations only)
  const last = entries.find((e) => e.state === "done" && e.open > 0);
  if (!last) return flash(active(), "Nothing to undo (Commands > Journal lists what was done)");
  const report = await undoEntry(last, journalHost());
  if (report && !report.left) flash(active(), `Undone: ${report.undone} step(s)`);
}

function showPalette() {
  const p = active();
  const schema = buildSchema({ pages: PAGES, colorFields: COLOR_FIELDS, commands: COMMANDS });
  const recentFolders = [...p.back].reverse().filter((path) => !samePath(path, p.path)).slice(0, 20);
  const entries = buildEntries({ schema, hotlist: hotlistFolders(settings.hotlist).map((e) => e.path), recentFolders, keys: settings.keys, skip: ["palette"] });
  openPalette({
    entries,
    recent: settings.paletteRecent,
    onPick(entry) {
      settings.paletteRecent = [entry.id, ...settings.paletteRecent.filter((id) => id !== entry.id)].slice(0, PALETTE_RECENT);
      saveSettings();
      if (entry.command) {
        COMMANDS[entry.command]?.[2]();
        syncButtons();
      } else if (entry.path) {
        load(active(), entry.path);
      } else if (entry.pageId) {
        showOptions(entry.pageId, entry.key);
      }
    },
  });
}

/** Configuration > Button Bar… / Button Bar 2 (Vertical)…: which commands a bar shows. */
async function editBar(key) {
  const defaults = key === "buttonBar" ? DEFAULT_BUTTON_BAR : DEFAULT_BUTTON_BAR2;
  const next = await openBarEditor({
    title: key === "buttonBar" ? "Change button bar" : "Change button bar 2 (vertical)",
    commands: COMMANDS,
    icon,
    current: Array.isArray(settings[key]) ? settings[key] : defaults,
    defaults,
  });
  if (!next) return;
  settings[key] = next;
  buildButtonBars();
  syncButtons();
  saveSettings();
}

/**
 * Shows `theme`: "light", "dark", or "system" to follow the Windows setting (the default, as
 * the original). The CSS tokens switch through color-scheme, so nothing needs redrawing. Also kept
 * in localStorage for theme-boot.js (so the next start paints in the right theme at once) and
 * passed to the window, so the title bar matches.
 */
function applyTheme(theme) {
  const valid = theme === "light" || theme === "dark" ? theme : null;
  if (valid) document.documentElement.dataset.theme = valid;
  else delete document.documentElement.dataset.theme;
  try {
    if (valid) localStorage.setItem("catamaran.bootTheme", valid);
    else localStorage.removeItem("catamaran.bootTheme");
  } catch {
    // Only a start-up hint; settings.toml stays the real setting.
  }
  if (!DEMO) window.__TAURI__.window.getCurrentWindow().setTheme(valid).catch(() => {});
}

/** Configuration > Light / Dark / System: applies at once and is saved (Options > Color > Dark mode). */
function setTheme(theme) {
  settings.colors.mode = theme === "light" || theme === "dark" ? theme : "system";
  applyTheme(settings.colors.mode);
  syncButtons();
  saveSettings();
}

/** The theme on screen now ("light" or "dark"), also when following Windows. */
const effectiveTheme = () => effectiveMode(settings.colors.mode);

/** Configuration > Dark ↔ Normal and the button bar's moon: switch to the other one. */
function toggleTheme() {
  setTheme(effectiveTheme() === "dark" ? "light" : "dark");
}

// ---------- Help ----------

const KEY_HELP = [
  ["Up / Down, PgUp / PgDn, Home / End", "Move the cursor"],
  ["Enter", "Open folder, go up on [..], or open file"],
  ["Backspace, Ctrl+PgUp", "Parent folder"],
  ["Ctrl+\\", "Drive root"],
  ["Tab", "Switch panel"],
  ["Insert / Space", "Mark or unmark (Space also sizes folders)"],
  ["Shift+Up / Down, Ctrl+click, Shift+click", "Mark while moving, toggle, range"],
  ["Shift+Home / End / PgUp / PgDn", "Mark from the cursor to there"],
  ["Right mouse button", "Windows context menu (Shift: extended menu). In right-button marking mode (Options > Operation): mark or unmark, drag to mark several, hold to open the context menu"],
  ["Shift+F10 / Menu key", "Windows context menu for the cursor item or the marked items"],
  ["Letters", "Type into the command line. Enter runs it in the active folder (Shift+Enter keeps the window open), cd changes folder, Esc clears"],
  ["Ctrl+Enter / Ctrl+Shift+Enter", "Cursor item's name / full path into the command line"],
  ["Ctrl+Alt+letters", "Quick search: jump to names starting with the typed text; Up/Down for the next match"],
  ["Ctrl+Left / Ctrl+Right", "Open the folder under the cursor in the left / right panel"],
  ["Alt+F1 / Alt+F2", "Drive list of the left / right panel"],
  ["Ctrl+H", "Show or hide hidden and system files"],
  ["Alt+Down", "Folder history of the active panel (also the ▾ button)"],
  ["Ctrl+D", "Directory hotlist: favourite folders in submenus, add or remove the current one, Configure… (also the * button)"],
  ["Num + / Num - / Num *", "Select group, unselect group, invert"],
  ["F3 / F4", "View / edit file"],
  ["F5 / F6", "Copy / move to the other panel (edit the target to give one item a new name); asks per file when a name exists"],
  ["Shift+F5", "Copy within this folder under a new name"],
  ["Shift+F4", "New text file, opened in the editor"],
  ["Shift+F6", "Rename"],
  ["Enter / Ctrl+PgDn on a .zip, .7z or .rar", "Open the archive like a folder; F5 extracts, F3 views, Enter opens a file"],
  ["Ctrl+T / Ctrl+W", "New folder tab / close tab (double-click or middle-click a tab closes it too)"],
  ["Ctrl+Tab / Ctrl+Shift+Tab", "Next / previous folder tab"],
  ["Ctrl+Up", "Open the folder under the cursor in a new tab"],
  ["F7", "New folder"],
  ["F8 or Del / Shift+F8", "Delete to Recycle Bin / permanently"],
  ["Ctrl+R", "Reread both panels"],
  ["Ctrl+U", "Swap panels"],
  ["Ctrl+F3 … Ctrl+F7", "Sort by name, extension, time, size, unsorted"],
  ["Ctrl+F10 / F11 / F12", "All files, programs, custom filter"],
  ["Alt+Left / Alt+Right", "Back / forward"],
  ["Shift+F2", "Compare folders"],
  ["Click a folder in the path header", "Go to that parent folder"],
  ["Ctrl+L, Shift+F6 on [..], Ctrl+Shift+D, or click the path's end", "Edit the folder path: copy it, paste or type another, Enter goes there, Esc cancels"],
  ["Alt+F7", "Search: file masks, start folder, text inside files, archives, size, date, attributes, duplicates; Go to file or Feed to listbox"],
  ["Alt+Shift+F7", "Search in a window of its own: the panels stay free meanwhile"],
  ["Alt+F10", "CD Tree: pick a folder from a tree"],
  ["Ctrl+B", "Branch View: every file of this folder and its subfolders in one list"],
  ["Ctrl+I", "Target = Source: the other panel shows this folder"],
  ["Ctrl+F1 / Ctrl+F2 / Ctrl+F8", "Brief / Full / Tree view"],
  ["Ctrl+F9", "Print the contents of the file under the cursor, or of the marked files"],
  ["Ctrl+Shift+F8", "Separate tree beside the panels: one, one for each panel, none"],
  ["Ctrl+Shift+F1", "Thumbnail View: small pictures of the files"],
  ["Ctrl+Shift+F2", "Comments view: names with their comments (descript.ion)"],
  ["Shift+F1", "Custom columns: pick one of your column sets (Options > Custom columns)"],
  ["Drag a border between two column titles", "Column widths (Options > Tabstops/Data Formats)"],
  ["Ctrl+Z", "Edit the comment of the item under the cursor"],
  ["Ctrl+Q", "Quick View panel: the other panel shows the file under the cursor"],
  ["Ctrl+Shift+V", "Review panel: the other panel shows the item under the cursor as it is meant to be read"],
  ["Ctrl+Shift+X", "Review panel: differences against the file of the same name in the other folder"],
  ["Ctrl+Shift+Down / Up", "Review panel: scroll a page"],
  ["Ctrl+Shift+P", "Command palette: type to find a command, an option or a folder; Enter runs it"],
  ["Ctrl+Shift+Z", "Undo the last file operation (Commands > Journal lists them all)"],
  ["Ctrl+Alt+1 … 9", "Switch to a workspace (Commands > Workspaces saves the tabs and folders open now under a name)"],
  ["Ctrl+C / Ctrl+X / Ctrl+V", "Files to and from the clipboard, also with Explorer"],
  ["Drag files with the left button", "Copy them (Shift: move) to a folder, the other panel, a tab, another program; onto F8: delete"],
  ["Alt+F5 / Alt+F9", "Pack into a zip / unpack zips"],
  ["Ctrl+M", "Multi-Rename Tool"],
  ["Ctrl+F / Ctrl+N / Ctrl+Shift+F", "FTP: connect, new connection, disconnect"],
  ["Ctrl+E", "Go to the command line"],
  ["Alt+Enter", "Properties (Windows' own Properties window)"],
  ["In the viewer: 1–8", "Text, binary, hex, image, web page (no scripts), Unicode, UTF-8, Explorer's preview"],
  ["In the viewer: A / S", "Windows or DOS charset; the same key again: as found"],
  ["In the viewer: Ctrl+C / Ctrl+A / Ctrl+P", "Copy the selection (drag with the mouse), select all, print"],
  ["In the viewer: + / - / F, Ctrl+wheel", "Image size: larger, smaller, fit to the window; drag moves the picture"],
  ["F3 in the viewer window", "Esc or Q closes that viewer window only"],
  ["F10 or Alt", "Menu bar"],
];

function showKeys() {
  const table = el("table", { className: "keys" },
    ...KEY_HELP.map(([k, what]) => el("tr", {}, el("th", { textContent: k }), el("td", { textContent: what }))));
  ask({ title: "Keyboard", message: table, wide: true });
}

async function about() {
  let version = "";
  try {
    version = DEMO ? "demo" : await window.__TAURI__.app.getVersion();
  } catch {
    // Version is only decoration here.
  }
  ask({
    title: "About Catamaran",
    message: `Catamaran ${version}\n${t("An open-source dual-pane file manager built with Rust and Tauri.")}\n\n${t("Copyright © 2026 Lean-Link and the Catamaran contributors.")}\n${t("Free software under the MIT or the Apache 2.0 licence, as you prefer. It comes without warranty.")}`,
  });
}

// ---------- Menus (structure as in Total Commander; greyed items aren't built) ----------

function menuSpec() {
  const P = active;
  const on = (label, key, run, extra = {}) => ({ label, key, run, ...extra });
  const off = (label, key = "", extra = {}) => ({ label, key, ...extra });
  // An item that needs Windows: elsewhere it is greyed out, with the reason as its tooltip.
  const win = (id, item) => (NOT_HERE[id] ? off(item.label, item.key, { mnemonic: item.mnemonic, title: NOT_HERE[id] }) : item);
  const sortItem = (label, key, by) => on(label, key, () => setSort(P(), by), { checked: () => P().sort.by === by });
  return [
    { label: "Files", mnemonic: "F", items: [
      on("Change Attributes…", "", changeAttributes), on("Pack…", "Alt+F5", () => archives.pack()), on("Unpack Specific Files…", "Alt+F9", archives.unpack),
      // Access letters as in TC's Files menu. (TC gives Properties the "." of its "...": our label
      // ends in "…", so Properties keeps P, shared with Pack.)
      on("Test Archive(s)", "Alt+Shift+F9", archives.test, { mnemonic: "i" }),
      on("Compare By Content…", "", compareByContent, { mnemonic: "y" }), win("associate", on("Associate With…", "", associateWith)),
      on("Internal Associations…", "", internalAssociations, { mnemonic: "l" }), on("Properties…", "Alt+Enter", () => showProperties()),
      on("Calculate Occupied Space…", "", calcSpace, { mnemonic: "O" }),
      on("Multi-Rename Tool…", "Ctrl+M", multiRename, { mnemonic: "R" }),
      on("Edit Comment…", "Ctrl+Z", () => editComment(), { mnemonic: "n" }), { label: "Print", mnemonic: "t", items: [
        on("File List…", "", printing.list), on("File List With Subfolders…", "", printing.tree, { mnemonic: "s" }),
        on("File Contents…", "Ctrl+F9", printing.contents, { mnemonic: "C" }),
      ] },
      "-",
      on("Split File…", "", splitFile), on("Combine Files…", "", combineFiles, { mnemonic: "m" }),
      on("Encode File…", "", encodeFiles), on("Decode File…", "", decodeFiles),
      on("Create Checksum File(s)…", "", createChecksums, { mnemonic: "h" }), on("Verify Checksums…", "", verifyChecksums),
      "-",
      on("Quit", "Alt+F4", quit),
    ] },
    { label: "Mark", mnemonic: "M", items: [
      on("Select Group…", "Num +", () => selectGroup(P(), true)),
      on("Unselect Group…", "Num -", () => selectGroup(P(), false)),
      on("Select All", "Ctrl+Num +", () => selectAll(P())),
      on("Unselect All", "Ctrl+Num -", () => unselectAll(P())),
      on("Invert Selection", "Num *", () => invertSelection(P())),
      on("Select All With Same Extension", "Alt+Num +", () => selectSameExt(P())),
      "-",
      on("Save Selection", "", () => saveSelection(P())),
      on("Restore Selection", "Num /", () => restoreSelection(P())),
      on("Save Selection to File…", "", () => saveSelectionToFile(P())), on("Load Selection from File…", "", () => loadSelectionFromFile(P())),
      "-",
      on("Copy Selected Names to Clipboard", "", () => copyNames(P(), false, false)),
      on("Copy Names With Path to Clipboard", "", () => copyNames(P(), true, false)),
      on("Copy Names With All Details to Clipboard", "", () => copyNames(P(), false, true)),
      on("Copy Names With Path and Details to Clipboard", "", () => copyNames(P(), true, true)),
      "-",
      on("Compare Directories", "Shift+F2", compareDirs), on("Mark Newer, Hide Same Files", "", markNewerHideSame),
    ] },
    // Same items and order as the original's Commands menu (observed 2026-12-06). Greyed items
    // aren't built.
    { label: "Commands", mnemonic: "C", items: [
      on("CD Tree…", "Alt+F10", cdTree),
      on("Search…", "Alt+F7", openSearchDialog),
      on("Search in Separate Process…", "Alt+Shift+F7", openSearchWindow),
      win("volumelabel", on("Volume Label…", "", volumeLabel)),
      on("System Information…", "", systemInfo),
      on("Synchronize Dirs…", "", syncDirs),
      on("Directory Hotlist", "Ctrl+D", () => showHotlist(P())),
      on("Go Back", "Alt+Left", () => goBack(P())),
      "-",
      on("Open Command Prompt Window", "", () => runSimple(P(), "open_terminal", { path: realDir(P()) })),
      "-",
      on("Branch View (With Subdirs)", "Ctrl+B", () => branchView(P()), { checked: () => !!P().feed?.branch }),
      on("Open Desktop Folder", "", () => openDesktop(P())),
      on("Background Transfer Manager…", "", () => queue.openManager()),
      "-",
      on("Source ↔ Target", "Ctrl+U", swapPanels),
      on("Target = Source", "Ctrl+I", targetEqualsSource),
      "-",
      on("Command Palette…", "Ctrl+Shift+P", () => showPalette()), // Catamaran's own, not in the original
      on("Journal…", "", () => showJournal()), on("Undo Last Operation", "Ctrl+Shift+Z", () => undoLast()),
      { label: "Workspaces", items: () => [
        ...settings.workspaces.map((w, i) => ({ ...on(w.name, keyOf(i), () => switchWorkspace(i)), label: w.name })),
        ...(settings.workspaces.length ? ["-"] : []),
        on("Save Current As…", "", () => saveWorkspaceAs()), on("Manage Workspaces…", "", () => showWorkspaces()),
      ] },
    ] },
    { label: "Net", mnemonic: "N", items: [
      win("netconnect", on("Network Connections…", "", () => netDialog("net_connect_dialog"))),
      win("netdisconnect", on("Disconnect Network Drives…", "", () => netDialog("net_disconnect_dialog"))),
      win("netshare", on("Share Current Directory…", "", shareFolder)), win("netunshare", on("Unshare Directory…", "", unshareFolder)),
      win("adminshares", on("Show Admin Shares", "", toggleAdminShares, { checked: () => settings.network.adminShares })),
      on("Share with Phone…", "", () => showPhoneShare()),
      "-",
      on("FTP Connect…", "Ctrl+F", ftp.connectDialog), on("FTP New Connection…", "Ctrl+N", ftp.quickDialog), on("FTP Disconnect", "Ctrl+Shift+F", ftp.disconnect),
      on("FTP Show Hidden Files", "", ftp.toggleHidden, { checked: () => settings.ftp.hidden }), on("FTP Download From List…", "", ftp.downloadList),
      off("PORT Connection to Other PC…"),
    ] },
    { label: "Show", mnemonic: "w", items: () => [
      on("Brief", "Ctrl+F1", () => setView(P(), "brief"), { checked: () => P().view === "brief" }),
      on("Full", "Ctrl+F2", () => setView(P(), "full"), { checked: () => P().view === "full" }),
      on("Comments", "Ctrl+Shift+F2", () => setView(P(), "comments"), { checked: () => P().view === "comments" }),
      { label: "Custom Columns Mode", key: "Shift+F1", checked: () => P().view === "custom",
        items: () => columnSetItems(P(), (s) => ({ checked: () => P().view === "custom" && P().customName === s.name })) },
      { label: "Custom View Modes", checked: () => !!P().viewMode, items: () => [
        ...viewModeItems(P(), (m) => ({ checked: () => P().viewMode === m.name })),
        on("Auto Switch Mode", "", toggleAutoSwitch, { checked: () => settings.autoSwitch.on }),
        on("Configure Custom View Modes…", "", () => showOptions("viewmode")),
      ] },
      on("Tree", "Ctrl+F8", () => setView(P(), "tree"), { checked: () => P().view === "tree" }),
      { label: "Separate Tree", key: "Ctrl+Shift+F8", checked: () => separateTrees.count() > 0, items: () => [
        ["None", 0], ["One Tree (Active Panel)", 1], ["A Tree for Each Panel", 2],
      ].map(([label, n]) => on(label, "", () => separateTrees.set(n), { checked: () => separateTrees.count() === n })) },
      on("Thumbnail View", "Ctrl+Shift+F1", () => setView(P(), "thumbs"), { checked: () => P().view === "thumbs" }),
      on("Quick View Panel", "Ctrl+Q", toggleQuickView, { checked: () => !!quickView && (!quickView.review || settings.review.onCtrlQ) }),
      on("Review Panel", "Ctrl+Shift+V", toggleReview, { checked: () => !!quickView?.review }),
      on("Space Map Panel", "Ctrl+Shift+Q", toggleSpaceMap, { checked: () => !!spaceMap }),
      on("Vertical Arrangement", "", toggleVertical, { checked: () => settings.layout.vertical }), on("New Folder Tab", "Ctrl+T", () => newTab(P())),
      on("Close Folder Tab", "Ctrl+W", () => closeTab(P()), { enabled: () => P().tabs.length > 1 }),
      "-",
      on("All Files", "Ctrl+F10", () => setMask(P(), "*.*"), { checked: () => P().mask === "*.*" && !P().onlySelected }),
      on("Programs", "Ctrl+F11", () => setMask(P(), PROGRAMS), { checked: () => P().mask === PROGRAMS && !P().onlySelected }),
      on("Custom…", "Ctrl+F12", () => customFilter(P()), { checked: () => ![PROGRAMS, "*.*", settings.customMask].includes(P().mask) && !P().onlySelected }),
      ...(settings.customMask ? [on(settings.customMask, "", () => setMask(P(), settings.customMask), { id: "Last Custom Filter", checked: () => P().mask === settings.customMask && !P().onlySelected })] : []),
      on("Only Selected Files", "", () => toggleOnlySelected(P()), { checked: () => P().onlySelected }),
      on("Hidden/System Files", "Ctrl+H", toggleHidden, { checked: () => settings.showHidden }),
      "-",
      sortItem("Name", "Ctrl+F3", "name"), sortItem("Extension", "Ctrl+F4", "ext"),
      sortItem("Time", "Ctrl+F5", "time"), sortItem("Size", "Ctrl+F6", "size"), sortItem("Unsorted", "Ctrl+F7", "none"),
      "-",
      on("Reversed Order", "", () => { P().sort.desc = !P().sort.desc; rebuild(P(), currentName(P())); }, { checked: () => P().sort.desc }),
      "-",
      on("Reread Source", "Ctrl+R", () => refreshAll()),
    ] },
    { label: "Configuration", mnemonic: "o", items: [
      on("Options…", "", () => showOptions()), on("Button Bar…", "", () => editBar("buttonBar")), on("Button Bar 2 (Vertical)…", "", () => editBar("buttonBar2")),
      on("Change Settings Files Directly", "", editSettingsFile, { enabled: !DEMO }),
      on("Import from Total Commander…", "", () => showTcImport()),
      on("Dark ↔ Normal", "", toggleTheme, { mnemonic: "N" }),
      "-",
      on("Light Theme", "", () => setTheme("light"), { checked: () => settings.colors.mode === "light", mnemonic: "L" }),
      on("Dark Theme", "", () => setTheme("dark"), { checked: () => settings.colors.mode === "dark", mnemonic: "D" }),
      on("System Theme (Follow Windows)", "", () => setTheme("system"), { checked: () => settings.colors.mode === "system", mnemonic: "y" }),
      "-",
      on("Save Position", "", savePosition), on("Save Settings", "", saveSettingsNow),
    ] },
    { label: "Start", mnemonic: "S", fixed: true, items: () => [
      ...toMenu(settings.startMenu, ownEntry), ...(settings.startMenu.length ? ["-"] : []),
      on("Change Start Menu…", "", changeStartMenu, { mnemonic: "C" }), on("Change Main Menu…", "", changeMainMenu, { mnemonic: "M" }),
    ] },
    { label: "Help", mnemonic: "H", right: true, items: [
      on("Index", "F1", showKeys), on("Keyboard", "", showKeys), on("Setup Assistant…", "", () => showSetup()), off("Visit Website"), off("Check for Updates Now"),
      "-",
      on("About Catamaran", "", about),
    ] },
  ];
}

// ---------- Start menu and changed main menu (startmenu.js, menueditor.js) ----------

/** The menu item of one entry of the user's own. */
const ownEntry = (entry) => ({ ...parseTitle(entry.title), key: entry.key, run: entry.command ? () => runEntry(entry) : undefined });

/** Runs an entry: one of Catamaran's commands (@id), `cd <folder>`, or a program. */
async function runEntry({ title, command, dir }) {
  const p = active();
  const o = other();
  if (command.startsWith("@")) return COMMANDS[command.slice(1)]?.[2]() ?? undefined;
  const cd = /^cd\s+(.+)$/i.exec(command);
  if (cd) return load(p, resolvePath(p.path, cd[1].trim().replace(/^"(.*)"$/, "$1")));
  const under = (panel) => {
    const it = panel.items[panel.cursor];
    return it && !it.up ? fullName(it) : "";
  };
  const shown = { folder: realDir(p), name: under(p), target: realDir(o), targetName: under(o), marked: targets(p).map(fullName) };
  try {
    await call("start_entry", { command, dir, shown });
    flash(p, `Started: ${parseTitle(title).label}`);
  } catch (err) {
    flash(p, errText(err), true);
  }
}

async function changeStartMenu() {
  const list = await menuDialog({
    title: "Change Start menu", note: "Your own programs and commands, at the top of the Start menu.",
    entries: settings.startMenu, commands: COMMANDS, pick: pickProgram,
  });
  if (!list) return;
  settings.startMenu = list;
  saveSettings();
}

async function changeMainMenu() {
  const builtIn = flattenMenus(menuSpec());
  const list = await menuDialog({
    title: "Change main menu", note: "Entries at the left edge are the menus. Without the Start menu, the command palette (Ctrl+Shift+P) still finds \"Change main menu\".",
    entries: settings.mainMenu.length ? settings.mainMenu : builtIn.list, builtIn, commands: COMMANDS, pick: pickProgram,
  });
  if (!list) return;
  settings.mainMenu = list;
  buildMenuBar();
  saveSettings();
}

function buildMenuBar() {
  menuBar?.destroy();
  menuBar = createMenuBar(document.querySelector(".menubar"), customMenus(settings.mainMenu, menuSpec, ownEntry), {
    onClose: () => focusList(),
  });
}

// ---------- Function key bar ----------

const FKEYS = [
  ["F3", "View", viewItem],
  ["F4", "Edit", editItem],
  ["F5", "Copy", () => transfer("copy")],
  ["F6", "Move", () => transfer("move")],
  ["F7", "New Folder", newFolder],
  ["F8", "Delete", () => deleteItems(!settings.copy.toTrash)],
  ["Alt+F4", "Exit", quit],
];

function buildFKeyBar() {
  const bar = document.querySelector(".fkeys");
  bar.replaceChildren(
    ...FKEYS.map(([key, english, run]) => {
      const label = t(english);
      const b = document.createElement("button");
      b.type = "button";
      b.title = `${label} (${key})`;
      b.dataset.key = key;
      b.append(Object.assign(document.createElement("kbd"), { textContent: key }), ` ${label}`);
      b.addEventListener("click", run);
      return b;
    }),
  );
}

// ---------- Keyboard ----------

// With a plan in the other panel, Tab goes into the plan (and Tab there comes back).
const switchPanel = () => (planView ? planView.pane.focus() : activate(activeSide === "left" ? "right" : "left"));
if (DEMO) COMMANDS.planexample = ["Example AI plan (browser demo only): what an MCP client's plan_propose shows", "", () => demoPlan()];

/** Key combination name like "Ctrl+F5", "Shift+ArrowDown", "NumpadAdd", "Space". */
function comboOf(e) {
  let k = /^Numpad(Add|Subtract|Multiply|Divide)$/.test(e.code) ? e.code : e.key;
  if (k === " ") k = "Space";
  if (k.length === 1) k = k.toUpperCase();
  return (e.ctrlKey ? "Ctrl+" : "") + (e.altKey ? "Alt+" : "") + (e.shiftKey ? "Shift+" : "") + (e.metaKey ? "Meta+" : "") + k;
}

const BINDINGS = {
  ArrowDown: (p) => setCursor(p, lineStep(p, 1)),
  ArrowUp: (p) => setCursor(p, lineStep(p, -1)),
  PageDown: (p) => setCursor(p, lineStep(p, pageRows(p))),
  PageUp: (p) => setCursor(p, lineStep(p, -pageRows(p))),
  Home: (p) => setCursor(p, 0),
  End: (p) => setCursor(p, p.items.length - 1),
  "Shift+ArrowDown": (p) => { toggleMark(p, p.cursor); setCursor(p, p.cursor + 1); },
  "Shift+ArrowUp": (p) => { toggleMark(p, p.cursor); setCursor(p, p.cursor - 1); },
  Insert: (p) => { toggleMark(p, p.cursor); setCursor(p, p.cursor + 1); },
  "Shift+Home": (p) => markTo(p, 0),
  "Shift+End": (p) => markTo(p, p.items.length - 1),
  "Shift+PageUp": (p) => markTo(p, p.cursor - pageRows(p)),
  "Shift+PageDown": (p) => markTo(p, p.cursor + pageRows(p)),
  Space: spaceMark,
  // With text in the command line, Enter runs it; otherwise it opens the cursor item.
  Enter: (p) => (cmd.input.value.trim() ? runCommandLine(false) : openItem(p, p.cursor)),
  "Shift+Enter": () => cmd.input.value.trim() && runCommandLine(true),
  Escape: () => cmd.input.value && clearCmd(),
  "Ctrl+Enter": (p) => nameToCmd(p, false),
  "Ctrl+Shift+Enter": (p) => nameToCmd(p, true),
  "Ctrl+ArrowLeft": (p) => openInPanel(p, "left"),
  "Ctrl+ArrowRight": (p) => openInPanel(p, "right"),
  "Alt+F1": () => openDrivePicker("left"),
  "Alt+F2": () => openDrivePicker("right"),
  "Ctrl+H": toggleHidden,
  "Alt+ArrowDown": showHistory,
  "Ctrl+D": showHotlist,
  Backspace: goUp,
  "Ctrl+PageUp": goUp,
  "Ctrl+\\": goRoot,
  Tab: switchPanel,
  "Shift+Tab": switchPanel,
  F1: showKeys,
  F3: viewItem,
  F4: editItem,
  F5: () => transfer("copy"),
  F6: () => transfer("move"),
  F7: newFolder,
  F8: () => deleteItems(!settings.copy.toTrash),
  Delete: () => deleteItems(!settings.copy.toTrash),
  "Shift+F8": () => deleteItems(true),
  "Shift+Delete": () => deleteItems(true),
  "Shift+F6": renameItem,
  "Shift+F10": (p) => keyboardMenu(p),
  ContextMenu: (p) => keyboardMenu(p),
  "Shift+ContextMenu": (p) => keyboardMenu(p, true),
  "Shift+F5": () => transfer("copy", true),
  "Shift+F4": newFile,
  "Ctrl+PageDown": openContainer,
  "Ctrl+T": (p) => newTab(p),
  "Ctrl+W": (p) => closeTab(p),
  "Ctrl+Tab": (p) => nextTab(p, 1),
  "Ctrl+Shift+Tab": (p) => nextTab(p, -1),
  "Ctrl+ArrowUp": openInNewTab,
  "Shift+F2": compareDirs,
  F10: () => menuBar.focusBar(0),
  F12: () => !DEMO && call("open_devtools").catch(() => {}),
  "Ctrl+R": () => refreshAll(),
  "Ctrl+U": swapPanels,
  "Ctrl+L": editPath,
  "Ctrl+F3": (p) => setSort(p, "name"),
  "Ctrl+F4": (p) => setSort(p, "ext"),
  "Ctrl+F5": (p) => setSort(p, "time"),
  "Ctrl+F6": (p) => setSort(p, "size"),
  "Ctrl+F7": (p) => setSort(p, "none"),
  "Ctrl+F10": (p) => setMask(p, "*.*"),
  "Ctrl+F11": (p) => setMask(p, PROGRAMS),
  "Ctrl+F12": customFilter,
  "Alt+ArrowLeft": goBack,
  "Alt+ArrowRight": goForward,
  "Ctrl+A": selectAll,
  "Ctrl+C": (p) => clipFiles(p, false),
  "Ctrl+X": (p) => clipFiles(p, true),
  "Ctrl+V": pasteFiles,
  NumpadAdd: (p) => selectGroup(p, true),
  NumpadSubtract: (p) => selectGroup(p, false),
  NumpadMultiply: invertSelection,
  NumpadDivide: restoreSelection,
  "Ctrl+F": () => ftp.connectDialog(),
  "Ctrl+N": () => ftp.quickDialog(),
  "Ctrl+Shift+F": () => ftp.disconnect(),
  "Ctrl+NumpadAdd": selectAll,
  "Ctrl+NumpadSubtract": unselectAll,
  "Alt+NumpadAdd": selectSameExt,
  "Alt+F7": openSearchDialog,
  "Alt+Shift+F7": openSearchWindow,
  "Alt+F10": cdTree,
  "Ctrl+B": branchView,
  "Ctrl+I": targetEqualsSource,
  "Ctrl+M": multiRename,
  "Alt+Enter": (p) => showProperties(p),
  "Alt+F5": () => archives.pack(),
  "Alt+F9": () => archives.unpack(),
  "Alt+Shift+F9": () => archives.test(),
  "Ctrl+F9": () => printing.contents(),
  "Ctrl+F1": (p) => setView(p, "brief"),
  "Ctrl+F2": (p) => setView(p, "full"),
  "Ctrl+Shift+F1": (p) => setView(p, "thumbs"),
  "Ctrl+Shift+F2": (p) => setView(p, "comments"),
  "Shift+F1": (p) => pickColumnSet(p),
  "Ctrl+Z": (p) => editComment(p),
  "Ctrl+Shift+F8": () => separateTrees.set(),
  "Ctrl+F8": (p) => setView(p, "tree"),
  "Ctrl+Q": toggleQuickView,
  "Ctrl+Shift+V": toggleReview,
  "Ctrl+Shift+X": () => reviewAct("diff"),
  "Ctrl+Shift+ArrowDown": () => reviewAct("down"),
  "Ctrl+Shift+ArrowUp": () => reviewAct("up"),
  "Ctrl+Shift+Q": toggleSpaceMap,
  "Ctrl+Shift+P": () => showPalette(),
  "Ctrl+Shift+Z": () => undoLast(),
  "Ctrl+Shift+PageDown": () => zoomSpaceMap(true),
  "Ctrl+Shift+PageUp": () => zoomSpaceMap(false),
  "Ctrl+Shift+D": editPath,
  "Ctrl+E": focusCmd,
  // Brief view: Left / Right go to the previous / next column.
  // Thumbnail View: to the previous / next picture.
  ArrowLeft: (p) => (p.grid ? setCursor(p, p.cursor - 1) : p.view === "brief" && setCursor(p, p.cursor - p.briefRows)),
  ArrowRight: (p) => (p.grid ? setCursor(p, p.cursor + 1) : p.view === "brief" && setCursor(p, p.cursor + p.briefRows)),
};

// Webview shortcuts that make no sense in a file manager (print, find, reload…).
const BLOCKED = new Set(["Ctrl+P", "Ctrl+F", "Ctrl+G", "Ctrl+S", "Ctrl+O", "Ctrl+N", "Ctrl+J", "Ctrl+Shift+R", "Ctrl+Shift+P"]);

const NUMPAD_OPS = /^Numpad(Add|Subtract|Multiply|Divide)$/;

// Keys the command line keeps for editing its text; everything else still drives the panels.
const FIELD_KEYS = /^(Ctrl\+)?(Shift\+)?(ArrowLeft|ArrowRight|Home|End|Backspace|Delete)$|^Ctrl\+[ACVXYZ]$|^(Shift\+)?Insert$/;

/** A key that types a character: plain, with Shift, or via AltGr (reported as Ctrl+Alt + a non-letter). */
function isTypedChar(e) {
  if (e.key.length !== 1 || e.metaKey) return false;
  if (!e.ctrlKey && !e.altKey) return true;
  return e.ctrlKey && e.altKey && !/^[a-z0-9]$/i.test(e.key);
}

// A tap on Alt alone (keyup with no other key since its keydown) toggles the menu bar. Tracked on
// window in the capture phase so keys an open menu swallows still count as "another key".
let altTap = false;
window.addEventListener("keydown", (e) => { altTap = e.key === "Alt" && !e.repeat; }, true);
document.addEventListener("keydown", (e) => {
  cancelClickRename(); // a key after the second click: no rename
  const isFKey = /^F([1-9]|1[0-2])$/.test(e.key);
  const combo = comboOf(e);
  // F5 would reload and F7 toggle caret browsing; only Alt+F4 (close window) passes.
  const blockDefault = () => {
    if ((isFKey && combo !== "Alt+F4") || BLOCKED.has(combo)) e.preventDefault();
  };
  if (menuBar.isOpen() || popupOpen()) return; // menus and drop-downs handle their own keys
  if (dialogOpen()) return blockDefault();
  if (planView?.pane.owns(e.target)) return planView.pane.key(e) || blockDefault(); // the plan pane has its own keys
  if (quick && e.target === quick.input) return; // the quick-search box handles its own keys
  if (e.target instanceof HTMLSelectElement && e.key !== "Tab" && !isFKey) return;

  // Letters shown in the status line (quick search without a box): Space and Backspace edit
  // them; any other key but a letter starts over, and then does what it always does.
  if (ahead && e.target !== cmd.input && !["Shift", "Control", "Alt", "Meta", "AltGraph", "CapsLock"].includes(e.key)) {
    if (combo === "Space") {
      e.preventDefault();
      return typeAhead(active(), " ");
    }
    if (combo === "Backspace") {
      e.preventDefault();
      const text = ahead.text.slice(0, -1);
      const p = ahead.p;
      endTypeAhead();
      if (text) typeAhead(p, text);
      return;
    }
    if (!isTypedChar(e) || NUMPAD_OPS.test(e.code)) endTypeAhead();
  }

  if (e.target === cmd.input) {
    if (combo === "Escape") {
      e.preventDefault();
      return clearCmd();
    }
    if (combo === "Enter" || combo === "Shift+Enter") {
      e.preventDefault();
      return runCommandLine(e.shiftKey);
    }
    if (combo === "Ctrl+ArrowDown") {
      // Command history, like the original's drop-down.
      e.preventDefault();
      try {
        cmd.input.showPicker();
      } catch {
        // No picker support: history still appears as suggestions while typing.
      }
      return;
    }
    if (isTypedChar(e) || FIELD_KEYS.test(combo) || e.key === "Dead") return; // text editing
  } else if (isTypedChar(e) && e.key !== " " && !(NUMPAD_OPS.test(e.code) && !cmd.input.value)) {
    // As in the original, typing while a panel is active goes to the command line
    // (Num + - * / select files instead while the command line is empty). With Options >
    // Quick Search "letters alone", letters search the panel instead until the command
    // line has text; with the command line switched off (Layout) they can only search.
    e.preventDefault();
    const mode = settings.quickSearch.mode;
    // "Letters, no box": the cursor jumps as you type (Ctrl+E for the command line).
    if (mode === "typeahead" && !cmd.input.value) return typeAhead(active(), e.key);
    const searchInstead = (mode === "letters" && !cmd.input.value) || !settings.layout.cmdline;
    if (!searchInstead) return typeIntoCmd(e.key);
    if (mode !== "off") openQuickSearch(active(), e.key);
    return;
  } else if (e.key === "Dead") {
    if (settings.layout.cmdline) cmd.input.focus(); // the accent then combines inside the command line
    return;
  }

  // Options > Misc > Keyboard: the user's own shortcuts win over everything below; one set to
  // nothing ("") switches the built-in shortcut off.
  if (combo in (settings.keys ?? {}) && !/^(Shift\+)?(Tab|Escape)$/.test(combo)) {
    e.preventDefault();
    const command = COMMANDS[settings.keys[combo]];
    if (command) {
      command[2]();
      syncButtons();
    }
    return;
  }
  // The shortcut of an entry in the Start menu, or in a changed main menu.
  const entry = [...settings.startMenu, ...settings.mainMenu].find((x) => x.key === combo && x.command);
  if (entry) {
    e.preventDefault();
    return runEntry(entry);
  }
  // Ctrl+Alt+1…9: the workspace of that number, when there is one (else the digit goes on to
  // the quick search as before). AltGr + digit types its character as always.
  if (e.ctrlKey && e.altKey && !e.shiftKey && !e.metaKey && !e.getModifierState("AltGraph") && /^Digit[1-9]$/.test(e.code) && settings.workspaces[Number(e.code[5]) - 1]) {
    e.preventDefault();
    return switchWorkspace(Number(e.code[5]) - 1);
  }
  // Options > Quick Search: Ctrl+Alt+letters (default) or Alt+letters start a quick search.
  const searchKey = /^[a-z0-9]$/i.test(e.key) && !e.shiftKey && !e.metaKey;
  const qsMode = settings.quickSearch.mode;
  if (searchKey && ((qsMode === "ctrlAlt" && e.ctrlKey && e.altKey) || (qsMode === "alt" && e.altKey && !e.ctrlKey))) {
    e.preventDefault();
    return openQuickSearch(active(), e.key);
  }
  if (e.altKey && !e.ctrlKey && !e.shiftKey && /^[a-z]$/i.test(e.key) && menuBar.openByMnemonic(e.key)) {
    e.preventDefault();
    return;
  }
  const action = BINDINGS[combo];
  if (action) {
    e.preventDefault();
    action(active());
    return;
  }
  blockDefault();
});

// Tapping Alt on its own opens (or closes) the menu bar, as in Windows apps.
document.addEventListener("keyup", (e) => {
  if (e.key !== "Alt" || !altTap || dialogOpen()) return;
  altTap = false;
  e.preventDefault();
  if (menuBar.isOpen()) menuBar.close();
  else menuBar.focusBar(0);
});

// Buttons act on click but never take keyboard focus, so keys keep driving the active panel.
document.addEventListener("mousedown", (e) => {
  if (e.target.closest("button")) e.preventDefault();
});

// No browser menu (Back, Refresh, Print…) on right-click: the right button marks files instead.
// Text fields and the viewer keep it for copy and paste.
document.addEventListener("contextmenu", (e) => {
  if (!e.target.closest("input, textarea, .viewer-text")) e.preventDefault();
});
document.addEventListener("mouseup", (e) => {
  if (e.button !== 2) return;
  rightPaint = null;
  cancelLongPress(); // a short right-click only marks
});

// ---------- Windows context menu (right-click, Shift+F10, the Menu key) ----------

/** Right-button marking mode: holding the button this long opens the context menu. */
const LONG_PRESS_MS = 450;
let longPress = null; // { p, i, timer } while the right button is held in marking mode
let shellMenuOpen = false;

function cancelLongPress() {
  if (!longPress) return;
  clearTimeout(longPress.timer);
  longPress = null;
}

/** Full path of a panel item (a folder listing, or a result list whose names carry a path). */
const itemFullPath = (p, it) => it.path ?? joinPath(p.feed ? p.feed.root : p.path, fullName(it));
const baseName = (path) => path.replace(/[\\/]+$/, "").split(/[\\/]/).pop();

/**
 * Windows' own context menu (shell_menu.rs) at `at` (window pixels): for `it`, or for every
 * marked item when `it` is one of them, or for the folder's background when `it` is null or
 * [..]. As in the original, a single item shows marked while its menu is open. After a command
 * the panels are reread (also a little later, for commands that finish in the background, such
 * as unpacking); Rename starts our own rename.
 */
async function shellMenu(p, it, at, extended = false) {
  if (shellMenuOpen) return;
  activate(p.side);
  if (p.arc || (!p.feed && isFtp(p.path))) return flash(p, PLATFORM === "windows" ? "No Windows context menu inside archives or on servers" : "No context menu inside archives or on servers", true);
  if (!p.feed && isPlace(p.path)) return flash(p, `Open a drive or folder first: ${placeTitle(p.path)} is only a list`);
  let folder = p.path;
  let names = [];
  let items = [];
  let shown = null; // the row marked only while its menu is open
  if (it && !it.up) {
    const marked = p.items.filter((x) => isMarked(p, x));
    items = isMarked(p, it) ? marked : [it];
    const paths = items.map((x) => itemFullPath(p, x));
    folder = parentDir(paths[0]);
    // A result list can mix folders: the names are whole paths then.
    names = paths.some((q) => !samePath(parentDir(q), folder)) ? paths : paths.map(baseName);
    if (!isMarked(p, it)) shown = rowEl(p, p.items.indexOf(it));
  } else if (p.feed) {
    return flash(p, "A result list has no folder of its own: right-click a file in it");
  }
  shown?.classList.add("menu-target");
  shellMenuOpen = true;
  try {
    const res = PLATFORM !== "windows" ? await ownMenu(at, items)
      : DEMO ? await demoMenu(at, items) : await call("shell_context_menu", { folder, names, x: at.x, y: at.y, extended, own: ownMenuItems(items) });
    if (res.own) { // macOS and Linux: our own menu's commands
      shellMenuOpen = false;
      shown?.classList.remove("menu-target");
      return void (await ownMenuCommand(p, res.action, items));
    }
    if (res.action === "rename") {
      shellMenuOpen = false;
      shown?.classList.remove("menu-target");
      await renameItem(); // its dialog takes the keys; focus comes back when it closes
      return;
    }
    if (res.action === "view") {
      shellMenuOpen = false;
      shown?.classList.remove("menu-target");
      setCursor(p, p.items.indexOf(items[0]));
      return void (await viewItem());
    }
    if (res.action === "pack") {
      shellMenuOpen = false;
      shown?.classList.remove("menu-target");
      return void (await archives.pack(items));
    }
    if (res.action !== "none") afterShellCommand();
  } catch (err) {
    flash(p, errText(err), true);
  } finally {
    shellMenuOpen = false;
    shown?.classList.remove("menu-target");
    if (!dialogOpen() && !inlineRename) focusPanel(p); // the rename field keeps the keys
  }
}

/** Our own items in Windows' menu: View (Lister) on one file, Pack files on anything. */
const ownMenuItems = (items) => [...(items.length === 1 && !items[0].isDir ? ["view"] : []), ...(items.length ? ["pack"] : [])];

/**
 * macOS and Linux have no Explorer menu: our own small one (platform.js). Resolves with the
 * chosen `{ action }`; View, Pack and Rename go the same ways as from Windows' menu.
 */
const ownMenu = (at, items) => new Promise((done) => {
  const anchor = { getBoundingClientRect: () => new DOMRect(at.x, at.y, 0, 0), closest: () => null };
  const shared = ["view", "pack", "rename"];
  showPopup(anchor, contextMenuItems(items).map((m) => (m === "-" ? "-" : { label: m.label, run: () => done({ action: m.id, own: !shared.includes(m.id) }) })), "left");
  const timer = setInterval(() => { // closed without a choice
    if (popupOpen()) return;
    clearInterval(timer);
    done({ action: "none" });
  }, 100);
});

/** Open, Open with the default program, Copy Path, Delete and Properties of our own menu, for `items` (none: the folder). */
async function ownMenuCommand(p, action, items) {
  const paths = items.length ? items.map((x) => itemFullPath(p, x)) : [p.path];
  try {
    if (action === "open") return void (await openItem(p, p.items.indexOf(items[0])));
    if (action === "opendefault") {
      const msg = await call("open_path", { path: paths[0] });
      return void (msg && flash(p, msg));
    }
    if (action === "copypath") {
      await navigator.clipboard.writeText(paths.join("\n"));
      return flash(p, paths.length === 1 ? "Copied the path to the clipboard" : `Copied ${paths.length} paths to the clipboard`);
    }
    if (action === "delete") return void (await deleteItems(false, items));
    if (action === "properties") return void (await ownProperties(items.length ? items.map((item, i) => ({ path: paths[i], item })) : [{ path: p.path, item: { isDir: true, modified: null } }]));
  } catch (err) {
    flash(p, errText(err), true);
  } finally {
    if (!dialogOpen() && !inlineRename) focusPanel(p);
  }
}

/** Our own Properties box (platform.js), where Windows' Properties window doesn't exist. */
function ownProperties(entries) {
  const lines = propertyLines(entries, { bytes: (n) => `${fmtBytes(n)} (${numFmt.format(n)} bytes)`, date: formatDate });
  const table = el("div", { className: "props-grid" }, ...lines.flatMap(([label, value]) => [el("span", { textContent: label }), el("span", { textContent: value, raw: true })]));
  return ask({ title: entries.length === 1 ? baseName(entries[0].path) || entries[0].path : "Properties", message: table });
}

/** The demo has no Windows menu: only our own items, so their ways can be tried. */
const demoMenu = (at, items) => new Promise((done) => {
  const anchor = { getBoundingClientRect: () => new DOMRect(at.x, at.y, 0, 0), closest: () => null };
  const titles = { view: "View (Lister)", pack: "Pack files…" };
  showPopup(anchor, [
    ...ownMenuItems(items).map((action) => ({ label: titles[action], run: () => done({ action }) })),
    { label: "Windows' own menu is only in the desktop app", disabled: true },
  ], "left");
  const timer = setInterval(() => { // closed without a choice
    if (popupOpen()) return;
    clearInterval(timer);
    done({ action: "none" });
  }, 100);
});

/** Rereads both panels after a context-menu command, then twice more as it may finish later. */
function afterShellCommand() {
  refreshAll();
  for (const ms of [700, 2500]) setTimeout(() => !opBusy && !dialogOpen() && refreshAll(), ms);
}

/** Shift+F10 / the Menu key: the context menu for the cursor item (or the marked ones). */
function keyboardMenu(p, extended = false) {
  const it = p.items[p.cursor];
  const row = rowEl(p, p.cursor);
  const name = row?.querySelector(".name") ?? row;
  const box = (name ?? p.listEl).getBoundingClientRect();
  shellMenu(p, it ?? null, { x: box.left + 8, y: row ? box.bottom : box.top + 8 }, extended);
}

// ---------- Paths ----------

function fullName(it) {
  return it.ext ? `${it.name}.${it.ext}` : it.name;
}

// joinPath, parentDir and samePath: paths.js (Windows and Unix paths).

/**
 * A path as the original shows it in the path header and the command-line prompt: the drive
 * letter in lower case (`c:\Users`). Only for display; the panel keeps the real path.
 */
function shownPath(path) {
  if (isPlace(path)) return placeTitle(path);
  if (isFtp(path)) return ftpShown(path);
  return (path ?? "").replace(/^([A-Z]):/, (_, d) => `${d.toLowerCase()}:`);
}

function rootOf(path) {
  if (isPlace(path)) return path === COMPUTER ? COMPUTER : NET;
  if (isFtp(path)) return ftpPath(ftpParts(path).name);
  return volumeRootOf(path, drives.map((d) => d.root)) ?? drives[0]?.root ?? "/";
}

function syncDrive(p) {
  p.driveSel.value = rootOf(p.path);
  driveBars.sync();
}

/**
 * Drive picker entries in the original's compact form, `[-c-]`, `[-d-]`… (the volume label is
 * the entry's tooltip and is shown in the drive row), then the Places group (Home, Desktop…),
 * Computer, Docs and Net (places.js).
 * A network share without a letter keeps its root as text.
 */
function fillDrives() {
  const text = (d) => driveText(d.root, d.label);
  driveBars.build();
  for (const p of Object.values(panels)) {
    const places = el("optgroup", { label: "Places" },
      ...PLACES.map(([name, label]) => new Option(label, `special:${name}`)));
    const options = drives.map((d) => {
      const o = new Option(text(d), d.root);
      o.title = d.label ? `${d.root}  ${d.label}` : d.root;
      return o;
    });
    const servers = [...ftp.names().map((name) => new Option(`[-${protocolOf(name)}-] ${name}`, ftpPath(name))), ...ftp.places().map((name) => new Option(`[-\\\\\\-] ${name.slice(1)}`, ftpPath(name)))];
    // At the end, as in the original: Computer, Docs, Net.
    p.driveSel.replaceChildren(...options, ...servers, places,
      new Option("[-+-] Computer", COMPUTER), new Option("[-*-] Docs", "special:documents"),
      ...(NOT_HERE.net ? [] : [new Option("[-\\-] Net", NET)])); // the list of computers comes from Windows
    if (p.path) syncDrive(p);
  }
}

function fmtBytes(n) {
  if (n < 1024) return `${numFmt.format(n)} bytes`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1024;
  let u = 0;
  while (v >= 1024 && u < units.length - 1) {
    v /= 1024;
    u++;
  }
  return `${v.toLocaleString(undefined, { maximumFractionDigits: 1 })} ${units[u]}`;
}

// ---------- Start ----------

async function init() {
  document.body.classList.toggle("demo", DEMO);
  cmd.input = document.getElementById("cmd");
  cmd.prompt = document.querySelector(".cmdline .prompt");
  cmd.list = document.getElementById("cmd-history");
  const defaults = structuredClone(settings); // before the settings file: what Reset goes back to
  await loadSettings();
  applyAppearance();
  fillCmdHistory();
  // While the command line has focus the panel cursor is drawn dimmed (the original hides it).
  cmd.input.addEventListener("focus", () => document.body.classList.add("cmd-focus"));
  cmd.input.addEventListener("blur", () => document.body.classList.remove("cmd-focus"));
  localize(document.body); // the texts of the last time; the file may have changed since
  if (settings.language.file) applyLanguage();
  buildMenuBar();
  setRestoreFocus(() => focusList());
  buildFKeyBar();
  buildButtonBars();
  panels.left = createPanel("left");
  panels.right = createPanel("right");
  for (const p of Object.values(panels)) dragDrop.attach(p);
  // Options > Operation > Save on exit: off means a fresh start in the home folder.
  const keepPanels = settings.operation.saveDirs;
  if (keepPanels) {
    restorePanel(panels.left);
    restorePanel(panels.right);
  }
  activate(keepPanels && settings.activeSide === "right" ? "right" : "left");
  drives = await call("list_drives");
  fillDrives();

  // Start folders: command line (`catamaran <left> [right]`), else where the panels were last
  // time, else home. A saved folder that no longer exists falls back to home.
  const [args, home] = DEMO ? [[], DEMO_START[0]] : await Promise.all([call("start_dirs"), call("home_dir")]);
  const saved = keepPanels ? settings.panels : {};
  const tabPath = (p) => p.tabs[p.tabIndex]?.path;
  const leftStart = args[0] ?? tabPath(panels.left) ?? saved.left?.path ?? (DEMO ? DEMO_START[0] : home);
  const rightStart = args[1] ?? args[0] ?? tabPath(panels.right) ?? saved.right?.path ?? (DEMO ? DEMO_START[1] : home);
  await Promise.all([
    openStart(panels.left, leftStart, home, panels.left.tabs[panels.left.tabIndex]?.cursor),
    openStart(panels.right, rightStart, home, panels.right.tabs[panels.right.tabIndex]?.cursor),
  ]);
  renderTabs(panels.left);
  renderTabs(panels.right);
  for (const p of [panels.left, panels.right]) {
    if (p.view === "brief") {
      p.view = "full";
      setView(p, "brief");
    }
  }
  focusList();
  syncButtons();
  if (!DEMO) listen("viewer-step", ({ payload }) => viewerStep(payload));
  if (!DEMO) listen("viewer-place", ({ payload }) => rememberLister(payload));
  if (!DEMO) listen("log-problem", ({ payload }) => flash(active(), payload, true)); // Options > Log file
  if (!DEMO) followSearchWindows();
  listen?.("share-upload", ({ payload }) => flash(active(), `A phone uploaded ${payload}`)); // phone link
  if (!DEMO) listen("tray-quit", quit); // the notification area icon's menu (instance.rs)

  // Refresh a panel when another program changes its folder (Rust watch.rs). Our own
  // operations refresh both panels when they finish, so their events are skipped meanwhile.
  listen?.("dir-changed", ({ payload }) => {
    const p = panels[payload.side];
    if (p && !opBusy && settings.refresh.watch && samePath(payload.path, p.path)) refresh(p);
  });
  // As in the original: reread on switching back to the app (also catches new USB drives).
  window.addEventListener("focus", () => {
    if (dialogOpen() || opBusy || !settings.refresh.onFocus) return;
    refreshDrives();
    for (const p of Object.values(panels)) if (!onDrive(p.path, settings.refresh.skipFocus) && !(offDisk(p.path) && p.path !== COMPUTER)) refresh(p);
    ftp.checkEdits();
  });
  window.addEventListener("beforeunload", () => {
    setupUndo?.();
    snapshotPanels();
    call("save_settings", { settings }).catch(() => {});
  });
  if (!DEMO) startAutomation(defaults);
  if (!DEMO && !settings.setupDone) showSetup(true);
}

/** Lets an MCP client (catamaran-mcp) find things and change settings through this window. */
async function startAutomation(defaults) {
  let version = "";
  try {
    version = await window.__TAURI__.app.getVersion();
  } catch {
    // Only reported to the client.
  }
  initAutomation({
    settings, defaults, optionKeys: OPTION_KEYS, commands: COMMANDS, keyHelp: KEY_HELP, menuSpec,
    defaultBars: { buttonBar: DEFAULT_BUTTON_BAR, buttonBar2: DEFAULT_BUTTON_BAR2 },
    panels, getActiveSide: () => activeSide, activate, load, newTab, setView, columnSets: () => columnView.sets().map((s) => s.name), viewModes: () => viewModes().map((m) => m.name), setViewMode, setSort, setCursor, setMark, rebuild,
    currentName, fullName, samePath, applySettings, buildButtonBars, syncButtons, saveSettings, dialogOpen,
    call, listen, version, showPlan, planStatus,
  }).catch((err) => console.warn("AI control is unavailable:", err));
}

init();
