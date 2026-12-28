//! The SFTP client against a server of our own on 127.0.0.1 (support/sftpd.rs), and, when asked
//! for, against a real OpenSSH server (`scripts/sftp-openssh-test.sh`).

#[path = "support/sftpd.rs"]
mod sftpd;

use catamaran_core::file_ops::{Answer, Conflict, ErrorKind, Job, OpError, Overwrite, Progress, Summary};
use catamaran_core::ftp::ops::{self, Remote};
use catamaran_core::ftp::{Fail, Protocol, Server, Session};
use russh::keys::ssh_key::LineEnding;
use russh::keys::{Algorithm, HashAlg, PrivateKey};
use sftpd::{Manner, Sftpd};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("catamaran-sftp-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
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

fn login(d: &Sftpd) -> Server {
    Server {
        protocol: Protocol::Sftp,
        host: "127.0.0.1".into(),
        port: d.port,
        user: "me".into(),
        password: "secret".into(),
        trusted: Some(d.fingerprint.clone()),
        retries: 3,
        delay: 0,
        stall: 5,
        ..Server::default()
    }
}

fn connect(server: Server) -> Result<Session, Fail> {
    Session::connect(server, &AtomicBool::new(false), &mut |_, _| {})
}

fn open(server: Server) -> Session {
    connect(server).unwrap_or_else(|e| panic!("{e:?}"))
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

fn date(p: &Path) -> u64 {
    fs::metadata(p).unwrap().modified().unwrap().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

#[test]
fn folders_come_and_go() {
    let t = Scratch::new();
    let d = Sftpd::start(&t.server(), Manner::default());
    let here = t.here();
    let mut s = open(login(&d));
    assert_eq!(names(&mut s, "/pub"), ["a.txt", "sub/"]);
    assert_eq!(names(&mut s, "/pub/sub"), ["big.bin"]);
    let done = run(Overwrite::Ask, Answer::Cancel, |job| ops::download(&mut s, &[remote("/pub", true)], &here, None, false, job));
    assert_eq!((done.files, done.dirs, done.errors), (3, 2, vec![]), "{:?}", d.seen.lock().unwrap());
    assert_eq!(fs::read(here.join("pub/sub/big.bin")).unwrap(), big());
    assert_eq!(date(&here.join("pub/a.txt")), 1_600_000_000, "the date came along");
    let done = run(Overwrite::Ask, Answer::Cancel, |job| ops::upload(&mut s, &[here.join("pub").display().to_string()], "/", Some("copy of é"), false, job));
    assert_eq!((done.files, done.dirs, done.errors), (3, 2, vec![]));
    assert_eq!(fs::read(d.root.join("copy of é/sub/big.bin")).unwrap(), big());
    assert_eq!(date(&d.root.join("copy of é/a.txt")), 1_600_000_000, "and went back");
    let done = run(Overwrite::Ask, Answer::Cancel, |job| ops::delete(&mut s, &[remote("/copy of é", true)], job));
    assert_eq!((done.files, done.dirs, done.errors), (3, 2, vec![]));
    assert!(!d.root.join("copy of é").exists());
    s.close();
}

#[test]
fn the_servers_key_must_be_known() {
    let t = Scratch::new();
    let d = Sftpd::start(&t.server(), Manner::default());
    let Err(Fail::Certificate { fingerprint, reason }) = connect(Server { trusted: None, ..login(&d) }) else { panic!("an unknown server was accepted") };
    assert_eq!(fingerprint, d.fingerprint);
    assert!(fingerprint.starts_with("SHA256:") && reason.contains("isn't known yet"), "{fingerprint}: {reason}");
    let Err(Fail::Certificate { reason, .. }) = connect(Server { trusted: Some("SHA256:another".into()), ..login(&d) }) else { panic!("a changed key was accepted") };
    assert!(reason.starts_with("WARNING"), "{reason}");
    assert_eq!(d.saw("password") + d.saw("key"), 0, "a stranger got no login");
    // The window keeps the fingerprint and connects again.
    let mut s = open(Server { trusted: Some(fingerprint), ..login(&d) });
    assert_eq!(names(&mut s, "/"), ["pub/"]);
}

#[test]
fn a_broken_transfer_goes_on_where_it_stopped() {
    let t = Scratch::new();
    let manner = Manner { break_after: Some(100_000), ..Manner::default() };
    let d = Sftpd::start(&t.server(), manner.clone());
    let mut s = open(login(&d));
    let item = remote("/pub/sub/big.bin", false);
    let done = run(Overwrite::Ask, Answer::Cancel, |job| ops::download(&mut s, &[item], &t.here(), None, false, job));
    assert_eq!((done.files, done.bytes, done.errors), (1, 300_000, vec![]), "{:?}", d.seen.lock().unwrap());
    assert_eq!(fs::read(t.here().join("big.bin")).unwrap(), big());
    assert_eq!(d.saw("password"), 2, "logged in again");
    assert_eq!(d.saw("read 0"), 1, "and not from the start again: {:?}", d.seen.lock().unwrap());

    let d = Sftpd::start(&t.server(), manner);
    let mut s = open(login(&d));
    let done = run(Overwrite::Ask, Answer::Cancel, |job| ops::upload(&mut s, &[t.here().join("big.bin").display().to_string()], "/", None, true, job));
    assert_eq!((done.files, done.bytes, done.errors), (1, 300_000, vec![]), "{:?}", d.seen.lock().unwrap());
    assert_eq!(fs::read(t.server().join("big.bin")).unwrap(), big());
    assert_eq!(d.saw("password"), 2);
    assert_eq!(d.saw("write 0"), 1, "{:?}", d.seen.lock().unwrap());
    assert!(!t.here().join("big.bin").exists(), "moved");
}

#[test]
fn clashes_are_asked() {
    let t = Scratch::new();
    let d = Sftpd::start(&t.server(), Manner::default());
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
    assert_eq!(fs::read(&theirs).unwrap(), b"mine", "a shorter file replaces a longer one whole");
    let done = run(Overwrite::Ask, Answer::Skip, |job| ops::download(&mut s, &[remote("/pub/a.txt", false)], &t.here(), None, true, job));
    assert_eq!((done.skipped, done.incomplete), (1, vec!["/pub/a.txt".to_string()]));
    assert!(theirs.exists(), "a skipped file isn't moved away");
}

#[test]
fn the_small_commands() {
    let t = Scratch::new();
    let d = Sftpd::start(&t.server(), Manner::default());
    // Text mode is FTP's: here every file stays as it is.
    let mut s = open(Server { text: vec!["txt".into()], ..login(&d) });
    fs::write(t.here().join("n.txt"), "a\nb\r\n").unwrap();
    let source = [t.here().join("n.txt").display().to_string()];
    run(Overwrite::Ask, Answer::Cancel, |job| ops::upload(&mut s, &source, "/", None, false, job));
    assert_eq!(fs::read(t.server().join("n.txt")).unwrap(), b"a\nb\r\n");
    let no = AtomicBool::new(false);
    assert_eq!(s.run(&no, |c| c.home()).unwrap(), "/");
    s.run(&no, |c| c.make_folder("/new")).unwrap();
    s.run(&no, |c| c.rename("/n.txt", "/new/m.txt")).unwrap();
    assert!(t.server().join("new/m.txt").exists());
    assert_eq!(s.run(&no, |c| c.size("/pub/a.txt")).unwrap(), 10);
    // What the server refuses is told without a number, which only FTP has.
    let full = OpError::from(s.run(&no, |c| c.delete_folder("/new")).unwrap_err());
    assert_eq!((full.kind, full.message.as_str()), (ErrorKind::Other, "The server refused: Failure"));
    let missing = OpError::from(s.run(&no, |c| c.size("/nothing")).unwrap_err());
    assert_eq!(missing.kind, ErrorKind::NotFound, "{}", missing.message);
    assert!(s.run(&no, |c| c.list("/../..", &no)).is_err());
    let path = ops::temp_copy(&mut s, &remote("/pub/a.txt", false), &no, &mut |_| {}).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"one\r\ntwo\r\n");
    fs::remove_dir_all(Path::new(&path).parent().unwrap()).unwrap();
    assert_eq!(names(&mut s, "/pub/sub"), ["big.bin"]);
    s.show_hidden(true);
    assert_eq!(names(&mut s, "/pub/sub"), [".hidden", "big.bin"]);
    // A link to a folder is a folder to go into; one that leads nowhere is a file.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(t.server().join("pub/sub"), t.server().join("to-sub")).unwrap();
        std::os::unix::fs::symlink(t.server().join("gone"), t.server().join("to-nothing")).unwrap();
        let all = s.run(&no, |c| c.list("/", &no)).unwrap();
        let link = |name: &str| all.iter().find(|i| i.name == name).map(|i| (i.link, i.is_dir));
        assert_eq!((link("to-sub"), link("to-nothing"), link("pub")), (Some((true, true)), Some((true, false)), Some((false, true))));
    }
    // The server hung up in between (they close idle connections): nobody notices.
    let logins = d.saw("password");
    d.hang_up();
    assert_eq!(names(&mut s, "/new"), ["m.txt"]);
    assert_eq!(d.saw("password"), logins + 1);
    // And so after our own goodbye.
    s.close();
    assert_eq!(names(&mut s, "/new"), ["m.txt"]);
}

/// The app calls from the threads that its own async runtime keeps for blocking work, and from
/// a different one each time.
#[test]
fn from_the_threads_of_another_runtime() {
    let t = Scratch::new();
    let d = Sftpd::start(&t.server(), Manner::default());
    let server = login(&d);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let mut s = tokio::task::spawn_blocking(move || open(server)).await.unwrap();
        // Enough threads at once that the next call gets another one.
        let others: Vec<_> = (0..4).map(|_| tokio::task::spawn_blocking(|| std::thread::sleep(Duration::from_millis(200)))).collect();
        let (mut s, listed) = tokio::task::spawn_blocking(move || {
            let listed = names(&mut s, "/pub");
            (s, listed)
        })
        .await
        .unwrap();
        assert_eq!(listed, ["a.txt", "sub/"]);
        for other in others {
            other.await.unwrap();
        }
        // The connection ends on such a thread too, and with the runtime still running.
        tokio::task::spawn_blocking(move || {
            s.close();
            drop(s);
        })
        .await
        .unwrap();
    });
}

