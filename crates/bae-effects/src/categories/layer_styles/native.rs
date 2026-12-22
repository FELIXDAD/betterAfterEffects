use super::edge::{Kind, Shading};
use crate::{
    Builtin, EffectTarget, TargetEffect,
    blur::{self, Edge},
    catalog::DefBuilder,
    effects::{image_grid, sampled::Shader},
    gpu::{self, Kernel, Resource, UniformWriter},
    params::Params,
    rust_builtin,
};
use bae_gpu::wgpu;
use bae_model::{
    EffectDef, Value,
    layer_styles::{Control, GROUPS, Group, RENDER_ID, SOURCE_BLEND_RANGES},
};
use bae_render::graph::layer_styles as graph;
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, ImageAlpha, RenderError};
use std::sync::Arc;

#[cfg(test)]
#[path = "native_tests.rs"]
mod tests;

/// Gradients and wide distance fields, read by the stack's one pass.
pub(super) static SHADER: Shader = Shader {
    label: "bae.effects/layer-style-inputs",
    source: &[
        bae_gpu::wgsl!("../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("../../shaders/layer_sampling.wgsl"),
        bae_gpu::wgsl!("native.wgsl"),
    ],
};

/// `stack.wgsl`: the images it reads, its uniform block, and how far from a
/// pixel it finds the outline itself (texels).
const STACK_IMAGES: usize = 13;
const STACK_SOFT: usize = 6;
const STACK_RAMPS: usize = 3;
const STACK_OPS: usize = 12;
const OPS_AT: usize = 544;
const OP_BYTES: usize = 112;
const STACK_BYTES: usize = OPS_AT + STACK_OPS * OP_BYTES;
const REACH: i32 = 8;

pub(super) fn stack_kernel(
    rt: &gpu::Runtime,
    format: wgpu::TextureFormat,
) -> Result<Arc<Kernel>, RenderError> {
    image_grid::kernel_of(
        rt,
        format,
        "bae.effects/layer-styles",
        &[
            bae_gpu::wgsl!("../../shaders/generated_blend.wgsl"),
            bae_gpu::wgsl!("blend.wgsl"),
            bae_gpu::wgsl!("edge_ink.wgsl"),
            bae_gpu::wgsl!("stack.wgsl"),
        ],
        "main",
        STACK_BYTES as u32,
        STACK_IMAGES as u32,
        [16, 16, 1],
    )
}

pub(super) fn builtin() -> Builtin {
    let (def, names) = DefBuilder::new(RENDER_ID, "Layer Styles", "Layer Styles").build();
    rust_builtin(
        (Arc::new(Stack(def)), names),
        "layer-styles",
        "图层样式",
        &["Layer Styles", "图层样式"],
    )
}

struct Stack(EffectDef);

/// One step of `stack.wgsl` (its `Op`): what is laid on the pixels so far.
#[derive(Default)]
struct Op {
    kind: u32,
    mode: u32,
    /// Slot of the blurred silhouette it reads.
    soft: u32,
    /// Slot of its gradient, [`NO_RAMP`] without one.
    ramp: u32,
    values: [[f32; 4]; 6],
}

const NO_RAMP: u32 = STACK_RAMPS as u32;
// `Op::kind` past the edges' (`Kind`).
const COLOR_OVERLAY: u32 = 5;
const GRADIENT_OVERLAY: u32 = 6;
const SATIN: u32 = 7;
const STROKE: u32 = 8;
const FILL: u32 = 9;
const GROUP: u32 = 10;
const GROUP_END: u32 = 11;

/// The steps of a layer's styles and the images they read.
#[derive(Default)]
struct Steps {
    ops: Vec<Op>,
    soft: Vec<GpuImage>,
    ramps: Vec<GpuImage>,
}

impl Steps {
    fn soft(&mut self, image: GpuImage) -> u32 {
        self.soft.push(image);
        self.soft.len() as u32 - 1
    }
    fn ramp(&mut self, image: GpuImage) -> u32 {
        self.ramps.push(image);
        self.ramps.len() as u32 - 1
    }
}

#[derive(Clone, Copy)]
struct Style<'a> {
    group: &'static Group,
    p: Params<'a>,
}
impl<'a> Style<'a> {
    fn new(p: Params<'a>, index: usize) -> Self {
        Self {
            group: &GROUPS[index],
            p,
        }
    }
    fn on(self) -> bool {
        self.p.b(self.group.enabled)
    }
    fn field(self, key: &str) -> Option<&'static bae_model::layer_styles::Field> {
        self.group
            .fields
            .iter()
            .find(|f| f.match_name.rsplit('/').next() == Some(key))
    }
    fn val(self, key: &str) -> Option<&'a Value> {
        self.p.value(self.field(key)?.id)
    }
    fn n(self, key: &str) -> f64 {
        let Some(f) = self.field(key) else {
            return 0.;
        };
        if self.p.value(f.id).is_some() {
            return self.p.f(f.id);
        }
        match f.kind {
            Control::Number(v, ..) | Control::Angle(v) => v,
            Control::Menu(i, _) => i as f64,
            Control::Switch(b) => f64::from(b),
            _ => 0.,
        }
    }
    fn color(self, key: &str) -> [f32; 4] {
        match self.val(key) {
            Some(Value::Color(c)) => c.map(|v| v as f32),
            _ => match self.field(key).map(|f| f.kind) {
                Some(Control::Color(c)) => c.map(|v| v as f32),
                _ => [0.; 4],
            },
        }
    }
    fn length(self, key: &str) -> f64 {
        self.n(key) * self.p.p.scale
    }
    fn angle(self) -> f64 {
        if self.n("useGlobalAngle") != 0. {
            Style::new(self.p, 0).n("ADBE Global Angle2")
        } else {
            self.n("localLightingAngle")
        }
        .to_radians()
    }
    fn offset(self) -> [f64; 2] {
        let a = self.angle();
        let d = self.length("distance");
        [-a.cos() * d, a.sin() * d]
    }
    fn shading(self, kind: Kind) -> Shading {
        let bevel = kind == Kind::Bevel;
        let a = self.angle();
        let altitude = if self.n("useGlobalAngle") != 0. {
            Style::new(self.p, 0).n("ADBE Global Altitude2")
        } else {
            self.n("localLightingAltitude")
        };
        let dir = if self.n("bevelDirection") == 2. {
            -1.
        } else {
            1.
        };
        let mut color = self.color(if bevel { "highlightColor" } else { "color" });
        color[3] *= (self.n(if bevel { "highlightOpacity" } else { "opacity" }) * 0.01) as f32;
        let mut shadow = self.color("shadowColor");
        shadow[3] *= (self.n("shadowOpacity") * 0.01) as f32;
        let spread = self.n("chokeMatte") * 0.01;
        let range = self.n("inputRange");
        let blur = self.length("blur");
        Shading {
            kind,
            color,
            shadow_color: shadow,
            offset: self.offset(),
            sigma: (blur * 0.45 + self.length("softness") * 0.5).max(0.),
            gain: if bevel {
                (self.n("strengthRatio") * 0.01 * (1. + blur) * altitude.to_radians().cos()) as f32
            } else {
                ((1. + spread * 4.) * if range > 0. { 50. / range } else { 1. }) as f32
            },
            center: kind == Kind::InnerGlow && self.n("innerGlowSource") == 2.,
            light: [(-a.cos() * dir) as f32, (a.sin() * dir) as f32],
            pillow: self.n("bevelStyle") == 4.,
            mode: blend(self.n(if bevel { "highlightMode" } else { "mode2" })),
            shadow_mode: blend(self.n("shadowMode")),
            bevel_style: self.n("bevelStyle") as u32,
            technique: self.n(if bevel {
                "bevelTechnique"
            } else {
                "glowTechnique"
            }) as u32,
            width: blur as f32,
            noise: (self.n("noise") * 0.01) as f32,
            jitter: (self.n("shadingNoise") * 0.01) as f32,
            knockout: self.n("layerConceals") != 0.,
        }
    }
}

