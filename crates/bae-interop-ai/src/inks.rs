//! Four inks as RGB where no profile says what they look like: in a PDF, in a document without
//! one, in an RGB document that has a colour of inks.
//!
//! What Illustrator converts such colours to by default (coated paper, East Asia) lies between
//! the sixteen colours that inks printed in full or not at all make, once each ink is spread a
//! little. The numbers below are fitted to 4096 colours it was asked for: on average the channel
//! that is furthest off is so by 4 of 255, for 95 of 100 colours by 9 at the most.

/// A channel: how each ink spreads, and the sixteen colours: without cyan first, then with it;
/// in each of these halves without magenta first, and so on.
type Channel = ([[f64; 2]; 4], [f64; 16]);

const CHANNELS: [Channel; 3] = [
    (
        [[-0.67, 0.17], [0.39, 0.06], [0.74, -0.08], [-0.31, 0.08]],
        [
            258.0, 33.0, 258.0, 34.0, 226.0, 32.0, 227.0, 29.0, -169.0, -62.0, -93.0, -57.0, 27.0,
            -26.0, 26.0, -25.0,
        ],
    ),
    (
        [[0.07, -0.23], [-0.48, 0.25], [0.45, -0.57], [-0.42, 0.13]],
        [
            255.0, 23.0, 241.0, 24.0, 3.0, -40.0, 8.0, -27.0, 161.0, 7.0, 153.0, 10.0, 28.0, -37.0,
            48.0, -28.0,
        ],
    ),
    (
        [[0.1, -0.54], [-0.06, -0.21], [-0.32, 0.02], [-0.44, 0.13]],
        [
            257.0, 19.0, -2.0, -29.0, 128.0, 0.0, 18.0, -37.0, 227.0, 31.0, 63.0, -19.0, 134.0,
            5.0, 51.0, -26.0,
        ],
    ),
];

/// `inks` (cyan, magenta, yellow, black; 0 to 1) as a print of them looks, 0 to 1 each.
pub(crate) fn printed(inks: [f64; 4]) -> [f64; 3] {
    CHANNELS.map(|(spread, mut colors)| {
        let mut left = colors.len();
        for (ink, [a, b]) in inks.iter().zip(spread) {
            let x = ink.clamp(0.0, 1.0);
            let x = x + x * (1.0 - x) * (a + b * (1.0 - 2.0 * x));
            left /= 2;
            for i in 0..left {
                colors[i] += (colors[i + left] - colors[i]) * x;
            }
        }
        (colors[0] / 255.0).clamp(0.0, 1.0)
    })
}

/// `inks` as `print` shows them, but black as black: Illustrator shows full black ink so,
/// whatever the profile says, and what comes near it on a straight line from 7/8 (its setting
/// for black, unless changed).
pub(crate) fn with_black([c, m, y, k]: [f64; 4], print: impl Fn([f64; 4]) -> [f64; 3]) -> [f64; 3] {
    const NEAR: f64 = 0.875;
    match k > NEAR {
        true => print([c, m, y, NEAR]).map(|v| v * (1.0 - k).max(0.0) / (1.0 - NEAR)),
        false => print([c, m, y, k]),
    }
}

/// Inks that look like `rgb`: black for what is dark in all of it, the others until it is right.
pub(crate) fn like(rgb: [f64; 3]) -> [f64; 4] {
    const LIGHT: f64 = 0.3;
    let rgb = rgb.map(|v| v.clamp(0.0, 1.0));
    let dark = 1.0 - rgb.iter().copied().fold(0.0, f64::max);
    let k = ((dark - LIGHT) / (1.0 - LIGHT)).max(0.0);
    let mut inks = [0.0, 0.0, 0.0, k];
    if k >= 1.0 {
        return inks;
    }
    for _ in 0..40 {
        let is = with_black(inks, printed);
        for i in 0..3 {
            inks[i] = (inks[i] + (is[i] - rgb[i]) / (1.0 - k).max(0.2)).clamp(0.0, 1.0);
        }
    }
    // (In whole percents, as people say them.)
    inks.map(|v| (v * 100.0).round() / 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// There and back: what is not too bright for inks looks the same again.
    #[test]
    fn inks_for_a_color_look_like_it() {
        for rgb in [
            [0.8, 0.3, 0.2],
            [0.5, 0.5, 0.5],
            [0.2, 0.35, 0.5],
            [0.9, 0.8, 0.3],
            [1.0, 1.0, 1.0],
            [0.0, 0.0, 0.0],
        ] {
            let ink = like(rgb);
            let again = with_black(ink, printed);
            let off = again.iter().zip(&rgb).map(|(a, b)| (a - b).abs());
            let off = off.fold(0.0, f64::max);
            assert!(off < 0.02, "{rgb:?}: {ink:?} {again:?}");
        }
        assert_eq!(like([0.0; 3]), [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(like([1.0; 3]), [0.0; 4]);
    }

    /// Beside what Illustrator says of the same inks.
    #[test]
    fn inks_look_as_in_illustrator() {
        let near = |inks: [f64; 4], shown: [i32; 3]| {
            let got = printed(inks).map(|v| (v * 255.0).round() as i32);
            let off = got.iter().zip(shown).map(|(a, b)| (a - b).abs()).max();
            assert!(off < Some(10), "{inks:?}: {got:?}, not {shown:?}");
        };
        near([0.0; 4], [255; 3]);
        near([0.0, 0.0, 0.0, 1.0], [35, 24, 21]);
        near([0.0, 0.0, 0.0, 0.4], [181, 181, 182]);
        near([1.0, 0.0, 0.0, 0.0], [0, 160, 233]);
        near([0.0, 1.0, 0.0, 0.0], [228, 0, 127]);
        near([0.0, 0.0, 1.0, 0.0], [255, 241, 0]);
        near([0.0, 1.0, 1.0, 0.0], [230, 0, 18]);
        near([1.0, 0.0, 1.0, 0.0], [0, 153, 68]);
        near([1.0, 1.0, 0.0, 0.0], [29, 32, 136]);
        near([0.0, 0.55, 1.0, 0.0], [241, 141, 0]);
        near([0.0, 0.1, 0.0, 0.85], [76, 67, 69]);
        near([1.0; 4], [0; 3]);
        assert_eq!(with_black([0.0, 0.0, 0.0, 1.0], printed), [0.0; 3]);
    }
}
