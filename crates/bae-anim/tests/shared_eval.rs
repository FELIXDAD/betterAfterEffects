//! `Evaluator::evaluate_comp_shared`: whatever it keeps from earlier frames,
//! every result is exactly what a fresh evaluator gives.

use std::sync::Arc;

use bae_anim::{AttrOverride, EvaluatedComp, Evaluator, Pace};
use bae_model::{
    AttrSpec, AuthorId, Expression, Keyframe, ModelError, Op, PrimPath, PrimType, Stage,
    StageEvent, Sublayer, TextDocument, Time, Transaction, Value,
};

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

fn secs(s: f64) -> Time {
    Time::from_seconds(s)
}

const MAIN: &str = "/comps/main";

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
    fn remove(&mut self, path: &str) -> &mut Self {
        self.0.apply(Op::DeletePrim { path: p(path) }).unwrap();
        self
    }
    fn spec(&mut self, path: &str, attr: &str, spec: AttrSpec) -> &mut Self {
        self.0
            .apply(Op::SetAttr {
                path: p(path),
                attr: attr.into(),
                spec: Some(spec),
            })
            .unwrap();
        self
    }
    fn set(&mut self, path: &str, attr: &str, v: impl Into<Value>) -> &mut Self {
        self.spec(path, attr, AttrSpec::with_value(v.into()))
    }
    fn expr(&mut self, path: &str, attr: &str, v: impl Into<Value>, src: &str) -> &mut Self {
        self.spec(
            path,
            attr,
            AttrSpec {
                value: Some(v.into()),
                expression: Some(Expression::new(src)),
                ..Default::default()
            },
        )
    }
    fn keys(&mut self, path: &str, attr: &str, keys: Vec<(f64, Value)>) -> &mut Self {
        let mut spec = AttrSpec::default();
        for (t, v) in keys {
            spec.keyframes.insert(secs(t), Keyframe::linear(v));
        }
        self.spec(path, attr, spec)
    }
    fn comp(&mut self, path: &str) -> &mut Self {
        self.prim(path, PrimType::COMP)
            .set(path, "duration", Value::Time(secs(10.0)))
            .prim(&format!("{path}/layers"), PrimType::FOLDER)
    }
    fn layer(&mut self, comp: &str, name: &str, kind: &str) -> String {
        let path = format!("{comp}/layers/{name}");
        self.prim(&path, PrimType::LAYER)
            .set(&path, "kind", Value::Enum(kind.into()))
            .set(&path, "name", name);
        path
    }
}

fn layer(name: &str) -> String {
    format!("{MAIN}/layers/{name}")
}

