// Collects the program's texts from src/*.js and the pages into src/strings.js, the list that a
// new language file starts from: node scripts/strings.mjs
//
// It takes too much rather than too little: a text that is never shown does no harm in the list.

import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const SRC = fileURLToPath(new URL("../src/", import.meta.url));
const SKIP = new Set(["strings.js", "demo-data.js", "theme-boot.js", "i18n.js"]);

/** The string and template literals of a script: { text, before }; `${…}` becomes {1}, {2}… */
export function literals(code) {
  const out = [];
  let at = 0;
  const read = (until) => {
    let before = ""; // the code since the last literal, to tell what a literal is for
    let depth = 0;
    while (at < code.length) {
      const c = code[at];
      if (until && depth === 0 && c === until) return void at++;
      if (c === "/" && code[at + 1] === "/") { at = (code.indexOf("\n", at) + 1) || code.length; continue; }
      if (c === "/" && code[at + 1] === "*") { at = code.indexOf("*/", at) + 2; continue; }
      if (c === "/" && /(^|[=(,:;!&|?{}[\n]|return|=>)\s*$/.test(before)) { // a regular expression
        let inSet = false;
        for (at++; at < code.length && (inSet || code[at] !== "/"); at++) {
          if (code[at] === "\\") at++;
          else if (code[at] === "[") inSet = true;
          else if (code[at] === "]") inSet = false;
        }
        at++;
        before += "x";
        continue;
      }
      if (c === '"' || c === "'" || c === "`") {
        const text = one(c);
        const last = out.at(-1);
        // "…" + "…" is one text.
        if (last?.open && /^\s*\+\s*$/.test(before)) {
          const n = (last.text.match(/\{\d+\}/g) ?? []).length;
          last.text += text.replace(/\{(\d+)\}/g, (_, k) => `{${Number(k) + n}}`);
        } else {
          for (const o of out) o.open = false;
          out.push({ text, before: before.slice(-60), open: true });
        }
        before = "";
        continue;
      }
      if (c === "{") depth++;
      if (c === "}") depth--;
      before += c;
      at++;
    }
  };
  const one = (quote) => {
    let text = "";
    let n = 0;
    for (at++; at < code.length && code[at] !== quote; at++) {
      if (code[at] === "\\") {
        const e = code[++at];
        if (e === "u" && code[at + 1] === "{") {
          const end = code.indexOf("}", at);
          text += String.fromCodePoint(parseInt(code.slice(at + 2, end), 16));
          at = end;
        } else if (e === "u") {
          text += String.fromCharCode(parseInt(code.slice(at + 1, at + 5), 16));
          at += 4;
        } else text += { n: "\n", t: "\t", r: "\r" }[e] ?? e;
      } else if (quote === "`" && code[at] === "$" && code[at + 1] === "{") {
        at += 2;
        const own = out.length;
        read("}");
        at--;
        for (const o of out.slice(own)) o.open = false;
        text += `{${++n}}`;
      } else text += code[at];
    }
    at++;
    return text;
  };
  read(null);
  return out;
}

const PLACE = /(?:textContent|title|label|placeholder|ariaLabel|message|detail|hint|note|confirm)\s*:\s*(?:[^,;{}]*\?\s*|[^,;{}]*:\s*)?$|\b(?:on|off|t|note|group|page|check|radio|select|number|text|area|button|flash|sortItem|form|row)\([^()]*$/;
/** Whether a literal looks like something a user reads. */
export function isText({ text, before }) {
  const plain = text.replace(/\{\d+\}/g, "").trim();
  if (/^M[\d.]+[ ,][-\d.]/.test(plain)) return false; // the path of an icon
  if ((plain.match(/\p{L}/gu) ?? []).length < 2 || /^\s*from\s*$|import\s*$/.test(before)) return false;
  if (/\bt\($/.test(before)) return true;
  if (/^[a-z][\w.-]*$/.test(plain) || /^[./#@:]|^--|[{}<>]=?|=>|;$|\\\\|^\w+:\/\//.test(plain)) return false;
  if (/^[A-Z][a-z]+(?:[A-Z][a-z]*)+$|^F\d+$|^[A-Z_]{3,}$|^(?:Ctrl|Alt|Shift|Num)\b/.test(plain)) return false;
  return PLACE.test(before) || (/^[\p{Lu}…"[({]/u.test(text) && /\s/.test(plain));
}

export function collect() {
  const all = new Set();
  for (const name of readdirSync(SRC).sort()) {
    const code = () => readFileSync(join(SRC, name), "utf8").replace(/\r\n/g, "\n");
    if (name.endsWith(".js") && !SKIP.has(name)) for (const l of literals(code())) if (isText(l)) all.add(l.text.trim());
    if (name.endsWith(".html")) {
      const page = code().replace(/<!--[\s\S]*?-->|<(script|style)[\s\S]*?<\/\1>/g, "");
      for (const m of page.matchAll(/(?:title|aria-label|placeholder)="([^"]+)"|>([^<>]+)</g)) {
        const text = (m[1] ?? m[2]).trim();
        if (/\p{L}{2}/u.test(text)) all.add(text);
      }
    }
  }
  return [...all].sort((a, b) => a.localeCompare(b, "en"));
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const list = collect();
  writeFileSync(join(SRC, "strings.js"), `// All texts of the program, for a new language file. Made by scripts/strings.mjs; don't edit.\nexport default ${JSON.stringify(list, null, 1)};\n`);
  console.log(`${list.length} texts`);
}
