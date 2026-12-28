//! `evaluate_comp` / `evaluate_attribute` / `Evaluator` behaviour on small stages.

use bae_anim::glam::DVec3;
use bae_anim::{
    EvalError, EvaluatedComp, Evaluator, LayerSource, TrackMatte, evaluate_attribute, evaluate_comp,
};
use bae_model::{
    AttrSpec, AuthorId, BezierPath, FrameRate, Keyframe, Op, PrimPath, PrimType, Stage,
    TextDocument, Time, Transaction, Value,
};

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

fn secs(s: f64) -> Time {
    Time::from_seconds(s)
}

/// Small builder over `Stage::transact` for tests.
struct B<'a, 'b>(&'a mut Transaction<'b>);

impl B<'_, '_> {
    fn prim(&mut self, path: &str, t: PrimType) -> &mut Self {
        self.0
            .apply(Op::CreatePrim {
                path: p(path),
                specifier: Default::default(),
                prim_type: Some(t),
                index: None,
            })
            .unwrap();
        self
    }
    fn folder(&mut self, path: &str) -> &mut Self {
        self.prim(path, PrimType::FOLDER)
    }
    fn set(&mut self, path: &str, attr: &str, v: impl Into<Value>) -> &mut Self {
        self.0
            .apply(Op::SetAttr {
                path: p(path),
                attr: attr.into(),
                spec: Some(AttrSpec::with_value(v.into())),
            })
            .unwrap();
        self
    }
    fn keys(&mut self, path: &str, attr: &str, keys: Vec<(f64, Keyframe)>) -> &mut Self {
        let mut spec = AttrSpec::default();
        for (t, k) in keys {
            spec.keyframes.insert(secs(t), k);
        }
        self.0
            .apply(Op::SetAttr {
                path: p(path),
                attr: attr.into(),
                spec: Some(spec),
            })
            .unwrap();
        self
    }
    fn layer(&mut self, comp: &str, name: &str, kind: &str) -> String {
        let path = format!("{comp}/layers/{name}");
        self.prim(&path, PrimType::LAYER)
            .set(&path, "kind", Value::Enum(kind.into()));
        path
    }
}

fn stage(f: impl FnOnce(&mut B<'_, '_>)) -> Stage {
    let mut stage = Stage::new();
    stage
        .transact(&AuthorId::new("user:test").unwrap(), "build", |tx| {
            let mut b = B(tx);
            b.folder("/comps")
                .prim("/comps/main", PrimType::COMP)
                .set("/comps/main", "duration", Value::Time(secs(10.0)))
                .folder("/comps/main/layers");
            f(&mut b);
            Ok::<_, bae_model::ModelError>(())
        })
        .unwrap();
    stage
}

fn close(a: DVec3, b: DVec3) {
    assert!((a - b).length() < 1e-9, "{a} != {b}");
}

#[test]
fn defaults_and_layer_order() {
    let s = stage(|b| {
        b.layer("/comps/main", "top", "solid");
        b.layer("/comps/main", "bottom", "null");
    });
    let ec = evaluate_comp(&s, &p("/comps/main"), Time::ZERO).unwrap();
    assert_eq!((ec.width, ec.height), (1920, 1080));
    assert_eq!(ec.frame_rate, FrameRate::FPS_30);
    assert_eq!(ec.layers.len(), 2);
    assert_eq!(ec.layers[0].path, p("/comps/main/layers/top"));
    let l = &ec.layers[0];
    assert_eq!(l.transform.scale, DVec3::splat(100.0));
    assert_eq!(l.opacity, 1.0);
    assert!(l.visible && l.active);
    // Default out point is the comp end.
    let late = evaluate_comp(&s, &p("/comps/main"), secs(10.0)).unwrap();
    assert!(!late.layers[0].active && !late.layers[0].visible);
}

#[test]
fn parenting_2d() {
    let s = stage(|b| {
        let parent = b.layer("/comps/main", "parent", "null");
        let child = b.layer("/comps/main", "child", "solid");
        b.set(&parent, "transform:position", [100.0, 100.0, 0.0])
            .set(&parent, "transform:rotation", 90.0)
            .set(&child, "transform:position", [10.0, 0.0, 0.0])
            .set(&child, "parent", Value::PrimRef(p(&parent)));
    });
    let ec = evaluate_comp(&s, &p("/comps/main"), Time::ZERO).unwrap();
    let child = &ec.layers[1];
    assert_eq!(child.parent, Some(0));
    // Child origin: parent rotates (10, 0) by 90° clockwise to (0, 10), then + (100, 100).
    close(
        child.world_matrix.transform_point3(DVec3::ZERO),
        DVec3::new(100.0, 110.0, 0.0),
    );
}

#[test]
fn two_d_child_of_3d_parent_is_flattened() {
    let s = stage(|b| {
        let parent = b.layer("/comps/main", "parent", "null");
        let child = b.layer("/comps/main", "child", "solid");
        b.set(&parent, "three_d", true)
            .set(&parent, "transform:rotation_y", 60.0)
            .set(&parent, "transform:position", [0.0, 0.0, 500.0])
            .set(&child, "parent", Value::PrimRef(p(&parent)));
    });
    let ec = evaluate_comp(&s, &p("/comps/main"), Time::ZERO).unwrap();
    let m = ec.layers[1].world_matrix;
    // AE 26: a 2D layer sees its 3D parent as 2D (X/Y rotation and z ignored).
    close(
        m.transform_point3(DVec3::new(100.0, 0.0, 0.0)),
        DVec3::new(100.0, 0.0, 0.0),
    );
}