/// A comp with what makes layers depend on each other: parenting, an
/// expression reading another layer, one looking a layer up by a name no
/// layer has yet, solo, a camera that 3D layers turn towards, a layer
/// oriented along its path, a pre-comp showing a pre-comp; and layers that
/// depend on nothing else (keys, an expression reading only its own
/// property, text, masks, effects).
fn project() -> Stage {
    let mut stage = Stage::new();
    stage
        .transact(&AuthorId::new("user:test").unwrap(), "build", |tx| {
            let mut b = B(tx);
            b.prim("/comps", PrimType::FOLDER).comp(MAIN);
            b.comp("/comps/deep");
            let spin = b.layer("/comps/deep", "spin", "null");
            b.keys(
                &spin,
                "transform:rotation",
                vec![(0.0, 0.0.into()), (2.0, 90.0.into())],
            );
            b.comp("/comps/inner");
            let shows = b.layer("/comps/inner", "shows", "pre_comp");
            b.set(&shows, "source", Value::PrimRef(p("/comps/deep")));

            let parent = b.layer(MAIN, "parent", "null");
            b.keys(
                &parent,
                "transform:rotation",
                vec![(0.0, 0.0.into()), (4.0, 120.0.into())],
            );
            let child = b.layer(MAIN, "child", "solid");
            b.set(&child, "parent", Value::PrimRef(p(&parent))).expr(
                &child,
                "transform:position",
                [100.0, 50.0],
                "wiggle(2, 40)",
            );
            let mover = b.layer(MAIN, "mover", "solid");
            b.set(&mover, "transform:position", [300.0, 200.0]);
            let reader = b.layer(MAIN, "reader", "null");
            b.expr(
                &reader,
                "transform:rotation",
                0.0,
                r#"thisComp.layer("mover").transform.position[0] / 10"#,
            );
            let spinner = b.layer(MAIN, "spinner", "shape");
            b.expr(&spinner, "transform:rotation", 0.0, "time * 45 + index");
            let path = b.layer(MAIN, "path", "solid");
            b.set(&path, "auto_orient", "along_path").keys(
                &path,
                "transform:position",
                vec![(0.0, [0.0, 0.0].into()), (4.0, [400.0, 300.0].into())],
            );
            let cam = b.layer(MAIN, "cam", "camera");
            b.set(&cam, "transform:position", [960.0, 540.0, -1500.0]);
            let card = b.layer(MAIN, "card", "solid");
            b.set(&card, "three_d", true)
                .set(&card, "auto_orient", "towards_point_of_interest")
                .set(&card, "transform:position", [500.0, 300.0, 0.0]);
            let title = b.layer(MAIN, "title", "text");
            b.set(
                &title,
                "text:source_text",
                Value::TextDocument(Box::new(TextDocument::new("Hello", "ArialMT", 50.0))),
            );
            let blurred = b.layer(MAIN, "blurred", "solid");
            b.prim(&format!("{blurred}/effects"), PrimType::FOLDER)
                .prim(&format!("{blurred}/effects/blur"), PrimType::EFFECT)
                .set(
                    &format!("{blurred}/effects/blur"),
                    "match_name",
                    "ADBE Gaussian Blur 2",
                )
                .keys(
                    &format!("{blurred}/effects/blur"),
                    "param:0001",
                    vec![(0.0, 0.0.into()), (2.0, 20.0.into())],
                );
            let pre = b.layer(MAIN, "pre", "pre_comp");
            b.set(&pre, "source", Value::PrimRef(p("/comps/inner")));
            let finder = b.layer(MAIN, "finder", "null");
            b.expr(
                &finder,
                "transform:rotation",
                0.0,
                r#"thisComp.layer("found").transform.rotation + 1"#,
            );
            Ok::<_, bae_model::ModelError>(())
        })
        .unwrap();
    stage
}

fn edit(stage: &mut Stage, f: impl FnOnce(&mut B<'_, '_>)) -> StageEvent {
    stage
        .transact(&AuthorId::new("user:test").unwrap(), "edit", |tx| {
            f(&mut B(tx));
            Ok::<_, bae_model::ModelError>(())
        })
        .unwrap()
        .1
}

/// Every bit of an evaluation (`{:?}` prints each float exactly).
fn bits(c: &EvaluatedComp) -> String {
    format!("{c:?}")
}

/// [`bits`] without the layers' `depends_on`: which layers expressions read
/// is noted when they run, and an evaluator that compiled the comp before
/// serves expressions found to give the same value at every time without
/// running them (only a new one notes those).
fn values(c: &EvaluatedComp) -> String {
    fn strip(c: &mut EvaluatedComp) {
        for l in &mut c.layers {
            l.depends_on.clear();
            if let bae_anim::LayerSource::Comp {
                nested: Some(n), ..
            } = &mut l.source
            {
                strip(n);
            }
        }
    }
    let mut c = c.clone();
    strip(&mut c);
    bits(&c)
}

/// What a new evaluator gives at `time` with `overrides`.
fn fresh(stage: &Stage, time: Time, overrides: &[AttrOverride]) -> String {
    // (Of a stage of its own: what others compiled of this one, it would use.)
    let layers = stage.sublayers().map(|l| Sublayer::from_mirror(l.mirror()));
    let stage = &Stage::from_sublayers(layers.collect()).unwrap();
    let mut ev = Evaluator::new();
    ev.set_overrides(overrides.to_vec());
    values(&ev.evaluate_comp(stage, &p(MAIN), time).unwrap())
}

/// `shared` (through [`Evaluator::evaluate_comp_shared`]) and `plain`
/// (through [`Evaluator::evaluate_comp`]) told the same edits.
struct Pair {
    shared: Evaluator,
    plain: Evaluator,
}

