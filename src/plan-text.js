// The words and the small sums of the plan pane (planpane.js): what a checked plan says in its
// summary, on each line and after it ran. Pure, so it is tested without a window
// (tests/plan.test.mjs). The check itself and the tree are core/src/plan.rs; `planTree` and
// `planCounts` are the same sums for the browser demo, which has no core.

const COUNTED = [
  ["moved", "moved"],
  ["copied", "copied"],
  ["renamed", "renamed"],
  ["newFolders", "new folder(s)"],
  ["deleted", "to the Recycle Bin"],
];

/** How many steps of a checked plan would run. */
export function stepsToRun(counts) {
  return (counts.moved ?? 0) + (counts.copied ?? 0) + (counts.renamed ?? 0) + (counts.deleted ?? 0) + (counts.newFolders ?? 0);
}

/** "3 moved · 1 new folder(s) · 1 to the Recycle Bin · 2 left out". */
export function summaryText(counts) {
  const parts = COUNTED.filter(([key]) => counts[key] > 0).map(([key, word]) => `${counts[key]} ${word}`);
  if (counts.off > 0) parts.push(`${counts.off} left out`);
  if (counts.problems > 0) parts.push(`${counts.problems} can't run`);
  return parts.length ? parts.join(" · ") : "Nothing to do";
}

/** Who proposed the plan, for the pane's head. */
export function whoText(client) {
  const name = String(client ?? "").trim();
  return name ? `Proposed by ${name}` : "Proposed by an AI tool";
}

const lastPart = (path) => String(path ?? "").split(/[\\/]/).filter(Boolean).pop() ?? "";

/** The words behind a line's name: where the item comes from, or what happens to it. */
export function rowNote(row) {
  if (row.problem) return row.problem;
  switch (row.kind) {
    case "moved": return `moved from ${row.from}`;
    case "copied": return `copy of ${row.from}`;
    case "renamed": return `was ${lastPart(row.from)}`;
    case "deleted": return "goes to the Recycle Bin";
    case "new": return row.op == null ? "new folder, made on the way" : "new folder";
    default: return "";
  }
}

/** The CSS classes of a line. */
export function rowClass(row) {
  return ["pl-row", `pl-${row.kind}`, row.off && "pl-off", row.problem && "pl-bad", row.op == null && "pl-plain"].filter(Boolean).join(" ");
}

/** Can Enter apply the plan as it is ticked now? Returns "" or why not. */
export function whyNotApply(checked) {
  if (checked.counts.problems > 0 || checked.problems.length) return "Some steps can't run as the plan is ticked now: untick them, or drop the plan.";
  if (stepsToRun(checked.counts) === 0) return "Every step is left out: there is nothing to apply.";
  return "";
}

/** What the window says after a plan ran: { ok, text, detail }. */
export function resultText(applied) {
  const { done, total, stoppedAt, error, cancelled } = applied;
  if (!error && !cancelled) return { ok: true, text: `Plan applied: ${done} step(s). Ctrl+Shift+Z takes it back.`, detail: [] };
  const where = stoppedAt == null ? "" : ` at step ${stoppedAt + 1}`;
  return {
    ok: false,
    text: cancelled ? `The plan was stopped${where}: ${done} of ${total} step(s) are done.` : `The plan stopped${where}: ${done} of ${total} step(s) are done.`,
    detail: [error, done > 0 ? "What was done is in the Journal (Commands > Journal) and can be undone there." : "Nothing was changed."].filter(Boolean),
  };
}

// ---------- The tree and the counts, for the browser demo ----------

const unix = (path) => String(path).startsWith("/");
const keyOf = (path) => (unix(path) ? String(path) : String(path).toLowerCase());

/** "C:\\a\\b" → "C:\\a"; "C:\\a" → "C:\\"; a drive → null. Unix: "/a/b" → "/a"; "/a" → "/"; "/" → null. */
export function parentOf(path) {
  if (unix(path)) {
    const cut = path.lastIndexOf("/");
    return path.length === 1 || cut === path.length - 1 ? null : path.slice(0, cut) || "/";
  }
  const cut = path.lastIndexOf("\\");
  if (cut < 0 || cut === path.length - 1) return null;
  const head = path.slice(0, cut);
  return /^[A-Za-z]:$/.test(head) ? head + "\\" : head;
}

