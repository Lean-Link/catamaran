//! Net > FTP: a small FTP client (RFC 959, 2389, 2428, 3659; TLS as in RFC 4217), and SFTP beside
//! it (`sftp`). `Client` is one connection of either kind, `Session` one that reconnects; copying
//! whole folders is in `ops` and is the same for both.
//!
//! The password is only in memory here, and never in a message or the log.

pub mod list;
pub mod ops;
mod s3;
mod sftp;
mod stream;

use crate::file_ops::{ErrorKind, OpError};
use list::Item;
use serde::Deserialize;
use std::fmt::Write as _;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use stream::{Stream, Tls, TlsError};

/// What is spoken with the server.
#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    #[default]
    Ftp,
    /// Files over SSH.
    Sftp,
    /// An object store that speaks Amazon's S3 protocol.
    S3,
}

/// Where to connect and how, from the connection's settings and Options > FTP.
#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct Server {
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    /// Empty: anonymous with FTP, this computer's user name with SFTP. With S3: the access key.
    pub user: String,
    /// With SFTP and a key file: the key's passphrase. With S3: the secret key.
    pub password: String,
    /// S3: the region that requests are signed for. Empty: the one in the address, or
    /// "us-east-1".
    pub region: String,
    /// SFTP: a private key to log in with. Empty: the user's own keys in `~/.ssh`.
    pub key_file: String,
    /// Encrypts commands and data (explicit TLS, "AUTH TLS"). With S3: HTTPS, not HTTP.
    pub tls: bool,
    /// SHA-256 fingerprint of a certificate accepted although the system doesn't trust it; with
    /// SFTP, of the server's key (`SHA256:…`, as `ssh` shows it).
    pub trusted: Option<String>,
    pub passive: bool,
    /// Ports to listen on without passive mode, and the address to tell the server.
    pub port_from: u16,
    pub port_to: u16,
    pub external: String,
    /// MODE Z, if the server can.
    pub compress: bool,
    /// Also lists names that begin with a dot.
    pub hidden: bool,
    /// Extensions copied as text (line ends converted); `*` for all.
    pub text: Vec<String>,
    /// Attempts for a lost connection, and the seconds between them.
    pub retries: u32,
    pub delay: u64,
    /// Seconds without data after which a transfer reconnects and goes on.
    pub stall: u64,
    /// A file that gets the conversation with the server.
    pub log: Option<String>,
}

impl Default for Server {
    fn default() -> Self {
        Self {
            protocol: Protocol::Ftp,
            host: String::new(),
            port: 21,
            user: String::new(),
            password: String::new(),
            region: String::new(),
            key_file: String::new(),
            tls: false,
            trusted: None,
            passive: true,
            port_from: 10_000,
            port_to: 11_000,
            external: String::new(),
            compress: false,
            hidden: false,
            text: Vec::new(),
            retries: 10,
            delay: 5,
            stall: 30,
            log: None,
        }
    }
}

impl Server {
    /// Whether `name` is copied as text. Only FTP has a text mode: elsewhere every file goes as
    /// it is.
    fn is_text(&self, name: &str) -> bool {
        if self.protocol != Protocol::Ftp {
            return false;
        }
        let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
        self.text.iter().any(|t| t == "*" || t.eq_ignore_ascii_case(ext))
    }
}

#[derive(Debug)]
pub enum Fail {
    /// The connection is gone or silent: worth another try.
    Lost(String),
    /// The server's refusal: FTP's reply code, or one of SFTP's two below.
    Refused { code: u16, text: String },
    Login(String),
    Certificate { fingerprint: String, reason: String },
    /// Something here, such as a full disk.
    Local(OpError),
    Cancelled,
}

type Done<T> = Result<T, Fail>;

/// `Fail::Refused` codes of SFTP, whose refusals have no FTP reply code: "no such file", and
/// every other one.
const NO_SUCH_FILE: u16 = 2;
const REFUSED: u16 = 4;