impl Pair {
    fn invalidate(&mut self, event: &StageEvent) {
        self.shared.invalidate(event);
        self.plain.invalidate(event);
    }

    fn set_overrides(&mut self, overrides: &[AttrOverride]) {
        self.shared.set_overrides(overrides.to_vec());
        self.plain.set_overrides(overrides.to_vec());
    }

    /// The shared evaluation, checked bit for bit against the plain one and
    /// against a new evaluator's values.
    fn check(
        &mut self,
        stage: &Stage,
        time: Time,
        overrides: &[AttrOverride],
        what: &str,
    ) -> Arc<EvaluatedComp> {
        let comp = p(MAIN);
        let out = self
            .shared
            .evaluate_comp_shared(stage, &comp, time)
            .unwrap();
        let plain = self.plain.evaluate_comp(stage, &comp, time).unwrap();
        assert_eq!(bits(&out), bits(&plain), "{what}");
        assert_eq!(
            values(&out),
            fresh(stage, time, overrides),
            "{what}: values"
        );
        // What stays the same at every time is known as well, though its expressions were
        // not evaluated again.
        let paces = |c: &EvaluatedComp| {
            let layers = c.layers.iter().map(|l| (l.name.to_string(), l.pace));
            (c.pace, layers.collect::<Vec<_>>())
        };
        let mut new = Evaluator::new();
        new.set_overrides(overrides.to_vec());
        let new = new.evaluate_comp(stage, &comp, time).unwrap();
        assert_eq!(paces(&out), paces(&new), "{what}: paces");
        out
    }
}

