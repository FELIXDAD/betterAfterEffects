mod common;
use bae_model::Value;
use bae_render::IRect;
use common::*;

/// A 1024 x 512 environment that says in red and green where each of its pixels is.
fn where_it_is() -> Pixels {
    Pixels::new(IRect::from_size(1024, 512), |x, y| {
        [x as f32 / 1024., y as f32 / 1024., 0., 1.]
    })
}

/// CC Environment showing that, on a 2D layer.
fn environment(
    params: Vec<(u32, Value)>,
    camera: Option<bae_render::camera::Camera>,
) -> Option<Pixels> {
    environment_of(where_it_is(), params, camera, false)
}

/// CC Environment on a layer as large as its comp, 640 x 360.
fn environment_of(
    surroundings: Pixels,
    params: Vec<(u32, Value)>,
    camera: Option<bae_render::camera::Camera>,
    layer_3d: bool,
) -> Option<Pixels> {
    use bae_effects::Standalone;
    use bae_render::{EffectParams, effect::EffectScene};
    let gpu = context()?;
    let r = IRect::from_size(640, 360);
    let image = Pixels::new(r, |_, _| [0., 0., 0., 1.]).upload(&gpu, F32);
    let surroundings = surroundings.upload(&gpu, F32);
    let scene = EffectScene {
        projection: glam::DMat3::IDENTITY,
        light: None,
        camera,
        default_camera: None,
        size: [640, 360],
        placement: glam::DAffine2::IDENTITY,
        layer_light: None,
        world: glam::DMat4::IDENTITY,
        lights: Vec::new(),
    };
    let inst = instance("CC Environment", params);
    let p = EffectParams {
        scene: Some(&scene),
        layer_3d,
        ..EffectParams::new(&inst)
    };
    let fx = builtin("CC Environment");
    let dep = fx.effect().layer_dependencies(&p).pop().unwrap();
    let mut target = Standalone::new(gpu.clone(), F32);
    target.set_effect_inputs(vec![(dep, surroundings)], vec![]);
    let out = fx.render(&mut target, &p, &image, r).unwrap();
    target.finish().unwrap();
    Some(Pixels::download(&gpu, &out))
}

/// Where two of its pixels look, and AE's plug-in 26.2.1.
#[test]
fn environment_looks_where_ae_does() {
    let camera = bae_render::camera::Camera::default_for(640, 360, 1.0);
    for (params, want) in [
        (vec![], [[490.1, 241.5], [548.1, 280.8]]),
        (vec![(4, Value::Int(2))], [[489.7, 248.2], [547.3, 268.0]]),
        (vec![(4, Value::Int(3))], [[488.5, 185.8], [549.8, 201.5]]),
        (
            vec![(5, Value::Float(50.))],
            [[479.1, 234.3], [566.6, 292.9]],
        ),
        (
            vec![(5, Value::Float(-50.))],
            [[501.1, 248.7], [529.9, 268.5]],
        ),
        (
            vec![(5, Value::Float(500.))],
            [[369.1, 178.8], [775.4, 355.5]],
        ),
    ] {
        let Some(a) = environment(params.clone(), Some(camera)) else {
            return;
        };
        for ([x, y], [u, v]) in [[200, 100], [520, 320]].into_iter().zip(want) {
            let [r, g, _, alpha] = a.get(x, y);
            let got = [r * 1024., g * 1024.];
            assert!(
                (got[0] - u).abs() < 0.3 && (got[1] - v).abs() < 0.3 && alpha == 1.,
                "{params:?} at {x}, {y}: {got:?}, in AE {u}, {v}"
            );
        }
    }
    // Pan is per cent of all the way round.
    let looks = |pan: f64| {
        let a = environment(vec![(2, Value::Float(pan))], Some(camera));
        a.unwrap().get(200, 100)[0]
    };
    assert!((looks(25.) - looks(0.) - 0.25).abs() < 0.001);
}

