//! Phone link: one folder shared with a phone's browser on the same network.
//!
//! The rules this file keeps are in `docs/phone-link-design.md`: one folder and never a drive,
//! a long random token in every address, local network only, uploads only when allowed and
//! never over an existing file, hidden files not shared, files sent as downloads only.
//! No Tauri and no HTTP crate: a small HTTP/1.1 server on `std::net`, one request per
//! connection.

use serde::Serialize;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, UNIX_EPOCH};

/// Random bytes in the token (128 bits).
const TOKEN_BYTES: usize = 16;
/// A request's head (request line and headers) may be this long.
const MAX_HEAD: usize = 16 * 1024;
/// Connections served at the same time.
pub const MAX_CONNECTIONS: usize = 16;
/// A client has this long to send its request head.
const HEAD_TIMEOUT: Duration = Duration::from_secs(10);
/// A transfer that makes no progress for this long is ended.
const IO_TIMEOUT: Duration = Duration::from_secs(60);
/// A device counts as connected this long after its last request.
const DEVICE_WINDOW: Duration = Duration::from_secs(45);
/// A folder listing holds at most this many items.
const MAX_LISTED: usize = 5000;
/// An upload's name may be this long (characters).
const MAX_NAME: usize = 200;
/// The first free "name (n).ext" is looked for up to this n.
const MAX_SUFFIX: u32 = 9999;

const PAGE: &str = include_str!("share_page.html");

/// What to share and how.
pub struct ShareOptions {
    /// The folder. Not a drive root.
    pub folder: PathBuf,
    /// The address to listen on: loopback or a private one.
    pub bind: IpAddr,
    /// 0: any free port.
    pub port: u16,
    /// Whether the phone may upload files into the folder.
    pub uploads: bool,
    /// The largest upload, in bytes.
    pub max_upload: u64,
    /// Stop by itself after this long without a request. None: never.
    pub idle: Option<Duration>,
}

/// Called with the path of each file an upload wrote.
pub type UploadHook = Arc<dyn Fn(&Path) + Send + Sync>;

struct Inner {
    /// The shared folder, resolved on disk: everything served lies under it.
    root: PathBuf,
    /// The same folder as it was given (`C:\Users\me\Pictures`, not the resolved
    /// `\\?\C:\…` form): what an upload's path is reported with.
    shown: PathBuf,
    token: String,
    /// "address:port": what a request's Host header must say.
    host: String,
    uploads: bool,
    max_upload: u64,
    idle: Option<Duration>,
    stop: AtomicBool,
    open: AtomicUsize,
    last: Mutex<Instant>,
    devices: Mutex<HashMap<IpAddr, Instant>>,
    sent: AtomicU64,
    received: AtomicU64,
    on_upload: Option<UploadHook>,
}

/// A running share. Dropping it stops it.
pub struct Share {
    inner: Arc<Inner>,
    addr: SocketAddr,
    folder: PathBuf,
    thread: Option<JoinHandle<()>>,
}

impl Share {
    /// Starts listening. Refuses a drive root, something that isn't a folder, and an address
    /// that is neither loopback nor private.
    pub fn start(options: ShareOptions, on_upload: Option<UploadHook>) -> Result<Share, String> {
        if !bind_allowed(options.bind) {
            return Err(format!("{} is not an address of the local network", options.bind));
        }
        let root = fs::canonicalize(&options.folder).map_err(|e| format!("{}: {e}", options.folder.display()))?;
        if !root.is_dir() {
            return Err(format!("{} is not a folder", options.folder.display()));
        }
        if root.parent().is_none() {
            return Err("Share a folder, not a whole drive".into());
        }
        let listener = TcpListener::bind(SocketAddr::new(options.bind, options.port)).map_err(|e| format!("Can't listen on {}: {e}", options.bind))?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let inner = Arc::new(Inner {
            root,
            shown: options.folder.clone(),
            token: random_hex(TOKEN_BYTES)?,
            host: addr.to_string(),
            uploads: options.uploads,
            max_upload: options.max_upload,
            idle: options.idle,
            stop: AtomicBool::new(false),
            open: AtomicUsize::new(0),
            last: Mutex::new(Instant::now()),
            devices: Mutex::new(HashMap::new()),
            sent: AtomicU64::new(0),
            received: AtomicU64::new(0),
            on_upload,
        });
        let worker = inner.clone();
        let thread = thread::Builder::new().name("phone-link".into()).spawn(move || accept_loop(listener, worker)).map_err(|e| e.to_string())?;
        Ok(Share { inner, addr, folder: options.folder, thread: Some(thread) })
    }

    /// The address for the phone: `http://address:port/token/`.
    pub fn url(&self) -> String {
        format!("http://{}/{}/", self.addr, self.inner.token)
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn token(&self) -> &str {
        &self.inner.token
    }

    /// The folder as it was given to `start`.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn uploads(&self) -> bool {
        self.inner.uploads
    }

    /// False once it was stopped, also when it stopped by itself after the idle time.
    pub fn running(&self) -> bool {
        !self.inner.stop.load(Ordering::SeqCst)
    }

    /// Devices that sent a valid request in the last 45 seconds.
    pub fn devices(&self) -> usize {
        let mut seen = self.inner.devices.lock().unwrap_or_else(|e| e.into_inner());
        seen.retain(|_, at| at.elapsed() < DEVICE_WINDOW);
        seen.len()
    }

    /// Files sent to and received from phones since the start.
    pub fn counts(&self) -> (u64, u64) {
        (self.inner.sent.load(Ordering::Relaxed), self.inner.received.load(Ordering::Relaxed))
    }

    /// Stops listening and waits for the accepting thread. Transfers under way end with
    /// their connection.
    pub fn stop(&mut self) {
        self.inner.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        self.stop();
    }
}

// ---------- Addresses ----------

/// Whether the server may listen on `ip`: loopback or a private address, never a public one
/// and never "all interfaces".
pub fn bind_allowed(ip: IpAddr) -> bool {
    !ip.is_unspecified() && peer_allowed(ip)
}

