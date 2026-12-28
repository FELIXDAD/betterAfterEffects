//! The AEGP Composite suite: worlds copied, scaled and put on each other, as
//! the World Transform suite's functions do it for effects.

use std::ffi::c_void;
use std::sync::Mutex;

use after_effects_sys as ae;

use super::{STUB_SLOTS, Stub, bad, by_name, ok};
use crate::host::{copy, copy_hq, pixel_bytes, running, transfer_rect, world_format};

type World = *mut ae::PF_EffectWorld;
type Rect = *mut ae::A_Rect;

/// AEGP_CopyBits_LQ.
unsafe extern "C" fn copy_lq(src: World, from: Rect, to: Rect, dst: World) -> ae::A_Err {
    // SAFETY: the plug-in's worlds and rectangles, or null.
    unsafe { copy(std::ptr::null_mut(), src, dst, from.cast(), to.cast()) }
}

/// AEGP_CopyBits_HQ_Straight and AEGP_CopyBits_HQ_Premul.
unsafe extern "C" fn copy_best(src: World, from: Rect, to: Rect, dst: World) -> ae::A_Err {
    // SAFETY: as in `copy_lq`.
    unsafe { copy_hq(std::ptr::null_mut(), src, dst, from.cast(), to.cast()) }
}

/// AEGP_TransferRect.
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn transfer(
    quality: ae::PF_Quality,
    m_flags: ae::PF_ModeFlags,
    field: ae::PF_Field,
    from: *const ae::A_Rect,
    src: *const ae::PF_EffectWorld,
    mode: *const ae::PF_CompositeMode,
    _tables: ae::PF_EffectBlendingTables,
    mask: *const ae::PF_MaskWorld,
    x: ae::A_long,
    y: ae::A_long,
    dst: World,
) -> ae::A_Err {
    // SAFETY: called while the plug-in runs a command.
    let Some(call) = (unsafe { running() }) else {
        return bad();
    };
    let effect = std::ptr::from_mut(call).cast();
    // SAFETY: as in `copy_lq`; the plug-in's mode and mask.
    unsafe {
        transfer_rect(
            effect,
            quality,
            m_flags,
            field,
            from.cast(),
            src,
            mode,
            mask,
            x,
            y,
            dst,
        )
    }
}

/// AEGP_ClearAlphaExceptRect: outside the rectangle the pixels are transparent.
unsafe extern "C" fn clear_alpha_except(keep: Rect, dst: World) -> ae::A_Err {
    // SAFETY: the plug-in's rectangle and world.
    let (Some(keep), Some(w)) = (unsafe { keep.as_ref() }, unsafe { dst.as_ref() }) else {
        return bad();
    };
    if w.data.is_null() || w.width <= 0 || w.height <= 0 {
        return bad();
    }
    // (Alpha is the first of a pixel's four numbers.)
    let bytes = pixel_bytes(world_format(w));
    for y in 0..w.height {
        // SAFETY: a row of the world.
        let row = unsafe {
            let at = w.data.cast::<u8>().offset(y as isize * w.rowbytes as isize);
            std::slice::from_raw_parts_mut(at, w.width as usize * bytes)
        };
        for (x, pixel) in row.chunks_exact_mut(bytes).enumerate() {
            let x = x as i32;
            let kept = (keep.left..keep.right).contains(&x) && (keep.top..keep.bottom).contains(&y);
            if !kept {
                pixel[..bytes / 4].fill(0);
            }
        }
    }
    ok()
}

