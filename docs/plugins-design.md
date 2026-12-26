# Plugins: how Catamaran loads other people's DLLs

Written before the code (track tc-parity, item 28). The four kinds follow the public plugin
interfaces that their authors write against: packer (WCX), file system (WFX), Lister (WLX) and
content (WDX). Nothing here was read out of Total Commander itself.

## The risk

A plugin is a program. Once loaded it can do whatever the user can: read and change files, use the
network, start programs. No loader can make an unknown DLL safe, and this one doesn't claim to. What
it can do is make sure that nothing is loaded by surprise, and that a bad plugin can't take Catamaran
or a running copy down with it.

## Rules

1. **Off by default.** `plugins.on` is false. While it is off, nothing is loaded, also not to look
   at it; the Rust side refuses, not only the window.
2. **Only what the user added.** A plugin is loaded because the user chose its file in Options >
   Plugins and answered a warning. No folder is scanned, an archive never installs one, and AI
   control can neither switch plugins on nor add one.
3. **The file that was added.** Its SHA-256 is stored. A file that has changed since is refused
   until the user confirms it in Options.
4. **Never inside Catamaran.** The program starts itself a second time with `--plugin-host`; that
   process loads one plugin and speaks JSON lines over its standard input and output. A crash ends
   that process and becomes an error message. Cancel kills it.
5. **64-bit only.** The machine type in the file is checked before it is loaded, so a 32-bit plugin
   gets a clear message.
6. **DLL search** is limited to the plugin's own folder and Windows' (`LoadLibraryEx` flags), so a
   file lying in the current folder isn't picked up.
7. **Names from a plugin are data.** Paths in its archives and folders go through the same checks as
   those in a zip or on an FTP server, so none can point outside the target folder.

The host process runs with the user's own rights. A real sandbox (AppContainer) would break most
existing plugins, which expect their settings file and the user's folders. That is why rules 1–3
matter most.

## What each kind does

| Kind | Used for | Not done |
|---|---|---|
| WCX | opening, unpacking, testing and searching archives of its extensions; packing new ones | changing an existing archive, passwords through the plugin's own callback |
| WDX | fields for custom columns: `[=plugin.Field]`, `[=plugin.Field.unit]` | full-text fields, writing values |
| WLX | F3 > `9`: the file in a window of the plugin's own | inside Catamaran's Lister window, thumbnails |
| WFX | a place in the drive list; F3, F5, F6, F7, F8 and renaming, as on an FTP server | its own commands and properties dialogs |

## Protocol

One JSON object a line. The first request is `load`. Every request ends with `{"ok": …}` or
`{"err": "…"}`; before that there can be events: `{"progress": bytes}`, `{"file": i, "err": …}` and
`{"ask": {…}}`, which the other side answers with one line. The plugin's own standard output goes
nowhere, so what it prints can't disturb this.

## Tests

`core/examples/testplugin.rs` is a plugin of all four kinds, written for this; `core/tests/plugins.rs`
runs it through a real host process, including one that crashes and one that was changed.
