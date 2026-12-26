//! Values for custom columns (Show > Custom Columns Mode) that a folder listing doesn't carry:
//! creation and access times, short (8.3) names, link targets and picture sizes. The window asks
//! for them only for the rows on screen (or for a whole folder when it is sorted by one), so
//! opening a folder never waits for them.

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Field {
    Created,
    Accessed,
    ShortName,
    Target,
    Dimensions,
}

/// Milliseconds since the Unix epoch for times, text for the rest, null when there is none.
#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(untagged)]
pub enum Value {
    Time(i64),
    Text(String),
    None,
}

/// The values of `fields` for one item, in their order.
pub fn values(path: &Path, fields: &[Field]) -> Vec<Value> {
    let meta = fields
        .iter()
        .any(|f| matches!(f, Field::Created | Field::Accessed))
        .then(|| std::fs::metadata(path).or_else(|_| std::fs::symlink_metadata(path)).ok())
        .flatten();
    let time = |t: io::Result<SystemTime>| {
        t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(Value::None, |d| Value::Time(d.as_millis() as i64))
    };
    let text = |s: Option<String>| s.filter(|s| !s.is_empty()).map_or(Value::None, Value::Text);
    fields
        .iter()
        .map(|f| match f {
            Field::Created => meta.as_ref().map_or(Value::None, |m| time(m.created())),
            Field::Accessed => meta.as_ref().map_or(Value::None, |m| time(m.accessed())),
            Field::ShortName => text(short_name(path)),
            Field::Target => text(std::fs::read_link(path).ok().map(|t| strip_verbatim(&t.display().to_string()))),
            Field::Dimensions => text(dimensions_of(path).map(|(w, h)| format!("{w} x {h}"))),
        })
        .collect()
}

fn strip_verbatim(s: &str) -> String {
    match s.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => s.strip_prefix(r"\\?\").unwrap_or(s).to_string(),
    }
}

