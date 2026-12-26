// Options > Layout > Drive buttons: one bar for the active panel, or one for each panel.
// Also the drive names as everywhere in the window: `[-c-]`, lower case.
import { el } from "./dialog.js";

/** `C:\` -> `c`; a share without a letter -> its root. */
export function driveName(root) {
  const letter = /^([a-z]):/i.exec(root);
  if (letter) return letter[1].toLowerCase();
  // A Unix mount point: `/` itself, or its last folder (`/media/me/STICK` is `STICK`).
  if (root.startsWith("/")) return root === "/" ? "/" : root.replace(/\/+$/, "").split("/").pop();
  return root.replace(/\\$/, "");
}

/** Which bars there are: [] | ["both"] | ["left", "right"]. */
export const driveBars = (layout) => (!layout.driveButtons ? [] : layout.driveButtons2 ? ["left", "right"] : ["both"]);

const GLYPH = { fixed: "▭", removable: "▯", network: "⇄", cdrom: "◎", ram: "▤" };

/**
 * app: { drives(), settings, panel(side) (for "both": the active panel), rootOf(path), open(p, root) }
 * Returns { build(), sync() }: build after the drives or the layout change, sync after a panel moved.
 */
export function createDriveBars(app) {
  const bars = new Map(); // "both" | "left" | "right" -> element

  function build() {
    for (const bar of bars.values()) bar.remove();
    bars.clear();
    for (const side of driveBars(app.settings.layout)) {
      const bar = el("div", { className: "drive-bar", ariaLabel: side === "both" ? "Drives" : `Drives, ${side} panel` },
        ...app.drives().map((d) => {
          const b = el("button", { raw: true, type: "button", tabIndex: -1, title: d.label ? `${d.root}  ${d.label}` : d.root },
            el("span", { className: "glyph", textContent: GLYPH[d.kind] ?? GLYPH.fixed, ariaHidden: "true" }), driveName(d.root));
          b.dataset.root = d.root;
          // No focus change: the keys stay with the file list.
          b.addEventListener("mousedown", (e) => e.preventDefault());
          b.addEventListener("click", () => app.open(app.panel(side), d.root));
          return b;
        }));
      bar.setAttribute("role", "toolbar");
      if (side === "both") document.querySelector(".panels").before(bar);
      else app.panel(side).root.prepend(bar);
      bars.set(side, bar);
    }
    sync();
  }

  function sync() {
    for (const [side, bar] of bars) {
      const p = app.panel(side);
      const root = p?.path ? app.rootOf(p.path) : null;
      for (const b of bar.children) b.setAttribute("aria-pressed", String(b.dataset.root === root));
    }
  }

  return { build, sync };
}
