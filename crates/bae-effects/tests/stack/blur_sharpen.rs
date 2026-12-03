use super::*;

#[test]
fn point_defaults_follow_source_size_on_apply_and_reset() {
    assert_reference_points(&[
        ("ADBE Radial Blur", 2, [15.5, 6.5]),
        ("CC Radial Blur", 4, [15.5, 6.5]),
        ("CC Radial Fast Blur", 1, [15.5, 6.5]),
    ]);
}

/// What the viewer shows for `comp` at `resolution` (the same request as
/// `bae-ui-motion`'s GPU preview): the image is drawn over `image.rect` comp
/// pixels. Returns the bounding box (comp pixels) of texels with alpha > 50 %
/// and the straight RGBA8 at comp pixel `probe`; `None` without a GPU.
fn shown(
    fx: &mut Fx,
    comp: &PrimPath,
    resolution: bae_render::Resolution,
    probe: [i32; 2],
) -> Option<([i32; 4], [u8; 4])> {
    let renderer = fx.renderer.as_mut()?;
    let rc = fx.eval.evaluate(&fx.stage, comp, Time::ZERO).unwrap();
    let request = RenderRequest {
        resolution,
        purpose: bae_render::RenderPurpose::Preview,
        ..RenderRequest::full()
    };
    let frame = renderer.render_frame(&rc, &request).unwrap();
    let data = renderer.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
    let r = frame.image.rect;
    // Texel (i, j) covers comp pixels r.x0 + i·sx … (the viewer stretches
    // the texture over `rect`).
    let sx = f64::from(r.width()) / f64::from(data.width);
    let sy = f64::from(r.height()) / f64::from(data.height);
    let mut bbox = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
    for j in 0..data.height {
        for i in 0..data.width {
            if data.pixel(i, j)[3] > 128 {
                let x0 = r.x0 + (f64::from(i) * sx).round() as i32;
                let y0 = r.y0 + (f64::from(j) * sy).round() as i32;
                let x1 = r.x0 + (f64::from(i + 1) * sx).round() as i32;
                let y1 = r.y0 + (f64::from(j + 1) * sy).round() as i32;
                bbox = [
                    bbox[0].min(x0),
                    bbox[1].min(y0),
                    bbox[2].max(x1),
                    bbox[3].max(y1),
                ];
            }
        }
    }
    let i = ((f64::from(probe[0] - r.x0) / sx) as u32).min(data.width - 1);
    let j = ((f64::from(probe[1] - r.y0) / sy) as u32).min(data.height - 1);
    let px = data.pixel(i, j);
    Some((bbox, [px[0], px[1], px[2], px[3]]))
}

#[test]
fn gaussian_blur_keeps_layer_bounds_at_reduced_preview_resolutions() {
    use bae_render::Resolution::{Full, Half, Quarter};
    let mut fx = Fx::new();
    let out = fx.run(
        "comp.create",
        json!({"width": 200, "height": 240, "fps": 30}),
    );
    let comp = p(out["path"].as_str().unwrap());
    // A tall red solid scaled to 50 % in the middle: [60, 40, 140, 200).
    let layer = fx.solid(&comp, [1.0, 0.0, 0.0], [160, 320]);
    fx.run(
        "attr.set",
        json!({"path": layer, "attr": "transform:scale", "value": {"type": "vec3", "value": [50.0, 50.0, 100.0]}}),
    );
    // Gaussian Blur 25 with Repeat Edge Pixels (the user's case): the solid
    // stays a sharp, full rectangle at every resolution, as in AE.
    let blur = fx.apply(&layer, "ADBE Gaussian Blur 2");
    fx.param(&blur, 1, json!({"type": "float", "value": 25.0}));
    fx.param(&blur, 3, json!({"type": "bool", "value": true}));
    for res in [Full, Half, Quarter] {
        let Some((bbox, edge)) = shown(&mut fx, &comp, res, [61, 41]) else {
            return;
        };
        assert_eq!(bbox, [60, 40, 140, 200], "{res:?}: covers the layer");
        assert!(
            edge[0] > 250 && edge[3] > 250,
            "{res:?}: sharp corner {edge:?}"
        );
    }
    // Without Repeat Edge Pixels the blur is half opaque at the layer's edges
    // on every side, at every resolution (it used to be cut or shifted).
    fx.param(&blur, 3, json!({"type": "bool", "value": false}));
    let (full, _) = shown(&mut fx, &comp, Full, [100, 120]).unwrap();
    let off = (0..4)
        .map(|k| (full[k] - [60, 40, 140, 200][k]).abs())
        .max()
        .unwrap();
    assert!(off <= 1, "{full:?}");
    for (res, s) in [(Half, 2), (Quarter, 4)] {
        let (got, _) = shown(&mut fx, &comp, res, [100, 120]).unwrap();
        let off = (0..4).map(|k| (got[k] - full[k]).abs()).max().unwrap();
        assert!(off <= 2 * s, "{res:?}: {got:?}, full {full:?}");
    }
}

