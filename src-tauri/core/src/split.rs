//! Files > Split File and Combine Files.
//!
//! Split writes `name.001`, `name.002`, … of a chosen size, then `name.crc`: three lines,
//! `filename=<original name>`, `size=<bytes>` and `crc32=<8 hex digits>`, the usual companion
//! file of split tools, so Combine can name the result and check it.
//! Combine starts from any part (or the `.crc` file), joins the parts in order until the next
//! number is missing, and checks size and CRC32 against the `.crc` file when there is one.

use crate::file_ops::{Decision, Job};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const CHUNK: usize = 1 << 20;
/// More parts than this is surely a mistake in the part size.
const MAX_PARTS: u64 = 100_000;

/// `base.001`, `base.002`, … (three digits at least, more after 999).
fn part_path(base: &Path, n: u64) -> PathBuf {
    let mut s = base.as_os_str().to_owned();
    s.push(format!(".{n:03}"));
    PathBuf::from(s)
}

/// Copies `len` bytes (or to the end when `None`) from `from` to `to`, counting them into the
/// job and the CRC. `Ok(false)` when cancelled meanwhile.
fn pump(from: &mut File, to: &mut File, len: Option<u64>, crc: &mut crc32fast::Hasher, buf: &mut [u8], job: &mut Job, shown: &Path) -> io::Result<bool> {
    let mut left = len.unwrap_or(u64::MAX);
    while left > 0 {
        if job.cancelled() {
            return Ok(false);
        }
        let want = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        let n = from.read(&mut buf[..want])?;
        if n == 0 {
            break;
        }
        to.write_all(&buf[..n])?;
        crc.update(&buf[..n]);
        left -= n as u64;
        job.summary.bytes += n as u64;
        job.tick(shown);
    }
    Ok(true)
}

/// Splits `path` into parts of `part_size` bytes in `dest_dir`. The summary counts the parts.
pub fn split_file(path: &Path, dest_dir: &Path, part_size: u64, job: &mut Job) {
    let fail = |job: &mut Job, p: &Path, e: io::Error| job.summary.fail(p, &e);
    let size = match fs::metadata(path) {
        Ok(m) if m.is_dir() => return job.summary.note(format!("{}: Split works on files, not folders", path.display())),
        Ok(m) => m.len(),
        Err(e) => return fail(job, path, e),
    };
    if part_size == 0 {
        return job.summary.note("The part size must be more than 0 bytes".into());
    }
    let parts = size.div_ceil(part_size).max(1);
    if parts > MAX_PARTS {
        return job.summary.note(format!("That would make {parts} parts; choose a larger part size"));
    }
    if parts == 1 {
        return job.summary.note(format!("{} is not larger than one part: nothing to split", path.display()));
    }
    let Some(name) = path.file_name() else { return };
    let base = dest_dir.join(name);
    let mut src = match File::open(path) {
        Ok(f) => f,
        Err(e) => return fail(job, path, e),
    };
    let mut crc = crc32fast::Hasher::new();
    let mut buf = vec![0u8; CHUNK];
    let shown = path.display().to_string();
    for n in 1..=parts {
        let target = part_path(&base, n);
        let Decision::Write(target) = job.resolve(&shown, part_size, None, &target) else {
            return; // a part kept or cancelled: the set would be incomplete
        };
        let mut out = match File::create(&target) {
            Ok(f) => f,
            Err(e) => return fail(job, &target, e),
        };
        match pump(&mut src, &mut out, Some(part_size), &mut crc, &mut buf, job, &target) {
            Ok(true) => job.summary.files += 1,
            Ok(false) => {
                drop(out);
                let _ = fs::remove_file(&target); // half a part is no use
                return;
            }
            Err(e) => return fail(job, &target, e),
        }
    }
    let mut crc_path = base.into_os_string();
    crc_path.push(".crc");
    let crc_path = PathBuf::from(crc_path);
    let text = format!("filename={}\r\nsize={size}\r\ncrc32={:08X}\r\n", name.to_string_lossy(), crc.finalize());
    if let Decision::Write(target) = job.resolve(&shown, text.len() as u64, None, &crc_path) {
        if let Err(e) = fs::write(&target, text) {
            fail(job, &target, e);
        }
    }
}

