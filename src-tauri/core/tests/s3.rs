//! The S3 client against a store of our own on 127.0.0.1 (support/s3d.rs), which checks the
//! signature of every request.

#[allow(dead_code)]
#[path = "support/ftpd.rs"]
mod ftpd;
#[path = "support/s3d.rs"]
mod s3d;

use catamaran_core::file_ops::{Answer, Conflict, ErrorKind, Job, OpError, Overwrite, Progress, Summary};
use catamaran_core::ftp::ops::{self, Remote};
use catamaran_core::ftp::{Fail, Protocol, Server, Session};
use s3d::{Manner, S3d};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("catamaran-s3-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn big(len: u32) -> Vec<u8> {
    (0..len).map(|i| (i * 7 % 251) as u8).collect()
}

/// A store with two buckets: one with folders, a name with a space and one that isn't ASCII, a
/// folder's own entry and a hidden file; and an empty one.
fn store(manner: Manner) -> S3d {
    let big = big(300_000);
    S3d::start(
        &[
            ("photos/2026/a b.jpg", b"jpeg"),
            ("photos/2026/big.bin", &big),
            ("photos/2026/trip/", b""),
            ("photos/2026/trip/\u{e9} & co.txt", b"ete"),
            ("photos/top.txt", b"top"),
            ("photos/.hidden", b"h"),
            ("empty/", b""),
        ],
        manner,
    )
}

fn login(d: &S3d) -> Server {
    Server { protocol: Protocol::S3, host: "127.0.0.1".into(), port: d.port, user: s3d::KEY.into(), password: s3d::SECRET.into(), tls: false, retries: 3, delay: 0, stall: 5, ..Server::default() }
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
    Remote { path: path.into(), is_dir, size: 0, modified: None }
}

#[test]
fn buckets_and_folders() {
    // Two names an answer: every list comes in pieces.
    let d = store(Manner { page: 2, ..Manner::default() });
    let mut s = open(login(&d));
    assert_eq!(names(&mut s, "/"), ["empty/", "photos/"]);
    assert_eq!(names(&mut s, "/photos"), ["2026/", "top.txt"]);
    assert_eq!(names(&mut s, "/photos/2026"), ["a b.jpg", "big.bin", "trip/"]);
    assert_eq!(names(&mut s, "/photos/2026/trip/"), ["\u{e9} & co.txt"]);
    assert_eq!(names(&mut s, "/empty"), Vec::<String>::new());
    let cancel = AtomicBool::new(false);
    let items = s.run(&cancel, |c| c.list("/photos/2026", &cancel)).unwrap();
    let file = items.iter().find(|i| i.name == "big.bin").unwrap();
    assert_eq!((file.size, file.is_dir, file.modified), (300_000, false, catamaran_core::ftp::list::stamp("20261201100000")));
    assert_eq!(s.run(&cancel, |c| c.size("/photos/2026/a b.jpg")).unwrap(), 4);
    assert!(matches!(s.run(&cancel, |c| c.size("/photos/none")), Err(Fail::Refused { code: 2, .. })));
    let Err(e) = s.run(&cancel, |c| c.list("/nowhere", &cancel)) else { panic!("a bucket that isn't there") };
    assert_eq!(OpError::from(e).kind, ErrorKind::NotFound);
    // Hidden names show when they are asked for.
    let mut s = open(Server { hidden: true, ..login(&d) });
    assert_eq!(names(&mut s, "/photos"), [".hidden", "2026/", "top.txt"]);
    assert_eq!(d.unsigned.load(Ordering::SeqCst), 0, "{:?}", d.seen.lock().unwrap());
}

#[test]
fn folders_come_and_go() {
    let (t, d) = (Scratch::new(), store(Manner::default()));
    let mut s = open(login(&d));
    let done = run(|job| ops::download(&mut s, &[remote("/photos/2026", true)], &t.0, None, false, job));
    assert_eq!((done.files, done.dirs, done.errors), (3, 2, vec![]), "{:?}", d.seen.lock().unwrap());
    assert_eq!(fs::read(t.0.join("2026/big.bin")).unwrap(), big(300_000));
    assert_eq!(fs::read_to_string(t.0.join("2026/trip/\u{e9} & co.txt")).unwrap(), "ete");
    // Up again into the empty bucket under another name: the folders get entries of their own.
    let done = run(|job| ops::upload(&mut s, &[t.0.join("2026").display().to_string()], "/empty", Some("copy of 2026"), false, job));
    assert_eq!((done.files, done.dirs, done.errors), (3, 2, vec![]), "{:?}", d.seen.lock().unwrap());
    assert_eq!(d.names("empty"), ["copy of 2026/", "copy of 2026/a b.jpg", "copy of 2026/big.bin", "copy of 2026/trip/", "copy of 2026/trip/\u{e9} & co.txt"]);
    assert_eq!(d.file("empty", "copy of 2026/big.bin").unwrap(), big(300_000));
    assert_eq!(names(&mut s, "/empty/copy of 2026"), ["a b.jpg", "big.bin", "trip/"]);
    let done = run(|job| ops::delete(&mut s, &[remote("/empty/copy of 2026", true)], job));
    assert_eq!((done.files, done.dirs, done.errors), (3, 2, vec![]));
    assert_eq!(d.names("empty"), Vec::<String>::new());
    assert_eq!(d.unsigned.load(Ordering::SeqCst), 0, "{:?}", d.seen.lock().unwrap());
}