/// Filter Environment: how much is left of upright lines one pixel wide, farther up and
/// down where the rows are shorter on the sphere (AE's plug-in 26.2.1).
#[test]
fn environment_filter_is_as_wide_as_in_ae() {
    let camera = bae_render::camera::Camera::default_for(640, 360, 1.0);
    let lines = Pixels::new(IRect::from_size(512, 256), |x, _| {
        [f32::from(x % 32 == 16), 0., 0., 1.]
    });
    let params = vec![(3, Value::Bool(true)), (5, Value::Float(500.))];
    let Some(a) = environment_of(lines, params, Some(camera), false) else {
        return;
    };
    for (x, y, want) in [
        (266, 20, 0.353),
        (300, 40, 0.343),
        (297, 60, 0.520),
        (495, 60, 0.468),
        (258, 320, 0.309),
        (482, 320, 0.546),
        (266, 340, 0.312),
        (40, 340, 0.333),
    ] {
        let got = a.get(x, y)[0];
        assert!((got - want).abs() < 0.01, "{x}, {y}: {got}, in AE {want}");
    }
}

#[test]
fn environment_tracks_the_comp_camera_and_needs_one() {
    let mut camera = bae_render::camera::Camera::default_for(640, 360, 1.0);
    camera.world *= glam::DMat4::from_rotation_y(std::f64::consts::FRAC_PI_2);
    let Some(out) = environment(vec![], Some(camera)) else {
        return;
    };
    assert!((out.get(320, 180)[0] - 0.75).abs() < 0.001);
    // The comp has none: nothing on a 2D layer, AE's default camera on a 3D one.
    let without = |layer_3d| environment_of(where_it_is(), vec![], None, layer_3d).unwrap();
    assert!(without(false).data.iter().all(|c| *c == [0.; 4]));
    for ([x, y], [u, v]) in [([200, 120], [490.1, 245.1]), ([400, 220], [526.6, 263.3])] {
        let [r, g, _, _] = without(true).get(x, y);
        let got = [r * 1024., g * 1024.];
        assert!(
            (got[0] - u).abs() < 0.3 && (got[1] - v).abs() < 0.3,
            "{x}, {y}: {got:?}, in AE {u}, {v}"
        );
    }
}

/// The comp's camera sees what these two draw, wherever the layer lies: a 200 × 120 solid in
/// a 640 × 360 comp, its edges in the middle and near the bottom. AE's plug-ins 26.2.1.
#[test]
fn cylinders_and_balls_are_seen_by_the_comp_s_camera() {
    use bae_effects::Standalone;
    use bae_render::camera::Camera;
    use bae_render::{EffectParams, effect::EffectScene};
    let Some(gpu) = context() else { return };
    let layer = IRect::from_size(200, 120);
    let image = Pixels::new(layer, |_, _| [1., 0.6, 0.2, 1.]).upload(&gpu, F32);
    let default = Camera::default_for(640, 360, 1.0);
    let camera = Camera::from_transform(
        glam::DMat4::IDENTITY,
        glam::DVec3::new(200., 80., -700.),
        Some(glam::DVec3::new(360., 200., 40.)),
        glam::DVec3::ZERO,
        glam::DVec3::ZERO,
        default.zoom,
    );
    for (name, camera, middle, low) in [
        ("CC Cylinder", None, [69, 131], [69, 131]),
        ("CC Cylinder", Some(camera), [23, 101], [24, 101]),
        ("CC Ball Action", None, [0, 196], [0, 197]),
        ("CC Ball Action", Some(camera), [0, 178], [0, 174]),
    ] {
        let scene = EffectScene {
            projection: glam::DMat3::IDENTITY,
            light: None,
            camera,
            default_camera: None,
            size: [640, 360],
            placement: glam::DAffine2::from_translation(glam::DVec2::new(380., 220.)),
            layer_light: None,
            world: glam::DMat4::IDENTITY,
            lights: Vec::new(),
        };
        let inst = instance(name, vec![]);
        let p = EffectParams {
            scene: Some(&scene),
            ..EffectParams::new(&inst)
        };
        let mut target = Standalone::new(gpu.clone(), F32);
        let fx = builtin(name);
        assert!(fx.effect().uses_scene(&p), "{name}");
        let out = fx.render(&mut target, &p, &image, layer).unwrap();
        target.finish().unwrap();
        let out = Pixels::download(&gpu, &out);
        for (row, edges) in [(60, middle), (115, low)] {
            let there: Vec<i32> = (0..200).filter(|x| out.get(*x, row)[3] > 0.5).collect();
            let found = [there[0], there[there.len() - 1]];
            let near = (0..2).all(|i| (found[i] - edges[i]).abs() <= 1);
            assert!(near, "{name} row {row}: {found:?}, not {edges:?}");
        }
    }
}

