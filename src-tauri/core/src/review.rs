//! What the review pane (Quick View's review mode, `src/review.js`) can't work out in the
//! window: the start of a text file, a folder's biggest items and a PDF's facts. Everything
//! here only reads.

use serde::Serialize;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The start of a text file, for showing with line numbers or as Markdown.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TextHead {
    /// False: the file isn't text (it holds zero bytes); `text` is empty.
    pub is_text: bool,
    pub text: String,
    pub size: u64,
    /// The file is longer than what was read; `text` ends with its last whole line.
    pub truncated: bool,
}

/// Reads at most `max_bytes` of a file as text (UTF-8 or UTF-16 with a mark, else UTF-8, else
/// the Windows character set). A file cut short ends with its last whole line.
pub fn text_head(path: &Path, max_bytes: usize) -> Result<TextHead, String> {
    let err = |e: std::io::Error| format!("{}: {e}", path.display());
    let file = fs::File::open(path).map_err(err)?;
    let size = file.metadata().map_err(err)?.len();
    if file.metadata().map_err(err)?.is_dir() {
        return Err(format!("{}: is a folder", path.display()));
    }
    // An even count, so that a UTF-16 file isn't cut inside a character.
    let max = (max_bytes.max(2) & !1) as u64;
    let mut bytes = Vec::new();
    file.take(max).read_to_end(&mut bytes).map_err(err)?;
    let truncated = size > bytes.len() as u64;
    let wide = bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]);
    if truncated && !wide {
        // The last line is cut somewhere, perhaps inside a character: that would make the
        // whole text read as the Windows character set.
        if let Some(at) = bytes.iter().rposition(|&b| b == b'\n') {
            bytes.truncate(at + 1);
        } else if let Err(e) = std::str::from_utf8(&bytes) {
            if e.error_len().is_none() {
                bytes.truncate(e.valid_up_to());
            }
        }
    }
    let Some(mut text) = crate::tools::as_text(&bytes) else {
        return Ok(TextHead { is_text: false, text: String::new(), size, truncated });
    };
    if truncated && wide {
        if let Some(at) = text.rfind('\n') {
            text.truncate(at + 1);
        }
    }
    Ok(TextHead { is_text: true, text, size, truncated })
}

/// One item directly inside a reviewed folder.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FolderItem {
    pub name: String,
    pub dir: bool,
    /// A file's size; a folder's is everything below it that was counted.
    pub size: u64,
    /// Files below a folder (0 for a file).
    pub files: u64,
}

/// A folder's content in numbers, and its biggest items.
#[derive(Serialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct FolderSummary {
    /// Files and folders at any depth, and the files' bytes.
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    /// Hidden and system items left out (only with `skip_hidden`).
    pub hidden: u64,
    /// Folders and items that couldn't be read.
    pub unreadable: u64,
    /// The time ran out or the count was cancelled: every number is "at least".
    pub partial: bool,
    /// The biggest items directly inside, biggest first.
    pub items: Vec<FolderItem>,
    /// Items directly inside that `items` leaves out, and their bytes.
    pub more: u64,
    pub more_bytes: u64,
}

struct Walk<'a> {
    skip_hidden: bool,
    cancel: &'a AtomicBool,
    deadline: Instant,
    seen: u32,
    stopped: bool,
    out: FolderSummary,
}