impl From<io::Error> for Fail {
    fn from(e: io::Error) -> Self {
        Self::Lost(match e.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => "the server doesn't answer".into(),
            io::ErrorKind::UnexpectedEof => "the server closed the connection".into(),
            _ => crate::file_ops::describe(&e),
        })
    }
}

impl From<Fail> for OpError {
    fn from(f: Fail) -> Self {
        match f {
            Fail::Lost(m) => Self::new(ErrorKind::Other, format!("The server: {m}")),
            Fail::Refused { code: NO_SUCH_FILE, text } => Self::new(ErrorKind::NotFound, format!("The server refused: {text}")),
            Fail::Refused { code: REFUSED, text } => Self::new(ErrorKind::Other, format!("The server refused: {text}")),
            Fail::Refused { code, text } => Self::new(if code == 550 { ErrorKind::NotFound } else { ErrorKind::Other }, format!("The server refused: {code} {text}")),
            Fail::Login(text) => Self::new(ErrorKind::Password, format!("The server refused the login: {text}")),
            Fail::Certificate { fingerprint, reason } => Self::new(ErrorKind::Certificate, format!("{fingerprint}\n{reason}")),
            Fail::Local(e) => e,
            Fail::Cancelled => Self::new(ErrorKind::Other, "Cancelled"),
        }
    }
}

struct Reply {
    code: u16,
    text: String,
}

/// For the tests on Windows: FTP's encryption with the TLS library that the other systems use,
/// instead of Windows' own.
#[doc(hidden)]
pub static PORTABLE_TLS: AtomicBool = AtomicBool::new(false);

/// How long a reply may take.
const PATIENCE: Duration = Duration::from_secs(30);
/// Reads of data wake up this often to look for Cancel.
const PULSE: Duration = Duration::from_millis(300);
const MAX_REPLY: usize = 1 << 20;
const MAX_LISTING: usize = 256 << 20;

/// A connection of any kind, with the calls they share.
pub enum Client {
    Ftp(Box<FtpClient>),
    Sftp(Box<sftp::SftpClient>),
    S3(Box<s3::S3Client>),
}

/// The same call on whichever client it is.
macro_rules! either {
    ($self:ident, $c:ident => $call:expr) => {
        match $self {
            Client::Ftp($c) => $call,
            Client::Sftp($c) => $call,
            Client::S3($c) => $call,
        }
    };
}

impl Client {
    /// Connects and logs in.
    pub fn connect(server: &Server) -> Done<Self> {
        Ok(match server.protocol {
            Protocol::Ftp => Self::Ftp(Box::new(FtpClient::connect(server)?)),
            Protocol::Sftp => Self::Sftp(Box::new(sftp::SftpClient::connect(server)?)),
            Protocol::S3 => Self::S3(Box::new(s3::S3Client::connect(server)?)),
        })
    }

    /// Whether an upload that broke off can go on after what the server has. An S3 store has
    /// nothing of a file until it has all of it.
    pub fn appends(&self) -> bool {
        !matches!(self, Self::S3(_))
    }

    /// False after the connection broke.
    pub fn connected(&self) -> bool {
        match self {
            Self::Ftp(c) => c.ctl.is_some(),
            Self::Sftp(c) => c.connected(),
            // Every call is a request of its own: nothing to lose between them.
            Self::S3(_) => true,
        }
    }

    fn set_hidden(&mut self, show: bool) {
        match self {
            Self::Ftp(c) => c.server.hidden = show,
            Self::Sftp(c) => c.set_hidden(show),
            Self::S3(c) => c.set_hidden(show),
        }
    }

    /// The folder the server puts us in.
    pub fn home(&mut self) -> Done<String> {
        either!(self, c => c.home())
    }

    /// The items of `dir`.
    pub fn list(&mut self, dir: &str, cancel: &AtomicBool) -> Done<Vec<Item>> {
        either!(self, c => c.list(dir, cancel))
    }

