//! What Options adds to every file operation: folder dates and verifying (Copy/Delete), the
//! question before replacing protected files (Misc.), and the log file. `Job::extra` holds it;
//! without it (`Extra::default()`) an operation runs exactly as before.

use crate::oplog::{Logger, LogOptions};
use serde_json::{Map, Value};
use std::fs;
use std::io::{self, Read};
use std::path::Path;

#[derive(Default)]
pub struct Extra {
    /// Copied folders get the date of the original.
    pub folder_dates: bool,
    /// Every copied file is read back from the disk and compared with its source.
    pub verify: bool,
    /// Replacing such a file is asked about, also after "Overwrite all" or without questions.
    pub ask_readonly: bool,
    pub ask_hidden: bool,
    /// The answer for all other protected files of this operation: replace or skip them.
    pub guard_all: Option<bool>,
    pub log: Option<Logger>,
}

impl Extra {
    /// From settings.toml. The second value says why the log file can't be written, if so.
    pub fn from_settings(settings: &Map<String, Value>) -> (Self, Option<String>) {
        let on = |group: &str, key: &str| settings.get(group).and_then(|g| g.get(key)).and_then(Value::as_bool).unwrap_or(false);
        let mut extra = Self {
            folder_dates: on("copy", "folderDates"),
            verify: on("copy", "verify"),
            ask_readonly: on("confirm", "readonly"),
            ask_hidden: on("confirm", "hidden"),
            ..Self::default()
        };
        let mut problem = None;
        if on("log", "on") {
            let options: LogOptions = serde_json::from_value(settings["log"].clone()).unwrap_or_default();
            match Logger::open(options) {
                Ok(logger) => extra.log = Some(logger),
                Err(e) => problem = Some(e),
            }
        }
        (extra, problem)
    }

    /// Why replacing this existing file has to be asked about, or None.
    pub fn guard(&self, existing: &fs::Metadata) -> Option<&'static str> {
        let (readonly, hidden) = (existing.permissions().readonly(), is_hidden(existing));
        match (self.ask_readonly && readonly, self.ask_hidden && hidden) {
            (true, _) => Some("read-only"),
            (_, true) => Some("a hidden or system file"),
            _ => None,
        }
    }
}

#[cfg(windows)]
fn is_hidden(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x6 != 0 // hidden 0x2, system 0x4
}

#[cfg(not(windows))]
fn is_hidden(_meta: &fs::Metadata) -> bool {
    false
}

/// Moves a file or a folder to the Recycle Bin (macOS and Linux: the Trash). On macOS the system
/// itself is asked, not the Finder: asking the Finder makes macOS ask the user first whether
/// Catamaran may control it, starts a script for every file and plays a sound each time. The
/// price: on some macOS versions the Finder then has no "Put Back" for the item, which can
/// still be dragged out of the Trash.
pub fn to_trash(path: &Path) -> Result<(), trash::Error> {
    #[cfg(target_os = "macos")]
    {
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        let mut bin = trash::TrashContext::new();
        bin.set_delete_method(DeleteMethod::NsFileManager);
        bin.delete(path)
    }
    #[cfg(not(target_os = "macos"))]
    {
        trash::delete(path)
    }
}

/// Copies a file with its modified date. Windows' own copy keeps the date. Elsewhere `fs::copy`
/// keeps the permissions only, and a copy dated "now" would look newer than its original to
/// Synchronize Dirs and to "overwrite older".
pub fn copy_with_date(src: &Path, target: &Path) -> io::Result<u64> {
    let bytes = fs::copy(src, target)?;
    #[cfg(unix)]
    if let Ok(when) = fs::metadata(src).and_then(|m| m.modified()) {
        let _ = set_modified(target, when);
    }
    Ok(bytes)
}

/// Sets a file's or a folder's modified date by its path. On Unix the owner may do that to a
/// read-only file and to a folder, and neither can be opened for writing there.
#[cfg(unix)]
pub fn set_modified(path: &Path, when: std::time::SystemTime) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    // Whole seconds and the part of a second after them, also for a moment before 1970.
    let (secs, nanos) = match when.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => (d.as_secs() as i64, d.subsec_nanos() as i64),
        Err(e) => {
            let d = e.duration();
            match d.subsec_nanos() {
                0 => (-(d.as_secs() as i64), 0),
                n => (-(d.as_secs() as i64) - 1, 1_000_000_000 - n as i64),
            }
        }
    };
    // [last read, modified]; the first is left as it is.
    let mut times: [libc::timespec; 2] = unsafe { std::mem::zeroed() };
    times[0].tv_nsec = libc::UTIME_OMIT as _;
    times[1].tv_sec = secs as _;
    times[1].tv_nsec = nanos as _;
    match unsafe { libc::utimensat(libc::AT_FDCWD, name.as_ptr(), times.as_ptr(), 0) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Gives `target` the modified date of `from` (a folder's metadata read before copying).
pub fn keep_folder_date(target: &Path, from: &fs::Metadata) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_WRITE_ATTRIBUTES, and FILE_FLAG_BACKUP_SEMANTICS, which opens folders.
        options.access_mode(0x100).custom_flags(0x0200_0000);
    }
    #[cfg(not(windows))]
    options.read(true);
    options.open(target)?.set_times(fs::FileTimes::new().set_modified(from.modified()?))
}

