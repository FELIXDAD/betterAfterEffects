//! GPU work the system stopped: when a GPU hangs or commands run too long,
//! macOS ends the command buffers in its way, also those of processes that did
//! nothing wrong. wgpu reports them as done, but what they were to draw is
//! missing. (Windows and Linux lose the device instead:
//! [`crate::GpuContext::is_lost`].)
//!
//! Who keeps, writes or shows a picture compares [`stopped_submissions`] before
//! it is drawn and once the GPU is done with it.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::GpuError;

/// How often a picture is drawn again before it is given up.
pub const DRAWN_AGAIN: u32 = 3;

static SIMULATED: AtomicU64 = AtomicU64::new(0);

/// How many submissions of this process the system stopped so far. It grows
/// before anything reports such a submission as done, and then asks for a
/// redraw ([`crate::warm_up::request_redraw`]).
pub fn stopped_submissions() -> u64 {
    #[cfg(target_vendor = "apple")]
    let stopped = wgpu_hal::metal::stopped_submissions();
    #[cfg(not(target_vendor = "apple"))]
    let stopped = 0;
    stopped + SIMULATED.load(Ordering::Acquire)
}

/// What `draw` renders and reads back, drawn again when the system stopped
/// some of the GPU's work meanwhile.
pub fn drawn_whole<T, E: From<GpuError>>(mut draw: impl FnMut() -> Result<T, E>) -> Result<T, E> {
    for _ in 0..=DRAWN_AGAIN {
        let before = stopped_submissions();
        let drawn = draw()?;
        if stopped_submissions() == before {
            return Ok(drawn);
        }
        tracing::warn!("the system stopped GPU work: drawing the picture again");
    }
    Err(GpuError::Stopped.into())
}

/// Counts a submission as stopped, for tests (which leave out of the picture
/// what is to be missing).
pub fn simulate_stopped_submission() {
    SIMULATED.fetch_add(1, Ordering::Release);
    crate::warm_up::request_redraw();
}

/// Redraws after a stopped submission from now on.
pub(crate) fn watch() {
    #[cfg(target_vendor = "apple")]
    wgpu_hal::metal::on_stopped_submission(crate::warm_up::request_redraw);
}
