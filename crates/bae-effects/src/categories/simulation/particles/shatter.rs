//! Shatter: the layer breaks into thick pieces of a pattern, which two forces blow off and
//! which turn, fall and slow down, seen in space.
use super::Scene;
use super::custom::{Custom, Patches};
use super::patterns::{Break, Shape};
use super::solid::{COLOR, DEPTH};
use crate::effects::apc_space;
use crate::gpu::{self, UniformWriter};
use crate::{EffectTarget, common};
use bae_gpu::wgpu;
use bae_model::{Time, Value};
use bae_render::{GpuImage, IRect, RenderError};
use glam::{DVec2, DVec3};
use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock};

const LABEL: &str = "bae.effects.shatter";
/// `Shatter`, `Step`, `Piece` and `Place` in `shatter.wgsl`.
const BYTES: usize = 320;
const STEP_BYTES: usize = 112;
const PIECE_BYTES: usize = 40;
const PLACE_BYTES: u64 = 32;
const CORNER_BYTES: u64 = 24;
/// Steps a second, whatever the comp's frames are.
const RATE: f64 = 30.;
/// How often the picture is drawn, each time moved by a part of a pixel, with four samples.
const TIMES: usize = 4;
/// How many layers of pieces are seen through each other at most.
const LAYERS: usize = 4;
/// Pixels drawn at once: 80 MB of samples, or 32 where a GPU keeps those that nothing reads
/// in its tiles; twice that for so many pieces that drawing them again costs more.
const AT_ONCE: i32 = 1 << 20;
const MANY_TRIANGLES: f64 = 4e5;
/// Steps at most: by then every piece is long gone, or lies where it is.
const MOST_STEPS: usize = 20 * 60 * 30;

/// What the effect reads at every step: the forces, the gradient's threshold, what it is
/// made of and how it falls.
pub(super) const OVER_TIME: &[u32] = &[
    16, 18, 24, 26, 28, 30, 32, 34, 36, 38, 40, 44, 46, 48, 50, 52, 54,
];

fn step_time(k: usize) -> Time {
    Time::from_seconds(k as f64 / RATE)
}

/// How many steps there are up to `t`, the last perhaps in part.
fn count(t: f64) -> usize {
    ((t * RATE - 1e-6).ceil().max(0.) as usize).min(MOST_STEPS)
}

pub(super) fn times(t: f64) -> Vec<Time> {
    (0..=count(t)).map(step_time).collect()
}

/// What draws them, and what the last ones were drawn from.
#[derive(Default)]
pub(super) struct Shatters {
    made: OnceLock<Result<Drawn, String>>,
    broken: Mutex<Option<Arc<Broken>>>,
    samples: Mutex<Option<Arc<Samples>>>,
    custom: Custom,
}

struct Drawn {
    place: wgpu::ComputePipeline,
    /// The nearest, those behind them, the edges alone, and the forces.
    pipelines: [wgpu::RenderPipeline; 4],
    join: wgpu::ComputePipeline,
}

/// A layer in pieces.
struct Broken {
    /// By a pattern, or by a map ([`Patches::id`]), whose white parts may stay.
    how: (Break, Option<(u64, bool)>),
    count: u32,
    pieces: wgpu::Buffer,
    /// Of every shape, for the distance to a force.
    outlines: wgpu::Buffer,
    corners: wgpu::Buffer,
    indices: wgpu::Buffer,
    draws: Vec<Draw>,
}

/// Pieces of one shape.
struct Draw {
    triangles: Range<u32>,
    /// Its edges: those behind the front, and the front's.
    lines: [Range<u32>; 2],
    pieces: Range<u32>,
}

fn buffer(device: &wgpu::Device, usage: wgpu::BufferUsages, bytes: &[u8]) -> wgpu::Buffer {
    use wgpu::util::DeviceExt;
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(LABEL),
        contents: bytes,
        usage,
    })
}

fn bytes(v: impl IntoIterator<Item = f32>) -> Vec<u8> {
    v.into_iter().flat_map(f32::to_ne_bytes).collect()
}