/// What a `.crc` file says about the original.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct CrcInfo {
    pub filename: Option<String>,
    pub size: Option<u64>,
    pub crc32: Option<u32>,
}

pub fn parse_crc_file(text: &str) -> CrcInfo {
    let mut info = CrcInfo::default();
    for line in text.lines() {
        let Some((key, value)) = line.trim_start_matches('\u{feff}').split_once('=') else { continue };
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            // A name only, never a path: the result goes into the folder the user chose.
            "filename" => {
                let name = value.rsplit(['/', '\\', ':']).next().unwrap_or("").trim();
                info.filename = (!name.is_empty() && name != "." && name != "..").then(|| name.to_string());
            }
            "size" => info.size = value.parse().ok(),
            "crc32" => info.crc32 = u32::from_str_radix(value, 16).ok(),
            _ => {}
        }
    }
    info
}

/// The common start of a set of parts from one of its files: `a.zip.003` or `a.zip.crc` → `a.zip`.
pub fn parts_base(path: &Path) -> Option<PathBuf> {
    let ext = path.extension()?.to_str()?;
    let is_part = ext.len() >= 3 && ext.bytes().all(|b| b.is_ascii_digit());
    (is_part || ext.eq_ignore_ascii_case("crc")).then(|| path.with_extension(""))
}

