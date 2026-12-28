//! The FTP client against a server of our own on 127.0.0.1 (support/ftpd.rs).

#[path = "support/ftpd.rs"]
mod ftpd;

use catamaran_core::file_ops::{Answer, Conflict, ErrorKind, Job, OpError, Overwrite, Progress, Summary};
use catamaran_core::ftp::ops::{self, Remote};
use catamaran_core::ftp::{Fail, Server, Session};
use ftpd::{Ftpd, Manner};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("catamaran-ftp-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        for sub in ["server/pub/sub", "here"] {
            fs::create_dir_all(dir.join(sub)).unwrap();
        }
        fs::write(dir.join("server/pub/a.txt"), "one\r\ntwo\r\n").unwrap();
        fs::write(dir.join("server/pub/sub/big.bin"), big()).unwrap();
        fs::write(dir.join("server/pub/sub/.hidden"), "h").unwrap();
        let old = UNIX_EPOCH + Duration::from_secs(1_600_000_000);
        fs::File::options().write(true).open(dir.join("server/pub/a.txt")).unwrap().set_modified(old).unwrap();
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

fn login(d: &Ftpd) -> Server {
    Server { host: "127.0.0.1".into(), port: d.port, user: "me".into(), password: "secret".into(), retries: 3, delay: 0, stall: 5, ..Server::default() }
}

fn open(server: Server) -> Session {
    Session::connect(server, &AtomicBool::new(false), &mut |_, _| {}).unwrap_or_else(|e| panic!("{e:?}"))
}