/// A solid of 90 × 60 turned under a parent of uneven Scale, as AE 26.2.1 draws
/// it: sheared in Classic 3D, a rectangle in Advanced 3D. What is parented to it
/// is where it was.
#[test]
fn advanced_3d_draws_turned_children_unsheared() {
    for (renderer, side) in [
        ("classic_3d", [-100.0, 51.9615]),
        ("advanced_3d", [-11.6418, 67.2645]),
    ] {
        let s = stage(|b| {
            b.set("/comps/main", "renderer", Value::Enum(renderer.into()));
            let parent = b.layer("/comps/main", "parent", "null");
            let card = b.layer("/comps/main", "card", "solid");
            let child = b.layer("/comps/main", "child", "solid");
            for l in [&parent, &card, &child] {
                b.set(l, "three_d", true);
            }
            b.set(&parent, "transform:scale", [200.0, 60.0, 100.0])
                .set(&card, "transform:rotation", 30.0)
                .set(&card, "transform:scale", [50.0, 500.0 / 3.0, 100.0])
                .set(&card, "parent", Value::PrimRef(p(&parent)))
                .set(&child, "transform:position", [0.0, 60.0, 0.0])
                .set(&child, "parent", Value::PrimRef(p(&card)));
        });
        let ec = evaluate_comp(&s, &p("/comps/main"), Time::ZERO).unwrap();
        let [card, child] = [1, 2].map(|i| ec.layers[i].world_matrix);
        let edge = |x: f64, y: f64| card.transform_vector3(DVec3::new(x, y, 0.0));
        let near = |a: DVec3, [x, y]: [f64; 2]| {
            let off = a.distance(DVec3::new(x, y, 0.0));
            assert!(off < 0.01, "{renderer}: {a}, not {x} {y}");
        };
        near(edge(90.0, 0.0), [77.9423, 13.5]);
        near(edge(0.0, 60.0), side);
        near(child.w_axis.truncate(), [-100.0, 51.9615]);
    }
}

#[test]
fn parent_cycles_do_not_hang() {
    let s = stage(|b| {
        let a = b.layer("/comps/main", "a", "null");
        let c = b.layer("/comps/main", "c", "null");
        b.set(&a, "parent", Value::PrimRef(p(&c)))
            .set(&c, "parent", Value::PrimRef(p(&a)));
    });
    evaluate_comp(&s, &p("/comps/main"), Time::ZERO).unwrap();
}

#[test]
fn solo_and_video_switch() {
    let s = stage(|b| {
        let a = b.layer("/comps/main", "a", "solid");
        let c = b.layer("/comps/main", "c", "solid");
        let d = b.layer("/comps/main", "d", "solid");
        b.set(&a, "solo", true).set(&c, "enabled", false);
        let _ = d;
    });
    let ec = evaluate_comp(&s, &p("/comps/main"), Time::ZERO).unwrap();
    let vis: Vec<bool> = ec.layers.iter().map(|l| l.visible).collect();
    assert_eq!(vis, vec![true, false, false]);
}

/// AE 26.2.1: a soloed picture layer leaves the lights and cameras alone, a soloed light puts out
/// the other lights, a soloed camera makes it the one looked through, and a soloed sound changes
/// nothing seen. One whose eye is off hides nothing.
#[test]
fn a_solo_counts_among_its_kind() {
    let names = ["l1", "l2", "c1", "c2", "null", "a", "b", "tone"];
    let kinds = [
        "light", "light", "camera", "camera", "null", "solid", "solid", "audio",
    ];
    let shown = |soloed: &[&str], off: &[&str]| {
        let s = stage(|b| {
            for (name, kind) in names.iter().zip(kinds) {
                let l = b.layer("/comps/main", name, kind);
                b.set(&l, "solo", soloed.contains(name));
                b.set(&l, "enabled", !off.contains(name));
            }
        });
        let ec = evaluate_comp(&s, &p("/comps/main"), Time::ZERO).unwrap();
        let visible = ec.layers.iter().zip(names).filter(|(l, _)| l.visible);
        let camera = ec.camera.map_or("none", |i| names[i]);
        let visible: Vec<&str> = visible.map(|(_, n)| n).collect();
        format!("{} by {camera}", visible.join(" "))
    };
    assert_eq!(shown(&[], &[]), "l1 l2 c1 c2 null a b tone by c1");
    assert_eq!(shown(&["b"], &[]), "l1 l2 c1 c2 b tone by c1");
    assert_eq!(shown(&["null"], &[]), "l1 l2 c1 c2 null tone by c1");
    assert_eq!(shown(&["l2"], &[]), "l2 c1 c2 null a b tone by c1");
    assert_eq!(shown(&["l2", "a"], &[]), "l2 c1 c2 a tone by c1");
    assert_eq!(shown(&["c2"], &[]), "l1 l2 c2 null a b tone by c2");
    assert_eq!(shown(&["tone"], &[]), "l1 l2 c1 c2 null a b tone by c1");
    assert_eq!(
        shown(&["b", "c2"], &["b", "c2"]),
        "l1 l2 c1 null a tone by c1"
    );
}

/// AE 2023+ (#867): the matte is a layer reference; the type AE keeps after
/// the matte was removed does nothing on its own (not the layer above).
#[test]
fn a_track_matte_needs_its_matte_layer() {
    let s = stage(|b| {
        let matte = b.layer("/comps/main", "matte", "solid");
        b.set(&matte, "enabled", Value::Bool(false));
        let removed = b.layer("/comps/main", "removed", "solid");
        b.set(&removed, "track_matte", Value::Enum("luma_inverted".into()));
        let fill = b.layer("/comps/main", "fill", "solid");
        b.set(&fill, "track_matte", Value::Enum("luma_inverted".into()));
        b.set(&fill, "track_matte_layer", Value::PrimRef(p(&matte)));
    });
    let ec = evaluate_comp(&s, &p("/comps/main"), Time::ZERO).unwrap();
    assert_eq!(ec.layers[1].track_matte, TrackMatte::None);
    assert_eq!(ec.layers[1].track_matte_layer, None);
    assert_eq!(ec.layers[2].track_matte, TrackMatte::LumaInverted);
    assert_eq!(ec.layers[2].track_matte_layer, Some(0));
    assert_eq!(ec.layers[0].track_matte_layer, None);
}

