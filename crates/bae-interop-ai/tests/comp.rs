//! Layers of a comp as artwork: what Illustrator's artwork became in BAE is the same artwork
//! again, and what outlines cannot say is a picture.

use bae_anim::{EvaluatedComp, evaluate_comp};
use bae_interop_ai::{
    AiDocument, AiGroup, AiItem, AiLayer, AiPath, AiText, Artboard, Became, Exported,
    ImportOptions, Note, Picture, Shot, copied_artwork, copied_contents, frame_artwork,
    plan_import, write_native,
};
use bae_model::{
    AttrSpec, AuthorId, BezierPath, CommandRegistry, Op, PrimPath, PrimSpec, PrimTree, PrimType,
    Stage, Time, Value,
};
use bae_vector::kurbo::{Affine, Point};
use bae_vector::{
    BlendMode, Brush, Composite, FillRule, Gradient, GradientKind, GradientStop, Paint, PaintKind,
    StrokeStyle,
};

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

fn paint(kind: PaintKind, brush: Brush) -> Paint {
    Paint {
        kind,
        brush,
        opacity: 1.0,
        blend: BlendMode::Normal,
        composite: Composite::Below,
    }
}

fn fill(color: [f32; 4]) -> Paint {
    paint(PaintKind::Fill(FillRule::NonZero), Brush::Solid(color))
}

fn square(x: f64, y: f64, size: f64) -> BezierPath {
    BezierPath {
        vertices: vec![[x, y], [x + size, y], [x + size, y + size], [x, y + size]],
        in_tangents: vec![[0.0, 0.0], [-10.0, 5.0], [0.0; 2], [0.0; 2]],
        out_tangents: vec![[10.0, 5.0], [0.0; 2], [0.0; 2], [0.0; 2]],
        closed: true,
        feather: Vec::new(),
    }
}

fn path(name: &str, at: [f64; 2], paint: Paint) -> AiPath {
    let mut path = AiPath::new(vec![square(at[0], at[1], 40.0)]).with_paint(paint);
    path.name = Some(name.into());
    path
}

/// `doc` in a new project.
fn import(doc: &AiDocument) -> (Stage, PrimPath) {
    let mut stage = Stage::new();
    let registry = CommandRegistry::with_builtins();
    let plan = plan_import(doc, &stage, &ImportOptions::default()).unwrap();
    let author = AuthorId::system();
    plan.batch.execute(&registry, &mut stage, &author).unwrap();
    let comp = plan.report.comps[0].clone();
    (stage, comp)
}

fn at_start(stage: &Stage, comp: &PrimPath) -> EvaluatedComp {
    evaluate_comp(stage, comp, Time::ZERO).unwrap()
}

fn no_picture(shot: &Shot<'_>) -> Option<Picture> {
    panic!("a picture of {}", shot.layer)
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

fn assert_same_path(a: &AiPath, b: &AiPath) {
    let name = b.name.as_deref().unwrap_or_default();
    assert_eq!(a.subpaths.len(), b.subpaths.len(), "{name}");
    for (a, b) in a.subpaths.iter().zip(&b.subpaths) {
        assert_eq!(a.closed, b.closed, "{name}");
        for (a, b) in [
            (&a.vertices, &b.vertices),
            (&a.in_tangents, &b.in_tangents),
            (&a.out_tangents, &b.out_tangents),
        ] {
            assert_eq!(a.len(), b.len(), "{name}");
            for (a, b) in a.iter().zip(b) {
                assert!(near(a[0], b[0]) && near(a[1], b[1]), "{name}: {a:?} {b:?}");
            }
        }
    }
    assert!((a.opacity - b.opacity).abs() < 1e-6, "{name}");
    assert_eq!(a.blend, b.blend, "{name}");
    assert_eq!(a.paints.len(), b.paints.len(), "{name}");
    for (a, b) in a.paints.iter().zip(&b.paints) {
        assert_eq!(a.kind, b.kind, "{name}");
        match (&a.brush, &b.brush) {
            (Brush::Solid(a), Brush::Solid(b)) => assert_eq!(a, b, "{name}"),
            (Brush::Gradient(a), Brush::Gradient(b)) => {
                let ends = |g: &Gradient| {
                    let (a, b) = g.linear_ends();
                    [a.x, a.y, b.x, b.y]
                };
                assert_eq!(a.stops, b.stops, "{name}");
                let same = ends(a).iter().zip(ends(b)).all(|(a, b)| near(*a, b));
                assert!(same, "{name}: {a:?} {b:?}");
            }
            other => panic!("{name}: {other:?}"),
        }
    }
}

fn of_layer<'d>(exported: &'d Exported, name: &str) -> &'d AiLayer {
    let layers = &exported.doc.artboards[0].layers;
    let found = layers.iter().find(|l| l.name == name);
    found.unwrap_or_else(|| {
        let names: Vec<_> = layers.iter().map(|l| &l.name).collect();
        panic!("no {name} in {names:?}")
    })
}

