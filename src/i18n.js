// The program's texts in another language (Options > Language). The key of a text is the English
// text itself, as it stands in the code; a text without a translation stays English.
//
// A language file is JSON:
//   { "language": "Nederlands", "texts": { "Files": "&Bestanden", "Copy": "Kopiëren", "Copy {1} to:": "{1} kopiëren naar:" } }
// {1}, {2}… stand for what the program puts in (names, numbers). In menu texts a `&` before a
// letter underlines it. src/strings.js has all keys (scripts/strings.mjs makes it).
//
// Only texts of the program go through here, never names from a disk: el() in dialog.js
// translates titles, buttons and labels, and leaves list items, table cells and spans alone.

const STORE = "catamaran.language"; // read before the page is drawn, also by the other windows

let texts = null; // null: English
let patterns = [];
let seen = new Map();

const HOLE = /\{(\d+)\}/g;
const holes = (s) => [...s.matchAll(HOLE)].map((m) => m[1]).sort().join();
const escape = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** `{ language, texts, bad }` from a language file; bad: keys whose translation can't be used. */
export function parseLanguage(json) {
  const data = JSON.parse(json.replace(/^\uFEFF/, ""));
  if (!data || typeof data !== "object" || !data.texts || typeof data.texts !== "object" || Array.isArray(data.texts)) throw new Error('A language file needs "language" and "texts"');
  const good = {}, bad = [];
  for (const [key, value] of Object.entries(data.texts)) {
    if (typeof value !== "string" || !value.trim()) continue; // not translated yet
    if (holes(key) === holes(value)) good[key] = value;
    else bad.push(key);
  }
  return { language: typeof data.language === "string" ? data.language : "", texts: good, bad };
}

/** Uses `{ text: translation }` from now on; null: English. */
export function useTexts(next) {
  texts = next && Object.keys(next).length ? next : null;
  seen = new Map();
  patterns = !texts ? [] : Object.entries(texts).filter(([k]) => /\{\d+\}/.test(k) && k.replace(HOLE, "").replace(/[^\p{L}]/gu, "").length >= 4)
    .map(([key, value]) => {
      const order = [...key.matchAll(HOLE)].map((m) => m[1]);
      const re = new RegExp(`^${key.split(/\{\d+\}/).map(escape).join("([\\s\\S]*?)")}$`);
      return { re, order, value, literal: key.replace(HOLE, "").length };
    })
    .sort((a, b) => b.literal - a.literal); // the most exact one first
}

/** `text` in the chosen language. */
export function t(text) {
  const out = translate(text);
  // A menu's underlined letter, in a text that is also used elsewhere.
  return out === text ? text : out.replace(/&(?=[^\s&])/, (amp) => (text.includes("&") ? amp : ""));
}

function translate(text) {
  if (!texts || !text || typeof text !== "string") return text;
  if (Object.hasOwn(texts, text)) return texts[text];
  if (seen.has(text)) return seen.get(text);
  let out = text;
  for (const { re, order, value } of patterns) {
    const m = re.exec(text);
    if (!m) continue;
    out = value.replace(HOLE, (_, n) => m[order.indexOf(n) + 1]);
    break;
  }
  if (seen.size > 2000) seen.clear();
  seen.set(text, out);
  return out;
}

/** A menu text and the place of its underlined letter (-1: the menu chooses). */
export function menuText(label) {
  const text = translate(label);
  const at = text === label ? -1 : text.search(/&[^\s&]/);
  return at < 0 ? { text, at: -1 } : { text: text.slice(0, at) + text.slice(at + 1), at };
}

const ATTRIBUTES = ["title", "placeholder", "aria-label"];
const english = new WeakMap(); // node -> its texts as the page came with them

/** Translates the fixed texts of a page or a template, again after another choice. */
export function localize(root) {
  const nodes = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
  for (let n = nodes.nextNode(); n; n = nodes.nextNode()) {
    if (n.nodeName === "SCRIPT" || n.parentNode?.nodeName === "SCRIPT") continue;
    if (n.content) localize(n.content); // <template>
    if (!english.has(n)) english.set(n, n.nodeType === 3 ? n.data : Object.fromEntries(ATTRIBUTES.filter((a) => n.getAttribute(a)).map((a) => [a, n.getAttribute(a)])));
    const own = english.get(n);
    if (n.nodeType === 3) {
      if (own.trim()) n.data = own.replace(own.trim(), () => t(own.trim()));
    } else {
      for (const [a, text] of Object.entries(own)) n.setAttribute(a, t(text));
    }
  }
}

/** Stores the texts for the next start and the other windows, and uses them. */
export function chooseTexts(next) {
  try {
    if (next) localStorage.setItem(STORE, JSON.stringify(next));
    else localStorage.removeItem(STORE);
  } catch {
    // No storage: this window only.
  }
  useTexts(next);
}

if (typeof document !== "undefined") {
  try {
    const stored = JSON.parse(localStorage.getItem(STORE) ?? "null");
    if (stored && typeof stored === "object") useTexts(stored);
  } catch {
    // Damaged: English until the file is read again.
  }
}
