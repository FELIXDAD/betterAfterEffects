//! Flat half-float ZIP scanlines. Inflate and pack each band directly into
//! the upload buffer. Other channel layouts use the general EXR reader.

use super::{ChunksReader, ExrType, Header, Mutex, UnitResult, f16, finite};
use exr::block::chunk::CompressedBlock;
use exr::compression::Compression;
use flate2::{Decompress, FlushDecompress, Status};

pub(super) fn supported(h: &Header, ids: [Option<usize>; 4]) -> bool {
    let display = h.shared_attributes.display_window;
    cfg!(target_endian = "little")
        && matches!(h.compression, Compression::ZIP16 | Compression::ZIP1)
        && matches!(h.blocks, exr::meta::BlockDescription::ScanLines)
        && h.own_attributes.layer_position == display.position
        && h.layer_size == display.size
        && h.channels
            .list
            .iter()
            .all(|c| c.sample_type == ExrType::F16 && c.sampling == exr::math::Vec2(1, 1))
        && matches!(
            (h.channels.list.len(), ids),
            (3, [Some(2), Some(1), Some(0), None]) | (4, [Some(3), Some(2), Some(1), Some(0)])
        )
}

fn invalid() -> exr::error::Error {
    exr::error::Error::Invalid("invalid EXR ZIP scanlines".into())
}

pub(super) fn read(
    chunks: impl ChunksReader + Send,
    rgba: &mut [[u8; 8]],
    width: usize,
    part: usize,
    alpha: bool,
) -> UnitResult {
    let h = &chunks.headers()[part];
    let top = h.own_attributes.layer_position.1;
    let lines = h.compression.scan_lines_per_block();
    let stride = if alpha { 8 } else { 6 };
    // File order is arbitrary. Taking a band both grants exclusive access
    // and rejects a duplicate chunk. Check for untouched bands at the end.
    let parallel = rgba.len() >= 512 * 512 && chunks.len() >= 4;
    let bands: Vec<_> = rgba.chunks_mut(width * lines).map(Some).collect();
    let input = Mutex::new((chunks, bands));
    // A row of alpha for files without one: four planes pack three times as
    // fast as three and a constant.
    let opaque = f16::ONE
        .to_le_bytes()
        .map(|b| vec![b; if alpha { 0 } else { width }]);
    let work = || -> UnitResult {
        let mut z = Decompress::new(true);
        let mut scratch = Vec::new();
        loop {
            let (scan, dst) = {
                let mut source = input.lock();
                let Some(chunk) = source.0.next() else {
                    return Ok(());
                };
                let chunk = chunk?;
                if chunk.layer_index != part {
                    return Err(invalid());
                }
                let CompressedBlock::ScanLine(scan) = chunk.compressed_block else {
                    return Err(invalid());
                };
                let y = scan
                    .y_coordinate
                    .checked_sub(top)
                    .and_then(|y| usize::try_from(y).ok())
                    .filter(|y| y.is_multiple_of(lines))
                    .ok_or_else(invalid)?;
                let dst = source
                    .1
                    .get_mut(y / lines)
                    .and_then(Option::take)
                    .ok_or_else(invalid)?;
                (scan.compressed_pixels_le, dst)
            };
            let expected = dst.len() * stride;
            if scan.len() == expected {
                // ZIP stores the original planar row when compression would
                // make it larger. These bytes have no predictor or shuffle.
                for (row, out) in scan
                    .chunks_exact(width * stride)
                    .zip(dst.chunks_exact_mut(width))
                {
                    let (a, bgr) = row
                        .as_chunks::<2>()
                        .0
                        .split_at(if alpha { width } else { 0 });
                    let (b, gr) = bgr.split_at(width);
                    let (g, r) = gr.split_at(width);
                    for i in 0..width {
                        let [al, ah] = if alpha { a[i] } else { f16::ONE.to_le_bytes() };
                        out[i] = [r[i][0], r[i][1], g[i][0], g[i][1], b[i][0], b[i][1], al, ah];
                    }
                    finite::halves(out);
                }
                continue;
            }
            scratch.resize(expected, 0);
            z.reset(true);
            let status = z
                .decompress(&scan, &mut scratch, FlushDecompress::Finish)
                .map_err(|_| invalid())?;
            if status != Status::StreamEnd || z.total_out() != expected as u64 {
                return Err(invalid());
            }
            undo_predictor(&mut scratch);
            let (low, high) = scratch.split_at(expected / 2);
            let row = width * stride / 2;
            for ((l, h), out) in low
                .chunks_exact(row)
                .zip(high.chunks_exact(row))
                .zip(dst.chunks_exact_mut(width))
            {
                pack(l, h, out, &opaque);
                // Read where the high bytes lie together, not in the pixels.
                if finite::broken(h) {
                    finite::halves(out);
                }
            }
        }
    };
    if parallel {
        super::run_workers(work)?;
    } else {
        work()?;
    }
    if input.into_inner().1.iter().any(Option::is_some) {
        return Err(invalid());
    }
    Ok(())
}

