//! The shadow BAE draws for LaForge's Crates Long Shadow where that is installed: the same
//! picture (`docs/effects/laforge.md` has the measurements), without adding up all of the
//! up to 3001 alphas for every pixel.

use std::sync::Arc;

use bae_gpu::wgpu;
use bae_model::{EffectDef, ParamKind, Value};
use bae_render::effect::{LONG_SHADOW_ID, ParameterKeys};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, ImageAlpha, RenderEffect, RenderError,
};

use crate::effects::image_grid;
use crate::gpu::{
    self, Binding, Kernel, KernelKey, KernelSource, Resource, Runtime, UniformWriter,
};
use crate::plugin_controls::{Holds, Known, Told};
use crate::target::{EffectTarget, TargetEffect, in_texel_space};
use Holds::{Menu, Number, Switch};

const WGSL: bae_gpu::Wgsl = crate::wgsl!("shadow.wgsl");
const UNIFORM: u32 = 112;
/// Pixels of a tile each way; those of a group of samples are in no more.
const TILE: u32 = 8;
/// A tile of the result in the shader's `spans`.
const SPAN: u64 = 25 * 4;
/// The most groups that has room for.
const GROUPS: usize = 12 * 32;
/// Preview Mode takes every fifth sample.
const PREVIEW: usize = 5;

/// A control of the plug-in's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Expands,
    Sides,
    All,
    Left,
    Top,
    Right,
    Bottom,
    Length,
    Opacity,
    Direction,
    Color,
    Offset,
    Preview,
    Fades,
    Fade,
}

/// The effect whose numbers these are.
const NUMBERED: &str = "PC_CratesLongShadow";

const fn is(control: Control, id: u32, name: &'static str, holds: Holds) -> Known<Control> {
    Known {
        control,
        id,
        name,
        holds,
    }
}

const CONTROLS: &[Known<Control>] = &[
    is(Control::Expands, 3, "Expand Bounds", Switch),
    is(
        Control::Sides,
        14,
        "Expand Mode",
        Menu(&[&["Simple", "Advanced"]]),
    ),
    is(Control::All, 15, "Expand", Number),
    is(Control::Left, 16, "Expand Left", Number),
    is(Control::Top, 17, "Expand Top", Number),
    is(Control::Right, 18, "Expand Right", Number),
    is(Control::Bottom, 19, "Expand Bottom", Number),
    is(Control::Length, 4, "Length", Number),
    is(Control::Opacity, 5, "Opacity", Number),
    is(Control::Direction, 6, "Direction", Number),
    is(Control::Color, 7, "Color", Holds::Color),
    is(Control::Offset, 8, "Height Offset", Number),
    is(Control::Preview, 9, "Preview Mode", Switch),
    is(Control::Fades, 10, "Shadow Decay", Switch),
    is(Control::Fade, 11, "Shadow Decay", Number),
];

/// It changes nothing itself: the plug-in sets the other controls from it.
const PRESETS: &[(u32, &str)] = &[(2, "Plugin Presets")];

/// Where an installed version has the controls.
#[derive(Debug)]
struct Controls {
    /// Each with its id, and what it is without a value.
    found: Vec<(Control, u32, Option<Value>)>,
    /// Those BAE does not know: they have to stay as they come.
    others: Vec<(u32, Option<Value>)>,
}

