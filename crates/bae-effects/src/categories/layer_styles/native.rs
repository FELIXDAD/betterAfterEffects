use super::edge::Kind;
use super::outline::{Bevel, Outline, Tents, offsets, soft_coords};
use crate::blur;
use crate::{
    Builtin, EffectTarget, TargetEffect,
    catalog::DefBuilder,
    effects::{image_grid, sampled::Shader},
    gpu::{self, Kernel, Resource, UniformWriter},
    params::Params,
    rust_builtin,
};
use bae_gpu::{
    GpuContext,
    wgpu::{self, util::DeviceExt},
};
use bae_model::{
    EffectDef, Value,
    layer_styles::{
        Control, GROUPS, Group, PATTERN_TILE, Pattern, RENDER_ID, SOURCE_BLEND_RANGES,
        STROKE_GRADIENT,
    },
};
use bae_render::graph::layer_styles as graph;
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, ImageAlpha, RenderError};
use parking_lot::Mutex;
use std::collections::VecDeque;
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
        bae_gpu::wgsl!("ink.wgsl"),
        bae_gpu::wgsl!("outline.wgsl"),
        bae_gpu::wgsl!("native.wgsl"),
    ],
};

/// `stack.wgsl`: the images it reads, its uniform block, and how far from a
/// pixel it finds the outline itself (texels).
const STACK_IMAGES: usize = 18;
const STACK_SOFT: usize = 6;
const STACK_RAMPS: usize = 4;
const STACK_OPS: usize = 12;
const OPS_AT: usize = 544;
const OP_BYTES: usize = 112;
const OFFSETS_AT: usize = OPS_AT + STACK_OPS * OP_BYTES;
const STACK_BYTES: usize = OFFSETS_AT + 2 * 32;
const REACH: i32 = 8;

/// An entry point of `stack.wgsl`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    /// All styles; a step looks for the layer's outline in the pass itself.
    Main,
    /// All styles, none of which does.
    Plain,
    /// [`Steps::light`].
    Light,
    /// `Main` and `Plain` for [`Steps::few`].
    MainFew,
    PlainFew,
    /// [`Steps::light`] with a stroke.
    LightStroke,
}

impl Entry {
    pub const ALL: [Self; 6] = [
        Self::Main,
        Self::Plain,
        Self::Light,
        Self::MainFew,
        Self::PlainFew,
        Self::LightStroke,
    ];
}

pub(super) fn stack_kernel(
    rt: &gpu::Runtime,
    format: wgpu::TextureFormat,
    entry: Entry,
) -> Result<Arc<Kernel>, RenderError> {
    image_grid::kernel_of(
        rt,
        format,
        "bae.effects/layer-styles",
        &[
            bae_gpu::wgsl!("../../shaders/generated_blend.wgsl"),
            bae_gpu::wgsl!("blend.wgsl"),
            bae_gpu::wgsl!("ink.wgsl"),
            bae_gpu::wgsl!("outline.wgsl"),
            bae_gpu::wgsl!("stack.wgsl"),
        ],
        match entry {
            Entry::Main => "main",
            Entry::Plain => "plain",
            Entry::Light => "light",
            Entry::MainFew => "main_few",
            Entry::PlainFew => "plain_few",
            Entry::LightStroke => "light_stroke",
        },
        STACK_BYTES as u32,
        STACK_IMAGES as u32,
        [16, 16, 1],
    )
}

pub(super) fn builtin() -> Builtin {
    let (def, names) = DefBuilder::new(RENDER_ID, "Layer Styles", "Layer Styles").build();
    rust_builtin(
        (Arc::new(Stack(def, Mutex::default())), names),
        "layer-styles",
        "图层样式",
        &["Layer Styles", "图层样式"],
    )
}

/// Its definition, and the tiles drawn last.
struct Stack(EffectDef, Mutex<VecDeque<Arc<Tile>>>);

