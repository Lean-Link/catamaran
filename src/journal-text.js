// The operation journal's texts (journal.js shows them): what an entry is called, whose it is,
// what Undo would do and what it did. No DOM here, so tests/journal.test.mjs runs it.
// An entry is what `journal_list` returns (core/src/journal.rs, `Info`).

const KINDS = {
  copy: "Copy", move: "Move", rename: "Rename", delete: "Delete", newFolder: "New folder", newFile: "New file",
  multiRename: "Multi-Rename", pack: "Pack", unpack: "Unpack", sync: "Synchronize", tool: "File tool", plan: "AI plan",
};

export const kindLabel = (kind) => KINDS[kind] ?? String(kind);

/** "You" for the window, "AI (client name)" for an MCP client. */
export function whoLabel(who) {
  if (who === "window") return "You";
  const mcp = /^mcp(?::\s*(.*))?$/.exec(who ?? "");
  if (mcp) return mcp[1] ? `AI (${mcp[1]})` : "AI";
  return who || "?";
}

/** Whether Undo can still do something for this entry. */
export const canUndo = (e) => e.open > 0;

/** The list's last column. Empty: everything can be undone. */
export function stateLabel(e) {
  if (e.state === "undone") return "Undone";
  if (e.state === "partly") return e.open > 0 ? "Undone in part" : "Undone in part, the rest can't be";
  if (!e.open) return "Can't be undone";
  return e.lost ? "Can be undone in part" : "";
}

/** "Copy: report.txt and 2 more" */
export const whatText = (e) => (e.what ? `${kindLabel(e.kind)}: ${e.what}` : kindLabel(e.kind));

const steps = (n) => (n === 1 ? "1 step" : `${n} steps`);

/** What Undo would do, as the question asked before it runs. */
export function undoQuestion(e) {
  const how = {
    copy: "The copies it made are removed, as far as they are unchanged since. Files it replaced come back if they were kept.",
    move: "The items go back to where they were, as far as their old places are free.",
    rename: "The item gets its old name back.",
    multiRename: "The items get their old names back.",
    delete: "The items come back out of the Recycle Bin, as far as their places are free.",
    newFolder: "The folder is removed again if it is still empty.",
    newFile: "The file is removed again if it is unchanged since.",
    pack: "The archive it made is removed if it is unchanged since.",
    unpack: "The unpacked files are removed, as far as they are unchanged since. Files they replaced come back if they were kept.",
    sync: "Copied files are removed and deleted ones come back, as far as that is safe.",
    tool: "The files it made are removed, as far as they are unchanged since.",
    plan: "Every step of the plan is reversed, as far as that is safe.",
  }[e.kind] ?? "It is reversed as far as that is safe.";
  const rest = e.lost ? ` ${steps(e.lost)} of it can't be undone.` : "";
  return `${how}${rest}`;
}

/** Lines about the selected entry, under the list. */
export function detailLines(e) {
  const lines = [`${whatText(e)}${e.place ? `  ·  ${e.place}` : ""}`];
  if (e.state === "undone") lines.push("Undone.");
  else if (e.state === "partly") lines.push(e.open > 0 ? `Undone in part: ${steps(e.open)} can still be tried.` : "Undone in part; the rest can't be undone.");
  else if (!e.open) lines.push("Nothing of it can be undone: it deleted for good, or replaced files that weren't kept.");
  else lines.push(undoQuestion(e));
  return [...lines, ...(e.notes ?? []).slice(0, 50)];
}

/** What an undo did: { title, message, detail } for a message box. `detail` lists what stayed. */
export function reportText(r) {
  const notes = (r.notes ?? []).filter(Boolean);
  if (!r.left && !notes.length) return { title: "Undone", message: `Undone: ${steps(r.undone)}.`, detail: null };
  const message = r.undone ? `Undone: ${steps(r.undone)}. ${steps(r.left)} left as ${r.left === 1 ? "it is" : "they are"}:` : `Nothing could be undone; ${steps(r.left)} left as ${r.left === 1 ? "it is" : "they are"}:`;
  return { title: r.undone ? "Undone in part" : "Not undone", message, detail: notes.length ? notes : null };
}
