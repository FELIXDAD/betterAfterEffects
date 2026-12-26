//! NaN and infinity in float images, which renderers do write: a texture that
//! held one passes it to whatever filters or blends that texel later. AE 26.2
//! shows such a pixel black in 8 and 16 bits a channel, whichever of its
//! colours it is in, or as that one colour alone where nothing but one plus
//! infinity is in it. (In 32 bits it keeps NaN, which then shows as black and
//! blackens all that a blur reaches: not followed.)

use half::f16;

/// The largest half float.
const MOST: f32 = 65504.0;

/// Whether the high bytes of half floats, stored apart from the low ones, hold
/// an exponent of all ones: a value that is not finite.
pub(super) fn broken(high: &[u8]) -> bool {
    // Eight bytes at a time: an exponent of all ones carries into the top bit
    // of its byte. (The compiler vectorizes no loop in the released program.)
    let word = |bytes: [u8; 8]| {
        (u64::from_ne_bytes(bytes) & 0x7C7C_7C7C_7C7C_7C7C) + 0x0404_0404_0404_0404
    };
    let (words, tail) = high.as_chunks::<8>();
    let mut last = [0; 8];
    last[..tail.len()].copy_from_slice(tail);
    let all = words
        .iter()
        .fold(word(last), |all, bytes| all | word(*bytes));
    all & 0x8080_8080_8080_8080 != 0
}

/// Half floats of a row, RGBA in the machine's byte order, with every value
/// finite afterwards.
pub(super) fn halves(row: &mut [[u8; 8]]) {
    // A lane's exponent of all ones carries into its sign bit.
    const EXPONENT: u64 = 0x7C00_7C00_7C00_7C00;
    const ONE: u64 = 0x0400_0400_0400_0400;
    const CARRY: u64 = 0x8000_8000_8000_8000;
    let exponents = |px: &[u8; 8]| (u64::from_ne_bytes(*px) & EXPONENT) + ONE;
    if row.iter().fold(0, |all, px| all | exponents(px)) & CARRY == 0 {
        return;
    }
    for px in row.iter_mut().filter(|px| exponents(px) & CARRY != 0) {
        let lane = |i: usize| f16::from_ne_bytes([px[2 * i], px[2 * i + 1]]);
        let rgba = repaired([0, 1, 2, 3].map(lane));
        for (to, v) in px.as_chunks_mut::<2>().0.iter_mut().zip(rgba) {
            *to = v.to_ne_bytes();
        }
    }
}

/// A pixel of 32-bit floats, by the rule of EXR files. Unless it stays `full`
/// floats the GPU makes it half floats, so the colours stay within those.
pub(crate) fn floats(px: [f32; 4], full: bool) -> [f32; 4] {
    let shown = if px.iter().all(|v| v.is_finite()) {
        if full {
            return px;
        }
        px
    } else {
        repaired(px.map(half)).map(f16::to_f32)
    };
    let [r, g, b] = [shown[0], shown[1], shown[2]].map(|c| c.clamp(-MOST, MOST));
    // An alpha the file has keeps all its bits.
    let a = if px[3].is_finite() { px[3] } else { shown[3] };
    [r, g, b, a]
}

/// A value of a half-float TIFF: there AE goes by the single value.
pub(super) fn tiff_half(v: f16) -> f16 {
    if v.is_nan() {
        f16::ZERO
    } else {
        v.clamp(f16::MIN, f16::MAX)
    }
}

/// The nearest half float, or `v` where it is no finite number: only what the
/// file calls infinite is.
pub(super) fn half(v: f32) -> f16 {
    f16::from_f32(if v.is_finite() {
        v.clamp(-MOST, MOST)
    } else {
        v
    })
}

fn repaired([r, g, b, a]: [f16; 4]) -> [f16; 4] {
    let alpha = match a {
        a if a.is_finite() => a,
        a if a == f16::INFINITY => f16::ONE,
        _ => f16::ZERO,
    };
    let colors = [r, g, b];
    let broken = colors.iter().filter(|c| !c.is_finite()).count();
    let colors = colors.map(|c| {
        let alone = broken == 1 && c == f16::INFINITY && a.is_finite() && a > f16::ZERO;
        if alone { f16::MAX } else { f16::ZERO }
    });
    [colors[0], colors[1], colors[2], alpha]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_pixels_come_out_as_in_ae() {
        const I: f32 = f32::INFINITY;
        const N: f32 = f32::NAN;
        const M: f32 = 65504.0;
        // The file's pixel, AE 26.2.1's in an 8-bit project (255 is `M`).
        let cases = [
            ([0.5, M, -M, 1.0], [0.5, M, -M, 1.0]),
            ([I, 0.5, 0.5, 1.0], [M, 0.0, 0.0, 1.0]),
            ([0.5, I, 0.5, 1.0], [0.0, M, 0.0, 1.0]),
            ([0.5, 0.5, I, 1.0], [0.0, 0.0, M, 1.0]),
            ([I, I, 0.5, 1.0], [0.0, 0.0, 0.0, 1.0]),
            ([I, I, I, 1.0], [0.0, 0.0, 0.0, 1.0]),
            ([I, 0.5, N, 1.0], [0.0, 0.0, 0.0, 1.0]),
            ([I, -I, 0.5, 1.0], [0.0, 0.0, 0.0, 1.0]),
            ([-I, 0.5, 0.5, 1.0], [0.0, 0.0, 0.0, 1.0]),
            ([N, 0.2, 0.2, 0.5], [0.0, 0.0, 0.0, 0.5]),
            ([N, N, N, 0.0], [0.0, 0.0, 0.0, 0.0]),
            ([I, I, I, 0.0], [0.0, 0.0, 0.0, 0.0]),
            ([0.5, 0.5, 0.5, I], [0.0, 0.0, 0.0, 1.0]),
            ([0.5, 0.5, 0.5, -I], [0.0, 0.0, 0.0, 0.0]),
            ([0.5, 0.5, 0.5, N], [0.0, 0.0, 0.0, 0.0]),
            // Bright, not infinite: AE keeps these, a half float's most here.
            ([70000.0, 1e10, -1e10, 1.0], [M, M, -M, 1.0]),
        ];
        let bytes = |px: [f32; 4]| -> [u8; 8] {
            let lanes = px.map(|v| half(v).to_ne_bytes());
            bytemuck::cast(lanes)
        };
        let (mut row, shown): (Vec<_>, Vec<_>) = cases
            .map(|(file, shown)| (bytes(file), bytes(shown)))
            .into_iter()
            .unzip();
        for (px, (file, _)) in row.iter().zip(cases) {
            let high = [px[1], px[3], px[5], px[7]];
            assert_eq!(
                broken(&high),
                file.iter().any(|v| !v.is_finite()),
                "{file:?}"
            );
        }
        halves(&mut row);
        for ((px, shown), (file, _)) in row.iter().zip(shown).zip(cases) {
            assert_eq!(*px, shown, "{file:?}");
            let shown = bytemuck::cast::<_, [[u8; 2]; 4]>(shown).map(f16::from_ne_bytes);
            assert_eq!(floats(file, false), shown.map(f16::to_f32), "{file:?}");
        }
        assert_eq!(floats([0.1, 0.1, 0.1, 0.7], false), [0.1, 0.1, 0.1, 0.7]);
        assert_eq!(
            [f16::NAN, f16::INFINITY, f16::NEG_INFINITY, f16::ONE].map(tiff_half),
            [f16::ZERO, f16::MAX, f16::MIN, f16::ONE]
        );
    }
}
