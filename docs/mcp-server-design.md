# Catamaran MCP server: design

Status (2026-12-21): phase 1 (the window-free core crate), phase 2a (the `catamaran-mcp` server
with the app tools: options, layout, shortcuts, navigation, finding things) and phase 2b (the
file tools, limited to roots) are built and tested; phase 3 is ideas. Update the status table at
the end as phases land.

Try it: `cargo build -p catamaran-mcp` in `src-tauri`, then register
`target\debug\catamaran-mcp.exe` with an MCP client (`claude mcp add catamaran -- <path>`), or call
tools by hand with `cargo run -p catamaran-mcp --example call -- app_status {} ui_find
"{\"query\":\"hotlist\"}"`. For the file tools add `--root <folder>` to the registration.

## Why

An MCP server lets AI agents (Claude Code, Claude Desktop, any MCP client) work with Catamaran in
two ways:

1. **Use and set up Catamaran itself** (the main use case): find where something is ("where do I
   turn off the status bar?", "which key opens the hotlist?"), change options, layout, colours,
   fonts and button bars, apply a set of recommended shortcuts, open folders in the panels and
   run Catamaran's commands, with the window updating at once and every change undoable.
2. **Use its file engine**: list folders, search, compare, copy, move, pack and synchronize, with
   the same rules Catamaran applies in its window (clash handling, Recycle Bin, one operation at
   a time, readable error summaries).

This is Catamaran's own feature, not something taken from the program it is modelled on, so the
clean-room rules are not affected.

## What exists today

- No MCP code, dependency or listener anywhere (repo grep and a byte grep of the debug build,
  2026-12-21).
- The only interface is the 57 Tauri commands in `src-tauri/src/lib.rs`, reachable only from the
  app's own webview.
- The engine is already mostly window-free: `file_ops::Job` takes plain callbacks for progress
  (`FnMut(&Progress)`) and name clashes (`FnMut(&Conflict) -> Answer`) plus an `AtomicBool`
  cancel flag, and there are `*_with` entry points without Tauri (`transfer_with`,
  `delete_with`, `pack_with`, `unpack_with`, `sync::apply_with`, `tools::set_attributes_with`,
  `search::search`, `sync::scan`, `tools::compare_paths`) used by the integration tests.
- What ties the engine to Tauri is thin glue: `AppHandle::emit` for progress and clash events,
  `tauri::State` for `OpState` / `SearchState` / `LineIndexes` / `ImageGrants`,
  `tauri::async_runtime::spawn_blocking`, `tauri::ipc::Response` for binary viewer reads, and
  `tauri::http::Response` for the image scheme.

## Architecture

```
src-tauri/                 Cargo workspace root (the app package stays here)
  Cargo.toml               package "catamaran" + [workspace] members = ["core", "mcp"]
  src/                     the Tauri app: windows, menus, settings, shell menu, watcher,
                           and thin #[tauri::command] wrappers over catamaran-core
  core/                    crate "catamaran-core": no tauri dependency
    src/fs_ops.rs          listings, drives, free space, folder sizes, sorting
    src/file_ops.rs        copy/move/delete/rename/new, Job, OpState, errors, summaries
    src/archive.rs         zip listing, extract, pack, unpack, add, delete, test
    src/search.rs          name/text search
    src/sync.rs            folder compare and synchronize
    src/tools.rs           attributes, compare by content (line diff)
    src/viewer.rs          chunked text/hex reads, line index, find
    src/settings.rs        settings.toml read/write and checks
    src/control.rs         the channel's shared parts: pipe name, Request, Response, ControlError
  src/control.rs           app side of the control channel: named-pipe server, permission,
                           forwards requests to the window and returns its answers
  mcp/                     crate "catamaran-mcp": the stdio MCP server binary
    src/keys.rs            key names → the canonical "Ctrl+Alt+Shift+Key" the window uses
    src/model.rs           the schema, option and shortcut checks, change reports, ui_find
    src/link.rs            pipe client (connect on first use, hello, reconnect)
    src/store.rs           snapshot/apply: the running window, else settings.toml
    src/server.rs          the app tools, the recommend_shortcuts prompt, and the handler
                           (tool list by roots, client roots, call routing)
    src/files.rs           the file tools: progress, cancel, on_conflict, one operation at a time
    src/roots.rs           roots from --root or the client; the path check every file tool runs
    tests/server.rs        end-to-end: the binary as a child process, app closed and fake window
    examples/call.rs       call tools from the command line
src/automation.js          window side: answers control requests with the window's own
                           functions (snapshot, apply + Undo, panels, commands)
src/automation-schema.js   builds the schema (options from PAGES, colours, commands, menus,
                           F1 keys) that the server checks against; tests/automation-schema.test.mjs
```

- The app crate re-exports each core module under its old path
  (`pub use catamaran_core::file_ops::*;` in `src/file_ops.rs`, next to the commands), so the
  frontend contract, `generate_handler!` and the integration tests (`catamaran_lib::file_ops::…`)
  stay as they are.
- `OpState` moves to core with Tauri-free methods: `begin()` (one operation at a time),
  `cancel()`, `answer(Answer)` and `asker(notify)`, which waits for an answer to a clash after
  calling `notify`. The app's `asker` becomes `state.asker(|c| app.emit("op-conflict", c))`.
- `catamaran-mcp` depends only on `catamaran-core`, so it builds without WebView2 or Tauri. The
  file tools work whether Catamaran is running or not.
- The app tools (options, shortcuts, navigation, commands) talk to the **running** app through
  a local control channel (see "Controlling Catamaran" below), because the settings belong to the
  window: `main.js` holds them, applies them and rewrites `settings.toml` on every change, so
  editing the file behind a running app would be overwritten. The window side is a new frontend
  module `src/automation.js` that uses the same functions the Options dialog and the keyboard
  use (`applySettings`, `COMMANDS`, `load`, `settings.keys`).
- `settings.rs`'s file handling (`read_settings`, `write_settings`, `normalize`, the checked
  `[colors]` / `[font]` / `[density]` tables) moves to core, so the server can also change
  `settings.toml` while Catamaran is closed.