#[test]
fn logins() {
    let t = Scratch::new();
    let d = Sftpd::start(&t.server(), Manner::default());
    let log = t.0.join("ftp.log");
    let wrong = Server { password: "guess".into(), log: Some(log.display().to_string()), ..login(&d) };
    let Err(e) = connect(wrong) else { panic!("let in") };
    let e = OpError::from(e);
    assert_eq!(e.kind, ErrorKind::Password, "{}", e.message);
    let written = fs::read_to_string(&log).unwrap();
    assert!(written.contains("(SFTP)") && !written.contains("guess"), "{written}");
    // No password: the window asks for one (this PC's own keys, if it has any, are not this server's).
    let Err(e) = connect(Server { password: String::new(), ..login(&d) }) else { panic!("let in") };
    assert_eq!(OpError::from(e).kind, ErrorKind::Password);
    // Nobody there: as many attempts as asked for, then an error.
    let mut waits = 0;
    let gone = { std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port() };
    assert!(Session::connect(Server { port: gone, retries: 2, ..login(&d) }, &AtomicBool::new(false), &mut |_, _| waits += 1).is_err());
    assert_eq!(waits, 1);
}

#[test]
fn a_key_file_logs_in() {
    let t = Scratch::new();
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let plain = t.0.join("id_plain");
    fs::write(&plain, key.to_openssh(LineEnding::LF).unwrap().as_bytes()).unwrap();
    let locked = t.0.join("id_locked");
    fs::write(&locked, key.encrypt(&mut rand::rng(), "open sesame").unwrap().to_openssh(LineEnding::LF).unwrap().as_bytes()).unwrap();
    let d = Sftpd::start(&t.server(), Manner { key: Some(key.fingerprint(HashAlg::Sha256).to_string()), no_password: true, ..Manner::default() });
    let with = |file: &Path, password: &str| Server { key_file: file.display().to_string(), password: password.into(), ..login(&d) };

    let mut s = open(with(&plain, ""));
    assert_eq!(names(&mut s, "/pub"), ["a.txt", "sub/"]);
    assert_eq!(d.saw("password"), 0);
    // A key with a passphrase: the connection's password opens it.
    let Err(e) = connect(with(&locked, "")) else { panic!("opened without its passphrase") };
    let e = OpError::from(e);
    assert!(e.kind == ErrorKind::Password && e.message.contains("passphrase"), "{}", e.message);
    let Err(e) = connect(with(&locked, "guess")) else { panic!("opened with a wrong passphrase") };
    assert_eq!(OpError::from(e).kind, ErrorKind::Password);
    let mut s = open(with(&locked, "open sesame"));
    assert_eq!(names(&mut s, "/pub"), ["a.txt", "sub/"]);
    // A key the server doesn't know, and a file that is no key.
    let other = t.0.join("id_other");
    fs::write(&other, PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap().to_openssh(LineEnding::LF).unwrap().as_bytes()).unwrap();
    let Err(e) = connect(with(&other, "")) else { panic!("let in") };
    let e = OpError::from(e);
    assert!(e.kind == ErrorKind::Password && e.message.contains("id_other"), "{}", e.message);
    let Err(e) = connect(with(&t.server().join("pub/a.txt"), "")) else { panic!("let in") };
    assert!(OpError::from(e).message.contains("can't be used"));
    let Err(e) = connect(with(&t.0.join("nothing"), "")) else { panic!("let in") };
    assert!(OpError::from(e).message.contains("can't be used"));
}

