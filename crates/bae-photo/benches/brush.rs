//! What a frame costs while somebody paints (docs/spec/photo-model.md): a document of
//! 3840 × 2160 at its own size, with the layer that is painted on, what is below and what is
//! above it.
//!
//! The paint of a stroke is gathered in a buffer of its own (how much of each pixel the brush
//! has covered) and goes on the layer as a whole: so its opacity is that of the stroke, not of
//! every dab. Two ways to gather it:
//!
//! - `cpu`: dabs in 16 bits by all cores, what changed is sent to the graphics card;
//! - `gpu`: dabs drawn by the graphics card.
//!
//! Then what may go on beside it: ten seconds without a pause, the canvas moving and growing
//! meanwhile, and a document of 30000 × 30000.
//!
//! `cargo bench -p bae-photo --bench brush [-- paced]`, about a minute. A number is the median, and in
//! brackets the slowest but one in a hundred, of `BAE_BENCH_FRAMES` (default 160) frames from
//! the first line of a frame's code until the graphics card has finished it.

use std::sync::Arc;
use std::time::Instant;

use bae_gpu::{GpuContext, GpuContextDescriptor, wgpu};
use rayon::prelude::*;

mod paint;
use paint::{
    Area, Dab, Hand, REACH, SIDE, Sparse, VIEW, at, cover, over, photograph, pointer, sorted_out,
};

const HZ: f32 = 120.0;
/// So many different layers are above that cannot be put together beforehand; more of them are
/// the same ones again.
const KEPT: u32 = 6;

const SHADER: &str = "
struct Work { corner: vec2<u32>, size: vec2<u32>, color: vec4<f32>, more: u32, view: vec4<f32> }
@group(0) @binding(0) var<uniform> work: Work;
@group(0) @binding(1) var below: texture_2d<f32>;
@group(0) @binding(2) var layer: texture_2d<f32>;
@group(0) @binding(3) var above: texture_2d<f32>;
@group(0) @binding(4) var paint: texture_2d<f32>;
@group(0) @binding(5) var shown: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(6) var multiplied: texture_2d_array<f32>;
@group(0) @binding(7) var s_linear: sampler;

fn over(b: vec4<f32>, s: vec4<f32>) -> vec4<f32> { return s + b * (1.0 - s.a); }

@compute @workgroup_size(16, 16)
fn put_together(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= work.size) { return; }
    let p = vec2<i32>(id.xy + work.corner);
    let covered = textureLoad(paint, p, 0).r * work.color.a;
    let stroke = vec4<f32>(work.color.rgb, 1.0) * covered;
    let painted = over(textureLoad(layer, p, 0), stroke);
    var all = over(textureLoad(below, p, 0), painted);
    for (var i = 0u; i < work.more; i++) {
        let s = textureLoad(multiplied, p, i % KEPT, 0);
        all = s * (1.0 - all.a) + all * (1.0 - s.a) + s * all;
    }
    all = over(all, textureLoad(above, p, 0));
    textureStore(shown, p, all);
}

// The whole view of a document that is moved and scaled: `view` is where its corner is, and how
// many pixels of the document one of the view is.
@compute @workgroup_size(16, 16)
fn moved(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= work.size) { return; }
    let at = (work.view.xy + (vec2<f32>(id.xy) + 0.5) * work.view.z) / vec2<f32>(WIDTH.0, HEIGHT.0);
    let covered = textureSampleLevel(paint, s_linear, at, 0.0).r * work.color.a;
    let stroke = vec4<f32>(work.color.rgb, 1.0) * covered;
    let painted = over(textureSampleLevel(layer, s_linear, at, 0.0), stroke);
    let all = over(over(textureSampleLevel(below, s_linear, at, 0.0), painted), textureSampleLevel(above, s_linear, at, 0.0));
    textureStore(shown, vec2<i32>(id.xy), all);
}

struct Dab { at: vec2<f32>, radius: f32, flow: f32 }
@group(0) @binding(0) var<storage, read> dabs: array<Dab>;
struct Drawn { @builtin(position) at: vec4<f32>, @location(0) p: vec2<f32>, @location(1) @interpolate(flat) flow: f32 }

