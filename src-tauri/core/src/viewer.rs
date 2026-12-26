//! The F3 viewer (the original's "Lister"): reads only the part of a file that is on screen.
//!
//! Nothing here reads a whole file (except an image the user asked to see). Every request seeks
//! to an offset and reads at most a few blocks: the first page of a 500 MB file costs one 64 KB
//! read. Text mode works on lines, found by scanning forward or backward from a byte offset;
//! binary and hex modes are plain offset arithmetic over `read_at`; search streams the file in
//! 1 MB blocks. The functions are generic over `Read + Seek` so the tests can count exactly how
//! many bytes each request reads.

pub mod charset;
pub mod copy;

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Bytes looked at to tell text, binary and images apart.
pub const SNIFF: usize = 8 * 1024;
/// Read size when scanning for lines.
pub const BLOCK: usize = 64 * 1024;
/// A longer line is shown in pieces of this many bytes (so one huge line can't stall a page).
pub const MAX_LINE: usize = 4 * 1024;
/// How far back to look for the start of a line before treating it as a piece of a longer one.
pub const MAX_BACK: u64 = 1024 * 1024;
/// Most bytes one `read_at` request returns (binary / hex pages are far smaller).
pub const MAX_READ: usize = 4 * 1024 * 1024;
/// Search block size.
pub const FIND_BLOCK: usize = 1024 * 1024;
/// Largest image the image mode loads (the only mode that reads a whole file).
pub const MAX_IMAGE: u64 = 256 * 1024 * 1024;

/// How text is stored: UTF-8 (a line that isn't valid UTF-8 shows in the Windows charset), or
/// UTF-16 with a byte order mark (common for files Windows writes), read in 2-byte units.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Enc {
    #[default]
    Utf8,
    Utf16le,
    Utf16be,
    /// Forced: UTF-8 throughout, with a mark (�) for bytes that aren't.
    Utf8only,
    /// Forced: the Windows charset, also where the bytes would be valid UTF-8.
    Ansi,
    /// Forced: the DOS (OEM) charset of this PC.
    Dos,
}

impl Enc {
    /// Two bytes per unit.
    fn wide(self) -> bool {
        matches!(self, Enc::Utf16le | Enc::Utf16be)
    }
    fn unit(self) -> usize {
        if self.wide() { 2 } else { 1 }
    }
    /// The character starting at byte `i` of `s` is the ASCII character `c`.
    fn is(self, s: &[u8], i: usize, c: u8) -> bool {
        match self {
            Enc::Utf16le => i + 1 < s.len() && s[i] == c && s[i + 1] == 0,
            Enc::Utf16be => i + 1 < s.len() && s[i] == 0 && s[i + 1] == c,
            _ => s[i] == c,
        }
    }
    /// A search term as bytes in this encoding (none when it has characters the charset lacks).
    pub fn encode(self, text: &str) -> Vec<u8> {
        match self {
            Enc::Utf8 | Enc::Utf8only => text.as_bytes().to_vec(),
            Enc::Ansi => charset::to_ansi(text).unwrap_or_default(),
            Enc::Dos => charset::to_dos(text).unwrap_or_default(),
            Enc::Utf16le => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
            Enc::Utf16be => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        }
    }
}

/// What the viewer opens with.
#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FileView {
    pub size: u64,
    /// "text", "binary" or "image": decides the starting mode (1, 3 or 4).
    pub kind: &'static str,
    /// For images: the MIME type for the preview.
    pub mime: Option<&'static str>,
    /// Where text starts (after a byte order mark).
    pub text_start: u64,
    pub encoding: Enc,
}

/// Image types the viewer shows (mode 4), by file extension, with their MIME type.
pub const IMAGE_EXTENSIONS: &[(&str, &str)] = &[
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("bmp", "image/bmp"),
    ("svg", "image/svg+xml"),
    ("ico", "image/x-icon"),
];

/// The image MIME type a file name's extension stands for (any case), if it is one.
pub fn image_mime_by_name(name: &str) -> Option<&'static str> {
    let ext = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    IMAGE_EXTENSIONS.iter().find(|(e, _)| *e == ext).map(|(_, mime)| *mime)
}

/// The image type the first bytes prove, if any. The formats with a strong signature (PNG,
/// JPEG, GIF, WebP) are told apart by their bytes alone; BMP's and ICO's signatures are only
/// two or four bytes, so they also need the matching extension (`by_name`), and SVG is text,
/// so it needs the extension and an `<svg` tag in the first bytes.
pub fn image_mime_by_magic(head: &[u8], by_name: Option<&str>) -> Option<&'static str> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    match by_name {
        Some("image/bmp") if head.starts_with(b"BM") => Some("image/bmp"),
        Some("image/x-icon") if head.starts_with(&[0, 0, 1, 0]) => Some("image/x-icon"),
        Some("image/svg+xml") if !head.contains(&0) && contains_ignore_case(head, b"<svg") => Some("image/svg+xml"),
        _ => None,
    }
}

fn contains_ignore_case(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle))
}

/// Tells text, binary and images apart from the first bytes and the name, before any text is
/// read: an image (by its signature, see `image_mime_by_magic`) opens in image mode (4). A file
/// named like an image whose bytes aren't one (damaged, or misnamed) opens as binary (hex,
/// mode 3), never as text, so a broken picture can't be decoded line by line.
pub fn sniff(head: &[u8], name: &str, size: u64) -> FileView {
    let by_name = image_mime_by_name(name);
    if let Some(mime) = image_mime_by_magic(head, by_name) {
        return FileView { size, kind: "image", mime: Some(mime), text_start: 0, encoding: Enc::Utf8 };
    }
    // Named as a raster image but without its signature (an empty file is just empty text).
    if by_name.is_some_and(|m| m != "image/svg+xml") && !head.is_empty() {
        return FileView { size, kind: "binary", mime: None, text_start: 0, encoding: Enc::Utf8 };
    }
    let text = |text_start, encoding| FileView { size, kind: "text", mime: None, text_start, encoding };
    if head.starts_with(&[0xFF, 0xFE]) {
        return text(2, Enc::Utf16le);
    }
    if head.starts_with(&[0xFE, 0xFF]) {
        return text(2, Enc::Utf16be);
    }
    let bom = if head.starts_with(&[0xEF, 0xBB, 0xBF]) { 3 } else { 0 };
    let kind = if head.contains(&0) { "binary" } else { "text" };
    FileView { size, kind, mime: None, text_start: bom, encoding: Enc::Utf8 }
}

/// How F3 opens a file: reads at most its first `SNIFF` bytes (never the whole file, however
/// large, and never as text) and decides the starting mode. Used by `view_open` and by the
/// viewer window command, which both run it off the main thread.
pub fn route<R: Read + Seek>(r: &mut R, name: &str, size: u64) -> io::Result<FileView> {
    let head = read_at(r, 0, SNIFF.min(size as usize))?;
    Ok(sniff(&head, name, size))
}

