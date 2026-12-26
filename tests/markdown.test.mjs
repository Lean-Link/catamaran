// Tests for src/markdown.js: the review pane's Markdown renderer.
import test from "node:test";
import assert from "node:assert/strict";
import { MD_PROPS, MD_TAGS, parseInline, parseMarkdown, plain, renderMarkdown } from "../src/markdown.js";

/** A page made of plain objects, and a record of everything that was asked for. */
function recorder() {
  const made = [];
  const h = (tag, props, children) => {
    const node = { tag, props, children };
    made.push(node);
    return node;
  };
  return { h, made };
}

/** The tree as a short string: <tag.class>text</tag>. */
const show = (n) => (typeof n === "string" ? n : `<${n.tag}${n.props.className ? "." + n.props.className : ""}>${n.children.map(show).join("")}</${n.tag}>`);
const html = (text) => show(renderMarkdown(text, recorder().h)).replace(/^<div\.md>|<\/div>$/g, "");

test("headings, paragraphs and rules", () => {
  assert.equal(html("# One\n## Two ##\n\nText\ngoes on\n\n---\n"), "<h1>One</h1><h2>Two</h2><p>Text goes on</p><hr></hr>");
  assert.equal(html("Title\n=====\n\nSub\n---\n\n#notaheading"), "<h1>Title</h1><h2>Sub</h2><p>#notaheading</p>");
  assert.equal(html("####### seven"), "<p>####### seven</p>");
});

test("emphasis, strong, struck text and code", () => {
  assert.equal(html("*em* **strong** ***both*** ~~gone~~ `code`"), "<p><em>em</em> <strong>strong</strong> <strong><em>both</em></strong> <del>gone</del> <code>code</code></p>");
  assert.equal(html("*a **b** c* and **a *b* c**"), "<p><em>a <strong>b</strong> c</em> and <strong>a <em>b</em> c</strong></p>");
  assert.equal(html("snake_case_name and 2 * 3 * 4 and a single ~ mark"), "<p>snake_case_name and 2 * 3 * 4 and a single ~ mark</p>");
  assert.equal(html("_under_ and __strong__"), "<p><em>under</em> <strong>strong</strong></p>".replace("</em> <strong>", "</em> and <strong>"));
  assert.equal(html("``a ` b`` and `*not em*` and \\*escaped\\*"), "<p><code>a ` b</code> and <code>*not em*</code> and *escaped*</p>");
  assert.equal(html("an *open mark stays text"), "<p>an *open mark stays text</p>");
});

test("line breaks: two spaces or a backslash", () => {
  assert.equal(html("one  \ntwo\\\nthree\nfour"), "<p>one<br></br>two<br></br>three four</p>");
});

test("code blocks keep their text as it is", () => {
  assert.equal(html("```js\nlet a = '<b>' && *x*;\n\n  indented\n```\nafter"), "<pre><code>let a = '<b>' && *x*;\n\n  indented</code></pre><p>after</p>");
  assert.equal(html("    four spaces\n    more\n\ntext"), "<pre><code>four spaces\nmore</code></pre><p>text</p>");
  assert.equal(html("~~~\n```\nstill code\n~~~"), "<pre><code>```\nstill code</code></pre>");
  assert.equal(html("```\nnever closed"), "<pre><code>never closed</code></pre>");
  const { h, made } = recorder();
  renderMarkdown("```rust\nfn main() {}\n```", h);
  assert.equal(made.find((n) => n.tag === "pre").props.title, "rust");
});

test("lists: bullets, numbers, nesting and tasks", () => {
  assert.equal(html("- a\n- b\n  - inner\n  - more\n- c"), "<ul><li>a</li><li>b<ul><li>inner</li><li>more</li></ul></li><li>c</li></ul>");
  assert.equal(html("1. one\n2. two\n\ntext"), "<ol><li>one</li><li>two</li></ol><p>text</p>");
  assert.equal(html("- [x] done\n- [ ] open"), "<ul><li.md-task><span.md-box md-done>☑</span> done</li><li.md-task><span.md-box>☐</span> open</li></ul>");
  assert.equal(html("- a\n\n- b"), "<ul><li>a</li><li>b</li></ul>", "blank lines between items keep one list");
  assert.equal(html("- a\n\n  second paragraph"), "<ul><li><p>a</p><p>second paragraph</p></li></ul>");
  assert.equal(html("- a\n1. b"), "<ul><li>a</li></ul><ol><li>b</li></ol>");
  const { h, made } = recorder();
  renderMarkdown("7. seven\n8. eight", h);
  assert.equal(made.find((n) => n.tag === "ol").props.start, 7);
  assert.equal(html("text\n2. not a list"), "<p>text 2. not a list</p>", "only a list starting at 1 interrupts a paragraph");
});

test("quotes hold blocks", () => {
  assert.equal(html("> quote\ncontinues\n> - item\n\nafter"), "<blockquote><p>quote continues</p><ul><li>item</li></ul></blockquote><p>after</p>");
  assert.equal(html("> > inner"), "<blockquote><blockquote><p>inner</p></blockquote></blockquote>");
});

test("tables", () => {
  assert.equal(html("| a | b |\n|:--|--:|\n| 1 | `x|y` |\n| 2 |\nafter"),
    "<table><thead><tr><th.md-left>a</th><th.md-right>b</th></tr></thead><tbody><tr><td.md-left>1</td><td.md-right><code>x|y</code></td></tr><tr><td.md-left>2</td><td.md-right></td></tr></tbody></table><p>after</p>");
  assert.equal(html("a | b\n--- | ---\n1 | 2"), "<table><thead><tr><th>a</th><th>b</th></tr></thead><tbody><tr><td>1</td><td>2</td></tr></tbody></table>");
  assert.equal(html("a | b\nno rule below"), "<p>a | b no rule below</p>");
});