    /// Gives the file's bytes from `offset` on to `take`; `text`: with FTP's text mode.
    pub fn fetch(&mut self, path: &str, offset: u64, text: bool, cancel: &AtomicBool, take: &mut dyn FnMut(&[u8]) -> Done<()>) -> Done<()> {
        match self {
            Self::Ftp(c) => {
                c.mode(text)?;
                c.receive(&format!("RETR {path}"), offset, cancel, take)
            }
            Self::Sftp(c) => c.fetch(path, offset, cancel, take),
            Self::S3(c) => c.fetch(path, offset, cancel, take),
        }
    }

    /// Writes what `give` puts into the buffer (0: the end) to the file, from `offset` on.
    pub fn send(&mut self, path: &str, offset: u64, text: bool, cancel: &AtomicBool, give: &mut dyn FnMut(&mut [u8]) -> Done<usize>) -> Done<()> {
        match self {
            Self::Ftp(c) => {
                c.mode(text)?;
                c.store(&format!("STOR {path}"), offset, cancel, give)
            }
            Self::Sftp(c) => c.send(path, offset, cancel, give),
            Self::S3(c) => c.send(path, offset, cancel, give),
        }
    }

    pub fn make_folder(&mut self, path: &str) -> Done<()> {
        either!(self, c => c.make_folder(path))
    }

    pub fn delete_file(&mut self, path: &str) -> Done<()> {
        either!(self, c => c.delete_file(path))
    }

    pub fn delete_folder(&mut self, path: &str) -> Done<()> {
        either!(self, c => c.delete_folder(path))
    }

    pub fn rename(&mut self, from: &str, to: &str) -> Done<()> {
        either!(self, c => c.rename(from, to))
    }

    pub fn size(&mut self, path: &str) -> Done<u64> {
        either!(self, c => c.size(path))
    }

    /// Gives an uploaded file its date, if the server can.
    pub fn set_modified(&mut self, path: &str, ms: i64) -> Done<()> {
        either!(self, c => c.set_modified(path, ms))
    }

    pub fn quit(&mut self) {
        either!(self, c => c.quit())
    }
}

/// One FTP control connection.
pub struct FtpClient {
    server: Server,
    /// None after the connection broke.
    ctl: Option<Stream>,
    peer: IpAddr,
    buf: Vec<u8>,
    tls: Option<Tls>,
    features: Vec<String>,
    utf8: bool,
    ascii: Option<bool>,
    compressed: bool,
    no_epsv: bool,
    log: Option<std::fs::File>,
}

impl FtpClient {
    /// Connects and logs in.
    pub fn connect(server: &Server) -> Done<Self> {
        let mut found = (server.host.as_str(), server.port).to_socket_addrs().map_err(|_| {
            Fail::Local(OpError::new(ErrorKind::NotFound, format!("There is no server named {}", server.host)))
        })?;
        let mut last = Fail::Lost(format!("no address for {}", server.host));
        let tcp = loop {
            let Some(addr) = found.next() else { return Err(last) };
            match TcpStream::connect_timeout(&addr, Duration::from_secs(15)) {
                Ok(tcp) => break tcp,
                Err(e) => last = e.into(),
            }
        };
        tcp.set_read_timeout(Some(PATIENCE))?;
        tcp.set_write_timeout(Some(PATIENCE))?;
        let _ = tcp.set_nodelay(true);
        let peer = tcp.peer_addr()?.ip();
        let log = server.log.as_ref().and_then(|p| std::fs::File::options().create(true).append(true).open(p).ok());
        let mut c = Self {
            server: server.clone(),
            ctl: Some(Stream::Plain(tcp)),
            peer,
            buf: Vec::new(),
            tls: None,
            features: Vec::new(),
            utf8: false,
            ascii: None,
            compressed: false,
            no_epsv: false,
            log,
        };
        c.note(&format!("--- {}:{}", server.host, server.port));
        c.greet()?;
        Ok(c)
    }