#[test]
fn shared_evaluations_match_plain_ones_after_every_edit() {
    let mut stage = project();
    let mut ev = Pair {
        shared: Evaluator::new(),
        plain: Evaluator::new(),
    };
    let comp = p(MAIN);
    let t = secs(1.0);
    let first = ev.check(&stage, t, &[], "first");
    assert!(
        !first.errors.is_empty(),
        "no layer is named `found` yet: {:?}",
        first.errors
    );
    let again = ev.shared.evaluate_comp_shared(&stage, &comp, t).unwrap();
    assert!(Arc::ptr_eq(&first, &again), "nothing changed: the same one");
    drop((first, again));

    type Edit = Box<dyn FnOnce(&mut B<'_, '_>)>;
    let edits: Vec<(&str, Edit)> = vec![
        // Name lookups find the layer now (the result had errors before).
        (
            "rename",
            Box::new(|b| {
                b.set(&layer("title"), "name", "found");
            }),
        ),
        // A layer that only others read.
        (
            "moved",
            Box::new(|b| {
                b.set(&layer("mover"), "transform:position", [700.0, 200.0]);
            }),
        ),
        // A parent: its child's matrices follow.
        (
            "parent",
            Box::new(|b| {
                b.set(&layer("parent"), "transform:position", [50.0, 60.0]);
            }),
        ),
        // The active camera: the 3D layer turned towards it follows.
        (
            "camera",
            Box::new(|b| {
                b.set(&layer("cam"), "transform:position", [200.0, 540.0, -900.0]);
            }),
        ),
        // Solo: every other layer stops showing.
        (
            "solo",
            Box::new(|b| {
                b.set(&layer("blurred"), "solo", true);
            }),
        ),
        (
            "effect",
            Box::new(|b| {
                b.set(
                    &format!("{}/effects/blur", layer("blurred")),
                    "param:0001",
                    7.0,
                );
            }),
        ),
        (
            "unsolo",
            Box::new(|b| {
                b.set(&layer("blurred"), "solo", false);
            }),
        ),
        // Inside a pre-comp of a pre-comp: no layer of this comp changed.
        (
            "deep",
            Box::new(|b| {
                b.set("/comps/deep/layers/spin", "transform:scale", [50.0, 50.0]);
            }),
        ),
        // Elsewhere entirely.
        (
            "other comp",
            Box::new(|b| {
                b.comp("/comps/other");
            }),
        ),
        (
            "text",
            Box::new(|b| {
                b.set(
                    &layer("title"),
                    "text:source_text",
                    Value::TextDocument(Box::new(TextDocument::new("Changed", "ArialMT", 50.0))),
                );
            }),
        ),
        (
            "own expression",
            Box::new(|b| {
                b.expr(
                    &layer("spinner"),
                    "transform:rotation",
                    0.0,
                    "time * 90 - index",
                );
            }),
        ),
        // The comp's settings: everything again.
        (
            "comp",
            Box::new(|b| {
                b.set(MAIN, "width", 1280.0);
            }),
        ),
        // The layer list.
        (
            "removed",
            Box::new(|b| {
                b.remove(&layer("blurred"));
            }),
        ),
        (
            "added",
            Box::new(|b| {
                let l = b.layer(MAIN, "late", "solid");
                b.set(&l, "transform:position", [10.0, 20.0]);
            }),
        ),
        // One whose expression is a number, others changing beside it, and itself.
        (
            "a number",
            Box::new(|b| {
                let l = b.layer(MAIN, "number", "solid");
                b.expr(&l, "transform:opacity", 40.0, "value * 2");
            }),
        ),
        (
            "beside a number",
            Box::new(|b| {
                b.set(&layer("late"), "transform:position", [30.0, 20.0]);
            }),
        ),
        (
            "a number no more",
            Box::new(|b| {
                b.expr(&layer("number"), "transform:opacity", 40.0, "time * 9");
            }),
        ),
        (
            "beside what moves",
            Box::new(|b| {
                b.set(&layer("late"), "transform:position", [50.0, 20.0]);
            }),
        ),
    ];
    for (name, f) in edits {
        let event = edit(&mut stage, f);
        ev.invalidate(&event);
        let out = ev.check(&stage, t, &[], name);
        let again = ev.shared.evaluate_comp_shared(&stage, &comp, t).unwrap();
        assert!(Arc::ptr_eq(&out, &again), "after {name}: kept");
    }
    assert!(
        ev.shared
            .evaluate_comp_shared(&stage, &comp, t)
            .unwrap()
            .errors
            .is_empty()
    );

    // Values dragged in a panel, then let go.
    for (name, overrides) in [
        (
            "drag",
            vec![AttrOverride {
                prim: p(&layer("mover")),
                attr: "transform:position".into(),
                spec: AttrSpec::with_value(Value::Vec2([900.0, 100.0])),
            }],
        ),
        (
            "drag on",
            vec![AttrOverride {
                prim: p(&layer("mover")),
                attr: "transform:position".into(),
                spec: AttrSpec::with_value(Value::Vec2([950.0, 120.0])),
            }],
        ),
        ("let go", Vec::new()),
    ] {
        ev.set_overrides(&overrides);
        ev.check(&stage, t, &overrides, name);
    }

    // Another time, and back.
    for t in [secs(2.5), t] {
        ev.check(&stage, t, &[], "time");
    }
    // Held by someone (a render still using it) while an edit comes in.
    let held = ev.shared.evaluate_comp_shared(&stage, &comp, t).unwrap();
    let event = edit(&mut stage, |b| {
        b.set(&layer("mover"), "transform:position", [10.0, 10.0]);
    });
    ev.invalidate(&event);
    let out = ev.check(&stage, t, &[], "held");
    assert_ne!(bits(&held), bits(&out));

    // Another comp shown, then this one again: kept; an edit made meanwhile
    // shows.
    let inner = p("/comps/inner");
    ev.shared.evaluate_comp_shared(&stage, &inner, t).unwrap();
    let back = ev.shared.evaluate_comp_shared(&stage, &comp, t).unwrap();
    assert!(Arc::ptr_eq(&out, &back), "kept while another comp showed");
    ev.shared.evaluate_comp_shared(&stage, &inner, t).unwrap();
    let event = edit(&mut stage, |b| {
        b.set(&layer("child"), "transform:scale", [80.0, 80.0]);
    });
    ev.invalidate(&event);
    ev.shared.evaluate_comp_shared(&stage, &inner, t).unwrap();
    ev.check(&stage, t, &[], "edited while another comp showed");
}

