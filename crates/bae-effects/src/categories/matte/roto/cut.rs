//! The segmentation behind Object Matte (`cut.wgsl`): a matte of the layer on
//! a grid of about 960 cells across, from strokes ([`Cutter::select`]) or
//! from the matte of the frame before ([`Cutter::advance`]).
//!
//! The grid is that of the layer, whatever the render size;
//! [`Cutter::enlarge`] puts the outline back on the image's edges.
use std::sync::Arc;

use bae_gpu::{BufferInit as _, wgpu};
use bae_render::{GpuImage, IRect, RenderError};

use crate::{
    EffectTarget,
    effects::{image_grid, temporal::flow},
    gpu::{self, Binding, Kernel, KernelKey, KernelSource, Resource, UniformWriter},
};

const LABEL: &str = "bae.vision.cut";
const BYTES: u32 = 128;
/// Cells along the longer side of a layer, about.
const CELLS: f64 = 960.;
/// Colour bins of a histogram (`cut.wgsl`).
const BIN_COUNT: u32 = 1728;
/// The shorter side above which a grid gets a coarser one.
const COARSEST: u32 = 70;
/// Primal-dual steps per grid while the colours settle, on the last cut, and
/// from one frame to the next.
const STEPS: [u32; 3] = [60, 40, 30];
/// Times the colours are learnt anew from the matte, at half size.
const ROUNDS: u32 = 4;
/// Gaussians in the colours of a side (`cut.wgsl`), and the times each cell
/// is given anew to the likeliest.
const PARTS: u32 = 4;
const SETTLE: u32 = 2;
/// Bytes of both sides' Gaussians.
const COLORS: u64 = 2 * PARTS as u64 * 96;

/// How far the outline by the colours of the whole picture may be off, in cells of the
/// finest grid, and how often it is put right.
const BAND: f64 = 10.;
const JUDGED: u32 = 2;
/// Cells along a block whose colours are summed in one go (`cut.wgsl`).
const BLOCK: u32 = 16;

const TILE: [u32; 3] = [8, 8, 1];
/// Every pass: entry point, slots besides the uniform (even: read, odd:
/// written), workgroup.
const PASSES: [(&str, &[u32], [u32; 3]); 39] = [
    ("load", &[1, 3, 27], TILE),
    ("pair", &[20, 30, 32], TILE),
    ("halve_picture", &[2, 3], TILE),
    ("classify", &[4, 7], TILE),
    ("begin", &[6, 15], TILE),
    ("measure", &[2, 9], TILE),
    ("vote", &[2, 5, 6, 14], TILE),
    ("smooth_votes", &[10, 11], [64, 1, 1]),
    ("weigh", &[2, 6, 8, 10, 13], TILE),
    ("tally", &[2, 6, 14, 34, 35], TILE),
    ("fit", &[33, 36], TILE),
    ("divide", &[33], [2, 1, 1]),
    ("favor", &[2, 6, 8, 13, 34], TILE),
    ("judge", &[2, 6, 8, 10, 13, 14, 34], TILE),
    ("coarsen", &[12, 13, 14, 15], TILE),
    ("refine", &[14, 15], TILE),
    ("rouse", &[12, 14, 17, 24], TILE),
    ("iterate", &[12, 14, 15, 28], TILE),
    ("link", &[5, 14, 25], TILE),
    ("join", &[25], TILE),
    ("claim", &[5, 6, 22, 25], TILE),
    ("prune", &[5, 15, 25], TILE),
    ("hold", &[3, 14], TILE),
    ("differ", &[6, 14, 15, 26], TILE),
    ("mend", &[5, 15, 25, 26], TILE),
    ("part", &[6, 14, 17], TILE),
    ("alone", &[17, 28], TILE),
    ("row_distance", &[6, 14, 17, 28], TILE),
    ("column_distance", &[6, 16, 19, 22, 28], [64, 1, 1]),
    ("vary", &[17, 18], TILE),
    ("enlarge", &[1, 2, 4, 18, 20, 28], TILE),
    ("fringe", &[18, 20], TILE),
    ("recall", &[15, 18], TILE),
    ("separate", &[1, 15, 18, 29], TILE),
    ("gather", &[14, 15, 24, 29], TILE),
    ("spread", &[14, 15, 24, 29], TILE),
    ("predict", &[2, 14, 18, 23, 24, 26], TILE),
    ("soften", &[17, 22], TILE),
    ("prefer", &[2, 6, 8, 10, 13, 15, 16, 22, 34], TILE),
];

/// What a stroke says about the pixels under it (`cut.wgsl`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mark {
    Foreground = 1,
    Background = 2,
    /// The selection brush: exact, no example of the subject's colours.
    Painted = 3,
    Erased = 4,
    /// The refine-edge brush and its eraser.
    Refined = 5,
    Smoothed = 6,
}

/// A piece of a stroke in render pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Seed {
    pub ends: [f32; 4],
    pub radius: f32,
    pub mark: Mark,
    /// Quick Selection: stays close to the stroke.
    pub quick: bool,
}

/// How one frame's matte comes from the one before.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Follow {
    /// How far the outline may be from where it is expected, layer pixels.
    pub search: f64,
    /// How strongly the expected outline holds.
    pub pull: f64,
}

