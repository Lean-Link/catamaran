//! Net > FTP with "SFTP": files over SSH (the SSH File Transfer Protocol, version 3, as OpenSSH
//! speaks it). The libraries are async; a small runtime of our own runs them on the thread that
//! calls, so that this client has the same blocking calls as the FTP one.
//!
//! Who the server is: its key must be the one the connection has accepted before (`trusted`) or
//! one in the user's `~/.ssh/known_hosts`. Otherwise the connection is refused with the key's
//! fingerprint, and the window asks.
//!
//! Login: the key file of the connection, or else the user's own keys in `~/.ssh`, then the
//! password. A key file's passphrase is the connection's password.

use super::list::Item;
use super::{Done, Fail, Server, PATIENCE, PULSE};
use crate::file_ops::{ErrorKind, OpError};
use russh::client::{self, AuthResult, Handle, KeyboardInteractiveAuthResponse};
use russh::keys::{self, HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{Disconnect, MethodKind};
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::{FileAttributes, OpenFlags, StatusCode};
use std::future::Future;
use std::io::{self, Write as _};
use std::net::ToSocketAddrs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

/// What `check_server_key` saw when it said no.
#[derive(Clone)]
struct Stranger {
    fingerprint: String,
    reason: String,
}

struct Keys {
    host: String,
    port: u16,
    trusted: Option<String>,
    stranger: Arc<Mutex<Option<Stranger>>>,
}

impl client::Handler for Keys {
    type Error = russh::Error;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let key = key.public_key();
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
        if self.trusted.as_deref() == Some(fingerprint.as_str()) {
            return Ok(true);
        }
        let kind = key.algorithm().to_string();
        let reason = match keys::check_known_hosts(&self.host, self.port, &key) {
            Ok(true) => return Ok(true),
            Err(keys::Error::KeyChanged { line }) => format!(
                "WARNING: it is not the key that your known_hosts file has for this server (line {line}). Either the server got a new key, or another computer pretends to be it. Accept it only if you know why it changed ({kind} key)"
            ),
            _ if self.trusted.is_some() => format!(
                "WARNING: it is not the key that you accepted for this connection before. Either the server got a new key, or another computer pretends to be it. Accept it only if you know why it changed ({kind} key)"
            ),
            _ => format!("It isn't known yet ({kind} key): somebody could be pretending to be this server. If its administrator gave you the fingerprint, compare the two"),
        };
        *self.stranger.lock().unwrap() = Some(Stranger { fingerprint, reason });
        Ok(false)
    }
}

pub struct SftpClient {
    server: Server,
    /// None after the connection broke.
    live: Option<Live>,
    log: Option<std::fs::File>,
}

struct Live {
    /// The files' session and the SSH connection under it.
    parts: Option<(SftpSession, Handle<Keys>)>,
    rt: Option<tokio::runtime::Runtime>,
}

impl Live {
    fn sftp(&self) -> &SftpSession {
        &self.parts.as_ref().expect("there until dropped").0
    }

    fn rt(&self) -> &tokio::runtime::Runtime {
        self.rt.as_ref().expect("there until dropped")
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let Some(rt) = self.rt.take() else { return };
        {
            // The libraries say goodbye in tasks they start when dropped: that needs the runtime.
            let _inside = rt.enter();
            self.parts = None;
        }
        // A runtime may not wait for its tasks where another one is running (the app's).
        rt.shutdown_background();
    }
}

