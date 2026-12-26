// The review pane's PDF pages: the pure helpers (review-text.js), what is vendored of pdf.js
// and what must stay out, and that the vendored build reads the demo's PDF.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";
import { demoPdf } from "../src/demo-pdf.js";
import { PDF_MAX_PAGES, PDF_MAX_PIXELS, pdfCanvas, pdfFitScale, pdfMeta, pdfPlan, pdfProblem } from "../src/review-text.js";

const at = (rel) => new URL(`../${rel}`, import.meta.url);
const vendor = at("src/vendor/pdfjs/");

test("whether a PDF's pages are drawn", () => {
  const info = { size: 5 * 1024 * 1024, version: "1.7", pages: 3, encrypted: false };
  assert.deepEqual(pdfPlan(info, { pdfPages: true, pdfMb: 64 }), { draw: true });
  assert.deepEqual(pdfPlan(info, {}), { draw: true }, "settings from before the option existed");
  assert.deepEqual(pdfPlan({ ...info, encrypted: true }, { pdfMb: 64 }), { draw: true }, "usage rights alone don't stop it; a password does, later");
  const off = pdfPlan(info, { pdfPages: false, pdfMb: 64 });
  assert.equal(off.draw, false);
  assert.match(off.note, /switched off/);
  const big = pdfPlan(info, { pdfPages: true, pdfMb: 4 });
  assert.equal(big.draw, false);
  assert.match(big.note, /larger than 4 MB/);
  assert.equal(pdfPlan({ ...info, size: 4 * 1024 * 1024 }, { pdfMb: 4 }).draw, true, "the limit itself is allowed");
  assert.deepEqual(pdfPlan({ size: 3, version: null, pages: null, encrypted: false }, { pdfMb: 64 }), { draw: false, note: "" }, "not a PDF: the facts say so already");
  assert.equal(pdfPlan(info, { pdfMb: "junk" }).draw, true, "a bad limit counts as the default");
});

test("page scale and canvas size", () => {
  assert.equal(pdfFitScale(595, 619), 1);
  assert.equal(pdfFitScale(595, 321.5), 0.5);
  assert.equal(pdfFitScale(0, 600), 1);
  assert.equal(pdfFitScale(595, 10), 1, "a pane with no room yet");
  assert.equal(pdfFitScale(10, 5000), 8, "a tiny page isn't blown up without end");
  assert.equal(pdfFitScale(100000, 300), 0.1);

  const one = pdfCanvas(595, 842, 1, 1);
  assert.deepEqual(one.css, { width: 595, height: 842 });
  assert.deepEqual(one.pixels, { width: 595, height: 842 });
  const fine = pdfCanvas(595, 842, 1, 2);
  assert.deepEqual(fine.css, { width: 595, height: 842 }, "the size on the page doesn't depend on the screen");
  assert.deepEqual(fine.pixels, { width: 1190, height: 1684 });
  const huge = pdfCanvas(5000, 5000, 4, 2);
  assert.deepEqual(huge.css, { width: 20000, height: 20000 });
  assert.ok(huge.pixels.width * huge.pixels.height <= PDF_MAX_PIXELS, "a poster page is drawn coarser, not with a giant canvas");
  assert.ok(huge.ratio < 1);
  assert.equal(pdfCanvas(595, 842, 1, 9).ratio, 3, "never finer than three times");
  assert.deepEqual(pdfCanvas(0, 0, 1).pixels, { width: 1, height: 1 });
  assert.ok(PDF_MAX_PAGES >= 100);
});

test("the head's text and what went wrong", () => {
  assert.equal(pdfMeta(3, 12, "1.2 MB"), "Page 3 of 12 · 1.2 MB");
  assert.equal(pdfMeta(1, 1, "9 KB"), "1 page · 9 KB");
  assert.equal(pdfMeta(1200, 2500, "1 GB"), "Page 1,200 of 2,500 · 1 GB");
  assert.match(pdfProblem({ name: "PasswordException", message: "No password given" }), /password/);
  assert.match(pdfProblem({ name: "InvalidPDFException", message: "Invalid PDF structure." }), /damaged or not a PDF/);
  assert.equal(pdfProblem(new Error("boom")), "The pages can't be drawn: boom");
  assert.equal(pdfProblem("plain text"), "The pages can't be drawn: plain text");
});

// What is in src/vendor/pdfjs, by content. An update of pdf.js changes these on purpose.
const VENDORED = {
  "pdf.min.mjs": "3a88402882cfa3e7e72c2c9b5149f52f0f88baf1c5b62aa11a41abdbc2072440",
  "pdf.worker.min.mjs": "1e64c8240e54735ec5913b37acd5134747799cb8c6bb3777c70adbc01232d2aa",
  "jbig2_nowasm_fallback.js": "70150223396487e1ccfef7eac61fc780074ad7fcc9e843b702a8a3bc23107494",
  "openjpeg_nowasm_fallback.js": "2855f1590e7fd7abbbf204cd13a5c09d30c92fe2c9313fb72b64aa763fe8b4f3",
};

