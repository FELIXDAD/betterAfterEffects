//! Refine Soft Matte, Refine Hard Matte and Key Cleaner, as After Effects 26.2.1 draws
//! them. Edge details of the soft matte are a closed-form matting (`refine/matting.wgsl`);
//! Key Cleaner fits a line through the colours of a window; the rest works on the matte
//! (`refine/refine.wgsl`).
use std::sync::Arc;

use bae_gpu::wgpu::{self, TextureFormat::Rgba32Float};
use bae_model::{EffectDef, Time};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError, effect::LayerDependency,
};

use crate::{
    Builtin, EffectTarget, TargetEffect, blur,
    effects::{
        image_grid, layer_input,
        temporal::{self, flow},
    },
    gpu::{self, Binding, Kernel, KernelKey, KernelSource, Resource, UniformWriter},
    params::Params,
    rust_builtin,
    target::in_texel_space,
};

pub(crate) mod definitions;
mod matting;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Cleaner,
    Soft,
    Hard,
}

struct Refine {
    def: EffectDef,
    kind: Kind,
}

pub(crate) fn builtin(kind: Kind) -> Builtin {
    let (builder, id, zh, keyword) = match kind {
        Kind::Cleaner => (
            definitions::cleaner(),
            "key-cleaner",
            "Key Cleaner",
            "抠像清理",
        ),
        Kind::Soft => (
            definitions::soft(),
            "refine-soft-matte",
            "调整柔和遮罩",
            "边缘",
        ),
        Kind::Hard => (
            definitions::hard(),
            "refine-hard-matte",
            "调整实边遮罩",
            "边缘",
        ),
    };
    let (def, names) = builder.build();
    rust_builtin(
        (Arc::new(Refine { def, kind }), names),
        id,
        zh,
        &[id, keyword],
    )
}

pub(crate) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    for (entry, ..) in PASSES {
        kernel(rt, format, entry)?;
    }
    matting::prewarm(rt)?;
    flow::prewarm(rt, format)
}

/// The σ of After Effects' feather, of its reach.
const FEATHER: f64 = 0.368;
/// From this alpha on a pixel's colour is taken for the subject's own.
const OWN: f32 = 0.92;
/// Pixels along a cell of the colours that go under an edge.
const PAINT: u32 = 4;
/// Pixels along a tile of `near`.
const TILE: u32 = 8;

/// What the parameters ask for, distances in render pixels.
struct Settings {
    /// Of the region edge details are looked for in; none: no edge details.
    details: Option<f64>,
    smooth: f64,
    feather: f64,
    /// 0..1, and what `shaped` in refine.wgsl does with them.
    contrast: f64,
    shift: f64,
    shape: Shape,
    chatter: Chatter,
    motion: Option<Motion>,
    paint: Option<Paint>,
    show: Show,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Soft = 1,
    Hard = 2,
    Key = 3,
}

#[derive(Clone, Copy, PartialEq)]
enum Chatter {
    None,
    /// Refine Hard Matte's: the frames before and after count this much each, moved to
    /// where things are now.
    Moved(f64),
    /// They count less the more they differ: at most, and σ.
    Alike(f64, f64),
    /// The middle of so many frames before and after.
    Middle(i32),
}

struct Motion {
    samples: u32,
    /// Of the way from one frame to the next.
    share: f64,
    fine: bool,
}