/// By hand, against any server that lets you read: its address in CATAMARAN_SFTP_SERVER
/// (host:port), the user and the password in CATAMARAN_SFTP_USER and CATAMARAN_SFTP_PASSWORD.
/// It lists the folder the server begins in and fetches the smallest file there.
/// `cargo test -p catamaran-core --test sftp -- --ignored --nocapture a_server_to_read_from`
#[test]
#[ignore]
fn a_server_to_read_from() {
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    let (host, port) = var("CATAMARAN_SFTP_SERVER").rsplit_once(':').map(|(h, p)| (h.to_string(), p.parse().unwrap())).unwrap();
    let server = Server { protocol: Protocol::Sftp, host, port, user: var("CATAMARAN_SFTP_USER"), password: var("CATAMARAN_SFTP_PASSWORD"), retries: 1, stall: 20, ..Server::default() };
    let Err(Fail::Certificate { fingerprint, reason }) = connect(server.clone()) else { panic!("an unknown server was accepted") };
    println!("{fingerprint}: {reason}");
    let mut s = open(Server { trusted: Some(fingerprint), ..server });
    let no = AtomicBool::new(false);
    let home = s.run(&no, |c| c.home()).unwrap();
    let all = s.run(&no, |c| c.list(&home, &no)).unwrap();
    println!("{home}: {:?}", all.iter().map(|i| format!("{}{} {}", i.name, if i.is_dir { "/" } else { "" }, i.size)).collect::<Vec<_>>());
    let Some(small) = all.iter().filter(|i| !i.is_dir).min_by_key(|i| i.size) else { return };
    let t = Scratch::new();
    let item = Remote { path: format!("{}/{}", home.trim_end_matches('/'), small.name), is_dir: false, size: small.size, modified: small.modified };
    let done = run(Overwrite::Ask, Answer::Cancel, |job| ops::download(&mut s, &[item], &t.here(), None, false, job));
    assert_eq!((done.files, done.errors), (1, vec![]));
    assert_eq!(fs::metadata(t.here().join(&small.name)).unwrap().len(), small.size);
    println!("fetched {} ({} bytes)", small.name, small.size);
    s.close();
}

