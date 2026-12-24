//! Foam: bubbles that a producer lets out, as circles or as pictures of bubbles.
//! ([`super::bubbles`] has where they are.)
use super::bubbles::{Bubble, Flow, Foams, RATE, SPEED, Weather, steps};
use super::grey::Greys;
use super::solid::COLOR;
use super::{Kind, Scene, surface, water};
use crate::gpu::{self, UniformWriter};
use crate::params::Params;
use crate::{EffectTarget, common};
use bae_gpu::wgpu;
use bae_model::Time;
use bae_render::effect::Store;
use bae_render::{GpuImage, IRect, RenderError};
use std::sync::OnceLock;

const LABEL: &str = "bae.effects.foam";
/// `Foam` in the shader.
const BYTES: u64 = 64;
/// Numbers of a sprite, and what they are in the shader.
const NUMBERS: usize = 7;
const RING: f32 = 0.;
const PRODUCER: f32 = 1.;
const UNIVERSE: f32 = 2.;
const BUBBLE: f32 = 3.;
/// How fine the flow map is looked at.
const CELLS: f32 = 256.;
/// What a step goes by.
pub(super) const OVER_TIME: &[u32] = &[
    4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30, 32, 34, 36, 38, 40, 42, 44, 46, 48, 66,
];

struct Pipelines {
    layout: wgpu::BindGroupLayout,
    /// One over another.
    over: wgpu::RenderPipeline,
    /// All of them as if none were the nearest, and what puts that together.
    through: wgpu::RenderPipeline,
    mix: wgpu::RenderPipeline,
}

/// The bubbles, and what draws them.
#[derive(Default)]
pub(crate) struct Foam {
    foams: Foams,
    flow: Greys,
    pipelines: OnceLock<Result<Pipelines, String>>,
}

fn step_time(k: usize) -> Time {
    Time::from_seconds(k as f64 / RATE)
}

pub(super) fn times(t: f64) -> Vec<Time> {
    let last = (t * RATE).ceil().clamp(0., 20. * 60. * RATE) as usize;
    (0..=last).map(step_time).collect()
}

fn weather(scene: &Scene<'_>, p: Params<'_>, universe: bool) -> Weather {
    let [width, height] = scene.size.map(|v| f64::from(v.max(1.)));
    let zoom = p.f(46).max(1e-3);
    let point = scene.point_of(p, 4);
    // (Or the producer stays where it is however large all of it is.)
    let far = if p.b(12) { 1. } else { 1. / zoom };
    let towards = |id| {
        let (sin, cos) = p.f(id).to_radians().sin_cos();
        move |much: f64| [sin * much * SPEED, -cos * much * SPEED]
    };
    let shape = width / height;
    let all = p.f(48).max(1e-3);
    Weather {
        at: [
            (point.x - 0.5 * width) / width * far,
            (point.y - 0.5 * height) / width * far,
        ],
        reach: [6, 8].map(|id| p.f(id).max(0.)),
        angle: p.f(10).to_radians(),
        rate: p.f(14).clamp(0., 100.),
        size: p.f(16).max(0.),
        variance: p.f(18).max(0.),
        growth: p.f(22).clamp(0., 1.),
        life: p.f(20),
        strength: p.f(24),
        speed: towards(28)(p.f(26)),
        wind: towards(32)(p.f(30)),
        turbulence: p.f(34),
        wobble: p.f(36),
        repulsion: p.f(38),
        pop: p.f(40),
        viscosity: p.f(42).max(0.),
        stickiness: p.f(44).max(0.),
        universe: 0.5 * all,
        steepness: p.f(66),
        map: match universe {
            true => [1. / all, shape / all],
            false => [zoom, zoom * shape],
        },
        parts: p.popup(70).clamp(1, 3) as u32,
    }
}

/// What is drawn, in pixels of the picture.
#[derive(Default)]
struct Sprites(Vec<f32>);

impl Sprites {
    /// `turn`: of the shape; `aside`: how much less its picture is turned.
    fn add(&mut self, at: [f64; 2], half: [f64; 2], [turn, aside]: [f64; 2], what: f32) {
        let [x, y] = at.map(|v| v as f32);
        let [a, b] = half.map(|v| v as f32);
        (self.0).extend([x, y, a, b, turn as f32, aside as f32, what]);
    }
}

