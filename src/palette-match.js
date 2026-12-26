// The command palette's list and its fuzzy matching (the box itself is palette.js).
// No DOM here, so tests/palette.test.mjs runs it on the real option pages.

const WORD_START = 8; // a letter that starts a word
const TEXT_START = 4; // on top of that, the very first letter of the text
const ADJACENT = 10; // a letter right after the previous matched one
const GAP = 1; // letters skipped between two matched ones (any number)
const LEAD_MAX = 3; // most that letters skipped before the first match can cost
const LENGTH = 0.01; // per letter of text, so the shorter of two equal matches wins
const HINT_PENALTY = 6; // a word found only in the detail or keywords, not in the label
const PLANNED_PENALTY = 3; // planned options sort below what can be used
const RECENT_BONUS = 2;

const isWordChar = (c) => /[\p{L}\p{N}]/u.test(c);

/** Whether text[i] starts a word: after a space or punctuation, or a capital after a small letter. */
function startsWord(text, i) {
  if (i === 0) return true;
  const prev = text[i - 1];
  const c = text[i];
  if (!isWordChar(c)) return false;
  if (!isWordChar(prev)) return true;
  return c !== c.toLowerCase() && prev === prev.toLowerCase() && prev !== prev.toUpperCase();
}

/**
 * Scores one word against a text: its letters must appear in order, not necessarily together.
 * Letters at word starts and letters next to each other score higher, so "spa" prefers
 * "Space Map" to "Swap panels". Returns null for no match, else { score, positions } with the
 * indexes of the matched letters (for highlighting).
 */
export function fuzzyScore(word, text) {
  const q = word.toLowerCase();
  // A lower-case form of another length (rare letters) would shift the positions: keep the text.
  const t = text.toLowerCase().length === text.length ? text.toLowerCase() : text;
  const m = q.length;
  const n = t.length;
  if (!m) return { score: 0, positions: [] };
  if (m > n) return null;

  // best[i][j]: the best score with word[i] matched at text[j]; from[i][j]: where word[i-1] was.
  const best = Array.from({ length: m }, () => new Float64Array(n).fill(-Infinity));
  const from = Array.from({ length: m }, () => new Int32Array(n).fill(-1));
  for (let i = 0; i < m; i++) {
    let reach = -Infinity; // best of best[i-1][0 .. j-2]: a match further back
    let reachAt = -1;
    for (let j = i; j < n; j++) {
      if (i > 0 && j >= 2 && best[i - 1][j - 2] > reach) {
        reach = best[i - 1][j - 2];
        reachAt = j - 2;
      }
      if (t[j] !== q[i]) continue;
      let bonus = 1;
      if (startsWord(text, j)) bonus += WORD_START + (j === 0 ? TEXT_START : 0);
      if (i === 0) {
        best[i][j] = bonus - Math.min(j, LEAD_MAX) * GAP;
        continue;
      }
      const adjacent = best[i - 1][j - 1] + ADJACENT;
      const far = reach - GAP;
      if (adjacent === -Infinity && far === -Infinity) continue;
      if (adjacent >= far) {
        best[i][j] = bonus + adjacent;
        from[i][j] = j - 1;
      } else {
        best[i][j] = bonus + far;
        from[i][j] = reachAt;
      }
    }
  }

  let end = -1;
  for (let j = m - 1; j < n; j++) if (best[m - 1][j] > (end < 0 ? -Infinity : best[m - 1][end])) end = j;
  if (end < 0) return null;
  const positions = new Array(m);
  for (let i = m - 1, j = end; i >= 0; j = from[i][j], i--) positions[i] = j;
  return { score: best[m - 1][end] - n * LENGTH, positions };
}

/** A word found whole in the hint (detail and keywords): no loose letters there, they'd find anything. */
function hintScore(word, hint) {
  const at = hint.toLowerCase().indexOf(word.toLowerCase());
  if (at < 0) return null;
  return { score: word.length * 2 + (startsWord(hint, at) ? WORD_START : 0) };
}

/**
 * Scores a whole query (words separated by spaces; each must match) against an entry: its label
 * with fuzzy matching, or its hint (detail and keywords) as a whole word, at a penalty. Null for
 * no match, else { score, positions } with the label letters to highlight.
 */
