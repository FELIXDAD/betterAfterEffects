//! Date arithmetic (ES3 15.9.1) and the local time zone from the system.

pub const MS_PER_DAY: f64 = 86_400_000.0;

pub fn day(t: f64) -> f64 {
    (t / MS_PER_DAY).floor()
}

pub fn time_within_day(t: f64) -> f64 {
    t.rem_euclid(MS_PER_DAY)
}

fn days_in_year(y: f64) -> f64 {
    if y % 4.0 != 0.0 || (y % 100.0 == 0.0 && y % 400.0 != 0.0) {
        365.0
    } else {
        366.0
    }
}

fn day_from_year(y: f64) -> f64 {
    365.0 * (y - 1970.0) + ((y - 1969.0) / 4.0).floor() - ((y - 1901.0) / 100.0).floor()
        + ((y - 1601.0) / 400.0).floor()
}

pub fn year_from_time(t: f64) -> f64 {
    let d = day(t);
    let mut y = (d / 365.2425).floor() + 1970.0;
    while day_from_year(y) > d {
        y -= 1.0;
    }
    while day_from_year(y + 1.0) <= d {
        y += 1.0;
    }
    y
}

fn in_leap_year(t: f64) -> bool {
    days_in_year(year_from_time(t)) == 366.0
}

/// Days before each month's first day (non-leap year).
const MONTH_START: [f64; 13] = [
    0.0, 31.0, 59.0, 90.0, 120.0, 151.0, 181.0, 212.0, 243.0, 273.0, 304.0, 334.0, 365.0,
];

fn month_start(m: usize, leap: bool) -> f64 {
    MONTH_START[m] + if leap && m >= 2 { 1.0 } else { 0.0 }
}

pub fn month_from_time(t: f64) -> f64 {
    let in_year = day(t) - day_from_year(year_from_time(t));
    let leap = in_leap_year(t);
    (0..12)
        .find(|&m| in_year < month_start(m + 1, leap))
        .unwrap_or(11) as f64
}

pub fn date_from_time(t: f64) -> f64 {
    let in_year = day(t) - day_from_year(year_from_time(t));
    let m = month_from_time(t) as usize;
    in_year - month_start(m, in_leap_year(t)) + 1.0
}

pub fn week_day(t: f64) -> f64 {
    (day(t) + 4.0).rem_euclid(7.0)
}

pub fn hour_from_time(t: f64) -> f64 {
    (t / 3_600_000.0).floor().rem_euclid(24.0)
}

pub fn min_from_time(t: f64) -> f64 {
    (t / 60_000.0).floor().rem_euclid(60.0)
}

pub fn sec_from_time(t: f64) -> f64 {
    (t / 1000.0).floor().rem_euclid(60.0)
}

pub fn ms_from_time(t: f64) -> f64 {
    t.rem_euclid(1000.0)
}

fn to_integer(n: f64) -> f64 {
    if n.is_nan() { 0.0 } else { n.trunc() }
}

pub fn make_time(h: f64, m: f64, s: f64, ms: f64) -> f64 {
    if !(h.is_finite() && m.is_finite() && s.is_finite() && ms.is_finite()) {
        return f64::NAN;
    }
    to_integer(h) * 3_600_000.0 + to_integer(m) * 60_000.0 + to_integer(s) * 1000.0 + to_integer(ms)
}

pub fn make_day(year: f64, month: f64, date: f64) -> f64 {
    if !(year.is_finite() && month.is_finite() && date.is_finite()) {
        return f64::NAN;
    }
    let (year, month, date) = (to_integer(year), to_integer(month), to_integer(date));
    let y = year + (month / 12.0).floor();
    let m = month.rem_euclid(12.0) as usize;
    if y.abs() > 400_000.0 {
        return f64::NAN;
    }
    let leap = days_in_year(y) == 366.0;
    day_from_year(y) + month_start(m, leap) + date - 1.0
}

pub fn make_date(day: f64, time: f64) -> f64 {
    if !(day.is_finite() && time.is_finite()) {
        return f64::NAN;
    }
    day * MS_PER_DAY + time
}

pub fn time_clip(t: f64) -> f64 {
    if !t.is_finite() || t.abs() > 8.64e15 {
        return f64::NAN;
    }
    to_integer(t) + 0.0
}

/// The local time zone's offset from UTC at UTC time `t` (ms; daylight
/// saving included), as the system has it.
pub fn local_offset(t: f64) -> f64 {
    // The system tables cover a limited range of years: outside it, a year
    // with the same leap-ness and first weekday stands in (ES5 15.9.1.8).
    let (lo, hi) = (-2_208_988_800_000.0, 4_102_444_800_000.0); // 1900 .. 2100
    let t = if (lo..hi).contains(&t) {
        t
    } else {
        let y = year_from_time(t);
        let leap = days_in_year(y) == 366.0;
        let first = week_day(make_date(day_from_year(y), 0.0));
        let stand_in = (1970..2038)
            .map(f64::from)
            .find(|&c| {
                (days_in_year(c) == 366.0) == leap
                    && week_day(make_date(day_from_year(c), 0.0)) == first
            })
            .unwrap_or(1970.0);
        t - day_from_year(y) * MS_PER_DAY + day_from_year(stand_in) * MS_PER_DAY
    };
    system_offset_seconds((t / 1000.0).floor() as i64) as f64 * 1000.0
}

