//! Time conversions between AE (as the interchange file carries it) and BAE
//! (`docs/interop/bae-interchange.md` §4.2, §11).
//!
//! - AE counts NTSC frames at decimal rates: frame `n` of a 29.97 fps comp is
//!   at `n / 29.97` s (AE reports the rate as 2997/100), not `n × 1001/30000`.
//!   BAE uses the true NTSC rates, so times on AE frames snap to the same BAE
//!   frame and other times scale by the ratio of the two rates.
//! - Key times are comp times in the file and layer times in BAE:
//!   `comp = start + layer × stretch / 100`.

use bae_model::{FrameRate, Time};

/// How far (in flicks) a time may be from an AE frame and still be that frame:
/// AE's decimal NTSC differs from the true one by about 1 ppm, so 1 µs is
/// more than enough within a few hours of comp time.
const SNAP: f64 = 706.0 * 4.0;

/// The BAE rate for a rate the file declares (2997/100 → 30000/1001, ...).
pub fn bae_rate(ae: FrameRate) -> FrameRate {
    if ae.num == 0 || ae.den == 0 {
        return FrameRate::FPS_30;
    }
    FrameRate::from_fps(ae.as_f64())
}

/// The rate AE counts with for a BAE rate (30000/1001 → 2997/100): the
/// inverse of [`bae_rate`] for exporters.
pub fn ae_rate(bae: FrameRate) -> FrameRate {
    if bae.den == 1001 {
        // n × 1000/1001 → n × 0.999 (AE: 29.97, 23.976, 59.94 ...).
        let fps = f64::from(bae.num) / 1001.0;
        let hundredths = (fps * 1000.0).round();
        if (hundredths / 1000.0 - fps).abs() < 1e-3 {
            return reduce(hundredths as u32, 1000);
        }
    }
    bae
}

fn reduce(num: u32, den: u32) -> FrameRate {
    fn gcd(a: u32, b: u32) -> u32 {
        if b == 0 { a } else { gcd(b, a % b) }
    }
    let g = gcd(num, den).max(1);
    FrameRate::new(num / g, den / g)
}

/// A comp time from the file on BAE's time line, for a comp the file counts
/// at `ae` and BAE at `bae` (from [`bae_rate`]).
pub fn import_time(t: Time, ae: FrameRate, bae: FrameRate) -> Time {
    if ae == bae || ae.num == 0 {
        return t;
    }
    convert(t, ae, bae)
}

/// The inverse of [`import_time`] (for exporters): BAE's frame `n` becomes
/// AE's frame `n`.
pub fn export_time(t: Time, bae: FrameRate, ae: FrameRate) -> Time {
    if ae == bae || bae.num == 0 {
        return t;
    }
    convert(t, bae, ae)
}

fn convert(t: Time, from: FrameRate, to: FrameRate) -> Time {
    let per_second = Time::FLICKS_PER_SECOND as f64;
    let frames = t.0 as f64 * from.as_f64() / per_second;
    let n = frames.round();
    let off = (frames - n) / from.as_f64() * per_second;
    if off.abs() <= SNAP {
        // Exactly on a frame of the source rate: the same frame of the target.
        return Time((n * per_second / to.as_f64()).round() as i64);
    }
    Time((t.0 as f64 * from.as_f64() / to.as_f64()).round() as i64)
}

/// A layer's key time for comp time `t` (`stretch` in percent, negative =
/// reversed; 0 is treated as 100).
pub fn comp_to_layer(t: Time, start: Time, stretch: f64) -> Time {
    let stretch = if stretch == 0.0 { 100.0 } else { stretch };
    Time(((t.0 - start.0) as f64 * 100.0 / stretch).round() as i64)
}

/// The comp time of a layer's key time (inverse of [`comp_to_layer`]).
pub fn layer_to_comp(t: Time, start: Time, stretch: f64) -> Time {
    let stretch = if stretch == 0.0 { 100.0 } else { stretch };
    Time(start.0 + (t.0 as f64 * stretch / 100.0).round() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ntsc_rates_and_frames() {
        let ae = FrameRate::new(2997, 100);
        let bae = bae_rate(ae);
        assert_eq!(bae, FrameRate::FPS_29_97);
        assert_eq!(ae_rate(bae), ae);
        assert_eq!(bae_rate(FrameRate::new(23976, 1000)), FrameRate::FPS_23_976);
        assert_eq!(ae_rate(FrameRate::FPS_23_976), FrameRate::new(2997, 125));
        // AE 26.2.1: frame 30 of a 29.97 comp is 706306306 flicks.
        let t = import_time(Time(706_306_306), ae, bae);
        assert_eq!(t, FrameRate::FPS_29_97.frame_to_time(30));
        assert_eq!(export_time(t, bae, ae), Time(706_306_306));
        // Between frames: scaled.
        let half = import_time(Time(706_306_306 / 60), ae, bae);
        assert!((half.0 - 11_771_760).abs() < 2, "{half:?}");
        // Integer rates are untouched.
        assert_eq!(
            import_time(Time(123), FrameRate::FPS_25, FrameRate::FPS_25),
            Time(123)
        );
    }

    #[test]
    fn layer_times() {
        let s = Time::ONE_SECOND;
        // Start 1 s, 200 %: comp 3 s is layer 1 s.
        assert_eq!(comp_to_layer(Time(3 * s.0), s, 200.0), s);
        assert_eq!(layer_to_comp(s, s, 200.0), Time(3 * s.0));
        // Reversed.
        assert_eq!(comp_to_layer(Time(0), s, -100.0), s);
    }
}