const CHUNK: usize = 1 << 20;
const SECTOR: usize = 4096;

/// Whether both files hold the same bytes. The copy is read past Windows' cache, so what is
/// compared is what the disk has. `go_on` is called for each MB; false stops (Ok(None)).
pub fn same_contents(source: &Path, copy: &Path, mut go_on: impl FnMut() -> bool) -> io::Result<Option<bool>> {
    let mut a = fs::File::open(source)?;
    let mut b = open_uncached(copy).or_else(|_| fs::File::open(copy))?;
    let mut left = vec![0u8; CHUNK];
    // Reading past the cache needs a buffer that starts at a sector's boundary.
    let mut right = vec![0u8; CHUNK + SECTOR];
    let start = right.as_ptr().align_offset(SECTOR);
    let right = &mut right[start..start + CHUNK];
    loop {
        if !go_on() {
            return Ok(None);
        }
        let n = fill(&mut a, &mut left)?;
        if n != fill(&mut b, right)? || left[..n] != right[..n] {
            return Ok(Some(false));
        }
        if n < CHUNK {
            return Ok(Some(true));
        }
    }
}

/// Reads until the buffer is full or the file ends. An unfinished read means the end here: past
/// the cache, Windows allows no further read from a place inside a sector.
fn fill(file: &mut fs::File, buf: &mut [u8]) -> io::Result<usize> {
    let mut done = 0;
    while done < buf.len() {
        match file.read(&mut buf[done..])? {
            0 => break,
            n => done += n,
        }
        if done % SECTOR != 0 {
            break;
        }
    }
    Ok(done)
}

#[cfg(windows)]
fn open_uncached(path: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    fs::OpenOptions::new().read(true).custom_flags(0x2000_0000).open(path) // FILE_FLAG_NO_BUFFERING
}