/// Against a real OpenSSH server, which `scripts/sftp-openssh-test.sh` starts: the address in
/// CATAMARAN_SFTP_SERVER (host:port), the user in CATAMARAN_SFTP_USER, a key file that logs in
/// in CATAMARAN_SFTP_KEY (its passphrase, if it has one, in CATAMARAN_SFTP_PASSPHRASE), and an
/// empty folder on the server to work in, as the server names it and as this computer does, in
/// CATAMARAN_SFTP_DIR and CATAMARAN_SFTP_DIR_HERE.
#[test]
#[ignore]
fn a_real_openssh_server() {
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    let (host, port) = var("CATAMARAN_SFTP_SERVER").rsplit_once(':').map(|(h, p)| (h.to_string(), p.parse().unwrap())).unwrap();
    let (dir, there) = (var("CATAMARAN_SFTP_DIR"), PathBuf::from(var("CATAMARAN_SFTP_DIR_HERE")));
    let password = std::env::var("CATAMARAN_SFTP_PASSPHRASE").unwrap_or_default();
    let server = Server { protocol: Protocol::Sftp, host, port, user: var("CATAMARAN_SFTP_USER"), key_file: var("CATAMARAN_SFTP_KEY"), password, retries: 1, stall: 20, ..Server::default() };
    let t = Scratch::new();

    let Err(Fail::Certificate { fingerprint, reason }) = connect(server.clone()) else { panic!("an unknown server was accepted") };
    println!("{fingerprint}: {reason}");
    let Err(e) = connect(Server { key_file: t.server().join("pub/a.txt").display().to_string(), trusted: Some(fingerprint.clone()), ..server.clone() }) else { panic!("let in") };
    println!("{}", OpError::from(e).message);
    let mut s = open(Server { trusted: Some(fingerprint), ..server });
    let no = AtomicBool::new(false);
    println!("home: {}", s.run(&no, |c| c.home()).unwrap());
    assert_eq!(names(&mut s, &dir), [] as [&str; 0]);

    let done = run(Overwrite::Ask, Answer::Cancel, |job| ops::upload(&mut s, &[t.server().join("pub").display().to_string()], &dir, Some("copy of é"), false, job));
    assert_eq!((done.files, done.dirs, done.errors), (3, 2, vec![]));
    assert_eq!(fs::read(there.join("copy of é/sub/big.bin")).unwrap(), big());
    assert_eq!(date(&there.join("copy of é/a.txt")), 1_600_000_000);
    assert_eq!(names(&mut s, &format!("{dir}/copy of é")), ["a.txt", "sub/"]);
    assert_eq!(names(&mut s, &format!("{dir}/copy of é/sub")), ["big.bin"]);
    let item = Remote { path: format!("{dir}/copy of é"), is_dir: true, size: 0, modified: None };
    let done = run(Overwrite::Ask, Answer::Cancel, |job| ops::download(&mut s, std::slice::from_ref(&item), &t.here(), None, false, job));
    assert_eq!((done.files, done.dirs, done.errors), (3, 2, vec![]));
    assert_eq!(fs::read(t.here().join("copy of é/sub/big.bin")).unwrap(), big());
    assert_eq!(date(&t.here().join("copy of é/a.txt")), 1_600_000_000);

    s.run(&no, |c| c.rename(&format!("{dir}/copy of é/a.txt"), &format!("{dir}/b.txt"))).unwrap();
    assert_eq!(s.run(&no, |c| c.size(&format!("{dir}/b.txt"))).unwrap(), 10);
    let missing = OpError::from(s.run(&no, |c| c.size(&format!("{dir}/nothing"))).unwrap_err());
    assert_eq!(missing.kind, ErrorKind::NotFound, "{}", missing.message);
    let full = OpError::from(s.run(&no, |c| c.delete_folder(&format!("{dir}/copy of é"))).unwrap_err());
    println!("{}", full.message);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(there.join("copy of é"), there.join("link")).unwrap();
        let all = s.run(&no, |c| c.list(&dir, &no)).unwrap();
        assert!(all.iter().any(|i| i.name == "link" && i.link && i.is_dir), "a link to a folder");
        fs::remove_file(there.join("link")).unwrap();
    }
    let items = [item, Remote { path: format!("{dir}/b.txt"), is_dir: false, size: 10, modified: None }];
    let done = run(Overwrite::Ask, Answer::Cancel, |job| ops::delete(&mut s, &items, job));
    assert_eq!((done.files, done.dirs, done.errors), (3, 2, vec![]));
    assert_eq!(names(&mut s, &dir), [] as [&str; 0]);
    s.close();
}