#[test]
fn illustrators_artwork_is_the_same_after_a_way_through_bae() {
    let mut dashed = paint(
        PaintKind::Stroke(StrokeStyle {
            width: 6.0,
            dashes: vec![12.0, 8.0],
            dash_offset: 3.0,
            ..StrokeStyle::default()
        }),
        Brush::Solid(RED),
    );
    dashed.composite = Composite::Below;
    let slope = Brush::Gradient(Gradient {
        kind: GradientKind::Linear,
        start: Point::new(110.0, 20.0),
        end: Point::new(140.0, 50.0),
        stops: vec![
            GradientStop {
                offset: 0.0,
                color: RED,
            },
            GradientStop {
                offset: 1.0,
                color: [0.0, 0.0, 1.0, 0.5],
            },
        ],
        transform: Affine::IDENTITY,
    });
    let mut both = path("Dashed", [20.0, 20.0], dashed);
    both.paints.push(fill(BLUE));
    let slope = path(
        "Slope",
        [100.0, 20.0],
        paint(PaintKind::Fill(FillRule::NonZero), slope),
    );
    let mut faint = path("Faint", [160.0, 20.0], fill(RED));
    (faint.opacity, faint.blend) = (0.5, BlendMode::Multiply);
    let mut group = AiGroup::new(Some("Pair".into()));
    group.opacity = 0.25;
    group.items = vec![
        AiItem::Path(path("One", [20.0, 80.0], fill(RED))),
        AiItem::Path(path("Two", [30.0, 90.0], fill(BLUE))),
    ];
    let mut clip = AiGroup::new(Some("Seen in part".into()));
    clip.clip = Some(vec![square(110.0, 90.0, 20.0)]);
    clip.items = vec![AiItem::Path(path("Behind", [100.0, 80.0], fill(BLUE)))];
    let mut text = AiText::new("Hello 你好", "HelveticaNeue-Bold", 24.0);
    text.name = Some("Words".into());
    (text.position, text.rotation) = ([20.0, 180.0], 30.0);
    let mut board = Artboard::new("Frame", [300.0, 200.0]);
    let [mut top, mut low] = ["Top", "Low"].map(AiLayer::new);
    top.items = vec![AiItem::Path(both), AiItem::Path(slope), AiItem::Path(faint)];
    low.items = vec![AiItem::Group(group)];
    let [mut cut, mut words] = ["Cut", "Texts"].map(AiLayer::new);
    cut.items = vec![AiItem::Group(clip)];
    words.items = vec![AiItem::Text(text)];
    board.layers = vec![top.clone(), low.clone(), cut, words];
    let doc = AiDocument {
        name: "Frame".into(),
        artboards: vec![board],
        ..AiDocument::default()
    };
    let (stage, comp) = import(&doc);
    let comp = at_start(&stage, &comp);
    let exported = frame_artwork(&comp, "Frame", false, &mut no_picture);
    assert_eq!(exported.notes, []);
    assert_eq!(exported.doc.artboards[0].size, [300.0, 200.0]);
    let there = of_layer(&exported, "Top");
    // (Faint blends with what is below it in the layer only.)
    let items = match there.items.as_slice() {
        [AiItem::Group(g)] => {
            assert!(g.isolated);
            &g.items
        }
        items => panic!("{items:?}"),
    };
    for (a, b) in items.iter().zip(&top.items) {
        match (a, b) {
            (AiItem::Path(a), AiItem::Path(b)) => assert_same_path(a, b),
            other => panic!("{other:?}"),
        }
    }
    let names: Vec<_> = items.iter().map(AiItem::name).collect();
    assert_eq!(names, [Some("Dashed"), Some("Slope"), Some("Faint")]);
    let [AiItem::Group(pair)] = of_layer(&exported, "Low").items.as_slice() else {
        panic!("{:?}", of_layer(&exported, "Low"))
    };
    assert!((pair.opacity - 0.25).abs() < 1e-6);
    let two: Vec<_> = pair.items.iter().map(AiItem::name).collect();
    assert_eq!(two, [Some("One"), Some("Two")]);
    let layers = &exported.doc.artboards[0].layers;
    let clipped = layers.iter().flat_map(|l| &l.items).find_map(|i| match i {
        AiItem::Group(g) => g.clip.as_ref().map(|c| (c, g)),
        _ => None,
    });
    let (clip, group) = clipped.expect("the clipping path");
    let (a, b) = (&clip[0].vertices, square(110.0, 90.0, 20.0).vertices);
    let same = |(a, b): (&[f64; 2], &[f64; 2])| near(a[0], b[0]) && near(a[1], b[1]);
    assert!(a.iter().zip(&b).all(same), "{a:?}");
    assert_eq!(group.items.len(), 1);
    let texts = layers.iter().flat_map(|l| &l.items).find_map(|i| match i {
        AiItem::Text(t) => Some(t),
        _ => None,
    });
    let text = texts.expect("the text");
    assert_eq!(text.text, "Hello 你好");
    assert!(near(text.rotation, 30.0), "{}", text.rotation);
    assert!(near(text.position[0], 20.0) && near(text.position[1], 180.0));
    // What was copied is the same, each layer one object with its name.
    let all: Vec<PrimPath> = comp.layers.iter().map(|l| l.path.clone()).collect();
    let copied = copied_artwork(&comp, "Copied", &all[..2], &mut no_picture);
    let [layer] = copied.doc.artboards[0].layers.as_slice() else {
        panic!("one layer")
    };
    let names: Vec<_> = layer.items.iter().map(AiItem::name).collect();
    assert_eq!(
        names,
        comp.layers[..2]
            .iter()
            .map(|l| Some(&*l.name))
            .collect::<Vec<_>>()
    );
    assert!(!write_native(&copied.doc).is_empty());
}