impl Controls {
    /// Those of `plugin`; `None`: it is no such shadow, or another version of it.
    fn of(plugin: &EffectDef) -> Option<Self> {
        let told = Told::of(plugin, NUMBERED, CONTROLS);
        let (mut found, mut others) = (Vec::new(), Vec::new());
        for p in &plugin.params {
            // (A menu with more in it is another version's.)
            let whole = |known: &&'static Known<Control>| match (known.holds, &p.kind) {
                (Menu(menus), ParamKind::Popup { options }) => {
                    menus.iter().any(|menu| menu.len() == options.len())
                }
                _ => true,
            };
            let known = told.control(p).filter(whole);
            let empty = matches!(
                p.kind,
                ParamKind::GroupStart
                    | ParamKind::GroupEnd
                    | ParamKind::Button
                    | ParamKind::Display
            );
            match known {
                Some(known) => found.push((known.control, p.id, p.default.clone())),
                None if empty || told.is_one(p, PRESETS) => {}
                None => others.push((p.id, p.default.clone())),
            }
        }
        let has = |control| found.iter().any(|f| f.0 == control);
        let all = CONTROLS.iter().all(|c| has(c.control)) && found.len() == CONTROLS.len();
        all.then_some(Self { found, others })
    }

    fn value<'a>(&'a self, control: Control, params: &'a EffectParams<'_>) -> Option<&'a Value> {
        let (_, id, default) = self.found.iter().find(|f| f.0 == control)?;
        params.value(*id).or(default.as_ref())
    }

    /// Whether BAE draws an effect with `values`, at all times: what it does not know
    /// stays as it comes, and has no keyframes.
    fn draws(&self, values: &[(u32, Value)], keys: &[ParameterKeys]) -> bool {
        let stays = |id: u32| self.others.iter().find(|o| o.0 == id).map(|o| &o.1);
        values
            .iter()
            .all(|(id, value)| stays(*id).is_none_or(|v| v.as_ref() == Some(value)))
            && keys
                .iter()
                .all(|k| stays(k.id).is_none() || k.keys.is_empty() && k.expression.is_none())
    }
}

/// Crates Long Shadow as BAE draws it: in the registry ([`LONG_SHADOW_ID`]) for no
/// plug-in, and for an installed one ([`Effect::stand_in`]) with its controls.
#[derive(Debug)]
pub struct LongShadow(Arc<Shadow>);

/// The effect that draws.
#[derive(Debug)]
struct Shadow {
    def: EffectDef,
    controls: Option<Controls>,
}

impl Default for LongShadow {
    fn default() -> Self {
        Self::with(None)
    }
}

impl LongShadow {
    fn with(controls: Option<Controls>) -> Self {
        let def = EffectDef {
            match_name: LONG_SHADOW_ID.to_owned(),
            name: "Crates Long Shadow".to_owned(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: true,
            gpu: true,
        };
        Self(Arc::new(Shadow { def, controls }))
    }

    /// The shadow for the effect `plugin` of an installed version, if it is one.
    pub fn of(plugin: &EffectDef) -> Option<Self> {
        Some(Self::with(Some(Controls::of(plugin)?)))
    }
}

/// The parameters of one frame, in pixels of the layer.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    length: f64,
    opacity: f64,
    /// Where the shadow goes, one pixel far.
    way: [f64; 2],
    offset: f64,
    color: [f32; 3],
    preview: bool,
    /// How much it fades towards its end (0–1).
    fade: Option<f64>,
    /// How much larger than the layer the picture is: left, top, right, bottom, as
    /// parts of its width and height.
    around: [f64; 4],
}

impl Shadow {
    fn look(&self, params: &EffectParams<'_>) -> Look {
        use Control as C;
        let value = |c| self.controls.as_ref().and_then(|all| all.value(c, params));
        let number = |c, default| match value(c) {
            Some(Value::Float(v)) => *v,
            Some(Value::Int(v)) => *v as f64,
            Some(Value::Bool(b)) => f64::from(u8::from(*b)),
            _ => default,
        };
        let on = |c| number(c, 0.0) != 0.0;
        let part = |c| number(c, 0.0) / 100.0;
        // (Clockwise from the top.)
        let (sin, cos) = number(C::Direction, 0.0).to_radians().sin_cos();
        let around = match (on(C::Expands), number(C::Sides, 1.0) == 2.0) {
            (false, _) => [0.0; 4],
            (true, false) => [part(C::All); 4],
            (true, true) => [C::Left, C::Top, C::Right, C::Bottom].map(part),
        };
        Look {
            length: number(C::Length, 0.0).clamp(0.0, 3000.0),
            opacity: number(C::Opacity, 100.0).clamp(0.0, 100.0) / 100.0,
            way: [sin, -cos],
            offset: number(C::Offset, 0.0),
            color: match value(C::Color) {
                Some(Value::Color([r, g, b, _])) => [*r, *g, *b].map(|v| v as f32),
                _ => [0.0; 3],
            },
            preview: on(C::Preview),
            fade: on(C::Fades).then(|| part(C::Fade).clamp(0.0, 1.0)),
            around: around.map(|v| v.max(0.0)),
        }
    }
}

