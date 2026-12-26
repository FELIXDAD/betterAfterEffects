//! Times as Premiere writes them.

use bae_model::{FrameRate, Time};
use bae_ui::widgets::{TimeDisplay, TimeFormat, supports_drop_frame};

/// Hours with two digits, and semicolons where the count leaves numbers out so that it keeps
/// up with the clock (29.97 and 59.94 frames a second).
pub(crate) fn timecode(rate: FrameRate, t: Time) -> String {
    let fps = rate.as_f64();
    let format = TimeFormat {
        fps,
        display: TimeDisplay::Timecode,
        drop_frame: supports_drop_frame(fps),
    };
    let text = format.format(rate.time_to_frame(t));
    let (sign, text) = match text.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", text.as_str()),
    };
    let short = text.find([':', ';']) == Some(1);
    format!("{sign}{}{text}", if short { "0" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_digits_and_semicolons() {
        let at = |num: u32, den: u32, frame: i64| {
            let rate = FrameRate { num, den };
            timecode(rate, rate.frame_to_time(frame))
        };
        assert_eq!(at(25, 1, 27 * 25 + 8), "00:00:27:08");
        assert_eq!(at(25, 1, 36_000 * 25), "10:00:00:00");
        assert_eq!(at(25, 1, -5), "-00:00:00:05");
        assert_eq!(at(24_000, 1001, 24), "00:00:01:00");
        // Of the first minute two numbers are left out.
        assert_eq!(at(30_000, 1001, 1799), "00;00;59;29");
        assert_eq!(at(30_000, 1001, 1800), "00;01;00;02");
    }
}
