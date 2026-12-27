//! What a drawing looks like, and what of the canvas a change is about.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use bae_draw::commands::TransformArtParams;
use bae_draw::scene::{NoSources, Painter, Sources};
use bae_draw::units::{Carried, Carrying, Changed, Units};
use bae_draw::{NewArt, NewArtboard, NewKind, NewMask, build, query};
use bae_model::outline::{Anchor, Contour, Outline};
use bae_model::{AuthorId, CommandRegistry, PrimPath, PrimType, Stage, TextDocument, Value};
use bae_vector::kurbo::{Affine, BezPath, ParamCurve as _, Rect, Shape as _};
use bae_vector::scene::{DrawItem, MaskBy, VectorScene};
use bae_vector::{BlendMode, Brush, GradientKind, Picture};
use serde_json::{Value as Json, json};

struct Me {
    stage: Stage,
    drawing: PrimPath,
    layer: PrimPath,
    units: Units,
    revision: u64,
}

fn me() -> AuthorId {
    AuthorId::new("user:me").unwrap()
}

fn color(red: f64) -> Value {
    Value::Color([red, 0.0, 0.0, 1.0])
}

fn enumerated(v: &str) -> Value {
    Value::Enum(v.into())
}

fn shape(name: &str, at: [f64; 2], size: [f64; 2]) -> NewArt {
    let set = [
        ("fill:kind", enumerated("color")),
        ("fill:color", color(1.0)),
    ];
    NewArt {
        kind: NewKind::Shape {
            shape: "rectangle".into(),
            at,
            size,
        },
        name: Some(name.into()),
        set: set.map(|(k, v)| (k.to_owned(), v)).into(),
        mask: None,
        effects: Vec::new(),
    }
}

fn group(name: &str, objects: Vec<NewArt>) -> NewArt {
    NewArt {
        kind: NewKind::Group { objects },
        name: Some(name.into()),
        set: BTreeMap::new(),
        mask: None,
        effects: Vec::new(),
    }
}

fn with(mut art: NewArt, set: &[(&str, Value)]) -> NewArt {
    art.set
        .extend(set.iter().map(|(k, v)| ((*k).to_owned(), v.clone())));
    art
}

impl Me {
    fn new(objects: Vec<NewArt>) -> Self {
        let mut stage = Stage::new();
        let new = build::NewDrawing {
            artboards: vec![NewArtboard {
                origin: Some([10.0, 20.0]),
                ..NewArtboard::default()
            }],
            ..build::NewDrawing::default()
        };
        let make = |tx: &mut bae_model::Transaction<'_>| {
            let made = build::drawing(tx, new)?;
            build::artwork(tx, &made.layer, objects)?;
            Ok::<_, bae_model::CommandError>(made)
        };
        let (made, _) = stage.transact(&me(), "New", make).unwrap();
        let mut units = Units::default();
        let all = units.follow(&stage, &made.path, &NoSources, None);
        assert_eq!(all, Changed::Everything);
        // (What changes is written down from the first time on that somebody asks.)
        let revision = stage.revision();
        assert!(stage.changes_since(revision).is_some());
        Me {
            revision,
            stage,
            drawing: made.path,
            layer: made.layer,
            units,
        }
    }

    fn named(&self, name: &str) -> PrimPath {
        let mut open = vec![self.layer.clone()];
        while let Some(path) = open.pop() {
            let view = self.stage.prim(&path).unwrap();
            if view.value("name") == Some(&Value::String(name.into())) {
                return path;
            }
            open.extend(self.stage.children(&path));
        }
        panic!("no {name}")
    }

    /// Runs a command; what it changes on the canvas.
    fn run(&mut self, id: &str, params: Json) -> Changed {
        let mut commands = CommandRegistry::with_builtins();
        bae_draw::register_commands(&mut commands).unwrap();
        commands
            .execute(&mut self.stage, &me(), id, params)
            .unwrap();
        self.follow()
    }

    fn follow(&mut self) -> Changed {
        let events = self.stage.changes_since(self.revision).unwrap();
        let changes: Vec<_> = events.flat_map(|e| e.changes.clone()).collect();
        self.revision = self.stage.revision();
        let changed = (self.units).follow(&self.stage, &self.drawing, &NoSources, Some(&changes));
        // It is what it would be if all of it was read again.
        let mut fresh = Units::default();
        fresh.follow(&self.stage, &self.drawing, &NoSources, None);
        let of = |units: &Units| -> Vec<_> {
            let seen = units.list().iter().filter(|u| u.bounds.area() > 0.0);
            seen.map(|u| (u.path.clone(), u.scene.clone(), u.bounds))
                .collect()
        };
        assert_eq!(of(&self.units), of(&fresh));
        changed
    }

    fn items(&self, name: &str) -> Vec<DrawItem> {
        Painter::new(&self.stage, &self.drawing, &NoSources)
            .art(&self.named(name), Affine::IDENTITY)
    }
}