## Transport and SDK

- **stdio**: the client starts `catamaran-mcp.exe` and talks JSON-RPC over stdin/stdout. Logs go
  to stderr only (stdout belongs to the protocol).
- **SDK**: the official Rust SDK, crate `rmcp` (modelcontextprotocol/rust-sdk), with its server
  and stdio transport features. Check the current version on crates.io when adding it and
  follow its `#[tool]` / `#[tool_router]` macros so input schemas come from the argument types.
- Registration:
  ```powershell
  claude mcp add catamaran -- C:\path\to\catamaran-mcp.exe --root C:\Users\me\Documents
  ```

## Command-line options

| Option | Meaning |
|---|---|
| `--root <dir>` (repeatable) | Folders the file tools may touch. Every path argument is canonicalized and must lie inside one. With no `--root`, the client's MCP roots are used; with neither, the file tools are not listed (the app tools still are). `panel_go` isn't limited by roots: it only shows a folder. |
| `--read-only` | Only the read-only tools are listed (file and app tools). |
| `--no-app-tools` / `--no-file-tools` | Leave one group out. |
| `--allow-permanent-delete` | Lets `delete` take `permanent: true`; otherwise deletes go to the Recycle Bin. |
| `--max-entries <n>` | Cap for listing and search results (default 2000). |

Also: `--app <exe>` (what `app_open` starts; default `catamaran.exe` next to the server),
`--config-dir <dir>` (default `%APPDATA%\com.leanlink.catamaran`), `--pipe <name>` (for tests) and
`--client-name <text>` (how the permission question names the client). All built (2a and 2b).

Client roots: without `--root`, the server asks the client for its roots (`roots/list`) the
first time the tools are listed or a file tool is called, and again on
`notifications/roots/list_changed`, after which it sends `notifications/tools/list_changed`.
MCP has marked roots as deprecated (SEP-2577, rmcp 3.16 warns), so `--root` is the lasting way;
the client-roots path is kept for clients that still send them.

## File tools

