//! File comments (Files > Edit Comment, Show > Comments), kept the way the original and other
//! Windows file managers keep them: a `descript.ion` file in each folder, one line per item.
//!
//! The format (a public convention since the DOS days):
//! - `name comment`, or `"name with spaces" comment` when the name holds a space;
//!   names match without regard to case.
//! - A comment of several lines is one line with each break written as the two characters `\n`,
//!   followed by the bytes 0x04 0xC2 (in UTF-8 files 0x04 and `Â` as UTF-8, 0xC3 0x82; files
//!   with a raw 0xC2 there are read too).
//! - The file is in the Windows (ANSI) character set, or UTF-8 (usually with a byte-order mark).
//!   A file is written back in the character set it was read in; an ANSI file that would lose a
//!   character becomes UTF-8 with a byte-order mark, and so does a new file that needs it. A new
//!   file is created hidden, and the file is removed once it holds no comment.
//!
//! Lines that aren't comments (blank, or a name alone) are kept as they were.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "descript.ion";

const BOM: &[u8] = b"\xEF\xBB\xBF";
const MARK_ANSI: &[u8] = b"\x04\xC2";
const MARK_UTF8: &[u8] = b"\x04\xC3\x82";

/// What a new file, or one of plain ASCII, counts as: the ANSI code page on Windows; UTF-8 on
/// macOS and Linux, so a comment with an accent is written there as UTF-8. (A file that
/// already holds Windows-1252 bytes is read as such everywhere and stays so.)
#[cfg(windows)]
const PLAIN: Encoding = Encoding::Ansi;
#[cfg(not(windows))]
const PLAIN: Encoding = Encoding::Utf8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Ansi,
    Utf8,
    Utf8Bom,
}

#[derive(Clone, Debug, PartialEq)]
enum Line {
    Entry { name: String, comment: String },
    /// Kept as read (bytes, so a write gives back exactly what was there).
    Other(Vec<u8>),
}

/// One folder's `descript.ion`, read into memory.
#[derive(Clone, Debug)]
pub struct Descript {
    lines: Vec<Line>,
    pub encoding: Encoding,
    changed: bool,
}

impl Default for Descript {
    fn default() -> Self {
        Self { lines: Vec::new(), encoding: PLAIN, changed: false }
    }
}

