//! AE 26.2.1 coverage comparisons. Regenerate the frames with tests/ae/render.jsx.
use bae_anim::EvaluatedPrim;
use bae_model::{PrimPath, PrimType, Value};
use bae_vector::{
    ShapeGroup, VectorScene, kurbo::Affine, operators::parameter_attr, render::draw_cpu,
};
use std::path::PathBuf;

fn prim(ty: PrimType, params: &[(&str, Value)]) -> EvaluatedPrim {
    EvaluatedPrim {
        prim_type: Some(ty),
        path: PrimPath::new("/probe").unwrap(),
        attrs: std::sync::Arc::new(
            params
                .iter()
                .cloned()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
        ),
        children: Vec::new().into(),
    }
}

fn op(name: &str, params: &[(&str, f64)]) -> EvaluatedPrim {
    let mut op = prim(
        PrimType::SHAPE_OPERATOR,
        &[(
            "match_name",
            Value::String(format!("ADBE Vector Filter - {name}")),
        )],
    );
    for (k, v) in params {
        std::sync::Arc::make_mut(&mut op.attrs).insert(
            parameter_attr(&format!("ADBE Vector {k}")),
            Value::Float(*v),
        );
    }
    op
}

fn rect(x: f64) -> EvaluatedPrim {
    prim(
        PrimType::RECT,
        &[
            ("size", Value::Vec2([80.0, 40.0])),
            ("position", Value::Vec2([x, 0.0])),
        ],
    )
}

fn scene(items: &[EvaluatedPrim], time: f64) -> VectorScene {
    let mut warnings = vec![];
    let group = ShapeGroup::from_evaluated(items, &mut warnings);
    assert!(warnings.is_empty(), "{warnings:?}");
    VectorScene::at(
        &group,
        bae_vector::Clock {
            seconds: time,
            layer: 0,
        },
    )
}

fn coverage(items: &[EvaluatedPrim], time: f64) -> Vec<u8> {
    let mut ctx = vello_cpu::RenderContext::new(256, 160);
    draw_cpu(
        &mut ctx,
        &scene(items, time),
        Affine::translate((128.0, 80.0)),
    );
    ctx.flush();
    let mut pixmap = vello_cpu::Pixmap::new(256, 160);
    ctx.render(&mut pixmap, &mut vello_cpu::Resources::new());
    pixmap
        .data_as_u8_slice()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| px[3])
        .collect()
}

#[test]
fn ae_operator_frames() {
    let mut cases = vec![
        ("offset".to_string(), op("Offset", &[]), 0.0),
        (
            "offsetCopies".into(),
            op(
                "Offset",
                &[("Offset Copies", 3.0), ("Offset Copy Offset", 0.5)],
            ),
            0.0,
        ),
        (
            "pucker".into(),
            op("PB", &[("PuckerBloat Amount", 40.0)]),
            0.0,
        ),
        ("round".into(), op("RC", &[]), 0.0),
        ("repeater".into(), op("Repeater", &[]), 0.0),
        ("zigzag".into(), op("Zigzag", &[]), 0.0),
        ("twist".into(), op("Twist", &[("Twist Angle", 90.0)]), 0.0),
        ("wiggle".into(), op("Roughen", &[]), 0.5),
    ];
    for (name, params) in [
        (
            "offsetBevel",
            vec![("Offset Amount", 16.0), ("Offset Line Join", 3.0)],
        ),
        (
            "offsetRound",
            vec![("Offset Amount", 16.0), ("Offset Line Join", 2.0)],
        ),
        (
            "offsetMiterLimit",
            vec![("Offset Amount", 16.0), ("Offset Miter Limit", 1.0)],
        ),
        ("inset", vec![("Offset Amount", -12.0)]),
    ] {
        cases.push((name.into(), op("Offset", &params), 0.0));
    }
    cases.extend([
        (
            "zigSmooth".into(),
            op("Zigzag", &[("Zigzag Detail", 3.0), ("Zigzag Points", 2.0)]),
            0.0,
        ),
        (
            "zigCurve".into(),
            op("Zigzag", &[("Zigzag Detail", 3.0)]),
            0.0,
        ),
        (
            "twist180".into(),
            op("Twist", &[("Twist Angle", 180.0)]),
            0.0,
        ),
    ]);
    let mut repeat = op(
        "Repeater",
        &[
            ("Repeater Copies", 3.5),
            ("Repeater Offset", 0.5),
            ("Repeater Rotation", 30.0),
            ("Repeater Opacity 1", 80.0),
            ("Repeater Opacity 2", 20.0),
        ],
    );
    for (prop, v) in [
        ("Position", [24.0, 1.0]),
        ("Anchor", [4.0, 2.0]),
        ("Scale", [110.0, 80.0]),
    ] {
        std::sync::Arc::make_mut(&mut repeat.attrs).insert(
            parameter_attr(&format!("ADBE Vector Repeater {prop}")),
            Value::Vec2(v),
        );
    }
    cases.push(("repeaterPaint".into(), repeat, 0.0));
    for mode in 1..=5 {
        cases.push((
            format!("merge{mode}"),
            op("Merge", &[("Merge Type", mode as f64)]),
            0.0,
        ));
    }
    for (name, operator, time) in cases {
        let mut items = vec![rect(0.0)];
        if name.starts_with("merge") {
            items.push(rect(24.0));
        }
        if name == "zigCurve" {
            items[0].prim_type = Some(PrimType::ELLIPSE);
        }
        let fill = prim(PrimType::FILL, &[]);
        if name == "repeaterPaint" {
            items.extend([fill, operator]);
        } else {
            items.extend([operator, fill]);
        }
        let actual = coverage(&items, time);
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/ae/golden")
            .join(format!("{name}.png"));
        let expected = image::open(path).unwrap().into_rgba8();
        let sum: f64 = expected.pixels().map(|p| p.0[3] as f64).sum();
        let error: f64 = expected
            .pixels()
            .zip(&actual)
            .map(|(p, &a)| p.0[3].abs_diff(a) as f64)
            .sum::<f64>()
            / sum;
        eprintln!("{name}: {error:.6}");
        let tolerance = match name.as_str() {
            "twist180" => 0.03,
            "pucker" => 0.015,
            _ => 0.01,
        };
        assert!(error <= tolerance, "{name}: {error:.6} > {tolerance}");
    }
}