impl SftpClient {
    /// Connects, checks the server's key and logs in.
    pub fn connect(server: &Server) -> Done<Self> {
        let log = server.log.as_ref().and_then(|p| std::fs::File::options().create(true).append(true).open(p).ok());
        let mut c = Self { server: server.clone(), live: None, log };
        c.note(&format!("--- {}:{} (SFTP)", server.host, server.port));
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| Fail::Local(OpError::new(ErrorKind::Other, e.to_string())))?;
        let opened = rt.block_on(open(server));
        match opened {
            Ok((ssh, sftp, how)) => {
                c.note(&format!("< logged in ({how})"));
                c.live = Some(Live { parts: Some((sftp, ssh)), rt: Some(rt) });
                Ok(c)
            }
            Err(e) => {
                c.note(&format!("< {}", words(&e)));
                Err(e)
            }
        }
    }

    pub fn connected(&self) -> bool {
        self.live.is_some()
    }

    pub fn set_hidden(&mut self, show: bool) {
        self.server.hidden = show;
    }

    fn note(&mut self, line: &str) {
        if let Some(log) = &mut self.log {
            let _ = writeln!(log, "{line}");
        }
    }

    /// Runs one request. A lost connection is let go of, so that the next call connects anew;
    /// so is one whose request was cancelled, because its answer could not be told from the
    /// next one's.
    fn run<T>(&mut self, what: &str, cancel: &AtomicBool, work: impl AsyncFnOnce(&SftpSession, Duration) -> Done<T>) -> Done<T> {
        self.note(&format!("> {what}"));
        let stall = Duration::from_secs(self.server.stall.max(5));
        let Some(live) = &self.live else { return Err(gone()) };
        let result = live.rt().block_on(async { patient(work(live.sftp(), stall), None, cancel).await.and_then(|done| done) });
        if let Err(e) = &result {
            self.note(&format!("< {}", words(e)));
            if matches!(e, Fail::Lost(_) | Fail::Cancelled) {
                self.live = None;
            }
        }
        result
    }

    /// `run` for the requests that are one question and one answer.
    fn ask<T>(&mut self, what: String, work: impl AsyncFnOnce(&SftpSession) -> Result<T, SftpError>) -> Done<T> {
        self.run(&what, &AtomicBool::new(false), async |sftp, _| work(sftp).await.map_err(fail))
    }

    /// The folder the server puts us in.
    pub fn home(&mut self) -> Done<String> {
        let home = self.ask("home".into(), async |sftp| sftp.canonicalize(".").await)?;
        Ok(if home.starts_with('/') { home } else { "/".into() })
    }

    /// The items of `dir`.
    pub fn list(&mut self, dir: &str, cancel: &AtomicBool) -> Done<Vec<Item>> {
        let hidden = self.server.hidden;
        self.run(&format!("list {dir}"), cancel, async |sftp, _| {
            let mut items = Vec::new();
            for entry in sftp.read_dir(dir).await.map_err(fail)? {
                let name = entry.file_name();
                if name == "." || name == ".." || name.is_empty() || (!hidden && name.starts_with('.')) {
                    continue;
                }
                let m = entry.metadata();
                let link = m.is_symlink();
                // Where a link leads is asked of the server: a broken one counts as a file.
                let is_dir = if link { sftp.metadata(entry.path()).await.is_ok_and(|t| t.is_dir()) } else { m.is_dir() };
                items.push(Item { name, is_dir, link, size: if is_dir { 0 } else { m.len() }, modified: m.mtime.map(|s| i64::from(s) * 1000) });
            }
            Ok(items)
        })
    }

    /// Gives the file's bytes from `offset` on to `take`.
    pub fn fetch(&mut self, path: &str, offset: u64, cancel: &AtomicBool, take: &mut dyn FnMut(&[u8]) -> Done<()>) -> Done<()> {
        self.run(&format!("get {path} from {offset}"), cancel, async |sftp, stall| {
            let mut file = sftp.open(path).await.map_err(fail)?;
            if offset > 0 {
                file.seek(io::SeekFrom::Start(offset)).await.map_err(io_fail)?;
            }
            let mut buf = vec![0; 1 << 16];
            loop {
                let n = patient(file.read(&mut buf), Some(stall), cancel).await?.map_err(io_fail)?;
                if n == 0 {
                    break;
                }
                take(&buf[..n])?;
            }
            Ok(())
        })
    }

    /// Writes what `give` puts into the buffer (0: the end) to the file, from `offset` on; from
    /// 0 the file begins anew.
    pub fn send(&mut self, path: &str, offset: u64, cancel: &AtomicBool, give: &mut dyn FnMut(&mut [u8]) -> Done<usize>) -> Done<()> {
        self.run(&format!("put {path} from {offset}"), cancel, async |sftp, stall| {
            let flags = OpenFlags::WRITE | OpenFlags::CREATE | if offset == 0 { OpenFlags::TRUNCATE } else { OpenFlags::empty() };
            let mut file = sftp.open_with_flags(path, flags).await.map_err(fail)?;
            if offset > 0 {
                file.seek(io::SeekFrom::Start(offset)).await.map_err(io_fail)?;
            }
            let mut buf = vec![0; 1 << 16];
            loop {
                if cancel.load(Ordering::Relaxed) {
                    return Err(Fail::Cancelled);
                }
                let n = give(&mut buf)?;
                if n == 0 {
                    break;
                }
                patient(file.write_all(&buf[..n]), Some(stall), cancel).await?.map_err(io_fail)?;
            }
            // Only the server's answers to the last writes and to the closing say that all of
            // it arrived.
            patient(file.flush(), Some(stall), cancel).await?.map_err(io_fail)?;
            patient(file.close(), Some(stall), cancel).await?.map_err(io_fail)
        })
    }

    pub fn make_folder(&mut self, path: &str) -> Done<()> {
        self.ask(format!("mkdir {path}"), async |sftp| sftp.create_dir(path).await)
    }

    pub fn delete_file(&mut self, path: &str) -> Done<()> {
        self.ask(format!("rm {path}"), async |sftp| sftp.remove_file(path).await)
    }

    pub fn delete_folder(&mut self, path: &str) -> Done<()> {
        self.ask(format!("rmdir {path}"), async |sftp| sftp.remove_dir(path).await)
    }

    pub fn rename(&mut self, from: &str, to: &str) -> Done<()> {
        self.ask(format!("rename {from} -> {to}"), async |sftp| sftp.rename(from, to).await)
    }

    pub fn size(&mut self, path: &str) -> Done<u64> {
        self.ask(format!("stat {path}"), async |sftp| sftp.metadata(path).await.map(|m| m.len()))
    }

    /// Gives an uploaded file its date.
    pub fn set_modified(&mut self, path: &str, ms: i64) -> Done<()> {
        let Ok(seconds) = u32::try_from(ms.div_euclid(1000)) else { return Ok(()) }; // before 1970 or after 2106
        let attrs = FileAttributes { atime: Some(seconds), mtime: Some(seconds), ..FileAttributes::empty() };
        self.ask(format!("date {path}"), async |sftp| sftp.set_metadata(path, attrs).await)
    }

    pub fn quit(&mut self) {
        self.note("> bye");
        if let Some(live) = self.live.take() {
            live.rt().block_on(async {
                let _ = tokio::time::timeout(Duration::from_secs(2), async {
                    if let Some((sftp, ssh)) = &live.parts {
                        let _ = sftp.close().await;
                        let _ = ssh.disconnect(Disconnect::ByApplication, "", "en").await;
                    }
                })
                .await;
            });
        }
    }
}