/// Joins the pieces that go on in a straight line: a stroke is stored with a
/// point every quarter radius, most of them on one line.
pub(super) fn merge(seeds: &mut Vec<Seed>) {
    let mut out: Vec<Seed> = Vec::with_capacity(seeds.len());
    // The points the last piece passes.
    let mut passed: Vec<[f32; 2]> = Vec::new();
    for s in seeds.drain(..) {
        let [ax, ay, bx, by] = s.ends;
        if let Some(last) = out.last_mut()
            && (last.mark, last.quick) == (s.mark, s.quick)
            && last.radius == s.radius
            && last.ends[2..] == [ax, ay]
        {
            let [x, y, ..] = last.ends;
            let (dx, dy) = (bx - x, by - y);
            let length = dx * dx + dy * dy;
            let close = |p: &[f32; 2]| {
                let (px, py) = (p[0] - x, p[1] - y);
                let along = px * dx + py * dy;
                let off = px * dy - py * dx;
                (0. ..=length).contains(&along) && off * off <= length * 0.0625
            };
            if passed.len() < 64
                && (length == 0. && passed.is_empty()
                    || length > 0. && close(&[ax, ay]) && passed.iter().all(close))
            {
                if [ax, ay] != [x, y] {
                    passed.push([ax, ay]);
                }
                [last.ends[2], last.ends[3]] = [bx, by];
                continue;
            }
        }
        passed.clear();
        out.push(s);
    }
    *seeds = out;
}

/// The cells over a layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Grid {
    pub size: [u32; 2],
    /// Render pixels per cell.
    pub step: u32,
    /// The layer's corner on the render grid.
    pub origin: [i32; 2],
    /// Layer pixels per render pixel.
    pub scale: f64,
}

impl Grid {
    pub fn new(layer: IRect, scale: f64) -> Self {
        let [w, h] = layer.size().map(|n| n.max(1));
        let step = (f64::from(w.max(h)) / CELLS).round().max(1.) as u32;
        Self {
            size: [w.div_ceil(step), h.div_ceil(step)],
            step,
            origin: [layer.x0, layer.y0],
            scale,
        }
    }

    fn cells(&self) -> u64 {
        u64::from(self.size[0]) * u64::from(self.size[1])
    }

    /// Bytes of a frame's matte ([`Cutter::finish`]).
    pub fn kept(&self) -> u64 {
        self.colors_at() + COLORS
    }

    /// Where in it the colours of both sides are ([`Cutter::mix`]).
    fn colors_at(&self) -> u64 {
        4 * self.cells().div_ceil(2)
    }

    /// Cells along the longer side.
    fn longer(&self) -> f64 {
        f64::from(self.size[0].max(self.size[1]))
    }
}

struct Level {
    size: [u32; 2],
    cells: wgpu::Buffer,
    /// The iteration goes back and forth between the two.
    states: [wgpu::Buffer; 2],
    current: usize,
}

/// The images the learning rounds and the last cut look at (levels 1 and 0).
struct Look {
    picture: wgpu::Buffer,
    marks: wgpu::Buffer,
    contrast: wgpu::Buffer,
}

/// Work buffers for one grid.
pub(super) struct Space {
    size: [u32; 2],
    /// The chain and the time of the frame looked at last.
    pub looked: Option<(u64, bae_model::Time)>,
    levels: Vec<Level>,
    looks: Vec<Look>,
    votes: [wgpu::Buffer; 2],
    /// The colours of both sides ([`Cutter::mix`]), and what they come from.
    parts: wgpu::Buffer,
    sums: wgpu::Buffer,
    spans: wgpu::Buffer,
    /// The picture of the frame before, and what its motion says about this.
    before: wgpu::Buffer,
    forecast: wgpu::Buffer,
    /// The brightness of this frame and of the one before.
    lumas: [wgpu::Buffer; 2],
}

fn tiles(size: [u32; 2]) -> ([u32; 2], u32) {
    let tile = (f64::from(size[0].max(size[1])) / 24.).round().max(4.) as u32;
    (size.map(|n| n.div_ceil(tile)), tile)
}

fn buffer(rt: &gpu::Runtime, label: &'static str, size: u64) -> wgpu::Buffer {
    rt.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size.max(16),
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    })
}

impl Space {
    pub fn fits(&self, grid: &Grid) -> bool {
        self.size == grid.size
    }

    fn new(rt: &gpu::Runtime, size: [u32; 2]) -> Self {
        let mut levels = Vec::new();
        let mut at = size;
        loop {
            let n = u64::from(at[0]) * u64::from(at[1]);
            levels.push(Level {
                size: at,
                cells: buffer(rt, "bae.vision.cut.cells", 8 * n),
                states: [(); 2].map(|()| buffer(rt, "bae.vision.cut.state", 8 * n)),
                current: 0,
            });
            if levels.len() > 1 && at[0].min(at[1]) <= 4 {
                break;
            }
            at = at.map(|n| n.div_ceil(2));
        }
        // A small layer has no rounds on half its size.
        let rounds = 1 + usize::from(size[0].min(size[1]) > COARSEST);
        let looks = levels
            .iter()
            .take(rounds)
            .map(|l| {
                let n = u64::from(l.size[0]) * u64::from(l.size[1]);
                Look {
                    picture: buffer(rt, "bae.vision.cut.picture", 4 * n),
                    marks: buffer(rt, "bae.vision.cut.marks", 4 * n),
                    contrast: buffer(rt, "bae.vision.cut.contrast", 16),
                }
            })
            .collect();
        let most = levels
            .iter()
            .take(2)
            .map(|l| {
                let ([x, y], _) = tiles(l.size);
                u64::from(x) * u64::from(y)
            })
            .max()
            .unwrap_or(1);
        let n = u64::from(size[0]) * u64::from(size[1]);
        let votes = [(); 2].map(|()| {
            let size = most * 8 * u64::from(BIN_COUNT);
            // [`Cutter::prune`] has a flag per cell in it.
            buffer(rt, "bae.vision.cut.votes", size.max(4 * n))
        });
        let blocks = levels[rounds - 1]
            .size
            .map(|n| u64::from(n.div_ceil(BLOCK)));
        let parts = buffer(rt, "bae.vision.cut.parts", COLORS);
        let sums = buffer(rt, "bae.vision.cut.sums", blocks[0] * blocks[1] * 320);
        let spans = buffer(rt, "bae.vision.cut.spans", 4 * n);
        let before = buffer(rt, "bae.vision.cut.before", 4 * n);
        let forecast = buffer(rt, "bae.vision.cut.forecast", 8 * n);
        let lumas = [(); 2].map(|()| buffer(rt, "bae.vision.cut.luma", 4 * n));
        Self {
            size,
            looked: None,
            levels,
            looks,
            votes,
            parts,
            sums,
            spans,
            before,
            forecast,
            lumas,
        }
    }
}