struct Paint {
    amount: f64,
    everywhere: bool,
    wider: f64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Show {
    Picture = 0,
    Region = 1,
    Map = 2,
}

impl Refine {
    fn settings(&self, p: &EffectParams<'_>) -> Settings {
        let v = Params::new(&self.def, p);
        // Within the control's range, however far an expression takes it.
        let to = |id, most: f64| v.f(id).clamp(0., most);
        let scale = p.scale;
        let motion = || {
            v.b(8).then(|| Motion {
                samples: v.f(9).round().clamp(2., 128.) as u32,
                share: to(10, 720.) / 360.,
                fine: v.b(14),
            })
        };
        let paint = || {
            (v.b(11) && (v.f(22) > 0. || v.b(20))).then(|| Paint {
                amount: to(22, 100.) / 100.,
                everywhere: v.b(12),
                wider: to(2, 80.) * scale,
            })
        };
        let map = || {
            if v.b(11) && v.b(20) {
                Show::Map
            } else {
                Show::Picture
            }
        };
        match self.kind {
            Kind::Cleaner => Settings {
                // (A radius of 0 is one of a pixel.)
                details: Some(to(6, 250.) * scale),
                smooth: 0.,
                feather: 0.,
                contrast: to(16, 100.) / 100.,
                shift: to(1, 100.) / 100.,
                shape: Shape::Key,
                chatter: if v.b(2) {
                    Chatter::Alike(0.8, 0.2)
                } else {
                    Chatter::None
                },
                motion: None,
                paint: None,
                show: Show::Picture,
            },
            Kind::Soft => {
                let details = v.b(24).then(|| to(25, 250.) * scale);
                let amount = to(29, 400.) / 100.;
                Settings {
                    details,
                    smooth: to(27, 50.) * scale,
                    feather: to(36, 1000.) * scale,
                    contrast: to(30, 100.) / 100.,
                    shift: v.f(33).clamp(-100., 100.) / 100.,
                    shape: Shape::Soft,
                    chatter: match v.popup(35) {
                        3 if amount > 0. => {
                            let k = amount.min(1.);
                            Chatter::Alike(0.7 * k.powf(1.7), 0.23)
                        }
                        4 if amount > 0. => Chatter::Middle(amount.ceil().clamp(1., 4.) as i32),
                        _ => Chatter::None,
                    },
                    motion: motion(),
                    paint: paint(),
                    show: if details.is_some() && v.b(26) {
                        Show::Region
                    } else {
                        map()
                    },
                }
            }
            Kind::Hard => Settings {
                details: None,
                smooth: 0.,
                feather: to(24, 1000.) * scale,
                // Without a feather there is nothing for them to work on.
                contrast: if v.f(24) > 0. { to(6, 100.) / 100. } else { 0. },
                shift: v.f(23).clamp(-100., 100.) / 100.,
                shape: Shape::Hard,
                chatter: if v.f(16) > 0. {
                    Chatter::Moved(to(16, 100.) / 100.)
                } else {
                    Chatter::None
                },
                motion: motion(),
                paint: paint(),
                show: map(),
            },
        }
    }
}

impl Settings {
    /// How many frames before and after this one are read.
    fn frames(&self) -> i32 {
        match self.chatter {
            Chatter::None => i32::from(self.motion.is_some()),
            Chatter::Middle(n) => n,
            _ => 1,
        }
    }
    /// Pixels around one that it is made of.
    fn reach(&self) -> f64 {
        let details = self.details.unwrap_or(0.);
        let paint = self.paint.as_ref().map_or(0., |p| p.wider);
        2. * details + self.smooth / 2. + self.feather + paint
    }
}

fn frame(p: &EffectParams<'_>, n: i32) -> Option<LayerDependency> {
    let seconds = f64::from(n) * p.time_step.as_seconds() * p.layer_time_scale;
    temporal::before_effect(p, p.comp_time + Time::from_seconds(seconds))
}

impl Effect for Refine {
    fn def(&self) -> &EffectDef {
        &self.def
    }
    /// Where it looks at the frames before and after.
    fn varies_with_time(&self, p: &EffectParams<'_>) -> bool {
        self.settings(p).frames() > 0
    }
    fn layer_dependencies(&self, p: &EffectParams<'_>) -> Vec<LayerDependency> {
        let n = self.settings(p).frames();
        (-n..=n)
            .filter(|&n| n != 0)
            .filter_map(|n| frame(p, n))
            .collect()
    }
    /// Edge details are found for a whole edge at once.
    fn full_surface(&self) -> bool {
        true
    }
    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        let s = self.settings(p);
        if self.kind == Kind::Soft && s.details.is_some() {
            return roi.union(&image_grid::layer_rect(p));
        }
        roi.inflate(s.reach().ceil() as i32 + 8)
    }
    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(ctx, p, input, roi)
    }
}

