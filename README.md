<img src="src-tauri/icons/icon.svg" width="96" height="96" alt="The Catamaran icon: two file panels as sails on two hulls">

# Catamaran

A two-panel file manager for the keyboard, and one that an AI assistant can use safely: what the
assistant wants to do with your files is shown to you as a plan before anything happens, and what
was done can be undone.

Catamaran is free and open source, from [Lean-Link](https://lean-link.com). It is written in Rust
with [Tauri 2](https://tauri.app) and a plain HTML, CSS and JavaScript interface.

**[Download Catamaran for Windows](https://github.com/Lean-Link/catamaran/releases/download/v0.1.4/Catamaran_0.1.4_x64-setup.exe)**
(version 0.1.4, 11 MB) · **Linux:** [.deb package](https://github.com/Lean-Link/catamaran/releases/download/v0.1.4/Catamaran_0.1.4_amd64.deb) (14 MB) or
[AppImage](https://github.com/Lean-Link/catamaran/releases/download/v0.1.4/Catamaran_0.1.4_amd64.AppImage) (92 MB) ·
**macOS:** disk image for a Mac with an [Apple processor](https://github.com/Lean-Link/catamaran/releases/download/v0.1.4/Catamaran_0.1.4_aarch64.dmg) or an
[Intel processor](https://github.com/Lean-Link/catamaran/releases/download/v0.1.4/Catamaran_0.1.4_x64.dmg) (12 and 13 MB) ·
[all versions](https://github.com/Lean-Link/catamaran/releases)

![An assistant's plan is shown beside the folder, one step is left out, the rest is applied and then undone](docs/images/demo.gif)

*Recorded from the built-in demo with made-up files. In the program, the plan comes from your
assistant.*

> **Beta, for Windows 10 and 11, for Linux (64-bit Intel or AMD) and for macOS.** The Linux and
> macOS versions are new: they are built and tried on test servers (Ubuntu; macOS 15 and 26) and
> not yet on a desktop in daily use. Nobody has used the macOS version on a Mac of their own yet.
> It is a side project: it comes without warranty and without promised support. Keep backups of
> files that matter.

## Install

### Windows

1. Download [Catamaran_0.1.4_x64-setup.exe](https://github.com/Lean-Link/catamaran/releases/download/v0.1.4/Catamaran_0.1.4_x64-setup.exe)
   and run it. It installs for your Windows account only and needs no administrator rights.
2. The installer is not code-signed yet, so Windows may show "Windows protected your PC". Choose
   **More info**, then **Run anyway**. The release page gives the file's SHA-256 checksum if you
   want to compare it first.
3. Start Catamaran from the Start menu. To connect an AI assistant, open Help > Setup Assistant:
   it shows the line to give your assistant. The server program, `catamaran-mcp.exe`, is installed
   beside Catamaran.

To remove it again: Windows Settings > Apps > Installed apps > Catamaran > Uninstall. Your settings
(`%APPDATA%\com.leanlink.catamaran`) are kept unless you tick "Delete the application data" there.

### Linux

- **Debian, Ubuntu and systems built on them** (Ubuntu 22.04 or Debian 12 and newer): download
  [Catamaran_0.1.4_amd64.deb](https://github.com/Lean-Link/catamaran/releases/download/v0.1.4/Catamaran_0.1.4_amd64.deb), then

  ```bash
  sudo apt install ./Catamaran_0.1.4_amd64.deb
  ```

  Catamaran is then in the applications menu, and `catamaran` starts it from a terminal. The
  package also installs `catamaran-mcp`, the server program for an AI assistant (Help > Setup
  Assistant shows the line to give your assistant). To remove it: `sudo apt remove catamaran`.
- **Any other distribution:** download [Catamaran_0.1.4_amd64.AppImage](https://github.com/Lean-Link/catamaran/releases/download/v0.1.4/Catamaran_0.1.4_amd64.AppImage),
  allow it to run (`chmod +x Catamaran_0.1.4_amd64.AppImage`) and start it. It is one file with
  everything inside and installs nothing. To connect an AI assistant, use the .deb package or
  build `catamaran-mcp` from source: the copy inside the AppImage has no fixed place on disk.

The release page gives the files' SHA-256 checksums. Settings are kept in
`~/.config/com.leanlink.catamaran`.

Not in the Linux version yet: Windows' network drives and folder sharing, files on the clipboard
and Explorer's preview (greyed out there, with the reason), and plugins (they are Windows
programs).

### macOS

1. Download the disk image for your Mac (Apple menu > About This Mac says which processor it has):
   [Catamaran_0.1.4_aarch64.dmg](https://github.com/Lean-Link/catamaran/releases/download/v0.1.4/Catamaran_0.1.4_aarch64.dmg)
   for an Apple processor (M1 and later),
   [Catamaran_0.1.4_x64.dmg](https://github.com/Lean-Link/catamaran/releases/download/v0.1.4/Catamaran_0.1.4_x64.dmg)
   for an Intel processor.
2. Open it and drag Catamaran onto the Applications folder beside it.
3. Catamaran is not signed with an Apple developer certificate and not checked ("notarised") by
   Apple, so macOS refuses to open it the first time and says that it could not verify the app.
   To open it all the same:
   - start Catamaran once and close the message (**Done**, or OK); then open System Settings >
     Privacy & Security, scroll down to the line about Catamaran and choose **Open Anyway**
     (macOS asks once more, and for your password);
   - or, in Terminal: `xattr -dr com.apple.quarantine /Applications/Catamaran.app`.

   This is needed once. The release page gives the files' SHA-256 checksums if you want to compare
   them first (`shasum -a 256 Catamaran_0.1.4_aarch64.dmg`).
4. To connect an AI assistant, open Help > Setup Assistant: it shows the line to give your
   assistant. The server program is inside the app:
   `/Applications/Catamaran.app/Contents/MacOS/catamaran-mcp`.

It needs macOS 14.5 or newer. (macOS draws the window with the system's own WebKit, the one Safari
uses; on macOS 12 and 13 it has to be the one of Safari 17.5 or newer.) To remove Catamaran, drag
it from Applications to the Trash. Settings are kept in
`~/Library/Application Support/com.leanlink.catamaran`.

The keys are the ones of Windows and Linux: **Control** where a shortcut says Ctrl (not Command),
and **Option** where it says Alt (Option+F opens the Files menu). In a text field Option types its
characters as in every Mac program. F5, F7 and the other function keys are meant as such: on a
Mac keyboard hold **Fn**, or switch on "Use F1, F2, etc. keys as standard function keys" in System
Settings > Keyboard. macOS keeps a few keys for itself (Control with the arrow keys, F11).

Not in the macOS version yet: what the Linux version lacks (above), a menu bar of its own at the
top of the screen (the menus are in the window, as on Windows), and Command-key shortcuts. A file
you delete goes to the Trash, but undo (Ctrl+Shift+Z) cannot take it back out: drag it out of the
Trash yourself.

## Why another file manager

- **Two panels, every action on a key.** If you know Total Commander, you know Catamaran: the same
  keys, menus and dialogs, by design. Configuration > Import from Total Commander reads your
  existing settings (it never changes them).
- **Safe for AI.** Catamaran comes with an MCP server, `catamaran-mcp`. An assistant such as Claude,
  or a model running on your own hardware, can look things up, change options and work with files
  through it, under rules you set:
  - it reaches only the folders you allow, and can be limited to reading;
  - the first time a client connects, Catamaran asks "Allow AI control?";
  - file operations arrive as a **plan** that you read, change or drop before it runs;
  - every operation goes into a **journal** and can be undone (Ctrl+Shift+Z);
  - deleting means the Recycle Bin, unless you allow more.
- **Private.** No account, no telemetry, no cloud service. Catamaran uses the network only when
  you tell it to (FTP, SFTP, S3, Share with Phone).

## What it does

- **Panels:** tabs, Brief, Full, Comments, Tree, thumbnails and Quick View, custom columns and view
  modes, a separate tree, folder history, a hotlist with submenus, quick search, a command line,
  a breadcrumb path bar. Large folders stay fast: 50,000 files open in about a third of a second.
- **File operations:** copy, move, rename and delete with a question per name clash, in the
  background if you like, with a queue; Recycle Bin; drag and drop and the clipboard with Explorer;
  the Windows context menu.
- **Archives:** zip and 7z as folders, to read and to pack, with passwords; split archives and RAR
  to read; external packers.
- **Tools:** search (also in archives, for duplicates, saved searches), Multi-Rename, Synchronize
  Dirs, Compare By Content, Split and Combine, Encode and Decode, checksums, Change Attributes,
  file comments, printing, Associate With.
- **Viewer (F3):** text, binary, hex, pictures and more, reading only what is on screen, so a file
  of any size opens at once.
- **Network:** FTP, with or without TLS; SFTP (files over SSH; log in with a password or a key
  file); and S3 (Amazon S3 and the stores that speak its protocol, such as MinIO, Backblaze B2,
  Cloudflare R2 or Wasabi), with the buckets as folders. The passwords and keys you choose to
  save are kept in one file, encrypted with a master password that only you know.
- **Beyond Total Commander:** the operation journal with undo, AI plans, a review panel
  (Ctrl+Shift+V: Markdown, pictures, PDF pages, differences), workspaces (Ctrl+Alt+1…9), a command
  palette (Ctrl+Shift+P), a Space Map of what fills a drive (Ctrl+Shift+Q), and Share with Phone on
  the local network.
- **Make it yours:** every option of the Options dialog, Light, Dark and System themes with colour
  sets, keyboard remapping, button bars, your own menus, language files (one JSON file per
  language), and Total Commander plugins (off until you add one; each runs in a process of its
  own).

Not built: a few menu items that are shown greyed.

## Build from source

You only need this to change Catamaran, or if you prefer to build it yourself. On Windows:

- Rust (stable, through rustup) with the MSVC toolchain
- Visual Studio Build Tools with "Desktop development with C++"
- WebView2 (part of Windows 10 and 11)
- Node.js (only to run the Tauri command line and the tests)

```bash
npm install
npm run dev
```

- The installer: `npm run installer` builds the setup program, with `catamaran-mcp.exe`, the licence
  files and the third-party notices in it (the result is in `src-tauri/target/release/bundle/`).
  It installs for the current user and needs no administrator rights.
- On Linux the same two commands work once [Tauri's packages](https://tauri.app/start/prerequisites/#linux)
  are installed (GTK 3 and WebKitGTK 4.1); `npm run installer` builds a .deb package and an
  AppImage there. `.github/workflows/` shows the exact steps on Ubuntu.
- On macOS they work with Xcode's command line tools (`xcode-select --install`) and Rust;
  `npm run installer` builds a disk image (.dmg) for the Mac it runs on. `.github/workflows/`
  shows the exact steps there too.
- The interface alone, in a browser with a made-up file system that never touches the disk:
  `npm run demo`, then http://localhost:1420.
- Start folders can be given on the command line: `catamaran <left> [right]`.

Settings are kept in `%APPDATA%\com.leanlink.catamaran\settings.toml`, a commented text file that
you can also edit by hand while Catamaran is closed.

## Use it with an AI assistant

The installer puts the MCP server, `catamaran-mcp.exe`, beside `catamaran.exe` (from source:
`cargo build --release -p catamaran-mcp` in `src-tauri`). Register it with your MCP client. With
Claude Code, for example:

```bash
claude mcp add catamaran -- C:\path\to\catamaran-mcp.exe --root C:\Users\me\Documents
```

`--root` names a folder the assistant may work in (repeat it for more); `--read-only` allows
reading only. Help > Setup Assistant in Catamaran shows the line for your PC.
[docs/mcp-server-design.md](docs/mcp-server-design.md) describes the tools and the rules.

## Tests

```bash
npm test                      # the interface's rules (Node's test runner)
cd src-tauri
cargo test --workspace        # the file engine, the app's commands and the MCP server
```

## More to read

- [docs/mcp-server-design.md](docs/mcp-server-design.md): the MCP server
- [docs/plugins-design.md](docs/plugins-design.md): how plugins are kept in check
- [docs/phone-link-design.md](docs/phone-link-design.md): Share with Phone
- [CONTRIBUTING.md](CONTRIBUTING.md): how to build, test and send changes

## Support Catamaran

Catamaran is free, and stays free. If it saves you time, you can support its development with a
one-time payment of your choice, from $5, €5 or 5 Swiss francs:

**[Support Catamaran](https://buy.stripe.com/8x2eVecS3anf8IX9Tw2Ry01)** (a payment page run by
Stripe)

Payments go to Catamaran's developer, not to Lean-Link. They are voluntary and unlock no extra
features.

## Catamaran and Total Commander

Catamaran follows the way [Total Commander](https://www.ghisler.com) works, because that way of
working has proved itself over decades. It is an independent program, written from scratch: it
contains no code, pictures or other files of Total Commander, and it was made by watching how that
program behaves from the outside only. Catamaran is not affiliated with or endorsed by Total
Commander's author, Christian Ghisler (Ghisler Software GmbH). If you like this way of working,
consider buying Total Commander too.

## Licence

Catamaran is free software from [Lean-Link](https://lean-link.com), under the MIT licence or the
Apache License 2.0, as you prefer: [LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE). It
comes without warranty and without promised support.

The open-source software it is built with, and those licences, are listed in
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) (made by `node scripts/notices.mjs`).

Unless you say otherwise, what you contribute is licensed in the same way, MIT or Apache-2.0,
without further terms.
