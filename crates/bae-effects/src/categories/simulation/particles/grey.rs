//! How light a layer is on a grid, for the simulations that go by it.
use crate::gpu::{self, Binding, Kernel, KernelKey, KernelSource, Resource, UniformWriter};
use crate::{EffectTarget, common};
use bae_gpu::transfer::{PendingReadback, TextureReadback};
use bae_gpu::wgpu;
use bae_render::{GpuImage, RenderError};
use std::sync::{Arc, Mutex};

const LABEL: &str = "bae.effects.grey";

/// A picture, the grid, and how much each channel counts.
type Of = (Option<u64>, [u32; 2], [u32; 3]);

struct Known {
    of: Of,
    grey: Arc<[f32]>,
}

struct Reading {
    of: Of,
    read: PendingReadback,
}

/// The last one.
#[derive(Default)]
pub(super) struct Greys {
    known: Mutex<Option<Known>>,
    reading: Mutex<Option<Reading>>,
}

fn kernel(rt: &gpu::Runtime) -> Result<Arc<Kernel>, RenderError> {
    let key = KernelKey {
        owner: Arc::from(LABEL),
        entry: Arc::from("mean"),
        variant: 0,
    };
    rt.kernel(&key, || {
        Ok(KernelSource {
            label: LABEL,
            wgsl: bae_gpu::wgsl!("grey.wgsl").into(),
            entry: "mean",
            bindings: vec![
                (0, Binding::Uniform(32)),
                (1, Binding::Texture),
                (2, Binding::Storage(wgpu::TextureFormat::R32Float)),
            ],
            workgroup: [8, 8, 1],
        })
    })
}

pub(super) fn prewarm(rt: &gpu::Runtime) -> Result<(), RenderError> {
    kernel(rt).map(|_| ())
}

/// The mean of `map`'s pixels on every node, on its way back.
fn read(
    target: &mut dyn EffectTarget,
    map: &GpuImage,
    size: [u32; 2],
    counts: [f32; 3],
) -> Result<PendingReadback, RenderError> {
    let map = common::premultiplied(target, map)?;
    let rt = gpu::runtime(target.gpu());
    let texture = rt.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(LABEL),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Float,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let kernel = kernel(&rt)?;
    let view = texture.create_view(&Default::default());
    let resources = [
        Resource::Uniform,
        Resource::View(&map.view),
        Resource::View(&view),
    ];
    let group = rt.bind_group(&kernel, &resources);
    let [w, h] = map.rect.size();
    let mut u = UniformWriter::with_size(32);
    u.u32(0, w).u32(4, h).u32(8, size[0]).u32(12, size[1]);
    u.f32s(16, &counts);
    let offset = rt.uniform(&u.bytes);
    let mut pass = target.encoder().begin_compute_pass(&Default::default());
    gpu::dispatch(&mut pass, &kernel, &group, &[offset], size);
    drop(pass);
    target.flush();
    TextureReadback::start(target.gpu(), &texture).map_err(|e| RenderError::Other(e.to_string()))
}

impl Greys {
    /// How light `map` is on every node of a grid of `size`; an error of its own where
    /// nothing may wait for the GPU.
    pub fn of(
        &self,
        target: &mut dyn EffectTarget,
        map: &GpuImage,
        size: [u32; 2],
        counts: [f32; 3],
    ) -> Result<Arc<[f32]>, RenderError> {
        let of = (map.content_key(), size, counts.map(f32::to_bits));
        if let Some(known) = &*self.known.lock().unwrap()
            && of.0.is_some()
            && known.of == of
        {
            return Ok(known.grey.clone());
        }
        let failed = |e: bae_gpu::GpuError| RenderError::Other(e.to_string());
        let gpu = target.gpu().clone();
        let waits = !bae_render::is_interactive_thread();
        let mut reading = self.reading.lock().unwrap();
        if reading.as_ref().is_none_or(|r| r.of != of) || waits {
            let read = read(target, map, size, counts)?;
            *reading = Some(Reading { of, read });
        }
        let read = if waits {
            reading.take().unwrap().read.wait(&gpu)
        } else {
            let _ = gpu.device().poll(wgpu::PollType::Poll);
            match reading.as_ref().unwrap().read.try_finish() {
                Some(read) => read,
                None => return Err(bae_render::warming_up("a map of a simulation")),
            }
        };
        *reading = None;
        let data = read.map_err(failed)?.data;
        let grey = data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_ne_bytes(*b));
        let grey: Arc<[f32]> = grey.collect();
        *self.known.lock().unwrap() = Some(Known {
            of,
            grey: grey.clone(),
        });
        Ok(grey)
    }
}