impl Broken {
    fn new(device: &wgpu::Device, how: Break, map: Option<(&Patches, bool)>) -> Self {
        let shapes = match map {
            None => how.shapes(),
            Some((patches, white_stays)) => {
                let shape = |patch: &super::custom::Patch| {
                    let around = patch.around.iter().map(|p| *p * how.size).collect();
                    let mut shape = Shape::new(around)?;
                    shape.at.push(DVec2::ZERO);
                    shape.fixed = white_stays && patch.white;
                    Some(shape)
                };
                patches.all.iter().filter_map(shape).collect()
            }
        };
        let count = shapes.iter().map(|s| s.at.len()).sum::<usize>().max(1);
        // (They cover the layer once.)
        let average = how.size.x * how.size.y / count as f64;
        let half = how.size * 0.5;
        let mut pieces = UniformWriter::with_size(count * PIECE_BYTES);
        let mut outlines: Vec<f32> = Vec::new();
        let mut corners: Vec<f32> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let mut draws = Vec::new();
        let mut number = 0;
        for s in &shapes {
            let first = (outlines.len() / 2) as u32;
            let n = s.corners.len() as u32;
            outlines.extend(s.corners.iter().flat_map(|p| p.as_vec2().to_array()));
            let from = (corners.len() * 4) as u64 / CORNER_BYTES;
            let from = from as u32;
            // The front, the back, and four for every side.
            for back in [0., 1.] {
                for p in &s.corners {
                    let [x, y] = p.as_vec2().to_array();
                    corners.extend([x, y, back, back * 2., 0., 0.]);
                }
            }
            let begin = indices.len() as u32;
            for [a, b, c] in &s.triangles {
                let [a, b, c] = [a, b, c].map(|i| from + *i as u32);
                indices.extend([a, b, c, n + a, n + c, n + b]);
            }
            let walls = s.walls();
            for [a, b] in walls.iter().map(|wall| wall.map(|i| s.corners[i])) {
                let out = (b - a).normalize_or_zero().as_vec2();
                let at = (corners.len() * 4) as u64 / CORNER_BYTES;
                let at = at as u32;
                for (p, back) in [(a, 0.), (b, 0.), (a, 1.), (b, 1.)] {
                    let [x, y] = p.as_vec2().to_array();
                    corners.extend([x, y, back, 1., out.y, -out.x]);
                }
                indices.extend([0, 1, 2, 2, 1, 3].map(|k| at + k));
            }
            let edges = indices.len() as u32;
            for [a, b] in walls.iter().map(|wall| wall.map(|i| from + i as u32)) {
                indices.extend([n + a, n + b, n + a, a]);
            }
            let front = indices.len() as u32;
            for [a, b] in &walls {
                indices.extend([from + *a as u32, from + *b as u32]);
            }
            for at in &s.at {
                let middle = (s.middle + *at - half).as_vec2().to_array();
                let from = (*at - half).as_vec2().to_array();
                let lighter = (average / s.area).ln() as f32;
                let o = number * PIECE_BYTES;
                (pieces.f32s(o, &middle).f32s(o + 8, &from))
                    .f32s(o + 16, &s.lopsided.as_vec2().to_array())
                    .f32(o + 24, lighter)
                    .u32(o + 28, first)
                    .u32(o + 32, n)
                    .u32(o + 36, u32::from(s.fixed));
                number += 1;
            }
            draws.push(Draw {
                triangles: begin..edges,
                lines: [edges..front, front..indices.len() as u32],
                pieces: (number - s.at.len()) as u32..number as u32,
            });
        }
        // (Nothing at all: a layer without a size.)
        outlines.resize(outlines.len().max(2), 0.);
        corners.resize(corners.len().max(6), 0.);
        indices.resize(indices.len().max(3), 0);
        let indices: Vec<u8> = indices.into_iter().flat_map(u32::to_ne_bytes).collect();
        Self {
            how: (how, map.map(|(patches, white)| (patches.id, white))),
            count: number as u32,
            pieces: buffer(device, wgpu::BufferUsages::STORAGE, &pieces.bytes),
            outlines: buffer(device, wgpu::BufferUsages::STORAGE, &bytes(outlines)),
            corners: buffer(device, wgpu::BufferUsages::VERTEX, &bytes(corners)),
            indices: buffer(device, wgpu::BufferUsages::INDEX, &indices),
            draws,
        }
    }
}

