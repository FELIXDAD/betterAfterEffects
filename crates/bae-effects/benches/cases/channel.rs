use super::{Case, HD};
use bae_model::Value;

pub(super) fn register(out: &mut Vec<Case>) {
    for radius in [20.0, 100.0, 1000.0] {
        out.push(Case {
            name: format!("1080p minimax r{radius}"),
            match_name: "ADBE Minimax",
            params: vec![(2, Value::Float(radius)), (3, Value::Int(2))],
            size: HD,
        });
    }
    // The dearest choice of each; the second layer is the same picture.
    for (name, match_name, choices) in [
        ("arithmetic", "ADBE Arithmetic", vec![(1, 13)]),
        ("blend color", "ADBE Blend", vec![(2, 2)]),
        ("calculations hue", "ADBE Calculations", vec![(12, 26)]),
        (
            "compound overlay",
            "ADBE Compound Arithmetic",
            vec![(2, 14)],
        ),
        (
            "combiner hue",
            "ADBE Channel Combiner",
            vec![(5, 12), (6, 6)],
        ),
        ("set channels", "ADBE Set Channels", vec![(2, 6), (4, 7)]),
        ("matting", "ADBE Remove Color Matting", vec![]),
    ] {
        let mut params: Vec<_> = choices
            .into_iter()
            .map(|(id, choice)| (id, Value::Int(choice)))
            .collect();
        if match_name == "ADBE Calculations" {
            params.push((8, Value::Float(0.7)));
        }
        out.push(Case {
            name: format!("1080p {name}"),
            match_name,
            params,
            size: HD,
        });
    }
}
