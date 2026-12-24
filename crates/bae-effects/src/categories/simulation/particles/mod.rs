//! GPU particle simulation and layer-driven surface effects.
mod balls;
mod cards;
mod catalog;
mod caustics;
mod custom;
mod emission;
mod engine;
pub(crate) mod glue;
mod hair;
mod pieces;
pub(crate) mod projection;
pub(crate) use engine::{Engine, prewarm};
mod patterns;
mod scatter;
mod shatter;
mod solid;
mod surface;
mod water;
mod wave_world;
mod waves;

use crate::effects::layer_input;
use crate::{Builtin, EffectTarget, TargetEffect, common, gpu::UniformWriter, params::Params};
use bae_model::{EffectDef, Value, effect::STATE_PARAM};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderEffect, RenderError, Store,
    effect::{LayerDependency, ParameterKeys},
};
use std::sync::Arc;

/// The most particles or hairs of an effect in one frame. Of more the last to appear are
/// drawn, and Effect Controls says so ([`things_asked`]).
const MOST_AT_ONCE: u32 = 2_000_000;

/// How many things (particles, hairs) these settings of effect `match_name` ask for at once in
/// the long run (`value`: a parameter's value now); `None` for an effect that leaves none out
/// ([`bae_render::effect::draws_at_most`]).
pub fn things_asked(match_name: &str, value: impl Fn(u32) -> Option<f64>) -> Option<f64> {
    let kind = match match_name {
        "CC PS Classic" => Kind::Classic,
        "CC PS LE Classic" => Kind::ClassicLe,
        "CC Particle World" => Kind::World,
        "CC Particle Systems II" => Kind::Systems,
        "CC Mr. Mercury" => Kind::Mercury,
        "ADBE Playgnd" => {
            // The grid; the cannon goes on for ever.
            let grid = value(134)?.max(0.) * value(135)?.max(0.);
            let cannon = if value(103)? > 0. { f64::INFINITY } else { 0. };
            return Some(grid + cannon);
        }
        "CC Hair" => return Some(value(5)?.max(0.).powi(2)),
        _ => return None,
    };
    let (rate, life, density) =
        emission::births(kind, |id| value(id).map_or(1, |v| v.round() as i64))?;
    Some(value(rate)?.max(0.) * value(life)?.max(0.) * density)
}

#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    World,
    Systems,
    Rain,
    Snow,
    Bubbles,
    Drizzle,
    Stars,
    Scatter,
    Polly,
    Shatter,
    Cards,
    Playground,
    Ball,
    Mercury,
    Hair,
    Foam = 15,
    Wave = 16,
    Caustics = 17,
    // `classic.wgsl` names these two.
    Classic = 18,
    ClassicLe = 19,
    // CC Glue Gun (`glue.rs`).
    Glue = 20,
}

impl Kind {
    /// What chance begins with, besides the effect's own Random Seed. The same for every
    /// copy: in AE 26.2.1 all of these make the same picture on another layer, in another
    /// comp and after other effects.
    fn seed(self) -> u32 {
        (self as u32 + 1).wrapping_mul(0x85eb_ca69)
    }
}

pub(crate) fn builtin(kind: Kind) -> Builtin {
    catalog::builtin(kind)
}

struct Simulation {
    def: EffectDef,
    kind: Kind,
}

/// CC Particle World's Opacity Map: how opaque a particle is at each 256th of its life. It
/// is no parameter: AE's plug-in keeps it with what it draws its controls from
/// ([`STATE_PARAM`]), as it stands there from the 92nd byte on. `None`: that is of a form
/// not known here.
fn opacity_map(state: Option<&Value>) -> Option<[f32; 257]> {
    let mut map = [0.; 257];
    let Some(Value::Bytes(state)) = state else {
        // As a new one has it.
        for (i, v) in map.iter_mut().enumerate() {
            let near_end = i.min(256 - i) as f32 / 256.;
            *v = 1. - (1. - (3. * near_end).min(1.)).powi(3);
        }
        return Some(map);
    };
    let numbers = state.get(92..92 + 4 * map.len())?;
    if state.get(..4)? != [9, 0, 0, 0] {
        return None;
    }
    for (v, bytes) in map.iter_mut().zip(numbers.as_chunks::<4>().0) {
        *v = f32::from_le_bytes(*bytes);
        if !(0. ..=1.).contains(v) {
            return None;
        }
    }
    Some(map)
}