/// Whether a request from `ip` is served: this PC or the local network.
pub fn peer_allowed(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => peer_allowed(IpAddr::V4(v4)),
            // Loopback, unique local (fc00::/7) and link-local (fe80::/10).
            None => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80,
        },
    }
}

/// This PC's addresses on the local network, the one the default route uses first.
/// Only private IPv4 addresses: what a phone on the same Wi-Fi can reach.
pub fn local_addresses() -> Vec<IpAddr> {
    let mut found: Vec<IpAddr> = Vec::new();
    // Connecting a UDP socket sends nothing; it only makes the system pick the route.
    if let Ok(socket) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) {
        if socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).is_ok() {
            if let Ok(addr) = socket.local_addr() {
                found.push(addr.ip());
            }
        }
    }
    let name = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_default();
    if !name.is_empty() {
        if let Ok(addrs) = (name.as_str(), 0).to_socket_addrs() {
            found.extend(addrs.map(|a| a.ip()));
        }
    }
    let mut out: Vec<IpAddr> = Vec::new();
    for ip in found {
        let usable = matches!(ip, IpAddr::V4(v4) if (v4.is_private() || v4.is_link_local()) && !v4.is_loopback());
        if usable && !out.contains(&ip) {
            out.push(ip);
        }
    }
    out
}

// ---------- Token ----------

fn random_hex(bytes: usize) -> Result<String, String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| format!("No random numbers from the system: {e}"))?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

/// Compares without stopping at the first difference.
fn same_token(given: &str, token: &str) -> bool {
    let (a, b) = (given.as_bytes(), token.as_bytes());
    let mut diff = a.len() ^ b.len();
    for i in 0..b.len() {
        diff |= (a.get(i).copied().unwrap_or(0) ^ b[i]) as usize;
    }
    diff == 0
}

// ---------- Names and paths ----------

/// The characters no name on Windows may hold; `/` and `\` separate, `:` names a stream.
fn bad_char(c: char) -> bool {
    c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
}

/// One part of a path the phone sent: a plain name, nothing that climbs or escapes.
fn part_ok(part: &str) -> bool {
    !part.is_empty() && part != "." && part != ".." && part.chars().count() <= 255 && !part.chars().any(bad_char) && !part.ends_with([' ', '.'])
}

/// An upload's file name as it may be written, or None. Nothing is repaired: a name that
/// isn't plain is refused.
pub fn clean_upload_name(name: &str) -> Option<&str> {
    if !part_ok(name) || name.chars().count() > MAX_NAME || name.starts_with(' ') {
        return None;
    }
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit());
    (!reserved).then_some(name)
}

/// `%41` → `A`. None for a broken escape or bytes that aren't UTF-8.
fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// For a header or an address: everything but letters, digits and `-._~` as `%XX`.
fn percent_encode(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Hidden or system on Windows; a dot name elsewhere.
fn hidden(path: &Path, meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        let _ = path;
        meta.file_attributes() & 0x6 != 0
    }
    #[cfg(not(windows))]
    {
        let _ = meta;
        path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))
    }
}

impl Inner {
    /// The item at `rel` (parts separated by `/`) under the shared folder, or None: a part
    /// that isn't a plain name, a hidden item on the way, something that doesn't exist, or a
    /// link that leads out of the folder.
    fn resolve(&self, rel: &str) -> Option<PathBuf> {
        let mut path = self.root.clone();
        for part in rel.split('/').filter(|p| !p.is_empty()) {
            if !part_ok(part) {
                return None;
            }
            path.push(part);
            let meta = fs::symlink_metadata(&path).ok()?;
            if hidden(&path, &meta) {
                return None;
            }
        }
        let real = fs::canonicalize(&path).ok()?;
        real.starts_with(&self.root).then_some(real)
    }
}

// ---------- The server ----------

fn accept_loop(listener: TcpListener, inner: Arc<Inner>) {
    while !inner.stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, peer)) => {
                // On Windows an accepted socket takes over the listener's non-blocking mode.
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                if inner.open.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                    inner.open.fetch_sub(1, Ordering::SeqCst);
                    let mut stream = stream;
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                    let _ = respond(&mut stream, 503, "Too many connections; try again in a moment");
                    finish(&mut stream);
                    continue;
                }
                let worker = inner.clone();
                let spawned = thread::Builder::new().name("phone-link-conn".into()).spawn(move || {
                    let mut stream = stream;
                    serve(&worker, &mut stream, peer);
                    finish(&mut stream);
                    worker.open.fetch_sub(1, Ordering::SeqCst);
                });
                if spawned.is_err() {
                    inner.open.fetch_sub(1, Ordering::SeqCst);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                let idle = inner.idle.is_some_and(|limit| inner.open.load(Ordering::SeqCst) == 0 && inner.last.lock().unwrap_or_else(|e| e.into_inner()).elapsed() > limit);
                if idle {
                    inner.stop.store(true, Ordering::SeqCst);
                } else {
                    thread::sleep(Duration::from_millis(20));
                }
            }
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
}

struct Request {
    method: String,
    /// What follows the token in the path: "", "/", "/list"…
    route: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    /// Bytes of the body that came with the head.
    body: Vec<u8>,
}

