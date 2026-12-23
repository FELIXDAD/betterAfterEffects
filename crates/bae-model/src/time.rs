//! Time in integer flicks (ARCHITECTURE §4.4).
//!
//! One second is [`Time::FLICKS_PER_SECOND`] = 705,600,000 flicks. Every frame of
//! every common frame rate (23.976, 24, 25, 29.97, 30, 47.952, 48, 50, 59.94, 60,
//! 90, 100, 119.88, 120 …) is an exact integer number of flicks, so frame
//! arithmetic never accumulates floating-point error.

use std::borrow::Cow;
use std::fmt;
use std::ops::{Add, AddAssign, Neg, Sub, SubAssign};

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};

/// A point in time (or a duration) in flicks.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Time(pub i64);

impl Time {
    /// Flicks in one second.
    pub const FLICKS_PER_SECOND: i64 = 705_600_000;
    pub const ZERO: Time = Time(0);
    pub const ONE_SECOND: Time = Time(Self::FLICKS_PER_SECOND);
    /// The earliest representable time (used for open-ended ranges).
    pub const MIN: Time = Time(i64::MIN);
    /// The latest representable time (used for open-ended ranges).
    pub const MAX: Time = Time(i64::MAX);

    #[inline]
    pub const fn from_flicks(flicks: i64) -> Self {
        Time(flicks)
    }

    #[inline]
    pub const fn flicks(self) -> i64 {
        self.0
    }

    /// Nearest time to `seconds` (rounded to the closest flick).
    pub fn from_seconds(seconds: f64) -> Self {
        Time((seconds * Self::FLICKS_PER_SECOND as f64).round() as i64)
    }

    pub fn as_seconds(self) -> f64 {
        self.0 as f64 / Self::FLICKS_PER_SECOND as f64
    }

    pub const fn saturating_add(self, rhs: Time) -> Time {
        Time(self.0.saturating_add(rhs.0))
    }

    pub const fn saturating_sub(self, rhs: Time) -> Time {
        Time(self.0.saturating_sub(rhs.0))
    }
}

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}s", self.as_seconds())
    }
}

// Times stop at the earliest and the latest there is: a number typed much too
// large must not come out at the other end.

impl Add for Time {
    type Output = Time;
    fn add(self, rhs: Time) -> Time {
        self.saturating_add(rhs)
    }
}

impl Sub for Time {
    type Output = Time;
    fn sub(self, rhs: Time) -> Time {
        self.saturating_sub(rhs)
    }
}

impl AddAssign for Time {
    fn add_assign(&mut self, rhs: Time) {
        *self = *self + rhs;
    }
}

impl SubAssign for Time {
    fn sub_assign(&mut self, rhs: Time) {
        *self = *self - rhs;
    }
}

impl Neg for Time {
    type Output = Time;
    fn neg(self) -> Time {
        Time(self.0.saturating_neg())
    }
}

impl JsonSchema for Time {
    fn schema_name() -> Cow<'static, str> {
        "Time".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "integer",
            "description": "Time in flicks (1 second = 705600000 flicks)."
        })
    }
}

/// A rational frame rate, e.g. `30000/1001` for 29.97 fps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct FrameRate {
    pub num: u32,
    pub den: u32,
}

impl FrameRate {
    pub const FPS_23_976: FrameRate = FrameRate::new(24_000, 1001);
    pub const FPS_24: FrameRate = FrameRate::new(24, 1);
    pub const FPS_25: FrameRate = FrameRate::new(25, 1);
    pub const FPS_29_97: FrameRate = FrameRate::new(30_000, 1001);
    pub const FPS_30: FrameRate = FrameRate::new(30, 1);
    pub const FPS_50: FrameRate = FrameRate::new(50, 1);
    pub const FPS_59_94: FrameRate = FrameRate::new(60_000, 1001);
    pub const FPS_60: FrameRate = FrameRate::new(60, 1);
    pub const FPS_120: FrameRate = FrameRate::new(120, 1);

    pub const fn new(num: u32, den: u32) -> Self {
        FrameRate { num, den }
    }

    pub fn as_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    /// Duration of one frame. Exact when the rate divides 705,600,000 (all common rates).
    pub fn frame_duration(self) -> Time {
        Time((Time::FLICKS_PER_SECOND as i128 * self.den as i128 / self.num as i128) as i64)
    }

    /// Whether every frame boundary of this rate is an exact number of flicks.
    pub fn is_exact(self) -> bool {
        self.num != 0
            && (Time::FLICKS_PER_SECOND as i128 * self.den as i128) % self.num as i128 == 0
    }

    /// Start time of `frame`.
    /// Start time of `frame`. Exact for rates that divide 705,600,000 (all common
    /// ones); otherwise rounded up to the next flick so [`FrameRate::time_to_frame`]
    /// maps it back to the same frame.
    pub fn frame_to_time(self, frame: i64) -> Time {
        let n = frame as i128 * Time::FLICKS_PER_SECOND as i128 * self.den as i128;
        let d = self.num as i128;
        // Ceiling division that also works for negative frames.
        let q = n.div_euclid(d) + i128::from(n.rem_euclid(d) != 0);
        Time(q.clamp(i64::MIN.into(), i64::MAX.into()) as i64)
    }

