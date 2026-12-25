//! Effects are reused across times by default (`Effect::varies_with_time`
//! is false: the layered preview cache draws an effect once for every time
//! its parameters and inputs stay the same). An effect that reads the time
//! itself must say so, or it would show a stale picture. This test lists
//! every source file that reads a time field and fails on one nobody has
//! looked at: add it to the right list below (and, if its effect uses the
//! time itself, override `varies_with_time`).

use std::path::Path;

/// Effects whose `varies_with_time` says they use the time, and their helpers.
const DECLARED: &[&str] = &[
    "categories/color/deflicker.rs",
    "categories/distort/cc.rs",
    "categories/distort/rolling.rs",
    "categories/distort/warp.rs",
    "categories/generate/native/waves.rs",
    "categories/generate/strokes/paint_strokes.rs",
    "categories/generate/strokes/scribble.rs",
    "categories/generate/strokes/write_on.rs",
    "categories/keying/cleanup.rs",
    "categories/keying/keyer/mod.rs",
    "categories/matte/roto.rs",
    "categories/matte/roto/chain.rs",
    "categories/noise_grain/grain/mod.rs",
    "categories/simulation/particles/balls.rs",
    "categories/simulation/particles/emission.rs",
    "categories/simulation/particles/foam.rs",
    "categories/simulation/particles/glue.rs",
    "categories/simulation/particles/mod.rs",
    "categories/simulation/particles/pieces.rs",
    "categories/simulation/particles/playground.rs",
    "categories/simulation/particles/shatter.rs",
    "categories/simulation/particles/surface.rs",
    "categories/simulation/particles/wave_world.rs",
    "categories/text/glyphs/format.rs",
    "categories/transition/layer_wipes/mod.rs",
    "effects/audio_visual/geometry.rs",
    "effects/color/temporal_stats.rs",
    // Wave Warp and Ripple (the family's other effects do not).
    "effects/distort/mod.rs",
    "effects/temporal/mod.rs",
    "effects/temporal/timewarp.rs",
    "obsolete/lightning.rs",
];

/// Read the time only to read another layer at the current time (that
/// layer's picture is part of the key).
const CURRENT_TIME_LAYERS: &[&str] = &[
    "categories/channel_3d.rs",
    "categories/layer_styles/native.rs",
    "effects/color/colorama.rs",
    "effects/layer_input.rs",
];

/// Pass the time to shaders that never read it.
const UNREAD: &[&str] = &["effects/distort/warps/mod.rs", "effects/sampled.rs"];

/// Parameter samples looked up by their own times (hashed into the key).
const SAMPLES: &[&str] = &["params.rs"];

fn reads_time(source: &str) -> bool {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let followed = |rest: &str| !rest.starts_with(ident);
    let fields = [
        ".time",
        ".comp_time",
        ".layer_in",
        ".layer_out",
        ".layer_start_time",
    ];
    fields.iter().any(|field| {
        source
            .match_indices(field)
            .any(|(i, _)| followed(&source[i + field.len()..]))
    }) || source
        .match_indices("frame_index")
        .any(|(i, _)| !source[..i].ends_with(ident) && followed(&source[i + "frame_index".len()..]))
}

fn visit(dir: &Path, root: &Path, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "tests" {
                visit(&path, root, found);
            }
            continue;
        }
        if !name.ends_with(".rs") || name == "tests.rs" {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let code = text
            .find("#[cfg(test)]\nmod tests")
            .map_or(text.as_str(), |i| &text[..i]);
        if reads_time(code) {
            let rel = path.strip_prefix(root).unwrap();
            found.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

#[test]
fn every_effect_reading_the_time_is_accounted_for() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    visit(&root, &root, &mut found);
    found.sort();
    let mut known: Vec<String> = [DECLARED, CURRENT_TIME_LAYERS, UNREAD, SAMPLES]
        .concat()
        .iter()
        .map(|s| s.to_string())
        .collect();
    known.sort();
    let new: Vec<_> = found.iter().filter(|f| !known.contains(f)).collect();
    let gone: Vec<_> = known.iter().filter(|f| !found.contains(f)).collect();
    assert!(
        new.is_empty(),
        "these read the time: declare Effect::varies_with_time if the effect uses it, then list them here: {new:?}"
    );
    assert!(gone.is_empty(), "no longer read the time: {gone:?}");
}

/// Shader effects vary with time exactly when their shaders read it.
#[test]
fn shader_effects_vary_when_their_shaders_read_the_time() {
    let varies = |name: &str| {
        let instance = bae_render::RenderEffect {
            path: bae_model::PrimPath::new("/comps/c/layers/l/effects/e").unwrap(),
            effect: name.into(),
            enabled: true,
            params: Vec::new(),
        };
        bae_effects::get(name)
            .unwrap()
            .effect()
            .varies_with_time(&bae_render::EffectParams::new(&instance))
    };
    // Noise draws a new grain every frame.
    assert!(varies("ADBE Noise2"));
    assert!(!varies("ADBE Brightness & Contrast 2"));
    assert!(!varies("ADBE Gaussian Blur 2"));
    // Wave Warp travels; Bulge does not.
    assert!(varies("ADBE Wave Warp"));
    assert!(!varies("ADBE Bulge"));
}
