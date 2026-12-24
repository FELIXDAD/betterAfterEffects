use super::smoothie;
use crate::{
    Builtin, EffectTarget, Registry, TargetEffect,
    catalog::DefBuilder,
    effects::sampled::{Bumped, STORE, Sampled, Shader, unchanged},
    gpu, rust_builtin,
};
use crate::{effects::image_grid, params::Params};
use bae_gpu::wgpu;
use bae_model::{EffectDef, ParamKind, Value};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};
use std::sync::Arc;

fn layer(p: Params<'_>, roi: IRect) -> IRect {
    roi.union(&image_grid::layer_rect(p.p))
}

static SHADER: Shader = Shader {
    label: "bae.effects.stylize.cc",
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
            cc_burn_film(),
            cc_hextile(),
            cc_plastic(),
            cc_block_load(),
            smoothie::cc_mr_smoothie(),
            cc_vignette(),
        ],
    );
}

fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    SHADER.kernel(rt, format)?;
    smoothie::prewarm(rt, format)
}

fn cc_burn_film() -> Builtin {
    let mut b = DefBuilder::new("CC Burn Film", "CC Burn Film", "Stylize");
    b = b.slider(
        1,
        "Burn",
        "Burn",
        0.0,
        [0.0, 100.0],
        [0.0, 100.0],
        1,
        "none",
    );
    b.push(
        2,
        "Center",
        "Center",
        ParamKind::Point,
        Some(Value::Vec2([320.0, 180.0])),
    );
    b = b.int(3, "Random Seed", "Random Seed", 0, [0, 5000]);
    let (def, labels) = b.reference_points().build();
    rust_builtin(
        (Arc::new(BurnFilm(def)), labels),
        "cc-burn-film",
        "CC Burn Film",
        &["CC Burn Film", "风格化"],
    )
}

/// CC Burn Film: a hole that grows from Center, and as it comes to them, spots of every size
/// (their places and sizes are random, unlike AE's).
struct BurnFilm(EffectDef);

/// `burn_film` in cc.wgsl.
const SPOTS: usize = 85;

/// How far the hole at Center reaches for each per cent, of the layer's diagonal.
const REACH: f64 = 0.010_83;

impl BurnFilm {
    /// Of the spots that burn at `burn` per cent of a layer `size` pixels large: where each
    /// is, one over its radius squared, and how much it darkens in the middle.
    fn spots(seed: u32, size: [f64; 2], center: [f64; 2], burn: f64) -> Vec<[f32; 4]> {
        let mut state = seed.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
        let mut random = || {
            state = state.wrapping_add(0x9e37_79b9);
            let mut x = state;
            x = (x ^ (x >> 16)).wrapping_mul(0x7feb_352d);
            x = (x ^ (x >> 15)).wrapping_mul(0x846c_a68b);
            f64::from(x ^ (x >> 16)) / f64::from(u32::MAX)
        };
        let diagonal = size[0].hypot(size[1]);
        let spot = |i| {
            let [x, y] = [random() * size[0], random() * size[1]];
            let begins = (x - center[0]).hypot(y - center[1]) / (REACH * diagonal);
            // A few small ones that burn fast, and the others.
            let (radius, speed) = if i < 14 {
                (0.002 + 0.024 * random().powi(2), 0.03 + 0.07 * random())
            } else {
                let wide = random().powf(2.8);
                let speed = 0.0207 * (1.96 - 0.96 * wide) * random().powf(1.4);
                (0.0128 + 0.171 * wide, speed)
            };
            let since = burn - begins;
            let radius = diagonal * radius * (1. + 0.021 * since);
            (since > 0.).then(|| [x, y, radius.powi(-2), speed * since].map(|v| v as f32))
        };
        (0..SPOTS).filter_map(spot).collect()
    }
}

impl Effect for BurnFilm {
    fn def(&self) -> &EffectDef {
        &self.0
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

impl TargetEffect for BurnFilm {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let v = Params::new(&self.0, p);
        if roi.is_empty() || v.f(1) <= 0. {
            return Ok(input.clone());
        }
        let layer = if p.layer_bounds.is_empty() {
            image_grid::pixel_rect(input.rect, 1. / image_grid::grid_scale(p, input))
        } else {
            image_grid::layer_rect(p)
        };
        let origin = [f64::from(layer.x0), f64::from(layer.y0)];
        let size = layer.size().map(f64::from);
        let center = self
            .0
            .param(2)
            .and_then(|c| v.render_point(c, origin, size))
            .map_or(size.map(|v| v * 0.5), |c| {
                [c[0] - origin[0], c[1] - origin[1]]
            });
        let spots = Self::spots(v.f(3) as u32, size, center, v.f(1));
        SHADER.dispatch_at(
            "main",
            target,
            v,
            roi,
            input,
            [None],
            [3, spots.len() as u32],
            |u, header| {
                u.u32(STORE, p.store() as u32);
                for (i, spot) in spots.iter().enumerate() {
                    u.f32s(header + (16 + i) * 16, spot);
                }
            },
        )
    }
}

fn cc_hextile() -> Builtin {
    let mut b = DefBuilder::new("CS HexTile", "CC HexTile", "Stylize");
    b = b.popup(
        1,
        "Render",
        "Render",
        1,
        &["Tile", "Fold Aligned", "Fold Seamlessly"],
    );
    b = b.slider(
        2,
        "Radius",
        "Radius",
        50.0,
        [3.0, 10000.0],
        [3.0, 10000.0],
        2,
        "none",
    );
    b.push(
        3,
        "Center",
        "Center",
        ParamKind::Point,
        Some(Value::Vec2([320.0, 180.0])),
    );
    b = b.checkbox(4, "Lock Center Tile", "Lock Center Tile", false);
    b.push(
        5,
        "Rotate",
        "Rotate",
        ParamKind::Angle,
        Some(Value::Float(0.0)),
    );
    b = b.slider(
        6,
        "Smearing",
        "Smearing",
        0.0,
        [-100.0, 100.0],
        [-100.0, 100.0],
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
                mode: 0,
                inputs: &[],
                read: layer,
                bounds: unchanged,
            }),
            labels,
        ),
        "cc-hextile",
        "CC HexTile",
        &["CC HexTile", "风格化"],
    )
}

