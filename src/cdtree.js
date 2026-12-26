// Commands > CD Tree (Alt+F10): picks a folder of the current drive from a tree. The search field
// finds folders anywhere on the drive by a part of their name, in a list of all its folders that
// Rust keeps (src-tauri/src/dirtree.rs); it is read once, and again with Reread (F2).
import { el, openModal, closeModal } from "./dialog.js";
import { createTree } from "./tree.js";

const numFmt = new Intl.NumberFormat();

/** Resolves with the path, or null when cancelled. */
export function cdTreeDialog({ call, listen, root, current, showHidden, formatDate, title = "Change directory: tree", hint = "Enter changes to it" }) {
  return new Promise((resolve) => {
    let hits = [];
    let total = 0;
    let at = -1; // the hit the tree shows
    let info = null; // { scanned, folders } of the list, null while there is none
    let scanning = false;
    let closed = false;
    let timer = 0;
    let asked = 0; // the newest search wins
    let unlisten = null;

    const finish = (value) => {
      if (closed) return;
      closed = true;
      clearTimeout(timer);
      if (scanning) call("dirtree_cancel").catch(() => {});
      unlisten?.();
      tree.destroy();
      closeModal(dlg);
      resolve(value);
    };
    const tree = createTree({ call, root, current, showHidden, onPick: (path) => finish(path) });
    const field = el("input", { type: "text", spellcheck: false, autocomplete: "off", placeholder: "Part of a folder's name, or parent\\name" });
    field.setAttribute("aria-label", "Search for a folder");
    const button = (textContent, title, onclick) => el("button", { type: "button", textContent, title, onclick });
    const prev = button("▲", "Previous folder found (Up)", () => step(-1));
    const next = button("▼", "Next folder found (Down)", () => step(1));
    const reread = button("Reread", "Read the drive's folders again (F2)", () => scan());
    const status = el("p", { className: "opt-note cdtree-status", role: "status" });
    const ok = el("button", { type: "button", className: "primary", textContent: "OK", onclick: () => finish(tree.path()) });
    const cancel = el("button", { type: "button", textContent: "Cancel", onclick: () => finish(null) });
    const dlg = el("dialog", { className: "modal cdtree" },
      el("h2", { textContent: title }),
      el("p", { className: "opt-note", textContent: `Right / Left open and close folders, letters jump to a folder, ${hint}. Tab goes to the search.` }),
      tree.el,
      el("div", { className: "cdtree-search" }, el("span", { textContent: "Search:" }), field, prev, next, reread),
      status,
      el("div", { className: "buttons" }, ok, cancel));

    const listText = () => (info ? `${numFmt.format(info.folders)} folders of ${root}, read ${formatDate(info.scanned)}` : `The first search reads all folders of ${root}`);

    function show(note = "") {
      const text = field.value.trim();
      const found = !text || !info ? "" : !total ? "No folder found. " : `${numFmt.format(at + 1)} of ${numFmt.format(total)}${note}. `;
      if (!scanning) status.textContent = found + listText();
      prev.disabled = at <= 0;
      next.disabled = at >= hits.length - 1;
      reread.disabled = scanning;
    }

    async function step(by) {
      const to = Math.min(Math.max(at + by, 0), hits.length - 1);
      if (to < 0) return show();
      at = to;
      show();
      await tree.reveal(hits[to]);
      if (closed || at !== to) return;
      show(tree.path().toLowerCase() === hits[to].toLowerCase() ? "" : " (no longer there: Reread)");
    }

    async function search() {
      const text = field.value.trim();
      const mine = ++asked;
      if (text && !info) {
        if (!scanning) await scan();
        return; // scan() searches when it is done
      }
      const answer = text ? await call("dirtree_find", { text }) : { paths: [], total: 0 };
      if (closed || mine !== asked) return;
      hits = answer.paths;
      total = answer.total;
      at = -1;
      if (hits.length) await step(1);
      else show();
    }

    async function scan() {
      if (scanning) return;
      scanning = true;
      const say = (n) => { status.textContent = `Reading the folders of ${root}… ${numFmt.format(n)}`; };
      show();
      say(0);
      try {
        unlisten ??= await listen("dirtree-progress", ({ payload }) => scanning && say(payload));
        info = (await call("dirtree_scan", { root })) ?? info;
        scanning = false;
        if (!closed && info) await search();
      } catch (err) {
        scanning = false;
        status.textContent = err?.message ?? String(err);
        reread.disabled = false;
      }
    }

    field.addEventListener("input", () => {
      clearTimeout(timer);
      timer = setTimeout(search, 120);
    });
    field.addEventListener("keydown", (e) => {
      const act = { ArrowDown: () => step(1), ArrowUp: () => step(-1), Enter: () => finish(tree.path()) }[e.key];
      if (!act || e.altKey || e.ctrlKey) return;
      e.preventDefault();
      act();
    });
    dlg.addEventListener("keydown", (e) => {
      if (e.key !== "F2") return;
      e.preventDefault();
      scan();
    });
    dlg.addEventListener("cancel", (e) => {
      e.preventDefault();
      finish(null);
    });
    openModal(dlg);
    tree.redraw();
    tree.focus();
    show();
    call("dirtree_load", { root }).then((loaded) => {
      info ??= loaded;
      if (!closed && !scanning) show();
    }, () => {});
  });
}