#[test]
fn layer_time_and_precomp_source_time() {
    let s = stage(|b| {
        b.prim("/comps/inner", PrimType::COMP)
            .set(
                "/comps/inner",
                "frame_rate",
                Value::FrameRate(FrameRate::new(12, 1)),
            )
            .set("/comps/inner", "preserve_frame_rate", true)
            .set("/comps/inner", "duration", Value::Time(secs(10.0)))
            .folder("/comps/inner/layers");
        let inner = b.layer("/comps/inner", "spin", "null");
        b.keys(
            &inner,
            "transform:rotation",
            vec![(0.0, Keyframe::linear(0.0)), (1.0, Keyframe::linear(100.0))],
        );
        let l = b.layer("/comps/main", "pre", "pre_comp");
        b.set(&l, "source", Value::PrimRef(p("/comps/inner")))
            .set(&l, "start_time", Value::Time(secs(1.0)))
            .set(&l, "stretch", 200.0)
            // Keyframes in layer time: 0 → 10 over one layer second.
            .keys(&l, "transform:rotation", vec![
                (0.0, Keyframe::linear(0.0)),
                (1.0, Keyframe::linear(10.0)),
            ]);
    });
    let ec = evaluate_comp(&s, &p("/comps/main"), secs(2.0)).unwrap();
    let l = &ec.layers[0];
    // Comp 2 s → layer (2 - 1) / 2 = 0.5 s.
    assert_eq!(l.layer_time, secs(0.5));
    assert!((l.transform.rotation.z - 5.0).abs() < 1e-12);
    // Inner comp time snapped to 12 fps (0.5 s is on a frame; 0.52 s is not).
    let LayerSource::Comp { comp, time, nested } = &l.source else {
        panic!("{:?}", l.source)
    };
    assert_eq!(comp, &p("/comps/inner"));
    assert_eq!(*time, secs(0.5));
    // The pre-comp is evaluated recursively at the mapped time.
    let nested = nested.as_ref().expect("nested comp evaluated");
    assert_eq!(nested.path, p("/comps/inner"));
    assert_eq!(nested.time, secs(0.5));
    assert!((nested.layers[0].transform.rotation.z - 50.0).abs() < 1e-9);
    let ec = evaluate_comp(&s, &p("/comps/main"), secs(2.04)).unwrap();
    let LayerSource::Comp { time, .. } = ec.layers[0].source else {
        panic!()
    };
    assert_eq!(time, secs(0.5));
}

#[test]
fn time_remap_drives_source_time() {
    let s = stage(|b| {
        b.prim("/assets", PrimType::FOLDER)
            .prim("/assets/clip", PrimType::ASSET);
        let l = b.layer("/comps/main", "clip", "footage");
        b.set(&l, "source", Value::PrimRef(p("/assets/clip")))
            .set(&l, "time_remap_enabled", true)
            .keys(
                &l,
                "time_remap",
                vec![
                    (0.0, Keyframe::linear(Value::Time(secs(4.0)))),
                    (2.0, Keyframe::linear(Value::Time(secs(0.0)))),
                ],
            );
    });
    let ec = evaluate_comp(&s, &p("/comps/main"), secs(0.5)).unwrap();
    let LayerSource::Asset { asset, time, info } = &ec.layers[0].source else {
        panic!("{:?}", ec.layers[0].source)
    };
    assert_eq!((asset, *time), (&p("/assets/clip"), secs(3.0)));
    assert_eq!(info.kind, "footage");
    assert_eq!(info.solid_color, None);
}

#[test]
fn solid_source_info() {
    let s = stage(|b| {
        b.prim("/assets", PrimType::FOLDER)
            .prim("/assets/red", PrimType::ASSET)
            .set("/assets/red", "kind", Value::Enum("solid".into()))
            .set("/assets/red", "width", Value::Int(640))
            .set("/assets/red", "height", Value::Int(360))
            .set(
                "/assets/red",
                "solid_color",
                Value::Color([1.0, 0.0, 0.0, 1.0]),
            );
        let l = b.layer("/comps/main", "red", "solid");
        b.set(&l, "source", Value::PrimRef(p("/assets/red"))).set(
            &l,
            "preserve_transparency",
            true,
        );
    });
    let ec = evaluate_comp(&s, &p("/comps/main"), Time::ZERO).unwrap();
    let l = &ec.layers[0];
    assert!(l.switches.preserve_transparency);
    let LayerSource::Asset { info, .. } = &l.source else {
        panic!()
    };
    assert_eq!((info.width, info.height), (640, 360));
    assert_eq!(info.solid_color, Some([1.0, 0.0, 0.0, 1.0]));
}

#[test]
fn motion_sample_preserves_layer_transforms_without_expanding_children() {
    let stage = stage(|b| {
        b.prim("/comps/inner", PrimType::COMP)
            .set("/comps/inner", "duration", Value::Time(secs(10.0)))
            .folder("/comps/inner/layers");
        b.layer("/comps/inner", "inside", "null");
        let layer = b.layer("/comps/main", "pre", "pre_comp");
        b.set(&layer, "source", Value::PrimRef(p("/comps/inner")))
            .set(&layer, "stretch", 200.0)
            .keys(
                &layer,
                "transform:rotation",
                vec![(0.0, Keyframe::linear(0.0)), (1.0, Keyframe::linear(90.0))],
            );
    });
    let mut eval = Evaluator::new();
    let path = p("/comps/main");
    let at = secs(1.0);
    let local = eval.evaluate_local(&stage, &path, at, &[]).unwrap();
    let full = eval.evaluate_comp(&stage, &path, at).unwrap();
    assert_eq!(local.layers[0].world_matrix, full.layers[0].world_matrix);
    assert!(
        matches!(&local.layers[0].source, LayerSource::Comp { nested: None, time, .. } if *time == secs(0.5))
    );
    assert!(matches!(
        &full.layers[0].source,
        LayerSource::Comp {
            nested: Some(_),
            ..
        }
    ));
}

