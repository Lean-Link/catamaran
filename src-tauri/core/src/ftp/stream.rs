//! A connection to a server, plain or with TLS. On Windows TLS is Windows' own (Schannel), which
//! also gets on with old servers; elsewhere it is rustls (TLS 1.2 and 1.3). Either way the
//! system's certificate store says whether a certificate is to be trusted.

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Mutex};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};

pub enum Stream {
    Plain(TcpStream),
    #[cfg(windows)]
    Windows(Box<schannel::tls_stream::TlsStream<TcpStream>>),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl Stream {
    pub fn tcp(&self) -> &TcpStream {
        match self {
            Self::Plain(s) => s,
            #[cfg(windows)]
            Self::Windows(s) => s.get_ref(),
            Self::Tls(s) => &s.sock,
        }
    }

    /// Says that no more data comes, so that the other side sees a whole file, and waits for
    /// the other side to close an encrypted connection too.
    pub fn finish(&mut self) -> io::Result<()> {
        self.flush()?;
        match self {
            Self::Plain(_) => {}
            #[cfg(windows)]
            Self::Windows(s) => s.shutdown()?,
            Self::Tls(s) => {
                s.conn.send_close_notify();
                while s.conn.wants_write() {
                    s.conn.write_tls(&mut s.sock)?;
                }
            }
        }
        self.tcp().shutdown(Shutdown::Write)?;
        self.rest();
        Ok(())
    }

    /// Reads what an encrypted connection still brings after our last byte, for as long as the
    /// connection's patience: the server's goodbye and, with TLS 1.3, the tickets it sent after
    /// the handshake. A connection closed with those unread can be reset while the server still
    /// reads the file; and the tickets are what the next data connection is resumed with, which
    /// servers such as vsftpd insist on.
    fn rest(&mut self) {
        let mut buf = [0; 4096];
        match self {
            Self::Plain(_) => {}
            #[cfg(windows)]
            Self::Windows(s) => {
                let mut tcp = s.get_ref();
                while matches!(tcp.read(&mut buf), Ok(n) if n > 0) {}
            }
            Self::Tls(s) => while matches!(s.read(&mut buf), Ok(n) if n > 0) {},
        }
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf),
            #[cfg(windows)]
            Self::Windows(s) => s.read(buf),
            Self::Tls(s) => match s.read(buf) {
                // A server that closes without the TLS goodbye: the end, as Windows' TLS takes
                // it too. The server's reply to the transfer says whether it sent everything.
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(0),
                other => other,
            },
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buf),
            #[cfg(windows)]
            Self::Windows(s) => s.write(buf),
            Self::Tls(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            #[cfg(windows)]
            Self::Windows(s) => s.flush(),
            Self::Tls(s) => s.flush(),
        }
    }
}

pub enum TlsError {
    /// The server's certificate isn't trusted: its SHA-256 fingerprint, and what is wrong.
    Certificate { fingerprint: String, reason: String },
    Io(io::Error),
}

/// What TLS needs for all the connections of one session. The data connections are resumed
/// from the control connection's session, which many servers demand: so they share this.
#[derive(Clone)]
pub struct Tls {
    host: String,
    engine: Engine,
}

#[derive(Clone)]
enum Engine {
    #[cfg(windows)]
    Windows { cred: schannel::schannel_cred::SchannelCred, trusted: Option<String> },
    Portable { config: Arc<rustls::ClientConfig>, check: Arc<Check> },
}

impl Tls {
    /// `trusted`: the fingerprint of a certificate the user accepted although the system
    /// doesn't trust it.
    pub fn new(host: &str, trusted: Option<String>) -> io::Result<Self> {
        #[cfg(windows)]
        if !super::PORTABLE_TLS.load(std::sync::atomic::Ordering::Relaxed) {
            use schannel::schannel_cred::{Direction, Protocol, SchannelCred};
            let cred = SchannelCred::builder().enabled_protocols(&[Protocol::Tls12, Protocol::Tls13]).acquire(Direction::Outbound)?;
            return Ok(Self { host: host.to_string(), engine: Engine::Windows { cred, trusted } });
        }
        // `ring` is marked as deprecated in rustls for having no post-quantum key exchange; the
        // other provider needs a C compiler and more to build, and SSH uses `ring` as well.
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let system = rustls_platform_verifier::Verifier::new(provider.clone()).map_err(io::Error::other)?;
        let check = Arc::new(Check { system, trusted, refused: Mutex::default() });
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(io::Error::other)?
            .dangerous() // "dangerous": a verifier of our own, which asks the system's first
            .with_custom_certificate_verifier(check.clone())
            .with_no_client_auth();
        Ok(Self { host: host.to_string(), engine: Engine::Portable { config: Arc::new(config), check } })
    }