test("links and pictures show their text; the address is only a tooltip", () => {
  const { h, made } = recorder();
  const page = renderMarkdown('[text](https://example.org "Title") ![alt *text*](pic.png) [ref][r] [r] <https://a.b/c> see www.example.org.\n\n[r]: https://ref.example \'Ref\'', h);
  assert.equal(show(page), "<div.md><p><span.md-link>text</span> <span.md-image>alt text</span> <span.md-link>ref</span> <span.md-link>r</span> <span.md-link>https://a.b/c</span> see <span.md-link>www.example.org</span>.</p></div>");
  const titles = made.filter((n) => n.tag === "span").map((n) => n.props.title);
  assert.deepEqual(titles, ["https://example.org\nTitle", "pic.png", "https://ref.example\nRef", "https://ref.example\nRef", "https://a.b/c", "www.example.org"]);
  assert.equal(html("[not a link] and [text](<a b.md>)"), "<p>[not a link] and <span.md-link>text</span></p>");
});

test("entities and escapes become their characters", () => {
  assert.equal(html("&amp; &lt;b&gt; &#65;&#x42; &copy; &bogus; AT&T"), "<p>& <b> AB © &bogus; AT&T</p>");
  assert.equal(plain(parseInline("**a** `b` [c](d) ![e](f)")), "a b c e");
});

test("no script from a previewed file can run: everything in the file is text", () => {
  const nasty = [
    "<script>window.pwned = 1</script>",
    "<img src=x onerror=\"window.pwned = 1\">",
    "<iframe src=\"javascript:window.pwned=1\"></iframe>",
    "<a href=\"javascript:window.pwned=1\" onclick=\"window.pwned=1\">click</a>",
    "[click](javascript:window.pwned=1)",
    "![x](javascript:window.pwned=1)",
    "![x](https://tracker.example/pixel.png)",
    "<svg onload=\"window.pwned=1\"><script>1</script></svg>",
    "<style>body { background: url(https://tracker.example/x) }</style>",
    "| <script>1</script> | <b onmouseover=x>b</b> |\n|---|---|\n| <object data=x> | <embed src=x> |",
    "```html\n<script>window.pwned = 1</script>\n```",
    "> <form action=\"https://evil.example\"><input name=q></form>",
    "- <meta http-equiv=\"refresh\" content=\"0;url=https://evil.example\">",
    "<div\nonclick=\"x\">\n\ntext\n\n</div>",
    "&lt;script&gt;window.pwned = 1&lt;/script&gt;",
    "<https://example.org/\" onmouseover=\"x>",
  ].join("\n\n");
  const { h, made } = recorder();
  const page = renderMarkdown(nasty, h);
  // Only the fixed tags, only the fixed properties, and never anything that loads or runs.
  for (const node of made) {
    assert.ok(MD_TAGS.includes(node.tag), `tag ${node.tag}`);
    for (const key of Object.keys(node.props)) assert.ok(MD_PROPS.includes(key), `property ${key} on ${node.tag}`);
  }
  const tags = new Set(made.map((n) => n.tag));
  for (const bad of ["script", "img", "iframe", "a", "svg", "style", "object", "embed", "form", "input", "meta", "link", "base"]) assert.ok(!tags.has(bad), bad);
  for (const key of ["href", "src", "innerHTML", "outerHTML", "style", "srcdoc", "onclick", "onerror", "action"]) {
    assert.ok(!MD_PROPS.includes(key), key);
    assert.ok(made.every((n) => !(key in n.props)), key);
  }
  // The file's markup is still there, as text.
  const text = (n) => (typeof n === "string" ? n : n.children.map(text).join(""));
  const all = text(page);
  assert.ok(all.includes("<script>window.pwned = 1</script>"));
  assert.ok(all.includes('<img src=x onerror="window.pwned = 1">'));
  assert.ok(all.includes("click"));
});

test("the default factory sets nothing but class, tooltip, start and text", () => {
  // A stand-in for the page: it records every property that is set on a node.
  const set = [];
  globalThis.document = {
    createElement(tag) {
      const node = { tag, kids: [], append(k) { this.kids.push(k); } };
      return new Proxy(node, { set(target, key, value) { set.push(String(key)); target[key] = value; return true; } });
    },
  };
  try {
    const page = renderMarkdown("# T\n\n[a](javascript:x) ![b](c) <script>1</script>\n\n3. x\n\n| a |\n|:-:|\n| b |");
    assert.equal(page.tag, "div");
    assert.deepEqual([...new Set(set)].sort(), ["className", "start", "title"]);
    const kids = (n) => (typeof n === "string" ? [] : [n, ...n.kids.flatMap(kids)]);
    assert.ok(kids(page).every((n) => MD_TAGS.includes(n.tag)));
  } finally {
    delete globalThis.document;
  }
});

test("odd input neither hangs nor throws", () => {
  const started = Date.now();
  const odd = ["*".repeat(20000), "[".repeat(5000), "`".repeat(9999), "> ".repeat(3000) + "deep", "- ".repeat(3000) + "deep",
    "_a ".repeat(8000), "| a ".repeat(2000) + "\n" + "|-".repeat(2000), "\u0000\uFFFF\r\r\n", "", "\n\n\n", "**" + "a*".repeat(5000)];
  for (const text of odd) assert.ok(Array.isArray(parseMarkdown(text)));
  assert.ok(Date.now() - started < 5000, `took ${Date.now() - started} ms`);
});
