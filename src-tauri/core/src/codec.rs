//! Files > Encode File and Decode File: MIME (Base64), UUE and XXE.
//!
//! Encode writes one text file into the chosen folder:
//! - MIME: `name.b64`, a small MIME message (headers carrying the file name, a blank line, then
//!   Base64 in lines of 76 characters), so mail programs and Decode both know the name;
//! - UUE: `name.uue`, `begin 644 name`, lines of 45 bytes, a "`" line and `end`;
//! - XXE: `name.xxe`, the same with the XXE alphabet (a "+" line before `end`).
//!
//! With a limit of lines or bytes per file the text is written in parts (codec/parts.rs):
//! `name.001.b64`, `name.002.b64`, … Decode puts them together again from any one of them.
//!
//! Decode reads any of these, BinHex 4.0 (codec/binhex.rs) and more: every `begin … end` block (UUE or XXE, told apart by
//! their characters), every MIME part that carries a file (one with a file name, or Base64 that
//! isn't text) in mail files with nested multiparts and attached messages (Base64,
//! quoted-printable or plain bodies; RFC 2047 and RFC 2231 file names), and a file of bare
//! Base64 (also between `-----BEGIN …-----` / `-----END …-----` lines, as `certutil -encode`
//! writes it), which becomes its own name without the extension. Names from the input are used
//! as names only, never as paths.

use crate::file_ops::{Decision, Job};
use serde::Deserialize;
use std::fs::{self, File};
use std::collections::HashSet;
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

mod binhex;
mod parts;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Mime,
    Uue,
    Xxe,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Mime => "b64",
            Format::Uue => "uue",
            Format::Xxe => "xxe",
        }
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const XX: &[u8; 64] = b"+-0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
/// Bytes per Base64 line (76 characters) and per UUE / XXE line (60 characters).
const B64_LINE: usize = 57;
const UU_LINE: usize = 45;

/// The UUE and XXE alphabets: 6-bit value ↔ character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Table {
    Uu,
    Xx,
}

impl Table {
    fn char(self, v: u8) -> u8 {
        match self {
            // Zero as "`", not space: spaces at the end of a line get lost in mail.
            Table::Uu => if v == 0 { b'`' } else { v + 32 },
            Table::Xx => XX[v as usize],
        }
    }

    fn value(self, c: u8) -> Option<u8> {
        match self {
            Table::Uu => (32..=96).contains(&c).then(|| (c - 32) & 63),
            Table::Xx => XX.iter().position(|&x| x == c).map(|i| i as u8),
        }
    }
}

/// Four characters for up to three bytes (missing bytes count as 0).
fn quad(chunk: &[u8], char_of: impl Fn(u8) -> u8, out: &mut Vec<u8>) {
    let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
    out.push(char_of(b[0] >> 2));
    out.push(char_of(((b[0] & 3) << 4) | (b[1] >> 4)));
    out.push(char_of(((b[1] & 15) << 2) | (b[2] >> 6)));
    out.push(char_of(b[2] & 63));
}

/// One Base64 line (up to 57 bytes) with its line break.
fn b64_line(bytes: &[u8], out: &mut Vec<u8>) {
    for chunk in bytes.chunks(3) {
        quad(chunk, |v| B64[v as usize], out);
        if chunk.len() < 3 {
            let n = out.len();
            out[n - (3 - chunk.len())..].fill(b'=');
        }
    }
    out.extend_from_slice(b"\r\n");
}

/// One UUE / XXE line (up to 45 bytes): its length as a character, then the bytes.
fn uu_line(bytes: &[u8], table: Table, out: &mut Vec<u8>) {
    out.push(table.char(bytes.len() as u8));
    for chunk in bytes.chunks(3) {
        quad(chunk, |v| table.char(v), out);
    }
    out.extend_from_slice(b"\r\n");
}

/// Base64 of a short text (file names in headers).
fn b64_text(text: &[u8]) -> String {
    let mut out = Vec::new();
    for chunk in text.chunks(3) {
        quad(chunk, |v| B64[v as usize], &mut out);
        if chunk.len() < 3 {
            let n = out.len();
            out[n - (3 - chunk.len())..].fill(b'=');
        }
    }
    String::from_utf8(out).unwrap_or_default()
}

/// A file name as a MIME header value: quoted as it is when plain ASCII, else an RFC 2047
/// encoded word (`=?UTF-8?B?…?=`), which mail programs read in `name=` and `filename=`.
fn mime_name(name: &str) -> String {
    if name.bytes().all(|b| (0x20..0x7F).contains(&b) && b != b'"' && b != b'\\') {
        format!("\"{name}\"")
    } else {
        format!("\"=?UTF-8?B?{}?=\"", b64_text(name.as_bytes()))
    }
}

