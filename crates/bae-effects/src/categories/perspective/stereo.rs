//! AE's Stereo 3D Controls (`ADBE Stereo 3D Controls`): the parameters the
//! stereo 3D rig's eye cameras read by expression (Layer > Camera > Create
//! Stereo 3D Rig puts it on the rig's Stereo 3D Controls layer). It draws
//! nothing.

use crate::categories::controls::Control;
use crate::{Builtin, catalog::DefBuilder, rust_builtin};
use bae_model::ParamKind;
use std::sync::Arc;

pub(super) fn builtin() -> Builtin {
    let mut b = DefBuilder::new(
        "ADBE Stereo 3D Controls",
        "Stereo 3D Controls",
        "Perspective",
    );
    b.push(
        1,
        "Camera Separation",
        "摄像机分离",
        ParamKind::GroupStart,
        None,
    );
    b = b
        .popup(
            2,
            "Configuration",
            "配置",
            1,
            &["Center", "Left Hero", "Right Hero"],
        )
        .slider(
            3,
            "Stereo Scene Depth",
            "立体场景深度",
            3.0,
            [0.0, 100.0],
            [0.0, 100.0],
            1,
            "percent",
        );
    b.push(4, "", "", ParamKind::GroupEnd, None);
    b.push(
        5,
        "Convergence Options",
        "聚合选项",
        ParamKind::GroupStart,
        None,
    );
    b = b
        .checkbox(6, "Converge Cameras", "聚合摄像机", false)
        .popup(
            7,
            "Converge To",
            "聚合到",
            2,
            &[
                "Camera Position",
                "Camera Point of Interest",
                "Focus Distance",
            ],
        )
        .slider(
            8,
            "Convergence Z Offset",
            "聚合 Z 偏移",
            0.0,
            [-50000.0, 50000.0],
            [-1000.0, 1000.0],
            1,
            "none",
        );
    b.push(9, "", "", ParamKind::GroupEnd, None);
    let (def, labels) = b.build();
    rust_builtin(
        (Arc::new(Control(def)), labels),
        "stereo-3d-controls",
        "立体 3D 控件",
        &["Stereo 3D Controls", "stereo", "立体"],
    )
}