/// Why a request got no normal answer.
struct Refusal(u16, &'static str);

/// Reads the head: `Err(None)` when the client sent nothing usable in time (no answer).
fn read_head(stream: &mut TcpStream) -> Result<(String, Vec<u8>), Option<Refusal>> {
    let started = Instant::now();
    let mut buf: Vec<u8> = Vec::with_capacity(1024);
    let mut chunk = [0u8; 2048];
    loop {
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            if end > MAX_HEAD {
                return Err(Some(Refusal(431, "Request header too long")));
            }
            let head = String::from_utf8(buf[..end].to_vec()).map_err(|_| Some(Refusal(400, "Bad request")))?;
            return Ok((head, buf[end + 4..].to_vec()));
        }
        if buf.len() > MAX_HEAD {
            return Err(Some(Refusal(431, "Request header too long")));
        }
        let left = HEAD_TIMEOUT.checked_sub(started.elapsed()).filter(|d| !d.is_zero()).ok_or(None)?;
        stream.set_read_timeout(Some(left)).map_err(|_| None)?;
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return Err(None),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
}

fn parse(inner: &Inner, head: &str, body: Vec<u8>) -> Result<Request, Refusal> {
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let (Some(method), Some(target), Some(version), None) = (first.next(), first.next(), first.next(), first.next()) else {
        return Err(Refusal(400, "Bad request"));
    };
    if !version.starts_with("HTTP/1.") || !target.starts_with('/') {
        return Err(Refusal(400, "Bad request"));
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    // The token first: without it nothing else is told.
    let after = &path[1..];
    let (given, route) = match after.find('/') {
        Some(cut) => (&after[..cut], &after[cut..]),
        None => (after, ""),
    };
    if !same_token(given, &inner.token) {
        return Err(Refusal(404, "Not found"));
    }
    let headers: HashMap<String, String> = lines.filter_map(|line| line.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
    if headers.get("host").map(String::as_str) != Some(inner.host.as_str()) {
        return Err(Refusal(400, "Bad request"));
    }
    if method != "GET" && method != "POST" {
        return Err(Refusal(405, "Method not allowed"));
    }
    let mut params = HashMap::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let (Some(key), Some(value)) = (percent_decode(key), percent_decode(value)) else {
            return Err(Refusal(400, "Bad request"));
        };
        params.insert(key, value);
    }
    Ok(Request { method: method.to_string(), route: route.to_string(), query: params, headers, body })
}

fn serve(inner: &Inner, stream: &mut TcpStream, peer: SocketAddr) {
    if !peer_allowed(peer.ip()) {
        let _ = respond(stream, 403, "Only for devices on the local network");
        return;
    }
    let (head, body) = match read_head(stream) {
        Ok(parts) => parts,
        Err(Some(Refusal(status, text))) => {
            let _ = respond(stream, status, text);
            return;
        }
        Err(None) => return,
    };
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let request = match parse(inner, &head, body) {
        Ok(request) => request,
        Err(Refusal(status, text)) => {
            let _ = respond(stream, status, text);
            return;
        }
    };
    // A request with the token: the share is in use, and this device is connected.
    *inner.last.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
    inner.devices.lock().unwrap_or_else(|e| e.into_inner()).insert(peer.ip(), Instant::now());
    let outcome = match (request.method.as_str(), request.route.as_str()) {
        ("GET", "" | "/") => page(stream),
        ("GET", "/ping") => respond(stream, 200, "ok").map_err(|_| None),
        ("GET", "/list") => list(inner, stream, &request),
        ("GET", "/file") => download(inner, stream, &request),
        ("POST", "/upload") => upload(inner, stream, request),
        ("GET" | "POST", "/list" | "/file" | "/upload" | "/ping") => Err(Some(Refusal(405, "Method not allowed"))),
        _ => Err(Some(Refusal(404, "Not found"))),
    };
    if let Err(Some(Refusal(status, text))) = outcome {
        let _ = respond(stream, status, text);
    }
    *inner.last.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
}

/// `Err(Some(..))`: answer with that refusal; `Err(None)`: the connection is broken, or the
/// answer was already begun.
type Outcome = Result<(), Option<Refusal>>;

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        411 => "Length Required",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Error",
    }
}

fn write_head(stream: &mut TcpStream, status: u16, content_type: &str, length: u64, extra: &str) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nContent-Length: {length}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n{extra}\r\n",
        reason(status)
    )
}

/// Ends an answer so that it arrives: closes the sending side, then reads (briefly, and only a
/// little) what the client still sends. Closing with unread bytes would reset the connection,
/// and the client could lose the answer.
fn finish(stream: &mut TcpStream) {
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Write);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
    let until = Instant::now() + Duration::from_secs(1);
    let mut sink = [0u8; 4096];
    let mut total = 0;
    while total < 256 * 1024 && Instant::now() < until {
        match stream.read(&mut sink) {
            Ok(0) | Err(_) => break,
            Ok(n) => total += n,
        }
    }
}

/// A short plain-text answer.
fn respond(stream: &mut TcpStream, status: u16, text: &str) -> io::Result<()> {
    write_head(stream, status, "text/plain; charset=utf-8", text.len() as u64, "")?;
    stream.write_all(text.as_bytes())
}

fn json(stream: &mut TcpStream, value: &impl Serialize) -> Outcome {
    let body = serde_json::to_vec(value).map_err(|_| Some(Refusal(500, "Server error")))?;
    write_head(stream, 200, "application/json; charset=utf-8", body.len() as u64, "").map_err(|_| None)?;
    stream.write_all(&body).map_err(|_| None)
}

/// The phone page, with a fresh nonce for its one script and one style block.
fn page(stream: &mut TcpStream) -> Outcome {
    let nonce = random_hex(12).map_err(|_| Some(Refusal(500, "Server error")))?;
    let body = PAGE.replace("{{NONCE}}", &nonce);
    let policy = format!(
        "Content-Security-Policy: default-src 'none'; script-src 'nonce-{nonce}'; style-src 'nonce-{nonce}'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n"
    );
    write_head(stream, 200, "text/html; charset=utf-8", body.len() as u64, &policy).map_err(|_| None)?;
    stream.write_all(body.as_bytes()).map_err(|_| None)
}

#[derive(Serialize)]
struct Listed {
    name: String,
    dir: bool,
    size: u64,
    /// Milliseconds since 1970.
    modified: Option<u64>,
}

#[derive(Serialize)]
struct Listing {
    /// The folder, relative to the shared one, parts separated by `/`. "" is the shared folder.
    path: String,
    /// The shared folder's own name, for the page's title.
    folder: String,
    uploads: bool,
    #[serde(rename = "maxUpload")]
    max_upload: u64,
    entries: Vec<Listed>,
    /// Items left out because the folder holds more than the page shows.
    more: usize,
}