impl Walk<'_> {
    /// Looks at the clock every 256 items: it costs more than reading an item.
    fn stop(&mut self) -> bool {
        if self.stopped {
            return true;
        }
        self.seen = self.seen.wrapping_add(1);
        if self.cancel.load(Ordering::Relaxed) || (self.seen & 0xff == 0 && Instant::now() >= self.deadline) {
            self.stopped = true;
        }
        self.stopped
    }

    /// Bytes and files below `dir`. Links aren't followed, so nothing is counted twice.
    fn below(&mut self, dir: &Path) -> (u64, u64) {
        let (mut bytes, mut files) = (0u64, 0u64);
        let mut todo = vec![dir.to_path_buf()];
        while let Some(folder) = todo.pop() {
            let Ok(read) = fs::read_dir(&folder) else {
                self.out.unreadable += 1;
                continue;
            };
            for item in read {
                if self.stop() {
                    return (bytes, files);
                }
                let Some((item, kind)) = item.ok().and_then(|i| i.file_type().ok().map(|k| (i, k))) else {
                    self.out.unreadable += 1;
                    continue;
                };
                if kind.is_symlink() {
                    continue;
                }
                if self.skip_hidden && crate::spacemap::is_hidden(&item) {
                    self.out.hidden += 1;
                } else if kind.is_dir() {
                    self.out.folders += 1;
                    todo.push(item.path());
                } else if let Ok(meta) = item.metadata() {
                    self.out.files += 1;
                    self.out.bytes += meta.len();
                    bytes += meta.len();
                    files += 1;
                } else {
                    self.out.unreadable += 1;
                }
            }
        }
        (bytes, files)
    }
}

/// Counts what is in `dir` and returns its `top` biggest items. Stops when `cancel` is set or
/// after `budget`; the result then says `partial`. With `skip_hidden`, hidden and system items
/// are left out, as the panels do.
pub fn folder_summary(dir: &Path, skip_hidden: bool, top: usize, budget: Duration, cancel: &AtomicBool) -> Result<FolderSummary, String> {
    let read = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut walk = Walk { skip_hidden, cancel, deadline: Instant::now() + budget, seen: 0, stopped: false, out: FolderSummary::default() };
    // The files first: they cost nothing, so a folder that runs out of time still lists them.
    let mut items = Vec::new();
    let mut folders = Vec::new();
    for item in read {
        let Some((item, kind)) = item.ok().and_then(|i| i.file_type().ok().map(|k| (i, k))) else {
            walk.out.unreadable += 1;
            continue;
        };
        if skip_hidden && crate::spacemap::is_hidden(&item) {
            walk.out.hidden += 1;
            continue;
        }
        let name = item.file_name().to_string_lossy().into_owned();
        if kind.is_dir() && !kind.is_symlink() {
            walk.out.folders += 1;
            folders.push((name, item.path()));
        } else if kind.is_symlink() {
            // Shown, with nothing counted behind it.
            items.push(FolderItem { name, dir: item.path().is_dir(), size: 0, files: 0 });
        } else if let Ok(meta) = item.metadata() {
            walk.out.files += 1;
            walk.out.bytes += meta.len();
            items.push(FolderItem { name, dir: false, size: meta.len(), files: 0 });
        } else {
            walk.out.unreadable += 1;
        }
    }
    for (name, path) in folders {
        let (size, files) = if walk.stopped { (0, 0) } else { walk.below(&path) };
        items.push(FolderItem { name, dir: true, size, files });
    }
    items.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    let mut out = walk.out;
    out.partial = walk.stopped;
    if items.len() > top {
        let rest = items.split_off(top);
        out.more = rest.len() as u64;
        out.more_bytes = rest.iter().map(|i| i.size).sum();
    }
    out.items = items;
    Ok(out)
}

/// What a PDF says about itself without being opened by a PDF program.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PdfInfo {
    pub size: u64,
    /// "1.7" from the file's first line; None when the file doesn't start like a PDF.
    pub version: Option<String>,
    /// Pages, when the file says so in plain text (newer files often pack this away).
    pub pages: Option<u32>,
    /// The file is protected with a password or with rights.
    pub encrypted: bool,
}

/// PDFs up to this size are searched for their page count.
const PDF_SCAN_LIMIT: u64 = 64 * 1024 * 1024;

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    hay.get(from..)?.windows(needle.len()).position(|w| w == needle).map(|i| i + from)
}

/// The number after `key` in `bytes`, as in `/Count 12`.
fn number_after(bytes: &[u8], key: &[u8]) -> Option<u32> {
    let at = find(bytes, key, 0)? + key.len();
    let rest = &bytes[at..];
    let start = rest.iter().position(|b| !b.is_ascii_whitespace())?;
    let digits: String = rest[start..].iter().take_while(|b| b.is_ascii_digit()).map(|&b| b as char).collect();
    digits.parse().ok()
}

