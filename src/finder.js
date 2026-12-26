// Commands > Search (Alt+F7, also the binoculars button; Alt+Shift+F7 in a window of its own):
// find files by name masks, below a start folder, optionally containing a text, within limits,
// in archives, or files that are there more than once. The fields' meaning is in searchform.js;
// the search itself runs in Rust (search.rs) and streams hits here while it goes on.
//
// From the result list: Go to file (Enter or double-click) shows the file in the active panel;
// Feed to listbox puts every result into the active panel as a list you can view, copy, move or
// delete like a folder. The last search is kept while the program runs.

import { ask, el, openModal, closeModal } from "./dialog.js";
import { advancedInUse, archivesIgnored, ATTRIBUTES, completeForm, describeForm, saveSearch, specOf } from "./searchform.js";

const SHOWN_MAX = 5000; // rows drawn in the dialog; every hit is still fed to the panel

let last = null; // the last search's form values
let lastHits = [];
let lastRoot = "";

const numFmt = new Intl.NumberFormat();

/**
 * Opens the Search dialog.
 * - call, listen: the command and event bridges
 * - start: folder to search in (the active panel's)
 * - onGoTo(hit): show one result in the active panel
 * - onFeed(root, hits, title): put the results into the active panel
 * - searches: { list(), set(list) }, the saved searches
 * - ownWindow: { close } in a search window: it stays open after Go to file and Feed to listbox
 * - firstId: ids of the searches count from here (they tell the windows' events apart)
 */