fn apply(stage: &mut Stage, op: Op) {
    let author = AuthorId::system();
    stage.transact(&author, "test", |tx| tx.apply(op)).unwrap();
}

/// A prim with these attributes.
fn put(stage: &mut Stage, path: &PrimPath, kind: PrimType, attrs: &[(&str, Value)]) {
    let mut spec = PrimSpec::def(kind);
    let attrs = attrs.iter().cloned();
    let attrs = attrs.map(|(k, v)| (k.to_owned(), AttrSpec::with_value(v)));
    spec.attrs.extend(attrs);
    let tree = PrimTree {
        name: path.name().to_owned(),
        spec,
        children: Vec::new(),
    };
    apply(
        stage,
        Op::RestorePrim {
            path: path.clone(),
            tree,
            index: None,
        },
    );
}

/// A comp of 200 × 100 with these solids of 100 × 50, the topmost first, in its corner.
fn solids(names: &[&str]) -> (Stage, PrimPath) {
    let mut stage = Stage::new();
    let of = |s: &str| PrimPath::new(s).unwrap();
    let int = Value::Int;
    put(&mut stage, &of("/assets"), PrimType::FOLDER, &[]);
    put(
        &mut stage,
        &of("/assets/red"),
        PrimType::ASSET,
        &[
            ("kind", Value::Enum("solid".into())),
            ("width", int(100)),
            ("height", int(50)),
            ("solid_color", Value::Color([1.0, 0.0, 0.0, 1.0])),
        ],
    );
    put(&mut stage, &of("/comps"), PrimType::FOLDER, &[]);
    let comp = of("/comps/main");
    put(
        &mut stage,
        &comp,
        PrimType::COMP,
        &[("width", int(200)), ("height", int(100))],
    );
    put(&mut stage, &of("/comps/main/layers"), PrimType::FOLDER, &[]);
    for name in names {
        put(
            &mut stage,
            &of(&format!("/comps/main/layers/{name}")),
            PrimType::LAYER,
            &[
                ("kind", Value::Enum("solid".into())),
                ("name", Value::String((*name).into())),
                ("source", Value::PrimRef(of("/assets/red"))),
                ("transform:anchor_point", Value::Vec3([0.0; 3])),
                ("transform:position", Value::Vec3([0.0; 3])),
            ],
        );
    }
    (stage, comp)
}