#[test]
fn box_blur_of_a_mask_stays_on_the_layer_across_preview_steps() {
    use bae_render::Resolution::{Custom, Full, Half, Quarter, Third};
    let mut fx = Fx::new();
    let out = fx.run(
        "comp.create",
        json!({"width": 641, "height": 359, "fps": 24}),
    );
    let comp = p(out["path"].as_str().unwrap());
    let layer = fx.solid(&comp, [1.; 3], [169, 111]);
    fx.run("attr.set", json!({"path":layer,"attr":"transform:position","value":{"type":"vec3","value":[451.75,241.25,0.]}}));
    fx.run(
        "mask.create",
        json!({"layer":layer,"kind":"rect","position":[84.,54.],"size":[96.,64.]}),
    );
    let blur = fx.apply(&layer, "ADBE Box Blur2");
    fx.param(&blur, 1, json!({"type":"float","value":24.}));
    fx.param(&blur, 4, json!({"type":"bool","value":false}));
    let Some(renderer) = fx.renderer.as_mut() else {
        return;
    };
    let rc = fx.eval.evaluate(&fx.stage, &comp, Time::ZERO).unwrap();
    for resolution in [Full, Half, Third, Quarter, Custom(5), Full, Third] {
        let frame = renderer
            .render_frame(
                &rc,
                &RenderRequest {
                    resolution,
                    ..RenderRequest::full()
                },
            )
            .unwrap();
        let image = renderer
            .read_rgba8(&frame, OutputAlpha::Premultiplied)
            .unwrap();
        let step = f64::from(resolution.factor());
        let (mut mass, mut mx, mut my) = (0., 0., 0.);
        let mut edge = [f64::MAX, f64::MIN];
        for y in 0..image.height {
            for x in 0..image.width {
                let c = image.pixel(x, y);
                assert!(c[0].abs_diff(c[3]) <= 1, "white stays premultiplied");
                let a = f64::from(c[3]) / 255.;
                let px = (f64::from(x) + 0.5) * step;
                mass += a * step * step;
                mx += px * a * step * step;
                my += (f64::from(y) + 0.5) * step * a * step * step;
                if a > 0.1 {
                    edge[0] = edge[0].min(px);
                    edge[1] = edge[1].max(px);
                }
            }
        }
        // AE 26.2.1: the masked 96 x 64 rectangle stays centred at
        // (451.25, 239.75), with the 10% contour about 77 pixels on either side.
        assert!(
            (mx / mass - 451.25).abs() < 1. && (my / mass - 239.75).abs() < 1.,
            "{resolution:?}: centre {:?}",
            [mx / mass, my / mass]
        );
        assert!(
            (mass - 6144.).abs() < 180.,
            "{resolution:?}: alpha area {mass}"
        );
        assert!(
            (edge[0] - 374.5).abs() <= step + 1. && (edge[1] - 527.5).abs() <= step + 1.,
            "{resolution:?}: contour {edge:?}"
        );
    }
}

