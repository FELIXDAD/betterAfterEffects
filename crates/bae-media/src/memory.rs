//! BAE's GPU memory limit (Preferences ▸ Memory & CPU ▸ Maximum GPU Memory
//! Usage, a share of the memory the system gives the process on its GPU).
//!
//! A watcher thread ([`watch`]) compares the process's GPU memory use
//! ([`gpu_memory`]) with the limit twice a second. Over it, the caches of
//! decoded and rendered frames shrink: [`cache_scale`] halves (at most every
//! 2 s, down to 1/16) and [`epoch`] changes, which tells every cache to apply
//! its budget times the scale. The scale grows back only after the use stayed
//! well under the limit for 10 s, so caches are not emptied and refilled over
//! and over. While the scale is below 1 ([`under_pressure`]), media libraries
//! close idle movie decoders and open no extra ones.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// GPU memory as the platform reports it for this process, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuMemory {
    /// In use by this process (textures, buffers, decoder surfaces).
    pub used: u64,
    /// What the system lets it use before it starts moving memory out of
    /// the GPU (and everything slows down).
    pub budget: u64,
    /// The graphics card's own memory (Windows: dedicated video memory;
    /// macOS, memory shared with the CPU: the budget).
    pub total: u64,
}

impl GpuMemory {
    /// Over BAE's limit ([`max_percent`] of the budget).
    pub fn low(&self) -> bool {
        self.used > self.limit()
    }

    /// [`max_percent`] of the budget.
    pub fn limit(&self) -> u64 {
        self.budget / 100 * u64::from(max_percent())
    }
}

/// This process's GPU memory use and budget on the GPU it renders and
/// decodes on, where the platform tells: Windows, DXGI's video memory budget
/// (covers the renderer's D3D12 and the decoders' D3D11 allocations); macOS,
/// Metal's allocations against the device's recommended working set (once a
/// [`crate::MediaGpu`] exists). `None` elsewhere.
pub fn gpu_memory() -> Option<GpuMemory> {
    #[cfg(windows)]
    {
        crate::media_foundation::video_memory()
    }
    #[cfg(target_vendor = "apple")]
    {
        crate::apple::metal_memory()
    }
    #[cfg(not(any(windows, target_vendor = "apple")))]
    {
        None
    }
}

/// Rendered frames of every renderer and viewer (the Composition and Layer
/// viewers, each view of a multi-view layout, playback's frames): their
/// caches count against this one budget, so it does not grow with the number
/// of viewers.
#[derive(Debug)]
pub struct SharedBudget {
    system_ram: bool,
    bytes: AtomicU64,
    budget: AtomicU64,
}

impl SharedBudget {
    /// An empty budget of `budget` bytes ([`rendered`] is the app's).
    pub const fn new(budget: u64) -> Self {
        SharedBudget {
            system_ram: false,
            bytes: AtomicU64::new(0),
            budget: AtomicU64::new(budget),
        }
    }

    /// Bytes held by all caches sharing it.
    pub fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }

    /// The budget (before [`cache_scale`]).
    pub fn budget(&self) -> u64 {
        self.budget.load(Ordering::Relaxed)
    }

    /// Sets the budget (Preferences ▸ Memory & CPU ▸ GPU Preview Cache).
    pub fn set_budget(&self, budget: u64) {
        self.budget.store(budget, Ordering::Relaxed);
    }

    /// Effective budget for a cache in this memory domain.
    pub fn limit(&self, budget: u64) -> u64 {
        if self.system_ram {
            budget
        } else {
            scaled(budget)
        }
    }

    /// Whether `more` bytes fit in the budget times [`cache_scale`].
    pub fn fits(&self, more: u64) -> bool {
        self.bytes().saturating_add(more) <= self.limit(self.budget())
    }

    /// Claims bytes in one operation so concurrent cache inserts cannot
    /// both spend the last available space.
    pub fn try_add(&self, bytes: u64) -> bool {
        let limit = self.limit(self.budget());
        self.bytes
            .try_update(Ordering::AcqRel, Ordering::Relaxed, |used| {
                used.checked_add(bytes).filter(|total| *total <= limit)
            })
            .is_ok()
    }

    /// Bytes a cache gave back.
    pub fn remove(&self, bytes: u64) {
        let _ = self
            .bytes
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |b| {
                Some(b.saturating_sub(bytes))
            });
    }
}