impl TargetEffect for Refine {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let settings = self.settings(p);
        in_texel_space(target, p, input, roi, |target, local, _| {
            Refiner::new(target, p, &settings, input, local).run()
        })
    }
}

const LABEL: &str = "bae.effects.refine_matte";
const BYTES: u32 = 192;
/// The working format, or 32-bit floats.
const EXACT: &[&str] = &["moments", "sums", "fit"];
/// Every pass: entry point and slots besides the uniform.
const PASSES: [(&str, &[u32]); 21] = [
    ("tiles", &[1, 2, 8]),
    ("near", &[2, 8]),
    ("rows", &[1, 2, 3, 5, 8]),
    ("columns", &[2, 5, 8]),
    ("halve", &[1, 2, 3, 5, 8]),
    ("halve_region", &[2, 5, 8]),
    ("moments", &[1, 2, 5, 8, 9, 10, 11]),
    ("sums", &[1, 2, 3, 4, 5, 8, 9, 10, 11]),
    ("fit", &[1, 2, 3, 4, 5, 8]),
    ("matte", &[1, 2, 3, 4, 5, 8, 12, 13]),
    ("steady_from", &[1, 2, 8]),
    ("steady", &[1, 2, 4, 8]),
    ("stack", &[1, 2, 3, 8]),
    ("middle", &[2, 3, 4, 8]),
    ("smooth_levels", &[1, 2, 5, 8]),
    ("shape", &[2, 4, 8]),
    ("seeds", &[1, 2, 8]),
    ("nearest_from", &[2, 8]),
    ("nearest", &[2, 8]),
    ("paint", &[2, 3, 8]),
    ("finish", &[1, 2, 3, 4, 5, 8]),
];

fn kernel(
    rt: &gpu::Runtime,
    format: wgpu::TextureFormat,
    entry: &'static str,
) -> Result<Arc<Kernel>, RenderError> {
    let (_, slots) = PASSES
        .into_iter()
        .find(|p| p.0 == entry)
        .expect("a pass of the table");
    let format = if EXACT.contains(&entry) {
        Rgba32Float
    } else {
        format
    };
    let key = KernelKey {
        owner: LABEL.into(),
        entry: entry.into(),
        variant: gpu::format_key(format),
    };
    rt.kernel(&key, || {
        Ok(KernelSource {
            label: LABEL,
            wgsl: [
                image_grid::CHANNEL_MATH,
                crate::common::STORED,
                bae_gpu::wgsl!("../../shaders/image_grid.wgsl"),
                bae_gpu::wgsl!("../../effects/temporal/flow_sampling.wgsl"),
                bae_gpu::wgsl!("refine/refine.wgsl"),
            ]
            .concat()
            .replace("OUT_FORMAT", blur::format_name(format)?),
            entry,
            bindings: std::iter::once((0, Binding::Uniform(BYTES)))
                .chain(slots.iter().map(|&slot| {
                    let kind = match slot {
                        8 => Binding::Storage(format),
                        9..=11 => Binding::Storage(Rgba32Float),
                        12 | 13 => Binding::ReadBuffer,
                        _ => Binding::Texture,
                    };
                    (slot, kind)
                }))
                .collect(),
            workgroup: [8, 8, 1],
        })
    })
}

/// The numbers of a pass (`Refine` in refine.wgsl).
#[derive(Clone, Copy, Default)]
struct Call {
    size: [u32; 2],
    cell: u32,
    reach: i32,
    a: [f64; 3],
    b: [f64; 4],
    how: [u32; 4],
    region: [i32; 4],
    motion: [f64; 3],
}

struct Refiner<'a> {
    target: &'a mut dyn EffectTarget,
    rt: Arc<gpu::Runtime>,
    p: &'a EffectParams<'a>,
    s: &'a Settings,
    /// As it came, and on the render's grid.
    input: &'a GpuImage,
    local: &'a GpuImage,
    size: [u32; 2],
    /// The matte so far; none: the input's.
    matte: Option<GpuImage>,
    /// The motion found from this frame to others.
    motions: Vec<(Time, GpuImage, Call)>,
}