/// CC Particle World in the place of AE's plug-in, whose controls draw the Opacity Map.
struct World(Arc<dyn Effect>);

impl Effect for World {
    fn def(&self) -> &EffectDef {
        self.0.def()
    }

    fn resolve_alias_by_keys(
        &self,
        instance: &RenderEffect,
        _: &mut dyn FnMut(&[u32]) -> Vec<ParameterKeys>,
    ) -> Option<(Arc<dyn Effect>, RenderEffect)> {
        let state = instance.params.iter().find(|(id, _)| *id == STATE_PARAM);
        opacity_map(state.map(|(_, v)| v))?;
        Some((self.0.clone(), instance.clone()))
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.0.render(ctx, params, input, roi)
    }
}

// Every birth stays in one fixed layer-time bucket throughout the particle's
// life. Four adjacent buckets cover the live population at the requested time.
fn texture_times(now: f64, life: f64, at_birth: bool) -> [f64; 4] {
    let step = life.max(0.001) / 3.;
    let first = if at_birth {
        (now / step).floor() - 3.
    } else {
        0.
    };
    [0., 1., 2., 3.].map(|i| ((first + i) * step).max(0.))
}

fn max_lifetime(p: Params<'_>, id: u32) -> f64 {
    p.p.tracks.iter().find(|(n, _)| *n == id).map_or_else(
        || p.f(id),
        |(_, curve)| curve.maximum_through(p.p.time.as_seconds()),
    )
}

impl Simulation {
    fn sources(&self) -> &[u32] {
        match self.kind {
            Kind::Hair => &[8],
            Kind::Playground => &[201, 281, 501, 551, 253, 303, 353, 403, 423],
            Kind::Foam => &[54, 58, 64],
            Kind::Wave => &[36],
            Kind::Caustics => &[2, 10, 70],
            Kind::Cards => &[10, 12, 8],
            Kind::Shatter => &[8, 20, 62, 70, 66],
            _ => &[],
        }
    }
    fn inputs(&self, p: &EffectParams<'_>) -> Vec<Option<LayerDependency>> {
        if self.kind == Kind::Caustics {
            return self
                .sources()
                .iter()
                .map(|&id| caustics::dependency(p, id, id == 2))
                .collect();
        }
        if self.kind == Kind::World {
            let Some(texture) = layer_input::dependency(p, 45, false) else {
                return vec![];
            };
            let v = Params::new(&self.def, p);
            if v.popup(47) == 2 {
                return vec![Some(texture)];
            }
            let t = p.time.as_seconds();
            return texture_times(t, max_lifetime(v, 5), v.popup(47) == 1)
                .into_iter()
                .map(|local| {
                    let mut dep = texture.clone();
                    dep.time = p.comp_time
                        + bae_model::Time::from_seconds((local - t) * p.layer_time_scale);
                    Some(dep)
                })
                .collect();
        }
        if self.kind == Kind::Playground {
            let v = Params::new(&self.def, p);
            return self
                .sources()
                .iter()
                .map(|&id| {
                    let mut dep = layer_input::dependency(p, id, false)?;
                    if id == 281 {
                        let seconds = v.f(282);
                        let offset = if matches!(v.popup(284), 2 | 4) {
                            seconds - p.time.as_seconds()
                        } else {
                            seconds
                        };
                        dep.time = p.comp_time
                            + bae_model::Time::from_seconds(offset * p.layer_time_scale);
                    }
                    Some(dep)
                })
                .collect();
        }
        self.sources()
            .iter()
            .map(|id| {
                layer_input::dependency(
                    p,
                    *id,
                    matches!((self.kind, *id), (Kind::Hair | Kind::Cards, 8)),
                )
            })
            .collect()
    }
}

/// How `kind` keeps what it draws. AE has CC Particle World in 16 bpc at most, in a project of
/// 32 too: nothing of it is above white.
fn store(kind: Kind, p: &EffectParams<'_>) -> Store {
    match p.store() {
        Store::All if kind == Kind::World => Store::Whole16,
        store => store,
    }
}

