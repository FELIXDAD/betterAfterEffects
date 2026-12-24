//! While one thread waits for the GPU the others go on: presenting a window and
//! deleting a texture do not wait with it. A texture the GPU still reads stays
//! until it is done (`vendor/wgpu-core/BAE-PATCH.md`).

use std::sync::mpsc;
use std::time::{Duration, Instant};

use bae_gpu::{GpuContext, testing::shared_context, wgpu};

const SIZE: u32 = 512;
const ROUNDS: u32 = 30;

/// Reads the texture again and again; counts the texels that are not their own
/// number, and how often it ran.
const SHADER: &str = "
@group(0) @binding(0) var picture: texture_2d<u32>;
@group(0) @binding(1) var<storage, read_write> counted: array<atomic<u32>, 2>;
@compute @workgroup_size(8, 8) fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    var wrong = 0u;
    for (var i = 0u; i < 64u; i++) {
        let at = (id.xy + vec2(i * 61u, i * 17u)) % 512u;
        wrong += u32(textureLoad(picture, at, 0).x != at.y * 512u + at.x);
    }
    atomicAdd(&counted[0], wrong);
    atomicAdd(&counted[1], 1u);
}";

/// The name of the texture the GPU reads.
const READ: &str = "read by the GPU";

/// `texture` and what says whether wgpu still keeps it, whoever deleted it.
/// (macOS keeps a texture the GPU reads by itself, whatever wgpu does.)
#[cfg(target_os = "macos")]
fn watched(gpu: &GpuContext, texture: wgpu::Texture) -> (wgpu::Texture, impl Fn() -> bool + use<>) {
    use objc2::Message as _;
    use std::sync::{Arc, atomic::AtomicBool, atomic::Ordering::SeqCst};
    use wgpu::hal::{CopyExtent, api::Metal, metal::Device};

    let kept = Arc::new(AtomicBool::new(true));
    let gone = kept.clone();
    let desc = wgpu::TextureDescriptor {
        label: Some(READ),
        size: texture.size(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: texture.dimension(),
        format: texture.format(),
        usage: texture.usage(),
        view_formats: &[],
    };
    let extent = CopyExtent {
        width: SIZE,
        height: SIZE,
        depth: 1,
    };
    // SAFETY: the same texture once more, described as it is.
    let texture = unsafe {
        let raw = texture.as_hal::<Metal>().unwrap().raw_handle().retain();
        let let_go = Box::new(move || gone.store(false, SeqCst));
        let kind = objc2_metal::MTLTextureType::Type2D;
        let hal = Device::texture_from_raw(raw, desc.format, kind, 1, 1, extent, Some(let_go));
        (gpu.device()).create_texture_from_hal::<Metal>(hal, &desc, wgpu::TextureUses::RESOURCE)
    };
    (texture, move || kept.load(SeqCst))
}

#[cfg(not(target_os = "macos"))]
fn watched(gpu: &GpuContext, texture: wgpu::Texture) -> (wgpu::Texture, impl Fn() -> bool) {
    let kept = || {
        let report = gpu.device().generate_allocator_report().unwrap();
        report.allocations.iter().any(|a| a.name == READ)
    };
    (texture, kept)
}

/// A texture whose texels are what `value` makes of their number.
fn texture(gpu: &GpuContext, label: &str, value: impl Fn(u32) -> u32) -> wgpu::Texture {
    let size = wgpu::Extent3d {
        width: SIZE,
        height: SIZE,
        depth_or_array_layers: 1,
    };
    let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Uint,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let texels = (0..SIZE * SIZE).flat_map(|n| value(n).to_le_bytes());
    let layout = wgpu::TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(SIZE * 4),
        rows_per_image: None,
    };
    let data = texels.collect::<Vec<u8>>();
    (gpu.queue()).write_texture(texture.as_image_copy(), &data, layout, size);
    texture
}