impl<'a> Refiner<'a> {
    fn new(
        target: &'a mut dyn EffectTarget,
        p: &'a EffectParams<'a>,
        s: &'a Settings,
        input: &'a GpuImage,
        local: &'a GpuImage,
    ) -> Self {
        Self {
            rt: gpu::runtime(target.gpu()),
            target,
            p,
            s,
            input,
            local,
            size: local.rect.size(),
            matte: None,
            motions: Vec::new(),
        }
    }

    /// One pass into new images of `count` (all of the first's format).
    fn pass(
        &mut self,
        entry: &'static str,
        call: Call,
        picture: Option<&GpuImage>,
        images: &[(u32, &GpuImage)],
        buffers: &[(u32, &wgpu::Buffer)],
    ) -> Result<Vec<GpuImage>, RenderError> {
        let exact = EXACT.contains(&entry);
        let format = if exact {
            Rgba32Float
        } else {
            self.target.format()
        };
        let kernel = kernel(&self.rt, self.target.format(), entry)?;
        let slots = kernel.bindings.clone();
        let rect = IRect::from_size(call.size[0], call.size[1]);
        let mut made = Vec::new();
        for (slot, _) in slots.iter().filter(|(slot, _)| (8..=11).contains(slot)) {
            debug_assert_eq!(*slot, 8 + made.len() as u32);
            made.push(self.target.allocate_format(rect, 1., format)?);
        }
        let mut u = UniformWriter::with_size(BYTES as usize);
        let grid = image_grid::grid_scale(self.p, self.input);
        image_grid::image_coords(&mut u, 0, self.local, 1.);
        if let Some(other) = picture {
            image_grid::image_coords(&mut u, 32, other, grid);
        }
        u.i32s(64, &image_grid::rect4(self.local.rect))
            .u32(80, call.size[0])
            .u32(84, call.size[1])
            .u32(88, call.cell.max(1))
            .i32s(92, &[call.reach])
            .f32s(96, &call.a.map(|v| v as f32))
            .f32s(112, &call.b.map(|v| v as f32))
            .i32s(160, &call.region)
            .f32s(176, &call.motion.map(|v| v as f32));
        for (i, v) in call.how.into_iter().enumerate() {
            u.u32(144 + 4 * i, v);
        }
        let first = picture.unwrap_or(self.local).view.clone();
        let resources: Vec<Resource<'_>> = slots
            .iter()
            .map(|&(slot, _)| match slot {
                0 => Resource::Uniform,
                1 => Resource::View(&first),
                8..=11 => Resource::View(&made[slot as usize - 8].view),
                12 | 13 => Resource::Buffer(
                    (buffers.iter().find(|b| b.0 == slot))
                        .expect("a buffer of the pass")
                        .1,
                ),
                _ => images
                    .iter()
                    .find(|i| i.0 == slot)
                    .map_or(Resource::Uniform, |i| Resource::View(&i.1.view)),
            })
            .collect();
        let group = self.rt.bind_group(&kernel, &resources);
        let offset = gpu::push_uniform(&self.rt, &u);
        gpu::dispatch(
            self.target.compute_pass(),
            &kernel,
            &group,
            &[offset],
            call.size,
        );
        Ok(made)
    }

    /// [`Self::pass`] of one image over the layer from the matte so far, which is bound as
    /// the pass's second image (`alpha_of`).
    fn over(
        &mut self,
        entry: &'static str,
        call: Call,
        images: &[(u32, &GpuImage)],
    ) -> Result<GpuImage, RenderError> {
        let matte = self.matte.clone();
        let mut all = images.to_vec();
        all.extend(matte.as_ref().map(|m| (2, m)));
        let mut call = call;
        call.size = if call.size == [0; 2] {
            self.size
        } else {
            call.size
        };
        call.how[0] = u32::from(matte.is_some());
        Ok(self.pass(entry, call, None, &all, &[])?.remove(0))
    }