#[test]
fn transformed_glyph_blur_and_shadow_follow_the_composition_grid() {
    use bae_render::Resolution::{Custom, Full, Half, Quarter, Third};
    let mut fx = Fx::new();
    let Some(renderer) = fx.renderer.as_mut() else {
        return;
    };
    if renderer.gpu().adapter_info().device_type == bae_gpu::wgpu::DeviceType::Cpu {
        return; // Vello requires a hardware adapter on Windows.
    }
    renderer
        .providers_mut()
        .register(bae_text::render::TextProvider::shared());
    let out = fx.run("comp.create", json!({"width":641, "height":359, "fps":24}));
    let comp = p(out["path"].as_str().unwrap());
    for (index, position) in [[70.25, 96.5], [279.6, 244.8]].into_iter().enumerate() {
        let text = fx.run(
            "text.create",
            json!({
                "comp":comp, "text":"HM 07", "font":"ArialMT", "font_size":57.,
                "position":position, "fill_color":[1.,1.,1.,1.]
            }),
        );
        let layer = p(text["path"].as_str().unwrap());
        for (attr, value) in [
            ("transform:anchor_point", [24.75, -11.25, 0.]),
            ("transform:scale", [132., 117., 100.]),
        ] {
            fx.run(
                "attr.set",
                json!({"path":layer, "attr":attr, "value": {
                    "type":"vec3", "value":value
                }}),
            );
        }
        if index == 0 {
            let blur = fx.apply(&layer, "ADBE Box Blur2");
            fx.param(&blur, 1, json!({"type":"float","value":10.}));
            fx.param(&blur, 3, json!({"type":"int","value":2}));
            fx.param(&blur, 4, json!({"type":"bool","value":false}));
        } else {
            let shadow = fx.apply(&layer, "ADBE Drop Shadow");
            for (id, value) in [(2, 255.), (3, 135.), (4, 38.), (5, 32.)] {
                fx.param(&shadow, id, json!({"type":"float", "value":value}));
            }
            fx.param(&shadow, 6, json!({"type":"bool","value":true}));
        }
    }
    let rc = fx.eval.evaluate(&fx.stage, &comp, Time::ZERO).unwrap();
    let renderer = fx.renderer.as_mut().unwrap();
    let mut full_mass = 0.;
    for resolution in [Full, Third, Half, Quarter, Custom(5), Third] {
        let frame = renderer
            .render_frame(
                &rc,
                &RenderRequest {
                    resolution,
                    purpose: bae_render::RenderPurpose::Preview,
                    ..RenderRequest::full()
                },
            )
            .unwrap();
        let data = renderer
            .read_rgba8(&frame, OutputAlpha::Premultiplied)
            .unwrap();
        let step = f64::from(resolution.factor());
        let mut sums = [[0.; 3]; 2];
        for y in 0..data.height {
            for x in 0..data.width {
                let alpha = f64::from(data.pixel(x, y)[3]) / 255. * step * step;
                let px = (f64::from(x) + 0.5) * step;
                let py = (f64::from(y) + 0.5) * step;
                let sum = &mut sums[usize::from(py > 155.)];
                sum[0] += alpha;
                sum[1] += px * alpha;
                sum[2] += py * alpha;
            }
        }
        let [blur, shadow] = sums;
        if resolution == Full {
            full_mass = blur[0];
        }
        assert!(full_mass > 1000.);
        for [mass, _, _] in sums {
            assert!(
                (mass / full_mass - 1.).abs() < 0.15,
                "{resolution:?} coverage {sums:?}"
            );
        }
        // Both layers use the same glyphs and transform. AE snaps each shadow
        // component to a render texel (26, 26 in Full, 24, 24 in Third).
        let offset = (38. / 2f64.sqrt() / step).trunc() * step;
        for (axis, delta) in [(1, 279.6 - 70.25), (2, 244.8 - 96.5)] {
            let measured = shadow[axis] / shadow[0] - blur[axis] / blur[0];
            assert!(
                (measured - delta - offset).abs() < 2.,
                "{resolution:?} axis {axis} delta {measured}"
            );
        }
    }
}
