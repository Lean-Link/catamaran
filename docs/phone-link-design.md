# Phone link: design and security rules

Net > Share with Phone shares one folder with a phone on the same network. The phone needs
only its browser: it scans a QR code, sees the folder, downloads files and, if allowed,
uploads files into it. No cable, no cloud, no account.

The security rules below were approved by the user as written in the brief (2026-12-22).
They come first; the code follows them, and `core/src/share.rs` has a test for every refusal.

## Security rules

1. **Off by default.** Nothing listens until the user presses Start in the dialog. A share
   lasts only for the session that started it: closing Catamaran stops it, and it is never
   started again by itself (no setting can start one). It also stops by itself after a time
   without any request (Options > Phone Link, 30 minutes by default).
2. **One folder, never a drive.** The dialog refuses a drive root, and the server serves
   nothing outside the chosen folder: every path is checked part by part (no `..`, no `.`,
   no `\`, no `:`, no control characters, no absolute path) and then resolved on disk
   (`canonicalize`) and compared with the folder, so a link or junction inside the folder
   that points outside is refused too.
3. **A long random token.** The address in the QR code holds 128 random bits from the
   system's generator. Every request must start with it; anything else gets "404 Not found"
   with no hint. The token is compared in constant time and is new for every share.
4. **Local network only.** The server listens on one address of this PC, and only on a
   private one (10.x, 172.16–31.x, 192.168.x, 169.254.x) or loopback: never on all
   interfaces, never on a public address. A request from an address that is not private or
   loopback is refused, and so is one whose `Host` header is not the share's own address
   (a web page elsewhere can't be pointed at it).
5. **Uploads go only into the shared folder** (or a subfolder of it the phone is in), and
   only when the user ticked "The phone may upload files". The file name is checked (no path
   separators, no `..`, no control characters, no `:`, no name Windows reserves such as
   `CON`, no trailing dot or space, at most 200 characters). **Nothing is overwritten:** a
   name that exists gets ` (2)`, ` (3)`… before its extension. A size limit applies
   (Options > Phone Link). A broken upload leaves no half file.
6. **Read-only by default.** Without the tick, every upload is refused. The phone can never
   delete, rename or move anything: there are no such requests.
7. **Plain HTTP, said in the dialog.** The dialog says, before Start: "Plain HTTP: anyone on
   the same network who can read its traffic can see the files you transfer and the
   address. Use it on a network you trust (your home Wi-Fi), not in a café or hotel." HTTPS
   with a self-signed certificate was weighed and left out: every phone would show a
   warning page that teaches people to click through warnings, and it would need a TLS crate.
8. **Windows Firewall, said in the dialog.** The first Start makes Windows ask whether
   Catamaran may accept connections. The dialog says to allow it for private networks only.
   Catamaran changes no firewall rule itself.
9. **Hidden and system files are not shared:** they are neither listed nor served.
10. **Files are only ever sent as downloads** (`Content-Disposition: attachment`,
    `application/octet-stream`, `X-Content-Type-Options: nosniff`), so a file in the folder
    can't run as a page in the share's address. The phone page loads nothing from outside
    and carries a Content-Security-Policy with a fresh nonce; file names reach the page as
    text only.
11. **AI control can't start a share:** the command is in `NOT_RUNNABLE`, and there is no
    MCP tool for it.
12. **Uploads are written into the journal** (Commands > Journal, who: "Phone"), so each can
    be undone like any new file.

## How it works

- **Server:** `core/src/share.rs`, on `std::net::TcpListener`, no HTTP crate: one thread
  accepts, one short-lived thread per connection (at most 16 at once), `Connection: close`,
  10 s to send a request head (16 KB at most), 60 s without progress ends a transfer.
- **Requests** (all under `/<token>/`):
  - `GET /` the phone page (one static HTML file, `core/src/share_page.html`)
  - `GET /list?path=<folder>` the folder as JSON: names, sizes, dates, folders first
  - `GET /file?path=<file>` the file as a download
  - `POST /upload?path=<folder>&name=<name>` the body is the file; needs `Content-Length`
  - `GET /ping` keeps the device counted as connected (the page sends it every 20 s)
- **Refusals:** no or wrong token 404; wrong `Host` 400; peer not local 403; method other
  than GET/POST 405; path with `..` or outside the folder 404; hidden file 404; upload while
  read-only 403; bad upload name 400; no `Content-Length` 411; too large 413; too many
  connections 503; request head too long 431.
- **Devices:** distinct addresses that sent a valid request in the last 45 seconds.
- **App:** `src-tauri/src/share.rs` holds the one running share (`share_start`,
  `share_stop`, `share_status`, `share_addresses`). The QR code's squares come from the
  `qrcode` crate and are drawn by the window as one SVG path.
- **Window:** Net > Share with Phone (dialog: folder, the upload tick, the two warnings,
  Start; then QR code, address, Copy, Stop); a chip in the menu bar while a share is on
  ("Phone: 1 device"), a click stops it; Options > Phone Link.

## Later

- The phone's uploads folder shown as a drive in a panel.
- HTTPS, if a way without certificate warnings turns up.
- Viewing pictures on the phone without downloading them.

## Needs the user

- A test with a real phone (download and upload one file each): everything here is tested
  over loopback only.
- Windows Firewall's question at the first Start: it is the user's answer to give.
