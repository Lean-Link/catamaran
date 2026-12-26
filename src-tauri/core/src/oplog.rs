//! Options > Log file: one line per copied, moved or deleted file, per operation on archives and
//! per problem, with the local time. The lines are Catamaran's own format.

use serde::Deserialize;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// settings.toml `[log]`.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct LogOptions {
    /// Empty: catamaran.log in the temporary folder. `%NAME%` stands for an environment variable.
    pub path: String,
    pub copy: bool,
    pub delete: bool,
    pub folders: bool,
    pub archives: bool,
    pub success: bool,
    pub errors: bool,
    pub skipped: bool,
    /// "never", "daily" or "size": when the file is put aside and a new one begun.
    pub rotate: String,
    pub max_kb: u64,
    /// How many files put aside are kept.
    pub keep: u32,
}

impl Default for LogOptions {
    fn default() -> Self {
        Self {
            path: String::new(),
            copy: true,
            delete: true,
            folders: true,
            archives: true,
            success: true,
            errors: true,
            skipped: true,
            rotate: "never".into(),
            max_kb: 1024,
            keep: 5,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Copy,
    Delete,
    Folders,
    Archives,
}

pub struct Logger {
    options: LogOptions,
    file: File,
}

impl Logger {
    /// Opens the file at its end, after putting an old or big one aside. The error says why the
    /// log can't be written; the operation itself goes on without it.
    pub fn open(options: LogOptions) -> Result<Self, String> {
        let path = log_path(&options.path);
        let fail = |e: std::io::Error| format!("The log file {} can't be written: {}", path.display(), crate::file_ops::describe(&e));
        if due(&path, &options) {
            put_aside(&path, options.keep).map_err(fail)?;
        }
        let file = File::options().create(true).append(true).open(&path).map_err(fail)?;
        Ok(Self { options, file })
    }

    fn wants(&self, kind: Kind) -> bool {
        match kind {
            Kind::Copy => self.options.copy,
            Kind::Delete => self.options.delete,
            Kind::Folders => self.options.folders,
            Kind::Archives => self.options.archives,
        }
    }

    pub fn done(&mut self, kind: Kind, text: &str) {
        if self.options.success && self.wants(kind) {
            self.line(text);
        }
    }

    pub fn skipped(&mut self, text: &str) {
        if self.options.skipped {
            self.line(&format!("Skipped: {text}"));
        }
    }

    pub fn error(&mut self, text: &str) {
        if self.options.errors {
            self.line(&format!("Error: {text}"));
        }
    }

    /// One write per line, so two operations at the same time don't mix their lines. A full disk
    /// or the like must not stop the operation: the line is lost then.
    fn line(&mut self, text: &str) {
        let _ = self.file.write_all(format!("{}  {}\r\n", stamp(SystemTime::now()), text.replace(['\r', '\n'], " ")).as_bytes());
    }
}

/// The file Options names, with `%NAME%` filled in; catamaran.log in the temporary folder if empty.
pub fn log_path(setting: &str) -> PathBuf {
    let setting = setting.trim().trim_matches('"').trim();
    if setting.is_empty() {
        return std::env::temp_dir().join("catamaran.log");
    }
    let mut out = String::new();
    let mut rest = setting;
    while let Some((before, after)) = rest.split_once('%') {
        out += before;
        match after.split_once('%').and_then(|(name, tail)| Some((std::env::var(name).ok()?, tail))) {
            Some((value, tail)) => {
                out += &value;
                rest = tail;
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    PathBuf::from(out + rest)
}

/// "2026-12-22 14:03:11", local time.
fn stamp(t: SystemTime) -> String {
    let secs = crate::archive::wall_ms(t).div_euclid(1000);
    let ([y, m, d], s) = (crate::archive::civil_date(secs.div_euclid(86_400)), secs.rem_euclid(86_400));
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn due(path: &Path, options: &LogOptions) -> bool {
    let Ok(meta) = fs::metadata(path) else { return false };
    let day = |t: SystemTime| crate::archive::wall_ms(t).div_euclid(86_400_000);
    match options.rotate.as_str() {
        "daily" => meta.modified().is_ok_and(|t| day(t) != day(SystemTime::now())),
        "size" => meta.len() >= options.max_kb.max(1) * 1024,
        _ => false,
    }
}

/// `x.log` -> `x.1.log`, `x.1.log` -> `x.2.log`…; the one beyond `keep` is replaced.
fn put_aside(path: &Path, keep: u32) -> std::io::Result<()> {
    let numbered = |n: u32| {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        path.with_file_name(format!("{stem}.{n}{ext}"))
    };
    let keep = keep.clamp(1, 100);
    for n in (1..keep).rev() {
        if numbered(n).exists() {
            fs::rename(numbered(n), numbered(n + 1))?;
        }
    }
    fs::rename(path, numbered(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("catamaran-log-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_what_is_wanted_is_written() {
        let dir = scratch("kinds");
        let path = dir.join("ops.log");
        let options = LogOptions { path: path.display().to_string(), delete: false, skipped: false, ..LogOptions::default() };
        let mut log = Logger::open(options).unwrap();
        log.done(Kind::Copy, "Copied: a -> b");
        log.done(Kind::Delete, "Deleted: a");
        log.skipped("c");
        log.error("d:\nno access");
        let text = fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].ends_with("  Copied: a -> b") && lines[1].ends_with("  Error: d: no access"));
        let date = &lines[0][..19];
        assert!(date.starts_with("20") && date.as_bytes()[10] == b' ' && date.as_bytes()[13] == b':', "{date}");
        assert!(Logger::open(LogOptions { path: dir.join("no/such/x.log").display().to_string(), ..LogOptions::default() }).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn big_logs_are_put_aside_and_only_some_kept() {
        let dir = scratch("rotate");
        let path = dir.join("ops.log");
        let options = LogOptions { path: path.display().to_string(), rotate: "size".into(), max_kb: 1, keep: 2, ..LogOptions::default() };
        for round in 0..4 {
            let mut log = Logger::open(options.clone()).unwrap();
            log.done(Kind::Copy, &format!("round {round} {}", "x".repeat(1100)));
        }
        let has = |name: &str, what: &str| fs::read_to_string(dir.join(name)).unwrap().contains(what);
        assert!(has("ops.log", "round 3") && has("ops.1.log", "round 2") && has("ops.2.log", "round 1"));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn yesterdays_log_is_put_aside() {
        let dir = scratch("daily");
        let path = dir.join("ops.log");
        fs::write(&path, "old\r\n").unwrap();
        let options = LogOptions { path: path.display().to_string(), rotate: "daily".into(), ..LogOptions::default() };
        assert!(!due(&path, &options));
        let old = SystemTime::now() - std::time::Duration::from_secs(48 * 3600);
        File::options().write(true).open(&path).unwrap().set_times(fs::FileTimes::new().set_modified(old)).unwrap();
        assert!(due(&path, &options));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn names_in_percent_signs_are_filled_in() {
        assert_eq!(log_path(""), std::env::temp_dir().join("catamaran.log"));
        let var = if cfg!(windows) { "TEMP" } else { "HOME" };
        let value = std::env::var(var).unwrap();
        assert_eq!(log_path(&format!("\"%{var}%/x.log\"")), PathBuf::from(format!("{value}/x.log")));
        assert_eq!(log_path("a%b.log"), PathBuf::from("a%b.log"));
        assert_eq!(log_path("%no such name%.log"), PathBuf::from("%no such name%.log"));
    }
}