pub(super) fn render(
    target: &mut dyn EffectTarget,
    scene: &Scene<'_>,
    input: &GpuImage,
    [own, sky, map]: [Option<&GpuImage>; 3],
    roi: IRect,
    foam: &Foam,
) -> Result<GpuImage, RenderError> {
    let p = scene.p;
    let universe = p.popup(68) != 2;
    let [width, height] = scene.size.map(|v| f64::from(v.max(1.)));
    let light = map
        .filter(|_| p.f(66) > 0. || p.popup(2) == 2)
        .map(|map| {
            let [w, h] = scene.size;
            let fine = CELLS / w.max(h).max(1.);
            let cells = [w, h].map(|v| (v * fine).round().max(2.) as u32);
            // (Blue does not count.)
            let light = foam.flow.of(target, map, cells, [0.5, 0.5, 0.])?;
            Ok::<_, RenderError>((cells, light))
        })
        .transpose()?;
    let flow = light.as_ref().map(|(cells, light)| Flow {
        size: cells.map(|n| n as usize),
        light,
    });
    let changes = !p.p.parameter_samples.is_empty();
    let of = |step: u32| {
        let p = if changes {
            p.at_time(step_time(step as usize))
        } else {
            p
        };
        weather(scene, p, universe)
    };
    let t = p.p.time.as_seconds().max(0.);
    let patient = !bae_render::is_interactive_thread();
    let seed = Kind::Foam.seed() ^ p.f(72).round().max(0.) as u32;
    let Some(crowd) = (foam.foams).at(seed, flow.as_ref(), t, &of, changes, patient) else {
        return Err(bae_render::warming_up("the bubbles"));
    };

    let scale = p.p.scale;
    let zoom = p.f(46).max(1e-3) * width * scale;
    let middle = [(0, width, roi.x0), (1, height, roi.y0)]
        .map(|(i, size, from)| (f64::from(scene.origin[i]) + 0.5 * size) * scale - f64::from(from));
    // (How much of the last step is still to come.)
    let left = (f64::from(steps(t)) - t * RATE).max(0.);
    let drawn = p.popup(2) == 3;
    let look = match p.popup(52) {
        1 if own.is_none() => 0,
        look => look.clamp(1, 19),
    };
    let mut sprites = Sprites::default();
    if !drawn {
        let now = weather(scene, p, universe);
        let at = [0, 1].map(|k| middle[k] + zoom * now.at[k]);
        let reach = now.reach.map(|v| v * zoom);
        sprites.add(at, reach, [now.angle, 0.], PRODUCER);
        sprites.add(middle, [zoom * now.universe; 2], [0.; 2], UNIVERSE);
    }
    let what = if drawn && look > 0 { BUBBLE } else { RING };
    let shown = |b: &&Bubble| !b.popped;
    let mut large = 0f64;
    let mut each = |b: &Bubble| {
        let at =
            [0, 1].map(|k| middle[k] + zoom * (f64::from(b.at[k]) - left * f64::from(b.came[k])));
        let half = zoom * f64::from(b.half * b.grown);
        // (No picture reaches further than its corners.)
        let far = 1.5 * half * (1. + f64::from(b.long.abs())) + 1.;
        let [w, h] = roi.size().map(f64::from);
        if at[0] < -far || at[1] < -far || at[0] > w + far || at[1] > h + far {
            return;
        }
        large += half * half;
        let long = f64::from(b.long);
        let turn = f64::from(b.turn) - left / RATE * f64::from(b.spin);
        let aside = match p.popup(56) {
            2 => 0.,
            3 => turn - f64::from(b.speed[1]).atan2(b.speed[0].into()),
            _ => turn,
        };
        sprites.add(
            at,
            [half * (1. - long), half * (1. + long)],
            [turn, aside],
            what,
        );
    };
    match p.popup(50) {
        2 => crowd.bubbles.iter().filter(shown).rev().for_each(&mut each),
        _ => crowd.bubbles.iter().filter(shown).for_each(&mut each),
    }

    let mut u = UniformWriter::with_size(BYTES as usize);
    let size = |image: Option<&GpuImage>| image.unwrap_or(input).rect.size().map(|v| v as f32);
    u.f32s(0, &roi.size().map(|v| v as f32))
        .f32s(
            8,
            &[0, 1].map(|k| (middle[k] - 0.5 * [width, height][k] * scale) as f32),
        )
        .f32s(16, &[width, height].map(|v| (v * scale) as f32))
        .f32s(24, &size(own))
        .f32s(32, &size(sky))
        .u32(40, look as u32);
    if sky.is_some() {
        u.f32s(48, &[p.f(60) as f32, p.f(62) as f32]);
    }
    let own = own
        .map(|image| common::premultiplied(target, image))
        .transpose()?;
    let sky = sky
        .map(|image| common::premultiplied(target, image))
        .transpose()?;
    let pictures = [own, sky].map(|image| image.unwrap_or_else(|| input.clone()));
    let through = what == BUBBLE && p.popup(50) == 1;
    let count = sprites.0.len() / NUMBERS;
    let pixels = 4. * large / count.max(1) as f64;
    let out = foam.draw(
        target,
        &sprites,
        pixels,
        &u,
        &pictures,
        (roi, input.pixel_scale),
        through,
    )?;
    if let (2, Some(map)) = (p.popup(2), map) {
        let below = water::flow_background(target, p, input, map, roi)?;
        return surface::composite(Kind::Foam, target, scene, &below, &out);
    }
    match p.p.store() {
        Store::All => Ok(out),
        how => common::stored(target, &out, how),
    }
}