/// `route` for a file on disk.
pub fn route_path(path: &str) -> Result<FileView, String> {
    let (mut file, size) = open(path)?;
    let name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    route(&mut file, &name, size).map_err(|e| format!("{path}: {e}"))
}

/// Reads up to `len` bytes at `offset` (fewer at the end of the file).
pub fn read_at<R: Read + Seek>(r: &mut R, offset: u64, len: usize) -> io::Result<Vec<u8>> {
    let len = len.min(MAX_READ);
    r.seek(SeekFrom::Start(offset))?;
    let mut buf = vec![0; len];
    let mut filled = 0;
    while filled < len {
        let n = r.read(&mut buf[filled..])?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    buf.truncate(filled);
    Ok(buf)
}

/// Windows-1252 for bytes 0x80..=0x9F (the rest of the byte range maps to the same code point).
pub const CP1252: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
];

/// Text of one line. UTF-8 lines that aren't valid UTF-8 use the Windows (ANSI) character set,
/// as the original does by default. Control characters other than tab show as `·`.
pub fn decode(bytes: &[u8], enc: Enc) -> String {
    let text: String = match enc {
        Enc::Utf16le | Enc::Utf16be => {
            let units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|c| if enc == Enc::Utf16le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) })
                .collect();
            String::from_utf16_lossy(&units)
        }
        Enc::Utf8only => String::from_utf8_lossy(bytes).into_owned(),
        Enc::Ansi => charset::ansi(bytes),
        Enc::Dos => charset::dos(bytes),
        Enc::Utf8 => match std::str::from_utf8(bytes) {
            Ok(s) => s.to_string(),
            // A piece of a long line whose last character is cut in two (only when a line runs
            // over MAX_BACK, where the real line start isn't known): still UTF-8.
            Err(e) if bytes.len() == MAX_LINE && e.error_len().is_none() && bytes.len() - e.valid_up_to() < 4 => {
                String::from_utf8_lossy(bytes).into_owned()
            }
            Err(_) => charset::ansi(bytes),
        },
    };
    text.chars().map(|c| if c.is_control() && c != '\t' { '·' } else { c }).collect()
}

/// The line at the start of `slice`: how many bytes to show and where the next line starts.
/// A line ends at `\n` (a `\r` before it isn't shown); without one within MAX_LINE bytes it's
/// shown in pieces of at most MAX_LINE bytes, each cut on a character boundary (`piece_len`),
/// so no piece starts or ends inside a UTF-8 sequence or a UTF-16 surrogate pair. `at_eof`:
/// `slice` runs to the end of the file. None: more bytes are needed to decide.
fn split_line(slice: &[u8], at_eof: bool, enc: Enc) -> Option<(usize, usize)> {
    let u = enc.unit();
    let limit = slice.len().min(MAX_LINE) / u * u;
    let newline = match enc {
        _ if !enc.wide() => memchr::memchr(b'\n', &slice[..limit]),
        _ => (0..limit).step_by(u).find(|&i| enc.is(slice, i, b'\n')),
    };
    if let Some(i) = newline {
        let shown = if i >= u && enc.is(slice, i - u, b'\r') { i - u } else { i };
        return Some((shown, i + u));
    }
    if limit == MAX_LINE {
        // A piece of a longer line. Where to cut depends on the byte after MAX_LINE (is it the
        // rest of a character?), so that byte must be there, unless the file ends exactly here.
        if slice.len() > MAX_LINE {
            let n = piece_len(slice, enc);
            return Some((n, n));
        }
        if at_eof {
            return Some((slice.len(), slice.len()));
        }
        return None;
    }
    if at_eof {
        // The rest of the file (an odd last byte of UTF-16 included, so the loop always ends).
        return (!slice.is_empty()).then_some((slice.len(), slice.len()));
    }
    None
}

/// Length of a piece of a long line: MAX_LINE bytes, or a little less so the cut falls on a
/// character boundary. `slice` holds more than MAX_LINE bytes. UTF-8: back up over at most three
/// continuation bytes (bytes that aren't UTF-8 at all are cut at MAX_LINE); UTF-16: don't end
/// on the first half of a surrogate pair.
pub fn piece_len(slice: &[u8], enc: Enc) -> usize {
    debug_assert!(slice.len() > MAX_LINE);
    let continuation = |b: u8| b & 0xC0 == 0x80;
    match enc {
        Enc::Ansi | Enc::Dos => MAX_LINE,
        Enc::Utf8 | Enc::Utf8only => {
            let mut n = MAX_LINE;
            while n > MAX_LINE - 3 && continuation(slice[n]) {
                n -= 1;
            }
            if continuation(slice[n]) { MAX_LINE } else { n }
        }
        Enc::Utf16le | Enc::Utf16be => {
            let i = MAX_LINE - 2;
            let unit = if enc == Enc::Utf16le { u16::from_le_bytes([slice[i], slice[i + 1]]) } else { u16::from_be_bytes([slice[i], slice[i + 1]]) };
            if (0xD800..0xDC00).contains(&unit) { MAX_LINE - 2 } else { MAX_LINE }
        }
    }
}

/// One line on screen: where it starts in the file, its text, and (for a search hit) which
/// part to highlight, in UTF-16 units of `text` (JavaScript string positions).
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub start: u64,
    pub text: String,
    pub mark: Option<(usize, usize)>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Lines {
    pub lines: Vec<Line>,
    /// Where the line after the last one starts.
    pub next: u64,
    pub eof: bool,
}

/// UTF-16 position in the decoded line of byte `n` of its bytes.
fn utf16_at(bytes: &[u8], n: usize, enc: Enc) -> usize {
    decode(&bytes[..n.min(bytes.len())], enc).encode_utf16().count()
}

/// Up to `count` lines from `offset` (a line start). `mark` is a byte range (start, length) to
/// highlight, e.g. a search hit.
pub fn lines_from<R: Read + Seek>(
    r: &mut R,
    size: u64,
    offset: u64,
    count: usize,
    enc: Enc,
    mark: Option<(u64, u64)>,
) -> io::Result<Lines> {
    let mut lines = Vec::new();
    let mut pos = offset.min(size);
    let mut buf: Vec<u8> = Vec::new();
    let mut buf_start = pos;
    while lines.len() < count && pos < size {
        let rel = (pos - buf_start) as usize;
        let buf_end = buf_start + buf.len() as u64;
        let Some((shown, advance)) = split_line(&buf[rel..], buf_end >= size, enc) else {
            // Keep the unread part and read the next block after it.
            buf.drain(..rel);
            buf_start = pos;
            let more = read_at(r, buf_start + buf.len() as u64, BLOCK)?;
            if more.is_empty() {
                break;
            }
            buf.extend(more);
            continue;
        };
        let bytes = &buf[rel..rel + shown];
        let line_mark = mark.and_then(|(m, len)| {
            let (a, b) = (m.max(pos), (m + len).min(pos + shown as u64));
            (a < b).then(|| (utf16_at(bytes, (a - pos) as usize, enc), utf16_at(bytes, (b - pos) as usize, enc)))
        });
        lines.push(Line { start: pos, text: decode(bytes, enc), mark: line_mark });
        pos += advance as u64;
    }
    Ok(Lines { lines, next: pos, eof: pos >= size })
}