    pub fn wrap(&self, tcp: TcpStream) -> Result<Stream, TlsError> {
        match &self.engine {
            #[cfg(windows)]
            Engine::Windows { cred, trusted } => self.windows(cred, trusted, tcp),
            Engine::Portable { config, check } => {
                let name = ServerName::try_from(self.host.clone()).map_err(|_| TlsError::Io(io::Error::other("the server's name can't be used with encryption")))?;
                let mut conn = rustls::ClientConnection::new(config.clone(), name).map_err(|e| TlsError::Io(io::Error::other(e)))?;
                let mut tcp = tcp;
                while conn.is_handshaking() {
                    if let Err(e) = conn.complete_io(&mut tcp) {
                        return Err(match check.refused.lock().unwrap().take() {
                            Some((fingerprint, reason)) => TlsError::Certificate { fingerprint, reason },
                            None => TlsError::Io(e),
                        });
                    }
                }
                Ok(Stream::Tls(Box::new(rustls::StreamOwned::new(conn, tcp))))
            }
        }
    }

    #[cfg(windows)]
    fn windows(&self, cred: &schannel::schannel_cred::SchannelCred, trusted: &Option<String>, tcp: TcpStream) -> Result<Stream, TlsError> {
        use schannel::cert_context::HashAlgorithm;
        use schannel::tls_stream::{Builder, HandshakeError};
        let refused: Arc<Mutex<Option<(String, String)>>> = Arc::default();
        let (seen, trusted) = (refused.clone(), trusted.clone());
        let stream = Builder::new()
            .domain(&self.host)
            .verify_callback(move |check| {
                let Err(e) = check.result() else { return Ok(()) };
                let leaf = check.chain().and_then(|c| c.get(0)).ok_or_else(|| io::Error::other("the server sent no certificate"))?;
                let print = colons(&leaf.fingerprint(HashAlgorithm::sha256())?);
                if trusted.as_deref().is_some_and(|t| t.eq_ignore_ascii_case(&print)) {
                    return Ok(());
                }
                let reason = e.to_string();
                *seen.lock().unwrap() = Some((print, reason.clone()));
                Err(io::Error::other(reason))
            })
            .connect(cred.clone(), tcp);
        match stream {
            Ok(s) => Ok(Stream::Windows(Box::new(s))),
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

/// A fingerprint as it is shown and kept: `AB:CD:…`.
fn colons(hash: &[u8]) -> String {
    hash.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

/// Asks the system whether the server's certificate is good. One that isn't passes only with
/// the fingerprint the user accepted; otherwise it is kept here for the question to the user.
#[derive(Debug)]
struct Check {
    system: rustls_platform_verifier::Verifier,
    trusted: Option<String>,
    refused: Mutex<Option<(String, String)>>,
}

impl ServerCertVerifier for Check {
    fn verify_server_cert(&self, leaf: &CertificateDer<'_>, others: &[CertificateDer<'_>], name: &ServerName<'_>, ocsp: &[u8], now: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        let Err(e) = self.system.verify_server_cert(leaf, others, name, ocsp, now) else { return Ok(ServerCertVerified::assertion()) };
        let print = colons(ring::digest::digest(&ring::digest::SHA256, leaf).as_ref());
        if self.trusted.as_deref().is_some_and(|t| t.eq_ignore_ascii_case(&print)) {
            return Ok(ServerCertVerified::assertion());
        }
        *self.refused.lock().unwrap() = Some((print, why(&e)));
        Err(e)
    }

    // The server must still prove that the certificate is its own, accepted by hand or not.
    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &rustls::DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.system.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &rustls::DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.system.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.system.supported_verify_schemes()
    }
}

/// What is wrong with a certificate, in words that go on after "… doesn't trust the certificate
/// of this server: ".
fn why(e: &rustls::Error) -> String {
    use rustls::CertificateError as C;
    let rustls::Error::InvalidCertificate(c) = e else { return e.to_string() };
    match c {
        C::UnknownIssuer => "nobody this computer trusts has issued it (the server may have made it for itself)".into(),
        C::Expired | C::ExpiredContext { .. } => "it has expired".into(),
        C::NotValidYet | C::NotValidYetContext { .. } => "it isn't valid yet (is this computer's clock right?)".into(),
        C::NotValidForName | C::NotValidForNameContext { .. } => "it was issued for another server name".into(),
        C::Revoked => "its issuer has withdrawn it".into(),
        other => format!("{other:?}"),
    }
}