pub(super) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    for (entry, ..) in PASSES {
        kernel(rt, format, entry)?;
    }
    Ok(())
}

fn kernel(
    rt: &gpu::Runtime,
    format: wgpu::TextureFormat,
    entry: &'static str,
) -> Result<Arc<Kernel>, RenderError> {
    let (_, slots, workgroup) = PASSES
        .into_iter()
        .find(|p| p.0 == entry)
        .expect("a pass of the table");
    let image = slots.contains(&20);
    let key = KernelKey {
        owner: LABEL.into(),
        entry: entry.into(),
        variant: if image { gpu::format_key(format) } else { 0 },
    };
    rt.kernel(&key, || {
        let format_name = crate::blur::format_name(if image {
            format
        } else {
            wgpu::TextureFormat::Rgba16Float
        })?;
        Ok(KernelSource {
            label: LABEL,
            wgsl: [
                image_grid::CHANNEL_MATH,
                crate::common::STORED,
                crate::wgsl!("../../../shaders/image_grid.wgsl"),
                crate::wgsl!("../../../effects/temporal/flow_sampling.wgsl"),
                crate::wgsl!("cut.wgsl"),
            ]
            .concat()
            .replace("WORKING_FORMAT", format_name),
            entry,
            bindings: std::iter::once((0, Binding::Uniform(BYTES)))
                .chain(slots.iter().map(|&slot| {
                    let kind = match slot {
                        1 => Binding::Texture,
                        20 => Binding::Storage(format),
                        n if n % 2 == 0 => Binding::ReadBuffer,
                        _ => Binding::ReadWriteBuffer,
                    };
                    (slot, kind)
                }))
                .collect(),
            workgroup,
        })
    })
}

/// Encodes the passes for one grid.
pub(super) struct Cutter<'a> {
    pub target: &'a mut dyn EffectTarget,
    pub rt: Arc<gpu::Runtime>,
    pub grid: Grid,
    /// The working space is linear light.
    pub linear: bool,
    pub follow: Follow,
    pub space: Space,
    /// The matte held comes from [`Self::advance`].
    carried: bool,
    around: Around,
}

/// What the strokes say about where the subject is, before its colours are
/// known; render pixels.
#[derive(Clone, Copy, Default)]
struct Around {
    /// How far from a stroke the first guess goes.
    near: f64,
    /// The box it is expected in.
    bounds: [f64; 4],
    /// How far outside it is less likely.
    least: f64,
}

/// The weights of a cut: smoothness, contrast falloff, colour, its limit.
const SELECT: [f32; 4] = [120., 0.5, 2., 3.];
const ADVANCE: [f32; 4] = [10., 0.5, 1., 3.];

impl<'a> Cutter<'a> {
    /// `spare`: a workspace an earlier cutter left.
    pub fn new(
        target: &'a mut dyn EffectTarget,
        grid: Grid,
        linear: bool,
        follow: Follow,
        spare: Option<Space>,
    ) -> Self {
        let rt = gpu::runtime(target.gpu());
        let space = spare
            .filter(|s| s.fits(&grid))
            .unwrap_or_else(|| Space::new(&rt, grid.size));
        Self {
            target,
            rt,
            grid,
            linear,
            follow,
            space,
            carried: false,
            around: Around::default(),
        }
    }

    /// The coarsest grid a cut starts on.
    fn coarsest(&self) -> usize {
        self.space
            .levels
            .iter()
            .position(|l| l.size[0].min(l.size[1]) <= COARSEST)
            .unwrap_or(self.space.levels.len() - 1)
    }