/// Reads until `buf` is full or the file ends.
fn read_full(from: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match from.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// What comes before the encoded lines: the MIME headers, or the `begin` line.
fn prologue(name: &str, format: Format) -> Vec<u8> {
    match format {
        Format::Mime => {
            let quoted = mime_name(name);
            format!(
                "MIME-Version: 1.0\r\nContent-Type: application/octet-stream; name={quoted}\r\n\
                 Content-Transfer-Encoding: base64\r\nContent-Disposition: attachment; filename={quoted}\r\n\r\n"
            )
            .into_bytes()
        }
        Format::Uue | Format::Xxe => {
            // The name as this PC's ANSI text when it fits (what older tools read), else UTF-8.
            let bytes = crate::comments::ansi::encode(name).unwrap_or_else(|| name.as_bytes().to_vec());
            [b"begin 644 ".as_slice(), &bytes, b"\r\n"].concat()
        }
    }
}

/// The size of the encoded file for `size` bytes after a prologue of `head` bytes.
pub fn encoded_size(size: u64, format: Format, head: u64) -> u64 {
    let (per_line, prefix, tail) = match format {
        Format::Mime => (B64_LINE as u64, 0, 0),
        Format::Uue | Format::Xxe => (UU_LINE as u64, 1, 8), // length character; "`\r\nend\r\n"
    };
    let line = |bytes: u64| prefix + bytes.div_ceil(3) * 4 + 2;
    let full = size / per_line;
    let rest = size % per_line;
    head + full * line(per_line) + if rest > 0 { line(rest) } else { 0 } + tail
}

/// How much encoded text goes into one file: the smaller of the two counts; none = everything.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
pub struct Limit {
    pub lines: Option<u64>,
    pub bytes: Option<u64>,
}

impl Limit {
    /// Lines of encoded text per part (the part's own headers aren't counted).
    fn lines(self, format: Format) -> Result<Option<u64>, String> {
        let (text, tail) = if format == Format::Mime { (78, 0) } else { (63, 8) };
        let by_bytes = self.bytes.map(|b| b.saturating_sub(tail) / text);
        match [self.lines, by_bytes].into_iter().flatten().min() {
            Some(0) => Err(format!("The parts are too small: a part needs room for one line ({} bytes)", text + tail)),
            lines => Ok(lines),
        }
    }
}

/// The text before part `n` of `total`, not counted in the part's size.
fn part_head(name: &str, format: Format, id: &str, n: u64, total: u64) -> Vec<u8> {
    match format {
        Format::Mime => format!("MIME-Version: 1.0\r\nContent-Type: message/partial; id=\"{id}\"; number={n}; total={total}\r\n\r\n").into_bytes(),
        Format::Uue | Format::Xxe => {
            let name = crate::comments::ansi::encode(name).unwrap_or_else(|| name.as_bytes().to_vec());
            [format!("section {n} of {total} of file ").as_bytes(), &name, b"\r\n\r\n"].concat()
        }
    }
}

/// Encodes `path` as `format` into `dest_dir` (`name.b64`, `name.uue` or `name.xxe`), in parts
/// when the text is longer than `limit`.
pub fn encode_file(path: &Path, dest_dir: &Path, format: Format, limit: Limit, job: &mut Job) {
    let (size, modified) = match fs::metadata(path) {
        Ok(m) if m.is_dir() => return job.summary.note(format!("{}: Encode works on files, not folders", path.display())),
        Ok(m) => (m.len(), crate::file_ops::modified_ms(&m)),
        Err(e) => return job.summary.fail(path, &e),
    };
    let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { return };
    let line = if format == Format::Mime { B64_LINE } else { UU_LINE } as u64;
    let per_part = match limit.lines(format) {
        Ok(lines) => lines.map_or(u64::MAX, |n| n.saturating_mul(line)),
        Err(msg) => return job.summary.note(msg),
    };
    let total = size.div_ceil(per_part).max(1);
    if total > parts::MAX_PARTS {
        return job.summary.note(format!("{}: that would make {total} parts; choose larger ones", path.display()));
    }
    let shown = path.display().to_string();
    let mut src = match File::open(path) {
        Ok(f) => f,
        Err(e) => return job.summary.fail(path, &e),
    };
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let id = format!("{stamp:x}.{:x}@catamaran", std::process::id());
    let mut written = Vec::new();
    for n in 1..=total {
        let (from, last) = ((n - 1).saturating_mul(per_part), n == total);
        let mut head = if total > 1 { part_head(&name, format, &id, n, total) } else { Vec::new() };
        if n == 1 {
            head.extend(prologue(&name, format));
        }
        let ext = format.extension();
        let target = dest_dir.join(if total > 1 { format!("{name}.{n:03}.{ext}") } else { format!("{name}.{ext}") });
        // The clash question shows the encoded size and the source's date ("Overwrite older" then
        // encodes again only files changed since).
        let tail = if last || format == Format::Mime { 0 } else { 8 };
        let will = encoded_size(per_part.min(size - from), format, head.len() as u64) - tail;
        let Decision::Write(target) = job.resolve(&shown, will, modified, &target) else {
            if job.cancelled() {
                break;
            }
            continue;
        };
        let done = src.seek(SeekFrom::Start(from)).and_then(|_| File::create(&target)).and_then(|out| {
            written.push(target.clone());
            let mut part = (&mut src).take(if last { u64::MAX } else { per_part });
            write_encoded(&mut part, BufWriter::new(out), &head, format, last, job, path)
        });
        match done {
            Ok(true) => job.summary.files += 1,
            Ok(false) => break,
            Err(e) => {
                job.summary.fail(&target, &e);
                if written.last() == Some(&target) {
                    let _ = fs::remove_file(&target);
                }
                return;
            }
        }
    }
    if job.cancelled() {
        // Half a file, or some of its parts, is no use.
        for file in written {
            if fs::remove_file(file).is_ok() {
                job.summary.files = job.summary.files.saturating_sub(1);
            }
        }
    }
}

/// `Ok(false)` when cancelled meanwhile.
fn write_encoded(src: &mut impl Read, mut out: BufWriter<File>, head: &[u8], format: Format, last: bool, job: &mut Job, shown: &Path) -> io::Result<bool> {
    let line = if format == Format::Mime { B64_LINE } else { UU_LINE };
    out.write_all(head)?;
    let table = if format == Format::Xxe { Table::Xx } else { Table::Uu };
    let mut buf = vec![0u8; line * 1024];
    let mut text = Vec::with_capacity(buf.len() / 3 * 4 + 4096);
    loop {
        if job.cancelled() {
            return Ok(false);
        }
        let n = read_full(src, &mut buf)?;
        if n == 0 {
            break;
        }
        text.clear();
        for chunk in buf[..n].chunks(line) {
            if format == Format::Mime {
                b64_line(chunk, &mut text);
            } else {
                uu_line(chunk, table, &mut text);
            }
        }
        out.write_all(&text)?;
        job.summary.bytes += n as u64;
        job.tick(shown);
        if n < buf.len() {
            break;
        }
    }
    if format != Format::Mime && last {
        // An empty line (length 0), then `end`.
        out.write_all(&[table.char(0)])?;
        out.write_all(b"\r\nend\r\n")?;
    }
    out.flush()?;
    Ok(true)
}

// ---------- Decode ----------

/// A name from the input as a file name: the last part of any path, characters Windows
/// doesn't allow in names replaced, never empty, `.` or `..`.
pub fn safe_name(raw: &str) -> Option<String> {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = last
        .chars()
        .map(|c| if c < ' ' || "<>:\"|?*".contains(c) { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim().trim_end_matches(['.', ' ']).to_string();
    (!cleaned.is_empty() && cleaned != "." && cleaned != "..").then_some(cleaned)
}

/// Text from bytes in a named character set: UTF-8, Latin-1 / Windows-1252 and plain ASCII;
/// anything else is read as UTF-8 if it is valid, else as Windows-1252.
fn charset_text(charset: &str, bytes: &[u8]) -> String {
    let latin = |b: &[u8]| -> String {
        b.iter().map(|&b| if (0x80..0xA0).contains(&b) { crate::viewer::CP1252[(b - 0x80) as usize] } else { b as char }).collect()
    };
    match charset.to_ascii_lowercase().as_str() {
        "iso-8859-1" | "iso-8859-15" | "latin1" | "windows-1252" | "cp1252" => latin(bytes),
        _ => match std::str::from_utf8(bytes) {
            Ok(s) => s.to_string(),
            Err(_) => latin(bytes),
        },
    }
}

/// Decodes RFC 2047 encoded words (`=?charset?B?…?=`, `=?charset?Q?…?=`) in a header value.
fn decode_words(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    let mut last_was_word = false;
    while let Some(start) = rest.find("=?") {
        let (before, from) = rest.split_at(start);
        let word = from[2..].splitn(3, '?').collect::<Vec<_>>();
        let decoded = (word.len() == 3)
            .then(|| word[2].find("?=").map(|end| (word[0], word[1], &word[2][..end])))
            .flatten();
        let Some((charset, kind, text)) = decoded else {
            out.push_str(before);
            out.push_str("=?");
            rest = &from[2..];
            last_was_word = false;
            continue;
        };
        // Spaces between two encoded words don't count.
        if !(last_was_word && before.trim().is_empty()) {
            out.push_str(before);
        }
        let bytes = if kind.eq_ignore_ascii_case("b") {
            let mut d = B64Decoder::default();
            let mut v = Vec::new();
            d.feed(text.as_bytes(), &mut v);
            v
        } else {
            qp_bytes(text.replace('_', " ").as_bytes())
        };
        out.push_str(&charset_text(charset, &bytes));
        let used = 2 + charset.len() + 1 + kind.len() + 1 + text.len() + 2;
        rest = &from[used..];
        last_was_word = true;
    }
    out.push_str(rest);
    out
}

/// `mark` followed by two hex digits becomes that byte (`=41` in quoted-printable, `%41` in
/// RFC 2231 values); a mark without them stays as it is.
fn unhex(b: &[u8], mark: u8) -> Vec<u8> {
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == mark && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h << 4 | l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

fn qp_bytes(text: &[u8]) -> Vec<u8> {
    unhex(text, b'=')
}

fn percent_bytes(text: &str) -> Vec<u8> {
    unhex(text.as_bytes(), b'%')
}

/// A header's parameters (`; name="x"; filename*=UTF-8''%E2%82%AC.txt`), names lower-cased,
/// values unquoted and decoded; `name*0=`, `name*1=` … continuations are joined.
fn header_params(value: &str) -> Vec<(String, String)> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                cur.push(c);
            }
            '\\' if quoted => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            ';' if !quoted => parts.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    parts.push(cur);
    let mut plain: Vec<(String, String)> = Vec::new();
    let mut extended: Vec<(String, u32, bool, String)> = Vec::new(); // name, index, percent-encoded, value
    for part in parts.iter().skip(1) {
        let Some((key, val)) = part.split_once('=') else { continue };
        let key = key.trim().to_ascii_lowercase();
        let val = val.trim();
        let val = val.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(val).to_string();
        if let Some((base, rest)) = key.split_once('*') {
            // name*=  /  name*0=  /  name*0*=
            let encoded = rest.ends_with('*') || rest.is_empty();
            let index = rest.trim_end_matches('*').parse().unwrap_or(0);
            extended.push((base.to_string(), index, encoded, val));
        } else {
            plain.push((key, decode_words(&val)));
        }
    }
    extended.sort_by(|a, b| (a.0.as_str(), a.1).cmp(&(b.0.as_str(), b.1)));
    let mut i = 0;
    while i < extended.len() {
        let name = extended[i].0.clone();
        let mut charset = String::new();
        let mut bytes = Vec::new();
        while i < extended.len() && extended[i].0 == name {
            let (_, index, encoded, val) = &extended[i];
            let mut val = val.as_str();
            if *index == 0 && *encoded {
                // charset'language'value
                let mut it = val.splitn(3, '\'');
                if let (Some(cs), Some(_), Some(v)) = (it.next(), it.next(), it.next()) {
                    charset = cs.to_string();
                    val = v;
                }
            }
            if *encoded {
                bytes.extend(percent_bytes(val));
            } else {
                bytes.extend_from_slice(val.as_bytes());
            }
            i += 1;
        }
        plain.retain(|(k, _)| *k != name); // the extended form wins
        plain.push((name, charset_text(&charset, &bytes)));
    }
    plain
}

/// What a MIME part's headers say.
#[derive(Debug, Default)]
struct PartHead {
    /// Lower-cased `type/subtype`; empty when there is no Content-Type.
    content_type: String,
    boundary: Option<String>,
    name: Option<String>,
    filename: Option<String>,
    /// Lower-cased Content-Transfer-Encoding.
    encoding: String,
    /// `message/partial`: id, number and total of this part.
    partial: Option<(String, u32, Option<u32>)>,
    /// Any header at all (a top-level "headers" block that has none is no MIME).
    mime: bool,
    /// The header being read, for continuation lines.
    current: String,
}

impl PartHead {
    fn line(&mut self, line: &str) {
        if line.starts_with([' ', '\t']) {
            self.current.push(' ');
            self.current.push_str(line.trim());
        } else {
            self.finish_header();
            self.current = line.to_string();
        }
    }

    fn finish_header(&mut self) {
        let header = std::mem::take(&mut self.current);
        let Some((key, value)) = header.split_once(':') else { return };
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "content-type" => {
                self.mime = true;
                self.content_type = value.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
                let params = header_params(value);
                if self.content_type == "message/partial" {
                    let get = |key: &str| params.iter().find(|(k, _)| k == key).map(|(_, v)| v.trim().to_string());
                    if let (Some(id), Some(Ok(n))) = (get("id"), get("number").map(|n| n.parse())) {
                        self.partial = Some((id, n, get("total").and_then(|t| t.parse().ok())));
                    }
                }
                for (k, v) in params {
                    match k.as_str() {
                        "boundary" => self.boundary = Some(v),
                        "name" => self.name = Some(v),
                        _ => {}
                    }
                }
            }
            "content-transfer-encoding" => {
                self.mime = true;
                self.encoding = value.to_ascii_lowercase();
            }
            "content-disposition" => {
                self.mime = true;
                if let Some((_, v)) = header_params(value).into_iter().find(|(k, _)| k == "filename") {
                    self.filename = Some(v);
                }
            }
            "mime-version" => self.mime = true,
            _ => {}
        }
    }
}

/// Base64 decoding across lines: ignores line breaks and anything not in the alphabet,
/// stops at `=`.
#[derive(Default)]
struct B64Decoder {
    acc: u32,
    bits: u8,
    done: bool,
    /// Characters that aren't Base64 (other than white space).
    junk: u64,
}

impl B64Decoder {
    fn feed(&mut self, line: &[u8], out: &mut Vec<u8>) {
        for &c in line {
            if self.done {
                return;
            }
            let v = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' | b'-' => 62, // "-" and "_": the URL-safe form
                b'/' | b'_' => 63,
                b'=' => {
                    self.done = true;
                    return;
                }
                b' ' | b'\t' | b'\r' | b'\n' => continue,
                _ => {
                    self.junk += 1;
                    continue;
                }
            };
            self.acc = (self.acc << 6) | v as u32;
            self.bits += 6;
            if self.bits >= 8 {
                self.bits -= 8;
                out.push((self.acc >> self.bits) as u8);
            }
        }
    }
}