impl Descript {
    /// The folder's comments; a folder without `descript.ion` has none.
    pub fn read(dir: &Path) -> io::Result<Self> {
        match fs::read(dir.join(FILE_NAME)) {
            Ok(bytes) => Ok(Self::parse(&bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    pub fn parse(bytes: &[u8]) -> Self {
        let (body, bom) = match bytes.strip_prefix(BOM) {
            Some(rest) => (rest, true),
            None => (bytes, false),
        };
        // Lines as bytes, each with its multi-line mark taken off.
        let mut raw: Vec<(&[u8], bool)> = Vec::new();
        let mut ansi_mark = false;
        for line in body.split(|&b| b == b'\n') {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            if let Some(text) = line.strip_suffix(MARK_UTF8) {
                raw.push((text, true));
            } else if let Some(text) = line.strip_suffix(MARK_ANSI) {
                ansi_mark = true;
                raw.push((text, true));
            } else {
                raw.push((line, false));
            }
        }
        if raw.last().is_some_and(|(l, m)| l.is_empty() && !m) {
            raw.pop(); // after the last line break
        }
        // UTF-8 when it says so, or when it holds UTF-8 beyond plain ASCII; else ANSI.
        let encoding = if bom {
            Encoding::Utf8Bom
        } else if raw.iter().all(|(l, _)| std::str::from_utf8(l).is_ok()) && raw.iter().any(|(l, _)| !l.is_ascii()) {
            Encoding::Utf8
        } else if !ansi_mark && raw.iter().all(|(l, _)| l.is_ascii()) {
            PLAIN
        } else {
            Encoding::Ansi
        };
        let lines = raw
            .into_iter()
            .map(|(bytes, multi)| match parse_entry(&decode(bytes, encoding), multi) {
                Some((name, comment)) => Line::Entry { name, comment },
                None => {
                    let mut kept = bytes.to_vec();
                    if multi {
                        kept.extend_from_slice(if encoding == Encoding::Ansi { MARK_ANSI } else { MARK_UTF8 });
                    }
                    Line::Other(kept)
                }
            })
            .collect();
        Self { lines, encoding, changed: false }
    }

    /// The comment for `name` (any case).
    pub fn get(&self, name: &str) -> Option<&str> {
        let key = name.to_lowercase();
        self.lines.iter().find_map(|l| match l {
            Line::Entry { name, comment } if name.to_lowercase() == key => Some(comment.as_str()),
            _ => None,
        })
    }

    /// Every item's comment, in file order (the first, if a name is there twice).
    pub fn entries(&self) -> Vec<(String, String)> {
        let mut seen = std::collections::HashSet::new();
        self.lines
            .iter()
            .filter_map(|l| match l {
                Line::Entry { name, comment } if seen.insert(name.to_lowercase()) => Some((name.clone(), comment.clone())),
                _ => None,
            })
            .collect()
    }

    /// Sets `name`'s comment; an empty (or blank) comment removes it. Line breaks may be `\r\n`
    /// or `\n`; leading and trailing blank space is dropped.
    pub fn set(&mut self, name: &str, comment: &str) {
        let comment = comment.replace("\r\n", "\n").replace('\r', "\n");
        let comment = comment.trim();
        if comment.is_empty() {
            self.remove(name);
            return;
        }
        let key = name.to_lowercase();
        let mut done = false;
        self.lines.retain_mut(|l| match l {
            Line::Entry { name: n, comment: c } if n.to_lowercase() == key => {
                if done {
                    return false; // a second line for the same name
                }
                done = true;
                *n = name.to_string();
                *c = comment.to_string();
                true
            }
            _ => true,
        });
        if !done {
            self.lines.push(Line::Entry { name: name.to_string(), comment: comment.to_string() });
        }
        self.changed = true;
    }

    /// Takes `name`'s comment out; returns it.
    pub fn remove(&mut self, name: &str) -> Option<String> {
        let key = name.to_lowercase();
        let mut found = None;
        self.lines.retain(|l| match l {
            Line::Entry { name, comment } if name.to_lowercase() == key => {
                found.get_or_insert_with(|| comment.clone());
                false
            }
            _ => true,
        });
        if found.is_some() {
            self.changed = true;
        }
        found
    }

    pub fn is_empty(&self) -> bool {
        !self.lines.iter().any(|l| matches!(l, Line::Entry { .. }))
    }

    /// The file's bytes. An ANSI file that can't hold every character becomes UTF-8 with a BOM.
    pub fn to_bytes(&mut self) -> Vec<u8> {
        if self.encoding == Encoding::Ansi && !self.lines.iter().all(|l| ansi_fits(l)) {
            self.encoding = Encoding::Utf8Bom;
        }
        let mut out = Vec::new();
        if self.encoding == Encoding::Utf8Bom {
            out.extend_from_slice(BOM);
        }
        for line in &self.lines {
            match line {
                Line::Other(bytes) => out.extend_from_slice(bytes),
                Line::Entry { name, comment } => {
                    let quoted = if name.contains([' ', '\t']) { format!("\"{name}\"") } else { name.clone() };
                    let multi = comment.contains('\n');
                    let text = format!("{quoted} {}", comment.replace('\n', "\\n"));
                    out.extend(encode(&text, self.encoding).unwrap_or_else(|| text.into_bytes()));
                    if multi {
                        out.extend_from_slice(if self.encoding == Encoding::Ansi { MARK_ANSI } else { MARK_UTF8 });
                    }
                }
            }
            out.extend_from_slice(b"\r\n");
        }
        out
    }

    /// Writes the folder's file if anything changed: removed once it holds no comment, created
    /// hidden when new. A read-only file is written all the same and stays read-only.
    pub fn save(&mut self, dir: &Path) -> io::Result<()> {
        if !self.changed {
            return Ok(());
        }
        let path = dir.join(FILE_NAME);
        let exists = fs::symlink_metadata(&path).is_ok();
        if self.is_empty() && self.lines.iter().all(|l| matches!(l, Line::Other(b) if b.iter().all(u8::is_ascii_whitespace))) {
            if exists {
                with_writable(&path, || fs::remove_file(&path))?;
            }
            self.changed = false;
            return Ok(());
        }
        let bytes = self.to_bytes();
        if exists {
            // Truncating keeps the file's hidden flag (re-creating a hidden file fails on Windows).
            with_writable(&path, || fs::OpenOptions::new().write(true).truncate(true).open(&path)?.write_all(&bytes))?;
        } else {
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.attributes(0x2); // FILE_ATTRIBUTE_HIDDEN
            }
            options.open(&path)?.write_all(&bytes)?;
        }
        self.changed = false;
        Ok(())
    }
}

/// `name comment` or `"name" comment`; None for a line without both.
fn parse_entry(line: &str, multi: bool) -> Option<(String, String)> {
    let (name, rest) = if let Some(quoted) = line.strip_prefix('"') {
        let end = quoted.find('"')?;
        (&quoted[..end], &quoted[end + 1..])
    } else {
        let end = line.find([' ', '\t'])?;
        (&line[..end], &line[end..])
    };
    let comment = rest.trim_start_matches([' ', '\t']).trim_end();
    if name.is_empty() || comment.is_empty() {
        return None;
    }
    let comment = if multi { comment.replace("\\n", "\n") } else { comment.to_string() };
    Some((name.to_string(), comment))
}

fn decode(bytes: &[u8], encoding: Encoding) -> String {
    match encoding {
        Encoding::Utf8 | Encoding::Utf8Bom => String::from_utf8_lossy(bytes).into_owned(),
        Encoding::Ansi => ansi::decode(bytes),
    }
}

fn encode(text: &str, encoding: Encoding) -> Option<Vec<u8>> {
    match encoding {
        Encoding::Utf8 | Encoding::Utf8Bom => Some(text.as_bytes().to_vec()),
        Encoding::Ansi => ansi::encode(text),
    }
}

fn ansi_fits(line: &Line) -> bool {
    match line {
        Line::Other(_) => true,
        Line::Entry { name, comment } => ansi::encode(name).is_some() && ansi::encode(comment).is_some(),
    }
}

/// Runs `f`, clearing a read-only flag on `path` for it and putting it back afterwards.
fn with_writable<T>(path: &Path, f: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    let readonly = fs::metadata(path).map(|m| m.permissions().readonly()).unwrap_or(false);
    if !readonly {
        return f();
    }
    crate::file_ops::make_writable(path);
    let result = f();
    if let Ok(meta) = fs::metadata(path) {
        let mut perms = meta.permissions();
        perms.set_readonly(true);
        let _ = fs::set_permissions(path, perms);
    }
    result
}

/// The Windows (ANSI) character set of this PC.
#[cfg(windows)]
pub(crate) mod ansi {
    use windows_sys::Win32::Globalization::{MultiByteToWideChar, WideCharToMultiByte, CP_ACP, WC_NO_BEST_FIT_CHARS};

    pub fn decode(bytes: &[u8]) -> String {
        if bytes.is_empty() {
            return String::new();
        }
        let len = bytes.len() as i32;
        let n = unsafe { MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), len, std::ptr::null_mut(), 0) };
        if n <= 0 {
            return String::from_utf8_lossy(bytes).into_owned();
        }
        let mut wide = vec![0u16; n as usize];
        unsafe { MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), len, wide.as_mut_ptr(), n) };
        String::from_utf16_lossy(&wide)
    }

    /// None when a character has no ANSI form (it would turn into `?`).
    pub fn encode(text: &str) -> Option<Vec<u8>> {
        if text.is_ascii() {
            return Some(text.as_bytes().to_vec());
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        let len = wide.len() as i32;
        let mut lossy = 0i32;
        let n = unsafe {
            WideCharToMultiByte(CP_ACP, WC_NO_BEST_FIT_CHARS, wide.as_ptr(), len, std::ptr::null_mut(), 0, std::ptr::null(), &mut lossy)
        };
        if n <= 0 || lossy != 0 {
            return None;
        }
        let mut out = vec![0u8; n as usize];
        unsafe {
            WideCharToMultiByte(CP_ACP, WC_NO_BEST_FIT_CHARS, wide.as_ptr(), len, out.as_mut_ptr(), n, std::ptr::null(), &mut lossy)
        };
        (lossy == 0).then_some(out)
    }
}