/// Reads a PDF's facts from its bytes: the version, and the biggest `/Count` of a page tree
/// (`/Type /Pages`) that stands in plain text.
pub fn pdf_facts(bytes: &[u8], size: u64) -> PdfInfo {
    let version = bytes
        .strip_prefix(b"%PDF-")
        .map(|rest| rest.iter().take_while(|b| b.is_ascii_digit() || **b == b'.').take(8).map(|&b| b as char).collect::<String>())
        .filter(|v| !v.is_empty());
    let mut pages = None;
    let mut at = 0;
    while let Some(hit) = find(bytes, b"/Type", at) {
        at = hit + 5;
        let rest = &bytes[at..];
        let skip = rest.iter().take_while(|b| b.is_ascii_whitespace()).count();
        if !rest[skip..].starts_with(b"/Pages") {
            continue;
        }
        // The object this stands in: from the "obj" before to the "endobj" after.
        let start = bytes[..hit].windows(3).rposition(|w| w == b"obj").unwrap_or(0);
        let end = find(bytes, b"endobj", hit).unwrap_or(bytes.len());
        if let Some(n) = number_after(&bytes[start..end], b"/Count") {
            pages = pages.max(Some(n));
        }
    }
    PdfInfo { size, version, pages, encrypted: find(bytes, b"/Encrypt", 0).is_some() }
}

