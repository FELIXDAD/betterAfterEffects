//! LOCAL PROFILING ONLY (never committed): GPU time of every pass, appended to $BAE_PASS_LOG.
use alloc::{string::{String, ToString}, vec::Vec, sync::Arc};
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_foundation::{ns_string, NSRange, NSString};
use objc2_metal::*;
use std::io::Write as _;
use parking_lot::Mutex;

const N: usize = 4096;
pub struct Buf(Retained<ProtocolObject<dyn MTLCounterSampleBuffer>>);
unsafe impl Send for Buf {}
unsafe impl Sync for Buf {}
// (Given back when its commands were never submitted.)
impl Drop for Buf { fn drop(&mut self) { *MADE.lock() -= 1; } }
static FREE: Mutex<Vec<Buf>> = Mutex::new(Vec::new());
static MADE: Mutex<usize> = Mutex::new(0);
static LOG: Mutex<Option<std::io::BufWriter<std::fs::File>>> = Mutex::new(None);

pub struct Pass { pub label: String, pub at: usize, pub render: bool, pub size: [usize; 2] }
#[derive(Default)]
pub struct Timer { pub buf: Option<Buf>, pub passes: Vec<Pass> }

fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("BAE_PASS_LOG").is_some())
}
impl Timer {
    /// First of 4 sample indices for a new pass.
    pub fn begin(&mut self, device: &ProtocolObject<dyn MTLDevice>, label: &str, render: bool, size: [usize; 2]) -> Option<(Retained<ProtocolObject<dyn MTLCounterSampleBuffer>>, usize)> {
        if !on() { return None; }
        if self.buf.is_none() {
            self.buf = FREE.lock().pop();
            if self.buf.is_none() {
                let mut made = MADE.lock();
                if *made >= 24 { return None; }
                let d = MTLCounterSampleBufferDescriptor::new();
                d.setStorageMode(MTLStorageMode::Shared);
                unsafe { d.setSampleCount(N) };
                let sets = device.counterSets().unwrap();
                let set = sets.iter().find(|c| &*c.name() == ns_string!("timestamp")).unwrap();
                d.setCounterSet(Some(&set));
                match device.newCounterSampleBufferWithDescriptor_error(&d) {
                    Ok(b) => { *made += 1; self.buf = Some(Buf(b)); }
                    Err(_) => return None,
                }
            }
        }
        let at = self.passes.len() * 4;
        if at + 4 > N { return None; }
        self.passes.push(Pass { label: label.to_string(), at, render, size });
        Some((self.buf.as_ref().unwrap().0.clone(), at))
    }
    pub fn rename(&mut self, label: &str) { if let Some(p) = self.passes.last_mut() { p.label = label.to_string(); } }
    pub fn finish(&mut self, raw: &ProtocolObject<dyn MTLCommandBuffer>) {
        let Some(buf) = self.buf.take() else { return };
        let passes = core::mem::take(&mut self.passes);
        let cell = Mutex::new(Some((buf, passes)));
        let block = block2::RcBlock::new(move |cb: core::ptr::NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
            let Some((buf, passes)) = cell.lock().take() else { return };
            let cb = unsafe { cb.as_ref() };
            let mut log = LOG.lock();
            let f = log.get_or_insert_with(|| std::io::BufWriter::new(std::fs::File::create(std::env::var_os("BAE_PASS_LOG").unwrap()).unwrap()));
            let _ = cb;
            if let Some(data) = unsafe { buf.0.resolveCounterRange(NSRange::new(0, passes.len() * 4)) } {
                let bytes = data.to_vec();
                let t = |i: usize| u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap());
                for p in &passes {
                    let (a, b, c, d) = (t(p.at), t(p.at + 1), t(p.at + 2), t(p.at + 3));
                    let _ = writeln!(f, "{} {} {} {} {} {}x{} {}", if p.render { 'R' } else { 'C' }, a, b, c, d, p.size[0], p.size[1], p.label);
                }
            }
            let _ = f.flush();
            FREE.lock().push(buf);
        });
        unsafe { raw.addCompletedHandler(block2::RcBlock::as_ptr(&block)) };
    }
}
