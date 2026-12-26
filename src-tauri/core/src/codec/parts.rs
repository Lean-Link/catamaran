//! Encoded files in several parts. MIME parts are `message/partial` mails (RFC 2046, 5.2.2);
//! UUE and XXE parts start with the usual "section 2 of 3 of file name" line. The parts of a
//! file are found by their names: the part's number in it is changed.

use super::PartHead;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub const MAX_PARTS: u64 = 999;

#[derive(Debug, PartialEq)]
struct Head {
    /// What all parts of a file share: the mail's id, or the text after "section 1 of 3".
    id: String,
    number: u32,
    total: Option<u32>,
    /// Where the part's own text begins.
    body: u64,
}

/// `section 2 of 3 of file name` → 2, 3, the rest.
fn section(line: &str) -> Option<(u32, u32, String)> {
    let mut words = line.trim().splitn(5, ' ');
    let (a, number, b, total) = (words.next()?, words.next()?, words.next()?, words.next()?);
    if !a.eq_ignore_ascii_case("section") || !b.eq_ignore_ascii_case("of") {
        return None;
    }
    Some((number.parse().ok()?, total.parse().ok()?, words.next().unwrap_or("").to_string()))
}

fn read_head(path: &Path) -> io::Result<Option<Head>> {
    let mut start = Vec::new();
    File::open(path)?.take(16 * 1024).read_to_end(&mut start)?;
    let mut at = 0;
    let mut head = PartHead::default();
    for line in start.split_inclusive(|&b| b == b'\n') {
        let first = at == 0;
        at += line.len();
        let text = String::from_utf8_lossy(super::trim_end(line)).into_owned();
        if first {
            if let Some((number, total, id)) = section(&text) {
                return Ok(Some(Head { id, number, total: Some(total), body: at as u64 }));
            }
            if !super::is_header(text.as_bytes()) {
                return Ok(None);
            }
        }
        if text.is_empty() {
            head.finish_header();
            return Ok(head.partial.take().map(|(id, number, total)| Head { id, number, total, body: at as u64 }));
        }
        head.line(&text);
    }
    Ok(None)
}

/// The same name with another part number: the last group of digits that is `from`.
fn sibling(path: &Path, from: u32, to: u32) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    let mut end = name.len();
    while let Some(last) = name[..end].rfind(|c: char| c.is_ascii_digit()) {
        let start = name[..last].rfind(|c: char| !c.is_ascii_digit()).map_or(0, |i| i + name[i..].chars().next().map_or(1, char::len_utf8));
        let digits = &name[start..=last];
        if digits.parse() == Ok(from) {
            let width = if digits.starts_with('0') || digits.len() >= 3 { digits.len() } else { 1 };
            return Some(path.with_file_name(format!("{}{to:0width$}{}", &name[..start], &name[last + 1..])));
        }
        end = start;
    }
    None
}

/// The parts of the encoded file that `path` is one of, in order, each with the place where its
/// text begins; None for a file that isn't a part.
pub fn collect(path: &Path) -> Result<Option<Vec<(PathBuf, u64)>>, String> {
    let shown = |p: &Path, e: io::Error| format!("{}: {e}", p.display());
    let Some(own) = read_head(path).map_err(|e| shown(path, e))? else { return Ok(None) };
    if own.total == Some(1) {
        return Ok(Some(vec![(path.to_path_buf(), own.body)]));
    }
    let mut total = own.total;
    let mut parts = Vec::new();
    for n in 1..=MAX_PARTS as u32 {
        let file = if n == own.number { Some(path.to_path_buf()) } else { sibling(path, own.number, n) };
        let file = file.ok_or_else(|| format!("{}: a part of a file, but its name has no part number to find the others by", path.display()))?;
        let missing = || match total {
            Some(t) => format!("{}: part {n} of {t} is missing", file.display()),
            None => format!("{}: part {n} is missing", file.display()),
        };
        let head = if file.is_file() { read_head(&file).map_err(|e| shown(&file, e))? } else { None };
        let head = head.filter(|h| h.number == n && h.id == own.id).ok_or_else(missing)?;
        total = total.or(head.total);
        parts.push((file, head.body));
        if total.is_some_and(|t| n >= t) {
            return Ok(Some(parts));
        }
    }
    Err(format!("{}: too many parts", path.display()))
}

/// Reads the parts one after the other, each from its own start; one file is open at a time.
pub struct Chain {
    parts: std::vec::IntoIter<(PathBuf, u64)>,
    now: Option<File>,
    last: u8,
}

impl Chain {
    pub fn new(parts: Vec<(PathBuf, u64)>) -> Self {
        Chain { parts: parts.into_iter(), now: None, last: b'\n' }
    }
}

impl Read for Chain {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if let Some(file) = &mut self.now {
                let n = file.read(buf)?;
                if n > 0 {
                    self.last = buf[n - 1];
                    return Ok(n);
                }
                self.now = None;
                // A part without a line break at its end: the next one starts a new line.
                if self.last != b'\n' {
                    self.last = b'\n';
                    buf[0] = b'\n';
                    return Ok(1);
                }
            }
            let Some((path, start)) = self.parts.next() else { return Ok(0) };
            let mut file = File::open(path)?;
            file.seek(SeekFrom::Start(start))?;
            self.now = Some(file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_names_and_section_lines() {
        let next = |name: &str, from, to| sibling(Path::new(name), from, to).map(|p| p.display().to_string());
        assert_eq!(next("a 2.bin.002.uue", 2, 13).as_deref(), Some("a 2.bin.013.uue"));
        assert_eq!(next("é1.uue", 1, 12).as_deref(), Some("é12.uue"));
        assert_eq!(next("x.09", 9, 10).as_deref(), Some("x.10"));
        assert_eq!(next("x3.uue", 2, 3), None);
        assert_eq!(section("section 2 of 3 of file a b.txt"), Some((2, 3, "of file a b.txt".into())));
        assert_eq!(section("Section one of the book"), None);
    }
}