/// An effect none of whose parameters animate gives every frame the same
/// parameter map (no map built per effect and frame); each value is the
/// parameter's own, as with keyed parameters.
#[test]
fn effect_parameters_that_do_not_animate_are_shared_between_frames() {
    let stage = project();
    let mut ev = Evaluator::new();
    let comp = p(MAIN);
    let blur = format!("{}/effects/blur", layer("blurred"));
    let mut stage = stage;
    let event = edit(&mut stage, |b| {
        b.prim(
            &format!("{}/effects/glow", layer("blurred")),
            PrimType::EFFECT,
        )
        .set(
            &format!("{}/effects/glow", layer("blurred")),
            "match_name",
            "ADBE Glo2",
        )
        .set(
            &format!("{}/effects/glow", layer("blurred")),
            "param:0002",
            40.0,
        )
        .set(
            &format!("{}/effects/glow", layer("blurred")),
            "param:0003",
            1.5,
        );
    });
    ev.invalidate(&event);
    let at = |ev: &mut Evaluator, t: f64| {
        let out = ev.evaluate_comp(&stage, &comp, secs(t)).unwrap();
        let l = out
            .layers
            .iter()
            .find(|l| l.path == p(&layer("blurred")))
            .unwrap();
        (l.effects[0].clone(), l.effects[1].clone())
    };
    let (keyed0, fixed0) = at(&mut ev, 0.5);
    let (keyed1, fixed1) = at(&mut ev, 1.5);
    assert!(Arc::ptr_eq(&fixed0.params, &fixed1.params), "shared");
    assert!(!Arc::ptr_eq(&keyed0.params, &keyed1.params));
    assert_ne!(keyed0.params, keyed1.params, "keyed: sampled per frame");
    for (effect, t) in [(&fixed0, 0.5), (&keyed0, 0.5), (&keyed1, 1.5)] {
        let path = effect.path.clone();
        assert_eq!(effect.params.len(), if path == p(&blur) { 1 } else { 2 });
        for (id, v) in effect.params.iter() {
            let own = ev
                .evaluate_attribute(&stage, &path, &format!("param:{id}"), secs(t))
                .unwrap();
            assert_eq!(format!("{v:?}"), format!("{own:?}"), "{path} {id}");
        }
    }
}