#[test]
fn projection_silhouettes_and_spotlight() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(64, 48);
    let input = Pixels::new(rect, |_, _| [0.8, 0.4, 0.2, 1.]);
    for (name, params) in [
        ("CC Sphere", vec![(6, Value::Float(12.))]),
        ("CC Cylinder", vec![]),
    ] {
        let out = run(&gpu, F32, builtin(name), params, &input, rect, 1.);
        assert!(out.get(32, 24)[3] > 0.99, "{name}");
        assert_eq!(out.get(0, 0)[3], 0.);
    }
    let light = run(
        &gpu,
        F32,
        builtin("CC Spotlight"),
        vec![(8, Value::Int(1))],
        &input,
        rect,
        1.,
    );
    assert!(light.get(32, 24)[3] > light.get(0, 47)[3]);
}

#[test]
fn bevel_edges_light_angle_zero_is_up_and_turns_clockwise() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(40, 40);
    let input = Pixels::new(rect, |_, _| [0.5, 0.5, 0.5, 1.]);
    // AE's default -60°: the top and left edges are lit.
    let out = run(
        &gpu,
        F32,
        builtin("ADBE Bevel Edges"),
        vec![],
        &input,
        rect,
        1.,
    );
    let [left, right, top, bottom] =
        [(0, 20), (39, 20), (20, 0), (20, 39)].map(|(x, y)| out.get(x, y)[0]);
    assert!(left > 0.5 && top > 0.5, "lit: left {left}, top {top}");
    assert!(
        right < 0.5 && bottom < 0.5,
        "shaded: right {right}, bottom {bottom}"
    );
}

#[test]
fn input_region_matches_the_sampling_operation() {
    let layer = IRect::new(-8, 4, 120, 68);
    let tile = IRect::new(10, 20, 14, 24);
    for (name, values, expected) in [
        ("CC Sphere", vec![], layer),
        ("CC Cylinder", vec![], layer),
        ("CC Spotlight", vec![], tile),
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

#[test]
fn basic_3d_back_face_mirrors_the_layer_without_losing_alpha() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(20, 10);
    let input = Pixels::new(rect, |x, _| [x as f32 / 40., 0., 0., 0.5]);
    let flipped = run(
        &gpu,
        F32,
        builtin("ADBE Basic 3D"),
        vec![(1, Value::Float(180.))],
        &input,
        rect,
        1.,
    );
    for (actual, expected) in flipped.data[..20].iter().zip(input.data[..20].iter().rev()) {
        assert!((actual[0] - expected[0]).abs() < 0.00001);
        assert!((actual[3] - expected[3]).abs() < 0.00001);
    }
}

/// Where the corners of a box are after swivel 50° and tilt 30° in AE 26.2.1.
#[test]
fn basic_3d_turns_a_layer_as_ae_does() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(640, 360);
    let input = Pixels::new(rect, |x, y| {
        let there = (220..420).contains(&x) && (120..240).contains(&y);
        [0., 0., 0., f32::from(u8::from(there))]
    });
    let params = vec![(1, Value::Float(50.)), (2, Value::Float(30.))];
    let fx = builtin("ADBE Basic 3D");
    let turned = run(&gpu, F32, fx, params, &input, rect, 1.);
    let corners = [[240., 132.], [368., 119.], [415., 236.], [283., 223.]];
    let middle = [320., 180.];
    for [x, y] in corners {
        let at = |by: f32| {
            let [dx, dy] = [x - middle[0], y - middle[1]];
            let long = f32::hypot(dx, dy);
            let [x, y] = [x + dx / long * by, y + dy / long * by];
            turned.get(x.round() as i32, y.round() as i32)[3]
        };
        assert!(at(-4.) > 0.9, "inside {x} {y}: {}", at(-4.));
        assert!(at(4.) < 0.1, "outside {x} {y}: {}", at(4.));
    }
    // Past the layer's own edges too: a layer of 320×180 with swivel 50° goes from 34 to
    // 325 in the middle of 360 rows.
    let layer = IRect::new(160, 90, 480, 270);
    let effect = instance("ADBE Basic 3D", vec![(1, Value::Float(50.))]);
    let params = bae_render::EffectParams {
        layer_bounds: layer,
        ..bae_render::EffectParams::new(&effect)
    };
    let drawn = fx.effect().output_bounds(&params, layer);
    for (is, want) in [
        (drawn.x0, 246),
        (drawn.y0, 34),
        (drawn.x1, 486),
        (drawn.y1, 325),
    ] {
        assert!((is - want).abs() <= 2, "{drawn:?}");
    }
    // Nothing shows at the horizon of a layer that goes behind the eye.
    let steep = vec![(1, Value::Float(-70.)), (2, Value::Float(60.))];
    let all = Pixels::new(rect, |_, _| [0., 0., 0., 1.]);
    let steep = run(&gpu, F32, fx, steep, &all, rect, 1.);
    let beyond = (510..640).flat_map(|x| (0..360).map(move |y| (x, y)));
    assert!(beyond.into_iter().all(|(x, y)| steep.get(x, y)[3] == 0.0));
    // Three times as far away it is a third as large, in the middle.
    let small = vec![(3, Value::Float(200.))];
    let small = run(&gpu, F32, fx, small, &all, rect, 1.);
    let row = (0..640).filter(|x| small.get(*x, 180)[3] > 0.5).count();
    let column = (0..360).filter(|y| small.get(320, *y)[3] > 0.5).count();
    assert!((212..=214).contains(&row), "{row}");
    assert!((119..=121).contains(&column), "{column}");
}