fn list(inner: &Inner, stream: &mut TcpStream, request: &Request) -> Outcome {
    let rel = request.query.get("path").map(String::as_str).unwrap_or("");
    let dir = inner.resolve(rel).filter(|p| p.is_dir()).ok_or(Some(Refusal(404, "Not found")))?;
    let mut entries: Vec<Listed> = Vec::new();
    for item in fs::read_dir(&dir).map_err(|_| Some(Refusal(404, "Not found")))?.flatten() {
        // Links are left out: where they lead may lie outside the folder.
        let Ok(meta) = item.metadata() else { continue };
        if meta.file_type().is_symlink() || hidden(&item.path(), &meta) {
            continue;
        }
        let name = item.file_name().to_string_lossy().into_owned();
        if !part_ok(&name) {
            continue; // a name the page couldn't ask for again
        }
        let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64);
        entries.push(Listed { name, dir: meta.is_dir(), size: if meta.is_dir() { 0 } else { meta.len() }, modified });
    }
    entries.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    let more = entries.len().saturating_sub(MAX_LISTED);
    entries.truncate(MAX_LISTED);
    let path = rel.split('/').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("/");
    let folder = inner.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    json(stream, &Listing { path, folder, uploads: inner.uploads, max_upload: inner.max_upload, entries, more })
}

fn download(inner: &Inner, stream: &mut TcpStream, request: &Request) -> Outcome {
    let rel = request.query.get("path").map(String::as_str).unwrap_or("");
    let path = inner.resolve(rel).filter(|p| p.is_file()).ok_or(Some(Refusal(404, "Not found")))?;
    let mut file = File::open(&path).map_err(|_| Some(Refusal(404, "Not found")))?;
    let length = file.metadata().map_err(|_| Some(Refusal(404, "Not found")))?.len();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let plain: String = name.chars().map(|c| if c.is_ascii() && !c.is_ascii_control() && c != '"' && c != '\\' { c } else { '_' }).collect();
    // Always a download, never shown as a page of this address.
    let disposition = format!("Content-Disposition: attachment; filename=\"{plain}\"; filename*=UTF-8''{}\r\n", percent_encode(&name));
    write_head(stream, 200, "application/octet-stream", length, &disposition).map_err(|_| None)?;
    io::copy(&mut (&mut file).take(length), stream).map_err(|_| None)?;
    inner.sent.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

#[derive(Serialize)]
struct Uploaded {
    /// The name the file got: the one asked for, or "name (2).ext" when that was taken.
    name: String,
}

/// Opens a new file for `name` in `dir`: the name itself or the first free "name (n).ext".
/// Never an existing file.
fn create_free(dir: &Path, name: &str) -> io::Result<(File, PathBuf)> {
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    };
    for n in 1..=MAX_SUFFIX {
        let candidate = if n == 1 { dir.join(name) } else { dir.join(format!("{stem} ({n}){ext}")) };
        match OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(file) => return Ok((file, candidate)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "no free name"))
}

fn upload(inner: &Inner, stream: &mut TcpStream, request: Request) -> Outcome {
    if !inner.uploads {
        return Err(Some(Refusal(403, "This folder is shared read-only")));
    }
    let name = request.query.get("name").and_then(|n| clean_upload_name(n)).ok_or(Some(Refusal(400, "That file name can't be used")))?;
    let rel = request.query.get("path").map(String::as_str).unwrap_or("");
    let dir = inner.resolve(rel).filter(|p| p.is_dir()).ok_or(Some(Refusal(404, "Not found")))?;
    let length: u64 = request.headers.get("content-length").ok_or(Some(Refusal(411, "The upload's size is missing")))?.parse().map_err(|_| Some(Refusal(400, "Bad request")))?;
    if length > inner.max_upload {
        return Err(Some(Refusal(413, "The file is larger than this share allows")));
    }
    if request.body.len() as u64 > length {
        return Err(Some(Refusal(400, "Bad request")));
    }
    let (mut file, path) = create_free(&dir, name).map_err(|_| Some(Refusal(500, "The file can't be written")))?;
    let written = (|| -> io::Result<()> {
        file.write_all(&request.body)?;
        let rest = length - request.body.len() as u64;
        let copied = io::copy(&mut (&mut *stream).take(rest), &mut file)?;
        if copied != rest {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "upload ended early"));
        }
        file.flush()
    })();
    drop(file);
    if written.is_err() {
        // No half file is left behind.
        let _ = fs::remove_file(&path);
        return Err(Some(Refusal(400, "The upload did not arrive whole")));
    }
    inner.received.fetch_add(1, Ordering::Relaxed);
    if let Some(hook) = &inner.on_upload {
        // As the user wrote the folder, so the journal and the window show a usual path.
        match path.strip_prefix(&inner.root) {
            Ok(rel) => hook(&inner.shown.join(rel)),
            Err(_) => hook(&path),
        }
    }
    json(stream, &Uploaded { name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() })
}

// ---------- QR code ----------

/// A QR code's squares: `rows[y]` is a line of '1' (dark) and '0', `size` squares wide.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct QrModules {
    pub size: usize,
    pub rows: Vec<String>,
}

