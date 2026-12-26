# pdf.js (vendored)

Mozilla's PDF.js, package `pdfjs-dist` 6.5.438 from the npm registry, Apache-2.0 (`LICENSE`).
Used by the review panel (`src/review-pdf.js`) to draw a PDF's pages onto canvases.

Copied unchanged from the package:

| File | From | For |
|---|---|---|
| `pdf.min.mjs` | `build/` | the library (window side) |
| `pdf.worker.min.mjs` | `build/` | reading the PDF, in a worker |
| `jbig2_nowasm_fallback.js` | `wasm/` | JBIG2 pictures (scans) without WebAssembly |
| `openjpeg_nowasm_fallback.js` | `wasm/` | JPEG 2000 pictures without WebAssembly |
| `LICENSE`, `LICENSE_*` | package root, `wasm/` | the licences of the above |

Left out on purpose, and to stay out:

- `pdf.sandbox*.mjs` and `quickjs-eval.*`: the engine that runs a PDF's own JavaScript. Without
  it nothing of a PDF can run. `tests/review-pdf.test.mjs` fails if they appear here.
- The `.wasm` files: the app's content security policy allows no WebAssembly; the two
  `_nowasm_fallback.js` files do the same work in plain JavaScript.
- The viewer (`web/`), source maps, the legacy build, `cmaps/`, `standard_fonts/`, `iccs/`.
  Without `cmaps/` some East Asian PDFs that don't embed their character maps show wrong
  text; without `standard_fonts/` a font a PDF doesn't embed is drawn with a system font.

To update: `npm install pdfjs-dist --ignore-scripts --omit=optional` in a scratch folder, copy
the same files, change the version above and the hashes in `tests/review-pdf.test.mjs`.