@vertex
fn dab(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Drawn {
    let corner = vec2<f32>(f32(v & 1u), f32(v >> 1u)) * 2.0 - 1.0;
    let d = dabs[i];
    let at = (d.at + corner * d.radius * REACH) / vec2<f32>(WIDTH.0, HEIGHT.0) * 2.0 - 1.0;
    return Drawn(vec4<f32>(at.x, -at.y, 0.0, 1.0), corner * REACH, d.flow);
}

@fragment
fn cover(in: Drawn) -> @location(0) vec4<f32> {
    let r2 = dot(in.p, in.p);
    let m = select(0.0, exp2(-3.3219281 * r2) * in.flow, r2 < REACH * REACH);
    return vec4<f32>(m, m, m, m);
}

@group(0) @binding(0) var picture: texture_2d<f32>;

@vertex
fn whole(@builtin(vertex_index) v: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(v & 1u) * 4.0 - 1.0, f32(v >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

@fragment
fn window(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(textureLoad(picture, vec2<i32>(at.xy), 0).rgb, 1.0);
}
";

struct Bench {
    gpu: Arc<GpuContext>,
    frames: u32,
    paint_16: wgpu::Texture,
    paint_drawn: wgpu::Texture,
    work: wgpu::Buffer,
    dabs: wgpu::Buffer,
    together: wgpu::ComputePipeline,
    moved: wgpu::ComputePipeline,
    dab: wgpu::RenderPipeline,
    window: wgpu::RenderPipeline,
    of_16: wgpu::BindGroup,
    of_drawn: wgpu::BindGroup,
    of_moved: wgpu::BindGroup,
    with_dabs: wgpu::BindGroup,
    shown: wgpu::BindGroup,
    screen: wgpu::TextureView,
}

fn texture(
    gpu: &GpuContext,
    format: wgpu::TextureFormat,
    more: wgpu::TextureUsages,
) -> wgpu::Texture {
    gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: VIEW[0],
            height: VIEW[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | more,
        view_formats: &[],
    })
}

fn upload(gpu: &GpuContext, to: &wgpu::Texture, bytes: &[u8], texel: u32, area: Area) {
    let [width, height] = area.size();
    let start = (area.from[1] * VIEW[0] + area.from[0]) * texel;
    gpu.queue().write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: to,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: area.from[0],
                y: area.from[1],
                z: 0,
            },
            aspect: wgpu::TextureAspect::All,
        },
        &bytes[start as usize..],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(VIEW[0] * texel),
            rows_per_image: None,
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

impl Bench {
    fn new(gpu: Arc<GpuContext>, frames: u32) -> Self {
        use wgpu::{TextureFormat as F, TextureUsages as U};
        let device = gpu.device();
        let source = SHADER
            .replace("WIDTH", &VIEW[0].to_string())
            .replace("HEIGHT", &VIEW[1].to_string())
            .replace("KEPT", &format!("{KEPT}u"))
            .replace("REACH", &REACH.to_string());
        // One module each: they use the same bindings for different things.
        let part = |from: &str, to: &str| {
            let start = source.find(from).unwrap();
            let end = if to.is_empty() {
                source.len()
            } else {
                source.find(to).unwrap()
            };
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: None,
                source: wgpu::ShaderSource::Wgsl(source[start..end].to_owned().into()),
            })
        };
        let [together, dab, window] = [
            part("struct Work", "struct Dab"),
            part("struct Dab", "@group(0) @binding(0) var picture"),
            part("@group(0) @binding(0) var picture", ""),
        ];
        let whole = Area {
            from: [0; 2],
            to: VIEW,
        };
        let layers: Vec<wgpu::Texture> = (0..3u32)
            .map(|n| {
                let t = texture(&gpu, F::Rgba8Unorm, U::empty());
                let pixels: Vec<u8> = (0..VIEW[0] * VIEW[1])
                    .flat_map(|i| {
                        let v = (i.wrapping_mul(2_654_435_761) >> 24) as u8 / (n as u8 * 2 + 1);
                        [v, v / 2, v / 3, if n == 0 { 255 } else { v }]
                    })
                    .collect();
                upload(&gpu, &t, &pixels, 4, whole);
                t
            })
            .collect();
        let multiplied = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: VIEW[0],
                height: VIEW[1],
                depth_or_array_layers: KEPT,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: F::Rgba8Unorm,
            usage: U::TEXTURE_BINDING | U::COPY_DST,
            view_formats: &[],
        });
        let norm = gpu
            .features()
            .contains(wgpu::Features::TEXTURE_FORMAT_16BIT_NORM);
        assert!(norm, "no 16-bit textures");
        let paint_16 = texture(&gpu, F::R16Unorm, U::empty());
        let paint_drawn = texture(&gpu, F::R16Float, U::RENDER_ATTACHMENT);
        let picture = texture(&gpu, F::Rgba8Unorm, U::STORAGE_BINDING);
        let screen = texture(&gpu, F::Bgra8Unorm, U::RENDER_ATTACHMENT);
        let buffer = |size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let work = buffer(64, wgpu::BufferUsages::UNIFORM);
        let dabs = buffer(16 * 65536, wgpu::BufferUsages::STORAGE);
        let [together, moved] = ["put_together", "moved"].map(|name| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None,
                layout: None,
                module: &together,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let linear = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let draw = |module, vertex, fragment, format, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: None,
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let over = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let dab = draw(&dab, "dab", "cover", F::R16Float, over_red(over));
        let window = draw(&window, "whole", "window", F::Bgra8Unorm, None);
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let group = |layout: wgpu::BindGroupLayout,
                     entries: Vec<(u32, wgpu::BindingResource<'_>)>| {
            let entries: Vec<_> = entries
                .into_iter()
                .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &layout,
                entries: &entries,
            })
        };
        let views: Vec<_> = layers.iter().map(view).collect();
        let picture = view(&picture);
        let multiplied = multiplied.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        // (A pipeline has only the bindings it uses, each under its number.)
        let of = |pipeline: &wgpu::ComputePipeline, paint: &wgpu::Texture, moved: bool| {
            use wgpu::BindingResource as R;
            let paint = view(paint);
            let mut entries = vec![
                (0, work.as_entire_binding()),
                (1, R::TextureView(&views[0])),
                (2, R::TextureView(&views[1])),
                (3, R::TextureView(&views[2])),
                (4, R::TextureView(&paint)),
                (5, R::TextureView(&picture)),
            ];
            entries.push(match moved {
                false => (6, R::TextureView(&multiplied)),
                true => (7, R::Sampler(&linear)),
            });
            group(pipeline.get_bind_group_layout(0), entries)
        };
        Self {
            frames,
            of_16: of(&together, &paint_16, false),
            of_drawn: of(&together, &paint_drawn, false),
            of_moved: of(&moved, &paint_drawn, true),
            with_dabs: group(
                dab.get_bind_group_layout(0),
                vec![(0, dabs.as_entire_binding())],
            ),
            shown: group(
                window.get_bind_group_layout(0),
                vec![(0, wgpu::BindingResource::TextureView(&picture))],
            ),
            screen: view(&screen),
            paint_16,
            paint_drawn,
            work,
            dabs,
            together,
            moved,
            dab,
            window,
            gpu,
        }
    }

    /// What the graphics card has to do for a frame: `area` of the picture is made anew, or all of
    /// it if the canvas has `moved` (where its corner is, and how large a pixel).
    fn submit(&self, drawn: Option<&[Dab]>, area: Area, more: u32, moved: Option<[f32; 3]>) {
        let area = match moved {
            Some(_) => Area {
                from: [0; 2],
                to: VIEW,
            },
            None => area,
        };
        let mut encoder = self
            .gpu
            .device()
            .create_command_encoder(&Default::default());
        if let Some(dabs) = drawn.filter(|d| !d.is_empty()) {
            self.gpu
                .queue()
                .write_buffer(&self.dabs, 0, bytemuck::cast_slice(dabs));
            let view = self.paint_drawn.create_view(&Default::default());
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.dab);
            pass.set_bind_group(0, &self.with_dabs, &[]);
            pass.draw(0..4, 0..dabs.len() as u32);
        }
        if !area.is_empty() {
            let mut data = [0u8; 64];
            data[..16].copy_from_slice(bytemuck::bytes_of(&[area.from, area.size()]));
            data[16..32].copy_from_slice(bytemuck::bytes_of(&[0.8f32, 0.1, 0.1, 0.9]));
            data[32..36].copy_from_slice(&more.to_le_bytes());
            data[48..60].copy_from_slice(bytemuck::bytes_of(&moved.unwrap_or_default()));
            self.gpu.queue().write_buffer(&self.work, 0, &data);
            let mut pass = encoder.begin_compute_pass(&Default::default());
            let (pipeline, group) = match (moved, drawn) {
                (Some(_), _) => (&self.moved, &self.of_moved),
                (None, Some(_)) => (&self.together, &self.of_drawn),
                (None, None) => (&self.together, &self.of_16),
            };
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            let [w, h] = area.size().map(|v| v.div_ceil(16));
            pass.dispatch_workgroups(w, h, 1);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.screen,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.window);
            pass.set_bind_group(0, &self.shown, &[]);
            pass.draw(0..3, 0..1);
        }
        self.gpu.queue().submit([encoder.finish()]);
    }

    fn wait(&self) {
        let all = wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        };
        self.gpu.device().poll(all).unwrap();
    }

    fn clear(&self, paint: &mut [u16]) {
        paint.fill(0);
        let whole = Area {
            from: [0; 2],
            to: VIEW,
        };
        upload(
            &self.gpu,
            &self.paint_16,
            bytemuck::cast_slice(paint),
            2,
            whole,
        );
        upload(
            &self.gpu,
            &self.paint_drawn,
            bytemuck::cast_slice(paint),
            2,
            whole,
        );
        self.gpu.queue().submit([]);
        self.wait();
    }

    fn stroke(&self, name: &str, [diameter, spacing, speed]: [f32; 3], more: u32) {
        let mut paint = vec![0u16; (VIEW[0] * VIEW[1]) as usize];
        for on_gpu in [false, true] {
            self.clear(&mut paint);
            let mut hand = Hand {
                at: pointer(0.0, speed),
                left: 0.0,
                step: (diameter * spacing).max(1.0),
                radius: diameter / 2.0,
            };
            let mut times = Vec::new();
            let mut parts = [Vec::new(), Vec::new()];
            let mut first = 0.0;
            let mut count = 0;
            for frame in 0..self.frames {
                let to = pointer(frame as f32 / HZ, speed);
                let start = Instant::now();
                let dabs = hand.go(to);
                let area = Area::of(&dabs);
                count += dabs.len();
                if !on_gpu && !area.is_empty() {
                    cover(&mut paint, &dabs, area);
                }
                let covered = start.elapsed();
                if !on_gpu && !area.is_empty() {
                    upload(
                        &self.gpu,
                        &self.paint_16,
                        bytemuck::cast_slice(&paint),
                        2,
                        area,
                    );
                }
                self.submit(on_gpu.then_some(&dabs), area, more, None);
                let handed_over = start.elapsed();
                self.wait();
                let ms = start.elapsed().as_secs_f64() * 1e3;
                if frame == 0 {
                    first = ms;
                } else if !dabs.is_empty() {
                    times.push(ms);
                    parts[0].push(covered.as_secs_f64() * 1e3);
                    parts[1].push((handed_over - covered).as_secs_f64() * 1e3);
                }
            }
            let [painted, sent] = parts.map(|mut p| at(&mut p, 0.5));
            println!(
                "  {name:<34} {}  {:6.2} ({:5.2}) ms   first {first:5.2}   dabs {:5.2}, sent {:5.2}   {:.1} dabs a frame",
                if on_gpu { "gpu" } else { "cpu" },
                at(&mut times, 0.5),
                at(&mut times, 0.99),
                painted,
                sent,
                count as f32 / self.frames as f32,
            );
        }
    }
}