/// The QR code for `text` (error correction level M). No quiet zone: the drawing adds it.
pub fn qr_modules(text: &str) -> Result<QrModules, String> {
    let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M).map_err(|e| e.to_string())?;
    let size = code.width();
    let colors = code.to_colors();
    let rows = colors.chunks(size).map(|row| row.iter().map(|c| if *c == qrcode::Color::Dark { '1' } else { '0' }).collect()).collect();
    Ok(QrModules { size, rows })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("catamaran-share-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("shared/sub")).unwrap();
        fs::write(dir.join("shared/hello.txt"), "hello phone").unwrap();
        fs::write(dir.join("shared/sub/inner.txt"), "inner").unwrap();
        fs::write(dir.join("secret.txt"), "outside the share").unwrap();
        dir
    }

    fn options(dir: &Path, uploads: bool) -> ShareOptions {
        ShareOptions { folder: dir.join("shared"), bind: LOOPBACK, port: 0, uploads, max_upload: 1024, idle: None }
    }

    fn start(dir: &Path, uploads: bool) -> Share {
        Share::start(options(dir, uploads), None).unwrap()
    }

    struct Answer {
        status: u16,
        head: String,
        body: Vec<u8>,
    }

    impl Answer {
        fn text(&self) -> String {
            String::from_utf8_lossy(&self.body).into_owned()
        }
    }

    /// Sends raw bytes and reads the whole answer.
    fn raw(share: &Share, request: &[u8]) -> Answer {
        let mut stream = TcpStream::connect(share.addr()).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        stream.write_all(request).unwrap();
        let mut all = Vec::new();
        let _ = stream.read_to_end(&mut all);
        let cut = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or_else(|| panic!("no answer: {:?}", String::from_utf8_lossy(&all)));
        let head = String::from_utf8_lossy(&all[..cut]).into_owned();
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        Answer { status, head, body: all[cut + 4..].to_vec() }
    }

    fn get(share: &Share, target: &str) -> Answer {
        raw(share, format!("GET {target} HTTP/1.1\r\nHost: {}\r\n\r\n", share.addr()).as_bytes())
    }

    /// GET of a route under the token.
    fn ask(share: &Share, route: &str) -> Answer {
        get(share, &format!("/{}{route}", share.token()))
    }

    fn post(share: &Share, route: &str, body: &[u8]) -> Answer {
        let mut request = format!("POST /{}{route} HTTP/1.1\r\nHost: {}\r\nContent-Length: {}\r\n\r\n", share.token(), share.addr(), body.len()).into_bytes();
        request.extend_from_slice(body);
        raw(share, &request)
    }

    #[test]
    fn the_token_is_long_random_and_new_each_time() {
        let dir = scratch("token");
        let (a, b) = (start(&dir, false), start(&dir, false));
        assert_eq!(a.token().len(), 32);
        assert!(a.token().chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a.token(), b.token());
        assert_eq!(a.url(), format!("http://{}/{}/", a.addr(), a.token()));
    }

    #[test]
    fn nothing_is_told_without_the_token() {
        let dir = scratch("notoken");
        let share = start(&dir, true);
        for target in ["/", "/list", "/file?path=hello.txt", "/0000/list", &format!("/{}x/list", share.token()), &format!("/x{}/list", share.token()), &format!("/{}/list", &share.token()[..31])] {
            let answer = get(&share, target);
            assert_eq!(answer.status, 404, "{target}");
            assert_eq!(answer.text(), "Not found", "{target}");
        }
        // An upload without the token writes nothing.
        let answer = raw(&share, format!("POST /upload?name=x.txt HTTP/1.1\r\nHost: {}\r\nContent-Length: 2\r\n\r\nhi", share.addr()).as_bytes());
        assert_eq!(answer.status, 404);
        assert!(!dir.join("shared/x.txt").exists());
        assert_eq!(share.devices(), 0, "a request without the token is no connected device");
    }

    #[test]
    fn the_host_header_must_be_the_shares_own_address() {
        let dir = scratch("host");
        let share = start(&dir, false);
        for host in ["evil.example", "localhost", &format!("evil.example:{}", share.addr().port())] {
            let answer = raw(&share, format!("GET /{}/list HTTP/1.1\r\nHost: {host}\r\n\r\n", share.token()).as_bytes());
            assert_eq!(answer.status, 400, "{host}");
        }
        let answer = raw(&share, format!("GET /{}/list HTTP/1.1\r\n\r\n", share.token()).as_bytes());
        assert_eq!(answer.status, 400, "no Host at all");
    }

    #[test]
    fn only_get_and_post_and_only_the_known_routes() {
        let dir = scratch("methods");
        let share = start(&dir, true);
        for method in ["PUT", "DELETE", "PATCH", "OPTIONS", "HEAD", "MOVE"] {
            let answer = raw(&share, format!("{method} /{}/file?path=hello.txt HTTP/1.1\r\nHost: {}\r\n\r\n", share.token(), share.addr()).as_bytes());
            assert_eq!(answer.status, 405, "{method}");
        }
        assert!(dir.join("shared/hello.txt").exists());
        assert_eq!(ask(&share, "/delete?path=hello.txt").status, 404);
        assert_eq!(ask(&share, "/upload?name=a.txt").status, 405, "upload is POST only");
        assert_eq!(post(&share, "/list", b"").status, 405);
        assert_eq!(raw(&share, b"garbage\r\n\r\n").status, 400);
        assert_eq!(raw(&share, format!("GET /{}/list SPDY/3\r\nHost: {}\r\n\r\n", share.token(), share.addr()).as_bytes()).status, 400);
    }

    #[test]
    fn a_folder_is_listed_folders_first() {
        let dir = scratch("list");
        fs::write(dir.join("shared/Alpha.txt"), "1234").unwrap();
        let share = start(&dir, false);
        let answer = ask(&share, "/list");
        assert_eq!(answer.status, 200);
        let v: serde_json::Value = serde_json::from_slice(&answer.body).unwrap();
        assert_eq!(v["path"], "");
        assert_eq!(v["folder"], "shared");
        assert_eq!(v["uploads"], false);
        let names: Vec<&str> = v["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["sub", "Alpha.txt", "hello.txt"]);
        assert_eq!(v["entries"][0]["dir"], true);
        assert_eq!(v["entries"][1]["size"], 4);
        assert!(v["entries"][1]["modified"].as_u64().unwrap() > 1_600_000_000_000);
        let sub: serde_json::Value = serde_json::from_slice(&ask(&share, "/list?path=sub").body).unwrap();
        assert_eq!(sub["path"], "sub");
        assert_eq!(sub["entries"][0]["name"], "inner.txt");
        assert_eq!(ask(&share, "/list?path=hello.txt").status, 404, "a file is no folder");
        assert_eq!(ask(&share, "/list?path=nothing").status, 404);
    }

    #[test]
    fn a_file_is_sent_as_a_download() {
        let dir = scratch("download");
        fs::write(dir.join("shared/Ünï q.html"), "<script>alert(1)</script>").unwrap();
        let share = start(&dir, false);
        let answer = ask(&share, "/file?path=sub/inner.txt");
        assert_eq!(answer.status, 200);
        assert_eq!(answer.text(), "inner");
        assert!(answer.head.contains("Content-Disposition: attachment; filename=\"inner.txt\""), "{}", answer.head);
        assert!(answer.head.contains("Content-Type: application/octet-stream"));
        assert!(answer.head.contains("X-Content-Type-Options: nosniff"));
        assert!(answer.head.contains("Cache-Control: no-store"));
        assert!(answer.head.contains("Referrer-Policy: no-referrer"));
        assert_eq!(share.counts(), (1, 0));
        // A page in the folder is a download too, never a page of the share's address.
        let answer = ask(&share, "/file?path=%C3%9Cn%C3%AF%20q.html");
        assert_eq!(answer.status, 200);
        assert!(answer.head.contains("Content-Type: application/octet-stream"));
        assert!(answer.head.contains("filename=\"_n_ q.html\"; filename*=UTF-8''%C3%9Cn%C3%AF%20q.html"), "{}", answer.head);
        assert_eq!(ask(&share, "/file?path=sub").status, 404, "a folder is no file");
    }

    #[test]
    fn nothing_outside_the_folder_is_reached() {
        let dir = scratch("escape");
        let share = start(&dir, true);
        let outside = dir.join("secret.txt");
        let absolute = percent_encode(&outside.display().to_string());
        for path in [
            "../secret.txt",
            "..%2Fsecret.txt",
            "%2e%2e/secret.txt",
            "%2e%2e%2fsecret.txt",
            "sub/../../secret.txt",
            "sub/..%5C..%5Csecret.txt",
            "..%5Csecret.txt",
            "sub%5Cinner.txt",
            "./hello.txt",
            "hello.txt%00.png",
            "hello.txt::$DATA",
            "hello.txt.",
            "hello.txt%20",
            "/etc/passwd",
            "C:/Windows/win.ini",
            "C:%5CWindows%5Cwin.ini",
            absolute.as_str(),
            "%ff%fe",
            "%zz",
        ] {
            let status = ask(&share, &format!("/file?path={path}")).status;
            assert!(status == 404 || status == 400, "file {path}: {status}");
            let status = ask(&share, &format!("/list?path={path}")).status;
            assert!(status == 404 || status == 400, "list {path}: {status}");
            let status = post(&share, &format!("/upload?path={path}&name=x.txt"), b"x").status;
            assert!(status == 404 || status == 400, "upload into {path}: {status}");
        }
        assert_eq!(fs::read_to_string(&outside).unwrap(), "outside the share");
        assert!(!dir.join("x.txt").exists());
    }

    /// A folder link inside the share that leads out of it (a junction needs no rights on Windows).
    fn link_out(dir: &Path) -> bool {
        let (link, target) = (dir.join("shared").join("way-out"), dir.to_path_buf());
        #[cfg(windows)]
        {
            std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(&target).output().is_ok_and(|o| o.status.success())
        }
        #[cfg(not(windows))]
        {
            std::os::unix::fs::symlink(&target, &link).is_ok()
        }
    }

    #[test]
    fn a_link_that_leads_out_of_the_folder_is_refused() {
        let dir = scratch("link");
        if !link_out(&dir) {
            // A junction needs no special rights on Windows: there it must work.
            assert!(!cfg!(windows), "the junction could not be made");
            eprintln!("no link could be made here: skipped");
            return;
        }
        let share = start(&dir, true);
        assert_eq!(ask(&share, "/file?path=way-out/secret.txt").status, 404);
        assert_eq!(ask(&share, "/list?path=way-out").status, 404);
        assert_eq!(post(&share, "/upload?path=way-out&name=x.txt", b"x").status, 404);
        assert!(!dir.join("x.txt").exists());
        let v: serde_json::Value = serde_json::from_slice(&ask(&share, "/list").body).unwrap();
        assert!(v["entries"].as_array().unwrap().iter().all(|e| e["name"] != "way-out"), "links are not listed");
        let _ = fs::remove_dir(dir.join("shared").join("way-out"));
    }

    #[test]
    fn hidden_files_are_neither_listed_nor_sent() {
        let dir = scratch("hidden");
        #[cfg(windows)]
        let name = {
            fs::write(dir.join("shared/private.txt"), "hidden").unwrap();
            fs::create_dir(dir.join("shared/vault")).unwrap();
            fs::write(dir.join("shared/vault/in.txt"), "in a hidden folder").unwrap();
            for item in ["shared/private.txt", "shared/vault"] {
                assert!(std::process::Command::new("attrib").arg("+h").arg(dir.join(item)).status().unwrap().success());
            }
            "private.txt"
        };
        #[cfg(not(windows))]
        let name = {
            fs::write(dir.join("shared/.private"), "hidden").unwrap();
            fs::create_dir(dir.join("shared/.vault")).unwrap();
            fs::write(dir.join("shared/.vault/in.txt"), "in a hidden folder").unwrap();
            ".private"
        };
        let vault = if cfg!(windows) { "vault" } else { ".vault" };
        let share = start(&dir, true);
        let v: serde_json::Value = serde_json::from_slice(&ask(&share, "/list").body).unwrap();
        let names: Vec<&str> = v["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["sub", "hello.txt"]);
        assert_eq!(ask(&share, &format!("/file?path={name}")).status, 404);
        assert_eq!(ask(&share, &format!("/file?path={vault}/in.txt")).status, 404);
        assert_eq!(ask(&share, &format!("/list?path={vault}")).status, 404);
        assert_eq!(post(&share, &format!("/upload?path={vault}&name=x.txt"), b"x").status, 404);
    }

    #[test]
    fn read_only_refuses_every_upload() {
        let dir = scratch("readonly");
        let share = start(&dir, false);
        let answer = post(&share, "/upload?name=new.txt", b"data");
        assert_eq!(answer.status, 403);
        assert!(!dir.join("shared/new.txt").exists());
        let v: serde_json::Value = serde_json::from_slice(&ask(&share, "/list").body).unwrap();
        assert_eq!(v["uploads"], false);
    }

    #[test]
    fn an_upload_lands_in_the_folder_and_never_over_a_file() {
        let dir = scratch("upload");
        let seen: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
        let sink = seen.clone();
        let hook: UploadHook = Arc::new(move |path| sink.lock().unwrap().push(path.to_path_buf()));
        let share = Share::start(options(&dir, true), Some(hook)).unwrap();
        let answer = post(&share, "/upload?name=photo.jpg", b"first");
        assert_eq!(answer.status, 200, "{}", answer.text());
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&answer.body).unwrap()["name"], "photo.jpg");
        // The same name again: a new name, the first file untouched.
        let answer = post(&share, "/upload?name=photo.jpg", b"second");
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&answer.body).unwrap()["name"], "photo (2).jpg");
        let answer = post(&share, "/upload?name=hello.txt", b"not over the shared file");
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&answer.body).unwrap()["name"], "hello (2).txt");
        assert_eq!(fs::read_to_string(dir.join("shared/photo.jpg")).unwrap(), "first");
        assert_eq!(fs::read_to_string(dir.join("shared/photo (2).jpg")).unwrap(), "second");
        assert_eq!(fs::read_to_string(dir.join("shared/hello.txt")).unwrap(), "hello phone");
        // Into a subfolder, with a name that needs escaping; an empty file is fine.
        let answer = post(&share, "/upload?path=sub&name=Caf%C3%A9%20men%C3%BC.txt", b"");
        assert_eq!(answer.status, 200);
        assert_eq!(fs::read(dir.join("shared/sub/Café menü.txt")).unwrap(), b"");
        assert_eq!(share.counts(), (0, 4));
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 4);
        assert_eq!(seen[1], dir.join("shared").join("photo (2).jpg"), "reported as the folder was given, not in its resolved form");
        assert_eq!(seen[3], dir.join("shared").join("sub").join("Café menü.txt"));
    }

    #[test]
    fn upload_names_are_checked() {
        for name in ["photo.jpg", "IMG_0001 (2).HEIC", "notes", ".profile", "Café menü.txt", "a.tar.gz", "console.txt", "com.txt", "COM10.txt"] {
            assert_eq!(clean_upload_name(name), Some(name), "{name}");
        }
        let long = "a".repeat(201);
        for name in [
            "", ".", "..", "a/b.txt", "a\\b.txt", "../up.txt", "C:evil.txt", "file.txt:stream", "x?.txt", "x*.txt", "x<y.txt", "x|y.txt", "\"q\".txt", "tab\there.txt",
            "line\nbreak.txt", "nul\0.txt", "trailing.", "trailing ", " leading.txt", "CON", "con.txt", "NUL.tar.gz", "prn", "AUX.jpg", "COM1", "com9.txt", "LPT1.txt", long.as_str(),
        ] {
            assert_eq!(clean_upload_name(name), None, "{name:?}");
        }
        let dir = scratch("names");
        let share = start(&dir, true);
        for name in ["..%2Fup.txt", "a%2Fb.txt", "a%5Cb.txt", "C%3Aevil.txt", "con.txt", "x%3F.txt", "trailing.", ""] {
            assert_eq!(post(&share, &format!("/upload?name={name}"), b"x").status, 400, "{name}");
        }
        assert_eq!(post(&share, "/upload", b"x").status, 400, "no name at all");
        assert!(!dir.join("up.txt").exists());
        assert_eq!(fs::read_dir(dir.join("shared")).unwrap().count(), 2, "nothing was written");
    }

    #[test]
    fn an_upload_needs_its_size_and_may_not_be_too_large() {
        let dir = scratch("size");
        let share = start(&dir, true); // at most 1024 bytes
        let answer = raw(&share, format!("POST /{}/upload?name=a.txt HTTP/1.1\r\nHost: {}\r\n\r\nhello", share.token(), share.addr()).as_bytes());
        assert_eq!(answer.status, 411);
        let answer = raw(&share, format!("POST /{}/upload?name=a.txt HTTP/1.1\r\nHost: {}\r\nContent-Length: 1025\r\n\r\n", share.token(), share.addr()).as_bytes());
        assert_eq!(answer.status, 413);
        let answer = raw(&share, format!("POST /{}/upload?name=a.txt HTTP/1.1\r\nHost: {}\r\nContent-Length: lots\r\n\r\n", share.token(), share.addr()).as_bytes());
        assert_eq!(answer.status, 400);
        // More bytes than the size said: refused, nothing kept.
        let answer = raw(&share, format!("POST /{}/upload?name=a.txt HTTP/1.1\r\nHost: {}\r\nContent-Length: 2\r\n\r\nhello", share.token(), share.addr()).as_bytes());
        assert_eq!(answer.status, 400);
        assert!(!dir.join("shared/a.txt").exists());
        assert_eq!(post(&share, "/upload?name=full.bin", &[7u8; 1024]).status, 200, "exactly the limit is fine");
        assert_eq!(fs::read(dir.join("shared/full.bin")).unwrap().len(), 1024);
    }

    #[test]
    fn a_broken_upload_leaves_no_half_file() {
        let dir = scratch("broken");
        let share = start(&dir, true);
        let mut stream = TcpStream::connect(share.addr()).unwrap();
        stream.write_all(format!("POST /{}/upload?name=half.bin HTTP/1.1\r\nHost: {}\r\nContent-Length: 500\r\n\r\nonly a part", share.token(), share.addr()).as_bytes()).unwrap();
        stream.shutdown(Shutdown::Write).unwrap();
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");
        assert!(!dir.join("shared/half.bin").exists());
        assert_eq!(share.counts(), (0, 0));
    }

    #[test]
    fn a_drive_a_file_and_a_public_address_are_refused() {
        let dir = scratch("start");
        let root = dir.ancestors().last().unwrap().to_path_buf();
        let refused = |options: ShareOptions| Share::start(options, None).err().unwrap();
        assert_eq!(refused(ShareOptions { folder: root, ..options(&dir, false) }), "Share a folder, not a whole drive");
        assert!(refused(ShareOptions { folder: dir.join("secret.txt"), ..options(&dir, false) }).ends_with("is not a folder"));
        assert!(Share::start(ShareOptions { folder: dir.join("nothing"), ..options(&dir, false) }, None).is_err());
        for bind in ["0.0.0.0", "8.8.8.8", "203.0.113.5", "::", "2001:db8::1"] {
            let message = refused(ShareOptions { bind: bind.parse().unwrap(), ..options(&dir, false) });
            assert!(message.ends_with("is not an address of the local network"), "{bind}: {message}");
        }
    }

    #[test]
    fn only_local_addresses_are_served() {
        for ip in ["127.0.0.1", "10.0.0.7", "172.16.0.1", "172.31.255.254", "192.168.1.20", "169.254.3.4", "::1", "fd12:3456::1", "fe80::1", "::ffff:192.168.1.20"] {
            assert!(peer_allowed(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "172.32.0.1", "172.15.0.1", "192.169.0.1", "11.0.0.1", "100.64.0.1", "203.0.113.5", "2001:db8::1", "::ffff:8.8.8.8", "2a00::1"] {
            assert!(!peer_allowed(ip.parse().unwrap()), "{ip}");
        }
        assert!(!bind_allowed("0.0.0.0".parse().unwrap()));
        assert!(!bind_allowed("::".parse().unwrap()));
        assert!(bind_allowed("192.168.1.20".parse().unwrap()));
        for ip in local_addresses() {
            assert!(bind_allowed(ip) && !ip.is_loopback(), "{ip}");
        }
    }

    #[test]
    fn a_request_head_that_is_too_long_is_refused() {
        let dir = scratch("head");
        let share = start(&dir, false);
        let request = format!("GET /{}/list HTTP/1.1\r\nHost: {}\r\nX-Filler: {}\r\n\r\n", share.token(), share.addr(), "a".repeat(MAX_HEAD + 100));
        // The server may answer and close before all of it is sent.
        let mut stream = TcpStream::connect(share.addr()).unwrap();
        let _ = stream.write_all(request.as_bytes());
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        assert!(answer.starts_with("HTTP/1.1 431"), "{answer}");
    }

    #[test]
    fn more_connections_than_allowed_are_turned_away() {
        let dir = scratch("busy");
        let share = start(&dir, false);
        // Sixteen connections that say nothing hold every place.
        let idle: Vec<TcpStream> = (0..MAX_CONNECTIONS).map(|_| TcpStream::connect(share.addr()).unwrap()).collect();
        let answer = ask(&share, "/list");
        assert_eq!(answer.status, 503);
        drop(idle);
        // Once they are gone, requests are served again.
        let served = (0..100).any(|_| {
            thread::sleep(Duration::from_millis(50));
            ask(&share, "/list").status == 200
        });
        assert!(served);
    }

    #[test]
    fn the_page_is_one_file_with_a_fresh_nonce() {
        let dir = scratch("page");
        let share = start(&dir, true);
        let (a, b) = (ask(&share, "/"), ask(&share, ""));
        assert_eq!((a.status, b.status), (200, 200));
        assert!(a.head.contains("Content-Type: text/html; charset=utf-8"));
        let nonce = |answer: &Answer| answer.head.split("script-src 'nonce-").nth(1).unwrap().split('\'').next().unwrap().to_string();
        assert_ne!(nonce(&a), nonce(&b));
        let page = a.text();
        assert!(page.contains(&format!("<script nonce=\"{}\">", nonce(&a))));
        assert!(page.contains(&format!("<style nonce=\"{}\">", nonce(&a))));
        assert!(!page.contains("{{NONCE}}"));
        assert!(a.head.contains("default-src 'none'") && a.head.contains("frame-ancestors 'none'"));
        // Nothing is loaded from anywhere else, and no markup is built from names.
        for needle in ["http://", "https://", "innerHTML", "document.write", "eval("] {
            assert!(!PAGE.contains(needle), "{needle}");
        }
        assert!(!page.contains(share.token()), "the token is only in the address");
    }

    #[test]
    fn devices_are_counted_and_stop_ends_it() {
        let dir = scratch("devices");
        let mut share = start(&dir, false);
        assert_eq!(share.devices(), 0);
        assert_eq!(ask(&share, "/ping").text(), "ok");
        assert_eq!(ask(&share, "/list").status, 200);
        assert_eq!(share.devices(), 1, "one address, however many requests");
        assert!(share.running());
        let addr = share.addr();
        share.stop();
        assert!(!share.running());
        assert!(TcpStream::connect_timeout(&addr, Duration::from_millis(500)).is_err(), "nothing listens after stop");
    }

    #[test]
    fn it_stops_by_itself_after_the_idle_time() {
        let dir = scratch("idle");
        let share = Share::start(ShareOptions { idle: Some(Duration::from_millis(300)), ..options(&dir, false) }, None).unwrap();
        assert_eq!(ask(&share, "/ping").status, 200);
        assert!(share.running());
        let stopped = (0..100).any(|_| {
            thread::sleep(Duration::from_millis(50));
            !share.running()
        });
        assert!(stopped);
    }

    #[test]
    fn a_qr_code_has_its_three_corner_squares() {
        let code = qr_modules("http://192.168.1.20:49152/0123456789abcdef0123456789abcdef/").unwrap();
        assert_eq!(code.rows.len(), code.size);
        assert!(code.rows.iter().all(|row| row.len() == code.size && row.chars().all(|c| c == '0' || c == '1')));
        assert_eq!((code.size - 17) % 4, 0, "a QR code is 21, 25, 29… squares wide");
        let finder = ["1111111", "1000001", "1011101", "1011101", "1011101", "1000001", "1111111"];
        for (y, line) in finder.iter().enumerate() {
            assert_eq!(&code.rows[y][..7], *line, "top left");
            assert_eq!(&code.rows[y][code.size - 7..], *line, "top right");
            assert_eq!(&code.rows[code.size - 7 + y][..7], *line, "bottom left");
        }
        assert_eq!(qr_modules("same text").unwrap(), qr_modules("same text").unwrap());
        assert!(qr_modules(&"x".repeat(5000)).is_err(), "too long for a QR code");
    }
}