/// The tile of a Pattern Overlay, halved `halvings` times.
struct Tile {
    device: wgpu::Device,
    pattern: Vec<u8>,
    halvings: u32,
    size: [u32; 2],
    view: wgpu::TextureView,
}

impl Stack {
    /// Adds Pattern Overlay to `steps`. Without its picture (an AE project's
    /// Photoshop file is not here) there is nothing to draw.
    fn pattern(&self, target: &dyn EffectTarget, steps: &mut Steps, s: Style<'_>) {
        let Some(value) = s.p.value(PATTERN_TILE) else {
            return;
        };
        let (Value::Bytes(bytes), Some(pattern)) = (value, Pattern::from_value(value)) else {
            return;
        };
        let scale = (s.n("scale") * 0.01).max(0.01) * s.p.p.scale;
        // AE goes on between the texels of a tile halved as often as it still is
        // not smaller than what is drawn.
        let halvings = (1. / scale).log2().max(0.).floor() as u32;
        let gpu = target.gpu().clone();
        let mut seen = self.1.lock();
        let same = |t: &Arc<Tile>| {
            t.halvings == halvings && t.device == *gpu.device() && t.pattern == *bytes
        };
        let tile = match seen.iter().position(same) {
            Some(i) => seen.remove(i).expect("just found"),
            None => Arc::new(Tile::new(&gpu, bytes.clone(), &pattern, halvings)),
        };
        seen.push_front(tile.clone());
        // As many as are not much larger together than one may be.
        let mut bytes = 0;
        let few = |t: &Arc<Tile>| {
            bytes += t.pattern.len() + 11 * t.size[0] as usize * t.size[1] as usize;
            bytes <= 96 << 20
        };
        let fits = seen.iter().map(few).take_while(|fits| *fits).count();
        seen.truncate(fits.clamp(1, 8));
        drop(seen);
        let [phase_x, phase_y] = match s.val("phase") {
            Some(Value::Vec2(v)) => v.map(|v| v * s.p.p.scale),
            _ => [0.; 2],
        };
        let origin = match s.p.p.layer_bounds.is_empty() || s.n("align") == 0. {
            true => [0.; 2],
            false => {
                let rect = image_grid::layer_rect(s.p.p);
                [rect.x0, rect.y0].map(f64::from)
            }
        };
        let turn = f64::from(pattern.angle).to_radians();
        let mut op = Op {
            kind: PATTERN,
            mode: blend(s.n("mode2")),
            ramp: NO_RAMP,
            ..Op::default()
        };
        let texel = f64::from(tile.size[0]) / f64::from(pattern.size[0]) / scale;
        op.values[2] = [
            (origin[0] + phase_x) as f32,
            (origin[1] + phase_y) as f32,
            texel as f32,
            0.,
        ];
        let [w, h] = tile.size.map(|v| v as f32);
        op.values[3] = [turn.cos() as f32, turn.sin() as f32, w, h];
        op.values[4][0] = (s.n("opacity") * 0.01) as f32;
        steps.ops.push(op);
        steps.tile = Some(tile);
    }
}