const nameOf = (path) => (parentOf(path) == null ? path : path.slice(path.lastIndexOf(unix(path) ? "/" : "\\") + 1));
/** `path` is `folder` or lies in it. */
const within = (path, folder) => {
  const sep = unix(folder) ? "/" : "\\";
  const bare = (s) => (s.endsWith(sep) ? s.slice(0, -1) : s);
  const [p, f] = [bare(keyOf(path)), bare(keyOf(folder))];
  return p === f || p.startsWith(f + sep);
};

/** The same sum as `count` in core/src/plan.rs. */
export function planCounts(steps) {
  const c = { moved: 0, copied: 0, renamed: 0, deleted: 0, newFolders: 0, off: 0, problems: 0 };
  for (const s of steps) {
    if (s.off) c.off++;
    else if (s.problem) c.problems++;
    else {
      c.newFolders += s.implied?.length ?? 0;
      if (s.kind === "new") c.newFolders++;
      else c[s.kind]++;
    }
  }
  return c;
}

/**
 * The same tree as `tree` in core/src/plan.rs, from worked-out steps
 * ({ index, off, kind, source, target, dir, implied, problem, label }): { rows, base }.
 */
export function planTree(steps) {
  const nodes = [];
  const strays = [];
  for (const s of steps) {
    const place = s.target ?? s.source;
    if (!place) {
      strays.push({ path: "", name: s.label ?? "", depth: 0, dir: false, kind: s.kind, from: null, op: s.index, off: !!s.off, problem: s.problem ?? null });
      continue;
    }
    nodes.push({ path: place, name: nameOf(place), dir: !!s.dir, kind: s.kind, from: s.target ? s.source ?? null : null, op: s.index, off: !!s.off, problem: s.problem ?? null });
    for (const folder of s.implied ?? []) nodes.push({ path: folder, name: nameOf(folder), dir: true, kind: "new", from: null, op: null, off: false, problem: null });
  }
  if (!nodes.length) return { rows: strays, base: "" };

  let base = parentOf(nodes[0].path);
  for (const node of nodes.slice(1)) {
    const parent = parentOf(node.path) ?? "";
    while (base != null && !within(parent, base)) base = parentOf(base);
  }
  const baseKey = base == null ? "" : keyOf(base);

  const folders = new Set(nodes.filter((n) => n.dir && !n.problem).map((n) => keyOf(n.path)));
  for (const node of [...nodes]) {
    for (let up = parentOf(node.path); up != null; up = parentOf(up)) {
      if (keyOf(up) === baseKey || folders.has(keyOf(up))) break;
      folders.add(keyOf(up));
      nodes.push({ path: up, name: nameOf(up), dir: true, kind: "folder", from: null, op: null, off: false, problem: null });
    }
  }

  const children = new Map();
  nodes.forEach((node, i) => {
    const parent = parentOf(node.path);
    const k = parent == null ? "" : keyOf(parent);
    children.set(k, [...(children.get(k) ?? []), i]);
  });
  const order = (a, b) => (nodes[b].dir - nodes[a].dir) || nodes[a].name.toLowerCase().localeCompare(nodes[b].name.toLowerCase()) || (nodes[a].op ?? -1) - (nodes[b].op ?? -1);
  const rows = [];
  const walk = (k, depth) => {
    for (const i of [...(children.get(k) ?? [])].sort(order)) {
      const { path, name, dir, kind, from, op, off, problem } = nodes[i];
      rows.push({ path, name, depth, dir, kind, from, op, off, problem });
      const first = nodes.findIndex((n) => keyOf(n.path) === keyOf(path)) === i || kind !== "folder";
      if (dir && first && keyOf(path) !== k) walk(keyOf(path), depth + 1);
    }
  };
  walk(baseKey, 0);
  return { rows: [...rows, ...strays], base: base ?? "" };
}