fn bounds(items: &[DrawItem]) -> [f64; 4] {
    let items = items.to_vec();
    let is = VectorScene { items }.bounds(true).unwrap();
    [is.x0, is.y0, is.x1, is.y1]
}

/// Whether what changed is all in `area`, and something of it did.
fn within(changed: &Changed, area: [f64; 4]) -> bool {
    let [x0, y0, x1, y1] = area;
    let area = Rect::new(x0, y0, x1, y1).inflate(1.0, 1.0);
    match changed {
        Changed::Areas(all) => !all.is_empty() && all.iter().all(|a| area.union(*a) == area),
        _ => false,
    }
}

#[test]
fn strokes_stay_as_wide_and_gradients_go_with_the_object() {
    let gradient = [
        ("fill:kind", enumerated("gradient")),
        ("fill:start_point", Value::Vec2([-10.0, 0.0])),
        ("fill:end_point", Value::Vec2([10.0, 0.0])),
        (
            "fill:colors",
            Value::FloatList(vec![0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0]),
        ),
        ("fill:color_stops", Value::Int(2)),
        ("stroke:kind", enumerated("color")),
        ("stroke:width", Value::Float(4.0)),
        ("transform:scale", Value::Vec2([200.0, 100.0])),
        ("transform:rotation", Value::Float(90.0)),
    ];
    let me = Me::new(vec![with(
        shape("a", [100.0, 50.0], [20.0, 10.0]),
        &gradient,
    )]);
    let items = me.items("a");
    // The fill below, the stroke above; twice as wide, then turned.
    let [DrawItem::Fill(fill), DrawItem::Stroke(stroke)] = items.as_slice() else {
        panic!("{items:?}")
    };
    assert_eq!(
        (stroke.style.width, stroke.transform),
        (4.0, Affine::translate((100.0, 50.0)))
    );
    let is = (fill.transform * &fill.path).bounding_box();
    assert_eq!(
        [is.x0, is.y0, is.x1, is.y1].map(f64::round),
        [95.0, 30.0, 105.0, 70.0]
    );
    let Brush::Gradient(g) = &fill.brush else {
        panic!("{fill:?}")
    };
    let ends = [g.start, g.end].map(|p| fill.transform * g.transform * p);
    let ends = ends.map(|p| [p.x.round(), p.y.round()]);
    assert_eq!(
        (g.kind, ends),
        (GradientKind::Linear, [[100.0, 30.0], [100.0, 70.0]])
    );
}