/// What a part of the picture is drawn into, with four samples a pixel.
struct Samples {
    size: [u32; 2],
    /// Whether there are more than one layer, of which the next reads how near the last was.
    layers: bool,
    color: wgpu::TextureView,
    depths: Vec<wgpu::TextureView>,
    /// The picture, once for each time it is drawn.
    whole: [wgpu::TextureView; TIMES],
}

impl Samples {
    fn new(device: &wgpu::Device, size: [u32; 2], layers: bool) -> Self {
        let make = |format, sample_count, more| {
            let made = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(LABEL),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | more,
                view_formats: &[],
            });
            made.create_view(&Default::default())
        };
        let read = wgpu::TextureUsages::TEXTURE_BINDING;
        // (What one pass alone needs.)
        let passing = wgpu::TextureUsages::TRANSIENT_ATTACHMENT;
        let (color, depth) = match layers {
            true => (wgpu::TextureUsages::empty(), read),
            false => (passing, passing),
        };
        Self {
            size,
            layers,
            color: make(COLOR, 4, color),
            depths: (0..if layers { 2 } else { 1 })
                .map(|_| make(DEPTH, 4, depth))
                .collect(),
            whole: [(); TIMES].map(|_| make(COLOR, 1, read)),
        }
    }
}

impl Shatters {
    pub fn prewarm(&self, rt: &gpu::Runtime) -> Result<(), RenderError> {
        super::custom::prewarm(rt)?;
        self.drawn(&rt.device).map(|_| ())
    }

    fn drawn(&self, device: &wgpu::Device) -> Result<&Drawn, RenderError> {
        let made = self.made.get_or_init(|| pipelines(device));
        (made.as_ref()).map_err(|e| RenderError::Other(e.clone()))
    }

    fn broken(
        &self,
        device: &wgpu::Device,
        how: Break,
        map: Option<(&Patches, bool)>,
    ) -> Arc<Broken> {
        let mut last = self.broken.lock().unwrap();
        let this = (how, map.map(|(patches, white)| (patches.id, white)));
        if let Some(broken) = last.as_ref().filter(|b| b.how == this) {
            return broken.clone();
        }
        let broken = Arc::new(Broken::new(device, how, map));
        *last = Some(broken.clone());
        broken
    }

    fn samples(&self, device: &wgpu::Device, size: [u32; 2], layers: bool) -> Arc<Samples> {
        let mut last = self.samples.lock().unwrap();
        let same = |s: &&Arc<Samples>| s.size == size && s.layers == layers;
        if let Some(samples) = last.as_ref().filter(same) {
            return samples.clone();
        }
        // (Not both at once.)
        *last = None;
        let samples = Arc::new(Samples::new(device, size, layers));
        *last = Some(samples.clone());
        samples
    }
}