impl Tile {
    fn new(gpu: &GpuContext, bytes: Vec<u8>, pattern: &Pattern<'_>, halvings: u32) -> Self {
        let mut size = pattern.size;
        // Premultiplied, so that what is transparent has no colour.
        let mut pixels: Vec<[f32; 4]> = (pattern.pixels.as_chunks::<4>().0.iter())
            .map(|c| {
                let [r, g, b, a] = c.map(|v| f32::from(v) / 255.);
                [r * a, g * a, b * a, a]
            })
            .collect();
        for _ in 0..halvings {
            if size == [1, 1] {
                break;
            }
            let half = size.map(|v| v.div_ceil(2));
            let at = |x: u32, y: u32| pixels[(y % size[1] * size[0] + x % size[0]) as usize];
            let mut smaller = Vec::with_capacity((half[0] * half[1]) as usize);
            for y in 0..half[1] {
                for x in 0..half[0] {
                    let four =
                        [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| at(2 * x + i, 2 * y + j));
                    smaller.push(std::array::from_fn(|k| {
                        four.iter().map(|c| c[k]).sum::<f32>() / 4.
                    }));
                }
            }
            (pixels, size) = (smaller, half);
        }
        let texels: Vec<u8> = pixels
            .iter()
            .flat_map(|c| c.map(|v| half::f16::from_f32(v).to_le_bytes()))
            .flatten()
            .collect();
        let texture = gpu.device().create_texture_with_data(
            gpu.queue(),
            &wgpu::TextureDescriptor {
                label: Some("bae.effects/pattern"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &texels,
        );
        Self {
            device: gpu.device().clone(),
            pattern: bytes,
            halvings,
            size,
            view: texture.create_view(&Default::default()),
        }
    }
}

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
const PATTERN: u32 = 12;

/// The steps of a layer's styles and the images they read.
#[derive(Default)]
struct Steps {
    ops: Vec<Op>,
    soft: Vec<GpuImage>,
    ramps: Vec<GpuImage>,
    tents: Tents,
    /// The corners of what is at least half covered, once a gradient asks.
    corners: Option<GpuImage>,
    /// A Pattern Overlay's.
    tile: Option<Arc<Tile>>,
}

/// `LIGHT_SHADOW` and `LIGHT_COLOR` of `stack.wgsl`.
const LIGHT_SHADOW: u32 = 64;
const LIGHT_COLOR: u32 = 128;
/// The shader has a program of its own for this one.
const LIGHT_STROKE: u32 = 256;

impl Steps {
    /// Whether these are a soft drop shadow, the layer, a colour over it and a
    /// stroke, or some of that: which (`light_stack` in `stack.wgsl` draws
    /// them).
    fn light(&self) -> Option<u32> {
        let plain_shadow = |op: &Op| {
            let [.., options, paint] = op.values;
            op.kind == Kind::DropShadow as u32
                && op.ramp == NO_RAMP
                && options[2] == 1.
                && paint[0] == 0.
                // Linear Burn: compilers order its sum differently in the two
                // programs, for the last bit of one value in thousands.
                && op.mode != 102
        };
        let (shadow, rest) = match &self.ops[..] {
            [first, rest @ ..] if plain_shadow(first) => (LIGHT_SHADOW, rest),
            all => (0, all),
        };
        let (stroke, rest) = match rest {
            [rest @ .., last] if last.kind == STROKE && last.ramp == NO_RAMP => {
                (LIGHT_STROKE, rest)
            }
            all => (0, all),
        };
        match rest {
            [fill] if fill.kind == FILL => Some(shadow | stroke),
            [fill, color] if fill.kind == FILL && color.kind == COLOR_OVERLAY => {
                Some(shadow | stroke | LIGHT_COLOR)
            }
            _ => None,
        }
    }

    /// Whether these need only what most styles do, as AE sets them up:
    /// Normal, Multiply and Screen, soft edges, no noise, no gradient, nothing
    /// embossed on the stroke. The programs for that are smaller, so a GPU runs
    /// more of them side by side.
    fn few(&self) -> bool {
        self.ops.iter().all(|op| {
            let [.., options, paint] = op.values;
            let edge = op.kind <= Kind::Bevel as u32;
            matches!(op.mode, NORMAL | MULTIPLY | SCREEN)
                && op.ramp == NO_RAMP
                && op.kind != PATTERN
                && (!edge || (options[2] == 1. && paint[0] == 0.))
                && (op.kind != Kind::Bevel as u32
                    || (options[1] != 5.
                        && matches!(options[0] as u32, NORMAL | MULTIPLY | SCREEN)))
        })
    }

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
    /// Its gradient's stops; none for AE's own.
    fn stops(self) -> &'a [f64] {
        match self.val("gradient") {
            Some(Value::FloatList(v)) => v,
            _ => &[],
        }
    }
    fn angle(self) -> f64 {
        if self.n("useGlobalAngle") != 0. {
            Style::new(self.p, 0).n("ADBE Global Angle2")
        } else {
            self.n("localLightingAngle")
        }
        .to_radians()
    }
    /// In whole pixels of the comp, as in AE (30° at a distance of 5 is 3).
    fn offset(self) -> [f64; 2] {
        let a = self.angle();
        let d = self.n("distance");
        let whole = |v: f64| (v + v.signum() * 1e-6).round();
        [-a.cos() * d, a.sin() * d].map(|v| whole(v) * self.p.p.scale)
    }
    /// The style as AE 26.2.1 draws it (`outline.rs`). AE takes lengths in
    /// whole pixels of the comp.
    fn outline(self, kind: Kind) -> Outline {
        let scale = self.p.p.scale;
        let bevel = kind == Kind::Bevel;
        let mut color = self.color(if bevel { "highlightColor" } else { "color" });
        color[3] *= (self.n(if bevel { "highlightOpacity" } else { "opacity" }) * 0.01) as f32;
        let mut shadow = self.color("shadowColor");
        shadow[3] *= (self.n("shadowOpacity") * 0.01) as f32;
        let glow = matches!(kind, Kind::OuterGlow | Kind::InnerGlow);
        let mut technique = match kind {
            Kind::Bevel => self.n("bevelTechnique") as u32,
            Kind::OuterGlow | Kind::InnerGlow => self.n("glowTechnique") as u32,
            _ => 1,
        };
        let mut size = self.n("blur");
        let (mut grow, mut blur) = (0., 0.);
        let mut shape = Bevel::default();
        if bevel {
            shape.style = self.n("bevelStyle") as u32;
            size = size.round();
            let stroke = Style::new(self.p, 9);
            let position = stroke.n("style");
            // On both sides of the outline: half of it on each.
            if matches!(shape.style, 3 | 4) || shape.style == 5 && position == 3. {
                size = (size / 2.).ceil();
            }
            if technique == 1 {
                blur = if size > 0. { size.max(2.) } else { 0. };
                size = blur.max(1.);
            }
            let angle = self.angle();
            let altitude = if self.n("useGlobalAngle") != 0. {
                Style::new(self.p, 0).n("ADBE Global Altitude2")
            } else {
                self.n("localLightingAltitude")
            }
            .to_radians();
            let down = self.n("bevelDirection") == 2.;
            shape.level = altitude.sin() as f32;
            shape.light = [
                (-angle.cos() * altitude.cos()) as f32,
                (angle.sin() * altitude.cos()) as f32,
            ];
            shape.relief = (size * scale * self.n("strengthRatio") * 0.01) as f32
                * if down { -1. } else { 1. };
            let soften = self.n("softness").round();
            shape.soften = if soften > 0. {
                soften.max(2.) * scale
            } else {
                0.
            };
            shape.stroke = [stroke.length("size") as f32, position as f32];
        } else {
            size = size.floor();
            grow = (size * self.n("chokeMatte").floor() * 0.01 + 0.5).floor();
            // What is left for the blur; all of it grown, the edge is sharp.
            if size == grow {
                technique = 1;
            } else if technique == 1 {
                blur = (size - grow).max(2.);
            }
        }
        let range = (self.n("inputRange") * 2.55).round().max(1.);
        Outline {
            kind,
            color,
            shadow_color: shadow,
            mode: blend(self.n(if bevel { "highlightMode" } else { "mode2" })),
            shadow_mode: blend(self.n("shadowMode")),
            offset: if bevel || glow {
                [0.; 2]
            } else {
                self.offset()
            },
            size: size * scale,
            grow: grow * scale,
            blur: blur * scale,
            gain: if glow { (255. / range) as f32 } else { 1. },
            center: kind == Kind::InnerGlow && self.n("innerGlowSource") == 2.,
            technique,
            noise: (self.n("noise") * 0.01) as f32,
            jitter: (self.n("shadingNoise") * 0.01) as f32,
            knockout: self.n("layerConceals") != 0.,
            bevel: shape,
        }
    }
}

// `blend.wgsl`'s numbers of these modes.
const NORMAL: u32 = 2;
const MULTIPLY: u32 = 5;
const SCREEN: u32 = 6;

/// `blend.wgsl`'s number of a style's Blend Mode, Photoshop's list with its
/// dividers (which AE draws as Normal).
fn blend(mode: f64) -> u32 {
    const IDS: [u32; 33] = [
        2, 31, 2, 14, 5, 101, 102, 33, 2, 15, 6, 103, 104, 34, 2, 7, 8, 9, 105, 106, 27, 107, 2,
        108, 17, 2, 19, 20, 21, 22, 2, 35, 36,
    ];
    IDS[(mode as usize).clamp(1, IDS.len()) - 1]
}

/// The same of a layer's own mode ([`bae_model::schema::BLEND_MODES`]). With
/// styles AE blends the layer as Photoshop does too: its classic modes are the
/// plain ones, and what Photoshop has not (stencils, silhouettes, Alpha Add,
/// Luminescent Premul) is Normal.
fn layer_mode(mode: usize) -> u32 {
    const IDS: [u32; 38] = [
        2, 31, 32, 14, 5, 101, 101, 102, 33, 104, 15, 6, 103, 103, 104, 34, 7, 8, 9, 106, 105, 27,
        107, 108, 108, 17, 35, 36, 19, 20, 21, 22, 2, 2, 2, 2, 2, 2,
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
                let edge = s.outline(kind);
                result = result.union(&if read { edge.read(r) } else { edge.bounds(r) });
            }
        }
        let satin = Style::new(params, 6);
        if satin.on() && read {
            result = result
                .union(&satin_sample(satin, r).inflate(blur::tent_margin(satin_blur(satin)) + 1));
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
        // What a gradient spans depends on all of the layer in the comp.
        let overlay = Style::new(params, 8);
        let spans = |g: GradientFill<'_>| g.align;
        if read
            && (overlay.on() && spans(GradientFill::overlay(overlay))
                || stroke.on() && GradientFill::stroke(params).is_some_and(spans))
        {
            // (The graph asks before it knows the comp's size apart.)
            let comp = comp_rect(params).unwrap_or_else(|| image_grid::layer_rect(p));
            result = result.union(&comp);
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

/// A gradient that fills something: the overlay's, or a stroke's from a
/// Photoshop file.
struct GradientFill<'a> {
    stops: &'a [f64],
    smooth: f64,
    /// In degrees.
    angle: f64,
    kind: f64,
    reverse: f64,
    /// It spans the layer, not the comp.
    align: bool,
    scale: f64,
    /// Percentages of what it spans.
    offset: [f64; 2],
}
impl<'a> GradientFill<'a> {
    fn overlay(s: Style<'a>) -> Self {
        Self {
            stops: s.stops(),
            smooth: s.n("gradientSmoothness"),
            angle: s.n("angle"),
            kind: s.n("type"),
            reverse: s.n("reverse"),
            align: s.n("align") != 0.,
            scale: s.n("scale"),
            offset: match s.val("offset") {
                Some(Value::Vec2(v)) => *v,
                _ => [0.; 2],
            },
        }
    }
    /// [`STROKE_GRADIENT`].
    fn stroke(p: Params<'a>) -> Option<Self> {
        let Some(Value::FloatList(v)) = p.value(STROKE_GRADIENT) else {
            return None;
        };
        let (&[angle, kind, reverse, align, scale, x, y, smooth], stops) =
            v.split_first_chunk::<8>()?;
        Some(Self {
            stops,
            smooth,
            angle,
            kind,
            reverse,
            align: align != 0.,
            scale,
            offset: [x, y],
        })
    }
}

/// Upload authored stops in overlapping pages. GPU threads interpolate the
/// ramp once, shared by every shaded pixel regardless of the stop count.
fn gradient_lut(
    target: &mut dyn EffectTarget,
    p: Params<'_>,
    stops: &[f64],
    smooth: f64,
    source: &GpuImage,
) -> Result<GpuImage, RenderError> {
    let mut stops = stops.as_chunks::<5>().0.to_vec();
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
            p,
            IRect::from_size(1024, 1),
            source,
            [previous.as_ref()],
            [10, page.len() as u32],
            |w, h| {
                // At 100 % AE is half way from straight to smooth.
                w.f32(h + 200 * 16, (smooth * 0.005) as f32);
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

/// The corners of what `source` covers at least half, in the comp (which is
/// all AE looks at): its lowest and its highest texel, one below the other.
fn corners(
    target: &mut dyn EffectTarget,
    p: Params<'_>,
    source: &GpuImage,
) -> Result<GpuImage, RenderError> {
    let grid = image_grid::grid_scale(p.p, source);
    let mut region = image_grid::pixel_rect(source.rect, 1. / grid);
    if let Some(comp) = comp_rect(p) {
        region = region.intersect(&comp);
    }
    let pass = |target: &mut dyn EffectTarget,
                before: Option<&GpuImage>,
                size: [u32; 2],
                stage,
                values: [f32; 4]| {
        SHADER.dispatch_at(
            "corners",
            target,
            p,
            IRect::from_size(size[0], size[1]),
            source,
            [before],
            [stage, 0],
            |w, h| {
                w.f32s(h, &values);
            },
        )
    };
    // Where the 64 parts of each row are covered, then the corners of 8 by 8 of
    // what the image before has.
    let whole = image_grid::rect4(region).map(|v| v as f32);
    let mut size = [64, region.height().max(1)];
    let mut image = pass(target, None, size, 12, whole)?;
    let mut stage = 13;
    while stage == 13 || size != [1, 1] {
        let before = [size[0] as f32, size[1] as f32, 0., whole[1]];
        size = size.map(|v| v.div_ceil(8));
        image = pass(target, Some(&image), [size[0], 2 * size[1]], stage, before)?;
        stage = 14;
    }
    Ok(image)
}

/// The comp's frame at the render's scale, where it is known.
fn comp_rect(p: Params<'_>) -> Option<IRect> {
    let Some(Value::Vec2(size)) = p.value(graph::COMP_SIZE) else {
        return None;
    };
    let [w, h] = size.map(|v| (v * p.p.scale).ceil() as u32);
    Some(IRect::from_size(w, h))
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
        // The distance to the outline the stroke is drawn by.
        let radius = stroke_width;
        let reach = if radius > 0. {
            radius.ceil() as i32 + 1
        } else {
            0
        };
        let field = (reach > REACH)
            .then(|| distance_field(target, params, source, work, reach))
            .transpose()?;

        // What AE's distances are measured to, for the styles that measure.
        let outlines = EDGES
            .map(|(index, kind)| (Style::new(params, index), kind))
            .map(|(s, kind)| s.on().then(|| (s, s.outline(kind))));
        let mut measured = [None, None];
        for half in [false, true] {
            let near = |f: fn(&Outline) -> i32| {
                let all = outlines.iter().flatten().map(|(_, o)| o);
                all.filter(|o| o.measures() == Some(half)).map(f).max()
            };
            if let (Some(margin), Some(reach)) = (near(Outline::margin), near(Outline::reach)) {
                let around = work.inflate(margin);
                let image = offsets(target, params, source, around, reach, half)?;
                measured[usize::from(half)] = Some(image);
            }
        }

        let mode = layer_mode(params.f(graph::MODE) as usize);
        let mut steps = Steps::default();
        for (_, o) in outlines.iter().flatten() {
            if let Some((width, region)) = o.tent(work) {
                steps.tents.need(width, region);
            }
        }
        let satin = Style::new(params, 6);
        if satin.on() {
            steps
                .tents
                .need(satin_blur(satin), satin_sample(satin, work));
        }
        for (s, o) in outlines[..2].iter().flatten() {
            edge(target, &mut steps, *s, o, source, &measured, work)?;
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
        let pattern = Style::new(params, 10);
        if pattern.on() {
            self.pattern(target, &mut steps, pattern);
        }
        for (index, kind) in [(8, GRADIENT_OVERLAY), (7, COLOR_OVERLAY), (6, SATIN)] {
            let s = Style::new(params, index);
            if s.on() {
                coating(target, &mut steps, s, kind, source)?;
            }
        }
        let on_stroke = |o: &Outline| o.kind == Kind::Bevel && o.bevel.style == 5;
        for (s, o) in outlines[2..].iter().flatten() {
            if !on_stroke(o) {
                edge(target, &mut steps, *s, o, source, &measured, work)?;
            }
        }
        if group {
            steps.ops.push(layer(GROUP_END));
        }
        if stroke.on() {
            coating(target, &mut steps, stroke, STROKE, source)?;
            // Stroke Emboss is on the stroke.
            for (s, o) in outlines[2..].iter().flatten() {
                if on_stroke(o) {
                    edge(target, &mut steps, *s, o, source, &measured, work)?;
                }
            }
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
        let outline = reach > 0 && field.is_none();
        let only_opacity = matte.is_none() && !preserve && channels == [1.; 3] && ranges.is_empty();
        let light = steps.light().filter(|_| only_opacity);
        #[cfg(test)]
        let light = tests::light(light);
        let few = only_opacity && steps.few();
        #[cfg(test)]
        let few = tests::few(few);
        let entry = match (light, outline, few) {
            (Some(with), ..) if with & LIGHT_STROKE != 0 => Entry::LightStroke,
            (Some(_), ..) => Entry::Light,
            (None, true, false) => Entry::Main,
            (None, false, false) => Entry::Plain,
            (None, true, true) => Entry::MainFew,
            (None, false, true) => Entry::PlainFew,
        };
        let kernel = stack_kernel(&rt, target.format(), entry)?;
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
            soft_coords(&mut u, 128 + i * 32, image, grid);
            views[4 + i] = &image.view;
        }
        for (i, image) in steps.ramps.iter().enumerate() {
            views[4 + STACK_SOFT + i] = &image.view;
        }
        if let Some(tile) = &steps.tile {
            views[4 + STACK_SOFT + STACK_RAMPS] = &tile.view;
        }
        if let Some(corners) = &steps.corners {
            views[STACK_IMAGES - 1] = &corners.view;
        }
        for (i, image) in measured.iter().enumerate() {
            if let Some(image) = image {
                image_grid::image_coords(&mut u, OFFSETS_AT + i * 32, image, grid);
                views[5 + STACK_SOFT + STACK_RAMPS + i] = &image.view;
            }
        }
        flags |= light.unwrap_or(0)
            + u32::from(mix) * 8
            + u32::from(preserve) * 16
            + u32::from(area != work) * 32;
        let count = (ranges.len() / 8).min(4);
        u.i32s(320, &image_grid::rect4(area))
            .f32s(336, &image_grid::rect4(work).map(|v| v as f32))
            .f32s(352, &channels)
            .u32(368, steps.ops.len() as u32)
            .u32(372, if outline { reach as u32 } else { 0 })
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

/// Adds a shadow, glow or bevel to `steps`.
fn edge(
    target: &mut dyn EffectTarget,
    steps: &mut Steps,
    s: Style<'_>,
    outline: &Outline,
    source: &GpuImage,
    measured: &[Option<GpuImage>; 2],
    roi: IRect,
) -> Result<(), RenderError> {
    let ramp = if s.n("AEColorChoice") == 2. {
        let (stops, smooth) = (s.stops(), s.n("gradientSmoothness"));
        steps.ramp(gradient_lut(target, s.p, stops, smooth, source)?)
    } else {
        NO_RAMP
    };
    let offsets = outline.measures().and_then(|half| {
        let image = &measured[usize::from(half)];
        image.as_ref()
    });
    let soft = outline.soft(target, s.p, source, offsets, &mut steps.tents, roi)?;
    let soft = steps.soft(soft);
    steps.ops.push(Op {
        kind: outline.kind as u32,
        mode: outline.mode,
        soft,
        ramp,
        values: outline.values(),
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
    // Every step half the one before: together they come as far as `reach`.
    let mut step = (reach as u32 / 2 + 1).next_power_of_two();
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

/// Width of satin's blur, and where it reads it for `roi`.
fn satin_blur(s: Style<'_>) -> f64 {
    let size = s.n("blur").floor();
    if size > 0. {
        size.max(2.) * s.p.p.scale
    } else {
        0.
    }
}
fn satin_sample(s: Style<'_>, roi: IRect) -> IRect {
    roi.inflate(s.length("distance").ceil() as i32 + 1)
}

/// Adds an overlay, satin or the stroke to `steps`.
fn coating(
    target: &mut dyn EffectTarget,
    steps: &mut Steps,
    s: Style<'_>,
    kind: u32,
    source: &GpuImage,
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
            fill(
                target,
                steps,
                &mut op,
                &GradientFill::overlay(s),
                source,
                s.p,
            )?;
        }
        SATIN => {
            let alpha = steps.tents.get(target, s.p, source, satin_blur(s))?;
            op.soft = steps.soft(alpha);
            let [x, y] = s.offset().map(|v| v as f32);
            op.values[2] = [x, y, s.n("invert") as f32, 0.];
        }
        STROKE => {
            let (size, position) = (s.length("size") as f32, s.n("style"));
            op.values[2] = [size, position as f32, 0., 0.];
            if let Some(gradient) = GradientFill::stroke(s.p) {
                fill(target, steps, &mut op, &gradient, source, s.p)?;
                // It spans the stroke too; AE takes a pixel around for an inside one.
                op.values[1][3] = match position as u32 {
                    2 => s.p.p.scale as f32,
                    3 => size * 0.5,
                    _ => size,
                };
            }
        }
        _ => {}
    }
    steps.ops.push(op);
    Ok(())
}

/// Gives `op` the colours of `gradient` and where they are (`gradient_at` in
/// `stack.wgsl`).
fn fill(
    target: &mut dyn EffectTarget,
    steps: &mut Steps,
    op: &mut Op,
    gradient: &GradientFill<'_>,
    source: &GpuImage,
    p: Params<'_>,
) -> Result<(), RenderError> {
    if gradient.align && steps.corners.is_none() {
        steps.corners = Some(corners(target, p, source)?);
    }
    let ramp = gradient_lut(target, p, gradient.stops, gradient.smooth, source)?;
    // Where nothing of the layer is half covered, or it spans the comp.
    let rect = match comp_rect(p) {
        Some(comp) if !gradient.align => comp,
        _ if p.p.layer_bounds.is_empty() => {
            image_grid::pixel_rect(source.rect, 1. / image_grid::grid_scale(p.p, source))
        }
        _ => image_grid::layer_rect(p.p),
    };
    let [width, height] = rect.size().map(|v| v as f32);
    let [x, y] = gradient.offset.map(|v| (v * 0.01) as f32);
    let angle = gradient.angle.to_radians();
    op.values[0] = [rect.x0 as f32, rect.y0 as f32, width, height];
    op.values[1] = [x, y, (gradient.scale * 0.01) as f32, 0.];
    op.values[3] = [
        angle.cos() as f32,
        -angle.sin() as f32,
        gradient.reverse as f32,
        gradient.kind as f32,
    ];
    op.values[5][0] = f32::from(u8::from(gradient.align));
    op.ramp = steps.ramp(ramp);
    Ok(())
}
