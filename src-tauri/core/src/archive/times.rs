//! Dates in archives. Zips keep the local wall-clock time without a zone, so `modified` of an
//! archive's items is that wall-clock time encoded as if it were UTC; 7z and RAR 5 keep UTC and
//! are converted. Summer time is that of the date itself, as the file lists show it.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Zip date/time as milliseconds, treating the wall-clock time as UTC.
pub fn naive_ms(dt: zip::DateTime) -> i64 {
    civil_ms([dt.year() as i64, dt.month() as i64, dt.day() as i64, dt.hour() as i64, dt.minute() as i64, dt.second() as i64])
}

/// [year, month, day, hour, minute, second] as ms since 1970 (Howard Hinnant's algorithm).
pub fn civil_ms([y, m, d, hour, min, sec]: [i64; 6]) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    (days * 86_400 + hour * 3600 + min * 60 + sec) * 1000
}

fn unix_ms(t: SystemTime) -> i64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_millis() as i64,
        Err(e) => -(e.duration().as_millis() as i64),
    }
}

fn from_unix_ms(ms: i64) -> SystemTime {
    let d = Duration::from_millis(ms.unsigned_abs());
    if ms < 0 { UNIX_EPOCH - d } else { UNIX_EPOCH + d }
}

/// The local wall-clock time of `t`.
pub fn wall_ms(t: SystemTime) -> i64 {
    let ms = unix_ms(t);
    ms + zone::offset_at_utc(ms).unwrap_or(0)
}

/// The moment a wall-clock time stands for.
pub fn from_wall_ms(wall: i64) -> SystemTime {
    from_unix_ms(zone::utc_of_wall(wall).unwrap_or(wall))
}

/// `t` as a zip stores it; None before 1980 and after 2107.
pub fn zip_time(t: SystemTime) -> Option<zip::DateTime> {
    let secs = wall_ms(t).rem_euclid(86_400_000) / 1000;
    let [year, month, day] = civil_date(wall_ms(t).div_euclid(86_400_000));
    zip::DateTime::from_date_and_time(u16::try_from(year).ok()?, month as u8, day as u8, (secs / 3600) as u8, (secs / 60 % 60) as u8, (secs % 60) as u8).ok()
}

/// Days since 1970 to [year, month, day] (the inverse of `civil_ms`).
pub fn civil_date(days: i64) -> [i64; 3] {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    [yoe + era * 400 + i64::from(month <= 2), month, day]
}

#[cfg(windows)]
mod zone {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime, TzSpecificLocalTimeToSystemTime};

    /// 100 ns steps from 1601 to 1970.
    const TO_1970: i64 = 116_444_736_000_000_000;

    fn split(ms: i64) -> Option<SYSTEMTIME> {
        let ticks = ms.checked_mul(10_000)?.checked_add(TO_1970).filter(|&t| t >= 0)? as u64;
        let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
        let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
        (unsafe { FileTimeToSystemTime(&ft, &mut st) } != 0).then_some(st)
    }

    fn join(st: &SYSTEMTIME) -> Option<i64> {
        let mut ft = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        (unsafe { SystemTimeToFileTime(st, &mut ft) } != 0)
            .then(|| (((ft.dwHighDateTime as i64) << 32 | ft.dwLowDateTime as i64) - TO_1970) / 10_000)
    }

    pub fn offset_at_utc(ms: i64) -> Option<i64> {
        let utc = split(ms)?;
        let mut local: SYSTEMTIME = unsafe { std::mem::zeroed() };
        (unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) } != 0).then_some(())?;
        Some(join(&local)? - join(&utc)?)
    }

    pub fn utc_of_wall(wall: i64) -> Option<i64> {
        let local = split(wall)?;
        let mut utc: SYSTEMTIME = unsafe { std::mem::zeroed() };
        (unsafe { TzSpecificLocalTimeToSystemTime(std::ptr::null(), &local, &mut utc) } != 0).then_some(())?;
        Some(join(&utc)? + wall.rem_euclid(1000) - join(&utc)?.rem_euclid(1000))
    }
}

/// macOS and Linux: the C library's time zone rules.
#[cfg(unix)]
mod zone {
    /// How far local time is ahead of UTC at the moment `ms`, in milliseconds.
    pub fn offset_at_utc(ms: i64) -> Option<i64> {
        let secs = ms.div_euclid(1000) as libc::time_t;
        // SAFETY: `tm` is plain numbers (and a pointer the call sets); all zero is valid.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        // SAFETY: both pointers are to locals; localtime_r fills `tm` or returns null.
        if unsafe { libc::localtime_r(&secs, &mut tm) }.is_null() {
            return None;
        }
        Some(tm.tm_gmtoff as i64 * 1000)
    }

    /// The moment at which the local clock shows `wall` (milliseconds, written as if UTC).
    pub fn utc_of_wall(wall: i64) -> Option<i64> {
        let secs = wall.div_euclid(1000) as libc::time_t;
        // SAFETY: as above.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        // SAFETY: gmtime_r splits the number into date fields in `tm`, or returns null.
        if unsafe { libc::gmtime_r(&secs, &mut tm) }.is_null() {
            return None;
        }
        tm.tm_isdst = -1; // let the rules say whether summer time applies
        // SAFETY: mktime reads the fields as local time and gives the moment, or -1.
        let utc = unsafe { libc::mktime(&mut tm) };
        (utc != -1).then(|| utc as i64 * 1000 + wall.rem_euclid(1000))
    }
}

#[cfg(not(any(windows, unix)))]
mod zone {
    pub fn offset_at_utc(_ms: i64) -> Option<i64> {
        None
    }
    pub fn utc_of_wall(_wall: i64) -> Option<i64> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_go_there_and_back_in_winter_and_summer() {
        for ms in [1_709_649_000_000i64, 1_720_000_000_000, 1_000_000_000_000] {
            let t = from_unix_ms(ms);
            assert_eq!(from_wall_ms(wall_ms(t)), t);
            let z = zip_time(t).unwrap();
            assert_eq!(naive_ms(z), wall_ms(t) / 2000 * 2000, "zips count in steps of two seconds");
        }
        assert_eq!(civil_ms([2024, 3, 5, 14, 30, 0]), 1_709_649_000_000);
        assert!(zip_time(from_unix_ms(0)).is_none());
    }
}