export function matchEntry(query, entry) {
  const words = query.trim().split(/\s+/).filter(Boolean);
  let score = 0;
  const positions = new Set();
  for (const word of words) {
    const inLabel = fuzzyScore(word, entry.label);
    const inHint = entry.hint ? hintScore(word, entry.hint) : null;
    if (inLabel && (!inHint || inLabel.score >= inHint.score - HINT_PENALTY)) {
      score += inLabel.score;
      for (const i of inLabel.positions) positions.add(i);
    } else if (inHint) {
      score += inHint.score - HINT_PENALTY;
    } else {
      return null;
    }
  }
  return { score, positions: [...positions].sort((a, b) => a - b) };
}

/**
 * The entries to show for `query`, best first: [{ entry, positions }].
 * With an empty query: the recently used entries (ids in `recent`, newest first), then the rest
 * in their own order. Otherwise by score; equal scores keep their order.
 */
export function rankEntries(query, entries, { recent = [], limit = 200 } = {}) {
  if (!query.trim()) {
    const byId = new Map(entries.map((e) => [e.id, e]));
    const first = recent.map((id) => byId.get(id)).filter(Boolean);
    const used = new Set(first.map((e) => e.id));
    return [...first, ...entries.filter((e) => !used.has(e.id))].slice(0, limit).map((entry) => ({ entry, positions: [] }));
  }
  const hits = [];
  entries.forEach((entry, order) => {
    const hit = matchEntry(query, entry);
    if (!hit) return;
    const score = hit.score - (entry.kind === "planned" ? PLANNED_PENALTY : 0) + (recent.includes(entry.id) ? RECENT_BONUS : 0);
    hits.push({ entry, positions: hit.positions, score, order });
  });
  hits.sort((a, b) => b.score - a.score || a.order - b.order);
  return hits.slice(0, limit).map(({ entry, positions }) => ({ entry, positions }));
}

const folderName = (path) => path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || path;

/**
 * Everything the palette can find, from the schema of automation-schema.js (buildSchema):
 * commands, hotlist folders, recent folders, Options rows and planned options, in that order.
 * Each: { id, kind, kindLabel, label, detail, hint, ... } with what Enter needs (command, path,
 * or pageId and key). keys: the user's own shortcuts (combination → command id); skip: command
 * ids to leave out.
 */
export function buildEntries({ schema, hotlist = [], recentFolders = [], keys = {}, skip = [] }) {
  const entries = [];
  const ownKey = {};
  for (const [combo, id] of Object.entries(keys ?? {})) if (id) ownKey[id] ??= combo;
  const switchedOff = new Set(Object.entries(keys ?? {}).filter(([, id]) => !id).map(([combo]) => combo));

  for (const c of schema.commands ?? []) {
    if (skip.includes(c.id)) continue;
    const key = ownKey[c.id] ?? (switchedOff.has(c.key) ? "" : c.key);
    entries.push({ id: `cmd:${c.id}`, kind: "command", kindLabel: "Command", label: c.title, detail: key, hint: `${c.id} ${key}`, command: c.id });
  }

  const seen = new Set();
  const folders = (paths, kind, kindLabel) => {
    for (const path of paths) {
      if (typeof path !== "string" || !path || seen.has(path.toLowerCase())) continue;
      seen.add(path.toLowerCase());
      entries.push({ id: `${kind}:${path}`, kind, kindLabel, label: folderName(path), detail: path, hint: path, path });
    }
  };
  folders(hotlist, "hotlist", "Hotlist");
  folders(recentFolders, "folder", "Recent folder");

  const where = (o) => `Options > ${o.page}${o.group && o.group !== o.page && o.group !== o.label ? ` > ${o.group}` : ""}`;
  for (const o of schema.options ?? []) {
    entries.push({
      id: `opt:${o.path}`, kind: "option", kindLabel: "Option", label: o.label, detail: where(o),
      hint: `${o.page} ${o.group} ${o.path} ${(o.choices ?? []).map((c) => c.label).join(" ")}`, pageId: o.pageId, key: o.path,
    });
  }
  for (const p of schema.planned ?? []) {
    entries.push({
      id: `plan:${p.pageId ?? p.page}:${p.label}`, kind: "planned", kindLabel: "Planned", label: p.label, detail: where(p),
      hint: `${p.page} ${p.group}`, pageId: p.pageId ?? null,
    });
  }
  return entries;
}