#[test]
fn precomp_cycles_are_cut() {
    let s = stage(|b| {
        let l = b.layer("/comps/main", "self", "pre_comp");
        b.set(&l, "source", Value::PrimRef(p("/comps/main")));
    });
    let ec = evaluate_comp(&s, &p("/comps/main"), Time::ZERO).unwrap();
    let LayerSource::Comp { nested, .. } = &ec.layers[0].source else {
        panic!()
    };
    assert!(nested.is_none());
}

#[test]
fn motion_blur_sample_times() {
    let s = stage(|b| {
        b.set("/comps/main", "motion_blur", true).set(
            "/comps/main",
            "motion_blur_samples",
            Value::Int(4),
        );
        let a = b.layer("/comps/main", "blurred", "solid");
        b.layer("/comps/main", "sharp", "solid");
        b.set(&a, "motion_blur", true);
    });
    let t = FrameRate::FPS_30.frame_to_time(3);
    let ec = evaluate_comp(&s, &p("/comps/main"), t).unwrap();
    let times = &ec.layers[0].motion_blur_times;
    assert_eq!(times.len(), 4);
    // Default shutter 180° / -90°: centred on the frame, spanning half a frame.
    let span = times[3] - times[0];
    let frame = FrameRate::FPS_30.frame_duration();
    assert!((span.0 - frame.0 * 3 / 8).abs() <= 1, "{span:?}");
    assert!(times[0] < t && times[3] > t);
    assert!(ec.layers[1].motion_blur_times.is_empty());
}

#[test]
fn motion_blur_adaptive_limit() {
    let s = stage(|_| {});
    let ec = evaluate_comp(&s, &p("/comps/main"), Time::ZERO).unwrap();
    assert_eq!(ec.motion_blur.adaptive_limit, 128, "AE default");
    for (set, want) in [(40, 40), (4, 16), (999, 256)] {
        let s = stage(|b| {
            b.set("/comps/main", "motion_blur_adaptive_limit", Value::Int(set));
        });
        let ec = evaluate_comp(&s, &p("/comps/main"), Time::ZERO).unwrap();
        assert_eq!(ec.motion_blur.adaptive_limit, want, "{set}");
    }
}

#[test]
fn text_source_document() {
    let s = stage(|b| {
        let l = b.layer("/comps/main", "title", "text");
        b.keys(
            &l,
            "text:source",
            vec![
                (
                    0.0,
                    Keyframe::linear(Value::TextDocument(Box::new(TextDocument::new(
                        "Hello", "ArialMT", 72.0,
                    )))),
                ),
                (
                    1.0,
                    Keyframe::linear(Value::TextDocument(Box::new(TextDocument::new(
                        "World", "ArialMT", 72.0,
                    )))),
                ),
            ],
        );
    });
    let at = |t: f64| {
        evaluate_comp(&s, &p("/comps/main"), secs(t))
            .unwrap()
            .layers[0]
            .text
            .as_ref()
            .unwrap()
            .text
            .clone()
    };
    // Text documents only hold.
    assert_eq!(at(0.5), "Hello");
    assert_eq!(at(1.0), "World");
}

#[test]
fn masks_effects_and_contents() {
    let s = stage(|b| {
        let l = b.layer("/comps/main", "shape", "shape");
        let square = BezierPath {
            vertices: vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]],
            in_tangents: vec![[0.0; 2]; 3],
            out_tangents: vec![[0.0; 2]; 3],
            closed: true,
            feather: Vec::new(),
        };
        let mut big = square.clone();
        big.vertices = vec![[0.0, 0.0], [20.0, 0.0], [20.0, 20.0]];
        b.folder(&format!("{l}/masks"))
            .prim(&format!("{l}/masks/m1"), PrimType::MASK)
            .set(
                &format!("{l}/masks/m1"),
                "mode",
                Value::Enum("subtract".into()),
            )
            .keys(
                &format!("{l}/masks/m1"),
                "path",
                vec![
                    (0.0, Keyframe::linear(Value::Bezier(square.into()))),
                    (1.0, Keyframe::linear(Value::Bezier(big.into()))),
                ],
            )
            .folder(&format!("{l}/effects"))
            .prim(&format!("{l}/effects/blur"), PrimType::EFFECT)
            .set(
                &format!("{l}/effects/blur"),
                "match_name",
                "ADBE Gaussian Blur 2",
            )
            .keys(
                &format!("{l}/effects/blur"),
                "param:0001",
                vec![(0.0, Keyframe::linear(0.0)), (1.0, Keyframe::linear(20.0))],
            )
            .folder(&format!("{l}/contents"))
            .prim(&format!("{l}/contents/rect"), PrimType::RECT)
            .set(&format!("{l}/contents/rect"), "size", [50.0, 60.0]);
    });
    let ec = evaluate_comp(&s, &p("/comps/main"), secs(0.5)).unwrap();
    let l = &ec.layers[0];
    assert_eq!(l.masks.len(), 1);
    assert_eq!(l.masks[0].mode, "subtract");
    assert_eq!(l.masks[0].shape.vertices[2], [15.0, 15.0]);
    assert_eq!(l.masks[0].opacity, 1.0);
    assert_eq!(l.effects[0].match_name, "ADBE Gaussian Blur 2");
    assert_eq!(l.effects[0].param(1), Some(&Value::Float(10.0)));
    let rect = &l.contents[0];
    assert_eq!(rect.get("size"), Some(&Value::Vec2([50.0, 60.0])));
    // Animatable schema attributes without an opinion are filled with defaults.
    assert_eq!(rect.get("roundness"), Some(&Value::Float(0.0)));
}