#[test]
fn a_big_file_goes_in_parts() {
    // Twice the store is too busy for a part: it is sent again.
    let (t, d) = (Scratch::new(), store(Manner { busy: 2, ..Manner::default() }));
    let bytes = big(20 << 20);
    fs::write(t.0.join("film.bin"), &bytes).unwrap();
    let mut s = open(login(&d));
    let done = run(|job| ops::upload(&mut s, &[t.0.join("film.bin").display().to_string()], "/empty", None, false, job));
    assert_eq!((done.files, done.bytes, done.errors), (1, 20 << 20, vec![]), "{:?}", d.seen.lock().unwrap());
    assert!(d.file("empty", "film.bin").unwrap() == bytes);
    assert_eq!((d.saw("POST /empty/film.bin?uploads"), d.saw("PUT /empty/film.bin?partNumber="), d.saw("POST /empty/film.bin?uploadId=")), (1, 3 + 2, 1));
    assert!(d.store.lock().unwrap().uploads.is_empty());

    // A store that stays busy: the upload gives up, and takes its parts away again.
    let d = store(Manner { busy: 100, ..Manner::default() });
    let mut s = open(Server { retries: 1, ..login(&d) });
    let cancel = AtomicBool::new(false);
    let (mut report, mut ask) = (|_: &Progress| {}, |_: &Conflict| Answer::Cancel);
    let mut job = Job::new(Overwrite::Ask, &cancel, &mut report, &mut ask);
    let failed = ops::upload(&mut s, &[t.0.join("film.bin").display().to_string()], "/empty", None, false, &mut job);
    let done = job.finish();
    assert!(failed.is_err() || !done.errors.is_empty(), "{:?}", d.seen.lock().unwrap());
    assert_eq!(d.saw("DELETE /empty/film.bin?uploadId="), 1, "{:?}", d.seen.lock().unwrap());
    assert!(d.store.lock().unwrap().uploads.is_empty() && d.file("empty", "film.bin").is_none());
}

#[test]
fn a_broken_download_goes_on_where_it_stopped() {
    let (t, d) = (Scratch::new(), store(Manner { break_after: Some(100_000), ..Manner::default() }));
    let mut s = open(login(&d));
    let done = run(|job| ops::download(&mut s, &[remote("/photos/2026/big.bin", false)], &t.0, None, false, job));
    assert_eq!((done.files, done.bytes, done.errors), (1, 300_000, vec![]), "{:?}", d.seen.lock().unwrap());
    assert_eq!(fs::read(t.0.join("big.bin")).unwrap(), big(300_000));
    assert_eq!(d.saw("GET /photos/2026/big.bin [bytes=100000-]"), 1, "{:?}", d.seen.lock().unwrap());
}

