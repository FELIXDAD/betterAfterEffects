//! Buffers that are written as they are made.

/// `wgpu::util::DeviceExt::create_buffer_init`, for a graphics card that may have no memory
/// for the buffer. wgpu's ends the program then.
pub trait BufferInit {
    /// A buffer of `desc.contents`. Without memory for it an error has gone to the device
    /// ([`crate::out_of_memory_errors`]), and nothing is drawn with what comes back: whoever
    /// draws a frame sees that, and draws it with less or not at all.
    fn buffer_init(&self, desc: &wgpu::util::BufferInitDescriptor<'_>) -> wgpu::Buffer;
}

impl BufferInit for wgpu::Device {
    fn buffer_init(&self, desc: &wgpu::util::BufferInitDescriptor<'_>) -> wgpu::Buffer {
        let length = desc.contents.len();
        let size = (length as u64).next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
        let buffer = self.create_buffer(&wgpu::BufferDescriptor {
            label: desc.label,
            size,
            usage: desc.usage,
            mapped_at_creation: size > 0,
        });
        if size > 0
            && let Ok(mut bytes) = buffer.slice(..).get_mapped_range_mut()
        {
            bytes.slice(..length).copy_from_slice(desc.contents);
            drop(bytes);
            buffer.unmap();
        }
        buffer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc(contents: &[u8], usage: wgpu::BufferUsages) -> wgpu::util::BufferInitDescriptor<'_> {
        wgpu::util::BufferInitDescriptor {
            label: Some("test"),
            contents,
            usage,
        }
    }

    #[test]
    fn a_buffer_holds_what_it_is_made_of() {
        let Some(gpu) = crate::testing::shared_context() else {
            return;
        };
        let read = wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ;
        for bytes in [&[1u8, 2, 3, 4, 5][..], &[7; 8], &[]] {
            let made = (gpu.device()).buffer_init(&desc(bytes, wgpu::BufferUsages::COPY_SRC));
            assert_eq!(made.size(), (bytes.len() as u64).next_multiple_of(4));
            if bytes.is_empty() {
                continue;
            }
            let out = gpu.device().create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: made.size(),
                usage: read,
                mapped_at_creation: false,
            });
            let mut encoder = gpu.device().create_command_encoder(&Default::default());
            encoder.copy_buffer_to_buffer(&made, 0, &out, 0, made.size());
            gpu.queue().submit([encoder.finish()]);
            out.slice(..)
                .map_async(wgpu::MapMode::Read, |mapped| mapped.unwrap());
            gpu.wait_idle().unwrap();
            assert_eq!(
                out.slice(..).get_mapped_range().unwrap()[..bytes.len()],
                *bytes
            );
        }
    }

    /// wgpu's own ends the program where a buffer cannot be made.
    #[test]
    fn one_that_cannot_be_made_is_an_error_of_the_device() {
        let Some(gpu) = crate::testing::shared_context() else {
            return;
        };
        let scope = gpu.device().push_error_scope(wgpu::ErrorFilter::Validation);
        // (No device has one that is mapped to be read and written.)
        let never = wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::MAP_WRITE;
        let _buffer = gpu.device().buffer_init(&desc(&[1, 2, 3, 4], never));
        assert!(pollster::block_on(scope.pop()).is_some());
    }
}
