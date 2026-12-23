//! Work cut into several submissions, so that none keeps the GPU for long.
//!
//! Windows resets a device whose submission takes about two seconds, and
//! other programs (and this one's own windows) draw between submissions only.
//! An effect at its highest settings can take that long for one frame.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::{GpuContext, GpuError};

/// Parts that may be on the queue at a time: the GPU always has the next one,
/// and what others submit waits for these only.
const AHEAD: usize = 3;

/// The submissions of one piece of work.
#[derive(Debug, Default)]
pub struct Pace {
    queued: Arc<AtomicUsize>,
}

impl Pace {
    /// Counts what was just submitted.
    pub fn submitted(&self, gpu: &GpuContext) {
        self.queued.fetch_add(1, Ordering::AcqRel);
        let queued = self.queued.clone();
        gpu.queue().on_submitted_work_done(move || {
            queued.fetch_sub(1, Ordering::AcqRel);
        });
    }

    /// Waits while too many parts are on the queue.
    pub fn wait(&self, gpu: &GpuContext) -> Result<(), GpuError> {
        gpu.wait_until(|| self.queued.load(Ordering::Acquire) < AHEAD)
    }
}