// The shared color blend kernel uses the 4-Color Gradient menu's IDs.
fn blend(mode: f64) -> u32 {
    const IDS: [u32; 33] = [
        2, 31, 32, 14, 5, 12, 42, 23, 33, 4, 6, 11, 43, 24, 34, 7, 8, 9, 25, 26, 27, 28, 16, 44,
        17, 35, 36, 19, 20, 21, 22, 37, 39,
    ];
    IDS[(mode as usize).clamp(1, IDS.len()) - 1]
}

fn layer_mode(mode: usize) -> u32 {
    const IDS: [u32; 38] = [
        2, 31, 32, 14, 5, 12, 42, 23, 33, 4, 15, 6, 11, 43, 24, 34, 7, 8, 9, 25, 26, 27, 28, 16,
        44, 17, 35, 36, 19, 20, 21, 22, 37, 38, 39, 40, 41, 2,
    ];
    IDS.get(mode).copied().unwrap_or(2)
}

const EDGES: [(usize, Kind); 5] = [
    (1, Kind::DropShadow),
    (3, Kind::OuterGlow),
    (4, Kind::InnerGlow),
    (2, Kind::InnerShadow),
    (5, Kind::Bevel),
];
impl Stack {
    fn region(&self, p: &EffectParams<'_>, r: IRect, read: bool) -> IRect {
        if r.is_empty() {
            return r;
        }
        let params = Params::new(&self.0, p);
        let mut result = r;
        for (index, kind) in EDGES {
            let s = Style::new(params, index);
            if s.on() {
                let edge = s.shading(kind);
                result = result.union(&if read { edge.read(r) } else { edge.bounds(r) });
            }
        }
        let satin = Style::new(params, 6);
        if satin.on() && read {
            result = result.union(&r.inflate(
                (satin.length("distance") + 3. * satin.length("blur") * 0.45 + 2.).ceil() as i32,
            ));
        }
        let stroke = Style::new(params, 9);
        if stroke.on() {
            let width = stroke.length("size");
            let extra = if read {
                width + 2.
            } else {
                match stroke.n("style") as i32 {
                    2 => 0.,
                    3 => width * 0.5,
                    _ => width,
                }
            };
            result = result.union(&r.inflate(extra.ceil() as i32));
        }
        result
    }
}

