//! What AE plug-ins read of cameras and lights, that aim at a point: AE 26.2.1 has that
//! point where other layers have their anchor point, and says so in the layer's flags.

use bae_model::{Ease, FrameRate, Interpolation, Keyframe, PrimPath, Time, Value};
use bae_render::eval::{layer_curves, layer_facts, layer_properties};
use bae_render::fixture::SceneBuilder;

#[test]
fn cameras_and_lights_aim_at_a_point() {
    let mut b = SceneBuilder::new();
    let comp = b.comp("main", 320, 180, FrameRate::FPS_25, Time::ONE_SECOND);
    let comp = comp.unwrap();
    let mut layer = |name: &str, kind: &str, attrs: &[(&str, Value)]| -> PrimPath {
        let l = b.layer(&comp, name, kind, None).unwrap();
        b.set(
            &l,
            "transform:point_of_interest",
            Value::Vec3([160.0, 90.0, 0.0]),
        )
        .unwrap();
        b.set(&l, "transform:anchor_point", Value::Vec3([7.0, 8.0, 9.0]))
            .unwrap();
        for (attr, value) in attrs {
            b.set(&l, attr, value.clone()).unwrap();
        }
        l
    };
    let kind = |v: &str| Value::Enum(v.into());
    let camera = layer("camera", "camera", &[]);
    let one_node = layer("one", "camera", &[("camera:type", kind("one_node"))]);
    let off = layer("off", "camera", &[("auto_orient", kind("off"))]);
    let spot = layer("spot", "light", &[("light:type", kind("spot"))]);
    let point = layer("point", "light", &[("light:type", kind("point"))]);
    let solid = layer("solid", "solid", &[]);
    let stage = b.stage();
    let aims = |l: &PrimPath| layer_facts(stage, l).unwrap().auto_orient;
    let first = |l: &PrimPath| {
        let p = layer_properties(stage, l, Time::ZERO).swap_remove(0);
        (p.attr, p.value)
    };
    for (l, aimed) in [
        (&camera, true),
        (&one_node, false),
        (&off, false),
        (&spot, true),
        (&point, false),
    ] {
        let says = if aimed {
            "towards_point_of_interest"
        } else {
            "off"
        };
        assert_eq!(aims(l), says, "{l}");
        let at = Value::Vec3([160.0, 90.0, 0.0]);
        assert_eq!(first(l), ("transform:point_of_interest", at), "{l}");
    }
    assert_eq!(aims(&solid), "off");
    let at = Value::Vec3([7.0, 8.0, 9.0]);
    assert_eq!(first(&solid), ("transform:anchor_point", at));
    assert!(layer_curves(stage, &camera).unwrap().curves.is_empty());
}

/// With separate dimensions a layer's place is in three properties; the one of AE's layer
/// stream is what they make.
#[test]
fn a_place_of_separate_dimensions() {
    let mut b = SceneBuilder::new();
    let comp = b.comp("main", 320, 180, FrameRate::FPS_25, Time::ONE_SECOND);
    let l = b.layer(&comp.unwrap(), "layer", "solid", None).unwrap();
    for (attr, value) in [
        ("transform:position", Value::Vec3([1.0, 2.0, 3.0])),
        ("transform:position_x", Value::Float(40.0)),
        ("transform:position_y", Value::Float(50.0)),
        ("transform:position_z", Value::Float(60.0)),
        ("transform:separate_dimensions", Value::Bool(false)),
    ] {
        b.set(&l, attr, value).unwrap();
    }
    let place = |b: &SceneBuilder| {
        let all = layer_properties(b.stage(), &l, Time::ZERO);
        let p = all.into_iter().find(|p| p.attr == "transform:position");
        p.unwrap().value
    };
    assert_eq!(place(&b), Value::Vec3([1.0, 2.0, 3.0]));
    b.set(&l, "transform:separate_dimensions", Value::Bool(true))
        .unwrap();
    assert_eq!(place(&b), Value::Vec3([40.0, 50.0, 60.0]));
}

/// Eased keyframes read as they are drawn: AE's plug-ins get the value of the frame.
#[test]
fn eased_values_are_those_of_the_frame() {
    let mut b = SceneBuilder::new();
    let comp = b.comp("main", 320, 180, FrameRate::FPS_25, Time::ONE_SECOND);
    let l = b.layer(&comp.unwrap(), "layer", "solid", None).unwrap();
    let quarter = Time::from_seconds(0.25);
    ease(&mut b, &l, "transform:opacity", [0.0.into(), 100.0.into()]);
    let turn = [
        Value::Vec3([350.0, 0.0, 0.0]),
        Value::Vec3([10.0, 0.0, 0.0]),
    ];
    ease(&mut b, &l, "transform:orientation", turn);
    let all = layer_properties(b.stage(), &l, quarter);
    let value = |attr: &str| all.iter().find(|p| p.attr == attr).unwrap().value.clone();
    // Easy Ease: slow at both ends.
    let Value::Float(opacity) = value("transform:opacity") else {
        panic!("a number");
    };
    assert!((opacity - 15.625).abs() < 1e-3, "{opacity}");
    // Through 0, not back by way of 180.
    let Value::Vec3([x, ..]) = value("transform:orientation") else {
        panic!("three angles");
    };
    assert!(x > 350.0 || x < 10.0, "{x}");
}

/// Keyframes at 0 s and 1 s with Easy Ease.
fn ease(b: &mut SceneBuilder, l: &PrimPath, attr: &str, values: [Value; 2]) {
    for (i, value) in values.into_iter().enumerate() {
        let key = Keyframe {
            interp_in: Interpolation::Bezier,
            interp_out: Interpolation::Bezier,
            ease_in: vec![Ease::default(); 3],
            ease_out: vec![Ease::default(); 3],
            ..Keyframe::linear(value)
        };
        let at = Time::from_seconds(i as f64);
        b.key_with(l, attr, at, key).unwrap();
    }
}

/// What a frame of a hundred moving layers costs a plug-in that asks about its comp:
/// `cargo test -p bae-render --test aimed_layers properties_cost -- --ignored --nocapture`,
/// optimized.
#[test]
#[ignore = "a measurement"]
fn properties_cost() {
    let mut b = SceneBuilder::new();
    let comp = b.comp("main", 320, 180, FrameRate::FPS_25, Time::ONE_SECOND);
    let comp = comp.unwrap();
    let layers: Vec<_> = (0..100)
        .map(|i| {
            let l = b.layer(&comp, &format!("l{i}"), "solid", None).unwrap();
            let three = |v: f64| Value::Vec3([v, v * 0.7, 0.0]);
            ease(&mut b, &l, "transform:position", [three(10.0), three(90.0)]);
            ease(&mut b, &l, "transform:scale", [three(100.0), three(50.0)]);
            ease(&mut b, &l, "transform:rotation", [0.0.into(), 90.0.into()]);
            l
        })
        .collect();
    let began = std::time::Instant::now();
    for i in 0..100 {
        let t = Time::from_seconds(f64::from(i) / 100.0);
        for l in &layers {
            assert!(layer_properties(b.stage(), l, t).len() > 20);
        }
    }
    println!("{:.3} ms a frame", began.elapsed().as_secs_f64() * 10.0);
}