/// A shape layer of many groups, edited at random: what is taken from before is what a new
/// evaluator finds.
#[test]
fn contents_that_change_a_little_are_what_they_are() {
    fn below(dice: &mut u64, n: usize) -> usize {
        *dice = dice.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
        (*dice >> 33) as usize % n
    }
    for seed in 0..40 {
        let mut dice = seed * 7919 + 1;
        let mut stage = project();
        let shape = layer("drawing");
        edit(&mut stage, |b| {
            b.layer(MAIN, "drawing", "shape");
            b.prim(&format!("{shape}/contents"), PrimType::FOLDER);
        });
        // (Looked at now and then, the two note other times which layers expressions read.)
        let mut ev = [Evaluator::new(), Evaluator::new()];
        let t = secs(1.0);
        let check =
            |ev: &mut [Evaluator; 2], stage: &Stage, overrides: &[AttrOverride], what: String| {
                let [shared, plain] = ev;
                let expected = fresh(stage, t, overrides);
                let out = shared.evaluate_comp_shared(stage, &p(MAIN), t).unwrap();
                assert_eq!(values(&out), expected, "seed {seed}, {what}");
                let out = plain.evaluate_comp(stage, &p(MAIN), t).unwrap();
                assert_eq!(values(&out), expected, "seed {seed}, {what}, plain");
            };
        check(&mut ev, &stage, &[], "first".into());
        let mut made = 0;
        for step in 0..60 {
            let top = format!("{shape}/contents");
            let all: Vec<String> = (stage.traverse().iter())
                .map(|p| p.as_str().to_owned())
                .filter(|p| p.starts_with(&format!("{top}/")))
                .collect();
            let of = |t: &PrimType| -> Vec<&String> {
                let is = |p: &&String| stage.prim(&self::p(p)).unwrap().is_a(t);
                all.iter().filter(is).collect()
            };
            let folders = [vec![&top], of(&PrimType::FOLDER)].concat();
            let folder = folders[below(&mut dice, folders.len())].clone();
            let fills = of(&PrimType::FILL);
            let any = (!all.is_empty()).then(|| all[below(&mut dice, all.len())].clone());
            let what = below(&mut dice, 10);
            made += 1;
            let mut overrides = Vec::new();
            let event = match (what, any) {
                (0..=3, _) | (_, None) => edit(&mut stage, |b| {
                    let group = format!("{folder}/g{made}");
                    b.prim(&group, PrimType::SHAPE_GROUP);
                    b.prim(&format!("{group}/contents"), PrimType::FOLDER);
                    let fill = format!("{group}/contents/fill");
                    b.prim(&fill, PrimType::FILL);
                    b.set(&fill, "opacity", made as f64 % 100.0);
                }),
                (4 | 5, Some(_)) if !fills.is_empty() => {
                    let fill = fills[below(&mut dice, fills.len())].clone();
                    edit(&mut stage, |b| match what {
                        4 => _ = b.set(&fill, "opacity", made as f64 % 100.0),
                        _ => _ = b.expr(&fill, "opacity", 5.0, "time * 7 + value"),
                    })
                }
                (6, Some(_)) if !fills.is_empty() => {
                    overrides.push(AttrOverride {
                        prim: p(fills[below(&mut dice, fills.len())]),
                        attr: "opacity".into(),
                        spec: AttrSpec::with_value(Value::Float(33.0)),
                    });
                    edit(&mut stage, |b| {
                        _ = b.set(&shape, "name", format!("n{made}"))
                    })
                }
                (7, Some(from)) => {
                    let to = format!("{folder}/m{made}");
                    if folder.starts_with(&from) {
                        continue;
                    }
                    edit(&mut stage, |b| {
                        let index = Some(0);
                        let (from, to) = (p(&from), p(&to));
                        b.0.apply(Op::MovePrim { from, to, index }).unwrap();
                    })
                }
                (_, Some(any)) => edit(&mut stage, |b| _ = b.remove(&any)),
            };
            for ev in &mut ev {
                ev.invalidate(&event);
                ev.set_overrides(overrides.clone());
            }
            // Sometimes nobody looks for a while.
            if below(&mut dice, 3) > 0 {
                check(&mut ev, &stage, &overrides, format!("step {step}"));
            }
            for ev in &mut ev {
                ev.set_overrides(Vec::new());
            }
        }
        check(&mut ev, &stage, &[], "the end".into());
    }
}