    fn greet(&mut self) -> Done<()> {
        while self.reply()?.code == 120 {} // "ready in n minutes"
        if self.server.tls {
            if let Err(Fail::Refused { code, text }) = self.ask("AUTH TLS") {
                return Err(Fail::Local(OpError::new(
                    ErrorKind::Other,
                    format!("The server has no encryption (it says: {code} {text}). Without it (\"Encrypt\" off in the connection) the password and files can be read on the way."),
                )));
            }
            if self.ctl.is_none() {
                return Err(gone());
            }
            if !self.buf.is_empty() {
                // Text sent before the encryption began: somebody in between.
                return Err(Fail::Lost("unexpected data before the encryption".into()));
            }
            let tls = Tls::new(&self.server.host, self.server.trusted.clone())?;
            let Some(Stream::Plain(tcp)) = self.ctl.take() else { return Err(gone()) };
            self.ctl = Some(tls.wrap(tcp).map_err(tls_fail)?);
            self.tls = Some(tls);
        }
        let (user, password) = match self.server.user.as_str() {
            "" => ("anonymous".to_string(), "anonymous@".to_string()),
            u => (u.to_string(), self.server.password.clone()),
        };
        let login = |r: Reply| if r.code == 421 { Fail::Lost(r.text) } else { Fail::Login(r.text) };
        let r = self.command(&format!("USER {user}"))?;
        match r.code {
            230 | 232 => {}
            331 => {
                let r = self.command(&format!("PASS {password}"))?;
                if !matches!(r.code, 200..=299) {
                    return Err(login(r));
                }
            }
            332 => return Err(Fail::Login("it asks for an account, which isn't supported".into())),
            _ => return Err(login(r)),
        }
        if self.tls.is_some() {
            self.ask("PBSZ 0")?;
            self.ask("PROT P")?;
        }
        if let Ok(r) = self.ask("FEAT") {
            self.features = r.text.lines().map(|l| l.trim().to_ascii_uppercase()).collect();
        }
        if self.has("UTF8") {
            self.utf8 = true;
            self.command("OPTS UTF8 ON")?;
        }
        if self.server.compress && self.has("MODE Z") {
            self.compressed = self.command("MODE Z")?.code == 200;
        }
        Ok(())
    }

