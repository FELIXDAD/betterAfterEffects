use crate::{
    Builtin, Registry,
    catalog::DefBuilder,
    effects::sampled::{Sampled, Shader, unchanged},
    gpu,
    ink::Area,
    rust_builtin,
};
use crate::{EffectTarget, TargetEffect, common};
use crate::{
    effects::{image_grid, layer_input},
    params::Params,
};
use bae_gpu::wgpu;
use bae_model::{EffectDef, ParamKind, Time, Value};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError, effect::LayerDependency,
};
use glam::DVec2;
use std::sync::Arc;

/// Blobbylize blurs the blob layer by Softness first, then finds the normals and
/// the Cut Away threshold on that smooth height field in one pass.
struct Blobbylize(Sampled);

impl Effect for Blobbylize {
    fn def(&self) -> &EffectDef {
        self.0.def()
    }
    fn uses_scene(&self, p: &EffectParams<'_>) -> bool {
        self.0.uses_scene(p)
    }
    fn scene_lights(&self, p: &EffectParams<'_>) -> bool {
        self.0.scene_lights(p)
    }
    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        self.0.input_roi(p, roi)
    }
    fn output_bounds(&self, p: &EffectParams<'_>, input: IRect) -> IRect {
        self.0.output_bounds(p, input)
    }
    fn layer_dependencies(&self, p: &EffectParams<'_>) -> Vec<LayerDependency> {
        self.0.layer_dependencies(p)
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

impl TargetEffect for Blobbylize {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if roi.is_empty() {
            return Ok(input.clone());
        }
        let s = &self.0;
        let blob = layer_input::dependency(p, 2, true).and_then(|dep| {
            target.effect_layer(&dep).cloned().or_else(|| {
                (p.layer_bounds.is_empty() && p.value(2).is_none()).then(|| input.clone())
            })
        });
        let v = Params::new(&s.def, p);
        let blob = blob
            .map(|b| common::blurred(target, &b, v.f(4) * 0.5))
            .transpose()?;
        s.shader
            .dispatch(target, v, roi, input, [blob.as_ref()], [s.mode, 0])
    }
}

/// CC Ripple Pulse: the Pulse Level over the last Time Span, asked for at 64
/// delays (newest first) through `parameter_times`, fills the uniform slots
/// the shader reads the ripple from.
struct RipplePulse(Sampled);

/// The slots of the pulse history (the shader's `value(169u + i)`).
const PULSE_SLOTS: std::ops::Range<usize> = 169..233;

impl RipplePulse {
    fn delays(&self, p: &EffectParams<'_>) -> impl Iterator<Item = Time> {
        let span = Params::new(&self.0.def, p).f(3).max(0.);
        let (now, n) = (p.time, PULSE_SLOTS.len() - 1);
        (0..=n).map(move |i| now - Time::from_seconds(span * i as f64 / n as f64))
    }
}

impl Effect for RipplePulse {
    /// It reads the time itself.
    fn varies_with_time(&self, _params: &bae_render::EffectParams<'_>) -> bool {
        true
    }

    fn def(&self) -> &EffectDef {
        self.0.def()
    }
    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        self.0.input_roi(p, roi)
    }
    fn output_bounds(&self, p: &EffectParams<'_>, input: IRect) -> IRect {
        self.0.output_bounds(p, input)
    }
    fn layer_dependencies(&self, p: &EffectParams<'_>) -> Vec<LayerDependency> {
        self.0.layer_dependencies(p)
    }
    fn parameter_ids(&self) -> &'static [u32] {
        &[2]
    }
    fn parameter_times(&self, p: &EffectParams<'_>) -> Vec<Time> {
        self.delays(p).collect()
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

impl TargetEffect for RipplePulse {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if roi.is_empty() {
            return Ok(input.clone());
        }
        let s = &self.0;
        let v = Params::new(&s.def, p);
        let level = v.f(2);
        s.shader.dispatch_at(
            "main",
            target,
            v,
            roi,
            input,
            [],
            [s.mode, 0],
            |u, header| {
                // A static level has no history: no ripple (zeros).
                if p.parameter_samples.is_empty() {
                    return;
                }
                for (slot, t) in PULSE_SLOTS.zip(self.delays(p)) {
                    let at = p
                        .parameter_samples
                        .iter()
                        .find(|sample| sample.time == t)
                        .and_then(|sample| sample.values.iter().find(|(id, _)| *id == 2))
                        .and_then(|(_, value)| value.as_f64())
                        .unwrap_or(level);
                    u.f32(header + slot * 16, at as f32);
                }
            },
        )
    }
}