impl Effect for Stack {
    fn def(&self) -> &EffectDef {
        &self.0
    }
    fn input_roi(&self, p: &EffectParams<'_>, r: IRect) -> IRect {
        self.region(p, r, true)
    }
    fn output_bounds(&self, p: &EffectParams<'_>, r: IRect) -> IRect {
        self.region(p, r, false)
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

/// Upload authored stops in overlapping pages. GPU threads interpolate the
/// ramp once, shared by every shaded pixel regardless of the stop count.
fn gradient_lut(
    target: &mut dyn EffectTarget,
    style: Style<'_>,
    source: &GpuImage,
) -> Result<GpuImage, RenderError> {
    let mut stops = match style.val("gradient") {
        Some(Value::FloatList(v)) => v.as_chunks::<5>().0.to_vec(),
        _ => Vec::new(),
    };
    if stops.is_empty() {
        stops.extend([[0., 0., 0., 0., 1.], [1., 1., 1., 1., 1.]]);
    }
    stops.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut previous = None;
    let mut start = 0;
    loop {
        let end = (start + 96).min(stops.len());
        let page = &stops[start..end];
        let image = SHADER.dispatch_at(
            "raw_values",
            target,
            style.p,
            IRect::from_size(1024, 1),
            source,
            [previous.as_ref()],
            [10, page.len() as u32],
            |w, h| {
                w.f32(h + 200 * 16, (style.n("gradientSmoothness") * 0.01) as f32);
                for (i, stop) in page.iter().enumerate() {
                    w.f32s(
                        h + (2 * i) * 16,
                        &[
                            stop[1] as f32,
                            stop[2] as f32,
                            stop[3] as f32,
                            stop[4] as f32,
                        ],
                    );
                    w.f32(h + (2 * i + 1) * 16, stop[0] as f32);
                }
            },
        )?;
        if end == stops.len() {
            return Ok(image);
        }
        previous = Some(image);
        start = end - 1;
    }
}

impl TargetEffect for Stack {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        source: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if roi.is_empty() {
            return Ok(source.clone());
        }
        let params = Params::new(&self.0, p);
        let settings = Style::new(params, 0);
        let fill = (settings.n("ADBE Layer Fill Opacity2") / 100.) as f32;
        let backdrop_input = graph::backdrop_input(p.effect, p.comp_time);
        let backdrop = target.effect_layer(&backdrop_input).cloned();
        let writable = target.writable_effect_layer(&backdrop_input).is_some();
        let matte = target
            .effect_layer(&graph::matte_input(p.effect, p.comp_time))
            .cloned();
        let grid = image_grid::grid_scale(p, source);
        let work = self
            .region(p, image_grid::pixel_rect(source.rect, 1. / grid), false)
            .intersect(&roi);
        if work.is_empty() {
            return Ok(backdrop.unwrap_or_else(|| source.clone()));
        }
        let stroke = Style::new(params, 9);
        let stroke_width = if stroke.on() {
            stroke.length("size")
        } else {
            0.
        };
        // The distance to the outline: how far away any style asks for it.
        let mut radius = stroke_width;
        for (index, kind) in EDGES {
            let s = Style::new(params, index);
            if s.on() {
                let shading = s.shading(kind);
                if shading.technique > 1 && (kind != Kind::Bevel || shading.bevel_style != 5) {
                    radius = radius.max(shading.width.into());
                }
            }
        }
        let reach = if radius > 0. {
            radius.ceil() as i32 + 1
        } else {
            0
        };
        let field = (reach > REACH)
            .then(|| distance_field(target, params, source, work, reach))
            .transpose()?;

        let mode = layer_mode(params.f(graph::MODE) as usize);
        let mut steps = Steps::default();
        for (index, kind) in &EDGES[..2] {
            let s = Style::new(params, *index);
            edge(target, &mut steps, s, *kind, source, work, reach > 0)?;
        }
        // The layer: alone, or with its interior styles as one.
        let group = settings.n("ADBE Blend Interior") != 0.;
        let layer = |kind| Op {
            kind,
            mode,
            ramp: NO_RAMP,
            values: [
                [0.; 4],
                [0.; 4],
                [0.; 4],
                [0.; 4],
                [fill, 0., 0., 0.],
                [0.; 4],
            ],
            ..Op::default()
        };
        steps.ops.push(layer(if group { GROUP } else { FILL }));
        for (index, kind) in [(8, GRADIENT_OVERLAY), (7, COLOR_OVERLAY), (6, SATIN)] {
            let s = Style::new(params, index);
            if s.on() {
                coating(target, &mut steps, s, kind, source, work)?;
            }
        }
        for (index, kind) in &EDGES[2..] {
            let s = Style::new(params, *index);
            edge(target, &mut steps, s, *kind, source, work, reach > 0)?;
        }
        if group {
            steps.ops.push(layer(GROUP_END));
        }
        if stroke.on() {
            coating(target, &mut steps, stroke, STROKE, source, work)?;
        }

        let channels = [
            "ADBE R Channel Blend",
            "ADBE G Channel Blend",
            "ADBE B Channel Blend",
        ]
        .map(|k| settings.n(k) as f32);
        let opacity = params
            .value(graph::OPACITY)
            .and_then(Value::as_f64)
            .unwrap_or(1.) as f32;
        let preserve = params.b(graph::PRESERVE_ALPHA);
        let ranges = match params.value(SOURCE_BLEND_RANGES) {
            Some(Value::FloatList(r)) if settings.n("ADBE Blend Ranges") != 0. => &r[..],
            _ => &[],
        };
        let mix = matte.is_some()
            || opacity != 1.
            || preserve
            || channels != [1.; 3]
            || !ranges.is_empty();
        // Outside `work` the output is the backdrop. A backdrop that is ours to
        // overwrite and covers exactly `roi` gets the `work` written into it
        // instead: the same pixels, without copying the rest of the frame.
        let in_place = backdrop.as_ref().filter(|b| {
            (work != roi || mix)
                && writable
                && b.pixel_scale == grid
                && !b.is_part()
                && b.alpha == ImageAlpha::Premultiplied
                && b.texture.format() == target.format()
                && image_grid::pixel_rect(b.rect, 1. / grid) == roi
        });
        let area = if in_place.is_some() { work } else { roi };

        let rt = gpu::runtime(target.gpu());
        let kernel = stack_kernel(&rt, target.format())?;
        let out = target.allocate(image_grid::pixel_rect(area, grid), grid)?;
        let mut u = UniformWriter::with_size(STACK_BYTES);
        // Images it does not read: any texture will do.
        let mut views = [&source.view; STACK_IMAGES];
        image_grid::image_coords(&mut u, 0, source, grid);
        let mut flags = 0;
        for (i, (image, flag)) in [(&backdrop, 1), (&matte, 2), (&field, 4)]
            .into_iter()
            .enumerate()
        {
            if let Some(image) = image {
                flags |= flag;
                image_grid::image_coords(&mut u, (i + 1) * 32, image, grid);
                views[i + 1] = &image.view;
            }
        }
        for (i, image) in steps.soft.iter().enumerate() {
            image_grid::image_coords(&mut u, 128 + i * 32, image, grid);
            views[4 + i] = &image.view;
        }
        for (i, image) in steps.ramps.iter().enumerate() {
            views[4 + STACK_SOFT + i] = &image.view;
        }
        flags |= u32::from(mix) * 8 + u32::from(preserve) * 16 + u32::from(area != work) * 32;
        let count = (ranges.len() / 8).min(4);
        u.i32s(320, &image_grid::rect4(area))
            .f32s(336, &image_grid::rect4(work).map(|v| v as f32))
            .f32s(352, &channels)
            .u32(368, steps.ops.len() as u32)
            .u32(372, if field.is_some() { 0 } else { reach as u32 })
            .u32(376, flags)
            .u32(380, u32::from(p.float))
            .f32(384, p.time.as_seconds() as f32)
            .f32(388, (1. / p.time_step.as_seconds()) as f32)
            .f32(392, opacity)
            .u32(396, params.f(graph::MATTE) as u32);
        for (i, ends) in ranges.as_chunks::<4>().0.iter().take(count * 2).enumerate() {
            u.f32s(400 + i * 16, &ends.map(|v| v as f32));
        }
        u.u32(528, count as u32);
        for (i, op) in steps.ops.iter().enumerate() {
            let at = OPS_AT + i * OP_BYTES;
            u.u32(at, op.kind)
                .u32(at + 4, op.mode)
                .u32(at + 8, op.soft)
                .u32(at + 12, op.ramp);
            for (k, value) in op.values.iter().enumerate() {
                u.f32s(at + 16 + k * 16, value);
            }
        }
        let offset = gpu::push_uniform(&rt, &u);
        let mut resources = vec![Resource::Uniform];
        resources.extend(views.map(Resource::View));
        resources.push(Resource::View(&out.view));
        let bound = rt.bind_group(&kernel, &resources);
        gpu::dispatch(
            target.compute_pass(),
            &kernel,
            &bound,
            &[offset],
            area.size(),
        );
        Ok(match in_place {
            Some(backdrop) => {
                overwrite(target, backdrop, &out, [work.x0 - roi.x0, work.y0 - roi.y0])
            }
            None => out,
        })
    }
}

/// `backdrop` with `part` (all of its texels) copied in at texel `at`.
fn overwrite(
    target: &mut dyn EffectTarget,
    backdrop: &GpuImage,
    part: &GpuImage,
    at: [i32; 2],
) -> GpuImage {
    #[cfg(test)]
    tests::IN_PLACE.with(|n| n.set(n.get() + 1));
    let [width, height] = part.texel_size();
    target.encoder().copy_texture_to_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &part.texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: part.origin[0],
                y: part.origin[1],
                z: 0,
            },
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyTextureInfo {
            texture: &backdrop.texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: backdrop.origin[0] + at[0] as u32,
                y: backdrop.origin[1] + at[1] as u32,
                z: 0,
            },
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    backdrop.clone()
}

