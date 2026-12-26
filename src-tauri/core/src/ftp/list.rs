//! What servers answer to MLSD (RFC 3659) and LIST. LIST has no standard: this reads the two
//! forms in use, `ls -l` and the one of DOS and IIS.

use crate::archive::times::{civil_date, civil_ms, from_wall_ms};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub is_dir: bool,
    /// A symbolic link: whether it leads to a folder isn't known from the listing.
    pub link: bool,
    pub size: u64,
    /// Milliseconds since 1970 (UTC).
    pub modified: Option<i64>,
}

/// One line of MLSD: `type=file;size=12;modify=20261222101500; name`. None for `.` and `..`.
pub fn mlsd_line(line: &str) -> Option<Item> {
    let (facts, name) = line.split_once(' ')?;
    let mut item = Item { name: name.to_string(), is_dir: false, link: false, size: 0, modified: None };
    for fact in facts.split(';') {
        let Some((key, value)) = fact.split_once('=') else { continue };
        match key.to_ascii_lowercase().as_str() {
            "type" => match value.to_ascii_lowercase().as_str() {
                "cdir" | "pdir" => return None,
                "dir" => item.is_dir = true,
                v if v.contains("slink") || v.contains("symlink") => item.link = true,
                _ => {}
            },
            "size" => item.size = value.parse().unwrap_or(0),
            "modify" => item.modified = stamp(value),
            _ => {}
        }
    }
    usable(item)
}

/// `20261222101500(.123)`, as MLSD and MDTM give it: UTC.
pub fn stamp(text: &str) -> Option<i64> {
    let n = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    Some(civil_ms([n(0, 4)?, n(4, 6)?, n(6, 8)?, n(8, 10)?, n(10, 12)?, n(12, 14)?]))
}

/// `ms` in that form, for MFMT.
pub fn to_stamp(ms: i64) -> String {
    let [y, m, d] = civil_date(ms.div_euclid(86_400_000));
    let s = ms.rem_euclid(86_400_000) / 1000;
    format!("{y:04}{m:02}{d:02}{:02}{:02}{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn usable(item: Item) -> Option<Item> {
    (!matches!(item.name.as_str(), "" | "." | "..") && !item.name.contains(['/', '\\'])).then_some(item)
}

/// One line of LIST, or None for a line that is no item ("total 12"). `now`: this PC's
/// wall-clock time in ms, to find the year of dates without one. The times are the server's own,
/// whose zone isn't told: they are read as this PC's.
pub fn list_line(line: &str, now: i64) -> Option<Item> {
    let line = line.trim_end();
    if line.as_bytes().first()?.is_ascii_digit() {
        return dos_line(line);
    }
    unix_line(line, now)
}

/// A wall-clock time of this PC as ms since 1970 (UTC).
fn moment(wall: i64) -> Option<i64> {
    let t = from_wall_ms(wall);
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => Some(d.as_millis() as i64),
        Err(e) => Some(-(e.duration().as_millis() as i64)),
    }
}

/// The next word of `rest` and what follows it.
fn word(rest: &str) -> Option<(&str, &str)> {
    let rest = rest.trim_start();
    let end = rest.find(' ').unwrap_or(rest.len());
    (end > 0).then(|| (&rest[..end], &rest[end..]))
}

/// `12-22-26  10:39AM       <DIR>          pub` or `2026-12-22 10:39 1234 a.txt`.
fn dos_line(line: &str) -> Option<Item> {
    let (date, rest) = word(line)?;
    let (time, rest) = word(rest)?;
    let (size, rest) = word(rest)?;
    let name = rest.trim_start();
    let d: Vec<i64> = date.split(['-', '/']).map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let [a, b, c] = d[..] else { return None };
    let (y, m, day) = if a > 31 { (a, b, c) } else { (if c < 70 { 2000 + c } else if c < 100 { 1900 + c } else { c }, a, b) };
    let clock = time.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let (h, min) = clock.split_once(':')?;
    let (mut h, min): (i64, i64) = (h.parse().ok()?, min.get(..2)?.parse().ok()?);
    match time[clock.len()..].to_ascii_uppercase().as_str() {
        "PM" if h < 12 => h += 12,
        "AM" if h == 12 => h = 0,
        _ => {}
    }
    let is_dir = size.eq_ignore_ascii_case("<dir>");
    let size = if is_dir { 0 } else { size.replace([',', '.'], "").parse().ok()? };
    usable(Item { name: name.to_string(), is_dir, link: false, size, modified: moment(civil_ms([y, m, day, h, min, 0])) })
}