#[test]
fn two_node_camera_aims_at_point_of_interest() {
    let s = stage(|b| {
        let cam = b.layer("/comps/main", "cam", "camera");
        b.set(&cam, "transform:position", [960.0, 540.0, -1000.0])
            .set(
                &cam,
                "transform:point_of_interest",
                [1960.0, 540.0, -1000.0],
            );
    });
    let ec = evaluate_comp(&s, &p("/comps/main"), Time::ZERO).unwrap();
    assert_eq!(ec.camera, Some(0));
    let cam = ec.layers[0].camera.unwrap();
    assert!(cam.two_node);
    // Looking along +x: local +z maps to comp +x.
    let fwd = cam.world_matrix.transform_vector3(DVec3::Z);
    close(fwd, DVec3::X);
}

#[test]
fn evaluate_attribute_uses_layer_time_and_defaults() {
    let s = stage(|b| {
        let l = b.layer("/comps/main", "l", "null");
        b.set(&l, "start_time", Value::Time(secs(1.0))).keys(
            &l,
            "transform:opacity",
            vec![(0.0, Keyframe::linear(0.0)), (1.0, Keyframe::linear(100.0))],
        );
    });
    let l = p("/comps/main/layers/l");
    let v = evaluate_attribute(&s, &l, "transform:opacity", secs(1.5)).unwrap();
    assert_eq!(v, Value::Float(50.0));
    let v = evaluate_attribute(&s, &l, "transform:scale", secs(1.5)).unwrap();
    assert_eq!(v, Value::Vec3([100.0; 3]));
    assert!(matches!(
        evaluate_attribute(&s, &l, "no_such_attr", Time::ZERO),
        Err(EvalError::NoValue { .. })
    ));
    assert!(matches!(
        evaluate_comp(&s, &l, Time::ZERO),
        Err(EvalError::NotAComp(_))
    ));
}

#[test]
fn evaluator_cache_invalidates_on_events() {
    let mut s = stage(|b| {
        b.layer("/comps/main", "l", "null");
    });
    let mut ev = Evaluator::new();
    let comp = p("/comps/main");
    assert_eq!(
        ev.evaluate_comp(&s, &comp, Time::ZERO).unwrap().layers[0]
            .transform
            .rotation
            .z,
        0.0
    );
    let (_, event) = s
        .transact(&AuthorId::new("user:test").unwrap(), "rotate", |tx| {
            tx.apply(Op::SetAttr {
                path: p("/comps/main/layers/l"),
                attr: "transform:rotation".into(),
                spec: Some(AttrSpec::with_value(45.0)),
            })
        })
        .unwrap();
    // Stale until invalidated.
    assert_eq!(
        ev.evaluate_comp(&s, &comp, Time::ZERO).unwrap().layers[0]
            .transform
            .rotation
            .z,
        0.0
    );
    ev.invalidate(&event);
    assert_eq!(
        ev.evaluate_comp(&s, &comp, Time::ZERO).unwrap().layers[0]
            .transform
            .rotation
            .z,
        45.0
    );
}

/// Edits inside one layer recompile that layer only; a parent set later and
/// a layer added later (the layer list changed) still show.
#[test]
fn evaluator_recompiles_changed_layers_and_new_structure() {
    let mut s = stage(|b| {
        b.layer("/comps/main", "a", "null");
        b.layer("/comps/main", "b", "null");
    });
    let author = AuthorId::new("user:test").unwrap();
    let mut ev = Evaluator::new();
    let comp = p("/comps/main");
    let eval = |ev: &mut Evaluator, s: &Stage| ev.evaluate_comp(s, &comp, Time::ZERO).unwrap();
    assert_eq!(eval(&mut ev, &s).layers.len(), 2);
    let edit = |s: &mut Stage, ev: &mut Evaluator, f: &dyn Fn(&mut B<'_, '_>)| {
        let (_, event) = s
            .transact(&author, "edit", |tx| {
                f(&mut B(tx));
                Ok::<_, bae_model::ModelError>(())
            })
            .unwrap();
        ev.invalidate(&event);
    };
    edit(&mut s, &mut ev, &|b| {
        b.set("/comps/main/layers/b", "transform:rotation", 30.0);
    });
    let out = eval(&mut ev, &s);
    let rotation = |out: &bae_anim::EvaluatedComp, name: &str| {
        out.layers
            .iter()
            .find(|l| l.path.name() == name)
            .unwrap()
            .transform
            .rotation
            .z
    };
    assert_eq!((rotation(&out, "a"), rotation(&out, "b")), (0.0, 30.0));
    edit(&mut s, &mut ev, &|b| {
        b.set(
            "/comps/main/layers/a",
            "parent",
            Value::PrimRef(p("/comps/main/layers/b")),
        );
    });
    let out = eval(&mut ev, &s);
    let a = out.layers.iter().find(|l| l.path.name() == "a").unwrap();
    assert!(a.parent.is_some(), "the new parent shows");
    edit(&mut s, &mut ev, &|b| {
        b.layer("/comps/main", "c", "null");
    });
    assert_eq!(eval(&mut ev, &s).layers.len(), 3);
}

#[test]
fn evaluated_comp_serializes_to_json() {
    let s = stage(|b| {
        b.layer("/comps/main", "l", "solid");
    });
    let ec = evaluate_comp(&s, &p("/comps/main"), Time::ZERO).unwrap();
    let json = serde_json::to_value(&ec).unwrap();
    assert_eq!(json["layers"][0]["kind"], "solid");
    assert_eq!(json["layers"][0]["source"]["kind"], "none");
}

