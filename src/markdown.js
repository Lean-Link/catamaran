// Markdown for the review pane (review.js): text in, a tree out, and from the tree page nodes.
//
// Nothing of the file ever becomes HTML: parseMarkdown() returns plain objects, and
// renderMarkdown() builds nodes of a fixed list of tags through a factory that only sets a
// class, a tooltip, a list's start number and text. So a `<script>` or an `onerror=` in a file
// is text on the page, links don't navigate and pictures aren't fetched (a file must not be
// able to call out or to run anything by being looked at).
//
// Understood: # headings and underlined ones, paragraphs, **strong**, *emphasis*, ~~struck~~,
// `code`, fenced and indented code, > quotes, bullet, numbered and task lists (nested), rules,
// tables, [links](…) with reference definitions, <autolinks>, bare web addresses, ![pictures],
// hard line breaks, backslash escapes and the common &entities;.

/** Tags renderMarkdown() can produce. */
export const MD_TAGS = ["div", "h1", "h2", "h3", "h4", "h5", "h6", "p", "pre", "code", "blockquote", "ul", "ol", "li", "hr",
  "table", "thead", "tbody", "tr", "th", "td", "em", "strong", "del", "span", "br"];
/** Properties renderMarkdown() can set on them. */
export const MD_PROPS = ["className", "title", "start"];

const FENCE = /^ {0,3}(`{3,}|~{3,})[ \t]*([^\s`]*)[^`]*$/;
const HEADING = /^ {0,3}(#{1,6})(?:[ \t]+(.*?))?(?:[ \t]+#+)?[ \t]*$/;
const RULE = /^ {0,3}([-*_])(?:[ \t]*\1){2,}[ \t]*$/;
const QUOTE = /^ {0,3}>[ \t]?/;
const ITEM = /^( {0,3})([-*+]|\d{1,9}[.)])(?:([ \t]+)(.*)|[ \t]*)$/;
const SETEXT = /^ {0,3}(=+|-+)[ \t]*$/;
const TABLE_RULE = /^ {0,3}\|?[ \t]*:?-+:?[ \t]*(?:\|[ \t]*:?-+:?[ \t]*)*\|?[ \t]*$/;
const DEFINITION = /^ {0,3}\[([^\]]+)\]:[ \t]*<?([^\s>]+)>?(?:[ \t]+(?:"([^"]*)"|'([^']*)'|\(([^)]*)\)))?[ \t]*$/;
const INDENTED = /^(?: {4}|\t)/;

const blank = (line) => /^[ \t]*$/.test(line);
const indentOf = (line) => /^[ \t]*/.exec(line)[0].replace(/\t/g, "    ").length;
const dedent = (line, n) => {
  let i = 0, col = 0;
  while (i < line.length && col < n && (line[i] === " " || line[i] === "\t")) col += line[i++] === "\t" ? 4 : 1;
  return line.slice(i);
};
const refKey = (s) => s.trim().replace(/\s+/g, " ").toLowerCase();

/** The cells of a table row: split at `|`, not at `\|` and not inside `code`. */
function cells(line) {
  const out = [];
  let cur = "", code = false;
  const s = line.trim().replace(/^\|/, "");
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (c === "\\" && s[i + 1] === "|") { cur += "|"; i++; }
    else if (c === "`") { code = !code; cur += c; }
    else if (c === "|" && !code) { out.push(cur.trim()); cur = ""; }
    else cur += c;
  }
  if (cur.trim() || !s.endsWith("|")) out.push(cur.trim());
  return out;
}

/** Whether `line` would end a paragraph by starting something else. */
function startsBlock(line) {
  if (FENCE.test(line) || HEADING.test(line) || RULE.test(line) || QUOTE.test(line)) return true;
  const item = ITEM.exec(line);
  // A numbered list interrupts a paragraph only when it starts at 1, and no empty item does.
  return !!item && !!item[4] && (!/\d/.test(item[2]) || /^1[.)]$/.test(item[2]));
}

/**
 * The tree of a Markdown text: a list of blocks.
 * { type: "heading", level, inline } | { type: "p", inline } | { type: "code", lang, text } |
 * { type: "quote", blocks } | { type: "list", ordered, start, items: [{ task, blocks }] } |
 * { type: "rule" } | { type: "table", align, head: [inline], rows: [[inline]] }
 * `inline` is a list of "text" | { type: "code" | "em" | "strong" | "del" | "link" | "image" | "br", … }.
 */
