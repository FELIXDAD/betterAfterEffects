//! Parameters of draws and dispatches: every thread takes places in a ring
//! buffer of its own, written together before the submission that reads them
//! ([`LaterWrites`]).

use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use parking_lot::Mutex;

use crate::LaterWrites;

/// Size of a ring. 4 MiB = 16384 slots of 256 bytes: far more than one frame
/// uses. A thread submits all of a frame before it draws the next.
pub const RING_SIZE: u64 = 4 << 20;

/// Threads with a ring of their own; any more share the last one.
const RINGS: usize = 32;

/// The rings of one device ([`crate::GpuContext::uniforms`]).
///
/// Every thread has its own. A heavy frame's commands wait seconds for the GPU
/// before they are submitted; what other threads draw meanwhile can be more
/// than a ring holds, and writes reach the GPU before whatever is submitted
/// next: in one ring they would replace the waiting frame's parameters.
#[derive(Debug)]
pub struct Uniforms {
    device: wgpu::Device,
    /// By [`thread_number`], made when the thread first draws.
    rings: [OnceLock<Ring>; RINGS],
    align: u64,
    later: Arc<LaterWrites>,
}

/// One buffer, slots handed out round-robin.
#[derive(Debug)]
struct Ring {
    buffer: wgpu::Buffer,
    cursor: AtomicU64,
}

impl Uniforms {
    pub(crate) fn new(device: &wgpu::Device, later: Arc<LaterWrites>) -> Self {
        Self {
            device: device.clone(),
            rings: [const { OnceLock::new() }; RINGS],
            align: u64::from(device.limits().min_uniform_buffer_offset_alignment).max(16),
            later,
        }
    }

    /// The calling thread's ring.
    fn ring(&self) -> &Ring {
        self.rings[thread_number().min(RINGS - 1)].get_or_init(|| {
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("bae.uniform_ring"),
                size: RING_SIZE,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                // Created mapped (zeroed) so wgpu considers the whole ring
                // initialized: otherwise its lazy zero fill of "uninitialized"
                // bound ranges can race with slots written by other threads.
                mapped_at_creation: true,
            });
            buffer.unmap();
            Ring {
                buffer,
                cursor: AtomicU64::new(0),
            }
        })
    }

    /// Puts `bytes` into a slot; returns its offset, for [`Self::binding`] on
    /// the same thread. They reach the GPU with the thread's collected writes
    /// ([`crate::GpuContext::flush_writes`]).
    pub fn push(&self, bytes: &[u8]) -> u64 {
        let ring = self.ring();
        let len = (bytes.len().max(16) as u64).div_ceil(self.align) * self.align;
        loop {
            let at = ring.cursor.fetch_add(len, Ordering::Relaxed) % RING_SIZE;
            if at + len <= RING_SIZE {
                // The whole slot, so that the next one follows it.
                let mut slot = bytes.to_vec();
                slot.resize(len as usize, 0);
                self.later.push(&ring.buffer, at, &slot);
                return at;
            }
        }
    }

    /// `size` bytes of the calling thread's ring from `offset`.
    pub fn binding(&self, offset: u64, size: u64) -> wgpu::BindingResource<'_> {
        wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &self.ring().buffer,
            offset,
            size: NonZeroU64::new(size),
        })
    }
}

/// The calling thread's number: the lowest no other running thread has.
fn thread_number() -> usize {
    static TAKEN: Mutex<Vec<bool>> = Mutex::new(Vec::new());
    struct Number(usize);
    impl Drop for Number {
        fn drop(&mut self) {
            TAKEN.lock()[self.0] = false;
        }
    }
    thread_local! {
        static NUMBER: Number = {
            let mut taken = TAKEN.lock();
            let free = taken.iter().position(|t| !t).unwrap_or(taken.len());
            if free == taken.len() {
                taken.push(true);
            } else {
                taken[free] = true;
            }
            Number(free)
        };
    }
    NUMBER.with(|n| n.0)
}
