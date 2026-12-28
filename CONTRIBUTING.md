# Contributing to Catamaran

Catamaran is a side project of [Lean-Link](https://lean-link.com). Bug reports, ideas and changes
are welcome. Answers can take a while, and not every request will be taken up.

## Build and test

What you need and how to run it is in the [README](README.md). Before you send a change, run both
test suites:

```bash
npm test
cd src-tauri
cargo test --workspace
```

Some files are made by scripts. Run the script when its input changed, and send the result along:

- `node scripts/strings.mjs` after changing a text of the interface. It rebuilds `src/strings.js`,
  the list that a new language file starts from.
- `node scripts/notices.mjs` after changing a dependency. It rebuilds `THIRD-PARTY-NOTICES.md` and
  names any crate whose licence needs a look.
- After changing the icon, `src-tauri/icons/icon.svg`: `npm run tauri icon src-tauri/icons/icon.svg`
  makes the icon files beside it (the app uses `32x32.png`, `128x128.png`, `128x128@2x.png`,
  `icon.png`, `icon.icns` (macOS) and `icon.ico`; delete the rest), then `scripts/installer-images.ps1` draws the two
  pictures of the Windows installer in `src-tauri/installer/`.
- The README's pictures, `docs/images/demo.gif` and `plan.png`, after the interface changed in a
  way they show: `node scripts/record-demo.mjs` plays the story in the browser demo (it needs Edge
  or Chrome) and `python scripts/demo-gif.py` puts the frames together (it needs Pillow).

## How the code is laid out

- `src/`: the interface, plain HTML, CSS and JavaScript, served as it is (there is no build step).
  The rules of a feature live in a file of their own that needs no window, with a test in `tests/`.
- `src-tauri/core/`: the file engine, without a window. The app and the MCP server both use it.
- `src-tauri/src/`: the Tauri app: the commands the interface calls, and what belongs to Windows.
- `src-tauri/mcp/`: `catamaran-mcp`, the MCP server.

## Rules

- **Nothing from Total Commander.** Catamaran follows how that program behaves, seen from the
  outside. Don't copy its code, pictures, texts, help or files, and don't take it apart to see how
  it works. If you describe its behaviour in a change, say how you observed it.
- **Safety first for anything an AI client can reach.** A new tool or option must keep to the rules
  in [docs/mcp-server-design.md](docs/mcp-server-design.md): allowed folders only, plans before
  file operations, the journal, and nothing that runs without the user having agreed.
- **New dependencies** need a licence that fits MIT or Apache-2.0 (the notices script tells you).
- Write texts of the interface in plain English, as whole sentences.

## Licence of what you send

Unless you say otherwise, what you contribute is licensed like Catamaran itself: under the MIT
licence or the Apache License 2.0, as the user prefers, without further terms.

## Publishing

For maintainers: the published source is made with `git archive`. The maintainers' working notes
are marked `export-ignore` in `.gitattributes`, so they stay out of it.
