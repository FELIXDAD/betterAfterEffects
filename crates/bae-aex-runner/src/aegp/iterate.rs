//! AEGP Iterate Suite: a plug-in's own work, shared out over the processors.

use after_effects_sys as ae;

use super::{bad, fresh, ok};

/// AEGP_GetNumThreads: how many AEGP_IterateGeneric uses.
unsafe extern "C" fn threads(count: *mut ae::A_long) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    match unsafe { fresh(count) } {
        Some(count) => {
            *count = crate::host::iteration_threads();
            ok()
        }
        None => bad(),
    }
}

/// Both versions have the same functions; AEGP_IterateGeneric is `iterate_generic`.
pub(super) static SUITE: ae::AEGP_IterateSuite2 = ae::AEGP_IterateSuite2 {
    AEGP_GetNumThreads: Some(threads),
    AEGP_IterateGeneric: Some(crate::host::iterate_generic),
};

#[cfg(test)]
mod tests {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// Every one once, by the number of a thread there is; an error comes back.
    #[test]
    fn everything_is_done_once() {
        struct Seen {
            done: [AtomicU32; 40],
            threads: i32,
        }
        unsafe extern "C" fn work(
            refcon: *mut c_void,
            thread: ae::A_long,
            i: ae::A_long,
            of: ae::A_long,
        ) -> ae::A_Err {
            // SAFETY: the refcon is the list.
            let seen = unsafe { &*refcon.cast::<Seen>() };
            assert!((0..seen.threads).contains(&thread));
            seen.done[i as usize].fetch_add(1, Ordering::Relaxed);
            if of == 7 && i == 3 { 1234 } else { 0 }
        }
        let suite = |version| {
            let found = crate::aegp::suite(ae::kAEGPIterateSuite, version).unwrap();
            // SAFETY: both versions are this table.
            unsafe { &*found.cast::<ae::AEGP_IterateSuite2>() }
        };
        for version in [1, 2] {
            let mut threads = 0;
            // SAFETY: the suite's functions, with an out value and a list of our own.
            unsafe {
                assert_eq!(suite(version).AEGP_GetNumThreads.unwrap()(&mut threads), 0);
                assert!(threads >= 1);
                let seen = Seen {
                    done: std::array::from_fn(|_| AtomicU32::new(0)),
                    threads,
                };
                let refcon = std::ptr::from_ref(&seen).cast_mut().cast();
                let iterate = suite(version).AEGP_IterateGeneric.unwrap();
                assert_eq!(iterate(40, refcon, Some(work)), 0);
                assert!(seen.done.iter().all(|n| n.load(Ordering::Relaxed) == 1));
                assert_eq!(iterate(7, refcon, Some(work)), 1234);
            }
        }
    }
}