    fn has(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature || f.strip_prefix(feature).is_some_and(|r| r.starts_with(' ')))
    }

    fn note(&mut self, line: &str) {
        if let Some(log) = &mut self.log {
            let _ = writeln!(log, "{line}");
        }
    }

    fn encode(&self, text: &str) -> Vec<u8> {
        if self.utf8 || text.is_ascii() || text.chars().any(|c| c as u32 > 255) {
            return text.as_bytes().to_vec();
        }
        text.chars().map(|c| c as u8).collect()
    }

    fn send(&mut self, cmd: &str) -> Done<()> {
        if cmd.contains(['\r', '\n', '\0']) {
            return Err(Fail::Local(OpError::new(ErrorKind::InvalidName, "A name with a line break can't be sent to the server")));
        }
        let shown = if cmd.starts_with("PASS ") { "PASS ***" } else { cmd };
        self.note(&format!("> {shown}"));
        let mut line = self.encode(cmd);
        line.extend(b"\r\n");
        let sent = self.ctl.as_mut().ok_or_else(gone)?.write_all(&line);
        self.alive(sent)
    }

    /// Lets go of the connection when it failed.
    fn alive<T>(&mut self, result: io::Result<T>) -> Done<T> {
        result.map_err(|e| {
            self.ctl = None;
            e.into()
        })
    }

    fn line(&mut self) -> Done<String> {
        loop {
            if let Some(end) = self.buf.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = self.buf.drain(..=end).collect();
                return Ok(decode(line.trim_ascii_end()));
            }
            let mut chunk = [0; 4096];
            let got = self.ctl.as_mut().ok_or_else(gone)?.read(&mut chunk);
            let n = self.alive(got)?;
            if n == 0 || self.buf.len() > MAX_REPLY {
                self.ctl = None;
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
            }
            self.buf.extend(&chunk[..n]);
        }
    }

    fn reply(&mut self) -> Done<Reply> {
        let first = self.line()?;
        let code = first.get(..3).and_then(|c| c.parse().ok()).filter(|c| (100..600).contains(c));
        let Some(code) = code else {
            self.ctl = None;
            return Err(Fail::Lost("this isn't an FTP server".into()));
        };
        let mut text = first.get(4..).unwrap_or("").to_string();
        if first.as_bytes().get(3) == Some(&b'-') {
            let end = format!("{code} ");
            loop {
                let line = self.line()?;
                let last = line.starts_with(&end) || line == end.trim_end();
                let _ = write!(text, "\n{}", if last { line.get(4..).unwrap_or("") } else { &line });
                if last {
                    break;
                }
                if text.len() > MAX_REPLY {
                    self.ctl = None;
                    return Err(Fail::Lost("the server's answer has no end".into()));
                }
            }
        }
        self.note(&format!("< {code} {text}"));
        if code == 421 {
            self.ctl = None; // "service not available, closing"
        }
        Ok(Reply { code, text })
    }

    fn command(&mut self, cmd: &str) -> Done<Reply> {
        self.send(cmd)?;
        self.reply()
    }

    /// `command` whose refusal is an error.
    fn ask(&mut self, cmd: &str) -> Done<Reply> {
        let r = self.command(cmd)?;
        accept(r)
    }

    /// The folder the server puts us in.
    pub fn home(&mut self) -> Done<String> {
        let r = self.ask("PWD")?;
        let quoted = r.text.split_once('"').and_then(|(_, t)| t.rsplit_once('"')).map(|(t, _)| t.replace("\"\"", "\""));
        Ok(quoted.filter(|p| p.starts_with('/')).unwrap_or_else(|| "/".into()))
    }

    fn mode(&mut self, ascii: bool) -> Done<()> {
        if self.ascii != Some(ascii) {
            self.ask(if ascii { "TYPE A" } else { "TYPE I" })?;
            self.ascii = Some(ascii);
        }
        Ok(())
    }

    /// The items of `dir`.
    pub fn list(&mut self, dir: &str, cancel: &AtomicBool) -> Done<Vec<Item>> {
        self.ask(&format!("CWD {dir}"))?;
        let mlsd = self.has("MLST") || self.has("MLSD");
        self.mode(true)?;
        let cmd = if mlsd { "MLSD" } else if self.server.hidden { "LIST -a" } else { "LIST" };
        let mut raw = Vec::new();
        let mut keep = |bytes: &[u8]| {
            raw.extend(bytes);
            if raw.len() > MAX_LISTING {
                return Err(Fail::Local(OpError::new(ErrorKind::Other, "The server's listing is too long")));
            }
            Ok(())
        };
        match self.receive(cmd, 0, cancel, &mut keep) {
            Err(Fail::Refused { .. }) if cmd == "LIST -a" => self.receive("LIST", 0, cancel, &mut keep)?, // knows no -a
            other => other?,
        }
        let now = crate::archive::times::wall_ms(std::time::SystemTime::now());
        let lines = raw.split(|&b| b == b'\n').map(|l| decode(l.strip_suffix(b"\r").unwrap_or(l)));
        Ok(lines
            .filter_map(|l| if mlsd { list::mlsd_line(&l) } else { list::list_line(&l, now) })
            .filter(|i| self.server.hidden || !i.name.starts_with('.'))
            .collect())
    }

    // ---------- Data connections ----------

    /// Runs `cmd` and gives its data to `take`.
    pub fn receive(&mut self, cmd: &str, offset: u64, cancel: &AtomicBool, take: &mut dyn FnMut(&[u8]) -> Done<()>) -> Done<()> {
        let data = self.open(cmd, offset)?;
        let stall = Duration::from_secs(self.server.stall.max(5));
        let patient = Patient { data, stall, cancel };
        let mut from: Box<dyn Read> = if self.compressed { Box::new(flate2::read::ZlibDecoder::new(patient)) } else { Box::new(patient) };
        let mut buf = vec![0; 1 << 16];
        let result = loop {
            match from.read(&mut buf) {
                Ok(0) => break Ok(()),
                Ok(n) => {
                    if let Err(e) = take(&buf[..n]) {
                        break Err(e);
                    }
                }
                Err(_) if cancel.load(Ordering::Relaxed) => break Err(Fail::Cancelled),
                Err(e) => break Err(e.into()),
            }
        };
        drop(from);
        self.end(result)
    }

    /// Runs `cmd` and sends it what `give` puts into the buffer (0: the end).
    pub fn store(&mut self, cmd: &str, offset: u64, cancel: &AtomicBool, give: &mut dyn FnMut(&mut [u8]) -> Done<usize>) -> Done<()> {
        let data = self.open(cmd, offset)?;
        data.tcp().set_write_timeout(Some(Duration::from_secs(self.server.stall.max(5))))?;
        let compressed = self.compressed;
        let send = move || -> Done<()> {
            let mut buf = vec![0; 1 << 16];
            let mut plain;
            let mut zlib;
            let to: &mut dyn Write = if compressed {
                zlib = Some(flate2::write::ZlibEncoder::new(data, flate2::Compression::default()));
                plain = None;
                zlib.as_mut().unwrap()
            } else {
                zlib = None;
                plain = Some(data);
                plain.as_mut().unwrap()
            };
            loop {
                if cancel.load(Ordering::Relaxed) {
                    return Err(Fail::Cancelled);
                }
                let n = give(&mut buf)?;
                if n == 0 {
                    break;
                }
                to.write_all(&buf[..n])?;
            }
            let mut data = match zlib {
                Some(z) => z.finish()?,
                None => plain.take().unwrap(),
            };
            Ok(data.finish()?)
        };
        let result = send();
        self.end(result)
    }

    /// The server's word on a transfer, after its data connection closed.
    fn end(&mut self, result: Done<()>) -> Done<()> {
        if result.is_err() {
            // Whatever the server still says to this can't be told apart from the next reply.
            self.ctl = None;
            return result;
        }
        let r = self.reply()?;
        accept(r).map(|_| ())
    }

    /// Opens the data connection of `cmd` and sends the command.
    fn open(&mut self, cmd: &str, offset: u64) -> Done<Stream> {
        let ready = if self.server.passive { Ready::Out(self.passive()?) } else { Ready::In(self.active()?) };
        if offset > 0 {
            self.ask(&format!("REST {offset}"))?;
        }
        self.ask(cmd)?;
        let tcp = match ready {
            Ready::Out(tcp) => tcp,
            Ready::In(listener) => {
                let result = accept_one(&listener, self.peer);
                self.alive(result)?
            }
        };
        tcp.set_nonblocking(false)?;
        tcp.set_read_timeout(Some(PATIENCE))?;
        match &self.tls {
            Some(tls) => tls.wrap(tcp).map_err(tls_fail),
            None => Ok(Stream::Plain(tcp)),
        }
    }

    /// The server listens. It is always asked at the address we are connected to: the one it
    /// names is often a private one, or could be somebody else's.
    fn passive(&mut self) -> Done<TcpStream> {
        let mut port = None;
        if !self.no_epsv {
            let r = self.command("EPSV")?;
            if r.code == 229 {
                port = epsv_port(&r.text);
            } else {
                self.no_epsv = true;
            }
        }
        if port.is_none() {
            port = pasv_port(&self.ask("PASV")?.text);
        }
        let port = port.ok_or_else(|| Fail::Lost("the server names no port for the data".into()))?;
        let tcp = TcpStream::connect_timeout(&SocketAddr::new(self.peer, port), Duration::from_secs(15));
        self.alive(tcp)
    }

    /// We listen, on a port of the range from Options.
    fn active(&mut self) -> Done<TcpListener> {
        let own = self.ctl.as_ref().ok_or_else(gone)?.tcp().local_addr()?.ip();
        let (from, to) = (self.server.port_from.max(1024), self.server.port_to.max(self.server.port_from.max(1024)));
        // Begins at another one each time: the last may still be closing.
        let count = u32::from(to - from) + 1;
        let start = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos() / 100) % count;
        let listener = (0..count)
            .find_map(|i| TcpListener::bind((own, from + ((start + i) % count) as u16)).ok())
            .ok_or_else(|| Fail::Local(OpError::new(ErrorKind::InUse, format!("No free port between {from} and {to} (Options > FTP)"))))?;
        let port = listener.local_addr()?.port();
        match own {
            IpAddr::V4(own) => {
                let told: Ipv4Addr = self.server.external.trim().parse().unwrap_or(own);
                let [a, b, c, d] = told.octets();
                self.ask(&format!("PORT {a},{b},{c},{d},{},{}", port >> 8, port & 255))?;
            }
            IpAddr::V6(own) => {
                self.ask(&format!("EPRT |2|{own}|{port}|"))?;
            }
        }
        Ok(listener)
    }

    // ---------- Files ----------

    pub fn make_folder(&mut self, path: &str) -> Done<()> {
        self.ask(&format!("MKD {path}")).map(|_| ())
    }

    pub fn delete_file(&mut self, path: &str) -> Done<()> {
        self.ask(&format!("DELE {path}")).map(|_| ())
    }

    pub fn delete_folder(&mut self, path: &str) -> Done<()> {
        self.ask(&format!("RMD {path}")).map(|_| ())
    }

    pub fn rename(&mut self, from: &str, to: &str) -> Done<()> {
        self.ask(&format!("RNFR {from}"))?;
        self.ask(&format!("RNTO {to}")).map(|_| ())
    }

    pub fn size(&mut self, path: &str) -> Done<u64> {
        self.mode(false)?;
        let r = self.ask(&format!("SIZE {path}"))?;
        r.text.trim().parse().map_err(|_| Fail::Lost("the server gave no size".into()))
    }

    /// Gives an uploaded file its date, if the server can.
    pub fn set_modified(&mut self, path: &str, ms: i64) -> Done<()> {
        if self.has("MFMT") {
            self.command(&format!("MFMT {} {path}", list::to_stamp(ms)))?;
        }
        Ok(())
    }

    pub fn quit(&mut self) {
        if let Some(c) = &self.ctl {
            let _ = c.tcp().set_read_timeout(Some(Duration::from_secs(2)));
            let _ = self.command("QUIT");
        }
        self.ctl = None;
    }
}

