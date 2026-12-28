//! A little SFTP server for the tests, on 127.0.0.1 only: SSH with the user "me" and the
//! password "secret" (or a key the test names). It serves one folder and can cut the connection
//! on demand. It is made of the same libraries as the client, so it shows that the client asks
//! the right things, not that other servers understand it: `scripts/sftp-openssh-test.sh` is for
//! that.

use russh::keys::{Algorithm, HashAlg, PrivateKey};
use russh::server::{Auth, ChannelOpenHandle, Msg, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId};
use russh_sftp::protocol::{Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, SftpHandle, SftpString, Status, StatusCode};
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, UNIX_EPOCH};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;

#[derive(Clone, Default)]
pub struct Manner {
    /// Cuts the connection, once, when so many bytes of files have gone through.
    pub break_after: Option<u64>,
    /// The fingerprint (`SHA256:…`) of a key that may log in as "me".
    pub key: Option<String>,
    /// Takes no password.
    pub no_password: bool,
}

pub struct Sftpd {
    pub port: u16,
    pub root: PathBuf,
    /// The fingerprint of the server's own key.
    pub fingerprint: String,
    /// What was asked: "password me", "key me", "open /a", "read 0"…
    pub seen: Arc<Mutex<Vec<String>>>,
    /// The connections there are, to hang up on them.
    lines: Arc<Mutex<Vec<std::net::TcpStream>>>,
}

impl Sftpd {
    pub fn start(root: &Path, manner: Manner) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let own = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let fingerprint = own.fingerprint(HashAlg::Sha256).to_string();
        let mut config = russh::server::Config::default();
        config.auth_rejection_time = Duration::from_millis(20);
        config.auth_rejection_time_initial = Some(Duration::ZERO);
        config.keys = vec![own];
        let config = Arc::new(config);
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let left = Arc::new(AtomicU64::new(manner.break_after.unwrap_or(u64::MAX)));
        let lines: Arc<Mutex<Vec<std::net::TcpStream>>> = Arc::default();
        let (r, s, l) = (root.to_path_buf(), seen.clone(), lines.clone());
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            rt.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                loop {
                    let Ok((tcp, _)) = listener.accept().await else { continue };
                    let tcp = tcp.into_std().unwrap();
                    l.lock().unwrap().push(tcp.try_clone().unwrap());
                    let tcp = TcpStream::from_std(tcp).unwrap();
                    let cut = Arc::new(AtomicBool::new(false));
                    let guest = Guest { root: r.clone(), manner: manner.clone(), seen: s.clone(), left: left.clone(), cut: cut.clone(), channels: HashMap::new() };
                    let config = config.clone();
                    tokio::spawn(async move {
                        if let Ok(session) = russh::server::run_stream(config, Wire { tcp, cut }, guest).await {
                            let _ = session.await;
                        }
                    });
                }
            });
        });
        Self { port, root: root.to_path_buf(), fingerprint, seen, lines }
    }

    /// Closes every connection, as servers do with idle ones.
    pub fn hang_up(&self) {
        for line in self.lines.lock().unwrap().drain(..) {
            let _ = line.shutdown(std::net::Shutdown::Both);
        }
    }

    pub fn saw(&self, start: &str) -> usize {
        self.seen.lock().unwrap().iter().filter(|c| c.starts_with(start)).count()
    }
}

/// The connection, which fails from the moment it is cut.
struct Wire {
    tcp: TcpStream,
    cut: Arc<AtomicBool>,
}

impl Wire {
    fn check(&self) -> io::Result<()> {
        if self.cut.load(Ordering::SeqCst) {
            return Err(io::ErrorKind::ConnectionReset.into());
        }
        Ok(())
    }
}

impl AsyncRead for Wire {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        self.check()?;
        Pin::new(&mut self.tcp).poll_read(cx, buf)
    }
}

impl AsyncWrite for Wire {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        self.check()?;
        Pin::new(&mut self.tcp).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.check()?;
        Pin::new(&mut self.tcp).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.tcp).poll_shutdown(cx)
    }
}

/// One SSH connection.
struct Guest {
    root: PathBuf,
    manner: Manner,
    seen: Arc<Mutex<Vec<String>>>,
    left: Arc<AtomicU64>,
    cut: Arc<AtomicBool>,
    channels: HashMap<ChannelId, Channel<Msg>>,
}