    /// One pass over `size`, `times` times between two groups of bindings.
    fn run<const N: usize>(
        &mut self,
        entry: &'static str,
        u: &UniformWriter,
        resources: [&[Resource<'_>]; N],
        size: [u32; 2],
        times: u32,
    ) -> Result<(), RenderError> {
        let kernel = kernel(&self.rt, self.target.format(), entry)?;
        let groups = resources.map(|r| {
            let all: Vec<_> = std::iter::once(Resource::Uniform)
                .chain(r.iter().copied())
                .collect();
            self.rt.bind_group(&kernel, &all)
        });
        let offset = gpu::push_uniform(&self.rt, u);
        let pass = self.target.compute_pass();
        for i in 0..times as usize {
            gpu::dispatch(pass, &kernel, &groups[i % N], &[offset], size);
        }
        Ok(())
    }

    /// The uniform for a level: sizes, histogram layout and weights.
    fn uniform(&self, level: usize, other: usize) -> UniformWriter {
        let mut u = UniformWriter::with_size(BYTES as usize);
        let size = self.space.levels[level].size;
        let last = self.space.levels.len() - 1;
        let other = self.space.levels[other.min(last)].size;
        let ([x, y], tile) = tiles(size);
        let step = f64::from(self.grid.step << level);
        let share = f64::from(size[0].max(size[1])) / CELLS;
        let near = self.grid.longer() * f64::from(self.grid.step) / 32.;
        for (i, v) in [size[0], size[1], other[0], other[1], x, y, tile]
            .into_iter()
            .enumerate()
        {
            u.u32(32 + 4 * i, v);
        }
        u.f32(60, step as f32)
            .f32(64, self.grid.origin[0] as f32)
            .f32(68, self.grid.origin[1] as f32)
            .f32s(80, if self.carried { &ADVANCE } else { &SELECT })
            .f32s(
                96,
                &[
                    (2. * share * share) as f32,
                    // Strokes guide the learning; the last cut is by the
                    // picture alone.
                    if level == 0 { 2. } else { 5. },
                    near as f32,
                    0.,
                ],
            )
            .u32(112, u32::from(self.linear));
        u
    }

    pub fn seeds(&self, seeds: &[Seed]) -> wgpu::Buffer {
        let mut bytes = Vec::with_capacity(32 * seeds.len().max(1));
        for s in seeds {
            for v in s.ends.into_iter().chain([s.radius]) {
                bytes.extend_from_slice(&v.to_le_bytes());
            }
            bytes.extend_from_slice(&(s.mark as u32).to_le_bytes());
            bytes.extend_from_slice(&[0; 8]);
        }
        bytes.resize(bytes.len().max(32), 0);
        self.rt
            .device
            .buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("bae.vision.cut.seeds"),
                contents: &bytes,
                usage: wgpu::BufferUsages::STORAGE,
            })
    }

    /// Reduces `image` to the cells, and to half their number (`levels`: 2).
    /// The picture looked at before is kept.
    pub fn look(&mut self, image: &GpuImage, levels: usize) -> Result<(), RenderError> {
        std::mem::swap(&mut self.space.looks[0].picture, &mut self.space.before);
        self.space.lumas.swap(0, 1);
        self.space.looked = None;
        self.look_again(image, 0..levels)
    }

    /// The flow from the frame looked at before to the last one, and back:
    /// in full detail where the outline of `matte`, that before, may go.
    pub fn motion(&mut self, matte: &wgpu::Buffer) -> Result<flow::Field, RenderError> {
        let step = self.grid.step;
        // Motion comes in from outside of the layer.
        let margin = 32_u32.div_ceil(step);
        let size = self.grid.size.map(|n| n + 2 * margin);
        let pair = self
            .target
            .allocate(IRect::from_size(size[0], size[1]), 1.)?;
        let mut u = self.uniform(0, 0);
        u.u32(56, margin);
        let [now, before] = self.space.lumas.clone();
        self.run(
            "pair",
            &u,
            [&[
                Resource::View(&pair.view),
                Resource::Buffer(&now),
                Resource::Buffer(&before),
            ]],
            size,
            1,
        )?;
        let near = self.fringe(matte)?;
        let [x, y] = self.grid.origin.map(|v| v - (margin * step) as i32);
        flow::between(
            self.target,
            pair,
            IRect::new(
                x,
                y,
                x + (size[0] * step) as i32,
                y + (size[1] * step) as i32,
            ),
            step as f32,
            flow::Wanted {
                image: &near,
                origin: self.grid.origin,
                texel: Self::FRINGE * step,
            },
        )
    }

    fn look_again(
        &mut self,
        image: &GpuImage,
        levels: std::ops::Range<usize>,
    ) -> Result<(), RenderError> {
        for level in levels.start..levels.end.min(self.space.looks.len()) {
            let mut u = self.uniform(level, level.saturating_sub(1));
            let picture = self.space.looks[level].picture.clone();
            let size = self.space.levels[level].size;
            if level == 0 {
                image_grid::image_coords(&mut u, 0, image, self.grid.scale);
                let luma = self.space.lumas[0].clone();
                self.run(
                    "load",
                    &u,
                    [&[
                        Resource::View(&image.view),
                        Resource::Buffer(&picture),
                        Resource::Buffer(&luma),
                    ]],
                    size,
                    1,
                )?;
            } else {
                let finer = self.space.looks[0].picture.clone();
                self.run(
                    "halve_picture",
                    &u,
                    [&[Resource::Buffer(&finer), Resource::Buffer(&picture)]],
                    size,
                    1,
                )?;
            }
            let contrast = self.space.looks[level].contrast.clone();
            self.target.encoder().clear_buffer(&contrast, 0, None);
            self.run(
                "measure",
                &u,
                [&[Resource::Buffer(&picture), Resource::Buffer(&contrast)]],
                size,
                1,
            )?;
        }
        Ok(())
    }

    fn classify(&mut self, seeds: &wgpu::Buffer, count: u32) -> Result<(), RenderError> {
        for level in 0..self.space.looks.len() {
            let mut u = self.uniform(level, level);
            u.u32(72, count);
            if !self.carried {
                u.f32(104, self.around.near as f32);
            }
            let marks = self.space.looks[level].marks.clone();
            self.run(
                "classify",
                &u,
                [&[Resource::Buffer(seeds), Resource::Buffer(&marks)]],
                self.space.levels[level].size,
                1,
            )?;
        }
        Ok(())
    }