    /// Where the matte is not the same all around, up to `reach` pixels away.
    fn near(&mut self, reach: f64, clean: f64) -> Result<GpuImage, RenderError> {
        let size = self.size.map(|n| n.div_ceil(TILE));
        let mut image = self.over(
            "tiles",
            Call {
                size,
                b: [clean, 0., 0., 0.],
                ..Call::default()
            },
            &[],
        )?;
        for way in [0, 1] {
            let call = Call {
                size,
                reach: (reach / f64::from(TILE)).ceil() as i32,
                how: [0, way, 0, 0],
                ..Call::default()
            };
            image = self
                .pass("near", call, None, &[(2, &image)], &[])?
                .remove(0);
        }
        Ok(image)
    }

    fn run(mut self) -> Result<GpuImage, RenderError> {
        let s = self.s;
        if self.size.contains(&0) {
            return Ok(self.local.clone());
        }
        self.steady()?;
        let mut region = None;
        match (s.shape, s.details) {
            (Shape::Key, Some(r)) => self.line_of_windows(r)?,
            (_, Some(r)) => {
                let found = self.edge_details(r, s.show == Show::Region)?;
                if s.show == Show::Region {
                    region = Some(found);
                }
            }
            _ => {}
        }
        if let Some((state, near, cell)) = region {
            let call = Call {
                cell,
                how: [0, Show::Region as u32, self.p.store() as u32, 0],
                ..Call::default()
            };
            return self.finish(call, &[(4, &state), (5, &near)]);
        }
        // One of two rounds nothing.
        let turns = (s.smooth / 2.).floor() * 2.;
        if turns >= 4. {
            let sigma = 0.165 * turns;
            let near = self.near(18., 0.001)?;
            let call = Call {
                reach: (2.25 * sigma).ceil() as i32,
                a: [1. / (std::f64::consts::SQRT_2 * sigma), 0., 0.],
                ..Call::default()
            };
            let smooth = self.over("smooth_levels", call, &[(5, &near)])?;
            self.matte = Some(smooth);
        }
        if self.matte.is_none() {
            self.take()?;
        }
        if s.feather > 0. {
            self.feather(s.feather)?;
        }
        let mut shape = [s.contrast, s.shift, f64::from(s.shape as u32)];
        if let Some(motion) = &s.motion {
            self.blur_along(motion, shape)?;
            shape = [0.; 3];
        }
        let extend = s.paint.as_ref().is_some_and(|p| p.everywhere);
        let mut call = Call {
            cell: PAINT,
            a: shape,
            b: [0., 0., f64::from(OWN), 0.],
            how: [
                0,
                s.show as u32,
                self.p.store() as u32,
                u32::from(extend) << 1,
            ],
            ..Call::default()
        };
        let Some(paint) = &s.paint else {
            return self.finish(call, &[]);
        };
        let mut wider = None;
        if paint.wider > 0. {
            let matte = self.matte.clone();
            let plain = self.over("shape", Call { a: shape, ..call }, &[])?;
            self.matte = Some(plain);
            self.feather(paint.wider)?;
            wider = std::mem::replace(&mut self.matte, matte);
        }
        let colors = self.paint(&call, wider.as_ref())?;
        call.b[3] = paint.amount;
        call.how[3] |= 1 | u32::from(wider.is_some()) << 2;
        let [w, h] = colors.texel_size();
        call.region = [w as i32, h as i32, 0, 0];
        let mut images = vec![(3, &colors)];
        images.extend(wider.as_ref().map(|w| (5, w)));
        self.finish(call, &images)
    }

    fn finish(&mut self, call: Call, images: &[(u32, &GpuImage)]) -> Result<GpuImage, RenderError> {
        let mut out = self.over("finish", call, images)?;
        out.rect = self.local.rect;
        Ok(out)
    }

    /// The input's matte as an image of its own.
    fn take(&mut self) -> Result<(), RenderError> {
        let nothing = self.rt.scratch("bae.matting.none", 16);
        let call = Call {
            size: self.size,
            ..Call::default()
        };
        let made = self.pass("matte", call, None, &[], &[(12, &nothing), (13, &nothing)])?;
        self.matte = made.into_iter().next();
        Ok(())
    }

    fn feather(&mut self, reach: f64) -> Result<(), RenderError> {
        let rect = IRect::from_size(self.size[0], self.size[1]);
        let matte = self.matte.take().expect("a matte to blur");
        let plan = blur::plan_gaussian(rect, [FEATHER * reach; 2], blur::Edge::Transparent, rect);
        self.matte = Some(plan.encode(self.target, &matte)?);
        Ok(())
    }

