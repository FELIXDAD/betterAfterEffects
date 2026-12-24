//! AE's Color Key and Luma Key (Obsolete), as AE 26.2.1 renders them at 8, 16
//! and 32 bpc: a pixel stays or goes, by how far its colour is from the key
//! colour (in red, green and blue together) or by its luma (0.3, 0.59, 0.11),
//! in whole steps, Tolerance counting for the two types that compare. Edge Thin takes the
//! least (or the most, below 0) in a square around each pixel, Edge Feather is
//! the oldest effects' ([`blur::plan_feather`]) over one pixel more than it says,
//! of what is on the layer. The layer's own alpha is multiplied in last.

use std::sync::Arc;

use bae_gpu::wgpu;
use bae_model::{EffectDef, ParamKind, Value};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};

use crate::blur;
use crate::catalog::DefBuilder;
use crate::common::{STORED, premultiplied};
use crate::effects::image_grid;
use crate::effects::morphology::{self, Extremum};
use crate::gpu::{self, Binding, Kernel, KernelKey, KernelSource, Resource, UniformWriter};
use crate::params::Params;
use crate::target::{EffectTarget, TargetEffect, in_texel_space};
use crate::{Builtin, rust_builtin};

const LABEL: &str = "bae.effects.old_keys";
const UNIFORM_SIZE: usize = 96;

pub(super) fn builtins() -> [Builtin; 2] {
    [color(), luma()]
}

fn color() -> Builtin {
    let mut b = DefBuilder::new("ADBE Color Key", "Color Key", "Obsolete");
    let blue = Some(Value::Color([0., 0., 1., 1.]));
    b.push(1, "Key Color", "主色", ParamKind::Color, blue);
    let range = [0., 255.];
    let b = b.slider(
        2,
        "Color Tolerance",
        "颜色容差",
        0.,
        range,
        range,
        2,
        "none",
    );
    let (def, names) = edges(b, 3).build();
    let key = Key {
        def,
        luma: false,
        edges: 3,
    };
    rust_builtin(
        (Arc::new(key), names),
        "color-key-legacy",
        "颜色键",
        &["color key", "颜色键"],
    )
}

fn luma() -> Builtin {
    let types = [
        "Key Out Brighter",
        "Key Out Darker",
        "Key Out Similar",
        "Key Out Dissimilar",
    ];
    let range = [0., 255.];
    let b = DefBuilder::new("ADBE Luma Key", "Luma Key", "Obsolete")
        .popup(1, "Key Type", "键控类型", 2, &types)
        .slider(2, "Threshold", "阈值", 0., range, range, 2, "none")
        .slider(3, "Tolerance", "容差", 0., range, range, 2, "none");
    let (def, names) = edges(b, 4).build();
    let key = Key {
        def,
        luma: true,
        edges: 4,
    };
    let mut fx = rust_builtin(
        (Arc::new(key), names),
        "luma-key-legacy",
        "亮度键",
        &["luma key", "亮度键"],
    );
    let types = [
        "抠出较亮区域",
        "抠出较暗区域",
        "抠出亮度相似的区域",
        "抠出亮度不同的区域",
    ];
    fx.info.param_options_zh = vec![(1, types.map(String::from).to_vec())];
    fx
}

/// Edge Thin and Edge Feather, the parameters `id` and the next.
fn edges(b: DefBuilder, id: u32) -> DefBuilder {
    let (thin, feather) = ([-5., 5.], [0., 100.]);
    b.slider(id, "Edge Thin", "薄化边缘", 0., thin, thin, 2, "none")
        .slider(
            id + 1,
            "Edge Feather",
            "羽化边缘",
            0.,
            feather,
            feather,
            2,
            "none",
        )
}

struct Key {
    def: EffectDef,
    luma: bool,
    /// Edge Thin's id, Edge Feather's is the next.
    edges: u32,
}

impl Key {
    /// Edge Thin in render pixels, and how far Edge Feather reaches: 0 for none.
    fn edges(&self, params: &EffectParams<'_>) -> (i32, f64) {
        let p = Params::new(&self.def, params);
        let feather = p.f(self.edges + 1).max(0.0) * params.scale;
        (
            (p.f(self.edges) * params.scale).round() as i32,
            if feather > 1e-3 { feather + 1.0 } else { 0.0 },
        )
    }
}

/// What is gone, counted from `above` on and below `below`: the square of the
/// distance to the key colour, or a hundred times the luma.
struct Limits {
    above: u32,
    below: u32,
    both: bool,
}

impl Limits {
    fn new(luma: bool, p: Params<'_>, step: f64) -> Self {
        // (Sliders have two decimals; the last digits of a product are not theirs.)
        let exact = |v: f64| (v * 1e6).round() / 1e6;
        let from_above = |v: f64| (exact(v).floor() + 1.0) as u32;
        let up_to = |v: f64| exact(v).ceil() as u32;
        let (never_above, never_below) = (u32::MAX, 0);
        if !luma {
            return Self {
                above: never_above,
                below: from_above((p.f(2) * step).powi(2)),
                both: false,
            };
        }
        let [threshold, tolerance] = [p.f(2), p.f(3)].map(|v| 100.0 * step * v);
        let [least, most] = [threshold - tolerance, threshold + tolerance];
        let (above, below, both) = match p.popup(1) {
            1 => (from_above(threshold), never_below, false),
            2 => (never_above, up_to(threshold), false),
            3 => (from_above(least), up_to(most), true),
            _ => (from_above(most), up_to(least), false),
        };
        Self { above, below, both }
    }
}