/// The viewer, playback and a panel look at one comp and hear of an edit at different times:
/// whoever comes first compiles it for the others, and each gets what a new one gives, bit for
/// bit. A comp in it, shape layers, a parent, a matte and a source that all change. The last
/// one follows the project in a copy, as playback does. Now and then a step fails after somebody
/// looked at the comp in the middle of it.
#[test]
fn several_evaluators_share_what_they_compile() {
    let mut stage = Stage::new();
    let path = |i: usize| format!("{MAIN}/layers/shape/contents/g{}/path{}", i % 4, i % 3);
    let corner = |x: f64| -> Value {
        let path = bae_model::BezierPath {
            vertices: vec![[x, 0.0], [50.0, x], [0.0, 50.0]],
            in_tangents: vec![[0.0; 2]; 3],
            out_tangents: vec![[1.0, x]; 3],
            closed: true,
            feather: Vec::new(),
        };
        Value::Bezier(path.into())
    };
    edit(&mut stage, |b| {
        b.prim("/comps", PrimType::FOLDER)
            .comp(MAIN)
            .comp("/comps/in");
        b.layer("/comps/in", "a", "solid");
        for name in ["top", "matte", "parent"] {
            b.layer(MAIN, name, "solid");
        }
        let nested = b.layer(MAIN, "nested", "pre_comp");
        b.set(&nested, "source", Value::PrimRef(p("/comps/in")));
        let shape = b.layer(MAIN, "shape", "shape");
        b.set(&shape, "parent", Value::PrimRef(p(&layer("parent"))));
        b.set(&shape, "track_matte", Value::Enum("alpha".into()));
        b.set(
            &shape,
            "track_matte_layer",
            Value::PrimRef(p(&layer("matte"))),
        );
        b.prim(&format!("{shape}/contents"), PrimType::FOLDER);
        for g in 0..4 {
            b.prim(&format!("{shape}/contents/g{g}"), PrimType::SHAPE_GROUP);
        }
        for i in 0..12 {
            b.prim(&path(i), PrimType::PATH)
                .set(&path(i), "path", corner(i as f64));
        }
    });
    let mut dice = 11_u32;
    let mut roll = |n: usize| {
        dice = dice.wrapping_mul(1_103_515_245).wrapping_add(12_345) % (1 << 31);
        (dice / 65_536) as usize % n
    };
    let mut evaluators: [(Evaluator, Vec<StageEvent>); 3] = Default::default();
    let mut copy = stage.reading_copy();
    let mut added = 0;
    for step in 0..400 {
        let x = step as f64;
        let event = edit(&mut stage, |b| match roll(9) {
            0..=2 => _ = b.set(&path(roll(12)), "path", corner(x)),
            3 => _ = b.set(&layer("parent"), "transform:position", [x, 3.0]),
            4 => _ = b.set("/comps/in/layers/a", "transform:rotation", x),
            5 => {
                added += 1;
                b.layer(MAIN, &format!("more{added}"), "solid");
            }
            6 if added > 0 => {
                b.remove(&layer(&format!("more{added}")));
                added -= 1;
            }
            7 => {
                let keys = vec![(0.0, 0.0.into()), (2.0, x.into())];
                b.keys(&layer("matte"), "transform:rotation", keys);
            }
            _ => _ = b.set(MAIN, "width", Value::Int(100 + step)),
        });
        for (_, waiting) in &mut evaluators[..2] {
            waiting.push(event.clone());
        }
        if roll(5) == 0 {
            let author = AuthorId::new("user:test").unwrap();
            let failed = stage.transact(&author, "fails", |tx| {
                B(tx).set(&path(roll(12)), "path", corner(-x));
                let within = Evaluator::new().evaluate_comp(tx.stage(), &p(MAIN), secs(0.0));
                assert_eq!(values(&within.unwrap()), fresh(tx.stage(), secs(0.0), &[]));
                Err::<(), _>(ModelError::RootNotEditable)
            });
            assert!(failed.is_err());
        }
        for _ in 0..roll(4) {
            let which = roll(3);
            let (evaluator, waiting) = &mut evaluators[which];
            let mut stage = &stage;
            if which == 2 {
                for layer in stage.sublayers() {
                    waiting.push(copy.set_mirror(layer.mirror()).unwrap());
                }
                copy.is_copy_of(stage.revision());
                stage = &copy;
            }
            waiting.drain(..).for_each(|e| evaluator.invalidate(&e));
            // Now and then one drags something, in the shape or the layer itself: nobody else
            // sees that, and what is dragged is not the same at every time.
            let drag = |prim: String, attr: &str, value: Value| AttrOverride {
                prim: p(&prim),
                attr: attr.into(),
                spec: AttrSpec::with_value(value),
            };
            let dragged = match roll(6) {
                0 => vec![drag(path(roll(12)), "path", corner(-x))],
                1 => vec![drag(layer("shape"), "transform:position", [x, 7.0].into())],
                _ => Vec::new(),
            };
            evaluator.set_overrides(dragged.clone());
            let time = secs(roll(4) as f64 / 2.0);
            let out = match roll(2) {
                0 => evaluator.evaluate_comp(stage, &p(MAIN), time).unwrap(),
                _ => (*evaluator
                    .evaluate_comp_shared(stage, &p(MAIN), time)
                    .unwrap())
                .clone(),
            };
            assert_eq!(values(&out), fresh(stage, time, &dragged), "step {step}");
            let shape = out.layers.iter().find(|l| *l.name == *"shape").unwrap();
            let expected = match dragged.first() {
                Some(d) if d.attr == "path" => Pace::Unknown,
                _ => Pace::Still,
            };
            assert_eq!(shape.pace, expected, "step {step}");
        }
    }
}