#[test]
fn groups_clips_and_masks_are_seen_as_a_whole() {
    let clip = with(
        shape("clip", [0.0, 0.0], [10.0, 10.0]),
        &[
            ("clips", Value::Bool(true)),
            ("stroke:kind", enumerated("color")),
        ],
    );
    let light = shape("light", [0.0, 0.0], [5.0, 5.0]);
    let mut dim = with(
        shape("dim", [0.0, 0.0], [30.0, 30.0]),
        &[("transform:opacity", Value::Float(50.0))],
    );
    dim.mask = Some(Box::new(NewMask {
        objects: vec![light],
        set: [("clip".to_owned(), Value::Bool(false))].into(),
    }));
    let half = [
        ("transform:opacity", Value::Float(50.0)),
        ("blend_mode", enumerated("multiply")),
    ];
    let me = Me::new(vec![
        group("cut", vec![clip, shape("inside", [0.0, 0.0], [40.0, 40.0])]),
        with(
            group(
                "half",
                vec![
                    shape("x", [0.0, 0.0], [4.0, 4.0]),
                    shape("y", [9.0, 0.0], [4.0, 4.0]),
                ],
            ),
            &half,
        ),
        with(
            shape("one", [0.0, 0.0], [4.0, 4.0]),
            &[("transform:opacity", Value::Float(50.0))],
        ),
        dim,
        with(
            shape("hidden", [0.0, 0.0], [4.0, 4.0]),
            &[("visible", Value::Bool(false))],
        ),
        with(
            shape("guide", [0.0, 0.0], [4.0, 4.0]),
            &[("guide", Value::Bool(true))],
        ),
    ]);
    // Its own fill below what it cuts, its stroke above.
    let items = me.items("cut");
    let [DrawItem::Fill(_), DrawItem::Layer(cut), DrawItem::Stroke(_)] = items.as_slice() else {
        panic!("{items:?}")
    };
    assert!(cut.clip.is_some() && cut.items.len() == 1);
    let items = me.items("half");
    let [DrawItem::Layer(half)] = items.as_slice() else {
        panic!("{items:?}")
    };
    assert_eq!(
        (half.opacity, half.blend, half.items.len()),
        (0.5, BlendMode::Multiply, 2)
    );
    // One thing alone needs no picture of its own.
    assert!(matches!(me.items("one").as_slice(), [DrawItem::Fill(f)] if f.opacity == 0.5));
    let items = me.items("dim");
    let [DrawItem::Layer(dim)] = items.as_slice() else {
        panic!("{items:?}")
    };
    let mask = dim.mask.as_ref().unwrap();
    // (Light around what is in the mask: it does not clip.)
    assert_eq!(
        (dim.opacity, mask.by, mask.items.len()),
        (0.5, MaskBy::Light, 2)
    );
    assert!(me.items("hidden").is_empty() && me.items("guide").is_empty());
}

/// Where two faces of a live paint group meet Illustrator shows nothing of what is below.
#[test]
fn faces_of_live_paint_are_one_picture() {
    let corners = |points: [[f64; 2]; 4]| {
        Outline::new(vec![Contour {
            closed: true,
            anchors: points.map(Anchor::corner).into(),
        }])
    };
    let face = |name: &str, points: [[f64; 2]; 4], red: f64| NewArt {
        kind: NewKind::Path {
            outline: corners(points),
        },
        ..with(
            shape(name, [0.0; 2], [1.0; 2]),
            &[("fill:color", color(red))],
        )
    };
    let [a, b, c, d] = [0.0, 10.0, 20.0, 30.0].map(|x| [[x, 0.0], [x, 10.0]]);
    let line = with(
        shape("line", [0.0; 2], [9.0; 2]),
        &[
            ("fill:kind", enumerated("none")),
            ("stroke:kind", enumerated("color")),
        ],
    );
    // (The topmost first; the second goes around the other way.)
    let faces = vec![
        line,
        face("right", [c[0], d[0], d[1], c[1]], 0.5),
        face("middle", [b[0], b[1], c[1], c[0]], 1.0),
        face("left", [a[0], b[0], b[1], a[1]], 1.0),
    ];
    let live = [("live:kind", enumerated("live_paint"))];
    let mut me = Me::new(vec![with(group("faces", faces), &live)]);
    let items = me.items("faces");
    let [DrawItem::Layer(faces), DrawItem::Stroke(_)] = items.as_slice() else {
        panic!("{items:?}")
    };
    assert!(faces.side_by_side);
    let [DrawItem::Fill(two), DrawItem::Fill(_)] = faces.items.as_slice() else {
        panic!("{faces:?}")
    };
    // Both go around the same way: on the edge they have in common they cancel each other.
    assert_eq!(two.path.area().abs(), 200.0);
    // It is one piece of the canvas, and a change of a face changes it.
    assert_eq!(me.units.list().len(), 1);
    let blue = json!({"fill:color": {"type": "color", "value": [0.0, 0.0, 1.0, 1.0]}});
    let middle = me.named("middle");
    let changed = me.run("art.set_look", json!({"objects": [middle], "set": blue}));
    assert!(within(&changed, [-10.0, -10.0, 30.0, 10.0]), "{changed:?}");
}

#[test]
fn a_layer_of_a_comp_sees_it_from_its_artboard_on() {
    let me = Me::new(vec![shape("a", [100.0, 50.0], [20.0, 10.0])]);
    let shown = query::shown(&me.stage, &me.drawing, None).unwrap();
    let painter = Painter::new(&me.stage, &me.drawing, &NoSources);
    let all = painter.shown(&shown);
    assert_eq!(bounds(&all.items), [80.0, 25.0, 100.0, 35.0]);
    let layer = query::shown(&me.stage, &me.layer, None).unwrap();
    assert_eq!(painter.shown(&layer), all);
}

