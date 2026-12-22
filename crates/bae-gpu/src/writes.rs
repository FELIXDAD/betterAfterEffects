//! Small writes into buffers, collected until the next submission.
//!
//! `queue.write_buffer` makes a staging buffer each time, whatever the size:
//! 13 µs on Direct3D 12, and a frame of many small layers wrote a few hundred
//! records of 16 to 500 bytes. Collected, records that follow one another in a
//! buffer are one write.

use parking_lot::Mutex;

/// Writes that reach the queue with [`Self::flush`].
#[derive(Debug, Default)]
pub struct LaterWrites(Mutex<Vec<Write>>);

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
        let mut writes = self.0.lock();
        // Only the newest of the buffer: writes to one place keep their order.
        match writes.iter_mut().rev().find(|w| w.buffer == *buffer) {
            Some(w) if w.offset + w.bytes.len() as u64 == offset => {
                w.bytes.extend_from_slice(bytes);
            }
            _ => writes.push(Write {
                buffer: buffer.clone(),
                offset,
                bytes: bytes.to_vec(),
            }),
        }
    }

    /// Writes everything collected so far, of every thread: when it returns,
    /// all that this thread pushed is on the queue.
    pub fn flush(&self, queue: &wgpu::Queue) {
        // Held for the writes: another thread that finds nothing left to write
        // must not submit before they are done.
        let mut writes = self.0.lock();
        for w in writes.drain(..) {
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
        assert_eq!(later.0.lock().len(), 4);
        later.flush(gpu.queue());
        assert!(later.0.lock().is_empty());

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