/// Each byte after the first encodes a difference biased by 128. Starting
/// with the same bias cancels the subtraction on the first byte.
fn undo_predictor(bytes: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    let (mut previous, tail) = {
        use std::arch::x86_64::*;
        let (body, tail) = bytes.as_chunks_mut::<16>();
        // SAFETY: SSE2 is part of x86-64. Each unaligned load and store
        // accesses exactly one 16-byte chunk.
        unsafe {
            let bias = _mm_set1_epi8(-128);
            let mut carry = bias;
            for row in body {
                let mut v = _mm_xor_si128(_mm_loadu_si128(row.as_ptr().cast()), bias);
                v = _mm_add_epi8(v, _mm_slli_si128::<1>(v));
                v = _mm_add_epi8(v, _mm_slli_si128::<2>(v));
                v = _mm_add_epi8(v, _mm_slli_si128::<4>(v));
                v = _mm_add_epi8(v, _mm_slli_si128::<8>(v));
                v = _mm_add_epi8(v, carry);
                _mm_storeu_si128(row.as_mut_ptr().cast(), v);
                carry =
                    _mm_shuffle_epi32::<255>(_mm_shufflehi_epi16::<255>(_mm_unpackhi_epi8(v, v)));
            }
            (_mm_cvtsi128_si32(carry) as u8, tail)
        }
    };
    #[cfg(target_arch = "aarch64")]
    let (mut previous, tail) = {
        use std::arch::aarch64::*;
        let (body, tail) = bytes.as_chunks_mut::<16>();
        // SAFETY: NEON is part of AArch64. Each load and store accesses
        // exactly one 16-byte chunk.
        unsafe {
            let (zero, bias) = (vdupq_n_u8(0), vdupq_n_u8(128));
            let mut carry = bias;
            for row in body {
                let mut v = veorq_u8(vld1q_u8(row.as_ptr()), bias);
                v = vaddq_u8(v, vextq_u8::<15>(zero, v));
                v = vaddq_u8(v, vextq_u8::<14>(zero, v));
                v = vaddq_u8(v, vextq_u8::<12>(zero, v));
                v = vaddq_u8(v, vextq_u8::<8>(zero, v));
                v = vaddq_u8(v, carry);
                vst1q_u8(row.as_mut_ptr(), v);
                carry = vdupq_laneq_u8::<15>(v);
            }
            (vgetq_lane_u8::<0>(carry), tail)
        }
    };
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    let (mut previous, tail) = (128u8, bytes);
    for byte in tail {
        previous = previous.wrapping_add(*byte ^ 128);
        *byte = previous;
    }
}

/// ZIP separates even and odd bytes of the entire block. For half samples
/// these are the low and high bytes. Interleave them directly into RGBA.
/// By hand, as the predictor: the compiler vectorizes no loop in the released
/// program, which is linked for size.
/// `opaque` is the alpha of a file without one.
fn pack(low: &[u8], high: &[u8], out: &mut [[u8; 8]], opaque: &[Vec<u8>; 2]) {
    let width = out.len();
    let split = low.len() - 3 * width;
    let (al, bgr) = low.split_at(split);
    let (bl, gr) = bgr.split_at(width);
    let (gl, rl) = gr.split_at(width);
    let (ah, bgr) = high.split_at(split);
    let (bh, gr) = bgr.split_at(width);
    let (gh, rh) = gr.split_at(width);
    let (al, ah) = if split == 0 {
        (&opaque[0][..width], &opaque[1][..width])
    } else {
        (al, ah)
    };
    #[cfg(target_arch = "x86_64")]
    let start = {
        use std::arch::x86_64::*;
        let mut i = 0;
        while i + 16 <= width {
            // SAFETY: SSE2 is available on x86-64. Each input is sliced to
            // one full vector and the output holds 16 RGBA half pixels.
            unsafe {
                let join = |l: &[u8], h: &[u8]| {
                    let l = _mm_loadu_si128(l[i..i + 16].as_ptr().cast());
                    let h = _mm_loadu_si128(h[i..i + 16].as_ptr().cast());
                    [_mm_unpacklo_epi8(l, h), _mm_unpackhi_epi8(l, h)]
                };
                let r = join(rl, rh);
                let g = join(gl, gh);
                let b = join(bl, bh);
                let a = join(al, ah);
                for j in 0..2 {
                    let dst = out.as_mut_ptr().add(i + 8 * j).cast::<__m128i>();
                    let rg0 = _mm_unpacklo_epi16(r[j], g[j]);
                    let rg1 = _mm_unpackhi_epi16(r[j], g[j]);
                    let ba0 = _mm_unpacklo_epi16(b[j], a[j]);
                    let ba1 = _mm_unpackhi_epi16(b[j], a[j]);
                    _mm_storeu_si128(dst, _mm_unpacklo_epi32(rg0, ba0));
                    _mm_storeu_si128(dst.add(1), _mm_unpackhi_epi32(rg0, ba0));
                    _mm_storeu_si128(dst.add(2), _mm_unpacklo_epi32(rg1, ba1));
                    _mm_storeu_si128(dst.add(3), _mm_unpackhi_epi32(rg1, ba1));
                }
            }
            i += 16;
        }
        i
    };
    #[cfg(target_arch = "aarch64")]
    let start = {
        use std::arch::aarch64::*;
        let mut i = 0;
        while i + 16 <= width {
            // SAFETY: NEON is part of AArch64. Each input is sliced to one
            // full vector and the output holds 16 RGBA half pixels.
            unsafe {
                let join = |l: &[u8], h: &[u8]| {
                    let l = vld1q_u8(l[i..i + 16].as_ptr());
                    let h = vld1q_u8(h[i..i + 16].as_ptr());
                    [vzip1q_u8(l, h), vzip2q_u8(l, h)].map(|v| vreinterpretq_u16_u8(v))
                };
                let (r, g, b, a) = (join(rl, rh), join(gl, gh), join(bl, bh), join(al, ah));
                for j in 0..2 {
                    let dst = out.as_mut_ptr().add(i + 8 * j).cast();
                    vst4q_u16(dst, uint16x8x4_t(r[j], g[j], b[j], a[j]));
                }
            }
            i += 16;
        }
        i
    };
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    let start = 0;
    for i in start..width {
        out[i] = [rl[i], rh[i], gl[i], gh[i], bl[i], bh[i], al[i], ah[i]];
    }
}
