//! Allocate only on the first picture, never during import. FFmpeg owns
//! its reference surfaces. The pool bounds aggregate decoder demand before
//! DXGI can observe the allocations of other concurrently opening streams.
use super::ffi::{Api, Buffer, Params, Ptr};
use parking_lot::Mutex;
use std::{
    ptr::{null, null_mut},
    sync::{Arc, Weak},
};

// Compare only steady sequential reads of like streams. An isolated seek
// may decode a whole GOP and must not influence later playback decisions.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Kind {
    codec: i32,
    format: i32,
    size: u32,
}
impl From<&Params> for Kind {
    fn from(p: &Params) -> Self {
        Self {
            codec: p.id,
            format: p.format,
            size: (p.width as u32 * p.height as u32).next_power_of_two(),
        }
    }
}
#[derive(Default, Clone, Copy)]
struct Cost {
    samples: u32,
    nanos: f64,
}
impl Cost {
    fn record(&mut self, elapsed: std::time::Duration) {
        self.samples = (self.samples + 1).min(32);
        self.nanos += (elapsed.as_nanos() as f64 - self.nanos) / f64::from(self.samples);
    }
}
#[derive(Default)]
struct Speeds([Cost; 2]);
impl Speeds {
    fn prefer_cpu(&self) -> bool {
        let [sw, hw] = self.0;
        sw.samples >= 16 && hw.samples >= 16 && sw.nanos * 1.1 < hw.nanos
    }
}
static SPEEDS: Mutex<Vec<(Kind, Speeds)>> = Mutex::new(Vec::new());
pub(super) fn observe(p: &Params, hardware: bool, cost: std::time::Duration) {
    let kind = Kind::from(p);
    let mut speeds = SPEEDS.lock();
    if let Some((_, speed)) = speeds.iter_mut().find(|(k, _)| *k == kind) {
        speed.0[hardware as usize].record(cost);
    } else {
        let mut speed = Speeds::default();
        speed.0[hardware as usize].record(cost);
        speeds.push((kind, speed));
    }
}
struct Device {
    api: &'static Api,
    reference: *mut Buffer,
}
// SAFETY: this immutable device reference can only be cloned through
// av_buffer_ref (thread safe). Each codec owns its own AVBufferRef.
unsafe impl Send for Device {}
// SAFETY: no thread changes the device reference until the final Arc drops.
unsafe impl Sync for Device {}
impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: release the pool's reference after all leases have closed.
        unsafe { (self.api.av_buffer_unref)(&mut self.reference) }
    }
}

struct Pool {
    device: Weak<Device>,
    reserved: u64,
}
static POOL: Mutex<Pool> = Mutex::new(Pool {
    device: Weak::new(),
    reserved: 0,
});
pub(super) struct Lease {
    device: Arc<Device>,
    bytes: u64,
}
impl Drop for Lease {
    fn drop(&mut self) {
        POOL.lock().reserved -= self.bytes;
    }
}

const fn reservation(width: i32, height: i32) -> u64 {
    // Reserve for the H.264 reference pictures, reordering, two queued
    // frames and up to three shared textures at 4:2:2 10-bit. This does
    // not preallocate surfaces or override the codec's minimum pool.
    width as u64 * height as u64 * 4 * 24
}

fn fits(used: u64, reserved: u64, limit: u64, bytes: u64) -> bool {
    // Keep half the configured allowance for compositing and frame caches.
    // DXGI's usage already includes committed surfaces. Do not add them twice.
    reserved.saturating_add(bytes) <= limit / 2 && used.saturating_add(bytes) <= limit
}
impl Lease {
    pub fn acquire(api: &'static Api, params: &Params) -> Option<Self> {
        let (width, height) = (params.width, params.height);
        let kind = Kind::from(params);
        if SPEEDS
            .lock()
            .iter()
            .any(|(k, speed)| *k == kind && speed.prefer_cpu())
        {
            return None;
        }
        if crate::memory::under_pressure() || decoder_busy() {
            return None;
        }
        let bytes = reservation(width, height);
        let mut pool = POOL.lock();
        let (used, limit) = crate::gpu_memory()
            .map(|m| (m.used, m.limit()))
            .unwrap_or((0, 4 << 30));
        if !fits(used, pool.reserved, limit, bytes) {
            return None;
        }
        let device = if let Some(device) = pool.device.upgrade() {
            device
        } else {
            let mut raw = null_mut();
            // SAFETY: a new CUDA device reference, transferred to Device.
            let rc = unsafe { (api.av_hwdevice_ctx_create)(&mut raw, 2, null(), null_mut(), 0) };
            if rc < 0 || raw.is_null() {
                return None;
            }
            let device = Arc::new(Device {
                api,
                reference: raw.cast(),
            });
            pool.device = Arc::downgrade(&device);
            device
        };
        pool.reserved += bytes;
        Some(Self { device, bytes })
    }
    pub fn reference(&self) -> Ptr {
        // SAFETY: the codec takes ownership of the new reference.
        unsafe { (self.device.api.av_buffer_ref)(self.device.reference).cast() }
    }
}

