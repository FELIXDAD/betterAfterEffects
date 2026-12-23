use super::Case;
mod blur_sharpen;
mod channel;
mod color;
mod distort;
mod generate;
mod matte;
mod noise_grain;
mod perspective;
mod stylize;
mod time;

const HD: [u32; 2] = [1920, 1080];

pub(super) fn all() -> Vec<Case> {
    let mut cases = Vec::new();
    for (size, tag) in [([3840, 2160], "4K"), (HD, "1080p")] {
        blur_sharpen::at_size(&mut cases, size, tag);
        blur_sharpen::defaults(&mut cases, size, tag);
        color::at_size(&mut cases, size, tag);
    }
    generate::register(&mut cases);
    noise_grain::register(&mut cases);
    blur_sharpen::spatial(&mut cases);
    stylize::glow(&mut cases);
    perspective::register(&mut cases);
    stylize::mosaic(&mut cases);
    channel::register(&mut cases);
    matte::register(&mut cases);
    color::shadow_highlight(&mut cases);
    distort::register(&mut cases);
    time::register(&mut cases);
    for (name, params) in [
        (
            "1080p block dissolve 1px soft",
            vec![(1, bae_model::Value::Float(50.))],
        ),
        (
            "1080p block dissolve 8px soft",
            vec![
                (1, bae_model::Value::Float(50.)),
                (2, bae_model::Value::Float(8.)),
                (3, bae_model::Value::Float(8.)),
            ],
        ),
        (
            "1080p block dissolve 1px feather 4",
            vec![
                (1, bae_model::Value::Float(50.)),
                (4, bae_model::Value::Float(4.)),
                (5, bae_model::Value::Bool(false)),
            ],
        ),
        (
            "1080p block dissolve 1px feather 40",
            vec![
                (1, bae_model::Value::Float(50.)),
                (4, bae_model::Value::Float(40.)),
                (5, bae_model::Value::Bool(false)),
            ],
        ),
        (
            "1080p block dissolve 8px feather 20",
            vec![
                (1, bae_model::Value::Float(50.)),
                (2, bae_model::Value::Float(8.)),
                (3, bae_model::Value::Float(8.)),
                (4, bae_model::Value::Float(20.)),
                (5, bae_model::Value::Bool(false)),
            ],
        ),
    ] {
        cases.push(Case {
            name: name.to_owned(),
            match_name: "ADBE Block Dissolve",
            params,
            size: HD,
        });
    }
    cases.push(Case {
        name: "CC Particle World 50k 1080p".to_owned(),
        match_name: "CC Particle World",
        params: vec![(4, bae_model::Value::Float(50.))],
        size: HD,
    });
    cases
}
