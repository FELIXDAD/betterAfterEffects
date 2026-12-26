//! The pictures of generated test movies (every platform). Frame `i` shows its
//! number as [`BITS`] vertical gray bars, black or white per bit, which
//! survives any Y'CbCr matrix / range / transfer mismatch of the round trip, so
//! decoding can check that the right frame came back ([`frame_of`]).

/// Bits (bars) of the frame number code.
pub const BITS: u32 = 6;
/// Alpha written into every frame (visible with ProRes 4444).
pub const ALPHA: u8 = 128;

/// RGBA of pixel column `x` of frame `i` in a `width`-wide movie.
pub fn code_pixel(i: u32, x: u32, width: u32) -> [u8; 4] {
    let bit = (x * BITS / width).min(BITS - 1);
    let v = if i >> bit & 1 == 1 { 235 } else { 20 };
    [v, v, v, ALPHA]
}

/// Decodes the frame number from a row of a decoded frame: `pixel(x)` returns
/// straight (not premultiplied) RGBA as floats.
pub fn frame_of(width: u32, pixel: impl Fn(u32) -> [f32; 4]) -> u32 {
    (0..BITS)
        .map(|bit| {
            let x = (2 * bit + 1) * width / (2 * BITS);
            let [r, g, b, _] = pixel(x);
            u32::from((r + g + b) / 3.0 > 0.5) << bit
        })
        .sum()
}

/// What the frames show besides the frame number code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    /// Only the code bars (compresses to almost nothing).
    Bars,
    /// The code bars in the top rows over a moving gradient with grain, so
    /// the encoder spends bits like on camera footage (benchmarks).
    Textured,
    /// The code bars; the first [`OPAQUE`] frames without transparency.
    Changing,
}

/// Frames of [`Content::Changing`] that are opaque everywhere.
pub const OPAQUE: u32 = 4;

/// Rows of a textured frame that keep the code bars.
pub const CODE_ROWS: u32 = 16;

/// RGBA of pixel (`x`, `y`) of frame `i` below the code rows of a textured
/// frame.
pub fn textured_pixel(i: u32, x: u32, y: u32) -> [u8; 4] {
    let mut h =
        x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77) ^ i.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    let grain = (h & 31) as i32 - 16;
    let base = |s: u32| ((x / 2 + y / 3 + i * s) % 200) as i32 + 28;
    let c = |v: i32| (v + grain).clamp(0, 255) as u8;
    [c(base(3)), c(base(5)), c(base(7)), ALPHA]
}

/// RGBA of pixel (`x`, `y`) of frame `i` of a `width`-wide movie.
pub fn pixel(content: Content, i: u32, x: u32, y: u32, width: u32) -> [u8; 4] {
    if content == Content::Textured && y >= CODE_ROWS {
        textured_pixel(i, x, y)
    } else {
        let [r, g, b, a] = code_pixel(i, x, width);
        let opaque = content == Content::Changing && i < OPAQUE;
        [r, g, b, if opaque { 255 } else { a }]
    }
}
