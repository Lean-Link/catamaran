//! Integration tests for the F3 viewer's chunked reader (src/viewer.rs) on real files.
//!
//! Each test wraps the file in a reader that counts every byte read, so "doesn't load the whole
//! file" is checked, not assumed.

use catamaran_lib::viewer::{self, Enc};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::time::Instant;

/// Counts the bytes read through it.
struct Counting<R> {
    inner: R,
    read: u64,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read += n as u64;
        Ok(n)
    }
}

impl<R: Seek> Seek for Counting<R> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

fn temp_file(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("catamaran-viewer-{tag}-{}", std::process::id()))
}

/// Every line is exactly 32 bytes, so the content at any offset is known without reading it.
const LINE: usize = 32;
fn line(n: usize) -> String {
    format!("line {n:010} abcdefghijklmno\n")
}
fn expected_byte(offset: usize) -> u8 {
    line(offset / LINE).as_bytes()[offset % LINE]
}

#[test]
fn first_page_and_mid_file_hex_slice_from_a_multi_megabyte_file() {
    assert_eq!(line(0).len(), LINE);
    let path = temp_file("8mb");
    let lines = 8 * 1024 * 1024 / LINE; // 8 MB
    {
        let mut out = io::BufWriter::new(File::create(&path).unwrap());
        for n in 0..lines {
            out.write_all(line(n).as_bytes()).unwrap();
        }
    }
    let size = std::fs::metadata(&path).unwrap().len();
    assert_eq!(size, (lines * LINE) as u64);

    // The first page: what F3 shows straight away.
    let mut r = Counting { inner: File::open(&path).unwrap(), read: 0 };
    let page = viewer::lines_from(&mut r, size, 0, 60, Enc::Utf8, None).unwrap();
    assert_eq!(page.lines.len(), 60);
    assert_eq!(page.lines[0].text, "line 0000000000 abcdefghijklmno");
    assert_eq!(page.lines[59].text, "line 0000000059 abcdefghijklmno");
    assert_eq!(page.lines[59].start, 59 * LINE as u64);
    assert_eq!(page.next, 60 * LINE as u64);
    assert!(!page.eof);
    assert!(r.read <= viewer::BLOCK as u64, "first page read {} bytes", r.read);

    // A hex slice from the middle (odd offset, across line boundaries).
    let mid = size as usize / 2 + 13;
    r.read = 0;
    let slice = viewer::read_at(&mut r, mid as u64, 256).unwrap();
    let want: Vec<u8> = (mid..mid + 256).map(expected_byte).collect();
    assert_eq!(slice, want);
    assert_eq!(r.read, 256, "the hex slice read only its own bytes");

    // Scrolling: the page that ends at the end of the file, and back one page from the middle.
    r.read = 0;
    let last_page = viewer::back_lines(&mut r, size, size, 40, 0, Enc::Utf8).unwrap();
    assert_eq!(last_page, size - 40 * LINE as u64);
    let up = viewer::back_lines(&mut r, size, (lines / 2 * LINE) as u64, 25, 0, Enc::Utf8).unwrap();
    assert_eq!(up, ((lines / 2 - 25) * LINE) as u64);
    assert!(r.read < 2 * 66 * viewer::BLOCK as u64, "scrolling read {} bytes", r.read);

    // A scroll-bar position lands on the start of its line.
    let at = viewer::line_start_at(&mut r, size, mid as u64, 0, Enc::Utf8).unwrap();
    assert_eq!(at, (mid / LINE * LINE) as u64);

    // Search streams to the hit and no further than the block holding it.
    let target = lines * 3 / 4;
    let needle = format!("line {target:010}");
    r.read = 0;
    let hit = viewer::find(&mut r, size, 0, needle.as_bytes(), false, false).unwrap();
    assert_eq!(hit, Some((target * LINE) as u64));
    assert!(r.read <= (target * LINE) as u64 + viewer::FIND_BLOCK as u64);
    let back = viewer::find(&mut r, size, size, b"LINE 0000000007 ", true, true).unwrap();
    assert_eq!(back, Some(7 * LINE as u64));

    std::fs::remove_file(&path).unwrap();
}

