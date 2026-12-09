//! Runs After Effects effect plug-ins (`.aex` / `.plugin`) for BAE in a
//! process of their own (docs/spec/aex-compat.md §2.4): a plug-in that
//! crashes or hangs takes only this process down.

/// A callback the runner does not provide yet: says so and fails, instead
/// of the plug-in calling a null pointer.
macro_rules! missing {
    ($($slot:ident).+) => {{
        unsafe extern "C" fn stub() -> ae::PF_Err {
            eprintln!(
                "bae-aex-runner: callback not provided: {}",
                stringify!($($slot).+)
            );
            ae::PF_Err_INVALID_CALLBACK as ae::PF_Err
        }
        // The target is the type of whichever slot the stub fills.
        #[allow(clippy::missing_transmute_annotations)]
        // SAFETY: every callback returns PF_Err in the return register and
        // its arguments are the caller's to clean up; the stub reads none.
        let slot = unsafe { std::mem::transmute::<unsafe extern "C" fn() -> ae::PF_Err, _>(stub) };
        Some(slot)
    }};
}

mod aegp;
pub mod host;