impl Foam {
    pub(super) fn prewarm(&self, rt: &gpu::Runtime) -> Result<(), RenderError> {
        self.pipelines(&rt.device).map(|_| ())
    }

    fn pipelines(&self, device: &wgpu::Device) -> Result<&Pipelines, RenderError> {
        let made = self.pipelines.get_or_init(|| pipelines(device));
        (made.as_ref()).map_err(|e| RenderError::Other(e.clone()))
    }

    /// `sprites` of about `pixels` each; `through`: none of them is the nearest.
    #[allow(clippy::too_many_arguments)]
    fn draw(
        &self,
        target: &mut dyn EffectTarget,
        sprites: &Sprites,
        pixels: f64,
        uniforms: &UniformWriter,
        pictures: &[GpuImage; 2],
        (roi, pixel_scale): (IRect, f64),
        through: bool,
    ) -> Result<GpuImage, RenderError> {
        use wgpu::util::DeviceExt;
        let rt = gpu::runtime(target.gpu());
        let made = self.pipelines(&rt.device)?;
        let bytes: Vec<u8> = sprites.0.iter().flat_map(|v| v.to_ne_bytes()).collect();
        let buffer = (rt.device).create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(LABEL),
            contents: if bytes.is_empty() {
                &[0; 4 * NUMBERS]
            } else {
                &bytes
            },
            usage: wgpu::BufferUsages::VERTEX,
        });
        let count = (sprites.0.len() / NUMBERS) as u32;
        let out = target.allocate_drawn(roi, pixel_scale, COLOR)?;
        let sums = match through {
            true => Some([
                target.allocate_drawn(roi, pixel_scale, COLOR)?,
                target.allocate_drawn(roi, pixel_scale, COLOR)?,
            ]),
            false => None,
        };
        let group = |[one, other]: [&wgpu::TextureView; 2]| {
            let picture = |binding, view| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            };
            rt.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(LABEL),
                layout: &made.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: rt.uniform_binding(BYTES),
                    },
                    picture(1, one),
                    picture(2, other),
                ],
            })
        };
        let bind = group([&pictures[0].view, &pictures[1].view]);
        // As the other sprites: no submission takes a slow GPU so long that Windows resets
        // it, and in no pass an Apple GPU runs out of room for them.
        let [width, height] = roi.size().map(f64::from);
        let most = (1. / (1. / 1_048_576. + pixels.min(width * height) / 600e6)).ceil() as u32;
        let pace = bae_gpu::Pace::default();
        let (mut first, mut recorded) = (0, 0);
        loop {
            let end = (first + most.min(8192)).min(count);
            if recorded > 0 && recorded + end - first > most {
                target.flush_part(&pace)?;
                recorded = 0;
            }
            recorded += end - first;
            let offset = gpu::push_uniform(&rt, uniforms);
            let begin = |view, clear| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: match first {
                            0 => wgpu::LoadOp::Clear(clear),
                            _ => wgpu::LoadOp::Load,
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })
            };
            let (none, all) = (wgpu::Color::TRANSPARENT, wgpu::Color::WHITE);
            let attachments = match &sums {
                Some([sum, left]) => vec![begin(&sum.view, none), begin(&left.view, all)],
                None => vec![begin(&out.view, none)],
            };
            let mut pass = (target.encoder()).begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(LABEL),
                color_attachments: &attachments,
                ..Default::default()
            });
            pass.set_viewport(0., 0., width as f32, height as f32, 0., 1.);
            pass.set_pipeline(if through { &made.through } else { &made.over });
            pass.set_bind_group(0, &bind, &[offset]);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..4, first..end);
            first = end;
            if first >= count {
                break;
            }
        }
        if let Some([sum, left]) = &sums {
            let bind = group([&sum.view, &left.view]);
            let offset = gpu::push_uniform(&rt, uniforms);
            let mut pass = (target.encoder()).begin_render_pass(&wgpu::RenderPassDescriptor {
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
            pass.set_viewport(0., 0., width as f32, height as f32, 0., 1.);
            pass.set_pipeline(&made.mix);
            pass.set_bind_group(0, &bind, &[offset]);
            pass.draw(0..3, 0..1);
        }
        Ok(out)
    }
}