fn set(stage: &mut Stage, layer: &str, attr: &str, value: Value) {
    let path = PrimPath::new(&format!("/comps/main/layers/{layer}")).unwrap();
    apply(
        stage,
        Op::SetValue {
            path,
            attr: attr.to_owned(),
            value: Some(value),
        },
    );
}

fn mask(stage: &mut Stage, name: &str, at: [f64; 2], attrs: &[(&str, Value)]) {
    let folder = PrimPath::new("/comps/main/layers/a/masks").unwrap();
    if stage.prim(&folder).is_none() {
        put(stage, &folder, PrimType::FOLDER, &[]);
    }
    let mut shape = square(at[0], at[1], 20.0);
    shape.in_tangents = vec![[0.0; 2]; 4];
    shape.out_tangents = vec![[0.0; 2]; 4];
    let mut all = vec![
        ("path", Value::Bezier(shape.into())),
        ("name", Value::String(name.into())),
        ("mode", Value::Enum("add".into())),
    ];
    all.extend(attrs.iter().cloned());
    put(stage, &folder.child(name).unwrap(), PrimType::MASK, &all);
}

fn frame(stage: &Stage, comp: &PrimPath) -> Exported {
    let comp = at_start(stage, comp);
    let mut picture = |_: &Shot<'_>| {
        Some(Picture {
            at: [5, 6],
            size: [1, 1],
            pixels: vec![1, 2, 3, 4],
        })
    };
    frame_artwork(&comp, "Frame", false, &mut picture)
}

fn area(clip: &[BezierPath]) -> f64 {
    use bae_vector::kurbo::Shape as _;
    let area = |p| bae_vector::path::to_bez_path(p).area();
    clip.iter().map(area).sum::<f64>().abs()
}

/// A mask of [`mask`]: its name, where it is, what else it has.
type Mask<'a> = (&'a str, [f64; 2], &'a [(&'a str, Value)]);

#[test]
fn masks_are_clipping_paths_and_soft_ones_pictures() {
    let clip = |masks: &[Mask<'_>]| {
        let (mut stage, comp) = solids(&["a"]);
        for (name, at, attrs) in masks {
            mask(&mut stage, name, *at, attrs);
        }
        let exported = frame(&stage, &comp);
        let item = exported.doc.artboards[0].layers[0].items[0].clone();
        (item, exported.notes)
    };
    let mode = |m: &str| ("mode", Value::Enum(m.into()));
    let paths = |item: &AiItem| match item {
        AiItem::Group(g) => g.clip.clone().expect("a clipping path"),
        other => panic!("{other:?}"),
    };
    // One mask is the path it is.
    let (item, notes) = clip(&[("m", [10.0, 10.0], &[])]);
    assert_eq!(notes, []);
    assert_eq!(paths(&item)[0].vertices, square(10.0, 10.0, 20.0).vertices);
    // Two that overlap by a quarter of each: together, one less the other, both only.
    let both = |m: &str| clip(&[("m", [10.0, 10.0], &[]), ("n", [20.0, 20.0], &[mode(m)])]).0;
    for (m, wanted) in [
        ("add", 700.0),
        ("subtract", 300.0),
        ("intersect", 100.0),
        ("difference", 600.0),
    ] {
        let found = area(&paths(&both(m)));
        assert!((found - wanted).abs() < 0.1, "{m}: {found}");
    }
    // A hole in the layer.
    let hole = |attrs: &[(&str, Value)]| {
        let (item, notes) = clip(&[("m", [10.0, 10.0], attrs)]);
        assert_eq!(notes, []);
        paths(&item)
    };
    for attrs in [
        &[mode("subtract")][..],
        &[("inverted", Value::Bool(true))][..],
    ] {
        let hole = hole(attrs);
        assert_eq!(hole.len(), 2, "{hole:?}");
        assert!(area(&hole) >= 200.0 * 100.0 - 400.0);
    }
    let (item, _) = clip(&[("m", [10.0, 10.0], &[("opacity", Value::Float(50.0))])]);
    let half = |item: &AiItem| match item {
        AiItem::Group(g) => g.opacity,
        _ => 1.0,
    };
    let AiItem::Group(outer) = &item else {
        panic!("{item:?}")
    };
    assert_eq!(
        outer.opacity * outer.items.iter().map(half).product::<f64>(),
        0.5
    );
    let (item, notes) = clip(&[("m", [10.0, 10.0], &[("feather", Value::Vec2([4.0, 4.0]))])]);
    assert_eq!(notes[0].what, Became::PictureOfMasks);
    let AiItem::Image(picture) = &item else {
        panic!("{item:?}")
    };
    assert_eq!(picture.to_board * Point::ZERO, Point::new(5.0, 6.0));
    assert_eq!(picture.name.as_deref(), Some("a"));
}