impl russh::server::Handler for Guest {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        self.seen.lock().unwrap().push(format!("password {user}"));
        Ok(if !self.manner.no_password && user == "me" && password == "secret" { Auth::Accept } else { Auth::reject() })
    }

    async fn auth_publickey(&mut self, user: &str, key: VerifiedPublicKey<'_>) -> Result<Auth, Self::Error> {
        self.seen.lock().unwrap().push(format!("key {user}"));
        let shown = key.public_key.fingerprint(HashAlg::Sha256).to_string();
        Ok(if user == "me" && self.manner.key.as_deref() == Some(shown.as_str()) { Auth::Accept } else { Auth::reject() })
    }

    async fn channel_open_session(&mut self, channel: Channel<Msg>, reply: ChannelOpenHandle, _session: &mut Session) -> Result<(), Self::Error> {
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn channel_eof(&mut self, channel: ChannelId, session: &mut Session) -> Result<(), Self::Error> {
        session.close(channel)?;
        Ok(())
    }

    async fn subsystem_request(&mut self, id: ChannelId, name: &str, session: &mut Session) -> Result<(), Self::Error> {
        match self.channels.remove(&id).filter(|_| name == "sftp") {
            Some(channel) => {
                session.channel_success(id)?;
                let files = Files { root: self.root.clone(), seen: self.seen.clone(), left: self.left.clone(), cut: self.cut.clone(), open: HashMap::new(), next: 0 };
                russh_sftp::server::run(channel.into_stream(), files).await;
            }
            None => session.channel_failure(id)?,
        }
        Ok(())
    }
}

enum Open {
    File(fs::File),
    /// The folder's items until they were read.
    Dir(Option<Vec<File>>),
}

/// The files of one connection.
struct Files {
    root: PathBuf,
    seen: Arc<Mutex<Vec<String>>>,
    left: Arc<AtomicU64>,
    cut: Arc<AtomicBool>,
    open: HashMap<Vec<u8>, Open>,
    next: u32,
}

fn done(id: u32) -> Status {
    Status { id, status_code: StatusCode::Ok, error_message: "Ok".into(), language_tag: "en-US".into() }
}

fn no(e: io::Error) -> StatusCode {
    match e.kind() {
        io::ErrorKind::NotFound => StatusCode::NoSuchFile,
        io::ErrorKind::PermissionDenied => StatusCode::PermissionDenied,
        _ => StatusCode::Failure,
    }
}

impl Files {
    /// The file a path of the client means; never one outside the folder.
    fn real(&self, what: &str, path: &SftpString) -> Result<PathBuf, StatusCode> {
        let text = String::from_utf8(path.as_bytes().to_vec()).map_err(|_| StatusCode::BadMessage)?;
        self.seen.lock().unwrap().push(format!("{what} {text}"));
        let mut real = self.root.clone();
        for part in text.split('/').filter(|p| !p.is_empty() && *p != ".") {
            if part == ".." || part.contains(['\\', ':']) {
                return Err(StatusCode::PermissionDenied);
            }
            real.push(part);
        }
        Ok(real)
    }

    fn keep(&mut self, id: u32, open: Open) -> Handle {
        self.next += 1;
        let name = format!("h{}", self.next);
        self.open.insert(name.clone().into_bytes(), open);
        Handle { id, handle: SftpHandle::from(name) }
    }

    fn file(&mut self, handle: &SftpHandle) -> Result<&mut fs::File, StatusCode> {
        match self.open.get_mut(handle.as_bytes()) {
            Some(Open::File(f)) => Ok(f),
            _ => Err(StatusCode::Failure),
        }
    }

    /// Counts the bytes of files; when the test's number is reached, the connection is cut
    /// before they go through, and this says so.
    fn spend(&self, n: usize) -> Result<(), StatusCode> {
        // What was on its way when the connection was cut is lost with it, as on a real one.
        if self.cut.load(Ordering::SeqCst) {
            return Err(StatusCode::Failure);
        }
        let left = self.left.load(Ordering::SeqCst);
        if left == u64::MAX {
            return Ok(());
        }
        if n as u64 >= left {
            self.left.store(u64::MAX, Ordering::SeqCst);
            self.cut.store(true, Ordering::SeqCst);
            return Err(StatusCode::Failure); // which nobody hears
        }
        self.left.store(left - n as u64, Ordering::SeqCst);
        Ok(())
    }

    fn date(file: &fs::File, attrs: &FileAttributes) -> Result<(), StatusCode> {
        match attrs.mtime {
            Some(s) => file.set_modified(UNIX_EPOCH + Duration::from_secs(s.into())).map_err(no),
            None => Ok(()),
        }
    }
}

impl russh_sftp::server::Handler for Files {
    type Error = StatusCode;

    fn unimplemented(&self) -> Self::Error {
        StatusCode::OpUnsupported
    }