/// Start of the line that ends just before `offset` (`offset` being a line start), counting
/// long lines in pieces the way `lines_from` does. `floor` is where text starts (after a byte
/// order mark); positions stay aligned to it for UTF-16.
pub fn prev_line_start<R: Read + Seek>(
    r: &mut R,
    size: u64,
    offset: u64,
    floor: u64,
    enc: Enc,
) -> io::Result<u64> {
    back_lines(r, size, offset, 1, floor, enc)
}

/// Every line start in `[from, to)`, `from` being a line start, cut as `lines_from` cuts them.
pub fn starts_between<R: Read + Seek>(r: &mut R, size: u64, from: u64, to: u64, enc: Enc) -> io::Result<Vec<u64>> {
    let mut starts = Vec::new();
    let to = to.min(size);
    let mut pos = from;
    let mut buf: Vec<u8> = Vec::new();
    let mut buf_start = pos;
    while pos < to {
        let rel = (pos - buf_start) as usize;
        let buf_end = buf_start + buf.len() as u64;
        match split_line(&buf[rel..], buf_end >= size, enc) {
            Some((_, advance)) if advance > 0 => {
                starts.push(pos);
                pos += advance as u64;
            }
            Some(_) => break,
            None => {
                buf.drain(..rel);
                buf_start = pos;
                let more = read_at(r, buf_start + buf.len() as u64, BLOCK)?;
                if more.is_empty() {
                    starts.push(pos); // what's left of a file that changed size meanwhile
                    break;
                }
                buf.extend(more);
            }
        }
    }
    Ok(starts)
}

/// Start of the line holding byte `offset` (where a scroll-bar drag lands).
pub fn line_start_at<R: Read + Seek>(r: &mut R, size: u64, offset: u64, floor: u64, enc: Enc) -> io::Result<u64> {
    let u = enc.unit() as u64;
    if size <= floor {
        return Ok(floor);
    }
    let at = floor + (offset.clamp(floor, size - 1) - floor) / u * u;
    prev_line_start(r, size, at + u, floor, enc)
}

/// Start of the line `count` lines before `offset`. One backward scan finds a real line start
/// (just after a `\n`) with at least `count` lines between it and `offset`; the lines from
/// there are then cut forward exactly as `lines_from` cuts them, so going back never disagrees
/// with going forward (long lines' pieces included).
pub fn back_lines<R: Read + Seek>(
    r: &mut R,
    size: u64,
    offset: u64,
    count: usize,
    floor: u64,
    enc: Enc,
) -> io::Result<u64> {
    let u = enc.unit() as u64;
    let align = |x: u64| floor + (x.saturating_sub(floor)) / u * u;
    let offset = align(offset.min(size));
    if count == 0 || offset <= floor {
        return Ok(offset.max(floor));
    }
    // The unit before `offset` ends the previous line (its '\n'), so the scan starts below it.
    // A line with no '\n' for MAX_BACK bytes is taken to start there (pieces stay MAX_LINE-ish).
    let lower = align(offset.saturating_sub(MAX_BACK + count as u64 * MAX_LINE as u64).max(floor));
    let mut end = offset - u;
    let mut found = 0;
    let mut start = lower;
    'scan: while end > lower {
        let from = align(end.saturating_sub(BLOCK as u64).max(lower));
        let block = read_at(r, from, (end - from) as usize)?;
        let mut i = block.len();
        loop {
            let hit = match enc {
                _ if !enc.wide() => memchr::memrchr(b'\n', &block[..i]),
                _ => (0..i / u as usize).rev().map(|k| k * u as usize).find(|&k| enc.is(&block, k, b'\n')),
            };
            let Some(k) = hit else { break };
            found += 1;
            if found == count {
                start = from + k as u64 + u;
                break 'scan;
            }
            i = k;
        }
        end = from;
    }
    let starts = starts_between(r, size, start, offset, enc)?;
    Ok(starts.len().checked_sub(count).map_or(start, |i| starts[i]))
}

/// Streams the file in FIND_BLOCK pieces looking for `needle`, forward from `from` or backward
/// from just before it. Case-insensitive search folds ASCII letters (also in UTF-16).
pub fn find<R: Read + Seek>(
    r: &mut R,
    size: u64,
    from: u64,
    needle: &[u8],
    ignore_case: bool,
    backwards: bool,
) -> io::Result<Option<u64>> {
    find_until(r, size, from, needle, ignore_case, backwards, &AtomicBool::new(false))
}

/// `find` that ends without a hit as soon as `cancel` is set.
pub fn find_until<R: Read + Seek>(
    r: &mut R,
    size: u64,
    from: u64,
    needle: &[u8],
    ignore_case: bool,
    backwards: bool,
    cancel: &AtomicBool,
) -> io::Result<Option<u64>> {
    if needle.is_empty() || needle.len() > FIND_BLOCK {
        return Ok(None);
    }
    let n = needle.len() as u64;
    // SIMD search: memchr's memmem when case matters, aho-corasick's ASCII-case-insensitive
    // searcher otherwise (it has no reverse search, so backwards takes a block's last hit).
    let folded = if ignore_case {
        let ac = aho_corasick::AhoCorasick::builder()
            .ascii_case_insensitive(true)
            .build([needle])
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        Some(ac)
    } else {
        None
    };
    let first = |block: &[u8]| -> Option<usize> {
        match &folded {
            Some(ac) => ac.find(block).map(|m| m.start()),
            None => memchr::memmem::find(block, needle),
        }
    };
    let last_hit = |block: &[u8]| -> Option<usize> {
        match &folded {
            // Overlapping hits ("aa" in "aaa") so the very last start is found.
            Some(ac) => ac.find_overlapping_iter(block).last().map(|m| m.start()),
            None => memchr::memmem::rfind(block, needle),
        }
    };
    if !backwards {
        let mut at = from.min(size);
        while at + n <= size && !cancel.load(Ordering::Relaxed) {
            let block = read_at(r, at, FIND_BLOCK)?;
            if (block.len() as u64) < n {
                break;
            }
            let last = block.len() - needle.len();
            if let Some(i) = first(&block) {
                return Ok(Some(at + i as u64));
            }
            // The next block overlaps by needle-1 bytes, so a hit across the edge is still found.
            at += (last + 1) as u64;
        }
    } else {
        // Hits that start before `from`: they lie within bytes [.., from + n - 1).
        let mut end = (from + n - 1).min(size);
        while end >= n && !cancel.load(Ordering::Relaxed) {
            let start = end.saturating_sub(FIND_BLOCK as u64);
            let block = read_at(r, start, (end - start) as usize)?;
            if let Some(i) = last_hit(&block) {
                return Ok(Some(start + i as u64));
            }
            if start == 0 {
                break;
            }
            end = start + n - 1;
        }
    }
    Ok(None)
}

