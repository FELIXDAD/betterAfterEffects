//! When something happened, as the panels write it: on this computer's clock.

use std::fmt::Display;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bae_ui::i18n::{Lang, lang};
use chrono::{DateTime, Local, TimeZone};

/// As AE writes it (the Render Queue's Started, the Project panel's Date):
/// `2026/12/24, 18:28:50`, in English `12/24/2026, 6:28:50 PM`. Nothing for a time no
/// calendar has.
pub fn moment(time: SystemTime) -> String {
    local(time).map_or_else(String::new, |t| moment_of(&t, lang()))
}

fn moment_of<Tz: TimeZone<Offset: Display>>(time: &DateTime<Tz>, lang: Lang) -> String {
    let format = match lang {
        Lang::Zh => "%Y/%-m/%-d, %H:%M:%S",
        Lang::En => "%-m/%-d/%Y, %-I:%M:%S %p",
    };
    time.format(format).to_string()
}

/// `2026-12-24 18:28`.
pub fn minute(time: SystemTime) -> String {
    local(time).map_or_else(String::new, |t| t.format("%Y-%m-%d %H:%M").to_string())
}

/// `2026-12-24`.
pub fn day(time: SystemTime) -> String {
    local(time).map_or_else(String::new, |t| t.format("%Y-%m-%d").to_string())
}

/// `time` on this computer's clock, from 1970 to the year 9999: a project can name any
/// time, and the system's calendar does not go as far as numbers do.
fn local(time: SystemTime) -> Option<DateTime<Local>> {
    const END: Duration = Duration::from_secs(253_370_764_800);
    let since = time.duration_since(UNIX_EPOCH).ok().filter(|d| *d < END)?;
    let millis = i64::try_from(since.as_millis()).ok()?;
    Local.timestamp_millis_opt(millis).single()
}

#[cfg(test)]
mod tests {
    use chrono::FixedOffset;

    use super::*;

    #[test]
    fn a_moment_reads_as_in_ae() {
        let zone = FixedOffset::east_opt(3600).unwrap();
        let at = |secs| zone.timestamp_opt(secs, 0).single().unwrap();
        // 2026-12-24 17:25:16 UTC, an hour later in Milan.
        let evening = at(1_798_133_116);
        assert_eq!(moment_of(&evening, Lang::Zh), "2026/12/24, 18:25:16");
        assert_eq!(moment_of(&evening, Lang::En), "12/24/2026, 6:25:16 PM");
        let night = at(1_767_571_504);
        assert_eq!(moment_of(&night, Lang::Zh), "2026/1/5, 01:05:04");
        assert_eq!(moment_of(&night, Lang::En), "1/5/2026, 1:05:04 AM");
    }

    #[test]
    fn times_are_those_of_this_computer() {
        let time = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let here = DateTime::<Local>::from(time);
        assert_eq!(moment(time), moment_of(&here, lang()));
        assert_eq!(minute(time), here.format("%Y-%m-%d %H:%M").to_string());
        assert_eq!(day(time), here.format("%Y-%m-%d").to_string());
    }

    #[test]
    fn a_time_no_calendar_has_is_nothing() {
        let far = UNIX_EPOCH.checked_add(Duration::from_millis(1 << 52));
        let before = UNIX_EPOCH.checked_sub(Duration::from_secs(1 << 40));
        for time in [far, before].into_iter().flatten() {
            assert_eq!(moment(time), "");
            assert_eq!(minute(time), "");
        }
    }
}