#[test]
fn opening_a_500_mb_file_takes_milliseconds() {
    // A 500 MB file (set_len, so the test doesn't spend time writing it) with text at the end.
    let path = temp_file("500mb");
    let size: u64 = 500 * 1024 * 1024;
    {
        let mut f = File::create(&path).unwrap();
        f.write_all(b"head line\nsecond line\n").unwrap();
        f.set_len(size - 9).unwrap();
        f.seek(SeekFrom::End(0)).unwrap();
        f.write_all(b"\nthe end\n").unwrap();
    }
    assert_eq!(std::fs::metadata(&path).unwrap().len(), size);

    let started = Instant::now();
    let mut r = Counting { inner: File::open(&path).unwrap(), read: 0 };
    let head = viewer::read_at(&mut r, 0, viewer::SNIFF).unwrap();
    let info = viewer::sniff(&head, "big.log", size);
    let page = viewer::lines_from(&mut r, size, info.text_start, 50, info.encoding, None).unwrap();
    let end = viewer::back_lines(&mut r, size, size, 1, info.text_start, info.encoding).unwrap();
    let tail = viewer::lines_from(&mut r, size, end, 5, info.encoding, None).unwrap();
    let elapsed = started.elapsed();

    assert_eq!(info.kind, "binary"); // the zero-filled middle shows up in the first 8 KB
    assert_eq!(page.lines[0].text, "head line");
    assert_eq!(page.lines[1].text, "second line");
    assert_eq!(tail.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["the end"]);
    assert!(r.read < 2 * 1024 * 1024, "opening read {} bytes of 500 MB", r.read);
    assert!(elapsed.as_millis() < 1000, "opening took {elapsed:?}");

    drop(r);
    std::fs::remove_file(&path).unwrap();
}

// ---------- Scrolling through multi-chunk text: no skipped, doubled or broken lines ----------

/// A small deterministic random generator (xorshift), so every run builds the same file.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Text of about `target` bytes: short and empty lines, lines just around the piece length
/// (MAX_LINE), lines longer than a read block (BLOCK), all mixing 1- to 4-byte characters so
/// multi-byte characters land on piece and block edges. Only `\n` ends a line.
fn mixed_text(target: usize, seed: u64) -> String {
    let mut rng = Rng(seed);
    let chars = ["a", "b", " ", "é", "ß", "€", "中", "😀", "x"];
    let mut out = String::with_capacity(target + 100_000);
    while out.len() < target {
        let len = match rng.below(10) {
            0 => 0,
            1..=5 => rng.below(90) as usize,
            6 | 7 => viewer::MAX_LINE - 6 + rng.below(12) as usize,
            8 => 2 * viewer::MAX_LINE + rng.below(9000) as usize,
            _ => viewer::BLOCK + rng.below(20_000) as usize,
        };
        let start = out.len();
        while out.len() - start < len {
            out.push_str(chars[rng.below(chars.len() as u64) as usize]);
        }
        out.push('\n');
    }
    if rng.below(2) == 0 {
        out.push_str("no newline at the end €");
    }
    out
}

/// Puts the file back together from its lines (each line's text, plus the `\n` that ended it)
/// and checks the lines tile the file: increasing starts, no gap, no overlap, no broken character.
fn assert_tiles(data: &[u8], text: &str, starts: &[u64], texts: &[String]) {
    assert_eq!(starts.len(), texts.len());
    assert!(starts.windows(2).all(|w| w[0] < w[1]), "line starts must increase");
    let mut rebuilt = String::with_capacity(text.len());
    for (i, t) in texts.iter().enumerate() {
        assert!(!t.contains('\u{FFFD}'), "line {i} (at {}) has a broken character", starts[i]);
        assert!(t.len() <= viewer::MAX_LINE);
        rebuilt.push_str(t);
        let end = starts.get(i + 1).map_or(data.len(), |&s| s as usize);
        if data[end - 1] == b'\n' {
            rebuilt.push('\n');
        }
    }
    assert!(rebuilt == text, "lines put back together differ from the file");
}

