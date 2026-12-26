//! How BAI's canvas can be drawn (docs/spec/draw-model.md §8): a drawing of N objects of twelve
//! anchors with a fill and a stroke, one in a hundred of them large, in a view of 3840 × 2160.
//!
//! - all of it anew every frame, or from objects encoded once;
//! - in tiles that are kept: what a region of the view costs, and putting tiles together;
//! - dragging one and a tenth of the objects.
//!
//! `cargo bench -p bae-vector --bench canvas [-- [tiles] <objects>…]` (default 10000); with
//! `tiles` only the canvas made of those. A number is the
//! median of `BAE_BENCH_FRAMES` (default 40) frames from the first line of its code until the
//! graphics card has finished it, and in brackets what of it is the processor's.

use std::sync::Arc;
use std::time::Instant;

use bae_gpu::{GpuContext, GpuContextDescriptor, wgpu};
use bae_vector::kurbo::{Affine, BezPath, Point, Rect, Shape, Stroke};
use bae_vector::render::{VELLO_FORMAT, VelloRenderer};
use vello::Scene;
use vello::peniko::{Color, Fill};

const VIEW: [u32; 2] = [3840, 2160];
const TILE: u32 = 512;
/// What is drawn at once is no larger.
const WORK: [u32; 2] = [4096, 3072];

struct Rng(u64);

impl Rng {
    /// From 0 to 1.
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn within(&mut self, from: f64, to: f64) -> f64 {
        from + (to - from) * self.next()
    }
}

struct Object {
    path: BezPath,
    at: Affine,
    color: Color,
    bounds: Rect,
    kept: Scene,
}

impl Object {
    fn encode(&self, to: &mut Scene, at: Affine) {
        let at = at * self.at;
        to.fill(Fill::NonZero, at, self.color, None, &self.path);
        to.stroke(&Stroke::new(1.5), at, Color::BLACK, None, &self.path);
    }
}

/// A round shape of twelve anchors.
fn blob(rng: &mut Rng, size: f64) -> BezPath {
    let corners: Vec<Point> = (0..12)
        .map(|i| {
            let a = f64::from(i) * std::f64::consts::TAU / 12.0;
            let r = size / 2.0 * rng.within(0.6, 1.0);
            Point::new(a.cos() * r, a.sin() * r)
        })
        .collect();
    let mut path = BezPath::new();
    path.move_to(corners[0]);
    for i in 0..12 {
        let at = |k: usize| corners[(i + k) % 12];
        let (before, after) = (at(11), at(2));
        let one = at(0) + (at(1) - before) / 6.0;
        let two = at(1) - (after - at(0)) / 6.0;
        path.curve_to(one, two, at(1));
    }
    path.close_path();
    path
}

fn drawing(count: usize) -> Vec<Object> {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let [w, h] = VIEW.map(f64::from);
    let across = (count as f64 * w / h).sqrt();
    let cell = w / across;
    (0..count)
        .map(|i| {
            let size = match i % 100 {
                0 => rng.within(8.0, 25.0) * cell,
                _ => rng.within(0.5, 1.8) * cell,
            };
            let at = Affine::translate((rng.within(0.0, w), rng.within(0.0, h)));
            let path = blob(&mut rng, size);
            let [r, g, b] = [(); 3].map(|()| rng.next() as f32);
            let mut object = Object {
                bounds: (at * path.clone()).bounding_box().inflate(1.0, 1.0),
                color: Color::new([r, g, b, 1.0]),
                path,
                at,
                kept: Scene::new(),
            };
            let mut kept = Scene::new();
            object.encode(&mut kept, Affine::IDENTITY);
            object.kept = kept;
            object
        })
        .collect()
}

/// Which objects are in which square of the drawing.
struct Index {
    cells: Vec<Vec<u32>>,
    across: usize,
    side: f64,
}

