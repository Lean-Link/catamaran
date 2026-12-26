// The setup assistant: six short pages (keys and mouse, theme, density, quick search, the
// import from Total Commander, AI
// assistant). Every choice takes effect at once in the window behind it; Cancel (or Esc) puts
// everything back, Finish keeps it. What a choice means is in setup.js.

import { el, openModal, closeModal } from "./dialog.js";
import { DENSITIES, KEY_TABLE, MOUSE, THEMES, registrationLine } from "./setup.js";

// The same texts as Options > Quick Search.
const QUICK = [
  ["ctrlAlt", "Ctrl+Alt+letters"],
  ["alt", "Alt+letters (menus then open with F10 or a tap on Alt)"],
  ["letters", "Letters alone (click the command line to type there)"],
  ["typeahead", "Letters alone, without a search box: the cursor jumps as you type, a short pause starts over (Ctrl+E for the command line)"],
  ["off", "Off"],
];

/**
 * Opens the assistant. Resolves true for Finish, false for Cancel.
 * - state(): what is chosen now (setup.js setupState)
 * - choose(what, value): apply one choice at once
 * - mcp: { path, exists } of the catamaran-mcp program, or null when it can't be told
 * - firstRun: the very first start (a welcome line on top)
 * - tcImport: { on } — set by the page "Coming from Total Commander?": the caller opens the
 *   import dialog after Finish when it is on. Without it the page isn't shown.
 */
