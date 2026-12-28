//! An .ai file opened as a drawing. The data are as Illustrator 30.4 writes them, shortened.

use std::sync::Arc;

use bae_draw::effects::Soft;
use bae_draw::scene::{Along, NoSources, Sources};
use bae_draw::{look, place, query, shape};
use bae_interop_ai::drawn::Drawn;
use bae_interop_ai::{
    KeptKind, LostKind, OpenedDrawing, open_drawing, read_bytes, save_drawing, save_drawing_file,
};
use bae_model::{AuthorId, CommandRegistry, PrimPath, PrimType, Stage, TextDocument, Value};
use bae_vector::Picture;
use bae_vector::kurbo::{Affine, Point};
use bae_vector::scene::DrawItem;
use serde_json::{Value as Json, json};

const HEAD: &str = "\
%!PS-Adobe-3.0 
%AI24_LargeCanvasScale: 1
%AI9_ColorModel: 1
%%EndComments
%%BeginSetup
%AI5_BeginGradient: (Mine)
(Mine) 0 2 Bd
[
0 0 0 0 1 0 0 2 1 6 30 0 %_BS
%_0 0 0 0 1 0 0 2 1 6 30 0 Bs
0 0 0 0 0 0 1 2 0.5 6 50 100 %_BS
%_0 0 0 0 0 0 1 2 0.5 6 50 100 Bs
BD
%AI5_EndGradient
%AI14_BeginSymbol
(Dot)
0 A
0 Xw
0 Ae
u
4 As
0 O
0 0 0 0 1 0 0 Xa
0 1 0 0 0 Xy
0 J 0 j 1 w 10 M []0 d
0 XR
-10 20 m
-10 -10 L
10 -10 L
10 20 L
-10 20 L
f
U
9 () XW
%AI10_EndSymbol
%AI9_BeginDocumentData
%_/Document :
%_/Dictionary :
%_/Array :
%_/Dictionary :
%_400 -300 /RealPointRelToROrigin
%_ (PositionPoint2) ,
%_(Front) /UnicodeString (Name) ,
%_0 0 /RealPointRelToROrigin
%_ (PositionPoint1) ,
%_; ,
%_/Dictionary :
%_720 -200 /RealPointRelToROrigin
%_ (PositionPoint2) ,
%_(Back) /UnicodeString (Name) ,
%_420 0 /RealPointRelToROrigin
%_ (PositionPoint1) ,
%_; ,
%_; (ArtboardArray) ,
%_; /Recorded ,
%_;
%AI9_EndDocumentData
%%EndSetup
";

const STATE: &str = "\
0 O
0 0 0 0 1 0 0 Xa
0 1 0 0 0 Xy
0 J 0 j 1 w 10 M []0 d
0 XR
";

fn named(name: &str) -> String {
    format!("%_/ArtDictionary :\n%_/XMLUID : ({name}) ; (AI10_ArtUID) ,\n%_;\n%_\n")
}

fn layer(name: &str, how: &str, art: &str) -> String {
    format!(
        "%AI5_BeginLayer\n{how} Lb\n({name}) Ln\n0 AE\n{}0 A\n0 Xw\n{STATE}{art}LB\n%AI5_EndLayer--\n",
        named(name)
    )
}

/// A rectangle, painted with `op`.
fn rectangle([x, y, w, h]: [f64; 4], op: &str, name: &str) -> String {
    let (right, below, y) = (x + w, -(y + h), -y);
    let points = format!(
        "4 As\n{x} {below} m\n{x} {y} L\n{right} {y} L\n{right} {below} L\n{x} {below} L\n{op}\n"
    );
    points
        + &if name.is_empty() {
            String::new()
        } else {
            named(name)
        }
}

fn commented(text: &str) -> String {
    let lines = text.lines().map(|l| match l.starts_with("%_") {
        true => format!("{l}\n"),
        false => format!("%_{l}\n"),
    });
    lines.collect()
}

fn file(layers: &[String]) -> String {
    let end = "%%PageTrailer\n%%Trailer\n%%EOF\n".to_owned();
    let file = [&[HEAD.to_owned()], layers, &[end]].concat().concat();
    file.replace('\n', "\r")
}

fn read(layers: &[String]) -> OpenedDrawing {
    open_drawing(file(layers).as_bytes()).expect("it is as it should be")
}

const USUAL: &str = "1 1 1 1 0 0 1 0 79 128 255 0 50 0";

fn art(art: &str) -> OpenedDrawing {
    read(&[layer("Art", USUAL, art)])
}

struct Shown(Stage, PrimPath);

impl Shown {
    fn new(opened: OpenedDrawing) -> Self {
        let mut stage = Stage::new();
        let me = AuthorId::new("user:me").unwrap();
        let (made, _) = stage
            .transact(&me, "Open", |tx| {
                opened.create(tx, Some("File".into()), None, &[])
            })
            .unwrap();
        Shown(stage, made.path)
    }

    /// With pictures of the project for those in the file.
    fn new_with(opened: OpenedDrawing) -> Self {
        let mut stage = Stage::new();
        let me = AuthorId::new("user:me").unwrap();
        let count = opened.pictures.len();
        let paths: Vec<PrimPath> = (0..count)
            .map(|i| PrimPath::new(&format!("/assets/p{i}")).unwrap())
            .collect();
        let make = |tx: &mut bae_model::Transaction<'_>| {
            for path in &paths {
                bae_model::making::ensure_folder(tx, &path.parent().unwrap())?;
                bae_model::making::create(tx, path, PrimType::ASSET, None)?;
            }
            opened.create(tx, None, None, &paths)
        };
        let (made, _) = stage.transact(&me, "Open", make).unwrap();
        Shown(stage, made.path)
    }

    fn all(&self) -> Vec<PrimPath> {
        let mut out = Vec::new();
        let mut open = query::layers(&self.0, &self.1);
        while let Some(path) = open.pop() {
            open.extend(query::artwork(&self.0, &path));
            out.push(path);
        }
        out
    }

    fn named(&self, name: &str) -> PrimPath {
        let is = |p: &PrimPath| self.value(p, "name") == Some(Value::String(name.into()));
        self.all()
            .into_iter()
            .find(is)
            .unwrap_or_else(|| panic!("no {name}"))
    }

    fn value(&self, path: &PrimPath, attr: &str) -> Option<Value> {
        self.0.prim(path).unwrap().value(attr).cloned()
    }

    fn of(&self, name: &str, attr: &str) -> Option<Value> {
        self.value(&self.named(name), attr)
    }

    /// Where it is seen: left, top, right, bottom.
    fn seen(&self, name: &str) -> [i64; 4] {
        let path = self.named(name);
        let within = place::in_drawing(&self.0, &path.parent().unwrap());
        let is = place::bounds(&self.0, &path, within).unwrap();
        [is.x0, is.y0, is.x1, is.y1].map(|v| (v * 100.0).round() as i64)
    }

    /// Names of what is in it, topmost first.
    fn names(&self, within: &PrimPath) -> String {
        let one = |p: &PrimPath| {
            let name = self.value(p, "name");
            let name = name
                .as_ref()
                .and_then(Value::as_str)
                .unwrap_or("?")
                .to_owned();
            match self.names(p) {
                inside if inside.is_empty() => name,
                inside => format!("{name}({inside})"),
            }
        };
        let all: Vec<String> = query::artwork(&self.0, within).iter().map(one).collect();
        all.join(" ")
    }
}

fn enumerated(value: &str) -> Option<Value> {
    Some(Value::Enum(value.into()))
}

#[test]
fn artboards_layers_and_objects_are_as_in_the_file() {
    let inner = layer(
        "Sub",
        "1 1 0 1 0 0 1 2 79 255 79 0 50 0",
        &rectangle([520.0, 20.0, 60.0, 60.0], "f", "in_sub"),
    );
    let group = format!(
        "0 Ae\nu\n{}{}U\n{}1 0.6 0 2 0 Xy\n0 0 Xd\n6 () XW\n",
        rectangle([10.0, 10.0, 20.0, 20.0], "f", "low"),
        rectangle([20.0, 20.0, 20.0, 20.0], "f", "high"),
        named("group")
    );
    let upper = format!(
        "{}{inner}0 0.7 0 2 0 Xy\n0 0 Xd\n7 () XW\n",
        rectangle([440.0, 20.0, 60.0, 60.0], "f", "above")
    );
    let opened = read(&[
        layer("Shapes", USUAL, &group),
        layer("Upper", "0 1 1 1 0 0 1 1 255 79 79 0 50 0", &upper),
    ]);
    assert_eq!((opened.cmyk, opened.notes.len()), (false, 0));
    let shown = Shown::new(opened);
    let boards = query::artboards(&shown.0, &shown.1);
    let boards = boards
        .iter()
        .map(|b| query::artboard_info(&shown.0, b).unwrap());
    let boards: Vec<_> = boards.map(|b| (b.name, b.origin, b.size)).collect();
    let expected = [
        ("Front".to_owned(), [0.0, 0.0], [400.0, 300.0]),
        ("Back".to_owned(), [420.0, 0.0], [300.0, 200.0]),
    ];
    assert_eq!(boards, expected);
    let layers = query::layers(&shown.0, &shown.1);
    let names: Vec<String> = layers.iter().map(|l| shown.names(l)).collect();
    assert_eq!(names, ["Sub(in sub) above", "group(high low)"]);
    assert_eq!(shown.of("Upper", "visible"), Some(Value::Bool(false)));
    assert_eq!(
        shown.of("Upper", "transform:opacity"),
        Some(Value::Float(70.0))
    );
    assert_eq!(shown.of("Sub", "locked"), Some(Value::Bool(true)));
    assert_eq!(
        shown.of("group", "transform:opacity"),
        Some(Value::Float(60.0))
    );
    assert_eq!(shown.of("group", "blend_mode"), enumerated("multiply"));
    assert_eq!(shown.of("high", "transform:opacity"), None);
    assert_eq!(shown.seen("above"), [44000, 2000, 50000, 8000]);
    assert_eq!(shown.seen("low"), [1000, 1000, 3000, 3000]);
    // Every object says which one of the file it is, none the same.
    let mut of: Vec<_> = shown
        .all()
        .iter()
        .map(|p| shown.value(p, "ai:of").unwrap())
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    of.sort();
    of.dedup();
    assert_eq!(of.len(), shown.all().len());
}

#[test]
fn paths_are_painted_as_the_lines_before_them_say() {
    let ring = format!(
        "*u\n0 0 0 0 0 1 0 Xa\n{}{}*U\n{}",
        rectangle([180.0, 80.0, 60.0, 60.0], "f", ""),
        rectangle([195.0, 95.0, 30.0, 30.0], "f", ""),
        named("ring")
    );
    let text = [
        "1 A\n".to_owned(),
        rectangle([0.0, 0.0, 10.0, 10.0], "f", "locked"),
        "0 A\n1 Xw\n".into(),
        rectangle([0.0, 0.0, 10.0, 10.0], "f", "hidden"),
        "0 Xw\n".into(),
        rectangle([0.0, 0.0, 10.0, 10.0], "(n) *", "guide"),
        "0 R\n0 0 0 0 0 0 1 XA\n1 J 2 j 4 w [6 3 ]2 d\n".into(),
        rectangle([20.0, 80.0, 60.0, 40.0], "s", "dashed"),
        "0 J 0 j 2 w []0 d\n3 As\n100 -80 m\n115 -120 130 -120 v\n145 -120 160 -80 Y\nS\n".into(),
        named("open"),
        ring,
        "1 O\n1 XR\n".into(),
        rectangle([0.0, 0.0, 10.0, 10.0], "f", "over"),
    ];
    let shown = Shown::new(art(&text.concat()));
    assert_eq!(shown.of("locked", "locked"), Some(Value::Bool(true)));
    assert_eq!(shown.of("hidden", "locked"), None);
    assert_eq!(shown.of("hidden", "visible"), Some(Value::Bool(false)));
    assert_eq!(shown.of("guide", "guide"), Some(Value::Bool(true)));
    assert_eq!(shown.of("guide", "fill:kind"), None);
    assert_eq!(shown.of("dashed", "fill:kind"), None);
    let dashed = |attr: &str| shown.of("dashed", &format!("stroke:{attr}"));
    assert_eq!(dashed("color"), Some(Value::Color([0.0, 0.0, 1.0, 1.0])));
    assert_eq!(dashed("width"), Some(Value::Float(4.0)));
    assert_eq!(dashed("dashes"), Some(Value::FloatList(vec![6.0, 3.0])));
    assert_eq!(dashed("dash_offset"), Some(Value::Float(2.0)));
    assert_eq!(
        (dashed("line_cap"), dashed("line_join")),
        (enumerated("round"), enumerated("bevel"))
    );
    // An open path with a smooth anchor in the middle.
    let open = shape::outline(&shown.0.prim(&shown.named("open")).unwrap()).unwrap();
    let [contour] = open.contours.as_slice() else {
        panic!("{open:?}")
    };
    assert!(!contour.closed && contour.anchors.len() == 3);
    let middle = contour.anchors[1];
    assert_eq!(
        (middle.into, middle.out, middle.smooth),
        ([-15.0, 0.0], [15.0, 0.0], true)
    );
    // A compound path is one object.
    let ring = shape::outline(&shown.0.prim(&shown.named("ring")).unwrap()).unwrap();
    assert_eq!(
        ring.contours
            .iter()
            .map(|c| c.anchors.len())
            .collect::<Vec<_>>(),
        [4, 4]
    );
    assert_eq!(shown.seen("ring"), [18000, 8000, 24000, 14000]);
    assert_eq!(
        shown.of("ring", "fill:color"),
        Some(Value::Color([0.0, 1.0, 0.0, 1.0]))
    );
    assert_eq!(shown.of("over", "fill:overprint"), Some(Value::Bool(true)));
    assert_eq!(shown.of("over", "fill:fill_rule"), enumerated("even_odd"));
}

#[test]
fn masks_gradients_and_symbols() {
    let clip = rectangle([30.0, 150.0, 50.0, 40.0], "h\nW\nn", "mask");
    let cut = format!(
        "0 Ae\nq\n{}{clip}Q\n{}9 () XW\n",
        rectangle([20.0, 140.0, 60.0, 60.0], "f", "cut"),
        named("masked")
    );
    let points = "4 As\n280 -190 m\n280 -150 L\n360 -150 L\n360 -190 L\n280 -190 L\n";
    let gradient = format!(
        "{points}Bb\n1 (Mine) 0 0 0 1 1 0 0 1 0 0 1 Bg\n80 0 0 -40 280 -150 Xm\n80 0 0 -40 280 -150 Bm\nf\n0 BB\n{}",
        named("gradient")
    );
    let light = commented(&rectangle([0.0, 0.0, 10.0, 10.0], "f", "light"));
    let seen = format!(
        "0 Ae\nu\n{}U\n%_/ArtDictionary :\n%_/Mask :\n%_1 /Bool (Inverted) ,\n%_X=\n{light}%_X+\n%_; (AI9_Mask) ,\n%_/XMLUID : (dim) ; (AI10_ArtUID) ,\n%_;\n%_\n9 () XW\n",
        rectangle([0.0, 0.0, 10.0, 10.0], "f", "a")
    );
    let dot = format!(
        "/SymbolInstance :\n(Dot)  /SymbolRef ,\n2 0 0 -2 250 -240 /RTransformMatrix\n;\n\n{}9 () XW\n",
        named("instance")
    );
    let opened = art(&[cut, gradient, seen, dot].concat());
    assert_eq!(opened.notes, []);
    let shown = Shown::new(opened);
    assert_eq!(shown.of("mask", "clips"), Some(Value::Bool(true)));
    assert_eq!(shown.of("mask", "fill:kind"), None);
    assert_eq!(shown.names(&shown.named("masked")), "mask cut");
    // About the middle of the object: (320, 170).
    let of = |attr: &str| shown.of("gradient", &format!("fill:{attr}"));
    assert_eq!(of("kind"), enumerated("gradient"));
    let place = |attr: &str| match of(attr) {
        Some(Value::Vec2(v)) => v.map(|v| (v * 1e6).round() / 1e6),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        (place("start_point"), place("end_point")),
        ([-40.0, -20.0], [40.0, -20.0])
    );
    let colors = [
        0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.5, 0.3, 0.3,
    ];
    assert_eq!(of("colors"), Some(Value::FloatList(colors.to_vec())));
    assert_eq!(of("color_stops"), Some(Value::Int(2)));
    let mask = query::mask(&shown.0, &shown.named("dim")).unwrap();
    assert_eq!(shown.names(&mask), "light");
    assert_eq!(shown.value(&mask, "inverted"), Some(Value::Bool(true)));
    assert_eq!(shown.value(&mask, "clip"), Some(Value::Bool(false)));
    // The symbol is there once, and upright.
    let instance = shown.named("instance");
    assert!(
        shown
            .0
            .prim(&instance)
            .unwrap()
            .is_a(&PrimType::ART_INSTANCE)
    );
    assert_eq!(
        shown.value(&instance, "transform:position"),
        Some(Value::Vec2([250.0, 240.0]))
    );
    assert_eq!(
        shown.value(&instance, "transform:scale"),
        Some(Value::Vec2([200.0, 200.0]))
    );
    assert_eq!(shown.value(&instance, "transform:rotation"), None);
    let source = shown.value(&instance, "source").unwrap();
    let symbol = source.as_prim_ref().unwrap();
    assert_eq!(
        shown.value(symbol, "name"),
        Some(Value::String("Dot".into()))
    );
    let [inside] = query::artwork(&shown.0, symbol).try_into().unwrap();
    let is = place::bounds(&shown.0, &inside, bae_vector::kurbo::Affine::IDENTITY).unwrap();
    // (In the file 20 is below: there it goes down.)
    assert_eq!([is.x0, is.y0, is.x1, is.y1], [-10.0, -10.0, 10.0, 20.0]);
}

#[test]
fn what_only_illustrator_makes_is_there_as_it_looks() {
    let at = [500.0, 20.0, 40.0, 40.0];
    // Two fills on one outline: that is one object with two fills.
    let twice = format!(
        "0 Ae\nu\n0 0 0 0 0 1 0 Xa\n{}0 0 0 0 0 0 1 Xa\n0 0.5 0 0 0 Xy\n{}U\n{}0 0 Xd\n6 () XW\n{}1 (Two) XW\n0 1 0 0 0 Xy\n",
        rectangle(at, "f", ""),
        rectangle(at, "f", ""),
        named("twice_00000096059357235726804900000011235906085637542060_"),
        commented(&rectangle(at, "n", "twice")),
    );
    let glowing = format!(
        "0 Ae\nu\n{}{}U\n0 0 Xd\n6 () XW\n{}1 (Glow) XW\n",
        rectangle([0.0, 0.0, 50.0, 50.0], "f", ""),
        rectangle([5.0, 5.0, 40.0, 40.0], "f", ""),
        commented(&rectangle([5.0, 5.0, 40.0, 40.0], "n", "glowing")),
    );
    let made_of = format!("0 Ae\nu\n{}U\n9 () XW\n", rectangle(at, "f", "from"));
    let blend = format!(
        "{}0 Ap\n0 A\n0 Xw\n0 Ae\nu\n{STATE}{}{}U\n9 () XW\n0 Ae\n(Adobe Path Blends) 1 0 92 XP\n%4443\n{}9 () XW\n",
        commented(&made_of),
        rectangle([0.0, 0.0, 10.0, 10.0], "f", ""),
        rectangle([30.0, 0.0, 10.0, 10.0], "f", ""),
        named("blend")
    );
    let after = format!(
        "{}(Dots) 0 0 1 1 0 0 0 0 0 [1 0 0 1 0 0] p\n{}",
        rectangle([0.0, 100.0, 10.0, 10.0], "f", "after"),
        rectangle([0.0, 200.0, 10.0, 10.0], "f", "dotted"),
    );
    let opened = art(&[twice, glowing, blend, after].concat());
    let notes: Vec<_> = opened
        .notes
        .iter()
        .map(|n| (n.what, n.object.as_deref().unwrap_or("")))
        .collect();
    assert_eq!(
        notes,
        [
            (KeptKind::Appearance, "glowing"),
            (KeptKind::Blend, "blend"),
            (KeptKind::Pattern, "dotted")
        ]
    );
    let shown = Shown::new(opened);
    let [layer] = query::layers(&shown.0, &shown.1).try_into().unwrap();
    assert_eq!(
        shown.names(&layer),
        "dotted after blend(? ?) glowing(? ?) twice"
    );
    let twice = shown.0.prim(&shown.named("twice")).unwrap();
    let items = look::items(&twice);
    assert_eq!(items, ["fill", "fill_2"]);
    assert_eq!(
        twice.value("fill:color"),
        Some(&Value::Color([0.0, 0.0, 1.0, 1.0]))
    );
    assert_eq!(twice.value("fill:opacity"), Some(&Value::Float(50.0)));
    assert_eq!(
        twice.value("fill_2:color"),
        Some(&Value::Color([0.0, 1.0, 0.0, 1.0]))
    );
    assert_eq!(shown.of("dotted", "fill:kind"), enumerated("pattern"));
    assert_eq!(shown.of("glowing", "live:kind"), enumerated("unknown"));
    assert_eq!(shown.of("blend", "live:kind"), enumerated("blend"));
    assert_eq!(shown.seen("blend"), [0, 0, 4000, 1000]);
    // What it draws is not another object of the file.
    let inside = query::artwork(&shown.0, &shown.named("blend"));
    assert_eq!(shown.value(&inside[0], "ai:of"), None);
    assert_eq!(shown.of("after", "transform:opacity"), None);
}

