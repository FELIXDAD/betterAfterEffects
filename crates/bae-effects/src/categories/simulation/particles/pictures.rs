//! Pictures of layers on a grid, for the simulations that go by them.
use crate::gpu::{self, Binding, Kernel, KernelKey, KernelSource, Resource, UniformWriter};
use crate::{EffectTarget, common};
use bae_gpu::transfer::{PendingReadback, TextureReadback};
use bae_gpu::wgpu;
use bae_render::{GpuImage, RenderError};
use std::sync::{Arc, Mutex};

const LABEL: &str = "bae.effects.pictures";
/// How many are kept.
const MOST: usize = 12;

/// Which picture, and the grid.
type Of = (Option<u64>, [u32; 2]);

/// The mean of what every node covers: premultiplied, row by row.
pub(super) type Cells = Arc<[[f32; 4]]>;

/// The last ones, and those on their way.
#[derive(Default)]
pub(super) struct Pictures {
    known: Mutex<Vec<(Of, Cells)>>,
    reading: Mutex<Vec<(Of, PendingReadback)>>,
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
            wgsl: bae_gpu::wgsl!("pictures.wgsl").into(),
            entry: "mean",
            bindings: vec![
                (0, Binding::Uniform(16)),
                (1, Binding::Texture),
                (2, Binding::Storage(wgpu::TextureFormat::Rgba32Float)),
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
        format: wgpu::TextureFormat::Rgba32Float,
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
    let mut u = UniformWriter::with_size(16);
    u.u32(0, w).u32(4, h).u32(8, size[0]).u32(12, size[1]);
    let offset = rt.uniform(&u.bytes);
    let mut pass = target.encoder().begin_compute_pass(&Default::default());
    gpu::dispatch(&mut pass, &kernel, &group, &[offset], size);
    drop(pass);
    target.flush();
    TextureReadback::start(target.gpu(), &texture).map_err(|e| RenderError::Other(e.to_string()))
}

impl Pictures {
    /// `map` on a grid of `size`; an error of its own where nothing may wait for the GPU.
    pub fn of(
        &self,
        target: &mut dyn EffectTarget,
        map: &GpuImage,
        size: [u32; 2],
    ) -> Result<Cells, RenderError> {
        let of = (map.content_key(), size);
        let known = self.known.lock().unwrap();
        if of.0.is_some()
            && let Some((_, cells)) = known.iter().find(|(known, _)| *known == of)
        {
            return Ok(cells.clone());
        }
        drop(known);
        let failed = |e: bae_gpu::GpuError| RenderError::Other(e.to_string());
        let gpu = target.gpu().clone();
        let read = if bae_render::is_interactive_thread() {
            let mut reading = self.reading.lock().unwrap();
            let there = reading.iter().position(|(reading, _)| *reading == of);
            let i = match there {
                Some(i) => i,
                None => {
                    if reading.len() >= MOST {
                        reading.remove(0);
                    }
                    reading.push((of, read(target, map, size)?));
                    reading.len() - 1
                }
            };
            let _ = gpu.device().poll(wgpu::PollType::Poll);
            let Some(read) = reading[i].1.try_finish() else {
                return Err(bae_render::warming_up("a map of a simulation"));
            };
            reading.remove(i);
            read
        } else {
            read(target, map, size)?.wait(&gpu)
        };
        let data = read.map_err(failed)?.data;
        let number = |b: &[u8]| f32::from_ne_bytes([b[0], b[1], b[2], b[3]]);
        let cells = data.as_chunks::<16>().0.iter();
        let cells: Cells = cells
            .map(|b| [0, 4, 8, 12].map(|i| number(&b[i..i + 4])))
            .collect();
        let mut known = self.known.lock().unwrap();
        if known.len() >= MOST {
            known.remove(0);
        }
        known.push((of, cells.clone()));
        Ok(cells)
    }
}