test("only the needed parts of pdf.js are shipped, unchanged", () => {
  const files = readdirSync(vendor).sort();
  const code = files.filter((f) => /\.(m?js|wasm)$/i.test(f));
  assert.deepEqual(code, Object.keys(VENDORED).sort(), "no other script or WebAssembly file");
  for (const [name, hash] of Object.entries(VENDORED)) {
    assert.equal(createHash("sha256").update(readFileSync(new URL(name, vendor))).digest("hex"), hash, `${name} is the file from the package`);
  }
  // The engine that runs a PDF's own JavaScript, and its viewer, stay out.
  for (const f of files) assert.doesNotMatch(f, /sandbox|quickjs|viewer|\.wasm$|\.map$/i, f);
  for (const need of ["LICENSE", "LICENSE_JBIG2", "LICENSE_OPENJPEG", "README.md"]) assert.ok(files.includes(need), `${need} is there`);
  assert.match(readFileSync(new URL("LICENSE", vendor), "utf8"), /Apache License\s+Version 2\.0/);
});

test("the vendored code builds no code from text, and the app's policy would stop it anyway", () => {
  for (const name of Object.keys(VENDORED)) {
    const text = readFileSync(new URL(name, vendor), "utf8");
    assert.doesNotMatch(text, /\beval\s*\(/, `${name}: eval`);
    assert.doesNotMatch(text, /\bnew Function\s*\(/, `${name}: new Function`);
    assert.doesNotMatch(text, /\bimportScripts\s*\(/, `${name}: importScripts`);
  }
  const { csp } = JSON.parse(readFileSync(at("src-tauri/tauri.conf.json"), "utf8")).app.security;
  assert.doesNotMatch(csp, /unsafe-eval/, "no eval, and no WebAssembly");
  assert.match(csp, /default-src 'self'(;|$)/, "scripts and workers only from the app itself");
  assert.doesNotMatch(csp, /script-src|worker-src|connect-src/, "nothing loosens that");
});

test("the pane opens a PDF with everything interactive off", () => {
  const src = readFileSync(at("src/review-pdf.js"), "utf8");
  const call = /getDocument\(\{([\s\S]*?)\}\)/.exec(src)?.[1] ?? "";
  for (const want of ["data: bytes", "useWasm: false", "enableXfa: false"]) assert.ok(call.includes(want), want);
  assert.doesNotMatch(call, /\burl\b|enableScripting|pdfBug: true/);
  assert.doesNotMatch(src.replace(/^\s*\/\/.*$/gm, ""), /sandbox|AnnotationLayer|XfaLayer|TextLayer|innerHTML|\.href\s*=|window\.open/, "only canvases reach the page");
});

test("the vendored pdf.js reads the demo's PDF, and nothing in it can run its script", async () => {
  const bytes = demoPdf("Hello (demo) \\ ünï", 3);
  const text = new TextDecoder("latin1").decode(bytes);
  assert.match(text, /^%PDF-1\.4\n/);
  assert.match(text, /\/S \/JavaScript/, "the demo PDF carries a script on purpose");
  assert.equal(Number(/startxref\n(\d+)\n/.exec(text)[1]), text.indexOf("xref\n0 "), "the cross-reference table is where the file says");

  const warn = console.warn; // pdf.js asks for its legacy build under Node; this build works here
  const log = console.log;
  console.warn = console.log = () => {};
  try {
    const lib = await import(new URL("pdf.min.mjs", vendor).href);
    lib.GlobalWorkerOptions.workerSrc = new URL("pdf.worker.min.mjs", vendor).href;
    const open = (data) => lib.getDocument({ data, useWasm: false, enableXfa: false, verbosity: 0 });

    const task = open(bytes.slice());
    const doc = await task.promise;
    assert.equal(doc.numPages, 3);
    const page = await doc.getPage(2);
    const view = page.getViewport({ scale: 1 });
    assert.deepEqual([view.width, view.height], [595, 842]);
    const words = (await page.getTextContent()).items.map((i) => i.str).join("\n");
    assert.match(words, /Hello \(demo\) \\ \?n\?/, "brackets and backslash escaped, other letters replaced");
    assert.match(words, /page 2 of 3/);
    // The script is in the file, and pdf.js only reports it: running it would take the
    // scripting engine, which the test above keeps out of the app.
    assert.equal(await doc.hasJSActions(), true);
    assert.equal(typeof lib.PDFScriptingManager, "undefined");
    await task.destroy();

    const broken = open(bytes.slice(0, 40));
    await assert.rejects(broken.promise, (err) => /damaged or not a PDF/.test(pdfProblem(err)));
    await broken.destroy();
  } finally {
    console.warn = warn;
    console.log = log;
  }
});
