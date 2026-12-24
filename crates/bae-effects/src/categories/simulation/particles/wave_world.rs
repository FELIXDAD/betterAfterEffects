//! Wave World: water that two producers press on, seen from above as grey or as a wire frame
//! in space. ([`super::waves`] has how it moves.)
use super::Scene;
use super::solid::COLOR;
use super::waves::{Grid, Level, Producer, RATE, Waters, Weather};
use crate::effects::sampled::{STORE, Shader};
use crate::gpu::{self, Binding, Kernel, KernelKey, KernelSource, Resource, UniformWriter};
use crate::params::Params;
use crate::{EffectTarget, common};
use bae_gpu::transfer::{PendingReadback, TextureReadback};
use bae_gpu::wgpu;
use bae_model::Time;
use bae_render::source::ImageAlpha;
use bae_render::{GpuImage, IRect, RenderError};
use std::sync::{Arc, Mutex, OnceLock};

const LABEL: &str = "bae.effects.wave_world";
/// How often a second what is animated is looked at.
const LOOKS: f64 = 30.;
/// What a step goes by: how the water is, the ground, and the producers.
pub(super) const OVER_TIME: &[u32] = &[
    30, 32, 38, 40, 42, 44, 46, 48, 50, 52, 54, 56, 58, 60, 62, 64, 66, 68, 70, 72,
];
/// Which sides send waves back, of each choice of the menu: 1 left, 2 top, 4 right, 8 bottom.
const REFLECT: [u8; 16] = [0, 15, 1, 2, 4, 8, 3, 5, 6, 9, 10, 12, 7, 11, 13, 14];
/// The colours of the wire frame: the water, the ground, and what is white and what is black
/// in the height map.
const WIRES: [[u8; 4]; 4] = [
    [255, 255, 255, 255],
    [43, 181, 84, 255],
    [95, 231, 241, 255],
    [128, 128, 255, 255],
];

pub(super) static PICTURE: Shader = Shader {
    label: LABEL,
    source: &[
        bae_gpu::wgsl!("../../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("wave_world.wgsl"),
    ],
};

/// The water, and what draws its wire frame.
#[derive(Default)]
pub(crate) struct Waves {
    waters: Waters,
    ground: Mutex<Option<Ground>>,
    reading: Mutex<Option<Reading>>,
    wire: OnceLock<Result<wgpu::RenderPipeline, String>>,
}

/// How light a layer is on every node of the grid.
struct Ground {
    of: (Option<u64>, [u32; 2]),
    grey: Arc<[f32]>,
}

struct Reading {
    of: (Option<u64>, [u32; 2]),
    read: PendingReadback,
}

fn look_time(k: usize) -> Time {
    Time::from_seconds(k as f64 / LOOKS)
}

pub(super) fn times(t: f64) -> Vec<Time> {
    let last = (t * LOOKS).ceil().clamp(0., 20. * 60. * LOOKS) as usize;
    (0..=last).map(look_time).collect()
}

fn grid(scene: &Scene<'_>) -> Grid {
    let p = scene.p;
    let columns = p.f(26).round().clamp(10., 1000.);
    let [w, h] = scene.size.map(f64::from);
    let rows = (columns * h / w.max(1.)).floor().clamp(10., 1000.);
    let back = REFLECT[(p.popup(20).clamp(1, 16) - 1) as usize];
    Grid {
        columns: columns as usize,
        rows: rows as usize,
        open: std::array::from_fn(|side| back & (1 << side) == 0),
    }
}

fn weather(scene: &Scene<'_>, p: Params<'_>, grid: Grid) -> Weather {
    let nodes = grid.size().map(|n| n as f64);
    let size = scene.size.map(|v| f64::from(v.max(1.)));
    let producer = |first: u32| {
        let at = scene.point_of(p, first + 2);
        Producer {
            bar: p.popup(first) == 2,
            at: [at.x / size[0] * nodes[0], at.y / size[1] * nodes[1]],
            reach: [first + 6, first + 4].map(|id| p.f(id).max(0.) * nodes[0]),
            angle: p.f(first + 8).to_radians(),
            amplitude: p.f(first + 10),
            frequency: p.f(first + 12),
            phase: p.f(first + 14).to_radians(),
        }
    };
    Weather {
        speed: p.f(30).max(0.),
        damping: p.f(32).clamp(0., 1.),
        producers: [producer(42), producer(58)],
        // (Without a picture of it the ground is where black is.)
        ground: [5. * (p.f(40) - 0.5), 5. * p.f(38)],
    }
}

fn kernel(rt: &gpu::Runtime) -> Result<Arc<Kernel>, RenderError> {
    let key = KernelKey {
        owner: Arc::from(LABEL),
        entry: Arc::from("mean"),
        variant: 0,
    };
    rt.kernel(&key, || {
        Ok(KernelSource {
            label: "bae.effects.wave_ground",
            wgsl: bae_gpu::wgsl!("wave_ground.wgsl").into(),
            entry: "mean",
            bindings: vec![
                (0, Binding::Uniform(16)),
                (1, Binding::Texture),
                (2, Binding::Storage(wgpu::TextureFormat::R32Float)),
            ],
            workgroup: [8, 8, 1],
        })
    })
}

pub(super) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    PICTURE.kernel(rt, format)?;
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
        label: Some("bae.effects.wave_ground"),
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
    let mut u = UniformWriter::with_size(16);
    u.u32(0, w).u32(4, h).u32(8, size[0]).u32(12, size[1]);
    let offset = rt.uniform(&u.bytes);
    let mut pass = target.encoder().begin_compute_pass(&Default::default());
    gpu::dispatch(&mut pass, &kernel, &group, &[offset], size);
    drop(pass);
    target.flush();
    TextureReadback::start(target.gpu(), &texture).map_err(|e| RenderError::Other(e.to_string()))
}