#[test]
fn a_pattern_comes_with_what_is_filled_with_it() {
    // A piece of 10 by 20, with something in its top left corner.
    let piece = commented(&rectangle([100.0, -220.0, 5.0, 10.0], "f", ""));
    let pattern =
        format!("%AI3_BeginPattern: (Dots)\n(Dots) 100 200 110 220\n{piece}%AI3_EndPattern\n");
    let filled = |name| {
        let shape = rectangle([0.0, 200.0, 10.0, 10.0], "f", name);
        format!("(Dots) 0 0 1 1 0 0 0 0 0 [1 0 0 1 0 0] p\n{shape}")
    };
    let both = [filled("one"), filled("two")].concat();
    let opened = read(&[pattern, layer("Art", USUAL, &both)]);
    assert!(opened.notes.is_empty(), "{:?}", opened.notes);
    let all = opened.patterns.iter().map(|p| (p.name.as_str(), p.size));
    assert_eq!(all.collect::<Vec<_>>(), [("Dots", [10.0, 20.0])]);
    let shown = Shown::new(opened);
    let Some(Value::PrimRef(pattern)) = shown.of("one", "fill:pattern") else {
        panic!("it has one")
    };
    let inside = query::artwork(&shown.0, &pattern);
    let [piece] = inside.as_slice() else {
        panic!("{inside:?}")
    };
    let is = place::bounds(&shown.0, piece, Affine::IDENTITY).unwrap();
    assert_eq!([is.x0, is.y0, is.x1, is.y1], [0.0, 0.0, 5.0, 10.0]);
    // From the middle of the shape to the corner of the piece.
    let at = Value::FloatList(vec![1.0, 0.0, 0.0, 1.0, 95.0, -425.0]);
    assert_eq!(shown.of("one", "fill:pattern_at"), Some(at));
    assert_eq!(
        shown.of("two", "fill:pattern"),
        shown.of("one", "fill:pattern")
    );
}

#[test]
fn inks_are_kept() {
    let layers = [layer(
        "Art",
        USUAL,
        &format!(
            "0 1 0.9 0 k\n{}",
            rectangle([0.0, 0.0, 9.0, 9.0], "f", "red")
        ),
    )];
    let file = [
        HEAD.replace("ColorModel: 1", "ColorModel: 2"),
        layers.concat(),
    ]
    .concat();
    let opened = open_drawing(file.as_bytes()).unwrap();
    assert!(opened.cmyk);
    let shown = Shown::new(opened);
    assert_eq!(
        shown.of("red", "fill:ink"),
        Some(Value::FloatList(vec![0.0, 1.0, 0.9, 0.0]))
    );
    assert!(query::drawing_info(&shown.0, &shown.1).unwrap().cmyk);
    // A swatch that everything with it follows, at 60 percent: in such documents it is of inks.
    let global = format!(
        "0 1 0.5 0 (Global) 0.4 0 Xk\n{}0 Ae\nu\nU\n9 () XW\n",
        rectangle([0.0, 0.0, 9.0, 9.0], "f", "swatch")
    );
    let file = [
        HEAD.replace("ColorModel: 1", "ColorModel: 2"),
        layer("Art", USUAL, &global),
    ];
    let opened = open_drawing(file.concat().as_bytes()).unwrap();
    assert_eq!(opened.notes, []);
    let shown = Shown::new(opened);
    let ink = shown.of("swatch", "fill:ink");
    assert_eq!(ink, Some(Value::FloatList(vec![0.0, 0.6, 0.3, 0.0])));
    // (An empty group is none.)
    assert_eq!(shown.all().len(), 2);
    assert!(open_drawing(b"%!PS-Adobe-3.0 \n%%EOF\n").is_err());
}

// ---------------------------------------------------------------- and back

impl Shown {
    fn run(&mut self, id: &str, params: Json) -> Json {
        let mut commands = CommandRegistry::with_builtins();
        bae_draw::register_commands(&mut commands).unwrap();
        let me = AuthorId::new("user:me").unwrap();
        let done = commands.execute(&mut self.0, &me, id, params);
        done.unwrap_or_else(|e| panic!("{id}: {e}")).output
    }

    /// Everything there is in it, the topmost first: what it is, where, and how it looks.
    fn told(&self) -> Vec<String> {
        fn go(all: &Shown, art: &PrimPath, deep: usize, out: &mut Vec<String>) {
            let view = all.0.prim(art).unwrap();
            if view.value("dissolved") == Some(&Value::Bool(true)) {
                let inside = query::artwork(&all.0, art);
                return inside.iter().for_each(|a| go(all, a, deep, out));
            }
            let mut text = format!("{:deep$}{:?}", "", view.prim_type().unwrap());
            let seen = |n: &&str| {
                let not = [
                    "ai:",
                    "transform:p",
                    "transform:a",
                    "transform:s",
                    "transform:r",
                ];
                let own = ["path", "points", "look"].iter().any(|p| n.starts_with(p));
                let placed = [
                    ":start_point",
                    ":end_point",
                    ":pattern_at",
                    ":pattern",
                    ":swatch",
                ];
                let placed = placed.iter().any(|p| n.ends_with(p)) || n.contains(":gradient_");
                !own && !placed && !not.iter().any(|p| n.starts_with(p))
            };
            let mut names: Vec<&str> = view.attr_names().into_iter().filter(seen).collect();
            names.sort_unstable();
            for name in names {
                let value = view.value(name).unwrap();
                // (What says that it is as usual says nothing.)
                let usual = bae_model::schema::attr_def(view.prim_type().unwrap(), name);
                if usual.and_then(|d| d.default.to_value()).as_ref() != Some(value) {
                    text += &format!(" {name}={value:?}");
                }
            }
            // Gradients and patterns where they are in the drawing.
            for item in look::items(&view) {
                let to = place::in_drawing(&all.0, art);
                let of = |what: &str| view.value(&look::attr(&item, what));
                let two = |what: &str, or: [f64; 2]| match of(what) {
                    Some(Value::Vec2(v)) => *v,
                    _ => or,
                };
                if of("kind") == enumerated("gradient").as_ref() {
                    let [w, h] = two("gradient_scale", [100.0; 2]).map(|v| v / 100.0);
                    let turned = of("gradient_rotation").and_then(Value::as_f64);
                    let turn = Affine::rotate(turned.unwrap_or(0.0).to_radians());
                    let to = to * turn * Affine::scale_non_uniform(w, h);
                    let ends = ["start_point", "end_point"].map(|p| {
                        let [x, y] = two(p, [0.0; 2]);
                        to * Point::new(x, y)
                    });
                    let kind = of("gradient_type");
                    text += &format!(" {item}: {kind:?} from {:.2} to {:.2}", ends[0], ends[1]);
                }
                if let Some(Value::FloatList(at)) = of("pattern_at") {
                    let at = to * Affine::new(at.as_slice().try_into().unwrap());
                    let Some(Value::PrimRef(pattern)) = of("pattern") else {
                        panic!("{item}")
                    };
                    let name = all.value(pattern, "name");
                    let at = at.as_coeffs().map(|v| format!("{v:.3}")).join(" ");
                    text += &format!(" {item}: {name:?} at {at}");
                }
            }
            for effect in bae_draw::effects::of(&all.0, art) {
                let set = bae_draw::effects::Set::read_any(&all.0, &effect).unwrap();
                let on = all.value(&effect, "enabled") != Some(Value::Bool(false));
                let of = bae_draw::effects::item(&all.0, &effect).unwrap_or_default();
                text += &format!(" [{} {on} {of} {:?}]", set.name, set.values);
            }
            if let Some(outline) = shape::outline(&view) {
                let to = place::in_drawing(&all.0, art);
                let at = |p: [f64; 2]| {
                    let p = to * bae_vector::kurbo::Point::new(p[0], p[1]);
                    format!("{:.3} {:.3}", p.x, p.y).replace("-0.000", "0.000")
                };
                for contour in &outline.contours {
                    text += if contour.closed { " (" } else { " <" };
                    for a in &contour.anchors {
                        let [i, o] = [a.into, a.out].map(|h| at([a.at[0] + h[0], a.at[1] + h[1]]));
                        text += &format!("{}; {i}; {o}; {} | ", at(a.at), a.smooth);
                    }
                }
            }
            out.push(text);
            let inside = query::artwork(&all.0, art);
            inside.iter().for_each(|a| go(all, a, deep + 2, out));
        }
        let mut out = Vec::new();
        let layers = query::layers(&self.0, &self.1);
        layers.iter().for_each(|l| go(self, l, 0, &mut out));
        out
    }

    /// Saved and opened again; what was not saved as it is.
    fn again(&self, file: &str) -> (Shown, Vec<LostKind>) {
        let saved = save_drawing(&self.0, &self.1, &NoSources, Some(file.as_bytes())).unwrap();
        let again = open_drawing(&saved.data);
        let again =
            again.unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&saved.data)));
        (
            Shown::new(again),
            saved.lost.iter().map(|l| l.what).collect(),
        )
    }
}

/// An object whose look is from the Appearance panel: what that draws is more than its own
/// outline, a shadow is below it.
fn mixed_part(name: &str) -> String {
    format!(
        "0 Ae\nu\n{}{}U\n9 () XW\n{}1 (Anon x) XW\n",
        rectangle([203.0, 3.0, 10.0, 10.0], "f", ""),
        rectangle([200.0, 0.0, 10.0, 10.0], "f", ""),
        commented(&rectangle([200.0, 0.0, 10.0, 10.0], "f", name))
    )
}

/// Of all kinds, with lines that say only what is another than before.
fn mixed() -> String {
    let curved = "\
3 As
0 R
0 0 0 0 0 0 1 XA
1 J 2 j 4 w [6 3 ]2 d
20 -120 m
20 -98 38 -80 60 -80 c
82 -80 100 -98 100 -120 C
S
";
    let compound = format!(
        "0 Ae\n*u\n4 As\n0 0 0 0 0 1 0 Xa\n{}{}*U\n{}",
        rectangle([0.0, 0.0, 30.0, 30.0], "f", ""),
        rectangle([10.0, 10.0, 10.0, 10.0], "f", ""),
        named("ring")
    );
    let glowing = mixed_part("glowing");
    let clip = format!(
        "0 Ae\nq\n{}4 As\n0 -50 m\n0 0 L\n50 0 L\n50 -50 L\n0 -50 L\nh\nW\nn\nQ\n{}9 () XW\n",
        rectangle([0.0, 0.0, 90.0, 90.0], "f", "cut"),
        named("clipped")
    );
    let group = format!(
        "0 Ae\nu\n{}1 A\n{}0 A\n{}U\n{}1 0.6 0 2 0 Xy\n0 0 Xd\n6 () XW\n",
        rectangle([10.0, 10.0, 20.0, 20.0], "f", "low"),
        rectangle([20.0, 20.0, 20.0, 20.0], "b", "locked"),
        rectangle([30.0, 20.0, 20.0, 20.0], "s", "high"),
        named("group")
    );
    let art = [
        rectangle([0.0, 0.0, 40.0, 30.0], "b", "first"),
        format!("{curved}{}", named("open")),
        format!("0 1 0 0 0 Xy\n{compound}"),
        format!("0 0 0 0 1 0 1 Xa\n0 0.5 0 0 0 Xy\n{glowing}"),
        clip,
        format!("0 1 0 0 0 Xy\n{group}"),
        format!("1 Xw\n{}", rectangle([5.0, 5.0, 5.0, 5.0], "f", "hidden")),
    ];
    let more = rectangle([440.0, 20.0, 60.0, 60.0], "f", "above");
    file(&[
        layer("Art", USUAL, &art.concat()),
        layer("Upper", "1 1 1 1 0 0 1 1 255 79 79 0 50 0", &more),
    ])
}

#[test]
fn what_nobody_changed_is_saved_as_it_was() {
    let file = mixed();
    let shown = Shown::new(open_drawing(file.as_bytes()).unwrap());
    let saved = save_drawing(&shown.0, &shown.1, &NoSources, Some(file.as_bytes())).unwrap();
    assert_eq!(String::from_utf8(saved.data).unwrap(), file);
    assert_eq!(saved.lost, []);
}

/// Whatever is done to it: the file says what the drawing has.
#[test]
fn what_was_changed_is_saved_as_it_is() {
    let file = mixed();
    let open = || Shown::new(open_drawing(file.as_bytes()).unwrap());
    let check = |what: &str, shown: &Shown, lost: &[LostKind]| {
        let (again, was_lost) = shown.again(&file);
        let (is, wanted) = (again.told(), shown.told());
        for (is, wanted) in is.iter().zip(&wanted) {
            assert_eq!(is, wanted, "{what}");
        }
        assert_eq!(
            (is.len(), was_lost.as_slice()),
            (wanted.len(), lost),
            "{what}"
        );
    };
    let of = |shown: &Shown, names: &[&str]| -> Json {
        names.iter().map(|n| json!(shown.named(n))).collect()
    };
    // Moved, one in a group and a whole group: the others are where they were.
    let mut shown = open();
    let objects = of(&shown, &["first", "low", "ring"]);
    shown.run(
        "art.transform",
        json!({"objects": objects, "move": [3.0, 4.0], "rotate": 30.0}),
    );
    check("moved", &shown, &[]);
    let mut shown = open();
    let objects = of(&shown, &["group", "clipped"]);
    shown.run(
        "art.transform",
        json!({"objects": objects, "scale": [50.0, 200.0]}),
    );
    check("a group", &shown, &[]);
    // Another order: each still says what it looks like.
    let mut shown = open();
    let objects = of(&shown, &["high", "first"]);
    shown.run("art.reorder", json!({"objects": objects, "to": "back"}));
    let objects = of(&shown, &["ring"]);
    shown.run("art.reorder", json!({"objects": objects, "to": "front"}));
    check("another order", &shown, &[]);
    let mut shown = open();
    let set = json!({
        "fill:color": {"type": "color", "value": [0.25, 0.5, 0.75, 1.0]},
        "stroke:width": {"type": "float", "value": 2.5},
        "transform:opacity": {"type": "float", "value": 40.0},
        "blend_mode": {"type": "enum", "value": "multiply"},
    });
    let objects = of(&shown, &["first", "locked"]);
    let unlock = json!({"objects": of(&shown, &["locked"]), "locked": false});
    shown.run("art.update", unlock);
    shown.run("art.set_look", json!({"objects": objects, "set": set}));
    check("another look", &shown, &[]);
    // Grouped, taken apart, copied, deleted, renamed, hidden, locked.
    let mut shown = open();
    let objects = of(&shown, &["first", "open"]);
    shown.run(
        "art.group",
        json!({"objects": objects, "name": "new group"}),
    );
    let copies = json!({"objects": of(&shown, &["ring"]), "move": [9.0, 0.0], "copy": true});
    shown.run("art.transform", copies);
    shown.run("art.ungroup", json!({"groups": of(&shown, &["group"])}));
    shown.run("art.delete", json!({"objects": of(&shown, &["low"])}));
    let renamed = json!({"objects": of(&shown, &["high"]), "name": "a new (name)"});
    shown.run("art.update", renamed);
    let hidden = json!({"objects": of(&shown, &["cut", "above"]), "visible": false});
    shown.run("art.update", hidden);
    let layer = json!({"objects": of(&shown, &["Upper"]), "locked": true, "name": "Top"});
    shown.run("art.update", layer);
    check("many things", &shown, &[]);
    // What cannot be written yet stays where it was, and is told.
    let mut shown = open();
    let objects = of(&shown, &["glowing"]);
    shown.run(
        "art.transform",
        json!({"objects": objects, "move": [5.0, 0.0]}),
    );
    check("moved, with an effect", &shown, &[]);
    for (what, change) in [
        ("called something else", json!({"name": "glows (more)"})),
        ("hidden", json!({"visible": false})),
        ("locked, too", json!({"locked": true})),
        ("seen again", json!({"visible": true})),
    ] {
        let mut params = change;
        let name = if what == "called something else" {
            "glowing"
        } else {
            "glows (more)"
        };
        params["objects"] = of(&shown, &[name]);
        shown.run("art.update", params);
        check(what, &shown, &[]);
    }
    let unlock =
        json!({"objects": of(&shown, &["glows (more)"]), "locked": false, "name": "glowing"});
    shown.run("art.update", unlock);
    let objects = of(&shown, &["glowing"]);
    shown.run(
        "art.transform",
        json!({"objects": objects, "scale": [50.0, 50.0]}),
    );
    let (again, lost) = shown.again(&file);
    assert_eq!(lost, [LostKind::Placed]);
    assert_eq!(again.told().len(), shown.told().len());
}

