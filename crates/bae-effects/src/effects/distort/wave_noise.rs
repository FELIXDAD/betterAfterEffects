//! Wave Warp's noise: AE draws the same 256 numbers for every instance.

/// The displacement over a cycle of the Noise wave, in thousandths of Wave
/// Height: 256 steps of 8 phase steps each. Read off AE 26.2.1 (a cycle over 2048 px of a
/// 32-bpc ramp, to 0.001); other widths, phases and times show the same ones.
#[rustfmt::skip]
const NOISE: [i16; 256] = [
    64, 532, 309, -668, -873, 299, 530, 740, -721, -925, 897, 877, 415, -289, -948, -784,
    448, 87, 347, -159, 649, -595, 765, -627, -16, 13, 769, -306, -982, 134, 954, -30,
    723, 155, 124, -812, 228, -427, 497, 882, -448, -913, -292, 637, 117, -432, -895, 859,
    356, -625, 603, 477, 735, 275, 823, 387, -841, -80, -142, 786, 401, -522, -546, 138,
    884, -498, -384, 501, 14, -760, 824, 150, 75, 7, 634, -201, -680, 584, 551, 871,
    814, -173, 203, 749, 896, 757, -386, -502, 177, -113, 312, 802, -825, 562, -861, 838,
    653, -193, 0, -524, -296, -343, -203, 432, 235, -947, 892, -330, -858, 508, 477, 968,
    -895, -45, -448, -954, 698, 510, 703, 234, 729, -652, 300, -696, 682, 211, -640, -340,
    -216, 385, 318, 397, 551, -310, -996, 394, -336, 315, 945, 42, -26, 242, 745, 792,
    -759, 440, -586, 700, 595, 865, -541, 264, -612, 571, -610, -843, -916, 649, -491, -314,
    -823, -258, 751, -668, -823, -360, -422, -71, 522, -861, -324, 40, -536, 46, -748, -894,
    545, -253, -633, -62, 438, 565, -66, -616, 111, -927, 510, 37, -847, -473, 594, -527,
    -786, 762, 625, -496, -76, -966, 417, -626, 568, -660, 916, 119, 647, 328, 316, 142,
    270, 214, 781, 316, 27, 356, 983, 681, -868, -745, -728, -375, 943, -218, -158, 199,
    -890, 24, 927, 405, 146, -197, -393, -343, 781, 280, 640, 95, 432, 851, 29, -958,
    733, 876, 886, -233, 655, -116, 235, 155, 598, -9, -279, -843, 708, -114, 48, -550,
];

/// The Smooth Noise wave is the same through a Gaussian of 3.71 steps (within
/// 0.002 of AE's over a cycle).
const SMOOTHNESS: f64 = 3.71;

/// The table of Wave Type 8 (Noise) or 9 (Smooth Noise).
pub(super) fn table(smooth: bool) -> &'static [f32; 256] {
    static SMOOTH: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    static PLAIN: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    if !smooth {
        return PLAIN.get_or_init(|| NOISE.map(|v| f32::from(v) / 1000.0));
    }
    SMOOTH.get_or_init(|| {
        std::array::from_fn(|at| {
            let (mut sum, mut weight) = (0.0, 0.0);
            for j in -14i32..=14 {
                let g = (-f64::from(j * j) / (2.0 * SMOOTHNESS * SMOOTHNESS)).exp();
                sum += g * f64::from(NOISE[(at as i32 + j).rem_euclid(256) as usize]);
                weight += g;
            }
            (sum / weight / 1000.0) as f32
        })
    })
}