/// Elsewhere: Windows-1252, the usual Western ANSI set.
#[cfg(not(windows))]
pub(crate) mod ansi {
    use crate::viewer::CP1252;

    pub fn decode(bytes: &[u8]) -> String {
        bytes.iter().map(|&b| if (0x80..0xA0).contains(&b) { CP1252[(b - 0x80) as usize] } else { b as char }).collect()
    }

    pub fn encode(text: &str) -> Option<Vec<u8>> {
        text.chars()
            .map(|c| match c as u32 {
                0..=0x7F | 0xA0..=0xFF => Some(c as u8),
                _ => CP1252.iter().position(|&x| x == c).map(|i| 0x80 + i as u8),
            })
            .collect()
    }
}

// ---------- Following files around ----------

/// Several folders' comment files, read once each and written together.
#[derive(Default)]
struct Folders {
    open: HashMap<String, (PathBuf, Descript)>,
}

impl Folders {
    fn get(&mut self, dir: &Path) -> io::Result<&mut Descript> {
        let key = folder_key(dir);
        if !self.open.contains_key(&key) {
            let d = Descript::read(dir)?;
            self.open.insert(key.clone(), (dir.to_path_buf(), d));
        }
        Ok(&mut self.open.get_mut(&key).expect("just added").1)
    }

