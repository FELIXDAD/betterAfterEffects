//! GPU inverse maps for distortion effects, including referenced layers and masks.
mod definitions;
mod style;
pub(crate) use definitions::entries;

use super::{layer, point};
use crate::{
    Builtin, EffectTarget, TargetEffect, drawn,
    effects::{image_grid, layer_input},
    gpu::{self, Resource, UniformWriter},
    ink::Area,
    params::Params,
    rust_builtin,
};
use bae_gpu::wgpu;
use bae_model::{EffectDef, ParamKind, Value};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError, effect::LayerDependency,
};
use glam::DVec2;
use std::sync::Arc;

#[repr(u32)]
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    MeshWarp,
    BezierWarp,
    Magnify,
    Warp,
    CcPageTurn,
    CcLens,
    CcBendIt,
    CcGriddler,
    CcTiler,
    DetailPreservingUpscale,
    /// The small picture [`Kind::CcTiler`] repeats.
    CcTilerShrunk,
}
struct Warp {
    def: EffectDef,
    kind: Kind,
}

/// Points of `patch` the shader starts from, by row (`SEEDS` in patch.wgsl).
fn seeds(patch: &style::Patch) -> [DVec2; SEEDS * SEEDS] {
    let last = (SEEDS - 1) as f64;
    std::array::from_fn(|i| {
        let (u, v) = ((i % SEEDS) as f64 / last, (i / SEEDS) as f64 / last);
        style::at(patch, u, v)
    })
}
const SEEDS: usize = 9;

impl Warp {
    /// Where Warp's style puts the layer.
    fn style_patch(&self, p: Params<'_>, origin: DVec2, size: DVec2) -> style::Patch {
        let part = |id| p.f(id) * 0.01;
        let patch = style::patch(
            p.popup(1) as i32,
            p.popup(2) == 2,
            part(3),
            [part(4), part(5)],
            size,
        );
        patch.map(|column| column.map(|point| origin + point))
    }

    fn layer_input(&self, p: &EffectParams<'_>) -> Option<LayerDependency> {
        if self.kind == Kind::CcPageTurn {
            layer_input::dependency(p, 5, true)
        } else {
            None
        }
    }
}
impl Effect for Warp {
    fn def(&self) -> &EffectDef {
        &self.def
    }
    fn layer_dependencies(&self, p: &EffectParams<'_>) -> Vec<LayerDependency> {
        self.layer_input(p).into_iter().collect()
    }