/// `-rw-r--r--   1 owner group   1234 Dec 22 10:39 a name.txt` (owner or group may be missing).
fn unix_line(line: &str, now: i64) -> Option<Item> {
    let kind = line.chars().next()?;
    if !matches!(kind, '-' | 'd' | 'l') || line.len() < 10 {
        return None;
    }
    let (_, mut rest) = word(line)?;
    // The date is the first month that has the size before it and a day after it (an owner may
    // be called May).
    let mut size = None;
    let (month, day, after) = loop {
        let (w, next) = word(rest)?;
        let month = MONTHS.iter().position(|m| m.eq_ignore_ascii_case(w));
        if let (Some(m), Some(_), Some((d, after))) = (month, size, word(next)) {
            if let Ok(d) = d.parse::<i64>() {
                break (m as i64 + 1, d, after);
            }
        }
        size = w.parse::<u64>().ok();
        rest = next;
    };
    let (when, after) = word(after)?;
    let wall = match when.split_once(':') {
        Some((h, m)) => {
            // The last such date: "a year ago or less", with a day of room for other time zones.
            let year = civil_date(now.div_euclid(86_400_000))[0];
            let at = |y| civil_ms([y, month, day, h.parse().unwrap_or(0), m.parse().unwrap_or(0), 0]);
            if at(year) > now + 86_400_000 { at(year - 1) } else { at(year) }
        }
        None => civil_ms([when.parse().ok()?, month, day, 0, 0, 0]),
    };
    // One space, then the name, which may begin with spaces of its own.
    let mut name = after.strip_prefix(' ')?;
    if kind == 'l' {
        name = name.split(" -> ").next()?;
    }
    usable(Item { name: name.to_string(), is_dir: kind == 'd', link: kind == 'l', size: if kind == 'd' { 0 } else { size? }, modified: moment(wall) })
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_797_935_940_000; // 2026-12-22 10:39

    fn wall(y: i64, m: i64, d: i64, h: i64, min: i64) -> Option<i64> {
        moment(civil_ms([y, m, d, h, min, 0]))
    }

    #[test]
    fn mlsd() {
        let i = mlsd_line("Type=file;Size=12;Modify=20261222101500.5;UNIX.mode=0644; a b;c.txt").unwrap();
        assert_eq!((i.name.as_str(), i.is_dir, i.size, i.modified), ("a b;c.txt", false, 12, stamp("20261222101500")));
        assert!(mlsd_line("type=dir; sub").unwrap().is_dir);
        assert!(mlsd_line("type=OS.unix=slink:/x; ln").unwrap().link);
        for no in ["type=cdir; .", "type=pdir; ..", "type=file; ../evil", "type=file; a\\b", "nonsense"] {
            assert_eq!(mlsd_line(no), None, "{no}");
        }
        assert_eq!(to_stamp(stamp("20260301000059").unwrap()), "20260301000059");
    }

    #[test]
    fn unix() {
        let i = list_line("-rw-r--r--   1 me  users   1234 Dec 22 09:05 a  name.txt", NOW).unwrap();
        assert_eq!((i.name.as_str(), i.size, i.modified), ("a  name.txt", 1234, wall(2026, 12, 22, 9, 5)));
        let i = list_line("drwxr-xr-x 2 0 Dec 23 23:00 later", NOW).unwrap(); // no owner; not in the future
        assert_eq!((i.is_dir, i.modified), (true, wall(2025, 12, 23, 23, 0)));
        let i = list_line("-rw-r--r-- 1 may may 5 Mar  3  2019  lead", NOW).unwrap(); // names like months
        assert_eq!((i.name.as_str(), i.size, i.modified), (" lead", 5, wall(2019, 3, 3, 0, 0)));
        let i = list_line("lrwxrwxrwx 1 r r 9 Jan  1  2020 ln -> /etc/x", NOW).unwrap();
        assert_eq!((i.name.as_str(), i.link), ("ln", true));
        assert_eq!(list_line("total 12", NOW), None);
        assert_eq!(list_line("drwxr-xr-x 2 a b 0 Dec 22 09:05 ..", NOW), None);
    }

    #[test]
    fn dos() {
        let i = list_line("12-22-26  12:39AM       <DIR>          my pub", NOW).unwrap();
        assert_eq!((i.name.as_str(), i.is_dir, i.modified), ("my pub", true, wall(2026, 12, 22, 0, 39)));
        let i = list_line("01-02-2020  01:05PM            1,234 a.txt", NOW).unwrap();
        assert_eq!((i.size, i.modified), (1234, wall(2020, 1, 2, 13, 5)));
        assert_eq!(list_line("2026-12-01 23:15 7 x", NOW).unwrap().modified, wall(2026, 12, 1, 23, 15));
    }
}