/// The steps up to now, as `Step` in the shader.
fn steps(scene: &Scene<'_>, t: f64, gated: bool) -> (u32, Vec<u8>) {
    let n = count(t);
    let p = scene.p;
    let over_time = !p.p.parameter_samples.is_empty();
    let at = |k: usize| match over_time {
        true => p.at_time(step_time(k)),
        false => p,
    };
    let size = DVec2::from_array(scene.size.map(f64::from));
    let width = size.x.max(1.);
    let mut u = UniformWriter::with_size(n.max(1) * STEP_BYTES);
    for k in 0..n {
        // What pushes is as at its end, the rest as at its beginning.
        let (from, to) = (at(k), at(k + 1));
        let o = k * STEP_BYTES + 32;
        for (i, first) in [24, 32].into_iter().enumerate() {
            for (o, v) in [(o - 32, from), (o, to)] {
                let xy = scene.point_of(v, first) - size * 0.5;
                let force = [xy.x, xy.y, v.f(first + 2) * width, v.f(first + 4) * width];
                u.f32s(o + 16 * i, &force.map(|v| v as f32));
            }
            u.f32(o + 32 + 4 * i, (0.1 * width * to.f(first + 6)) as f32);
        }
        let (way, up) = (from.f(52).to_radians(), from.f(54).to_radians());
        let down = DVec3::new(way.sin() * up.cos(), -way.cos() * up.cos(), -up.sin());
        let down = down * 0.25 * width * from.f(50);
        let turns = 50. / width * to.f(40);
        let weight = 5. * (to.f(48) * 0.01).powi(2);
        let slow = 0.5 * from.f(46).powi(2);
        let long = (t - k as f64 / RATE).min(1. / RATE);
        let enough = if gated { from.f(18) * 0.01 } else { 2. };
        // (AE has what is on the diagonal of a piece for a layer, not for its thickness.)
        let wobble = 1. / (0.6 * from.f(16).max(0.02));
        // Forces that stay as they are do all they do in the first step.
        let forces = match (over_time, k) {
            (true, _) => 1.,
            (false, 0) => 2.,
            _ => 0.,
        };
        u.f32s(o + 40, &[turns, weight].map(|v| v as f32))
            .f32s(o + 48, &[down.x, down.y, down.z, slow].map(|v| v as f32))
            .f32s(o + 64, &[long, enough, wobble, forces].map(|v| v as f32));
    }
    (n as u32, u.bytes)
}