#[test]
fn text_animator_samples_only_authored_properties_and_samples_nested_selector() {
    let mut stage = stage(|b| {
        b.layer("/comps/main", "text", "text");
    });
    let registry = bae_model::CommandRegistry::with_builtins();
    let layer = "/comps/main/layers/text";
    let group = format!("{layer}/animators/title");
    let mut command = |id, params| {
        registry
            .execute(&mut stage, &AuthorId::new("user:test").unwrap(), id, params)
            .unwrap();
    };
    use serde_json::json;
    command(
        "text.create_animator",
        json!({"layer":layer, "name":"title"}),
    );
    for (sec, opacity) in [(0.0, 20.0), (1.0, 80.0)] {
        command(
            "key.set",
            json!({"path":group,"attr":"animator:opacity","time":secs(sec),"keyframe":Keyframe::linear(opacity)}),
        );
    }
    command(
        "attr.set_expression",
        json!({"path":format!("{group}/range"),"attr":"end","source":"time * 100"}),
    );
    let result = evaluate_comp(&stage, &p("/comps/main"), secs(0.5)).unwrap();
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    let animator = &result.layers[0].text_animators[0];
    assert_eq!(animator.f64("animator:opacity"), Some(50.0));
    assert!(animator.get("animator:fill_color").is_none());
    assert_eq!(animator.children[0].f64("end"), Some(50.0));
}

/// Essential Graphics: two layers show one pre-comp; the first overrides the
/// opacity the pre-comp publishes (statically, then with keys in its layer
/// time), the second shows the pre-comp's own value.
#[test]
fn essential_properties_change_one_instance_only() {
    let build = |keyed: bool| {
        stage(|b| {
            b.prim("/comps/inner", PrimType::COMP)
                .set("/comps/inner", "duration", Value::Time(secs(10.0)))
                .folder("/comps/inner/layers");
            let inner = b.layer("/comps/inner", "card", "solid");
            b.set(&inner, "transform:opacity", 80.0);
            b.folder("/comps/inner/essential")
                .prim(
                    "/comps/inner/essential/Property_1",
                    PrimType::ESSENTIAL_PROPERTY,
                )
                .set(
                    "/comps/inner/essential/Property_1",
                    "target",
                    Value::PrimRef(p(&inner)),
                )
                .set(
                    "/comps/inner/essential/Property_1",
                    "target_attr",
                    Value::String("transform:opacity".into()),
                )
                .set(
                    "/comps/inner/essential/Property_1",
                    "name",
                    Value::String("Card Opacity".into()),
                );
            for name in ["a", "b"] {
                let l = b.layer("/comps/main", name, "pre_comp");
                b.set(&l, "source", Value::PrimRef(p("/comps/inner")));
            }
            if keyed {
                b.keys(
                    "/comps/main/layers/a",
                    "essential:Property_1",
                    vec![(0.0, Keyframe::linear(0.0)), (2.0, Keyframe::linear(40.0))],
                );
            } else {
                b.set("/comps/main/layers/a", "essential:Property_1", 30.0);
            }
        })
    };
    let nested_opacity = |s: &Stage, layer: usize, t: f64| {
        let ec = evaluate_comp(s, &p("/comps/main"), secs(t)).unwrap();
        let LayerSource::Comp { nested, .. } = &ec.layers[layer].source else {
            panic!()
        };
        nested.as_ref().unwrap().layers[0].opacity
    };
    let s = build(false);
    let sample = Evaluator::new()
        .evaluate_local(
            &s,
            &p("/comps/inner"),
            secs(0.0),
            &[(&p("/comps/main/layers/a"), secs(0.0))],
        )
        .unwrap();
    assert!((sample.layers[0].opacity - 0.3).abs() < 1e-9);
    assert!((nested_opacity(&s, 0, 0.0) - 0.3).abs() < 1e-9);
    assert!((nested_opacity(&s, 1, 0.0) - 0.8).abs() < 1e-9);
    let s = build(true);
    assert!((nested_opacity(&s, 0, 1.0) - 0.2).abs() < 1e-9);
    assert!((nested_opacity(&s, 1, 1.0) - 0.8).abs() < 1e-9);
    // One evaluator, the override changed: the instance is compiled again.
    let mut s = build(false);
    let mut ev = Evaluator::new();
    let first = ev.evaluate_comp(&s, &p("/comps/main"), Time::ZERO).unwrap();
    let LayerSource::Comp { nested, .. } = &first.layers[0].source else {
        panic!()
    };
    assert!((nested.as_ref().unwrap().layers[0].opacity - 0.3).abs() < 1e-9);
    let ((), event) = s
        .transact(&AuthorId::new("user:test").unwrap(), "edit", |tx| {
            B(tx).set("/comps/main/layers/a", "essential:Property_1", 55.0);
            Ok::<_, bae_model::ModelError>(())
        })
        .unwrap();
    ev.invalidate(&event);
    let second = ev.evaluate_comp(&s, &p("/comps/main"), Time::ZERO).unwrap();
    let LayerSource::Comp { nested, .. } = &second.layers[0].source else {
        panic!()
    };
    assert!((nested.as_ref().unwrap().layers[0].opacity - 0.55).abs() < 1e-9);
}

