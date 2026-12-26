//! A connection to a server, plain or with TLS. TLS is Windows' own (Schannel) with the Windows
//! certificate store; elsewhere there is none yet.

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};

pub enum Stream {
    Plain(TcpStream),
    #[cfg(windows)]
    Tls(Box<schannel::tls_stream::TlsStream<TcpStream>>),
}

impl Stream {
    pub fn tcp(&self) -> &TcpStream {
        match self {
            Self::Plain(s) => s,
            #[cfg(windows)]
            Self::Tls(s) => s.get_ref(),
        }
    }

    /// Says that no more data comes, so that the other side sees a whole file.
    pub fn finish(&mut self) -> io::Result<()> {
        self.flush()?;
        #[cfg(windows)]
        if let Self::Tls(s) = self {
            s.shutdown()?;
        }
        self.tcp().shutdown(Shutdown::Write)
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf),
            #[cfg(windows)]
            Self::Tls(s) => s.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buf),
            #[cfg(windows)]
            Self::Tls(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            #[cfg(windows)]
            Self::Tls(s) => s.flush(),
        }
    }
}

pub enum TlsError {
    /// The server's certificate isn't trusted: its SHA-256 fingerprint, and what is wrong.
    #[cfg_attr(not(windows), allow(dead_code))] // FTP with TLS is on Windows only so far
    Certificate { fingerprint: String, reason: String },
    Io(io::Error),
}

/// What TLS needs for all the connections of one session.
#[derive(Clone)]
pub struct Tls {
    host: String,
    /// Fingerprint of a certificate the user accepted although Windows doesn't trust it.
    trusted: Option<String>,
    #[cfg(windows)]
    cred: schannel::schannel_cred::SchannelCred,
}

#[cfg(windows)]
impl Tls {
    pub fn new(host: &str, trusted: Option<String>) -> io::Result<Self> {
        use schannel::schannel_cred::{Direction, Protocol, SchannelCred};
        let cred = SchannelCred::builder().enabled_protocols(&[Protocol::Tls12, Protocol::Tls13]).acquire(Direction::Outbound)?;
        Ok(Self { host: host.to_string(), trusted, cred })
    }

    pub fn wrap(&self, tcp: TcpStream) -> Result<Stream, TlsError> {
        use schannel::cert_context::HashAlgorithm;
        use schannel::tls_stream::{Builder, HandshakeError};
        use std::sync::{Arc, Mutex};
        let refused: Arc<Mutex<Option<(String, String)>>> = Arc::default();
        let (seen, trusted) = (refused.clone(), self.trusted.clone());
        let stream = Builder::new()
            .domain(&self.host)
            .verify_callback(move |check| {
                let Err(e) = check.result() else { return Ok(()) };
                let leaf = check.chain().and_then(|c| c.get(0)).ok_or_else(|| io::Error::other("the server sent no certificate"))?;
                let print = leaf.fingerprint(HashAlgorithm::sha256())?.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":");
                if trusted.as_deref().is_some_and(|t| t.eq_ignore_ascii_case(&print)) {
                    return Ok(());
                }
                let reason = e.to_string();
                *seen.lock().unwrap() = Some((print, reason.clone()));
                Err(io::Error::other(reason))
            })
            .connect(self.cred.clone(), tcp);
        match stream {
            Ok(s) => Ok(Stream::Tls(Box::new(s))),
            Err(e) => Err(match refused.lock().unwrap().take() {
                Some((fingerprint, reason)) => TlsError::Certificate { fingerprint, reason },
                None => TlsError::Io(match e {
                    HandshakeError::Failure(e) => e,
                    HandshakeError::Interrupted(_) => io::ErrorKind::TimedOut.into(),
                }),
            }),
        }
    }
}

#[cfg(not(windows))]
impl Tls {
    pub fn new(host: &str, trusted: Option<String>) -> io::Result<Self> {
        let _ = Self { host: host.to_string(), trusted };
        Err(io::Error::other("FTP with TLS is only available on Windows"))
    }

    pub fn wrap(&self, _tcp: TcpStream) -> Result<Stream, TlsError> {
        Err(TlsError::Io(io::Error::other(format!("no TLS for {} {:?}", self.host, self.trusted))))
    }
}