/// One UUE / XXE line to bytes; `None` when it isn't one.
fn uu_decode_line(line: &[u8], table: Table, out: &mut Vec<u8>) -> Option<()> {
    let (&first, rest) = line.split_first()?;
    let n = table.value(first)? as usize;
    let needed = n.div_ceil(3) * 4;
    if rest.len() < needed {
        // Some encoders drop trailing spaces (value 0 in UUE): put them back.
        if table != Table::Uu {
            return None;
        }
    }
    let mut vals = Vec::with_capacity(needed);
    for i in 0..needed {
        let c = *rest.get(i).unwrap_or(&b' ');
        vals.push(table.value(c)?);
    }
    let mut bytes = Vec::with_capacity(n + 2);
    for q in vals.chunks(4) {
        bytes.push((q[0] << 2) | (q[1] >> 4));
        bytes.push((q[1] << 4) | (q[2] >> 2));
        bytes.push((q[2] << 6) | q[3]);
    }
    bytes.truncate(n);
    out.extend_from_slice(&bytes);
    Some(())
}

/// Which alphabet a `begin` block uses, from its first data line (and the file's extension
/// when the line alone can't tell).
fn guess_table(line: &[u8], xxe_file: bool) -> Table {
    if line.iter().any(|c| c.is_ascii_lowercase()) {
        return Table::Xx;
    }
    if line.iter().any(|&c| Table::Xx.value(c).is_none()) {
        return Table::Uu;
    }
    let fits = |t: Table| t.value(line[0]).map(|n| line.len() > (n as usize).div_ceil(3) * 4).unwrap_or(false);
    match (fits(Table::Uu), fits(Table::Xx)) {
        (true, false) => Table::Uu,
        (false, true) => Table::Xx,
        _ if xxe_file => Table::Xx,
        _ => Table::Uu,
    }
}