/// The places a pixel's shadow is added up from.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Samples {
    count: usize,
    /// Those of a group.
    group: usize,
    /// Sample `j`, from 1 on, is at the pixel less `start` and `j` times `step`.
    start: [f64; 2],
    step: [f64; 2],
    /// Its weight is the first of these, less `j` times the second of it, if any is left.
    weight: [f64; 2],
}

impl Look {
    /// At `scale` pixels of the picture to one of the layer: as many samples as at 1,
    /// closer together, as the plug-in takes them.
    fn samples(&self, scale: f64) -> Samples {
        let every = if self.preview { PREVIEW } else { 1 };
        let weight = match self.fade {
            None => [1.0, 0.0],
            Some(fade) => {
                // (Near 1 it is less than nothing, and takes from the picture.)
                let full = -1.2 * (fade + 0.01).ln() - 0.1;
                let full = if self.preview { 0.2 * full + 0.8 } else { full };
                [full, every as f64 / self.length.max(1.0)]
            }
        };
        let apart = every as f64 * scale;
        let group = (f64::from(TILE - 1) / apart) as usize + 1;
        Samples {
            count: (self.length as usize / every + 1).min(GROUPS * group),
            group,
            start: self.way.map(|v| v * self.offset * scale),
            step: self.way.map(|v| v * apart),
            weight,
        }
    }
}

struct Passes<'a> {
    rt: &'a Runtime,
    format: wgpu::TextureFormat,
}

const ENTRIES: [&str; 4] = ["tiles_of", "around_of", "march", "draw"];

impl Passes<'_> {
    fn kernel(&self, entry: &'static str) -> Result<Arc<Kernel>, RenderError> {
        let key = KernelKey {
            owner: Arc::from(LONG_SHADOW_ID),
            entry: Arc::from(entry),
            variant: gpu::format_key(self.format),
        };
        self.rt.kernel(&key, || {
            let format = crate::blur::format_name(self.format)?;
            Ok(KernelSource {
                label: "bae.effects.long_shadow",
                wgsl: [crate::common::STORED, WGSL]
                    .concat()
                    .replace("WORKING_FORMAT", format),
                entry,
                bindings: vec![
                    (0, Binding::Uniform(UNIFORM)),
                    (1, Binding::FilterableTexture),
                    (2, Binding::LinearSampler),
                    (3, Binding::Storage(self.format)),
                    (4, Binding::ReadWriteBuffer),
                    (5, Binding::ReadWriteBuffer),
                    (6, Binding::ReadWriteBuffer),
                ],
                workgroup: [8, 8, 1],
            })
        })
    }
}

/// Compiles the passes ahead of their first use.
pub(crate) fn prewarm(rt: &Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    let passes = Passes { rt, format };
    ENTRIES
        .iter()
        .try_for_each(|entry| passes.kernel(entry).map(drop))
}

/// `input` (its pixels are the grid's) over its shadow, in `roi`.
fn cast(
    target: &mut dyn EffectTarget,
    look: &Look,
    scale: f64,
    store: u32,
    input: &GpuImage,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    let rt = gpu::runtime(target.gpu());
    let passes = Passes {
        rt: &rt,
        format: target.format(),
    };
    let samples = look.samples(scale);
    let kernels = ENTRIES.map(|entry| passes.kernel(entry));
    let out = target.allocate(roi, 1.0)?;
    let rect = |r: IRect| [r.x0, r.y0, r.width() as i32, r.height() as i32];
    let tiles = input.rect.size().map(|v| v.div_ceil(TILE));
    let around = tiles.map(|v| v + 2);
    let spans = roi.size().map(|v| v.div_ceil(TILE));
    let area = |[w, h]: [u32; 2]| u64::from(w) * u64::from(h);
    let mut w = UniformWriter::with_size(UNIFORM as usize);
    let [r, g, b] = look.color;
    w.i32s(0, &rect(roi))
        .i32s(16, &rect(input.rect))
        .u32(32, input.origin[0])
        .u32(36, input.origin[1])
        .u32(
            40,
            match input.alpha {
                ImageAlpha::Premultiplied => 0,
                ImageAlpha::Straight => 1,
                ImageAlpha::Opaque => 2,
            },
        )
        .u32(44, store)
        .i32s(48, &tiles.map(|v| v as i32))
        .i32s(56, &[samples.count as i32, samples.group as i32])
        .f32s(64, &samples.start.map(|v| v as f32))
        .f32s(72, &samples.step.map(|v| v as f32))
        .f32s(80, &samples.weight.map(|v| v as f32))
        .f32(88, look.opacity as f32)
        .f32s(96, &[r, g, b, 0.0]);
    let offset = gpu::push_uniform(&rt, &w);
    let resources = [
        rt.scratch("bae.effects.long-shadow tiles", 8 * area(tiles)),
        rt.scratch("bae.effects.long-shadow around", 8 * area(around)),
        rt.scratch("bae.effects.long-shadow spans", SPAN * area(spans)),
    ];
    for (kernel, size) in kernels.into_iter().zip([tiles, around, spans, roi.size()]) {
        let kernel = kernel?;
        let group = rt.bind_group(
            &kernel,
            &[
                Resource::Uniform,
                Resource::View(&input.view),
                Resource::LinearSampler,
                Resource::View(&out.view),
                Resource::Buffer(&resources[0]),
                Resource::Buffer(&resources[1]),
                Resource::Buffer(&resources[2]),
            ],
        );
        gpu::dispatch(target.compute_pass(), &kernel, &group, &[offset], size);
    }
    Ok(out)
}