    fn input_roi(&self, _: &EffectParams<'_>, roi: IRect) -> IRect {
        if roi.is_empty() {
            roi
        } else {
            IRect::new(-(1 << 26), -(1 << 26), 1 << 26, 1 << 26)
        }
    }
    fn ink_output(&self, params: &EffectParams<'_>, ink: IRect) -> Option<IRect> {
        if self.kind != Kind::Magnify {
            return None;
        }
        let p = Params::new(&self.def, params);
        let (origin, size) = layer(p, ink);
        let center = point(p, 1, origin, size);
        let magnification = p.f(3) * 0.01;
        let lens = DVec2::splat(lens_reach(p) * params.scale);
        let ink = Area::of(ink).grown(DVec2::splat(0.5));
        // Soft and Scatter read up to 2 px away.
        let read = ink.grown(DVec2::splat(2.));
        let shown = read.scaled(center, [magnification; 2]);
        Some(ink.joined(shown, Area::around(center, lens)).pixels())
    }
    fn output_bounds(&self, params: &EffectParams<'_>, input: IRect) -> IRect {
        if input.is_empty() {
            return input;
        }
        let p = Params::new(&self.def, params);
        let (origin, size) = layer(p, input);
        let rect = |lo: DVec2, hi: DVec2| {
            IRect::new(
                lo.x.floor() as i32,
                lo.y.floor() as i32,
                hi.x.ceil() as i32,
                hi.y.ceil() as i32,
            )
        };
        match self.kind {
            Kind::DetailPreservingUpscale => {
                let c = origin + size * 0.5;
                let half = size * p.f(1) * 0.005;
                rect(c - half, c + half)
            }
            Kind::Magnify if p.b(9) => {
                let c = point(p, 1, origin, size);
                let r = DVec2::splat(lens_reach(p) * params.scale);
                input.union(&rect(c - r, c + r))
            }
            // Only what is in the lens is drawn, also past the layer's edges (AE 26.2.1).
            Kind::CcLens => {
                let c = point(p, 1, origin, size) + 0.5;
                let r = DVec2::splat(size.length() * p.f(2) * 0.005 + 1.);
                rect(c - r, c + r)
            }
            Kind::BezierWarp => {
                let (lo, hi) = (1..=12)
                    .map(|id| point(p, id, origin, size))
                    .fold((origin, origin + size), |(lo, hi), pt| {
                        (lo.min(pt), hi.max(pt))
                    });
                rect(lo, hi)
            }
            Kind::Warp => {
                let points = seeds(&self.style_patch(p, origin, size));
                let (lo, hi) = points
                    .into_iter()
                    .fold((points[0], points[0]), |(lo, hi), pt| {
                        (lo.min(pt), hi.max(pt))
                    });
                // Between the points an edge goes on for less than this.
                let more = (hi - lo) * 0.02 + 1.0;
                rect(lo - more, hi + more)
            }
            _ => input,
        }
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

/// How far from its center Magnify's lens goes, its feather with it, in layer pixels.
fn lens_reach(p: Params<'_>) -> f64 {
    let grown = |from: usize| {
        if p.popup(11) as usize >= from {
            p.f(3) * 0.01
        } else {
            1.
        }
    };
    p.f(2) * grown(2) + p.f(4) * grown(3) + 1.
}

const HEADER: usize = 368;
const GRID_BYTES: usize = 32 * 32 * 8;
const COMMON: bae_gpu::Wgsl = crate::wgsl!("common.wgsl");
impl TargetEffect for Warp {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if roi.is_empty() {
            return Ok(input.clone());
        }
        if self.kind != Kind::CcTiler {
            return self.draw(target, params, self.kind, input, None, roi);
        }
        let p = Params::new(&self.def, params);
        let grid = image_grid::grid_scale(params, input);
        let (_, size) = layer(p, image_grid::pixel_rect(input.rect, 1. / grid));
        let [w, h] = shrunk_size(p.f(1), size).map(|n| n as i32);
        let small = IRect::new(0, 0, w, h);
        let small = self.draw(target, params, Kind::CcTilerShrunk, input, None, small)?;
        self.draw(target, params, self.kind, input, Some(small), roi)
    }
}

/// How many pixels CC Tiler shrinks a layer of `size` to at `scale`: one more than its
/// tiles have, and 4 at least.
fn shrunk_size(scale: f64, size: DVec2) -> [u32; 2] {
    let scale = (scale.clamp(0., 1.) * 65536.).round() / 65536.;
    let n = (size * scale + 0.5).floor().max(DVec2::splat(4.));
    [n.x as u32, n.y as u32]
}

impl Warp {
    /// One step: `kind` of `input`, with `back` as its second picture.
    fn draw(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        kind: Kind,
        input: &GpuImage,
        back: Option<GpuImage>,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let p = Params::new(&self.def, params);
        let grid = image_grid::grid_scale(params, input);
        let fallback = image_grid::pixel_rect(input.rect, 1. / grid);
        let (origin, size) = layer(p, fallback);
        let back = back
            .or_else(|| {
                let dep = self.layer_input(params)?;
                target.effect_layer(&dep).cloned()
            })
            .or_else(|| {
                (kind == Kind::CcPageTurn
                    && params.layer_bounds.is_empty()
                    && params.value(5).is_none())
                .then(|| input.clone())
            });
        let mesh = kind == Kind::MeshWarp;
        let style = kind == Kind::Warp;
        let group = match kind {
            Kind::MeshWarp => 0,
            Kind::Warp => 4,
            Kind::CcBendIt | Kind::CcTiler | Kind::CcTilerShrunk | Kind::CcGriddler => 2,
            Kind::DetailPreservingUpscale => 3,
            _ => 1,
        };
        let bytes = HEADER + if mesh || style { GRID_BYTES } else { 0 };
        let rt = gpu::runtime(target.gpu());
        let kernel = pipeline(&rt, target.format(), group)?;
        let out = drawn::output(target, &kernel, image_grid::pixel_rect(roi, grid), grid)?;
        let mut w = UniformWriter::with_size(bytes);
        image_grid::image_coords(&mut w, 0, input, grid);
        if let Some(img) = &back {
            image_grid::image_coords(&mut w, 32, img, grid);
        }
        w.i32s(64, &image_grid::rect4(roi))
            .f32s(
                80,
                &[
                    origin.x as f32,
                    origin.y as f32,
                    size.x as f32,
                    size.y as f32,
                ],
            )
            .u32(96, kind as u32)
            .u32(100, params.store() as u32)
            .f32(104, params.scale as f32)
            .f32(108, params.time.as_seconds() as f32);
        for param in &self.def.params {
            if param.id >= 15 {
                continue;
            }
            let at = 112 + param.id as usize * 16;
            match param.kind {
                ParamKind::Point => {
                    let xy = point(p, param.id, origin, size);
                    w.f32s(at, &[xy.x as f32, xy.y as f32]);
                }
                ParamKind::Color => {
                    if let Some(Value::Color(c)) = p.value(param.id) {
                        w.f32s(at, &c.map(|v| v as f32));
                    }
                }
                _ => {
                    w.f32(at, p.f(param.id) as f32);
                }
            }
        }
        if mesh {
            // Row-major little-endian normalized forward displacements. Changing the
            // grid resolution resamples the authored field rather than reinterpreting it.
            let id = 4;
            if let Some(Value::Bytes(data)) = p.value(id)
                && data.len() >= 2
            {
                let cols = usize::from(data[0]);
                let rows = usize::from(data[1]);
                if (2..=32).contains(&cols)
                    && (2..=32).contains(&rows)
                    && data.len() == 2 + cols * rows * 8
                {
                    w.f32s(352, &[cols as f32, rows as f32]);
                    for (i, b) in data[2..].as_chunks::<4>().0.iter().enumerate() {
                        let n = f32::from_le_bytes(*b);
                        if n.is_finite() {
                            w.f32(HEADER + i * 4, n);
                        }
                    }
                }
            }
        }
        if style {
            let patch = self.style_patch(p, origin, size);
            let seeds = seeds(&patch);
            // Farther than this from all of them is outside the patch; pixels
            // are looked at in groups of 16 x 16.
            let diagonals = (0..SEEDS * (SEEDS - 1)).filter(|i| i % SEEDS < SEEDS - 1);
            let apart = diagonals.fold(0.0_f64, |most, i| {
                most.max(seeds[i].distance(seeds[i + SEEDS + 1]))
                    .max(seeds[i + 1].distance(seeds[i + SEEDS]))
            });
            w.f32(352, (apart + 12.0) as f32);
            for (i, point) in patch.into_iter().flatten().chain(seeds).enumerate() {
                w.f32s(HEADER + i * 8, &[point.x as f32, point.y as f32]);
            }
        }
        if matches!(kind, Kind::CcTiler | Kind::CcTilerShrunk) {
            w.f32s(352, &shrunk_size(p.f(1), size).map(|n| n as f32));
        }
        let offset = gpu::push_uniform(&rt, &w);
        let resources = [
            Resource::Uniform,
            Resource::View(&input.view),
            Resource::View(back.as_ref().map(|img| &img.view).unwrap_or(&input.view)),
            Resource::View(&out.view),
        ];
        let [w, h] = roi.size();
        let size = if style {
            // Its groups of pixels start at multiples of 16.
            [roi.x0, roi.y0].map(|v| v.rem_euclid(16) as u32)
        } else {
            [0; 2]
        };
        let size = [w + size[0], h + size[1]];
        drawn::run(target, &kernel, &resources, offset, &out, size);
        Ok(out)
    }
}

const GROUPS: [(&str, bae_gpu::Wgsl); 5] = [
    ("bae.effects/warp-grid", crate::wgsl!("mesh.wgsl")),
    ("bae.effects/warp-surface", crate::wgsl!("surface.wgsl")),
    ("bae.effects/warp-cc", crate::wgsl!("cc.wgsl")),
    ("bae.effects/warp-upscale", crate::wgsl!("upscale.wgsl")),
    ("bae.effects/warp-style", crate::wgsl!("patch.wgsl")),
];
fn pipeline(
    rt: &gpu::Runtime,
    format: wgpu::TextureFormat,
    group: usize,
) -> Result<Arc<gpu::Kernel>, RenderError> {
    static SOURCES: [std::sync::OnceLock<String>; GROUPS.len()] =
        [const { std::sync::OnceLock::new() }; GROUPS.len()];
    let (label, body) = GROUPS[group];
    let source = SOURCES[group].get_or_init(|| {
        let blend = if group == 1 {
            crate::wgsl!("../../../shaders/generated_blend.wgsl")
                .replace("bae_unpremultiply", "fx_unpremult")
        } else {
            String::new()
        };
        // Warp's styles look at their pixels in groups.
        let dispatch = if group == 4 {
            ""
        } else {
            crate::wgsl!("dispatch.wgsl").text()
        };
        [COMMON.text(), &blend, body.text(), dispatch]
            .concat()
            .replace(
                "GRID_FIELD",
                if group == 0 || group == 4 {
                    "grid: array<vec4f, 512>,"
                } else {
                    ""
                },
            )
    });
    let bytes = HEADER
        + if group == 0 || group == 4 {
            GRID_BYTES
        } else {
            0
        };
    let side = if group == 4 { 16 } else { 8 };
    image_grid::kernel_of(
        rt,
        format,
        label,
        &[bae_gpu::Wgsl::plain(source)],
        "main",
        bytes as u32,
        2,
        [side, side, 1],
    )
}
pub(crate) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    for group in 0..GROUPS.len() {
        pipeline(rt, format, group)?;
    }
    Ok(())
}
