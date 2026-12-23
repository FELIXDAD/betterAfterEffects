//! While one thread waits for the GPU the others go on: presenting a window and
//! destroying a texture do not wait with it (`vendor/wgpu-core/BAE-PATCH.md`).

use std::sync::mpsc;
use std::time::{Duration, Instant};

use bae_gpu::{testing::shared_context, wgpu};

#[test]
fn nobody_waits_behind_who_waits_for_the_gpu() {
    let Some(gpu) = shared_context() else { return };
    let (device, queue) = (gpu.device(), gpu.queue());
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(
            "@group(0) @binding(0) var<storage, read_write> out: array<u32>;
             @compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3<u32>) {
                 var x = id.x;
                 for (var i = 0u; i < 1024u; i++) { x = x * 1664525u + 1013904223u + i; }
                 out[id.x % 1024u] = x;
             }"
            .into(),
        ),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let out = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 4096,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: out.as_entire_binding(),
        }],
    });
    let submit = |dispatches: u32| {
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            for _ in 0..dispatches {
                pass.dispatch_workgroups(256, 1, 1);
            }
        }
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
    // As much as takes this GPU a quarter of a second.
    let mut dispatches = 1;
    while wait(submit(dispatches)) < Duration::from_millis(250) && dispatches < 1 << 16 {
        dispatches *= 2;
    }
    // A busy machine can keep any thread waiting: once without is enough.
    let mut seen = Vec::new();
    for _ in 0..10 {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: Default::default(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let index = submit(dispatches);
        let (sender, begun) = mpsc::channel();
        let (waited, took) = std::thread::scope(|scope| {
            let waiting = scope.spawn(move || {
                sender.send(()).unwrap();
                wait(index)
            });
            begun.recv().unwrap();
            std::thread::sleep(Duration::from_millis(20));
            let start = Instant::now();
            texture.destroy();
            let took = start.elapsed();
            (waiting.join().unwrap(), took)
        });
        seen.push((waited, took));
        if waited > Duration::from_millis(100) && took * 4 < waited {
            return;
        }
    }
    panic!("each time as long as the GPU took (waited, destroyed): {seen:?}");
}
