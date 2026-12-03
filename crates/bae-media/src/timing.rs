//! Where movie decoding spends its time, per stage, summed over every decoder
//! of the process since the last [`take`] (the playback benchmark prints it).
//! Each stage is timed on the thread doing it (CPU time of the call; GPU work
//! that a call only submits is not in it). Costs two clock reads per stage.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// A step from the file to the working texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    /// Reading and decoding a frame (the platform decoder, including its own
    /// colour conversion and the frames decoded on the way to a seek target).
    Decode,
    /// Copying decoded pixels from the decoder's GPU memory to the CPU.
    Readback,
    /// Getting the pixels onto wgpu's device: uploading CPU pixels, or wrapping
    /// the decoder's GPU surface (zero copy).
    Upload,
    /// Recording and submitting the conversion to the working format.
    Convert,
}

impl Stage {
    /// Every stage, in pipeline order.
    pub const ALL: [Stage; 4] = [
        Stage::Decode,
        Stage::Readback,
        Stage::Upload,
        Stage::Convert,
    ];

    /// Lowercase name for reports.
    pub fn name(self) -> &'static str {
        match self {
            Stage::Decode => "decode",
            Stage::Readback => "readback",
            Stage::Upload => "upload",
            Stage::Convert => "convert",
        }
    }
}

static NANOS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Adds `elapsed` to `stage`.
pub(crate) fn record(stage: Stage, elapsed: Duration) {
    let i = stage as usize;
    NANOS[i].fetch_add(elapsed.as_nanos() as u64, Ordering::Relaxed);
    COUNTS[i].fetch_add(1, Ordering::Relaxed);
}

/// Runs `f`, adding its duration to `stage`.
pub(crate) fn time<R>(stage: Stage, f: impl FnOnce() -> R) -> R {
    let start = Instant::now();
    let out = f();
    record(stage, start.elapsed());
    out
}

/// Adds the time until it is dropped to a stage.
pub(crate) struct Timed(Stage, Instant);

impl Timed {
    pub(crate) fn new(stage: Stage) -> Self {
        Timed(stage, Instant::now())
    }
}

impl Drop for Timed {
    fn drop(&mut self) {
        record(self.0, self.1.elapsed());
    }
}

/// Time spent in one stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StageTime {
    pub total: Duration,
    /// How many times the stage ran (frames, for the per-frame stages).
    pub count: u64,
}

impl StageTime {
    /// The mean time per run.
    pub fn mean(&self) -> Duration {
        if self.count == 0 {
            Duration::ZERO
        } else {
            self.total / self.count as u32
        }
    }
}

/// How each opened movie's decoder was set up, as noted by the platform
/// decoders after their first frame (deduplicated).
static DECODERS: parking_lot::Mutex<Vec<String>> = parking_lot::Mutex::new(Vec::new());

/// Notes how a decoder was set up (which transforms, hardware or software).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn note_decoder(description: String) {
    let mut decoders = DECODERS.lock();
    if !decoders.contains(&description) {
        decoders.push(description);
    }
}

/// The decoder setups noted since the last call.
pub fn decoders() -> Vec<String> {
    std::mem::take(&mut *DECODERS.lock())
}

/// The time of every stage since the last call, and starts counting anew.
pub fn take() -> [(Stage, StageTime); 4] {
    Stage::ALL.map(|stage| {
        let i = stage as usize;
        (
            stage,
            StageTime {
                total: Duration::from_nanos(NANOS[i].swap(0, Ordering::Relaxed)),
                count: COUNTS[i].swap(0, Ordering::Relaxed),
            },
        )
    })
}