/// A path that gets another shape is painted as it was: with its gradient, a color that has a name,
/// a pattern, all where they were.
#[test]
fn a_changed_path_keeps_what_it_is_painted_with() {
    let piece = commented(&rectangle([100.0, -220.0, 5.0, 10.0], "f", ""));
    let pattern =
        format!("%AI3_BeginPattern: (Dots)\n(Dots) 100 200 110 220\n{piece}%AI3_EndPattern\n");
    let points = "4 As\n280 -190 m\n280 -150 L\n360 -150 L\n360 -190 L\n280 -190 L\n";
    let gradient = |name: &str, how: &str| {
        format!(
            "{points}{how}1 (Mine) 0 0 0 1 1 0 0 1 0 0 1 Bg\n80 0 0 -40 280 -150 Xm\n80 0 0 -40 280 -150 Bm\n{}\n0 BB\n{}",
            if how == "Bb\n" { "f" } else { "s" },
            named(name)
        )
    };
    let art = [
        gradient("filled", "Bb\n"),
        gradient("line", "1 Bb\n"),
        format!(
            "0 0.2 0.8 0 (Red one) 0.25 x\n{}",
            rectangle([0.0, 0.0, 40.0, 30.0], "f", "spot")
        ),
        format!(
            "(Dots) 0 0 1 1 0 0 0 0 0 [1 0 0 1 3 4] p\n{}",
            rectangle([0.0, 200.0, 40.0, 30.0], "f", "dotted")
        ),
    ];
    let file = file(&[pattern, layer("Art", USUAL, &art.concat())]);
    let names = ["filled", "line", "spot", "dotted"];
    let check = |shown: &Shown| {
        let (again, lost) = shown.again(&file);
        assert_eq!(lost, []);
        for (is, wanted) in again.told().iter().zip(shown.told()) {
            assert_eq!(*is, wanted);
        }
        let saved = save_drawing(&shown.0, &shown.1, &NoSources, Some(file.as_bytes())).unwrap();
        String::from_utf8(saved.data).unwrap()
    };
    let mut shown = Shown::new(open_drawing(file.as_bytes()).unwrap());
    for name in names {
        let path = shown.named(name);
        let change = json!([{"do": "set", "contour": 0, "anchor": 0, "at": [-70.0, 30.0]}]);
        shown.run("art.set_path", json!({"path": path, "changes": change}));
    }
    let text = check(&shown);
    assert!(text.contains("\r0 0.2 0.8 0 (Red one) 0.25 x\r"));
    assert_eq!(text.matches("%AI5_BeginGradient").count(), 1);
    // Moved and turned on top of that, all goes along.
    let objects: Vec<PrimPath> = names.iter().map(|n| shown.named(n)).collect();
    let turned = json!({"objects": objects, "rotate": 30.0, "move": [7.0, 8.0]});
    shown.run("art.transform", turned);
    check(&shown);
    // Other colors are another gradient of the list: once, for two that have it.
    let red = json!({"type": "color", "value": [1.0, 0.0, 0.0, 1.0]});
    let list = |v: &[f64]| json!({"type": "float_list", "value": v});
    let set = json!({
        "fill:kind": {"type": "enum", "value": "gradient"},
        "fill:colors": list(&[0.0, 0.0, 1.0, 0.0, 0.4, 0.5, 0.5, 0.5, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.25]),
        "fill:color_stops": {"type": "int", "value": 3},
        "fill:gradient_type": {"type": "enum", "value": "radial"},
        "fill:start_point": {"type": "vec2", "value": [5.0, 6.0]},
        "fill:end_point": {"type": "vec2", "value": [25.0, 6.0]},
    });
    let two = json!([shown.named("spot"), shown.named("filled")]);
    shown.run("art.set_look", json!({"objects": two, "set": set}));
    let paint = json!({"objects": [shown.named("dotted")], "set": {
        "fill:kind": {"type": "enum", "value": "color"},
        "fill:color": red,
    }});
    shown.run("art.set_look", paint);
    let saved = save_drawing(&shown.0, &shown.1, &NoSources, Some(file.as_bytes())).unwrap();
    assert_eq!(saved.lost, []);
    let text = String::from_utf8(saved.data.clone()).unwrap();
    assert_eq!(text.matches("%AI5_BeginGradient").count(), 2, "{text}");
    for_illustrator(&shown, "gradients.ai");
    let again = Shown::new(open_drawing(&saved.data).unwrap());
    for name in names {
        let of = |shown: &Shown, what: &str| shown.of(name, &format!("fill:{what}"));
        assert_eq!(of(&again, "kind"), of(&shown, "kind"), "{name}");
        assert_eq!(of(&again, "gradient_type"), of(&shown, "gradient_type"));
    }
    let colors = |shown: &Shown| {
        let of = |what: &str| shown.of("spot", &format!("fill:{what}"));
        let Some(Value::FloatList(list)) = of("colors") else {
            panic!("it has a gradient")
        };
        let count = |what: &str| of(what).and_then(|v| v.as_f64()).unwrap_or(0.0) as usize;
        let all = bae_model::gradient::GradientColors::parse(
            &list,
            count("color_stops"),
            count("opacity_stops"),
        );
        let at = [0.0, 0.2, 0.4, 0.7, 1.0];
        at.map(|t| (all.color_at(t), all.alpha_at(t)))
            .map(|([r, g, b], a)| [r, g, b, a].map(|v| (v * 1000.0).round()))
    };
    assert_eq!(colors(&again), colors(&shown));
}

/// A whole file: everybody else sees it, and Illustrator's data are in it.
#[test]
fn a_saved_file_is_a_pdf_with_illustrators_data() {
    let file = mixed();
    let mut shown = Shown::new(open_drawing(file.as_bytes()).unwrap());
    let objects: Vec<_> = ["first", "ring"].map(|n| shown.named(n)).into();
    let moved = json!({"objects": objects, "move": [3.0, 4.0]});
    shown.run("art.transform", moved);
    let saved = save_drawing_file(&shown.0, &shown.1, &NoSources, Some(file.as_bytes())).unwrap();
    assert_eq!(saved.lost, []);
    let again = Shown::new(open_drawing(&saved.data).unwrap());
    assert_eq!(again.told(), shown.told());
    let pages = read_bytes("saved.ai", &saved.data).unwrap();
    let boards = query::artboards(&shown.0, &shown.1);
    assert_eq!(pages.artboards.len(), boards.len());
    let layers: Vec<&str> = (pages.artboards[0].layers.iter())
        .map(|l| l.name.as_str())
        .collect();
    // (What is beside the page is only in the data.)
    assert_eq!(layers, ["Art"]);
    // And it can be saved once more.
    let twice = save_drawing_file(&again.0, &again.1, &NoSources, Some(&saved.data)).unwrap();
    assert_eq!(twice.lost, []);
}

/// A gradient, a symbol, what an effect made: moved, they are as they were, somewhere else.
#[test]
fn what_is_only_moved_keeps_all_of_its_look() {
    let gradient = "\
4 As
0 O
280 -190 m
280 -150 L
360 -150 L
360 -190 L
280 -190 L
Bb
1 (Mine) 0 0 0 1 1 0 0 1 0 0 1 Bg
80 0 0 -44 280 -148 Xm
8274 0 0 -44 -7994 -148 Bc
80 0 0 -44 280 -148 Bm
8274 0 0 -44 360 -148 Bc
f
0 BB
";
    let symbol = "\
/SymbolInstance :
(Dot)  /SymbolRef ,
0.939692617463647 0.342020152453507 0.342020152453507 -0.939692617463647 250 -240 /RTransformMatrix
;

";
    let art = [
        format!("{gradient}{}", named("gradient")),
        format!("{symbol}{}9 () XW\n", named("instance")),
        format!(
            "0 Ae\nu\n{gradient}{}U\n{}9 () XW\n",
            named("inner"),
            named("group")
        ),
        mixed_part("glowing"),
    ];
    // (Gradients are told where they are on the canvas: from the ruler's origin.)
    let file = file(&[layer("Art", USUAL, &art.concat())]);
    let begins = "%AI9_BeginDocumentData";
    let file = file.replacen(begins, &format!("7991 8341 /RulerOrigin ,\n{begins}"), 1);
    let open = || Shown::new(open_drawing(file.as_bytes()).unwrap());
    // Where its gradient begins and ends, in the drawing.
    let ends = |shown: &Shown, name: &str| {
        let path = shown.named(name);
        let vec = |attr: &str, or: [f64; 2]| match shown.value(&path, attr) {
            Some(Value::Vec2(v)) => v,
            _ => or,
        };
        let turned = shown.value(&path, "fill:gradient_rotation");
        let turned = turned.and_then(|v| v.as_f64()).unwrap_or(0.0);
        let [w, h] = vec("fill:gradient_scale", [100.0; 2]).map(|v| v / 100.0);
        let to = place::in_drawing(&shown.0, &path)
            * Affine::rotate(turned.to_radians())
            * Affine::scale_non_uniform(w, h);
        ["fill:start_point", "fill:end_point"].map(|attr| {
            let [x, y] = vec(attr, [0.0; 2]);
            let p = to * Point::new(x, y);
            [p.x, p.y].map(|v| (v * 100.0).round() as i64)
        })
    };
    let place_of = |shown: &Shown, name: &str| {
        let all = place::in_drawing(&shown.0, &shown.named(name)).as_coeffs();
        all.map(|v| (v * 1000.0).round() as i64)
    };
    assert_ne!(ends(&open(), "gradient")[0], ends(&open(), "gradient")[1]);
    for (names, how, lost) in [
        (
            &["gradient", "instance", "group"][..],
            json!({"move": [30.0, -4.0], "rotate": 30.0}),
            &[][..],
        ),
        (
            &["gradient", "instance", "group"],
            json!({"scale": [50.0, 200.0]}),
            &[],
        ),
        (&["glowing", "group"], json!({"move": [7.0, 8.0]}), &[]),
        // (An effect is as large as before, whatever it is on.)
        (
            &["glowing"],
            json!({"scale": [50.0, 50.0]}),
            &[LostKind::Placed],
        ),
    ] {
        let mut shown = open();
        let mut params = how.clone();
        params["objects"] = names.iter().map(|n| json!(shown.named(n))).collect();
        shown.run("art.transform", params);
        let (again, was_lost) = shown.again(&file);
        assert_eq!(was_lost, lost, "{how}");
        if !lost.is_empty() {
            continue;
        }
        for name in ["gradient", "inner"] {
            assert_eq!(again.of(name, "fill:kind"), enumerated("gradient"));
            assert_eq!(ends(&again, name), ends(&shown, name), "{name} {how}");
            assert_eq!(again.seen(name), shown.seen(name), "{name} {how}");
        }
        let instance = place_of(&shown, "instance");
        assert_eq!(place_of(&again, "instance"), instance, "{how}");
        assert_eq!(again.seen("glowing"), shown.seen("glowing"), "{how}");
    }
}

/// A drawing that is from no file: what was drawn is in the file that is written.
#[test]
fn a_new_drawing_is_a_file_of_its_own() {
    for cmyk in [false, true] {
        let mut stage = Stage::new();
        let me = AuthorId::new("user:me").unwrap();
        let mut commands = CommandRegistry::with_builtins();
        bae_draw::register_commands(&mut commands).unwrap();
        let run = |stage: &mut Stage, id: &str, params: Json| {
            let done = commands.execute(stage, &me, id, params);
            done.unwrap_or_else(|e| panic!("{id}: {e}")).output
        };
        let boards = json!([
            {"name": "One", "origin": [0, 0], "size": [300, 200]},
            {"name": "Two", "origin": [340, 20], "size": [100, 50]},
        ]);
        let mode = if cmyk { "cmyk" } else { "rgb" };
        let new = json!({"name": "New", "artboards": boards, "color_mode": mode, "units": "mm",
            "bleed": [1, 2, 3, 4], "resolution": 72});
        let made = run(&mut stage, "drawing.create", new);
        let color = json!({"type": "color", "value": [1.0, 0.0, 0.0, 1.0]});
        let red = json!({"fill:kind": {"type": "enum", "value": "color"}, "fill:color": color});
        let objects = json!([
            {"kind": "shape", "shape": "ellipse", "at": [50, 60], "size": [40, 20], "name": "Dot", "set": red},
            {"kind": "group", "name": "Both", "objects": [
                {"kind": "shape", "shape": "rectangle", "at": [350, 40], "size": [10, 10], "name": "Low", "set": red},
            ]},
        ]);
        run(
            &mut stage,
            "art.create",
            json!({"within": made["layer"], "objects": objects}),
        );
        let drawing = PrimPath::new(made["path"].as_str().unwrap()).unwrap();
        let saved = save_drawing_file(&stage, &drawing, &NoSources, None).unwrap();
        assert_eq!(saved.lost, []);
        // (For the real Illustrator, as in `write.rs`.)
        if let Some(folder) = std::env::var_os("BAE_AI_WRITE_OUT") {
            let file = std::path::Path::new(&folder).join(format!("new-{mode}.ai"));
            std::fs::write(file, &saved.data).unwrap();
        }
        let opened = open_drawing(&saved.data).unwrap();
        assert_eq!(opened.cmyk, cmyk);
        assert_eq!(opened.units.as_deref(), Some("mm"));
        assert_eq!(opened.bleed, Some([1.0, 2.0, 3.0, 4.0]));
        assert_eq!(opened.resolution, Some(72.0));
        let boards = opened.artboards.iter();
        let boards: Vec<_> = boards
            .map(|b| (b.name.clone().unwrap(), b.origin.unwrap(), b.size.unwrap()))
            .collect();
        assert_eq!(
            boards,
            [
                ("One".into(), [0.0, 0.0], [300.0, 200.0]),
                ("Two".into(), [340.0, 20.0], [100.0, 50.0]),
            ]
        );
        let again = Shown::new(opened);
        let layers = query::layers(&again.0, &again.1);
        assert_eq!(layers.len(), 1);
        assert_eq!(again.names(&layers[0]), "Dot Both(Low)");
        assert_eq!(again.seen("Dot"), [3000, 5000, 7000, 7000]);
        assert_eq!(again.seen("Low"), [34500, 3500, 35500, 4500]);
        assert_eq!(again.of("Dot", "fill:kind"), enumerated("color"));
    }
}

/// Texts that say something else, look another way or are new, in a file with texts and in one
/// without.
#[test]
fn texts_are_saved_as_they_are() {
    use bae_interop_ai::{AiDocument, AiItem, AiLayer, AiText, Artboard, write_native};
    let mut text = TextDocument::new("Hello world", "Helvetica", 24.0);
    text.style.fill_color = [1.0, 0.0, 0.0, 1.0];
    text.edit_styles(6..11, |s| {
        s.font = "Helvetica-Bold".into();
        s.tracking = 50.0;
    });
    let mut old = AiText::new("Hello world", "Helvetica", 24.0);
    old.position = [40.0, 50.0];
    old.name = Some("Title".into());
    old.document = Some(Box::new(text.clone()));
    let mut other = AiText::new("Stays", "Times-Roman", 12.0);
    other.position = [40.0, 90.0];
    other.name = Some("Other".into());
    let mut layer = AiLayer::new("Art");
    layer.items = vec![AiItem::Text(old), AiItem::Text(other)];
    let board = Artboard {
        name: "Page".into(),
        origin: [0.0; 2],
        size: [300.0, 200.0],
        layers: vec![layer],
    };
    let file = write_native(&AiDocument {
        artboards: vec![board],
        ..AiDocument::default()
    });
    let mut shown = Shown::new(open_drawing(&file).unwrap());
    let doc = |shown: &Shown, name: &str| match shown.of(name, "text:source") {
        Some(Value::TextDocument(doc)) => *doc,
        other => panic!("{name}: {other:?}"),
    };
    let path = |shown: &Shown, name: &str| shown.named(name).to_string();
    let before = doc(&shown, "Title");
    assert_eq!(before.text, "Hello world");
    let stays = doc(&shown, "Other");
    // Letters are typed in the middle, some are made blue, and all of it is moved.
    let mut now = before.clone();
    now.replace_range(5..5, ", (dear)");
    now.edit_styles(0..5, |s| s.fill_color = [0.0, 0.0, 1.0, 1.0]);
    let layer = query::layers(&shown.0, &shown.1)[0].to_string();
    let source = json!({"type": "text_document", "value": now});
    let set = |shown: &mut Shown, name: &str, value: Json| {
        let me = AuthorId::new("user:me").unwrap();
        let at = shown.named(name);
        let value: Value = serde_json::from_value(value).unwrap();
        let set = |tx: &mut bae_model::Transaction<'_>| {
            bae_model::making::set(tx, &at, "text:source", value.clone())
        };
        shown.0.transact(&me, "Edit", set).unwrap();
    };
    set(&mut shown, "Title", source);
    let title = path(&shown, "Title");
    shown.run(
        "art.transform",
        json!({"objects": [title], "move": [10.0, 5.0]}),
    );
    let mut new = TextDocument::new("新的\rsecond", "STHeiti", 18.0);
    new.style.fill_color = [0.0, 1.0, 0.0, 1.0];
    let make = |text: &TextDocument, name: &str, at: [f64; 2]| {
        json!({"within": layer, "objects": [
            {"kind": "text", "at": at, "source": text, "name": name}
        ]})
    };
    shown.run("art.create", make(&new, "New", [70.0, 150.0]));
    let mut boxed = TextDocument::new("In a box", "Helvetica", 10.0);
    (boxed.box_size, boxed.box_position) = (Some([80.0, 40.0]), Some([0.0, 0.0]));
    shown.run("art.create", make(&boxed, "Boxed", [200.0, 20.0]));
    let check = |again: &Shown| {
        let is = doc(again, "Title");
        assert_eq!(is.text, "Hello, (dear) world");
        assert_eq!(is.style_at(0).fill_color, [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(is.style_at(8), before.style_at(4));
        assert_eq!(is.style_at(15), before.style_at(8));
        assert_eq!(doc(again, "Other"), stays);
        let is = doc(again, "New");
        assert_eq!(
            (is.text.as_str(), &*is.style.font),
            ("新的\rsecond", "STHeiti")
        );
        assert_eq!(is.style.fill_color, new.style.fill_color);
        assert_eq!(doc(again, "Boxed").box_size, Some([80.0, 40.0]));
        let at = |name: &str| place::in_drawing(&again.0, &again.named(name)).translation();
        let near = |a: bae_vector::kurbo::Vec2, b: [f64; 2]| {
            assert!(
                (a.x - b[0]).abs() < 1e-3 && (a.y - b[1]).abs() < 1e-3,
                "{a:?} {b:?}"
            );
        };
        near(at("Title"), [50.0, 55.0]);
        near(at("New"), [70.0, 150.0]);
        // (Where its box is about its origin is another there.)
        let [x, y] = doc(again, "Boxed").box_position.unwrap();
        near(
            at("Boxed") + bae_vector::kurbo::Vec2::new(x, y),
            [200.0, 20.0],
        );
    };
    check(&shown);
    let write = |name: &str, data: &[u8]| {
        if let Some(folder) = std::env::var_os("BAE_AI_WRITE_OUT") {
            std::fs::write(std::path::Path::new(&folder).join(name), data).unwrap();
        }
    };
    for (name, original) in [("texts.ai", Some(&file[..])), ("texts-new.ai", None)] {
        let saved = save_drawing_file(&shown.0, &shown.1, &NoSources, original).unwrap();
        assert_eq!(saved.lost, [], "{name}");
        write(name, &saved.data);
        check(&Shown::new(open_drawing(&saved.data).unwrap()));
    }
}

/// The box a text is in and the path one runs along: new ones, and others later.
#[test]
fn boxes_and_paths_of_texts_are_saved() {
    let mut stage = Stage::new();
    let me = AuthorId::new("user:me").unwrap();
    let mut commands = CommandRegistry::with_builtins();
    bae_draw::register_commands(&mut commands).unwrap();
    let new = json!({"name": "New", "artboards": [{"name": "One", "origin": [0, 0], "size": [400, 300]}]});
    let made = commands.execute(&mut stage, &me, "drawing.create", new);
    let made = made.unwrap().output;
    let mut boxed = TextDocument::new("In a box with a few words", "Helvetica", 14.0);
    (boxed.box_size, boxed.box_position) = (Some([90.0, 40.0]), Some([0.0, 0.0]));
    boxed.style.fill_color = [0.0, 0.0, 0.0, 1.0];
    let mut along = TextDocument::new("Along a curve", "Helvetica", 14.0);
    along.style.fill_color = [0.0, 0.0, 0.0, 1.0];
    let arc = json!([{"closed": false, "anchors": [
        [0.0, 0.0, 0.0, 0.0, 30.0, -40.0], [120.0, 0.0, -30.0, -40.0, 0.0, 0.0]]}]);
    let ring = json!([{"closed": true, "anchors": [
        [0.0, -40.0, -22.0, 0.0, 22.0, 0.0], [40.0, 0.0, 0.0, -22.0, 0.0, 22.0],
        [0.0, 40.0, 22.0, 0.0, -22.0, 0.0], [-40.0, 0.0, 0.0, 22.0, 0.0, -22.0]]}]);
    let oval = json!([{"closed": true, "anchors": [
        [0.0, -30.0, -33.0, 0.0, 33.0, 0.0], [60.0, 0.0, 0.0, -16.5, 0.0, 16.5],
        [0.0, 30.0, 33.0, 0.0, -33.0, 0.0], [-60.0, 0.0, 0.0, 16.5, 0.0, -16.5]]}]);
    let mut round = boxed.clone();
    (round.box_size, round.box_position) = (Some([120.0, 60.0]), Some([-60.0, -30.0]));
    let drawing = PrimPath::new(made["path"].as_str().unwrap()).unwrap();
    let mut shown = Shown(stage, drawing);
    let objects = json!([
        {"kind": "text", "at": [20, 30], "source": boxed, "name": "Boxed"},
        {"kind": "text", "at": [150, 60], "source": along, "along": arc, "name": "Arc"},
        {"kind": "text", "at": [80, 160], "source": along, "along": ring, "name": "Ring"},
        {"kind": "text", "at": [280, 160], "source": round, "along": oval, "name": "Oval"},
    ]);
    shown.run(
        "art.create",
        json!({"within": made["layer"], "objects": objects}),
    );
    // What each is in, in the drawing.
    let around = |shown: &Shown, name: &str| -> Vec<[i64; 2]> {
        let path = shown.named(name);
        let to = place::in_drawing(&shown.0, &path);
        let at = |to: Affine, x: f64, y: f64| {
            let p = to * Point::new(x, y);
            [p.x, p.y].map(|v| (v * 100.0).round() as i64)
        };
        let Some(line) = shown.0.children(&path).into_iter().next() else {
            let Some(Value::TextDocument(doc)) = shown.of(name, "text:source") else {
                panic!("{name}")
            };
            let ([x, y], [w, h]) = (doc.box_position.unwrap(), doc.box_size.unwrap());
            return vec![at(to, x, y), at(to, x + w, y + h)];
        };
        let outline = shape::outline(&shown.0.prim(&line).unwrap()).unwrap();
        let to = place::in_drawing(&shown.0, &line);
        let anchors = outline.anchors().flat_map(|a| {
            [[0.0; 2], a.out, a.into].map(|by| at(to, a.at[0] + by[0], a.at[1] + by[1]))
        });
        anchors.collect()
    };
    let names = ["Boxed", "Arc", "Ring", "Oval"];
    let check = |shown: &Shown, original: Option<&[u8]>, name: &str| {
        let saved = save_drawing_file(&shown.0, &shown.1, &NoSources, original).unwrap();
        assert_eq!(saved.lost, [], "{name}");
        if let Some(folder) = std::env::var_os("BAE_AI_WRITE_OUT") {
            std::fs::write(std::path::Path::new(&folder).join(name), &saved.data).unwrap();
        }
        let again = Shown::new(open_drawing(&saved.data).unwrap());
        for name in names {
            let near = |a: &[i64; 2], b: &[i64; 2]| (0..2).all(|k| (a[k] - b[k]).abs() < 2);
            let (is, wanted) = (around(&again, name), around(shown, name));
            let same = is.len() == wanted.len() && is.iter().zip(&wanted).all(|(a, b)| near(a, b));
            assert!(same, "{name}: {is:?} {wanted:?}");
            assert_eq!(again.of(name, "text:kind"), shown.of(name, "text:kind"));
        }
        (saved.data, again)
    };
    let (first, mut shown) = check(&shown, None, "around-1.ai");
    // Another size, turned and moved; a curve with one more anchor.
    let boxed = shown.named("Boxed");
    let Some(Value::TextDocument(mut doc)) = shown.of("Boxed", "text:source") else {
        panic!("it is a text")
    };
    (doc.box_size, doc.box_position) = (Some([150.0, 60.0]), Some([10.0, 5.0]));
    let set = |tx: &mut bae_model::Transaction<'_>| {
        bae_model::making::set(tx, &boxed, "text:source", Value::TextDocument(doc))
    };
    shown.0.transact(&me, "Edit", set).unwrap();
    let two = json!([boxed, shown.named("Ring")]);
    shown.run(
        "art.transform",
        json!({"objects": two, "rotate": 20.0, "move": [5.0, 12.0]}),
    );
    for (name, at) in [
        ("Arc", [130.0, 20.0]),
        ("Ring", [70.0, 0.0]),
        ("Oval", [60.0, 9.0]),
    ] {
        let line = shown.0.children(&shown.named(name)).remove(0);
        let change = json!([{"do": "set", "contour": 0, "anchor": 1, "at": at}]);
        shown.run("art.set_path", json!({"path": line, "changes": change}));
    }
    let line = shown.0.children(&shown.named("Arc")).remove(0);
    let more = json!([{"do": "insert", "contour": 0, "anchor": 2, "at": [180.0, -10.0]}]);
    shown.run("art.set_path", json!({"path": line, "changes": more}));
    // (What the file says of artboards is before its texts, and longer then.)
    let board = &query::artboards(&shown.0, &shown.1)[0];
    let named =
        json!({"artboard": board, "name": "One with a much longer name", "size": [1234.5, 345.6]});
    shown.run("artboard.update", named);
    check(&shown, Some(&first), "around-2.ai");
}