/// Waits for `work` and looks for Cancel as often as the FTP client does. With a `limit`, the
/// server is given up when `work` takes longer: for one step of a transfer.
async fn patient<T>(work: impl Future<Output = T>, limit: Option<Duration>, cancel: &AtomicBool) -> Done<T> {
    tokio::pin!(work);
    let since = Instant::now();
    loop {
        match tokio::time::timeout(PULSE, &mut work).await {
            Ok(done) => return Ok(done),
            Err(_) if cancel.load(Ordering::Relaxed) => return Err(Fail::Cancelled),
            Err(_) if limit.is_some_and(|l| since.elapsed() >= l) => return Err(Fail::Lost("the server doesn't answer".into())),
            Err(_) => {}
        }
    }
}

type Opened = (Handle<Keys>, SftpSession, String);

async fn open(server: &Server) -> Done<Opened> {
    let found = (server.host.as_str(), server.port)
        .to_socket_addrs()
        .map_err(|_| Fail::Local(OpError::new(ErrorKind::NotFound, format!("There is no server named {}", server.host))))?;
    let mut last = Fail::Lost(format!("no address for {}", server.host));
    let mut tcp = None;
    for addr in found {
        match tokio::time::timeout(Duration::from_secs(15), tokio::net::TcpStream::connect(addr)).await {
            Ok(Ok(t)) => {
                tcp = Some(t);
                break;
            }
            Ok(Err(e)) => last = e.into(),
            Err(_) => last = Fail::Lost("the server doesn't answer".into()),
        }
    }
    let Some(tcp) = tcp else { return Err(last) };
    let _ = tcp.set_nodelay(true);

    let mut config = client::Config::default();
    config.inactivity_timeout = None;
    let stranger = Arc::new(Mutex::new(None));
    let handler = Keys { host: server.host.clone(), port: server.port, trusted: server.trusted.clone(), stranger: stranger.clone() };
    let shaken = tokio::time::timeout(PATIENCE, client::connect_stream(Arc::new(config), tcp, handler)).await;
    let mut ssh = match shaken {
        Err(_) => return Err(Fail::Lost("the server doesn't answer".into())),
        Ok(Err(e)) => {
            return Err(match stranger.lock().unwrap().take() {
                Some(Stranger { fingerprint, reason }) => Fail::Certificate { fingerprint, reason },
                None => ssh_fail(e),
            })
        }
        Ok(Ok(ssh)) => ssh,
    };

    let how = tokio::time::timeout(PATIENCE, login(&mut ssh, server)).await.map_err(|_| Fail::Lost("the server doesn't answer the login".into()))??;
    let files = async {
        let channel = ssh.channel_open_session().await.map_err(ssh_fail)?;
        channel.request_subsystem(true, "sftp").await.map_err(|e| match e {
            russh::Error::RequestDenied => Fail::Local(OpError::new(ErrorKind::Other, "This server lets you log in, but it has no SFTP (its \"sftp\" subsystem is off).")),
            e => ssh_fail(e),
        })?;
        let sftp = SftpSession::new(channel.into_stream()).await.map_err(fail)?;
        sftp.set_timeout(PATIENCE.as_secs());
        Done::Ok(sftp)
    };
    let sftp = tokio::time::timeout(PATIENCE, files).await.map_err(|_| Fail::Lost("the server doesn't answer".into()))??;
    Ok((ssh, sftp, how))
}

