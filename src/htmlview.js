// Lister mode 5: a web page from a file, shown without running or loading anything from outside.
//
// The page goes into a frame with sandbox="allow-same-origin" and no "allow-scripts": the browser
// itself refuses every script, form, pop-up, plugin and automatic redirect in it, whatever the file
// holds; the Lister can still scroll, search and copy. On top of that the page gets a content
// policy of its own: only pictures and style sheets that lie beside it (see `view_page_url` in
// viewer.rs) or are written into it. So opening a page never tells anyone that it was opened.

/** The page's charset: its byte order mark, what it says itself, UTF-8 if it is that, or Windows'. */
export function charsetOf(bytes) {
  if (bytes[0] === 0xef && bytes[1] === 0xbb && bytes[2] === 0xbf) return "utf-8";
  if (bytes[0] === 0xff && bytes[1] === 0xfe) return "utf-16le";
  if (bytes[0] === 0xfe && bytes[1] === 0xff) return "utf-16be";
  const head = new TextDecoder("latin1").decode(bytes.subarray(0, 4096));
  const said = /<meta[^>]+charset\s*=\s*["']?\s*([\w:.-]+)/i.exec(head)?.[1];
  if (said) {
    try {
      return new TextDecoder(said).encoding;
    } catch {
      // A charset nobody knows: as if it said nothing.
    }
  }
  try {
    new TextDecoder("utf-8", { fatal: true }).decode(bytes);
    return "utf-8";
  } catch {
    return "windows-1252";
  }
}

const attr = (text) => text.replace(/&/g, "&amp;").replace(/"/g, "&quot;");

/** The frame's source: our policy and base address come before anything the file says. */
export function pageSource(text, base) {
  const origin = /^\w+:\/\/[^/]+/.exec(base)?.[0] ?? "";
  const policy = `default-src 'none'; img-src data: ${origin}; style-src 'unsafe-inline' ${origin}; font-src data:`;
  const ours = `<meta http-equiv="Content-Security-Policy" content="${attr(policy)}"><base href="${attr(base)}">`
    + "<style>:root { color-scheme: light; background: #fff; }</style>";
  const type = /^\uFEFF?\s*(?:<!--[\s\S]*?-->\s*)*<!doctype[^>]*>/i.exec(text)?.[0] ?? "";
  return type + ours + text.slice(type.length);
}

/** Where a link in the page leads: a place in the page ("#x"), or nowhere (its address is shown). */
export function linkTarget(href) {
  const h = (href ?? "").trim();
  if (!h.startsWith("#")) return { place: null, address: h };
  let place = h.slice(1);
  try {
    place = decodeURIComponent(place);
  } catch {
    // A stray %: taken as written.
  }
  return { place, address: h };
}