/// Adds a shadow, glow or bevel that is on to `steps`.
fn edge(
    target: &mut dyn EffectTarget,
    steps: &mut Steps,
    s: Style<'_>,
    kind: Kind,
    source: &GpuImage,
    roi: IRect,
    outline: bool,
) -> Result<(), RenderError> {
    if !s.on() {
        return Ok(());
    }
    let mut shading = s.shading(kind);
    if kind == Kind::Bevel && shading.bevel_style == 5 {
        let stroke = Style::new(s.p, 9);
        if !stroke.on() {
            return Ok(());
        }
        shading.width = stroke.length("size") as f32;
        shading.technique = shading.technique.max(2);
    }
    if !outline {
        shading.technique = 1;
    }
    let ramp = if s.n("AEColorChoice") == 2. {
        steps.ramp(gradient_lut(target, s, source)?)
    } else {
        NO_RAMP
    };
    let soft = shading.soft_alpha(target, s.p, source, roi)?;
    let soft = steps.soft(soft);
    steps.ops.push(Op {
        kind: kind as u32,
        mode: shading.mode,
        soft,
        ramp,
        values: shading.values(),
    });
    Ok(())
}

fn distance_field(
    target: &mut dyn EffectTarget,
    params: Params<'_>,
    source: &GpuImage,
    roi: IRect,
    reach: i32,
) -> Result<GpuImage, RenderError> {
    let region = roi.inflate(reach);
    let mut field = SHADER.dispatch_at(
        "raw_values",
        target,
        params,
        region,
        source,
        [],
        [5, 0],
        |_, _| {},
    )?;
    let mut step = (reach as u32).next_power_of_two();
    while step > 0 {
        field = SHADER.dispatch_at(
            "raw_values",
            target,
            params,
            region,
            source,
            [None, Some(&field)],
            [6, step],
            |_, _| {},
        )?;
        step /= 2;
    }
    Ok(field)
}