impl Effect for Simulation {
    /// Most read the time themselves. The others are kept while nothing else changes.
    fn varies_with_time(&self, params: &bae_render::EffectParams<'_>) -> bool {
        match self.kind {
            Kind::Ball | Kind::Hair | Kind::Cards | Kind::Scatter | Kind::Caustics => false,
            // Its balls only come nearer with Speed.
            Kind::Stars => Params::new(&self.def, params).f(2) != 0.,
            _ => true,
        }
    }

    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn stand_in(&self, _: &EffectDef) -> Option<Arc<dyn Effect>> {
        (self.kind == Kind::World).then(|| {
            let drawn = Arc::new(Simulation {
                def: self.def.clone(),
                kind: self.kind,
            });
            Arc::new(World(crate::ink::told(drawn, None))) as _
        })
    }

    fn input_roi(&self, _: &EffectParams<'_>, out: IRect) -> IRect {
        if out.is_empty() {
            out
        } else {
            IRect::new(-1 << 26, -1 << 26, 1 << 26, 1 << 26)
        }
    }
    fn uses_scene(&self, p: &EffectParams<'_>) -> bool {
        let p = Params::new(&self.def, p);
        match self.kind {
            Kind::World | Kind::Ball => true,
            Kind::Mercury => p.popup(31) == 2,
            Kind::Caustics => p.popup(38) == 3,
            Kind::Cards => p.popup(66) == 3 || p.popup(102) == 3,
            Kind::Shatter => p.popup(72) == 3 || p.popup(108) == 3,
            Kind::Drizzle => p.popup(22) == 2,
            _ => false,
        }
    }
    fn full_surface(&self) -> bool {
        self.kind != Kind::Scatter
    }

    /// Shatter's custom map is read back once.
    fn traces_inputs(&self) -> bool {
        self.kind == Kind::Shatter
    }

    fn integrated_parameters(&self) -> &'static [u32] {
        match self.kind {
            Kind::Classic => &[2, 3],
            Kind::ClassicLe => &[5, 6],
            Kind::World => &[4, 5],
            Kind::Mercury => &[6, 7],
            Kind::Foam => &[14, 20],
            Kind::Systems | Kind::Drizzle => &[1, 2],
            Kind::Playground => &[103],
            _ => &[],
        }
    }

    fn parameter_ids(&self) -> &'static [u32] {
        match self.kind {
            Kind::World => &[7, 8, 9],
            Kind::ClassicLe => &[3],
            Kind::Systems => &[4],
            Kind::Mercury => &[3],
            Kind::Playground => &[101],
            Kind::Shatter => shatter::OVER_TIME,
            Kind::Wave => wave_world::OVER_TIME,
            _ => &[],
        }
    }

    fn parameter_times(&self, p: &EffectParams<'_>) -> Vec<bae_model::Time> {
        let t = p.time.as_seconds();
        let v = Params::new(&self.def, p);
        let life = match self.kind {
            Kind::World => max_lifetime(v, 5),
            Kind::ClassicLe => max_lifetime(v, 6),
            Kind::Systems => max_lifetime(v, 2),
            Kind::Mercury => max_lifetime(v, 7),
            // The cannon keeps every particle: the whole emission so far.
            Kind::Playground => t.max(0.),
            // Every step of what it goes through.
            Kind::Shatter => return shatter::times(t),
            Kind::Wave => return wave_world::times(t),
            _ => return Vec::new(),
        };
        let fps = p.frame_rate.as_f64();
        let stride = ((life * fps / 61.).ceil().max(1.)) / fps;
        let first = ((t - life).max(0.) / stride).floor() as i64;
        let last = (t.max(0.) / stride).ceil() as i64;
        (first..=last)
            .map(|i| bae_model::Time::from_seconds(i as f64 * stride))
            .collect()
    }

    fn mask_dependencies(&self, p: &EffectParams<'_>) -> Vec<bae_render::effect::MaskSelect> {
        if self.kind == Kind::Playground
            && let Some(Value::PrimRef(path)) = p.value(453)
        {
            vec![bae_render::effect::MaskSelect::One(path.clone())]
        } else {
            vec![]
        }
    }
    fn layer_dependencies(&self, p: &EffectParams<'_>) -> Vec<LayerDependency> {
        self.inputs(p).into_iter().flatten().collect()
    }
    fn render(
        &self,
        target: &mut EncodeContext<'_>,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(target, p, input, roi)
    }
}