    async fn open(&mut self, id: u32, filename: SftpString, pflags: OpenFlags, _attrs: FileAttributes) -> Result<Handle, Self::Error> {
        let path = self.real("open", &filename)?;
        let mut how = fs::OpenOptions::new();
        how.read(pflags.contains(OpenFlags::READ)).write(pflags.contains(OpenFlags::WRITE));
        how.create(pflags.contains(OpenFlags::CREATE)).truncate(pflags.contains(OpenFlags::TRUNCATE));
        if path.is_dir() {
            return Err(StatusCode::Failure);
        }
        let file = how.open(path).map_err(no)?;
        Ok(self.keep(id, Open::File(file)))
    }

    async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, Self::Error> {
        self.open.remove(handle.as_bytes());
        Ok(done(id))
    }

    async fn read(&mut self, id: u32, handle: SftpHandle, offset: u64, len: u32) -> Result<Data, Self::Error> {
        self.seen.lock().unwrap().push(format!("read {offset}"));
        let file = self.file(&handle)?;
        file.seek(SeekFrom::Start(offset)).map_err(no)?;
        // Not more than 32 KiB at once, as servers with small packets answer.
        let mut data = Vec::new();
        file.take(u64::from(len.min(1 << 15))).read_to_end(&mut data).map_err(no)?;
        if data.is_empty() {
            return Err(StatusCode::Eof);
        }
        self.spend(data.len())?;
        Ok(Data { id, data })
    }

    async fn write(&mut self, id: u32, handle: SftpHandle, offset: u64, data: Vec<u8>) -> Result<Status, Self::Error> {
        self.seen.lock().unwrap().push(format!("write {offset}"));
        self.spend(data.len())?;
        let file = self.file(&handle)?;
        file.seek(SeekFrom::Start(offset)).map_err(no)?;
        file.write_all(&data).map_err(no)?;
        Ok(done(id))
    }

    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
        let m = fs::symlink_metadata(self.real("lstat", &path)?).map_err(no)?;
        Ok(Attrs { id, attrs: (&m).into() })
    }

    async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
        let m = fs::metadata(self.real("stat", &path)?).map_err(no)?;
        Ok(Attrs { id, attrs: (&m).into() })
    }

    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, Self::Error> {
        let m = self.file(&handle)?.metadata().map_err(no)?;
        Ok(Attrs { id, attrs: (&m).into() })
    }

    async fn setstat(&mut self, id: u32, path: SftpString, attrs: FileAttributes) -> Result<Status, Self::Error> {
        let file = fs::File::options().write(true).open(self.real("setstat", &path)?).map_err(no)?;
        Self::date(&file, &attrs)?;
        Ok(done(id))
    }

    async fn fsetstat(&mut self, id: u32, handle: SftpHandle, attrs: FileAttributes) -> Result<Status, Self::Error> {
        Self::date(self.file(&handle)?, &attrs)?;
        Ok(done(id))
    }

    async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, Self::Error> {
        let mut files = Vec::new();
        for entry in fs::read_dir(self.real("opendir", &path)?).map_err(no)? {
            let entry = entry.map_err(no)?;
            let m = entry.metadata().map_err(no)?; // of a link itself, not of where it leads
            files.push(File::new(entry.file_name().to_string_lossy().into_owned(), (&m).into()));
        }
        Ok(self.keep(id, Open::Dir(Some(files))))
    }

    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, Self::Error> {
        match self.open.get_mut(handle.as_bytes()) {
            Some(Open::Dir(files)) => files.take().map(|files| Name { id, files }).ok_or(StatusCode::Eof),
            _ => Err(StatusCode::Failure),
        }
    }

    async fn remove(&mut self, id: u32, filename: SftpString) -> Result<Status, Self::Error> {
        fs::remove_file(self.real("remove", &filename)?).map_err(no)?;
        Ok(done(id))
    }

    async fn mkdir(&mut self, id: u32, path: SftpString, _attrs: FileAttributes) -> Result<Status, Self::Error> {
        fs::create_dir(self.real("mkdir", &path)?).map_err(no)?;
        Ok(done(id))
    }

    async fn rmdir(&mut self, id: u32, path: SftpString) -> Result<Status, Self::Error> {
        fs::remove_dir(self.real("rmdir", &path)?).map_err(no)?;
        Ok(done(id))
    }

    async fn realpath(&mut self, id: u32, path: SftpString) -> Result<Name, Self::Error> {
        let text = String::from_utf8_lossy(path.as_bytes()).into_owned();
        let parts: Vec<&str> = text.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
        Ok(Name { id, files: vec![File::dummy(format!("/{}", parts.join("/")))] })
    }

    /// As OpenSSH does it: not over a file that is there.
    async fn rename(&mut self, id: u32, oldpath: SftpString, newpath: SftpString) -> Result<Status, Self::Error> {
        let (from, to) = (self.real("rename", &oldpath)?, self.real("to", &newpath)?);
        if to.exists() {
            return Err(StatusCode::Failure);
        }
        fs::rename(from, to).map_err(no)?;
        Ok(done(id))
    }
}