#[test]
fn a_pattern_is_there_again_and_again_and_cut_to_the_outline() {
    let mut me = Me::new(Vec::new());
    let (drawing, layer) = (me.drawing.clone(), me.layer.clone());
    let make = |tx: &mut bae_model::Transaction<'_>| {
        // Its middle is at the corner of the piece: three quarters are not seen.
        let dot = shape("dot", [0.0, 0.0], [4.0, 4.0]);
        let dots = build::pattern(tx, &drawing, "Dots".into(), [10.0, 10.0], vec![dot])?;
        let filled = |name: &str, size: [f64; 2]| {
            let look = [
                ("fill:kind", enumerated("pattern")),
                ("fill:pattern", Value::PrimRef(dots.clone())),
                (
                    "fill:pattern_at",
                    Value::FloatList(vec![1.0, 0.0, 0.0, 1.0, 5.0, 0.0]),
                ),
            ];
            with(shape(name, [100.0, 100.0], size), &look)
        };
        let large = filled("large", [1e6, 1e6]);
        build::artwork(tx, &layer, vec![filled("filled", [30.0, 20.0]), large])?;
        Ok::<_, bae_model::CommandError>(())
    };
    me.stage.transact(&self::me(), "Fill", make).unwrap();
    let items = me.items("filled");
    let [DrawItem::Layer(all)] = items.as_slice() else {
        panic!("{items:?}")
    };
    let clip = all.clip.as_ref().unwrap();
    let is = (clip.transform * clip.path.clone()).bounding_box();
    assert_eq!([is.x0, is.y0, is.x1, is.y1], [85.0, 90.0, 115.0, 110.0]);
    // Pieces of ten points from 105 on, to both sides: three across, two down.
    let corner = |item: &DrawItem| {
        let [x, y, ..] = bounds(std::slice::from_ref(item));
        [x, y]
    };
    let mut at: Vec<[f64; 2]> = all.items.iter().map(corner).collect();
    at.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let across = [85.0, 95.0, 105.0];
    let wanted: Vec<_> = across
        .iter()
        .flat_map(|x| [[*x, 90.0], [*x, 100.0]])
        .collect();
    assert_eq!(at, wanted);
    // Too often to be drawn like this: it is grey.
    let items = me.items("large");
    assert!(matches!(items.as_slice(), [DrawItem::Fill(_)]), "{items:?}");
}

#[test]
fn a_picture_that_is_missing_is_grey() {
    let mut me = Me::new(Vec::new());
    let layer = me.layer.clone();
    let asset = PrimPath::new("/picture").unwrap();
    let make = |tx: &mut bae_model::Transaction<'_>| {
        bae_model::making::create(tx, &asset, PrimType::ASSET, None)?;
        for (attr, value) in [("width", 40), ("height", 20)] {
            bae_model::making::set(tx, &asset, attr, Value::Int(value))?;
        }
        let picture = NewArt {
            kind: NewKind::Image {
                source: asset.clone(),
                at: [10.0, 10.0],
            },
            name: Some("picture".into()),
            set: BTreeMap::new(),
            mask: None,
            effects: Vec::new(),
        };
        build::artwork(tx, &layer, vec![picture])?;
        Ok::<_, bae_model::CommandError>(())
    };
    me.stage.transact(&self::me(), "Place", make).unwrap();
    let items = me.items("picture");
    assert!(
        matches!(items.as_slice(), [DrawItem::Fill(f)] if f.brush == Brush::Solid([0.5, 0.5, 0.5, 1.0])),
        "{items:?}"
    );
}