const CONTROL_COUNT: usize = 145;
/// `Config` in `shared.wgsl`.
const CONFIG_BYTES: usize = 32 + CONTROL_COUNT * 16 + 16 + (64 + 65) * 16;

// Points are passed to the GPU in normalized layer coordinates, including AE's
// size-relative defaults (the reference composition measures 640 x 360).
struct Scene<'a> {
    p: Params<'a>,
    size: [f32; 2],
    origin: [f32; 2],
}

impl<'a> Scene<'a> {
    fn of(p: Params<'a>, input: &GpuImage) -> Self {
        let (bounds, s) = if p.p.layer_bounds.is_empty() {
            (input.rect, p.p.scale as f32)
        } else {
            (p.p.layer_bounds, 1.)
        };
        Scene {
            p,
            size: [bounds.width() as f32 / s, bounds.height() as f32 / s],
            origin: [bounds.x0 as f32 / s, bounds.y0 as f32 / s],
        }
    }

    /// The value of the point `id`, from the corner of the layer in its pixels.
    fn point(&self, id: u32) -> glam::DVec2 {
        self.point_of(self.p, id)
    }

    /// [`Self::point`] as `p` has it, at another time.
    fn point_of(&self, p: Params<'_>, id: u32) -> glam::DVec2 {
        let size = glam::DVec2::from_array(self.size.map(f64::from));
        match (p.raw(id), p.value(id)) {
            (Some(Value::Vec2([x, y]) | Value::Vec3([x, y, _])), _) => {
                glam::DVec2::new(*x, *y) - glam::DVec2::from_array(self.origin.map(f64::from))
            }
            // (A default is for a layer of 640 by 360.)
            (None, Some(Value::Vec2([x, y]))) => {
                glam::DVec2::new(*x, *y) / glam::DVec2::new(640., 360.) * size
            }
            _ => size * 0.5,
        }
    }

    /// Card Dance's columns and rows.
    fn cards(&self) -> [u32; 2] {
        let whole = |id| self.p.f(id).round().clamp(1., 1000.) as u32;
        let rows = whole(4);
        let columns = if self.p.popup(2) == 2 { rows } else { whole(6) };
        [columns, rows]
    }

    fn controls(&self, kind: Kind, seed: u32) -> UniformWriter {
        let history_offset = 32 + CONTROL_COUNT * 16;
        let mut u = UniformWriter::with_size(CONFIG_BYTES);
        u.u32(0, kind as u32)
            .u32(4, u32::from(store(kind, self.p.p) != Store::All))
            .u32(8, seed)
            .f32s(16, &self.size)
            .f32(
                24,
                self.p.p.frame_rate.as_f64().recip().clamp(0.001, 1.) as f32,
            );
        if matches!(kind, Kind::Rain | Kind::Snow) {
            // The old weather effects can place the source in the particle field.
            let depth = self.p.p.value(144).and_then(Value::as_f64).unwrap_or(1.);
            u.f32(32 + 144 * 16, depth as f32);
            let old = self.p.p.value(143).is_some();
            u.f32(32 + 143 * 16, f32::from(u8::from(old)));
        }
        for (index, c) in self
            .p
            .def
            .params
            .iter()
            .filter(|c| c.match_name.is_some())
            .enumerate()
        {
            let slot = if kind == Kind::Playground {
                index
            } else {
                c.id as usize
            };
            let offset = 32 + 16 * slot;
            match self.p.value(c.id) {
                Some(Value::Vec2(pos)) => {
                    let pos = if self.p.p.value(c.id).is_some() {
                        [
                            (pos[0] as f32 - self.origin[0]) / self.size[0],
                            (pos[1] as f32 - self.origin[1]) / self.size[1],
                        ]
                    } else {
                        [pos[0] as f32 / 640., pos[1] as f32 / 360.]
                    };
                    u.f32s(offset, &pos);
                }
                Some(Value::Color(v)) => {
                    u.f32s(offset, &v.map(|v| v as f32));
                }
                Some(Value::PrimRef(_)) => {
                    u.f32(offset, 1.);
                }
                None => {}
                Some(_) => {
                    u.f32(offset, self.p.f(c.id) as f32);
                }
            }
        }
        if kind == Kind::World {
            let map = opacity_map(self.p.p.value(STATE_PARAM)).or_else(|| opacity_map(None));
            u.f32s(history_offset + 16 + 64 * 16, &map.unwrap_or([1.; 257]));
        }
        let samples = self.p.p.parameter_samples;
        u.u32(history_offset, samples.len().min(64) as u32);
        if kind == Kind::Playground {
            for (offset, ids) in [(4, [502, 506, 510]), (8, [552, 556, 560])] {
                let count = ids
                    .iter()
                    .rposition(|&id| self.p.popup(id) > 1)
                    .map_or(0, |n| n + 1);
                u.u32(history_offset + offset, count as u32);
            }
        }
        for (index, sample) in samples.iter().take(64).enumerate() {
            let value = |id| {
                sample
                    .values
                    .iter()
                    .find(|(k, _)| *k == id)
                    .map(|(_, v)| v)
                    .or_else(|| self.p.p.value(id))
            };
            let position = if kind == Kind::World {
                let component =
                    |id| value(id).and_then(Value::as_f64).unwrap_or(0.) as f32 * self.size[0];
                [
                    self.size[0] * 0.5 + component(7),
                    self.size[1] * 0.5 + component(8),
                    component(9),
                ]
            } else if let Some(Value::Vec2(xy)) = value(match kind {
                Kind::Mercury | Kind::ClassicLe => 3,
                Kind::Playground => 101,
                _ => 4,
            }) {
                [
                    xy[0] as f32 - self.origin[0],
                    xy[1] as f32 - self.origin[1],
                    0.,
                ]
            } else {
                [self.size[0] * 0.5, self.size[1] * 0.5, 0.]
            };
            u.f32s(
                history_offset + 16 + 16 * index,
                &[
                    position[0],
                    position[1],
                    position[2],
                    sample.time.as_seconds() as f32,
                ],
            );
        }
        u
    }