/// `begin 644 name` → the name.
fn begin_line(line: &[u8]) -> Option<String> {
    let rest = line.strip_prefix(b"begin ")?;
    let space = rest.iter().position(|&b| b == b' ')?;
    let (mode, name) = (&rest[..space], &rest[space + 1..]);
    if mode.is_empty() || !mode.iter().all(|b| (b'0'..=b'7').contains(b)) {
        return None;
    }
    let name = match std::str::from_utf8(name) {
        Ok(s) => s.to_string(),
        Err(_) => crate::comments::ansi::decode(name),
    };
    safe_name(&name)
}

/// A file being written.
struct Out {
    file: BufWriter<File>,
    path: PathBuf,
    /// A line break is owed before the next line (plain and quoted-printable bodies: the break
    /// before a boundary belongs to the boundary).
    pending_break: bool,
}

enum Body {
    Base64(B64Decoder),
    QuotedPrintable,
    Plain,
}

enum Mode {
    /// Text that isn't kept: watching for `begin` lines and boundaries.
    Skip,
    /// A MIME part's headers (`top`: the file's own headers, which may turn out to be none).
    Headers { head: PartHead, top: bool },
    /// A MIME body: written to `out`, or dropped when the clash question said Skip.
    Body { body: Body, out: Option<Out>, name: String },
    /// Inside `begin … end`; `table` is known after the first data line.
    Uu { table: Option<Table>, out: Option<Out>, name: String },
    /// After the BinHex line: the file's data fork, then its resource fork
    /// (`resource`: there is one to come).
    Hqx { hex: Box<binhex::BinHex>, out: Option<Out>, name: String, resource: bool },
}

struct Decoder<'j, 'a> {
    job: &'j mut Job<'a>,
    source: PathBuf,
    /// Every file being read: the source, or all its parts.
    reading: Vec<PathBuf>,
    dest_dir: PathBuf,
    /// The input's name without its last extension, for parts that have no name.
    stem: String,
    xxe_file: bool,
    boundaries: Vec<String>,
    unnamed: u32,
    found: u32,
    buf: Vec<u8>,
}

impl Decoder<'_, '_> {
    /// Opens the file for a decoded item, asking first if one of that name exists.
    fn open(&mut self, name: &str) -> Option<Out> {
        let target = self.dest_dir.join(name);
        if target.exists() && self.reading.iter().any(|f| same_file(&target, f)) {
            self.job.summary.note(format!("{}: decoding would overwrite the file being read; choose another folder", target.display()));
            return None;
        }
        let Decision::Write(target) = self.job.resolve(&self.source.display().to_string(), 0, None, &target) else { return None };
        match File::create(&target) {
            Ok(f) => Some(Out { file: BufWriter::new(f), path: target, pending_break: false }),
            Err(e) => {
                self.job.summary.fail(&target, &e);
                None
            }
        }
    }

    fn write(&mut self, out: &mut Option<Out>, bytes: &[u8]) {
        if let Some(o) = out {
            if let Err(e) = o.file.write_all(bytes) {
                self.job.summary.fail(&o.path, &e);
                let path = o.path.clone();
                *out = None;
                let _ = fs::remove_file(path);
            }
        }
    }

    /// Finishes a decoded item; `complete: false` keeps what was decoded and says so.
    fn close(&mut self, out: Option<Out>, name: &str, complete: bool) {
        self.found += 1;
        let Some(mut o) = out else { return };
        if let Err(e) = o.file.flush() {
            return self.job.summary.fail(&o.path, &e);
        }
        self.job.summary.files += 1;
        if !complete {
            self.job.summary.note(format!("{}: {name} ends early; the decoded file is incomplete", self.source.display()));
        }
    }

    /// What a line of BinHex text brought; None when the file is done.
    fn hqx(&mut self, events: Vec<binhex::Event>, mut out: Option<Out>, mut name: String, mut resource: bool) -> Option<(Option<Out>, String, bool)> {
        for event in events {
            match event {
                binhex::Event::File { name: raw, data, resource: size } => {
                    name = safe_name(&raw).unwrap_or_else(|| self.unnamed_name(""));
                    resource = size > 0;
                    if data > 0 || !resource {
                        out = self.open(&name);
                    }
                }
                binhex::Event::Bytes(bytes) => self.write(&mut out, &bytes),
                binhex::Event::ForkEnd(good) => {
                    if !good {
                        self.job.summary.note(format!("{}: the checksum of {name} doesn't match; the decoded file is damaged", self.source.display()));
                    }
                    self.close(out.take(), &name, true);
                    if !std::mem::take(&mut resource) {
                        return None;
                    }
                    // Macintosh files can have a second part (icons, fonts, code): kept beside it.
                    name.push_str(".rsrc");
                    out = self.open(&name);
                }
                binhex::Event::Broken => {
                    self.found += 1;
                    self.job.summary.note(format!("{}: the BinHex text is damaged", self.source.display()));
                    return None;
                }
            }
        }
        Some((out, name, resource))
    }

