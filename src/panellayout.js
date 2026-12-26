// Where the panels, the separate trees (Show > Separate Tree), the splitter and button bar 2 go in
// the window: the CSS grid of .panels, side by side or one above the other (Vertical Arrangement).

/** The size of the line between the panels, and the width of button bar 2 (styles.css .vbar). */
const SPLITTER = "4px";
const VBAR = "28px";
export const TREE_MIN = 100;
export const TREE_MAX = 800;

export const cleanTrees = (n) => ([0, 1, 2].includes(n) ? n : 0);
export const cleanTreeWidth = (w) => Math.min(TREE_MAX, Math.max(TREE_MIN, Math.round(Number(w)) || 220));

/**
 * { trees: 0 | 1 | 2, treeWidth, vertical, vbar } -> { columns, rows, areas } for the grid. Areas:
 * tl / tr trees of the left (or only) and right panel, left, sp (splitter), vb (bar 2), right.
 * One tree stands at the window's left edge; two stand left of their panel.
 */
export function panelGrid({ trees, treeWidth, vertical, vbar }) {
  const n = cleanTrees(trees);
  const tree = `${cleanTreeWidth(treeWidth)}px`;
  if (!vertical) {
    const cols = [n > 0 && ["tl", tree], ["left", "minmax(0, 1fr)"], ["sp", SPLITTER], vbar && ["vb", VBAR], n > 1 && ["tr", tree], ["right", "minmax(0, 1fr)"]].filter(Boolean);
    return { columns: cols.map((c) => c[1]).join(" "), rows: "minmax(0, 1fr)", areas: `"${cols.map((c) => c[0]).join(" ")}"` };
  }
  const line = (tl, main) => `"${[vbar && "vb", n > 0 && tl, main].filter(Boolean).join(" ")}"`;
  return {
    columns: [vbar && VBAR, n > 0 && tree, "minmax(0, 1fr)"].filter(Boolean).join(" "),
    rows: `minmax(0, 1fr) ${SPLITTER} minmax(0, 1fr)`,
    areas: [line("tl", "left"), line(n > 1 ? "sp" : "tl", "sp"), line(n > 1 ? "tr" : "tl", "right")].join(" "),
  };
}