    fn save(self, errors: &mut Vec<String>) {
        for (_, (dir, mut d)) in self.open {
            if let Err(e) = d.save(&dir) {
                errors.push(format!("{}: comments not saved: {e}", dir.join(FILE_NAME).display()));
            }
        }
    }
}

fn folder_key(dir: &Path) -> String {
    let s = dir.to_string_lossy();
    let trimmed = s.trim_end_matches(['\\', '/']);
    let trimmed = if trimmed.ends_with(':') { s.as_ref() } else { trimmed };
    trimmed.replace('/', "\\").to_lowercase()
}

fn split(path: &Path) -> Option<(&Path, String)> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    if name.eq_ignore_ascii_case(FILE_NAME) {
        return None; // the comment file itself has no comment
    }
    Some((path.parent()?, name))
}

/// Reads the comments of single items, keeping the folders read last (a search or a list of files
/// asks for many items of the same folder in a row).
#[derive(Default)]
pub struct Reader {
    folders: std::collections::HashMap<PathBuf, Option<Descript>>,
}

impl Reader {
    /// The comment of the item at `path`; none when its folder's comments can't be read.
    pub fn comment(&mut self, path: &Path) -> Option<&str> {
        let (dir, name) = (path.parent()?, path.file_name()?.to_string_lossy());
        if !self.folders.contains_key(dir) {
            if self.folders.len() >= 256 {
                self.folders.clear();
            }
            self.folders.insert(dir.to_path_buf(), Descript::read(dir).ok().filter(|d| !d.is_empty()));
        }
        self.folders.get(dir)?.as_ref()?.get(&name)
    }
}

/// The comments of several folders, for lists of items from many places: only folders that have
/// any, each with its `[name, comment]` pairs.
pub fn of_folders(dirs: &[String]) -> Vec<(String, Vec<(String, String)>)> {
    dirs.iter()
        .filter_map(|dir| {
            let entries = Descript::read(Path::new(dir)).ok()?.entries();
            (!entries.is_empty()).then(|| (dir.clone(), entries))
        })
        .collect()
}