    /// Slots per Particle Playground particle: Explode Particles splits each into five.
    fn playground_children(&self) -> f64 {
        if self.p.f(231) != 0. { 5. } else { 1. }
    }

    /// How many sprites one submission draws: some 80 ms of an Apple M4's
    /// time, which slower GPUs take several times as long for. A few pixels of
    /// thin and small sprites come out one half-float step apart in parts;
    /// the kinds that only draw such ones stay whole.
    fn sprites_at_once(&self, kind: Kind, roi: IRect) -> u32 {
        const PIXELS: f64 = 600e6;
        let f = |id| self.p.f(id);
        let layer = f64::from(self.size[0]);
        // About the average sprite, as the shaders size it.
        let [w, h] = match kind {
            Kind::Bubbles => [0.018 * f(5) * layer; 2],
            Kind::Systems => {
                let size = 0.04 * (f(19) + f(20)) * layer;
                // Lines are thin.
                if self.p.popup(18) == 1 {
                    [0.02 * f(10).abs() * layer, 3.]
                } else {
                    [size; 2]
                }
            }
            Kind::Mercury => [0.09 * (f(14) + f(15)) * layer; 2],
            Kind::Foam => [0.044 * f(16) * layer * f(46) / f(48).max(0.1); 2],
            Kind::Playground => [2. * f(136).max(f(202)).max(f(231)); 2],
            _ => return u32::MAX,
        };
        let [across, down] = roi.size().map(f64::from);
        let pixels = w.max(0.).min(across) * h.max(0.).min(down);
        (1. / (1. / 1_048_576. + pixels / PIXELS)).ceil() as u32
    }

    fn count(&self, k: Kind) -> u64 {
        let f = |id| self.p.f(id);
        let tiles = |spacing: f64| {
            (self.size[0] as f64 / spacing.max(1.)).ceil()
                * (self.size[1] as f64 / spacing.max(1.)).ceil()
        };
        let n = match k {
            Kind::Glue
            | Kind::World
            | Kind::Systems
            | Kind::Classic
            | Kind::ClassicLe
            | Kind::Drizzle
            | Kind::Scatter => 0.,

            Kind::Mercury | Kind::Wave | Kind::Foam | Kind::Caustics => 0.,
            Kind::Ball | Kind::Stars | Kind::Polly | Kind::Hair | Kind::Cards | Kind::Shatter => 0.,
            // The grid and the exploded layer; the cannon's births are intervals.
            Kind::Playground => {
                let grid = f(134).round() * f(135).round();
                let explosion = if self.p.p.value(201).is_some() {
                    tiles((2. * f(202)).max(2.))
                } else {
                    0.
                };
                (grid + explosion) * self.playground_children()
            }
            Kind::Rain | Kind::Snow => f(1),
            Kind::Bubbles => f(1),
        };
        n.ceil() as u64
    }
}