impl Index {
    fn new(objects: &[Object]) -> Self {
        let side = 128.0;
        let [across, down] = VIEW.map(|v| (f64::from(v) / side).ceil() as usize);
        let mut out = Index {
            cells: vec![Vec::new(); across * down],
            across,
            side,
        };
        for (i, object) in objects.iter().enumerate() {
            for cell in out.touched(object.bounds) {
                out.cells[cell].push(i as u32);
            }
        }
        out
    }

    fn touched(&self, area: Rect) -> Vec<usize> {
        let down = self.cells.len() / self.across;
        let cell = |v: f64, all: usize| ((v / self.side).max(0.0) as usize).min(all - 1);
        let (x0, x1) = (cell(area.x0, self.across), cell(area.x1, self.across));
        let (y0, y1) = (cell(area.y0, down), cell(area.y1, down));
        let row = |y| (x0..=x1).map(move |x| (y, x));
        let all = (y0..=y1).flat_map(row);
        all.map(|(y, x)| y * self.across + x).collect()
    }

    /// Lowest first.
    fn within(&self, objects: &[Object], area: Rect) -> Vec<u32> {
        let cells = self.touched(area);
        let mut all: Vec<u32> = cells
            .iter()
            .flat_map(|c| self.cells[*c].iter().copied())
            .collect();
        all.sort_unstable();
        all.dedup();
        all.retain(|i| objects[*i as usize].bounds.overlaps(area));
        all
    }
}

