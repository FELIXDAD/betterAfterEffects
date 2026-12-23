//! What is written into a buffer while the first submission that binds it is on
//! its way stays: wgpu zeroes the parts nobody wrote before with that
//! submission (`vendor/wgpu-core/BAE-PATCH.md`).

use std::sync::mpsc;

use bae_gpu::{testing::shared_context, wgpu};

const SLOT: usize = 256;
const SLOTS: usize = 256;
const ROUNDS: usize = 60;

#[test]
fn writes_survive_a_first_submission() {
    let Some(gpu) = shared_context() else { return };
    let device = gpu.device();
    let queue = gpu.queue();
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(
            "@group(0) @binding(0) var<storage, read> data: array<vec4<u32>>;
             @group(0) @binding(1) var<storage, read_write> out: array<vec4<u32>>;
             @compute @workgroup_size(1) fn main() { out[0] = data[0]; }"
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
    let size = (SLOT * SLOTS) as u64;
    let create = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let out = create(wgpu::BufferUsages::STORAGE);
    let read = create(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
    let (send, receive) = mpsc::channel::<wgpu::CommandEncoder>();
    let (sent, done) = mpsc::channel();
    let submitter = {
        let queue = queue.clone();
        std::thread::spawn(move || {
            for encoder in receive {
                queue.submit([encoder.finish()]);
                sent.send(()).unwrap();
            }
        })
    };
    let mut lost = 0;
    for _ in 0..ROUNDS {
        let data = create(
            wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
        );
        let ones = [1u8; SLOT];
        queue.write_buffer(&data, 0, &ones);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: data.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: out.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        // The first part is submitted by another thread while the records of
        // the next ones are written.
        send.send(encoder).unwrap();
        for slot in 1..SLOTS {
            queue.write_buffer(&data, (slot * SLOT) as u64, &ones);
        }
        done.recv().unwrap();
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&data, 0, &read, 0, size);
        queue.submit([encoder.finish()]);
        read.slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.unwrap());
        gpu.wait_idle().unwrap();
        let bytes = read.slice(..).get_mapped_range().unwrap().to_vec();
        read.unmap();
        let gone = bytes.chunks(SLOT).filter(|slot| slot.contains(&0)).count();
        lost += gone;
    }
    drop(send);
    submitter.join().unwrap();
    assert_eq!(lost, 0, "writes lost in {ROUNDS} rounds");
}
