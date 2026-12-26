//! Files > Create Checksum File(s) and Verify Checksums.
//!
//! Formats (one line per file, names relative to the checksum file's folder, `\` between folders):
//! - `.md5`, `.sha1`, `.sha256`, `.sha512`: `<lower-case hex> *<name>` (the `*` marks binary
//!   reading, as md5sum / sha256sum write it). Reading also takes `<hex>  <name>` and the BSD form
//!   `SHA256 (<name>) = <hex>`.
//! - `.sfv`: `; comment` lines, then `<name> <CRC32 in upper-case hex>`.
//!
//! Files are read in 1 MB pieces with progress and cancel through [`Job`].

use crate::file_ops::Job;
use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const CHUNK: usize = 1 << 20;

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Algo {
    Crc32,
    Md5,
    Sha1,
    Sha256,
    Sha512,
}

impl Algo {
    /// The checksum file's extension.
    pub fn ext(self) -> &'static str {
        match self {
            Algo::Crc32 => "sfv",
            Algo::Md5 => "md5",
            Algo::Sha1 => "sha1",
            Algo::Sha256 => "sha256",
            Algo::Sha512 => "sha512",
        }
    }

    /// The algorithm a checksum file holds, from its extension (`.sha` is SHA-1, as older tools wrote it).
    pub fn from_ext(ext: &str) -> Option<Algo> {
        Some(match ext.to_ascii_lowercase().as_str() {
            "sfv" => Algo::Crc32,
            "md5" => Algo::Md5,
            "sha1" | "sha" => Algo::Sha1,
            "sha256" => Algo::Sha256,
            "sha512" => Algo::Sha512,
            _ => return None,
        })
    }

    /// Hex digits in a checksum of this kind.
    fn hex_len(self) -> usize {
        match self {
            Algo::Crc32 => 8,
            Algo::Md5 => 32,
            Algo::Sha1 => 40,
            Algo::Sha256 => 64,
            Algo::Sha512 => 128,
        }
    }

    fn from_bsd_tag(tag: &str) -> Option<Algo> {
        Some(match tag.to_ascii_uppercase().replace('-', "").as_str() {
            "MD5" => Algo::Md5,
            "SHA1" => Algo::Sha1,
            "SHA256" => Algo::Sha256,
            "SHA512" => Algo::Sha512,
            "CRC32" => Algo::Crc32,
            _ => return None,
        })
    }
}

enum Hasher {
    Crc32(crc32fast::Hasher),
    Md5(md5::Md5),
    Sha1(sha1::Sha1),
    Sha256(sha2::Sha256),
    Sha512(sha2::Sha512),
}

impl Hasher {
    fn new(algo: Algo) -> Self {
        match algo {
            Algo::Crc32 => Hasher::Crc32(crc32fast::Hasher::new()),
            Algo::Md5 => Hasher::Md5(md5::Md5::new()),
            Algo::Sha1 => Hasher::Sha1(sha1::Sha1::new()),
            Algo::Sha256 => Hasher::Sha256(sha2::Sha256::new()),
            Algo::Sha512 => Hasher::Sha512(sha2::Sha512::new()),
        }
    }

    fn update(&mut self, data: &[u8]) {
        match self {
            Hasher::Crc32(h) => h.update(data),
            Hasher::Md5(h) => h.update(data),
            Hasher::Sha1(h) => h.update(data),
            Hasher::Sha256(h) => h.update(data),
            Hasher::Sha512(h) => h.update(data),
        }
    }