fn texture(gpu: &GpuContext, [width, height]: [u32; 2], layers: u32) -> wgpu::Texture {
    gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("canvas"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: VELLO_FORMAT,
        usage: wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

struct Bench {
    gpu: Arc<GpuContext>,
    vello: Arc<VelloRenderer>,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    frames: usize,
}

impl Bench {
    /// `one` draws frame `i`.
    fn time(&self, what: &str, mut one: impl FnMut(usize)) {
        let mut all: Vec<(f64, f64)> = Vec::new();
        for i in 0..self.frames + 5 {
            let started = Instant::now();
            one(i);
            let given = started.elapsed();
            self.gpu.wait_idle().unwrap();
            if i >= 5 {
                all.push((
                    started.elapsed().as_secs_f64() * 1e3,
                    given.as_secs_f64() * 1e3,
                ));
            }
        }
        let median = |mut all: Vec<f64>| {
            all.sort_by(f64::total_cmp);
            all[all.len() / 2]
        };
        let (total, given): (Vec<f64>, Vec<f64>) = all.into_iter().unzip();
        println!(
            "  {what:<58} {:6.2} ms ({:5.2})",
            median(total),
            median(given)
        );
    }

    /// How much of the top left `w` x `h` of what was drawn last has something on it. (Vello has
    /// buffers of one size: what does not fit is not drawn, and it says nothing.)
    fn painted(&self, [w, h]: [u32; 2]) {
        let all = bae_gpu::transfer::read_texture(&self.gpu, &self.texture).unwrap();
        let rows = (0..h).flat_map(|y| all.row(y)[..w as usize * 4].as_chunks::<4>().0);
        let there = rows.filter(|p| p[3] > 0).count();
        let part = there as f64 * 100.0 / f64::from(w * h);
        println!("      {part:.1} % of it is painted");
    }

    fn draw(&self, scene: &Scene, [w, h]: [u32; 2]) {
        self.vello
            .render_into(&self.gpu, scene, &self.view, w, h)
            .unwrap();
    }
}

/// Tiles, layers of one texture: as many as the view needs and one more each way. A tile's place
/// in the drawing says which layer it is in.
struct Tiles {
    pipeline: wgpu::RenderPipeline,
    binding: wgpu::BindGroup,
    place: wgpu::Buffer,
    tiles: wgpu::Texture,
    target: wgpu::TextureView,
    seen: wgpu::Texture,
}

const ACROSS: u32 = 9;
const DOWN: u32 = 6;
/// Of them at once, for what is below the dragged objects, these, and what is above.
const SETS: u32 = 3;

const PUT: &str = "
struct Place { by: vec2f, zoom: f32, sets: u32 }
@group(0) @binding(0) var tiles: texture_2d_array<f32>;
@group(0) @binding(1) var smooth_: sampler;
@group(0) @binding(2) var<uniform> place: Place;
struct Out { @builtin(position) at: vec4f, @location(0) uv: vec2f, @location(1) @interpolate(flat) tile: u32 }
@vertex fn vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Out {
    let uv = vec2f(f32(v & 1u), f32(v >> 1u));
    let first = floor(place.by / 512.0);
    let n = i % 54u;
    let cell = first + vec2f(f32(n % 9u), f32(n / 9u));
    let p = ((cell + uv) * 512.0 - place.by) * place.zoom / vec2f(3840.0, 2160.0) * 2.0 - 1.0;
    let c = vec2u(vec2i(cell) + 900 * 6) % vec2u(9u, 6u);
    return Out(vec4f(p.x, -p.y, 0.0, 1.0), uv, c.y * 9u + c.x + (i / 54u) * 54u);
}
@fragment fn fs(in: Out) -> @location(0) vec4f {
    let c = textureSample(tiles, smooth_, in.uv, in.tile);
    return vec4f(c.rgb * c.a, c.a);
}";

/// The layer of the tile at `[x, y]`.
fn layer_of([x, y]: [i64; 2]) -> u32 {
    let [x, y] = [
        x.rem_euclid(ACROSS.into()) as u32,
        y.rem_euclid(DOWN.into()) as u32,
    ];
    y * ACROSS + x
}

impl Tiles {
    fn new(gpu: &GpuContext) -> Self {
        let device = gpu.device();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("canvas"),
            source: wgpu::ShaderSource::Wgsl(PUT.into()),
        });
        let blend = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("canvas"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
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
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: VELLO_FORMAT,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let tiles = texture(gpu, [TILE, TILE], ACROSS * DOWN * SETS);
        let view = tiles.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let place = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("canvas"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("canvas"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: place.as_entire_binding(),
                },
            ],
        });
        let seen = texture(gpu, VIEW, 1);
        Tiles {
            pipeline,
            binding,
            place,
            tiles,
            target: seen.create_view(&Default::default()),
            seen,
        }
    }

    /// Puts what [`Bench`] drew last, `n` tiles across and down from the tile `first` on, into the
    /// tiles of the set `set`.
    fn take(&self, b: &Bench, first: [i64; 2], n: [u32; 2], set: u32) {
        let mut encoder = b.gpu.device().create_command_encoder(&Default::default());
        for (y, x) in (0..n[1]).flat_map(|y| (0..n[0]).map(move |x| (y, x))) {
            let layer = layer_of([first[0] + i64::from(x), first[1] + i64::from(y)]);
            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo {
                    origin: wgpu::Origin3d {
                        x: x * TILE,
                        y: y * TILE,
                        z: 0,
                    },
                    ..b.texture.as_image_copy()
                },
                wgpu::TexelCopyTextureInfo {
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer + set * ACROSS * DOWN,
                    },
                    ..self.tiles.as_image_copy()
                },
                wgpu::Extent3d {
                    width: TILE,
                    height: TILE,
                    depth_or_array_layers: 1,
                },
            );
        }
        b.gpu.queue().submit([encoder.finish()]);
    }

    /// The view: `sets` of the tiles over each other, from `by` in the drawing on.
    fn put(&self, gpu: &GpuContext, by: [f64; 2], zoom: f64, sets: u32) {
        let mut place = [0; 16];
        let numbers = [by[0] as f32, by[1] as f32, zoom as f32].map(f32::to_ne_bytes);
        place[..12].copy_from_slice(&numbers.concat());
        gpu.queue().write_buffer(&self.place, 0, &place);
        let mut encoder = gpu.device().create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("canvas"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.binding, &[]);
            pass.draw(0..4, 0..ACROSS * DOWN * sets);
        }
        gpu.queue().submit([encoder.finish()]);
    }
}