fn pipelines(device: &wgpu::Device) -> Result<Pipelines, String> {
    let invalid = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let failed = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(LABEL),
        source: wgpu::ShaderSource::Wgsl(bae_gpu::wgsl!("foam.wgsl").into()),
    });
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty,
        count: None,
    };
    let picture = wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: false },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    };
    let uniform = wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Uniform,
        has_dynamic_offset: true,
        min_binding_size: std::num::NonZeroU64::new(BYTES),
    };
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(LABEL),
        entries: &[entry(0, uniform), entry(1, picture), entry(2, picture)],
    });
    let all = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(LABEL),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let to = |blend| {
        Some(wgpu::ColorTargetState {
            format: COLOR,
            blend,
            write_mask: wgpu::ColorWrites::ALL,
        })
    };
    let attributes = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x3];
    let make = |vertex, fragment, targets: &[Option<wgpu::ColorTargetState>]| {
        let buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: 4 * NUMBERS as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &attributes,
        })];
        let sprites = vertex == "corner";
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(LABEL),
            layout: Some(&all),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(vertex),
                compilation_options: Default::default(),
                buffers: if sprites { &buffers } else { &[] },
            },
            primitive: wgpu::PrimitiveState {
                topology: match sprites {
                    true => wgpu::PrimitiveTopology::TriangleStrip,
                    false => wgpu::PrimitiveTopology::TriangleList,
                },
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(fragment),
                compilation_options: Default::default(),
                targets,
            }),
            multiview_mask: None,
            cache: None,
        })
    };
    let blend = |src_factor, dst_factor| {
        let component = wgpu::BlendComponent {
            src_factor,
            dst_factor,
            operation: wgpu::BlendOperation::Add,
        };
        Some(wgpu::BlendState {
            color: component,
            alpha: component,
        })
    };
    use wgpu::BlendFactor::{One, OneMinusSrc, Zero};
    let over = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
    let made = Pipelines {
        over: make("corner", "near", &[to(over)]),
        through: make(
            "corner",
            "clear",
            &[to(blend(One, One)), to(blend(Zero, OneMinusSrc))],
        ),
        mix: make("everywhere", "together", &[to(None)]),
        layout,
    };
    let failed = pollster::block_on(failed.pop());
    match pollster::block_on(invalid.pop()).or(failed) {
        Some(e) => Err(format!("{LABEL}: {e}")),
        None => Ok(made),
    }
}