fn run(overwrite: Overwrite, answer: Answer, work: impl FnOnce(&mut Job) -> Result<(), OpError>) -> Summary {
    let cancel = AtomicBool::new(false);
    let (mut report, mut ask) = (|_: &Progress| {}, |_: &Conflict| answer.clone());
    let mut job = Job::new(overwrite, &cancel, &mut report, &mut ask);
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

fn whole_tree(d: &Ftpd, server: Server, here: &Path) {
    let mut s = open(server);
    assert_eq!(names(&mut s, "/pub"), ["a.txt", "sub/"]);
    assert_eq!(names(&mut s, "/pub/sub"), ["big.bin"]);
    let done = run(Overwrite::Ask, Answer::Cancel, |job| ops::download(&mut s, &[remote("/pub", true)], here, None, false, job));
    assert_eq!((done.files, done.dirs, done.errors), (3, 2, vec![]), "{:?}", d.seen.lock().unwrap());
    assert_eq!(fs::read(here.join("pub/sub/big.bin")).unwrap(), big());
    let done = run(Overwrite::Ask, Answer::Cancel, |job| ops::upload(&mut s, &[here.join("pub").display().to_string()], "/", Some("copy of é"), false, job));
    assert_eq!((done.files, done.dirs, done.errors), (3, 2, vec![]));
    assert_eq!(fs::read(d.root.join("copy of é/sub/big.bin")).unwrap(), big());
    let done = run(Overwrite::Ask, Answer::Cancel, |job| ops::delete(&mut s, &[remote("/copy of é", true)], job));
    assert_eq!((done.files, done.dirs, done.errors), (3, 2, vec![]));
    assert!(!d.root.join("copy of é").exists());
    s.close();
}

#[test]
fn folders_come_and_go() {
    let t = Scratch::new();
    let d = Ftpd::start(&t.server(), Manner::default());
    whole_tree(&d, login(&d), &t.here());
    // The date came along.
    let date = |p: &Path| fs::metadata(p).unwrap().modified().unwrap().duration_since(UNIX_EPOCH).unwrap().as_secs();
    assert_eq!(date(&t.here().join("pub/a.txt")), 1_600_000_000);
}

#[test]
fn old_servers_and_active_mode() {
    for (old, passive) in [("dos", true), ("unix", true), ("unix", false)] {
        let t = Scratch::new();
        let d = Ftpd::start(&t.server(), Manner { old: Some(old), ..Manner::default() });
        // Names outside ASCII need UTF8, which old servers don't promise.
        let mut s = open(Server { passive, port_from: 42_000, port_to: 42_050, ..login(&d) });
        assert_eq!(names(&mut s, "/pub"), ["a.txt", "sub/"], "{old} {passive}");
        let done = run(Overwrite::Ask, Answer::Cancel, |job| ops::download(&mut s, &[remote("/pub", true)], &t.here(), None, false, job));
        assert_eq!((done.files, done.errors), (3, vec![]));
        assert_eq!(fs::read(t.here().join("pub/sub/big.bin")).unwrap(), big());
        assert_eq!((d.saw("PORT") > 0, d.saw("PASV") > 0), (!passive, passive));
    }
}

#[test]
fn compressed() {
    let t = Scratch::new();
    let d = Ftpd::start(&t.server(), Manner { mode_z: true, ..Manner::default() });
    whole_tree(&d, Server { compress: true, ..login(&d) }, &t.here());
    assert_eq!(d.saw("MODE Z"), 1);
}

#[test]
fn a_broken_transfer_goes_on_where_it_stopped() {
    for no_rest in [false, true] {
        let t = Scratch::new();
        let manner = Manner { break_after: Some(100_000), no_rest, ..Manner::default() };
        let d = Ftpd::start(&t.server(), manner.clone());
        let mut s = open(login(&d));
        let item = remote("/pub/sub/big.bin", false);
        let done = run(Overwrite::Ask, Answer::Cancel, |job| ops::download(&mut s, &[item], &t.here(), None, false, job));
        assert_eq!((done.files, done.bytes, done.errors), (1, 300_000, vec![]));
        assert_eq!(fs::read(t.here().join("big.bin")).unwrap(), big());
        assert_eq!(d.saw("REST"), 1);
        assert!(d.saw("USER") >= 2);

        let d = Ftpd::start(&t.server(), manner);
        let mut s = open(login(&d));
        let done = run(Overwrite::Ask, Answer::Cancel, |job| ops::upload(&mut s, &[t.here().join("big.bin").display().to_string()], "/", None, true, job));
        assert_eq!((done.files, done.bytes, done.errors), (1, 300_000, vec![]));
        assert_eq!(fs::read(t.server().join("big.bin")).unwrap(), big());
        assert!(!t.here().join("big.bin").exists(), "moved");
    }
}

#[test]
fn clashes_are_asked() {
    let t = Scratch::new();
    let d = Ftpd::start(&t.server(), Manner::default());
    let mut s = open(login(&d));
    let mine = t.here().join("a.txt");
    fs::write(&mine, "mine").unwrap();
    let source = [mine.display().to_string()];
    let theirs = t.server().join("pub/a.txt");
    let mut up = |overwrite, answer| run(overwrite, answer, |job| ops::upload(&mut s, &source, "/pub", None, false, job));
    assert_eq!(up(Overwrite::Ask, Answer::Skip).skipped, 1);
    assert_eq!(up(Overwrite::Skip, Answer::Cancel).skipped, 1);
    assert!(up(Overwrite::Ask, Answer::Cancel).cancelled);
    assert_eq!(fs::read(&theirs).unwrap(), b"one\r\ntwo\r\n");
    assert_eq!(up(Overwrite::Ask, Answer::Rename { name: "b.txt".into() }).files, 1);
    assert_eq!(fs::read(t.server().join("pub/b.txt")).unwrap(), b"mine");
    assert_eq!(up(Overwrite::Older, Answer::Cancel).files, 1); // theirs is from 2020
    assert_eq!(fs::read(&theirs).unwrap(), b"mine");
    let done = run(Overwrite::Ask, Answer::Skip, |job| ops::download(&mut s, &[remote("/pub/a.txt", false)], &t.here(), None, true, job));
    assert_eq!((done.skipped, done.incomplete), (1, vec!["/pub/a.txt".to_string()]));
    assert!(theirs.exists(), "a skipped file isn't moved away");
}

#[test]
fn text_mode_and_the_small_commands() {
    let t = Scratch::new();
    let d = Ftpd::start(&t.server(), Manner::default());
    let mut s = open(Server { text: vec!["txt".into()], ..login(&d) });
    fs::write(t.here().join("n.txt"), "a\nb\r\n").unwrap();
    let source = [t.here().join("n.txt").display().to_string()];
    run(Overwrite::Ask, Answer::Cancel, |job| ops::upload(&mut s, &source, "/", None, false, job));
    assert_eq!(fs::read(t.server().join("n.txt")).unwrap(), b"a\r\nb\r\n");
    let no = AtomicBool::new(false);
    assert_eq!(s.run(&no, |c| c.home()).unwrap(), "/");
    s.run(&no, |c| c.make_folder("/new")).unwrap();
    s.run(&no, |c| c.rename("/n.txt", "/new/m.txt")).unwrap();
    assert!(t.server().join("new/m.txt").exists());
    assert!(matches!(s.run(&no, |c| c.delete_folder("/new")), Err(Fail::Refused { code: 550, .. })));
    assert!(s.run(&no, |c| c.make_folder("/x\r\nDELE /new/m.txt")).is_err());
    assert_eq!(d.saw("DELE"), 0);
    // The server hung up in between: nobody notices.
    let path = ops::temp_copy(&mut s, &remote("/pub/a.txt", false), &no, &mut |_| {}).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"one\r\ntwo\r\n");
    fs::remove_dir_all(Path::new(&path).parent().unwrap()).unwrap();
    s.show_hidden(true);
    assert_eq!(names(&mut s, "/pub/sub"), [".hidden", "big.bin"]);
}