/// The canvas as it could be: tiles that are kept, drawn again where something changed.
struct Canvas<'o> {
    b: &'o Bench,
    tiles: Tiles,
    objects: &'o [Object],
    index: Index,
}

impl Canvas<'_> {
    /// Draws `n` tiles from `first` on, at `zoom`: the objects that `which` takes.
    fn draw(
        &self,
        first: [i64; 2],
        n: [u32; 2],
        zoom: f64,
        set: u32,
        which: &dyn Fn(usize) -> bool,
    ) {
        let side = f64::from(TILE);
        let from = first.map(|v| v as f64 * side);
        let [w, h] = n.map(|v| f64::from(v) * side);
        let area = Rect::new(from[0], from[1], from[0] + w, from[1] + h);
        let area = Rect::new(
            area.x0 / zoom,
            area.y0 / zoom,
            area.x1 / zoom,
            area.y1 / zoom,
        );
        let at = Affine::translate((-from[0], -from[1])) * Affine::scale(zoom);
        let mut scene = Scene::new();
        for i in self.index.within(self.objects, area) {
            if which(i as usize) {
                scene.append(&self.objects[i as usize].kept, Some(at));
            }
        }
        self.b.draw(&scene, n.map(|v| v * TILE));
        self.tiles.take(self.b, first, n, set);
    }

    /// All that is seen, in pieces that fit.
    fn all(&self, first: [i64; 2], zoom: f64, set: u32, which: &dyn Fn(usize) -> bool) {
        for (x, y, w, h) in PIECES {
            self.draw([first[0] + x, first[1] + y], [w, h], zoom, set, which);
        }
    }

    fn seen(&self, what: &str) {
        let all = bae_gpu::transfer::read_texture(&self.b.gpu, &self.tiles.seen).unwrap();
        let rows = (0..VIEW[1]).flat_map(|y| all.row(y).as_chunks::<4>().0);
        let there = rows.filter(|p| p[3] > 0).count() as f64;
        println!(
            "      {:.1} % of {what} is painted",
            there * 100.0 / f64::from(VIEW[0] * VIEW[1])
        );
    }
}

/// The tiles of the view in pieces of at most eight: left, top, how many.
const PIECES: [(i64, i64, u32, u32); 9] = [
    (0, 0, 4, 2),
    (4, 0, 4, 2),
    (8, 0, 1, 2),
    (0, 2, 4, 2),
    (4, 2, 4, 2),
    (8, 2, 1, 2),
    (0, 4, 4, 2),
    (4, 4, 4, 2),
    (8, 4, 1, 2),
];