/// `maps`: the custom map, the gradient, and what the front, the sides and the back show.
pub(super) fn render(
    target: &mut dyn EffectTarget,
    scene: &Scene<'_>,
    input: &GpuImage,
    maps: &[Option<GpuImage>],
    roi: IRect,
    shatters: &Shatters,
) -> Result<GpuImage, RenderError> {
    let rt = gpu::runtime(target.gpu());
    let p = scene.p;
    let scale = p.p.scale;
    let size = DVec2::from_array(scene.size.map(f64::from));
    let maps: Vec<_> = maps
        .iter()
        .map(|map| {
            let map = map.as_ref();
            map.map(|m| common::premultiplied(target, m)).transpose()
        })
        .collect::<Result<_, _>>()?;
    let map = |i: usize| maps.get(i).and_then(Option::as_ref);
    let point = |id| scene.point(id);
    let how = Break {
        pattern: p.popup(6),
        size,
        tile: size.x / p.f(10).clamp(1., 200.),
        turned: p.f(12).to_radians(),
        origin: point(14),
    };
    let patches = match (how.pattern, map(0)) {
        (1, Some(map)) => Some(shatters.custom.patches(target, map)?),
        // (AE has no pieces without the map.)
        (1, None) => Some(Arc::new(Patches::whole())),
        _ => None,
    };
    let by_map = patches.as_deref().map(|patches| (patches, p.b(144)));
    let broken = shatters.broken(&rt.device, how, by_map);
    let drawn = shatters.drawn(&rt.device)?;
    let (count, steps) = steps(scene, p.p.time.as_seconds(), map(1).is_some());

    let mut u = UniformWriter::with_size(BYTES);
    // (All zeros: nothing is seen.)
    let wires = p.popup(2) > 1;
    if matches!(p.popup(2), 2 | 4) {
        // From the front, and what is farther away is no smaller.
        for (i, row) in [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 0., 1.]]
            .iter()
            .enumerate()
        {
            u.f32s(16 + 16 * i, row);
        }
    } else if let Some(lens) = apc_space::lens(p, 72, size, 1., point) {
        for (i, row) in lens.space(size).into_iter().enumerate() {
            u.f32s(16 + 16 * i, &row.as_vec4().to_array());
        }
        let eye = lens.eye - (size * 0.5).extend(0.);
        u.f32s(64, &eye.as_vec3().to_array());
    }
    let light = apc_space::light(p, 100, size, 1., point);
    let thick = 0.05 * size.x * p.f(16);
    // (Which axes the menu names: Free, None, X, Y, Z, XY, XZ, YZ. About Z nothing turns.)
    let axis = p.popup(42);
    let about = |named: &[i64]| f32::from(u8::from(named.contains(&axis)));
    let gradient = match map(1) {
        None => 0.,
        Some(_) if p.b(22) => -1.,
        Some(_) => 1.,
    };
    u.f32(76, p.popup(4) as f32)
        .f32s(80, &light.at.as_vec3().to_array())
        .f32(92, f32::from(u8::from(light.distant)))
        .f32s(96, &light.color)
        .f32(108, light.ambient as f32)
        .f32s(
            112,
            &[light.diffuse, light.specular, light.sharpness, scale].map(|v| v as f32),
        )
        .f32s(128, &[size.x, size.y, thick, p.f(44)].map(|v| v as f32));
    if let Some(Value::Color([r, g, b, _])) = p.value(56) {
        u.f32s(144, &[*r, *g, *b, p.f(58)].map(|v| v as f32));
    }
    for (i, id) in [60, 64, 68].into_iter().enumerate() {
        u.u32(160 + 4 * i, p.popup(id) as u32);
    }
    let pieces = broken.count as f32;
    u.u32(172, count).f32s(
        176,
        &[about(&[1, 3, 6, 7]), about(&[1, 4, 6, 8]), gradient, pieces],
    );
    let area = |rect: IRect| [rect.width() as f32, rect.height() as f32];
    let shown = [2, 3, 4].map(|i| map(i).unwrap_or(input));
    for (i, image) in shown.into_iter().enumerate() {
        let place = match map(2 + i) {
            // As large as the layer, whatever its own size.
            Some(_) => [
                0.,
                0.,
                f64::from(image.rect.width()),
                f64::from(image.rect.height()),
            ],
            None => [
                f64::from(scene.origin[0]) * scale - f64::from(image.rect.x0),
                f64::from(scene.origin[1]) * scale - f64::from(image.rect.y0),
                size.x * scale,
                size.y * scale,
            ],
        };
        u.f32s(192 + 16 * i, &place.map(|v| v as f32))
            .f32s(240 + 8 * i, &area(image.rect));
    }
    u.f32s(264, &area(map(1).unwrap_or(input).rect));

    // Where every piece is.
    let device = &rt.device;
    let places = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(LABEL),
        size: u64::from(broken.count.max(1)) * PLACE_BYTES,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    });
    let steps = buffer(device, wgpu::BufferUsages::STORAGE, &steps);
    let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
    let view = wgpu::BindingResource::TextureView;
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(LABEL),
        layout: &drawn.place.get_bind_group_layout(0),
        entries: &[
            entry(0, rt.uniform_binding(BYTES as u64)),
            entry(1, broken.pieces.as_entire_binding()),
            entry(2, broken.outlines.as_entire_binding()),
            entry(3, steps.as_entire_binding()),
            entry(4, view(&map(1).unwrap_or(input).view)),
            entry(5, places.as_entire_binding()),
        ],
    });
    let groups = broken.count.div_ceil(64);
    let across = groups.clamp(1, 256);
    let mut pass = target.encoder().begin_compute_pass(&Default::default());
    pass.set_pipeline(&drawn.place);
    pass.set_bind_group(0, &group, &[rt.uniform(&u.bytes)]);
    pass.dispatch_workgroups(across, groups.div_ceil(across), 1);
    drop(pass);

    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(LABEL),
        layout: &drawn.pipelines[0].get_bind_group_layout(0),
        entries: &[
            entry(0, rt.uniform_binding(BYTES as u64)),
            entry(1, broken.pieces.as_entire_binding()),
            entry(6, places.as_entire_binding()),
            entry(7, view(&shown[0].view)),
            entry(8, view(&shown[1].view)),
            entry(9, view(&shown[2].view)),
        ],
    });
    for (i, id) in [24, 32].into_iter().enumerate() {
        let at = point(id) - size * 0.5;
        let force = [at.x, at.y, p.f(id + 2) * size.x, p.f(id + 4) * size.x];
        u.f32s(288 + 16 * i, &force.map(|v| v as f32));
    }
    // The whole layer's picture is what is projected, whichever part of it is drawn: every
    // part has the same corners in the same places, and only the viewport is moved, by whole
    // pixels. (With a projection of its own a part's edges round another way.)
    let frame = input.rect;
    let place = |pass: &mut wgpu::RenderPass<'_>, rect: IRect| {
        let [width, height] = area(frame);
        let [x, y] = [frame.x0 - rect.x0, frame.y0 - rect.y0].map(|v| v as f32);
        pass.set_viewport(x, y, width, height, 0., 1.);
    };
    let part = |u: &mut UniformWriter, aside: [f32; 2]| {
        let corner = |at: i32, i: usize| {
            f64::from(at) / scale - f64::from(scene.origin[i]) - f64::from(scene.size[i]) * 0.5
        };
        let view = [
            corner(frame.x0, 0),
            corner(frame.y0, 1),
            f64::from(frame.width()) / scale,
            f64::from(frame.height()) / scale,
        ];
        let [width, height] = area(frame);
        u.f32s(0, &view.map(|v| v as f32)).f32s(
            272,
            &[
                aside[0],
                aside[1],
                aside[0] * 2. / width,
                -aside[1] * 2. / height,
            ],
        );
        rt.uniform(&u.bytes)
    };
    // `line`: which of a piece's edges, where not its faces.
    let draw = |pass: &mut wgpu::RenderPass<'_>, which: usize, line: usize, offset: u32| {
        pass.set_pipeline(&drawn.pipelines[which]);
        pass.set_bind_group(0, &group, &[offset]);
        pass.set_vertex_buffer(0, broken.corners.slice(..));
        pass.set_index_buffer(broken.indices.slice(..), wgpu::IndexFormat::Uint32);
        for one in &broken.draws {
            let range = match which {
                2 => &one.lines[line],
                _ => &one.triangles,
            };
            pass.draw_indexed(range.clone(), 0, one.pieces.clone());
        }
    };
    if wires {
        let out = target.allocate_drawn(roi, input.pixel_scale, COLOR)?;
        // (A line between two pixels is in the one after it.)
        let offset = part(&mut u, [0.25; 2]);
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
        place(&mut pass, roi);
        draw(&mut pass, 2, 0, offset);
        draw(&mut pass, 2, 1, offset);
        if p.popup(2) > 3 {
            pass.set_pipeline(&drawn.pipelines[3]);
            // Five circles of 32 sides.
            pass.draw(0..5 * 64, 0..2);
        }
        drop(pass);
        return Ok(out);
    }

    // Whether something behind a piece can be seen through it.
    let opaque = |i: usize, id: u32| {
        let mode = p.popup(id);
        (mode <= 3 || p.f(58) >= 1.) && (mode % 3 == 1 || map(2 + i).is_none() && p.p.input_opaque)
    };
    let layers = match opaque(0, 60) && opaque(1, 64) && opaque(2, 68) {
        true => 1,
        false => LAYERS,
    };
    // (Eight samples are enough where the pixels are small and there is more to draw.)
    let many = f64::from(roi.width()) * f64::from(roi.height()) > 3e6;
    let times: &[usize] = if layers > 1 && many {
        &[0, 3]
    } else {
        &[0, 1, 2, 3]
    };
    let out = target.allocate_format(roi, input.pixel_scale, COLOR)?;
    let triangles = broken
        .draws
        .iter()
        .map(|d| (d.triangles.len() / 3) as f64 * d.pieces.len() as f64);
    let triangles = triangles.sum::<f64>();
    let at_once = match triangles > MANY_TRIANGLES {
        true => 2 * AT_ONCE,
        false => AT_ONCE,
    };
    // (Even: how something changes from pixel to pixel is worked out in twos.)
    let rows = (at_once / roi.width().max(1) as i32).clamp(16, roi.height().max(16) as i32);
    let rows = rows + rows % 2;
    let samples = shatters.samples(device, [roi.width(), rows as u32], layers > 1);
    let mut before = Vec::new();
    for depth in samples.depths.iter().filter(|_| layers > 1) {
        before.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(LABEL),
            layout: &drawn.pipelines[1].get_bind_group_layout(1),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(depth),
            }],
        }));
    }
    let pace = bae_gpu::Pace::default();
    let mut work = 0.;
    for y in (roi.y0..roi.y1).step_by(rows as usize) {
        let rect = IRect::new(roi.x0, y, roi.x1, y + rows);
        // As the sprites: no submission takes a slow GPU so long that Windows resets it.
        if work > 600e6 {
            target.flush_part(&pace)?;
            work = 0.;
        }
        let drawings = (times.len() * layers) as f64;
        work += drawings * (f64::from(rect.width()) * f64::from(rect.height()) + 20. * triangles);
        for &i in times {
            let whole = &samples.whole[i];
            // Sixteen places a pixel in all, none above or beside another.
            let aside = [
                [-0.09375, -0.03125],
                [0.03125, -0.09375],
                [-0.03125, 0.09375],
                [0.09375, 0.03125],
            ][i];
            let offset = part(&mut u, aside);
            for layer in 0..layers {
                let (color, last) = (layer == 0, layer + 1 == layers);
                let mut pass = target
                    .encoder()
                    .begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some(LABEL),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &samples.color,
                            depth_slice: None,
                            resolve_target: last.then_some(whole),
                            ops: wgpu::Operations {
                                load: match color {
                                    true => wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                    false => wgpu::LoadOp::Load,
                                },
                                store: match last {
                                    true => wgpu::StoreOp::Discard,
                                    false => wgpu::StoreOp::Store,
                                },
                            },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &samples.depths[layer % 2],
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Clear(0.),
                                store: match last {
                                    true => wgpu::StoreOp::Discard,
                                    false => wgpu::StoreOp::Store,
                                },
                            }),
                            stencil_ops: None,
                        }),
                        ..Default::default()
                    });
                if layer > 0 {
                    pass.set_bind_group(1, &before[(layer + 1) % 2], &[]);
                }
                place(&mut pass, rect);
                draw(&mut pass, usize::from(layer > 0), 0, offset);
            }
        }
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(LABEL),
            layout: &drawn.join.get_bind_group_layout(0),
            entries: &[
                entry(0, rt.uniform_binding(16)),
                entry(1, view(&samples.whole[0])),
                entry(2, view(&samples.whole[3])),
                entry(3, view(&samples.whole[1])),
                entry(4, view(&samples.whole[2])),
                entry(5, view(&out.view)),
            ],
        });
        let mut join = UniformWriter::with_size(16);
        let size = [roi.width() as i32, roi.height() as i32];
        join.i32s(0, &[y - roi.y0, size[0], size[1], times.len() as i32]);
        let mut pass = target.encoder().begin_compute_pass(&Default::default());
        pass.set_pipeline(&drawn.join);
        pass.set_bind_group(0, &group, &[rt.uniform(&join.bytes)]);
        let high = (roi.y1 - y).min(rows) as u32;
        pass.dispatch_workgroups(roi.width().div_ceil(8), high.div_ceil(8), 1);
    }
    Ok(out)
}

