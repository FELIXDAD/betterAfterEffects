//! Alembic models ([`crate::model::abc`]): the vertices of a frame, computed
//! on the graphics card (`gpu/film.wgsl`) from the samples as the file has
//! them. A frame sends the points it needs that are not there yet.

use std::sync::{Arc, Weak};

use bae_gpu::wgpu;
use bae_gpu::wgpu::util::DeviceExt;

use super::pose::{MOVING_FLOATS, rows, storage, vertices};
use crate::model::Model;
use crate::model::abc::{Film, Frame, FramePart, Sample};

/// As in `film.wgsl`.
const GROUP: u32 = 64;
const ROW: u32 = 65535;

#[derive(Clone)]
pub(super) struct FilmPipeline {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
}

/// What stays the same of a film.
pub(super) struct GpuFilm {
    /// Per part: the point of each vertex.
    cuts: Vec<wgpu::Buffer>,
    /// Per mesh without normals: the neighbours of its points.
    rounds: Vec<Option<wgpu::Buffer>>,
    /// The samples of the last frames.
    samples: Vec<(Weak<Sample>, wgpu::Buffer)>,
    /// Bound where there is nothing.
    none: wgpu::Buffer,
}

impl GpuFilm {
    pub(super) fn of(device: &wgpu::Device, film: &Film) -> Self {
        let words = |label: &str, w: &[u32]| storage(device, label, bytemuck::cast_slice(w));
        Self {
            cuts: (film.cuts.iter())
                .map(|c| words("bae-render.film.places", &c.points))
                .collect(),
            rounds: (film.rounds.iter())
                .map(|r| {
                    let r = r.as_ref()?;
                    let mut list = r.first.clone();
                    list.extend_from_slice(r.pairs.as_flattened());
                    Some(words("bae-render.film.round", &list))
                })
                .collect(),
            samples: Vec::new(),
            none: words("bae-render.film.none", &[0; 4]),
        }
    }

    /// The buffer of a sample.
    fn sample(&mut self, device: &wgpu::Device, sample: &Arc<Sample>) -> wgpu::Buffer {
        let own = |(held, _): &&(Weak<Sample>, wgpu::Buffer)| {
            std::ptr::eq(held.as_ptr(), Arc::as_ptr(sample))
        };
        if let Some((_, buffer)) = self.samples.iter().find(own) {
            return buffer.clone();
        }
        let values = bytemuck::cast_slice(&sample.values);
        let buffer = storage(device, "bae-render.film.sample", values);
        self.samples.push((Arc::downgrade(sample), buffer.clone()));
        buffer
    }

    /// Lets go of the samples `frame` does not use.
    fn keep(&mut self, frame: &Frame) {
        let parts = || frame.parts.iter();
        let used = |held: &Weak<Sample>| {
            let of = |s: &Arc<Sample>| std::ptr::eq(held.as_ptr(), Arc::as_ptr(s));
            parts().any(|p| p.points.iter().any(of) || p.normals.iter().flatten().any(of))
        };
        self.samples.retain(|(held, _)| used(held));
    }
}

impl FilmPipeline {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bae-render.film"),
            source: wgpu::ShaderSource::Wgsl(
                bae_gpu::wgsl_str!(include_str!("../gpu/film.wgsl")).into(),
            ),
        });
        let read = wgpu::BufferBindingType::Storage { read_only: true };
        let write = wgpu::BufferBindingType::Storage { read_only: false };
        let entries: Vec<_> = (0..8)
            .map(|binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: match binding {
                        0 => wgpu::BufferBindingType::Uniform,
                        7 => write,
                        _ => read,
                    },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            })
            .collect();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bae-render.film"),
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bae-render.film"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        Self {
            pipeline: device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("bae-render.film"),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some("cs_film"),
                compilation_options: Default::default(),
                cache: None,
            }),
            layout,
        }
    }

    /// Records what computes the vertices of `frame`, a buffer for each part
    /// of `model` that has faces.
    pub(super) fn encode(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        model: &Model,
        film: &Film,
        gpu: &mut GpuFilm,
        frame: &Frame,
    ) -> Vec<wgpu::Buffer> {
        gpu.keep(frame);
        let parts = model.parts.iter().zip(&frame.parts).enumerate();
        parts
            .filter(|(_, (part, _))| !part.indices.is_empty())
            .map(|(k, (_, now))| self.part(device, encoder, film, gpu, k, now))
            .collect()
    }

    fn part(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        film: &Film,
        gpu: &mut GpuFilm,
        k: usize,
        now: &FramePart,
    ) -> wgpu::Buffer {
        let cut = &film.cuts[k];
        let count = cut.points.len() as u32;
        let most = device.limits().max_storage_buffer_binding_size;
        let wide = |floats: usize| (floats * size_of::<f32>()) as u64;
        let largest =
            wide(now.points[0].values.len() * 3).max(wide(count as usize * MOVING_FLOATS));
        let round = gpu.rounds[cut.mesh].clone();
        if largest.max(round.as_ref().map_or(0, wgpu::Buffer::size)) > most {
            // More than the graphics card reads at once.
            return vertices(device, &now.vertices(cut, film.rounds[cut.mesh].as_ref()));
        }
        let moved = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bae-render.pose.vertices"),
            size: wide(count as usize * MOVING_FLOATS),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        if !now.shown {
            // All in one point: nothing of it is seen.
            return moved;
        }
        let mut job = vec![
            count,
            now.points[0].values.len() as u32,
            now.part.to_bits(),
            u32::from(now.normals.is_some()),
        ];
        job.extend(rows(&now.place).as_flattened().iter().map(|v| v.to_bits()));
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("bae-render.film.job"),
            contents: bytemuck::cast_slice(&job),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let points = now.points.each_ref().map(|s| gpu.sample(device, s));
        let normals = match &now.normals {
            Some(n) => n.each_ref().map(|s| gpu.sample(device, s)),
            None => [gpu.none.clone(), gpu.none.clone()],
        };
        let round = round.unwrap_or_else(|| gpu.none.clone());
        let buffers = [
            &uniform,
            &points[0],
            &points[1],
            &gpu.cuts[k],
            &round,
            &normals[0],
            &normals[1],
            &moved,
        ];
        let entries: Vec<_> = (buffers.iter().enumerate())
            .map(|(binding, buffer)| wgpu::BindGroupEntry {
                binding: binding as u32,
                resource: buffer.as_entire_binding(),
            })
            .collect();
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bae-render.film"),
            layout: &self.layout,
            entries: &entries,
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("bae-render.film"),
            timestamp_writes: None,
        });
        let groups = count.div_ceil(GROUP);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        // Past one row the last is computed whole: the shader stops at the
        // last vertex.
        pass.dispatch_workgroups(groups.min(ROW), groups.div_ceil(ROW), 1);
        drop(pass);
        moved
    }
}
