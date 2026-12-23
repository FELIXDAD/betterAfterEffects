mod common;
use bae_model::Value;
use bae_render::IRect;
use common::*;

#[test]
fn channel_aliases_preserve_alpha_and_share_blend_operations() {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(4, 3);
    let c = Pixels::new(r, |_, _| [0.125, 0.25, 0.375, 0.5]);
    let render = |name: &str, params| run(&gpu, F32, builtin(name), params, &c, r, 1.);
    let swap = render(
        "ADBE Set Channels",
        vec![(2, Value::Int(3)), (6, Value::Int(1))],
    );
    assert_eq!(swap.get(1, 1), [0.375, 0.25, 0.125, 0.5]);
    let gain = render(
        "ADBE Arithmetic",
        vec![(1, Value::Int(4)), (2, Value::Float(51.))],
    );
    assert!((gain.get(1, 1)[0] - 0.225).abs() < 0.00001);
    let opaque = render("ADBE Solid Composite", vec![]);
    assert_eq!(opaque.get(1, 1), [0.625, 0.75, 0.875, 1.]);
}

/// Solid Composite with Color [0.8, 0.5, 0.2] at 60 % on three colours in AE 26.2.1.
#[test]
fn solid_composite_blends_as_in_after_effects() {
    let Some(gpu) = context() else { return };
    let colors = [[242, 204, 26], [26, 64, 179], [187, 57, 94]];
    let input = Pixels::new(IRect::from_size(3, 1), |x, _| {
        let [r, g, b] = colors[x as usize].map(|v| v as f32 / 255.);
        [r, g, b, 1.]
    });
    // By Blending Mode: Color Dodge, Color Burn, Difference, a separator, Hue,
    // Saturation, Color and Luminosity.
    for (mode, want) in [
        (10, [[255, 255, 35], [136, 103, 104], [255, 99, 49]]),
        (11, [[222, 160, 0], [0, 0, 81], [213, 0, 0]]),
        (15, [[120, 127, 5], [96, 13, 148], [65, 20, 63]]),
        (17, colors),
        (18, [[202, 170, 24], [103, 110, 134], [211, 82, 118]]),
        (19, [[232, 157, 16], [218, 65, 65], [197, 99, 67]]),
        (20, [[208, 171, 0], [71, 109, 224], [212, 82, 119]]),
        (21, [[251, 190, 73], [88, 57, 57], [172, 75, 43]]),
    ] {
        let params = vec![
            (2, Value::Color([0.8, 0.5, 0.2, 1.])),
            (3, Value::Float(60.)),
            (4, Value::Int(mode)),
        ];
        let fx = builtin("ADBE Solid Composite");
        let out = run(&gpu, F32, fx, params, &input, input.rect, 1.);
        for (x, want) in want.into_iter().enumerate() {
            let got = out.get(x as i32, 0).map(|v| 255. * v);
            let near = (0..3).all(|i| (got[i] - want[i] as f32).abs() < 2.5);
            assert!(near && got[3] == 255., "{mode}: {got:?}, AE {want:?}");
        }
    }
}

#[test]
fn input_region_matches_the_sampling_operation() {
    let layer = IRect::new(-8, 4, 120, 68);
    let tile = IRect::new(10, 20, 14, 24);
    for (name, values, expected) in [
        ("ADBE Set Channels", vec![], tile),
        ("ADBE Arithmetic", vec![], tile),
    ] {
        let effect = instance(name, values);
        let params = bae_render::EffectParams {
            layer_bounds: layer,
            ..bae_render::EffectParams::new(&effect)
        };
        assert_eq!(
            builtin(name).effect().input_roi(&params, tile),
            expected,
            "{name}"
        );
    }
}
