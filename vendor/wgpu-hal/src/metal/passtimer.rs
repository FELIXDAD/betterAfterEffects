//! LOCAL PROFILING ONLY (never committed): GPU time of every pass, appended to $BAE_PASS_LOG.
use alloc::{string::{String, ToString}, vec::Vec, sync::Arc};
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_foundation::{ns_string, NSRange, NSString};
use objc2_metal::*;
use std::io::Write as _;
use parking_lot::Mutex;

const N: usize = 4096;
const BUFS: usize = 8;
pub struct Buf(Retained<ProtocolObject<dyn MTLCounterSampleBuffer>>);
unsafe impl Send for Buf {}
unsafe impl Sync for Buf {}
// One ring for all command buffers: 8192 passes, far more than are in flight.
static RING: std::sync::OnceLock<Vec<Buf>> = std::sync::OnceLock::new();
static NEXT: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
static LOG: Mutex<Option<std::io::BufWriter<std::fs::File>>> = Mutex::new(None);

pub struct Pass { pub label: String, pub slot: usize, pub render: bool, pub size: [usize; 2] }
#[derive(Default)]
pub struct Timer { pub passes: Vec<Pass> }

fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("BAE_PASS_LOG").is_some())
}
fn make(device: &ProtocolObject<dyn MTLDevice>) -> Vec<Buf> {
    let d = MTLCounterSampleBufferDescriptor::new();
    d.setStorageMode(MTLStorageMode::Shared);
    unsafe { d.setSampleCount(N) };
    let sets = device.counterSets().unwrap();
    let set = sets.iter().find(|c| &*c.name() == ns_string!("timestamp")).unwrap();
    d.setCounterSet(Some(&set));
    (0..BUFS).map(|_| Buf(device.newCounterSampleBufferWithDescriptor_error(&d).unwrap())).collect()
}
impl Timer {
    /// First of 4 sample indices for a new pass.
    pub fn begin(&mut self, device: &ProtocolObject<dyn MTLDevice>, label: &str, render: bool, size: [usize; 2]) -> Option<(Retained<ProtocolObject<dyn MTLCounterSampleBuffer>>, usize)> {
        if !on() { return None; }
        let ring = RING.get_or_init(|| make(device));
        let slot = NEXT.fetch_add(1, core::sync::atomic::Ordering::Relaxed) % (BUFS * N / 4);
        self.passes.push(Pass { label: label.to_string(), slot, render, size });
        Some((ring[slot * 4 / N].0.clone(), slot * 4 % N))
    }
    pub fn rename(&mut self, label: &str) { if let Some(p) = self.passes.last_mut() { p.label = label.to_string(); } }
    pub fn finish(&mut self, raw: &ProtocolObject<dyn MTLCommandBuffer>) {
        if self.passes.is_empty() { return; }
        let passes = core::mem::take(&mut self.passes);
        let block = block2::RcBlock::new(move |cb: core::ptr::NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
            let _ = cb;
            let mut log = LOG.lock();
            let f = log.get_or_insert_with(|| std::io::BufWriter::new(std::fs::File::create(std::env::var_os("BAE_PASS_LOG").unwrap()).unwrap()));
            let ring = RING.get().unwrap();
            for p in &passes {
                let range = NSRange::new(p.slot * 4 % N, 4);
                let Some(data) = (unsafe { ring[p.slot * 4 / N].0.resolveCounterRange(range) }) else { continue };
                let bytes = data.to_vec();
                let t = |i: usize| u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap());
                let _ = writeln!(f, "{} {} {} {} {} {}x{} {}", if p.render { 'R' } else { 'C' }, t(0), t(1), t(2), t(3), p.size[0], p.size[1], p.label);
            }
            let _ = f.flush();
        });
        unsafe { raw.addCompletedHandler(block2::RcBlock::as_ptr(&block)) };
    }
}