enum Ready {
    Out(TcpStream),
    In(TcpListener),
}

/// Reads that wait as long as Options allow without data, and stop for Cancel.
struct Patient<'a> {
    data: Stream,
    stall: Duration,
    cancel: &'a AtomicBool,
}

impl Read for Patient<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.data.tcp().set_read_timeout(Some(PULSE))?;
        let since = Instant::now();
        loop {
            match self.data.read(buf) {
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    if self.cancel.load(Ordering::Relaxed) {
                        return Err(io::Error::other("cancelled"));
                    }
                    if since.elapsed() >= self.stall {
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                }
                other => return other,
            }
        }
    }
}

/// The server's connection to us; nobody else's.
fn accept_one(listener: &TcpListener, peer: IpAddr) -> io::Result<TcpStream> {
    listener.set_nonblocking(true)?;
    let since = Instant::now();
    loop {
        match listener.accept() {
            Ok((tcp, from)) if from.ip() == peer => return Ok(tcp),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                if since.elapsed() > PATIENCE {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(e),
        }
    }
}

fn accept(r: Reply) -> Done<Reply> {
    match r.code {
        421 | 425 | 426 => Err(Fail::Lost(r.text)),
        400.. => Err(Fail::Refused { code: r.code, text: r.text }),
        _ => Ok(r),
    }
}

fn gone() -> Fail {
    Fail::Lost("the connection is closed".into())
}

fn tls_fail(e: TlsError) -> Fail {
    match e {
        TlsError::Certificate { fingerprint, reason } => Fail::Certificate { fingerprint, reason },
        TlsError::Io(e) => Fail::Lost(format!("the encryption couldn't start: {e}")),
    }
}

/// UTF-8, or else Latin-1 as old servers send it.
fn decode(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    }
}

