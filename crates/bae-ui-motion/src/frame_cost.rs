//! How long the newest frame took to render, GPU included, reported by
//! whichever renderer drew it (live edits, playback and scrub frames, the
//! viewer's own frames). Fast Previews ▸ Adaptive Resolution picks the
//! viewer's resolution from it.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bae_gpu::GpuContext;

/// One rendered frame's cost.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cost {
    /// Its resolution factors multiplied: 1 at Full, 4 at Half.
    pub scale: u32,
    pub took: Duration,
    /// When it was reported.
    pub at: Instant,
}

impl Cost {
    /// The cost at Full resolution, assuming it grows with the pixel count.
    pub fn full(&self) -> Duration {
        self.took * self.scale
    }
}

/// The newest cost a renderer reported, until it is taken.
#[derive(Clone, Default)]
pub(crate) struct FrameCost(Arc<Mutex<Option<Cost>>>);

impl FrameCost {
    pub fn record(&self, resolution: [u32; 2], took: Duration) {
        *self.0.lock().unwrap() = Some(Cost {
            scale: resolution[0].max(1) * resolution[1].max(1),
            took,
            at: Instant::now(),
        });
    }

    /// Records the time from `started` until the GPU finished everything
    /// submitted so far.
    pub fn record_when_done(&self, gpu: &GpuContext, resolution: [u32; 2], started: Instant) {
        let cost = self.clone();
        gpu.queue()
            .on_submitted_work_done(move || cost.record(resolution, started.elapsed()));
    }

    pub fn take(&self) -> Option<Cost> {
        self.0.lock().unwrap().take()
    }
}