#[test]
fn wiggle_changes_with_time_and_is_repeatable() {
    let items = [rect(0.0), op("Roughen", &[]), prim(PrimType::FILL, &[])];
    let first = scene(&items, 0.25);
    assert_ne!(first, scene(&items, 0.75));
    assert_eq!(first, scene(&items, 0.25));
}

#[test]
fn wiggle_phase_drives_a_stationary_seeded_contour() {
    let render = |params: &[(&str, f64)], time| {
        scene(
            &[rect(0.0), op("Roughen", params), prim(PrimType::FILL, &[])],
            time,
        )
    };
    // AE's clock starts at 0.761234 s: two a second make this phase of 0.25 s.
    let phase = (0.25 + 0.761234) * 2.0 * 360.0;
    let frozen = [("Temporal Freq", 0.0), ("Temporal Phase", phase)];
    assert_eq!(render(&frozen, 0.0), render(&frozen, 1.0));
    assert_eq!(render(&frozen, 1.0), render(&[], 0.25));
    for parameter in [
        "Random Seed",
        "Correlation",
        "Spatial Phase",
        "Roughen Size",
        "Roughen Detail",
        "Roughen Points",
    ] {
        assert_ne!(
            render(&[], 0.25),
            render(&[(parameter, 2.0)], 0.25),
            "{parameter}"
        );
    }
}

/// Bounds as AE 26.2.1 gives them.
#[test]
fn only_preceding_geometry_is_offset_in_its_groups_coordinates() {
    let mut group = prim(
        PrimType::SHAPE_GROUP,
        &[("transform:scale", Value::Vec2([200.0, 100.0]))],
    );
    group.children = vec![rect(0.0), prim(PrimType::FILL, &[])].into();
    let items = [
        group,
        op("Offset", &[]),
        rect(150.0),
        prim(PrimType::FILL, &[]),
    ];
    let draws = scene(&items, 0.0);
    let bounds = draws.bounds(false).unwrap();
    assert_eq!(
        bounds,
        bae_vector::kurbo::Rect::new(-100.0, -30.0, 190.0, 30.0)
    );
}

