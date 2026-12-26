//! Zip files as containers (PKWARE APPNOTE 6.3): copies entries as they are, packed and encrypted
//! data included, from one or more zips into a new one. That is how entries are added and deleted
//! without packing the others again, how a zip is written in pieces and how one is read.

use super::volumes::{Naming, Splitter, Volumes};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;
const END64: u32 = 0x0606_4b50;
const END64_LOCATOR: u32 = 0x0706_4b50;
/// At the start of the first piece of a split zip.
const SPLIT: u32 = 0x0807_4b50;
const MAX32: u64 = 0xFFFF_FFFF;

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}
fn u64_at(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().expect("8 bytes"))
}
fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("not a readable zip file ({what})"))
}

/// One entry: its record in the table of contents, and where its header and data are.
#[derive(Clone)]
struct Raw {
    record: Vec<u8>,
    start: u64,
    end: u64,
}

pub struct RawZip {
    pub volumes: Volumes,
    entries: Vec<Raw>,
    comment: Vec<u8>,
}

impl RawZip {
    pub fn open(paths: &[PathBuf]) -> io::Result<Self> {
        let mut v = Volumes::open(paths)?;
        let len = v.len();
        // The end record is within the last 64 KB, as only its comment follows it.
        let back = len.min(65_557) as usize;
        let last = v.read_at(len - back as u64, back)?;
        let at = (0..=back.saturating_sub(22))
            .rev()
            .find(|&i| last.len() >= i + 22 && u32_at(&last, i) == END && i + 22 + u16_at(&last, i + 20) as usize <= last.len())
            .ok_or_else(|| bad("no end record"))?;
        let end = &last[at..];
        let mut end_at = len - back as u64 + at as u64;
        let (mut disk, mut count) = (u16_at(end, 6) as u64, u16_at(end, 10) as u64);
        let (mut size, mut offset) = (u32_at(end, 12) as u64, u32_at(end, 16) as u64);
        let comment = end[22..22 + u16_at(end, 20) as usize].to_vec();
        if end_at >= 20 && (disk == 0xFFFF || count == 0xFFFF || size == MAX32 || offset == MAX32) {
            let loc = v.read_at(end_at - 20, 20)?;
            if u32_at(&loc, 0) == END64_LOCATOR {
                let base = v.start_of(u32_at(&loc, 4) as usize).ok_or_else(|| bad("a piece is missing"))?;
                let big_at = base.checked_add(u64_at(&loc, 8)).ok_or_else(|| bad("wrong end record"))?;
                let big = v.read_at(big_at, 56)?;
                if u32_at(&big, 0) != END64 {
                    return Err(bad("wrong end record"));
                }
                disk = u32_at(&big, 20) as u64;
                count = u64_at(&big, 32);
                size = u64_at(&big, 40);
                offset = u64_at(&big, 48);
                end_at = big_at;
            }
        }
        if disk as usize >= v.count() {
            return Err(bad("a piece of this split archive is missing"));
        }
        let mut table_at = v.start_of(disk as usize).unwrap_or(0).checked_add(offset).ok_or_else(|| bad("wrong offsets"))?;
        // Data in front of the zip (a self-extracting program) can shift every offset.
        let mut shift = 0;
        if count > 0 {
            let sig = v.read_at(table_at.min(len.saturating_sub(4)), 4)?;
            if u32_at(&sig, 0) != CENTRAL {
                let real = end_at.checked_sub(size).ok_or_else(|| bad("wrong offsets"))?;
                shift = real.checked_sub(table_at).ok_or_else(|| bad("wrong offsets"))?;
                table_at = real;
            }
        }
        if table_at.checked_add(size).is_none_or(|e| e > end_at) {
            return Err(bad("wrong offsets"));
        }
        let table = v.read_at(table_at, usize::try_from(size).map_err(|_| bad("too big"))?)?;
        let mut entries = Vec::new();
        let mut i = 0;
        while entries.len() < count as usize {
            if i + 46 > table.len() || u32_at(&table, i) != CENTRAL {
                return Err(bad("damaged table of contents"));
            }
            let whole = 46 + u16_at(&table, i + 28) as usize + u16_at(&table, i + 30) as usize + u16_at(&table, i + 32) as usize;
            let record = table.get(i..i + whole).ok_or_else(|| bad("damaged table of contents"))?.to_vec();
            i += whole;
            let big = Big::read(&record);
            let base = v.start_of(big.disk as usize).ok_or_else(|| bad("a piece of this split archive is missing"))?;
            let start = base.checked_add(big.offset).and_then(|s| s.checked_add(shift)).ok_or_else(|| bad("wrong offsets"))?;
            entries.push(Raw { record, start, end: 0 });
        }
        // An entry ends where the next one starts.
        let mut order: Vec<usize> = (0..entries.len()).collect();
        order.sort_by_key(|&k| entries[k].start);
        for (n, &k) in order.iter().enumerate() {
            let next = order[n + 1..].iter().map(|&m| entries[m].start).find(|&s| s > entries[k].start).unwrap_or(table_at);
            if entries[k].start >= table_at {
                return Err(bad("wrong offsets"));
            }
            entries[k].end = next;
        }
        Ok(Self { volumes: v, entries, comment })
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Raw name bytes of entry `i`.
    pub fn name(&self, i: usize) -> &[u8] {
        let r = &self.entries[i].record;
        &r[46..46 + u16_at(r, 28) as usize]
    }

    /// Where entry `i` starts, in all pieces together.
    pub fn start(&self, i: usize) -> u64 {
        self.entries[i].start
    }

    /// The pieces as one ordinary zip: the table of contents is replaced by one with plain offsets.
    pub fn joined(mut self) -> Volumes {
        if self.volumes.count() == 1 {
            return self.volumes;
        }
        let at = self.entries.iter().map(|e| e.end).max().unwrap_or(0);
        let mut tail = Vec::new();
        for e in &self.entries {
            tail.extend(relocated(&e.record, None, 0, e.start));
        }
        let size = tail.len() as u64;
        end_records(&mut tail, self.entries.len() as u64, self.entries.len() as u64, size, (0, at), (0, at + size), 0, &self.comment);
        self.volumes.set_tail(at, tail);
        self.volumes
    }
}

/// The 64-bit fields of a record, from its extra field where the plain ones are full.
struct Big {
    size: u64,
    packed: u64,
    offset: u64,
    disk: u32,
}

impl Big {
    fn read(record: &[u8]) -> Self {
        let mut b = Self {
            packed: u32_at(record, 20) as u64,
            size: u32_at(record, 24) as u64,
            disk: u16_at(record, 34) as u32,
            offset: u32_at(record, 42) as u64,
        };
        let extra_at = 46 + u16_at(record, 28) as usize;
        let extra = &record[extra_at..extra_at + u16_at(record, 30) as usize];
        if let Some(mut f) = fields(extra).find(|(id, _)| *id == 1).map(|(_, data)| data) {
            for slot in [&mut b.size, &mut b.packed, &mut b.offset] {
                if *slot == MAX32 && f.len() >= 8 {
                    *slot = u64_at(f, 0);
                    f = &f[8..];
                }
            }
            if b.disk == 0xFFFF && f.len() >= 4 {
                b.disk = u32_at(f, 0);
            }
        }
        b
    }
}

/// The parts of an extra field: (id, data).
fn fields(extra: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    let mut rest = extra;
    std::iter::from_fn(move || {
        if rest.len() < 4 {
            return None;
        }
        let (id, len) = (u16_at(rest, 0), u16_at(rest, 2) as usize);
        let data = rest.get(4..4 + len)?;
        rest = &rest[4 + len..];
        Some((id, data))
    })
}

/// `record` for the same entry at another place, and under another name if one is given.
fn relocated(record: &[u8], name: Option<&str>, disk: u32, offset: u64) -> Vec<u8> {
    let big = Big::read(record);
    let name_end = 46 + u16_at(record, 28) as usize;
    let extra_end = name_end + u16_at(record, 30) as usize;
    let mut extra64 = Vec::new();
    for (value, at) in [(big.size, 24), (big.packed, 20)] {
        if u32_at(record, at) as u64 == MAX32 {
            extra64.extend(value.to_le_bytes());
        }
    }
    if offset >= MAX32 {
        extra64.extend(offset.to_le_bytes());
    }
    let mut extra = Vec::new();
    if !extra64.is_empty() {
        extra.extend(1u16.to_le_bytes());
        extra.extend((extra64.len() as u16).to_le_bytes());
        extra.extend(extra64);
    }
    for (id, data) in fields(&record[name_end..extra_end]).filter(|(id, _)| *id != 1) {
        extra.extend(id.to_le_bytes());
        extra.extend((data.len() as u16).to_le_bytes());
        extra.extend(data);
    }
    let new_name = name.map_or(&record[46..name_end], str::as_bytes);
    let mut out = record[..46].to_vec();
    if name.is_some_and(|n| !n.is_ascii()) {
        out[9] |= 0x08; // the name is UTF-8
    }
    if offset >= MAX32 && u16_at(&out, 6) & 0xFF < 45 {
        out[6] = 45;
    }
    out[28..30].copy_from_slice(&(new_name.len() as u16).to_le_bytes());
    out[30..32].copy_from_slice(&(extra.len() as u16).to_le_bytes());
    out[34..36].copy_from_slice(&(disk.min(0xFFFE) as u16).to_le_bytes());
    out[42..46].copy_from_slice(&(offset.min(MAX32) as u32).to_le_bytes());
    out.extend(new_name);
    out.extend(extra);
    out.extend(&record[extra_end..]);
    out
}

/// The end records: `table` and `here` are (piece, offset) of the table of contents and of the
/// records themselves; `on_last` is how many entries are listed in the last piece.
#[allow(clippy::too_many_arguments)]
fn end_records(out: &mut Vec<u8>, count: u64, on_last: u64, size: u64, table: (u32, u64), here: (u32, u64), last: u32, comment: &[u8]) {
    if count >= 0xFFFF || size >= MAX32 || table.1 >= MAX32 {
        out.extend(END64.to_le_bytes());
        out.extend(44u64.to_le_bytes());
        out.extend(45u16.to_le_bytes());
        out.extend(45u16.to_le_bytes());
        out.extend(last.to_le_bytes());
        out.extend(table.0.to_le_bytes());
        for n in [on_last, count, size, table.1] {
            out.extend(n.to_le_bytes());
        }
        out.extend(END64_LOCATOR.to_le_bytes());
        out.extend(here.0.to_le_bytes());
        out.extend(here.1.to_le_bytes());
        out.extend((last + 1).to_le_bytes());
    }
    out.extend(END.to_le_bytes());
    out.extend((last as u16).to_le_bytes());
    out.extend((table.0 as u16).to_le_bytes());
    out.extend((on_last.min(0xFFFF) as u16).to_le_bytes());
    out.extend((count.min(0xFFFF) as u16).to_le_bytes());
    out.extend((size.min(MAX32) as u32).to_le_bytes());
    out.extend((table.1.min(MAX32) as u32).to_le_bytes());
    out.extend((comment.len() as u16).to_le_bytes());
    out.extend(comment);
}

/// An entry of the new zip: which source, which entry in it, and its new name if that changes.
pub struct Pick {
    pub source: usize,
    pub entry: usize,
    pub name: Option<String>,
}

/// Writes a zip of `picks` to `dest`, in pieces of at most `limit` bytes. `tick` is called with
/// the number of each entry before it is copied, and between blocks of a long one; false stops.
/// Ok(false) when it was stopped (`dest` is as it was).
pub fn write(dest: &Path, sources: &mut [RawZip], picks: &[Pick], limit: Option<u64>, tick: &mut dyn FnMut(usize) -> bool) -> io::Result<bool> {
    let comment = sources.first().map(|s| s.comment.clone()).unwrap_or_default();
    let raw = |s: &[RawZip], p: &Pick| s[p.source].entries[p.entry].clone();
    let whole: u64 = picks.iter().map(|p| raw(sources, p)).map(|e| e.end - e.start + e.record.len() as u64).sum::<u64>() + 200 + comment.len() as u64;
    let limit = limit.filter(|&l| l < whole);
    let mut out = Splitter::create(dest, Naming::Zip, limit)?;
    if limit.is_some() {
        out.write_all(&SPLIT.to_le_bytes())?;
    }
    let mut records = Vec::new();
    for (n, pick) in picks.iter().enumerate() {
        if !tick(n) {
            return Ok(false);
        }
        let e = raw(sources, pick);
        let v = &mut sources[pick.source].volumes;
        let head = v.read_at(e.start, 30)?;
        if u32_at(&head, 0) != LOCAL {
            return Err(bad("wrong offsets"));
        }
        let (name_len, extra_len) = (u16_at(&head, 26) as usize, u16_at(&head, 28) as usize);
        let rest = v.read_at(e.start + 30, name_len + extra_len)?;
        let mut head = head;
        let name = match &pick.name {
            Some(new) => {
                head[26..28].copy_from_slice(&(new.len() as u16).to_le_bytes());
                if !new.is_ascii() {
                    head[7] |= 0x08;
                }
                new.as_bytes()
            }
            None => &rest[..name_len],
        };
        // A header is never cut in two.
        out.keep_together((30 + name.len() + extra_len) as u64)?;
        let (disk, offset) = out.place();
        records.push(relocated(&e.record, pick.name.as_deref(), disk as u32, offset));
        out.write_all(&head)?;
        out.write_all(name)?;
        out.write_all(&rest[name_len..])?;
        let from = e.start + 30 + (name_len + extra_len) as u64;
        v.seek(SeekFrom::Start(from))?;
        let mut left = e.end.checked_sub(from).ok_or_else(|| bad("wrong offsets"))?;
        let mut buf = vec![0; 1 << 18];
        while left > 0 {
            let want = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
            let got = v.read(&mut buf[..want])?;
            if got == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            out.write_all(&buf[..got])?;
            left -= got as u64;
            if !tick(n) {
                return Ok(false);
            }
        }
    }
    let mut table = None;
    let mut on_last = (0, 0u64); // (piece, records in it)
    let size = records.iter().map(|r| r.len() as u64).sum();
    for r in &records {
        out.keep_together(r.len() as u64)?;
        let place = out.place();
        table.get_or_insert(place);
        on_last = if on_last.0 == place.0 { (place.0, on_last.1 + 1) } else { (place.0, 1) };
        out.write_all(r)?;
    }
    out.keep_together(98 + comment.len() as u64)?;
    let here = out.place();
    let table = table.unwrap_or(here);
    let on_last = if on_last.0 == here.0 { on_last.1 } else { 0 };
    let mut end = Vec::new();
    end_records(&mut end, records.len() as u64, on_last, size, (table.0 as u32, table.1), (here.0 as u32, here.1), here.0 as u32, &comment);
    out.write_all(&end)?;
    out.finish()?;
    Ok(true)
}