export function openSearch({ call, listen, start, onGoTo, onFeed, searches, ownWindow = null, firstId = 0 }) {
  const v = completeForm(last);
  v.root = start; // as in the original: the active panel's folder every time

  const input = (value, props = {}) => el("input", { type: "text", value, spellcheck: false, autocomplete: "off", ...props });
  const check = (on) => el("input", { type: "checkbox", checked: on });
  const select = (value, options) => {
    const s = el("select", {}, ...options.map(([val, label]) => new Option(label, val)));
    s.value = value;
    return s;
  };
  const labelled = (text, control, extra) => el("label", { className: "find-row" }, el("span", { textContent: text }), control, extra);
  const boxed = (box, text, title = "") => el("label", { title }, box, ` ${text}`);
  const unitSel = (u) => select(u, [["b", "bytes"], ["k", "KB"], ["m", "MB"], ["g", "GB"]]);
  const sizeIn = (value) => input(value, { inputMode: "numeric", className: "num-in", placeholder: "any" });

  /** Every field, by its name in the form (searchform.js). */
  const fields = {
    mask: input(v.mask, { ariaLabel: "Search for" }),
    root: input(v.root),
    depth: select(v.depth, [["all", "all levels"], ["0", "this folder only"], ["1", "1 level"], ["2", "2 levels"], ["3", "3 levels"], ["5", "5 levels"]]),
    kind: select(v.kind, [["all", "Files and folders"], ["files", "Files only"], ["dirs", "Folders only"]]),
    archives: check(v.archives),
    useText: check(v.useText),
    text: input(v.text, { placeholder: "Text inside the files", ariaLabel: "Text to find" }),
    matchCase: check(v.matchCase),
    utf16: check(v.utf16),
    minSize: sizeIn(v.minSize), minUnit: unitSel(v.minUnit),
    maxSize: sizeIn(v.maxSize), maxUnit: unitSel(v.maxUnit),
    after: el("input", { type: "date", value: v.after }),
    before: el("input", { type: "date", value: v.before }),
    comment: input(v.comment, { placeholder: "any" }),
    ...Object.fromEntries(ATTRIBUTES.map(([key]) => [key, select(v[key], [["", "any"], ["yes", "set"], ["no", "not set"]])])),
    dup: check(v.dup), dupName: check(v.dupName), dupSize: check(v.dupSize), dupContents: check(v.dupContents),
  };
  const values = () => Object.fromEntries(Object.entries(fields).map(([k, n]) => [k, n.type === "checkbox" ? n.checked : n.value]));
  function fill(form) {
    for (const [k, n] of Object.entries(fields)) {
      if (n.type === "checkbox") n.checked = form[k];
      else n.value = form[k];
    }
    sync();
  }
  const { mask: maskIn, root: rootIn } = fields;
  const hereBtn = el("button", { type: "button", textContent: "Current folder", title: "Search in the active panel's folder", onclick: () => { rootIn.value = start; } });
  fields.text.addEventListener("input", () => { fields.useText.checked = fields.text.value !== ""; });

  // ---------- Pages ----------

  const savedList = el("select", { size: 6, ariaLabel: "Saved searches" });
  const loadBtn = el("button", { type: "button", textContent: "Load" });
  const saveBtn = el("button", { type: "button", textContent: "Save as…" });
  const deleteBtn = el("button", { type: "button", textContent: "Delete" });
  const dupBoxes = [fields.dupName, fields.dupSize, fields.dupContents];
  const pages = [
    ["General", el("div", { className: "find-page" },
      labelled("Search for:", maskIn, el("small", { textContent: "*.rs;*.toml  ·  | *.bak  ·  | target\\  ·  no * = anywhere in the name" })),
      labelled("Search in:", rootIn, hereBtn),
      el("div", { className: "find-cols" },
        labelled("Subfolders:", fields.depth),
        labelled("Find:", fields.kind),
        boxed(fields.archives, "Search archives", "Also inside zip, 7z and rar files that have no password")),
      el("fieldset", { className: "opt-group" }, el("legend", {}, boxed(fields.useText, "Find text")),
        fields.text,
        el("div", { className: "find-cols" },
          boxed(fields.matchCase, "Match case"),
          boxed(fields.utf16, "Also UTF-16", "Also look for the text as UTF-16, the encoding of many Windows text files"))))],
    ["Advanced", el("div", { className: "find-page" },
      el("div", { className: "find-cols" },
        labelled("Size at least:", fields.minSize, fields.minUnit),
        labelled("at most:", fields.maxSize, fields.maxUnit)),
      el("div", { className: "find-cols" },
        labelled("Modified from:", fields.after),
        labelled("to:", fields.before)),
      labelled("Comment contains:", fields.comment),
      el("div", { className: "find-attrs" }, ...ATTRIBUTES.map(([key, label]) => labelled(`${label}:`, fields[key]))),
      el("div", { className: "find-cols" },
        boxed(fields.dup, "Find duplicate files:"),
        boxed(fields.dupName, "same name"), boxed(fields.dupSize, "same size"), boxed(fields.dupContents, "same contents")))],
    ["Load/Save", el("div", { className: "find-page find-saved" }, savedList,
      el("div", { className: "find-saved-buttons" }, loadBtn, saveBtn, deleteBtn))],
  ];
  const tabs = pages.map(([title, page], i) => {
    const tab = el("button", { type: "button", className: "find-tab", textContent: title });
    tab.setAttribute("role", "tab");
    page.setAttribute("role", "tabpanel");
    page.setAttribute("aria-label", title);
    tab.addEventListener("click", () => showPage(i));
    return tab;
  });
  /** All pages lie in the same place, as high as the highest, so nothing jumps. */
  function showPage(n) {
    pages.forEach(([, page], i) => page.classList.toggle("shown", i === n));
    tabs.forEach((t, i) => {
      t.setAttribute("aria-selected", String(i === n));
      t.tabIndex = i === n ? 0 : -1;
    });
  }
  const tabBar = el("div", { className: "find-tabs" }, ...tabs);
  tabBar.setAttribute("role", "tablist");
  tabBar.addEventListener("keydown", (e) => {
    const step = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const n = (tabs.indexOf(document.activeElement) + step + tabs.length) % tabs.length;
    showPage(n);
    tabs[n].focus();
  });

  function drawSaved(name) {
    const saved = searches.list();
    savedList.replaceChildren(...saved.map((s) => new Option(s.name, s.name)));
    savedList.value = name ?? saved[0]?.name ?? "";
    loadBtn.disabled = deleteBtn.disabled = !saved.length;
  }
  const chosen = () => searches.list().find((s) => s.name === savedList.value);
  function loadSaved() {
    const s = chosen();
    if (!s) return;
    fill(completeForm(s.form));
    showPage(0);
    maskIn.focus();
  }
  loadBtn.addEventListener("click", loadSaved);
  savedList.addEventListener("dblclick", loadSaved);
  savedList.addEventListener("keydown", (e) => {
    if (e.key !== "Enter") return;
    e.preventDefault();
    loadSaved();
  });
  saveBtn.addEventListener("click", async () => {
    const name = await ask({
      title: "Save search", message: "Save all fields of this search, with its folder, as:", input: savedList.value,
      buttons: [{ label: "Save", kind: "primary" }, { label: "Cancel", value: null }],
    });
    if (!name?.trim()) return;
    searches.set(saveSearch(searches.list(), name, values()));
    drawSaved(name.trim());
  });
  deleteBtn.addEventListener("click", () => {
    const s = chosen();
    if (s) searches.set(searches.list().filter((x) => x !== s));
    drawSaved();
  });

  /** What depends on other fields; conditions on the other page are named on its tab. */
  function sync() {
    const f = values();
    for (const b of dupBoxes) b.disabled = !f.dup;
    const used = advancedInUse(f);
    tabs[1].textContent = used.length ? "Advanced •" : "Advanced";
    tabs[1].title = used.length ? `In use: ${used.join(", ")}` : "";
  }

  const list = el("div", { className: "find-results", tabIndex: 0, role: "listbox" });
  list.setAttribute("aria-label", "Search results");
  const status = el("p", { className: "find-status", role: "status" });

  const startBtn = el("button", { type: "submit", className: "primary", textContent: "Start search" });
  const stopBtn = el("button", { type: "button", textContent: "Stop", disabled: true });
  const goBtn = el("button", { type: "button", textContent: "Go to file", disabled: true });
  const feedBtn = el("button", { type: "button", textContent: "Feed to listbox", disabled: true });
  const newBtn = el("button", { type: "button", textContent: "New search" });
  const closeBtn = el("button", { type: "button", textContent: "Close" });

  const form = el("form", { className: "find-form" },
    el("h2", { textContent: "Find files" }),
    tabBar,
    el("div", { className: "find-pages" }, ...pages.map(([, page]) => page)),
    el("div", { className: "buttons find-top" }, startBtn, stopBtn, newBtn),
    list,
    status,
    el("div", { className: "buttons" }, goBtn, feedBtn, closeBtn),
  );
  const dlg = el("dialog", { className: "modal finder" }, form);

  // ---------- Results ----------

  let hits = last ? lastHits : [];
  let root = last ? lastRoot : "";
  let cursor = -1;
  let running = false;
  let runId = firstId;

  function addRows(batch) {
    const frag = document.createDocumentFragment();
    for (const h of batch) {
      const i = hits.length;
      hits.push(h);
      if (i >= SHOWN_MAX) continue;
      const row = el("div", { className: "find-row-item" + (h.isDir ? " dir" : "") + (h.group && h.group !== hits[i - 1]?.group && i ? " first" : ""), title: h.path, textContent: h.isDir ? `[${h.rel}]` : h.rel });
      row.dataset.i = i;
      row.setAttribute("role", "option");
      frag.append(row);
    }
    list.append(frag);
    if (cursor === -1 && hits.length) setCursor(0);
    syncButtons();
  }

  function setCursor(i) {
    if (!hits.length) return;
    i = Math.min(Math.max(i, 0), Math.min(hits.length, SHOWN_MAX) - 1);
    list.children[cursor]?.classList.remove("cursor");
    cursor = i;
    list.children[cursor]?.classList.add("cursor");
    list.children[cursor]?.scrollIntoView({ block: "nearest" });
  }

  function syncButtons() {
    goBtn.disabled = cursor < 0 || running;
    feedBtn.disabled = !hits.length || running;
    startBtn.disabled = running;
    stopBtn.disabled = !running;
  }

  function clearResults() {
    hits = [];
    cursor = -1;
    list.replaceChildren();
    status.textContent = "";
    syncButtons();
  }

  // ---------- Running ----------

  function remember() {
    last = values();
    lastHits = hits;
    lastRoot = root;
  }

  async function run() {
    if (running) return;
    clearResults();
    const form = values();
    const spec = specOf(form);
    root = spec.root;
    if (!root) return void (status.textContent = "Type the folder to search in.");
    if (form.dup && !(form.dupName || form.dupSize || form.dupContents)) {
      return void (status.textContent = "Duplicates: tick what must be the same (Advanced).");
    }
    running = true;
    syncButtons();
    status.textContent = "Searching…";
    const id = ++runId;
    let received = 0;
    const offHits = await listen("search-hits", ({ payload }) => {
      if (payload.id !== id) return;
      received += payload.hits.length;
      addRows(payload.hits);
    });
    const offProgress = await listen("search-progress", ({ payload }) => {
      if (payload.id !== id || !running) return;
      status.textContent = `Searching… ${numFmt.format(payload.found)} found in ${numFmt.format(payload.files)} files, ${numFmt.format(payload.dirs)} folders — ${payload.current}`;
    });
    try {
      const s = await call("search_start", { id, spec });
      // The last batch of hits may arrive just after the result.
      const until = Date.now() + 1500;
      while (received < s.found && Date.now() < until) await new Promise((r) => setTimeout(r, 20));
      const secs = (s.millis / 1000).toLocaleString(undefined, { maximumFractionDigits: 1 });
      status.textContent = `${s.cancelled ? "Stopped. " : ""}Found ${numFmt.format(hits.length)} ${form.dup ? `file(s) in ${numFmt.format(hits.at(-1)?.group ?? 0)} group(s) of duplicates` : spec.text ? "file(s) containing the text" : "item(s)"}`
        + ` (${numFmt.format(s.files)} files and ${numFmt.format(s.dirs)} folders searched in ${secs} s)`
        + (s.truncated ? `. Stopped at ${numFmt.format(hits.length)} results.` : "")
        + (archivesIgnored(form) && `. ${archivesIgnored(form).slice(0, -1)}`)
        + (s.unreadable ? `. ${numFmt.format(s.unreadable)} item(s) couldn't be read.` : "")
        + (hits.length > SHOWN_MAX ? ` The first ${numFmt.format(SHOWN_MAX)} are listed; Feed to listbox takes all.` : "");
    } catch (err) {
      status.textContent = err?.message ?? String(err);
    } finally {
      offHits();
      offProgress();
      running = false;
      syncButtons();
      remember();
      if (hits.length) list.focus();
    }
  }

  function stop() {
    if (running) call("search_cancel").catch(() => {});
  }

  // ---------- Leaving ----------

  let closed = false;
  function close() {
    if (closed) return;
    closed = true;
    stop();
    remember();
    closeModal(dlg);
    ownWindow?.close();
  }

  function goTo() {
    const hit = hits[cursor];
    if (!hit || running) return;
    if (!ownWindow) close();
    onGoTo(hit);
  }

  function feed() {
    if (!hits.length || running) return;
    // A panel's list holds files on a disk; what is inside archives is reached with Go to file.
    const outside = hits.filter((h) => !h.inArchive);
    const left = hits.length - outside.length;
    if (!outside.length) return void (status.textContent = "All results are inside archives: use Go to file.");
    if (!ownWindow) close();
    onFeed(root, outside, describeForm(values()) + (left ? `, without ${numFmt.format(left)} in archives` : ""));
  }

  form.addEventListener("input", sync);
  form.addEventListener("submit", (e) => {
    e.preventDefault();
    run();
  });
  stopBtn.addEventListener("click", stop);
  newBtn.addEventListener("click", () => {
    stop();
    clearResults();
    showPage(0);
    maskIn.focus();
    maskIn.select();
  });
  goBtn.addEventListener("click", goTo);
  feedBtn.addEventListener("click", feed);
  closeBtn.addEventListener("click", close);
  list.addEventListener("mousedown", (e) => {
    const row = e.target.closest(".find-row-item");
    if (row) setCursor(Number(row.dataset.i));
  });
  list.addEventListener("dblclick", (e) => {
    if (e.target.closest(".find-row-item")) goTo();
  });
  list.addEventListener("keydown", (e) => {
    const page = Math.max(1, Math.floor(list.clientHeight / 20) - 1);
    const act = {
      ArrowDown: () => setCursor(cursor + 1), ArrowUp: () => setCursor(cursor - 1),
      PageDown: () => setCursor(cursor + page), PageUp: () => setCursor(cursor - page),
      Home: () => setCursor(0), End: () => setCursor(hits.length - 1),
      Enter: () => goTo(),
    }[e.key];
    if (act) {
      e.preventDefault();
      act();
    }
  });
  dlg.addEventListener("cancel", (e) => {
    // Esc: stops a running search first, closes the dialog when idle.
    e.preventDefault();
    if (running) stop();
    else close();
  });
  // Keys inside the dialog never reach the panels.
  dlg.addEventListener("keydown", (e) => {
    if (e.key === "F7" && e.altKey) e.preventDefault();
    e.stopPropagation();
  });

  showPage(0);
  drawSaved();
  sync();
  openModal(dlg);
  if (hits.length) {
    // Reopened: the last results are still there.
    const old = hits;
    hits = [];
    addRows(old);
    status.textContent = `${numFmt.format(hits.length)} result(s) of the last search.`;
    list.focus();
  } else {
    maskIn.focus();
    maskIn.select();
  }
  syncButtons();
}