#[test]
fn renaming_is_copying() {
    let d = store(Manner { page: 2, ..Manner::default() });
    let mut s = open(login(&d));
    let cancel = AtomicBool::new(false);
    s.run(&cancel, |c| c.rename("/photos/top.txt", "/photos/2026/first.txt")).unwrap();
    assert_eq!(d.file("photos", "2026/first.txt").unwrap(), b"top");
    assert!(d.file("photos", "top.txt").is_none());
    // A folder: every name under it, into the other bucket.
    s.run(&cancel, |c| c.rename("/photos/2026", "/empty/old")).unwrap();
    assert_eq!(d.names("empty"), ["old/a b.jpg", "old/big.bin", "old/first.txt", "old/trip/", "old/trip/\u{e9} & co.txt"]);
    assert_eq!(d.names("photos"), [".hidden"]);
    // Never over something that is there.
    s.run(&cancel, |c| c.make_folder("/empty/new")).unwrap();
    for (from, to) in [("/empty/old/a b.jpg", "/empty/old/big.bin"), ("/empty/old/a b.jpg", "/empty/old/trip"), ("/empty/new", "/empty/old"), ("/empty/nothing", "/empty/x")] {
        assert!(matches!(s.run(&cancel, |c| c.rename(from, to)), Err(Fail::Refused { .. })), "{from} -> {to}");
    }
    assert_eq!(d.names("empty").len(), 6);
    // A folder that still holds something stays.
    assert!(matches!(s.run(&cancel, |c| c.delete_folder("/empty/old")), Err(Fail::Refused { .. })));
    s.run(&cancel, |c| c.delete_folder("/empty/new")).unwrap();
    // Beside the buckets a new folder is a new bucket, if the store likes its name; and only an
    // empty bucket can go.
    s.run(&cancel, |c| c.make_folder("/another")).unwrap();
    assert_eq!(names(&mut s, "/"), ["another/", "empty/", "photos/"]);
    let Err(e) = s.run(&cancel, |c| c.make_folder("/Not A Name")) else { panic!("a bucket with spaces") };
    assert!(OpError::from(e).message.contains("InvalidBucketName"));
    assert!(matches!(s.run(&cancel, |c| c.delete_folder("/empty")), Err(Fail::Refused { .. })));
    s.run(&cancel, |c| c.delete_folder("/another")).unwrap();
    assert_eq!(names(&mut s, "/"), ["empty/", "photos/"]);
    assert!(matches!(s.run(&cancel, |c| c.rename("/empty", "/full")), Err(Fail::Refused { .. })));
    assert_eq!(d.unsigned.load(Ordering::SeqCst), 0, "{:?}", d.seen.lock().unwrap());
}

#[test]
fn keys_and_regions() {
    let d = store(Manner::default());
    let no = AtomicBool::new(false);
    // A wrong secret key: the signature isn't the store's, which is a wrong login.
    for wrong in [Server { password: "guess".into(), ..login(&d) }, Server { user: "nobody".into(), ..login(&d) }, Server { password: String::new(), ..login(&d) }] {
        let Err(e) = Session::connect(wrong, &no, &mut |_, _| {}) else { panic!("let in") };
        assert_eq!(OpError::from(e).kind, ErrorKind::Password);
    }
    // The conversation is written down, the secret key never.
    let t = Scratch::new();
    let log = t.0.join("s3.log");
    let mut s = open(Server { log: Some(log.display().to_string()), ..login(&d) });
    assert_eq!(names(&mut s, "/empty"), Vec::<String>::new());
    let written = fs::read_to_string(&log).unwrap();
    assert!(written.contains("> GET /empty?") && !written.contains(s3d::SECRET) && !written.contains("Signature"), "{written}");

    // The store is in another region than the address lets on: it says which, and is asked again.
    let d = store(Manner { region: "eu-test-1", ..Manner::default() });
    let mut s = open(login(&d));
    assert_eq!(names(&mut s, "/photos"), ["2026/", "top.txt"]);
    assert_eq!(names(&mut s, "/empty"), Vec::<String>::new());
    assert_eq!(d.saw("GET /photos?"), 2, "asked twice once, then remembered: {:?}", d.seen.lock().unwrap());
    // Or the connection names the region.
    let mut s = open(Server { region: "eu-test-1".into(), ..login(&d) });
    assert_eq!(names(&mut s, "/"), ["empty/", "photos/"]);

    // A key for one bucket only: no list of buckets, and the bucket itself works.
    let d = store(Manner { one_bucket: true, ..Manner::default() });
    let mut s = open(login(&d));
    let cancel = AtomicBool::new(false);
    let Err(e) = s.run(&cancel, |c| c.list("/", &cancel)) else { panic!("listed the buckets") };
    assert!(OpError::from(e).message.contains("connection's folder"));
    assert_eq!(names(&mut s, "/photos"), ["2026/", "top.txt"]);
}

#[test]
fn not_a_store_and_not_trusted() {
    let no = AtomicBool::new(false);
    // Something else answers at the address (here: an FTP server).
    let t = Scratch::new();
    let other = ftpd::Ftpd::start(&t.0, ftpd::Manner::default());
    let Err(e) = Session::connect(Server { port: other.port, retries: 1, ..login(&store(Manner::default())) }, &no, &mut |_, _| {}) else { panic!("an FTP server as a store") };
    let text = OpError::from(e).message;
    assert!(text.contains("isn't an S3 store"), "{text}");
    // Over TLS the store's certificate must be one that this computer trusts.
    let (config, _) = ftpd::certificate(&["1.2", "1.3"]);
    let d = store(Manner { tls: Some(config), ..Manner::default() });
    let Err(e) = Session::connect(Server { tls: true, retries: 1, ..login(&d) }, &no, &mut |_, _| {}) else { panic!("an untrusted certificate was accepted") };
    let text = OpError::from(e).message;
    assert!(text.contains("doesn't trust the certificate"), "{text}");
    assert_eq!(d.seen.lock().unwrap().len(), 0, "nothing is said to a store that isn't trusted");
}

