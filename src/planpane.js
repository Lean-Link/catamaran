// The plan pane: a plan an AI client proposed (catamaran-mcp, plan_propose), shown in the other
// panel as the tree it would leave. Nothing runs until the user presses Enter here (or clicks
// Apply); Esc drops the plan; Space leaves a step out. The words are plan-text.js, the check and
// the tree core/src/plan.rs.
//
// The pane never takes the keyboard by itself: a plan that arrives while the user types must not
// catch a stray Enter. And it acts only on keys and clicks that come from the user (isTrusted):
// a script can't press Enter for them.

import { el } from "./dialog.js";
import { rowClass, rowNote, summaryText, whoText, whyNotApply } from "./plan-text.js";

/**
 * { plan, checked, client, check(skip) → checked, onApply(skip), onDrop(), onLeave() }
 * → { root, focus, owns, key, update, say, setBusy, skip }
 */
export function createPlanPane({ plan, checked, client, check, onApply, onDrop, onLeave }) {
  const off = new Set(); // steps left out
  let state = checked;
  let cursor = 0;
  let busy = false;
  let asked = 0; // the newest check that was asked for; older answers are dropped

  const title = el("span", { className: "pl-title", raw: true, textContent: plan.title, title: plan.title });
  const who = el("span", { className: "pl-who", raw: true, textContent: whoText(client) });
  const base = el("div", { className: "pl-base", raw: true });
  const sum = el("div", { className: "pl-sum", raw: true });
  const list = el("div", { className: "pl-list", tabIndex: 0, role: "listbox", ariaLabel: "Plan" });
  const note = el("div", { className: "pl-note", raw: true });
  const applyBtn = el("button", { type: "button", className: "pl-btn pl-apply", textContent: "Apply (Enter)" });
  const dropBtn = el("button", { type: "button", className: "pl-btn", textContent: "Drop (Esc)" });
  const hint = el("span", { className: "pl-hint", textContent: "Nothing has changed yet. Space leaves a step out." });
  const root = el("div", { className: "plan-pane" },
    el("div", { className: "pl-head" }, el("span", { className: "pl-tag", textContent: "Plan" }), title, who),
    base, sum, list, note,
    el("div", { className: "pl-foot" }, applyBtn, dropBtn, hint));

  function say(text, bad = false) {
    note.textContent = text ?? "";
    note.classList.toggle("pl-bad", !!bad);
    note.hidden = !text;
  }

  function render() {
    base.textContent = state.base ? `In ${state.base}` : "";
    base.hidden = !state.base;
    sum.textContent = summaryText(state.counts);
    cursor = Math.max(0, Math.min(cursor, state.rows.length - 1));
    list.replaceChildren(...state.rows.map((row, i) => {
      const tick = row.op == null ? el("span", { className: "pl-tick" }) : el("span", { className: "pl-tick pl-box", raw: true, textContent: row.off ? "" : "✓" });
      const line = el("div", { className: rowClass(row), role: "option", ariaSelected: String(i === cursor) },
        tick,
        el("span", { className: "pl-name", raw: true, textContent: row.dir ? `[${row.name}]` : row.name }),
        el("span", { className: "pl-what", raw: true, textContent: rowNote(row) }));
      line.style.paddingLeft = `${6 + row.depth * 16}px`;
      line.title = row.path;
      line.addEventListener("mousedown", (e) => {
        if (!e.isTrusted) return;
        cursor = i;
        mark();
        if (e.target === tick && row.op != null) toggle();
      });
      return line;
    }));
    const why = whyNotApply(state);
    applyBtn.disabled = busy || !!why;
    dropBtn.disabled = busy;
    mark();
  }

  function mark() {
    [...list.children].forEach((line, i) => line.setAttribute("aria-selected", String(i === cursor)));
    list.children[cursor]?.scrollIntoView({ block: "nearest" });
  }

  async function toggle() {
    const row = state.rows[cursor];
    if (busy || !row || row.op == null) return;
    if (off.has(row.op)) off.delete(row.op);
    else off.add(row.op);
    const mine = ++asked;
    const at = row.path;
    let next;
    try {
      next = await check([...off]);
    } catch (err) {
      return say(String(err?.message ?? err), true);
    }
    if (mine !== asked) return;
    update(next, at);
  }

  /** A new check result; the cursor stays on the line of `at`. */
  function update(next, at = state.rows[cursor]?.path) {
    state = next;
    const found = state.rows.findIndex((r) => r.path === at);
    if (found >= 0) cursor = found;
    say(whyNotApply(state) && state.counts.problems > 0 ? whyNotApply(state) : "", true);
    render();
  }

  function apply() {
    if (busy) return;
    const why = whyNotApply(state);
    if (why) return say(why, true);
    onApply([...off]);
  }

  /** A key while the keyboard is in the pane. Returns true when the key is used up. */
  function key(e) {
    if (!e.isTrusted) return false;
    if (e.ctrlKey || e.altKey || e.metaKey) return false;
    const page = Math.max(1, Math.floor(list.clientHeight / (list.firstElementChild?.offsetHeight || 20)) - 1);
    const moves = { ArrowUp: -1, ArrowDown: 1, PageUp: -page, PageDown: page, Home: -Infinity, End: Infinity };
    if (e.key in moves) {
      cursor = Math.max(0, Math.min(state.rows.length - 1, moves[e.key] === -Infinity ? 0 : moves[e.key] === Infinity ? state.rows.length - 1 : cursor + moves[e.key]));
      mark();
    } else if (e.key === " " || e.key === "Insert") toggle();
    else if (e.key === "Enter") apply();
    else if (e.key === "Escape") {
      if (!busy) onDrop();
    } else if (e.key === "Tab") onLeave();
    else return false;
    e.preventDefault();
    return true;
  }

  applyBtn.addEventListener("click", (e) => e.isTrusted && apply());
  dropBtn.addEventListener("click", (e) => e.isTrusted && !busy && onDrop());

  say("");
  render();
  return {
    root,
    focus: () => list.focus({ preventScroll: true }),
    owns: (node) => root.contains(node),
    key,
    update,
    say,
    setBusy(on) {
      busy = on;
      root.classList.toggle("pl-busy", on);
      render();
    },
    skip: () => [...off],
  };
}