#[test]
fn repeater_instances_paints_but_supplies_compound_geometry_to_later_paints() {
    let fill = prim(PrimType::FILL, &[]);
    let mut repeater = op(
        "Repeater",
        &[
            ("Repeater Copies", 3.0),
            ("Repeater Opacity 1", 25.0),
            ("Repeater Opacity 2", 75.0),
        ],
    );
    std::sync::Arc::make_mut(&mut repeater.attrs).insert(
        parameter_attr("ADBE Vector Repeater Position"),
        Value::Vec2([60.0, 0.0]),
    );
    let draws = scene(&[rect(0.0), fill.clone(), repeater, fill], 0.0);
    assert_eq!(draws.items.len(), 4);
    let bae_vector::DrawItem::Fill(compound) = &draws.items[0] else {
        panic!()
    };
    assert_eq!(bae_vector::path::from_bez_path(&compound.path).len(), 3);
    let mut opacities = draws.items[1..]
        .iter()
        .map(|draw| {
            let bae_vector::DrawItem::Fill(f) = draw else {
                panic!()
            };
            f.opacity
        })
        .collect::<Vec<_>>();
    assert!(
        opacities[0] > opacities[2],
        "copy zero draws in front in mode 1"
    );
    opacities.sort_by(f32::total_cmp);
    assert_eq!(opacities, [0.25, 5.0 / 12.0, 7.0 / 12.0]);
}

#[test]
fn negative_repeater_scale_reflects_alternate_copies_with_fractional_offset() {
    let mut repeat = op(
        "Repeater",
        &[("Repeater Copies", 2.0), ("Repeater Offset", 0.5)],
    );
    std::sync::Arc::make_mut(&mut repeat.attrs).insert(
        parameter_attr("ADBE Vector Repeater Scale"),
        Value::Vec2([-50.0, 100.0]),
    );
    let scene = scene(&[rect(20.0), prim(PrimType::FILL, &[]), repeat], 0.0);
    let centers: Vec<f64> = scene
        .items
        .iter()
        .map(|draw| {
            let bae_vector::DrawItem::Fill(f) = draw else {
                panic!()
            };
            (f.transform * bae_vector::kurbo::Point::new(20.0, 0.0)).x
        })
        .collect();
    assert!((centers[0] + 7.0711).abs() < 0.001 && (centers[1] - 14.1421).abs() < 0.001);
}

/// Wiggle Transform where AE 26.2.1 puts it: each path, copy and property, by
/// the bounds of the layers of `build_wiggle_transform.jsx` (bae-interop-ae)
/// at 0, 0.52 and 1.4 s.
#[test]
fn wiggle_transform_goes_where_aes_does() {
    let set = |mut p: EvaluatedPrim, name: &str, v: [f64; 2]| {
        std::sync::Arc::make_mut(&mut p.attrs).insert(parameter_attr(name), Value::Vec2(v));
        p
    };
    let wiggle = |params: &[(&str, f64)], properties: &[(&str, [f64; 2])]| {
        let mut p = op("Wiggler", params);
        for (name, v) in properties {
            p = set(p, &format!("ADBE Vector Wiggler {name}"), *v);
        }
        p
    };
    let path = |x: f64, w: f64, h: f64| {
        prim(
            PrimType::RECT,
            &[
                ("size", Value::Vec2([w, h])),
                ("position", Value::Vec2([x, 0.0])),
            ],
        )
    };
    let group = |attrs: &[(&str, Value)], items: Vec<EvaluatedPrim>| {
        let mut g = prim(PrimType::SHAPE_GROUP, attrs);
        g.children = items.into();
        g
    };
    let fill = || prim(PrimType::FILL, &[]);
    let there = [("Position", [200.0, 100.0])];
    let pair = [path(-1000.0, 100.0, 60.0), path(1000.0, 100.0, 600.0)];
    let repeater = set(
        op("Repeater", &[("Repeater Copies", 3.0)]),
        "ADBE Vector Repeater Position",
        [4000.0, 0.0],
    );
    let layers = [
        (
            "position",
            vec![path(0.0, 100.0, 60.0), wiggle(&[], &there)],
            [
                [-150.650, 22.737, -50.650, 82.737],
                [-8.290, -0.122, 91.710, 59.878],
                [-82.300, 26.177, 17.700, 86.177],
            ],
        ),
        (
            "turned",
            vec![
                path(0.0, 100.0, 60.0),
                wiggle(
                    &[
                        ("Random Seed", 2.0),
                        ("Correlation", 80.0),
                        ("Temporal Phase", 40.0),
                        ("Spatial Phase", 70.0),
                        ("Wiggler Rotation", 90.0),
                    ],
                    &[("Anchor", [150.0, -40.0])],
                ),
            ],
            [
                [-60.597, -70.966, 55.775, 28.147],
                [-93.671, -170.425, 1.968, -54.635],
                [41.450, -162.179, 131.382, -47.889],
            ],
        ),
        (
            "scaled",
            vec![
                path(30.0, 100.0, 60.0),
                wiggle(
                    &[("Xform Temporal Freq", 5.0), ("Random Seed", 7.0)],
                    &[
                        ("Scale", [80.0, 40.0]),
                        ("Anchor", [-60.0, 20.0]),
                        ("Position", [50.0, 0.0]),
                    ],
                ),
            ],
            [
                [21.238, -26.692, 172.285, 24.573],
                [-19.146, -38.387, 82.796, 34.074],
                [-26.021, -37.597, 45.704, 33.915],
            ],
        ),
        (
            "two paths",
            [&pair[..], &[wiggle(&[], &there)]].concat(),
            [
                [-1246.417, -276.076, 959.018, 323.924],
                [-1152.651, -216.154, 1147.029, 383.846],
                [-1262.548, -365.632, 1028.603, 234.368],
            ],
        ),
        (
            "copies",
            [&pair[..], &[repeater, wiggle(&[], &there)]].concat(),
            [
                [-1007.941, -359.830, 9034.819, 281.958],
                [-995.779, -297.342, 9268.854, 351.974],
                [-1008.080, -358.001, 9111.136, 295.222],
            ],
        ),
        (
            "group",
            vec![
                group(
                    &[
                        ("transform:scale", Value::Vec2([200.0, 50.0])),
                        ("transform:position", Value::Vec2([300.0, 0.0])),
                    ],
                    vec![path(0.0, 100.0, 60.0)],
                ),
                wiggle(&[("Random Seed", 1.0), ("Wiggler Rotation", 45.0)], &there),
            ],
            [
                [177.320, -13.045, 381.957, 18.930],
                [172.748, -6.672, 378.284, 25.696],
                [213.313, -12.816, 416.769, 18.647],
            ],
        ),
        (
            "in group",
            vec![group(
                &[],
                vec![path(0.0, 100.0, 60.0), wiggle(&[], &there), fill()],
            )],
            [
                [-89.988, -36.628, 10.012, 23.372],
                [-8.285, -36.629, 91.715, 23.371],
                [-48.570, -50.492, 51.430, 9.508],
            ],
        ),
    ];
    for (i, (name, mut items, ae)) in layers.into_iter().enumerate() {
        items.push(fill());
        let mut warnings = vec![];
        let root = ShapeGroup::from_evaluated(&items, &mut warnings);
        assert!(warnings.is_empty(), "{warnings:?}");
        for (seconds, ae) in [0.0, 0.52, 1.4].into_iter().zip(ae) {
            let layer = 8 - i;
            let scene = VectorScene::at(&root, bae_vector::Clock { seconds, layer });
            let b = scene.source_rect(false).unwrap();
            let got = [b.x0, b.y0, b.x1, b.y1];
            assert!(
                got.iter().zip(ae).all(|(g, a)| (g - a).abs() < 0.01),
                "{name} at {seconds}: {got:.3?} vs {ae:?}"
            );
        }
    }
}