    /// Lower-case hex (CRC32: 8 digits).
    fn finish(self) -> String {
        match self {
            Hasher::Crc32(h) => format!("{:08x}", h.finalize()),
            Hasher::Md5(h) => hex(&h.finalize()),
            Hasher::Sha1(h) => hex(&h.finalize()),
            Hasher::Sha256(h) => hex(&h.finalize()),
            Hasher::Sha512(h) => hex(&h.finalize()),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// The checksum of one file in lower-case hex, counting its bytes into the job's progress.
/// `Ok(None)` when the job was cancelled meanwhile.
pub fn hash_file(path: &Path, algo: Algo, job: &mut Job) -> io::Result<Option<String>> {
    let mut file = File::open(path)?;
    let mut hasher = Hasher::new(algo);
    let mut buf = vec![0u8; CHUNK];
    loop {
        if job.cancelled() {
            return Ok(None);
        }
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        job.summary.bytes += n as u64;
        job.tick(path);
    }
    Ok(Some(hasher.finish()))
}

/// What ends a line of a checksum file made here. Windows' tools write `\r\n`; `sha256sum -c`
/// and its kin take a `\r` for a part of the file's name.
const LINE_END: &str = if cfg!(windows) { "\r\n" } else { "\n" };

/// A name from a checksum file with this system's separator between folders, so that a file made
/// on the other kind of system can be checked here. (On Unix a `\` that is part of a name is
/// taken for a separator too: such a file is then reported as not found.)
fn local_name(name: &str) -> String {
    if cfg!(windows) {
        name.replace('/', "\\")
    } else {
        name.replace('\\', "/")
    }
}

/// Every file at or below `path`, with its name relative to `base` (this system's separator
/// between folders: `\` on Windows as Total Commander writes it, `/` elsewhere as `sha256sum` does).
fn files_below(path: &Path, base: &Path, out: &mut Vec<(PathBuf, String)>, job: &mut Job) {
    let rel = |p: &Path| {
        let name = p.strip_prefix(base).unwrap_or(p).to_string_lossy().into_owned();
        if cfg!(windows) { name.replace('/', "\\") } else { name }
    };
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => {
            for entry in walkdir::WalkDir::new(path).follow_links(false).sort_by_file_name() {
                match entry {
                    Ok(e) if e.file_type().is_file() => out.push((e.path().to_path_buf(), rel(e.path()))),
                    Ok(_) => {}
                    Err(e) => job.summary.note(format!("{}: {e}", e.path().unwrap_or(path).display())),
                }
            }
        }
        Ok(_) => out.push((path.to_path_buf(), rel(path))),
        Err(e) => job.summary.fail(path, &e),
    }
}

/// What Create Checksum File(s) should write.
#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CreateChecksums {
    /// Files and folders (folders: every file below them).
    pub paths: Vec<String>,
    pub algo: Algo,
    /// One checksum file for everything, at this path; `None`: one next to each file
    /// (`name.ext.md5`), for files given directly.
    pub into: Option<String>,
}

/// Writes the checksum file(s); the summary counts the files hashed. Checksum files themselves
/// (by extension) are left out, so running it twice doesn't hash the first result.
pub fn create_checksums(req: &CreateChecksums, job: &mut Job) {
    let skip_own = |p: &Path| p.extension().and_then(|e| e.to_str()).and_then(Algo::from_ext).is_some();
    match &req.into {
        Some(into) => {
            let into = Path::new(into);
            let base = into.parent().unwrap_or(Path::new(""));
            let mut files = Vec::new();
            for p in &req.paths {
                files_below(Path::new(p), base, &mut files, job);
            }
            files.retain(|(p, _)| !skip_own(p) && p != into);
            let mut lines = Vec::new();
            for (path, name) in files {
                match hash_file(&path, req.algo, job) {
                    Ok(Some(sum)) => {
                        job.summary.files += 1;
                        lines.push(line(req.algo, &sum, &name));
                    }
                    Ok(None) => return,
                    Err(e) => job.summary.fail(&path, &e),
                }
            }
            if !lines.is_empty() {
                write_sum_file(into, req.algo, &lines, job);
            }
        }
        None => {
            for p in &req.paths {
                let path = Path::new(p);
                if fs::metadata(path).map(|m| m.is_dir()).unwrap_or(false) {
                    job.summary.note(format!("{}: one checksum file per file works on files, not folders", path.display()));
                    continue;
                }
                if skip_own(path) {
                    continue;
                }
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                match hash_file(path, req.algo, job) {
                    Ok(Some(sum)) => {
                        job.summary.files += 1;
                        let mut into = path.as_os_str().to_owned();
                        into.push(format!(".{}", req.algo.ext()));
                        write_sum_file(Path::new(&into), req.algo, &[line(req.algo, &sum, &name)], job);
                    }
                    Ok(None) => return,
                    Err(e) => job.summary.fail(path, &e),
                }
            }
        }
    }
}

fn line(algo: Algo, sum: &str, name: &str) -> String {
    match algo {
        Algo::Crc32 => format!("{name} {}", sum.to_ascii_uppercase()),
        _ => format!("{sum} *{name}"),
    }
}

/// Writes the lines with this system's line ends, asking first if the file is there already.
fn write_sum_file(into: &Path, algo: Algo, lines: &[String], job: &mut Job) {
    let crate::file_ops::Decision::Write(target) = job.resolve(&into.display().to_string(), 0, None, into) else {
        return;
    };
    let mut text = String::new();
    if algo == Algo::Crc32 {
        text.push_str("; Made by Catamaran");
        text.push_str(LINE_END);
    }
    for l in lines {
        text.push_str(l);
        text.push_str(LINE_END);
    }
    if let Err(e) = File::create(&target).and_then(|mut f| f.write_all(text.as_bytes())) {
        job.summary.fail(&target, &e);
    }
}

/// One line of a checksum file as read back.
#[derive(Debug, PartialEq, Eq)]
pub struct Expected {
    pub name: String,
    pub algo: Algo,
    pub sum: String,
}

/// Reads the lines of a checksum file; `algo` from its extension when known. Lines that don't
/// parse are left out (and counted in the second value).
pub fn parse_sum_file(text: &str, algo: Option<Algo>) -> (Vec<Expected>, usize) {
    let mut out = Vec::new();
    let mut bad = 0;
    for raw in text.lines() {
        let l = raw.trim_start_matches('\u{feff}').trim();
        if l.is_empty() || l.starts_with(';') || l.starts_with('#') {
            continue;
        }
        if let Some(e) = parse_line(l, algo) {
            out.push(e);
        } else {
            bad += 1;
        }
    }
    (out, bad)
}

fn is_hex(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn by_len(len: usize) -> Option<Algo> {
    [Algo::Crc32, Algo::Md5, Algo::Sha1, Algo::Sha256, Algo::Sha512].into_iter().find(|a| a.hex_len() == len)
}

fn parse_line(l: &str, algo: Option<Algo>) -> Option<Expected> {
    let make = |name: &str, sum: &str, a: Algo| {
        (is_hex(sum) && sum.len() == a.hex_len() && !name.is_empty())
            .then(|| Expected { name: local_name(name), algo: a, sum: sum.to_ascii_lowercase() })
    };
    // BSD form: SHA256 (name) = hex
    if let (Some(open), Some(eq)) = (l.find(" ("), l.rfind(") = ")) {
        if let Some(a) = Algo::from_bsd_tag(&l[..open]) {
            return make(&l[open + 2..eq], l[eq + 4..].trim(), a);
        }
    }
    // SFV: name CRC
    if algo == Some(Algo::Crc32) || (algo.is_none() && l.rsplit_once(' ').is_some_and(|(_, c)| c.len() == 8 && is_hex(c))) {
        let (name, crc) = l.rsplit_once(char::is_whitespace)?;
        return make(name.trim_end(), crc, Algo::Crc32);
    }
    // md5sum form: hex *name / hex  name
    let (sum, rest) = l.split_once(char::is_whitespace)?;
    let name = rest.trim_start().strip_prefix('*').unwrap_or(rest.trim_start());
    let a = algo.or_else(|| by_len(sum.len()))?;
    make(name, sum, a)
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CheckState {
    Ok,
    Bad,
    Missing,
    Error,
}

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CheckRow {
    pub name: String,
    pub state: CheckState,
    /// For `Error`: what went wrong.
    pub note: String,
}

#[derive(Serialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Verification {
    pub ok: u64,
    pub bad: u64,
    pub missing: u64,
    pub errors: u64,
    /// Lines of the checksum files that couldn't be read as a checksum.
    pub unreadable: u64,
    pub cancelled: bool,
    /// Every file that isn't OK, then the OK ones (at most 5000 rows).
    pub rows: Vec<CheckRow>,
}

/// Checks the files listed in each checksum file in `sum_files` (names relative to its folder).
pub fn verify_checksums(sum_files: &[String], job: &mut Job) -> Verification {
    let mut v = Verification::default();
    let mut good = Vec::new();
    for sf in sum_files {
        let sf = Path::new(sf);
        let text = match fs::read(sf) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) => {
                v.errors += 1;
                v.rows.push(CheckRow { name: sf.display().to_string(), state: CheckState::Error, note: crate::file_ops::describe(&e) });
                continue;
            }
        };
        let algo = sf.extension().and_then(|e| e.to_str()).and_then(Algo::from_ext);
        let (lines, bad) = parse_sum_file(&text, algo);
        v.unreadable += bad as u64;
        let base = sf.parent().unwrap_or(Path::new(""));
        for e in lines {
            let path = base.join(&e.name);
            let row = |state, note: String| CheckRow { name: e.name.clone(), state, note };
            match hash_file(&path, e.algo, job) {
                Ok(Some(sum)) if sum == e.sum => {
                    v.ok += 1;
                    good.push(row(CheckState::Ok, String::new()));
                }
                Ok(Some(_)) => {
                    v.bad += 1;
                    v.rows.push(row(CheckState::Bad, "different content".into()));
                }
                Ok(None) => {
                    v.cancelled = true;
                    return v;
                }
                Err(err) if err.kind() == io::ErrorKind::NotFound => {
                    v.missing += 1;
                    v.rows.push(row(CheckState::Missing, "not found".into()));
                }
                Err(err) => {
                    v.errors += 1;
                    v.rows.push(row(CheckState::Error, crate::file_ops::describe(&err)));
                }
            }
            job.summary.files += 1;
        }
    }
    v.rows.extend(good);
    v.rows.truncate(5000);
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_ops::{Answer, Conflict, Overwrite, Progress};
    use std::sync::atomic::AtomicBool;