/// A picture that was placed: with its pixels in the file, wherever it is.
#[test]
fn pictures_are_saved() {
    struct Pictures;
    impl bae_draw::scene::Sources for Pictures {
        fn text(
            &self,
            _: &PrimPath,
            _: &TextDocument,
            _: Option<&bae_draw::scene::Along>,
        ) -> Option<Vec<bae_vector::DrawItem>> {
            None
        }

        fn picture(&self, _: &Stage, _: &PrimPath) -> Option<std::sync::Arc<bae_vector::Picture>> {
            // Four quarters, the last half clear.
            let quarter = |i: usize| match (i % 6 < 3, i / 6 < 2) {
                (true, true) => [255, 0, 0, 255],
                (false, true) => [0, 255, 0, 255],
                (true, false) => [0, 0, 255, 255],
                (false, false) => [255, 255, 0, 128],
            };
            let pixels = (0..24).flat_map(quarter).collect();
            bae_vector::Picture::new([6, 4], pixels, false).map(std::sync::Arc::new)
        }

        fn ink(&self, _: &PrimPath, _: [f64; 4]) -> Option<[f64; 3]> {
            None
        }
    }
    for cmyk in [false, true] {
        let mut stage = Stage::new();
        let me = AuthorId::new("user:me").unwrap();
        let mut commands = CommandRegistry::with_builtins();
        bae_draw::register_commands(&mut commands).unwrap();
        let mode = if cmyk { "cmyk" } else { "rgb" };
        let new = json!({"name": "New", "color_mode": mode,
            "artboards": [{"name": "One", "origin": [0, 0], "size": [200, 100]}]});
        let made = commands.execute(&mut stage, &me, "drawing.create", new);
        let made = made.unwrap().output;
        let asset = PrimPath::new("/assets/photo").unwrap();
        let place = |tx: &mut bae_model::Transaction<'_>| {
            bae_model::making::ensure_folder(tx, &asset.parent().unwrap())?;
            bae_model::making::create(tx, &asset, PrimType::ASSET, None)
        };
        stage.transact(&me, "Import", place).unwrap();
        let drawing = PrimPath::new(made["path"].as_str().unwrap()).unwrap();
        let mut shown = Shown(stage, drawing);
        let objects = json!([{"kind": "image", "source": asset, "at": [30, 20], "name": "Photo"}]);
        shown.run(
            "art.create",
            json!({"within": made["layer"], "objects": objects}),
        );
        let photo = json!([shown.named("Photo")]);
        shown.run(
            "art.transform",
            json!({"objects": photo, "about": [30, 20], "scale": [1000.0, 1000.0], "rotate": 30.0}),
        );
        let set = json!({"transform:opacity": {"type": "float", "value": 60.0}});
        shown.run("art.set_look", json!({"objects": photo, "set": set}));
        let saved = save_drawing_file(&shown.0, &shown.1, &Pictures, None).unwrap();
        assert_eq!(saved.lost, []);
        if let Some(folder) = std::env::var_os("BAE_AI_WRITE_OUT") {
            let file = format!("picture-{mode}.ai");
            std::fs::write(std::path::Path::new(&folder).join(file), &saved.data).unwrap();
        }
        let opened = open_drawing(&saved.data).unwrap();
        let [picture] = opened.pictures.as_slice() else {
            panic!("{:?}", opened.pictures)
        };
        assert_eq!(picture.size, [6, 4]);
        let pixels = picture.pixels.as_ref().unwrap();
        assert_eq!(
            (&pixels[..4], &pixels[92..]),
            (&[255, 0, 0, 255][..], &[255, 255, 0, 128][..])
        );
        // From there on it is a picture of the file, under whatever name.
        let mut again = Shown::new_with(opened);
        let at = |shown: &Shown| place::in_drawing(&shown.0, &shown.named("Photo")).as_coeffs();
        let near = at(&again)
            .iter()
            .zip(at(&shown))
            .all(|(a, b)| (a - b).abs() < 1e-4);
        assert!(near, "{:?} {:?}", at(&again), at(&shown));
        assert_eq!(
            again.of("Photo", "transform:opacity"),
            Some(Value::Float(60.0))
        );
        let renamed = json!({"objects": [again.named("Photo")], "name": "Other", "locked": true});
        again.run("art.update", renamed);
        let second = save_drawing_file(&again.0, &again.1, &NoSources, Some(&saved.data)).unwrap();
        assert_eq!(second.lost, []);
        let last = Shown::new_with(open_drawing(&second.data).unwrap());
        assert_eq!(last.of("Other", "locked"), Some(Value::Bool(true)));
    }
}

/// With `BAE_AI_WRITE_OUT` a file for the real Illustrator, in that folder: a new one, as the data
/// here are too short for it.
fn for_illustrator(shown: &Shown, name: &str) {
    if let Some(folder) = std::env::var_os("BAE_AI_WRITE_OUT") {
        let new = save_drawing_file(&shown.0, &shown.1, &NoSources, None).unwrap();
        std::fs::write(std::path::Path::new(&folder).join(name), &new.data).unwrap();
    }
}

/// Several fills and strokes, a stroke on one side, one that is seen through or not at all: the look
/// of the Appearance panel in the file, and the same again when that is opened.
#[test]
fn several_fills_and_strokes_are_a_look() {
    let square = |x: f64, name: &str| rectangle([x, 0.0, 40.0, 30.0], "f", name);
    let gradient = "0 Ae\n".to_owned()
        + "4 As\n280 -190 m\n280 -150 L\n360 -150 L\n360 -190 L\n280 -190 L\nBb\n1 (Mine) 0 0 0 1 1 0 0 1 0 0 1 Bg\n80 0 0 -40 280 -150 Xm\n80 0 0 -40 280 -150 Bm\nf\n0 BB\n"
        + &named("ramp");
    let names = [
        "two", "inside", "outside", "through", "below", "unseen", "ring",
    ];
    let mut art: Vec<String> = names
        .iter()
        .enumerate()
        .map(|(i, name)| square(i as f64 * 60.0, name))
        .collect();
    art.push(gradient);
    let file = file(&[layer("Art", USUAL, &art.concat())]);
    let mut shown = Shown::new(open_drawing(file.as_bytes()).unwrap());
    let color = |r: f64, g: f64, b: f64| json!({"type": "color", "value": [r, g, b, 1.0]});
    let word = |v: &str| json!({"type": "enum", "value": v});
    let float = |v: f64| json!({"type": "float", "value": v});
    let stroke = |item: &str, c: Json, wide: f64| {
        let mut set = serde_json::Map::new();
        set.insert(format!("{item}:kind"), word("color"));
        set.insert(format!("{item}:color"), c);
        set.insert(format!("{item}:width"), float(wide));
        set
    };
    let look = |v: &str| json!({"type": "string", "value": v});
    let mut set = |name: &str, all: Vec<(&str, Json)>, more: serde_json::Map<String, Json>| {
        let mut set = more;
        set.extend(
            all.into_iter()
                .map(|(attr, value)| (attr.to_owned(), value)),
        );
        let object = shown.named(name);
        let set = |tx: &mut bae_model::Transaction<'_>| {
            set.iter().try_for_each(|(attr, value)| {
                let value: Value = serde_json::from_value(value.clone()).unwrap();
                bae_model::making::set(tx, &object, attr, value)
            })
        };
        let me = AuthorId::new("user:me").unwrap();
        shown.0.transact(&me, "Paint", set).unwrap();
    };
    let red = color(1.0, 0.0, 0.0);
    let blue = color(0.0, 0.0, 1.0);
    let mut both = stroke("stroke", red.clone(), 4.0);
    both.extend(stroke("stroke_2", blue.clone(), 12.0));
    set("two", vec![("look", look("stroke stroke_2 fill"))], both);
    let one = || stroke("stroke", blue.clone(), 6.0);
    set("inside", vec![("stroke:align", word("inside"))], one());
    let dashes = json!({"type": "float_list", "value": [12.0, 8.0]});
    set(
        "outside",
        vec![("stroke:align", word("outside")), ("stroke:dashes", dashes)],
        one(),
    );
    set(
        "through",
        vec![
            ("fill:opacity", float(50.0)),
            ("fill:blend_mode", word("multiply")),
            ("fill_2:kind", word("color")),
            ("fill_2:color", color(0.0, 1.0, 1.0)),
            ("look", look("fill fill_2")),
            ("transform:opacity", float(80.0)),
        ],
        serde_json::Map::new(),
    );
    set("below", vec![("look", look("fill stroke"))], one());
    let hidden = json!({"type": "bool", "value": false});
    set("unseen", vec![("stroke:visible", hidden)], one());
    // (What it has alone is what the whole has.)
    set(
        "ring",
        vec![("fill:opacity", float(30.0))],
        serde_json::Map::new(),
    );
    set("ramp", vec![("stroke:align", word("inside"))], one());
    let check = |what: &str, shown: &Shown, file: &[u8], looks: usize| {
        let saved = save_drawing_file(&shown.0, &shown.1, &NoSources, Some(file)).unwrap();
        assert_eq!(saved.lost, [], "{what}");
        for_illustrator(shown, &format!("{what}.ai"));
        let plain = save_drawing(&shown.0, &shown.1, &NoSources, Some(file)).unwrap();
        let text = String::from_utf8_lossy(&plain.data).into_owned();
        // (What a look is painted with is there before it.)
        let at = |what: &str| text.find(what).unwrap();
        assert!(at("%AI5_BeginGradient") < at("/KnownStyle"), "{what}");
        assert_eq!(text.matches("/KnownStyle").count(), looks, "{what}: {text}");
        let again = Shown::new(open_drawing(&saved.data).unwrap());
        for (is, wanted) in again.told().iter().zip(shown.told()) {
            // (One that is seen through alone, or all of it: the same.)
            if !wanted.contains("\"ring\"") {
                assert_eq!(*is, wanted, "{what}");
            }
        }
        for name in names {
            let of = |s: &Shown| s.of(name, "look");
            assert_eq!(of(&again), of(shown), "{what} {name}");
        }
        assert_eq!(
            again.of("ring", "transform:opacity"),
            Some(Value::Float(30.0))
        );
        (plain.data, again)
    };
    let (first, mut again) = check("looks", &shown, file.as_bytes(), 7);
    // Nothing changed: the same file. Another place, another shape: the same looks.
    let same = save_drawing(&again.0, &again.1, &NoSources, Some(&first)).unwrap();
    assert!(same.data == first && same.lost.is_empty());
    let objects: Vec<PrimPath> = names.iter().map(|n| again.named(n)).collect();
    let turned = json!({"objects": objects, "rotate": 30.0, "scale": [120.0, 80.0]});
    again.run("art.transform", turned);
    for name in ["two", "outside", "ramp"] {
        let change = json!([{"do": "set", "contour": 0, "anchor": 0, "at": [-40.0, 20.0]}]);
        again.run(
            "art.set_path",
            json!({"path": again.named(name), "changes": change}),
        );
    }
    check("looks-turned", &again, &first, 7);
    // Another color is another look.
    let paint = json!({"fill:color": color(0.0, 1.0, 0.0)});
    again.run(
        "art.set_look",
        json!({"objects": [again.named("inside")], "set": paint}),
    );
    check("looks-other", &again, &first, 8);
}

/// Opacity masks, of a group and of a single object: that has a group around it in the file.
#[test]
fn masks_are_saved() {
    let file = file(&[layer(
        "Art",
        USUAL,
        &rectangle([0.0, 0.0, 40.0, 30.0], "f", "low"),
    )]);
    let mut shown = Shown::new(open_drawing(file.as_bytes()).unwrap());
    let white = json!({"fill:kind": {"type": "enum", "value": "color"},
        "fill:color": {"type": "color", "value": [1.0, 1.0, 1.0, 1.0]}});
    let square = |name: &str, at: [f64; 2]| json!({"kind": "shape", "shape": "rectangle", "at": at, "size": [20, 10], "name": name, "set": white});
    let mut single = square("single", [100.0, 50.0]);
    single["mask"] = json!({"objects": [square("light", [-5.0, 0.0])], "set": {"inverted": {"type": "bool", "value": true}}});
    let group = json!({"kind": "group", "name": "both", "objects": [square("a", [200.0, 50.0]), square("b", [230.0, 50.0])],
        "mask": {"objects": [square("half", [215.0, 50.0])], "set": {"clip": {"type": "bool", "value": false}}}});
    let layer = query::layers(&shown.0, &shown.1)[0].to_string();
    shown.run(
        "art.create",
        json!({"within": layer, "objects": [single, group]}),
    );
    let turned = json!({"objects": [shown.named("single"), shown.named("both")], "rotate": 15.0});
    shown.run("art.transform", turned);
    let saved = save_drawing_file(&shown.0, &shown.1, &NoSources, Some(file.as_bytes())).unwrap();
    assert_eq!(saved.lost, []);
    for_illustrator(&shown, "masks.ai");
    let again = Shown::new(open_drawing(&saved.data).unwrap());
    let around = again.named("single").parent().unwrap();
    let masks = [
        (query::mask(&again.0, &around), "light", true, true),
        (
            query::mask(&again.0, &again.named("both")),
            "half",
            false,
            false,
        ),
    ];
    for (mask, inside, inverted, clip) in masks {
        let mask = mask.unwrap();
        assert_eq!(again.names(&mask), inside);
        assert_eq!(
            again.value(&mask, "inverted").unwrap_or(Value::Bool(false)),
            Value::Bool(inverted)
        );
        assert_eq!(
            again.value(&mask, "clip").unwrap_or(Value::Bool(true)),
            Value::Bool(clip)
        );
        let at = |shown: &Shown, art: &PrimPath| {
            let within = place::in_drawing(&shown.0, &art.parent().unwrap());
            let is = place::bounds(&shown.0, art, within).unwrap();
            [is.x0, is.y0, is.x1, is.y1].map(|v| (v * 100.0).round())
        };
        let owner = if inside == "light" { "single" } else { "both" };
        let was = query::mask(&shown.0, &shown.named(owner)).unwrap();
        let of = |shown: &Shown, mask: &PrimPath| at(shown, &query::artwork(&shown.0, mask)[0]);
        assert_eq!(of(&again, &mask), of(&shown, &was), "{inside}");
    }
}