// ---------- Line index (text mode, files up to INDEX_LIMIT) ----------

/// Text files up to this size get an exact index of where every line starts, so the scroll
/// bar maps line numbers exactly. Larger files map the scroll bar to byte offsets.
pub const INDEX_LIMIT: u64 = 10 * 1024 * 1024;

/// Where every line starts, cut exactly as `lines_from` cuts them (long lines in pieces).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineIndex {
    pub starts: Vec<u64>,
}

impl LineIndex {
    /// Reads the whole file once (callers keep it to INDEX_LIMIT) and records each line start.
    pub fn build<R: Read + Seek>(r: &mut R, size: u64, floor: u64, enc: Enc) -> io::Result<LineIndex> {
        r.seek(SeekFrom::Start(0))?;
        let mut data = Vec::with_capacity(size as usize);
        r.take(size).read_to_end(&mut data)?;
        let mut starts = Vec::with_capacity(data.len() / 40 + 1);
        let mut pos = (floor as usize).min(data.len());
        while pos < data.len() {
            starts.push(pos as u64);
            match split_line(&data[pos..], true, enc) {
                Some((_, advance)) if advance > 0 => pos += advance,
                _ => break,
            }
        }
        Ok(LineIndex { starts })
    }

    pub fn count(&self) -> u64 {
        self.starts.len() as u64
    }

    /// Start of line `line` (clamped to the last line); `floor` for an empty file.
    pub fn offset_of(&self, line: u64, floor: u64) -> u64 {
        match self.starts.len() {
            0 => floor,
            n => self.starts[(line as usize).min(n - 1)],
        }
    }

    /// The line holding byte `offset`.
    pub fn line_of(&self, offset: u64) -> u64 {
        self.starts.partition_point(|&s| s <= offset).saturating_sub(1) as u64
    }
}

/// Indexes kept for open viewers, newest last; rebuilt when the file's size or time changes.
#[derive(Default, Clone)]
pub struct LineIndexes {
    inner: std::sync::Arc<std::sync::Mutex<Vec<(IndexKey, std::sync::Arc<LineIndex>)>>>,
}

#[derive(PartialEq, Eq, Clone, Debug)]
struct IndexKey {
    path: String,
    size: u64,
    modified: Option<std::time::SystemTime>,
    floor: u64,
    enc: Enc,
}

/// Most indexes kept at once (each costs 8 bytes per line).
const MAX_INDEXES: usize = 4;

impl LineIndexes {
    /// The index of `file` (opened from `path`), built on first use; None over INDEX_LIMIT.
    pub fn get(&self, path: &str, file: &mut File, size: u64, floor: u64, enc: Enc) -> io::Result<Option<std::sync::Arc<LineIndex>>> {
        if size.saturating_sub(floor) > INDEX_LIMIT {
            return Ok(None);
        }
        let modified = file.metadata().ok().and_then(|m| m.modified().ok());
        let key = IndexKey { path: path.to_string(), size, modified, floor, enc };
        {
            let list = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, idx)) = list.iter().find(|(k, _)| *k == key) {
                return Ok(Some(idx.clone()));
            }
        }
        let idx = std::sync::Arc::new(LineIndex::build(file, size, floor, enc)?);
        let mut list = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        list.retain(|(k, _)| k.path != key.path); // an older version of the same file
        if list.len() >= MAX_INDEXES {
            list.remove(0);
        }
        list.push((key, idx.clone()));
        Ok(Some(idx))
    }
}

/// Where a text window is anchored: a byte offset (snapped to the start of its line) or, for
/// indexed files, a line number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    Offset(u64),
    Line(u64),
}

/// A run of lines around an anchor: the Lister keeps one and slides it as it scrolls, so lines
/// already read never need reading again and chunk edges don't show.
#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub lines: Vec<Line>,
    /// Index in `lines` of the anchor line.
    pub anchor: usize,
    /// Line number of `lines[0]`, when the file is indexed.
    pub first_line: Option<u64>,
    /// Lines in the whole file, when the file is indexed.
    pub line_count: Option<u64>,
    /// `lines[0]` is the first line of the file.
    pub bof: bool,
    /// The last line of the file is in `lines`.
    pub eof: bool,
    /// Where the line after the last one starts.
    pub next: u64,
}

/// Most lines one window request returns.
pub const MAX_WINDOW: usize = 4000;

/// Up to `before` lines before the anchor line, the anchor line, and up to `after - 1` lines
/// after it (`after` 0: only the lines before it). An offset anchor is snapped to the start of
/// the line holding it (a newline, or a piece boundary that is a character boundary).
#[allow(clippy::too_many_arguments)]
pub fn window<R: Read + Seek>(
    r: &mut R,
    size: u64,
    floor: u64,
    enc: Enc,
    anchor: Anchor,
    before: usize,
    after: usize,
    index: Option<&LineIndex>,
    mark: Option<(u64, u64)>,
) -> io::Result<Window> {
    let (before, after) = (before.min(MAX_WINDOW), after.min(MAX_WINDOW));
    let (anchor_at, start, first_line) = match index {
        Some(idx) => {
            let line = match anchor {
                Anchor::Line(l) => l.min(idx.count().saturating_sub(1)),
                Anchor::Offset(o) => idx.line_of(o.max(floor)),
            };
            let first = line.saturating_sub(before as u64);
            (idx.offset_of(line, floor), idx.offset_of(first, floor), Some(first))
        }
        None => {
            let at = match anchor {
                Anchor::Offset(o) => line_start_at(r, size, o, floor, enc)?,
                Anchor::Line(_) => floor,
            };
            (at, back_lines(r, size, at, before, floor, enc)?, None)
        }
    };
    // `before` lines up to the anchor (fewer near the start), then the rest.
    let page = lines_from(r, size, start, before + after, enc, mark)?;
    let anchor = page.lines.iter().position(|l| l.start >= anchor_at).unwrap_or(page.lines.len());
    let mut lines = page.lines;
    let (mut next, mut eof) = (page.next, page.eof);
    if after == 0 {
        lines.truncate(anchor);
        next = anchor_at;
        eof = anchor_at >= size;
    } else if lines.len() > anchor + after {
        next = lines[anchor + after].start;
        lines.truncate(anchor + after);
        eof = false;
    }
    Ok(Window {
        bof: start <= floor,
        first_line,
        line_count: index.map(LineIndex::count),
        lines,
        anchor,
        eof,
        next,
    })
}