fn canvas(b: &Bench, objects: &[Object]) {
    println!(" tiles that are kept, as the canvas would");
    let canvas = Canvas {
        b,
        tiles: Tiles::new(&b.gpu),
        objects,
        index: Index::new(objects),
    };
    let every = |_: usize| true;
    let show = |by: [f64; 2], zoom, sets| canvas.tiles.put(&b.gpu, by, zoom, sets);
    b.time("everything drawn again (another zoom, in the end)", |_| {
        canvas.all([0, 0], 1.0, 0, &every);
        show([0.0; 2], 1.0, 1);
    });
    canvas.seen("the view");
    b.time("  a third of it a frame, the rest as it was, scaled", |i| {
        let first = i % 3 * 3;
        for (x, y, w, h) in &PIECES[first..first + 3] {
            canvas.draw([*x, *y], [*w, *h], 1.0, 0, &every);
        }
        show([0.0; 2], 1.03, 1);
    });
    canvas.all([0, 0], 1.0, 0, &every);
    // Forty points a frame: every thirteenth frame needs a new column.
    let mut last = 0;
    b.time("panning", |i| {
        let x = i as f64 * 40.0;
        let column = (x / f64::from(TILE)) as i64 + i64::from(ACROSS) - 1;
        if column > last.max(i64::from(ACROSS) - 1) {
            last = column;
            canvas.draw([column, 0], [1, DOWN], 1.0, 0, &every);
        }
        show([x, 0.0], 1.0, 1);
    });
    b.time("  a frame with a new column", |i| {
        let column = (i % 7) as i64;
        canvas.draw([column, 0], [1, DOWN], 1.0, 0, &every);
        show([column as f64 * 512.0, 0.0], 1.0, 1);
    });
    canvas.all([0, 0], 1.0, 0, &every);
    // (One that is no larger than usual, across the corner of four tiles.)
    b.time("dragging one: the four tiles it is on", |_| {
        canvas.draw([2, 1], [2, 2], 1.0, 0, &every);
        show([0.0; 2], 1.0, 1);
    });
    canvas.seen("the view");
    // Those that are dragged are together: a group, a layer.
    let tenth = objects.len() / 10;
    let dragged = |i: usize| (tenth * 4..tenth * 5).contains(&i);
    b.time(&format!("beginning to drag {tenth} of a layer"), |_| {
        canvas.all([0, 0], 1.0, 0, &|i| i < tenth * 4);
        canvas.all([0, 0], 1.0, 1, &dragged);
        canvas.all([0, 0], 1.0, 2, &|i| i >= tenth * 5);
        show([0.0; 2], 1.0, 3);
    });
    canvas.seen("the view");
    b.time(
        "  dragging them: three sets of tiles over each other",
        |i| {
            // (Here all three move; what costs is putting them together.)
            show([i as f64, 0.0], 1.0, 3);
        },
    );
    b.time("  turning or scaling them: they are drawn again", |_| {
        canvas.all([0, 0], 1.0, 1, &dragged);
        show([0.0; 2], 1.0, 3);
    });
}