export function parseMarkdown(text) {
  const lines = String(text).replace(/\r\n?/g, "\n").replace(/\u0000/g, "\uFFFD").split("\n");
  // Reference definitions first: they can stand anywhere and aren't shown.
  const refs = new Map();
  let fence = null;
  const body = lines.filter((line) => {
    const f = FENCE.exec(line);
    if (fence) {
      if (f && f[1][0] === fence[0] && f[1].length >= fence.length && !f[2]) fence = null;
      return true;
    }
    if (f) { fence = f[1]; return true; }
    const def = DEFINITION.exec(line);
    if (!def) return true;
    if (!refs.has(refKey(def[1]))) refs.set(refKey(def[1]), { href: def[2], title: def[3] ?? def[4] ?? def[5] ?? "" });
    return false;
  });
  return blocksOf(body, refs, 0);
}

function blocksOf(lines, refs, depth) {
  const out = [];
  const inline = (s) => parseInline(s, refs);
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (blank(line)) { i++; continue; }

    let m = FENCE.exec(line);
    if (m) {
      const [, mark, lang] = m;
      const indent = indentOf(line);
      const code = [];
      for (i++; i < lines.length; i++) {
        const end = FENCE.exec(lines[i]);
        if (end && end[1][0] === mark[0] && end[1].length >= mark.length && !end[2]) { i++; break; }
        code.push(dedent(lines[i], indent));
      }
      out.push({ type: "code", lang, text: code.join("\n") });
      continue;
    }

    if (INDENTED.test(line)) {
      const code = [];
      while (i < lines.length && (INDENTED.test(lines[i]) || blank(lines[i]))) code.push(dedent(lines[i++], 4));
      while (code.length && blank(code[code.length - 1])) code.pop();
      out.push({ type: "code", lang: "", text: code.join("\n") });
      continue;
    }

    m = HEADING.exec(line);
    if (m) {
      out.push({ type: "heading", level: m[1].length, inline: inline((m[2] ?? "").trim()) });
      i++;
      continue;
    }

    if (RULE.test(line)) { out.push({ type: "rule" }); i++; continue; }

    if (QUOTE.test(line)) {
      const inner = [];
      // Lines of the quote, and paragraph lines that follow without the mark.
      while (i < lines.length && (QUOTE.test(lines[i]) || (inner.length && !blank(lines[i]) && !blank(inner[inner.length - 1]) && !startsBlock(lines[i])))) {
        inner.push(lines[i++].replace(QUOTE, ""));
      }
      out.push({ type: "quote", blocks: depth < 12 ? blocksOf(inner, refs, depth + 1) : [{ type: "p", inline: [inner.join(" ")] }] });
      continue;
    }

    m = ITEM.exec(line);
    if (m) {
      const ordered = /\d/.test(m[2]);
      const list = { type: "list", ordered, start: ordered ? parseInt(m[2], 10) : 1, items: [] };
      const sameKind = (x) => x && /\d/.test(x[2]) === ordered && (ordered || x[2] === m[2]);
      while (i < lines.length) {
        const head = ITEM.exec(lines[i]);
        if (!sameKind(head) || RULE.test(lines[i])) break;
        // The item's text starts after the mark; a mark followed by five or more spaces
        // holds indented code, so then the text starts one space after it.
        const gap = (head[3] ?? "").replace(/\t/g, "    ");
        const pad = gap.length === 0 || gap.length > 4 ? 1 : gap.length;
        const width = head[1].length + head[2].length + pad;
        const inner = [head[4] === undefined ? "" : gap.slice(pad) + head[4]];
        for (i++; i < lines.length; i++) {
          const next = lines[i];
          if (blank(next)) {
            // A blank line stays in the item only when indented text follows.
            let j = i + 1;
            while (j < lines.length && blank(lines[j])) j++;
            if (j < lines.length && indentOf(lines[j]) >= width) { inner.push(""); continue; }
            break;
          }
          if (indentOf(next) >= width) inner.push(dedent(next, width));
          else if (!ITEM.test(next) && !startsBlock(next) && !blank(inner[inner.length - 1])) inner.push(next.trim()); // a lazy line
          else break;
        }
        let task = null;
        const box = /^\[([ xX])\][ \t]+/.exec(inner[0]);
        if (box) { task = box[1] !== " "; inner[0] = inner[0].slice(box[0].length); }
        list.items.push({ task, blocks: depth < 12 ? blocksOf(inner, refs, depth + 1) : [{ type: "p", inline: [inner.join(" ")] }] });
        // Blank lines between two items of the list don't end it.
        let j = i;
        while (j < lines.length && blank(lines[j])) j++;
        if (j > i && j < lines.length && sameKind(ITEM.exec(lines[j]))) i = j;
      }
      out.push(list);
      continue;
    }

    if (line.includes("|") && i + 1 < lines.length && TABLE_RULE.test(lines[i + 1]) && lines[i + 1].includes("-")) {
      const head = cells(line);
      const rule = cells(lines[i + 1]);
      if (head.length === rule.length) {
        const align = rule.map((c) => (/^:-+:$/.test(c) ? "center" : /-+:$/.test(c) ? "right" : /^:-+/.test(c) ? "left" : ""));
        const rows = [];
        for (i += 2; i < lines.length && !blank(lines[i]) && lines[i].includes("|"); i++) {
          const row = cells(lines[i]).slice(0, head.length);
          while (row.length < head.length) row.push("");
          rows.push(row.map(inline));
        }
        out.push({ type: "table", align, head: head.map(inline), rows });
        continue;
      }
    }

    // A paragraph: up to a blank line or the start of something else.
    const para = [line.replace(/^[ \t]+/, "")];
    let level = 0;
    for (i++; i < lines.length; i++) {
      const next = lines[i];
      if (blank(next)) break;
      const under = SETEXT.exec(next);
      if (under) { level = under[1][0] === "=" ? 1 : 2; i++; break; }
      if (startsBlock(next)) break;
      para.push(next.replace(/^[ \t]+/, ""));
    }
    const joined = para.join("\n").replace(/[ \t]+$/, "");
    out.push(level ? { type: "heading", level, inline: inline(joined.trim()) } : { type: "p", inline: inline(joined) });
  }
  return out;
}