#[test]
fn camera_points_render_the_selected_observations_into_the_image() {
    let Some(gpu) = context() else {
        return;
    };
    let rect = IRect::from_size(32, 24);
    let plate = Pixels::new(rect, |_, _| [0., 0., 0., 1.]);
    let fx = builtin("ADBE 3D Tracker");
    use bae_model::effect::camera_tracks::{DISPLAY_POINTS, Shot, TrackPoint};
    let mut rows = Vec::new();
    Shot {
        zoom: 40.,
        near: 30.,
    }
    .append(&mut rows);
    TrackPoint {
        id: 1,
        source: [8.5, 8.5],
        projected: [20.5, 14.5],
        depth: 100.,
    }
    .append(&mut rows);
    let render = |mode: i64, enabled: bool| {
        run(
            &gpu,
            F32,
            fx,
            vec![
                (DISPLAY_POINTS, Value::Bytes(rows.clone().into())),
                (406, Value::Bool(enabled)),
                (405, Value::Int(mode)),
            ],
            &plate,
            rect,
            1.,
        )
    };
    assert_eq!(render(1, false).get(8, 8), [0., 0., 0., 1.]);
    let source = render(1, true);
    let solved = render(2, true);
    // The bars start beside the point.
    let marked = |image: &Pixels, x, y| image.get(x, y)[..3].iter().any(|c| *c > 0.8);
    assert!(marked(&source, 10, 10) && marked(&solved, 22, 16));
    assert_eq!(source.get(8, 8), plate.get(8, 8));
    assert_eq!(source.get(22, 16), plate.get(22, 16));
}

