//! Smear (`ADBE SCHMEAR`) and Reshape (`ADBE RESHAPE`): what is inside one mask goes to
//! another place or shape and pulls what is around it along, up to a boundary mask.

use std::sync::Arc;

use bae_gpu::wgpu;
use bae_model::{EffectDef, ParamKind, Value};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError, effect::MaskSelect,
};

use crate::{Builtin, EffectTarget, TargetEffect, catalog::DefBuilder, gpu, rust_builtin};

const ELASTICITY: &[&str] = &[
    "Stiff",
    "Less Stiff",
    "Below Normal",
    "Normal",
    "Absolutely Normal",
    "Above Average",
    "Loose",
    "Liquid",
    "Super Fluid",
];
const ELASTICITY_ZH: &[&str] = &[
    "生硬",
    "不那么生硬",
    "标准以下",
    "正常",
    "绝对正常",
    "平均以上",
    "松散",
    "液体",
    "超级流体",
];
const METHOD: &[&str] = &["Discrete", "Linear", "Smooth"];
const METHOD_ZH: &[&str] = &["分离", "线性", "平滑"];

pub(super) fn prewarm(_: &gpu::Runtime, _: wgpu::TextureFormat) -> Result<(), RenderError> {
    Ok(())
}

fn masks(mut b: DefBuilder, names: &[(u32, &str, &str)]) -> DefBuilder {
    for (id, name, zh) in names {
        b.push(*id, name, zh, ParamKind::Path, None);
        b = b.static_param();
    }
    b
}

fn percent(b: DefBuilder, id: u32) -> DefBuilder {
    let (valid, slider) = ([0.0, 100.0], [0.0, 100.0]);
    b.slider(id, "Percent", "百分比", 0.0, valid, slider, 1, "percent")
}

pub(super) fn smear() -> Builtin {
    let b = DefBuilder::new("ADBE SCHMEAR", "Smear", "Distort");
    let mut b = masks(
        b,
        &[
            (1, "Source Mask", "源蒙版"),
            (2, "Boundary Mask", "边界蒙版"),
        ],
    );
    let place = Some(Value::Vec2([0.55, 0.5]));
    b.push(3, "Mask Offset", "蒙版位移", ParamKind::Point, place);
    b.relative_last();
    b.push(
        4,
        "Mask Rotation",
        "蒙版旋转",
        ParamKind::Angle,
        Some(Value::Float(0.0)),
    );
    let b = b.slider(
        5,
        "Mask Scale",
        "蒙版缩放",
        1.0,
        [0.100006, 2.0],
        [0.1, 2.0],
        3,
        "none",
    );
    let b = percent(b, 6)
        .popup(7, "Elasticity", "弹性", 1, ELASTICITY)
        .popup(8, "Interpolation Method", "计算密度", 2, METHOD);
    entry(b, "smear", "漩涡条纹", [7, 8])
}

pub(super) fn reshape() -> Builtin {
    let b = DefBuilder::new("ADBE RESHAPE", "Reshape", "Distort");
    let b = masks(
        b,
        &[
            (1, "Source Mask", "源蒙版"),
            (2, "Destination Mask", "目标蒙版"),
            (3, "Boundary Mask", "边界蒙版"),
        ],
    );
    let mut b = percent(b, 4).popup(5, "Elasticity", "弹性", 1, ELASTICITY);
    b.push(
        6,
        "Correspondence Points",
        "对应点",
        ParamKind::ArbitraryData,
        None,
    );
    let b = b.popup(9, "Interpolation Method", "计算密度", 1, METHOD);
    entry(b, "reshape", "改变形状", [5, 9])
}

fn entry(b: DefBuilder, id: &'static str, zh: &'static str, menus: [u32; 2]) -> Builtin {
    let (def, labels) = b.build();
    let mut item = rust_builtin((Arc::new(Elastic { def }), labels), id, zh, &["变形"]);
    let texts = |all: &[&str]| all.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    item.info.param_options_zh = vec![
        (menus[0], texts(ELASTICITY_ZH)),
        (menus[1], texts(METHOD_ZH)),
    ];
    item
}

struct Elastic {
    def: EffectDef,
}

impl Effect for Elastic {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn path_dependencies(&self, _: &EffectParams<'_>) -> Option<MaskSelect> {
        Some(MaskSelect::All)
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

impl TargetEffect for Elastic {
    fn encode(
        &self,
        _: &mut dyn EffectTarget,
        _: &EffectParams<'_>,
        input: &GpuImage,
        _: IRect,
    ) -> Result<GpuImage, RenderError> {
        Ok(input.clone())
    }
}