    /// A boundary line of an open multipart: `Some(true)` at a part's start, `Some(false)` at
    /// the end of the multipart. The stack is cut to match.
    fn boundary(&mut self, line: &[u8]) -> Option<bool> {
        let rest = line.strip_prefix(b"--")?;
        for i in (0..self.boundaries.len()).rev() {
            let b = self.boundaries[i].as_bytes();
            if let Some(after) = rest.strip_prefix(b) {
                let after = trim_end(after);
                if after.is_empty() {
                    self.boundaries.truncate(i + 1);
                    return Some(true);
                }
                if after == b"--" {
                    self.boundaries.truncate(i);
                    return Some(false);
                }
            }
        }
        None
    }

    /// The name for a part without one: `<input>-1.pdf`, … (extension from the content type).
    fn unnamed_name(&mut self, content_type: &str) -> String {
        self.unnamed += 1;
        let ext = match content_type {
            "application/pdf" => "pdf",
            "application/zip" | "application/x-zip-compressed" => "zip",
            "image/jpeg" => "jpg",
            "image/png" => "png",
            "image/gif" => "gif",
            "image/bmp" => "bmp",
            "image/webp" => "webp",
            "text/html" => "html",
            "text/plain" => "txt",
            "message/rfc822" => "eml",
            _ => "bin",
        };
        format!("{}-{}.{ext}", self.stem, self.unnamed)
    }

    /// The mode after a part's headers.
    fn after_headers(&mut self, head: PartHead, top: bool) -> Mode {
        if top && !head.mime {
            return Mode::Skip; // a text that happens to start like a header ("Subject: …")
        }
        if head.content_type.starts_with("multipart/") {
            if let Some(b) = head.boundary {
                self.boundaries.push(b);
            }
            return Mode::Skip; // the preamble, up to the first boundary
        }
        if head.content_type == "message/rfc822" && head.filename.is_none() && head.encoding != "base64" {
            return Mode::Headers { head: PartHead::default(), top: false }; // an attached mail: its own headers follow
        }
        let named = head.filename.or(head.name).and_then(|n| safe_name(&n));
        let base64 = head.encoding == "base64";
        let keep = named.is_some() || (base64 && !head.content_type.starts_with("text/") && !head.content_type.is_empty());
        if !keep {
            return Mode::Skip;
        }
        let name = named.unwrap_or_else(|| self.unnamed_name(&head.content_type));
        let out = self.open(&name);
        let body = match head.encoding.as_str() {
            "base64" => Body::Base64(B64Decoder::default()),
            "quoted-printable" => Body::QuotedPrintable,
            _ => Body::Plain,
        };
        Mode::Body { body, out, name }
    }

    fn run(&mut self, reader: &mut impl BufRead) -> io::Result<bool> {
        let mut line = Vec::new();
        let mut first = true;
        let mut mode = Mode::Skip;
        loop {
            if self.job.cancelled() {
                // Drop whatever is half written.
                if let Mode::Body { out: Some(o), .. } | Mode::Uu { out: Some(o), .. } | Mode::Hqx { out: Some(o), .. } = mode {
                    drop(o.file);
                    let _ = fs::remove_file(o.path);
                }
                return Ok(false);
            }
            line.clear();
            let n = reader.read_until(b'\n', &mut line)?;
            if n == 0 {
                break;
            }
            self.job.summary.bytes += n as u64;
            self.job.tick(&self.source);
            let text = trim_end(&line).to_vec();

            if first {
                if text.is_empty() {
                    continue;
                }
                first = false;
                mode = if is_header(&text) {
                    Mode::Headers { head: PartHead::default(), top: true }
                } else if begin_line(&text).is_none() && (looks_like_base64(&text) || is_armor(&text, b"BEGIN")) {
                    let name = self.bare_name();
                    let out = self.open(&name);
                    Mode::Body { body: Body::Base64(B64Decoder::default()), out, name }
                } else {
                    Mode::Skip
                };
            }

            mode = match mode {
                Mode::Headers { mut head, top } => {
                    if text.is_empty() {
                        head.finish_header();
                        self.after_headers(head, top)
                    } else {
                        head.line(&String::from_utf8_lossy(&text));
                        Mode::Headers { head, top }
                    }
                }
                Mode::Skip => {
                    if let Some(start) = self.boundary(&text) {
                        if start { Mode::Headers { head: PartHead::default(), top: false } } else { Mode::Skip }
                    } else if let Some(name) = begin_line(&text) {
                        let out = self.open(&name);
                        Mode::Uu { table: None, out, name }
                    } else if binhex::is_banner(&text) {
                        Mode::Hqx { hex: Box::default(), out: None, name: String::new(), resource: false }
                    } else {
                        Mode::Skip
                    }
                }
                // certutil -encode and PEM: Base64 between -----BEGIN …----- and -----END …-----.
                Mode::Body { body: Body::Base64(d), out, name } if self.boundaries.is_empty() && is_armor(&text, b"") => {
                    if is_armor(&text, b"END") {
                        self.close(out, &name, true);
                        Mode::Skip
                    } else {
                        Mode::Body { body: Body::Base64(d), out, name }
                    }
                }
                Mode::Body { mut body, mut out, name } => match self.boundary(&text) {
                    Some(start) => {
                        self.close(out, &name, true);
                        if start { Mode::Headers { head: PartHead::default(), top: false } } else { Mode::Skip }
                    }
                    None => {
                        self.buf.clear();
                        let mut buf = std::mem::take(&mut self.buf);
                        match &mut body {
                            Body::Base64(d) => d.feed(&text, &mut buf),
                            Body::QuotedPrintable => {
                                if let Some(o) = &mut out {
                                    if o.pending_break {
                                        buf.extend_from_slice(b"\r\n");
                                    }
                                }
                                let soft = text.last() == Some(&b'=');
                                let content = if soft { &text[..text.len() - 1] } else { &text[..] };
                                buf.extend(qp_bytes(content));
                                if let Some(o) = &mut out {
                                    o.pending_break = !soft;
                                }
                            }
                            Body::Plain => {
                                if let Some(o) = &mut out {
                                    if o.pending_break {
                                        buf.extend_from_slice(b"\r\n");
                                    }
                                    o.pending_break = true;
                                }
                                buf.extend_from_slice(&text);
                            }
                        }
                        self.write(&mut out, &buf);
                        self.buf = buf;
                        Mode::Body { body, out, name }
                    }
                },
                Mode::Hqx { mut hex, out, name, resource } => {
                    let mut events = Vec::new();
                    hex.feed(&text, &mut events);
                    match self.hqx(events, out, name, resource) {
                        Some((out, name, resource)) => Mode::Hqx { hex, out, name, resource },
                        None => Mode::Skip,
                    }
                }
                Mode::Uu { table, mut out, name } => {
                    if let Some(start) = self.boundary(&text) {
                        self.close(out, &name, false);
                        if start { Mode::Headers { head: PartHead::default(), top: false } } else { Mode::Skip }
                    } else if text == b"end" {
                        self.close(out, &name, true);
                        Mode::Skip
                    } else if text.is_empty() {
                        Mode::Uu { table, out, name }
                    } else {
                        let table = table.unwrap_or_else(|| guess_table(&text, self.xxe_file));
                        self.buf.clear();
                        let mut buf = std::mem::take(&mut self.buf);
                        if uu_decode_line(&text, table, &mut buf).is_some() {
                            self.write(&mut out, &buf);
                        }
                        self.buf = buf;
                        Mode::Uu { table: Some(table), out, name }
                    }
                }
            };
        }
        match mode {
            Mode::Body { out, name, body } => {
                // A bare Base64 file, or a part the mail cut off without its closing boundary.
                let complete = self.boundaries.is_empty() || matches!(body, Body::Base64(ref d) if d.done);
                if let Body::Base64(d) = &body {
                    if d.junk > 0 && out.is_some() {
                        self.job.summary.note(format!("{}: {} characters in {name} aren't Base64 and were left out", self.source.display(), d.junk));
                    }
                }
                self.close(out, &name, complete);
            }
            Mode::Uu { out, name, .. } => self.close(out, &name, false),
            Mode::Hqx { out, name, .. } if !name.is_empty() => self.close(out, &name, false),
            _ => {}
        }
        Ok(true)
    }

