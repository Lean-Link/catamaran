//! Files menu tools: Change Attributes and Compare By Content; Mark > Save / Load Selection to / from File.

use crate::file_ops::{Job, Overwrite, Progress, Summary};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, UNIX_EPOCH};

// ---------- Change Attributes ----------

/// One attribute change: `Some(true)` sets it, `Some(false)` clears it, `None` leaves it as it is
/// (the third state of the dialog's check boxes when several items differ).
#[derive(Deserialize, Default, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AttrChange {
    pub readonly: Option<bool>,
    pub archive: Option<bool>,
    pub hidden: Option<bool>,
    pub system: Option<bool>,
    /// New modification time, in milliseconds since 1970 (as the panels show dates).
    pub modified: Option<i64>,
    /// New creation time, same unit.
    pub created: Option<i64>,
    /// Also every file and folder inside the folders given.
    pub recursive: bool,
}

/// `set_attributes` without the window (tests).
pub fn set_attributes_with(paths: &[String], change: &AttrChange) -> Summary {
    let cancel = AtomicBool::new(false);
    let mut report = |_: &Progress| {};
    let mut never = |_: &crate::file_ops::Conflict| crate::file_ops::Answer::Skip;
    let mut job = Job::new(Overwrite::Skip, &cancel, &mut report, &mut never);
    for path in paths {
        change_tree(Path::new(path), change, &mut job);
    }
    job.summary
}

pub fn change_tree(path: &Path, change: &AttrChange, job: &mut Job) {
    if job.cancelled() {
        return;
    }
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) => return job.summary.fail(path, &e),
    };
    job.tick(path);
    // A linked folder's own entry changes; what it points to is left alone.
    let walk = change.recursive && meta.is_dir() && !meta.file_type().is_symlink();
    if walk {
        match fs::read_dir(path) {
            Ok(entries) => {
                for entry in entries {
                    match entry {
                        Ok(entry) => change_tree(&entry.path(), change, job),
                        Err(e) => job.summary.fail(path, &e),
                    }
                    if job.cancelled() {
                        return;
                    }
                }
            }
            Err(e) => job.summary.fail(path, &e),
        }
    }
    match change_one(path, change) {
        Ok(()) if meta.is_dir() => job.summary.dirs += 1,
        Ok(()) => job.summary.files += 1,
        Err(e) => job.summary.fail(path, &e),
    }
}

fn ms_to_time(ms: i64) -> std::time::SystemTime {
    if ms >= 0 {
        UNIX_EPOCH + Duration::from_millis(ms as u64)
    } else {
        UNIX_EPOCH - Duration::from_millis(ms.unsigned_abs())
    }
}

#[cfg(windows)]
fn change_one(path: &Path, change: &AttrChange) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileAttributesW, SetFileAttributesW, FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL,
        FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_SYSTEM, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_WRITE_ATTRIBUTES, INVALID_FILE_ATTRIBUTES,
    };
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let flags = [
        (change.readonly, FILE_ATTRIBUTE_READONLY),
        (change.archive, FILE_ATTRIBUTE_ARCHIVE),
        (change.hidden, FILE_ATTRIBUTE_HIDDEN),
        (change.system, FILE_ATTRIBUTE_SYSTEM),
    ];
    if flags.iter().any(|(c, _)| c.is_some()) {
        let old = unsafe { GetFileAttributesW(wide.as_ptr()) };
        if old == INVALID_FILE_ATTRIBUTES {
            return Err(io::Error::last_os_error());
        }
        let mut new = old;
        for (c, bit) in flags {
            match c {
                Some(true) => new |= bit,
                Some(false) => new &= !bit,
                None => {}
            }
        }
        // Only the four user attributes (and the folder/other bits Windows keeps) are sent;
        // with none left, Windows wants FILE_ATTRIBUTE_NORMAL.
        const SETTABLE: u32 = 0x1 | 0x2 | 0x4 | 0x20 | 0x100 | 0x2000 | 0x1000;
        let mut send = new & SETTABLE;
        if send == 0 {
            send = FILE_ATTRIBUTE_NORMAL;
        }
        if new != old && unsafe { SetFileAttributesW(wide.as_ptr(), send) } == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    if change.modified.is_some() || change.created.is_some() {
        // FILE_WRITE_ATTRIBUTES is allowed on read-only files; backup semantics opens folders.
        let file = fs::OpenOptions::new()
            .access_mode(FILE_WRITE_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        let mut times = fs::FileTimes::new();
        if let Some(ms) = change.modified {
            times = times.set_modified(ms_to_time(ms));
        }
        if let Some(ms) = change.created {
            times = times.set_created(ms_to_time(ms));
        }
        file.set_times(times)?;
    }
    Ok(())
}

/// Unix has read-only as "nobody may write" and no archive, hidden or system attribute; a file
/// has no changeable creation date there.
#[cfg(not(windows))]
fn change_one(path: &Path, change: &AttrChange) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(ro) = change.readonly {
        let mut perms = fs::metadata(path)?.permissions();
        // Read-only takes the write permission from everybody; back, only the owner gets it
        // (the standard library's `set_readonly(false)` would give it to everybody).
        let mode = if ro { perms.mode() & !0o222 } else { perms.mode() | 0o200 };
        if mode != perms.mode() {
            perms.set_mode(mode);
            fs::set_permissions(path, perms)?;
        }
    }
    if let Some(ms) = change.modified {
        crate::op_extra::set_modified(path, ms_to_time(ms))?;
    }
    Ok(())
}