#[test]
fn logins() {
    let t = Scratch::new();
    let d = Ftpd::start(&t.server(), Manner::default());
    let no = AtomicBool::new(false);
    let log = t.0.join("ftp.log");
    let wrong = Server { password: "guess".into(), log: Some(log.display().to_string()), ..login(&d) };
    let Err(e) = Session::connect(wrong, &no, &mut |_, _| {}) else { panic!("let in") };
    assert_eq!(OpError::from(e).kind, ErrorKind::Password);
    let written = fs::read_to_string(&log).unwrap();
    assert!(written.contains("> PASS ***") && !written.contains("guess"), "{written}");
    open(Server { user: String::new(), ..login(&d) }); // anonymous
    // Nobody there: as many attempts as asked for, then an error.
    let mut waits = 0;
    let gone = { std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port() };
    assert!(Session::connect(Server { port: gone, retries: 2, ..login(&d) }, &no, &mut |_, _| waits += 1).is_err());
    assert_eq!(waits, 1);
}

/// Windows' own TLS, against the test server's certificate, which Windows doesn't trust. (The
/// TLS library of the other systems has its tests in ftps.rs.)
#[cfg(windows)]
#[test]
fn encrypted_with_windows_own_tls() {
    for versions in [&["1.2"][..], &["1.2", "1.3"]] {
        let t = Scratch::new();
        let (config, print) = ftpd::certificate(versions);
        // As vsftpd and ProFTPD: no data connection that isn't resumed from the control one.
        let d = Ftpd::start(&t.server(), Manner { tls: Some(config), reuse: true, ..Manner::default() });
        let server = Server { tls: true, ..login(&d) };
        let no = AtomicBool::new(false);
        let Err(Fail::Certificate { fingerprint, reason }) = Session::connect(server.clone(), &no, &mut |_, _| {}) else { panic!("an untrusted certificate was accepted") };
        println!("{fingerprint}: {reason}");
        assert_eq!(fingerprint, print);
        assert_eq!(d.saw("USER"), 0);
        whole_tree(&d, Server { trusted: Some(fingerprint), ..server }, &t.here());
        assert!(d.data.lock().unwrap().iter().all(|k| k.ends_with("resumed")), "{versions:?}: {:?}", d.data.lock().unwrap());
    }
}

/// By hand: `scripts/ftp-test-server.py` with a certificate on port 2990, serving a folder with
/// an `a.txt`; Windows doesn't trust that certificate.
#[test]
#[ignore]
fn encrypted() {
    let no = AtomicBool::new(false);
    let server = Server { host: "localhost".into(), port: 2990, user: "me".into(), password: "secret".into(), tls: true, retries: 1, ..Server::default() };
    let Err(Fail::Certificate { fingerprint, reason }) = Session::connect(server.clone(), &no, &mut |_, _| {}) else { panic!("an untrusted certificate was accepted") };
    println!("{fingerprint}: {reason}");
    let other = Server { trusted: Some(fingerprint.replace('A', "B")), ..server.clone() };
    assert!(matches!(Session::connect(other, &no, &mut |_, _| {}), Err(Fail::Certificate { .. })));
    let mut s = open(Server { trusted: Some(fingerprint), ..server });
    assert_eq!(names(&mut s, "/"), ["a.txt"]);
    let t = Scratch::new();
    fs::write(t.here().join("up.bin"), big()).unwrap();
    let source = [t.here().join("up.bin").display().to_string()];
    let done = run(Overwrite::Ask, Answer::Cancel, |job| ops::upload(&mut s, &source, "/", None, false, job));
    assert_eq!((done.files, done.errors), (1, vec![]));
    let done = run(Overwrite::Ask, Answer::Cancel, |job| ops::download(&mut s, &[remote("/up.bin", false)], &t.here(), Some("down.bin"), true, job));
    assert_eq!((done.files, done.errors), (1, vec![]));
    assert!(fs::read(t.here().join("down.bin")).unwrap() == big());
    s.close();
}