/// One change at a time: a background transfer and a panel operation may both have comments to
/// move in the same folder, and each reads the file, changes it and writes it back.
fn turn() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Comments follow copied or moved items: each `(from, to)` pair gives `to` the comment `from`
/// has (an item without one leaves `to`'s alone); with `remove_source` it leaves `from`'s folder.
/// Returns problems, one line each.
pub fn follow(pairs: &[(PathBuf, PathBuf)], remove_source: bool) -> Vec<String> {
    let _turn = turn();
    let mut folders = Folders::default();
    let mut errors = Vec::new();
    for (from, to) in pairs {
        let (Some((from_dir, from_name)), Some((to_dir, to_name))) = (split(from), split(to)) else { continue };
        let comment = match folders.get(from_dir) {
            Ok(d) if remove_source => d.remove(&from_name),
            Ok(d) => d.get(&from_name).map(str::to_string),
            Err(e) => {
                errors.push(format!("{}: comments not read: {e}", from_dir.join(FILE_NAME).display()));
                continue;
            }
        };
        let Some(comment) = comment else { continue };
        match folders.get(to_dir) {
            Ok(d) => d.set(&to_name, &comment),
            Err(e) => errors.push(format!("{}: comments not read: {e}", to_dir.join(FILE_NAME).display())),
        }
    }
    folders.save(&mut errors);
    errors
}

/// Removes the comments of deleted items (those no longer there).
pub fn forget(paths: &[PathBuf]) -> Vec<String> {
    let _turn = turn();
    let mut folders = Folders::default();
    let mut errors = Vec::new();
    for path in paths {
        if fs::symlink_metadata(path).is_ok() {
            continue; // still there: not deleted
        }
        let Some((dir, name)) = split(path) else { continue };
        match folders.get(dir) {
            Ok(d) => {
                d.remove(&name);
            }
            Err(e) => errors.push(format!("{}: comments not read: {e}", dir.join(FILE_NAME).display())),
        }
    }
    folders.save(&mut errors);
    errors
}

/// After a rename in `dir`: the comment moves to the new name.
pub fn rename(dir: &Path, old_name: &str, new_name: &str) -> io::Result<()> {
    if old_name == new_name || old_name.eq_ignore_ascii_case(FILE_NAME) || new_name.eq_ignore_ascii_case(FILE_NAME) {
        return Ok(());
    }
    let _turn = turn();
    let mut d = Descript::read(dir)?;
    if let Some(comment) = d.remove(old_name) {
        d.set(new_name, &comment);
        d.save(dir)?;
    }
    Ok(())
}