#[cfg(unix)]
fn system_offset_seconds(t: i64) -> i64 {
    // SAFETY: `localtime_r` writes into the `tm` we pass and keeps no
    // pointer to it.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let secs = t as libc::time_t;
        if libc::localtime_r(&secs, &mut tm).is_null() {
            return 0;
        }
        tm.tm_gmtoff as i64
    }
}

#[cfg(windows)]
fn system_offset_seconds(t: i64) -> i64 {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{
        FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
    };
    // FILETIME: 100 ns since 1601-01-01.
    let ticks = (t + 11_644_473_600) as u64 * 10_000_000;
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    // SAFETY: plain conversions between structs we own.
    unsafe {
        let mut utc: SYSTEMTIME = std::mem::zeroed();
        let mut local: SYSTEMTIME = std::mem::zeroed();
        let mut local_ft: FILETIME = std::mem::zeroed();
        if FileTimeToSystemTime(&ft, &mut utc) == 0
            || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) == 0
            || SystemTimeToFileTime(&local, &mut local_ft) == 0
        {
            return 0;
        }
        let local_ticks =
            (u64::from(local_ft.dwHighDateTime) << 32) | u64::from(local_ft.dwLowDateTime);
        (local_ticks as i64 - ticks as i64) / 10_000_000
    }
}

/// UTC time of local time `t`.
pub fn utc_from_local(t: f64) -> f64 {
    let guess = t - local_offset(t);
    t - local_offset(guess)
}

pub fn local_from_utc(t: f64) -> f64 {
    t + local_offset(t)
}

// ---------------------------------------------------------------- text

const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

fn short(name: &str) -> &str {
    &name[..3]
}

/// `±hhmm` of an offset in ms.
fn zone(offset: f64) -> String {
    let minutes = (offset / 60_000.0) as i64;
    let sign = if minutes < 0 { '-' } else { '+' };
    format!("{sign}{:02}{:02}", minutes.abs() / 60, minutes.abs() % 60)
}

fn year_text(y: f64) -> String {
    format!("{:04}", y as i64)
}

fn date_part(t: f64) -> String {
    format!(
        "{} {} {:02} {}",
        short(DAYS[week_day(t) as usize]),
        short(MONTHS[month_from_time(t) as usize]),
        date_from_time(t) as i64,
        year_text(year_from_time(t))
    )
}

fn clock(t: f64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        hour_from_time(t) as i64,
        min_from_time(t) as i64,
        sec_from_time(t) as i64
    )
}

macro_rules! valid {
    ($t:expr) => {
        if $t.is_nan() {
            return "Invalid Date".into();
        }
    };
}

/// `Thu Jan 02 2020 03:04:05 GMT-0800`
pub fn to_string(t: f64) -> String {
    valid!(t);
    let local = local_from_utc(t);
    format!(
        "{} {} GMT{}",
        date_part(local),
        clock(local),
        zone(local - t)
    )
}

pub fn to_date_string(t: f64) -> String {
    valid!(t);
    date_part(local_from_utc(t))
}

pub fn to_time_string(t: f64) -> String {
    valid!(t);
    let local = local_from_utc(t);
    format!("{} GMT{}", clock(local), zone(local - t))
}

pub fn to_locale_string(t: f64) -> String {
    to_string(t)
}

pub fn to_locale_date_string(t: f64) -> String {
    to_date_string(t)
}

pub fn to_locale_time_string(t: f64) -> String {
    to_time_string(t)
}

/// `Thursday, 02 Jan 2020 00:00:00 GMT`
pub fn to_utc_string(t: f64) -> String {
    valid!(t);
    format!(
        "{}, {:02} {} {} {} GMT",
        DAYS[week_day(t) as usize],
        date_from_time(t) as i64,
        short(MONTHS[month_from_time(t) as usize]),
        year_text(year_from_time(t)),
        clock(t)
    )
}

/// `Date.parse`: the text forms dates print in and the usual hand-written
/// ones (`Jan 2, 2020 10:20`, `2020/01/02`, `1/2/2020 3:04 PM`), local
/// time unless a zone is given; NaN otherwise.
pub fn parse(text: &str) -> f64 {
    parse_fields(text).unwrap_or(f64::NAN)
}

