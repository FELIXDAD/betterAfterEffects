//! The AEGP Sound Data suite: samples a plug-in makes room for or is given.

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use std::collections::BTreeSet;
use std::ffi::c_void;
use std::sync::{Mutex, PoisonError};

use after_effects_sys as ae;

use super::{bad, fresh, ok};

struct Sound {
    format: ae::AEGP_SoundDataFormat,
    /// Samples of all channels, each its bytes (in 8 so that they are aligned).
    data: Vec<u64>,
    /// How many samples a channel has.
    samples: i32,
}

/// The sounds a plug-in has.
static LIVE: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());

/// # Safety
/// `h` is not disposed of while it is used.
unsafe fn sound<'a>(h: ae::AEGP_SoundDataH) -> Option<&'a mut Sound> {
    let live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
    let there = live.contains(&(h as usize));
    // SAFETY: a live one is a box from `new`.
    there.then(|| unsafe { &mut *h.cast::<Sound>() })
}

unsafe extern "C" fn new(
    format: *const ae::AEGP_SoundDataFormat,
    out: *mut ae::AEGP_SoundDataH,
) -> ae::A_Err {
    // SAFETY: the plug-in's format and out value.
    let (Some(format), Some(out)) = (unsafe { (format.as_ref(), fresh(out)) }) else {
        return bad();
    };
    let mut format = *format;
    // As AE (26.2.1) keeps them: numbers after the point have 4 bytes, and what is no
    // encoding is whole numbers.
    let is = |v: u32| format.encoding as u32 == v;
    if is(ae::AEGP_SoundEncoding_FLOAT as u32) {
        format.bytes_per_sampleL = 4;
    } else if !(is(ae::AEGP_SoundEncoding_UNSIGNED_PCM as u32)
        || is(ae::AEGP_SoundEncoding_SIGNED_PCM as u32))
    {
        format.encoding = ae::AEGP_SoundEncoding_UNSIGNED_PCM as _;
    }
    let made = Box::into_raw(Box::new(Sound {
        format,
        data: Vec::new(),
        samples: 0,
    }));
    let mut live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
    live.insert(made as usize);
    *out = made.cast();
    ok()
}

unsafe extern "C" fn dispose(h: ae::AEGP_SoundDataH) -> ae::A_Err {
    let mut live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
    if !live.remove(&(h as usize)) {
        return bad();
    }
    // SAFETY: a box from `new`, disposed of once.
    drop(unsafe { Box::from_raw(h.cast::<Sound>()) });
    ok()
}

unsafe extern "C" fn format(
    h: ae::AEGP_SoundDataH,
    out: *mut ae::AEGP_SoundDataFormat,
) -> ae::A_Err {
    // SAFETY: the plug-in's sound and out value.
    match unsafe { (sound(h), fresh(out)) } {
        (Some(s), Some(out)) => {
            *out = s.format;
            ok()
        }
        _ => bad(),
    }
}

unsafe extern "C" fn lock(h: ae::AEGP_SoundDataH, out: *mut *mut c_void) -> ae::A_Err {
    // SAFETY: the plug-in's sound and out value.
    match unsafe { (sound(h), fresh(out)) } {
        (Some(s), Some(out)) => {
            if !s.data.is_empty() {
                *out = s.data.as_mut_ptr().cast();
            }
            ok()
        }
        _ => bad(),
    }
}

unsafe extern "C" fn unlock(h: ae::AEGP_SoundDataH) -> ae::A_Err {
    // SAFETY: the plug-in's sound.
    if unsafe { sound(h) }.is_some() {
        ok()
    } else {
        bad()
    }
}

unsafe extern "C" fn samples(h: ae::AEGP_SoundDataH, out: *mut ae::A_long) -> ae::A_Err {
    // SAFETY: the plug-in's sound and out value.
    match unsafe { (sound(h), fresh(out)) } {
        (Some(s), Some(out)) => {
            *out = s.samples as ae::A_long;
            ok()
        }
        _ => bad(),
    }
}

pub(super) static SUITE1: ae::AEGP_SoundDataSuite1 = ae::AEGP_SoundDataSuite1 {
    AEGP_NewSoundData: Some(new),
    AEGP_DisposeSoundData: Some(dispose),
    AEGP_GetSoundDataFormat: Some(format),
    AEGP_LockSoundDataSamples: Some(lock),
    AEGP_UnlockSoundDataSamples: Some(unlock),
    AEGP_GetNumSamples: Some(samples),
};
