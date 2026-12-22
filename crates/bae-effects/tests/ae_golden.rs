//! Built-in effects vs After Effects renders stored in `tests/ae/golden/`
//! (AE 26.2.1, see `tests/ae/README.md`). Each case bounds the max and the mean
//! per-channel difference; software / virtual adapters (CI's WARP) get 2 more
//! levels of max and 0.5 of mean.

#[path = "ae/categories/mod.rs"]
mod categories;
#[path = "ae/harness.rs"]
mod harness;

include!("ae/golden.rs");

mod common;

/// Exercise the 8/16 bpc path too: the golden harness normally renders
/// RGBA32F, which cannot use a filtering sampler on every adapter.
#[test]
fn radial_blur_half_float_matches_the_reference() {
    use common::{F16, F32, Pixels, builtin, instance};
    let Some(gpu) = common::context() else { return };
    let [w, h] = harness::SIZE;
    let rect = bae_render::IRect::from_size(w, h);
    for case in harness::golden_cases()
        .into_iter()
        .filter(|c| c.effect == "ADBE Radial Blur")
    {
        let rgba = harness::input(&case.input);
        let input = Pixels::new(rect, |x, y| {
            let [r, g, b, a] =
                rgba[y as usize * w as usize + x as usize].map(|v| f32::from(v) / 255.);
            [r * a, g * a, b * a, a]
        })
        .upload(&gpu, F16);
        let inst = instance(&case.effect, case.params.clone());
        let params = bae_render::EffectParams {
            float: false,
            ..bae_render::EffectParams::new(&inst)
        };
        let render = |format| {
            let mut target = bae_effects::Standalone::new(gpu.clone(), format);
            let out = builtin(&case.effect)
                .render(&mut target, &params, &input, rect)
                .unwrap();
            target.finish().unwrap();
            Pixels::download(&gpu, &out)
                .data
                .into_iter()
                .map(|p| {
                    p.map(|v| (half::f16::from_f32(v).to_f32().clamp(0., 1.) * 255.).round() as u8)
                })
                .collect::<Vec<_>>()
        };
        let got = render(F16);
        let reference = render(F32);
        let diff = harness::diff(&got, &reference);
        let golden = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/ae/golden")
            .join(format!("{}.png", case.name));
        let ae = harness::read_png(&golden, case.bpc).unwrap();
        let old = harness::diff(&reference, &ae);
        let new = harness::diff(&got, &ae);
        eprintln!(
            "{} vs unfiltered {diff:?}, AE {old:?} -> {new:?}",
            case.name
        );
        let extra = if common::tolerance_scale(&gpu) > 1. {
            2
        } else {
            0
        };
        assert!(
            new.0 <= case.tolerance.saturating_add(extra)
                && new.1 <= case.mean + f64::from(extra) * 0.25,
            "{} differs from AE: {new:?}",
            case.name
        );
        assert!(diff.0 <= 2, "{}: {diff:?}", case.name);
    }
}
