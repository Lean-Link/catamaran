// A small real PDF for the browser demo and the tests: made here, no file is read.
// It carries a JavaScript open action on purpose: the review panel must show the pages and run
// nothing of it (tests/review-pdf.test.mjs, and the demo sets no `scriptRan`).

/** Text as a PDF string body: ASCII only, with ( ) and \ escaped. */
const esc = (text) => String(text).replace(/[^\x20-\x7e]/g, "?").replace(/[\\()]/g, "\\$&");

/**
 * The bytes of a PDF 1.4 file with `pages` A4 pages: a coloured title bar, some lines of text
 * and a page number. `title` is shown on every page.
 */
export function demoPdf(title = "Demo document", pages = 3) {
  const objs = [];
  const add = (body) => objs.push(body);
  const catalog = add("");
  const tree = add("");
  const font = add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
  const bold = add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>");
  const kids = [];
  for (let p = 1; p <= pages; p++) {
    const lines = [
      `Made-up text for the browser demo: page ${p} of ${pages}.`,
      "",
      ...Array.from({ length: 28 }, (_, i) => `${String(i + 1).padStart(2, "0")}  The quick brown fox jumps over the lazy dog (line ${i + 1} of page ${p}).`),
    ];
    const hue = [0.15, 0.39, 0.69];
    const stream = [
      `${hue.join(" ")} rg 0 782 595 60 re f`,
      `BT /F2 20 Tf 1 g 48 804 Td (${esc(title)}) Tj ET`,
      `0 g BT /F1 11 Tf 16 TL 48 740 Td ${lines.map((l) => `(${esc(l)}) Tj T*`).join(" ")} ET`,
      `0.85 0.3 0.2 rg ${380 + p * 20} 180 120 70 re f`,
      "0.6 G 1 w 48 60 m 547 60 l S",
      `BT /F1 9 Tf 0.4 g 48 44 Td (Page ${p} of ${pages}) Tj ET`,
    ].join("\n");
    const content = add(`<< /Length ${stream.length} >>\nstream\n${stream}\nendstream`);
    kids.push(add(`<< /Type /Page /Parent ${tree} 0 R /MediaBox [0 0 595 842] /Contents ${content} 0 R /Resources << /Font << /F1 ${font} 0 R /F2 ${bold} 0 R >> >> >>`));
  }
  const script = add("<< /S /JavaScript /JS (app.alert\\('SCRIPT RAN'\\); this.scriptRan = true;) >>");
  objs[catalog - 1] = `<< /Type /Catalog /Pages ${tree} 0 R /OpenAction ${script} 0 R /Names << /JavaScript << /Names [(start) ${script} 0 R] >> >> >>`;
  objs[tree - 1] = `<< /Type /Pages /Kids [${kids.map((k) => `${k} 0 R`).join(" ")}] /Count ${pages} >>`;

  let out = "%PDF-1.4\n";
  const offsets = objs.map((body, i) => {
    const at = out.length;
    out += `${i + 1} 0 obj\n${body}\nendobj\n`;
    return at;
  });
  const xref = out.length;
  out += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n${offsets.map((o) => `${String(o).padStart(10, "0")} 00000 n \n`).join("")}`;
  out += `trailer\n<< /Size ${objs.length + 1} /Root ${catalog} 0 R /Info << /Title (${esc(title)}) >> >>\nstartxref\n${xref}\n%%EOF\n`;
  return Uint8Array.from(out, (c) => c.charCodeAt(0)); // ASCII only, so one byte per character
}
