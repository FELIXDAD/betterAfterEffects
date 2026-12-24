//! Legacy blur, transform, matte and fill controls.
use super::*;
use crate::catalog::DefBuilder;

pub(super) fn register(target: &Builtin, out: &mut Vec<Builtin>) {
    let alias = match target.info.match_name.as_str() {
        "ADBE Box Blur2" => fast_blur(target),
        "ADBE Unsharp Mask2" => {
            let mut a = Definition::inherit(
                target,
                "ADBE Unsharp Mask",
                "unsharp-mask-legacy",
                "Unsharp Mask",
                "钝化蒙版",
            );
            if let ParamKind::Slider {
                valid_max,
                slider_max,
                precision,
                ..
            } = &mut a.param(3).kind
            {
                *valid_max = 255.;
                *slider_max = 255.;
                *precision = 0;
            }
            a.finish(
                target,
                Some(|p| Translation::patch(p, [(3, Some(Value::Float(p.f(3) / 255.)))])),
            )
        }
        "ADBE Set Matte3" => Definition::inherit(
            target,
            "ADBE Set Matte2",
            "set-matte-legacy",
            "Set Matte",
            "设置遮罩",
        )
        .finish(target, None),
        "ADBE Geometry2" => {
            let mut a = Definition::inherit(
                target,
                "ADBE Geometry",
                "transform-legacy",
                "Transform",
                "变换",
            );
            a.param(11).default = Some(Value::Bool(false));
            a.finish(
                target,
                Some(|p| Translation::patch(p, [(11, Some(Value::Bool(p.b(11))))])),
            )
        }
        "ADBE Fill" => {
            let mut a = Definition::inherit(
                target,
                "ADBE PSL Solid Fill",
                "ps-solid-fill",
                "Photoshop Solid Fill",
                "Photoshop 纯色填充",
            );
            let mut b = DefBuilder::new(&a.def.match_name, &a.def.name, "Obsolete");
            b.push(
                1,
                "Color",
                "颜色",
                ParamKind::Color,
                Some(Value::Color([0., 0., 1., 1.])),
            );
            (a.def, a.info.param_names_zh) = b.build();
            a.finish(
                target,
                Some(|p| Translation::replace([(2, p.value(1).unwrap().clone())])),
            )
        }
        _ => return,
    };
    out.push(alias);
}

/// The radius and number of the boxes a blurriness is, measured in AE 26.2.1
/// from a point at 32 bpc: the kernels are within 0.3 % of their area from 2.75
/// up, within 1 % below, where AE has fewer boxes.
fn fast_blur_boxes(blurriness: f64) -> (f64, i64) {
    let (passes, radii): (i64, [(f64, f64); 5]) = match blurriness {
        b if b <= 1. => {
            let radii = [
                (0., 0.),
                (0.2, 0.105),
                (0.5, 0.28),
                (0.75, 0.405),
                (1., 0.505),
            ];
            (1, radii)
        }
        b if b <= 2. => {
            let radii = [
                (1., 0.2),
                (1.25, 0.31),
                (1.5, 0.44),
                (1.75, 0.6),
                (2., 0.805),
            ];
            (2, radii)
        }
        b if b < 2.75 => {
            let radii = [
                (2., 0.38),
                (2.25, 0.525),
                (2.5, 0.74),
                (2.75, 1.014),
                (3., 1.106),
            ];
            (3, radii)
        }
        b => return (0.36875 * b, 3),
    };
    let next = radii.partition_point(|&(b, _)| b < blurriness).clamp(1, 4);
    let ((b0, r0), (b1, r1)) = (radii[next - 1], radii[next]);
    (
        r0 + (r1 - r0) * (blurriness.max(b0) - b0) / (b1 - b0),
        passes,
    )
}

fn fast_blur(target: &Builtin) -> Builtin {
    let mut a = Definition::inherit(
        target,
        "ADBE Fast Blur",
        "fast-blur-legacy",
        "Fast Blur (Legacy)",
        "快速模糊（旧版）",
    );
    (a.def, a.info.param_names_zh) = DefBuilder::new(&a.def.match_name, &a.def.name, "Obsolete")
        .slider(
            1,
            "Blurriness",
            "模糊度",
            0.,
            [0., 30000.],
            [0., 50.],
            1,
            "pixels",
        )
        .popup(
            2,
            "Blur Dimensions",
            "模糊方向",
            1,
            &["Horizontal and Vertical", "Horizontal", "Vertical"],
        )
        .checkbox(3, "Repeat Edge Pixels", "重复边缘像素", true)
        .build();
    for (id, _) in &mut a.info.param_options_zh {
        if *id == 3 {
            *id = 2;
        }
    }
    a.finish(
        target,
        Some(|p| {
            let (radius, passes) = fast_blur_boxes(p.f(1));
            Translation::replace([
                (1, Value::Float(radius)),
                (2, Value::Int(passes)),
                (3, Value::Int(p.popup(2))),
                (4, Value::Bool(p.b(3))),
            ])
        }),
    )
}