const ENTITIES = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'", nbsp: "\u00A0", copy: "©", reg: "®", trade: "™", hellip: "…", mdash: "—", ndash: "–", laquo: "«", raquo: "»", euro: "€", deg: "°", times: "×", rarr: "→", larr: "←" };
const PUNCT = /[!-/:-@[-`{-~]/;
const WORD = /[\p{L}\p{N}]/u;

/** The inline pieces of one block's text. */
export function parseInline(src, refs = new Map(), depth = 0) {
  const out = [];
  let text = "";
  const flush = () => { if (text) { out.push(text); text = ""; } };
  const push = (node) => { flush(); out.push(node); };
  const inner = (s) => (depth < 12 ? parseInline(s, refs, depth + 1) : [s]);
  let i = 0;
  while (i < src.length) {
    const c = src[i];

    if (c === "\\") {
      if (src[i + 1] === "\n") { push({ type: "br" }); i += 2; continue; }
      if (i + 1 < src.length && PUNCT.test(src[i + 1])) { text += src[i + 1]; i += 2; continue; }
      text += c; i++; continue;
    }

    if (c === "\n") {
      // Two spaces before the line end: a hard break; else the line just goes on.
      if (/ {2,}$/.test(text)) { text = text.replace(/ +$/, ""); push({ type: "br" }); }
      else text = text.replace(/[ \t]+$/, "") + " ";
      i++;
      while (src[i] === " " || src[i] === "\t") i++;
      continue;
    }

    if (c === "`") {
      const run = /^`+/.exec(src.slice(i))[0];
      let end = -1;
      for (let j = i + run.length; j < src.length; j++) {
        if (src[j] !== "`") continue;
        const r = /^`+/.exec(src.slice(j))[0];
        if (r.length === run.length) { end = j; break; }
        j += r.length - 1;
      }
      if (end < 0) { text += run; i += run.length; continue; }
      let code = src.slice(i + run.length, end).replace(/\n/g, " ");
      if (/^ .* $/.test(code) && code.trim()) code = code.slice(1, -1);
      push({ type: "code", text: code });
      i = end + run.length;
      continue;
    }

    if (c === "&") {
      const m = /^&(?:#(\d{1,7})|#[xX]([0-9a-fA-F]{1,6})|([a-zA-Z][a-zA-Z0-9]{1,10}));/.exec(src.slice(i));
      if (m) {
        const code = m[1] ? parseInt(m[1], 10) : m[2] ? parseInt(m[2], 16) : null;
        const ch = code !== null ? (code > 0 && code <= 0x10ffff && !(code >= 0xd800 && code <= 0xdfff) ? String.fromCodePoint(code) : "\uFFFD") : ENTITIES[m[3]];
        if (ch !== undefined) { text += ch; i += m[0].length; continue; }
      }
      text += c; i++; continue;
    }

    if (c === "<") {
      const m = /^<((?:https?|ftp):\/\/[^\s<>]+|mailto:[^\s<>]+|[^\s<>@]+@[^\s<>@]+\.[^\s<>@]+)>/.exec(src.slice(i));
      if (m) { push({ type: "link", href: m[1], title: "", children: [m[1].replace(/^mailto:/, "")] }); i += m[0].length; continue; }
      text += c; i++; continue; // any other tag is text
    }

    if ((c === "h" || c === "w") && !WORD.test(src[i - 1] ?? "")) {
      const m = /^(?:https?:\/\/|www\.)[^\s<>]*[^\s<>.,;:!?'")\]]/.exec(src.slice(i));
      if (m && m[0].length > 7) { push({ type: "link", href: m[0], title: "", children: [m[0]] }); i += m[0].length; continue; }
    }

    if (c === "[" || (c === "!" && src[i + 1] === "[")) {
      const image = c === "!";
      const open = i + (image ? 1 : 0);
      const close = closingBracket(src, open);
      if (close > 0) {
        const label = src.slice(open + 1, close);
        let target = null, after = close + 1;
        if (src[after] === "(") {
          const m = /^\([ \t\n]*(?:<([^<>\n]*)>|((?:[^\s()\\]|\\.|\([^\s()]*\))*))(?:[ \t\n]+(?:"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'|\(((?:[^)\\]|\\.)*)\)))?[ \t\n]*\)/.exec(src.slice(after));
          if (m) { target = { href: (m[1] ?? m[2] ?? "").replace(/\\(.)/g, "$1"), title: (m[3] ?? m[4] ?? m[5] ?? "").replace(/\\(.)/g, "$1") }; after += m[0].length; }
        } else {
          const m = /^\[([^\]]*)\]/.exec(src.slice(after));
          const ref = refs.get(refKey(m && m[1] ? m[1] : label));
          if (ref) { target = ref; after += m ? m[0].length : 0; }
        }
        if (target) {
          push(image ? { type: "image", alt: plain(inner(label)), src: target.href, title: target.title }
            : { type: "link", href: target.href, title: target.title, children: inner(label) });
          i = after;
          continue;
        }
      }
      text += c; i++; continue;
    }

    if (c === "*" || c === "_" || c === "~") {
      const run = new RegExp(`^\\${c}+`).exec(src.slice(i))[0];
      const before = src[i - 1] ?? " ", next = src[i + run.length] ?? " ";
      const want = c === "~" ? (run.length >= 2 ? 2 : 0) : Math.min(run.length, 3);
      // An opener stands before text; `_` inside a word (snake_case) is no emphasis.
      const opens = want > 0 && !/\s/.test(next) && !(c === "_" && WORD.test(before));
      if (opens) {
        const len = c === "~" ? 2 : want;
        const end = closingRun(src, i + run.length, c, len);
        if (end > 0) {
          const kids = inner(src.slice(i + len, end));
          const node = c === "~" ? { type: "del", children: kids }
            : len === 3 ? { type: "strong", children: [{ type: "em", children: kids }] }
              : { type: len === 2 ? "strong" : "em", children: kids };
          push(node);
          i = end + len;
          continue;
        }
      }
      text += run; i += run.length; continue;
    }

    text += c; i++;
  }
  flush();
  return out;
}

/** Index of the `]` that closes the `[` at `open`, or -1; skips `code` and escapes. */
function closingBracket(src, open) {
  let depth = 0;
  for (let i = open; i < src.length; i++) {
    const c = src[i];
    if (c === "\\") i++;
    else if (c === "`") {
      const run = /^`+/.exec(src.slice(i))[0];
      const end = src.indexOf(run, i + run.length);
      i = end < 0 ? i + run.length - 1 : end + run.length - 1;
    } else if (c === "[") depth++;
    else if (c === "]" && --depth === 0) return i;
  }
  return -1;
}

/** How far ahead a closing mark is looked for: keeps a page of stray marks fast. */
const REACH = 2000;
const isSpace = (ch) => ch === undefined || ch === " " || ch === "\n" || ch === "\t";

/**
 * Where the run of `c` starts that closes the emphasis of `len` marks opened before `from`,
 * or -1. Emphasis that opens and closes on the way is stepped over; one pass, no going back.
 */
function closingRun(src, from, c, len) {
  const stop = Math.min(src.length, from + REACH);
  const open = []; // mark counts of the emphasis opened on the way
  for (let i = from; i < stop; i++) {
    const ch = src[i];
    if (ch === "\\") { i++; continue; }
    if (ch === "`") {
      const run = /^`+/.exec(src.slice(i, i + 64))[0];
      const end = src.indexOf(run, i + run.length);
      i = end < 0 || end > stop ? i + run.length - 1 : end + run.length - 1;
      continue;
    }
    if (ch !== c) continue;
    let n = 1;
    while (src[i + n] === c) n++;
    const word = c === "_";
    const canClose = i > from && !isSpace(src[i - 1]) && !(word && WORD.test(src[i + n] ?? ""));
    const canOpen = !isSpace(src[i + n]) && !(word && WORD.test(src[i - 1] ?? ""));
    let left = n;
    if (canClose) {
      while (open.length && left >= open[open.length - 1]) left -= open.pop();
      if (!open.length && left >= len) return i + (n - left);
    }
    if (left === n && canOpen && open.length < 32) open.push(Math.min(n, c === "~" ? 2 : 3));
    i += n - 1;
  }
  return -1;
}

/** The text of inline pieces, without their marks. */
export function plain(inline) {
  return inline.map((n) => (typeof n === "string" ? n : n.type === "code" ? n.text : n.type === "br" ? " " : n.type === "image" ? n.alt : plain(n.children ?? []))).join("");
}

/** Builds real nodes; the only place that touches the document. */
function domFactory(tag, props, children) {
  const node = document.createElement(tag);
  for (const key of MD_PROPS) if (props[key] !== undefined) node[key] = props[key];
  for (const child of children) node.append(child); // strings become text nodes
  return node;
}

/**
 * The page for a Markdown text: one <div class="md"> holding the blocks. `h(tag, props,
 * children)` makes a node (children: nodes it made, and strings); the default makes page
 * nodes. Links become <span class="md-link"> with their address as the tooltip.
 */
export function renderMarkdown(text, h = domFactory) {
  const make = (tag, props = {}, children = []) => {
    if (!MD_TAGS.includes(tag)) throw new Error(`markdown: unexpected tag ${tag}`);
    return h(tag, props, children);
  };
  const inline = (list) => list.map((n) => {
    if (typeof n === "string") return n;
    switch (n.type) {
      case "code": return make("code", {}, [n.text]);
      case "em": return make("em", {}, inline(n.children));
      case "strong": return make("strong", {}, inline(n.children));
      case "del": return make("del", {}, inline(n.children));
      case "br": return make("br");
      case "link": return make("span", { className: "md-link", title: n.title ? `${n.href}\n${n.title}` : n.href }, inline(n.children));
      case "image": return make("span", { className: "md-image", title: n.src }, [n.alt || n.src]);
      default: return "";
    }
  });
  const blocks = (list) => list.map((b) => {
    switch (b.type) {
      case "heading": return make(`h${b.level}`, {}, inline(b.inline));
      case "p": return make("p", {}, inline(b.inline));
      case "code": return make("pre", b.lang ? { title: b.lang } : {}, [make("code", {}, [b.text])]);
      case "quote": return make("blockquote", {}, blocks(b.blocks));
      case "rule": return make("hr");
      case "list": {
        const tight = b.items.every((it) => it.blocks.filter((x) => x.type === "p").length <= 1 && it.blocks.every((x) => x.type === "p" || x.type === "list"));
        const items = b.items.map((it) => {
          // A tight list shows its items' text without paragraph gaps.
          const kids = it.blocks.flatMap((x) => (tight && x.type === "p" ? inline(x.inline) : blocks([x])));
          const box = it.task === null ? [] : [make("span", { className: it.task ? "md-box md-done" : "md-box" }, [it.task ? "☑" : "☐"]), " "];
          return make("li", it.task === null ? {} : { className: "md-task" }, [...box, ...kids]);
        });
        return make(b.ordered ? "ol" : "ul", b.ordered && b.start !== 1 ? { start: b.start } : {}, items);
      }
      case "table": {
        const cell = (tag, list, col) => make(tag, b.align[col] ? { className: `md-${b.align[col]}` } : {}, inline(list));
        return make("table", {}, [
          make("thead", {}, [make("tr", {}, b.head.map((c, col) => cell("th", c, col)))]),
          make("tbody", {}, b.rows.map((row) => make("tr", {}, row.map((c, col) => cell("td", c, col))))),
        ]);
      }
      default: return "";
    }
  });
  return make("div", { className: "md" }, blocks(parseMarkdown(text)));
}