fn bench(b: &Bench, count: usize, only_tiles: bool) {
    let objects = drawing(count);
    if only_tiles {
        println!("{count} objects");
        return canvas(b, &objects);
    }
    let started = Instant::now();
    let index = Index::new(&objects);
    println!(
        "{count} objects (index built in {:.1} ms)",
        started.elapsed().as_secs_f64() * 1e3
    );
    let all = |to: &mut Scene, of: &mut dyn Iterator<Item = &Object>, at: Affine| {
        of.for_each(|o| to.append(&o.kept, Some(at)));
    };
    let mut whole = Scene::new();
    all(&mut whole, &mut objects.iter(), Affine::IDENTITY);

    println!(" the whole view every frame");
    b.time("everything encoded anew", |i| {
        let mut scene = Scene::new();
        let at = Affine::translate((i as f64, 0.0));
        objects.iter().for_each(|o| o.encode(&mut scene, at));
        b.draw(&scene, VIEW);
    });
    b.painted(VIEW);
    b.time("from objects encoded once", |i| {
        let mut scene = Scene::new();
        all(
            &mut scene,
            &mut objects.iter(),
            Affine::translate((i as f64, 0.0)),
        );
        b.draw(&scene, VIEW);
    });
    b.painted(VIEW);
    b.time("from the drawing encoded once: panning", |i| {
        let mut scene = Scene::new();
        scene.append(&whole, Some(Affine::translate((i as f64, 0.0))));
        b.draw(&scene, VIEW);
    });
    b.painted(VIEW);
    for zoom in [0.25, 2.0, 8.0] {
        b.time(&format!("  zoomed to {zoom}, only what is seen"), |i| {
            let at = Affine::scale(zoom * (1.0 + i as f64 * 1e-3));
            let [w, h] = VIEW.map(|v| f64::from(v) / zoom);
            let seen = index.within(&objects, Rect::new(0.0, 0.0, w, h));
            let mut scene = Scene::new();
            all(
                &mut scene,
                &mut seen.iter().map(|i| &objects[*i as usize]),
                at,
            );
            b.draw(&scene, VIEW);
        });
        b.painted(VIEW);
    }
    let middle = count / 2;
    let part = |range: std::ops::Range<usize>| {
        let mut scene = Scene::new();
        all(&mut scene, &mut objects[range].iter(), Affine::IDENTITY);
        scene
    };
    let (below, above) = (part(0..middle), part(middle + 1..count));
    b.time("dragging one: what is below, it, what is above", |i| {
        let mut scene = Scene::new();
        scene.append(&below, None);
        scene.append(
            &objects[middle].kept,
            Some(Affine::translate((i as f64, 0.0))),
        );
        scene.append(&above, None);
        b.draw(&scene, VIEW);
    });
    b.painted(VIEW);

    println!(" a region, for tiles that are kept");
    for size in [
        [256, 256],
        [512, 512],
        [1024, 512],
        [1024, 1024],
        [2048, 1024],
        [3840, 512],
    ] {
        let [w, h] = size.map(f64::from);
        let mut seen = 0;
        b.time(&format!("{} x {}", size[0], size[1]), |i| {
            let x = (i % 8) as f64 * 37.0 * f64::from(u8::from(w < 3000.0));
            let area = Rect::new(x, 700.0, x + w, 700.0 + h);
            let within = index.within(&objects, area);
            seen = within.len();
            let mut scene = Scene::new();
            let at = Affine::translate((-x, -700.0));
            all(
                &mut scene,
                &mut within.iter().map(|i| &objects[*i as usize]),
                at,
            );
            b.draw(&scene, size);
        });
        println!("      with {seen} objects");
        b.painted(size);
    }
    b.time("four tiles of 512, one after another", |_| {
        for t in 0..4 {
            let x = f64::from(t) * 512.0;
            let area = Rect::new(x, 700.0, x + 512.0, 1212.0);
            let within = index.within(&objects, area);
            let mut scene = Scene::new();
            let at = Affine::translate((-x, -700.0));
            all(
                &mut scene,
                &mut within.iter().map(|i| &objects[*i as usize]),
                at,
            );
            b.draw(&scene, [512, 512]);
        }
    });

    canvas(b, &objects);

    println!(" dragging every tenth, {} objects", count / 10);
    b.time("they alone, the whole view", |i| {
        let mut scene = Scene::new();
        let at = Affine::translate((i as f64, 0.0));
        all(&mut scene, &mut objects.iter().step_by(10), at);
        b.draw(&scene, VIEW);
    });
    b.painted(VIEW);
    b.time("everything, each where it belongs", |i| {
        let mut scene = Scene::new();
        let at = Affine::translate((i as f64, 0.0));
        for (k, o) in objects.iter().enumerate() {
            scene.append(
                &o.kept,
                Some(if k % 10 == 0 { at } else { Affine::IDENTITY }),
            );
        }
        b.draw(&scene, VIEW);
    });
    b.painted(VIEW);
}

fn main() {
    let counts: Vec<usize> = std::env::args().filter_map(|a| a.parse().ok()).collect();
    let only_tiles = std::env::args().any(|a| a == "tiles");
    let frames = std::env::var("BAE_BENCH_FRAMES").ok();
    let frames = frames.and_then(|v| v.parse().ok()).unwrap_or(40);
    let gpu = GpuContext::new_headless(GpuContextDescriptor {
        validation: false,
        panic_on_uncaptured_error: true,
        ..GpuContextDescriptor::default()
    });
    let gpu = match gpu {
        Ok(gpu) => gpu,
        Err(e) => return eprintln!("canvas: no GPU ({e}); skipped"),
    };
    println!("{} x {} on {}", VIEW[0], VIEW[1], gpu.summary());
    let texture = texture(&gpu, WORK, 1);
    let bench_on = Bench {
        vello: VelloRenderer::shared(&gpu).unwrap(),
        view: texture.create_view(&Default::default()),
        texture,
        gpu,
        frames,
    };
    for count in if counts.is_empty() {
        vec![10_000]
    } else {
        counts
    } {
        bench(&bench_on, count, only_tiles);
    }
}