/// `Entering Extended Passive Mode (|||6446|)`
fn epsv_port(text: &str) -> Option<u16> {
    let inside = text.split_once('(')?.1;
    inside.split(inside.chars().next()?).nth(3)?.parse().ok()
}

/// `Entering Passive Mode (h1,h2,h3,h4,p1,p2).`, with or without the brackets.
fn pasv_port(text: &str) -> Option<u16> {
    let numbers = text.split(|c: char| !c.is_ascii_digit() && c != ',').find(|t| t.matches(',').count() == 5)?;
    let n: Vec<u8> = numbers.split(',').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    Some(u16::from(n[4]) << 8 | u16::from(n[5]))
}

/// A connection that comes back when the server let it go (they close idle ones).
pub struct Session {
    pub server: Server,
    client: Option<Client>,
}

impl Session {
    /// Connects, again after a pause if the server is busy or doesn't answer; `wait` hears of the
    /// attempts (number, reason).
    pub fn connect(server: Server, cancel: &AtomicBool, wait: &mut dyn FnMut(u32, &str)) -> Done<Self> {
        let mut s = Self { server, client: None };
        s.again(cancel, wait)?;
        Ok(s)
    }

    fn again(&mut self, cancel: &AtomicBool, wait: &mut dyn FnMut(u32, &str)) -> Done<()> {
        let mut attempt = 1;
        loop {
            match Client::connect(&self.server) {
                Ok(c) => {
                    self.client = Some(c);
                    return Ok(());
                }
                Err(Fail::Lost(why)) if attempt < self.server.retries.max(1) => {
                    attempt += 1;
                    wait(attempt, &why);
                    pause(self.server.delay, cancel)?;
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Runs `work`; if the connection turns out to be gone, connects and runs it once more.
    pub fn run<T>(&mut self, cancel: &AtomicBool, mut work: impl FnMut(&mut Client) -> Done<T>) -> Done<T> {
        let fresh = self.client.as_ref().is_none_or(|c| !c.connected());
        if fresh {
            self.client = Some(Client::connect(&self.server)?);
        }
        let result = work(self.client.as_mut().expect("just connected"));
        if fresh || !matches!(result, Err(Fail::Lost(_))) || cancel.load(Ordering::Relaxed) {
            return result;
        }
        self.client = Some(Client::connect(&self.server)?);
        work(self.client.as_mut().expect("just connected"))
    }

    /// Whether lists have the names that begin with a dot.
    pub fn show_hidden(&mut self, show: bool) {
        self.server.hidden = show;
        if let Some(c) = &mut self.client {
            c.set_hidden(show);
        }
    }

    pub fn close(&mut self) {
        if let Some(c) = &mut self.client {
            c.quit();
        }
    }
}

/// Waits `seconds`, unless cancelled.
fn pause(seconds: u64, cancel: &AtomicBool) -> Done<()> {
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(seconds) {
        if cancel.load(Ordering::Relaxed) {
            return Err(Fail::Cancelled);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_ports() {
        assert_eq!(epsv_port("Entering Extended Passive Mode (|||6446|)"), Some(6446));
        assert_eq!(pasv_port("Entering Passive Mode (10,0,0,1,4,1)."), Some(1025));
        assert_eq!(pasv_port("=127,0,0,1,1,0"), Some(256));
        assert_eq!(pasv_port("Entering Passive Mode (10,0,0,1,400,1)"), None);
        assert_eq!(epsv_port("no"), None);
    }

    #[test]
    fn text_files_by_extension() {
        let mut s = Server { text: vec!["txt".into()], ..Server::default() };
        assert!(s.is_text("A.TXT") && !s.is_text("a.zip") && !s.is_text("txt"));
        s.text = vec!["*".into()];
        assert!(s.is_text("a.zip") && s.is_text("README"));
    }
}