    /// `photo.jpg.b64` → `photo.jpg`; `data.txt` → `data.txt.bin`.
    fn bare_name(&self) -> String {
        let file = self.source.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let lower = file.to_ascii_lowercase();
        for ext in [".b64", ".base64", ".mim", ".mime"] {
            if lower.ends_with(ext) && file.len() > ext.len() {
                return file[..file.len() - ext.len()].to_string();
            }
        }
        format!("{file}.bin")
    }
}

fn trim_end(line: &[u8]) -> &[u8] {
    let mut end = line.len();
    while end > 0 && matches!(line[end - 1], b'\r' | b'\n') {
        end -= 1;
    }
    &line[..end]
}

/// `Name: value`, a header line (the name is printable ASCII without spaces).
fn is_header(line: &[u8]) -> bool {
    match line.iter().position(|&b| b == b':') {
        Some(i) if i > 0 => line[..i].iter().all(|&b| (0x21..0x7F).contains(&b)),
        _ => false,
    }
}

/// `-----BEGIN CERTIFICATE-----` (`word` "BEGIN"), `-----END …-----` ("END"), or either ("").
fn is_armor(line: &[u8], word: &[u8]) -> bool {
    line.len() > 10
        && line.ends_with(b"-----")
        && line.strip_prefix(b"-----").is_some_and(|rest| rest.starts_with(word) && rest.first().is_some_and(u8::is_ascii_uppercase))
}