#[test]
fn letters_and_pictures_come_from_outside() {
    struct Letters;
    impl Sources for Letters {
        fn text(
            &self,
            _: &PrimPath,
            text: &TextDocument,
            along: Option<&bae_draw::scene::Along>,
        ) -> Option<Vec<DrawItem>> {
            assert!(along.is_none());
            let width = text.text.len() as f64 * 10.0;
            Some(vec![DrawItem::Fill(bae_vector::scene::FillDraw {
                path: Rect::new(0.0, -10.0, width, 0.0).to_path(0.1),
                transform: Affine::IDENTITY,
                rule: bae_vector::FillRule::NonZero,
                brush: Brush::Solid([0.0, 0.0, 0.0, 1.0]),
                opacity: 1.0,
            })])
        }

        fn picture(&self, _: &Stage, _: &PrimPath) -> Option<Arc<Picture>> {
            None
        }

        fn ink(&self, _: &PrimPath, inks: [f64; 4]) -> Option<[f64; 3]> {
            Some([1.0 - inks[0], 0.5, 0.5])
        }
    }
    let source = TextDocument::new("Hello", "Helvetica", 12.0);
    let text = NewArt {
        kind: NewKind::Text {
            at: [100.0, 50.0],
            source: Box::new(source),
            along: None,
        },
        name: Some("text".into()),
        set: [("transform:rotation".to_owned(), Value::Float(90.0))].into(),
        mask: None,
        effects: Vec::new(),
    };
    let inks = Value::FloatList(vec![1.0, 0.0, 0.0, 0.0]);
    let me = Me::new(vec![
        text,
        with(shape("ink", [0.0; 2], [4.0, 4.0]), &[("fill:ink", inks)]),
    ]);
    let painter = Painter::new(&me.stage, &me.drawing, &Letters);
    let items = painter.art(&me.named("text"), Affine::IDENTITY);
    assert_eq!(bounds(&items).map(f64::round), [100.0, 50.0, 110.0, 100.0]);
    let items = painter.art(&me.named("ink"), Affine::IDENTITY);
    assert!(
        matches!(items.as_slice(), [DrawItem::Fill(f)] if f.brush == Brush::Solid([0.0, 0.5, 0.5, 1.0]))
    );
    assert!(me.items("text").is_empty());
}

#[test]
fn a_change_is_about_what_it_changes() {
    let far = |name: &str, x: f64| shape(name, [x, 0.0], [10.0, 10.0]);
    let mut me = Me::new(vec![
        far("a", 0.0),
        group("g", vec![far("b", 100.0), far("c", 200.0)]),
        far("d", 300.0),
    ]);
    let names = |me: &Me| me.units.list().len();
    assert_eq!(names(&me), 4);
    assert_eq!(me.follow(), Changed::Nothing);
    let [a, b, c, g, d] = ["a", "b", "c", "g", "d"].map(|n| me.named(n));
    let changed = me.run(
        "art.transform",
        json!({"objects": [a], "move": [0.0, 50.0]}),
    );
    assert!(within(&changed, [-5.0, -5.0, 5.0, 55.0]), "{changed:?}");
    // A group's objects are pieces of their own: all of them move.
    let changed = me.run(
        "art.transform",
        json!({"objects": [g], "move": [0.0, 50.0]}),
    );
    assert!(within(&changed, [95.0, -5.0, 205.0, 55.0]), "{changed:?}");
    // From then on it is one piece.
    let half = json!({"transform:opacity": {"type": "float", "value": 50.0}});
    let changed = me.run("art.set_look", json!({"objects": [g], "set": half}));
    assert!(within(&changed, [95.0, 45.0, 205.0, 55.0]), "{changed:?}");
    assert_eq!(names(&me), 3);
    let red = json!({"fill:color": {"type": "color", "value": [0.0, 0.0, 1.0, 1.0]}});
    let changed = me.run("art.set_look", json!({"objects": [b], "set": red}));
    assert!(within(&changed, [95.0, 45.0, 205.0, 55.0]), "{changed:?}");
    let back = json!(["transform:opacity"]);
    me.run("art.set_look", json!({"objects": [g], "clear": back}));
    assert_eq!(names(&me), 4);
    // What is not seen is no change.
    let changed = me.run(
        "art.update",
        json!({"objects": [c], "name": "other", "locked": true}),
    );
    assert_eq!(changed, Changed::Nothing);
    me.run(
        "art.update",
        json!({"objects": [c], "name": "c", "locked": false}),
    );
    let changed = me.run("art.update", json!({"objects": [d], "visible": false}));
    assert!(within(&changed, [295.0, -5.0, 305.0, 5.0]), "{changed:?}");
    let changed = me.run("art.update", json!({"objects": [d], "visible": true}));
    assert!(within(&changed, [295.0, -5.0, 305.0, 5.0]), "{changed:?}");
    // One goes, one comes, one goes to the front.
    let changed = me.run("art.reorder", json!({"objects": [d], "to": "front"}));
    assert!(within(&changed, [295.0, -5.0, 305.0, 5.0]), "{changed:?}");
    let changed = me.run("art.delete", json!({"objects": [a]}));
    assert!(within(&changed, [-5.0, 45.0, 5.0, 55.0]), "{changed:?}");
    me.stage.undo(&self::me()).unwrap();
    assert!(within(&me.follow(), [-5.0, 45.0, 5.0, 55.0]));
    me.run("art.group", json!({"objects": [a, d]}));
    let boards = json!({"drawing": me.drawing, "size": [10.0, 10.0]});
    assert_eq!(me.run("artboard.create", boards), Changed::Nothing);
    // A color of the drawing: only what is painted with it is another.
    let new = json!({"set": {"global": {"type": "bool", "value": true}}});
    let new = json!({"drawing": me.drawing, "swatches": [new]});
    assert_eq!(me.run("swatch.create", new), Changed::Nothing);
    let swatch = bae_draw::swatches::all(&me.stage, &me.drawing).remove(0);
    let set = json!({"fill:kind": {"type": "enum", "value": "swatch"},
        "fill:swatch": {"type": "prim_ref", "value": swatch}});
    me.run("art.set_look", json!({"objects": [c], "set": set}));
    let green = json!({"color": {"type": "color", "value": [0.0, 1.0, 0.0, 1.0]}});
    let changed = me.run("swatch.update", json!({"swatch": swatch, "set": green}));
    assert!(within(&changed, [195.0, 45.0, 205.0, 55.0]), "{changed:?}");
    // What is where.
    let seen = me.units.within(Rect::new(99.0, 49.0, 101.0, 51.0));
    let seen: Vec<_> = seen
        .iter()
        .map(|i| &me.units.list()[*i as usize].path)
        .collect();
    assert_eq!(seen, [&b]);
}