    fn with_job<T>(f: impl FnOnce(&mut Job) -> T) -> T {
        let cancel = AtomicBool::new(false);
        let mut report = |_: &Progress| {};
        let mut ask = |_: &Conflict| Answer::Overwrite;
        let mut job = Job::new(Overwrite::Ask, &cancel, &mut report, &mut ask);
        f(&mut job)
    }

    fn sum_of(data: &[u8], algo: Algo) -> String {
        let dir = std::env::temp_dir().join(format!("dp-sum-{}-{:?}", std::process::id(), algo));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("f.bin");
        fs::write(&p, data).unwrap();
        let s = with_job(|job| hash_file(&p, algo, job).unwrap().unwrap());
        fs::remove_dir_all(&dir).unwrap();
        s
    }

    #[test]
    fn known_digests() {
        // The usual test vector "abc".
        assert_eq!(sum_of(b"abc", Algo::Crc32), "352441c2");
        assert_eq!(sum_of(b"abc", Algo::Md5), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(sum_of(b"abc", Algo::Sha1), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(sum_of(b"abc", Algo::Sha256), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert!(sum_of(b"abc", Algo::Sha512).starts_with("ddaf35a193617aba"));
        assert_eq!(sum_of(b"", Algo::Md5), "d41d8cd98f00b204e9800998ecf8427e");
    }

    #[test]
    fn parses_the_usual_forms() {
        let md5 = "900150983cd24fb0d6963f7d28e17f72";
        let (v, bad) = parse_sum_file(&format!("{md5} *a b.txt\r\n{md5}  sub/c.txt\n\nnot a line\n"), Some(Algo::Md5));
        assert_eq!(bad, 1);
        assert_eq!(v[0], Expected { name: "a b.txt".into(), algo: Algo::Md5, sum: md5.into() });
        assert_eq!(v[1].name, if cfg!(windows) { "sub\\c.txt" } else { "sub/c.txt" });
        // A file made on the other kind of system: its separator becomes this system's.
        let (v, _) = parse_sum_file(&format!("{md5} *sub\\d\\e.txt\n"), Some(Algo::Md5));
        assert_eq!(Path::new(&v[0].name).components().count(), 3, "{}", v[0].name);
        let (v, _) = parse_sum_file("; comment\nmy file.zip 352441C2\n", Some(Algo::Crc32));
        assert_eq!(v, vec![Expected { name: "my file.zip".into(), algo: Algo::Crc32, sum: "352441c2".into() }]);
        let (v, _) = parse_sum_file(&format!("SHA1 (x.iso) = {}\n", "a9993e364706816aba3e25717850c26c9cd0d89d"), None);
        assert_eq!((v[0].algo, v[0].name.as_str()), (Algo::Sha1, "x.iso"));
        // Unknown extension: the algorithm from the length of the hex.
        let (v, _) = parse_sum_file(&format!("{md5} *q\n"), None);
        assert_eq!(v[0].algo, Algo::Md5);
        // A wrong length for the kind is refused.
        assert_eq!(parse_sum_file("abc *q\n", Some(Algo::Sha256)).1, 1);
    }

    #[test]
    fn create_then_verify_finds_changes() {
        let dir = std::env::temp_dir().join(format!("dp-sums-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("a.txt"), "alpha").unwrap();
        fs::write(dir.join("sub").join("b.txt"), "beta").unwrap();
        fs::write(dir.join("gone.txt"), "x").unwrap();
        for algo in [Algo::Crc32, Algo::Md5, Algo::Sha1, Algo::Sha256, Algo::Sha512] {
            let into = dir.join(format!("all.{}", algo.ext()));
            let req = CreateChecksums {
                paths: ["a.txt", "sub", "gone.txt"].iter().map(|n| dir.join(n).display().to_string()).collect(),
                algo,
                into: Some(into.display().to_string()),
            };
            let sum = with_job(|job| {
                create_checksums(&req, job);
                job.summary.files
            });
            assert_eq!(sum, 3, "{algo:?}");
            let text = fs::read_to_string(&into).unwrap();
            assert!(text.contains(if cfg!(windows) { "sub\\b.txt" } else { "sub/b.txt" }), "{text}");
            assert!(text.ends_with(LINE_END) && text.contains('\r') == cfg!(windows), "{text:?}");
            let v = with_job(|job| verify_checksums(&[into.display().to_string()], job));
            assert_eq!((v.ok, v.bad, v.missing), (3, 0, 0), "{algo:?}");
        }
        // Change one file, remove another: the verification says so (SHA-256 file).
        fs::write(dir.join("a.txt"), "ALPHA").unwrap();
        fs::remove_file(dir.join("gone.txt")).unwrap();
        let v = with_job(|job| verify_checksums(&[dir.join("all.sha256").display().to_string()], job));
        assert_eq!((v.ok, v.bad, v.missing), (1, 1, 1));
        assert_eq!(v.rows[0].state, CheckState::Bad);
        assert_eq!(v.rows.last().unwrap().state, CheckState::Ok);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn one_file_per_file_and_skips_checksum_files() {
        let dir = std::env::temp_dir().join(format!("dp-sums1-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.iso"), "abc").unwrap();
        fs::write(dir.join("old.md5"), "x").unwrap();
        let req = CreateChecksums {
            paths: vec![dir.join("a.iso").display().to_string(), dir.join("old.md5").display().to_string()],
            algo: Algo::Md5,
            into: None,
        };
        with_job(|job| create_checksums(&req, job));
        assert_eq!(fs::read_to_string(dir.join("a.iso.md5")).unwrap(), format!("900150983cd24fb0d6963f7d28e17f72 *a.iso{LINE_END}"));
        assert!(!dir.join("old.md5.md5").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
