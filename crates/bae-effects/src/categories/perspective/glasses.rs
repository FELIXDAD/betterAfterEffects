//! AE's 3D Glasses (`ADBE 3D Glasses2`, Perspective): a left and a right view
//! combined for stereo viewing (side by side, over under, interlaced,
//! difference, anaglyphs). The stereo 3D rig's output comp uses it. Its
//! colours are measured from AE 26.2.1. Without a view it draws nothing.

use crate::{
    Builtin,
    catalog::DefBuilder,
    effects::image_grid,
    effects::sampled::{Sampled, Shader},
    gpu,
    params::Params,
    rust_builtin,
};
use bae_gpu::wgpu;
use bae_render::{IRect, RenderError};
use std::sync::Arc;

pub(crate) static SHADER: Shader = Shader {
    label: "bae.effects.perspective.3d_glasses",
    source: &[
        bae_gpu::wgsl!("../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("glasses.wgsl"),
    ],
};

pub(super) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    SHADER.kernel(rt, format)?;
    Ok(())
}

/// The views are read over the whole layer (the halves are squeezed).
fn whole_layer(p: Params<'_>, roi: IRect) -> IRect {
    roi.union(&image_grid::layer_rect(p.p))
}

/// AE's 3D View menu (with its separators).
pub(crate) const VIEWS: [&str; 12] = [
    "Stereo Pair (Side by Side)",
    "Over Under",
    "Interlace Upper L Lower R",
    "Difference",
    "(-",
    "Red Green LR",
    "Red Blue LR",
    "(-",
    "Balanced Red Green LR",
    "Balanced Red Blue LR",
    "(-",
    "Balanced Colored Red Blue",
];

pub(super) fn builtin() -> Builtin {
    let (def, labels) = DefBuilder::new("ADBE 3D Glasses2", "3D Glasses", "Perspective")
        .layer(1, "Left View", "左视图")
        .layer(2, "Right View", "右视图")
        .slider(
            3,
            "Scene Convergence",
            "场景融合",
            0.0,
            [-32768.0, 32768.0],
            [-100.0, 100.0],
            1,
            "none",
        )
        .slider(
            7,
            "Vertical Alignment",
            "垂直对齐",
            0.0,
            [-32768.0, 32768.0],
            [-100.0, 100.0],
            1,
            "none",
        )
        .popup(8, "Units", "单位", 1, &["Pixels", "% of Source"])
        .checkbox(4, "Swap Left-Right", "左右互换", false)
        .popup(5, "3D View", "3D 视图", 1, &VIEWS)
        .slider(
            6,
            "Balance",
            "平衡",
            8.0,
            [0.0, 50.0],
            [0.0, 50.0],
            1,
            "none",
        )
        .build();
    rust_builtin(
        (
            Arc::new(Sampled {
                lights: None,
                def,
                shader: &SHADER,
                mode: 0,
                inputs: &[(1, false), (2, false)],
                read: whole_layer,
                bounds: whole_layer,
            }),
            labels,
        ),
        "3d-glasses",
        "3D 眼镜",
        &["3D Glasses", "stereo", "anaglyph", "立体", "透视"],
    )
}