    /// The local colours of the matte in `level`'s state and of what is
    /// around it, then every cell's preference.
    fn weigh(&mut self, level: usize) -> Result<(), RenderError> {
        let picture = self.space.looks[level].picture.clone();
        self.count(level, &picture, false, 0.)?;
        let look = &self.space.looks[level];
        let (marks, contrast) = (look.marks.clone(), look.contrast.clone());
        let cells = self.space.levels[level].cells.clone();
        let votes = self.space.votes[1].clone();
        self.run(
            "weigh",
            &self.uniform(level, level),
            [&[&picture, &marks, &contrast, &votes, &cells].map(Resource::Buffer)],
            self.space.levels[level].size,
            1,
        )
    }

    /// The local colours of `picture` on both sides of `level`'s labels.
    /// `bare`: without the strokes. `band`: without the cells so near the outline.
    fn count(
        &mut self,
        level: usize,
        picture: &wgpu::Buffer,
        bare: bool,
        band: f32,
    ) -> Result<(), RenderError> {
        let mut u = self.uniform(level, level);
        u.u32(116, u32::from(bare)).f32(108, band);
        let size = self.space.levels[level].size;
        let [a, b] = self.space.votes.clone();
        let marks = self.space.looks[level].marks.clone();
        let l = &self.space.levels[level];
        let state = l.states[l.current].clone();
        self.target.encoder().clear_buffer(&a, 0, None);
        self.run(
            "vote",
            &u,
            [&[picture, &a, &marks, &state].map(Resource::Buffer)],
            size,
            1,
        )?;
        let ([x, y], _) = tiles(size);
        for axis in 0..5 {
            u.u32(76, axis);
            let pair = if axis % 2 == 0 { [&a, &b] } else { [&b, &a] };
            self.run(
                "smooth_votes",
                &u,
                [&pair.map(Resource::Buffer)],
                [2 * x * y * BIN_COUNT, 1],
                1,
            )?;
        }
        Ok(())
    }

    /// The best cut for the preferences of `top`, from the coarsest grid up.
    fn solve(&mut self, top: usize, steps: u32) -> Result<(), RenderError> {
        let last = self.coarsest().max(top);
        for level in top + 1..=last {
            let u = self.uniform(level, level - 1);
            let fine = &self.space.levels[level - 1];
            let (cells, state) = (fine.cells.clone(), fine.states[fine.current].clone());
            let l = &mut self.space.levels[level];
            l.current = 0;
            let (size, cells_out, out) = (l.size, l.cells.clone(), l.states[0].clone());
            self.run(
                "coarsen",
                &u,
                [&[&cells, &cells_out, &state, &out].map(Resource::Buffer)],
                size,
                1,
            )?;
        }
        for level in (top..=last).rev() {
            if level < last {
                self.refine(level)?;
            }
            let mut u = self.uniform(level, level);
            let l = &self.space.levels[level];
            let (size, cells) = (l.size, l.cells.clone());
            let a = l.states[l.current].clone();
            let b = l.states[1 - l.current].clone();
            let busy = self.space.spans.clone();
            let ways = [
                [&cells, &a, &b, &busy].map(Resource::Buffer),
                [&cells, &b, &a, &busy].map(Resource::Buffer),
            ];
            // Back in the state it started from. Most of a grid is settled at
            // once: after two steps both states have it.
            let steps = steps.next_multiple_of(2);
            let first = 2;
            self.run("iterate", &u, [&ways[0], &ways[1]], size, first.min(steps))?;
            if steps > first {
                self.run(
                    "rouse",
                    &u,
                    [&[&cells, &a, &busy, &b].map(Resource::Buffer)],
                    size.map(|n| n.div_ceil(8)),
                    1,
                )?;
                u.u32(116, 1);
                self.run("iterate", &u, [&ways[0], &ways[1]], size, steps - first)?;
            }
        }
        Ok(())
    }

    /// `level`'s start from the coarser grid's answer.
    fn refine(&mut self, level: usize) -> Result<(), RenderError> {
        let u = self.uniform(level, level + 1);
        let coarse = &self.space.levels[level + 1];
        let from = coarse.states[coarse.current].clone();
        let l = &self.space.levels[level];
        let (size, to) = (l.size, l.states[l.current].clone());
        self.run("refine", &u, [&[&from, &to].map(Resource::Buffer)], size, 1)
    }

    /// The matte of the image last looked at from strokes on it alone.
    pub fn select(&mut self, strokes: &[Seed], seeds: &wgpu::Buffer) -> Result<(), RenderError> {
        self.carried = false;
        let count = strokes.len() as u32;
        let mut low = [f32::MAX; 2];
        let mut high = [f32::MIN; 2];
        for s in strokes.iter().filter(|s| s.mark == Mark::Foreground) {
            for p in s.ends.as_chunks::<2>().0 {
                low = [low[0].min(p[0]), low[1].min(p[1])];
                high = [high[0].max(p[0]), high[1].max(p[1])];
            }
        }
        let [low, high] = [low, high].map(|p| p.map(f64::from));
        let extent = [0, 1].map(|i| (high[i] - low[i]).max(0.));
        let longer = self.grid.longer() * f64::from(self.grid.step);
        // Strokes all over the subject say where it ends; a dab does not.
        let across = extent[0].hypot(extent[1]) / longer;
        let near = (0.023 - 0.05 * across).max(0.0125) * longer;
        let extent = extent[0].max(extent[1]);
        // Quick Selection stays close to its stroke.
        let (margin, least) = if strokes.iter().any(|s| s.quick) {
            (0.125 * longer, 0.02 * longer)
        } else {
            ((0.3 * extent).max(0.1 * longer), extent.max(0.12 * longer))
        };
        self.around = Around {
            near,
            bounds: [
                low[0] - margin,
                low[1] - margin,
                high[0] + margin,
                high[1] + margin,
            ],
            least,
        };
        self.classify(seeds, count)?;
        self.learn(false)
    }