/// Marks that lie over each other are drawn in the points' order, the last one
/// on top, so every picture of a frame is the same.
#[test]
fn camera_points_over_each_other_keep_their_order() {
    use bae_model::effect::camera_tracks::{DISPLAY_POINTS, Shot, TrackPoint, color};
    let Some(gpu) = context() else {
        return;
    };
    let rect = IRect::from_size(48, 48);
    let plate = Pixels::new(rect, |_, _| [0., 0., 0., 1.]);
    let mut rows = Vec::new();
    Shot {
        zoom: 40.,
        near: 100.,
    }
    .append(&mut rows);
    const LAST: u32 = 299;
    for id in 0..=LAST {
        let at = [20.5 + (id % 7) as f32, 20.5 + (id % 5) as f32];
        TrackPoint {
            id,
            source: at,
            projected: at,
            depth: 100.,
        }
        .append(&mut rows);
    }
    let picture = run(
        &gpu,
        F32,
        builtin("ADBE 3D Tracker"),
        vec![
            (DISPLAY_POINTS, Value::Bytes(rows.into())),
            (406, Value::Bool(true)),
            (405, Value::Int(1)),
        ],
        &plate,
        rect,
        1.,
    );
    // In the middle of the last mark's bars.
    let (x, y) = (20 + (LAST % 7) as i32, 20 + (LAST % 5) as i32);
    let last = color(LAST).map(|c| f32::from(c) / 255.);
    for (dx, dy) in [(6, 6), (-6, 6), (6, -6), (-6, -6)] {
        let got = picture.get(x + dx, y + dy);
        let far = (0..3).map(|i| (got[i] - last[i]).abs()).fold(0., f32::max);
        assert!(far < 0.01, "{dx} {dy}: {got:?}, not {last:?}");
    }
}

/// 3D Glasses with this layer as both views: Red Blue LR puts the views'
/// luminance in red and blue (and 55 % of the right one's in green, AE
/// 26.2.1); Stereo Pair (Side by Side) squeezes the left view into the left
/// half; Scene Convergence moves the left view right.
#[test]
fn glasses_combine_the_views() {
    use bae_effects::Standalone;
    use bae_render::EffectParams;
    let Some(gpu) = context() else {
        return;
    };
    let r = IRect::from_size(64, 32);
    let image = Pixels::new(r, |x, _| {
        [x as f32 / 64., x as f32 / 64., x as f32 / 64., 1.]
    })
    .upload(&gpu, F32);
    let run = |mut params: Vec<(u32, Value)>| {
        let layer = bae_model::PrimPath::new("/comps/main/layers/a").unwrap();
        params.extend([1, 2].map(|view| (view, Value::PrimRef(layer.clone()))));
        let inst = instance("ADBE 3D Glasses2", params);
        let p = EffectParams::new(&inst);
        let fx = builtin("ADBE 3D Glasses2");
        let deps = fx.effect().layer_dependencies(&p);
        let mut target = Standalone::new(gpu.clone(), F32);
        target.set_effect_inputs(
            deps.into_iter().map(|d| (d, image.clone())).collect(),
            vec![],
        );
        let out = fx.render(&mut target, &p, &image, r).unwrap();
        target.finish().unwrap();
        Pixels::download(&gpu, &out)
    };
    // 3D View 7: Red Blue LR.
    let anaglyph = run(vec![(5, Value::Int(7))]);
    let px = anaglyph.get(32, 16);
    assert!(
        (px[0] - 0.5).abs() < 0.03 && (px[1] - 0.275).abs() < 0.02 && (px[2] - 0.5).abs() < 0.03,
        "{px:?}"
    );
    // 3D View 1: the left half shows the whole view squeezed.
    let pair = run(vec![(5, Value::Int(1))]);
    assert!(
        (pair.get(16, 16)[0] - 0.5).abs() < 0.05,
        "{:?}",
        pair.get(16, 16)
    );
    // Scene Convergence 20 px: each view moves 20 px, and there is a picture
    // only where both are.
    let moved = run(vec![(5, Value::Int(6)), (3, Value::Float(20.0))]);
    assert!(
        (moved.get(32, 16)[0] - 12.0 / 64.0).abs() < 0.03,
        "{:?}",
        moved.get(32, 16)
    );
    assert_eq!(moved.get(19, 16)[3], 0.);
    assert_eq!(moved.get(20, 16)[3], 1.);
    assert_eq!(moved.get(44, 16)[3], 0.);
    // Without any view it draws nothing.
    let inst = instance("ADBE 3D Glasses2", vec![]);
    let p = EffectParams::new(&inst);
    let mut target = Standalone::new(gpu.clone(), F32);
    let out = builtin("ADBE 3D Glasses2")
        .render(&mut target, &p, &image, r)
        .unwrap();
    target.finish().unwrap();
    assert_eq!(Pixels::download(&gpu, &out).get(32, 16), [0.; 4]);
}