/// The 8.3 name Windows keeps for `path`; the long name again when the drive makes none.
#[cfg(windows)]
pub fn short_name(path: &Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut buf = vec![0u16; 1024];
    let mut n = unsafe { GetShortPathNameW(wide.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n > buf.len() {
        buf.resize(n, 0);
        n = unsafe { GetShortPathNameW(wide.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    }
    if n == 0 || n > buf.len() {
        return None;
    }
    let short = String::from_utf16_lossy(&buf[..n]);
    short.trim_end_matches('\\').rsplit('\\').next().map(str::to_string)
}

#[cfg(not(windows))]
pub fn short_name(_path: &Path) -> Option<String> {
    None
}

/// Extensions looked into for a picture size, so other files aren't opened.
const PICTURES: [&str; 9] = ["png", "jpg", "jpeg", "jfif", "gif", "bmp", "webp", "ico", "cur"];

fn dimensions_of(path: &Path) -> Option<(u32, u32)> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !PICTURES.contains(&ext.as_str()) {
        return None;
    }
    dimensions(&mut io::BufReader::new(File::open(path).ok()?))
}

/// Width and height from the header of a PNG, JPEG, GIF, BMP, WebP or ICO file.
pub fn dimensions<R: Read + Seek>(r: &mut R) -> Option<(u32, u32)> {
    let mut head = Vec::new();
    r.by_ref().take(32).read_to_end(&mut head).ok()?;
    let h = head.as_slice();
    let le16 = |i: usize| h.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as u32);
    let le32 = |i: usize| h.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let be32 = |i: usize| h.get(i..i + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    let le24 = |i: usize| h.get(i..i + 3).map(|b| u32::from_le_bytes([b[0], b[1], b[2], 0]));
    if h.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some((be32(16)?, be32(20)?));
    }
    if h.starts_with(b"GIF8") {
        return Some((le16(6)?, le16(8)?));
    }
    if h.starts_with(b"BM") {
        // OS/2 headers (12 bytes) hold 16-bit sizes; a negative height means top-down rows.
        return if le32(14)? == 12 { Some((le16(18)?, le16(20)?)) } else { Some((le32(18)?, (le32(22)? as i32).unsigned_abs())) };
    }
    if h.starts_with(&[0, 0, 1, 0]) || h.starts_with(&[0, 0, 2, 0]) {
        let side = |b: u8| if b == 0 { 256 } else { b as u32 };
        return Some((side(*h.get(6)?), side(*h.get(7)?)));
    }
    if h.starts_with(b"RIFF") && h.get(8..12) == Some(b"WEBP") {
        return match h.get(12..16)? {
            b"VP8 " => Some((le16(26)? & 0x3fff, le16(28)? & 0x3fff)),
            b"VP8L" => {
                let bits = le32(21)?;
                Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
            }
            b"VP8X" => Some((le24(24)? + 1, le24(27)? + 1)),
            _ => None,
        };
    }
    if h.starts_with(&[0xff, 0xd8]) {
        return jpeg_size(r);
    }
    None
}

/// Walks a JPEG's segments to the frame header (SOF), which holds the size.
fn jpeg_size<R: Read + Seek>(r: &mut R) -> Option<(u32, u32)> {
    r.seek(SeekFrom::Start(2)).ok()?;
    // Far more segments than a real file has: a damaged one can't keep us here.
    for _ in 0..1000 {
        let mut b = [0u8; 1];
        r.read_exact(&mut b).ok()?;
        if b[0] != 0xff {
            return None;
        }
        while b[0] == 0xff {
            r.read_exact(&mut b).ok()?; // fill bytes
        }
        let marker = b[0];
        if marker == 0x01 || (0xd0..=0xd8).contains(&marker) {
            continue; // no length follows
        }
        if marker == 0xd9 || marker == 0xda {
            return None; // picture data before any frame header
        }
        let mut len = [0u8; 2];
        r.read_exact(&mut len).ok()?;
        let len = u16::from_be_bytes(len) as i64;
        if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            let mut f = [0u8; 5];
            r.read_exact(&mut f).ok()?;
            return Some((u16::from_be_bytes([f[3], f[4]]) as u32, u16::from_be_bytes([f[1], f[2]]) as u32));
        }
        r.seek(SeekFrom::Current((len - 2).max(0))).ok()?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn size(bytes: &[u8]) -> Option<(u32, u32)> {
        dimensions(&mut Cursor::new(bytes))
    }

    #[test]
    fn picture_sizes_from_headers() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend([0, 0, 2, 0x80, 0, 0, 1, 0xe0]);
        assert_eq!(size(&png), Some((640, 480)));
        assert_eq!(size(&png[..20]), None, "cut short");
        assert_eq!(size(b"GIF89a\x40\x01\xc8\0"), Some((320, 200)));

        let mut bmp = b"BM".to_vec();
        bmp.extend([0; 12]);
        bmp.extend(40u32.to_le_bytes());
        bmp.extend(100u32.to_le_bytes());
        bmp.extend((-50i32).to_le_bytes());
        assert_eq!(size(&bmp), Some((100, 50)));
        assert_eq!(size(&[0, 0, 1, 0, 1, 0, 0, 48]), Some((256, 48)));

        // JPEG: a skipped APP0 segment and a Huffman table (C4, no frame header), then SOF2.
        let mut jpg = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 9, 9, 0xff, 0xc4, 0, 3, 7];
        jpg.extend([0xff, 0xff, 0xc2, 0, 17, 8, 0x04, 0x38, 0x07, 0x80, 3]);
        assert_eq!(size(&jpg), Some((1920, 1080)));
        assert_eq!(size(&[0xff, 0xd8, 0xff, 0xda, 0, 2]), None);

        let webp = |kind: &[u8; 4], data: &[u8]| [b"RIFF\0\0\0\0WEBP", &kind[..], &[0; 4], data].concat();
        assert_eq!(size(&webp(b"VP8X", &[0, 0, 0, 0, 0xff, 3, 0, 0xff, 2, 0])), Some((1024, 768)));
        assert_eq!(size(&webp(b"VP8L", &[0x2f, 0x63, 0x40, 0x0c, 0])), Some((100, 50)));
        assert_eq!(size(&webp(b"VP8 ", &[0, 0, 0, 0x9d, 1, 0x2a, 0x40, 1, 0xf0, 0])), Some((320, 240)));
        assert_eq!(size(b"plain text, no picture"), None);
        assert_eq!(size(b""), None);
    }

    #[test]
    fn values_of_a_real_file() {
        let dir = std::env::temp_dir().join(format!("catamaran-columns-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a rather long name.gif");
        std::fs::write(&file, b"GIF89a\x10\0\x08\0").unwrap();
        let v = values(&file, &[Field::Dimensions, Field::Created, Field::Target, Field::Accessed]);
        assert_eq!(v[0], Value::Text("16 x 8".into()));
        assert!(matches!(v[1], Value::Time(t) if t > 1_600_000_000_000), "{v:?}");
        assert_eq!(v[2], Value::None);
        assert!(matches!(v[3], Value::Time(_)));
        #[cfg(windows)]
        assert!(short_name(&file).is_some_and(|s| s.to_ascii_lowercase().ends_with(".gif")));
        // Gone: no values, no error.
        assert_eq!(values(&dir.join("missing.png"), &[Field::Created, Field::Dimensions]), [Value::None, Value::None]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn names_as_the_window_sends_them() {
        let f: Vec<Field> = serde_json::from_str(r#"["created","accessed","shortname","target","dimensions"]"#).unwrap();
        assert_eq!(f, [Field::Created, Field::Accessed, Field::ShortName, Field::Target, Field::Dimensions]);
        assert_eq!(serde_json::to_string(&[Value::Time(5), Value::Text("x".into()), Value::None]).unwrap(), r#"[5,"x",null]"#);
        assert_eq!(strip_verbatim(r"\\?\UNC\srv\share"), r"\\srv\share");
        assert_eq!(strip_verbatim(r"\\?\C:\x"), r"C:\x");
    }
}