impl Waves {
    /// How light `map` is on the shown nodes of `grid`.
    fn grey(
        &self,
        target: &mut dyn EffectTarget,
        map: &GpuImage,
        grid: Grid,
    ) -> Result<Arc<[f32]>, RenderError> {
        let size = [grid.columns as u32, grid.rows as u32];
        let of = (map.content_key(), size);
        if let Some(known) = &*self.ground.lock().unwrap()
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
            let read = read(target, map, size)?;
            *reading = Some(Reading { of, read });
        }
        let read = if waits {
            reading.take().unwrap().read.wait(&gpu)
        } else {
            let _ = gpu.device().poll(wgpu::PollType::Poll);
            match reading.as_ref().unwrap().read.try_finish() {
                Some(read) => read,
                None => return Err(bae_render::warming_up("the ground of the waves")),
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
        *self.ground.lock().unwrap() = Some(Ground {
            of,
            grey: grey.clone(),
        });
        Ok(grey)
    }

    fn pipeline(&self, device: &wgpu::Device) -> Result<&wgpu::RenderPipeline, RenderError> {
        let made = self.wire.get_or_init(|| pipeline(device));
        (made.as_ref()).map_err(|e| RenderError::Other(e.clone()))
    }
}

/// The shown nodes with one more all around, as the picture reads them: `(water, ground)`.
fn around(grid: Grid, level: &Level) -> Vec<[f32; 2]> {
    let [nx, ny] = grid.size();
    let spare = |side: usize| usize::from(grid.open[side]);
    // (Where a wall is what is beyond it is as at the wall.)
    let within = |k: usize, spare: usize, n: usize| (k + spare).saturating_sub(1).min(n - 1);
    let mut all = Vec::with_capacity((grid.columns + 2) * (grid.rows + 2));
    for y in 0..grid.rows + 2 {
        for x in 0..grid.columns + 2 {
            let i = within(y, spare(1), ny) * nx + within(x, spare(0), nx);
            all.push([level.height[i], level.ground[i]]);
        }
    }
    all
}

pub(super) fn render(
    target: &mut dyn EffectTarget,
    scene: &Scene<'_>,
    input: &GpuImage,
    ground: Option<&GpuImage>,
    roi: IRect,
    waves: &Waves,
) -> Result<GpuImage, RenderError> {
    let p = scene.p;
    let grid = grid(scene);
    let grey = ground
        .map(|map| waves.grey(target, map, grid))
        .transpose()?;
    // (The spare nodes have the ground beside them.)
    let grey = grey.map(|grey| {
        let [nx, ny] = grid.size();
        let shown = |k: usize, spare: bool, n: usize| k.saturating_sub(spare.into()).min(n - 1);
        let at = |i: usize| {
            let x = shown(i % nx, grid.open[0], grid.columns);
            grey[shown(i / nx, grid.open[1], grid.rows) * grid.columns + x]
        };
        (0..nx * ny).map(at).collect::<Vec<_>>()
    });
    let early = p.f(24).max(0.);
    let changes = !p.p.parameter_samples.is_empty();
    let of = |step: u32| {
        // (What moves the water before the layer begins is as it is there.)
        let t = f64::from(step) / RATE - early;
        let look = (t * LOOKS + 1e-6).floor().max(0.) as usize;
        let p = if changes {
            p.at_time(look_time(look))
        } else {
            p
        };
        weather(scene, p, grid)
    };
    let t = p.p.time.as_seconds().max(0.) + early;
    let patient = !bae_render::is_interactive_thread();
    let Some(level) = (waves.waters).at(grid, grey.as_deref(), t, &of, changes, patient) else {
        return Err(bae_render::warming_up("the waves"));
    };
    match p.popup(2) {
        1 => picture(target, p, input, roi, grid, &level),
        _ => {
            let out = wire(target, scene, input, roi, grid, &level, waves)?;
            match p.p.store() {
                bae_render::effect::Store::All => Ok(out),
                how => common::stored(target, &out, how),
            }
        }
    }
}

/// The height map: the higher, the lighter.
fn picture(
    target: &mut dyn EffectTarget,
    p: Params<'_>,
    input: &GpuImage,
    roi: IRect,
    grid: Grid,
    level: &Level,
) -> Result<GpuImage, RenderError> {
    let rt = gpu::runtime(target.gpu());
    let size = [grid.columns as u32 + 2, grid.rows as u32 + 2];
    let nodes = around(grid, level).into_iter().flatten();
    let bytes: Vec<u8> = nodes.flat_map(f32::to_ne_bytes).collect();
    use wgpu::util::{DeviceExt, TextureDataOrder};
    let texture = rt.device.create_texture_with_data(
        &rt.queue,
        &wgpu::TextureDescriptor {
            label: Some(LABEL),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rg32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        TextureDataOrder::LayerMajor,
        &bytes,
    );
    let mut nodes = GpuImage::from_texture(texture, ImageAlpha::Opaque);
    nodes.rect = IRect::from_size(size[0], size[1]);
    PICTURE.dispatch_at(
        "main",
        target,
        p,
        roi,
        input,
        [Some(&nodes)],
        size,
        |u, _| {
            u.u32(STORE, p.p.store() as u32);
        },
    )
}

/// Corners of lines: where they are, and their colour.
#[derive(Default)]
struct Lines {
    corners: Vec<u8>,
    count: u32,
    pairs: Vec<u32>,
}

impl Lines {
    fn corner(&mut self, [x, y, z]: [f64; 3], wire: usize) {
        // (Half as near as the nearest: there is no depth.)
        for v in [x, y, 0.5 * z, z] {
            self.corners.extend((v as f32).to_ne_bytes());
        }
        self.corners.extend(WIRES[wire]);
        self.count += 1;
    }
}

/// The water, the ground, and how high what is white and what is black in the height map are.
fn wire(
    target: &mut dyn EffectTarget,
    scene: &Scene<'_>,
    input: &GpuImage,
    roi: IRect,
    grid: Grid,
    level: &Level,
    waves: &Waves,
) -> Result<GpuImage, RenderError> {
    /// How far away the middle is, where the layer is 2 wide and 1.5 high, whatever its shape.
    const AWAY: f64 = 4.;
    /// How large that is seen.
    const SEEN: f64 = 2.873;
    /// How high water 1 deep is with Vertical Scale 1.
    const HIGH: f64 = 2.55;
    let p = scene.p;
    let (turn, tilt) = (p.f(4).to_radians(), p.f(6).to_radians());
    let high = HIGH * p.f(8);
    let seen = |x: f64, y: f64, up: f64| {
        let (x, y) = (2. * x - 1., 1.5 * y - 0.75);
        let (x, y) = (
            x * turn.cos() - y * turn.sin(),
            x * turn.sin() + y * turn.cos(),
        );
        let up = up * high;
        let near = y * tilt.cos() + up * tilt.sin();
        let down = y * tilt.sin() - up * tilt.cos();
        [SEEN * x, -SEEN * down, AWAY - near]
    };
    let [w, h] = [grid.columns, grid.rows];
    let nodes = around(grid, level);
    let node = |x: usize, y: usize| nodes[(y + 1) * (w + 2) + x + 1];
    let mut lines = Lines::default();
    let mut mesh = |of: usize| {
        let first = lines.count;
        for y in 0..h {
            for x in 0..w {
                let at = [x as f64 / (w - 1) as f64, y as f64 / (h - 1) as f64];
                let up = f64::from(node(x, y)[of]);
                lines.corner(seen(at[0], at[1], up), of);
            }
        }
        // (No water where it is dry.)
        let there = |x: usize, y: usize| of == 1 || node(x, y)[0] > node(x, y)[1];
        for y in 0..h {
            for x in 0..w {
                let i = first + (y * w + x) as u32;
                if x + 1 < w && (there(x, y) || there(x + 1, y)) {
                    lines.pairs.extend([i, i + 1]);
                }
                if y + 1 < h && (there(x, y) || there(x, y + 1)) {
                    lines.pairs.extend([i, i + w as u32]);
                }
            }
        }
    };
    mesh(1);
    mesh(0);
    let contrast = 100. * p.f(12).powi(3);
    for (wire, half) in [(3, -0.5), (2, 0.5)] {
        let up = half / contrast - (p.f(10) - 0.5);
        if up.abs() < 1e3 {
            let first = lines.count;
            for [x, y] in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
                lines.corner(seen(x, y, up), wire);
            }
            let around = [0, 1, 1, 2, 2, 3, 3, 0].map(|i| first + i);
            lines.pairs.extend(around);
        }
    }

    let rt = gpu::runtime(target.gpu());
    let pipeline = waves.pipeline(&rt.device)?;
    use wgpu::util::DeviceExt;
    let buffer = |contents: &[u8], usage| {
        rt.device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(LABEL),
                contents,
                usage,
            })
    };
    let corners = buffer(&lines.corners, wgpu::BufferUsages::VERTEX);
    let pairs: Vec<u8> = lines.pairs.iter().flat_map(|i| i.to_ne_bytes()).collect();
    let pairs = buffer(&pairs, wgpu::BufferUsages::INDEX);
    let out = target.allocate_drawn(roi, input.pixel_scale, COLOR)?;
    let mut pass = target
        .encoder()
        .begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(LABEL),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &out.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
    let scale = p.p.scale as f32;
    let at = |i: usize, from: i32| scene.origin[i] * scale - from as f32;
    let [width, height] = scene.size.map(|v| v * scale);
    pass.set_viewport(at(0, roi.x0), at(1, roi.y0), width, height, 0., 1.);
    pass.set_pipeline(pipeline);
    pass.set_vertex_buffer(0, corners.slice(..));
    pass.set_index_buffer(pairs.slice(..), wgpu::IndexFormat::Uint32);
    pass.draw_indexed(0..lines.pairs.len() as u32, 0, 0..1);
    drop(pass);
    Ok(out)
}

fn pipeline(device: &wgpu::Device) -> Result<wgpu::RenderPipeline, String> {
    let invalid = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(LABEL),
        source: wgpu::ShaderSource::Wgsl(bae_gpu::wgsl!("wave_wire.wgsl").into()),
    });
    let attributes = wgpu::vertex_attr_array![0 => Float32x4, 1 => Unorm8x4];
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(LABEL),
        bind_group_layouts: &[],
        immediate_size: 0,
    });
    let made = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(LABEL),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("corner"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: 20,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &attributes,
            })],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::LineList,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("line"),
            compilation_options: Default::default(),
            targets: &[Some(COLOR.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    match pollster::block_on(invalid.pop()) {
        Some(e) => Err(format!("{LABEL}: {e}")),
        None => Ok(made),
    }
}