/// Default budget of [`rendered`]: 512 MiB.
pub const DEFAULT_RENDERED_BUDGET: u64 = 512 << 20;

static RENDERED: SharedBudget = SharedBudget::new(DEFAULT_RENDERED_BUDGET);

/// The budget every cache of rendered frames shares.
pub fn rendered() -> &'static SharedBudget {
    &RENDERED
}

/// Process-wide system RAM retained for display-ready preview frames.
pub fn preview_ram() -> &'static SharedBudget {
    static RAM: SharedBudget = SharedBudget {
        system_ram: true,
        bytes: AtomicU64::new(0),
        budget: AtomicU64::new(0),
    };
    &RAM
}

/// Default of [`max_percent`].
pub const DEFAULT_MAX_PERCENT: u32 = 80;
/// Range of [`set_max_percent`].
pub const MAX_PERCENT_RANGE: std::ops::RangeInclusive<u32> = 20..=95;

static MAX_PERCENT: AtomicU32 = AtomicU32::new(DEFAULT_MAX_PERCENT);
/// [`cache_scale`] in 1/1000.
static SCALE: AtomicU32 = AtomicU32::new(FULL);
static EPOCH: AtomicU64 = AtomicU64::new(0);
static OUT_OF_MEMORY: AtomicU64 = AtomicU64::new(0);
static NOTICE: AtomicBool = AtomicBool::new(false);
static NOTICED: AtomicBool = AtomicBool::new(false);
static WATCHING: AtomicBool = AtomicBool::new(false);

const FULL: u32 = 1000;
const MIN_SCALE: u32 = FULL / 16;
/// How often the watcher looks.
const TICK: Duration = Duration::from_millis(500);
/// Shortest time between two cuts of the scale (the caches need a moment to
/// give the memory back).
const CUT_EVERY: Duration = Duration::from_secs(2);
/// How long the use must stay under [`RECOVER_PERCENT`] of the limit before
/// the scale grows again.
const RECOVER_AFTER: Duration = Duration::from_secs(10);
const RECOVER_PERCENT: u64 = 85;

/// Sets the limit: `percent` of the system's GPU memory budget for BAE
/// (clamped to [`MAX_PERCENT_RANGE`]). Takes effect at the watcher's next
/// look.
pub fn set_max_percent(percent: u32) {
    let percent = percent.clamp(*MAX_PERCENT_RANGE.start(), *MAX_PERCENT_RANGE.end());
    MAX_PERCENT.store(percent, Ordering::Relaxed);
}

/// The limit in percent of the system's GPU memory budget.
pub fn max_percent() -> u32 {
    MAX_PERCENT.load(Ordering::Relaxed)
}

/// The share of their budgets frame caches may use now (1 normally, less
/// while GPU memory is over the limit).
pub fn cache_scale() -> f64 {
    f64::from(SCALE.load(Ordering::Relaxed)) / f64::from(FULL)
}

/// `budget` times [`cache_scale`].
pub fn scaled(budget: u64) -> u64 {
    (budget as f64 * cache_scale()) as u64
}

/// Changes whenever [`cache_scale`] changes: a cache that saw another value
/// applies its budget times the scale.
pub fn epoch() -> u64 {
    EPOCH.load(Ordering::Acquire)
}

/// GPU memory is over the limit (or ran out recently): caches are smaller
/// and media libraries open no extra decoders.
pub fn under_pressure() -> bool {
    SCALE.load(Ordering::Relaxed) < FULL
}

/// A GPU allocation failed (wgpu reported out of memory): caches shrink at
/// once, and [`take_notice`] tells the UI once.
pub fn out_of_memory() {
    OUT_OF_MEMORY.fetch_add(1, Ordering::Relaxed);
    NOTICE.store(true, Ordering::Relaxed);
    cut();
}