    /// The rational rate for a decimal frame rate as AE reports it: 29.97 → 30000/1001,
    /// 23.976 → 24000/1001, 59.94 → 60000/1001 (also 47.952, 119.88), integers → n/1;
    /// anything else becomes thousandths. Importers use this, then snap times to frames.
    pub fn from_fps(fps: f64) -> FrameRate {
        let rounded = fps.round();
        if (fps - rounded).abs() < 1e-3 && rounded >= 1.0 {
            return FrameRate::new(rounded as u32, 1);
        }
        // NTSC: n * 1000/1001 for n in 24, 30, 48, 60, 120.
        for n in [24u32, 30, 48, 60, 120] {
            if (fps - f64::from(n) * 1000.0 / 1001.0).abs() < 2e-3 {
                return FrameRate::new(n * 1000, 1001);
            }
        }
        FrameRate::new((fps * 1000.0).round().max(1.0) as u32, 1000)
    }

    /// The frame that contains `time` (floor).
    pub fn time_to_frame(self, time: Time) -> i64 {
        let n = time.0 as i128 * self.num as i128;
        let d = Time::FLICKS_PER_SECOND as i128 * self.den as i128;
        n.div_euclid(d) as i64
    }

    /// `time` snapped down to the start of its frame.
    pub fn snap(self, time: Time) -> Time {
        self.frame_to_time(self.time_to_frame(time))
    }
}

impl fmt::Display for FrameRate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.den == 1 {
            write!(f, "{} fps", self.num)
        } else {
            write!(f, "{:.3} fps", self.as_f64())
        }
    }
}

/// A half-open time range `[start, end)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct TimeRange {
    pub start: Time,
    pub end: Time,
}

impl TimeRange {
    /// All time. Used when a change affects every frame (static values, expressions).
    pub const ALL: TimeRange = TimeRange {
        start: Time::MIN,
        end: Time::MAX,
    };

    pub const fn new(start: Time, end: Time) -> Self {
        TimeRange { start, end }
    }

    pub fn is_all(&self) -> bool {
        *self == Self::ALL
    }

    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }

    pub fn duration(&self) -> Time {
        self.end.saturating_sub(self.start)
    }

    pub fn contains(&self, t: Time) -> bool {
        self.start <= t && t < self.end
    }

    pub fn overlaps(&self, other: &TimeRange) -> bool {
        self.start < other.end && other.start < self.end
    }

    /// Smallest range covering both.
    pub fn union(&self, other: &TimeRange) -> TimeRange {
        TimeRange::new(self.start.min(other.start), self.end.max(other.end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_rates_are_exact() {
        for rate in [
            FrameRate::FPS_23_976,
            FrameRate::FPS_24,
            FrameRate::FPS_25,
            FrameRate::FPS_29_97,
            FrameRate::FPS_30,
            FrameRate::FPS_50,
            FrameRate::FPS_59_94,
            FrameRate::FPS_60,
            FrameRate::FPS_120,
        ] {
            assert!(rate.is_exact(), "{rate}");
            for frame in [-7_i64, 0, 1, 29, 1_000_003] {
                let t = rate.frame_to_time(frame);
                assert_eq!(rate.time_to_frame(t), frame, "{rate} frame {frame}");
                assert_eq!(t, Time(rate.frame_duration().0 * frame));
            }
        }
    }

    #[test]
    fn inexact_rates_round_trip_and_decimal_rates_map_to_ntsc() {
        // AE's decimal 29.97 (2997/100) does not divide flicks.
        let r = FrameRate::new(2997, 100);
        assert!(!r.is_exact());
        for frame in [-31_i64, -1, 0, 1, 30, 1_000_001] {
            let t = r.frame_to_time(frame);
            assert_eq!(r.time_to_frame(t), frame, "frame {frame}");
            assert!(r.time_to_frame(t - Time(1)) < frame);
        }
        assert_eq!(FrameRate::from_fps(29.9700317382812), FrameRate::FPS_29_97);
        assert_eq!(FrameRate::from_fps(23.976), FrameRate::FPS_23_976);
        assert_eq!(FrameRate::from_fps(59.94), FrameRate::FPS_59_94);
        assert_eq!(FrameRate::from_fps(119.88), FrameRate::new(120_000, 1001));
        assert_eq!(FrameRate::from_fps(25.0), FrameRate::FPS_25);
        assert_eq!(FrameRate::from_fps(12.5), FrameRate::new(12_500, 1000));
    }

    #[test]
    fn floor_and_snap() {
        let r = FrameRate::FPS_30;
        let half = Time(r.frame_duration().0 / 2);
        assert_eq!(r.time_to_frame(half), 0);
        assert_eq!(r.time_to_frame(-half), -1);
        assert_eq!(r.snap(r.frame_to_time(5) + half), r.frame_to_time(5));
        assert_eq!(Time::from_seconds(1.5).flicks(), 1_058_400_000);
    }

    #[test]
    fn times_stop_at_their_limits() {
        let second = Time::ONE_SECOND;
        assert_eq!(Time::MAX + second, Time::MAX);
        assert_eq!(Time::MIN - second, Time::MIN);
        assert_eq!(-Time::MIN, Time::MAX);
        let mut t = Time::MAX;
        t += second;
        t -= Time::MIN;
        assert_eq!(t, Time::MAX);
        assert_eq!(FrameRate::FPS_24.frame_to_time(i64::MAX), Time::MAX);
        assert_eq!(Time::from_seconds(1e40), Time::MAX);
    }

    #[test]
    fn ranges() {
        let a = TimeRange::new(Time(0), Time(10));
        let b = TimeRange::new(Time(10), Time(20));
        assert!(!a.overlaps(&b));
        assert!(a.contains(Time(9)) && !a.contains(Time(10)));
        assert_eq!(a.union(&b), TimeRange::new(Time(0), Time(20)));
        assert!(TimeRange::ALL.overlaps(&a));
    }
}