/// AEGP_PrepTrackMatte: a row of a layer's pixels as the matte they make, in the alpha of
/// `matte`, whose colours stay. A plain matte is its alpha already (AE 26.2.1).
unsafe extern "C" fn prepare_matte(
    count: ae::A_long,
    deep: ae::A_Boolean,
    from: *const ae::PF_Pixel,
    flags: ae::PF_MaskFlags,
    matte: *mut ae::PF_Pixel,
) -> ae::A_Err {
    let is = |flag: u32| flags as u32 & flag != 0;
    let inverted = is(ae::PF_MaskFlag_INVERTED as u32);
    let luminance = is(ae::PF_MaskFlag_LUMINANCE as u32);
    if from.is_null() || matte.is_null() || count < 0 {
        return bad();
    }
    if !inverted && !luminance {
        return ok();
    }
    let made = |[a, r, g, b]: [f32; 4], white: f32| {
        let kept = match luminance {
            true => (0.299 * r + 0.587 * g + 0.114 * b) * a / white,
            false => a,
        };
        (if inverted { white - kept } else { kept }).round()
    };
    for i in 0..count as usize {
        // SAFETY: rows of `count` pixels, of 16 bits a channel where `deep`.
        unsafe {
            if deep != 0 {
                let pixel = from.cast::<[u16; 4]>().add(i).read_unaligned();
                let alpha = matte.cast::<[u16; 4]>().add(i).cast::<u16>();
                alpha.write_unaligned(made(pixel.map(f32::from), 32768.0) as u16);
            } else {
                let pixel = from.cast::<[u8; 4]>().add(i).read();
                let alpha = matte.cast::<[u8; 4]>().add(i).cast::<u8>();
                alpha.write(made(pixel.map(f32::from), 255.0) as u8);
            }
        }
    }
    ok()
}

static TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());

/// The suite at `version`.
pub(super) fn suite(version: i32) -> Option<*const c_void> {
    type Prepare = unsafe extern "C" fn(
        ae::A_long,
        ae::A_Boolean,
        *const ae::PF_Pixel,
        ae::PF_MaskFlags,
        *mut ae::PF_Pixel,
    ) -> ae::A_Err;
    type Copy = unsafe extern "C" fn(World, Rect, Rect, World) -> ae::A_Err;
    type Transfer = unsafe extern "C" fn(
        ae::PF_Quality,
        ae::PF_ModeFlags,
        ae::PF_Field,
        *const ae::A_Rect,
        *const ae::PF_EffectWorld,
        *const ae::PF_CompositeMode,
        ae::PF_EffectBlendingTables,
        *const ae::PF_MaskWorld,
        ae::A_long,
        ae::A_long,
        World,
    ) -> ae::A_Err;
    by_name(
        ae::kAEGPCompositeSuite,
        version,
        &[
            (
                "AEGP_ClearAlphaExceptRect",
                slot!(
                    clear_alpha_except,
                    unsafe extern "C" fn(Rect, World) -> ae::A_Err
                ),
            ),
            ("AEGP_PrepTrackMatte", slot!(prepare_matte, Prepare)),
            ("AEGP_TransferRect", slot!(transfer, Transfer)),
            ("AEGP_CopyBits_LQ", slot!(copy_lq, Copy)),
            ("AEGP_CopyBits_HQ_Straight", slot!(copy_best, Copy)),
            ("AEGP_CopyBits_HQ_Premul", slot!(copy_best, Copy)),
        ],
        &TABLES,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world(pixels: &mut [u8], width: i32, height: i32) -> ae::PF_EffectWorld {
        // SAFETY: all-zero is a valid world.
        let mut w: ae::PF_EffectWorld = unsafe { std::mem::zeroed() };
        (w.width, w.height, w.rowbytes) = (width, height, width * 4);
        w.data = pixels.as_mut_ptr().cast();
        w
    }

    /// The whole of one world to another, and a world transparent but for a part.
    #[test]
    fn worlds_are_copied_and_cleared() {
        let mut from: Vec<u8> = (1..=32).collect();
        let mut to = vec![0u8; 32];
        let (mut src, mut dst) = (world(&mut from, 4, 2), world(&mut to, 4, 2));
        let all = std::ptr::null_mut();
        // SAFETY: live worlds of the sizes said.
        unsafe {
            assert_eq!(copy_best(&mut src, all, all, &mut dst), ok());
            let mut keep = ae::A_LRect {
                left: 1,
                top: 0,
                right: 2,
                bottom: 1,
            };
            assert_eq!(clear_alpha_except(&mut keep, &mut dst), ok());
        }
        let alphas: Vec<u8> = to.iter().copied().step_by(4).collect();
        assert_eq!(alphas, [0, 5, 0, 0, 0, 0, 0, 0]);
        assert_eq!(to[1..4], from[1..4]);
    }
}