#[test]
fn scrolling_down_and_up_through_a_multi_chunk_file_skips_and_repeats_nothing() {
    let text = mixed_text(3 * 1024 * 1024, 0x5eed);
    let data = text.as_bytes();
    let size = data.len() as u64;
    let mut r = io::Cursor::new(data);
    let index = viewer::LineIndex::build(&mut r, size, 0, Enc::Utf8).unwrap();

    // Down: windows of 300 lines, each continuing where the last one ended (`next`), as the
    // Lister slides its window. Both without and with the index.
    for idx in [None, Some(&index)] {
        let mut starts = Vec::new();
        let mut texts = Vec::new();
        let mut at = 0;
        loop {
            let w = viewer::window(&mut r, size, 0, Enc::Utf8, viewer::Anchor::Offset(at), 0, 300, idx, None).unwrap();
            assert_eq!(w.anchor, 0);
            for l in &w.lines[w.anchor..] {
                starts.push(l.start);
                texts.push(l.text.clone());
            }
            if w.eof {
                assert_eq!(w.next, size);
                break;
            }
            assert!(w.next > at, "no progress at {at}");
            at = w.next;
        }
        assert_eq!(starts, index.starts, "sliding down agrees with the index");
        assert_tiles(data, &text, &starts, &texts);
    }

    // Up: from the end, windows of 250 lines before the first line held so far.
    let mut starts = Vec::new();
    let mut at = size;
    loop {
        let w = viewer::window(&mut r, size, 0, Enc::Utf8, viewer::Anchor::Offset(at), 250, 0, None, None).unwrap();
        assert_eq!(w.anchor, w.lines.len());
        for l in w.lines.iter().rev() {
            starts.push(l.start);
        }
        if w.bof {
            break;
        }
        at = w.lines[0].start;
    }
    // At the very end, Offset(size) is the last line, which the "before" lines leave out.
    starts.reverse();
    starts.push(*index.starts.last().unwrap());
    assert_eq!(starts, index.starts, "sliding up agrees with the index");

    // Line by line back (Up arrow) over a stretch with long lines and block edges.
    let from = index.starts.len() / 2;
    let mut at = index.starts[from];
    for i in (from.saturating_sub(400)..from).rev() {
        at = viewer::prev_line_start(&mut r, size, at, 0, Enc::Utf8).unwrap();
        assert_eq!(at, index.starts[i]);
    }
}

#[test]
fn every_seek_lands_on_a_clean_line_start() {
    // As in a file over the index limit: the scroll bar gives a byte offset, the window snaps it.
    let text = mixed_text(2 * 1024 * 1024, 77);
    let data = text.as_bytes();
    let size = data.len() as u64;
    let mut r = io::Cursor::new(data);
    let index = viewer::LineIndex::build(&mut r, size, 0, Enc::Utf8).unwrap();
    let mut rng = Rng(99);
    let mut offsets: Vec<u64> = (0..400).map(|_| rng.below(size)).collect();
    // Edges: start, end, around block edges, and inside multi-byte characters.
    offsets.extend([0, 1, size - 1, size, viewer::BLOCK as u64 - 1, viewer::BLOCK as u64, viewer::BLOCK as u64 + 1]);
    offsets.extend(data.iter().enumerate().filter(|(_, &b)| b & 0xC0 == 0x80).step_by(5000).map(|(i, _)| i as u64));
    for o in offsets {
        let w = viewer::window(&mut r, size, 0, Enc::Utf8, viewer::Anchor::Offset(o), 3, 3, None, None).unwrap();
        let start = w.lines[w.anchor].start;
        assert_eq!(start, index.starts[index.line_of(o.min(size - 1)) as usize], "seek to {o}");
        assert!(start == 0 || data[start as usize - 1] == b'\n' || data[start as usize] & 0xC0 != 0x80, "{start} splits a character");
        // The same seek with the index lands on the same line.
        let wi = viewer::window(&mut r, size, 0, Enc::Utf8, viewer::Anchor::Offset(o), 3, 3, Some(&index), None).unwrap();
        assert_eq!(wi.lines[wi.anchor].start, start);
        assert_eq!(wi.first_line.unwrap() + wi.anchor as u64, index.line_of(start));
    }
}

#[test]
fn utf16_files_scroll_without_broken_characters() {
    let text = mixed_text(400 * 1024, 3);
    let mut data = vec![0xFF, 0xFE];
    data.extend(Enc::Utf16le.encode(&text));
    let size = data.len() as u64;
    let mut r = io::Cursor::new(&data[..]);
    let index = viewer::LineIndex::build(&mut r, size, 2, Enc::Utf16le).unwrap();
    let mut texts = Vec::new();
    let mut at = 2;
    loop {
        let w = viewer::window(&mut r, size, 2, Enc::Utf16le, viewer::Anchor::Offset(at), 0, 200, None, None).unwrap();
        texts.extend(w.lines.iter().map(|l| l.text.clone()));
        if w.eof {
            break;
        }
        at = w.next;
    }
    assert_eq!(texts.len() as u64, index.count());
    assert!(texts.iter().all(|t| !t.contains('\u{FFFD}')));
    let joined: String = texts.concat();
    assert_eq!(joined, text.replace('\n', ""));
}