// ---------- Binary and hex rows ----------

/// Rows of `width` bytes in a file of `size` bytes: the last row may be partial.
pub fn total_rows(size: u64, width: u64) -> u64 {
    size.div_ceil(width.max(1))
}

/// The top row that shows the last row at the bottom of `visible` rows.
pub fn max_top_row(size: u64, width: u64, visible: u64) -> u64 {
    total_rows(size, width).saturating_sub(visible.max(1))
}

/// The top row for a scroll-bar position (0.0 = start, 1.0 = end).
pub fn row_for_fraction(frac: f64, size: u64, width: u64, visible: u64) -> u64 {
    let max = max_top_row(size, width, visible);
    ((frac.clamp(0.0, 1.0) * max as f64).round() as u64).min(max)
}

/// The scroll-bar position of a top row.
pub fn fraction_for_row(row: u64, size: u64, width: u64, visible: u64) -> f64 {
    match max_top_row(size, width, visible) {
        0 => 0.0,
        max => row.min(max) as f64 / max as f64,
    }
}

/// `count` rows starting at row `row` (fewer at the end of the file).
pub fn read_rows<R: Read + Seek>(r: &mut R, size: u64, row: u64, count: u64, width: u64) -> io::Result<Vec<u8>> {
    let start = row.saturating_mul(width).min(size);
    let len = count.saturating_mul(width).min(size - start).min(MAX_READ as u64);
    read_at(r, start, len as usize)
}

// ---------- Commands (each opens the file, reads what it needs, closes it) ----------

/// Opens `path` for reading; an error for a folder. Returns the file and its size.
pub fn open(path: &str) -> Result<(File, u64), String> {
    let file = File::open(path).map_err(|e| format!("{path}: {e}"))?;
    let meta = file.metadata().map_err(|e| format!("{path}: {e}"))?;
    if meta.is_dir() {
        return Err(format!("{path} is a folder"));
    }
    Ok((file, meta.len()))
}

// ---------- Image mode ----------
//
// An image is never sent through a command: the page would wait for the whole file as one
// message. `view_image_url` checks the file (signature, size limit) and gives back a URL of the
// app's own `dpimg` scheme; the webview then loads it like any picture, and `serve_image`
// reads the file on a worker thread (`image_reply`). Only files granted this way can be served.

/// The URI scheme the viewer's pictures are served on (registered in lib.rs).
pub const IMAGE_SCHEME: &str = "dpimg";
/// Grants kept at once; the oldest is dropped first (a viewer asks again when it reloads).
pub const MAX_GRANTS: usize = 64;

/// The files `view_image_url` allowed the `dpimg` scheme to serve, by token.
#[derive(Default)]
pub struct ImageGrants {
    inner: std::sync::Mutex<Grants>,
}

#[derive(Default)]
struct Grants {
    next: u64,
    /// (token, path, mime), oldest first.
    list: std::collections::VecDeque<(String, String, &'static str)>,
}

impl ImageGrants {
    /// Allows `path` to be served as `mime`; returns its token (the URL's path).
    pub fn grant(&self, path: &str, mime: &'static str) -> String {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.next += 1;
        // The counter keeps tokens unique; the clock bits keep them unguessable across runs.
        let salt = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let token = format!("{:x}{:08x}", g.next, salt);
        if g.list.len() >= MAX_GRANTS {
            g.list.pop_front();
        }
        g.list.push_back((token.clone(), path.to_string(), mime));
        token
    }

    /// Allows the pictures and style sheets of `folder` (and below) to be served, for the web page
    /// that lies there; returns the token that comes before their path.
    pub fn grant_folder(&self, folder: &str) -> String {
        self.grant(folder, FOLDER)
    }

    /// The path and MIME type granted for `token`.
    pub fn lookup(&self, token: &str) -> Option<(String, &'static str)> {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.list.iter().find(|(t, _, _)| t == token).map(|(_, p, m)| (p.clone(), *m))
    }
}

/// The "MIME type" of a grant for a folder.
const FOLDER: &str = "folder";

/// The file `rel` (an URL path) of a granted folder, with its MIME type: only pictures and style
/// sheets, and nothing outside the folder.
fn page_part(folder: &str, rel: &str) -> Option<(String, &'static str)> {
    let rel = percent_decode(rel)?;
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.iter().any(|p| p.is_empty() || matches!(*p, "." | "..") || p.contains(['\\', ':', '\0'])) {
        return None;
    }
    let mime = image_mime_by_name(&rel).or_else(|| rel.to_ascii_lowercase().ends_with(".css").then_some("text/css"))?;
    let path = parts.iter().fold(std::path::PathBuf::from(folder), |p, part| p.join(part));
    Some((path.to_string_lossy().into_owned(), mime))
}

fn percent_decode(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let hex = [bytes.next()?, bytes.next()?];
            out.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).ok()
}

/// The URL the webview loads a granted image from (on Windows, WebView2 reaches custom
/// schemes as `http://<scheme>.localhost/`).
pub fn image_url(token: &str) -> String {
    if cfg!(windows) {
        format!("http://{IMAGE_SCHEME}.localhost/{token}")
    } else {
        format!("{IMAGE_SCHEME}://localhost/{token}")
    }
}

/// The answer to a `dpimg` request, turned into an HTTP response by the app.
#[derive(Debug)]
pub struct ImageReply {
    pub status: u16,
    pub mime: &'static str,
    pub body: Vec<u8>,
}

