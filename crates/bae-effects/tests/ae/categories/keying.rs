use super::{KEYING_MATTE, Suite};

pub(super) const SUITE: Suite = Suite {
    golden_only: &[KEYING_MATTE, include_str!("../cases-keylight.json")],
    probes: &[
        ("greenscreen", greenscreen),
        ("greensemi", greensemi),
        ("keysweep", keysweep),
    ],
    straight_inputs: &["ADBE Linear Color Key2"],
    ..Suite::EMPTY
};

/// A lit green screen (uneven, with a yellow-spill patch) behind a soft-edged
/// skin disc, a hard grey box, one-pixel "hair" lines and a blend band.
fn greenscreen(x: u32, y: u32) -> [f64; 4] {
    let [w, h] = super::SIZE;
    let fx = x as f64 / (w - 1) as f64;
    let fy = y as f64 / (h - 1) as f64;
    let mut screen = [0.10 + 0.06 * fy, 0.62 + 0.18 * fx, 0.18 + 0.05 * fx];
    if (20..60).contains(&x) && (96..120).contains(&y) {
        screen = [0.62, 0.80, 0.20];
    }
    let dx = x as f64 + 0.5 - 80.0;
    let dy = y as f64 + 0.5 - 56.0;
    let disc = ((36.0 - (dx * dx + dy * dy).sqrt()) / 5.0).clamp(0.0, 1.0);
    let (fg, cover) = if disc > 0.0 {
        ([0.86, 0.62, 0.50], disc)
    } else if (150..220).contains(&x) && (14..56).contains(&y) {
        ([0.25 + 0.6 * fx, 0.25 + 0.6 * fx, 0.25 + 0.6 * fx], 1.0)
    } else if (150..220).contains(&x) && (70..104).contains(&y) {
        ([0.30, 0.20, 0.12], f64::from(x.is_multiple_of(7)))
    } else if y >= 112 && x >= 80 {
        ([0.90, 0.85, 0.80], (x - 80) as f64 / (w - 81) as f64)
    } else {
        ([0.0; 3], 0.0)
    };
    let mix = |i: usize| fg[i] * cover + screen[i] * (1.0 - cover);
    [mix(0), mix(1), mix(2), 1.0]
}

/// `greenscreen` with a straight alpha of 1, 0.7, 0.45 and 0.2 in horizontal
/// bands: a key of a half-transparent layer.
fn greensemi(x: u32, y: u32) -> [f64; 4] {
    let [r, g, b, _] = greenscreen(x, y);
    [r, g, b, [1.0, 0.7, 0.45, 0.2][(y / 32) as usize]]
}

/// Red across, blue down, green 0.8 (top half) or 0.5 (bottom half).
fn keysweep(x: u32, y: u32) -> [f64; 4] {
    let [w, h] = super::SIZE;
    let half = h / 2;
    let g = if y < half { 0.8 } else { 0.5 };
    let b = (y % half) as f64 / (half - 1) as f64;
    [x as f64 / (w - 1) as f64, g, b, 1.0]
}