fn layer(p: Params<'_>, roi: IRect) -> IRect {
    roi.union(&image_grid::layer_rect(p.p))
}

/// Where the effects that only move a picture put one covering `ink`, from the
/// maps in `cc.wgsl` (`None`: not one of these).
pub(crate) fn reach(v: Params<'_>, ink: IRect) -> Option<IRect> {
    let layer = image_grid::layer_rect(v.p);
    let (origin, size) = (
        [f64::from(layer.x0), f64::from(layer.y0)],
        layer.size().map(f64::from),
    );
    let point = |id| {
        let at = v
            .def
            .param(id)
            .and_then(|p| v.render_point(p, origin, size));
        DVec2::from_array(at.unwrap_or_default())
    };
    let ink = Area::of(ink).grown(DVec2::splat(0.5));
    let along = |d: DVec2| ink.grown(d.abs());
    let drawn = match v.def.match_name.as_str() {
        "CC Bender" => {
            let axis = point(4) - point(5);
            let unit = if v.b(3) {
                axis.length() * 0.005
            } else {
                DVec2::from_array(size).length() * 0.0025
            };
            // Bend goes on past Top, the farthest at a corner of the layer.
            let up = |x: f64, y: f64| {
                let corner = DVec2::new(origin[0] + x * size[0], origin[1] + y * size[1]);
                2. * (corner - point(5)).dot(axis) / axis.length_squared() - 1.
            };
            let ups = [up(0., 0.), up(1., 0.), up(0., 1.), up(1., 1.)];
            let most = ups.into_iter().fold(1., f64::max);
            along(axis.normalize_or_zero().perp() * v.f(1) * unit * most)
        }
        "CC Ripple Pulse" => {
            let level = |s: &bae_render::effect::ParameterSample| {
                let value = s.values.iter().find(|(id, _)| *id == 2);
                value.and_then(|(_, v)| v.as_f64()).unwrap_or(v.f(2))
            };
            let levels = v.p.parameter_samples.iter().map(level);
            let (lo, hi) = levels.fold((v.f(2), v.f(2)), |(lo, hi), l| (lo.min(l), hi.max(l)));
            ink.grown(DVec2::splat((hi - lo) * 0.01 * v.f(4).abs() * v.p.scale))
        }
        "CC Slant" => {
            let amount = v.f(1) * 0.01;
            let angle = amount * std::f64::consts::FRAC_PI_2;
            let (lean, stretch) = if v.b(2) {
                (amount, 1.)
            } else {
                (angle.sin(), angle.cos())
            };
            let floor = point(4).y;
            let height = v.f(3) * 0.01 * stretch;
            ink.mapped(|q| {
                let y = q.y - floor;
                DVec2::new(q.x - y * lean, floor + y * height)
            })
        }
        "CC Smear" => along((point(2) - point(1)) * v.f(3) * 0.01),
        "CC Split" | "CC Split 2" => {
            let gap = if v.def.match_name == "CC Split" {
                v.f(3)
            } else {
                v.f(3).max(v.f(4))
            };
            along((point(2) - point(1)).perp() * gap * 0.01 * 0.5)
        }
        _ => return None,
    };
    Some(drawn.pixels())
}

static SHADER: Shader = Shader {
    label: "bae.effects.distort.cc",
    source: &[
        bae_gpu::wgsl!("../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("../../effects/surface_lights.wgsl"),
        bae_gpu::wgsl!("cc.wgsl"),
    ],
};

pub(super) fn register(registry: &mut Registry) {
    registry.native(
        prewarm,
        [
            cc_bender(),
            cc_blobbylize(),
            cc_flo_motion(),
            cc_ripple_pulse(),
            cc_slant(),
            cc_smear(),
            cc_split(),
            cc_split_2(),
        ],
    );
}

fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    SHADER.kernel(rt, format)?;
    Ok(())
}

