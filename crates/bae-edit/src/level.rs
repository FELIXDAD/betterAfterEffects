//! How loud something is between two keyframes of its level. Neither the decibels nor the
//! amplitudes go evenly: what does was found in what Premiere writes (PR-TIMELINE-006, 083 and
//! 084, within 0.003 dB). Rising levels, two above 0 dB and silence were not measured.

/// Below 0 dB the root of this number of the amplitude goes evenly; above it is the mirror image.
const ROOT: f64 = 2.2333;
const DECIBELS: f64 = 20.0 * ROOT;
/// So near to 0 dB nothing is changed.
const NEAR: f64 = 0.03;

/// A level in decibels as what goes evenly: -1 is silence, 0 is 0 dB.
pub fn even(decibels: f64) -> f64 {
    decibels.signum() * (1.0 - 10_f64.powf(-decibels.abs() / DECIBELS))
}

/// How fast that changes there for a decibel.
pub fn even_by_decibel(decibels: f64) -> f64 {
    10_f64.powf(-decibels.abs() / DECIBELS) * std::f64::consts::LN_10 / DECIBELS
}

/// The level [`even`] was made of.
pub fn decibels(even: f64) -> f64 {
    let rest = 1.0 - even.abs();
    if rest <= 0.0 {
        return f64::INFINITY.copysign(even);
    }
    let level = -even.signum() * DECIBELS * rest.log10();
    if level.abs() < NEAR { 0.0 } else { level }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rows of the tables of PR-TIMELINE-006, 083 and 084.
    #[test]
    fn it_goes_as_it_was_measured() {
        for (from, to, rows) in [
            (
                0.0,
                -18.0,
                &[(0.25, -3.179), (0.5, -6.98312), (0.875, -14.60672)][..],
            ),
            (
                0.0,
                -40.0,
                &[(0.1, -1.7713), (0.5, -11.12301), (0.9, -29.86043)],
            ),
            (
                6.0,
                -12.0,
                &[
                    (0.1, 4.16752),
                    (0.25, 1.70673),
                    (0.5, -1.99262),
                    (0.9, -9.54267),
                ],
            ),
        ] {
            for (t, measured) in rows {
                let between = even(from) + (even(to) - even(from)) * t;
                let level = decibels(between);
                assert!((level - measured).abs() < 0.006, "{from} {to} {t}: {level}");
            }
        }
        for level in [f64::NEG_INFINITY, -60.0, -0.5, 0.0, 3.0, 15.0] {
            let back = decibels(even(level));
            assert!(
                back == level || (back - level).abs() < 1e-9,
                "{level}: {back}"
            );
        }
    }
}
