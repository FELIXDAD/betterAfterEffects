//! AEGP Hash Suite: the 128-bit keys plug-ins make for the compute cache,
//! and the one of a rendered layer (AEGP_GetReceiptGuid). They stay the same
//! for the same bytes as long as the runner lives.

use std::ffi::c_void;
use std::hash::{DefaultHasher, Hash, Hasher};

use after_effects_sys as ae;

use super::{bad, ok};

/// `bytes` mixed into `before`: two hashes of 64 bits that start apart.
pub(super) fn mix(before: [ae::A_long; 4], bytes: &[u8]) -> [ae::A_long; 4] {
    let half = |which: u8| {
        let mut h = DefaultHasher::new();
        (which, before, bytes).hash(&mut h);
        h.finish()
    };
    let (a, b) = (half(0), half(1));
    [a, a >> 32, b, b >> 32].map(|v| v as u32 as ae::A_long)
}

/// `size` bytes at `buffer`, or nothing for a null one that says it has some.
///
/// # Safety
/// `buffer` is null or `size` readable bytes.
unsafe fn bytes<'a>(size: ae::A_u_longlong, buffer: *const c_void) -> Option<&'a [u8]> {
    match (size, buffer.is_null()) {
        (0, _) => Some(&[]),
        (_, true) => None,
        // SAFETY: as the caller accepts.
        _ => Some(unsafe { std::slice::from_raw_parts(buffer.cast(), size as usize) }),
    }
}

/// AEGP_CreateHashFromPtr.
unsafe extern "C" fn create(
    size: ae::A_u_longlong,
    buffer: *const c_void,
    hash: *mut ae::AEGP_GUID,
) -> ae::A_Err {
    // SAFETY: the plug-in's buffer and its out value.
    match unsafe { (bytes(size, buffer), hash.as_mut()) } {
        (Some(bytes), Some(out)) => {
            out.bytes = mix([0; 4], bytes);
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_HashMixInPtr.
unsafe extern "C" fn mix_in(
    size: ae::A_u_longlong,
    buffer: *const c_void,
    hash: *mut ae::AEGP_GUID,
) -> ae::A_Err {
    // SAFETY: the plug-in's buffer and its hash.
    match unsafe { (bytes(size, buffer), hash.as_mut()) } {
        (Some(bytes), Some(hash)) => {
            hash.bytes = mix(hash.bytes, bytes);
            ok()
        }
        _ => bad(),
    }
}

pub(super) static HASH_SUITE1: ae::AEGP_HashSuite1 = ae::AEGP_HashSuite1 {
    AEGP_CreateHashFromPtr: Some(create),
    AEGP_HashMixInPtr: Some(mix_in),
};

#[cfg(test)]
mod tests {
    use super::*;

    /// A key is of all the bytes mixed in, in their order and as they were cut.
    #[test]
    fn a_hash_is_of_everything_mixed_in() {
        let suite = super::super::suite(ae::kAEGPHashSuite, 1).unwrap();
        // SAFETY: the suite asked for.
        let suite = unsafe { &*suite.cast::<ae::AEGP_HashSuite1>() };
        let of = |parts: &[&[u8]]| {
            let mut hash = ae::AEGP_GUID { bytes: [7; 4] };
            for (i, p) in parts.iter().enumerate() {
                let f = match i {
                    0 => suite.AEGP_CreateHashFromPtr,
                    _ => suite.AEGP_HashMixInPtr,
                };
                // SAFETY: a buffer of that size and a hash.
                let err = unsafe { f.unwrap()(p.len() as _, p.as_ptr().cast(), &mut hash) };
                assert_eq!(err, ok());
            }
            hash.bytes
        };
        let all = [
            of(&[b""]),
            of(&[b"ab"]),
            of(&[b"ab", b""]),
            of(&[b"ab", b"c"]),
            of(&[b"a", b"bc"]),
            of(&[b"c", b"ab"]),
        ];
        for (i, a) in all.iter().enumerate() {
            assert!(
                all[i + 1..]
                    .iter()
                    .all(|b| a[..2] != b[..2] && a[2..] != b[2..])
            );
        }
        assert_eq!(of(&[b"ab", b"c"]), all[3]);
        let mut hash = ae::AEGP_GUID { bytes: [0; 4] };
        // SAFETY: no buffer, which is refused when it says it has bytes.
        unsafe {
            assert_ne!(create(1, std::ptr::null(), &mut hash), ok());
            assert_eq!(create(0, std::ptr::null(), &mut hash), ok());
        }
    }
}