// ---------- Compare By Content ----------

/// Files bigger than this are compared byte by byte only (no line-by-line view).
const TEXT_LIMIT: u64 = 8 * 1024 * 1024;
/// At most this many rows are sent for the side-by-side view.
const ROW_LIMIT: usize = 20_000;

/// One row of the side-by-side view.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiffRow {
    /// "same", "change" (both sides differ), "left" (only in the left file), "right".
    pub kind: &'static str,
    pub left: Option<String>,
    pub right: Option<String>,
    /// 1-based line numbers.
    pub left_line: Option<u32>,
    pub right_line: Option<u32>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub identical: bool,
    /// Both files read as text and `rows` holds the line-by-line view.
    pub text: bool,
    pub left_size: u64,
    pub right_size: u64,
    /// First byte offset where the files differ (None when identical, or one is a prefix of
    /// the other: then it is the shorter size).
    pub first_difference: Option<u64>,
    pub rows: Vec<DiffRow>,
    /// Groups of changed lines (text) .
    pub changes: u32,
    /// Rows were cut at ROW_LIMIT.
    pub truncated: bool,
}

pub fn compare_paths(left: &Path, right: &Path) -> Result<Comparison, String> {
    let err = |p: &Path, e: io::Error| format!("{}: {e}", p.display());
    let (lm, rm) = (fs::metadata(left).map_err(|e| err(left, e))?, fs::metadata(right).map_err(|e| err(right, e))?);
    if lm.is_dir() || rm.is_dir() {
        return Err("Compare By Content works on two files".into());
    }
    let first = first_difference(left, right).map_err(|e| e.to_string())?;
    let identical = first.is_none() && lm.len() == rm.len();
    let mut out = Comparison {
        identical,
        text: false,
        left_size: lm.len(),
        right_size: rm.len(),
        first_difference: if identical { None } else { Some(first.unwrap_or(lm.len().min(rm.len()))) },
        rows: Vec::new(),
        changes: 0,
        truncated: false,
    };
    if lm.len() > TEXT_LIMIT || rm.len() > TEXT_LIMIT {
        return Ok(out);
    }
    let (a, b) = (fs::read(left).map_err(|e| err(left, e))?, fs::read(right).map_err(|e| err(right, e))?);
    let (Some(a), Some(b)) = (as_text(&a), as_text(&b)) else {
        return Ok(out);
    };
    out.text = true;
    let (rows, changes, truncated) = diff_lines(&a, &b);
    out.rows = rows;
    out.changes = changes;
    out.truncated = truncated;
    Ok(out)
}

/// The first byte offset where the two files differ, read in blocks; None if one is a prefix of
/// the other (or both are equal).
fn first_difference(left: &Path, right: &Path) -> io::Result<Option<u64>> {
    let (mut a, mut b) = (fs::File::open(left)?, fs::File::open(right)?);
    let (mut ba, mut bb) = (vec![0u8; 1 << 16], vec![0u8; 1 << 16]);
    let mut offset = 0u64;
    loop {
        let na = read_full(&mut a, &mut ba)?;
        let nb = read_full(&mut b, &mut bb)?;
        let n = na.min(nb);
        if let Some(i) = ba[..n].iter().zip(&bb[..n]).position(|(x, y)| x != y) {
            return Ok(Some(offset + i as u64));
        }
        if na != nb || n == 0 {
            return Ok(None);
        }
        offset += n as u64;
    }
}

fn read_full(f: &mut fs::File, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

/// The bytes as text: UTF-8 (BOM dropped), UTF-16 with a BOM, else Windows-1252-ish Latin-1.
/// None for binary data (a NUL byte outside UTF-16).
pub(crate) fn as_text(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return Some(String::from_utf8_lossy(rest).into_owned());
    }
    for (bom, le) in [([0xFF, 0xFE], true), ([0xFE, 0xFF], false)] {
        if let Some(rest) = bytes.strip_prefix(&bom) {
            let units: Vec<u16> = rest
                .chunks_exact(2)
                .map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) })
                .collect();
            return Some(String::from_utf16_lossy(&units));
        }
    }
    if bytes.contains(&0) {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => Some(s.to_string()),
        Err(_) => Some(bytes.iter().map(|&b| b as char).collect()),
    }
}

