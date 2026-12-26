// Frequently used folders (Options > History): settings.frequent.list = [{ path, n, last }].
// `n` counts visits and fades with time, so last month's project makes room for this week's.
// No DOM here.

const HALF_LIFE = 14 * 24 * 3600 * 1000; // ms after which a visit counts half
const KEEP = 200; // folders remembered, more than any list shows

// Windows paths in lower case; Unix paths as written (their case counts), without a `/` at the end.
const key = (path) => (path.startsWith("/") ? path.replace(/\/+$/, "") || "/" : path.replace(/\\+$/, "").toLowerCase());
const score = (e, now) => e.n * 0.5 ** (Math.max(0, now - e.last) / HALF_LIFE);

/** Only what a settings file may hold. */
export const cleanFrequent = (list) => (Array.isArray(list) ? list : [])
  .filter((e) => typeof e?.path === "string" && e.path && e.n > 0 && Number.isFinite(e.last))
  .map((e) => ({ path: e.path, n: e.n, last: e.last }));

/** Counts a visit, in place; the least used folder drops out when there are too many. */
export function visit(list, path, now) {
  const k = key(path);
  const found = list.find((e) => key(e.path) === k);
  if (found) {
    found.n = Math.round((score(found, now) + 1) * 1000) / 1000;
    found.last = now;
    found.path = path;
    return;
  }
  list.push({ path, n: 1, last: now });
  if (list.length > KEEP) {
    let worst = 0;
    // (the new one stays: it is the last)
    for (let i = 1; i < list.length - 1; i++) if (score(list[i], now) < score(list[worst], now)) worst = i;
    list.splice(worst, 1);
  }
}

/** The `count` most used folders, visited at least twice. */
export const mostUsed = (list, count, now) => list.filter((e) => e.n > 1.05 || score(e, now) > 1.05)
  .sort((a, b) => score(b, now) - score(a, now)).slice(0, count).map((e) => e.path);

/** Options > Refresh: whether `path` is on one of the drives in "z: q" / "zq" / "Z:\, Q:\". */
export function onDrive(path, drives) {
  const letter = /^([a-z]):/i.exec(path)?.[1].toLowerCase();
  return !!letter && (String(drives).toLowerCase().match(/[a-z]/g) ?? []).includes(letter);
}