#[test]
fn mattes_are_opacity_masks() {
    let (mut stage, comp) = solids(&["m", "a"]);
    set(&mut stage, "m", "enabled", Value::Bool(false));
    set(
        &mut stage,
        "a",
        "track_matte",
        Value::Enum("alpha_inverted".into()),
    );
    let matte = PrimPath::new("/comps/main/layers/m").unwrap();
    set(&mut stage, "a", "track_matte_layer", Value::PrimRef(matte));
    let place = Value::Vec3([50.0, 0.0, 0.0]);
    set(&mut stage, "m", "transform:position", place);
    set(&mut stage, "m", "transform:opacity", Value::Float(40.0));
    let exported = frame(&stage, &comp);
    assert_eq!(exported.notes, []);
    let [layer] = exported.doc.artboards[0].layers.as_slice() else {
        panic!("only what shows")
    };
    let [AiItem::Group(group)] = layer.items.as_slice() else {
        panic!("{layer:?}")
    };
    let mask = group.mask.as_ref().expect("a mask");
    assert!(mask.inverted);
    let [AiItem::Group(matte)] = mask.items.as_slice() else {
        panic!("{mask:?}")
    };
    assert!((matte.opacity - 0.4).abs() < 1e-6);
    let AiItem::Path(path) = &matte.items[0] else {
        panic!("{matte:?}")
    };
    assert_eq!(path.subpaths[0].vertices[0], [50.0, 0.0]);
    assert_eq!(path.paints[0].brush, Brush::Solid([1.0; 4]));
    // Copied with everything else, the matte that is turned off is no object; alone it is one.
    let comp = at_start(&stage, &comp);
    let all: Vec<PrimPath> = comp.layers.iter().map(|l| l.path.clone()).collect();
    for (copied, name) in [(&all[..], "a"), (&all[..1], "m")] {
        let made = copied_artwork(&comp, "Copied", copied, &mut no_picture);
        let items = &made.doc.artboards[0].layers[0].items;
        let names: Vec<_> = items.iter().map(AiItem::name).collect();
        assert_eq!(names, [Some(name)]);
    }
}

#[test]
fn what_no_outline_says_is_a_picture_and_told() {
    let note = |layer: &str, what| Note {
        layer: layer.into(),
        what,
    };
    // Turned away it is seen at an angle; turned about the axis it is looked along it is not.
    for (attr, notes) in [
        (
            "transform:rotation_y",
            vec![note("a", Became::PictureOfThreeD)],
        ),
        ("transform:rotation", vec![]),
    ] {
        let (mut stage, comp) = solids(&["a"]);
        set(&mut stage, "a", "three_d", Value::Bool(true));
        set(&mut stage, "a", attr, Value::Float(30.0));
        assert_eq!(frame(&stage, &comp).notes, notes, "{attr}");
    }
    let (mut stage, comp) = solids(&["b", "a"]);
    set(&mut stage, "b", "adjustment_layer", Value::Bool(true));
    set(
        &mut stage,
        "a",
        "blend_mode",
        Value::Enum("hard_mix".into()),
    );
    let exported = frame(&stage, &comp);
    let wanted = [note("b", Became::LeftOut), note("a", Became::NormalMode)];
    assert_eq!(exported.notes, wanted);
    assert_eq!(exported.doc.artboards[0].layers.len(), 1);
}

#[test]
fn copied_masks_are_outlines_that_can_be_seen() {
    let (mut stage, comp) = solids(&["a"]);
    mask(&mut stage, "m", [10.0, 10.0], &[]);
    let place = Value::Vec3([50.0, 5.0, 0.0]);
    set(&mut stage, "a", "transform:position", place);
    let comp = at_start(&stage, &comp);
    let of = PrimPath::new("/comps/main/layers/a/masks/m").unwrap();
    let copied = copied_contents(&comp, "Copied", &[of]);
    let [AiItem::Path(path)] = copied.doc.artboards[0].layers[0].items.as_slice() else {
        panic!("{copied:?}")
    };
    assert_eq!(path.subpaths[0].vertices[0], [60.0, 15.0]);
    assert!(matches!(path.paints[0].kind, PaintKind::Stroke(_)));
}
