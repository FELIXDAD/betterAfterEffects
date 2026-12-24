mod common;
use bae_model::Value;
use bae_render::IRect;
use common::*;

#[test]
fn overbrights_respects_channel_and_clip_color_in_hdr() {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(2, 1);
    let image = Pixels::new(r, |x, _| if x == 0 { [2.0, 0., 0., 1.] } else { [0.5; 4] });
    let fx = builtin("CC Overbrights");
    let solid = run(&gpu, F32, fx, vec![(1, Value::Int(1))], &image, r, 1.);
    assert_eq!(solid.get(0, 0), [1., 0., 0., 1.]);
    assert_eq!(solid.get(1, 0), [0., 0., 0., 0.5]);
    let clipped = run(
        &gpu,
        F32,
        fx,
        vec![(2, Value::Color([0., 1., 0., 1.]))],
        &image,
        r,
        1.,
    );
    assert_eq!(clipped.get(0, 0), [0., 1., 0., 1.]);
    assert_eq!(clipped.get(1, 0), image.get(1, 0));
}

/// One pixel of the straight colour `c` through `fx`.
fn one(fx: &str, params: Vec<(u32, Value)>, c: [f32; 3]) -> Option<[f32; 3]> {
    let gpu = context()?;
    let r = IRect::from_size(1, 1);
    // Half transparent: the effects work on the straight colour.
    let image = Pixels::new(r, |_, _| [c[0] * 0.5, c[1] * 0.5, c[2] * 0.5, 0.5]);
    let got = run(&gpu, F32, builtin(fx), params, &image, r, 1.).get(0, 0);
    assert_eq!(got[3], 0.5);
    Some([got[0] * 2.0, got[1] * 2.0, got[2] * 2.0])
}

#[test]
fn hdr_compander_as_ae() {
    let set = |mode: i64, gain: f64, gamma: f64| {
        let float = Value::Float;
        vec![(1, Value::Int(mode)), (2, float(gain)), (3, float(gamma))]
    };
    let near = |got: [f32; 3], want: [f32; 3]| {
        let same = got.iter().zip(want).all(|(g, w)| (g - w).abs() < 0.003);
        assert!(same, "{got:?}, not {want:?}");
    };
    // (x / gain) ^ (1 / gamma) of each channel, mirrored below black.
    let c = [4.0, 0.5, -1.0];
    let Some(small) = one("ADBE Compander", set(1, 4.0, 2.2), c) else {
        return;
    };
    near(small, [1.0, 0.3886, -0.5325]);
    near(one("ADBE Compander", set(2, 4.0, 2.2), small).unwrap(), c);
    // Nothing becomes infinite.
    let most = one("ADBE Compander", set(2, 100.0, 10.0), [1e9; 3]).unwrap();
    assert!(most[0].is_finite(), "{most:?}");
}

/// Colours of 255 before and after, from AE 26.2.1.
#[test]
fn hdr_highlight_compression_as_ae() {
    let w = 255.0;
    for (amount, c, ae) in [
        (100.0, [252.00, 252.00, 252.00], [189.9, 190.0, 189.9]),
        (100.0, [128.00, 128.00, 128.00], [119.0, 119.0, 119.0]),
        (100.0, [252.00, 128.00, 64.00], [218.4, 111.0, 55.6]),
        (100.0, [64.00, 128.00, 252.00], [58.8, 117.4, 231.0]),
        (100.0, [128.00, 128.00, 252.00], [115.6, 115.7, 227.6]),
        (100.0, [240.00, 240.00, 240.00], [185.1, 185.3, 185.2]),
        (100.0, [192.00, 192.00, 192.00], [161.8, 161.9, 162.0]),
        (50.0, [144.00, 144.00, 144.00], [137.5, 137.6, 137.3]),
        (100.0, [2.00, 2.00, 2.00], [0.0, 0.0, 0.0]),
        (100.0, [3.00, 3.00, 3.00], [3.4, 3.3, 3.3]),
        (100.0, [124.50, 0.50, -63.50], [121.9, 0.0, 0.1]),
        (100.0, [-127.50, -127.50, 124.50], [-0.2, 0.0, 0.1]),
        (50.0, [-99.50, -99.50, -99.50], [-49.7, -49.9, -49.8]),
    ] {
        let c = c.map(|v: f32| v / w);
        let params = vec![(1, Value::Float(amount))];
        let Some(got) = one("ADBE HDR ToneMap", params, c) else {
            return;
        };
        let near = got
            .iter()
            .zip(ae)
            .all(|(g, a): (_, f32)| (g * w - a).abs() < 0.6);
        assert!(
            near,
            "{amount} % of {c:?}: {:?}, not {ae:?}",
            got.map(|v| v * w)
        );
    }
    let far = one("ADBE HDR ToneMap", vec![], [1e18; 3]).unwrap();
    assert!((far[0] - 1.0).abs() < 1e-3, "{far:?}");
}