/// What is filled and drawn there, in the drawing: the points, the width of a line, the color.
fn lies(items: &[DrawItem], by: Affine) -> Vec<(BezPath, f64, Brush)> {
    let one = |item: &DrawItem| match item {
        DrawItem::Fill(f) => (by * f.transform * &f.path, 0.0, f.brush.clone()),
        DrawItem::Stroke(s) => {
            let to = by * s.transform;
            let wide = s.style.width * to.determinant().abs().sqrt();
            (to * &s.path, wide, s.brush.clone())
        }
        other => panic!("{other:?}"),
    };
    items.iter().map(one).collect()
}

/// Outlines alone, as thin at every zoom, also of what clips; and all as it looks again.
#[test]
fn outlines_are_seen_without_what_paints_them() {
    let clip = with(
        shape("clip", [30.0, 30.0], [20.0, 20.0]),
        &[("clips", Value::Bool(true))],
    );
    let art = vec![
        group(
            "cut",
            vec![clip, shape("inside", [30.0, 30.0], [40.0, 40.0])],
        ),
        with(
            shape("wide", [100.0, 100.0], [20.0, 20.0]),
            &[
                ("stroke:kind", enumerated("color")),
                ("stroke:width", Value::Float(10.0)),
            ],
        ),
        with(
            shape("hidden", [200.0, 100.0], [20.0, 20.0]),
            &[("visible", Value::Bool(false))],
        ),
    ];
    let mut me = Me::new(art);
    let painted = me.units.list().len();
    assert!(me.units.show_wires(Some(0.5)));
    let changed = me.units.follow(&me.stage, &me.drawing, &NoSources, None);
    assert_eq!(changed, Changed::Everything);
    let widths = |units: &Units| -> Vec<f64> {
        let items = units.list().iter().flat_map(|u| &u.scene.items);
        let one = |item: &DrawItem| match item {
            DrawItem::Stroke(line) => line.style.width,
            other => panic!("{other:?}"),
        };
        items.map(one).collect()
    };
    assert_eq!(widths(&me.units), [0.5; 3]);
    // Another zoom needs nothing of the project.
    assert!(!me.units.show_wires(Some(0.1)));
    assert_eq!(widths(&me.units), [0.1; 3]);
    assert!(!me.units.show_wires(Some(0.1)));
    assert!(me.units.show_wires(None));
    me.units.follow(&me.stage, &me.drawing, &NoSources, None);
    assert_eq!(me.units.list().len(), painted);
    let filled = |u: &bae_draw::units::Unit| {
        let items = &u.scene.items;
        items.iter().any(|i| !matches!(i, DrawItem::Stroke(_)))
    };
    assert!(me.units.list().iter().all(filled));
}

