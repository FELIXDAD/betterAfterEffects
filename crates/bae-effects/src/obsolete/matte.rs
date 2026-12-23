//! Refine Matte's first controls drive the second's.
use super::*;
use crate::catalog::DefBuilder;

pub(super) fn register(target: &Builtin, out: &mut Vec<Builtin>) {
    let fx = match target.info.match_name.as_str() {
        "ADBE RefineMatte2" => refine(target),
        _ => return,
    };
    out.push(fx);
}

fn refine(target: &Builtin) -> Builtin {
    let mut alias = Definition::inherit(
        target,
        "ADBE RefineMatte",
        "refine-key-legacy",
        "Refine Matte",
        "调整遮罩",
    );
    let mut b = DefBuilder::new("ADBE RefineMatte", "Refine Matte", "Obsolete");
    b = b.slider(5, "Smooth", "平滑", 2., [0., 1000.], [0., 1000.], 2, "none");
    b = b.slider(
        6,
        "Feather",
        "羽化",
        20.,
        [0., 100.],
        [0., 100.],
        2,
        "percent",
    );
    b = b.slider(
        15,
        "Choke",
        "阻塞",
        0.,
        [-100., 100.],
        [-100., 100.],
        2,
        "percent",
    );
    b = b.slider(
        16,
        "Reduce Chatter",
        "减少震颤",
        50.,
        [0., 100.],
        [0., 100.],
        2,
        "percent",
    );
    b = b.checkbox(8, "Use Motion Blur", "使用运动模糊", true);
    b.push(17, "Motion Blur", "运动模糊", ParamKind::GroupStart, None);
    b = b.slider(
        9,
        "Samples Per Frame",
        "每帧样本",
        8.,
        [2., 128.],
        [2., 128.],
        2,
        "none",
    );
    b = b.slider(
        10,
        "Shutter Angle",
        "快门角度",
        180.,
        [1., 720.],
        [1., 720.],
        2,
        "none",
    );
    b = b.checkbox(14, "Higher Quality", "较高品质", false);
    b.push(18, "Higher Quality", "较高品质", ParamKind::GroupEnd, None);
    b = b.checkbox(11, "Decontaminate Edge Colors", "净化边缘颜色", true);
    b.push(19, "Decontamination", "净化", ParamKind::GroupStart, None);
    b = b.slider(
        22,
        "Amount",
        "数量",
        100.,
        [0., 100.],
        [0., 100.],
        2,
        "percent",
    );
    b = b.checkbox(12, "Extend Where Smoothed", "扩展平滑的地方", false);
    b = b.slider(
        2,
        "Increase Radius",
        "增大半径",
        0.,
        [0., 80.],
        [0., 80.],
        2,
        "none",
    );
    b = b.checkbox(20, "View Map", "查看地图", false);
    b.push(21, "View Map", "查看地图", ParamKind::GroupEnd, None);
    (alias.def, alias.info.param_names_zh) = b.build();
    alias.info.param_options_zh.clear();

    alias.finish(target, Some(map_refine))
}

fn map_refine(p: Params<'_>) -> Translation<'_> {
    // Both generations share the decontamination and shutter controls.
    Translation::patch(
        p,
        [
            (24, Some(Value::Bool(false))),
            (27, Some(Value::Float(p.f(5)))),
            (36, Some(Value::Float(p.f(6)))),
            (33, Some(Value::Float(-p.f(15)))),
            (35, Some(Value::Int(if p.f(16) > 0. { 3 } else { 1 }))),
            (29, Some(Value::Float(p.f(16)))),
            (8, Some(Value::Bool(p.b(8)))),
        ],
    )
}