export function openSetup({ state, choose, mcp, firstRun = false, tcImport = null }) {
  return new Promise((resolve) => {
    let page = 0;
    const body = el("div", { className: "setup-body" });
    const step = el("span", { raw: true, className: "setup-step" });
    const back = el("button", { type: "button", textContent: "Back" });
    const next = el("button", { type: "button", className: "primary", textContent: "Next" });
    const cancel = el("button", { type: "button", textContent: "Cancel" });
    const title = el("h2");
    const dlg = el("dialog", { className: "modal setup" },
      el("div", { className: "setup-head" }, title, step),
      body,
      el("div", { className: "buttons" }, back, next, cancel));

    const finish = (kept) => {
      closeModal(dlg);
      resolve(kept);
    };

    /** A group of radio buttons for one choice. `extra`: one more [id, label] that only shows the current state. */
    function radios(what, options, legend, after) {
      const now = state()[what];
      const box = el("fieldset", { className: "setup-group" });
      if (legend) box.append(el("legend", { textContent: legend }));
      for (const [id, label] of options) {
        const input = el("input", { type: "radio", name: `setup-${what}`, value: id, checked: id === now });
        input.addEventListener("change", () => {
          if (!input.checked) return;
          choose(what, id);
          after?.();
        });
        box.append(el("label", {}, input, el("span", { textContent: label })));
      }
      return box;
    }

    function keyTable() {
      const explorer = state().keys === "explorer";
      return el("table", { className: "setup-keys" },
        ...KEY_TABLE.map(([what, tc, ex]) => el("tr", {}, el("td", { textContent: what }), el("td", { raw: true, textContent: explorer ? ex : tc }))));
    }

    const pages = [
      { title: "Keys and mouse", build() {
        const table = el("div");
        const redraw = () => table.replaceChildren(keyTable());
        redraw();
        return [
          radios("keys", [["tc", "Total Commander keys"], ["explorer", "Explorer-like: the same, plus the keys Windows Explorer uses"]], "Keyboard", redraw),
          table,
          radios("mouse", MOUSE, "Mouse"),
          el("p", { className: "setup-note", textContent: "Every key can be changed later: Options > Misc > Keyboard." }),
        ];
      } },
      { title: "Theme", build() {
        return [
          radios("theme", THEMES, "Light or dark"),
          el("p", { className: "setup-note", textContent: "The window behind this one changes as you choose. Every colour can be set in Options > Color." }),
        ];
      } },
      { title: "Density", build() {
        const custom = state().density === "custom";
        return [
          radios("density", custom ? [...DENSITIES.map(([id, label]) => [id, label]), ["custom", "As it is now (set in Options > Font)"]] : DENSITIES.map(([id, label]) => [id, label]), "Height of the rows and bars"),
          el("p", { className: "setup-note", textContent: "Look at the file lists behind this window. Exact heights and the font are in Options > Font." }),
        ];
      } },
      { title: "Quick search", build() {
        return [
          radios("quickSearch", QUICK, "Jump to a file by typing its name. Start with"),
          el("p", { className: "setup-note", textContent: "Later: Options > Quick Search." }),
        ];
      } },
      ...(tcImport ? [{ title: "Coming from Total Commander?", build() {
        const box = el("input", { type: "checkbox", checked: !!tcImport.on });
        box.addEventListener("change", () => { tcImport.on = box.checked; });
        return [
          el("p", { textContent: "Catamaran can take your folder hotlist, Start menu, button bar and your own shortcuts from Total Commander's settings file." }),
          el("label", { className: "setup-tick" }, box, el("span", { textContent: "Open \"Import from Total Commander\" when I press Finish" })),
          el("p", { className: "setup-note", textContent: "That dialog reads the file only when you press Read there, and writes nothing to it. Later: Configuration > Import from Total Commander." }),
        ];
      } }] : []),
      { title: "Let an AI assistant set it up", build() {
        const line = el("input", { type: "text", readOnly: true, className: "setup-line", value: registrationLine(mcp?.path ?? "catamaran-mcp.exe"), spellcheck: false });
        const copied = el("span", { className: "setup-copied" });
        const copy = el("button", { type: "button", textContent: "Copy" });
        copy.addEventListener("click", async () => {
          try {
            await navigator.clipboard.writeText(line.value);
            copied.textContent = "Copied";
          } catch {
            line.select(); // no clipboard access: the line is selected for Ctrl+C
            copied.textContent = "Press Ctrl+C";
          }
        });
        return [
          el("p", { textContent: "Catamaran comes with a small program, catamaran-mcp, that lets an AI assistant (an MCP client such as Claude Code) find options, change the layout and shortcuts, and open folders for you. Register it once with this line:" }),
          el("div", { className: "setup-copy" }, line, copy, copied),
          mcp && !mcp.exists ? el("p", { className: "setup-warn", textContent: "The program isn't at that place yet. It is built together with Catamaran (cargo build -p catamaran-mcp)." }) : "",
          el("p", { className: "setup-note", textContent: "Catamaran asks you each time an assistant connects (Options > Misc > AI control). To let it also work with files, add --root and a folder to the line; what it plans to do with files is shown to you first, and only you can start it." }),
        ];
      } },
    ];

    function show() {
      const p = pages[page];
      title.textContent = firstRun && page === 0 ? "Welcome to Catamaran" : p.title;
      step.textContent = `${page + 1} / ${pages.length}`;
      body.replaceChildren(
        ...(firstRun && page === 0 ? [el("p", { textContent: "A few short choices; each shows at once in the window behind. Cancel leaves everything as it is. You find this again under Help > Setup Assistant." })] : []),
        ...p.build().filter(Boolean));
      back.disabled = page === 0;
      next.textContent = page === pages.length - 1 ? "Finish" : "Next";
      (body.querySelector("input:checked") ?? next).focus();
    }

    function go(dir) {
      if (page + dir >= pages.length) return finish(true);
      page = Math.max(0, page + dir);
      show();
    }

    back.addEventListener("click", () => go(-1));
    next.addEventListener("click", () => go(1));
    cancel.addEventListener("click", () => finish(false));
    dlg.addEventListener("cancel", (e) => {
      e.preventDefault();
      finish(false);
    });
    dlg.addEventListener("keydown", (e) => {
      e.stopPropagation(); // the file list gets none of these keys
      const plain = !e.ctrlKey && !e.altKey && !e.shiftKey;
      if (plain && e.key === "Enter" && e.target.tagName !== "BUTTON") {
        e.preventDefault();
        go(1);
      } else if (e.altKey && !e.ctrlKey && e.key === "ArrowLeft") {
        e.preventDefault();
        go(-1);
      } else if (e.altKey && !e.ctrlKey && e.key === "ArrowRight") {
        e.preventDefault();
        if (page < pages.length - 1) go(1);
      } else if (/^F\d+$/.test(e.key)) {
        e.preventDefault();
      }
    });

    openModal(dlg);
    show();
  });
}