    /// The image of the layer `n` frames on.
    fn frame(&self, n: i32) -> Option<(Time, GpuImage)> {
        let dep = frame(self.p, n)?;
        Some((dep.time, self.target.effect_layer(&dep)?.clone()))
    }

    fn motion_to(&mut self, time: Time, other: &GpuImage) -> Result<(GpuImage, Call), RenderError> {
        if let Some((_, field, call)) = self.motions.iter().find(|m| m.0 == time) {
            return Ok((field.clone(), *call));
        }
        // Vector Detail of 20 for a picture 2000 pixels wide.
        let fine = self.s.motion.as_ref().is_some_and(|m| m.fine);
        let wide = f64::from(self.size[0].max(self.size[1])) / 2000.;
        let detail = if fine { 50. } else { 20. } / wide.max(1.);
        let grid = image_grid::grid_scale(self.p, self.input);
        let field = flow::Pair {
            images: [self.input, other],
            times: [self.p.comp_time, time],
            layer: &layer_input::own_layer(self.p).unwrap_or_else(|| self.p.effect.path.clone()),
            roi: self.local.rect,
            grid,
            detail,
            analysis: flow::Analysis::of_matte(),
        }
        .forward(self.target)?;
        let call = Call {
            size: self.size,
            region: image_grid::rect4(field.region),
            motion: [
                f64::from(field.size[0]),
                f64::from(field.size[1]),
                f64::from(field.scale),
            ],
            ..Call::default()
        };
        self.motions.push((time, field.image.clone(), call));
        Ok((field.image, call))
    }

    /// Chatter Reduction.
    fn steady(&mut self) -> Result<(), RenderError> {
        let chatter = self.s.chatter;
        if chatter == Chatter::None {
            return Ok(());
        }
        let n = self.s.frames();
        let frames: Vec<_> = (-n..=n)
            .filter(|&n| n != 0)
            .filter_map(|n| self.frame(n))
            .collect();
        if frames.is_empty() {
            return Ok(());
        }
        let size = self.size;
        if let Chatter::Middle(_) = chatter {
            let count = frames.len() + 1;
            let mut stacks: Vec<GpuImage> = Vec::new();
            for i in 0..count {
                let of = i.checked_sub(1).map(|i| &frames[i].1);
                let call = Call {
                    size,
                    how: [0, u32::from(of.is_some()), i as u32 % 3, 0],
                    ..Call::default()
                };
                let before = (i % 3 != 0).then(|| stacks.pop()).flatten();
                let images: Vec<_> = before.iter().map(|b| (3, b)).collect();
                stacks.extend(self.pass("stack", call, of, &images, &[])?);
            }
            let call = Call {
                size,
                how: [0, count as u32, 0, 0],
                ..Call::default()
            };
            let images: Vec<_> = (2..).zip(&stacks).collect();
            self.matte = self
                .pass("middle", call, None, &images, &[])?
                .into_iter()
                .next();
            return Ok(());
        }
        let mut so_far = self.over("steady_from", Call::default(), &[])?;
        let last = frames.len() - 1;
        for (i, (_, other)) in frames.iter().enumerate() {
            let (field, mut call) = if let Chatter::Moved(weight) = chatter {
                // One frame alone cannot turn a pixel at half the weight of this one: for
                // the frame before, the way to the frame after will do, backwards.
                let (to, back) = match frames.last() {
                    Some(after) if i == 0 && last == 1 && weight <= 0.5 => (after, -1.),
                    _ => (&frames[i], 1.),
                };
                let (field, mut call) = self.motion_to(to.0, &to.1)?;
                call.b[1] = back;
                (Some(field), call)
            } else {
                (
                    None,
                    Call {
                        size,
                        ..Call::default()
                    },
                )
            };
            (call.a, call.how[1]) = match chatter {
                Chatter::Alike(most, sigma) => ([most, 0.5 / (sigma * sigma), 0.], 1),
                Chatter::Moved(weight) => ([weight, 0., 0.], 0),
                _ => unreachable!("handled above"),
            };
            call.how[2] = u32::from(i == 0) | u32::from(i == last) << 1;
            let mut images = vec![(2, &so_far)];
            images.extend(field.as_ref().map(|f| (4, f)));
            so_far = self
                .pass("steady", call, Some(other), &images, &[])?
                .remove(0);
        }
        self.matte = Some(so_far);
        Ok(())
    }

