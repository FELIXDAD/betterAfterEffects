//! Reads the brightness of a part of a picture, made smaller on the way.

use std::sync::{Mutex, PoisonError, mpsc};

use bae_gpu::{GpuContext, wgpu};

/// A part of a picture: `size` pixels, each `factor` by `factor` of the picture's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub corner: [u32; 2],
    pub size: [u32; 2],
    pub factor: u32,
    pub field: u32,
}

pub struct Shrink {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    area: wgpu::Buffer,
    /// What the shader writes and what is read, grown to the largest part so far.
    held: Mutex<Option<[wgpu::Buffer; 2]>>,
}

impl Shrink {
    pub fn new(d: &wgpu::Device) -> Self {
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mask picture"),
            source: wgpu::ShaderSource::Wgsl(crate::packed::wgsl!("shrink.wgsl").into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty,
            count: None,
        };
        let buffer = |ty| wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mask picture"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(1, buffer(wgpu::BufferBindingType::Uniform)),
                entry(
                    2,
                    buffer(wgpu::BufferBindingType::Storage { read_only: false }),
                ),
            ],
        });
        let pipeline_layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mask picture"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        Self {
            pipeline: d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("mask picture"),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some("shrink"),
                compilation_options: Default::default(),
                cache: None,
            }),
            layout,
            area: d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mask picture part"),
                size: 24,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            held: Mutex::default(),
        }
    }

    /// The brightness of `area`, row by row. Waits for the GPU.
    pub fn read(
        &self,
        gpu: &GpuContext,
        picture: &wgpu::Texture,
        area: Area,
    ) -> Result<Vec<f32>, String> {
        let d = gpu.device();
        let [w, h] = area.size;
        let bytes = u64::from(w) * u64::from(h) * 4;
        // Taken while it is mapped: what ends midway leaves no mapped buffer behind.
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let [written, staging] =
            held.take()
                .filter(|b| b[0].size() >= bytes)
                .unwrap_or_else(|| {
                    use wgpu::BufferUsages as U;
                    [U::STORAGE | U::COPY_SRC, U::MAP_READ | U::COPY_DST].map(|usage| {
                        d.create_buffer(&wgpu::BufferDescriptor {
                            label: Some("mask picture light"),
                            size: bytes.next_multiple_of(1 << 16),
                            usage,
                            mapped_at_creation: false,
                        })
                    })
                });
        let words = [
            area.corner[0],
            area.corner[1],
            w,
            h,
            area.factor,
            area.field,
        ];
        let uniform: Vec<u8> = words.into_iter().flat_map(u32::to_le_bytes).collect();
        gpu.queue().write_buffer(&self.area, 0, &uniform);
        let view = picture.create_view(&Default::default());
        let resources = [
            wgpu::BindingResource::TextureView(&view),
            self.area.as_entire_binding(),
            written.as_entire_binding(),
        ];
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mask picture"),
            layout: &self.layout,
            entries: &std::array::from_fn::<_, 3, _>(|i| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: resources[i].clone(),
            }),
        });
        let mut encoder = d.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        }
        encoder.copy_buffer_to_buffer(&written, 0, &staging, 0, bytes);
        let submission = gpu.queue().submit([encoder.finish()]);
        let (send, mapped) = mpsc::channel();
        staging.map_async(wgpu::MapMode::Read, ..bytes, move |result| {
            let _ = send.send(result);
        });
        let mut got = None;
        gpu.wait_for(submission, || {
            got = mapped.try_recv().ok();
            got.is_some()
        })
        .map_err(|e| e.to_string())?;
        got.expect("ready").map_err(|e| e.to_string())?;
        let data = staging
            .get_mapped_range(..bytes)
            .map_err(|e| e.to_string())?;
        let four = data.as_chunks::<4>().0;
        let light = four.iter().map(|b| f32::from_le_bytes(*b)).collect();
        drop(data);
        staging.unmap();
        *held = Some([written, staging]);
        Ok(light)
    }
}