impl Effect for Key {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn input_roi(&self, params: &EffectParams<'_>, roi: IRect) -> IRect {
        let (thin, reach) = self.edges(params);
        let read = match reach > 0.0 {
            true => blur::plan_feather(roi, reach, roi).read,
            false => roi,
        };
        read.inflate(thin.abs())
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(ctx, params, input, roi)
    }
}

impl TargetEffect for Key {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        in_texel_space(target, params, input, roi, |target, input, roi| {
            self.encode_texels(target, params, input, roi)
        })
    }
}

impl Key {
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
        // AE counts in 255 steps at 8 bpc, else in 32768.
        let eight = !params.float && !params.sixteen_bpc;
        let steps: u32 = if eight { 255 } else { 32768 };
        let mut color = [0; 3];
        if let Some(Value::Color([r, g, b, _])) = p.value(1) {
            color = [r, g, b].map(|v| (v.clamp(0.0, 1.0) * f64::from(steps)).round() as u32);
        }
        let limits = Limits::new(self.luma, p, f64::from(steps) / 255.0);
        let (thin, reach) = self.edges(params);
        let input = premultiplied(target, input)?;
        let rt = gpu::runtime(target.gpu());
        let draw = |target: &mut dyn EffectTarget,
                    entry: &'static str,
                    stays: &GpuImage,
                    rect: IRect|
         -> Result<GpuImage, RenderError> {
            let out = target.allocate(rect, input.pixel_scale)?;
            let mut u = UniformWriter::with_size(UNIFORM_SIZE);
            u.i32s(0, &image_grid::rect4(input.rect))
                .i32s(16, &image_grid::rect4(stays.rect))
                .i32s(32, &image_grid::rect4(rect))
                .u32(48, color[0])
                .u32(52, color[1])
                .u32(56, color[2])
                .u32(60, steps)
                .u32(64, limits.above)
                .u32(68, limits.below)
                .u32(72, u32::from(limits.both))
                .u32(76, u32::from(self.luma))
                .u32(80, params.store() as u32);
            let kernel = kernel(&rt, target.format(), entry)?;
            let offset = gpu::push_uniform(&rt, &u);
            let group = rt.bind_group(
                &kernel,
                &[
                    Resource::Uniform,
                    Resource::View(&input.view),
                    Resource::View(&stays.view),
                    Resource::View(&out.view),
                ],
            );
            let pass = target.compute_pass();
            gpu::dispatch(pass, &kernel, &group, &[offset], rect.size());
            Ok(out)
        };
        if thin == 0 && reach == 0.0 {
            return draw(target, "keyed", &input, roi);
        }
        let read = match reach > 0.0 {
            true => blur::plan_feather(input.rect, reach, roi)
                .read
                .intersect(&input.rect),
            false => roi,
        };
        let around = read.inflate(thin.abs()).intersect(&input.rect);
        let mut stays = draw(target, "matte", &input, around)?;
        if thin != 0 {
            let op = match thin > 0 {
                true => Extremum::Min(thin),
                false => Extremum::Max(-thin),
            };
            // It works on images placed in layer pixels.
            let grid = image_grid::grid_scale(params, &input);
            let place = |image: &mut GpuImage, rect: IRect, scale: f64| {
                (image.rect, image.pixel_scale) = (rect, scale);
            };
            place(&mut stays, image_grid::pixel_rect(around, grid), grid);
            stays = morphology::filter_alpha(target, params, &stays, read, &[op])?;
            place(&mut stays, read, 1.0);
        }
        if reach == 0.0 {
            return draw(target, "by_alpha", &stays, roi);
        }
        let grey = draw(target, "grey", &stays, read)?;
        let soft = blur::plan_feather(read, reach, roi).encode(target, &grey)?;
        draw(target, "by_grey", &soft, roi)
    }
}

fn kernel(
    rt: &gpu::Runtime,
    format: wgpu::TextureFormat,
    entry: &'static str,
) -> Result<Arc<Kernel>, RenderError> {
    let key = KernelKey {
        owner: LABEL.into(),
        entry: entry.into(),
        variant: gpu::format_key(format),
    };
    rt.kernel(&key, || {
        Ok(KernelSource {
            label: LABEL,
            wgsl: [STORED, bae_gpu::wgsl!("keys.wgsl")]
                .concat()
                .replace("WORKING_FORMAT", blur::format_name(format)?),
            entry,
            bindings: vec![
                (0, Binding::Uniform(UNIFORM_SIZE as u32)),
                (1, Binding::Texture),
                (2, Binding::Texture),
                (3, Binding::Storage(format)),
            ],
            workgroup: [8, 8, 1],
        })
    })
}

pub(super) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    for entry in ["keyed", "matte", "grey", "by_alpha", "by_grey"] {
        kernel(rt, format, entry)?;
    }
    morphology::prewarm(rt, format)?;
    blur::prewarm(rt, format)
}
