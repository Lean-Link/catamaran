// Show > Separate Tree (Ctrl+Shift+F8): one folder tree beside the panels that goes with the active
// one, or a tree for each panel. Moving in a tree shows the folder in its panel; Enter or
// Esc goes back to the files. A tree follows its panel into every folder it opens.
import { createTree } from "./tree.js";
import { cleanTrees, cleanTreeWidth, panelGrid } from "./panellayout.js";

const samePath = (a, b) => a.replace(/\\+$/, "").toLowerCase() === b.replace(/\\+$/, "").toLowerCase();

/**
 * app: { settings, panels, box (.panels), call, load(p, path), activate(side, focus), focusPanel(p),
 * activePanel(), realDir(p), rootOf(path), saveSettings() }
 */
export function createSeparateTrees(app) {
  const { settings } = app;
  const slots = new Map(); // "tl" | "tr" -> { el, tree, root, timer, moving }
  const count = () => cleanTrees(settings.layout.separateTree);
  const panelOf = (area) => (count() === 2 ? app.panels[area === "tl" ? "left" : "right"] : app.activePanel());

  /** The window's layout from the settings: trees, bar 2, panels side by side or above each other. */
  function layout() {
    const { separateTree, treeWidth, vertical, buttonBar2 } = settings.layout;
    const grid = panelGrid({ trees: separateTree, treeWidth, vertical, vbar: buttonBar2 !== false });
    app.box.style.gridTemplateColumns = grid.columns;
    app.box.style.gridTemplateRows = grid.rows;
    app.box.style.gridTemplateAreas = grid.areas;
    app.box.classList.toggle("vertical", !!vertical);
    const want = ["tl", "tr"].slice(0, count());
    for (const [area, slot] of slots) {
      if (want.includes(area)) continue;
      const had = slot.tree?.hasFocus();
      drop(slot);
      slot.el.remove();
      slots.delete(area);
      if (had) app.focusPanel(app.activePanel());
    }
    for (const area of want) if (!slots.has(area)) slots.set(area, open(area));
    follow();
  }

  function open(area) {
    const box = document.createElement("div");
    box.className = "septree";
    box.style.gridArea = area;
    const grip = document.createElement("div");
    grip.className = "septree-grip";
    grip.addEventListener("pointerdown", (e) => {
      e.preventDefault();
      grip.setPointerCapture(e.pointerId);
      const start = e.clientX - cleanTreeWidth(settings.layout.treeWidth);
      const drag = (ev) => {
        settings.layout.treeWidth = cleanTreeWidth(ev.clientX - start);
        layout();
      };
      grip.addEventListener("pointermove", drag);
      grip.addEventListener("lostpointercapture", () => {
        grip.removeEventListener("pointermove", drag);
        app.saveSettings();
      }, { once: true });
    });
    box.append(grip);
    app.box.append(box);
    return { el: box, tree: null, root: "", timer: 0, moving: null, area };
  }

  function drop(slot) {
    clearTimeout(slot.timer);
    slot.tree?.destroy();
    slot.tree = null;
  }

  function plant(slot, root, dir) {
    const had = slot.tree?.hasFocus();
    drop(slot);
    slot.root = root;
    const go = (path, then) => {
      clearTimeout(slot.timer);
      slot.moving = path;
      app.load(panelOf(slot.area), path).finally(() => {
        if (slot.moving === path) slot.moving = null;
      });
      then?.();
    };
    slot.tree = createTree({
      call: app.call, root, current: dir, showHidden: () => settings.showHidden,
      onMove: (path) => {
        clearTimeout(slot.timer);
        slot.moving = path;
        slot.timer = setTimeout(() => go(path), 200);
      },
      onPick: (path) => go(path, () => app.activate(panelOf(slot.area).side)),
      onFocus: () => app.activate(panelOf(slot.area).side, false),
      onEscape: () => app.focusPanel(panelOf(slot.area)),
    });
    slot.el.prepend(slot.tree.el);
    slot.tree.redraw();
    if (had) slot.tree.focus();
  }

  /**
   * After panel `p` opened or reread a folder (no `p`: after the active panel or the layout
   * changed): its tree shows it, unless the user has already moved on in the tree.
   */
  function follow(p) {
    for (const slot of slots.values()) {
      const mine = panelOf(slot.area);
      if (!mine?.path || (p && p !== mine)) continue;
      const dir = app.realDir(mine);
      const root = app.rootOf(dir);
      if (!slot.tree || root.toUpperCase() !== slot.root.toUpperCase()) {
        if (slot.moving && !samePath(slot.moving, dir)) continue;
        plant(slot, root, dir);
        continue;
      }
      if (p && !mine.arc && !mine.feed) slot.tree.learn(dir, mine.entries);
      if (slot.moving && !samePath(slot.moving, dir)) continue;
      if (!samePath(slot.tree.path(), dir)) slot.tree.reveal(dir);
    }
  }

  /** After Options: hidden folders may show now, rows may be higher. */
  function replant() {
    for (const slot of slots.values()) if (slot.tree) plant(slot, slot.root, slot.tree.path());
    layout();
  }

  /** 0, 1 or 2 trees; without a number the next state, as Ctrl+Shift+F8. */
  function set(n = (count() + 1) % 3) {
    settings.layout.separateTree = cleanTrees(n);
    layout();
    app.saveSettings();
  }

  return { layout, follow, replant, set, count };
}