fn pipelines(device: &wgpu::Device) -> Result<Drawn, String> {
    use wgpu::ShaderStages as Stage;
    let invalid = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let failed = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let module = |wgsl: &str| {
        device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(LABEL),
            source: wgpu::ShaderSource::Wgsl(wgsl.into()),
        })
    };
    let main = module(crate::wgsl!("shatter.wgsl").text());
    let joining = module(crate::wgsl!("shatter_join.wgsl").text());
    let layout = |entries: &[(u32, Stage, wgpu::BindingType)]| {
        let entries: Vec<_> = entries
            .iter()
            .map(|&(binding, visibility, ty)| wgpu::BindGroupLayoutEntry {
                binding,
                visibility,
                ty,
                count: None,
            })
            .collect();
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(LABEL),
            entries: &entries,
        })
    };
    let uniform = |size: usize| wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Uniform,
        has_dynamic_offset: true,
        min_binding_size: std::num::NonZeroU64::new(size as u64),
    };
    let storage = |read_only| wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Storage { read_only },
        has_dynamic_offset: false,
        min_binding_size: None,
    };
    let texture = wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: false },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    };
    let samples = wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Depth,
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: true,
    };
    let written = wgpu::BindingType::StorageTexture {
        access: wgpu::StorageTextureAccess::WriteOnly,
        format: COLOR,
        view_dimension: wgpu::TextureViewDimension::D2,
    };
    let placing = layout(&[
        (0, Stage::COMPUTE, uniform(BYTES)),
        (1, Stage::COMPUTE, storage(true)),
        (2, Stage::COMPUTE, storage(true)),
        (3, Stage::COMPUTE, storage(true)),
        (4, Stage::COMPUTE, texture),
        (5, Stage::COMPUTE, storage(false)),
    ]);
    let drawing = layout(&[
        (0, Stage::VERTEX_FRAGMENT, uniform(BYTES)),
        (1, Stage::VERTEX, storage(true)),
        (6, Stage::VERTEX, storage(true)),
        (7, Stage::FRAGMENT, texture),
        (8, Stage::FRAGMENT, texture),
        (9, Stage::FRAGMENT, texture),
    ]);
    let before = layout(&[(0, Stage::FRAGMENT, samples)]);
    let mut join = vec![(0, Stage::COMPUTE, uniform(16))];
    join.extend((1..=4).map(|i| (i, Stage::COMPUTE, texture)));
    join.push((5, Stage::COMPUTE, written));
    let join = layout(&join);
    let pipeline_layout = |groups: &[Option<&wgpu::BindGroupLayout>]| {
        device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(LABEL),
            bind_group_layouts: groups,
            immediate_size: 0,
        })
    };
    let compute = |module, entry, layout| {
        device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(LABEL),
            layout: Some(&pipeline_layout(&[Some(layout)])),
            module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            cache: None,
        })
    };
    let attributes = wgpu::vertex_attr_array![
        0 => Float32x2, 1 => Float32, 2 => Float32, 3 => Float32x2
    ];
    let corners = [Some(wgpu::VertexBufferLayout {
        array_stride: CORNER_BYTES,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &attributes,
    })];
    let place = compute(&main, "place", &placing);
    let join = compute(&joining, "join", &join);
    let drawings = ["nearest", "behind", "wire", "guided"].map(|entry| {
        let guide = entry == "guided";
        let wire = guide || entry == "wire";
        // Under what is there already.
        let under = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::OneMinusDstAlpha,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let blend = (entry == "behind").then_some(wgpu::BlendState {
            color: under,
            alpha: under,
        });
        let groups = [Some(&drawing), Some(&before)];
        let groups = if entry == "behind" {
            &groups[..]
        } else {
            &groups[..1]
        };
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(LABEL),
            layout: Some(&pipeline_layout(groups)),
            vertex: wgpu::VertexState {
                module: &main,
                entry_point: Some(if guide { "guide" } else { "vertex" }),
                compilation_options: Default::default(),
                buffers: if guide { &[] } else { &corners },
            },
            primitive: wgpu::PrimitiveState {
                topology: match wire {
                    true => wgpu::PrimitiveTopology::LineList,
                    false => wgpu::PrimitiveTopology::TriangleList,
                },
                ..Default::default()
            },
            depth_stencil: (!wire).then(|| wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: if wire { 1 } else { 4 },
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: &main,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: COLOR,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        })
    });
    let failed = pollster::block_on(failed.pop());
    match pollster::block_on(invalid.pop()).or(failed) {
        Some(e) => Err(format!("{LABEL}: {e}")),
        None => Ok(Drawn {
            place,
            pipelines: drawings,
            join,
        }),
    }
}