fn parse_fields(text: &str) -> Option<f64> {
    let mut year = None;
    let mut month = None;
    let mut date = None;
    let mut time: Option<(f64, f64, f64)> = None;
    let mut offset: Option<f64> = None;
    let mut pm: Option<bool> = None;
    let mut numbers: Vec<f64> = Vec::new();
    let lower = text.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(c) = rest.chars().next() {
        if c.is_ascii_whitespace() || c == ',' {
            rest = &rest[1..];
        } else if c.is_ascii_digit() {
            let end = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            let n: f64 = rest[..end].parse().ok()?;
            rest = &rest[end..];
            if rest.starts_with(':') {
                // h:mm[:ss]
                let mut parts = vec![n];
                while let Some(r) = rest.strip_prefix(':') {
                    let end = r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len());
                    parts.push(r[..end].parse().ok()?);
                    rest = &r[end..];
                }
                time = Some((parts[0], parts[1], parts.get(2).copied().unwrap_or(0.0)));
            } else if let Some(r) = rest.strip_prefix('/') {
                // m/d/y or y/m/d
                let mut parts = vec![n];
                let mut r = r;
                loop {
                    let end = r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len());
                    parts.push(r[..end].parse().ok()?);
                    r = &r[end..];
                    match r.strip_prefix('/') {
                        Some(next) => r = next,
                        None => break,
                    }
                }
                rest = r;
                if parts.len() != 3 {
                    return None;
                }
                if parts[0] > 31.0 {
                    (year, month, date) = (Some(parts[0]), Some(parts[1] - 1.0), Some(parts[2]));
                } else {
                    (month, date, year) = (Some(parts[0] - 1.0), Some(parts[1]), Some(parts[2]));
                }
            } else {
                numbers.push(n);
            }
        } else if c == '+' || c == '-' {
            // A zone offset after GMT/UTC or a time: ±hhmm.
            let sign = if c == '-' { -1.0 } else { 1.0 };
            let r = &rest[1..];
            let end = r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len());
            let n: f64 = r[..end].parse().ok()?;
            rest = &r[end..];
            let minutes = if end > 2 {
                (n / 100.0).trunc() * 60.0 + n % 100.0
            } else {
                n * 60.0
            };
            offset = Some(sign * minutes * 60_000.0);
        } else if c.is_ascii_alphabetic() {
            let end = rest
                .find(|c: char| !c.is_ascii_alphabetic())
                .unwrap_or(rest.len());
            let word = &rest[..end];
            rest = &rest[end..];
            match word {
                "am" | "a" => pm = Some(false),
                "pm" | "p" => pm = Some(true),
                "gmt" | "utc" | "ut" | "z" => offset = Some(offset.unwrap_or(0.0)),
                _ => {
                    if let Some(m) = MONTHS
                        .iter()
                        .position(|m| word.len() >= 3 && m.to_ascii_lowercase().starts_with(word))
                    {
                        month = Some(m as f64);
                    } else if !DAYS
                        .iter()
                        .any(|d| word.len() >= 3 && d.to_ascii_lowercase().starts_with(word))
                    {
                        return None;
                    }
                }
            }
        } else if c == '(' {
            // A zone name in parentheses.
            let end = rest.find(')')?;
            rest = &rest[end + 1..];
        } else {
            return None;
        }
    }
    // Loose numbers: the date and the year around a month name.
    for n in numbers {
        if date.is_none() && month.is_some() && n <= 31.0 && year.is_none() {
            date = Some(n);
        } else if year.is_none() {
            year = Some(n);
        } else if date.is_none() {
            date = Some(n);
        } else {
            return None;
        }
    }
    let (year, month, date) = (year?, month?, date.unwrap_or(1.0));
    let year = if year < 100.0 { 1900.0 + year } else { year };
    let (mut h, m, s) = time.unwrap_or((0.0, 0.0, 0.0));
    match pm {
        Some(true) if h < 12.0 => h += 12.0,
        Some(false) if h == 12.0 => h = 0.0,
        _ => {}
    }
    let t = make_date(make_day(year, month, date), make_time(h, m, s, 0.0));
    let t = match offset {
        Some(o) => t - o,
        None => utc_from_local(t),
    };
    Some(time_clip(t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_arithmetic() {
        let t = make_date(make_day(2020.0, 0.0, 2.0), make_time(3.0, 4.0, 5.0, 6.0));
        assert_eq!(t, 1_577_934_245_006.0);
        assert_eq!(year_from_time(t), 2020.0);
        assert_eq!(month_from_time(t), 0.0);
        assert_eq!(date_from_time(t), 2.0);
        assert_eq!(week_day(t), 4.0);
        assert_eq!(
            (
                hour_from_time(t),
                min_from_time(t),
                sec_from_time(t),
                ms_from_time(t)
            ),
            (3.0, 4.0, 5.0, 6.0)
        );
        // Month overflow and leap days.
        let t = make_date(make_day(2020.0, 13.0, 1.0), 0.0);
        assert_eq!((year_from_time(t), month_from_time(t)), (2021.0, 1.0));
        let t = make_date(make_day(2020.0, 1.0, 29.0), 0.0);
        assert_eq!((month_from_time(t), date_from_time(t)), (1.0, 29.0));
        // Before 1970.
        assert_eq!(year_from_time(-1.0), 1969.0);
        assert_eq!(date_from_time(-1.0), 31.0);
        assert!(time_clip(8.64e15 + 1.0).is_nan());
    }

    #[test]
    fn local_time_round_trips() {
        for t in [0.0, 1_577_934_245_006.0, 1_593_604_800_000.0, -5e12, 3e14] {
            let local = local_from_utc(t);
            assert_eq!(utc_from_local(local), t, "{t}");
        }
    }
}
