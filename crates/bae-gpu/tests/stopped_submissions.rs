//! A command buffer the system stops ([`bae_gpu::stopped_submissions`]). One
//! that waits for an event nobody signals is stopped after five seconds, the
//! GPU free for everyone else meanwhile.
#![cfg(target_os = "macos")]

use std::sync::atomic::{AtomicU32, Ordering};

use bae_gpu::wgpu;
use bae_gpu::{stopped_submissions, testing, transfer, warm_up};
use objc2_metal::{MTLCommandBuffer, MTLDevice};

#[test]
fn stopped_commands_are_counted_before_they_count_as_done() {
    static REDRAWS: AtomicU32 = AtomicU32::new(0);
    let Some(gpu) = testing::shared_context() else {
        return;
    };
    let device = gpu.device();
    let texture = |rgba: [u8; 4]| {
        let size = wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let copy = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: None,
        };
        (gpu.queue()).write_texture(texture.as_image_copy(), &rgba, copy, size);
        texture
    };
    let read = |t: &wgpu::Texture| transfer::read_texture(&gpu, t).unwrap().data;

    let fine = texture([1, 2, 3, 4]);
    assert_eq!(read(&fine), [1, 2, 3, 4]);
    assert_eq!(stopped_submissions(), 0);
    warm_up::set_redraw(|| {
        REDRAWS.fetch_add(1, Ordering::Relaxed);
    });

    let mut stuck = device.create_command_encoder(&Default::default());
    // SAFETY: only adds a wait to the open command buffer.
    unsafe {
        let device = device.as_hal::<wgpu::hal::api::Metal>().unwrap();
        let never = device.raw_device().newSharedEvent().unwrap();
        stuck.as_hal_mut::<wgpu::hal::api::Metal, _, _>(|encoder| {
            let buffer = encoder.unwrap().raw_command_buffer().unwrap();
            buffer.encodeWaitForEvent_value(never.as_ref(), 1);
        });
    }
    // In the middle of a submission: neither its first nor its last.
    let empty = || device.create_command_encoder(&Default::default()).finish();
    gpu.queue().submit([empty(), stuck.finish(), empty()]);
    gpu.wait_idle().unwrap();
    assert_eq!(stopped_submissions(), 1);
    assert_eq!(REDRAWS.load(Ordering::Relaxed), 1);

    // What follows is drawn.
    let after = texture([5, 6, 7, 8]);
    assert_eq!(read(&after), [5, 6, 7, 8]);
    assert_eq!(stopped_submissions(), 1);
}