    /// The matte blurred along the motion, after contrast and shift.
    fn blur_along(&mut self, motion: &Motion, shape: [f64; 3]) -> Result<(), RenderError> {
        let Some((time, other)) = self.frame(1).or_else(|| self.frame(-1)) else {
            let call = Call {
                a: shape,
                ..Call::default()
            };
            self.matte = Some(self.over("shape", call, &[])?);
            return Ok(());
        };
        let (field, mut call) = self.motion_to(time, &other)?;
        call.a = shape;
        call.b[1] = motion.share;
        call.how[1] = motion.samples;
        self.matte = Some(self.over("shape", call, &[(4, &field)])?);
        Ok(())
    }

    /// The colours that go under the edge: those of the nearest pixels that are surely the
    /// subject's.
    fn paint(&mut self, like: &Call, wider: Option<&GpuImage>) -> Result<GpuImage, RenderError> {
        let size = self.size.map(|n| n.div_ceil(PAINT));
        let mut call = Call { size, ..*like };
        let matte = self.matte.clone();
        if let Some(wider) = wider {
            self.matte = Some(wider.clone());
            call.a = [0.; 3];
        }
        let seeds = self.over("seeds", call, &[])?;
        self.matte = matte;
        let mut nearest = self
            .pass("nearest_from", call, None, &[(2, &seeds)], &[])?
            .remove(0);
        // (What comes in may be soft too: some hundred pixels at least.)
        let reach = self.s.reach().max(120.) + 8.;
        let mut step = ((reach / f64::from(PAINT)) as u32)
            .next_power_of_two()
            .min(256)
            / 2;
        while step > 0 {
            let call = Call {
                size,
                reach: step as i32,
                ..Call::default()
            };
            nearest = self
                .pass("nearest", call, None, &[(2, &nearest)], &[])?
                .remove(0);
            step /= 2;
        }
        let call = Call {
            size,
            ..Call::default()
        };
        Ok(self
            .pass("paint", call, None, &[(2, &nearest), (3, &seeds)], &[])?
            .remove(0))
    }

    /// Key Cleaner.
    fn line_of_windows(&mut self, radius: f64) -> Result<(), RenderError> {
        // A window is this many cells to either side, or half as many at least.
        const MOST: f64 = 8.;
        const CLEAN: f64 = 0.05;
        let radius = radius.floor().max(1.);
        let cell = (radius / MOST).max(1.).log2().ceil().exp2();
        // (A window that is not even reaches as far again.)
        let near = self.near(2. * (radius + cell), CLEAN)?;
        let mut call = Call {
            size: self.size.map(|n| n.div_ceil(cell as u32)),
            cell: cell as u32,
            reach: (radius / cell).round() as i32,
            b: [CLEAN, 0., 0., 0.],
            how: [u32::from(self.matte.is_some()), 0, 0, 0],
            ..Call::default()
        };
        let matte = self.matte.clone();
        let mut images = vec![(5, &near)];
        images.extend(matte.as_ref().map(|m| (2, m)));
        let moments = self.pass("moments", call, None, &images, &[])?;
        let bound = |m: &[GpuImage]| m[1..].to_vec();
        let mut fitted = moments;
        for entry in ["sums", "fit"] {
            let rest = bound(&fitted);
            let mut images = vec![(5, &near)];
            images.extend((2..).zip(&rest));
            let first = fitted[0].clone();
            fitted = self.pass_from(entry, call, &first, &images)?;
        }
        let nothing = self.rt.scratch("bae.matting.none", 16);
        call.size = self.size;
        call.how[1] = 3;
        let mut images = vec![(3, &fitted[0]), (5, &near)];
        images.extend(matte.as_ref().map(|m| (2, m)));
        let made = self.pass(
            "matte",
            call,
            None,
            &images,
            &[(12, &nothing), (13, &nothing)],
        )?;
        self.matte = made.into_iter().next();
        Ok(())
    }