impl TargetEffect for Shadow {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let look = self.look(params);
        let store = params.store() as u32;
        in_texel_space(target, params, input, output_roi, |target, input, roi| {
            cast(target, &look, params.scale, store, input, roi)
        })
    }
}

impl Effect for Shadow {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn output_bounds(&self, params: &EffectParams<'_>, input: IRect) -> IRect {
        if input.is_empty() {
            return input;
        }
        // (A mask makes the picture smaller, but not the layer, with what an effect before
        // this one drew around it.)
        let all = params.input_all.map_or(input, |all| all.union(&input));
        let input = match params.layer_bounds.is_empty() {
            true => all,
            false => all.union(&image_grid::layer_rect(params)),
        };
        let size = input.size().map(f64::from);
        let [left, top, right, bottom] = self.look(params).around;
        let by = |part: f64, of: usize| (part * size[of]).ceil() as i32;
        IRect::new(
            input.x0 - by(left, 0),
            input.y0 - by(top, 1),
            input.x1 + by(right, 0),
            input.y1 + by(bottom, 1),
        )
    }

    /// The pixels themselves, and what throws a shadow on them.
    fn input_roi(&self, params: &EffectParams<'_>, output_roi: IRect) -> IRect {
        let s = self.look(params).samples(params.scale);
        let [near, far] = [1, s.count].map(|j| {
            let by = |axis: usize| s.start[axis] + s.step[axis] * j as f64;
            let r = output_roi;
            let low = |v: i32, axis| (f64::from(v) - by(axis)).floor() as i32 - 1;
            let high = |v: i32, axis| (f64::from(v) - by(axis)).ceil() as i32 + 1;
            IRect::new(low(r.x0, 0), low(r.y0, 1), high(r.x1, 0), high(r.y1, 1))
        });
        output_roi.union(&near).union(&far)
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(ctx, params, input, output_roi)
    }
}

impl Effect for LongShadow {
    fn def(&self) -> &EffectDef {
        &self.0.def
    }

    fn stand_in(&self, plugin: &EffectDef) -> Option<Arc<dyn Effect>> {
        Some(Arc::new(Self::of(plugin)?))
    }

    fn resolve_alias_by_keys(
        &self,
        instance: &RenderEffect,
        keys: &mut dyn FnMut(&[u32]) -> Vec<ParameterKeys>,
    ) -> Option<(Arc<dyn Effect>, RenderEffect)> {
        let controls = self.0.controls.as_ref()?;
        let others: Vec<u32> = controls.others.iter().map(|o| o.0).collect();
        if !controls.draws(&instance.params, &keys(&others)) {
            return None;
        }
        // (Its frames are not the plug-in's: they are kept under its own name.)
        let ours = RenderEffect {
            effect: LONG_SHADOW_ID.to_owned(),
            ..instance.clone()
        };
        Some((self.0.clone(), ours))
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.0.encode(ctx, params, input, output_roi)
    }
}

impl TargetEffect for LongShadow {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.0.encode(target, params, input, output_roi)
    }
}