/// Sets one item's comment (empty removes it).
pub fn set_comment(dir: &Path, name: &str, comment: &str) -> io::Result<()> {
    if name.eq_ignore_ascii_case(FILE_NAME) || name.is_empty() || name.contains(['\\', '/']) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "this item can't have a comment"));
    }
    let _turn = turn();
    let mut d = Descript::read(dir)?;
    d.set(name, comment);
    d.save(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("catamaran-comments-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn two_operations_in_one_folder_lose_no_comments() {
        let dir = scratch("turns");
        std::thread::scope(|s| {
            for t in 0..4 {
                let dir = &dir;
                s.spawn(move || (0..25).for_each(|i| set_comment(dir, &format!("f{t}-{i}.txt"), "note").unwrap()));
            }
        });
        assert_eq!(Descript::read(&dir).unwrap().entries().len(), 100);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_single_items_and_many_folders() {
        let dir = scratch("reader");
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::create_dir_all(dir.join("none")).unwrap();
        set_comment(&dir, "a.txt", "first").unwrap();
        set_comment(&dir.join("sub"), "b.txt", "second").unwrap();
        let mut r = Reader::default();
        assert_eq!(r.comment(&dir.join("A.TXT")), Some("first"));
        assert_eq!(r.comment(&dir.join("sub/b.txt")), Some("second"));
        assert_eq!(r.comment(&dir.join("none/b.txt")), None);
        assert_eq!(r.comment(&dir.join("missing/b.txt")), None);
        let all: Vec<String> = ["none", "sub", "missing"].iter().map(|d| dir.join(d).display().to_string()).collect();
        assert_eq!(of_folders(&all), [(all[1].clone(), vec![("b.txt".to_string(), "second".to_string())])]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_plain_quoted_and_multi_line_entries() {
        let d = Descript::parse(b"readme.txt Read me first\r\n\"My File.doc\"  A letter\r\nnotes.md line one\\nline two\x04\xC2\r\nlonely\r\n\r\n");
        assert_eq!(d.encoding, Encoding::Ansi, "the multi-line mark is the ANSI one");
        assert_eq!(d.get("README.TXT"), Some("Read me first"));
        assert_eq!(d.get("my file.doc"), Some("A letter"));
        assert_eq!(d.get("notes.md"), Some("line one\nline two"));
        assert_eq!(d.get("lonely"), None);
        assert_eq!(d.entries().len(), 3);
    }

    #[test]
    fn a_backslash_n_without_the_mark_stays_as_typed() {
        let d = Descript::parse(b"a.txt see C:\\new\r\n");
        assert_eq!(d.get("a.txt"), Some("see C:\\new"));
    }

    #[test]
    fn round_trip_keeps_other_lines_and_order() {
        let original = b"b.txt second\r\n; a remark line\r\n\"x y.txt\" spaced\r\n";
        let mut d = Descript::parse(original);
        d.set("a.txt", "first");
        let text = String::from_utf8(d.to_bytes()).unwrap();
        assert_eq!(text, "b.txt second\r\n; a remark line\r\n\"x y.txt\" spaced\r\na.txt first\r\n");
    }

    #[test]
    fn set_replaces_any_case_and_drops_duplicates() {
        let mut d = Descript::parse(b"A.TXT old\r\na.txt older\r\n");
        d.set("a.txt", "new");
        assert_eq!(String::from_utf8(d.to_bytes()).unwrap(), "a.txt new\r\n");
        d.set("a.txt", "   ");
        assert!(d.is_empty());
    }

    #[test]
    fn multi_line_comments_are_written_with_the_mark() {
        let mut d = Descript::default();
        d.set("n.txt", "one\r\ntwo\n");
        // A new file: ANSI on Windows, UTF-8 elsewhere, each with its own form of the mark.
        let mark: &[u8] = if cfg!(windows) { MARK_ANSI } else { MARK_UTF8 };
        assert_eq!(d.to_bytes(), [b"n.txt one\\ntwo", mark, b"\r\n"].concat());
        let mut u = Descript::parse(b"\xEF\xBB\xBF");
        u.set("n.txt", "one\ntwo");
        assert_eq!(u.to_bytes(), b"\xEF\xBB\xBFn.txt one\\ntwo\x04\xC3\x82\r\n");
        assert_eq!(Descript::parse(&u.to_bytes()).get("n.txt"), Some("one\ntwo"));
    }

    #[test]
    fn utf8_files_stay_utf8_and_ansi_grows_a_bom_when_needed() {
        let d = Descript::parse("f.txt caf\u{e9} \u{6771}\u{4eac}\r\n".as_bytes());
        assert_eq!(d.encoding, Encoding::Utf8);
        assert_eq!(d.get("f.txt"), Some("caf\u{e9} \u{6771}\u{4eac}"));
        let mut a = Descript::parse(b"f.txt plain\r\n");
        assert_eq!(a.encoding, PLAIN);
        a.set("g.txt", "\u{6771}\u{4eac} \u{1F600}"); // no ANSI form on a Western PC
        let bytes = a.to_bytes();
        // Windows: the ANSI file becomes UTF-8 and says so; elsewhere it was UTF-8 all along.
        assert_eq!(bytes.starts_with(BOM), cfg!(windows));
        assert_eq!(Descript::parse(&bytes).get("g.txt"), Some("\u{6771}\u{4eac} \u{1F600}"));
    }

    #[test]
    fn windows_1252_files_are_read_as_such_everywhere_and_stay_so() {
        // 0xE9 alone isn't UTF-8: the file is in a Windows code page.
        let mut d = Descript::parse(b"f.txt caf\xE9\r\n");
        assert_eq!(d.encoding, Encoding::Ansi);
        assert_eq!(d.get("f.txt"), Some("caf\u{e9}"));
        d.set("g.txt", "na\u{ef}ve");
        assert_eq!(d.to_bytes(), b"f.txt caf\xE9\r\ng.txt na\xEFve\r\n");
    }

    /// macOS and Linux: an accent in a new file, or in one of plain ASCII, is written as UTF-8.
    #[cfg(not(windows))]
    #[test]
    fn elsewhere_new_comments_are_utf8() {
        let mut d = Descript::default();
        d.set("f.txt", "caf\u{e9}");
        assert_eq!(d.to_bytes(), "f.txt caf\u{e9}\r\n".as_bytes());
        let mut a = Descript::parse(b"f.txt plain\r\n");
        a.set("g.txt", "na\u{ef}ve");
        assert_eq!(a.to_bytes(), "f.txt plain\r\ng.txt na\u{ef}ve\r\n".as_bytes());
    }

    #[test]
    fn save_creates_hidden_and_removes_when_empty() {
        let dir = scratch("save");
        set_comment(&dir, "a.txt", "hello").unwrap();
        let path = dir.join(FILE_NAME);
        assert_eq!(fs::read(&path).unwrap(), b"a.txt hello\r\n");
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            assert_ne!(fs::metadata(&path).unwrap().file_attributes() & 0x2, 0, "hidden");
        }
        set_comment(&dir, "b.txt", "world").unwrap(); // writing a hidden file again works
        assert_eq!(Descript::read(&dir).unwrap().get("b.txt"), Some("world"));
        set_comment(&dir, "a.txt", "").unwrap();
        set_comment(&dir, "B.TXT", "").unwrap();
        assert!(!path.exists());
        assert!(set_comment(&dir, FILE_NAME, "no").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_only_file_is_written_and_stays_read_only() {
        let dir = scratch("ro");
        set_comment(&dir, "a.txt", "one").unwrap();
        let path = dir.join(FILE_NAME);
        let mut perms = fs::metadata(&path).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&path, perms).unwrap();
        set_comment(&dir, "a.txt", "two").unwrap();
        assert_eq!(Descript::read(&dir).unwrap().get("a.txt"), Some("two"));
        assert!(fs::metadata(&path).unwrap().permissions().readonly());
        crate::file_ops::make_writable(&path);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn follow_forget_and_rename() {
        let root = scratch("follow");
        let (a, b) = (root.join("a"), root.join("b"));
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        set_comment(&a, "x.txt", "ex").unwrap();
        set_comment(&a, "y.txt", "why").unwrap();
        set_comment(&b, "y.txt", "kept when the source has none").unwrap();
        // Copy x as x2 and z (no comment) onto y: x2 gets x's, y keeps its own.
        let errors = follow(&[(a.join("x.txt"), b.join("x2.txt")), (a.join("z.txt"), b.join("y.txt"))], false);
        assert!(errors.is_empty(), "{errors:?}");
        let db = Descript::read(&b).unwrap();
        assert_eq!(db.get("x2.txt"), Some("ex"));
        assert_eq!(db.get("y.txt"), Some("kept when the source has none"));
        assert_eq!(Descript::read(&a).unwrap().get("x.txt"), Some("ex"));
        // Move y: the comment leaves a.
        follow(&[(a.join("y.txt"), b.join("y.txt"))], true);
        assert_eq!(Descript::read(&a).unwrap().get("y.txt"), None);
        assert_eq!(Descript::read(&b).unwrap().get("y.txt"), Some("why"));
        // Copy within one folder under a new name.
        follow(&[(a.join("x.txt"), a.join("x copy.txt"))], false);
        assert_eq!(Descript::read(&a).unwrap().get("X COPY.TXT"), Some("ex"));
        // Rename, then delete (only items that are gone lose their comment).
        rename(&a, "x.txt", "renamed.txt").unwrap();
        assert_eq!(Descript::read(&a).unwrap().get("renamed.txt"), Some("ex"));
        fs::write(a.join("x copy.txt"), b"still here").unwrap();
        assert!(forget(&[a.join("renamed.txt"), a.join("x copy.txt")]).is_empty());
        let da = Descript::read(&a).unwrap();
        assert_eq!(da.get("renamed.txt"), None);
        assert_eq!(da.get("x copy.txt"), Some("ex"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn folder_keys_ignore_case_and_trailing_separators() {
        assert_eq!(folder_key(Path::new("C:\\X\\Y\\")), folder_key(Path::new("c:/x/y")));
        assert_eq!(folder_key(Path::new("C:\\")), "c:\\");
    }
}
