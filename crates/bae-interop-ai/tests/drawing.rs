//! An .ai file opened as a drawing. The data are as Illustrator 30.4 writes them, shortened.

use bae_draw::scene::NoSources;
use bae_draw::{look, place, query, shape};
use bae_interop_ai::{
    KeptKind, LostKind, OpenedDrawing, open_drawing, read_bytes, save_drawing, save_drawing_file,
};
use bae_model::{AuthorId, CommandRegistry, PrimPath, PrimType, Stage, Value};
use bae_vector::kurbo::{Affine, Point};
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
                !own && !not.iter().any(|p| n.starts_with(p))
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
        let saved = save_drawing(&self.0, &self.1, file.as_bytes()).unwrap();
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
    let saved = save_drawing(&shown.0, &shown.1, file.as_bytes()).unwrap();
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
    let objects = of(&shown, &["glowing"]);
    shown.run(
        "art.transform",
        json!({"objects": objects, "scale": [50.0, 50.0]}),
    );
    let (again, lost) = shown.again(&file);
    assert_eq!(lost, [LostKind::Placed]);
    assert_eq!(again.told().len(), shown.told().len());
}

/// A whole file: everybody else sees it, and Illustrator's data are in it.
#[test]
fn a_saved_file_is_a_pdf_with_illustrators_data() {
    let file = mixed();
    let mut shown = Shown::new(open_drawing(file.as_bytes()).unwrap());
    let objects: Vec<_> = ["first", "ring"].map(|n| shown.named(n)).into();
    let moved = json!({"objects": objects, "move": [3.0, 4.0]});
    shown.run("art.transform", moved);
    let saved = save_drawing_file(&shown.0, &shown.1, &NoSources, file.as_bytes()).unwrap();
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
    let twice = save_drawing_file(&again.0, &again.1, &NoSources, &saved.data).unwrap();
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