impl Bench {
    /// Painting at the pace of a screen, and more of what may go on beside it.
    fn beside(&self, name: &str, seconds: f32, brush: [f32; 3], how: How, picture: &Arc<[u8]>) {
        let How {
            on_gpu,
            moving,
            full,
        } = how;
        let frames = (seconds * HZ) as u32;
        let [diameter, spacing, speed] = brush;
        let mut paint = vec![0u16; (VIEW[0] * VIEW[1]) as usize];
        self.clear(&mut paint);
        let mut hand = Hand {
            at: pointer(0.0, speed),
            left: 0.0,
            step: (diameter * spacing).max(1.0),
            radius: diameter / 2.0,
        };
        let mut times = Vec::new();
        let mut of_us = Vec::new();
        // The same dabs in the document's own size, by other threads and in their own time.
        let (send, dabs_to_do) = std::sync::mpsc::channel::<Vec<Dab>>();
        let picture = picture.clone();
        let whole = full.map(|_| std::thread::spawn(move || in_full(dabs_to_do, &picture)));
        for frame in 0..frames {
            let t = frame as f32 / HZ;
            let start = Instant::now();
            let dabs = hand.go(pointer(t, speed));
            let area = Area::of(&dabs);
            if !on_gpu && !area.is_empty() {
                cover(&mut paint, &dabs, area);
                upload(
                    &self.gpu,
                    &self.paint_16,
                    bytemuck::cast_slice(&paint),
                    2,
                    area,
                );
            }
            let view = moving.then(|| [400.0 * t, 200.0 * t, 1.0 + 0.5 * (t * 3.0).sin()]);
            let ours = start.elapsed().as_secs_f64() * 1e3;
            self.submit(on_gpu.then_some(&dabs), area, 0, view);
            if let Some(k) = full {
                let large = dabs.iter().map(|d| Dab {
                    at: d.at.map(|v| v * k),
                    radius: d.radius * k,
                    flow: d.flow,
                });
                send.send(large.collect()).unwrap();
            }
            self.wait();
            times.push(start.elapsed().as_secs_f64() * 1e3);
            of_us.push(ours);
            // As a screen would have it: the next one is not begun before its time.
            let rest = (1.0 / f64::from(HZ)) - start.elapsed().as_secs_f64();
            std::thread::sleep(std::time::Duration::from_secs_f64(rest.max(0.0)));
        }
        drop(send);
        let slowest = times.iter().copied().fold(0.0, f64::max);
        println!(
            "  {name:<38} {:6.2} ({:5.2}) ms   slowest of {frames}: {slowest:.2}, over 8 ms: {}; of it dabs and sending {:.2} ({:.2})",
            at(&mut times.clone(), 0.5),
            at(&mut times.clone(), 0.99),
            times.iter().filter(|t| **t > 8.0).count(),
            at(&mut of_us.clone(), 0.5),
            at(&mut of_us, 0.99),
        );
        if let Some(whole) = whole {
            println!("{}", whole.join().unwrap());
        }
    }
}