/// Adds an overlay, satin or the stroke to `steps`.
fn coating(
    target: &mut dyn EffectTarget,
    steps: &mut Steps,
    s: Style<'_>,
    kind: u32,
    source: &GpuImage,
    roi: IRect,
) -> Result<(), RenderError> {
    let mut op = Op {
        kind,
        mode: blend(s.n("mode2")),
        ramp: NO_RAMP,
        ..Op::default()
    };
    op.values[0] = s.color("color");
    op.values[4][0] = (s.n("opacity") * 0.01) as f32;
    match kind {
        GRADIENT_OVERLAY => {
            op.ramp = steps.ramp(gradient_lut(target, s, source)?);
            let rect = match (s.n("align") != 0., s.p.value(graph::COMP_SIZE)) {
                (false, Some(Value::Vec2(size))) => IRect::from_size(
                    (size[0] * s.p.p.scale).ceil() as u32,
                    (size[1] * s.p.p.scale).ceil() as u32,
                ),
                _ if s.p.p.layer_bounds.is_empty() => {
                    image_grid::pixel_rect(source.rect, 1. / image_grid::grid_scale(s.p.p, source))
                }
                _ => image_grid::layer_rect(s.p.p),
            };
            let [width, height] = rect.size().map(|v| v as f32);
            let offset = match s.val("offset") {
                Some(Value::Vec2(v)) => v.map(|x| (x * s.p.p.scale) as f32),
                _ => [0.; 2],
            };
            let zoom = (s.n("scale") * 0.01) as f32;
            let angle = s.n("angle").to_radians();
            op.values[2] = [
                rect.x0 as f32 + width * 0.5 + offset[0],
                rect.y0 as f32 + height * 0.5 + offset[1],
                width * zoom,
                height * zoom,
            ];
            op.values[3] = [
                angle.cos() as f32,
                -angle.sin() as f32,
                s.n("reverse") as f32,
                s.n("type") as f32,
            ];
        }
        SATIN => {
            let sigma = s.length("blur") * 0.45;
            let sample = roi.inflate(s.length("distance").ceil() as i32 + 1);
            let grid = image_grid::grid_scale(s.p.p, source);
            let mut alpha = source.clone();
            alpha.rect = image_grid::pixel_rect(source.rect, 1. / grid);
            alpha.pixel_scale = 1.;
            if blur::radius(sigma) > 0 {
                alpha = blur::plan_gaussian(alpha.rect, [sigma; 2], Edge::Transparent, sample)
                    .encode(target, &alpha)?;
            }
            alpha.rect = image_grid::pixel_rect(alpha.rect, grid);
            alpha.pixel_scale *= grid;
            op.soft = steps.soft(alpha);
            let [x, y] = s.offset().map(|v| v as f32);
            op.values[2] = [x, y, s.n("invert") as f32, 0.];
        }
        STROKE => {
            op.values[2] = [s.length("size") as f32, s.n("style") as f32, 0., 0.];
        }
        _ => {}
    }
    steps.ops.push(op);
    Ok(())
}