/// A comp can publish a property of a comp further in. The value of the
/// outermost layer counts, its keys in the time of the property's comp (AE
/// 26.2.1: what it draws of these comps, with an opacity published by the two
/// comps around "deep").
#[test]
fn essential_properties_of_comps_further_in() {
    let build = |late: f64| {
        stage(|b| {
            for comp in ["deep", "inner", "middle", "outer"] {
                let comp = format!("/comps/{comp}");
                b.prim(&comp, PrimType::COMP)
                    .set(&comp, "duration", Value::Time(secs(4.0)))
                    .folder(&format!("{comp}/layers"));
            }
            let card = b.layer("/comps/deep", "card", "solid");
            b.set(&card, "transform:opacity", 10.0);
            for comp in ["inner", "middle"] {
                let list = format!("/comps/{comp}/essential");
                let entry = format!("{list}/Property_1");
                b.folder(&list)
                    .prim(&entry, PrimType::ESSENTIAL_PROPERTY)
                    .set(&entry, "target", Value::PrimRef(p(&card)))
                    .set(&entry, "name", Value::String("Level".into()))
                    .set(
                        &entry,
                        "target_attr",
                        Value::String("transform:opacity".into()),
                    );
            }
            let mut show = |comp: &str, of: &str, start: f64| {
                let l = b.layer(&format!("/comps/{comp}"), of, "pre_comp");
                b.set(&l, "source", Value::PrimRef(p(&format!("/comps/{of}"))))
                    .set(&l, "start_time", Value::Time(secs(start)));
                l
            };
            show("inner", "deep", late);
            let inner = show("middle", "inner", late / 2.0);
            let middle = show("outer", "middle", 0.0);
            show("main", "middle", 0.0);
            let keys = |at: [f64; 2], value: [f64; 2]| {
                [0, 1].map(|i| (at[i], Keyframe::linear(value[i]))).to_vec()
            };
            let start = late / 2.0;
            b.keys(
                &inner,
                "essential:Property_1",
                keys([0.4 + late - start, 2.0 - start], [20.0, 60.0]),
            );
            b.keys(
                &middle,
                "essential:Property_1",
                keys([1.0, 3.0], [30.0, 90.0]),
            );
        })
    };
    fn card(ec: &EvaluatedComp) -> f64 {
        match &ec.layers[0].source {
            LayerSource::Comp { nested, .. } => card(nested.as_ref().unwrap()),
            _ => ec.layers[0].opacity * 100.0,
        }
    }
    // The alpha AE draws, in percent, at 0, 0.8, 1.6 … seconds; `None`: not there yet.
    let drawn = |late: f64, comp: &str, aes: [Option<f64>; 5]| {
        let s = build(late);
        for (i, ae) in aes.into_iter().enumerate() {
            let at = secs(i as f64 * 0.8);
            let ec = evaluate_comp(&s, &p(&format!("/comps/{comp}")), at).unwrap();
            if let Some(ae) = ae {
                let ours = card(&ec);
                assert!(
                    (ours - ae).abs() < 0.3,
                    "{comp} {late} at {at:?}: {ours}, AE {ae}"
                );
            }
        }
    };
    let all = |v: [f64; 5]| v.map(Some);
    drawn(0.0, "inner", all([10.2; 5]));
    drawn(0.0, "middle", all([20.0, 30.2, 50.2, 60.0, 60.0]));
    drawn(0.0, "main", all([20.0, 30.2, 50.2, 60.0, 60.0]));
    drawn(0.0, "outer", all([30.2, 30.2, 47.8, 72.2, 90.2]));
    drawn(
        0.6,
        "middle",
        [None, None, Some(20.0), Some(52.2), Some(60.0)],
    );
    drawn(
        0.6,
        "outer",
        [None, None, Some(30.2), Some(45.1), Some(69.0)],
    );
}

#[test]
fn essential_keys_follow_layer_time_under_time_remap() {
    let s = stage(|b| {
        b.prim("/comps/inner", PrimType::COMP)
            .set("/comps/inner", "duration", Value::Time(secs(10.0)))
            .folder("/comps/inner/layers");
        let inner = b.layer("/comps/inner", "card", "solid");
        b.set(&inner, "transform:opacity", 80.0);
        b.folder("/comps/inner/essential")
            .prim(
                "/comps/inner/essential/Property_1",
                PrimType::ESSENTIAL_PROPERTY,
            )
            .set(
                "/comps/inner/essential/Property_1",
                "target",
                Value::PrimRef(p(&inner)),
            )
            .set(
                "/comps/inner/essential/Property_1",
                "target_attr",
                Value::String("transform:opacity".into()),
            );
        let l = b.layer("/comps/main", "a", "pre_comp");
        // The pre-comp plays backwards from 4 s.
        b.set(&l, "source", Value::PrimRef(p("/comps/inner")))
            .set(&l, "time_remap_enabled", true)
            .keys(
                &l,
                "time_remap",
                vec![
                    (0.0, Keyframe::linear(Value::Time(secs(4.0)))),
                    (2.0, Keyframe::linear(Value::Time(secs(0.0)))),
                ],
            )
            .keys(
                &l,
                "essential:Property_1",
                vec![(0.0, Keyframe::linear(0.0)), (2.0, Keyframe::linear(40.0))],
            );
    });
    // One evaluator across frames: the held value follows the layer time.
    let mut ev = Evaluator::new();
    for (t, want) in [(0.5, 0.1), (1.5, 0.3), (0.5, 0.1)] {
        let ec = ev.evaluate_comp(&s, &p("/comps/main"), secs(t)).unwrap();
        let LayerSource::Comp { nested, time, .. } = &ec.layers[0].source else {
            panic!()
        };
        assert_eq!(*time, secs(4.0 - 2.0 * t));
        let opacity = nested.as_ref().unwrap().layers[0].opacity;
        assert!((opacity - want).abs() < 1e-9, "{t}: {opacity}");
    }
}

/// Essential Property keys are in the pre-comp layer's time, which is the
/// pre-comp's: a published property of a layer starting elsewhere in the
/// pre-comp follows them at the pre-comp's time (AE: the layer's value at
/// comp time t is the keys' value at the pre-comp layer's time).
#[test]
fn essential_keys_are_in_the_precomp_time() {
    let s = stage(|b| {
        b.prim("/comps/inner", PrimType::COMP)
            .set("/comps/inner", "duration", Value::Time(secs(10.0)))
            .folder("/comps/inner/layers");
        let card = b.layer("/comps/inner", "card", "solid");
        b.set(&card, "start_time", Value::Time(secs(-1.0)))
            .set(&card, "transform:opacity", 80.0)
            .folder("/comps/inner/essential")
            .prim(
                "/comps/inner/essential/Property_1",
                PrimType::ESSENTIAL_PROPERTY,
            )
            .set(
                "/comps/inner/essential/Property_1",
                "target",
                Value::PrimRef(p(&card)),
            )
            .set(
                "/comps/inner/essential/Property_1",
                "target_attr",
                Value::String("transform:opacity".into()),
            );
        let l = b.layer("/comps/main", "a", "pre_comp");
        b.set(&l, "source", Value::PrimRef(p("/comps/inner"))).keys(
            &l,
            "essential:Property_1",
            vec![(0.0, Keyframe::linear(0.0)), (2.0, Keyframe::linear(40.0))],
        );
    });
    for (t, opacity) in [(0.0, 0.0), (1.0, 0.2), (2.0, 0.4)] {
        let ec = evaluate_comp(&s, &p("/comps/main"), secs(t)).unwrap();
        let LayerSource::Comp { nested, .. } = &ec.layers[0].source else {
            panic!()
        };
        let o = nested.as_ref().unwrap().layers[0].opacity;
        assert!((o - opacity).abs() < 1e-9, "{t} s: {o}");
    }
}