#[test]
fn what_is_dragged_is_drawn_where_the_project_will_have_it() {
    let line = [
        ("stroke:kind", enumerated("color")),
        ("stroke:width", Value::Float(6.0)),
    ];
    let art = || {
        let turned = [("transform:rotation", Value::Float(30.0))];
        let inside = vec![
            shape("b", [100.0, 0.0], [10.0, 30.0]),
            with(shape("c", [140.0, 40.0], [30.0, 10.0]), &line),
        ];
        vec![
            with(shape("a", [0.0, 0.0], [20.0, 40.0]), &line),
            shape("above", [110.0, 10.0], [50.0, 50.0]),
            with(group("g", inside), &turned),
            shape("below", [0.0, 5.0], [90.0, 90.0]),
        ]
    };
    let about = [30.0, 12.0];
    for (does, rigid) in [
        (json!({"move": [31.5, -7.0]}), true),
        (json!({"about": about, "rotate": 25.0}), true),
        (json!({"about": about, "scale": [-100.0, 100.0]}), true),
        (json!({"about": about, "scale": [150.0, 60.0]}), false),
        (json!({"about": about, "shear": 20.0}), false),
    ] {
        for copies in [false, true] {
            let mut me = Me::new(art());
            let objects = vec![me.named("a"), me.named("g")];
            let mut command = does.clone();
            command["objects"] = json!(objects);
            command["copy"] = json!(copies);
            let does: TransformArtParams = serde_json::from_value(command.clone()).unwrap();
            let carried = Carried {
                objects: Arc::new(objects.into_iter().collect()),
                by: does.does().unwrap(),
                copies,
            };
            assert_eq!(carried.is_rigid(), rigid);
            let mut carrying = Carrying::new(&me.units, &carried).unwrap();
            let project: (_, _, &dyn Sources) = (&me.stage, &me.drawing, &NoSources);
            // (From somewhere else, as it is on its way.)
            carrying.go(Affine::translate((400.0, 0.0)), None);
            let changed = carrying.go(carried.by, Some(project));
            assert_ne!(changed, Changed::Nothing);
            let seen: Vec<_> = carrying.units().list().to_vec();
            for unit in &seen {
                let at = Rect::from_center_size(unit.bounds.center(), (0.1, 0.1));
                let there = carrying.units().within(at);
                let is = |i: &u32| carrying.units().list()[*i as usize].path == unit.path;
                assert!(there.iter().any(is));
            }
            me.run("art.transform", command);
            let then = me.units.list();
            assert_eq!(seen.len(), then.len());
            for (now, then) in seen.iter().zip(then) {
                let all = [(&now.scene, now.by), (&then.scene, then.by)];
                let [now_lies, then_lies] = all.map(|(scene, by)| lies(&scene.items, by));
                assert_eq!(now_lies.len(), then_lies.len());
                for ((a, wide, brush), (b, width, paint)) in now_lies.iter().zip(&then_lies) {
                    assert_eq!(brush, paint);
                    assert!((wide - width).abs() < 1e-6, "{wide} {width}");
                    let points = |path: &BezPath| -> Vec<_> {
                        path.segments().flat_map(|s| [s.start(), s.end()]).collect()
                    };
                    let (a, b) = (points(a), points(b));
                    let near = a.iter().zip(&b).all(|(a, b)| a.distance(*b) < 1e-6);
                    assert!(a.len() == b.len() && near, "{carried:?}: {a:?} {b:?}");
                }
                let around = now.bounds.inflate(1e-6, 1e-6);
                assert_eq!(around.union(then.bounds), around);
            }
        }
    }
    // What is a part of a piece does not go alone.
    let half = [("transform:opacity", Value::Float(50.0))];
    let one = group("whole", vec![shape("part", [0.0; 2], [9.0; 2])]);
    let me = Me::new(vec![with(one, &half)]);
    let of = |name: &str| {
        let of = me.units.of(&HashSet::from([me.named(name)]))?;
        Some(of.into_iter().flatten().collect::<Vec<u32>>())
    };
    assert_eq!((of("part"), of("whole")), (None, Some(vec![0])));
}