/// The Swatches panel of a file, and what is painted with its colors.
#[test]
fn swatches_are_read_and_saved() {
    use bae_draw::swatches::{self, Entry};

    let glo = "0.2 0.8 0.9 0 0.8 0.2 0.1 (Glo \\(bal\\)) 0 1 Xk";
    let spot = |tint: f64, op: &str| format!("0.8 0.4 0 0 0.1 0.5 0.8 (Spotty) {tint} 1 {op}");
    let ramp = "Bb\n2 (Mine) 0 0 0 1 1 0 0 1 0 0 1 Bg\n0 BB\n(Mine)\nPc\n";
    let own = format!(
        "0 0 0 0 0.9 0.9 0.9 0 ([All]) 0 1 Xz\n([All])\nPc\n0 0 0 0 1 1 1 Xa\n(White)\nPc\n\
         {ramp}{glo}\n(Glo \\(bal\\))\nPc\n{}\n(Spotty)\nPc\n{}\n(Spotty)\nPc\n",
        spot(0.0, "Xx"),
        spot(0.6, "Xx"),
    );
    // (For its own version and for others: the same.)
    let palette = format!(
        "%AI5_BeginPalette\n0 0 Pb\n%AI17_Begin_Content_if_version_gt:24 15\n{own}\
         %AI17_Alternate_Content\n{own}%AI17_End_Versioned_Content\n\
         1 (Greys) 1 Pg\n0 0 0 0 0.5 0.5 0.5 Xa\n(R=128 G=128 B=128)\nPc\nPB\n%AI5_EndPalette\n"
    );
    let art = [
        format!(
            "{glo}\n{}\n5 w\n{}",
            spot(0.5, "XX"),
            rectangle([0.0, 0.0, 40.0, 30.0], "b", "both")
        ),
        format!(
            "{}\n{}",
            spot(0.7, "Xx"),
            rectangle([60.0, 0.0, 40.0, 30.0], "f", "tint")
        ),
    ];
    let file = file(&[layer("Art", USUAL, &art.concat())]);
    let palette = format!("{palette}%%EndSetup\n").replace('\n', "\r");
    let file = file.replace("%%EndSetup\r", &palette);
    let mut shown = Shown::new(open_drawing(file.as_bytes()).unwrap());

    let named = |s: &Shown, path: &PrimPath| {
        let view = s.0.prim(path).unwrap();
        view.value("name")
            .and_then(Value::as_str)
            .unwrap()
            .to_owned()
    };
    let list = |s: &Shown| {
        let one = |path: &PrimPath| {
            let view = s.0.prim(path).unwrap();
            let kind = view
                .value("swatch_kind")
                .and_then(Value::as_str)
                .unwrap_or("process");
            let mut text = format!("{} {kind}", named(s, path));
            if let Some((Some(Value::Color([r, g, b, _])), _, tint)) = swatches::shown(&s.0, path)
                && kind != "gradient"
            {
                text += &format!(" {r:.2} {g:.2} {b:.2} {tint}%");
            }
            if let Some(Value::FloatList(colors)) = view.value("colors") {
                text += &format!(" {}", colors.len());
            }
            text
        };
        let all = swatches::entries(&s.0, &s.1).into_iter();
        all.map(|entry| match entry {
            Entry::Swatch(path) => one(&path),
            Entry::Group(path, inside) => {
                let inside: Vec<_> = inside.iter().map(one).collect();
                format!("{}: {}", named(s, &path), inside.join(", "))
            }
        })
        .collect::<Vec<_>>()
    };
    assert_eq!(
        list(&shown),
        [
            "White process 1.00 1.00 1.00 100%",
            "Mine gradient 14",
            "Glo (bal) process 0.80 0.20 0.10 100%",
            "Spotty spot 0.10 0.50 0.80 100%",
            "Spotty process 0.10 0.50 0.80 40%",
            "Greys: R=128 G=128 B=128 process 0.50 0.50 0.50 100%",
        ]
    );
    let painted = |s: &Shown, name: &str, item: &str| {
        let of = |what: &str| s.of(name, &format!("{item}:{what}"));
        assert_eq!(of("kind"), Some(Value::Enum("swatch".into())));
        let Some(Value::PrimRef(swatch)) = of("swatch") else {
            panic!("{:?}", of("swatch"));
        };
        let tint = of("tint").and_then(|t| t.as_f64()).unwrap_or(100.0);
        let named = named(s, &swatch);
        format!("{named} {tint}")
    };
    assert_eq!(painted(&shown, "both", "fill"), "Glo (bal) 100");
    assert_eq!(painted(&shown, "both", "stroke"), "Spotty 50");
    assert_eq!(painted(&shown, "tint", "fill"), "Spotty 30");
    // As it was.
    let saved = save_drawing(&shown.0, &shown.1, &NoSources, Some(file.as_bytes())).unwrap();
    assert!(saved.data == file.as_bytes() && saved.lost.is_empty());

    // Another color, a new one, a new gradient in a new group, one gone.
    let all = swatches::all(&shown.0, &shown.1);
    let color = |c: [f64; 3]| json!({"type": "color", "value": [c[0], c[1], c[2], 1.0]});
    let green =
        json!({"swatch": all[2], "name": "Green one", "set": {"color": color([0.1, 0.7, 0.3])}});
    shown.run("swatch.update", green);
    let ramp = json!({"swatch_kind": {"type": "enum", "value": "gradient"},
        "gradient_type": {"type": "enum", "value": "radial"},
        "colors": {"type": "float_list", "value": [0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0]}});
    let new = json!({"drawing": shown.1, "group": "New ones", "swatches": [
        {"set": {"color": color([1.0, 0.5, 0.0])}},
        {"name": "Mine", "set": ramp},
    ]});
    shown.run("swatch.create", new);
    shown.run("swatch.delete", json!({"swatches": [all[0]]}));
    let saved = save_drawing(&shown.0, &shown.1, &NoSources, Some(file.as_bytes())).unwrap();
    assert_eq!(saved.lost, []);
    for_illustrator(&shown, "swatches.ai");
    let again = Shown::new(open_drawing(&saved.data).unwrap());
    let mut wanted = list(&shown);
    assert_eq!(wanted[1], "Green one process 0.10 0.70 0.30 100%");
    // (Illustrator has no gradient in a color group: it is before them. Of two gradients with one
    // name the second has another.)
    wanted[4] = wanted[4].replace("Mine gradient", "Mine 2 gradient");
    assert_eq!(wanted[4].matches("Mine 2").count(), 1, "{wanted:?}");
    assert_eq!(list(&again), wanted);
    assert_eq!(painted(&again, "both", "fill"), "Green one 100");
    assert_eq!(painted(&again, "both", "stroke"), "Spotty 50");
    let text = String::from_utf8(saved.data).unwrap();
    assert_eq!(text.matches("0.1 0.7 0.3 (Green one) 0 1 Xk").count(), 2);
    let new = save_drawing(&shown.0, &shown.1, &NoSources, None).unwrap();
    let new = String::from_utf8(new.data).unwrap();
    let at = |what: &str| new.find(what).unwrap();
    assert!(at("%AI5_BeginGradient") < at("%AI5_BeginPalette"));
    // What nothing changed of is there as it was.
    assert!(text.contains(&spot(0.7, "Xx")));
}

/// What comes after a gradient has its own color: Illustrator fills it with the gradient until a
/// color is said, whatever held before. And a gradient has its colors again in a CMYK file.
#[test]
fn a_color_after_a_gradient_is_said_again() {
    for mode in ["rgb", "cmyk"] {
        let mut stage = Stage::new();
        let me = AuthorId::new("user:me").unwrap();
        let mut commands = CommandRegistry::with_builtins();
        bae_draw::register_commands(&mut commands).unwrap();
        let run = |stage: &mut Stage, id: &str, params: Json| {
            let done = commands.execute(stage, &me, id, params);
            done.unwrap_or_else(|e| panic!("{id}: {e}")).output
        };
        let made = run(&mut stage, "drawing.create", json!({"color_mode": mode}));
        let kind = |kind: &str| json!({"type": "enum", "value": kind});
        let point = |at: [f64; 2]| json!({"type": "vec2", "value": at});
        let white = json!({"type": "color", "value": [1.0, 1.0, 1.0, 1.0]});
        let white = json!({"fill:kind": kind("color"), "fill:color": white});
        let colors = [0.0, 0.9, 0.6, 0.3, 1.0, 0.35, 0.2, 0.45, 0.0, 1.0, 1.0, 1.0];
        let ramp = json!({
            "fill:kind": kind("gradient"),
            "fill:colors": {"type": "float_list", "value": colors},
            "fill:color_stops": {"type": "int", "value": 2},
            "fill:opacity_stops": {"type": "int", "value": 2},
            "fill:start_point": point([-10.0, 0.0]),
            "fill:end_point": point([10.0, 0.0]),
        });
        let one = |name: &str, x: f64, set: &Json| {
            json!({"kind": "shape", "shape": "rectangle", "at": [x, 50], "size": [20, 20],
                "name": name, "set": set})
        };
        // (The last is the lowest: it is written first.)
        let objects = [
            one("After", 90.0, &white),
            one("Ramp", 60.0, &ramp),
            one("Before", 30.0, &white),
        ];
        run(
            &mut stage,
            "art.create",
            json!({"within": made["layer"], "objects": objects}),
        );
        let drawing = PrimPath::new(made["path"].as_str().unwrap()).unwrap();
        let saved = save_drawing_file(&stage, &drawing, &NoSources, None).unwrap();
        assert_eq!(saved.lost, []);
        if let Some(folder) = std::env::var_os("BAE_AI_WRITE_OUT") {
            let file = std::path::Path::new(&folder).join(format!("after-{mode}.ai"));
            std::fs::write(file, &saved.data).unwrap();
        }
        let again = Shown::new(open_drawing(&saved.data).unwrap());
        assert_eq!(again.of("Ramp", "fill:kind"), enumerated("gradient"));
        for name in ["Before", "After"] {
            assert_eq!(
                again.of(name, "fill:kind"),
                enumerated("color"),
                "{mode} {name}"
            );
            let Some(Value::Color(color)) = again.of(name, "fill:color") else {
                panic!("{mode} {name}")
            };
            assert!(color.iter().all(|v| *v > 0.99), "{mode} {name} {color:?}");
        }
        let Some(Value::FloatList(list)) = again.of("Ramp", "fill:colors") else {
            panic!("{mode}")
        };
        for (is, was) in list.iter().zip(colors).take(8) {
            assert!((is - was).abs() < 0.03, "{mode} {list:?}");
        }
    }
}

/// Effects are of the look in the file, what is drawn is what they make of the path; opened again
/// the path is what it was. What nobody here knows, or does by chance, stays as it is.
#[test]
fn effects_are_read_and_saved() {
    let names = [
        "round", "pucker", "zig", "twist", "offset", "turned", "two", "off", "bent",
    ];
    let square = |i: usize| rectangle([i as f64 * 160.0, 0.0, 100.0, 60.0], "f", names[i]);
    let art: String = (0..names.len()).map(square).collect();
    let file = file(&[layer("Art", USUAL, &art)]);
    let mut shown = Shown::new(open_drawing(file.as_bytes()).unwrap());
    let mut add = |name: &str, effect: &str, params: Json, off: bool| {
        let params = json!({"objects": [shown.named(name)], "effect": effect, "params": params,
            "off": off});
        shown.run("art.add_effect", params);
    };
    add(
        "round",
        "Adobe Round Corners",
        json!({"radius": 12.0}),
        false,
    );
    add(
        "pucker",
        "Adobe Punk and Bloat",
        json!({"d_factor": -30.0}),
        false,
    );
    let zig = json!({"amount": 5.0, "ridges": 3.0, "roundness": 1.0, "absoluteness": 1.0});
    add("zig", "Adobe Zigzag", zig, false);
    add("twist", "Adobe Twirl", json!({"angle": 40.0}), false);
    let offset = json!({"ofst": 8.0, "jntp": 0.0, "mlim": 4.0});
    add("offset", "Adobe Offset Path", offset, false);
    let turned = json!({"scaleH_Percent": 80.0, "scaleV_Percent": 80.0, "moveH_Pts": 10.0,
        "moveV_Pts": 20.0, "rotate_Degrees": 15.0, "numCopies": 2.0});
    add("turned", "Adobe Transform", turned, false);
    add("two", "Adobe Round Corners", json!({"radius": 20.0}), false);
    add(
        "two",
        "Adobe Punk and Bloat",
        json!({"d_factor": 20.0}),
        false,
    );
    add("off", "Adobe Round Corners", json!({"radius": 5.0}), true);
    let bent = json!({"DeformStyle": 8.0, "DeformValue": 0.4, "Rotate": 1.0});
    add("bent", "Adobe Deform", bent, false);
    let stroke = json!({"objects": [shown.named("turned"), shown.named("two")], "set": {
        "stroke:kind": {"type": "enum", "value": "color"},
        "stroke:color": {"type": "color", "value": [0.0, 0.0, 1.0, 1.0]},
        "stroke:width": {"type": "float", "value": 4.0},
    }});
    shown.run("art.set_look", stroke);
    for_illustrator(&shown, "effects.ai");

    let (again, lost) = shown.again(&file);
    assert!(lost.is_empty(), "{lost:?}");
    assert_eq!(again.told(), shown.told());
    // Saved once more without a change it is the same to the byte.
    let saved = save_drawing(&shown.0, &shown.1, &NoSources, Some(file.as_bytes())).unwrap();
    let opened = Shown::new(open_drawing(&saved.data).unwrap());
    let same = save_drawing(&opened.0, &opened.1, &NoSources, Some(&saved.data)).unwrap();
    assert!(same.data == saved.data);
    // Other numbers, and none any more.
    let mut opened = opened;
    let effect = |shown: &Shown, name: &str| {
        let all = bae_draw::effects::of(&shown.0, &shown.named(name));
        all.first().cloned().unwrap()
    };
    let set = json!({"effects": [effect(&opened, "round")], "params": {"radius": 3.0}});
    opened.run("art.set_effect", set);
    let gone = json!({"effects": [effect(&opened, "zig")]});
    opened.run("art.remove_effects", gone);
    let text = String::from_utf8_lossy(&saved.data).into_owned();
    let (again, lost) = opened.again(&text);
    assert!(lost.is_empty(), "{lost:?}");
    assert_eq!(again.told(), opened.told());
    // One that BAI does not have is kept with what it draws, and written as it was.
    let other = text.replace("(Adobe Twirl) 1 0 /Filter", "(Adobe Scribble) 1 0 /Filter");
    let shown = Shown::new(open_drawing(other.as_bytes()).unwrap());
    let kind = shown.of("twist", "live:kind");
    assert_eq!(kind, enumerated("unknown"));
    let saved = save_drawing(&shown.0, &shown.1, &NoSources, Some(other.as_bytes())).unwrap();
    assert!(saved.data == other.as_bytes());
}

/// What is done to a fill or a stroke alone is in its part of the look: before what paints it where
/// it changes the outline, after that where it does something else.
#[test]
fn effects_of_one_fill_or_stroke_are_read_and_saved() {
    let names = ["inner", "moved", "area", "hand", "all"];
    let square = |i: usize| rectangle([i as f64 * 160.0, 0.0, 100.0, 60.0], "f", names[i]);
    let art: String = (0..names.len()).map(square).collect();
    let file = file(&[layer("Art", USUAL, &art)]);
    let mut shown = Shown::new(open_drawing(file.as_bytes()).unwrap());
    let all: Vec<PrimPath> = names.iter().map(|name| shown.named(name)).collect();
    let stroke = json!({"objects": all, "set": {
        "stroke:kind": {"type": "enum", "value": "color"},
        "stroke:color": {"type": "color", "value": [0.0, 0.0, 1.0, 1.0]},
        "stroke:width": {"type": "float", "value": 4.0},
    }});
    shown.run("art.set_look", stroke);
    let mut add = |name: &str, on: Option<&str>, effect: &str, params: Json| {
        let params = json!({"objects": [shown.named(name)], "effect": effect, "params": params,
            "on": on});
        shown.run("art.add_effect", params);
    };
    let offset = |by: f64| json!({"ofst": by, "jntp": 2.0, "mlim": 4.0});
    add("inner", Some("stroke"), "Adobe Offset Path", offset(-8.0));
    add(
        "inner",
        Some("fill"),
        "Adobe Round Corners",
        json!({"radius": 12.0}),
    );
    let by = json!({"moveH_Pts": 5.0, "moveV_Pts": -5.0});
    add("moved", Some("stroke"), "Adobe Transform", by);
    add("area", Some("stroke"), "Adobe Outline Stroke", json!({}));
    let hand = json!({"Angle": 45.0, "EdgeOverlap": 0.0, "EdgeOverlapVariation": 0.0,
        "SpacingVariation": 0.0});
    add("hand", Some("fill"), "Adobe Scribble Fill", hand);
    // To one of them first, then to all.
    add("all", Some("fill"), "Adobe Offset Path", offset(5.0));
    add("all", None, "Adobe Round Corners", json!({"radius": 6.0}));
    for_illustrator(&shown, "item-effects.ai");

    let (again, lost) = shown.again(&file);
    assert!(lost.is_empty(), "{lost:?}");
    assert_eq!(again.told(), shown.told());
    let saved = save_drawing(&shown.0, &shown.1, &NoSources, Some(file.as_bytes())).unwrap();
    let text = String::from_utf8_lossy(&saved.data).into_owned();
    // The look of the second one: painted, then moved; of the first: rounded, then painted.
    let at = |what: &str| text.find(what).unwrap_or_else(|| panic!("{what}"));
    let styles = at("(Adobe Transform) 1 0 /Filter");
    let painted = text[..styles].rfind("(Stroke Style Filter)");
    let chain = text[..styles].rfind("(Chain Style Filter)");
    assert!(painted > chain, "{painted:?} {chain:?}");
    let round = at("(Adobe Round Corners) 1 0 /Filter");
    let next = text[round..].find("Style Filter)").unwrap();
    assert!(text[round..][..next].ends_with("(Fill "));
    // Without a change it is the same to the byte.
    let opened = Shown::new(open_drawing(&saved.data).unwrap());
    let same = save_drawing(&opened.0, &opened.1, &NoSources, Some(&saved.data)).unwrap();
    assert!(same.data == saved.data);
}

/// The pictures of effects, and nothing else.
struct Pictures(Drawn);

impl Sources for Pictures {
    fn text(&self, _: &PrimPath, _: &TextDocument, _: Option<&Along>) -> Option<Vec<DrawItem>> {
        None
    }

    fn picture(&self, _: &Stage, _: &PrimPath) -> Option<Arc<Picture>> {
        None
    }

    fn ink(&self, _: &PrimPath, _: [f64; 4]) -> Option<[f64; 3]> {
        None
    }

    fn soft(&self, items: &[DrawItem], soft: &Soft, resolution: f64) -> Option<DrawItem> {
        self.0.soft(items, soft, resolution)
    }
}

/// Shadows, glows, feather and blur are pictures in the file, with the look that made them.
#[test]
fn soft_effects_are_read_and_saved() {
    let names = ["cast", "outer", "inner", "feather", "blurred", "both"];
    let square = |i: usize| rectangle([i as f64 * 160.0, 0.0, 100.0, 60.0], "f", names[i]);
    let art: String = (0..names.len()).map(square).collect();
    let file = file(&[layer("Art", USUAL, &art)]);
    let mut shown = Shown::new(open_drawing(file.as_bytes()).unwrap());
    let mut add = |name: &str, effect: &str, params: Json| {
        let params = json!({"objects": [shown.named(name)], "effect": effect, "params": params});
        shown.run("art.add_effect", params);
    };
    let cast = json!({"horz": 6.0, "vert": 9.0, "blur": 4.0, "opac": 0.5, "red": 0.25});
    add("cast", "Adobe Drop Shadow", cast.clone());
    let glow = json!({"blur": 8.0, "opac": 1.0, "blnd": 0.0, "green": 1.0});
    add("outer", "Adobe Outer Glow", glow.clone());
    add("inner", "Adobe Inner Glow", glow);
    add("feather", "Adobe Fuzzy Mask", json!({"Radius": 12.0}));
    add("blurred", "Adobe PSL Gaussian Blur", json!({"blur": 20.0}));
    add("both", "Adobe Round Corners", json!({"radius": 20.0}));
    add("both", "Adobe Drop Shadow", cast);
    let sources = Pictures(Drawn::default());
    if let Some(folder) = std::env::var_os("BAE_AI_WRITE_OUT") {
        let new = save_drawing_file(&shown.0, &shown.1, &sources, None).unwrap();
        std::fs::write(std::path::Path::new(&folder).join("soft.ai"), &new.data).unwrap();
    }

    let saved = save_drawing(&shown.0, &shown.1, &sources, Some(file.as_bytes())).unwrap();
    assert!(saved.lost.is_empty(), "{:?}", saved.lost);
    let again = Shown::new(open_drawing(&saved.data).unwrap());
    assert_eq!(again.told(), shown.told());
    let has = |part: &str| {
        let all = saved.data.windows(part.len());
        all.filter(|w| *w == part.as_bytes()).count()
    };
    assert_eq!(has("%AI5_BeginRaster"), names.len());
    // The picture is where the shadow is: 3 times the blur around the path, moved, and a pixel.
    let at = saved.data.windows(5).position(|w| w == b"1 XG\r").unwrap();
    let line = String::from_utf8_lossy(&saved.data[at..at + 200]).into_owned();
    let line = line.split('\r').find(|l| l.starts_with("[ ")).unwrap();
    let numbers: Vec<f64> = line.split(' ').filter_map(|v| v.parse().ok()).collect();
    let around = 12.0 + 72.0 / 300.0;
    for (is, wanted) in numbers[4..6].iter().zip([6.0 - around, -(9.0 - around)]) {
        assert!((is - wanted).abs() < 0.02, "{is} {wanted}: {line}");
    }
    // Without a change it is the same to the byte, whoever draws.
    let same = save_drawing(&again.0, &again.1, &NoSources, Some(&saved.data)).unwrap();
    assert!(same.data == saved.data);
    // One that cannot be drawn is said.
    let (_, lost) = shown.again(&file);
    assert_eq!(lost, [LostKind::Effect; 6]);
}