#[test]
fn a_texture_deleted_while_another_thread_waits_stays_for_the_gpu() {
    let Some(gpu) = shared_context() else { return };
    let (device, queue) = (gpu.device(), gpu.queue());
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 8,
            usage,
            mapped_at_creation: false,
        })
    };
    use wgpu::BufferUsages as Usage;
    let counted = buffer(Usage::STORAGE | Usage::COPY_DST | Usage::COPY_SRC);
    let read = buffer(Usage::MAP_READ | Usage::COPY_DST);
    let submit = |texture: &wgpu::Texture, dispatches: u32| {
        let view = texture.create_view(&Default::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: counted.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.clear_buffer(&counted, 0, None);
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            for _ in 0..dispatches {
                pass.dispatch_workgroups(SIZE / 8, SIZE / 8, 1);
            }
        }
        encoder.copy_buffer_to_buffer(&counted, 0, &read, 0, 8);
        queue.submit([encoder.finish()])
    };
    // Returns how long it waited.
    let wait = |index| {
        let start = Instant::now();
        let wait = wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: None,
        };
        device.poll(wait).unwrap();
        start.elapsed()
    };
    let results = || {
        read.map_async(wgpu::MapMode::Read, .., |mapped| mapped.unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let bytes = read.get_mapped_range(..).unwrap().to_vec();
        read.unmap();
        let counts = bytes.as_chunks::<4>().0.iter();
        counts.map(|n| u32::from_le_bytes(*n)).collect::<Vec<_>>()
    };
    // As much as takes this GPU a quarter of a second.
    let numbers = texture(&gpu, "", |n| n);
    // (The first time it also prepares the shader.)
    wait(submit(&numbers, 1));
    let mut dispatches = 1;
    let took = loop {
        let took = wait(submit(&numbers, dispatches));
        if took > Duration::from_millis(60) || dispatches >= 1 << 11 {
            break took;
        }
        dispatches *= 2;
    };
    dispatches = (dispatches * 250 / took.as_millis().max(1) as u32).max(1);
    let expected = [0, dispatches * SIZE * SIZE];

    let mut seen = Vec::new();
    for round in 0..ROUNDS {
        let (numbers, still_there) = watched(&gpu, texture(&gpu, READ, |n| n));
        let index = submit(&numbers, dispatches);
        let (sender, begun) = mpsc::channel();
        let (waited, deleted, kept, done, others) = std::thread::scope(|scope| {
            let read = index.clone();
            let waiting = scope.spawn(move || {
                sender.send(()).unwrap();
                wait(read)
            });
            begun.recv().unwrap();
            std::thread::sleep(Duration::from_millis(20));
            let start = Instant::now();
            // Both ways to delete it.
            if round % 2 == 0 {
                numbers.destroy();
            }
            drop(numbers);
            let deleted = start.elapsed();
            // Its memory would now be somebody else's.
            let others = [(); 4].map(|()| texture(&gpu, "other", |n| !n));
            queue.submit([]);
            let kept = still_there();
            // Where the GPU is done, this does not wait.
            let done = device.poll(wgpu::PollType::Wait {
                submission_index: Some(index),
                timeout: Some(Duration::from_millis(5)),
            });
            (waiting.join().unwrap(), deleted, kept, done, others)
        });
        assert_eq!(results(), expected, "round {round}: {seen:?}");
        // Kept as long as the GPU read it, and no longer.
        assert!(kept || done.is_ok(), "round {round}: gone too early");
        assert!(!still_there(), "round {round}: never let go");
        drop(others);
        seen.push((waited, deleted, kept));
    }
    println!("{dispatches} dispatches; waited, deleted, still there: {seen:?}");
    // A busy machine can keep any thread waiting: once without is enough.
    let during = seen.iter().filter(|(waited, deleted, kept)| {
        *waited > Duration::from_millis(100) && *deleted * 4 < *waited && *kept
    });
    let during = during.count();
    assert!(during > 0, "each time as long as the GPU took: {seen:?}");
}