/// What wiggles by itself runs on the layer's time, and its rate and
/// Correlation hold each key's value until the next (AE 26.2.1). A layer
/// knows its place in the comp.
#[test]
fn wiggles_run_on_the_layers_time_and_hold_their_rate() {
    let s = stage(|b| {
        b.layer("/comps/main", "above", "null");
        let l = b.layer("/comps/main", "t", "text");
        b.set(&l, "start_time", Value::Time(secs(1.0)))
            .set(&l, "stretch", 200.0);
        let animator = format!("{l}/animators/a");
        let selector = format!("{animator}/wiggly");
        let keys = |a: f64, b: f64| vec![(0.0, Keyframe::linear(a)), (1.0, Keyframe::linear(b))];
        b.folder(&format!("{l}/animators"))
            .prim(&animator, PrimType::TEXT_ANIMATOR)
            .prim(&selector, PrimType::TEXT_SELECTOR)
            .set(&selector, "selector_type", Value::Enum("wiggly".into()))
            .keys(&selector, "wiggles_per_second", keys(1.0, 5.0))
            .keys(&selector, "correlation", keys(60.0, 90.0))
            .keys(&selector, "temporal_phase", keys(0.0, 100.0));
    });
    for (t, time, rate, correlation, phase) in
        [(2.0, 0.5, 1.0, 60.0, 50.0), (4.0, 1.5, 5.0, 90.0, 100.0)]
    {
        let ec = evaluate_comp(&s, &p("/comps/main"), secs(t)).unwrap();
        assert_eq!(ec.layers[1].index, 1);
        let wiggly = &ec.layers[1].text_animators[0].children[0];
        let got = [
            "time",
            "wiggles_per_second",
            "correlation",
            "temporal_phase",
        ]
        .map(|a| wiggly.f64(a).unwrap());
        assert_eq!(got, [time, rate, correlation, phase], "{t} s");
    }
}

/// A comp made shorter ends the layers that show it there: AE 26.2.1's in and out points of eight
/// of them, their comp made 2 seconds from 10, and again when it is 8 (they keep their own).
#[test]
fn a_layer_ends_with_the_comp_it_shows() {
    // Start, stretch, in and out as set; in and out at 2 and at 8 seconds.
    let layers = [
        ("plain", [0.0, 100.0, 0.0, 10.0], [0.0, 2.0], [0.0, 8.0]),
        ("late", [3.0, 100.0, 3.0, 13.0], [3.0, 5.0], [3.0, 11.0]),
        ("trimmed", [0.0, 100.0, 1.0, 6.0], [1.0, 2.0], [1.0, 6.0]),
        ("past it", [0.0, 100.0, 5.0, 8.0], [2.0, 2.0], [5.0, 8.0]),
        ("slower", [0.0, 150.0, 0.0, 15.0], [0.0, 3.0], [0.0, 12.0]),
        (
            "backwards",
            [12.0, -100.0, 12.0, 2.0],
            [12.0, 10.0],
            [12.0, 4.0],
        ),
        (
            "remapped",
            [0.0, 100.0, 0.0, 15.0],
            [0.0, 15.0],
            [0.0, 15.0],
        ),
        // One without an out point of its own.
        (
            "to the end",
            [0.0, 100.0, 0.0, f64::NAN],
            [0.0, 2.0],
            [0.0, 8.0],
        ),
    ];
    let main = "/comps/main";
    let mut s = stage(|b| {
        b.set(main, "duration", Value::Time(secs(20.0)))
            .prim("/comps/inner", PrimType::COMP)
            .folder("/comps/inner/layers");
        for (name, [start, stretch, from, to], ..) in &layers {
            let l = b.layer(main, &name.replace(' ', "_"), "pre_comp");
            b.set(&l, "source", Value::PrimRef(p("/comps/inner")))
                .set(&l, "start_time", Value::Time(secs(*start)))
                .set(&l, "stretch", *stretch)
                .set(&l, "in_point", Value::Time(secs(*from)));
            if !to.is_nan() {
                b.set(&l, "out_point", Value::Time(secs(*to)));
            }
            if *name == "remapped" {
                b.set(&l, "time_remap_enabled", true);
            }
        }
    });
    let mut evaluator = Evaluator::new();
    for (duration, which) in [(2.0, 0), (8.0, 1)] {
        let author = AuthorId::new("user:test").unwrap();
        let length = |tx: &mut Transaction<'_>| {
            B(tx).set("/comps/inner", "duration", Value::Time(secs(duration)));
            Ok::<_, bae_model::ModelError>(())
        };
        let ((), event) = s.transact(&author, "length", length).unwrap();
        evaluator.invalidate(&event);
        let ec = evaluator.evaluate_comp(&s, &p(main), secs(2.5)).unwrap();
        for (l, (name, _, short, long)) in ec.layers.iter().zip(&layers) {
            let [from, to] = [short, long][which];
            let spans = [l.timing.in_point, l.timing.out_point];
            assert_eq!(spans, [secs(*from), secs(*to)], "{name} at {duration} s");
            let on = from.min(*to) <= 2.5 && 2.5 < from.max(*to);
            assert_eq!(l.active, on, "{name} at {duration} s");
        }
    }
}