pub fn pdf_info(path: &Path) -> Result<PdfInfo, String> {
    let err = |e: std::io::Error| format!("{}: {e}", path.display());
    let file = fs::File::open(path).map_err(err)?;
    let size = file.metadata().map_err(err)?.len();
    let mut bytes = Vec::new();
    file.take(PDF_SCAN_LIMIT).read_to_end(&mut bytes).map_err(err)?;
    Ok(pdf_facts(&bytes, size))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("catamaran-review-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn never() -> AtomicBool {
        AtomicBool::new(false)
    }

    #[test]
    fn text_is_read_whole_when_it_fits() {
        let dir = scratch("text");
        fs::write(dir.join("a.txt"), "one\r\ntwo\r\n").unwrap();
        let head = text_head(&dir.join("a.txt"), 1000).unwrap();
        assert_eq!(head, TextHead { is_text: true, text: "one\r\ntwo\r\n".into(), size: 10, truncated: false });
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_long_text_ends_with_its_last_whole_line() {
        let dir = scratch("cut");
        fs::write(dir.join("a.txt"), "first\nsecond\nthird line\n").unwrap();
        let head = text_head(&dir.join("a.txt"), 16).unwrap();
        assert!(head.truncated);
        assert_eq!(head.text, "first\nsecond\n");
        // A cut inside a character of more than one byte leaves no broken character.
        fs::write(dir.join("b.txt"), "aaé").unwrap();
        let head = text_head(&dir.join("b.txt"), 3).unwrap();
        assert_eq!(head.text, "aa");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn utf16_and_binary_files_are_told_apart() {
        let dir = scratch("enc");
        let mut wide = vec![0xFF, 0xFE];
        wide.extend("hé\n".encode_utf16().flat_map(u16::to_le_bytes));
        fs::write(dir.join("wide.txt"), &wide).unwrap();
        assert_eq!(text_head(&dir.join("wide.txt"), 1000).unwrap().text, "hé\n");
        fs::write(dir.join("data.bin"), [1u8, 0, 2, 0, 3]).unwrap();
        let head = text_head(&dir.join("data.bin"), 1000).unwrap();
        assert!(!head.is_text && head.text.is_empty() && head.size == 5);
        assert!(text_head(&dir, 1000).is_err(), "a folder is no text");
        assert!(text_head(&dir.join("missing.txt"), 1000).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    fn tree(tag: &str) -> PathBuf {
        let dir = scratch(tag);
        fs::create_dir_all(dir.join("big/deep")).unwrap();
        fs::create_dir_all(dir.join("small")).unwrap();
        fs::create_dir_all(dir.join("empty")).unwrap();
        fs::write(dir.join("big/a.bin"), vec![0u8; 4000]).unwrap();
        fs::write(dir.join("big/deep/b.bin"), vec![0u8; 6000]).unwrap();
        fs::write(dir.join("small/c.txt"), vec![0u8; 10]).unwrap();
        fs::write(dir.join("top.dat"), vec![0u8; 5000]).unwrap();
        fs::write(dir.join("note.txt"), vec![0u8; 7]).unwrap();
        dir
    }

    #[test]
    fn a_folder_lists_its_biggest_items_first() {
        let dir = tree("folder");
        let s = folder_summary(&dir, false, 10, Duration::from_secs(30), &never()).unwrap();
        assert_eq!((s.files, s.folders, s.bytes, s.partial), (5, 4, 15017, false));
        let got: Vec<_> = s.items.iter().map(|i| (i.name.as_str(), i.dir, i.size, i.files)).collect();
        assert_eq!(got, [("big", true, 10000, 2), ("top.dat", false, 5000, 0), ("small", true, 10, 1), ("note.txt", false, 7, 0), ("empty", true, 0, 0)]);
        assert_eq!((s.more, s.more_bytes), (0, 0));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn items_past_the_top_are_counted_not_listed() {
        let dir = tree("top");
        let s = folder_summary(&dir, false, 2, Duration::from_secs(30), &never()).unwrap();
        assert_eq!(s.items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["big", "top.dat"]);
        assert_eq!((s.more, s.more_bytes), (3, 17));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_cancelled_count_says_that_it_is_partial() {
        let dir = tree("cancel");
        let s = folder_summary(&dir, false, 10, Duration::from_secs(30), &AtomicBool::new(true)).unwrap();
        assert!(s.partial);
        // The files directly inside are still listed: they come with the folder read.
        assert!(s.items.iter().any(|i| i.name == "top.dat" && i.size == 5000));
        assert!(s.items.iter().all(|i| !i.dir || i.size == 0));
        assert!(folder_summary(&dir.join("missing"), false, 10, Duration::from_secs(1), &never()).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn hidden_items_are_left_out_when_the_panels_hide_them() {
        let dir = tree("hidden");
        let status = std::process::Command::new("attrib").arg("+h").arg(dir.join("big")).status().unwrap();
        assert!(status.success());
        let s = folder_summary(&dir, true, 10, Duration::from_secs(30), &never()).unwrap();
        assert_eq!((s.files, s.bytes, s.hidden), (3, 5017, 1));
        assert!(s.items.iter().all(|i| i.name != "big"));
        let all = folder_summary(&dir, false, 10, Duration::from_secs(30), &never()).unwrap();
        assert_eq!((all.files, all.hidden), (5, 0));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_pdf_tells_its_version_and_pages() {
        let pdf = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
            2 0 obj\n<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 12 >>\nendobj\n\
            3 0 obj\n<< /Type /Pages /Count 5 /Parent 2 0 R >>\nendobj\n\
            4 0 obj\n<< /Type /Outlines /Count 99 >>\nendobj\n\
            6 0 obj\n<< /Type /Page /Parent 3 0 R >>\nendobj\n%%EOF";
        let info = pdf_facts(pdf, pdf.len() as u64);
        assert_eq!(info.version.as_deref(), Some("1.7"));
        assert_eq!(info.pages, Some(12), "the page tree's root, not the outline's count");
        assert!(!info.encrypted);
        let locked = b"%PDF-2.0\ntrailer << /Encrypt 9 0 R >>";
        let info = pdf_facts(locked, 40);
        assert_eq!((info.version.as_deref(), info.pages, info.encrypted), (Some("2.0"), None, true));
        assert_eq!(pdf_facts(b"not a pdf", 9), PdfInfo { size: 9, version: None, pages: None, encrypted: false });
    }
}