    /// Learns the colours of what the strokes mark, in rounds. `on_top`: from
    /// the labels there, not from the strokes alone.
    fn learn(&mut self, on_top: bool) -> Result<(), RenderError> {
        let top = self.space.looks.len() - 1;
        let mut u = self.uniform(top, top);
        u.u32(116, u32::from(on_top));
        let marks = self.space.looks[top].marks.clone();
        let l = &self.space.levels[top];
        let (size, state) = (l.size, l.states[l.current].clone());
        self.run(
            "begin",
            &u,
            [&[&marks, &state].map(Resource::Buffer)],
            size,
            1,
        )?;
        for _ in 0..ROUNDS {
            if on_top {
                self.weigh(top)?;
            } else {
                self.mix(top)?;
                self.favor(top)?;
            }
            self.solve(top, STEPS[0])?;
        }
        if !on_top {
            for _ in 0..JUDGED {
                self.judge(top)?;
                self.solve(top, STEPS[0])?;
            }
        }
        if top > 0 {
            self.refine(0)?;
        }
        if on_top {
            self.weigh(0)?;
        } else {
            self.judge(0)?;
        }
        self.solve(0, STEPS[1])?;
        self.prune(on_top)
    }

    /// The colours of the subject and of all else by `level`'s labels: one
    /// Gaussian a side, the widest cut in two until there are [`PARTS`], then
    /// every cell to the likeliest.
    fn mix(&mut self, level: usize) -> Result<(), RenderError> {
        let size = self.space.levels[level].size;
        let look = &self.space.looks[level];
        let (picture, marks) = (look.picture.clone(), look.marks.clone());
        let l = &self.space.levels[level];
        let state = l.states[l.current].clone();
        let (parts, sums) = (self.space.parts.clone(), self.space.sums.clone());
        let mut u = self.uniform(level, level);
        u.f32(100, 2.);
        for known in 1..=PARTS + SETTLE {
            u.u32(76, known);
            self.run(
                "tally",
                &u,
                [&[&picture, &marks, &state, &parts, &sums].map(Resource::Buffer)],
                size.map(|n| n.div_ceil(BLOCK)),
                1,
            )?;
            let fit = [&parts, &sums].map(Resource::Buffer);
            self.run("fit", &u, [&fit], [2 * PARTS, 1], 1)?;
            if known < PARTS {
                self.run("divide", &u, [&[Resource::Buffer(&parts)]], [2, 1], 1)?;
            }
        }
        Ok(())
    }

    /// Every cell's preference by those colours and by where the strokes are.
    fn favor(&mut self, level: usize) -> Result<(), RenderError> {
        let look = &self.space.looks[level];
        let buffers = [
            &look.picture,
            &look.marks,
            &look.contrast,
            &self.space.levels[level].cells,
            &self.space.parts,
        ]
        .map(Clone::clone);
        let size = self.space.levels[level].size;
        let share = f64::from(size[0].max(size[1])) / CELLS;
        let mut u = self.uniform(level, level);
        u.f32s(
            80,
            &[(200. * share) as f32, 1., 10., self.around.least as f32],
        )
        .f32s(96, &self.around.bounds.map(|v| v as f32));
        self.run(
            "favor",
            &u,
            [&buffers.each_ref().map(Resource::Buffer)],
            size,
            1,
        )
    }

    /// Every cell's preference near the outline by the colours on both sides of it
    /// there, as well as by those of the whole picture.
    fn judge(&mut self, level: usize) -> Result<(), RenderError> {
        let size = self.space.levels[level].size;
        let share = f64::from(size[0].max(size[1])) / CELLS;
        let band = (BAND * share) as f32;
        let look = &self.space.looks[level];
        let (picture, marks) = (look.picture.clone(), look.marks.clone());
        let contrast = look.contrast.clone();
        self.count(level, &picture, false, band)?;
        let l = &self.space.levels[level];
        let (cells, state) = (l.cells.clone(), l.states[l.current].clone());
        let (votes, parts) = (self.space.votes[1].clone(), self.space.parts.clone());
        let mut u = self.uniform(level, level);
        u.f32(96, (8. * share * share) as f32).f32(108, band);
        self.run(
            "judge",
            &u,
            [
                &[&picture, &marks, &contrast, &votes, &cells, &state, &parts]
                    .map(Resource::Buffer),
            ],
            size,
            1,
        )
    }

