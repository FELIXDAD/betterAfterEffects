//! Advanced Spill Suppressor (`ADBE Spill2`). Standard looks at the whole layer to
//! tell a green screen from a blue one.
use std::sync::Arc;

use bae_gpu::wgpu;
use bae_model::{EffectDef, ParamKind, Value};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};

use crate::effects::{
    color::auto::linked_color,
    image_grid,
    sampled::{STORE, Shader},
};
use crate::params::Params;
use crate::{Builtin, EffectTarget, TargetEffect, catalog::DefBuilder, gpu, rust_builtin};

static SHADER: Shader = Shader {
    label: "bae.effects.spill",
    source: &[
        bae_gpu::wgsl!("../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("spill.wgsl"),
    ],
};

const SUPPRESSION: u32 = 1001;
/// Where the shader finds it.
const SLOT: usize = 200;

pub(super) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    SHADER.kernel(rt, format).map(|_| ())
}

pub(super) fn builtin() -> Builtin {
    let percent = |b: DefBuilder, id, name, zh, start| {
        let range = [0., 100.];
        b.slider(id, name, zh, start, range, range, 1, "none")
    };
    let b = DefBuilder::new("ADBE Spill2", "Advanced Spill Suppressor", "Keying");
    let b = b.popup(1, "Method", "方法", 1, &["Standard", "Ultra"]);
    let mut b = percent(b, SUPPRESSION, "Suppression", "抑制", 100.);
    b.push(2, "Ultra Settings", "极致设置", ParamKind::GroupStart, None);
    let green = Some(Value::Color([0., 1., 0., 1.]));
    b.push(3, "Key Color", "抠像颜色", ParamKind::Color, green);
    for (id, name, zh, start) in [
        (4, "Tolerance", "容差", 50.),
        (5, "Desaturate", "降低饱和度", 50.),
        (6, "Spill Range", "溢出范围", 50.),
        (7, "Spill Color Correction", "溢出颜色校正", 50.),
        (8, "Luma Correction", "亮度校正", 0.),
    ] {
        b = percent(b, id, name, zh, start);
    }
    b.push(9, "Ultra Settings", "极致设置", ParamKind::GroupEnd, None);
    let (def, names) = b.build();
    let mut fx = rust_builtin(
        (Arc::new(Spill { def }), names),
        "advanced-spill-suppressor",
        "Advanced Spill Suppressor",
        &["高级溢出抑制器"],
    );
    fx.info.param_options_zh = vec![(1, ["标准", "极致"].map(String::from).to_vec())];
    fx
}

struct Spill {
    def: EffectDef,
}

impl Effect for Spill {
    fn def(&self) -> &EffectDef {
        &self.def
    }
    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        match roi.is_empty() || Params::new(&self.def, p).popup(1) == 2 {
            true => roi,
            false => roi.union(&image_grid::layer_rect(p)),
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

impl TargetEffect for Spill {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let v = Params::new(&self.def, p);
        let amount = v.f(SUPPRESSION) * 0.01;
        if roi.is_empty() || amount <= 0. {
            return Ok(input.clone());
        }
        // (1 is the average.)
        let all = match v.popup(1) {
            2 => None,
            _ => Some(linked_color(target, input, 1, 0.)?),
        };
        let aux = [all.as_ref()];
        SHADER.dispatch_at("main", target, v, roi, input, aux, [0, 0], |u, header| {
            u.f32(header + SLOT * 16, amount as f32)
                .u32(STORE, p.store() as u32);
        })
    }
}