Every tool returns structured JSON (`structuredContent`) plus a short text summary. Operation
errors (`OpError { kind, message }`) become tool results with `isError: true`, so the model can
read them; only malformed requests are protocol errors.

### Read-only (`readOnlyHint: true`)

| Tool | Core function | Notes |
|---|---|---|
| `allowed_folders` | — | The roots, whether permanent delete is allowed, `maxEntries` |
| `list_dir` | `fs_ops` listing (`read_listing`) | `path`, optional `sort`/`descending`, `offset` for paging, capped by `--max-entries`, `truncated` flag; `name` is the whole name (`stem` without the extension); no `parent` above a root |
| `list_drives` | `fs_ops::drives` | Only drives that contain a root |
| `disk_space` | `fs_ops::space` | |
| `dir_size` | `fs_ops` `measure` | Files, folders, bytes |
| `space_map` | `spacemap::scan`, `biggest_files` | What takes the space: the folder's items biggest first (size, files, share), the biggest files anywhere below; `max_items`, `max_files`, a time limit (`complete: false` when cut short); progress notifications |
| `search` | `search::search` | Name mask, optional text, limits; capped hits and a time limit; progress notifications |
| `read_text` | `viewer::lines_from` / `window` | Line window from an offset or line number, with an encoding; never the whole file |
| `read_bytes` | `viewer::read_at` | Hex/base64, at most 64 KB a call |
| `find_in_file` | `viewer::find` | Next/previous match offset |
| `compare_files` | `tools::compare_paths` | Same/different, first difference, line diff for text |
| `list_archive` | `archive::read_archive` | One folder level inside a zip |
| `test_archive` | `archive::test_one` | Checksums |
| `sync_scan` | `sync::scan` | Compare two folders; rows with the proposed action |
| `operation_status` | — | The running file operation's progress, or the last one's result (also a cancelled one's partial summary) |
| `plan_status` | — | What became of the plan last proposed: shown, applied (with its journal entry), stopped, dropped, replaced or none |
| `folder_summary` | `review::folder_summary` | What is in a folder: files, folders and bytes at any depth, and its biggest items; stops after `seconds` and says `partial` |
| `journal_list` | `Journal::list` | The operation journal, newest first: only entries that lie wholly inside the roots; the others are counted |

### Changes files (`destructiveHint` as marked)

| Tool | Core function | destructive | Notes |
|---|---|---|---|
| `create_folder` | `make_folder` | no | Nested names allowed |
| `create_file` | `make_file` | no | Empty file; an existing file is left alone |
| `rename` | `rename_item` | no | Same folder |
| `copy` | `transfer_items` (Copy) | yes if `on_conflict: overwrite` | `sources[]`, `dest_dir`, optional `new_name` |
| `move` | `transfer_items` (Move) | yes | |
| `delete` | `delete_items` | yes | Recycle Bin unless `permanent` and `--allow-permanent-delete` |
| `pack` | `pack_items` | yes | Zip, level 0–9; an existing `dest` is refused unless `replace: true` |
| `unpack` | `unpack_all` | yes if overwrite | |
| `archive_add` / `archive_delete` | `add_entries` / `delete_entries` | yes | Rewrites the zip |
| `set_attributes` | `set_attributes_with` | no | Read-only/hidden/system/archive, times |
| `set_comment` | `comments::set_comment` | no | One item's `descript.ion` comment; empty removes it. `list_dir` and `search` return comments, `search` can look for one, and copy, move, rename and delete take them along |
| `sync_apply` | `apply_actions` | yes | Takes rows from `sync_scan` |
| `plan_propose` | `plan::check` | no | Proposes a list of steps (move, copy, rename, delete, new_folder). Checked first and refused with the reasons; otherwise shown in the window as the resulting tree. Changes nothing: only the user's Enter in the window applies a plan, and no tool does |
| `journal_undo` | `Journal::undo` | yes | Reverses one journal entry as far as that is safe; refused for an entry that touched anything outside the roots |

Every tool in this table that changes files on disk writes one entry to Catamaran's operation
journal (`journal.jsonl` in the config folder, who = `mcp: <client name>`) and returns its id as
`journalEntry`; the user sees it under Commands > Journal and can undo it there.

### Never offered

`run_command` (the command line), `open_terminal`, `edit_file`, `open_path`, the Windows shell
context menu and its verbs, `exit_app`, `open_devtools`, `set_volume_label`. They run other
programs or change the system. (Options, layout, shortcuts and navigation are offered, through
the app tools below.)

## Behaviour the window gives that the server must replace

- **Name clashes.** There is no dialog. `copy`, `move` and `unpack` take
  `on_conflict: "skip" | "overwrite" | "overwrite_older" | "fail"` (default `skip`), mapped to
  `Overwrite::{Skip, Replace, Older}`; `fail` answers `Cancel` at the first clash and the
  summary says where. Later, MCP elicitation could ask the user the window's question.
- **Progress.** When the request carries a `progressToken`, the `Job` report callback sends
  `notifications/progress` (files, bytes, current path), at most every 100 ms as now.
- **Cancel.** `notifications/cancelled` for a running request sets that operation's cancel flag;
  the operation stops after the current file. The protocol drops the reply to a cancelled
  request, so the partial summary (files done, `cancelled: true`, `incomplete` sources) is kept
  for `operation_status`. `search` also stops at its time limit (default 60 s, `timedOut`).
- **One operation at a time.** The server holds one core `OpState`; a second file operation gets
  `busy`, as in the window. Read-only tools are not serialized (`test_archive` reports progress
  and can be cancelled, but doesn't wait for or block others). Each operation has its own cancel
  flag, so cancelling a refused second request never stops the running one.
- **Paths.** Absolute paths only; `.` and `..` are removed, links and junctions in the existing
  part are resolved (the last name is kept as given, so a link is acted on as the link), and the
  result must lie inside a root (also for each source, destination and archive). What a link
  points to must lie inside a root too, so a junction leading out is refused. The roots
  themselves can't be deleted, moved or renamed. Archive entries already go through
  `safe_relative`. Not checked: links met deeper inside a folder tree during a copy or search
  (the engine doesn't follow linked folders below the top level; linked files are read).
- **Size limits.** Listings and search results are capped and say `truncated`; file reads are
  chunked; no tool returns a whole large file.

## Controlling Catamaran: options, layout, shortcuts, navigation, finding things

### What the window already has to build on

- `PAGES` in `src/options.js` describes every option: its page in the Options tree, group,
  label, settings path (`layout.status`, `font.size`…), type (check, radio with its choices,
  number with min/max and unit, text) and which ones are only planned. It is the schema.
- `COMMANDS` in `src/main.js`: command id → title, default shortcut, action, pressed state. The
  button bars, the menus and the user's shortcuts all point at these ids.
- `settings.keys`: the user's own shortcuts (`"Ctrl+Shift+A": "<command id>"`, `""` switches a
  built-in key off), checked against the built-in keys in `KEY_HELP` (the F1 list).
- `applySettings(next)`: what OK in the Options dialog runs: takes the options, redraws
  everything they affect and saves. `load(panel, path)`, `goBack`, `setView`, `setSort`,
  `newTab`, the hotlist and the button bar editor are the other entry points.

### The control channel

```
AI client ⇄ stdio ⇄ catamaran-mcp ⇄ named pipe ⇄ src-tauri/src/control.rs ⇄ event ⇄ src/automation.js
```

- The app opens a named pipe `\\.\pipe\catamaran-control-<user>` at start. Its security
  descriptor lets only the current user connect; other users and network clients can't.
- Messages are JSON lines: `{ id, method, params }` → `{ id, result }` or
  `{ id, error: { kind, message } }`. `control.rs` emits `control-request` to the main window,
  `automation.js` runs it with the window's own functions and replies through a
  `control_reply` command; `control.rs` waits at most 20 s for each answer (180 s for the
  permission question). Only `hello` asks the user; a client can't send `permission` itself.
- **Where the checks live.** The window stays thin: it sends a `snapshot` (the schema plus the
  settings) and applies `apply { set: { path: value }, summary }`. Checking values, normalizing
  keys, reports, dry runs and `ui_find` are in the server (`mcp/src/model.rs`), so the same code
  serves the running window and the closed-app case. The window still refuses `automation.*`
  (only its user decides that) and any top-level key that isn't an option, a bar or the hotlist,
  and refuses changes while a dialog is open (the Options dialog would put old values back).
- Window methods: `snapshot`, `status`, `commands`, `apply`, `undo`, `command`, `panel.go`,
  `panel.select`, `panel.view`, `plan.show`, `plan.status` (and `permission`, sent by
  `control.rs` only). `plan.show` only shows a plan; no request applies one.
- **Permission.** The first time a client connects, the window asks: *"An AI tool wants to
  control Catamaran (change options, open folders, run commands). Allow once / Always allow /
  Don't allow"*. The answer is stored as `settings.automation.allow` (`ask` | `always` |
  `never`) and can be changed in Options > Misc > AI control. While a client is connected, an
  "AI control" button shows at the bottom right; clicking it disconnects.
- **Every change is visible and undoable.** A change made through the channel shows a short note
  in the window ("Changed by AI: status bar off, font 11.5 → 13 px. Undo"). The window keeps the
  settings as they were before each change (the last 20), so `options_undo` and the note's Undo
  button both work.
- **When Catamaran isn't running**, the option and shortcut tools edit `settings.toml` directly
  through core `settings` (same checks as the app), and say that the change applies at the next
  start. To check values while the app is closed they use `options-schema.json`, which the app
  writes to its config folder at every start (generated from `PAGES`, `COMMANDS` and `KEY_HELP`),
  so the server always validates against the installed version. Navigation and command tools
  return "Catamaran isn't running" and suggest `app_open`.

### App tools

| Tool | What it does | Hints |
|---|---|---|
| `app_status` | Running or not, version, the active panel, both panels' folder, cursor, marked items, view mode, sort, tabs | read-only |
| `app_open` | Starts Catamaran, optionally with a folder for each panel (`catamaran <left> [right]`, already supported) | |
| `ui_find` | Searches commands, options (labels and paths, planned ones marked), menu items and built-in keys for a phrase, and returns where each hit lives: menu path, Options page and group, settings path, command id, current shortcut | read-only |
| `options_describe` | The schema of one page or all pages: path, label, type, choices or range, current value, planned flag | read-only |
| `options_get` | Current values of the given paths (or all options) | read-only |
| `options_set` | `{ path: value, … }`, checked against the schema (type, choice, range; planned options refused), applied in one step like OK in the Options dialog. `dry_run: true` returns the before/after list without applying | idempotent |
| `options_undo` | Goes back one change made through the channel | |
| `options_reset` | Puts the given paths (or one page) back to their defaults, with `dry_run` | destructive |
| `button_bar_get` / `button_bar_set` | Horizontal or vertical bar: command ids and `-` separators, checked against `COMMANDS` | |
| `shortcuts_list` | The effective keymap: every command with its built-in key and the user's key, keys switched off, built-in keys from the F1 list, conflicts, commands without a key | read-only |
| `shortcuts_set` | `{ "Ctrl+Shift+A": "<command id>" or "" }`: checks the key syntax (the format the shortcut editor writes) and the command ids, and reports which built-in key each one replaces. `dry_run` shows that report without applying | |
| `shortcuts_reset` | Removes the user's own keys (all or the given ones) | destructive |
| `commands_list` | Every command id with its title, shortcut, pressed state and whether it opens a dialog | read-only |
| `command_run` | Runs one command by id (refresh, swap panels, view modes, toggle hidden files, open the Search dialog…), the same as its button. Not the command line. Refused: commands that start programs (`terminal`, `edit`, `view` with an external viewer), change files (`copy`, `move`, `delete`, `rename`, `pack`…) or close Catamaran (`quit`); `commands_list` marks them | |
| `panel_go` | Opens a folder (or a hotlist entry by name) in the left, right, active or other panel, optionally in a new tab and with the cursor on a name | |
| `panel_select` | Moves the cursor to a name and/or marks names in a panel | |
| `panel_view` | View mode and sort of a panel | |
| `hotlist_list` / `hotlist_add` / `hotlist_remove` | The directory hotlist. Its entries are folder paths, or tables once the user gave it titles or submenus (`{path, title?, target?, depth?}`, `{title, depth?}` for a submenu, `{sep: true}`); adding and removing keep those as they are | |

### Recommended shortcuts

"Apply recommended shortcuts" is a conversation, not a fixed list in the server:

1. An MCP **prompt** `recommend_shortcuts` gives the model `shortcuts_list` (commands without a
   key, keys switched off, conflicts) and asks it to propose a keymap for what the user wants
   ("keys like Explorer", "one key for each view mode"…).
2. The model calls `shortcuts_set` with `dry_run: true`; the result lists each new key, the
   built-in key it replaces and any clash, and the model shows that to the user.
3. After the user agrees, the same call without `dry_run` applies it, with the usual note and Undo
   in the window.

Later, the server can ship named presets (for example `explorer-like`) as MCP resources that
the same tools apply.

### Finding things

`ui_find` answers "where is…" questions from one index built in the window from `PAGES`,
`menuSpec()`, `COMMANDS` and `KEY_HELP`, so it can't disagree with what the window shows. Each
hit says how to get there by hand (menu path or Options page, and the key if there is one) and
how to change it through MCP (`options_set` path or `command_run` id).

## Testing

- Core: the existing integration tests keep running against `catamaran_lib` (re-exported paths);
  new tests can target `catamaran_core` directly.
- Phase 2a (done): unit tests in `mcp/src/keys.rs` and `model.rs` (option checks, key
  normalization and override reports, keymap, `ui_find` ranking); `mcp/tests/server.rs` runs the
  binary through an rmcp client over stdio: app closed (options land in `settings.toml`, refused
  values change nothing, dry run writes nothing, window tools say `not_running`, the prompt),
  `--read-only`, `automation.allow = "never"`, and a fake window on a scratch pipe (hello,
  snapshot, apply with its summary, panel.go). `tests/automation-schema.test.mjs` builds the
  schema from the real `PAGES`. A live run against the real window passed. Still
  to do: an automated test of the app's pipe (`control.rs`) itself.
- Phase 2b (done): unit tests in `mcp/src/roots.rs` (dots, whole-component compare, file URIs,
  `\\?\` prefixes, outside paths) and `files.rs`; `mcp/tests/server.rs` runs the binary with
  `--root <temp>`: file tools listed only with roots, `--no-app-tools` / `--no-file-tools`,
  never-offered tools absent; `--read-only` hides the write tools; paths outside the roots, `..`
  escapes, relative paths, a junction leading out and deleting a root are refused; copy follows
  each `on_conflict` (and move keeps a skipped source); delete lands in the Recycle Bin (checked
  with `trash::os_limited::list`, then purged) and `permanent` needs `--allow-permanent-delete`;
  a copy of 2000 files cancelled after its first progress notification stops part-way, a second
  copy meanwhile gets `busy`, and `operation_status` returns the partial summary; search,
  find_in_file, read_bytes, pack (refused over an existing zip), list/test archive, sync
  scan + apply, create_folder and rename.
- Manual: register with Claude Code (`claude mcp add …`), check `/mcp` lists the tools, then ask
  it to hide the status bar, find the hotlist key, open a folder and set two shortcuts.

## Phases

The app tools come first because changing options, shortcuts and navigation is the main use
case; the file engine is already window-free, so the file tools can follow quickly.

| Phase | Content | Status |
|---|---|---|
| 1 | `catamaran-core` crate: the engine without Tauri; the app's commands become wrappers | done 2026-12-21 (uncommitted when written) |
| 2a | `catamaran-mcp` skeleton (stdio, `rmcp`, options above), control channel (`control.rs`, `automation.js`, permission question, change note with Undo), app tools, `options-schema.json`, `settings` in core for the closed-app case, tests | built and tested 2026-12-21, also live against the real window (uncommitted when written) |
| 2b | File tools: roots, read-only mode, the file tool tables above, progress and cancel, tests | built and tested 2026-12-21 (uncommitted when written); not yet tried from a real MCP client |
| 3 | Shortcut presets as resources; MCP elicitation for clash questions | idea |