/// The name to log in with: the connection's, or else the one of this computer's user.
fn user_name(server: &Server) -> String {
    if !server.user.is_empty() {
        return server.user.clone();
    }
    std::env::var(if cfg!(windows) { "USERNAME" } else { "USER" }).unwrap_or_default()
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).filter(|h| !h.is_empty()).map(PathBuf::from)
}

/// A leading `~` is the user's folder, as in a terminal.
fn key_path(text: &str) -> PathBuf {
    match (text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\")), home_dir()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(text),
    }
}

/// Logs in and says how. Tries what the connection has, in the order of the module's notes.
async fn login(ssh: &mut Handle<Keys>, server: &Server) -> Done<String> {
    let user = user_name(server);
    if user.is_empty() {
        return Err(Fail::Login("SFTP needs a user name".into()));
    }
    let passphrase = (!server.password.is_empty()).then_some(server.password.as_str());
    let mut offered = String::new();
    let mut tried: Vec<String> = Vec::new();

    let chosen = server.key_file.trim();
    let candidates: Vec<(PathBuf, bool)> = if chosen.is_empty() {
        let ssh_dir = home_dir().map(|h| h.join(".ssh"));
        ["id_ed25519", "id_ecdsa", "id_rsa"].iter().filter_map(|n| ssh_dir.as_ref().map(|d| (d.join(n), false))).filter(|(p, _)| p.is_file()).collect()
    } else {
        vec![(key_path(chosen), true)]
    };
    for (path, chosen) in candidates {
        let key: PrivateKey = match keys::load_secret_key(&path, passphrase) {
            Ok(key) => key,
            // One of the user's own keys that needs another passphrase is passed over.
            Err(_) if !chosen => continue,
            Err(e) => {
                let why = match e {
                    keys::Error::KeyIsEncrypted => "it is protected by a passphrase: type it as the password".to_string(),
                    keys::Error::IO(e) => crate::file_ops::describe(&e),
                    e if passphrase.is_some() => format!("{e} (is the password its passphrase?)"),
                    e => e.to_string(),
                };
                return Err(Fail::Local(OpError::new(ErrorKind::Password, format!("The key file {} can't be used: {why}", path.display()))));
            }
        };
        let hash = if key.algorithm().is_rsa() { ssh.best_supported_rsa_hash().await.map_err(ssh_fail)?.flatten() } else { None };
        tried.push(format!("the key {}", path.display()));
        match ssh.authenticate_publickey(user.as_str(), PrivateKeyWithHashAlg::new(Arc::new(key), hash)).await.map_err(ssh_fail)? {
            AuthResult::Success => return Ok(format!("key {}", path.display())),
            AuthResult::Failure { remaining_methods, .. } => offered = methods(&remaining_methods),
        }
    }

    if let Some(password) = passphrase {
        tried.push("the password".into());
        match ssh.authenticate_password(user.as_str(), password).await.map_err(ssh_fail)? {
            AuthResult::Success => return Ok("password".into()),
            AuthResult::Failure { remaining_methods, .. } => {
                offered = methods(&remaining_methods);
                // Servers that ask for the password as a question of their own.
                if remaining_methods.contains(&MethodKind::KeyboardInteractive) {
                    let mut answer = ssh.authenticate_keyboard_interactive_start(user.as_str(), None::<String>).await.map_err(ssh_fail)?;
                    for _ in 0..3 {
                        match answer {
                            KeyboardInteractiveAuthResponse::Success => return Ok("password, asked by the server".into()),
                            KeyboardInteractiveAuthResponse::Failure { .. } => break,
                            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                                // More than the one question is a second factor: not here yet.
                                if prompts.len() > 1 {
                                    return Err(Fail::Login("the server asks more than the password (a second factor), which isn't supported yet".into()));
                                }
                                let replies = prompts.iter().map(|_| password.to_string()).collect();
                                answer = ssh.authenticate_keyboard_interactive_respond(replies).await.map_err(ssh_fail)?;
                            }
                        }
                    }
                }
            }
        }
    }

    if tried.is_empty() {
        let text = format!("Type the password of {user} on {}. (No key was found in your .ssh folder to log in with; a key file can be named in the connection.)", server.host);
        return Err(Fail::Local(OpError::new(ErrorKind::Password, text)));
    }
    let takes = if offered.is_empty() { String::new() } else { format!(" (it takes: {offered})") };
    Err(Fail::Login(match tried.as_slice() {
        [one] => format!("it didn't accept {one}{takes}"),
        many => format!("it accepted neither {}{takes}", many.join(" nor ")),
    }))
}

