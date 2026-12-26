// Which file operations may run side by side: a background transfer and one started from the
// panels, as long as they work on different files. Pure, tested.

import { isUnixPath, isWithin, lastName, pathKey } from "./paths.js";

const norm = pathKey;

/** Whether one of `a` is, contains or lies inside one of `b`. An operation without paths (null) clashes with everything. */
export function clash(a, b) {
  if (!a || !b) return true;
  return a.some((x) => b.some((y) => isWithin(x, y) || isWithin(y, x)));
}

/** What a copy or move works on: the sources, and where each one lands. */
export function transferPaths(sources, destDir, targetName = null) {
  if (isUnixPath(destDir)) {
    const dest = destDir.replace(/\/+$/, "");
    return [...sources, ...sources.map((s) => `${dest}/${targetName ?? lastName(s)}`)];
  }
  const dest = destDir.replace(/[\\/]+$/, "");
  return [...sources, ...sources.map((s) => `${dest}\\${targetName ?? norm(s).split("\\").pop()}`)];
}

/**
 * Who runs and who waits. One background job at a time, in order; panel operations run beside
 * it unless their files clash, and then they go before the next job.
 */
export function createLanes() {
  const front = new Set(); // running panel operations: { paths }
  const waiters = []; // panel operations waiting: { paths, go }
  let back = null; // the running background job
  return {
    get front() { return front.size > 0; },
    /** Whether a background job may start now; if so it holds the lane until `backDone`. */
    startBack(job) {
      if (back || waiters.length || [...front].some((f) => clash(f.paths, job.paths))) return false;
      back = job;
      return true;
    },
    backDone() {
      back = null;
      // Whoever waited goes first.
      for (const w of waiters.splice(0)) {
        front.add(w);
        w.go(true);
      }
    },
    /** Resolves with a ticket for `leave` once the operation may run; null if `gaveUp` came first. */
    enter(paths, onWait) {
      const ticket = { paths };
      if (!back || !clash(paths, back.paths)) {
        front.add(ticket);
        return Promise.resolve(ticket);
      }
      return new Promise((resolve) => {
        ticket.go = (ok) => resolve(ok ? ticket : null);
        waiters.push(ticket);
        onWait(() => {
          const i = waiters.indexOf(ticket);
          if (i < 0) return; // its turn came already
          waiters.splice(i, 1);
          ticket.go(false);
        });
      });
    },
    leave: (ticket) => front.delete(ticket),
  };
}