/// Groups with effects: what these draw is before the group, which is in comments; opened again the
/// group is what it was, with all that is in it.
#[test]
fn groups_with_effects_are_read_and_saved() {
    let names = ["a", "b", "c", "d", "e", "f", "between"];
    let square = |i: usize| rectangle([i as f64 * 60.0, 0.0, 40.0, 40.0], "f", names[i]);
    // (The color of one holds for the next: in comments, too.)
    let colors = ["0 1 1 0 0 0.5 0 Xa\n", "", "0 0 0 0 0 0 1 Xa\n", ""];
    let art: String = (0..names.len())
        .map(|i| colors.get(i).copied().unwrap_or_default().to_owned() + &square(i))
        .collect();
    let file = file(&[layer("Art", USUAL, &art)]);
    let mut shown = Shown::new(open_drawing(file.as_bytes()).unwrap());
    let group = |shown: &mut Shown, name: &str, inside: [&str; 2]| {
        let objects = inside.map(|n| shown.named(n));
        let group = shown.run("art.group", json!({"objects": objects, "name": name}));
        group["path"].as_str().unwrap().to_owned()
    };
    let shadow = json!({"horz": 6.0, "vert": 9.0, "blur": 4.0});
    let add = |shown: &mut Shown, objects: &[String], effect: &str, params: &Json| {
        let params = json!({"objects": objects, "effect": effect, "params": params});
        shown.run("art.add_effect", params);
    };
    let first = group(&mut shown, "first", ["a", "b"]);
    let second = group(&mut shown, "second", ["c", "d"]);
    let third = group(&mut shown, "third", ["e", "f"]);
    add(
        &mut shown,
        &[first.clone(), third.clone()],
        "Adobe Drop Shadow",
        &shadow,
    );
    add(
        &mut shown,
        std::slice::from_ref(&second),
        "Adobe Round Corners",
        &json!({"radius": 8.0}),
    );
    add(
        &mut shown,
        std::slice::from_ref(&third),
        "Adobe Fuzzy Mask",
        &json!({"Radius": 5.0}),
    );
    // One in another one, each with its own.
    let whole = shown.run("art.group", json!({"objects": [second]}));
    let whole = whole["path"].as_str().unwrap().to_owned();
    add(&mut shown, &[whole], "Adobe Drop Shadow", &shadow);
    let sources = Pictures(Drawn::default());
    if let Some(folder) = std::env::var_os("BAE_AI_WRITE_OUT") {
        let new = save_drawing_file(&shown.0, &shown.1, &sources, None).unwrap();
        std::fs::write(std::path::Path::new(&folder).join("groups.ai"), &new.data).unwrap();
    }
    let again = |shown: &Shown, file: &[u8]| {
        let saved = save_drawing(&shown.0, &shown.1, &sources, Some(file)).unwrap();
        assert!(saved.lost.is_empty(), "{:?}", saved.lost);
        let opened = open_drawing(&saved.data).unwrap();
        assert!(opened.notes.is_empty(), "{:?}", opened.notes);
        (Shown::new(opened), saved.data)
    };
    let (mut opened, data) = again(&shown, file.as_bytes());
    assert_eq!(opened.told(), shown.told());
    // Without a change it is the same to the byte.
    let same = save_drawing(&opened.0, &opened.1, &NoSources, Some(&data)).unwrap();
    assert!(same.data == data);
    // One in it is painted otherwise, one group turned, one without its effect.
    let red = json!({"objects": [opened.named("a")], "set": {
        "fill:kind": {"type": "enum", "value": "color"},
        "fill:color": {"type": "color", "value": [1.0, 0.0, 0.0, 1.0]},
    }});
    opened.run("art.set_look", red);
    let turned = json!({"objects": [opened.named("third")], "rotate": 30.0});
    opened.run("art.transform", turned);
    let second = bae_draw::effects::of(&opened.0, &opened.named("second"));
    opened.run("art.remove_effects", json!({"effects": second}));
    let (last, data) = again(&opened, &data);
    assert_eq!(last.told(), opened.told());
    let same = save_drawing(&last.0, &last.1, &NoSources, Some(&data)).unwrap();
    assert!(same.data == data);
}

/// What a mask shows can be a picture: here a light that is feathered.
#[test]
fn masks_with_effects_are_saved() {
    let low = rectangle([0.0, 0.0, 40.0, 30.0], "f", "low");
    let file = file(&[layer("Art", USUAL, &low)]);
    let mut shown = Shown::new(open_drawing(file.as_bytes()).unwrap());
    let white = json!({"fill:kind": {"type": "enum", "value": "color"},
        "fill:color": {"type": "color", "value": [1.0, 1.0, 1.0, 1.0]}});
    let single = json!({"kind": "shape", "shape": "rectangle", "at": [100, 50], "size": [80, 60],
    "name": "single", "set": white, "mask": {"objects": [
        {"kind": "shape", "shape": "rectangle", "at": [0, 0], "size": [60, 40], "name": "light",
            "set": white, "effects": [{"effect": "Adobe Fuzzy Mask", "params": {"Radius": 6.0}}]},
    ]}});
    let layer = query::layers(&shown.0, &shown.1)[0].to_string();
    shown.run("art.create", json!({"within": layer, "objects": [single]}));
    let sources = Pictures(Drawn::default());
    if let Some(folder) = std::env::var_os("BAE_AI_WRITE_OUT") {
        let new = save_drawing_file(&shown.0, &shown.1, &sources, None).unwrap();
        std::fs::write(
            std::path::Path::new(&folder).join("soft-mask.ai"),
            &new.data,
        )
        .unwrap();
    }
    let saved = save_drawing(&shown.0, &shown.1, &sources, Some(file.as_bytes())).unwrap();
    assert!(saved.lost.is_empty(), "{:?}", saved.lost);
    let opened = open_drawing(&saved.data).unwrap();
    assert!(opened.notes.is_empty(), "{:?}", opened.notes);
    let again = Shown::new(opened);
    let around = again.named("single").parent().unwrap();
    let mask = query::mask(&again.0, &around).unwrap();
    assert_eq!(again.names(&mask), "light");
    let light = query::artwork(&again.0, &mask)[0].clone();
    let set = &bae_draw::effects::sets(&again.0, &light)[0];
    assert_eq!(
        (set.name, set.values.as_slice()),
        ("Adobe Fuzzy Mask", [6.0].as_slice())
    );
    let same = save_drawing(&again.0, &again.1, &NoSources, Some(&saved.data)).unwrap();
    assert!(same.data == saved.data);
}

/// A library of brushes or swatches has no layer: it opens with an empty one, and is written as it
/// was. A small picture can come before the packed data.
#[test]
fn a_file_without_layers_opens() {
    let whole = file(&[layer("Art", USUAL, &rectangle([0.0; 4], "f", "a"))]);
    let (from, upto) = (
        whole.find("%AI5_BeginLayer").unwrap(),
        whole.find("%%PageTrailer").unwrap(),
    );
    let none = [&whole[..from], &whole[upto..]].concat();
    let mut shown = Shown::new(open_drawing(none.as_bytes()).unwrap());
    let layers = query::layers(&shown.0, &shown.1);
    assert_eq!(layers.len(), 1);
    let saved = save_drawing(&shown.0, &shown.1, &NoSources, Some(none.as_bytes())).unwrap();
    assert!(saved.data == none.as_bytes());
    let new = json!({"kind": "shape", "shape": "ellipse", "at": [50, 50], "size": [20, 20], "name": "new"});
    shown.run("art.create", json!({"within": layers[0], "objects": [new]}));
    let (again, lost) = shown.again(&none);
    assert!(lost.is_empty());
    assert_eq!(again.names(&query::layers(&again.0, &again.1)[0]), "new");
}

/// What a real file has between a group and how it is seen: lines for what comes next. And a name
/// is all that changes in what is said about an object that is called something else.
#[test]
fn what_is_said_of_an_object_stays() {
    let art = format!(
        "0 Ae\nu\n{}U\n{}0 0.9 0 2 0 Xy\n0 J 0 j 1 w []0 d\n0 XR\n0 0 Xd\n6 () XW\n{}",
        rectangle([0.0, 0.0, 40.0, 30.0], "f", "in it"),
        named("group"),
        rectangle([60.0, 0.0, 40.0, 30.0], "f", "path")
    );
    // (Something nobody here knows, and where its gradient is on the canvas.)
    let more = "%_(3) /String (Somebody's) ,\n%_/Dictionary : /NotRecorded ,\n\
                %_1 0 0 0.4 0 4884.6 /RealMatrix\n%_ (CAIGradientTformMatrix) ,\n\
                %_; (Adobe_AI9_ArtStyle_Dictionary) ,\n";
    let art = ["group", "path"].iter().fold(art, |art, name| {
        art.replace(
            &format!("%_/XMLUID : ({name})"),
            &format!("{more}%_/XMLUID : ({name})"),
        )
    });
    let file = file(&[layer("Art", USUAL, &art)]);
    let mut shown = Shown::new(open_drawing(file.as_bytes()).unwrap());
    let opacity = shown.of("group", "transform:opacity");
    assert_eq!(opacity, Some(Value::Float(90.0)));
    for name in ["group", "path"] {
        let params = json!({"objects": [shown.named(name)], "name": format!("{name} 2")});
        shown.run("art.update", params);
    }
    let saved = save_drawing(&shown.0, &shown.1, &NoSources, Some(file.as_bytes())).unwrap();
    let wanted = file
        .replace("(group)", "(group_2)")
        .replace("(path)", "(path_2)");
    let lines = |text: &str| -> Vec<String> {
        let all = text.split(['\r', '\n']).filter(|l| l.starts_with("%_"));
        all.map(str::to_owned).collect()
    };
    assert_eq!(lines(&String::from_utf8_lossy(&saved.data)), lines(&wanted));
    // Painted with something else, only where its gradient was is gone.
    let blue = json!({"objects": [shown.named("path 2")], "set": {
        "fill:kind": {"type": "enum", "value": "color"},
        "fill:color": {"type": "color", "value": [0.0, 0.0, 1.0, 1.0]},
    }});
    shown.run("art.set_look", blue);
    let saved = save_drawing(&shown.0, &shown.1, &NoSources, Some(file.as_bytes())).unwrap();
    let text = String::from_utf8_lossy(&saved.data).into_owned();
    assert_eq!(text.matches("(Somebody's)").count(), 2);
    assert_eq!(text.matches("(CAIGradientTformMatrix)").count(), 1);
}

/// The first object of a new layer says how it is painted, also where that is black: Illustrator
/// goes on with what the layer before ended with.
#[test]
fn a_new_layer_says_everything() {
    let low = "0 0 0 0 0.9 0.9 0.9 Xa\n".to_owned() + &rectangle([0.0; 4], "f", "low");
    let file = file(&[layer("Art", USUAL, &low)]);
    let mut shown = Shown::new(open_drawing(file.as_bytes()).unwrap());
    let made = shown.run(
        "art.create_layer",
        json!({"within": shown.1, "name": "Upper"}),
    );
    let black = json!({"kind": "shape", "shape": "rectangle", "at": [50, 50], "size": [20, 20],
        "set": {"fill:kind": {"type": "enum", "value": "color"},
            "fill:color": {"type": "color", "value": [0.0, 0.0, 0.0, 1.0]}}});
    let params = json!({"within": made["path"], "objects": [black]});
    shown.run("art.create", params);
    let saved = save_drawing(&shown.0, &shown.1, &NoSources, Some(file.as_bytes())).unwrap();
    let text = String::from_utf8_lossy(&saved.data).into_owned();
    let upper = &text[text.find("(Upper) Ln").unwrap()..];
    assert!(upper.contains("0 0 0 0 0 0 0 Xa\r"), "{upper}");
}

/// How a text or an outline that has a look of its own is painted stands after it in files of
/// Illustrator CC, in no comment: the library of arrowheads has it so.
#[test]
fn an_object_with_a_look_is_painted_after_it() {
    let own = "0 O\n0 0 0 0 0 0 1 Xa\n0 1 Xd\n";
    let art = format!(
        "0 Ae\nu\n{}{}U\n0 0 Xd\n6 () XW\n{}{own}1 (Glow) XW\n{}",
        rectangle([0.0, 0.0, 50.0, 50.0], "f", ""),
        rectangle([5.0, 5.0, 40.0, 40.0], "f", ""),
        commented(&rectangle([5.0, 5.0, 40.0, 40.0], "n", "glowing")),
        rectangle([90.0, 0.0, 40.0, 40.0], "f", "after"),
    );
    let file = file(&[layer("Art", USUAL, &art)]);
    let mut shown = Shown::new(open_drawing(file.as_bytes()).unwrap());
    let layer = query::layers(&shown.0, &shown.1)[0].clone();
    assert_eq!(shown.names(&layer), "after glowing(? ?)");
    let blue = Some(Value::Color([0.0, 0.0, 1.0, 1.0]));
    assert_eq!(shown.of("after", "fill:color"), blue);
    let saved = save_drawing(&shown.0, &shown.1, &NoSources, Some(file.as_bytes())).unwrap();
    assert!(saved.data == file.as_bytes());
    // Moved, both are what they were.
    let all = json!([shown.named("after"), shown.named("glowing")]);
    shown.run("art.transform", json!({"objects": all, "move": [10, 0]}));
    let (again, lost) = shown.again(&file);
    assert!(lost.is_empty());
    let layer = query::layers(&again.0, &again.1)[0].clone();
    assert_eq!(again.names(&layer), "after glowing(? ?)");
    assert_eq!(again.of("after", "fill:color"), blue);
}

/// A text with a look: what that has drawn is a text, too, in a piece of the file of its own. Both
/// go where the object goes.
#[test]
fn a_text_with_a_look_is_moved_with_what_is_drawn_of_it() {
    use bae_interop_ai::{AiDocument, AiItem, AiLayer, AiText, Artboard, write_native};
    let mut text = AiText::new("Title", "Helvetica", 24.0);
    text.position = [40.0, 50.0];
    text.name = Some("title".into());
    let mut layer = AiLayer::new("Art");
    layer.items = vec![AiItem::Text(text)];
    let board = Artboard {
        name: "Page".into(),
        origin: [0.0; 2],
        size: [300.0, 200.0],
        layers: vec![layer],
    };
    let file = write_native(&AiDocument {
        artboards: vec![board],
        ..AiDocument::default()
    });
    let file = String::from_utf8(file).unwrap();
    // The engine's texts once more, for those that are drawn.
    let texts = |file: &str, of: &str| -> String {
        let begins = file.find(of).unwrap() + of.len();
        let ends = file[begins..].find("~>").unwrap();
        file[begins..begins + ends].to_owned()
    };
    let (own, drawn) = (
        "/AI11TextDocument : /ASCII85Decode ,\r",
        "/AI11UndoFreeTextDocument : /ASCII85Decode ,\r",
    );
    let again = format!("{drawn}{}~>\r;\r%AI11_EndTextDocument", texts(&file, own));
    let file = file.replacen("%AI11_EndTextDocument", &again, 1);
    let block = file.find("/AI11Text :").unwrap();
    let end = block + file[block..].find("XW\r").unwrap() + 3;
    let object = file[block..end].to_owned();
    let is_drawn = object.replacen("0 /FreeUndo", "1 /FreeUndo", 1);
    assert_ne!(is_drawn, object);
    let last = object.trim_end().rfind('\r').unwrap() + 1;
    let glowing = format!(
        "0 Ae\ru\r{is_drawn}U\r0 0 Xd\r6 () XW\r{}1 (Glow) XW\r",
        commented(&object[..last].replace('\r', "\n")).replace('\n', "\r")
    );
    let file = file.replacen(&object, &glowing, 1);
    let mut shown = Shown::new(open_drawing(file.as_bytes()).unwrap());
    let kind = shown.of("title", "live:kind");
    assert_eq!(kind, Some(Value::Enum("unknown".into())));
    let params = json!({"objects": [shown.named("title")], "move": [10, 20]});
    shown.run("art.transform", params);
    let saved = save_drawing(&shown.0, &shown.1, &NoSources, Some(file.as_bytes())).unwrap();
    assert!(saved.lost.is_empty(), "{:?}", saved.lost);
    let saved = String::from_utf8(saved.data).unwrap();
    assert_ne!(texts(&saved, own), texts(&file, own));
    assert_eq!(texts(&saved, own), texts(&saved, drawn));
}

/// Letters by the fonts of this computer, and the pictures of effects.
struct Letters(Drawn);

impl Sources for Letters {
    fn text(
        &self,
        _: &PrimPath,
        text: &TextDocument,
        along: Option<&Along>,
    ) -> Option<Vec<DrawItem>> {
        Some(self.0.text(text, along))
    }

    fn picture(&self, _: &Stage, _: &PrimPath) -> Option<Arc<Picture>> {
        None
    }

    fn ink(&self, _: &PrimPath, _: [f64; 4]) -> Option<[f64; 3]> {
        None
    }

    fn soft(&self, items: &[DrawItem], soft: &Soft, resolution: f64) -> Option<DrawItem> {
        self.0.soft(items, soft, resolution)
    }
}

/// A text with effects is drawn as outlines in the file, and is a text itself.
#[test]
fn texts_with_effects_are_read_and_saved() {
    let low = rectangle([0.0, 0.0, 40.0, 30.0], "f", "low");
    let file = file(&[layer("Art", USUAL, &low)]);
    let mut shown = Shown::new(open_drawing(file.as_bytes()).unwrap());
    let layer = query::layers(&shown.0, &shown.1)[0].to_string();
    let text = |name: &str, y: f64, effects: Json| {
        json!({"kind": "text", "name": name, "at": [100.0, y], "effects": effects,
            "source": TextDocument::new("Title", "MyriadPro-Regular", 60.0)})
    };
    let warp =
        json!({"effect": "Adobe Deform", "params": {"DeformStyle": 1.0, "DeformValue": 0.4}});
    let shadow =
        json!({"effect": "Adobe Drop Shadow", "params": {"horz": 4.0, "vert": 4.0, "blur": 2.0}});
    let objects = [
        text("bent", 100.0, json!([warp])),
        text("cast", 200.0, json!([shadow])),
        text("both", 300.0, json!([warp, shadow])),
    ];
    shown.run("art.create", json!({"within": layer, "objects": objects}));
    let sources = Letters(Drawn::default());
    // (A new file: these data are too short to have a text.)
    let saved = save_drawing_file(&shown.0, &shown.1, &sources, None).unwrap();
    if let Some(folder) = std::env::var_os("BAE_AI_WRITE_OUT") {
        std::fs::write(
            std::path::Path::new(&folder).join("text-effects.ai"),
            &saved.data,
        )
        .unwrap();
    }
    assert!(saved.lost.is_empty(), "{:?}", saved.lost);
    let opened = open_drawing(&saved.data).unwrap();
    assert!(opened.notes.is_empty(), "{:?}", opened.notes);
    let again = Shown::new(opened);
    for name in ["bent", "cast", "both"] {
        let sets = |shown: &Shown| {
            let path = shown.named(name);
            assert_eq!(
                shown.0.prim(&path).unwrap().prim_type(),
                Some(&PrimType::ART_TEXT)
            );
            bae_draw::effects::sets(&shown.0, &path)
        };
        assert_eq!(sets(&again), sets(&shown), "{name}");
    }
    // (One text each: what is drawn is none.)
    assert_eq!(
        again
            .all()
            .iter()
            .filter(|p| again.0.prim(p).unwrap().is_a(&PrimType::ART_TEXT))
            .count(),
        3
    );
    let file = Some(&saved.data[..]);
    let same = save_drawing_file(&again.0, &again.1, &NoSources, file).unwrap();
    assert!(same.lost.is_empty(), "{:?}", same.lost);
}

