//! Where movie decoding spends its time, per stage, summed over every decoder
//! of the process since the last [`take`] (the playback benchmark prints it).
//! Each stage is timed on the thread doing it (CPU time of the call; GPU work
//! that a call only submits is not in it). Costs two clock reads per stage.

use std::cell::Cell;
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
/// Like `NANOS` / `COUNTS`, never reset ([`totals`]).
static TOTAL_NANOS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static TOTAL_COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static EVENTS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static WAIT_NANOS: AtomicU64 = AtomicU64::new(0);
static WAIT_COUNT: AtomicU64 = AtomicU64::new(0);

/// Work on the requesting thread, a parallel graph visit, or sequential read-ahead.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Role {
    Demand,
    Graph,
    Ahead,
}

thread_local! {
    static ROLE: Cell<Role> = const { Cell::new(Role::Demand) };
    static LOCAL: Cell<RequestTime> = Cell::default();
}

pub(crate) fn role() -> Role {
    ROLE.get()
}

pub(crate) fn set_role(role: Role) {
    ROLE.set(role);
}

/// Totals for just the calling thread. A renderer can bracket a single
/// composition frame without including simultaneous work on other playheads.
#[derive(Clone, Copy, Debug, Default)]
pub struct RequestTime {
    pub hits: u64,
    pub misses: u64,
    pub wait: Duration,
    pub seeks: u64,
    pub passed: u64,
}

pub fn thread_requests() -> RequestTime {
    LOCAL.get()
}

pub(crate) fn requested(hit: bool) {
    let mut t = LOCAL.get();
    if hit {
        t.hits += 1;
    } else {
        t.misses += 1;
    }
    LOCAL.set(t);
}

// Decoded frames, seeks, and frames passed for each role.
static BY_ROLE: [[AtomicU64; 3]; 3] = [const { [const { AtomicU64::new(0) }; 3] }; 3];

pub(crate) fn role_counts() -> [[u64; 3]; 3] {
    std::array::from_fn(|r| std::array::from_fn(|c| BY_ROLE[r][c].load(Ordering::Relaxed)))
}

/// Adds `elapsed` to `stage`.
pub(crate) fn record(stage: Stage, elapsed: Duration) {
    if stage == Stage::Decode {
        BY_ROLE[ROLE.get() as usize][0].fetch_add(1, Ordering::Relaxed);
    }
    let i = stage as usize;
    let nanos = elapsed.as_nanos() as u64;
    NANOS[i].fetch_add(nanos, Ordering::Relaxed);
    COUNTS[i].fetch_add(1, Ordering::Relaxed);
    TOTAL_NANOS[i].fetch_add(nanos, Ordering::Relaxed);
    TOTAL_COUNTS[i].fetch_add(1, Ordering::Relaxed);
}

/// Something a movie decoder did besides decoding the frame asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// Repositioned (decodes again from the keyframe before the target).
    Seek,
    /// Decoded a frame on the way to the one asked for (reading on, or after
    /// a seek), and dropped it.
    Passed,
    /// A movie decoder was opened.
    Open,
}

pub(crate) fn note(event: Event) {
    let mut t = LOCAL.get();
    let column = match event {
        Event::Seek => {
            t.seeks += 1;
            Some(1)
        }
        Event::Passed => {
            t.passed += 1;
            Some(2)
        }
        Event::Open => None,
    };
    if let Some(column) = column {
        BY_ROLE[ROLE.get() as usize][column].fetch_add(1, Ordering::Relaxed);
        LOCAL.set(t);
    }
    EVENTS[event as usize].fetch_add(1, Ordering::Relaxed);
}

/// Adds the time a frame request waited for its decoder (the frame was not
/// cached).
pub(crate) fn waited(elapsed: Duration) {
    let mut t = LOCAL.get();
    t.wait += elapsed;
    LOCAL.set(t);
    WAIT_NANOS.fetch_add(elapsed.as_nanos() as u64, Ordering::Relaxed);
    WAIT_COUNT.fetch_add(1, Ordering::Relaxed);
}

/// Counters since the process started, for rates over a period (two calls
/// subtracted with [`Totals::since`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    /// Time of each stage, in [`Stage::ALL`] order.
    pub stages: [StageTime; 4],
    /// Decoder seeks.
    pub seeks: u64,
    /// Frames decoded on the way to the ones asked for.
    pub passed: u64,
    /// Movie decoders opened.
    pub opened: u64,
    /// Frame requests that waited for a decoder (not cached), and how long.
    pub waits: StageTime,
}

impl Totals {
    /// What happened between `earlier` and `self`.
    pub fn since(&self, earlier: &Totals) -> Totals {
        let diff = |a: StageTime, b: StageTime| StageTime {
            total: a.total.saturating_sub(b.total),
            count: a.count.saturating_sub(b.count),
        };
        Totals {
            stages: std::array::from_fn(|i| diff(self.stages[i], earlier.stages[i])),
            seeks: self.seeks.saturating_sub(earlier.seeks),
            passed: self.passed.saturating_sub(earlier.passed),
            opened: self.opened.saturating_sub(earlier.opened),
            waits: diff(self.waits, earlier.waits),
        }
    }
}

/// The counters since the process started.
pub fn totals() -> Totals {
    let event = |e: Event| EVENTS[e as usize].load(Ordering::Relaxed);
    Totals {
        stages: std::array::from_fn(|i| StageTime {
            total: Duration::from_nanos(TOTAL_NANOS[i].load(Ordering::Relaxed)),
            count: TOTAL_COUNTS[i].load(Ordering::Relaxed),
        }),
        seeks: event(Event::Seek),
        passed: event(Event::Passed),
        opened: event(Event::Open),
        waits: StageTime {
            total: Duration::from_nanos(WAIT_NANOS.load(Ordering::Relaxed)),
            count: WAIT_COUNT.load(Ordering::Relaxed),
        },
    }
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