/// What goes on while [`Bench::beside`] paints.
#[derive(Clone, Copy)]
struct How {
    /// What is seen is painted by the graphics card.
    on_gpu: bool,
    /// The canvas is moved and scaled.
    moving: bool,
    /// What is kept is made, too: the document is so many times as large as the view shows it.
    full: Option<f32>,
}

/// A stroke in the full size of a large document: its paint as it comes, and once it ends the
/// tiles it changes, packed. What is said of it.
fn in_full(dabs: std::sync::mpsc::Receiver<Vec<Dab>>, picture: &[u8]) -> String {
    let half = (rayon::current_num_threads() / 2).max(1);
    let threads = rayon::ThreadPoolBuilder::new()
        .num_threads(half)
        .start_handler(|_| later());
    let mut paint = Sparse::default();
    let mut end = Instant::now();
    let mut busy = 0.0;
    threads.build().unwrap().install(move || {
        while let Ok(mut now) = dabs.recv() {
            now.extend(dabs.try_iter().flatten());
            let start = Instant::now();
            paint.cover(&now);
            busy += start.elapsed().as_secs_f64() * 1e3;
            end = Instant::now();
        }
        // (The time from the last dab on.)
        let late = end.elapsed().as_secs_f64() * 1e3;
        let start = Instant::now();
        let across = VIEW[0] as usize / SIDE;
        let down = VIEW[1] as usize / SIDE;
        let sizes = paint.tiles.par_iter().map(|(at, paint)| {
            // What is below is the same picture again and again.
            let [x, y] = [at[0].rem_euclid(across as i32), at[1].rem_euclid(down as i32)];
            let mut tile = vec![0u8; SIDE * SIDE * 4];
            for (i, line) in tile.as_chunks_mut::<{ SIDE * 4 }>().0.iter_mut().enumerate() {
                let from = ((y as usize * SIDE + i) * VIEW[0] as usize + x as usize * SIDE) * 4;
                line.copy_from_slice(&picture[from..from + SIDE * 4]);
            }
            for (p, c) in tile.as_chunks_mut::<4>().0.iter_mut().zip(paint) {
                let was = [p[0], p[1], p[2], p[3]].map(|v| f32::from(v) / 255.0);
                let now = over(was, [0.8, 0.1, 0.1], f32::from(*c) / 65535.0);
                for (p, v) in p.iter_mut().zip(now) {
                    *p = (v * 255.0 + 0.5) as u8;
                }
            }
            let name = blake3::hash(&tile);
            let packed = lz4_flex::block::compress(&sorted_out(&tile, SIDE, 1));
            packed.len() + usize::from(name.as_bytes()[0] == 0)
        });
        let size: usize = sizes.sum();
        let n = paint.tiles.len();
        format!(
            "      in full by {half} threads: {n} tiles, {:.0} MB; painted beside in {busy:.0} ms, behind by {late:.0} ms at the end; put on the layer, named and packed ({:.0} MB) in {:.0} ms",
            (n * SIDE * SIDE * 4) as f64 / 1e6,
            size as f64 / 1e6,
            start.elapsed().as_secs_f64() * 1e3,
        )
    })
}