fn cc_plastic() -> Builtin {
    let mut b = DefBuilder::new("CC Plastic", "CC Plastic", "Stylize");
    b.push(
        1,
        "Surface Bump",
        "Surface Bump",
        ParamKind::GroupStart,
        None,
    );
    b = b.layer(2, "Bump Layer", "Bump Layer").layer_stage(2);
    b = b.popup(
        3,
        "Property",
        "Property",
        5,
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
        "Height",
        "Height",
        25.0,
        [-100.0, 100.0],
        [-100.0, 100.0],
        2,
        "pixels",
    );
    b = b.slider(
        6,
        "Cut Min",
        "Cut Min",
        0.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b = b.slider(
        7,
        "Cut Max",
        "Cut Max",
        100.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b.push(8, "", "", ParamKind::GroupEnd, None);
    b.push(9, "Light", "Light", ParamKind::GroupStart, None);
    b = b.popup(26, "Using", "Using", 1, &["Effect Light", "AE Lights"]);
    b = b.slider(
        10,
        "Light Intensity",
        "Light Intensity",
        100.0,
        [0.0, 1000.0],
        [0.0, 1000.0],
        2,
        "none",
    );
    b.push(
        11,
        "Light Color",
        "Light Color",
        ParamKind::Color,
        Some(Value::Color([1.0, 1.0, 1.0, 1.0])),
    );
    b = b.popup(
        12,
        "Light Type",
        "Light Type",
        1,
        &["Distant Light", "Point Light"],
    );
    b = b.slider(
        13,
        "Light Height",
        "Light Height",
        65.0,
        [-100.0, 100.0],
        [-100.0, 100.0],
        2,
        "pixels",
    );
    b.push(
        14,
        "Light Position",
        "Light Position",
        ParamKind::Point,
        Some(Value::Vec2([160.0, 90.0])),
    );
    b.push(
        15,
        "Light Direction",
        "Light Direction",
        ParamKind::Angle,
        Some(Value::Float(-45.0)),
    );
    b.push(
        16,
        "Ambient Light Color",
        "Ambient Light Color",
        ParamKind::Color,
        Some(Value::Color([1.0, 1.0, 1.0, 1.0])),
    );
    b.push(17, "", "", ParamKind::GroupEnd, None);
    b.push(18, "Shading", "Shading", ParamKind::GroupStart, None);
    b = b.slider(
        19,
        "Ambient",
        "Ambient",
        75.0,
        [0.0, 200.0],
        [0.0, 200.0],
        2,
        "none",
    );
    b = b.slider(
        20,
        "Diffuse",
        "Diffuse",
        25.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b = b.slider(
        21,
        "Dust",
        "Dust",
        25.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b = b.slider(
        22,
        "Specular",
        "Specular",
        100.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b = b.slider(
        23,
        "Roughness",
        "Roughness",
        0.024994,
        [0.000992, 0.5],
        [0.000992, 0.5],
        4,
        "none",
    );
    b = b.slider(
        24,
        "Metal",
        "Metal",
        100.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b.push(25, "", "", ParamKind::GroupEnd, None);
    let (def, labels) = b.reference_points().build();
    rust_builtin(
        (
            Arc::new(Bumped(
                Sampled {
                    lights: Some(26),
                    def,
                    shader: &SHADER,
                    mode: 1,
                    inputs: &[(2, true)],
                    read: unchanged,
                    bounds: unchanged,
                },
                true,
            )),
            labels,
        ),
        "cc-plastic",
        "CC Plastic",
        &["CC Plastic", "风格化"],
    )
}

fn cc_block_load() -> Builtin {
    let mut b = DefBuilder::new("CS BlockLoad", "CC Block Load", "Stylize");
    b = b.slider(
        1,
        "Completion",
        "Completion",
        0.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b = b.int(2, "Scans", "Scans", 4, [1, 16]);
    b = b.checkbox(3, "Start Cleared", "Start Cleared", true);
    b = b.checkbox(4, "Bilinear", "Bilinear", false);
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
        "cc-block-load",
        "CC Block Load",
        &["CC Block Load", "风格化"],
    )
}

fn cc_vignette() -> Builtin {
    let mut b = DefBuilder::new("CS Vignette", "CC Vignette", "Stylize");
    b = b.slider(
        1,
        "Amount",
        "Amount",
        100.0,
        [-1000.0, 1000.0],
        [-1000.0, 1000.0],
        2,
        "none",
    );
    b = b.slider(
        2,
        "Angle of View",
        "Angle of View",
        45.0,
        [0.0, 120.0],
        [0.0, 120.0],
        2,
        "none",
    );
    b.push(
        3,
        "Center",
        "Center",
        ParamKind::Point,
        Some(Value::Vec2([320.0, 180.0])),
    );
    b = b.slider(
        5,
        "Pin Highlights",
        "Pin Highlights",
        0.0,
        [0.0, 100.0],
        [0.0, 100.0],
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
                mode: 4,
                inputs: &[],
                read: unchanged,
                bounds: unchanged,
            }),
            labels,
        ),
        "cc-vignette",
        "CC Vignette",
        &["晕影", "vignette"],
    )
}