fn cc_bender() -> Builtin {
    let mut b = DefBuilder::new("CC Bender", "CC Bender", "Distort");
    b = b.slider(
        1,
        "Amount",
        "Amount",
        0.0,
        [-250.0, 250.0],
        [-250.0, 250.0],
        2,
        "pixels",
    );
    b = b.popup(
        2,
        "Style",
        "Style",
        1,
        &["Bend", "Marilyn", "Sharp", "Boxer"],
    );
    b = b.checkbox(3, "Adjust To Distance", "Adjust To Distance", false);
    b.push(
        4,
        "Top",
        "Top",
        ParamKind::Point,
        Some(Value::Vec2([320.0, 90.0])),
    );
    b.push(
        5,
        "Base",
        "Base",
        ParamKind::Point,
        Some(Value::Vec2([320.0, 270.0])),
    );
    let (def, labels) = b.reference_points().build();
    rust_builtin(
        (
            Arc::new(Sampled {
                lights: None,
                def,
                shader: &SHADER,
                mode: 0,
                inputs: &[],
                read: layer,
                bounds: unchanged,
            }),
            labels,
        ),
        "cc-bender",
        "CC Bender",
        &["CC Bender", "扭曲"],
    )
}

fn cc_blobbylize() -> Builtin {
    let mut b = DefBuilder::new("CC Blobbylize", "CC Blobbylize", "Distort");
    b.push(1, "Blobbiness", "Blobbiness", ParamKind::GroupStart, None);
    b = b.layer(2, "Blob Layer", "Blob Layer").layer_stage(2);
    b = b.popup(
        3,
        "Property",
        "Property",
        6,
        &["Red", "Green", "Blue", "Alpha", "Luminance", "Lightness"],
    );
    b = b.slider(
        4,
        "Softness",
        "Softness",
        20.0,
        [0.0, 500.0],
        [0.0, 500.0],
        2,
        "none",
    );
    b = b.slider(
        5,
        "Cut Away",
        "Cut Away",
        25.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b.push(6, "", "", ParamKind::GroupEnd, None);
    b.push(7, "Light", "Light", ParamKind::GroupStart, None);
    b = b.popup(22, "Using", "Using", 1, &["Effect Light", "AE Lights"]);
    b = b.slider(
        8,
        "Light Intensity",
        "Light Intensity",
        100.0,
        [0.0, 1000.0],
        [0.0, 1000.0],
        2,
        "none",
    );
    b.push(
        9,
        "Light Color",
        "Light Color",
        ParamKind::Color,
        Some(Value::Color([1.0, 1.0, 1.0, 1.0])),
    );
    b = b.popup(
        10,
        "Light Type",
        "Light Type",
        1,
        &["Distant Light", "Point Light"],
    );
    b = b.slider(
        11,
        "Light Height",
        "Light Height",
        65.0,
        [-100.0, 100.0],
        [-100.0, 100.0],
        2,
        "pixels",
    );
    b.push(
        12,
        "Light Position",
        "Light Position",
        ParamKind::Point,
        Some(Value::Vec2([160.0, 90.0])),
    );
    b.push(
        13,
        "Light Direction",
        "Light Direction",
        ParamKind::Angle,
        Some(Value::Float(-45.0)),
    );
    b.push(14, "", "", ParamKind::GroupEnd, None);
    b.push(15, "Shading", "Shading", ParamKind::GroupStart, None);
    b = b.slider(
        16,
        "Ambient",
        "Ambient",
        75.0,
        [0.0, 200.0],
        [0.0, 200.0],
        2,
        "none",
    );
    b = b.slider(
        17,
        "Diffuse",
        "Diffuse",
        25.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b = b.slider(
        18,
        "Specular",
        "Specular",
        100.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b = b.slider(
        19,
        "Roughness",
        "Roughness",
        0.024994,
        [0.000992, 0.5],
        [0.000992, 0.5],
        4,
        "none",
    );
    b = b.slider(
        20,
        "Metal",
        "Metal",
        100.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b.push(21, "", "", ParamKind::GroupEnd, None);
    let (def, labels) = b.reference_points().build();
    rust_builtin(
        (
            Arc::new(Blobbylize(Sampled {
                lights: Some(22),
                def,
                shader: &SHADER,
                mode: 1,
                inputs: &[(2, true)],
                read: layer,
                bounds: unchanged,
            })),
            labels,
        ),
        "cc-blobbylize",
        "CC Blobbylize",
        &["CC Blobbylize", "扭曲"],
    )
}

fn cc_flo_motion() -> Builtin {
    let mut b = DefBuilder::new("CC Flo Motion", "CC Flo Motion", "Distort");
    b = b.checkbox(1, "Finer Controls", "Finer Controls", false);
    b.push(
        2,
        "Knot 1",
        "Knot 1",
        ParamKind::Point,
        Some(Value::Vec2([160.0, 90.0])),
    );
    b = b.slider(
        3,
        "Amount 1",
        "Amount 1",
        0.0,
        [-1600.0, 1600.0],
        [-1600.0, 1600.0],
        2,
        "none",
    );
    b.push(
        4,
        "Knot 2",
        "Knot 2",
        ParamKind::Point,
        Some(Value::Vec2([480.0, 270.0])),
    );
    b = b.slider(
        5,
        "Amount 2",
        "Amount 2",
        0.0,
        [-1600.0, 1600.0],
        [-1600.0, 1600.0],
        2,
        "none",
    );
    b = b.checkbox(6, "Tile Edges", "Tile Edges", true);
    b = b.popup(
        7,
        "Antialiasing",
        "Antialiasing",
        2,
        &["Low", "Medium", "High"],
    );
    b = b.slider(
        8,
        "Falloff",
        "Falloff",
        1.0,
        [0.0, 10.0],
        [0.0, 10.0],
        2,
        "none",
    );
    let (def, labels) = b.reference_points().build();
    rust_builtin(
        (
            Arc::new(Sampled {
                lights: None,
                def,
                shader: &SHADER,
                mode: 2,
                inputs: &[],
                read: layer,
                bounds: unchanged,
            }),
            labels,
        ),
        "cc-flo-motion",
        "CC Flo Motion",
        &["CC Flo Motion", "扭曲"],
    )
}

fn cc_ripple_pulse() -> Builtin {
    let mut b = DefBuilder::new("CC Ripple Pulse", "CC Ripple Pulse", "Distort");
    b.push(
        1,
        "Center",
        "Center",
        ParamKind::Point,
        Some(Value::Vec2([320.0, 180.0])),
    );
    b = b.slider(
        2,
        "Pulse Level (Animate)",
        "Pulse Level (Animate)",
        100.0,
        [-10000.0, 10000.0],
        [-10000.0, 10000.0],
        2,
        "none",
    );
    b = b.slider(
        3,
        "Time Span (sec)",
        "Time Span (sec)",
        1.0,
        [0.0, 10.0],
        [0.0, 10.0],
        2,
        "none",
    );
    b = b.slider(
        4,
        "Amplitude",
        "Amplitude",
        100.0,
        [-10000.0, 10000.0],
        [-10000.0, 10000.0],
        2,
        "none",
    );
    b = b.checkbox(5, "Render Bump Map (RGBA)", "Render Bump Map (RGBA)", false);
    let (def, labels) = b.reference_points().build();
    rust_builtin(
        (
            Arc::new(RipplePulse(Sampled {
                lights: None,
                def,
                shader: &SHADER,
                mode: 3,
                inputs: &[],
                read: layer,
                bounds: unchanged,
            })),
            labels,
        ),
        "cc-ripple-pulse",
        "CC Ripple Pulse",
        &["CC Ripple Pulse", "扭曲"],
    )
}

fn cc_slant() -> Builtin {
    let mut b = DefBuilder::new("CC Slant", "CC Slant", "Distort");
    b = b.slider(
        1,
        "Slant",
        "Slant",
        0.0,
        [-1000.0, 1000.0],
        [-1000.0, 1000.0],
        2,
        "none",
    );
    b = b.checkbox(2, "Stretching", "Stretching", true);
    b = b.slider(
        3,
        "Height",
        "Height",
        100.0,
        [-1000.0, 1000.0],
        [-1000.0, 1000.0],
        2,
        "none",
    );
    b.push(
        4,
        "Floor",
        "Floor",
        ParamKind::Point,
        Some(Value::Vec2([320.0, 360.0])),
    );
    b = b.checkbox(5, "Set Color", "Set Color", false);
    b.push(
        6,
        "Color",
        "Color",
        ParamKind::Color,
        Some(Value::Color([0.0, 0.0, 0.0, 1.0])),
    );
    let (def, labels) = b.reference_points().build();
    rust_builtin(
        (
            Arc::new(Sampled {
                lights: None,
                def,
                shader: &SHADER,
                mode: 4,
                inputs: &[],
                read: layer,
                bounds: unchanged,
            }),
            labels,
        ),
        "cc-slant",
        "CC Slant",
        &["CC Slant", "扭曲"],
    )
}

fn cc_smear() -> Builtin {
    let mut b = DefBuilder::new("CC Smear", "CC Smear", "Distort");
    b.push(
        1,
        "From",
        "From",
        ParamKind::Point,
        Some(Value::Vec2([320.0, 180.0])),
    );
    b.push(
        2,
        "To",
        "To",
        ParamKind::Point,
        Some(Value::Vec2([480.0, 90.0])),
    );
    b = b.slider(
        3,
        "Reach",
        "Reach",
        100.0,
        [-1000.0, 1000.0],
        [-1000.0, 1000.0],
        2,
        "none",
    );
    b = b.slider(
        4,
        "Radius",
        "Radius",
        80.0,
        [0.0, 4000.0],
        [0.0, 4000.0],
        2,
        "none",
    );
    b = b.popup(
        5,
        "Tip Type",
        "Tip Type",
        1,
        &["Classic", "Round", "Bell", "Wizard"],
    );
    let (def, labels) = b.reference_points().build();
    rust_builtin(
        (
            Arc::new(Sampled {
                lights: None,
                def,
                shader: &SHADER,
                mode: 5,
                inputs: &[],
                read: layer,
                bounds: unchanged,
            }),
            labels,
        ),
        "cc-smear",
        "CC Smear",
        &["CC Smear", "扭曲"],
    )
}

fn cc_split() -> Builtin {
    let mut b = DefBuilder::new("CC Split", "CC Split", "Distort");
    b.push(
        1,
        "Point A",
        "Point A",
        ParamKind::Point,
        Some(Value::Vec2([160.0, 180.0])),
    );
    b.push(
        2,
        "Point B",
        "Point B",
        ParamKind::Point,
        Some(Value::Vec2([480.0, 180.0])),
    );
    b = b.slider(
        3,
        "Split",
        "Split",
        0.0,
        [0.0, 250.0],
        [0.0, 250.0],
        2,
        "none",
    );
    let (def, labels) = b.reference_points().build();
    rust_builtin(
        (
            Arc::new(Sampled {
                lights: None,
                def,
                shader: &SHADER,
                mode: 6,
                inputs: &[],
                read: layer,
                bounds: unchanged,
            }),
            labels,
        ),
        "cc-split",
        "CC Split",
        &["CC Split", "扭曲"],
    )
}

fn cc_split_2() -> Builtin {
    let mut b = DefBuilder::new("CC Split 2", "CC Split 2", "Distort");
    b.push(
        1,
        "Point A",
        "Point A",
        ParamKind::Point,
        Some(Value::Vec2([160.0, 180.0])),
    );
    b.push(
        2,
        "Point B",
        "Point B",
        ParamKind::Point,
        Some(Value::Vec2([480.0, 180.0])),
    );
    b = b.slider(
        3,
        "Split 1",
        "Split 1",
        0.0,
        [0.0, 250.0],
        [0.0, 250.0],
        2,
        "none",
    );
    b = b.slider(
        4,
        "Split 2",
        "Split 2",
        0.0,
        [0.0, 250.0],
        [0.0, 250.0],
        2,
        "none",
    );
    let (def, labels) = b.reference_points().build();
    rust_builtin(
        (
            Arc::new(Sampled {
                lights: None,
                def,
                shader: &SHADER,
                mode: 7,
                inputs: &[],
                read: layer,
                bounds: unchanged,
            }),
            labels,
        ),
        "cc-split-2",
        "CC Split 2",
        &["CC Split 2", "扭曲"],
    )
}
