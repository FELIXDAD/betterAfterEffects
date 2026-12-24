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
    let layer = || Value::PrimRef(bae_model::PrimPath::new("/comps/bench/layers/map").unwrap());
    for radius in [5., 12., 24., 40., 100., 500.] {
        for (name, map) in [("", false), (" by a map", true)] {
            let mut params = vec![(1, Value::Float(radius))];
            if map {
                params.push((10, layer()));
            }
            out.push(Case {
                name: format!("1080p camera lens blur {radius}{name}"),
                match_name: "ADBE Camera Lens Blur",
                params,
                size: HD,
            });
        }
    }
    for (name, params) in [
        ("channel blur 10, 20, 5", vec![(1, 10.), (2, 20.), (3, 5.)]),
        (
            "channel blur, all at 40",
            vec![(1, 40.), (2, 40.), (3, 40.), (4, 40.)],
        ),
    ] {
        out.push(Case {
            name: format!("1080p {name}"),
            match_name: "ADBE Channel Blur",
            params: params
                .into_iter()
                .map(|(id, v)| (id, Value::Float(v)))
                .collect(),
            size: HD,
        });
    }
    for (name, match_name, radius, threshold) in [
        ("bilateral 25", "ADBE Bilateral", 25., 3.),
        ("bilateral 5", "ADBE Bilateral", 5., 30.),
        ("smart blur 3", "ADBE Smart Blur", 3., 25.),
        ("smart blur 20", "ADBE Smart Blur", 20., 50.),
    ] {
        out.push(Case {
            name: format!("1080p {name}"),
            match_name,
            params: vec![(1, Value::Float(radius)), (2, Value::Float(threshold))],
            size: HD,
        });
    }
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
    ] {
        out.push(Case {
            name: format!("1080p {effect}"),
            match_name: effect,
            params,
            size: HD,
        });
    }
}