/// Answers a `dpimg` request: the granted file with its MIME type, 404 for an unknown token,
/// 413 over the size limit. Blocking (it reads the file): run it on a worker thread.
pub fn image_reply(grants: &ImageGrants, uri_path: &str) -> ImageReply {
    let respond = |status: u16, mime: &'static str, body: Vec<u8>| ImageReply { status, mime, body };
    let (token, rest) = uri_path.trim_start_matches('/').split_once('/').unwrap_or((uri_path.trim_start_matches('/'), ""));
    let granted = match grants.lookup(token) {
        Some((folder, FOLDER)) => page_part(&folder, rest),
        found => found.filter(|_| rest.is_empty()),
    };
    let Some((path, mime)) = granted else {
        return respond(404, "text/plain", b"Not found".to_vec());
    };
    let read = || -> Result<Vec<u8>, (u16, String)> {
        let (mut file, size) = open(&path).map_err(|e| (404, e))?;
        if size > MAX_IMAGE {
            return Err((413, "Too large".into()));
        }
        let mut bytes = Vec::with_capacity(size as usize);
        file.read_to_end(&mut bytes).map_err(|e| (500, e.to_string()))?;
        Ok(bytes)
    };
    match read() {
        Ok(bytes) => respond(200, mime, bytes),
        Err((status, text)) => respond(status, "text/plain", text.into_bytes()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const U8: Enc = Enc::Utf8;

    fn texts(l: &Lines) -> Vec<&str> {
        l.lines.iter().map(|x| x.text.as_str()).collect()
    }

    #[test]
    fn tells_text_binary_and_images_apart() {
        assert_eq!(sniff(b"hello\r\nworld", "a.txt", 12).kind, "text");
        assert_eq!(sniff(b"\xEF\xBB\xBFhi", "a.txt", 5).text_start, 3);
        assert_eq!(sniff(b"\xFF\xFEh\0i\0", "a.txt", 6).encoding, Enc::Utf16le);
        assert_eq!(sniff(b"MZ\x90\x00\x03", "a.exe", 5).kind, "binary");
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n....", "x.png", 12).mime, Some("image/png"));
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0], "x.jpg", 4).mime, Some("image/jpeg"));
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 ", "x.webp", 16).mime, Some("image/webp"));
        assert_eq!(sniff(b"<?xml?><svg xmlns='x'>", "x.svg", 22).mime, Some("image/svg+xml"));
        assert_eq!(sniff(b"<svg>", "x.txt", 5).kind, "text"); // SVG only by name
    }

    #[test]
    fn forced_charsets() {
        let bytes = "é".as_bytes();
        assert_eq!(decode(bytes, Enc::Utf8), "é");
        assert_eq!(decode(bytes, Enc::Ansi), "Ã©");
        assert_eq!(decode(&[0x82], Enc::Dos), "é");
        assert_eq!(decode(&[b'a', 0xE9], Enc::Utf8only), "a\u{FFFD}");
        assert_eq!(Enc::Dos.encode("é"), [0x82]);
        assert!(Enc::Ansi.encode("漢").is_empty());
        let long = vec![0x82u8; MAX_LINE + 10];
        let l = lines_from(&mut Cursor::new(&long), long.len() as u64, 0, 9, Enc::Dos, None).unwrap();
        assert_eq!(l.lines.iter().map(|l| l.start).collect::<Vec<_>>(), [0, MAX_LINE as u64]);
        let two = b"a\r\nb\n";
        assert_eq!(back_lines(&mut Cursor::new(two), 5, 5, 1, 0, Enc::Dos).unwrap(), 3);
    }

    #[test]
    fn a_web_page_gets_only_pictures_and_styles_from_its_folder() {
        let dir = std::env::temp_dir().join(format!("catamaran-page-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("page").join("my pics")).unwrap();
        std::fs::write(dir.join("page").join("my pics").join("a.png"), b"png").unwrap();
        std::fs::write(dir.join("page").join("s.css"), b"p{}").unwrap();
        std::fs::write(dir.join("page").join("x.js"), b"evil()").unwrap();
        std::fs::write(dir.join("secret.png"), b"no").unwrap();
        let grants = ImageGrants::default();
        let t = grants.grant_folder(&dir.join("page").to_string_lossy());
        let ask = |rel: &str| image_reply(&grants, &format!("/{t}/{rel}"));
        assert_eq!((ask("my%20pics/a.png").status, ask("my%20pics/a.png").mime), (200, "image/png"));
        assert_eq!(ask("s.css").mime, "text/css");
        for bad in ["x.js", "../secret.png", "%2e%2e/secret.png", "my%20pics/..%2F..%2F..%2Fsecret.png", "..%5Csecret.png", "", "C:/secret.png", "%zz.png"] {
            assert_eq!(ask(bad).status, 404, "{bad}");
        }
        assert_eq!(image_reply(&grants, &format!("/{t}")).status, 404);
        let one = grants.grant(&dir.join("secret.png").to_string_lossy(), "image/png");
        assert_eq!(image_reply(&grants, &format!("/{one}")).status, 200);
        assert_eq!(image_reply(&grants, &format!("/{one}/x.png")).status, 404);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn image_extensions_any_case() {
        for (name, mime) in [
            ("a.png", "image/png"),
            ("A.PNG", "image/png"),
            ("photo.jpg", "image/jpeg"),
            ("photo.JPEG", "image/jpeg"),
            ("anim.gif", "image/gif"),
            ("x.webp", "image/webp"),
            ("x.Bmp", "image/bmp"),
            ("logo.svg", "image/svg+xml"),
            ("favicon.ico", "image/x-icon"),
        ] {
            assert_eq!(image_mime_by_name(name), Some(mime), "{name}");
        }
        for name in ["a.txt", "png", "a.png.txt", "noext", ".png.bak", "a.tif"] {
            assert_eq!(image_mime_by_name(name), None, "{name}");
        }
    }

    #[test]
    fn every_image_format_opens_in_image_mode() {
        let cases: [(&[u8], &str, &str); 9] = [
            (b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR", "a.png", "image/png"),
            (&[0xFF, 0xD8, 0xFF, 0xDB, 0, 0x43], "a.jpg", "image/jpeg"),
            (&[0xFF, 0xD8, 0xFF, 0xE1, 0, 0x10], "a.jpeg", "image/jpeg"),
            (b"GIF89a\x01\0\x01\0", "a.gif", "image/gif"),
            (b"GIF87a\x01\0\x01\0", "old.gif", "image/gif"),
            (b"RIFF\x24\0\0\0WEBPVP8L", "a.webp", "image/webp"),
            (b"BM\x3a\0\0\0\0\0\0\0\x36\0", "a.bmp", "image/bmp"),
            (b"<?xml version='1.0'?>\n<!-- c -->\n<SVG xmlns='http://www.w3.org/2000/svg'>", "a.svg", "image/svg+xml"),
            (&[0, 0, 1, 0, 1, 0, 16, 16], "a.ico", "image/x-icon"),
        ];
        for (head, name, mime) in cases {
            let v = sniff(head, name, 1_000_000);
            assert_eq!((v.kind, v.mime), ("image", Some(mime)), "{name}");
            assert_eq!(v.text_start, 0, "{name}");
        }
    }

    #[test]
    fn signature_wins_over_the_name() {
        // A PNG / JPEG / GIF / WebP under another name is still a picture (bytes prove it).
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n", "download.dat", 8).mime, Some("image/png"));
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0], "photo.png", 4).mime, Some("image/jpeg"));
        // Weak signatures need the name: "BM..." text isn't a bitmap.
        assert_eq!(sniff(b"BMW is a car", "cars.txt", 12).kind, "text");
        assert_eq!(sniff(&[0, 0, 1, 0, 9], "x.bin", 5).kind, "binary");
    }

    #[test]
    fn misnamed_or_damaged_images_open_as_binary_never_text() {
        // Named as a picture, bytes aren't one: hex mode, so no text decoding of image data.
        for name in ["broken.png", "broken.JPG", "x.gif", "x.webp", "x.bmp", "x.ico"] {
            let v = sniff(b"this is not a picture", name, 21);
            assert_eq!((v.kind, v.mime), ("binary", None), "{name}");
        }
        // An SVG without an <svg tag in its first bytes is text (it is XML).
        assert_eq!(sniff(b"<?xml version='1.0'?><note/>", "x.svg", 28).kind, "text");
        // An empty file named .png is just empty.
        assert_eq!(sniff(b"", "empty.png", 0).kind, "text");
    }

    /// Counts bytes read, to prove routing never reads a whole file.
    struct Counting<R> {
        inner: R,
        read: usize,
    }
    impl<R: Read> Read for Counting<R> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = self.inner.read(buf)?;
            self.read += n;
            Ok(n)
        }
    }
    impl<R: Seek> Seek for Counting<R> {
        fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
            self.inner.seek(pos)
        }
    }

    #[test]
    fn routing_reads_only_the_head() {
        let mut big = b"\x89PNG\r\n\x1a\n".to_vec();
        big.resize(5 * 1024 * 1024, 0xAB);
        let mut r = Counting { inner: Cursor::new(big), read: 0 };
        let v = route(&mut r, "huge.png", 5 * 1024 * 1024).unwrap();
        assert_eq!(v.kind, "image");
        assert!(r.read <= SNIFF, "read {} bytes", r.read);

        // A small file: only its own bytes, no padding reads.
        let mut r = Counting { inner: Cursor::new(b"GIF89a".to_vec()), read: 0 };
        assert_eq!(route(&mut r, "a.gif", 6).unwrap().mime, Some("image/gif"));
        assert_eq!(r.read, 6);
    }

    #[test]
    fn grants_serve_only_granted_files_and_stay_bounded() {
        let grants = ImageGrants::default();
        let a = grants.grant("C:\\a.png", "image/png");
        let b = grants.grant("C:\\b.jpg", "image/jpeg");
        assert_ne!(a, b);
        assert_eq!(grants.lookup(&a), Some(("C:\\a.png".to_string(), "image/png")));
        assert_eq!(grants.lookup(&b).map(|g| g.1), Some("image/jpeg"));
        assert_eq!(grants.lookup("nope"), None);
        assert_eq!(image_reply(&grants, "/not-granted").status, 404);
        // The oldest grant goes once the list is full.
        for i in 0..MAX_GRANTS {
            grants.grant(&format!("C:\\{i}.png"), "image/png");
        }
        assert_eq!(grants.lookup(&a), None);
        assert!(image_url(&b).ends_with(&format!("/{b}")));
        assert!(image_url(&b).contains(IMAGE_SCHEME));
    }

    #[test]
    fn decodes_utf8_else_windows_charset() {
        assert_eq!(decode("héllo €".as_bytes(), U8), "héllo €");
        assert_eq!(decode(&[b'c', 0xE9, 0x80], U8), "cé€"); // not UTF-8: Windows-1252
        assert_eq!(decode(b"a\x01b\tc", U8), "a·b\tc");
        assert_eq!(decode(b"h\0i\0", Enc::Utf16le), "hi");
    }

    #[test]
    fn lines_forward_and_back_agree() {
        let text = b"one\r\ntwo\n\nfour\nfive";
        let size = text.len() as u64;
        let mut r = Cursor::new(&text[..]);
        let all = lines_from(&mut r, size, 0, 10, U8, None).unwrap();
        assert_eq!(texts(&all), ["one", "two", "", "four", "five"]);
        assert!(all.eof);
        let starts: Vec<u64> = all.lines.iter().map(|l| l.start).collect();
        assert_eq!(starts, [0, 5, 9, 10, 15]);
        for w in starts.windows(2) {
            assert_eq!(prev_line_start(&mut r, size, w[1], 0, U8).unwrap(), w[0]);
        }
        assert_eq!(back_lines(&mut r, size, size, 2, 0, U8).unwrap(), 10); // End: the last two lines
        assert_eq!(line_start_at(&mut r, size, 12, 0, U8).unwrap(), 10); // inside "four"
    }

    #[test]
    fn utf16_lines_both_ways() {
        let mut data = vec![0xFF, 0xFE];
        data.extend(Enc::Utf16le.encode("ab\r\ncd\nef"));
        let size = data.len() as u64;
        let mut r = Cursor::new(data);
        let all = lines_from(&mut r, size, 2, 10, Enc::Utf16le, None).unwrap();
        assert_eq!(texts(&all), ["ab", "cd", "ef"]);
        for w in all.lines.windows(2) {
            assert_eq!(prev_line_start(&mut r, size, w[1].start, 2, Enc::Utf16le).unwrap(), w[0].start);
        }
        let hit = find(&mut r, size, 0, &Enc::Utf16le.encode("CD"), true, false).unwrap();
        assert_eq!(hit, Some(all.lines[1].start));
    }

    #[test]
    fn long_lines_come_in_pieces_both_ways() {
        let mut text = b"a\n".to_vec();
        text.extend(vec![b'x'; MAX_LINE * 2 + 10]);
        text.extend(b"\nz");
        let size = text.len() as u64;
        let mut r = Cursor::new(text);
        let all = lines_from(&mut r, size, 0, 10, U8, None).unwrap();
        let lens: Vec<usize> = all.lines.iter().map(|l| l.text.len()).collect();
        assert_eq!(lens, [1, MAX_LINE, MAX_LINE, 10, 1]);
        for w in all.lines.windows(2) {
            assert_eq!(prev_line_start(&mut r, size, w[1].start, 0, U8).unwrap(), w[0].start);
        }
    }

    #[test]
    fn long_line_pieces_never_cut_a_character() {
        // Two-, three- and four-byte characters, each placed to straddle the MAX_LINE edge.
        for (ch, lead) in [("é", MAX_LINE - 1), ("€", MAX_LINE - 2), ("€", MAX_LINE - 1), ("😀", MAX_LINE - 3), ("😀", MAX_LINE - 1)] {
            let mut text = "x".repeat(lead);
            text.push_str(ch);
            text.push_str(&"y".repeat(MAX_LINE + 50));
            let size = text.len() as u64;
            let mut r = Cursor::new(text.as_bytes());
            let all = lines_from(&mut r, size, 0, 10, U8, None).unwrap();
            let joined: String = all.lines.iter().map(|l| l.text.as_str()).collect();
            assert_eq!(joined, text, "{ch} at {lead}: pieces put back together");
            assert!(all.lines.iter().all(|l| !l.text.contains('\u{FFFD}') && l.text.len() <= MAX_LINE));
            assert!(all.lines[0].text.len() <= MAX_LINE && all.lines[0].text.ends_with(['x', 'é', '€', '😀']));
            for w in all.lines.windows(2) {
                assert_eq!(prev_line_start(&mut r, size, w[1].start, 0, U8).unwrap(), w[0].start);
            }
        }
    }

    #[test]
    fn utf16_pieces_keep_surrogate_pairs_whole() {
        let mut text = "a".repeat(MAX_LINE / 2 - 1);
        text.push('😀'); // its first half is the last unit of a MAX_LINE piece
        text.push_str(&"b".repeat(MAX_LINE));
        let mut data = vec![0xFF, 0xFE];
        data.extend(Enc::Utf16le.encode(&text));
        let size = data.len() as u64;
        let mut r = Cursor::new(data);
        let all = lines_from(&mut r, size, 2, 10, Enc::Utf16le, None).unwrap();
        assert_eq!(all.lines.iter().map(|l| l.text.as_str()).collect::<String>(), text);
        assert!(all.lines.iter().all(|l| !l.text.contains('\u{FFFD}')));
        assert_eq!(all.lines[0].text.encode_utf16().count(), MAX_LINE / 2 - 1);
    }

    #[test]
    fn piece_length_rules() {
        let mut s = vec![b'a'; MAX_LINE + 4];
        assert_eq!(piece_len(&s, U8), MAX_LINE);
        s[MAX_LINE - 1] = 0xC3; // é = C3 A9 across the edge
        s[MAX_LINE] = 0xA9;
        assert_eq!(piece_len(&s, U8), MAX_LINE - 1);
        let junk = vec![0x80; MAX_LINE + 4]; // not UTF-8 at all: cut where it falls
        assert_eq!(piece_len(&junk, U8), MAX_LINE);
    }

    #[test]
    fn line_index_matches_reading_forward() {
        let text = "one\r\ntwo\n\nfour\n".to_string() + &"z".repeat(MAX_LINE * 2 + 3) + "\nlast";
        let size = text.len() as u64;
        let mut r = Cursor::new(text.as_bytes());
        let idx = LineIndex::build(&mut r, size, 0, U8).unwrap();
        let all = lines_from(&mut r, size, 0, 100, U8, None).unwrap();
        assert_eq!(idx.starts, all.lines.iter().map(|l| l.start).collect::<Vec<_>>());
        assert_eq!(idx.count(), 8);
        assert_eq!(idx.line_of(0), 0);
        assert_eq!(idx.line_of(6), 1); // inside "two"
        assert_eq!(idx.line_of(size - 1), 7);
        assert_eq!(idx.offset_of(99, 0), idx.starts[7]); // clamped
        assert_eq!(LineIndex::build(&mut Cursor::new(b""), 0, 0, U8).unwrap().count(), 0);
    }

    #[test]
    fn windows_around_an_anchor() {
        let text: String = (0..100).map(|n| format!("line {n}\n")).collect();
        let size = text.len() as u64;
        let mut r = Cursor::new(text.as_bytes());
        let idx = LineIndex::build(&mut r, size, 0, U8).unwrap();
        for index in [None, Some(&idx)] {
            let w = window(&mut r, size, 0, U8, Anchor::Offset(idx.starts[50] + 3), 5, 10, index, None).unwrap();
            assert_eq!(w.lines[w.anchor].text, "line 50");
            assert_eq!(w.lines.first().unwrap().text, "line 45");
            assert_eq!(w.lines.last().unwrap().text, "line 59");
            assert_eq!(w.next, idx.starts[60]);
            assert!(!w.bof && !w.eof);
            let up = window(&mut r, size, 0, U8, Anchor::Offset(idx.starts[3]), 10, 0, index, None).unwrap();
            assert_eq!(up.lines.len(), 3);
            assert!(up.bof);
            let end = window(&mut r, size, 0, U8, Anchor::Offset(size), 2, 5, index, None).unwrap();
            assert_eq!(end.lines[end.anchor].text, "line 99");
            assert!(end.eof);
            assert_eq!(end.next, size);
        }
        let w = window(&mut r, size, 0, U8, Anchor::Line(70), 0, 1, Some(&idx), None).unwrap();
        assert_eq!((w.lines[0].text.as_str(), w.first_line, w.line_count), ("line 70", Some(70), Some(100)));
    }

    #[test]
    fn row_math_is_exact() {
        assert_eq!(total_rows(0, 16), 0);
        assert_eq!(total_rows(16, 16), 1);
        assert_eq!(total_rows(17, 16), 2);
        assert_eq!(max_top_row(17, 16, 40), 0);
        assert_eq!(row_for_fraction(1.0, 1000, 16, 10), max_top_row(1000, 16, 10));
        assert_eq!(fraction_for_row(0, 10, 16, 10), 0.0);
    }

    #[test]
    fn marks_a_hit_in_utf16_positions() {
        let text = "ab€cd\nx".as_bytes();
        let mut r = Cursor::new(text);
        // "cd" starts at byte 5 (a, b, then € is 3 bytes); in the string it's at 3.
        let l = lines_from(&mut r, text.len() as u64, 0, 1, U8, Some((5, 2))).unwrap();
        assert_eq!(l.lines[0].mark, Some((3, 5)));
    }

    #[test]
    fn finds_forward_backward_and_across_blocks() {
        let mut data = vec![b'.'; FIND_BLOCK * 2 + 100];
        let edge = FIND_BLOCK - 2; // a hit across the first block edge
        data[edge..edge + 6].copy_from_slice(b"Needle");
        data[10..16].copy_from_slice(b"needle");
        let size = data.len() as u64;
        let mut r = Cursor::new(data);
        assert_eq!(find(&mut r, size, 0, b"needle", false, false).unwrap(), Some(10));
        assert_eq!(find(&mut r, size, 11, b"needle", false, false).unwrap(), None);
        assert_eq!(find(&mut r, size, 11, b"needle", true, false).unwrap(), Some(edge as u64));
        assert_eq!(find(&mut r, size, edge as u64, b"NEEDLE", true, true).unwrap(), Some(10));
        assert_eq!(find(&mut r, size, size, b"needle", true, true).unwrap(), Some(edge as u64));
        assert_eq!(find(&mut r, size, 10, b"needle", true, true).unwrap(), None);
        let stop = AtomicBool::new(true);
        assert_eq!(find_until(&mut r, size, 0, b"needle", false, false, &stop).unwrap(), None, "cancelled");
    }
}