/// Whether the UI should say that GPU memory ran out: `true` once per run,
/// after the first failed allocation.
pub fn take_notice() -> bool {
    NOTICE.swap(false, Ordering::Relaxed) && !NOTICED.swap(true, Ordering::Relaxed)
}

/// Halves the scale (down to 1/16).
fn cut() -> bool {
    let cut = SCALE
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |s| {
            (s > MIN_SCALE).then_some((s / 2).max(MIN_SCALE))
        })
        .is_ok();
    if cut {
        EPOCH.fetch_add(1, Ordering::Release);
    }
    cut
}

/// Doubles the scale (up to 1).
fn grow() {
    if SCALE
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |s| {
            (s < FULL).then_some((s * 2).min(FULL))
        })
        .is_ok()
    {
        EPOCH.fetch_add(1, Ordering::Release);
    }
}

static GPU: std::sync::Mutex<Option<std::sync::Weak<bae_gpu::GpuContext>>> =
    std::sync::Mutex::new(None);

/// The device whose allocations the watcher reports ([`crate::MediaGpu`]
/// registers its own).
pub fn use_gpu(ctx: &std::sync::Arc<bae_gpu::GpuContext>) {
    *GPU.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::sync::Arc::downgrade(ctx));
}

/// How often the watcher logs what holds the GPU memory, and how much the
/// use must have grown since the last report for an earlier one.
const REPORT_EVERY: Duration = Duration::from_secs(20);
const REPORT_GROWTH: u64 = 1 << 30;

/// The device's allocations by label, largest first: "label MiB (count)".
fn allocations() -> Option<String> {
    let gpu = GPU
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()?
        .upgrade()?;
    let report = gpu.device().generate_allocator_report()?;
    let mut by_label: std::collections::HashMap<&str, (u64, u32)> = Default::default();
    for a in &report.allocations {
        let entry = by_label.entry(a.name.as_str()).or_default();
        entry.0 += a.size;
        entry.1 += 1;
    }
    let mut labels: Vec<_> = by_label.into_iter().collect();
    labels.sort_unstable_by_key(|(_, (bytes, _))| std::cmp::Reverse(*bytes));
    let top: Vec<String> = labels
        .iter()
        .take(10)
        .map(|(label, (bytes, n))| format!("{label} {} MiB ({n})", bytes >> 20))
        .collect();
    Some(format!(
        "{} MiB allocated in {} MiB of blocks: {}",
        report.total_allocated_bytes >> 20,
        report.total_reserved_bytes >> 20,
        top.join(", ")
    ))
}

