//! Small writes into buffers, collected until the next submission.
//!
//! `queue.write_buffer` makes a staging buffer each time, whatever the size:
//! 13 µs on Direct3D 12, and a frame of many small layers wrote a few hundred
//! records of 16 to 500 bytes. Collected, records that follow one another in a
//! buffer are one write.

use std::collections::HashMap;
use std::thread::ThreadId;

use parking_lot::Mutex;

/// Writes that reach the queue with [`Self::flush`], or with the submission
/// they were [taken](Self::take) for. Every thread has its own: it submits
/// what it recorded, and nobody else's writes go before that.
#[derive(Debug, Default)]
pub struct LaterWrites(Mutex<HashMap<ThreadId, Writes>>);

/// The writes for one submission.
#[derive(Debug, Default)]
pub struct Writes {
    list: Vec<Write>,
    bytes: usize,
    pushed: usize,
}

#[derive(Debug)]
struct Write {
    buffer: wgpu::Buffer,
    offset: u64,
    bytes: Vec<u8>,
}

impl LaterWrites {
    /// Like [`wgpu::Queue::write_buffer`] at the next [`Self::flush`], which has
    /// to come before the commands that read `buffer` are submitted. The same
    /// alignment holds for `offset` and the length.
    pub fn push(&self, buffer: &wgpu::Buffer, offset: u64, bytes: &[u8]) {
        let mut threads = self.0.lock();
        let writes = threads.entry(std::thread::current().id()).or_default();
        writes.bytes += bytes.len();
        writes.pushed += 1;
        // Only the newest of the buffer: writes to one place keep their order.
        match writes.list.iter_mut().rev().find(|w| w.buffer == *buffer) {
            Some(w) if w.offset + w.bytes.len() as u64 == offset => {
                w.bytes.extend_from_slice(bytes);
            }
            _ => writes.list.push(Write {
                buffer: buffer.clone(),
                offset,
                bytes: bytes.to_vec(),
            }),
        }
    }

    /// Puts everything this thread pushed on the queue.
    pub fn flush(&self, queue: &wgpu::Queue) {
        self.take().put(queue);
    }

    /// What this thread pushed, for commands submitted later (by any thread).
    pub fn take(&self) -> Writes {
        let own = std::thread::current().id();
        self.0.lock().remove(&own).unwrap_or_default()
    }

    /// Bytes this thread pushed since the last [`Self::flush`] or
    /// [`Self::take`].
    pub fn waiting(&self) -> usize {
        let own = std::thread::current().id();
        self.0.lock().get(&own).map_or(0, |w| w.bytes)
    }

    /// How often this thread pushed since then ([`Writes::pushed`]).
    pub fn pushed(&self) -> usize {
        let own = std::thread::current().id();
        self.0.lock().get(&own).map_or(0, Writes::pushed)
    }
}

impl Writes {
    /// How many writes to the queue they are.
    pub fn count(&self) -> usize {
        self.list.len()
    }

    /// How often something was pushed: about as many passes as the commands that read
    /// them have, each pass of an effect has values of its own.
    pub fn pushed(&self) -> usize {
        self.pushed
    }

    /// Puts them on the queue: right before the commands that read them are
    /// submitted, and after all the commands before those. A write takes
    /// effect before whatever is submitted next.
    pub fn put(self, queue: &wgpu::Queue) {
        for w in self.list {
            queue.write_buffer(&w.buffer, w.offset, &w.bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_that_follow_one_another_are_one_write() {
        let Some(gpu) = crate::testing::shared_context() else {
            return;
        };
        let device = gpu.device();
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 16,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let (a, b) = (
            buffer(wgpu::BufferUsages::COPY_SRC),
            buffer(wgpu::BufferUsages::COPY_SRC),
        );
        let later = LaterWrites::default();
        later.push(&a, 0, &[1; 4]);
        later.push(&b, 0, &[9; 4]);
        later.push(&a, 4, &[2; 4]);
        later.push(&a, 12, &[4; 4]);
        // Over an earlier one: the later write wins.
        later.push(&a, 4, &[3; 4]);
        later.push(&a, 8, &[5; 4]);
        assert_eq!(later.waiting(), 24);
        // Another thread has none of them.
        std::thread::scope(|scope| {
            scope.spawn(|| assert_eq!(later.take().count(), 0));
        });
        let writes = later.take();
        assert_eq!((writes.count(), later.waiting()), (4, 0));
        writes.put(gpu.queue());

        let out = buffer(wgpu::BufferUsages::MAP_READ);
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&a, 0, &out, 0, 16);
        gpu.queue().submit([encoder.finish()]);
        out.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
        gpu.wait_idle().unwrap();
        let bytes = out.slice(..).get_mapped_range().unwrap().to_vec();
        assert_eq!(bytes, [[1; 4], [3; 4], [5; 4], [4; 4]].concat());
    }
}