#[cfg(not(windows))]
fn open_uncached(path: &Path) -> io::Result<fs::File> {
    fs::File::open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_ops::{transfer_items, Answer, Conflict, Job, Mode, Overwrite, Progress, Summary};
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, SystemTime};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("catamaran-extra-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("a")).unwrap();
        fs::create_dir_all(dir.join("b")).unwrap();
        dir
    }

    /// Transfers `a/*` to `b`; the answers are given in turn. Returns what was asked about.
    fn run(dir: &Path, names: &[&str], overwrite: Overwrite, extra: Extra, answers: &[Answer]) -> (Summary, Vec<Conflict>) {
        let cancel = AtomicBool::new(false);
        let mut asked = Vec::new();
        let mut answers = answers.iter().cloned();
        let sources: Vec<String> = names.iter().map(|n| dir.join("a").join(n).display().to_string()).collect();
        let summary = {
            let mut report = |_: &Progress| {};
            let mut ask = |c: &Conflict| {
                asked.push(c.clone());
                answers.next().expect("asked more often than expected")
            };
            let mut job = Job::new(overwrite, &cancel, &mut report, &mut ask);
            job.extra = extra;
            transfer_items(&sources, &dir.join("b"), Mode::Copy, None, &mut job).unwrap();
            job.finish()
        };
        (summary, asked)
    }

    fn set_readonly(path: &Path) {
        let mut p = fs::metadata(path).unwrap().permissions();
        p.set_readonly(true);
        fs::set_permissions(path, p).unwrap();
    }

    #[test]
    fn contents_are_compared_to_the_last_byte() {
        let dir = scratch("verify");
        let (a, b) = (dir.join("a/x"), dir.join("b/x"));
        for size in [0usize, 1, 4095, 4096, 4097, CHUNK, CHUNK + 1, 2 * CHUNK + 5000] {
            let data: Vec<u8> = (0..size).map(|i| (i * 7 % 251) as u8).collect();
            fs::write(&a, &data).unwrap();
            fs::write(&b, &data).unwrap();
            assert_eq!(same_contents(&a, &b, || true).unwrap(), Some(true), "{size}");
            if size > 0 {
                let mut other = data.clone();
                *other.last_mut().unwrap() ^= 1;
                fs::write(&b, &other).unwrap();
                assert_eq!(same_contents(&a, &b, || true).unwrap(), Some(false), "{size}, last byte");
                fs::write(&b, &data[..size - 1]).unwrap();
                assert_eq!(same_contents(&a, &b, || true).unwrap(), Some(false), "{size}, one byte short");
            }
        }
        assert_eq!(same_contents(&a, &b, || false).unwrap(), None);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn copied_folders_keep_their_dates_when_asked() {
        let dir = scratch("dates");
        fs::create_dir_all(dir.join("a/old/deep")).unwrap();
        fs::write(dir.join("a/old/deep/f.txt"), b"x").unwrap();
        let then = fs::Metadata::modified(&fs::metadata(&dir).unwrap()).unwrap() - Duration::from_secs(90_000);
        for sub in ["a/old/deep", "a/old"] {
            let mut o = fs::OpenOptions::new();
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                o.access_mode(0x100).custom_flags(0x0200_0000);
            }
            #[cfg(not(windows))]
            o.read(true);
            o.open(dir.join(sub)).unwrap().set_times(fs::FileTimes::new().set_modified(then)).unwrap();
        }
        let age = |p: &str| SystemTime::now().duration_since(fs::metadata(dir.join(p)).unwrap().modified().unwrap()).unwrap().as_secs();
        run(&dir, &["old"], Overwrite::Skip, Extra { folder_dates: true, verify: true, ..Extra::default() }, &[]);
        assert!(age("b/old") > 80_000 && age("b/old/deep") > 80_000);
        // A folder that was there already keeps its own date; and without the option nothing changes.
        fs::remove_dir_all(dir.join("b/old/deep")).unwrap();
        run(&dir, &["old"], Overwrite::Skip, Extra { folder_dates: true, ..Extra::default() }, &[]);
        assert!(age("b/old") < 80_000 && age("b/old/deep") > 80_000);
        fs::remove_dir_all(dir.join("b/old")).unwrap();
        run(&dir, &["old"], Overwrite::Skip, Extra::default(), &[]);
        assert!(age("b/old") < 80_000);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn protected_files_are_asked_about_even_after_overwrite_all() {
        let dir = scratch("guard");
        let names = ["1.txt", "2.txt", "3.txt", "4.txt"];
        let reset = || {
            for n in names {
                fs::write(dir.join("a").join(n), b"new").unwrap();
                let _ = fs::metadata(dir.join("b").join(n)).map(|_| crate::file_ops::make_writable(&dir.join("b").join(n)));
                fs::write(dir.join("b").join(n), b"old").unwrap();
            }
            for n in &names[1..] {
                set_readonly(&dir.join("b").join(n));
            }
        };
        let read = |n: &str| fs::read_to_string(dir.join("b").join(n)).unwrap();
        let guarded = || Extra { ask_readonly: true, ..Extra::default() };

        reset();
        let (sum, asked) = run(&dir, &names, Overwrite::Replace, guarded(), &[Answer::Skip, Answer::Overwrite, Answer::Overwrite]);
        assert_eq!((sum.files, sum.skipped, asked.len()), (3, 1, 3));
        assert!(asked.iter().all(|c| c.protected == Some("read-only")));
        assert_eq!((read("1.txt"), read("2.txt"), read("3.txt")), ("new".into(), "old".into(), "new".into()));

        reset();
        let (sum, asked) = run(&dir, &names, Overwrite::Ask, guarded(), &[Answer::OverwriteAll, Answer::OverwriteAll]);
        assert_eq!((sum.files, asked.len()), (4, 2), "one question for all files, one for the protected ones");

        reset();
        let (sum, _) = run(&dir, &names, Overwrite::Replace, guarded(), &[Answer::SkipAll]);
        assert_eq!((sum.files, sum.skipped), (1, 3), "skipping all protected files doesn't skip the others");

        reset();
        let (sum, asked) = run(&dir, &names, Overwrite::Replace, Extra::default(), &[]);
        assert_eq!((sum.files, asked.len()), (4, 0), "as before without the option");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_log_has_every_file_and_problem() {
        let dir = scratch("log");
        for n in ["1.txt", "2.txt"] {
            fs::write(dir.join("a").join(n), b"new").unwrap();
        }
        fs::write(dir.join("b/2.txt"), b"old").unwrap();
        let log = dir.join("x.log");
        let settings = serde_json::json!({ "log": { "on": true, "path": log.display().to_string() } });
        let (extra, problem) = Extra::from_settings(settings.as_object().unwrap());
        assert!(problem.is_none());
        run(&dir, &["1.txt", "2.txt", "3.txt"], Overwrite::Skip, extra, &[]);
        let text = fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = text.lines().map(|l| l.split_once("  ").unwrap().1).collect();
        assert_eq!(lines.len(), 3, "{text}");
        assert!(lines[0].starts_with("Copied: ") && lines[0].contains("1.txt -> ") && lines[0].ends_with("(3 bytes)"));
        assert!(lines[1].starts_with("Skipped: ") && lines[1].contains("2.txt"));
        assert!(lines[2].starts_with("Error: ") && lines[2].contains("3.txt"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