/// Starts the watcher (once per process; it runs until the process ends).
pub fn watch() {
    if WATCHING.swap(true, Ordering::Relaxed) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("bae-gpu-memory".into())
        .spawn(|| {
            let mut watcher = Watcher::default();
            let mut failed = bae_gpu::out_of_memory_errors();
            loop {
                std::thread::sleep(TICK);
                let now_failed = bae_gpu::out_of_memory_errors();
                if now_failed != failed {
                    failed = now_failed;
                    out_of_memory();
                    watcher.changed = Some(Instant::now());
                    tracing::warn!(
                        scale = cache_scale(),
                        "GPU memory ran out: frame caches made smaller, idle decoders closed"
                    );
                }
                if let Some(memory) = gpu_memory() {
                    watcher.look(memory, Instant::now());
                    watcher.report(memory, Instant::now());
                }
            }
        });
    if spawned.is_err() {
        WATCHING.store(false, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Watcher {
    /// When the scale last changed.
    changed: Option<Instant>,
    /// Since when the use has been well under the limit.
    calm: Option<Instant>,
    /// When the allocations were last logged, and the use then.
    reported: Option<(Instant, u64)>,
}

impl Watcher {
    /// Logs what holds the GPU memory every [`REPORT_EVERY`] while the use
    /// changes, and at once when it grew by [`REPORT_GROWTH`].
    fn report(&mut self, memory: GpuMemory, now: Instant) {
        let due = self.reported.is_none_or(|(at, used)| {
            let grown = memory.used.saturating_sub(used) >= REPORT_GROWTH;
            grown || now - at >= REPORT_EVERY
        });
        if !due {
            return;
        }
        self.reported = Some((now, memory.used));
        let ram = preview_ram();
        let allocations = allocations().unwrap_or_default();
        tracing::info!(
            "GPU memory {} of {} MiB (BAE's limit {} MiB), rendered cache {} MiB, RAM preview {} of {} MiB: {allocations}",
            memory.used >> 20,
            memory.budget >> 20,
            memory.limit() >> 20,
            rendered().bytes() >> 20,
            ram.bytes() >> 20,
            ram.budget() >> 20,
        );
    }

    fn look(&mut self, memory: GpuMemory, now: Instant) {
        let limit = memory.limit();
        let since = |t: Option<Instant>| t.map_or(Duration::MAX, |t| now - t);
        if memory.used > limit {
            self.calm = None;
            if since(self.changed) >= CUT_EVERY && cut() {
                self.changed = Some(now);
                tracing::warn!(
                    used_mib = memory.used >> 20,
                    limit_mib = limit >> 20,
                    budget_mib = memory.budget >> 20,
                    scale = cache_scale(),
                    "GPU memory over BAE's limit: frame caches made smaller, idle decoders closed"
                );
            }
        } else if memory.used < limit / 100 * RECOVER_PERCENT {
            let calm = *self.calm.get_or_insert(now);
            if under_pressure()
                && now - calm >= RECOVER_AFTER
                && since(self.changed) >= RECOVER_AFTER
            {
                grow();
                self.changed = Some(now);
                self.calm = Some(now);
                tracing::info!(
                    used_mib = memory.used >> 20,
                    scale = cache_scale(),
                    "GPU memory back under BAE's limit: frame caches grow again"
                );
            }
        } else {
            self.calm = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test touches the process-wide state.
    #[test]
    fn the_scale_halves_over_the_limit_and_grows_back_slowly() {
        let gib = 1u64 << 30;
        set_max_percent(80);
        assert_eq!(max_percent(), 80);
        set_max_percent(5);
        assert_eq!(max_percent(), 20);
        set_max_percent(80);
        let start = Instant::now();
        let at = |s: f64| start + Duration::from_secs_f64(s);
        let mut w = Watcher::default();
        let over = GpuMemory {
            used: 26 * gib,
            budget: 30 * gib,
            total: 32 * gib,
        };
        let calm = GpuMemory {
            used: 10 * gib,
            budget: 30 * gib,
            total: 32 * gib,
        };
        assert!(over.low() && !calm.low());
        let epoch0 = epoch();
        w.look(over, at(0.0));
        assert_eq!(cache_scale(), 0.5);
        assert!(under_pressure());
        // Not again within 2 s.
        w.look(over, at(1.0));
        assert_eq!(cache_scale(), 0.5);
        w.look(over, at(2.5));
        assert_eq!(cache_scale(), 0.25);
        assert_eq!(epoch(), epoch0 + 2);
        assert_eq!(scaled(1000), 250);
        // Calm for less than 10 s: stays.
        w.look(calm, at(3.0));
        w.look(calm, at(12.0));
        assert_eq!(cache_scale(), 0.25);
        w.look(calm, at(13.5));
        assert_eq!(cache_scale(), 0.5);
        w.look(calm, at(24.0));
        assert_eq!(cache_scale(), 1.0);
        assert!(!under_pressure());
        // A failed allocation cuts at once and leaves a notice, shown once.
        out_of_memory();
        assert_eq!(cache_scale(), 0.5);
        assert!(take_notice());
        assert!(!take_notice());
        out_of_memory();
        assert!(!take_notice());
        grow();
        grow();
        assert_eq!(cache_scale(), 1.0);
        // A lower limit: the same use is now over it.
        let used = GpuMemory {
            used: 16 * gib,
            budget: 30 * gib,
            total: 32 * gib,
        };
        assert!(!used.low());
        set_max_percent(50);
        assert!(used.low());
        let mut w = Watcher::default();
        w.look(used, at(30.0));
        assert_eq!(cache_scale(), 0.5);
        set_max_percent(80);
        grow();
    }
}