/// A line that is nothing but Base64 (at least 8 characters, a multiple of 4 with padding).
fn looks_like_base64(line: &[u8]) -> bool {
    let body = trim_end(line);
    body.len() >= 8
        && body.len() % 4 == 0
        && body.iter().all(|&c| c.is_ascii_alphanumeric() || c == b'+' || c == b'/' || c == b'=')
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Decodes everything encoded in `paths` into `dest_dir`. Of a file in parts any one is enough;
/// it is decoded once, also when several of its parts are given. The summary counts the files
/// written.
pub fn decode_files(paths: &[PathBuf], dest_dir: &Path, job: &mut Job) {
    let mut done = HashSet::new();
    for path in paths {
        if job.cancelled() {
            return;
        }
        if !done.contains(&key_of(path)) {
            decode_one(path, dest_dir, job, &mut done);
        }
    }
}

fn key_of(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

fn decode_one(path: &Path, dest_dir: &Path, job: &mut Job, done: &mut HashSet<String>) {
    match fs::metadata(path) {
        Ok(m) if m.is_dir() => return job.summary.note(format!("{}: Decode works on files, not folders", path.display())),
        Ok(_) => {}
        Err(e) => return job.summary.fail(path, &e),
    }
    let parts = match parts::collect(path) {
        Ok(parts) => parts.unwrap_or_else(|| vec![(path.to_path_buf(), 0)]),
        Err(msg) => return job.summary.note(msg),
    };
    let reading: Vec<PathBuf> = parts.iter().map(|(p, _)| p.clone()).collect();
    done.extend(reading.iter().map(|p| key_of(p)));
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = Path::new(&name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| name.clone());
    let xxe_file = name.to_ascii_lowercase().ends_with(".xxe");
    let mut d = Decoder {
        job,
        source: path.to_path_buf(),
        reading,
        dest_dir: dest_dir.to_path_buf(),
        stem,
        xxe_file,
        boundaries: Vec::new(),
        unnamed: 0,
        found: 0,
        buf: Vec::new(),
    };
    let mut reader = BufReader::with_capacity(1 << 16, parts::Chain::new(parts));
    match d.run(&mut reader) {
        Ok(true) if d.found == 0 => {
            d.job.summary.note(format!("{}: nothing encoded found (MIME / Base64, UUE, XXE or BinHex)", path.display()));
        }
        Ok(_) => {}
        Err(e) => d.job.summary.fail(path, &e),
    }
}

/// Decodes `path` into a temporary folder and returns the files: for comparing an encoded file
/// with a plain one.
pub fn decode_to_temp(path: &Path) -> Result<Vec<PathBuf>, String> {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    ("decoded", path).hash(&mut hasher);
    let dir = crate::archive::temp_root().join(format!("{:016x}", hasher.finish()));
    let _ = fs::remove_dir_all(&dir); // from an earlier comparison
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let (mut report, mut ask) = (|_: &crate::file_ops::Progress| {}, |_: &crate::file_ops::Conflict| crate::file_ops::Answer::Cancel);
    let mut job = Job::new(crate::file_ops::Overwrite::Rename, &cancel, &mut report, &mut ask);
    decode_files(&[path.to_path_buf()], &dir, &mut job);
    if let (0, Some(first)) = (job.summary.files, job.summary.errors.first()) {
        return Err(first.clone());
    }
    let mut files: Vec<PathBuf> = fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect();
    files.sort();
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_ops::{Answer, Conflict, Overwrite, Progress, Summary};
    use std::sync::atomic::AtomicBool;

    fn with_job(f: impl FnOnce(&mut Job)) -> Summary {
        let cancel = AtomicBool::new(false);
        let mut report = |_: &Progress| {};
        let mut ask = |_: &Conflict| Answer::Overwrite;
        let mut job = Job::new(Overwrite::Ask, &cancel, &mut report, &mut ask);
        f(&mut job);
        job.summary
    }

    fn decode_file(path: &Path, dest_dir: &Path, job: &mut Job) {
        decode_files(&[path.to_path_buf()], dest_dir, job);
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dp-codec-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("enc")).unwrap();
        fs::create_dir_all(dir.join("out")).unwrap();
        dir
    }

    #[test]
    fn known_values() {
        let mut out = Vec::new();
        uu_line(b"Cat", Table::Uu, &mut out);
        assert_eq!(out, b"#0V%T\r\n");
        out.clear();
        uu_line(b"Cat", Table::Xx, &mut out);
        assert_eq!(out, b"1Eq3o\r\n");
        out.clear();
        b64_line(b"Many", &mut out);
        assert_eq!(out, b"TWFueQ==\r\n");
        let mut back = Vec::new();
        uu_decode_line(b"#0V%T", Table::Uu, &mut back).unwrap();
        uu_decode_line(b"1Eq3o", Table::Xx, &mut back).unwrap();
        assert_eq!(back, b"CatCat");
        assert_eq!(guess_table(b"1Eq3o", false), Table::Xx);
        assert_eq!(guess_table(b"#0V%T", false), Table::Uu);
    }

    #[test]
    fn every_format_round_trips_every_length() {
        let dir = scratch("round");
        for format in [Format::Mime, Format::Uue, Format::Xxe] {
            for len in [0usize, 1, 2, 3, 44, 45, 46, 56, 57, 58, 1000, 70_000] {
                let name = format!("data {len} é.bin");
                let data: Vec<u8> = (0..len).map(|i| (i * 31 % 256) as u8).collect();
                fs::write(dir.join(&name), &data).unwrap();
                let s = with_job(|job| encode_file(&dir.join(&name), &dir.join("enc"), format, Limit::default(), job));
                assert!(s.errors.is_empty(), "{format:?} {len}: {:?}", s.errors);
                let encoded = dir.join("enc").join(format!("{name}.{}", format.extension()));
                let head = prologue(&name, format).len() as u64;
                assert_eq!(fs::metadata(&encoded).unwrap().len(), encoded_size(len as u64, format, head), "{format:?} {len}");
                let s = with_job(|job| decode_file(&encoded, &dir.join("out"), job));
                assert!(s.errors.is_empty(), "{format:?} {len}: {:?}", s.errors);
                assert_eq!(s.files, 1);
                assert_eq!(fs::read(dir.join("out").join(&name)).unwrap(), data, "{format:?} {len}");
            }
        }
        let text = fs::read_to_string(dir.join("enc/data 1000 é.bin.b64")).unwrap();
        assert!(text.contains("filename=\"=?UTF-8?B?"), "{text}");
        let body = text.split("\r\n\r\n").nth(1).unwrap();
        assert!(body.lines().all(|l| l.len() <= 76) && body.lines().next().unwrap().len() == 76);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn parts_hold_what_fits_and_decode_from_any_of_them() {
        let dir = scratch("parts");
        let data: Vec<u8> = (0..1000).map(|i| (i * 7 % 256) as u8).collect();
        let name = "a 1.bin";
        fs::write(dir.join(name), &data).unwrap();
        for (format, limit, count, most) in [
            (Format::Mime, Limit { lines: Some(5), bytes: None }, 4, 5 * 78),
            (Format::Uue, Limit { lines: None, bytes: Some(400) }, 4, 400),
            (Format::Xxe, Limit { lines: Some(100), bytes: Some(1300) }, 2, 1300),
        ] {
            let s = with_job(|job| encode_file(&dir.join(name), &dir.join("enc"), format, limit, job));
            assert!(s.errors.is_empty(), "{format:?}: {:?}", s.errors);
            assert_eq!(s.files, count, "{format:?}");
            let part = |n: u64| dir.join("enc").join(format!("{name}.{n:03}.{}", format.extension()));
            for n in 1..=count {
                let text = fs::read_to_string(part(n)).unwrap();
                let body = text.rsplit("\r\n\r\n").next().unwrap();
                let body = body.strip_prefix("begin 644 a 1.bin\r\n").unwrap_or(body);
                assert!(body.len() <= most, "{format:?} {n}: {}", body.len());
            }
            // From the middle, and all of them marked: one file either way.
            let all: Vec<PathBuf> = (1..=count).rev().map(part).collect();
            for given in [vec![part(2)], all] {
                let _ = fs::remove_file(dir.join("out").join(name));
                let s = with_job(|job| decode_files(&given, &dir.join("out"), job));
                assert!(s.errors.is_empty(), "{format:?}: {:?}", s.errors);
                assert_eq!((s.files, fs::read(dir.join("out").join(name)).unwrap()), (1, data.clone()), "{format:?}");
            }
            assert_eq!(fs::read(&decode_to_temp(&part(1)).unwrap()[0]).unwrap(), data);
            fs::remove_file(part(2)).unwrap();
            let s = with_job(|job| decode_file(&part(1), &dir.join("out"), job));
            assert_eq!(s.files, 0);
            assert!(s.errors[0].contains("part 2 of"), "{:?}", s.errors);
        }
        // Everything fits: one ordinary file.
        let s = with_job(|job| encode_file(&dir.join(name), &dir.join("enc"), Format::Uue, Limit { lines: Some(23), bytes: None }, job));
        assert_eq!(s.files, 1);
        assert!(dir.join("enc/a 1.bin.uue").is_file());
        let s = with_job(|job| encode_file(&dir.join(name), &dir.join("enc"), Format::Uue, Limit { lines: None, bytes: Some(10) }, job));
        assert!(s.errors[0].contains("too small"), "{:?}", s.errors);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn binhex_files_inside_text() {
        let dir = scratch("hqx");
        let text = binhex::tests::encode(b"Read/Me", b"hello  world", b"icon");
        fs::write(dir.join("m.hqx"), format!("Here it is.\r\n{text}Bye\r\n")).unwrap();
        let s = with_job(|job| decode_file(&dir.join("m.hqx"), &dir.join("out"), job));
        assert!(s.errors.is_empty(), "{:?}", s.errors);
        assert_eq!(s.files, 2);
        assert_eq!(fs::read(dir.join("out/Me")).unwrap(), b"hello  world");
        assert_eq!(fs::read(dir.join("out/Me.rsrc")).unwrap(), b"icon");
        let cut = &text[..text.len() - 20];
        fs::write(dir.join("cut.hqx"), cut).unwrap();
        let s = with_job(|job| decode_file(&dir.join("cut.hqx"), &dir.join("out"), job));
        assert!(s.errors[0].contains("incomplete"), "{:?}", s.errors);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn mail_with_nested_parts_and_encoded_names() {
        let dir = scratch("mail");
        let mail = "From: a@example.com\r\n\
Subject: files\r\n\
MIME-Version: 1.0\r\n\
Content-Type: multipart/mixed;\r\n boundary=\"outer\"\r\n\
\r\n\
This is a multi-part message.\r\n\
--outer\r\n\
Content-Type: multipart/alternative; boundary=inner\r\n\
\r\n\
--inner\r\n\
Content-Type: text/plain; charset=utf-8\r\n\
Content-Transfer-Encoding: base64\r\n\
\r\n\
SGVsbG8=\r\n\
--inner\r\n\
Content-Type: text/html\r\n\
\r\n\
<p>Hello</p>\r\n\
--inner--\r\n\
--outer\r\n\
Content-Type: application/octet-stream; name=\"=?ISO-8859-1?Q?caf=E9?= =?UTF-8?B?LnR4dA==?=\"\r\n\
Content-Transfer-Encoding: base64\r\n\
\r\n\
aGVsbG8g\r\n\
d29ybGQ=\r\n\
--outer\r\n\
Content-Type: text/plain\r\n\
Content-Transfer-Encoding: quoted-printable\r\n\
Content-Disposition: attachment; filename*=UTF-8''%E2%82%AC%20notes.txt\r\n\
\r\n\
one=3Dtwo and a soft=\r\n\
\x20break\r\n\
last line\r\n\
--outer\r\n\
Content-Type: application/pdf\r\n\
Content-Transfer-Encoding: base64\r\n\
\r\n\
JVBERi0=\r\n\
--outer--\r\n\
epilogue\r\n";
        fs::write(dir.join("mail.eml"), mail).unwrap();
        let s = with_job(|job| decode_file(&dir.join("mail.eml"), &dir.join("out"), job));
        assert!(s.errors.is_empty(), "{:?}", s.errors);
        assert_eq!(s.files, 3);
        assert_eq!(fs::read_to_string(dir.join("out/café.txt")).unwrap(), "hello world");
        assert_eq!(fs::read_to_string(dir.join("out/€ notes.txt")).unwrap(), "one=two and a soft break\r\nlast line");
        assert_eq!(fs::read(dir.join("out/mail-1.pdf")).unwrap(), b"%PDF-");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn uu_inside_text_bare_base64_and_unsafe_names() {
        let dir = scratch("misc");
        let text = "Hi, the file is below.\r\n\r\nbegin 644 ../../evil:name.txt\r\n#0V%T\r\n`\r\nend\r\nBye\r\n";
        fs::write(dir.join("note.txt"), text).unwrap();
        let s = with_job(|job| decode_file(&dir.join("note.txt"), &dir.join("out"), job));
        assert!(s.errors.is_empty(), "{:?}", s.errors);
        assert_eq!(fs::read(dir.join("out/evil_name.txt")).unwrap(), b"Cat");

        fs::write(dir.join("hello.txt.b64"), "aGVsbG8gd29y\r\nbGQ=\r\n").unwrap();
        let s = with_job(|job| decode_file(&dir.join("hello.txt.b64"), &dir.join("out"), job));
        assert!(s.errors.is_empty(), "{:?}", s.errors);
        assert_eq!(fs::read_to_string(dir.join("out/hello.txt")).unwrap(), "hello world");

        // certutil -encode: Base64 between armour lines ("-" would otherwise count as Base64).
        fs::write(dir.join("cert.txt.b64"), "-----BEGIN CERTIFICATE-----\r\naGVsbG8gd29y\r\nbGQ=\r\n-----END CERTIFICATE-----\r\n").unwrap();
        let s = with_job(|job| decode_file(&dir.join("cert.txt.b64"), &dir.join("out"), job));
        assert!(s.errors.is_empty(), "{:?}", s.errors);
        assert_eq!(fs::read_to_string(dir.join("out/cert.txt")).unwrap(), "hello world");

        fs::write(dir.join("plain.txt"), "Subject: nothing here\r\n\r\nJust text.\r\n").unwrap();
        let s = with_job(|job| decode_file(&dir.join("plain.txt"), &dir.join("out"), job));
        assert!(s.errors[0].contains("nothing encoded"), "{:?}", s.errors);

        // A block cut short keeps what it had and says so.
        fs::write(dir.join("cut.uue"), "begin 644 cut.bin\r\n#0V%T\r\n").unwrap();
        let s = with_job(|job| decode_file(&dir.join("cut.uue"), &dir.join("out"), job));
        assert_eq!(s.files, 1);
        assert!(s.errors[0].contains("incomplete"), "{:?}", s.errors);

        assert_eq!(safe_name("C:\\x\\..\\a?.txt").as_deref(), Some("a_.txt"));
        assert_eq!(safe_name(".."), None);
        assert_eq!(safe_name("name. "), Some("name".into()));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refuses_folders_and_never_overwrites_the_input() {
        let dir = scratch("guard");
        let s = with_job(|job| encode_file(&dir.join("enc"), &dir.join("out"), Format::Uue, Limit::default(), job));
        assert!(s.errors[0].contains("not folders"));
        fs::write(dir.join("same.uue"), "begin 644 same.uue\r\n#0V%T\r\n`\r\nend\r\n").unwrap();
        let s = with_job(|job| decode_file(&dir.join("same.uue"), &dir, job));
        assert!(s.errors[0].contains("overwrite the file being read"), "{:?}", s.errors);
        assert!(fs::read_to_string(dir.join("same.uue")).unwrap().starts_with("begin"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn auto_rename_picks_the_next_free_name() {
        let dir = scratch("rename");
        fs::write(dir.join("cat.uue"), "begin 644 cat.txt\r\n#0V%T\r\n`\r\nend\r\n").unwrap();
        fs::write(dir.join("dot.uue"), "begin 644 .profile\r\n#0V%T\r\n`\r\nend\r\n").unwrap();
        let cancel = AtomicBool::new(false);
        let mut report = |_: &Progress| {};
        let mut ask = |_: &Conflict| -> Answer { panic!("auto-rename never asks") };
        let mut job = Job::new(Overwrite::Rename, &cancel, &mut report, &mut ask);
        for _ in 0..3 {
            decode_file(&dir.join("cat.uue"), &dir.join("out"), &mut job);
        }
        decode_file(&dir.join("dot.uue"), &dir.join("out"), &mut job);
        decode_file(&dir.join("dot.uue"), &dir.join("out"), &mut job);
        assert!(job.summary.errors.is_empty(), "{:?}", job.summary.errors);
        for name in ["cat.txt", "cat (2).txt", "cat (3).txt", ".profile", ".profile (2)"] {
            assert_eq!(fs::read(dir.join("out").join(name)).unwrap(), b"Cat", "{name}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