/// A text and a group with a fill of their own below what is in them, and a stroke above it.
#[test]
fn texts_and_groups_have_fills_of_their_own() {
    let low = rectangle([0.0, 0.0, 40.0, 30.0], "f", "low");
    let file = file(&[layer("Art", USUAL, &low)]);
    let mut shown = Shown::new(open_drawing(file.as_bytes()).unwrap());
    let layer = query::layers(&shown.0, &shown.1)[0].to_string();
    let red = json!({"fill:kind": {"type": "enum", "value": "color"},
        "fill:color": {"type": "color", "value": [1.0, 0.0, 0.0, 1.0]}});
    let square = |x: f64| {
        json!({"kind": "shape", "shape": "rectangle", "at": [x, 50.0], "size": [40.0, 40.0],
            "set": red})
    };
    let objects = json!([
        {"kind": "text", "name": "title", "at": [100.0, 200.0],
            "source": TextDocument::new("Title", "MyriadPro-Regular", 60.0)},
        {"kind": "group", "name": "both", "objects": [square(200.0), square(260.0)]},
    ]);
    shown.run("art.create", json!({"within": layer, "objects": objects}));
    let both = [shown.named("title"), shown.named("both")];
    let color = |c: [f64; 4]| json!({"type": "color", "value": c});
    let wide = json!({"effect": "Adobe Offset Path", "params": {"ofst": 6.0, "jntp": 0.0}});
    let look = json!({"objects": both, "add": [
        {"item": "fill", "above": "contents", "effects": [wide],
            "set": {"color": color([1.0, 1.0, 0.0, 1.0])}},
        {"item": "stroke", "above": "contents",
            "set": {"color": color([0.0, 0.0, 1.0, 1.0]), "width": {"type": "float", "value": 2.0}}},
    ]});
    let out = shown.run("art.set_look", look);
    let [fill, stroke] = [0, 1].map(|i| out["added"][i].as_str().unwrap().to_owned());
    let order = json!([stroke, "contents", fill]);
    shown.run("art.set_look", json!({"objects": both, "order": order}));
    let sources = Letters(Drawn::default());
    let saved = save_drawing_file(&shown.0, &shown.1, &sources, None).unwrap();
    if let Some(folder) = std::env::var_os("BAE_AI_WRITE_OUT") {
        let at = std::path::Path::new(&folder).join("own-fills.ai");
        std::fs::write(at, &saved.data).unwrap();
    }
    assert!(saved.lost.is_empty(), "{:?}", saved.lost);
    let opened = open_drawing(&saved.data).unwrap();
    assert!(opened.notes.is_empty(), "{:?}", opened.notes);
    let again = Shown::new(opened);
    for name in ["title", "both"] {
        let path = again.named(name);
        let look = again.of(name, "look");
        assert_eq!(
            look,
            Some(Value::String("stroke contents fill".into())),
            "{name}"
        );
        let yellow = Value::Color([1.0, 1.0, 0.0, 1.0]);
        assert_eq!(again.of(name, "fill:color"), Some(yellow), "{name}");
        let done = bae_draw::effects::Done::of(&again.0, &path);
        assert!(
            done.whole.is_empty() && done.on("fill").len() == 1,
            "{name}: {done:?}"
        );
    }
    assert_eq!(query::artwork(&again.0, &again.named("both")).len(), 2);
    // Opened and saved without a change: the same.
    let file = Some(&saved.data[..]);
    let same = save_drawing_file(&again.0, &again.1, &NoSources, file).unwrap();
    assert!(same.lost.is_empty(), "{:?}", same.lost);
}

/// Symbols: new ones, one in another, with a gradient and a text in them, others later.
#[test]
fn symbols_are_saved() {
    /// What is seen of the drawing, also through symbols: of paths where they are and where their
    /// gradient runs, of texts where they begin and which way they go.
    fn told(shown: &Shown) -> Vec<String> {
        let stage = &shown.0;
        let round = |p: Point| [p.x, p.y].map(|v| (v * 10.0).round() / 10.0 + 0.0);
        let mut out = Vec::new();
        let layers = query::layers(stage, &shown.1).into_iter();
        let mut open: Vec<_> = layers.map(|l| (l, Affine::IDENTITY, 100.0)).collect();
        while let Some((art, within, seen)) = open.pop() {
            let view = stage.prim(&art).unwrap();
            let to = within * place::Placed::of(&view).matrix();
            let opacity = view.value("transform:opacity").and_then(Value::as_f64);
            let seen = seen * opacity.unwrap_or(100.0) / 100.0;
            let point = |attr: &str| match view.value(attr) {
                Some(Value::Vec2([x, y])) => round(to * Point::new(*x, *y)),
                _ => [0.0; 2],
            };
            if view.is_a(&PrimType::ART_PATH) {
                let is = place::bounds(stage, &art, within).unwrap();
                let ends = ["fill:start_point", "fill:end_point"].map(point);
                let corners = [is.origin(), Point::new(is.x1, is.y1)].map(round);
                out.push(format!("path {corners:?} {ends:?} {seen:.0}"));
            } else if view.is_a(&PrimType::ART_TEXT) {
                let ends = [Point::ZERO, Point::new(10.0, 0.0), Point::new(0.0, 10.0)];
                out.push(format!("text {:?} {seen:.0}", ends.map(|p| round(to * p))));
            }
            let source = view.value("source").and_then(Value::as_prim_ref);
            let inside = query::artwork(stage, source.unwrap_or(&art));
            open.extend(inside.into_iter().map(|a| (a, to, seen)));
        }
        out.sort_unstable();
        out
    }
    let names = |shown: &Shown| -> Vec<String> {
        let all = query::symbols(&shown.0, &shown.1).into_iter();
        all.map(|s| {
            let name = shown.value(&s, "name").unwrap();
            let dynamic = shown.value(&s, "dynamic") == Some(Value::Bool(true));
            format!(
                "{}{}",
                name.as_str().unwrap(),
                if dynamic { "*" } else { "" }
            )
        })
        .collect()
    };
    let symbol = |shown: &Shown, name: &str| -> PrimPath {
        let all = query::symbols(&shown.0, &shown.1).into_iter();
        let is = |s: &PrimPath| shown.value(s, "name") == Some(Value::String(name.into()));
        all.into_iter().find(is).unwrap()
    };
    let check = |shown: &Shown, original: Option<&[u8]>, name: &str| {
        let saved = save_drawing_file(&shown.0, &shown.1, &NoSources, original).unwrap();
        assert_eq!(saved.lost, [], "{name}");
        if let Some(folder) = std::env::var_os("BAE_AI_WRITE_OUT") {
            std::fs::write(std::path::Path::new(&folder).join(name), &saved.data).unwrap();
        }
        let again = Shown::new(open_drawing(&saved.data).unwrap());
        assert_eq!(told(&again), told(shown), "{name}");
        assert_eq!(names(&again), names(shown), "{name}");
        (saved.data, again)
    };

    let mut stage = Stage::new();
    let me = AuthorId::new("user:me").unwrap();
    let mut commands = CommandRegistry::with_builtins();
    bae_draw::register_commands(&mut commands).unwrap();
    let new = json!({"name": "New", "artboards": [{"name": "One", "origin": [0, 0], "size": [400, 300]}]});
    let made = commands.execute(&mut stage, &me, "drawing.create", new);
    let made = made.unwrap().output;
    let drawing = PrimPath::new(made["path"].as_str().unwrap()).unwrap();
    let mut shown = Shown(stage, drawing);
    let mut text = TextDocument::new("Ho", "Helvetica", 20.0);
    text.style.fill_color = [0.0, 0.0, 0.0, 1.0];
    let vec2 = |x: f64, y: f64| json!({"type": "vec2", "value": [x, y]});
    let ramp = json!({
        "fill:kind": {"type": "enum", "value": "gradient"},
        "fill:colors": {"type": "float_list", "value": [0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0]},
        "fill:start_point": vec2(-20.0, -10.0),
        "fill:end_point": vec2(20.0, 10.0),
    });
    let red = json!({
        "fill:kind": {"type": "enum", "value": "color"},
        "fill:color": {"type": "color", "value": [1.0, 0.0, 0.0, 1.0]},
    });
    let objects = json!([
        {"kind": "shape", "shape": "rectangle", "name": "plate", "at": [60, 40], "size": [40, 20], "set": ramp},
        {"kind": "text", "at": [120, 60], "source": text, "name": "word"},
        {"kind": "shape", "shape": "ellipse", "name": "dot", "at": [200, 50], "size": [20, 30], "set": red},
    ]);
    let within = made["layer"].clone();
    shown.run("art.create", json!({"within": within, "objects": objects}));
    let before = told(&shown);
    let one = json!([shown.named("plate"), shown.named("word")]);
    shown.run(
        "symbol.create",
        json!({"objects": one, "name": "Plate (1)", "instance": "instance_one", "dynamic": true}),
    );
    let one = PrimPath::new(within.as_str().unwrap())
        .unwrap()
        .child("instance_one")
        .unwrap();
    let both = json!([one, shown.named("dot")]);
    shown.run("symbol.create", json!({"objects": both, "name": "名片"}));
    assert_eq!(told(&shown), before);
    let more = json!([
        {"kind": "instance", "source": symbol(&shown, "Plate (1)"), "at": [80, 200], "name": "turned",
         "set": {"transform:rotation": {"type": "float", "value": 30.0},
                 "transform:opacity": {"type": "float", "value": 50.0}}},
        {"kind": "instance", "source": symbol(&shown, "名片"), "at": [260, 200]},
    ]);
    shown.run("art.create", json!({"within": within, "objects": more}));
    let (first, mut shown) = check(&shown, None, "symbols-1.ai");
    assert_eq!(names(&shown), ["Plate (1)*", "名片"]);

    // The same again without a change; then another name, others in it, and another order.
    let same = save_drawing_file(&shown.0, &shown.1, &NoSources, Some(&first)).unwrap();
    assert_eq!(same.lost, []);
    let plate = symbol(&shown, "Plate (1)");
    shown.run("symbol.update", json!({"symbol": plate, "name": "Dish"}));
    let (_, again) = check(&shown, Some(&first), "symbols-2.ai");
    assert_eq!(names(&again), ["Dish*", "名片"]);
    let card = symbol(&shown, "名片");
    let inside = query::artwork(&shown.0, &card);
    let dot = inside
        .iter()
        .find(|p| shown.value(p, "name") == Some(Value::String("dot".into())));
    let wide = json!({"objects": [dot], "scale": [200.0, 100.0]});
    shown.run("art.transform", wide);
    shown.run("symbol.duplicate", json!({"symbols": [plate]}));
    shown.run("symbol.move", json!({"symbols": [card]}));
    let turned = shown.named("turned");
    let other = json!({"instances": [turned], "symbol": card});
    shown.run("art.replace_symbol", other);
    let (second, mut shown) = check(&shown, Some(&first), "symbols-3.ai");
    assert_eq!(names(&shown), ["Dish*", "Dish 1*", "名片"]);

    // One goes: what showed it is what it was, also in another one.
    let dish = symbol(&shown, "Dish");
    let was = told(&shown);
    shown.run("symbol.delete", json!({"symbols": [dish]}));
    assert_eq!(told(&shown), was);
    let (_, shown) = check(&shown, Some(&second), "symbols-4.ai");
    assert_eq!(names(&shown), ["Dish 1*", "名片"]);
}

/// Brushes: strokes with new ones, other names and sizes later, one that goes.
#[test]
fn brushes_are_saved() {
    use bae_vector::scene::DrawItem;
    /// Each brush: its name, what it is, and how much artwork it has.
    fn brushes(shown: &Shown) -> Vec<String> {
        let all = bae_draw::brush::all(&shown.0, &shown.1).into_iter();
        all.map(|b| {
            let of = |attr: &str| match shown.value(&b, attr) {
                Some(Value::Float(v)) => format!("{attr} {v:.2} "),
                Some(Value::Vec2([x, y])) => format!("{attr} {x:.2} {y:.2} "),
                Some(Value::Enum(v) | Value::String(v)) => format!("{v} "),
                _ => String::new(),
            };
            let attrs = [
                "name",
                "brush_kind",
                "diameter",
                "roundness",
                "angle",
                "size",
                "scale",
                "tint",
            ];
            // (Its box is there, too, once it was written.)
            let painted = |p: &PrimPath| shown.value(p, "fill:kind").is_some();
            let art = query::artwork(&shown.0, &b);
            let count = art.iter().filter(|p| painted(p)).count();
            format!("{}{count}", attrs.map(of).concat())
        })
        .collect()
    }
    /// What each stroke is drawn with, how wide it is, and what it covers.
    fn strokes(shown: &Shown) -> Vec<String> {
        let mut out = Vec::new();
        for art in shown.all() {
            let brush = shown.value(&art, "stroke:brush");
            let Some(brush) = brush.as_ref().and_then(Value::as_prim_ref) else {
                continue;
            };
            let [name, called] = [&art, brush].map(|p| shown.value(p, "name"));
            let width = shown.value(&art, "stroke:width");
            let within = place::in_drawing(&shown.0, &art.parent().unwrap());
            let items =
                bae_draw::scene::Painter::new(&shown.0, &shown.1, &NoSources).art(&art, within);
            assert!(
                items.iter().all(|i| matches!(i, DrawItem::Fill(_))),
                "{name:?}"
            );
            let is = bae_draw::scene::bounds(&items).unwrap();
            let is = [is.x0, is.y0, is.x1, is.y1].map(|v| (v * 10.0).round() as i64);
            out.push(format!("{name:?} {called:?} {width:?} {is:?}"));
        }
        out.sort_unstable();
        out
    }
    let brush = |shown: &Shown, name: &str| -> PrimPath {
        let all = bae_draw::brush::all(&shown.0, &shown.1).into_iter();
        let is = |b: &PrimPath| shown.value(b, "name") == Some(Value::String(name.into()));
        all.into_iter().find(is).unwrap()
    };
    let check = |shown: &Shown, original: Option<&[u8]>, name: &str| {
        let saved = save_drawing_file(&shown.0, &shown.1, &NoSources, original).unwrap();
        assert_eq!(saved.lost, [], "{name}");
        if let Some(folder) = std::env::var_os("BAE_AI_WRITE_OUT") {
            std::fs::write(std::path::Path::new(&folder).join(name), &saved.data).unwrap();
        }
        let opened = open_drawing(&saved.data).unwrap();
        assert!(opened.notes.is_empty(), "{name}: {:?}", opened.notes);
        let again = Shown::new(opened);
        assert_eq!(brushes(&again), brushes(shown), "{name}");
        assert_eq!(strokes(&again), strokes(shown), "{name}");
        (saved.data, again)
    };

    let mut stage = Stage::new();
    let me = AuthorId::new("user:me").unwrap();
    let mut commands = CommandRegistry::with_builtins();
    bae_draw::register_commands(&mut commands).unwrap();
    let new = json!({"name": "New", "artboards": [{"name": "One", "origin": [0, 0], "size": [400, 300]}]});
    let made = commands.execute(&mut stage, &me, "drawing.create", new);
    let made = made.unwrap().output;
    let drawing = PrimPath::new(made["path"].as_str().unwrap()).unwrap();
    let mut shown = Shown(stage, drawing.clone());
    let number = |v: f64| json!({"type": "float", "value": v});
    let kind = |v: &str| json!({"type": "enum", "value": v});
    let color = |rgb: [f64; 3]| json!({"type": "color", "value": [rgb[0], rgb[1], rgb[2], 1.0]});
    let stroke = |width: f64| {
        json!({"stroke:kind": kind("color"), "stroke:color": color([0.0, 0.0, 1.0]),
            "stroke:width": number(width)})
    };
    let path = |name: &str, anchors: Json, closed: bool| {
        json!({"kind": "path", "name": name, "set": stroke(2.0),
            "outline": [{"closed": closed, "anchors": anchors}]})
    };
    let dark = json!({"fill:kind": kind("color"), "fill:color": color([0.0, 0.0, 0.0])});
    let red = json!({"fill:kind": kind("color"), "fill:color": color([1.0, 0.0, 0.0])});
    let objects = json!([
        path("straight", json!([[20.0, 40.0], [220.0, 40.0]]), false),
        path("corner", json!([[20.0, 100.0], [220.0, 100.0], [220.0, 200.0]]), false),
        path("ring", json!([[300.0, 100.0], [360.0, 100.0], [360.0, 160.0], [300.0, 160.0]]), true),
        {"kind": "shape", "shape": "rectangle", "name": "bar", "at": [60, 260], "size": [80, 6], "set": dark},
        {"kind": "shape", "shape": "ellipse", "name": "dot", "at": [90, 260], "size": [10, 10], "set": red},
    ]);
    let within = made["layer"].clone();
    shown.run("art.create", json!({"within": within, "objects": objects}));
    let art = json!([shown.named("bar"), shown.named("dot")]);
    let set = json!({"brush_kind": kind("art"), "tint": kind("none")});
    shown.run(
        "brush.create",
        json!({"drawing": drawing, "name": "Rope (1)", "objects": art, "set": set}),
    );
    let nib = json!({"diameter": number(5.0), "roundness": number(20.0), "angle": number(30.0)});
    shown.run(
        "brush.create",
        json!({"drawing": drawing, "name": "扁平", "set": nib}),
    );
    let with = |shown: &mut Shown, art: &str, name: &str| {
        let brush = json!({"type": "prim_ref", "value": brush(shown, name)});
        let art = shown.named(art);
        shown.run(
            "art.set_look",
            json!({"objects": [art], "set": {"stroke:brush": brush}}),
        );
    };
    with(&mut shown, "straight", "扁平");
    with(&mut shown, "corner", "Rope (1)");
    with(&mut shown, "ring", "Rope (1)");
    let (first, mut shown) = check(&shown, None, "brushes-1.ai");
    assert_eq!(brushes(&shown).len(), 2);

    // Without a change it is what it was; moved it is moved.
    let same = save_drawing_file(&shown.0, &shown.1, &NoSources, Some(&first)).unwrap();
    assert_eq!(same.lost, []);
    assert!(same.data == first, "nothing was changed");
    let corner = shown.named("corner");
    shown.run(
        "art.transform",
        json!({"objects": [corner], "move": [10.0, 5.0]}),
    );
    // Larger: as thick as it was.
    let ring = shown.named("ring");
    shown.run(
        "art.transform",
        json!({"objects": [ring], "scale": [110.0, 110.0]}),
    );
    let rope = brush(&shown, "Rope (1)");
    shown.run("brush.update", json!({"brush": rope, "name": "Seil"}));
    let (second, mut shown) = check(&shown, Some(&first), "brushes-2.ai");

    // Another size: all that is drawn with it is. A copy, another order, and one that goes.
    let flat = brush(&shown, "扁平");
    shown.run(
        "brush.update",
        json!({"brush": flat, "set": {"diameter": number(9.0)}}),
    );
    shown.run("brush.duplicate", json!({"brushes": [flat]}));
    let copy = brush(&shown, "扁平 1");
    shown.run("brush.move", json!({"brushes": [copy], "before": flat}));
    let (third, mut shown) = check(&shown, Some(&second), "brushes-3.ai");
    let rope = brush(&shown, "Seil");
    shown.run("brush.delete", json!({"brushes": [rope]}));
    let (_, shown) = check(&shown, Some(&third), "brushes-4.ai");
    assert_eq!(strokes(&shown).len(), 1);
    assert_eq!(shown.value(&shown.named("ring"), "stroke:brush"), None);
}