/// `cargo test --release -p bae-draw --test seen -- --ignored --nocapture how_long`
#[test]
#[ignore = "measures"]
fn how_long_ten_thousand_objects_take() {
    let one = |i: usize| {
        let (x, y) = ((i % 100) as f64 * 19.0, (i / 100) as f64 * 10.0);
        with(
            shape("s", [x, y], [15.0, 8.0]),
            &[("stroke:kind", enumerated("color"))],
        )
    };
    let mut me = Me::new((0..10_000).map(one).collect());
    let timed = |what: &str, run: &mut dyn FnMut()| {
        let started = std::time::Instant::now();
        run();
        println!("{what}: {:.2?}", started.elapsed());
    };
    let all = query::artwork(&me.stage, &me.layer);
    let mut units = Units::default();
    timed("all of it read", &mut || {
        units.follow(&me.stage, &me.drawing, &NoSources, None);
    });
    timed("a copy for another thread", &mut || {
        drop(me.stage.reading_copy())
    });
    timed("a thousand places looked at", &mut || {
        for i in 0..1000 {
            let (x, y) = (f64::from(i) * 1.8, f64::from(i));
            assert!(units.within(Rect::new(x, y, x + 1.0, y + 1.0)).len() < 5);
        }
    });
    for (what, objects) in [("one", &all[..1]), ("a thousand", &all[..1000])] {
        let before = me.revision;
        let mut commands = CommandRegistry::with_builtins();
        bae_draw::register_commands(&mut commands).unwrap();
        let moved = json!({"objects": objects, "move": [3.0, 0.0]});
        commands
            .execute(&mut me.stage, &self::me(), "art.transform", moved)
            .unwrap();
        let events = me.stage.changes_since(before).unwrap();
        let changes: Vec<_> = events.flat_map(|e| e.changes.clone()).collect();
        me.revision = me.stage.revision();
        timed(&format!("{what} moved"), &mut || {
            units.follow(&me.stage, &me.drawing, &NoSources, Some(&changes));
        });
    }
}

#[test]
fn a_click_hits_the_topmost_object_that_is_not_locked() {
    use bae_draw::pick;
    use bae_vector::kurbo::Point;
    let line = |name: &str, x: f64| {
        let hollow = [
            ("fill:kind", enumerated("none")),
            ("stroke:kind", enumerated("color")),
            ("stroke:width", Value::Float(2.0)),
        ];
        with(shape(name, [x, 0.0], [20.0, 20.0]), &hollow)
    };
    let mut me = Me::new(vec![
        line("frame", 0.0),
        group(
            "g",
            vec![
                shape("b", [100.0, 0.0], [10.0, 10.0]),
                group("inner", vec![shape("c", [120.0, 0.0], [10.0, 10.0])]),
            ],
        ),
        shape("below", [100.0, 0.0], [40.0, 40.0]),
    ]);
    let hit = |me: &Me, x: f64, y: f64| {
        let hit = pick::at(&me.units, &me.stage, Point::new(x, y), 1.0)?;
        me.stage
            .prim(&hit)?
            .value("name")
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    // What is only an outline is hit on that, a group by what is in it.
    assert_eq!(hit(&me, 0.0, 0.0), None);
    assert_eq!(hit(&me, 10.5, 0.0).as_deref(), Some("frame"));
    assert_eq!(hit(&me, 12.5, 0.0), None);
    assert_eq!(hit(&me, 100.0, 0.0).as_deref(), Some("g"));
    assert_eq!(hit(&me, 120.0, 0.0).as_deref(), Some("g"));
    assert_eq!(hit(&me, 100.0, 15.0).as_deref(), Some("below"));
    let g = me.named("g");
    me.run("art.update", json!({"objects": [g], "locked": true}));
    assert_eq!(hit(&me, 100.0, 0.0).as_deref(), Some("below"));
    me.run("art.update", json!({"objects": [g], "locked": false}));
    // A frame takes all that it touches.
    let within = |me: &Me, area: [f64; 4]| -> Vec<String> {
        let [x0, y0, x1, y1] = area;
        let all = pick::within(&me.units, &me.stage, Rect::new(x0, y0, x1, y1));
        let name = |p: &PrimPath| me.stage.prim(p).unwrap().value("name").unwrap().clone();
        all.iter()
            .map(|p| name(p).as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(within(&me, [90.0, -9.0, 130.0, 9.0]), ["g", "below"]);
    assert_eq!(within(&me, [-5.0, -5.0, 5.0, 5.0]), [""; 0]);
    assert_eq!(within(&me, [5.0, -5.0, 15.0, 5.0]), ["frame"]);
    assert_eq!(within(&me, [-50.0, -50.0, 50.0, 50.0]), ["frame"]);
}