    /// Drops the parts of the matte that no foreground stroke reaches, nor
    /// (`on_top`) the matte there before.
    fn prune(&mut self, on_top: bool) -> Result<(), RenderError> {
        let mut u = self.uniform(0, 0);
        u.u32(116, u32::from(on_top));
        let l = &self.space.levels[0];
        let (size, state) = (l.size, l.states[l.current].clone());
        let marks = self.space.looks[0].marks.clone();
        let (links, used) = (self.space.spans.clone(), self.space.votes[0].clone());
        let forecast = self.space.forecast.clone();
        let passes: [(&'static str, &[&wgpu::Buffer]); 4] = [
            ("link", &[&used, &state, &links]),
            ("join", &[&links]),
            ("claim", &[&used, &marks, &forecast, &links]),
            ("prune", &[&used, &state, &links]),
        ];
        for (entry, buffers) in passes {
            let buffers: Vec<_> = buffers.iter().map(|b| Resource::Buffer(b)).collect();
            self.run(entry, &u, [&buffers], size, 1)?;
        }
        Ok(())
    }

    /// The squares of cells ([`Self::FRINGE`] along a side) whose motion the
    /// matte one frame on depends on.
    fn fringe(&mut self, matte: &wgpu::Buffer) -> Result<GpuImage, RenderError> {
        let size = self.space.levels[0].size.map(|n| n.div_ceil(Self::FRINGE));
        let out = self
            .target
            .allocate(IRect::from_size(size[0], size[1]), 1.)?;
        let mut u = self.uniform(0, 0);
        u.f32(104, self.search().min(15.2));
        self.run(
            "fringe",
            &u,
            [&[Resource::Buffer(matte), Resource::View(&out.view)]],
            size,
            1,
        )?;
        Ok(out)
    }
    const FRINGE: u32 = 8;

    /// How far the outline may be from where it is expected, in cells.
    fn search(&self) -> f32 {
        let per_cell = f64::from(self.grid.step) * self.grid.scale;
        (self.follow.search / per_cell).max(2.) as f32
    }

    /// The matte one frame on. `before` is the matte of the picture looked at
    /// before this one, `field` the flow from that picture to this and back,
    /// `seeds` the strokes on this one.
    pub fn advance(
        &mut self,
        before: &wgpu::Buffer,
        field: &flow::Field,
        seeds: &wgpu::Buffer,
        count: u32,
    ) -> Result<(), RenderError> {
        self.carried = true;
        let at = self.grid.colors_at();
        let parts = self.space.parts.clone();
        let encoder = self.target.encoder();
        encoder.copy_buffer_to_buffer(before, at, &parts, 0, COLORS);
        self.classify(seeds, count)?;
        self.space.levels[0].current = 0;
        let u = self.uniform(0, 0);
        let size = self.space.levels[0].size;
        let states = self.space.levels[0].states.clone();
        self.run(
            "recall",
            &u,
            [&[&states[0], before].map(Resource::Buffer)],
            size,
            1,
        )?;
        let old = self.space.before.clone();
        self.count(0, &old, true, 0.)?;
        // The motion of either side, everywhere.
        let mut u = self.uniform(0, 0);
        u.f32s(
            0,
            &[
                field.region.x0 as f32,
                field.region.y0 as f32,
                1. / field.scale,
            ],
        )
        .u32(16, field.size[0])
        .u32(20, field.size[1]);
        let [subject, behind] = &states;
        self.run(
            "separate",
            &u,
            [&[
                Resource::View(&field.image.view),
                Resource::Buffer(subject),
                Resource::Buffer(before),
                Resource::Buffer(behind),
            ]],
            size,
            1,
        )?;
        let levels = self.space.levels.len();
        for (entry, from, to) in (1..levels)
            .map(|to| ("gather", to - 1, to))
            .chain((1..levels).rev().map(|from| ("spread", from, from - 1)))
        {
            let mut u = self.uniform(to, from);
            // The coarsest grid's motion is final.
            u.u32(116, u32::from(entry == "gather" && to + 1 == levels));
            let [from, to] = [from, to].map(|l| &self.space.levels[l]);
            let size = to.size;
            let [[a, b], [c, d]] = [&from.states, &to.states].map(Clone::clone);
            self.run(
                entry,
                &u,
                [&[&a, &c, &b, &d].map(Resource::Buffer)],
                size,
                1,
            )?;
        }
        let look = &self.space.looks[0];
        let (picture, marks) = (look.picture.clone(), look.marks.clone());
        let contrast = look.contrast.clone();
        let (spans, forecast) = (self.space.spans.clone(), self.space.forecast.clone());
        let votes = self.space.votes[1].clone();
        let cells = self.space.levels[0].cells.clone();
        let u = self.uniform(0, 0);
        self.run(
            "predict",
            &u,
            [&[&picture, subject, before, &forecast, behind, &old].map(Resource::Buffer)],
            size,
            1,
        )?;
        self.run(
            "soften",
            &u,
            [&[&spans, &forecast].map(Resource::Buffer)],
            size,
            1,
        )?;
        let mut u = self.uniform(0, 0);
        u.f32s(100, &[(0.18 * self.follow.pull) as f32, self.search()]);
        self.run(
            "prefer",
            &u,
            [&[
                &picture, &marks, &contrast, &votes, &cells, subject, &spans, &forecast, &parts,
            ]
            .map(Resource::Buffer)],
            size,
            1,
        )?;
        self.solve(0, STEPS[2])?;
        self.prune(true)
    }

    /// Holds the labels of [`Self::advance`] without strokes, for
    /// [`Self::correct`].
    pub fn hold(&mut self) -> Result<(), RenderError> {
        let u = self.uniform(0, 0);
        let l = &self.space.levels[0];
        let (size, state) = (l.size, l.states[l.current].clone());
        // (The brightness of the frame before is done with.)
        let held = self.space.lumas[1].clone();
        let buffers = [&held, &state].map(Resource::Buffer);
        self.run("hold", &u, [&buffers], size, 1)
    }

    /// Learns `image` anew with the strokes of [`Self::advance`] on the
    /// matte it left: a correction on a frame further on. Of what
    /// [`Self::hold`] has only what a stroke touches changes.
    pub fn correct(&mut self, image: &GpuImage) -> Result<(), RenderError> {
        self.look_again(image, 1..2)?;
        if self.space.looks.len() > 1 {
            // Its labels on the grid the rounds are on.
            let u = self.uniform(1, 0);
            let [fine, coarse] = [0, 1].map(|l| &self.space.levels[l]);
            let buffers = [
                &fine.cells,
                &coarse.cells,
                &fine.states[fine.current],
                &coarse.states[coarse.current],
            ]
            .map(Clone::clone);
            let size = coarse.size;
            self.run(
                "coarsen",
                &u,
                [&buffers.each_ref().map(Resource::Buffer)],
                size,
                1,
            )?;
        }
        self.carried = false;
        self.learn(true)?;
        // What the strokes took away must not come back by its colour.
        self.mix(self.space.looks.len() - 1)?;
        self.carried = true;
        let mut u = self.uniform(0, 0);
        u.u32(120, 1);
        let l = &self.space.levels[0];
        let size = l.size;
        let held = self.space.lumas[1].clone();
        let [state, parts] = [l.current, 1 - l.current].map(|i| l.states[i].clone());
        let marks = self.space.looks[0].marks.clone();
        let (links, used) = (self.space.spans.clone(), self.space.votes[0].clone());
        let forecast = self.space.forecast.clone();
        let passes: [(&'static str, &[&wgpu::Buffer]); 5] = [
            ("differ", &[&marks, &state, &parts, &held]),
            ("link", &[&used, &parts, &links]),
            ("join", &[&links]),
            ("claim", &[&used, &marks, &forecast, &links]),
            ("mend", &[&used, &state, &links, &held]),
        ];
        for (entry, buffers) in passes {
            let buffers: Vec<_> = buffers.iter().map(|b| Resource::Buffer(b)).collect();
            self.run(entry, &u, [&buffers], size, 1)?;
        }
        Ok(())
    }

    /// The labels with the strokes on them, as signed distances to the
    /// outline: what a frame keeps ([`Self::enlarge`]).
    pub fn finish(&mut self) -> Result<wgpu::Buffer, RenderError> {
        let mut u = self.uniform(0, 0);
        u.u32(116, u32::from(self.carried));
        let l = &self.space.levels[0];
        let (size, state) = (l.size, l.states[l.current].clone());
        let marks = self.space.looks[0].marks.clone();
        let (spans, forecast) = (self.space.spans.clone(), self.space.forecast.clone());
        let matte = buffer(&self.rt, "bae.vision.cut.matte", self.grid.kept());
        let [parts, whole] = self.space.votes.clone();
        let squares = size.map(|n| n.div_ceil(8));
        self.run(
            "part",
            &u,
            [&[&marks, &state, &whole].map(Resource::Buffer)],
            squares,
            1,
        )?;
        self.run(
            "alone",
            &u,
            [&[&parts, &whole].map(Resource::Buffer)],
            squares,
            1,
        )?;
        self.run(
            "row_distance",
            &u,
            [&[&marks, &state, &spans, &parts].map(Resource::Buffer)],
            size,
            1,
        )?;
        self.run(
            "column_distance",
            &u,
            [&[&marks, &spans, &matte, &forecast, &parts].map(Resource::Buffer)],
            [(self.grid.cells().div_ceil(2)) as u32, 1],
            1,
        )?;
        let (colors, at) = (self.space.parts.clone(), self.grid.colors_at());
        let encoder = self.target.encoder();
        encoder.copy_buffer_to_buffer(&colors, 0, &matte, at, COLORS);
        Ok(matte)
    }

    /// `matte` over `roi` on the render grid, its outline on the edges of
    /// `image` (the picture last looked at), in the channels a frozen matte
    /// has ([`bae_vision::BAKE`]).
    pub fn enlarge(
        &mut self,
        image: &GpuImage,
        matte: &wgpu::Buffer,
        seeds: &wgpu::Buffer,
        count: u32,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let out = self.target.allocate(
            image_grid::pixel_rect(roi, self.grid.scale),
            self.grid.scale,
        )?;
        let mut u = self.uniform(0, 0);
        image_grid::image_coords(&mut u, 0, image, self.grid.scale);
        let per_cell = f64::from(self.grid.step) * self.grid.scale;
        u.u32(72, count)
            .f32s(80, &[80., per_cell as f32])
            .f32(108, 1.)
            .i32s(120, &[roi.x0, roi.y0]);
        let picture = self.space.looks[0].picture.clone();
        let vary = self.space.spans.clone();
        self.run(
            "vary",
            &u,
            [&[&vary, matte].map(Resource::Buffer)],
            self.grid.size.map(|n| n.div_ceil(8)),
            1,
        )?;
        self.run(
            "enlarge",
            &u,
            [&[
                Resource::View(&image.view),
                Resource::Buffer(&picture),
                Resource::Buffer(seeds),
                Resource::Buffer(matte),
                Resource::View(&out.view),
                Resource::Buffer(&vary),
            ]],
            roi.size(),
            1,
        )?;
        Ok(out)
    }
}