impl TargetEffect for Simulation {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        // Caustics and Scatter work on the render grid already;
        // the others were written for full resolution: run on the texels.
        if matches!(self.kind, Kind::Caustics | Kind::Scatter) {
            return self.encode_texels(target, params, input, roi);
        }
        crate::target::in_texel_space(target, params, input, roi, |target, input, roi| {
            self.encode_texels(target, params, input, roi)
        })
    }
}

impl Simulation {
    fn encode_texels(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if roi.is_empty() {
            return Ok(input.clone());
        }
        let p = Params::new(&self.def, params);
        if self.kind == Kind::Caustics {
            return caustics::render(target, p, input, roi);
        }
        if self.kind == Kind::Scatter {
            return scatter::render(target, &p, input, roi);
        }
        // Rasterize a guard band around a requested tile. The two-pixel grid
        // keeps fragment quads aligned with the full layer at tile edges.
        let align = |x: i32, base: i32| base + (x - base).div_euclid(2) * 2;
        let out = IRect::new(
            align(roi.x0, input.rect.x0).saturating_sub(2),
            align(roi.y0, input.rect.y0).saturating_sub(2),
            roi.x1.saturating_add(2),
            roi.y1.saturating_add(2),
        )
        .intersect(&input.rect);
        if out.is_empty() {
            return Ok(input.clone());
        }
        if self.kind == Kind::Polly && params.time.as_seconds() <= p.f(10) {
            return Ok(input.clone());
        }
        let scene = Scene::of(p, input);
        let input = common::premultiplied(target, input)?;
        let mut maps: Vec<_> = self
            .inputs(params)
            .into_iter()
            .map(|dep| dep.and_then(|d| target.effect_layer(&d).cloned()))
            .collect();
        if self.kind == Kind::Playground {
            maps.insert(
                4,
                self.mask_dependencies(params)
                    .first()
                    .and_then(|s| target.effect_mask(s))
                    .cloned(),
            );
        }
        if self.kind == Kind::Wave {
            let rt = crate::gpu::runtime(target.gpu());
            let waves = &engine::Engine::get(&rt)?.waves;
            let ground = maps.first().and_then(Option::as_ref);
            return wave_world::render(target, &scene, &input, ground, out, waves);
        }
        if self.kind == Kind::Shatter {
            let rt = crate::gpu::runtime(target.gpu());
            let shatters = &engine::Engine::get(&rt)?.shatters;
            let drawn = shatter::render(target, &scene, &input, &maps, out, shatters)?;
            return match params.store() {
                Store::All => Ok(drawn),
                how => common::stored(target, &drawn, how),
            };
        }
        if self.kind == Kind::Cards {
            let rt = crate::gpu::runtime(target.gpu());
            let cards = &engine::Engine::get(&rt)?.cards;
            let maps: Vec<_> = maps
                .into_iter()
                .map(|map| map.map(|m| common::premultiplied(target, &m)).transpose())
                .collect::<Result<_, _>>()?;
            let drawn = cards::render(target, &scene, &input, &maps, out, cards)?;
            return match params.store() {
                Store::All => Ok(drawn),
                how => common::stored(target, &drawn, how),
            };
        }
        if let Kind::Ball | Kind::Stars | Kind::Polly | Kind::Hair = self.kind {
            let rt = crate::gpu::runtime(target.gpu());
            let solids = &engine::Engine::get(&rt)?.solids;
            let stars = self.kind == Kind::Stars;
            let drawn = match self.kind {
                Kind::Polly => pieces::render(target, &scene, &input, out, solids)?,
                Kind::Hair => {
                    let map = maps.first().and_then(Option::as_ref);
                    hair::render(target, &scene, &input, map, out, solids)?
                }
                _ => balls::render(target, &scene, &input, out, solids, stars)?,
            };
            return match params.store() {
                _ if stars && p.f(6) > 0. => {
                    surface::composite(self.kind, target, &scene, &input, &drawn)
                }
                Store::All => Ok(drawn),
                how => common::stored(target, &drawn, how),
            };
        }
        engine::render(self.kind, target, &scene, &input, out, &maps)
    }
}