#[cfg(not(windows))]
fn decoder_busy() -> bool {
    false
}
#[cfg(windows)]
fn decoder_busy() -> bool {
    // NVML exposes decoder occupancy independently of 3D utilization.
    // The default FFmpeg CUDA device is the first CUDA ordinal. Only
    // use an ordinal lookup when the machine has just one NVIDIA GPU.
    struct Counter {
        _lib: libloading::Library,
        device: usize,
        query: unsafe extern "C" fn(usize, *mut u32, *mut u32) -> i32,
    }
    impl Counter {
        fn open() -> Option<Self> {
            // SAFETY: resolve the NVML C ABI from the display driver in
            // System32 only. Keep the library resident with the cached handle.
            unsafe {
                let lib: libloading::Library =
                    libloading::os::windows::Library::load_with_flags("nvml.dll", 0x800)
                        .ok()?
                        .into();
                let init = lib
                    .get::<unsafe extern "C" fn() -> i32>(b"nvmlInit_v2")
                    .ok()?;
                let count = lib
                    .get::<unsafe extern "C" fn(*mut u32) -> i32>(b"nvmlDeviceGetCount_v2")
                    .ok()?;
                let lookup = lib
                    .get::<unsafe extern "C" fn(u32, *mut usize) -> i32>(
                        b"nvmlDeviceGetHandleByIndex_v2",
                    )
                    .ok()?;
                let query = *lib.get(b"nvmlDeviceGetDecoderUtilization").ok()?;
                let mut device = 0;
                let mut n = 0;
                if init() != 0 || count(&mut n) != 0 || n != 1 || lookup(0, &mut device) != 0 {
                    return None;
                }
                Some(Self {
                    device,
                    query,
                    _lib: lib,
                })
            }
        }
    }
    static COUNTER: std::sync::OnceLock<Option<Counter>> = std::sync::OnceLock::new();
    let Some(counter) = COUNTER.get_or_init(Counter::open) else {
        return false;
    };
    let (mut percent, mut period) = (0, 0);
    // SAFETY: a live driver handle, both output fields are writable.
    let rc = unsafe { (counter.query)(counter.device, &mut percent, &mut period) };
    rc == 0 && percent >= 90
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decoder_budget_requires_sustained_software_advantage() {
        let mut speeds = Speeds::default();
        for _ in 0..15 {
            speeds.0[0].record(std::time::Duration::from_millis(2));
            speeds.0[1].record(std::time::Duration::from_millis(4));
        }
        assert!(!speeds.prefer_cpu());
        speeds.0[0].record(std::time::Duration::from_millis(2));
        speeds.0[1].record(std::time::Duration::from_millis(4));
        assert!(speeds.prefer_cpu());
    }
    #[test]
    fn decoder_budget_caps_concurrent_4k_opens_on_small_cards() {
        // Simultaneous opens must not all observe the initial DXGI
        // usage before any of the codec pools is visible to the driver.
        let lane = reservation(3840, 2160);
        let small = 6_u64 << 30;
        let large = 16_u64 << 30;
        assert!(fits(0, 2 * lane, small, lane));
        assert!(fits(0, 3 * lane, small, lane));
        assert!(!fits(0, 4 * lane, small, lane));
        assert!(fits(0, 9 * lane, large, lane));
    }
    #[test]
    fn decoder_budget_preserves_render_space_and_checks_live_usage() {
        assert!(fits(20, 30, 100, 20));
        assert!(!fits(20, 31, 100, 20));
        assert!(!fits(81, 0, 100, 20));
    }
}
