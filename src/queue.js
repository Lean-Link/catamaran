// Background transfers: F5 / F6 → "Queue (F2)" puts a copy or move in a queue instead of running
// it with a progress dialog, so you keep working while it runs. Jobs run one after another; an
// operation started from the panels runs beside them, unless it works on the same files: then
// it waits for the running job (lanes.js). Commands > Background Transfer Manager lists the jobs; the chip in
// the top bar shows the running one.

import { el, openModal, closeModal, progress } from "./dialog.js";
import { createLanes } from "./lanes.js";

/**
 * - call / listen: Tauri invoke and event listen (listen may be null in the demo)
 * - askConflict(payload): the "file already exists" question; resolves with Rust's answer
 * - chip: the top-bar button that shows the queue
 * - describe(payload): progress text for a bg-progress event
 */
export function createQueue({ call, listen, askConflict, chip, describe }) {
  const jobs = [];
  let running = null;
  let nextId = 1;
  const lanes = createLanes();
  let redrawManager = null;

  function redraw() {
    const waiting = jobs.filter((j) => j.status === "waiting").length;
    chip.hidden = !running && !waiting;
    chip.textContent = running
      ? `⇅ ${running.title}${waiting ? ` (+${waiting} waiting)` : ""}`
      : `⇅ ${waiting} waiting`;
    chip.title = running ? `${running.title}\n${running.text}\nClick for the Background Transfer Manager` : "Background Transfer Manager";
    redrawManager?.();
  }

  /**
   * Queues `work` (an async function doing one operation in the background lane) on the files
   * `paths`; `after(result)` runs once it ends.
   */
  function add(title, work, after, paths) {
    jobs.push({ id: nextId++, title, work, after, paths, status: "waiting", text: "Waiting", result: null });
    redraw();
    pump();
  }

  /** Starts the next waiting job, unless one runs or a panel operation has its files. */
  async function pump() {
    const job = jobs.find((j) => j.status === "waiting");
    if (!job || !lanes.startBack(job)) return redraw();
    running = job;
    job.status = "running";
    job.text = "Starting…";
    redraw();
    const offProgress = listen ? await listen("bg-progress", ({ payload }) => { job.text = describe(payload); redraw(); }) : null;
    const offConflict = listen
      ? await listen("bg-conflict", async ({ payload }) => call("resolve_conflict", { answer: await askConflict(payload), background: true }).catch(() => {}))
      : null;
    try {
      job.result = { ok: true, value: await job.work() };
    } catch (error) {
      job.result = { ok: false, error };
    } finally {
      offProgress?.();
      offConflict?.();
    }
    const s = job.result.ok ? job.result.value : null;
    job.status = !s ? "failed" : s.cancelled ? "cancelled" : s.errors?.length ? "problems" : "done";
    job.text = !s ? "Failed" : `${s.files} file(s)${s.errors?.length ? `, ${s.errors.length} problem(s)` : ""}${s.cancelled ? ", cancelled" : ""}`;
    running = null;
    lanes.backDone();
    redraw();
    try {
      await job.after?.(job.result);
    } finally {
      pump();
    }
  }

  /**
   * For an operation started from the panels: waits, with a dialog whose Cancel gives up, while
   * the running job works on the same files. Resolves with a ticket for `leave`, or null.
   */
  async function enter(title, paths) {
    let prog = null;
    const ticket = await lanes.enter(paths, (giveUp) => {
      prog = progress(title, giveUp);
      prog.update("Waiting for the background transfer: it works on the same files…");
    });
    prog?.close();
    return ticket;
  }

  /** The operation is over: a job that waited for its files can start. */
  function leave(ticket) {
    lanes.leave(ticket);
    pump();
  }

  function openManager() {
    const list = el("table", { className: "bg-table" });
    const close = el("button", { type: "button", className: "primary", textContent: "Close" });
    const clear = el("button", { type: "button", textContent: "Remove finished" });
    const dlg = el("dialog", { className: "modal bg-manager" },
      el("h2", { textContent: "Background Transfer Manager" }),
      el("div", { className: "bg-wrap" }, list),
      el("div", { className: "buttons" }, clear, close));
    const STATUS = { waiting: "Waiting", running: "Running", done: "Done", problems: "Done, with problems", failed: "Failed", cancelled: "Cancelled" };
    redrawManager = () => {
      list.replaceChildren(el("tr", {}, el("th", { textContent: "Job" }), el("th", { textContent: "State" }), el("th", { textContent: "Progress" }), el("th")),
        ...(jobs.length ? jobs.map((j) => {
          const stop = el("button", { type: "button", className: "chip", textContent: j.status === "running" ? "Cancel" : "Remove" });
          stop.hidden = !["waiting", "running"].includes(j.status);
          stop.addEventListener("click", () => {
            if (j.status === "running") call("cancel_op", { background: true }).catch(() => {});
            else {
              j.status = "cancelled";
              j.text = "Not started";
              pump();
              redraw();
            }
          });
          return el("tr", { className: `bg-${j.status}` },
            el("td", { textContent: j.title }), el("td", { textContent: STATUS[j.status] }),
            el("td", { className: "bg-text", textContent: j.text }), el("td", {}, stop));
        }) : [el("tr", {}, el("td", { className: "bg-empty", colSpan: 4, textContent: "Nothing queued. In the Copy or Move dialog (F5 / F6), Queue (F2) runs the transfer here." }))]));
    };
    clear.addEventListener("click", () => {
      for (let i = jobs.length - 1; i >= 0; i--) if (!["waiting", "running"].includes(jobs[i].status)) jobs.splice(i, 1);
      redraw();
    });
    const finish = () => { redrawManager = null; closeModal(dlg); };
    close.addEventListener("click", finish);
    dlg.addEventListener("cancel", (e) => { e.preventDefault(); finish(); });
    openModal(dlg);
    redrawManager();
    close.focus();
  }

  chip.addEventListener("click", openManager);
  return { add, enter, leave, openManager, get running() { return running; } };
}