/// By hand, or by `scripts/s3-minio-test.sh`: a real S3 store. `CATAMARAN_S3_SERVER` (the
/// address, with `:port` if it isn't the usual one), `_KEY`, `_SECRET`, and where needed
/// `_REGION` and `_HTTP=1` (no TLS). The test makes a bucket of its own and deletes it again.
#[test]
#[ignore]
fn a_real_store() {
    let var = |name: &str| std::env::var(format!("CATAMARAN_S3_{name}")).unwrap_or_default();
    let address = var("SERVER");
    let tls = var("HTTP").is_empty();
    let (host, port) = match address.rsplit_once(':') {
        Some((host, port)) => (host.to_string(), port.parse().unwrap()),
        None => (address.clone(), if tls { 443 } else { 80 }),
    };
    let server = Server { protocol: Protocol::S3, host, port, user: var("KEY"), password: var("SECRET"), region: var("REGION"), tls, retries: 2, delay: 1, stall: 30, ..Server::default() };
    let no = AtomicBool::new(false);
    let Err(e) = Session::connect(Server { password: "not the secret".into(), ..server.clone() }, &no, &mut |_, _| {}) else { panic!("a wrong secret key was accepted") };
    assert_eq!(OpError::from(e).kind, ErrorKind::Password);
    let mut s = open(server);
    let cancel = AtomicBool::new(false);
    println!("{} buckets", names(&mut s, "/").len());
    let bucket = format!("catamaran-test-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs());
    let at = format!("/{bucket}");
    s.run(&cancel, |c| c.make_folder(&at)).unwrap();
    assert!(names(&mut s, "/").contains(&format!("{bucket}/")));

    // A folder with twenty small files, names that need encoding, and a file that goes in parts.
    let t = Scratch::new();
    let film = big(20 << 20);
    fs::create_dir_all(t.0.join("up/sub dir")).unwrap();
    for i in 0..20 {
        fs::write(t.0.join(format!("up/{i}.txt")), format!("file {i}")).unwrap();
    }
    fs::write(t.0.join("up/sub dir/\u{e9} & co+1.txt"), "ete").unwrap();
    fs::write(t.0.join("up/sub dir/film.bin"), &film).unwrap();
    let done = run(|job| ops::upload(&mut s, &[t.0.join("up").display().to_string()], &at, None, false, job));
    assert_eq!((done.files, done.dirs, done.errors), (22, 2, vec![]));
    assert_eq!(names(&mut s, &format!("{at}/up")).len(), 21);
    assert_eq!(names(&mut s, &format!("{at}/up/sub dir")), ["film.bin", "\u{e9} & co+1.txt"]);
    assert_eq!(s.run(&cancel, |c| c.size(&format!("{at}/up/sub dir/film.bin"))).unwrap(), 20 << 20);
    let listed = s.run(&cancel, |c| c.list(&format!("{at}/up/sub dir"), &cancel)).unwrap();
    println!("film.bin is dated {:?}", listed.iter().find(|i| i.name == "film.bin").unwrap().modified.map(catamaran_core::ftp::list::to_stamp));

    // Renamed inside the store, back down, compared, and away.
    s.run(&cancel, |c| c.rename(&format!("{at}/up/7.txt"), &format!("{at}/up/seven.txt"))).unwrap();
    s.run(&cancel, |c| c.rename(&format!("{at}/up"), &format!("{at}/moved"))).unwrap();
    assert_eq!(names(&mut s, &at), ["moved/"]);
    let done = run(|job| ops::download(&mut s, &[remote(&format!("{at}/moved"), true)], &t.0, Some("down"), false, job));
    assert_eq!((done.files, done.dirs, done.errors), (22, 2, vec![]));
    assert!(fs::read(t.0.join("down/sub dir/film.bin")).unwrap() == film);
    assert_eq!(fs::read_to_string(t.0.join("down/sub dir/\u{e9} & co+1.txt")).unwrap(), "ete");
    assert_eq!(fs::read_to_string(t.0.join("down/seven.txt")).unwrap(), "file 7");
    assert!(matches!(s.run(&cancel, |c| c.delete_folder(&at)), Err(Fail::Refused { .. })), "a bucket that isn't empty was deleted");
    let done = run(|job| ops::delete(&mut s, &[remote(&format!("{at}/moved"), true)], job));
    assert_eq!((done.files, done.dirs, done.errors), (22, 2, vec![]));
    s.run(&cancel, |c| c.delete_folder(&at)).unwrap();
    assert!(!names(&mut s, "/").contains(&format!("{bucket}/")));
}