fn methods(set: &russh::MethodSet) -> String {
    set.iter().map(|m| <&str>::from(m).to_string()).collect::<Vec<_>>().join(", ")
}

fn gone() -> Fail {
    Fail::Lost("the connection is closed".into())
}

/// One line for the log.
fn words(e: &Fail) -> String {
    match e {
        Fail::Lost(m) => format!("lost: {m}"),
        Fail::Refused { text, .. } => format!("refused: {text}"),
        Fail::Login(m) => format!("no login: {m}"),
        Fail::Certificate { fingerprint, .. } => format!("unknown key {fingerprint}"),
        Fail::Local(e) => e.message.replace('\n', " "),
        Fail::Cancelled => "cancelled".into(),
    }
}

/// What the SSH connection itself says.
fn ssh_fail(e: russh::Error) -> Fail {
    match e {
        russh::Error::IO(e) => e.into(),
        russh::Error::NoCommonAlgo { kind, .. } => {
            Fail::Local(OpError::new(ErrorKind::Other, format!("This server and Catamaran have no {kind:?} method in common: the server is probably very old and offers only methods that are no longer safe.")))
        }
        russh::Error::Version => Fail::Local(OpError::new(ErrorKind::Other, "This isn't an SSH server (is the port right? SFTP is usually 22)")),
        e => Fail::Lost(e.to_string()),
    }
}

/// What the file protocol says: the server's refusals stay refusals, the rest is a lost connection.
fn fail(e: SftpError) -> Fail {
    match e {
        SftpError::Status(s) => {
            let text = if s.error_message.trim().is_empty() { s.status_code.to_string() } else { s.error_message };
            match s.status_code {
                StatusCode::ConnectionLost | StatusCode::NoConnection => Fail::Lost(text),
                StatusCode::NoSuchFile => Fail::Refused { code: super::NO_SUCH_FILE, text },
                _ => Fail::Refused { code: super::REFUSED, text },
            }
        }
        SftpError::Timeout => Fail::Lost("the server doesn't answer".into()),
        e => Fail::Lost(e.to_string()),
    }
}

/// Errors of reading and writing a file: the library wraps its own in `io::Error`.
fn io_fail(e: io::Error) -> Fail {
    match e.downcast::<SftpError>() {
        Ok(e) => fail(e),
        Err(e) => e.into(),
    }
}