/// Graphic styles: new ones, what has one, another name and look later, one that goes.
#[test]
fn graphic_styles_are_saved() {
    /// Each style: its name, what it is painted with, its effects.
    fn styles(shown: &Shown) -> Vec<String> {
        let all = query::styles(&shown.0, &shown.1).into_iter();
        all.map(|s| {
            let view = shown.0.prim(&s).unwrap();
            let mut names = view.attr_names();
            names.retain(|n| !n.starts_with("ai:"));
            names.sort_unstable();
            let of = |n: &&str| format!("{n}={:?} ", shown.value(&s, n).unwrap());
            let sets = bae_draw::effects::sets(&shown.0, &s).into_iter();
            let sets: Vec<_> = sets.map(|e| (e.name, e.values)).collect();
            format!("{}{sets:?}", names.iter().map(of).collect::<String>())
        })
        .collect()
    }
    /// Which style each object has.
    fn links(shown: &Shown) -> Vec<String> {
        let mut out = Vec::new();
        for art in shown.all() {
            let style = shown.value(&art, "style");
            let style = style.as_ref().and_then(Value::as_prim_ref);
            let name = |p: &PrimPath| {
                let name = shown.value(p, "name");
                name.and_then(|n| n.as_str().map(str::to_owned))
            };
            if let (Some(own), style) = (name(&art), style.and_then(name)) {
                out.push(format!("{own}: {style:?}"));
            }
        }
        out.sort_unstable();
        out
    }
    let style = |shown: &Shown, name: &str| -> PrimPath {
        let all = query::styles(&shown.0, &shown.1).into_iter();
        let is = |s: &PrimPath| shown.value(s, "name") == Some(Value::String(name.into()));
        all.into_iter().find(is).unwrap()
    };
    let check = |shown: &Shown, original: Option<&[u8]>, name: &str| {
        let saved = save_drawing_file(&shown.0, &shown.1, &NoSources, original).unwrap();
        assert_eq!(saved.lost, [], "{name}");
        if let Some(folder) = std::env::var_os("BAE_AI_WRITE_OUT") {
            std::fs::write(std::path::Path::new(&folder).join(name), &saved.data).unwrap();
        }
        let again = Shown::new(open_drawing(&saved.data).unwrap());
        let (mut a, mut b) = (styles(&again), styles(shown));
        // (New ones come after those that are there.)
        a.sort_unstable();
        b.sort_unstable();
        assert_eq!(a, b, "{name}");
        assert_eq!(links(&again), links(shown), "{name}");
        (saved.data, again)
    };

    let mut stage = Stage::new();
    let me = AuthorId::new("user:me").unwrap();
    let mut commands = CommandRegistry::with_builtins();
    bae_draw::register_commands(&mut commands).unwrap();
    let new = json!({"name": "New", "artboards": [{"name": "One", "origin": [0, 0], "size": [400, 300]}]});
    let made = commands.execute(&mut stage, &me, "drawing.create", new);
    let made = made.unwrap().output;
    let drawing = PrimPath::new(made["path"].as_str().unwrap()).unwrap();
    let mut shown = Shown(stage, drawing.clone());
    let number = |v: f64| json!({"type": "float", "value": v});
    let kind = json!({"type": "enum", "value": "color"});
    let color = |rgb: [f64; 3]| json!({"type": "color", "value": [rgb[0], rgb[1], rgb[2], 1.0]});
    let shape = |name: &str, x: f64, set: Json| {
        json!({"kind": "shape", "shape": "rectangle", "name": name, "at": [x, 100], "size": [40, 40],
            "set": set})
    };
    let card = json!({"fill:kind": kind, "fill:color": color([1.0, 0.0, 0.0]), "stroke:kind": kind,
        "stroke:color": color([0.0, 0.0, 1.0]), "stroke:width": number(3.0)});
    let plain = json!({"fill:kind": kind, "fill:color": color([0.0, 1.0, 0.0])});
    let objects = json!([
        shape("card", 60.0, card),
        shape("soft", 160.0, plain),
        shape(
            "other",
            260.0,
            json!({"fill:kind": kind, "fill:color": color([0.0, 0.0, 0.0])})
        ),
    ]);
    let within = made["layer"].clone();
    shown.run("art.create", json!({"within": within, "objects": objects}));
    let soft = json!({"objects": [shown.named("soft")], "effect": "Adobe Round Corners",
        "params": {"radius": 6.0}});
    shown.run("art.add_effect", soft);
    for (name, from) in [("Karte (1)", "card"), ("Weich", "soft")] {
        let from = shown.named(from);
        shown.run(
            "style.create",
            json!({"drawing": drawing, "name": name, "from": from}),
        );
    }
    let other = json!({"objects": [shown.named("other")], "style": style(&shown, "Karte (1)")});
    shown.run("art.apply_style", other);
    let (first, mut shown) = check(&shown, None, "styles-1.ai");
    assert_eq!(
        links(&shown),
        [
            "card: Some(\"Karte (1)\")",
            "other: Some(\"Karte (1)\")",
            "soft: Some(\"Weich\")"
        ]
    );

    // Without a change it is what it was.
    let same = save_drawing_file(&shown.0, &shown.1, &NoSources, Some(&first)).unwrap();
    assert_eq!(same.lost, []);
    assert!(same.data == first, "nothing was changed");
    // Another look for one, for what has it, too; another name; one leaves its style.
    let soft = shown.named("soft");
    shown.run(
        "art.set_look",
        json!({"objects": [soft], "set": {"fill:color": color([0.5, 0.5, 0.0])}}),
    );
    let weak = style(&shown, "Weich");
    shown.run("style.update", json!({"style": weak, "from": soft}));
    let card = style(&shown, "Karte (1)");
    shown.run("style.update", json!({"style": card, "name": "Tafel"}));
    let other = shown.named("other");
    shown.run("art.break_style", json!({"objects": [other]}));
    let (second, mut shown) = check(&shown, Some(&first), "styles-2.ai");
    let card = style(&shown, "Tafel");
    shown.run("style.delete", json!({"styles": [card]}));
    let (_, shown) = check(&shown, Some(&second), "styles-3.ai");
    assert_eq!(styles(&shown).len(), 1);
}

/// Arrowheads: symbols in the data that no panel shows, which strokes have by their names.
#[test]
fn arrowheads_are_saved() {
    fn told(shown: &Shown) -> Vec<String> {
        let mut out = Vec::new();
        for art in shown.all() {
            let view = shown.0.prim(&art).unwrap();
            if !view.is_a(&PrimType::ART_PATH) {
                continue;
            }
            let of = |attr: &str| shown.value(&art, attr);
            let within = place::in_drawing(&shown.0, &art.parent().unwrap());
            let items =
                bae_draw::scene::Painter::new(&shown.0, &shown.1, &NoSources).art(&art, within);
            let is = bae_draw::scene::bounds(&items).unwrap();
            let is = [is.x0, is.y0, is.x1, is.y1].map(|v| (v * 10.0).round() as i64);
            out.push(format!(
                "{:?} {:?} {:?} {:?} {is:?} {}",
                of("name"),
                of("stroke:arrow_start"),
                of("stroke:arrow_end"),
                of("stroke:dash_align"),
                items.len()
            ));
        }
        out.sort_unstable();
        out
    }
    let check = |shown: &Shown, original: Option<&[u8]>, name: &str| {
        let saved = save_drawing_file(&shown.0, &shown.1, &NoSources, original).unwrap();
        assert_eq!(saved.lost, [], "{name}");
        if let Some(folder) = std::env::var_os("BAE_AI_WRITE_OUT") {
            std::fs::write(std::path::Path::new(&folder).join(name), &saved.data).unwrap();
        }
        let opened = open_drawing(&saved.data).unwrap();
        assert!(opened.notes.is_empty(), "{name}: {:?}", opened.notes);
        let again = Shown::new(opened);
        assert_eq!(told(&again), told(shown), "{name}");
        assert!(query::symbols(&again.0, &again.1).is_empty(), "{name}");
        (saved.data, again)
    };
    let mut stage = Stage::new();
    let me = AuthorId::new("user:me").unwrap();
    let mut commands = CommandRegistry::with_builtins();
    bae_draw::register_commands(&mut commands).unwrap();
    let new = json!({"name": "New", "artboards": [{"name": "One", "origin": [0, 0], "size": [400, 300]}]});
    let made = commands.execute(&mut stage, &me, "drawing.create", new);
    let made = made.unwrap().output;
    let drawing = PrimPath::new(made["path"].as_str().unwrap()).unwrap();
    let mut shown = Shown(stage, drawing);
    let number = |v: f64| json!({"type": "float", "value": v});
    let kind = json!({"type": "enum", "value": "color"});
    let blue = json!({"type": "color", "value": [0.0, 0.0, 1.0, 1.0]});
    let line = |name: &str, anchors: Json| {
        json!({"kind": "path", "name": name, "outline": [{"closed": false, "anchors": anchors}],
            "set": {"stroke:kind": kind, "stroke:color": blue, "stroke:width": number(3.0)}})
    };
    let mut dashed = line("dashed", json!([[20, 200], [220, 200]]));
    dashed["set"]["stroke:dashes"] = json!({"type": "float_list", "value": [12.0]});
    dashed["set"]["stroke:dash_align"] = json!({"type": "bool", "value": true});
    let objects = json!([
        line("straight", json!([[20, 50], [220, 50]])),
        line(
            "bent",
            json!([[20, 120, 0, 0, 40, -60], [220, 120, -40, -60, 0, 0]])
        ),
        dashed,
    ]);
    let within = made["layer"].clone();
    shown.run("art.create", json!({"within": within, "objects": objects}));
    let give = |shown: &mut Shown, art: &str, start: Json, end: Json| {
        let art = shown.named(art);
        shown.run(
            "art.set_arrows",
            json!({"objects": [art], "start": start, "end": end}),
        );
    };
    let named = |name: &str| json!({"named": name});
    give(&mut shown, "straight", json!("none"), named("BAI Triangle"));
    give(&mut shown, "bent", named("BAI Ring"), named("BAI Open"));
    let (first, mut shown) = check(&shown, None, "arrows-1.ai");
    let same = save_drawing_file(&shown.0, &shown.1, &NoSources, Some(&first)).unwrap();
    assert!(
        same.lost.is_empty() && same.data == first,
        "nothing was changed"
    );
    // Another one, and a symbol: the arrowheads are none.
    give(
        &mut shown,
        "straight",
        named("BAI Bar"),
        named("BAI Triangle"),
    );
    let straight = shown.named("dashed");
    shown.run(
        "art.set_look",
        json!({"objects": [straight], "set": {"stroke:width": number(5.0)}}),
    );
    check(&shown, Some(&first), "arrows-2.ai");
    // As large as they are not said to be: that is told.
    let straight = shown.named("straight");
    shown.run(
        "art.set_arrows",
        json!({"objects": [straight], "end_scale": 50.0}),
    );
    let saved = save_drawing_file(&shown.0, &shown.1, &NoSources, Some(&first)).unwrap();
    assert_eq!(
        saved.lost.iter().map(|l| l.what).collect::<Vec<_>>(),
        [LostKind::Stroke]
    );
}

/// Illustrator's own data of a blend are not known yet: it is saved as a group of its steps, and that
/// is said. The project keeps the blend.
#[test]
fn a_blend_is_saved_as_its_steps() {
    let mut stage = Stage::new();
    let me = AuthorId::new("user:me").unwrap();
    let mut commands = CommandRegistry::with_builtins();
    bae_draw::register_commands(&mut commands).unwrap();
    let made = commands.execute(&mut stage, &me, "drawing.create", json!({"name": "New"}));
    let made = made.unwrap().output;
    let drawing = PrimPath::new(made["path"].as_str().unwrap()).unwrap();
    let mut shown = Shown(stage, drawing);
    let color = |rgb: [f64; 3]| json!({"type": "color", "value": [rgb[0], rgb[1], rgb[2], 1.0]});
    let shape = |name: &str, shape: &str, x: f64, rgb: [f64; 3]| {
        let set =
            json!({"fill:kind": {"type": "enum", "value": "color"}, "fill:color": color(rgb)});
        json!({"kind": "shape", "shape": shape, "name": name, "at": [x, 100], "size": [40, 40], "set": set})
    };
    let objects = json!([
        shape("round", "ellipse", 100.0, [1.0, 0.0, 0.0]),
        shape("square", "rectangle", 300.0, [0.0, 0.0, 1.0]),
    ]);
    let within = made["layer"].clone();
    shown.run("art.create", json!({"within": within, "objects": objects}));
    let art = json!([shown.named("round"), shown.named("square")]);
    shown.run(
        "blend.make",
        json!({"objects": art, "spacing": "steps", "steps": 4, "prim": "mix"}),
    );
    let blend = shown.named("round").parent().unwrap();
    shown.run("art.update", json!({"objects": [blend], "name": "Mix"}));
    let saved = save_drawing_file(&shown.0, &shown.1, &NoSources, None).unwrap();
    let lost: Vec<_> = saved
        .lost
        .iter()
        .map(|l| (l.what, l.object.as_deref()))
        .collect();
    assert_eq!(lost, [(LostKind::Made, Some("Mix"))]);
    if let Some(folder) = std::env::var_os("BAE_AI_WRITE_OUT") {
        std::fs::write(
            std::path::Path::new(&folder).join("blend-1.ai"),
            &saved.data,
        )
        .unwrap();
    }
    assert_eq!(
        query::artwork(&shown.0, &blend).len(),
        2,
        "the project keeps it"
    );
    let again = Shown::new(open_drawing(&saved.data).unwrap());
    let group = again.named("round").parent().unwrap();
    assert_eq!(again.value(&group, "live:kind"), None);
    let inside = query::artwork(&again.0, &group);
    assert_eq!(inside.len(), 6);
    let blue: Vec<i64> = inside
        .iter()
        .map(|art| match again.value(art, "fill:color") {
            Some(Value::Color([.., blue, _])) => (blue * 100.0).round() as i64,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(blue, [0, 20, 40, 60, 80, 100]);
}

/// Patterns: a new one in a turned object, another one later in its place.
#[test]
fn patterns_are_saved() {
    /// Each pattern with what is in it, and where the pieces are of what is painted with one.
    fn told(shown: &Shown) -> Vec<String> {
        let stage = &shown.0;
        let mut out = Vec::new();
        let folder = shown.1.child(bae_draw::PATTERNS).unwrap();
        for pattern in stage.children(&folder) {
            // (Its piece is there, too, once it was written.)
            let mut inside: Vec<String> = Vec::new();
            for art in query::artwork(stage, &pattern) {
                if let Some(color) = shown.value(&art, "fill:color") {
                    let is = place::bounds(stage, &art, Affine::IDENTITY).unwrap();
                    let is = [is.x0, is.y0, is.x1, is.y1].map(|v| (v * 100.0).round());
                    inside.push(format!("{color:?} {is:?}"));
                }
            }
            let of = ["name", "tile_size"].map(|a| shown.value(&pattern, a));
            out.push(format!("{of:?} {inside:?}"));
        }
        for art in shown.all() {
            let Some(Value::PrimRef(pattern)) = shown.value(&art, "fill:pattern") else {
                continue;
            };
            let Some(Value::FloatList(at)) = shown.value(&art, "fill:pattern_at") else {
                panic!("{art}")
            };
            let at = Affine::new(at.as_slice().try_into().unwrap());
            let to = place::in_drawing(stage, &art) * at;
            let to = to.as_coeffs().map(|v| (v * 1000.0).round() / 1000.0 + 0.0);
            let name = [shown.value(&art, "name"), shown.value(&pattern, "name")];
            out.push(format!("{name:?} {to:?}"));
        }
        out.sort_unstable();
        out
    }
    let check = |shown: &Shown, original: Option<&[u8]>, name: &str| {
        let saved = save_drawing_file(&shown.0, &shown.1, &NoSources, original).unwrap();
        assert_eq!(saved.lost, [], "{name}");
        if let Some(folder) = std::env::var_os("BAE_AI_WRITE_OUT") {
            std::fs::write(std::path::Path::new(&folder).join(name), &saved.data).unwrap();
        }
        let again = Shown::new(open_drawing(&saved.data).unwrap());
        assert_eq!(told(&again), told(shown), "{name}");
        (saved.data, again)
    };
    let mut stage = Stage::new();
    let me = AuthorId::new("user:me").unwrap();
    let mut commands = CommandRegistry::with_builtins();
    bae_draw::register_commands(&mut commands).unwrap();
    let new = json!({"name": "New", "artboards": [{"name": "One", "origin": [0, 0], "size": [400, 300]}]});
    let made = commands.execute(&mut stage, &me, "drawing.create", new);
    let made = made.unwrap().output;
    let drawing = PrimPath::new(made["path"].as_str().unwrap()).unwrap();
    let mut shown = Shown(stage, drawing.clone());
    let kind = |v: &str| json!({"type": "enum", "value": v});
    let color = |rgb: [f64; 3]| json!({"type": "color", "value": [rgb[0], rgb[1], rgb[2], 1.0]});
    let shape = |name: &str, at: [f64; 2], size: [f64; 2], rgb: [f64; 3]| {
        let set = json!({"fill:kind": kind("color"), "fill:color": color(rgb)});
        json!({"kind": "shape", "shape": "rectangle", "name": name, "at": at, "size": size, "set": set})
    };
    let objects = json!([
        shape("red", [20.0, 20.0], [10.0, 10.0], [1.0, 0.0, 0.0]),
        shape("blue", [35.0, 30.0], [10.0, 6.0], [0.0, 0.0, 1.0]),
        shape("wall", [200.0, 150.0], [200.0, 120.0], [0.5, 0.5, 0.5]),
        shape("tower", [350.0, 150.0], [40.0, 120.0], [0.5, 0.5, 0.5]),
    ]);
    let within = made["layer"].clone();
    shown.run("art.create", json!({"within": within, "objects": objects}));
    let tiles = json!([shown.named("red"), shown.named("blue")]);
    let made = shown.run(
        "pattern.create",
        json!({"drawing": drawing, "objects": tiles, "name": "Karo (1)"}),
    );
    let paint = |shown: &mut Shown, art: &str, pattern: &Json, at: [f64; 6]| {
        let set = json!({
            "fill:kind": kind("pattern"),
            "fill:pattern": {"type": "prim_ref", "value": pattern},
            "fill:pattern_at": {"type": "float_list", "value": at},
        });
        let art = shown.named(art);
        shown.run("art.set_look", json!({"objects": [art], "set": set}));
    };
    let karo = made["pattern"].clone();
    paint(&mut shown, "wall", &karo, [2.0, 0.0, 0.0, 2.0, 5.0, -3.0]);
    let wall = shown.named("wall");
    shown.run(
        "art.transform",
        json!({"objects": [wall], "rotate": 30.0, "patterns": true}),
    );
    let (first, mut shown) = check(&shown, None, "patterns-1.ai");
    let same = save_drawing_file(&shown.0, &shown.1, &NoSources, Some(&first)).unwrap();
    assert!(
        same.lost.is_empty() && same.data == first,
        "nothing was changed"
    );

    // Its artwork is another: all that has it is written anew. And a second one.
    let folder = shown.1.child(bae_draw::PATTERNS).unwrap();
    let karo = shown.0.children(&folder)[0].clone();
    let inside = query::artwork(&shown.0, &karo);
    let blue = inside
        .iter()
        .find(|p| shown.value(p, "name") == Some(Value::String("blue".into())));
    shown.run(
        "art.transform",
        json!({"objects": [blue.unwrap()], "move": [-3.0, 0.0]}),
    );
    let red = json!([shown.named("red")]);
    let made = shown.run(
        "pattern.create",
        json!({"drawing": shown.1, "objects": red, "name": "Dicht"}),
    );
    paint(
        &mut shown,
        "tower",
        &made["pattern"],
        [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
    );
    check(&shown, Some(&first), "patterns-2.ai");
}
