//! Copying text out of the Lister. The window only holds the lines on screen, so a selection is
//! two places: a line start (or any byte offset) and a column in that line, in UTF-16 units as
//! JavaScript counts them. The text between them is read here.

use super::{charset, read_at, Enc, MAX_LINE};
use std::io::{self, Read, Seek};

/// Most bytes copied at once: a clipboard is no place for more.
pub const MAX_COPY: u64 = 32 * 1024 * 1024;

/// The text from (`from`, `from_col`) to (`to`, `to_col`), as it is in the file (tabs and control
/// characters included). Err(size) when it is longer than MAX_COPY.
pub fn text_between<R: Read + Seek>(r: &mut R, size: u64, from: (u64, usize), to: (u64, usize), enc: Enc) -> io::Result<Result<String, u64>> {
    let a = byte_of(r, size, from, enc)?;
    let b = byte_of(r, size, to, enc)?.max(a);
    if b - a > MAX_COPY {
        return Ok(Err(b - a));
    }
    let mut bytes = Vec::with_capacity((b - a) as usize);
    while (bytes.len() as u64) < b - a {
        let part = read_at(r, a + bytes.len() as u64, (b - a) as usize - bytes.len())?;
        if part.is_empty() {
            break;
        }
        bytes.extend(part);
    }
    Ok(Ok(raw_text(&bytes, enc)))
}

/// The byte where column `col` of the line at `line` is.
fn byte_of<R: Read + Seek>(r: &mut R, size: u64, (line, col): (u64, usize), enc: Enc) -> io::Result<u64> {
    if col == 0 || line >= size {
        return Ok(line.min(size));
    }
    let bytes = read_at(r, line, MAX_LINE)?;
    let within = match enc {
        Enc::Utf16le | Enc::Utf16be => col * 2,
        Enc::Ansi | Enc::Dos => col,
        // A line that isn't valid UTF-8 is shown in the Windows charset: a byte per character.
        Enc::Utf8 if !valid_line(&bytes) => col,
        Enc::Utf8 | Enc::Utf8only => utf8_at(&bytes, col),
    };
    Ok(line + within.min(bytes.len()) as u64)
}

/// Whether the line at the start of `bytes` is UTF-8 (a character cut off by the block's end is).
fn valid_line(bytes: &[u8]) -> bool {
    let line = &bytes[..memchr::memchr(b'\n', bytes).unwrap_or(bytes.len())];
    match std::str::from_utf8(line) {
        Ok(_) => true,
        Err(e) => bytes.len() == MAX_LINE && line.len() == bytes.len() && e.error_len().is_none(),
    }
}

fn utf8_at(bytes: &[u8], col: usize) -> usize {
    let (mut units, mut at) = (0, 0);
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            if units >= col {
                return at;
            }
            units += c.len_utf16();
            at += c.len_utf8();
        }
        if !chunk.invalid().is_empty() {
            if units >= col {
                return at;
            }
            units += 1; // shown as one �
            at += chunk.invalid().len();
        }
    }
    at
}

fn raw_text(bytes: &[u8], enc: Enc) -> String {
    let units = |f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes.chunks_exact(2).map(|c| f([c[0], c[1]])).collect::<Vec<_>>());
    match enc {
        Enc::Utf16le => units(u16::from_le_bytes),
        Enc::Utf16be => units(u16::from_be_bytes),
        Enc::Utf8only => String::from_utf8_lossy(bytes).into_owned(),
        Enc::Ansi => charset::ansi(bytes),
        Enc::Dos => charset::dos(bytes),
        Enc::Utf8 => bytes
            .split_inclusive(|&b| b == b'\n')
            .map(|line| std::str::from_utf8(line).map_or_else(|_| charset::ansi(line), str::to_string))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn between(data: &[u8], from: (u64, usize), to: (u64, usize), enc: Enc) -> String {
        text_between(&mut Cursor::new(data), data.len() as u64, from, to, enc).unwrap().unwrap()
    }

    #[test]
    fn copies_between_columns() {
        let data = "caf\u{e9} \u{1F600} x\r\nsecond\tline\r\n".as_bytes();
        let second = data.iter().position(|&b| b == b'\n').unwrap() as u64 + 1;
        assert_eq!(between(data, (0, 3), (0, 4), Enc::Utf8), "é");
        assert_eq!(between(data, (0, 5), (0, 7), Enc::Utf8), "\u{1F600}", "two UTF-16 units");
        assert_eq!(between(data, (0, 8), (second, 7), Enc::Utf8), "x\r\nsecond\t");
        assert_eq!(between(data, (0, 0), (data.len() as u64, 0), Enc::Utf8), std::str::from_utf8(data).unwrap());
        assert_eq!(between(data, (second, 999), (0, 0), Enc::Utf8), "", "never backwards");
    }

    #[test]
    fn other_charsets_and_mixed_lines() {
        let mixed = b"caf\xE9 a\ncaf\xC3\xA9 b\n";
        assert_eq!(between(mixed, (0, 3), (7, 6), Enc::Utf8), "é a\ncafé b");
        assert_eq!(between(mixed, (0, 3), (0, 5), Enc::Utf8only), "\u{FFFD} ");
        assert_eq!(between(b"\x82t\x82", (0, 1), (0, 3), Enc::Dos), "té");
        let wide: Vec<u8> = "h\u{e9}llo".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(between(&wide, (0, 1), (0, 3), Enc::Utf16le), "él");
    }

    #[test]
    fn too_much_is_refused() {
        let size = MAX_COPY + 10;
        let mut nothing = Cursor::new(Vec::new());
        assert_eq!(text_between(&mut nothing, size, (0, 0), (size, 0), Enc::Ansi).unwrap(), Err(size));
    }
}