/// Of one channel only that counts.
fn over_red(blend: Option<wgpu::BlendState>) -> Option<wgpu::BlendState> {
    blend.map(|_| {
        let over = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrc,
            operation: wgpu::BlendOperation::Add,
        };
        wgpu::BlendState {
            color: over,
            alpha: over,
        }
    })
}

/// The painting threads are those a person waits for: else a Mac puts them on its slow cores
/// whenever they have rested for a moment.
fn at_once() {
    #[cfg(target_os = "macos")]
    // SAFETY: it changes only this thread's own class.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
    }
}

/// Work nobody waits for: it gives way to the painting.
fn later() {
    #[cfg(target_os = "macos")]
    // SAFETY: it changes only this thread's own class.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0);
    }
}

fn main() {
    // `BAE_BENCH_PLAIN=1`: as threads are without being told.
    let plain = std::env::var_os("BAE_BENCH_PLAIN").is_some();
    let threads = std::env::var("BAE_BENCH_THREADS").ok();
    let threads = threads.and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut pool = rayon::ThreadPoolBuilder::new().num_threads(threads);
    if !plain {
        at_once();
        pool = pool.start_handler(|_| at_once());
    }
    pool.build_global().unwrap();
    let frames = std::env::var("BAE_BENCH_FRAMES").ok();
    let frames = frames.and_then(|v| v.parse().ok()).unwrap_or(160);
    let gpu = GpuContext::new_headless(GpuContextDescriptor {
        validation: false,
        panic_on_uncaptured_error: true,
        ..GpuContextDescriptor::default()
    });
    let gpu = match gpu {
        Ok(gpu) => gpu,
        Err(e) => return eprintln!("brush: no GPU ({e}); skipped"),
    };
    println!(
        "{} x {}, {HZ} frames a second, on {}, {} threads",
        VIEW[0],
        VIEW[1],
        gpu.summary(),
        rayon::current_num_threads()
    );
    let b = Bench::new(gpu, frames);
    b.stroke("(warming up)", [2000.0, 0.05, 6000.0], 0);
    let only_paced = std::env::args().any(|a| a == "paced");
    for (diameter, spacing, speed) in [
        (2000.0, 0.25, 4000.0),
        (2000.0, 0.05, 4000.0),
        (2000.0, 0.01, 4000.0),
        (2000.0, 0.01, 16000.0),
        (500.0, 0.25, 4000.0),
        (500.0, 0.05, 16000.0),
        (100.0, 0.1, 16000.0),
        (20.0, 0.1, 16000.0),
    ] {
        let name = format!("{diameter} px, every {}%, {speed} px/s", spacing * 100.0);
        if !only_paced {
            b.stroke(&name, [diameter, spacing, speed], 0);
        }
    }
    println!(" at the pace of a screen");
    let soft = [2000.0, 0.05, 4000.0];
    // Beside it the processor makes what is kept, in the document's own size.
    let picture: Arc<[u8]> = photograph().into();
    let gpu = How {
        on_gpu: true,
        moving: false,
        full: Some(1.0),
    };
    let cpu = How {
        on_gpu: false,
        ..gpu
    };
    b.beside("2000 px, ten seconds, gpu", 10.0, soft, gpu, &picture);
    b.beside("2000 px, ten seconds, cpu", 10.0, soft, cpu, &picture);
    let moving = How {
        moving: true,
        ..gpu
    };
    let name = "2000 px, the canvas moves and grows, gpu";
    b.beside(name, 2.0, soft, moving, &picture);
    // 30000 pixels across in a view of 2160.
    let k = 30000.0 / VIEW[1] as f32;
    let huge = How {
        full: Some(k),
        ..gpu
    };
    let small = [2000.0 / k, 0.05, 2500.0];
    let name = "2000 px of 30000 x 30000, in view, gpu";
    b.beside(name, 1.0, small, huge, &picture);
    println!(" and with layers above that cannot be put together beforehand");
    for more in [10, 30, 100] {
        let name = format!("2000 px, {more} multiplied layers above");
        if !only_paced {
            b.stroke(&name, [2000.0, 0.05, 4000.0], more);
        }
    }
}