/// Side-by-side rows for two texts: unchanged lines, and for each changed block its left and
/// right lines paired up ("change"), the rest one-sided. Returns (rows, changed blocks, cut).
pub fn diff_lines(a: &str, b: &str) -> (Vec<DiffRow>, u32, bool) {
    use similar::{Algorithm, DiffOp, TextDiff};
    let diff = TextDiff::configure().algorithm(Algorithm::Myers).timeout(Duration::from_secs(5)).diff_lines(a, b);
    let left: Vec<&str> = diff.old_slices().to_vec();
    let right: Vec<&str> = diff.new_slices().to_vec();
    let line = |s: &str| s.trim_end_matches(['\r', '\n']).to_string();
    let mut rows = Vec::new();
    let mut changes = 0u32;
    let mut truncated = false;
    let mut push = |rows: &mut Vec<DiffRow>, row: DiffRow| {
        if rows.len() < ROW_LIMIT {
            rows.push(row);
        } else {
            truncated = true;
        }
    };
    for op in diff.ops() {
        match *op {
            DiffOp::Equal { old_index, new_index, len } => {
                for k in 0..len {
                    push(&mut rows, DiffRow {
                        kind: "same",
                        left: Some(line(left[old_index + k])),
                        right: Some(line(right[new_index + k])),
                        left_line: Some((old_index + k + 1) as u32),
                        right_line: Some((new_index + k + 1) as u32),
                    });
                }
            }
            DiffOp::Delete { old_index, old_len, .. } => {
                changes += 1;
                for k in 0..old_len {
                    push(&mut rows, DiffRow { kind: "left", left: Some(line(left[old_index + k])), right: None, left_line: Some((old_index + k + 1) as u32), right_line: None });
                }
            }
            DiffOp::Insert { new_index, new_len, .. } => {
                changes += 1;
                for k in 0..new_len {
                    push(&mut rows, DiffRow { kind: "right", left: None, right: Some(line(right[new_index + k])), left_line: None, right_line: Some((new_index + k + 1) as u32) });
                }
            }
            DiffOp::Replace { old_index, old_len, new_index, new_len } => {
                changes += 1;
                for k in 0..old_len.max(new_len) {
                    let (l, r) = (k < old_len, k < new_len);
                    push(&mut rows, DiffRow {
                        kind: if l && r { "change" } else if l { "left" } else { "right" },
                        left: l.then(|| line(left[old_index + k])),
                        right: r.then(|| line(right[new_index + k])),
                        left_line: l.then_some((old_index + k + 1) as u32),
                        right_line: r.then_some((new_index + k + 1) as u32),
                    });
                }
            }
        }
    }
    (rows, changes, truncated)
}

/// Mark > Save Selection to File: one name per line, UTF-8, Windows line ends.
pub fn write_names(path: &Path, names: &[String]) -> io::Result<()> {
    let mut text = String::with_capacity(names.iter().map(|n| n.len() + 2).sum());
    for n in names {
        text.push_str(n);
        text.push_str("\r\n");
    }
    fs::write(path, text)
}

/// Lists larger than this aren't a selection someone saved.
const MAX_NAME_LIST: u64 = 16 << 20;

/// Mark > Load Selection from File: the names in a text file, one per line (UTF-8, or UTF-16
/// with its byte-order mark as Notepad may save it); blank lines and surrounding spaces dropped.
pub fn read_names(path: &Path) -> io::Result<Vec<String>> {
    if fs::metadata(path)?.len() > MAX_NAME_LIST {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "the file is too large for a list of names"));
    }
    let bytes = fs::read(path)?;
    let text = as_text(&bytes).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not a text file"))?;
    Ok(text.lines().map(|l| l.trim().trim_matches('"').to_string()).filter(|l| !l.is_empty()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_pairs_changed_lines() {
        let (rows, changes, cut) = diff_lines("a\nb\nc\n", "a\nB\nc\nd\n");
        assert!(!cut);
        assert_eq!(changes, 2);
        let kinds: Vec<_> = rows.iter().map(|r| r.kind).collect();
        assert_eq!(kinds, ["same", "change", "same", "right"]);
        assert_eq!(rows[1].left.as_deref(), Some("b"));
        assert_eq!(rows[1].right.as_deref(), Some("B"));
        assert_eq!(rows[3].right_line, Some(4));
    }

    #[test]
    fn text_detection() {
        assert_eq!(as_text(b"abc").as_deref(), Some("abc"));
        assert_eq!(as_text(&[0xEF, 0xBB, 0xBF, b'x']).as_deref(), Some("x"));
        assert_eq!(as_text(&[0xFF, 0xFE, b'h', 0, b'i', 0]).as_deref(), Some("hi"));
        assert!(as_text(&[1, 0, 2]).is_none());
    }

    #[test]
    fn name_lists_round_trip_and_read_notepad_files() {
        let dir = std::env::temp_dir().join(format!("dp-names-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let names = vec!["a.txt".to_string(), "Ünïcode name.doc".to_string(), "sub\\b".to_string()];
        write_names(&dir.join("sel.txt"), &names).unwrap();
        assert_eq!(read_names(&dir.join("sel.txt")).unwrap(), names);
        // UTF-16 with a byte-order mark, blank lines, quotes and spaces.
        let utf16: Vec<u8> = [0xFF, 0xFE].into_iter().chain("  x.bin \r\n\r\n\"y z.txt\"\r\n".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        fs::write(dir.join("u16.txt"), utf16).unwrap();
        assert_eq!(read_names(&dir.join("u16.txt")).unwrap(), vec!["x.bin", "y z.txt"]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