#[test]
fn line_index_is_kept_and_rebuilt_when_the_file_changes() {
    let path = temp_file("index-cache");
    std::fs::write(&path, "a\nb\nc\n").unwrap();
    let indexes = viewer::LineIndexes::default();
    let p = path.to_string_lossy().into_owned();
    let mut f = File::open(&path).unwrap();
    let first = indexes.get(&p, &mut f, 6, 0, Enc::Utf8).unwrap().unwrap();
    assert_eq!(first.count(), 3);
    let again = indexes.get(&p, &mut f, 6, 0, Enc::Utf8).unwrap().unwrap();
    assert!(std::sync::Arc::ptr_eq(&first, &again), "kept, not rebuilt");
    drop(f);
    std::fs::write(&path, "a\nb\nc\nd\ne\n").unwrap();
    let mut f = File::open(&path).unwrap();
    let changed = indexes.get(&p, &mut f, 10, 0, Enc::Utf8).unwrap().unwrap();
    assert_eq!(changed.count(), 5);
    // Over the limit: no index (the scroll bar maps bytes instead).
    assert!(indexes.get(&p, &mut f, viewer::INDEX_LIMIT + 1, 0, Enc::Utf8).unwrap().is_none());
    drop(f);
    std::fs::remove_file(&path).unwrap();
}

// ---------- Binary and hex modes: exact rows on a 600 MB file ----------

/// A read-only "file" of `size` bytes whose byte at offset `o` is `pattern(o)`: no disk, no RAM.
struct Pattern {
    size: u64,
    pos: u64,
}
fn pattern(o: u64) -> u8 {
    (o.wrapping_mul(2654435761) >> 7) as u8 ^ (o % 251) as u8
}
impl Read for Pattern {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = (self.size.saturating_sub(self.pos)).min(buf.len() as u64) as usize;
        for (i, b) in buf[..n].iter_mut().enumerate() {
            *b = pattern(self.pos + i as u64);
        }
        self.pos += n as u64;
        Ok(n)
    }
}
impl Seek for Pattern {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.pos = match pos {
            SeekFrom::Start(p) => p,
            SeekFrom::End(d) => (self.size as i64 + d) as u64,
            SeekFrom::Current(d) => (self.pos as i64 + d) as u64,
        };
        Ok(self.pos)
    }
}

#[test]
fn hex_and_binary_rows_are_exact_on_a_600_mb_file() {
    let size: u64 = 600 * 1024 * 1024 + 7; // a partial last row
    let mut f = Pattern { size, pos: 0 };
    for (width, visible) in [(16u64, 45u64), (80, 45)] {
        let total = viewer::total_rows(size, width);
        assert_eq!(total, size / width + 1);
        let max = viewer::max_top_row(size, width, visible);
        assert_eq!(max, total - visible);
        // Scroll-bar ends and every position in between map to rows and back exactly.
        assert_eq!(viewer::row_for_fraction(0.0, size, width, visible), 0);
        assert_eq!(viewer::row_for_fraction(1.0, size, width, visible), max);
        let mut rng = Rng(width);
        for row in (0..2000).map(|_| rng.below(max + 1)).chain([1, max - 1, max]) {
            let frac = viewer::fraction_for_row(row, size, width, visible);
            assert_eq!(viewer::row_for_fraction(frac, size, width, visible), row, "row {row}");
            // The bytes of a row are the file's bytes at row × width.
            let bytes = viewer::read_rows(&mut f, size, row, 2, width).unwrap();
            assert_eq!(bytes.len() as u64, (2 * width).min(size - row * width));
            assert!(bytes.iter().enumerate().all(|(i, &b)| b == pattern(row * width + i as u64)));
        }
        // The last page: the partial last row is there, and nothing after it.
        let last = viewer::read_rows(&mut f, size, max, visible, width).unwrap();
        assert_eq!(last.len() as u64, size - max * width);
        assert_eq!(*last.last().unwrap(), pattern(size - 1));
        assert!(viewer::read_rows(&mut f, size, total, 1, width).unwrap().is_empty());
    }
}

#[test]
fn paging_through_hex_rows_covers_every_byte_once() {
    let size: u64 = 3 * 1024 * 1024 + 5;
    let (width, visible) = (16u64, 37u64);
    let mut f = Pattern { size, pos: 0 };
    let max = viewer::max_top_row(size, width, visible);
    let mut covered = 0u64;
    let mut row = 0;
    loop {
        let bytes = viewer::read_rows(&mut f, size, row, visible, width).unwrap();
        // Only the part not already seen on the previous page (the last page overlaps).
        let fresh = bytes.len() as u64 - (covered - row * width);
        assert!(bytes.iter().enumerate().all(|(i, &b)| b == pattern(row * width + i as u64)));
        covered += fresh;
        if row == max {
            break;
        }
        row = (row + visible).min(max); // Page Down
    }
    assert_eq!(covered, size);
}
