//! Runs After Effects effect plug-ins (`.aex` / `.plugin`) for BAE in a
//! process of their own (docs/spec/aex-compat.md §2.4): a plug-in that
//! crashes or hangs takes only this process down.

/// A callback the runner does not provide yet: says so and fails, instead
/// of the plug-in calling a null pointer.
macro_rules! missing {
    ($($slot:ident).+) => {{
        #[allow(clippy::too_many_arguments)]
        unsafe extern "C" fn stub(
            a0: usize,
            a1: usize,
            a2: usize,
            a3: usize,
            a4: usize,
            a5: usize,
            a6: usize,
            a7: usize,
        ) -> ae::PF_Err {
            $crate::aegp::missing_called(stringify!($($slot).+), &[a0, a1, a2, a3, a4, a5, a6, a7])
        }
        // The target is the type of whichever slot the stub fills.
        #[allow(clippy::missing_transmute_annotations)]
        // SAFETY: every callback returns PF_Err in the return register and
        // its arguments are the caller's to clean up; the stub reads integer
        // arguments and writes only outputs the SDK's signature names
        // (discover mode).
        let slot = unsafe {
            std::mem::transmute::<
                unsafe extern "C" fn(usize, usize, usize, usize, usize, usize, usize, usize) -> ae::PF_Err,
                _,
            >(stub)
        };
        Some(slot)
    }};
}

mod aegp;
mod color;
mod crash;
mod drawbot;
mod gaps;
#[cfg(windows)]
pub mod gdiplus;
mod gpu;
pub mod host;
mod param_utils;
mod paths;
#[rustfmt::skip]
mod suite_table;
mod trace;

pub use aegp::{Script, discover, discovered, has_idle_hooks, idle, set_idle_stamp};
pub use crash::report_crashes;
pub use trace::timing_on;
