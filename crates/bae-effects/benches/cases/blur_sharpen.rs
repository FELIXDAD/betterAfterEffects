use super::{Case, HD};
use bae_model::Value;

pub(super) fn at_size(out: &mut Vec<Case>, size: [u32; 2], tag: &str) {
    for b in [10.0, 25.0, 100.0, 300.0] {
        out.push(Case {
            name: format!("{tag} gaussian blurriness {b}"),
            match_name: "ADBE Gaussian Blur 2",
            params: vec![(1, Value::Float(b)), (3, Value::Bool(false))],
            size,
        });
    }
    for (r, n) in [(5.0, 1), (10.0, 3), (20.0, 3), (40.0, 3), (100.0, 3)] {
        out.push(Case {
            name: format!("{tag} fast box blur r{r} x{n}"),
            match_name: "ADBE Box Blur2",
            params: vec![(1, Value::Float(r)), (2, Value::Int(n))],
            size,
        });
    }
}

/// Glow and Drop Shadow as they are when applied.
pub(super) fn defaults(out: &mut Vec<Case>, size: [u32; 2], tag: &str) {
    for effect in ["ADBE Glo2", "ADBE Drop Shadow"] {
        out.push(Case {
            name: format!("{tag} {effect} as applied"),
            match_name: effect,
            params: vec![],
            size,
        });
    }
}

pub(super) fn spatial(out: &mut Vec<Case>) {
    for radius in [20., 400.] {
        out.push(Case {
            name: format!("1080p compound blur {radius}"),
            match_name: "ADBE Compound Blur",
            params: vec![(2, Value::Float(radius))],
            size: HD,
        });
    }
    for (effect, params) in [
        ("ADBE Motion Blur", vec![(2, Value::Float(100.0))]),
        ("ADBE Radial Blur", vec![(1, Value::Float(25.0))]),
        (
            "ADBE Unsharp Mask2",
            vec![(1, Value::Float(100.0)), (2, Value::Float(50.0))],
        ),
        (
            "ADBE Unsharp Mask2",
            vec![(1, Value::Float(100.0)), (2, Value::Float(3.0))],
        ),
        (
            "ADBE Unsharp Mask2",
            vec![(1, Value::Float(100.0)), (2, Value::Float(1.0))],
        ),
    ] {
        out.push(Case {
            name: format!("1080p {effect} {:?}", params.last().unwrap().1),
            match_name: effect,
            params,
            size: HD,
        });
    }
}
