use super::{CONTROLS_CHANNEL, Pixel, Suite};

pub(super) const SUITE: Suite = Suite {
    golden_only: &[
        CONTROLS_CHANNEL,
        include_str!("../cases-input-layers.json"),
        include_str!("../cases-channel.json"),
    ],
    probes: &[
        ("swatches", swatches as Pixel),
        ("swatches-b", swatches_b as Pixel),
        ("swatches-small", swatches_b as Pixel),
    ],
    straight_inputs: &[
        "ADBE Invert",
        "ADBE Shift Channels",
        "ADBE Set Matte3",
        "ADBE Minimax",
    ],
    ..Suite::EMPTY
};

fn swatches(x: u32, y: u32) -> [f64; 4] {
    swatch(0, x, y)
}

fn swatches_b(x: u32, y: u32) -> [f64; 4] {
    swatch(1, x, y)
}

/// 512 pairs of colours, 8 pixels each, for effects that mix two layers: both opaque, one of
/// them not, neither. Every fourth is made of 0, 64, 128 and 255.
fn swatch(layer: u32, x: u32, y: u32) -> [f64; 4] {
    let (row, cell) = (y / 8, y / 8 * 32 + x / 8);
    let mut c: [u32; 4] = std::array::from_fn(|k| {
        let mut n = cell * 8 + layer * 4096 + k as u32 + 1;
        n = (n ^ (n >> 15)).wrapping_mul(0x2c1b_3c6d);
        n = (n ^ (n >> 12)).wrapping_mul(0x297a_2d39);
        let v = ((n ^ (n >> 15)) >> 8) & 255;
        if cell % 4 == 3 {
            [0, 64, 128, 255][v as usize >> 6]
        } else {
            v
        }
    });
    let own = if layer == 0 { 6..9 } else { 9..12 };
    if row < 12 && !own.contains(&row) {
        c[3] = 255;
    }
    if c[3] == 0 {
        c = [0; 4];
    }
    c.map(|v| f64::from(v) / 255.0)
}