/// Joins the parts that `path` belongs to into `dest_dir`. The summary counts the parts read.
pub fn combine_files(path: &Path, dest_dir: &Path, job: &mut Job) {
    let Some(base) = parts_base(path) else {
        return job.summary.note(format!("{}: not a part of a split file (name.001, name.002, … or name.crc)", path.display()));
    };
    let mut crc_path = base.clone().into_os_string();
    crc_path.push(".crc");
    let info = fs::read(PathBuf::from(crc_path)).map(|b| parse_crc_file(&String::from_utf8_lossy(&b))).unwrap_or_default();
    let first = part_path(&base, 1);
    if !first.is_file() {
        return job.summary.note(format!("{}: the first part is missing", first.display()));
    }
    let name = info.filename.clone().unwrap_or_else(|| base.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let target = dest_dir.join(&name);
    let Decision::Write(target) = job.resolve(&first.display().to_string(), info.size.unwrap_or(0), None, &target) else {
        return;
    };
    if (1..=MAX_PARTS).map(|n| part_path(&base, n)).take_while(|p| p.is_file()).any(|p| same_file(&p, &target)) {
        return job.summary.note(format!("{}: the result would overwrite one of its own parts", target.display()));
    }
    let mut out = match File::create(&target) {
        Ok(f) => f,
        Err(e) => return job.summary.fail(&target, &e),
    };
    let mut crc = crc32fast::Hasher::new();
    let mut buf = vec![0u8; CHUNK];
    let start = job.summary.bytes;
    for n in 1..=MAX_PARTS {
        let part = part_path(&base, n);
        let mut src = match File::open(&part) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(e) => return job.summary.fail(&part, &e),
        };
        match pump(&mut src, &mut out, None, &mut crc, &mut buf, job, &part) {
            Ok(true) => job.summary.files += 1,
            Ok(false) => {
                drop(out);
                let _ = fs::remove_file(&target);
                return;
            }
            Err(e) => return job.summary.fail(&part, &e),
        }
    }
    let size = job.summary.bytes - start;
    let crc = crc.finalize();
    if let Some(want) = info.size.filter(|&s| s != size) {
        job.summary.note(format!(
            "{}: {size} bytes instead of {want}{}",
            target.display(),
            if size < want { "; a part is missing or too short" } else { "" }
        ));
    } else if let Some(want) = info.crc32.filter(|&c| c != crc) {
        job.summary.note(format!("{}: the CRC32 is {crc:08X} instead of {want:08X}; a part is damaged", target.display()));
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_ops::{Answer, Conflict, Overwrite, Progress};
    use std::sync::atomic::AtomicBool;

    fn with_job<T>(f: impl FnOnce(&mut Job) -> T) -> (T, crate::file_ops::Summary) {
        let cancel = AtomicBool::new(false);
        let mut report = |_: &Progress| {};
        let mut ask = |_: &Conflict| Answer::Overwrite;
        let mut job = Job::new(Overwrite::Ask, &cancel, &mut report, &mut ask);
        let t = f(&mut job);
        (t, job.summary)
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dp-split-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("parts")).unwrap();
        fs::create_dir_all(dir.join("out")).unwrap();
        dir
    }

    #[test]
    fn split_then_combine_gives_the_same_bytes() {
        let dir = scratch("round");
        let data: Vec<u8> = (0..2_500_000u32).map(|i| (i * 7 % 251) as u8).collect();
        fs::write(dir.join("big.bin"), &data).unwrap();
        let (_, s) = with_job(|job| split_file(&dir.join("big.bin"), &dir.join("parts"), 1_000_000, job));
        assert!(s.errors.is_empty(), "{:?}", s.errors);
        assert_eq!(s.files, 3);
        assert_eq!(fs::metadata(dir.join("parts/big.bin.003")).unwrap().len(), 500_000);
        let crc = fs::read_to_string(dir.join("parts/big.bin.crc")).unwrap();
        assert!(crc.starts_with("filename=big.bin\r\nsize=2500000\r\ncrc32="), "{crc}");

        // From the middle part: the result is named from the .crc file and checked.
        let (_, s) = with_job(|job| combine_files(&dir.join("parts/big.bin.002"), &dir.join("out"), job));
        assert!(s.errors.is_empty(), "{:?}", s.errors);
        assert_eq!(s.files, 3);
        assert_eq!(fs::read(dir.join("out/big.bin")).unwrap(), data);

        // A damaged part is reported.
        let mut p2 = fs::read(dir.join("parts/big.bin.002")).unwrap();
        p2[10] ^= 1;
        fs::write(dir.join("parts/big.bin.002"), p2).unwrap();
        let (_, s) = with_job(|job| combine_files(&dir.join("parts/big.bin.crc"), &dir.join("out"), job));
        assert!(s.errors[0].contains("damaged"), "{:?}", s.errors);

        // A missing last part too.
        fs::remove_file(dir.join("parts/big.bin.003")).unwrap();
        let (_, s) = with_job(|job| combine_files(&dir.join("parts/big.bin.001"), &dir.join("out"), job));
        assert!(s.errors[0].contains("missing"), "{:?}", s.errors);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn combines_without_a_crc_file_and_refuses_odd_input() {
        let dir = scratch("nocrc");
        fs::write(dir.join("parts/notes.txt.001"), "hello ").unwrap();
        fs::write(dir.join("parts/notes.txt.002"), "world").unwrap();
        let (_, s) = with_job(|job| combine_files(&dir.join("parts/notes.txt.001"), &dir.join("out"), job));
        assert!(s.errors.is_empty(), "{:?}", s.errors);
        assert_eq!(fs::read_to_string(dir.join("out/notes.txt")).unwrap(), "hello world");

        let (_, s) = with_job(|job| combine_files(&dir.join("parts/notes.txt"), &dir.join("out"), job));
        assert!(s.errors[0].contains("not a part"));
        fs::write(dir.join("small.txt"), "x").unwrap();
        let (_, s) = with_job(|job| split_file(&dir.join("small.txt"), &dir.join("parts"), 10, job));
        assert!(s.errors[0].contains("nothing to split"));
        let (_, s) = with_job(|job| split_file(&dir.join("small.txt"), &dir.join("parts"), 0, job));
        assert!(s.errors[0].contains("more than 0"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_crc_files_safely() {
        let info = parse_crc_file("filename=..\\..\\evil.exe\r\nsize=12\r\ncrc32=0000ABCD\r\n");
        assert_eq!(info, CrcInfo { filename: Some("evil.exe".into()), size: Some(12), crc32: Some(0xABCD) });
        assert_eq!(parts_base(Path::new("C:\\x\\a.zip.017")), Some(PathBuf::from("C:\\x\\a.zip")));
        assert_eq!(parts_base(Path::new("C:\\x\\a.zip.CRC")), Some(PathBuf::from("C:\\x\\a.zip")));
        assert_eq!(parts_base(Path::new("C:\\x\\a.zip.01")), None);
    }
}
