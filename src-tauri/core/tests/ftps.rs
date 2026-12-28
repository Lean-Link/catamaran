//! FTP over TLS with the TLS library that Linux and macOS use (on Windows too, for these tests),
//! against a server of our own on 127.0.0.1 (support/ftpd.rs) that made its certificate itself.
//! Windows' own TLS has its test in ftp.rs.

#[path = "support/ftpd.rs"]
mod ftpd;

use catamaran_core::file_ops::{Answer, Conflict, Job, OpError, Overwrite, Progress, Summary};
use catamaran_core::ftp::ops::{self, Remote};
use catamaran_core::ftp::{Fail, Server, Session};
use ftpd::{Ftpd, Manner};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        catamaran_core::ftp::PORTABLE_TLS.store(true, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("catamaran-ftps-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        for sub in ["server/pub/sub", "here"] {
            fs::create_dir_all(dir.join(sub)).unwrap();
        }
        fs::write(dir.join("server/pub/a.txt"), "one\r\ntwo\r\n").unwrap();
        fs::write(dir.join("server/pub/sub/big.bin"), big()).unwrap();
        Self(dir)
    }
    fn server(&self) -> PathBuf {
        self.0.join("server")
    }
    fn here(&self) -> PathBuf {
        self.0.join("here")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn big() -> Vec<u8> {
    (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect()
}

/// A connection that wants encryption and has accepted the certificate with this fingerprint.
fn login(d: &Ftpd, print: &str) -> Server {
    let trusted = Some(print.to_string()).filter(|p| !p.is_empty());
    Server { host: "127.0.0.1".into(), port: d.port, user: "me".into(), password: "secret".into(), tls: true, trusted, retries: 3, delay: 0, stall: 5, ..Server::default() }
}

fn open(server: Server) -> Session {
    Session::connect(server, &AtomicBool::new(false), &mut |_, _| {}).unwrap_or_else(|e| panic!("{e:?}"))
}

fn run(work: impl FnOnce(&mut Job) -> Result<(), OpError>) -> Summary {
    let cancel = AtomicBool::new(false);
    let (mut report, mut ask) = (|_: &Progress| {}, |_: &Conflict| Answer::Cancel);
    let mut job = Job::new(Overwrite::Ask, &cancel, &mut report, &mut ask);
    work(&mut job).unwrap();
    job.finish()
}

fn names(s: &mut Session, dir: &str) -> Vec<String> {
    let cancel = AtomicBool::new(false);
    let mut all: Vec<String> = s.run(&cancel, |c| c.list(dir, &cancel)).unwrap().into_iter().map(|i| i.name + if i.is_dir { "/" } else { "" }).collect();
    all.sort();
    all
}

fn remote(path: &str, is_dir: bool) -> Remote {
    Remote { path: path.into(), is_dir, size: 0, modified: Some(1_600_000_000_000) }
}

/// Down, up again under another name, and away: every data connection encrypted.
fn whole_tree(t: &Scratch, d: &Ftpd, server: Server) {
    let mut s = open(server);
    assert_eq!(names(&mut s, "/pub"), ["a.txt", "sub/"]);
    let done = run(|job| ops::download(&mut s, &[remote("/pub", true)], &t.here(), None, false, job));
    assert_eq!((done.files, done.dirs, done.errors), (2, 2, vec![]), "{:?}", d.seen.lock().unwrap());
    assert_eq!(fs::read(t.here().join("pub/sub/big.bin")).unwrap(), big());
    let done = run(|job| ops::upload(&mut s, &[t.here().join("pub").display().to_string()], "/", Some("copy"), false, job));
    assert_eq!((done.files, done.dirs, done.errors), (2, 2, vec![]));
    assert_eq!(fs::read(d.root.join("copy/sub/big.bin")).unwrap(), big());
    let done = run(|job| ops::delete(&mut s, &[remote("/copy", true)], job));
    assert_eq!((done.files, done.dirs, done.errors), (2, 2, vec![]));
    s.close();
}

#[test]
fn the_certificate_is_asked_about() {
    let t = Scratch::new();
    let (config, print) = ftpd::certificate(&["1.2", "1.3"]);
    let d = Ftpd::start(&t.server(), Manner { tls: Some(config), ..Manner::default() });
    let no = AtomicBool::new(false);
    // Nobody the system trusts has issued it: the fingerprint comes back, for the question.
    let Err(Fail::Certificate { fingerprint, reason }) = Session::connect(login(&d, ""), &no, &mut |_, _| {}) else { panic!("an untrusted certificate was accepted") };
    println!("{fingerprint}: {reason}");
    assert_eq!(fingerprint, print);
    assert!(!reason.is_empty() && !reason.contains("Certificate("), "{reason}");
    // Another certificate was accepted for this connection, not this one.
    let other = login(&d, &print.replace('A', "B").replace('1', "2"));
    assert!(matches!(Session::connect(other, &no, &mut |_, _| {}), Err(Fail::Certificate { .. })));
    assert_eq!(d.saw("USER"), 0, "nothing is said to a server that isn't trusted");
    // Accepted: the login and everything after it is encrypted.
    let mut s = open(login(&d, &print.to_lowercase()));
    assert_eq!(names(&mut s, "/pub"), ["a.txt", "sub/"]);
    s.close();
    let seen = d.seen.lock().unwrap().clone();
    let at = |cmd: &str| seen.iter().rposition(|c| c.starts_with(cmd)).unwrap_or_else(|| panic!("no {cmd} in {seen:?}"));
    assert!(at("AUTH TLS") < at("USER") && at("PASS") < at("PROT P") && at("PROT P") < at("MLSD"), "{seen:?}");
    assert_eq!(d.data.lock().unwrap().len(), 1, "the list came encrypted");
}

#[test]
fn folders_come_and_go() {
    for versions in [&["1.3"][..], &["1.2"], &["1.2", "1.3"]] {
        let t = Scratch::new();
        let (config, print) = ftpd::certificate(versions);
        // As vsftpd and ProFTPD: no data connection that isn't resumed from the control one.
        let d = Ftpd::start(&t.server(), Manner { tls: Some(config), reuse: true, ..Manner::default() });
        whole_tree(&t, &d, login(&d, &print));
        let data = d.data.lock().unwrap().clone();
        let version = if versions == ["1.2"] { "TLSv1_2" } else { "TLSv1_3" };
        assert!(data.len() >= 7 && data.iter().all(|k| k == &format!("{version} resumed")), "{versions:?}: {data:?}");
    }
}

/// Uploads only write, so the tickets that TLS 1.3 resumes with are never read on the way:
/// they are read at the end of each one.
#[test]
fn many_uploads_in_a_row() {
    let t = Scratch::new();
    let (config, print) = ftpd::certificate(&["1.3"]);
    let d = Ftpd::start(&t.server(), Manner { tls: Some(config), reuse: true, ..Manner::default() });
    fs::create_dir_all(t.here().join("many")).unwrap();
    for i in 0..20 {
        fs::write(t.here().join(format!("many/{i}.txt")), format!("file {i}")).unwrap();
    }
    let mut s = open(login(&d, &print));
    let done = run(|job| ops::upload(&mut s, &[t.here().join("many").display().to_string()], "/", None, false, job));
    assert_eq!((done.files, done.errors), (20, vec![]), "{:?}", d.data.lock().unwrap());
    assert_eq!(fs::read_to_string(d.root.join("many/19.txt")).unwrap(), "file 19");
    s.close();
    assert_eq!(d.saw("STOR"), 20);
    assert!(d.data.lock().unwrap().iter().all(|k| k == "TLSv1_3 resumed"), "{:?}", d.data.lock().unwrap());
}

#[test]
fn active_mode_and_compression() {
    let t = Scratch::new();
    let (config, print) = ftpd::certificate(&["1.2", "1.3"]);
    let d = Ftpd::start(&t.server(), Manner { tls: Some(config), reuse: true, mode_z: true, ..Manner::default() });
    whole_tree(&t, &d, Server { passive: false, compress: true, ..login(&d, &print) });
    assert!(d.saw("PORT") > 0 && d.saw("EPSV") + d.saw("PASV") == 0 && d.saw("MODE Z") == 1);
}

/// Some servers end a data connection without the TLS goodbye.
#[test]
fn a_server_that_just_hangs_up() {
    let t = Scratch::new();
    let (config, print) = ftpd::certificate(&["1.2", "1.3"]);
    let d = Ftpd::start(&t.server(), Manner { tls: Some(config), rude: true, ..Manner::default() });
    whole_tree(&t, &d, login(&d, &print));
}

#[test]
fn a_broken_transfer_goes_on_where_it_stopped() {
    let t = Scratch::new();
    let (config, print) = ftpd::certificate(&["1.2", "1.3"]);
    let manner = Manner { tls: Some(config), reuse: true, break_after: Some(100_000), ..Manner::default() };
    let d = Ftpd::start(&t.server(), manner.clone());
    let mut s = open(login(&d, &print));
    let done = run(|job| ops::download(&mut s, &[remote("/pub/sub/big.bin", false)], &t.here(), None, false, job));
    assert_eq!((done.files, done.bytes, done.errors), (1, 300_000, vec![]));
    assert_eq!(fs::read(t.here().join("big.bin")).unwrap(), big());
    assert_eq!(d.saw("REST"), 1);
    assert_eq!(d.saw("AUTH TLS"), 2, "encrypted again after the break");

    let d = Ftpd::start(&t.server(), manner);
    let mut s = open(login(&d, &print));
    let done = run(|job| ops::upload(&mut s, &[t.here().join("big.bin").display().to_string()], "/", None, false, job));
    assert_eq!((done.files, done.bytes, done.errors), (1, 300_000, vec![]));
    assert_eq!(fs::read(t.server().join("big.bin")).unwrap(), big());
}

#[test]
fn a_server_without_encryption() {
    let t = Scratch::new();
    let d = Ftpd::start(&t.server(), Manner::default());
    let Err(e) = Session::connect(login(&d, ""), &AtomicBool::new(false), &mut |_, _| {}) else { panic!("connected without encryption") };
    let text = OpError::from(e).message;
    assert!(text.contains("no encryption"), "{text}");
    assert_eq!(d.saw("USER") + d.saw("PASS"), 0);
}

/// By hand, or by `scripts/ftps-vsftpd-test.sh` on a Linux server: a real FTP server with TLS.
/// `CATAMARAN_FTPS_SERVER` (host:port), `_USER`, `_PASSWORD`, `_DIR` (a folder there to write
/// into) and `_TRUSTED`: "system" when this computer's certificate store vouches for the server,
/// otherwise the question about the certificate is expected and answered with yes.
#[test]
#[ignore]
fn a_real_server() {
    let var = |name: &str| std::env::var(format!("CATAMARAN_FTPS_{name}")).unwrap_or_default();
    let t = Scratch::new();
    let address = var("SERVER");
    let (host, port) = address.rsplit_once(':').expect("CATAMARAN_FTPS_SERVER=host:port");
    let server = Server { host: host.into(), port: port.parse().unwrap(), user: var("USER"), password: var("PASSWORD"), tls: true, retries: 1, delay: 0, stall: 10, ..Server::default() };
    let no = AtomicBool::new(false);
    let server = if var("TRUSTED") == "system" {
        server
    } else {
        let Err(Fail::Certificate { fingerprint, reason }) = Session::connect(server.clone(), &no, &mut |_, _| {}) else { panic!("no question about the certificate") };
        println!("{fingerprint}: {reason}");
        Server { trusted: Some(fingerprint), ..server }
    };
    let mut s = open(server);
    let dir = var("DIR");
    fs::create_dir_all(t.here().join("up/sub")).unwrap();
    for i in 0..20 {
        fs::write(t.here().join(format!("up/{i}.txt")), format!("file {i}")).unwrap();
    }
    fs::write(t.here().join("up/sub/big.bin"), big()).unwrap();
    // Twenty uploads in a row, then a big one; back down; and away.
    let done = run(|job| ops::upload(&mut s, &[t.here().join("up").display().to_string()], &dir, Some("catamaran-test"), false, job));
    assert_eq!((done.files, done.dirs, done.errors), (21, 2, vec![]));
    let there = format!("{dir}/catamaran-test");
    assert_eq!(names(&mut s, &there).len(), 21);
    let done = run(|job| ops::download(&mut s, &[remote(&there, true)], &t.here(), Some("down"), false, job));
    assert_eq!((done.files, done.dirs, done.errors), (21, 2, vec![]));
    assert!(fs::read(t.here().join("down/sub/big.bin")).unwrap() == big());
    assert_eq!(fs::read_to_string(t.here().join("down/19.txt")).unwrap(), "file 19");
    let done = run(|job| ops::delete(&mut s, &[remote(&there, true)], job));
    assert_eq!((done.files, done.dirs, done.errors), (21, 2, vec![]));
    assert!(!names(&mut s, &dir).contains(&"catamaran-test/".to_string()));
    s.close();
}