/// A path that Merge Paths makes has the operator's own place, and an item
/// that is turned off keeps its (AE 26.2.1).
#[test]
fn wiggle_transform_counts_every_item() {
    let mut wiggle = op(
        "Wiggler",
        &[("Random Seed", 1.0), ("Xform Temporal Freq", 0.0)],
    );
    std::sync::Arc::make_mut(&mut wiggle.attrs).insert(
        parameter_attr("ADBE Vector Wiggler Position"),
        Value::Vec2([200.0, 100.0]),
    );
    let mut off = rect(0.0);
    std::sync::Arc::make_mut(&mut off.attrs).insert("enabled".into(), Value::Bool(false));
    let fill = prim(PrimType::FILL, &[]);
    let merge = op("Merge", &[]);
    for items in [
        vec![rect(0.0), rect(0.0), merge, wiggle.clone(), fill.clone()],
        vec![off.clone(), off, rect(0.0), wiggle, fill],
    ] {
        let center = scene(&items, 0.0).source_rect(false).unwrap().center();
        assert!((center.x + 0.197202 * 200.0).abs() < 1e-3, "{center:?}");
        assert!((center.y - 0.392033 * 100.0).abs() < 1e-3, "{center:?}");
    }
}

/// Below a scaled or turned group, and below a scaling Repeater, an operator
/// works in the path's own space, before they place it: bounds as AE 26.2.1
/// gives them (`sourceRectAtTime`).
#[test]
fn operators_work_in_the_paths_own_space() {
    let vec2 = |mut p: EvaluatedPrim, name: &str, v: [f64; 2]| {
        std::sync::Arc::make_mut(&mut p.attrs).insert(parameter_attr(name), Value::Vec2(v));
        p
    };
    let path = || {
        prim(
            PrimType::RECT,
            &[
                ("size", Value::Vec2([100.0, 60.0])),
                ("position", Value::Vec2([0.0; 2])),
            ],
        )
    };
    let group = |scale: [f64; 2], position: [f64; 2], degrees: f64, items: Vec<EvaluatedPrim>| {
        let mut g = prim(
            PrimType::SHAPE_GROUP,
            &[
                ("transform:scale", Value::Vec2(scale)),
                ("transform:position", Value::Vec2(position)),
                ("transform:rotation", Value::Float(degrees)),
            ],
        );
        g.children = items.into();
        g
    };
    let placed = |degrees| group([200.0, 50.0], [300.0, 0.0], degrees, vec![path()]);
    let offset = || op("Offset", &[("Offset Amount", 10.0)]);
    let wiggle = || {
        let still = [("Random Seed", 1.0), ("Xform Temporal Freq", 0.0)];
        let there = "ADBE Vector Wiggler Position";
        vec2(op("Wiggler", &still), there, [200.0, 100.0])
    };
    let repeater = |position, degrees: f64, scale| {
        let turned = [("Repeater Copies", 2.0), ("Repeater Rotation", degrees)];
        let r = op("Repeater", &turned);
        let r = vec2(r, "ADBE Vector Repeater Position", position);
        vec2(r, "ADBE Vector Repeater Scale", scale)
    };
    let inner = || group([50.0, 300.0], [10.0, 20.0], 30.0, vec![path()]);
    let outer = |items| group([200.0, 50.0], [300.0, 0.0], 0.0, items);
    let wide = [200.0, 50.0];
    for (name, items, ae) in [
        (
            "offset",
            vec![placed(0.0), offset()],
            [180.0, -20.0, 420.0, 20.0],
        ),
        (
            "offset, turned group",
            vec![placed(90.0), offset()],
            [280.0, -120.0, 320.0, 120.0],
        ),
        (
            "offset, repeated",
            vec![path(), repeater([1000.0, 0.0], 0.0, wide), offset()],
            [-60.0, -40.0, 1120.0, 40.0],
        ),
        (
            "round corners",
            vec![placed(45.0), op("RC", &[("RoundCorner Radius", 20.0)])],
            [224.885, -75.115, 375.115, 75.115],
        ),
        (
            "pucker & bloat",
            vec![placed(45.0), op("PB", &[("PuckerBloat Amount", -30.0)])],
            [194.288, -105.712, 405.712, 105.712],
        ),
        (
            "zig zag",
            vec![
                placed(0.0),
                op("Zigzag", &[("Zigzag Size", 10.0), ("Zigzag Detail", 2.0)]),
            ],
            [180.0, -20.0, 420.0, 20.0],
        ),
        (
            "wiggle paths",
            vec![
                placed(0.0),
                op(
                    "Roughen",
                    &[
                        ("Random Seed", 1.0),
                        ("Temporal Freq", 0.0),
                        ("Correlation", 100.0),
                        ("Roughen Size", 60.0),
                        ("Roughen Detail", 0.0),
                    ],
                ),
            ],
            [214.901, -8.791, 385.099, 8.791],
        ),
        (
            "wiggle transform, two groups",
            vec![outer(vec![inner()]), wiggle()],
            [271.521, -4.655, 538.124, 85.787],
        ),
        (
            "wiggle transform, between two groups",
            vec![outer(vec![inner(), wiggle()])],
            [271.521, -4.655, 538.124, 85.787],
        ),
        (
            "wiggle transform, repeated larger",
            vec![path(), repeater([1000.0; 2], 0.0, wide), wiggle()],
            [17.113, -69.673, 938.826, 996.089],
        ),
        (
            "wiggle transform, repeated turned",
            vec![path(), repeater([1000.0; 2], 90.0, [100.0; 2]), wiggle()],
            [17.113, -69.673, 1067.823, 969.413],
        ),
        (
            "wiggle transform, merged in the group",
            vec![outer(vec![path(), path(), op("Merge", &[])]), wiggle()],
            [-274.344, -14.333, -74.344, 15.667],
        ),
        (
            "wiggle transform, group merged",
            vec![placed(0.0), op("Merge", &[]), wiggle()],
            [73.229, -21.784, 273.229, 8.216],
        ),
    ] {
        let items = [items, vec![prim(PrimType::FILL, &[])]].concat();
        let b = scene(&items, 0.0).source_rect(false).unwrap();
        let got = [b.x0, b.y0, b.x1, b.y1];
        assert!(
            got.iter().zip(ae).all(|(g, a)| (g - a).abs() < 0.01),
            "{name}: {got:.3?} vs {ae:?}"
        );
    }
}