    /// [`Self::pass`] whose first image is not a picture of the layer.
    fn pass_from(
        &mut self,
        entry: &'static str,
        call: Call,
        first: &GpuImage,
        images: &[(u32, &GpuImage)],
    ) -> Result<Vec<GpuImage>, RenderError> {
        self.pass(entry, call, Some(first), images, &[])
    }

    /// Calculate Edge Details within `radius` of the edge; gives the region (and how many
    /// pixels a texel of it is wide), and nothing else if `only_region`.
    fn edge_details(
        &mut self,
        radius: f64,
        only_region: bool,
    ) -> Result<(GpuImage, GpuImage, u32), RenderError> {
        // Far around the edge a smaller picture has all there is to see.
        let halvings = match radius {
            r if r <= 12. => 0,
            r if r <= 64. => 1,
            _ => 2,
        };
        let cell = 1 << halvings;
        // (As far as rows and columns look from where they are looked at.)
        let near = self.near(2. * radius + 16., 0.001)?;
        let mut pictures = Vec::new();
        let mut size = self.size;
        // One more than the equations are solved on last: where they start.
        for i in 0..=halvings {
            let from = size;
            size = size.map(|n| n.div_ceil(2));
            let call = Call {
                size,
                cell: 2 << i,
                how: [0, i, 0, 0],
                region: [from[0] as i32, from[1] as i32, 0, 0],
                ..Call::default()
            };
            let last = pictures.last().cloned();
            let mut images = vec![(5, &near)];
            images.extend(last.iter().map(|l| (3, l)));
            let half = self.over("halve", call, &images)?;
            pictures.push(half);
        }
        let reach = radius / f64::from(cell);
        let sizes = |n: u32| self.size.map(|v| v.div_ceil(1 << n));
        let (fine, coarse) = (sizes(halvings), sizes(halvings + 1));
        let call = Call {
            size: fine,
            cell,
            reach: (reach + 0.5).ceil() as i32,
            a: [if reach > 0. { reach + 0.5 } else { 0. }, 0., 0.],
            ..Call::default()
        };
        let mut images = vec![(5, &near)];
        if halvings > 0 {
            images.push((3, &pictures[halvings as usize - 1]));
        }
        let rows = self.over("rows", call, &images)?;
        let region = self
            .pass("columns", call, None, &[(2, &rows), (5, &near)], &[])?
            .remove(0);
        if only_region {
            return Ok((region, near, cell));
        }
        let call = Call {
            size: coarse,
            cell: 2 * cell,
            region: [fine[0] as i32, fine[1] as i32, 0, 0],
            ..Call::default()
        };
        let small = self
            .pass("halve_region", call, None, &[(2, &region), (5, &near)], &[])?
            .remove(0);
        let picture = match halvings {
            0 => matting::Picture::Layer(self.local),
            n => matting::Picture::Small(&pictures[n as usize - 1]),
        };
        let solved = matting::solve(
            self.target,
            &self.rt,
            [
                matting::Grid {
                    size: coarse,
                    picture: matting::Picture::Small(&pictures[halvings as usize]),
                    region: &small,
                    cell: 2 * cell,
                },
                matting::Grid {
                    size: fine,
                    picture,
                    region: &region,
                    cell,
                },
            ],
            &near,
            reach,
            halvings > 0,
        )?;
        let matte = self.matte.clone();
        let call = Call {
            size: self.size,
            cell,
            how: [
                u32::from(matte.is_some()),
                if halvings == 0 { 1 } else { 2 },
                0,
                0,
            ],
            ..Call::default()
        };
        let mut images = vec![(4, &region), (5, &near)];
        images.extend(solved.lines.as_ref().map(|l| (3, l)));
        images.extend(matte.as_ref().map(|m| (2, m)));
        let made = self.pass(
            "matte",
            call,
            None,
            &images,
            &[(12, &solved.slots), (13, &solved.vectors)],
        )?;
        self.matte = made.into_iter().next();
        Ok((region, near, cell))
    }
}
