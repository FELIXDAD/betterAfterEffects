//! What Illustrator copies, as layers for the comp it is pasted into. The PDFs are written
//! here as Illustrator 30 writes the clipboard's (several text frames in one text object,
//! glyphs of a fallback font without Unicode, one page as large as the selection).

use bae_interop_ai::{
    AiImage, AiItem, AiPath, Artwork, Board, Copied, Error, Fit, Pictures, Placing, artwork_layers,
    read_clipboard,
};
use bae_model::{PrimTree, PrimType, Value};
use bae_vector::kurbo::{Point, Rect};
use bae_vector::{BlendMode, Brush, FillRule, GradientKind, LineCap, LineJoin, PaintKind};

mod line_ends;

use line_ends::read_native;

fn layers_in(copied: &Copied, size: [f64; 2]) -> Result<Artwork, Error> {
    artwork_layers(copied, size, &Placing::default())
}

/// A page of `size` with one layer, `content`, and the fonts L (Latin) and F (a fallback
/// font whose glyphs have no Unicode).
fn pdf(size: [u32; 2], content: &str) -> Vec<u8> {
    pdf_with(size, content, "")
}

/// [`pdf`] with a transparency group G that draws `group`.
fn pdf_with(size: [u32; 2], content: &str, group: &str) -> Vec<u8> {
    let objects = [
        "<</Type/Catalog/Pages 2 0 R/OCProperties<</OCGs[7 0 R]/D<</Order[7 0 R]>>>>>>".into(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".into(),
        format!(
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 {} {}]/Contents 4 0 R/Resources<<\
             /Font<</L 5 0 R/F 6 0 R>>/Properties<</MC0 7 0 R>>/ExtGState<</Half<</ca 0.5>>>>\
             /XObject<</G 8 0 R>>>>>>",
            size[0], size[1]
        ),
        format!("<</Length {}>>stream\n{content}\nendstream", content.len()),
        "<</Type/Font/Subtype/Type1/BaseFont/MyriadPro-Regular/Encoding/WinAnsiEncoding>>".into(),
        "<</Type/Font/Subtype/Type0/BaseFont/ABCDEF+Fallback/Encoding/Identity-H\
         /DescendantFonts[<</Type/Font/Subtype/CIDFontType2/BaseFont/ABCDEF+Fallback\
         /CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>>>]>>"
            .into(),
        "<</Type/OCG/Name(Art)>>".into(),
        format!(
            "<</Type/XObject/Subtype/Form/BBox[0 0 {} {}]/Group<</S/Transparency>>/Length {}>>\
             stream\n{group}\nendstream",
            size[0],
            size[1],
            group.len()
        ),
    ];
    let mut out = b"%PDF-1.6\n".to_vec();
    let mut at = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        at.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f\r\n", at.len() + 1).bytes());
    for a in &at {
        out.extend(format!("{a:010} 00000 n\r\n").bytes());
    }
    let size = at.len() + 1;
    out.extend(format!("trailer\n<</Size {size}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n").bytes());
    out
}

fn value<'a>(tree: &'a PrimTree, attr: &str) -> &'a Value {
    let a = tree.spec.attrs.get(attr);
    a.and_then(|a| a.value.as_ref())
        .unwrap_or_else(|| panic!("no {attr} in {tree:?}"))
}

fn position(tree: &PrimTree) -> [f64; 2] {
    let Value::Vec3([x, y, _]) = value(tree, "transform:position") else {
        panic!("{tree:?}")
    };
    [*x, *y]
}

fn text(tree: &PrimTree) -> &str {
    let Value::TextDocument(t) = value(tree, "text:source") else {
        panic!("{tree:?}")
    };
    &t.text
}

/// Each object is a layer with its anchor point in its middle, in the arrangement they
/// had, around the middle of the comp.
#[test]
fn every_object_is_a_layer_around_its_middle() {
    let content = "/OC /MC0 BDC 1 0 0 rg 10 20 40 60 re f 0 0 1 rg /Half gs 100 0 100 100 re f EMC";
    let doc = read_clipboard(&pdf([200, 100], content), None, None).unwrap();
    let art = layers_in(&doc, [1920., 1080.]).unwrap();
    let [square, tall] = art.layers.as_slice() else {
        panic!("{:?}", art.layers)
    };
    // The page is 860 from the left, 490 from the top; the last painted is on top.
    assert_eq!(position(square), [860. + 150., 490. + 50.]);
    assert_eq!(position(tall), [860. + 30., 490. + 100. - 50.]);
    let contents = &tall.children[0];
    assert_eq!(contents.name, "contents");
    let group = &contents.children[0].children[0];
    let path = &group.children[0];
    assert_eq!(path.spec.prim_type, Some(PrimType::PATH));
    let Value::Bezier(path) = value(path, "path") else {
        panic!("{path:?}")
    };
    for v in &path.vertices {
        assert_eq!([v[0].abs(), v[1].abs()], [20., 30.], "{:?}", path.vertices);
    }
}

/// The fill and the stroke of a rectangle, which Illustrator writes one after the other from
/// opposite corners, are one object.
#[test]
fn a_fill_and_its_stroke_are_one_object() {
    let content = "/OC /MC0 BDC 1 0 0 rg 10 20 80 50 re f 0 0 0 RG 10 70 80 -50 re S EMC";
    let doc = read_clipboard(&pdf([100, 100], content), None, None).unwrap();
    let art = layers_in(&doc, [100., 100.]).unwrap();
    assert_eq!(art.layers.len(), 1);
    let group = &art.layers[0].children[0].children[0].children[0];
    let kinds: Vec<_> = (group
        .children
        .iter()
        .map(|c| c.spec.prim_type.clone().unwrap()))
    .collect();
    assert_eq!(kinds, [PrimType::PATH, PrimType::STROKE, PrimType::FILL]);
}

/// A clip group inside a group, and one inside another clip group, stay clipped when groups are
/// taken apart into layers.
#[test]
fn nested_clips_stay() {
    let content = "/OC /MC0 BDC /Half gs /G Do EMC";
    let group = "q 0 0 60 60 re W n 1 0 0 rg 20 20 70 70 re f \
        q 30 0 60 90 re W n 0 1 0 rg 0 0 95 95 re f Q Q 0 0 1 rg 80 0 10 10 re f";
    let copied = read_clipboard(&pdf_with([100, 100], content, group), None, None).unwrap();
    let flat = Placing {
        flat: true,
        ..Placing::default()
    };
    let art = artwork_layers(&copied, [100., 100.], &flat).unwrap();
    let modes: Vec<Vec<_>> = (art.layers.iter())
        .map(|l| {
            let masks = l.children.iter().find(|c| c.name == "masks");
            masks.map_or(Vec::new(), |m| {
                m.children
                    .iter()
                    .map(|m| value(m, "mode").clone())
                    .collect()
            })
        })
        .collect();
    let mode = |m: &str| Value::Enum(m.into());
    assert_eq!(
        modes,
        [
            vec![],
            vec![mode("add"), mode("intersect")],
            vec![mode("add")]
        ]
    );
}

/// A ring as a clipping path stays a ring, with either rule, also inside a plain clip.
#[test]
fn a_clipping_path_keeps_its_holes() {
    // The inner square goes the same way round (its hole is the even-odd rule's), then the other.
    for (inner, rule) in [
        ("30 30 40 40 re", "W*"),
        ("30 30 m 30 70 l 70 70 l 70 30 l h", "W"),
    ] {
        for outside in ["", "0 0 90 90 re W n "] {
            let content = format!(
                "/OC /MC0 BDC q {outside}10 10 80 80 re {inner} {rule} n 1 0 0 rg 0 0 99 99 re f Q EMC"
            );
            let doc = read_clipboard(&pdf([100, 100], &content), None, None).unwrap();
            let art = layers_in(&doc, [100., 100.]).unwrap();
            assert_eq!(art.layers.len(), 1);
            let masks = art.layers[0].children.iter().find(|c| c.name == "masks");
            let masks: Vec<_> = (masks.unwrap().children.iter())
                .map(|m| {
                    let (Value::Enum(mode), Value::Bezier(path)) =
                        (value(m, "mode"), value(m, "path"))
                    else {
                        panic!("{m:?}")
                    };
                    let x = path.vertices.iter().map(|v| v[0]);
                    let wide = x.clone().fold(f64::MIN, f64::max) - x.fold(f64::MAX, f64::min);
                    (mode.to_string(), wide)
                })
                .collect();
            let mut want = vec![("add".to_owned(), 80.), ("subtract".to_owned(), 40.)];
            if !outside.is_empty() {
                want.push(("intersect".to_owned(), 90.));
            }
            assert_eq!(masks, want);
        }
    }
}

/// A gradient's opacity, which Illustrator writes as a grey gradient in a soft mask, and one
/// stretched to an ellipse, which is the gradient's own Scale.
#[test]
fn gradients_keep_their_opacity_and_their_shape() {
    let shading = |kind: u32, space: &str, coords: &str, c0: &str, c1: &str| {
        format!(
            "<</ShadingType {kind}/ColorSpace/{space}/Coords[{coords}]/Extend[true true]\
             /Function<</FunctionType 2/Domain[0 1]/C0[{c0}]/C1[{c1}]/N 1>>>>"
        )
    };
    let line = "0 0 100 0";
    let content = "/OC /MC0 BDC q /Fade gs 0 0 100 40 re W n /Line sh Q \
        q 0 60 100 40 re W n 1 0 0 0.5 50 80 cm /Round sh Q EMC";
    let bytes = String::from_utf8(pdf_with([100, 100], content, "/Grey sh")).unwrap();
    let resources = format!(
        "/Shading<</Line {}/Round {}>>/ExtGState<</Fade<</SMask<</S/Luminosity/G 8 0 R>>>>",
        shading(2, "DeviceRGB", line, "1 0 0", "0 0 1"),
        shading(3, "DeviceRGB", "0 0 0 0 0 40", "1 1 0", "0 1 0"),
    );
    let bytes = bytes.replace("/ExtGState<<", &resources).replace(
        "/Group<</S/Transparency>>",
        &format!(
            "/Group<</S/Transparency>>/Resources<</Shading<</Grey {}>>>>",
            shading(2, "DeviceGray", line, "0.25", "1")
        ),
    );
    let copied = read_clipboard(bytes.as_bytes(), None, None).unwrap();
    assert!(copied.doc.warnings.is_empty(), "{:?}", copied.doc.warnings);
    let art = layers_in(&copied, [100., 100.]).unwrap();
    let [round, faded] = art.layers.as_slice() else {
        panic!("{:?}", art.layers)
    };
    let paint = |l: &PrimTree| l.children[0].children[0].children[0].children[1].clone();
    let Value::FloatList(colors) = value(&paint(faded), "colors").clone() else {
        panic!()
    };
    assert_eq!(colors, [0., 1., 0., 0., 1., 0., 0., 1., 0., 0.25, 1., 1.]);
    let round = paint(round);
    assert_eq!(value(&round, "gradient_scale"), &Value::Vec2([100., 50.]));
    assert_eq!(value(&round, "start_point"), &Value::Vec2([0., 0.]));
    let Value::Vec2(end) = value(&round, "end_point") else {
        panic!()
    };
    assert!((end[0].hypot(end[1]) - 40.).abs() < 1e-6, "{end:?}");
}

/// Text frames side by side in one text object stay apart, lines of one frame together,
/// and what a fallback font has no Unicode for comes from the plain text.
#[test]
fn text_frames_stay_apart_and_keep_their_characters() {
    let content = "/OC /MC0 BDC BT 0.8 0 0 rg /L 1 Tf 24 0 0 24 0 200 Tm (Hello )Tj \
        /F 1 Tf 2.5 0 Td <0B46077A>Tj /L 1 Tf ( 0)Tj \
        0 0.8 0 rg -2.5 -1.667 Td (Below)Tj \
        0 0 0 rg 14 0 0 14 300 138 Tm (Area text )Tj 0 -1.2 Td (wraps here)Tj ET EMC";
    let plain = "Hello 你好 0BelowArea text wraps here";
    let bytes = pdf([500, 300], content);
    let doc = read_clipboard(&bytes, None, Some(plain)).unwrap();
    assert!(doc.doc.warnings.is_empty(), "{:?}", doc.doc.warnings);
    let art = layers_in(&doc, [500., 300.]).unwrap();
    let texts: Vec<&str> = art.layers.iter().map(text).collect();
    assert_eq!(texts, ["Area text \rwraps here", "Below", "Hello 你好 0"]);
    assert_eq!(position(&art.layers[2]), [0., 100.]);
    // Another text than the PDF's changes nothing.
    let doc = read_clipboard(&bytes, None, Some("Something else")).unwrap();
    let art = layers_in(&doc, [500., 300.]).unwrap();
    assert!(text(&art.layers[2]).contains('\u{FFFD}'));
    assert_eq!(doc.doc.warnings.len(), 1);
}

/// Very many objects are one shape layer for each Illustrator layer.
#[test]
fn a_drawing_of_very_many_objects_is_one_layer() {
    let one = |i: usize| format!("{} {} 2 2 re f ", i % 40 * 4, i / 40 * 4);
    let many = |n: usize| format!("/OC /MC0 BDC {} EMC", (0..n).map(one).collect::<String>());
    for (n, layers) in [(100, 100), (101, 1)] {
        let doc = read_clipboard(&pdf([200, 100], &many(n)), None, None).unwrap();
        let art = layers_in(&doc, [200., 100.]).unwrap();
        assert_eq!(art.layers.len(), layers, "{n} objects");
        let shapes: usize = art
            .layers
            .iter()
            .map(|l| l.children[0].children.len())
            .sum();
        assert_eq!(shapes, n);
    }
}

#[test]
fn what_is_no_pdf_is_an_error() {
    assert!(read_clipboard(b"plain text", None, None).is_err());
    assert!(read_clipboard(b"%PDF-1.6 cut off", None, None).is_err());
}

/// Illustrator's own data for the page of `named_groups`, as Illustrator 30 writes them but not
/// packed: two artboards side by side (what is said of one comes in any order), a layer with a
/// guide, a group, a clip group and a text.
const NATIVE: &str = "%!PS-Adobe-3.0\r%%BeginSetup\r\
    %_100 -100 /RealPointRelToROrigin\r%_ (PositionPoint2) ,\r%_0 0 /RealPointRelToROrigin\r\
    %_ (PositionPoint1) ,\r%_(Page) /UnicodeString (Name) ,\r%_0 /Bool (IsArtboardLocked) ,\r\
    %_; ,\r%_; (ArtboardArray) ,\r\
    %_0 /Bool (IsArtboardLocked) ,\r%_400 -200 /RealPointRelToROrigin\r%_ (PositionPoint2) ,\r\
    %_0 0 /RealPointRelToROrigin\r%_ (PositionPoint1) ,\r%_(Poster) /UnicodeString (Name) ,\r\
    %_; ,\r%_900 -200 /RealPointRelToROrigin\r%_ (PositionPoint2) ,\r\
    %_500 0 /RealPointRelToROrigin\r%_ (PositionPoint1) ,\r%_(Badge) /UnicodeString (Name) ,\r\
    %_0 /Bool (IsArtboardLocked) ,\r%_; ,\r%_; (ArtboardArray) ,\r%%EndSetup\r\
    %AI5_BeginLayer\r1 1 1 1 0 0 1 0 79 128 255 0 50 0 Lb\r(图层 1) Ln\r0 AE\r\
    %_/ArtDictionary :\r%_/XMLUID : (图层_1) ; (AI10_ArtUID) ,\r%_;\r%_\r\
    60 0 m\r60 -300 L\r(B) *\r\
    0 Ae\ru\r0 1 0 0 0 Xy\r100 -90 m\r100 -50 L\r140 -50 L\r140 -90 L\r100 -90 L\rf\r\
    %_/ArtDictionary :\r%_/XMLUID : (Left_x5F_side) ; (AI10_ArtUID) ,\r%_;\r%_\r\
    160 -90 m\r160 -50 L\r200 -50 L\r200 -90 L\r160 -90 L\rf\rU\r%_/ArtDictionary :\r\
    %_/XMLUID : (Two_squares_00000118396743490074816390000011919602266023310500_) ; \
    (AI10_ArtUID) ,\r%_;\r%_\r0 0.5 0 2 0 Xy\r\
    q\r590 -100 m\r590 -40 L\r650 -40 L\r650 -100 L\r590 -100 L\rf\r\
    600 -90 m\r600 -50 L\r640 -50 L\r640 -90 L\r600 -90 L\rh\rW\rn\rQ\r9 () XW\r\
    /AI11Text :\r0 /FreeUndo ,\r0 /StoryIndex ,\r;\r\r0 0 Xd\rLB\r%AI5_EndLayer--\r%%Trailer\r";

/// Names, groups and artboards come from Illustrator's own data; the look stays the PDF's.
#[test]
fn groups_names_and_artboards_are_illustrators() {
    // The page's corner is at (100, -50) of the document.
    let content = "/OC /MC0 BDC q /Half gs /G Do Q \
        q 500 0 40 40 re W n 0 1 0 rg 490 -10 60 60 re f Q \
        BT 0 0 0 rg /L 1 Tf 10 0 0 10 520 20 Tm (Hi)Tj ET EMC";
    let group = "1 0 0 rg 0 0 40 40 re f 0 0 1 rg 60 0 40 40 re f";
    let pdf = pdf_with([540, 40], content, group);
    let copied = read_clipboard(&pdf, Some(NATIVE.as_bytes()), None).unwrap();
    assert_eq!(copied.boards.len(), 2);
    // A comp of the artboards' shape, twice as large: everything where it was on its own.
    let art = layers_in(&copied, [800., 400.]).unwrap();
    let names: Vec<_> = art
        .layers
        .iter()
        .map(|l| value(l, "name").clone())
        .collect();
    let name = |n: &str| Value::String(n.into());
    assert_eq!(names, [name("Hi"), name("图层 1"), name("Two squares")]);
    let [text, clipped, squares] = art.layers.as_slice() else {
        unreachable!()
    };
    let twice = Value::Vec3([200., 200., 100.]);
    assert_eq!(position(squares), [300., 140.]);
    assert_eq!(value(squares, "transform:scale"), &twice);
    assert_eq!(position(clipped), [240., 140.]);
    assert_eq!(position(text), [(620. - 500.) * 2., 70. * 2.]);
    let group = &squares.children[0].children[0];
    assert_eq!(value(group, "name"), &name("Two squares"));
    assert_eq!(value(group, "transform:opacity"), &Value::Float(50.));
    let inside: Vec<_> = (group.children[0].children.iter())
        .map(|c| value(c, "name").clone())
        .collect();
    assert_eq!(inside, [name("Group 1"), name("Left_side")]);
    // In a comp of another shape: as large as it is, around the middle.
    let art = layers_in(&copied, [1000., 1000.]).unwrap();
    assert_eq!(position(&art.layers[2]), [230. + 50., 480. + 20.]);
    // Data of another document change nothing.
    let other = NATIVE.replace("40 L", "41 L").replace("-90 m", "-93 m");
    let copied = read_clipboard(&pdf, Some(other.as_bytes()), None).unwrap();
    assert!(copied.boards.is_empty());
    assert_eq!(layers_in(&copied, [800., 400.]).unwrap().layers.len(), 3);
}

/// A layer of Illustrator's own data that draws `art`; `setup` is before it.
fn native(setup: &str, art: &str) -> String {
    format!(
        "%!PS-Adobe-3.0\r%%BeginSetup\r{setup}\r%%EndSetup\r%AI5_BeginLayer\r\
         1 1 1 1 0 0 1 0 79 128 255 0 50 0 Lb\r(Art) Ln\r0 A\r0 Xw\r{art}\rLB\r\
         %AI5_EndLayer--\r%%Trailer\r"
    )
    .replace('|', "\r")
}

const SQUARE: &str = "0 0 m|0 100 L|100 100 L|100 0 L|0 0 L";

fn paths(copied: &Copied) -> Vec<&AiPath> {
    fn all<'a>(items: &'a [AiItem], out: &mut Vec<&'a AiPath>) {
        for item in items.iter().rev() {
            match item {
                AiItem::Group(g) => all(&g.items, out),
                AiItem::Path(p) => out.push(p),
                AiItem::Text(_) | AiItem::Image(_) => {}
            }
        }
    }
    let mut out = Vec::new();
    for layer in &copied.doc.artboards[0].layers {
        all(&layer.items, &mut out);
    }
    out
}

/// Illustrator's own data alone say how fills, strokes and dashes look; lowest object first.
#[test]
fn paths_are_painted_as_illustrator_says() {
    let art = format!(
        "0 1 1 0 1 0 0 Xa|1 0.5 0 0 0 Xy|0 J 0 j 1 w 10 M []0 d|0 XR|{SQUARE}|f|\
         0 0 0 1 0 0 1 XA|0 1 0 0 0 Xy|1 J 1 j 4 w [6 3 ]2 d|1 XR|{SQUARE}|b|\
         0 0 0 0 0 1 0 (Mine) 0.25 1 Xk|0 0 m|50 0 50 50 100 50 C|100 80 0 80 V|S"
    );
    let copied = read_native(native("", &art).as_bytes()).unwrap();
    let drawn = paths(&copied);
    let [red, both, open] = drawn.as_slice() else {
        panic!("{drawn:?}")
    };
    assert_eq!((red.opacity, red.blend), (0.5, BlendMode::Multiply));
    assert_eq!(red.paints[0].brush, Brush::Solid([1., 0., 0., 1.]));
    assert_eq!(both.opacity, 1.0);
    // Its layer has them, to blend with the layers below.
    let layers = layers_in(&copied, [100.0, 100.0]).unwrap().layers;
    let lowest = layers.last().unwrap();
    assert_eq!(value(lowest, "blend_mode"), &Value::Enum("multiply".into()));
    assert_eq!(value(lowest, "transform:opacity"), &Value::Float(50.0));
    let PaintKind::Stroke(line) = &both.paints[0].kind else {
        panic!("{both:?}")
    };
    assert_eq!(
        (line.width, line.cap, line.join),
        (4.0, LineCap::Round, LineJoin::Round)
    );
    assert_eq!(
        (line.dashes.as_slice(), line.dash_offset),
        (&[6.0, 3.0][..], 2.0)
    );
    assert_eq!(both.paints[0].brush, Brush::Solid([0., 0., 1., 1.]));
    assert_eq!(both.paints[1].kind, PaintKind::Fill(FillRule::EvenOdd));
    assert!(both.subpaths[0].closed && both.subpaths[0].vertices.len() == 4);
    assert_eq!(open.paints.len(), 1);
    let line = &open.subpaths[0];
    assert!(!line.closed);
    // y is down, and the page starts where the artwork does, its stroke included.
    let first = line.vertices[0];
    assert_eq!(first, [2.0, 102.0]);
    assert_eq!(line.out_tangents[0], [50.0, 0.0]);
    assert_eq!(line.in_tangents[1], [-50.0, 0.0]);
    assert_eq!(
        (line.out_tangents[1], line.in_tangents[2]),
        ([0.0; 2], [100.0, 0.0])
    );
}

/// A spot colour as an RGB document has it, here half of it.
#[test]
fn spot_colors_of_rgb_documents() {
    let art = format!(
        "0.5 0 0.3 0 0.2 0.6 0.4 (My Spot) 0.5 1 Xx|0.5 0 0.3 0 0.2 0.6 0.4 (My Spot) 0 1 XX|\
         {SQUARE}|b"
    );
    let copied = read_native(native("", &art).as_bytes()).unwrap();
    let [both] = paths(&copied)[..] else {
        panic!("{copied:?}")
    };
    assert_eq!(both.paints[0].brush, Brush::Solid([0.2, 0.6, 0.4, 1.0]));
    assert_eq!(both.paints[1].brush, Brush::Solid([0.6, 0.8, 0.7, 1.0]));
    // The registration colour is black.
    let art = format!("1 1 1 1 ([All]) 0 Xs|1 1 1 1 ([All]) 0.5 XS|{SQUARE}|b");
    let copied = read_native(native("", &art).as_bytes()).unwrap();
    let paints = &paths(&copied)[0].paints;
    assert_eq!(paints[0].brush, Brush::Solid([0.5, 0.5, 0.5, 1.0]));
    assert_eq!(paints[1].brush, Brush::Solid([0.0, 0.0, 0.0, 1.0]));
}

/// Gradients: of a list in the setup, laid on by a matrix, with opacity and midpoints; on
/// strokes too.
#[test]
fn gradients_are_laid_as_illustrator_says() {
    let list = "%AI5_BeginGradient: (Fade)|(Fade) 0 2 Bd|[|0 0 0 0 1 0 0 2 1 6 25 0 %_BS|\
        %_0 0 0 0 1 0 0 2 1 6 25 0 Bs|0 0 0 0 0 0 1 2 0 6 50 100 %_BS|BD|%AI5_EndGradient|\
        %AI5_BeginGradient: (Ball)|(Ball) 1 2 Bd|[|1 0 1 6 50 0 %_BS|0 0 1 6 50 100 %_BS|BD|\
        %AI5_EndGradient";
    // (Each piece between two colours has a place too.)
    let art = format!(
        "{SQUARE}|Bb|1 (Fade) 0 0 0 1 1 0 0 1 0 0 1 Bg|100 0 0 -100 0 50 Xm|\
         9000 0 0 -100 -9000 50 Bc|40 0 0 -100 0 50 Bm|60 0 0 -100 40 50 Bm|\
         9000 0 0 -100 100 50 Bc|f|0 BB|\
         8 w|{SQUARE}|1 Bb|1 (Ball) 0 0 0 1 1 0 0 1 0 0 1 Bg|0 0 0 0 Bh|60 0 0 -30 50 50 Bm|s|2 BB|\
         0 0 0 0 0 1 0 Xa|{SQUARE}|f"
    );
    let copied = read_native(native(list, &art).as_bytes()).unwrap();
    let drawn = paths(&copied);
    let [faded, ring, plain] = drawn.as_slice() else {
        panic!("{drawn:?}")
    };
    let Brush::Gradient(line) = &faded.paints[0].brush else {
        panic!("{faded:?}")
    };
    assert_eq!(line.kind, GradientKind::Linear);
    assert_eq!(
        (line.start, line.end),
        ((4., 54.).into(), (104., 54.).into())
    );
    let (first, last) = (line.stops[0], line.stops[line.stops.len() - 1]);
    assert_eq!(
        (first.color, last.color),
        ([1., 0., 0., 1.], [0., 0., 1., 0.])
    );
    // Half and half at a quarter.
    let quarter = line.stops.iter().find(|s| s.offset == 0.25).unwrap();
    assert!(
        quarter
            .color
            .iter()
            .zip([0.5, 0., 0.5, 0.5])
            .all(|(a, b)| (a - b).abs() < 1e-3)
    );
    let (PaintKind::Stroke(_), Brush::Gradient(ball)) =
        (&ring.paints[0].kind, &ring.paints[0].brush)
    else {
        panic!("{ring:?}")
    };
    // An ellipse 60 wide and 30 high.
    let [a, _, _, d, ..] = ball.transform.as_coeffs();
    assert!((d / a - 0.5).abs() < 1e-9);
    assert!((ball.end - ball.start).hypot() * a - 60.0 < 1e-9);
    assert_eq!(plain.paints[0].brush, Brush::Solid([0., 1., 0., 1.]));
}

/// What comes with groups: opacity after the group, compound paths, clips, hidden objects,
/// guides; and a group of effects as what they draw.
#[test]
fn groups_are_read_without_the_pdf() {
    let art = format!(
        "0 0 0 0 1 0 0 Xa|u|0 0.5 0 0 0 Xy|{SQUARE}|f|%_/XMLUID : (In) ; (AI10_ArtUID) ,|U|\
         %_/XMLUID : (Plain) ; (AI10_ArtUID) ,|9 () XW|\
         u|{SQUARE}|f|U|%_/XMLUID : (Half) ; (AI10_ArtUID) ,|0 0.5 0 2 0 Xy|0 0 Xd|6 () XW|\
         u|0 1 0 0 0 Xy|{SQUARE}|f|U|%_/XMLUID : (Fx_0) ; (AI10_ArtUID) ,|0 0 Xd|6 () XW|%_{SQUARE}|%_n|\
         %_/ArtDictionary :|%_/XMLUID : (Fx) ; (AI10_ArtUID) ,|%_;|%_|1 (Anon a) XW|\
         q|{SQUARE}|f|10 10 m|10 20 L|20 20 L|h|W|n|Q|9 () XW|\
         *u|{SQUARE}|b|20 20 m|20 40 L|40 40 L|b|*U|%_/XMLUID : (Ring) ; (AI10_ArtUID) ,|\
         1 Xw|{SQUARE}|f|%_/XMLUID : (Gone) ; (AI10_ArtUID) ,|0 Xw|{SQUARE}|n|%_/XMLUID : (None) ; (AI10_ArtUID) ,|\
         0 500 m|900 500 L|(B) *"
    );
    // (A line of the original path of the group of effects is a comment.)
    let art = art.replace(
        "%_0 0 m|0 100 L|100 100 L|100 0 L|0 0 L",
        "%_0 0 m|%_0 100 L",
    );
    let copied = read_native(native("", &art).as_bytes()).unwrap();
    let items = &copied.doc.artboards[0].layers[0].items;
    let named: Vec<_> = (items.iter().rev())
        .map(|i| match i {
            AiItem::Group(g) => (g.name.as_deref(), g.opacity, g.clip.is_some()),
            AiItem::Path(p) => (p.name.as_deref(), p.opacity, false),
            AiItem::Text(_) | AiItem::Image(_) => unreachable!(),
        })
        .collect();
    assert_eq!(
        named,
        [
            (Some("Plain"), 1.0, false),
            (Some("Half"), 0.5, false),
            (Some("Fx"), 1.0, false),
            (None, 1.0, true),
            (Some("Ring"), 1.0, false),
            (Some("Gone"), 1.0, false),
        ]
    );
    let drawn = paths(&copied);
    assert_eq!(
        (drawn[0].opacity, drawn[0].name.as_deref()),
        (0.5, Some("In"))
    );
    assert_eq!(drawn[4].subpaths.len(), 2);
    assert!(drawn[5].hidden);
    // The guide is no part of the page.
    assert_eq!(
        copied.doc.artboards[0].size,
        [100.5, 100.5].map(|v: f64| v.ceil())
    );
}

/// With anything in them that only the PDF has, the data alone are not enough; they say what.
#[test]
fn what_only_the_pdf_has_is_said() {
    let why = |art: &str| read_native(native("", art).as_bytes()).unwrap_err();
    assert_eq!(why("/AI11Text :|0 /FreeUndo ,|;"), "a text");
    assert_eq!(why("/SymbolInstance :|(Star)  /SymbolRef ,|;"), "a symbol");
    assert_eq!(why("1 2 Xz|0 0 m|5 5 L|f"), "Xz");
    let masked = |off: u8| {
        format!(
            "0 0 m|5 0 L|5 5 L|f|%_/ArtDictionary :|%_/Mask :|%_0 /Bool (Clipping) ,|\
             %_1 /Bool (Inverted) ,|%_{off} /Bool (Disabled) ,|%_X=|%_0 0 m|%_5 5 L|%_f|%_X+|\
             %_ (Art) ,|%_; (AI9_Mask) ,|%_;"
        )
    };
    assert_eq!(why(&masked(0)), "an opacity mask");
    read_native(native("", &masked(1)).as_bytes()).unwrap();
    // The PDF would lose an image.
    let image = "%AI5_BeginRaster|() 1 XG|[ 1 0 0 1 0 0 ] 0 0 1 1 1 1 8 3 1 0|%%BeginData: 6|XI|000\
        |%%EndData|XH|%AI5_EndRaster|N";
    let both = read_native(native("", &format!("{image}|{}", masked(0))).as_bytes()).unwrap();
    assert_eq!(both.doc.artboards[0].layers[0].items.len(), 2);
    assert!(both.doc.warnings.iter().any(|w| w.contains("opacity mask")));
    assert_eq!(read_native(b"%PDF-1.6").unwrap_err(), "another format");
    // CMYK without the document's profile is as prints usually look, not the cyan of a screen.
    let cmyk = native("%AI9_ColorModel: 2", "1 0 0 0 k|0 0 m|5 5 L|f");
    let copied = read_native(cmyk.as_bytes()).unwrap();
    let Brush::Solid([r, g, b, _]) = paths(&copied)[0].paints[0].brush else {
        panic!("{:?}", copied.doc)
    };
    assert!(
        r < 0.05 && (0.55..0.7).contains(&g) && b > 0.85,
        "{r} {g} {b}"
    );
}

/// The panel's settings: the artboard as large as goes into the comp, or as it is; groups taken
/// apart.
#[test]
fn artwork_is_placed_as_the_panel_says() {
    let boards = "%_200 -100 /RealPointRelToROrigin|%_ (PositionPoint2) ,|%_0 0 /RealPointRelToROrigin|\
        %_ (PositionPoint1) ,|%_(A) /UnicodeString (Name) ,|%_0 /Bool (IsArtboardLocked) ,|%_; ,|\
        %_; (ArtboardArray) ,";
    let art = "0 0 0 0 1 0 0 Xa|u|0 -20 m|0 0 L|20 0 L|20 -20 L|f|180 -100 m|180 -80 L|200 -80 L|\
        200 -100 L|f|U|9 () XW";
    let copied = read_native(native(boards, art).as_bytes()).unwrap();
    assert_eq!(copied.board_size(), Some([200.0, 100.0]));
    let place = |fit, flat| {
        let placing = Placing {
            fit,
            flat,
            ..Placing::default()
        };
        let art = artwork_layers(&copied, [800.0, 800.0], &placing).unwrap();
        art.layers.iter().map(position).collect::<Vec<_>>()
    };
    assert_eq!(place(Fit::Whole, false), [[400.0, 400.0]]);
    assert_eq!(place(Fit::Whole, true), [[760.0, 560.0], [40.0, 240.0]]);
    assert_eq!(place(Fit::Corner, true), [[190.0, 90.0], [10.0, 10.0]]);
    // The artboard as a comp of its own: its name and size, as large as goes into the comp.
    let board = |fit| {
        let placing = Placing {
            fit,
            board: true,
            ..Placing::default()
        };
        let art = artwork_layers(&copied, [800.0, 600.0], &placing).unwrap();
        let ([layer], [(shows, comp)]) = (&art.layers[..], &art.comps[..]) else {
            panic!("{art:?}")
        };
        assert_eq!(
            (&layer.name, &*comp.name, comp.size),
            (shows, "A", [200, 100])
        );
        assert_eq!(comp.artwork.layers.len(), 1);
        assert_eq!(position(&comp.artwork.layers[0]), [100.0, 50.0]);
        (position(layer), value(layer, "transform:scale").clone())
    };
    let scaled = |by| Value::Vec3([by, by, 100.0]);
    assert_eq!(board(Fit::Whole), ([400.0, 300.0], scaled(400.0)));
    assert_eq!(board(Fit::Corner), ([100.0, 50.0], scaled(100.0)));
}

/// Bytes in the lines of a comment, as Illustrator packs its texts.
fn ascii85(data: &[u8]) -> String {
    let mut out = String::from("%");
    for part in data.chunks(4) {
        let mut four = [0; 4];
        four[..part.len()].copy_from_slice(part);
        let mut v = u32::from_be_bytes(four);
        let mut five = [0; 5];
        for c in five.iter_mut().rev() {
            *c = b'!' + (v % 85) as u8;
            v /= 85;
        }
        out.extend(five[..=part.len()].iter().map(|c| char::from(*c)));
        if out.len() % 61 > 55 {
            out += "\r%";
        }
    }
    out + "~>"
}

/// Texts come from the engine data that all of them are in: fonts and colours of each run, a
/// turned point text and a box; how it looks comes after the object.
#[test]
fn texts_are_read_without_the_pdf() {
    let utf16 = |s: &str| {
        let mut out = vec![b'(', 0xFE, 0xFF];
        for b in s.encode_utf16().flat_map(u16::to_be_bytes) {
            if matches!(b, b'(' | b')' | b'\\') {
                out.push(b'\\');
            }
            out.push(b);
        }
        out.push(b')');
        out
    };
    let mut data = Vec::new();
    let mut add = |text: &str| {
        // `{…}`: a string of the engine's.
        for (i, part) in text.split(['{', '}']).enumerate() {
            match i % 2 {
                0 => data.extend_from_slice(part.as_bytes()),
                _ => data.extend(utf16(part)),
            }
        }
    };
    add(
        " /0 << /1 << /0 [ << /0 << /0 << /0 {ArialMT} >> >> >> << /0 << /0 << /0 {Georgia} >> >> >> ] >>",
    );
    add(" /5 << /0 [ << /0 << /6 << /0 0 /1 12.0 /6 1.0 /7 1.0 >> >> >> ] >>");
    add(" /6 << /0 [ << /0 << /5 << /0 0 >> >> >> ] >>");
    // The first: 90° against the clock about (30, 40) of the ruler, from (1000, 2000).
    add(
        " /8 << /0 [ << /0 << /0 [ 1000.0 2000.0 ] /2 << /2 [ 0.0 -1.0 1.0 0.0 -970.0 3040.0 ] >> >> >>",
    );
    add(
        " << /0 << /1 << /0 [ 1100.0 2050.0 1300.0 2050.0 1300.0 2150.0 1100.0 2150.0 ] >> /2 << /0 1 >> >> >>",
    );
    // Along two straight lines, from the middle of the first on; and one that leans.
    add(
        " << /0 << /1 << /0 [ 1000.0 2100.0 1010.0 2100.0 1090.0 2100.0 1100.0 2100.0 1100.0 2100.0 1100.0 2130.0 1100.0 2170.0 1100.0 2200.0 ] >> /2 << /0 2 /6 [ 0.5 2.0 ] /11 << /6 false >> >> >> >>",
    );
    add(" << /0 << /0 [ 1200.0 2300.0 ] /2 << /2 [ 2.0 0.0 -1.0 1.0 0.0 0.0 ] >> >> >> ] >> >>");
    add(" /1 << /1 [ << /0 << /0 {Up(1)\r} >> /1 << /0 [ << /0 0 >> ] >> >>");
    add(" << /0 << /0 {In a box\r} /5 << /0 [ << /0 << /0 << /5 << /0 2 >> >> >> /1 9 >> ] >>");
    add(
        " /6 << /0 [ << /0 << /0 << /5 0 /6 << /0 1 /1 20.0 /53 << /0 << /0 1 /1 [ 1.0 0.0 0.5 1.0 ] >> >> >> >> >> /1 3 >>",
    );
    add(
        " << /0 << /0 << /5 0 /6 << /53 << /0 << /0 0 /1 [ 1.0 .25 ] >> >> >> >> >> /1 6 >> ] >> >>",
    );
    add(" /1 << /0 [ << /0 1 >> ] >> >>");
    add(" << /0 << /0 {Along\r} >> /1 << /0 [ << /0 2 >> ] >> >>");
    // (Without a fill.)
    add(
        " << /0 << /0 {Lean\r} /6 << /0 [ << /0 << /0 << /5 0 /6 << /56 false >> >> >> /1 5 >> ] >>",
    );
    add(" >> /1 << /0 [ << /0 3 >> ] >> >> ] >>");
    let setup = format!(
        "%_/AI11TextDocument : /ASCII85Decode ,|{}|1000 2000 /RulerOrigin ,",
        ascii85(&data)
    );
    // Brushes can have images, which come before.
    let brush = "%AI5_BeginRaster|() 1 XG|[ 1 0 0 1 0 0 ] 0 0 1 1 1 1 8 1 0 0|%%BeginData: 4|\
        XI|0%%EndData|XH|%AI5_EndRaster|N";
    let setup = format!("{brush}|{setup}");
    // What an effect drew has its texts in a list of its own.
    let find = |what: &[u8]| data.windows(what.len()).position(|w| w == what).unwrap();
    let at = find(&utf16("Up(1)\r"));
    let mut drawn = data.clone();
    drawn[at + 4] = b'O';
    let both = format!(
        "{setup}|/AI11UndoFreeTextDocument : /ASCII85Decode ,|{}",
        ascii85(&drawn)
    );
    let shown = |setup: &str| {
        let art = "/AI11Text :|1 /FreeUndo ,|0 /FrameIndex ,|0 /StoryIndex ,|;|0 () XW";
        read_native(native(setup, art).as_bytes())
    };
    let copied = shown(&both).unwrap();
    let AiItem::Text(text) = &copied.doc.artboards[0].layers[0].items[0] else {
        panic!("{copied:?}")
    };
    assert_eq!(text.text, "Op(1)");
    assert_eq!(shown(&setup).unwrap_err(), "a text");
    let art = "/AI11Text :|0 /FreeUndo ,|0 /FrameIndex ,|0 /StoryIndex ,|;|\
        %_/XMLUID : (Up) ; (AI10_ArtUID) ,|1 0.5 0 0 0 Xy|0 0 Xd|0 () XW|\
        /AI11Text :|0 /FreeUndo ,|0 /FrameIndex ,|1 /StoryIndex ,|/Art :|X=|0 0 m|5 5 L|n|X+|\
        ; /ConfiningPath ,|;|%_/XMLUID : (Box) ; (AI10_ArtUID) ,|0 () XW|\
        /AI11Text :|2 /StoryIndex ,|;|0 () XW|/AI11Text :|3 /StoryIndex ,|;|0 () XW|0 1 0 0 0 Xy|-10 10 m|-10 5 L|f";
    let copied = read_native(native(&setup, art).as_bytes()).unwrap();
    let art = layers_in(&copied, [500.0, 500.0]).unwrap();
    let [_, lean, along, boxed, up] = art.layers.as_slice() else {
        panic!("{:?}", art.layers)
    };
    let document = |l: &PrimTree| match value(l, "text:source") {
        Value::TextDocument(d) => (**d).clone(),
        other => panic!("{other:?}"),
    };
    let inside = |l: &PrimTree, folder: &str| {
        let folder = l.children.iter().find(|c| c.name == folder);
        folder.unwrap().children[0].clone()
    };
    let path = inside(along, "masks");
    assert_eq!(value(&path, "mode"), &Value::Enum("none".into()));
    let Value::Bezier(line) = value(&path, "path") else {
        panic!("{path:?}")
    };
    assert_eq!(line.vertices, [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0]]);
    assert!(!line.closed);
    assert_eq!(value(along, "text:first_margin"), &Value::Float(50.0));
    let Value::PrimRef(mask) = value(along, "text:path") else {
        panic!("{along:?}")
    };
    assert!(mask.to_string().ends_with("/masks/Path"), "{mask}");
    assert_eq!(
        value(lean, "transform:scale"),
        &Value::Vec3([200.0, 100.0, 100.0])
    );
    let slant = inside(lean, "animators");
    assert_eq!(value(&slant, "animator:skew"), &Value::Float(26.565));
    let first = document(up);
    assert_eq!(
        (first.text.as_str(), first.style.font.as_str()),
        ("Up(1)", "ArialMT")
    );
    assert_eq!(value(up, "name"), &Value::String("Up".into()));
    assert_eq!(value(up, "transform:rotation"), &Value::Float(-90.0));
    assert_eq!(value(up, "transform:opacity"), &Value::Float(50.0));
    assert_eq!(value(up, "blend_mode"), &Value::Enum("multiply".into()));
    let second = document(boxed);
    assert_eq!(second.box_size, Some([200.0, 100.0]));
    assert_eq!(second.box_position, Some([-100.0, -50.0]));
    assert_eq!(
        (second.style.font.as_str(), second.style.font_size),
        ("Georgia", 20.0)
    );
    assert_eq!(second.style.fill_color, [0.0, 0.5, 1.0, 1.0]);
    assert_eq!(second.paragraph.justification, "center");
    assert_eq!((second.runs.len(), second.runs[0].start), (1, 3));
    assert_eq!(second.runs[0].style.fill_color, [0.25, 0.25, 0.25, 1.0]);
    // From the ruler's origin: (30, 40) and the middle of the box, (200, 100).
    let ([ax, ay], [bx, by]) = (position(up), position(boxed));
    assert_eq!([bx - ax, by - ay], [170.0, 60.0]);
    // One that clips is what its group is seen through: white, and still a text.
    let art = "q|0 0 m|0 50 L|50 50 L|f|H|/AI11Text :|3 /StoryIndex ,|;|0 () XW|Q|\
        %_/XMLUID : (Cut) ; (AI10_ArtUID) ,|9 () XW";
    let copied = read_native(native(&setup, art).as_bytes()).unwrap();
    let AiItem::Group(cut) = &copied.doc.artboards[0].layers[0].items[0] else {
        panic!("{copied:?}")
    };
    let mask = cut.mask.as_ref().unwrap();
    let [AiItem::Text(text)] = &mask.items[..] else {
        panic!("{mask:?}")
    };
    assert_eq!((cut.name.as_deref(), mask.inverted), (Some("Cut"), false));
    let style = &text.document.as_ref().unwrap().style;
    assert_eq!((text.text.as_str(), style.fill_color), ("Lean", [1.0; 4]));
    // In a symbol they are where it was drawn, beside its paths: an instance that is where that
    // was shows the same.
    for n in 0..4 {
        let text = format!("/AI11Text :|{n} /StoryIndex ,|;|0 () XW");
        let symbol = format!("{setup}|%AI14_BeginSymbol|(Note)|0 A|0 Xw|{text}|%AI10_EndSymbol");
        let art = format!(
            "{text}|/SymbolInstance :|(Note)  /SymbolRef ,|1 0 0 -1 -1000 2000 /RTransformMatrix|,|;"
        );
        let copied = read_native(native(&symbol, &art).as_bytes()).unwrap();
        let [AiItem::Group(note), AiItem::Text(direct)] =
            &copied.doc.artboards[0].layers[0].items[..]
        else {
            panic!("{copied:?}")
        };
        let [AiItem::Text(shown)] = &note.items[..] else {
            panic!("{note:?}")
        };
        assert_eq!(shown, direct, "{n}");
    }
}

/// Images: pixels between the lines, whatever is in them; a linked file; and in a clip group.
#[test]
fn images_are_read_without_the_pdf() {
    let head = |m: &str, size: &str, format: &str| {
        format!(
            "%AI5_File:|%AI5_BeginRaster|(/a/Photo.png) 1 XG|/DeviceRGB XN|[ {m} ] {size} 0 Xh|\
             [ {m} ] 0 0 {size} {size} {format} 1 17 1 0 4 4 0 0|%%BeginData: "
        )
    };
    // Two images of 4 × 2 whose pixels have the words that end one.
    let mut data = Vec::new();
    let text = |data: &mut Vec<u8>, t: &str| {
        data.extend_from_slice(t.replace('|', "\r").as_bytes());
    };
    let start = native("", "");
    let (before, after) = start.split_at(start.find("\rLB").unwrap() + 1);
    text(&mut data, before);
    text(&mut data, "1 0.5 0 2 0 Xy|");
    text(&mut data, &head("10 0 0 10 100 -50", "4 2", "8 3"));
    let mut colors = b"\r%AI5_EndRaster\r%%EndDat".to_vec();
    colors.truncate(24);
    assert_eq!(colors.len(), 24);
    text(&mut data, "27\rXI\n");
    data.extend_from_slice(&colors);
    data.extend_from_slice(&[0, 32, 64, 96, 128, 160, 192, 255]);
    text(
        &mut data,
        "|%%EndData|%AI5_EndRaster|N|%_/XMLUID : (Cat) ; (AI10_ArtUID) ,|q|",
    );
    text(&mut data, "0 1 0 0 0 Xy|");
    text(&mut data, &head("0 10 -10 0 200 -100", "4 2", "8 1"));
    text(&mut data, "11\rXI\n");
    data.extend_from_slice(&[7; 8]);
    text(
        &mut data,
        "|%%EndData|%AI5_EndRaster|N|190 -100 m|190 -60 L|200 -60 L|h|W|n|Q|9 () XW|",
    );
    // As it is written on the computer that copied it.
    let (written, file) = match cfg!(windows) {
        true => (
            r"C:\\pictures\\Linked \(one\).jpg",
            r"C:\pictures\Linked (one).jpg",
        ),
        false => (
            r"/pictures/Linked \(one\).jpg",
            "/pictures/Linked (one).jpg",
        ),
    };
    text(
        &mut data,
        &format!(
            "%AI5_BeginPlace|%%FileType: 1|[0.5 0 0 -0.5 -450 940] 1000 2000 1040 2020 3 4 0|\
             ({written})`|%%IncludeFile:{file}|\u{1}\u{2}|%AI5_EndPlace|9 () XW|"
        ),
    );
    text(&mut data, after);
    let copied = read_native(&data).unwrap();
    let art = layers_in(&copied, [500.0, 500.0]).unwrap();
    let names: Vec<_> = art.images.iter().map(|(l, _)| l.as_str()).collect();
    assert_eq!(names, ["Linked__one_", "Photo", "Cat"]);
    let [linked, turned, cat] = [0, 1, 2].map(|i| &art.images[i].1);
    assert_eq!(cat.size, [4, 2]);
    let pixels = cat.pixels.as_ref().unwrap();
    assert_eq!(
        pixels[..8],
        [
            colors[0], colors[1], colors[2], 0, colors[3], colors[4], colors[5], 32
        ]
    );
    assert_eq!(pixels[31], 255);
    assert_eq!(turned.pixels.as_ref().unwrap()[..4], [7, 7, 7, 255]);
    assert_eq!(linked.file.as_deref(), Some(std::path::Path::new(file)));
    let [linked, turned, cat] = art.layers.as_slice() else {
        panic!("{:?}", art.layers)
    };
    assert_eq!(value(cat, "transform:opacity"), &Value::Float(50.0));
    assert_eq!(value(cat, "blend_mode"), &Value::Enum("multiply".into()));
    assert_eq!(
        value(cat, "transform:scale"),
        &Value::Vec3([1000.0, 1000.0, 100.0])
    );
    assert_eq!(value(turned, "transform:rotation"), &Value::Float(-90.0));
    // 40 × 20 at (100, 50), 20 × 40 left of and above (200, 100), 20 × 10 at (50, 60).
    let at = [cat, turned, linked].map(position);
    let from_cat = |p: [f64; 2]| [p[0] - at[0][0], p[1] - at[0][1]];
    assert_eq!(from_cat(at[1]), [210.0 - 120.0, 80.0 - 60.0]);
    assert_eq!(from_cat(at[2]), [60.0 - 120.0, 65.0 - 60.0]);
    // The clip is in the image's own pixels: (190, 100) is the middle of its first row's end.
    let mask = &turned.children[0].children[0];
    let Value::Bezier(path) = value(mask, "path") else {
        panic!("{mask:?}")
    };
    let near = |a: [f64; 2], b: [f64; 2]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9);
    assert!(near(path.vertices[0], [0.0, -1.0]), "{path:?}");
    assert!(near(path.vertices[2], [4.0, 0.0]), "{path:?}");
}

/// What is filled with a pattern is an image of it, cut to its shape, as many times side by
/// side as there is room for, from the corner of the page on.
#[test]
fn patterns_are_images_of_their_piece() {
    let piece = "%AI3_BeginPattern: (Bars)|(Bars) 10 20 30 50|%_0 0 0 0 1 0 0 Xa|\
        %_10 20 m|%_20 20 L|%_20 50 L|%_10 50 L|%_h|%_f|\
        %_/ArtDictionary :|%_/XMLUID : (a) ; (AI10_ArtUID) ,|%_/Dictionary : /More :|%_;|%_;|%_|E|\
        %AI3_EndPattern";
    let square = "0 0 m|100 0 L|100 100 L|0 100 L|0 0 L|";
    // With what Illustrator notes of a rectangle that is still one.
    let live = "%_/Dictionary :|%_(ai::Rectangle) /UnicodeString (ai::LiveShape::HandlerName) ,|\
        %_/Dictionary :|%_0 /Real (ai::Rectangle::Angle) ,|%_; (ai::LiveShape::Params) ,|\
        %_; (ai::LiveShape) ,|%_/Dictionary : /NotRecorded ,|%_1 0 0 -1 0 16384 /RealMatrix|\
        %_ (CAIGradientTformMatrix) ,|%_; (Adobe_AI9_ArtStyle_Dictionary) ,|%_1 /Int (Kind) ,|";
    let piece = &piece.replace(
        "%_/Dictionary : /More :|",
        &format!("{live}%_/Dictionary : /More :|"),
    );
    // As it is, then turned by 90 degrees.
    for (matrix, down) in [("1 0 0 1 0 0", false), ("0 1 -1 0 0 0", true)] {
        let art = format!(
            "(Bars) 0 0 1 1 0 0 0 0 0 [{matrix}] p|0 0 0 0 0 0 1 XA|4 w|{square}b|\
             %_/XMLUID : (Card) ; (AI10_ArtUID) ,"
        );
        let mut copied = read_native(native(piece, &art).as_bytes()).unwrap();
        assert!(copied.has_patterns() && copied.doc.warnings.is_empty());
        let mut drawn = 0;
        copied.fill_patterns(&mut |alone, size| {
            drawn += 1;
            assert_eq!(size, [40, 60]);
            let [page] = alone.doc.artboards.as_slice() else {
                panic!("{alone:?}")
            };
            let [AiItem::Group(_) | AiItem::Path(_)] = page.layers[0].items.as_slice() else {
                panic!("{page:?}")
            };
            // Its left half is red, the other empty.
            let row = [[255, 0, 0, 255].repeat(20), vec![0; 80]].concat();
            Some(row.repeat(60))
        });
        assert_eq!(drawn, 1);
        assert!(!copied.has_patterns());
        let items = &copied.doc.artboards[0].layers[0].items;
        let [AiItem::Group(card)] = items.as_slice() else {
            panic!("{items:?}")
        };
        assert_eq!(card.name.as_deref(), Some("Card"));
        let [AiItem::Path(line), AiItem::Group(cut)] = card.items.as_slice() else {
            panic!("{card:?}")
        };
        assert_eq!(line.paints.len(), 1);
        assert_eq!(cut.clip.as_ref().map(Vec::len), Some(1));
        let [AiItem::Image(image)] = cut.items.as_slice() else {
            panic!("{cut:?}")
        };
        assert_eq!(image.size, [200, 200]);
        let pixels = image.pixels.as_ref().unwrap();
        let red = |x: usize, y: usize| pixels[(y * 200 + x) * 4 + 3] > 128;
        for at in [3, 10, 17, 43, 83, 163] {
            let (on, off) = match down {
                false => ((at, 77), (at + 20, 77)),
                // From the lower edge up.
                true => ((77, 199 - at), (77, 199 - at - 20)),
            };
            assert!(red(on.0, on.1) && !red(off.0, off.1), "{at} {down}");
        }
    }
    // On a stroke it is cut in the image: the piece is drawn, and then the stroke.
    let art = format!("(Bars) 0 0 1 1 0 0 0 0 0 [1 0 0 1 0 0] P|10 w|{square}s");
    let mut copied = read_native(native(piece, &art).as_bytes()).unwrap();
    let mut sizes = Vec::new();
    copied.fill_patterns(&mut |_, size| {
        sizes.push(size);
        // The left half is all there is.
        let row = [
            [9, 9, 9, 255].repeat(size[0] as usize / 2),
            vec![0; size[0] as usize * 2],
        ];
        Some(row.concat().repeat(size[1] as usize))
    });
    assert_eq!(sizes, [[40, 60], [220, 220]]);
    let [AiItem::Image(image)] = copied.doc.artboards[0].layers[0].items.as_slice() else {
        panic!("{copied:?}")
    };
    let seen: Vec<_> = (0..220)
        .map(|x| image.pixels.as_ref().unwrap()[x * 4 + 3] > 128)
        .collect();
    // The page's edge is 10 pixels in; the first bar begins there.
    assert!(
        seen[13] && seen[27] && !seen[33] && seen[93] && !seen[173],
        "{seen:?}"
    );
    // One that is not there is grey, and said.
    let art = format!("(None) 0 0 1 1 0 0 0 0 0 [1 0 0 1 0 0] p|{square}f");
    let copied = read_native(native(piece, &art).as_bytes()).unwrap();
    assert!(!copied.has_patterns());
    assert_eq!(copied.doc.warnings.len(), 1);
}

#[test]
fn symbols_are_read_without_the_pdf() {
    let symbol = "%AI14_BeginSymbol|(Arrow)|0 A|0 Xw|u|0 0 0 0 1 0 0 Xa|0 1 0 0 0 Xy|2 w|\
        0 0 m|0 10 L|20 0 L|b|U|9 () XW|%AI10_EndSymbol";
    let art = "/SymbolInstance :|(Arrow)  /SymbolRef ,|2 0 0 -2 100 50 /RTransformMatrix|,|;|\
        %_/XMLUID : (Way) ; (AI10_ArtUID) ,|0 0.5 0 2 0 Xy|0 0 Xd|6 () XW";
    let copied = read_native(native(symbol, art).as_bytes()).unwrap();
    let AiItem::Group(way) = &copied.doc.artboards[0].layers[0].items[0] else {
        panic!("{:?}", copied.doc)
    };
    assert_eq!((way.name.as_deref(), way.opacity), (Some("Way"), 0.5));
    let drawn = paths(&copied);
    let PaintKind::Stroke(line) = &drawn[0].paints[0].kind else {
        panic!("{drawn:?}")
    };
    assert_eq!(line.width, 4.0);
    // Its y goes down there: the second point is below the first.
    let points = &drawn[0].subpaths[0].vertices;
    assert_eq!(
        [points[1][0] - points[0][0], points[1][1] - points[0][1]],
        [0.0, 20.0]
    );
    assert_eq!(points[2][0] - points[0][0], 40.0);
}

/// Both colours at the end, as an SVG can have it: the first one is all there is to see. (The data
/// have the last one first.)
#[test]
fn gradients_with_all_colours_in_one_place() {
    let list = "%AI5_BeginGradient: (End)|(End) 0 2 Bd|[|0 0 0 0 1 0 0 2 1 6 50 100 %_BS|\
        0 0 0 0 0 0 1 2 1 6 50 99.995 %_BS|BD|%AI5_EndGradient";
    let art = format!("{SQUARE}|Bb|1 (End) 0 0 0 1 1 0 0 1 0 0 1 Bg|100 0 0 -100 0 50 Xm|f|0 BB");
    let copied = read_native(native(list, &art).as_bytes()).unwrap();
    let Brush::Gradient(g) = &paths(&copied)[0].paints[0].brush else {
        panic!("{:?}", copied.doc)
    };
    let blue: Vec<f32> = g.stops.iter().map(|s| s.color[2]).collect();
    assert_eq!(blue, [1.0, 1.0, 0.0]);
    let at: Vec<f32> = g.stops.iter().map(|s| s.offset).collect();
    assert!(at[0] == 0.0 && at[1] > 0.99 && at[2] == 1.0, "{at:?}");
}

/// The highlight of a round gradient: as far from the middle as the data say, and turned and
/// squeezed with its ellipse; also in a symbol. The numbers are Illustrator's, for a circle of 70
/// with a highlight at (35, -20), made half as high and turned by 30 degrees.
#[test]
fn round_gradients_have_highlights() {
    let list = "%AI5_BeginGradient: (Ball)|(Ball) 1 2 Bd|[|1 0 1 6 50 0 %_BS|0 0 1 6 50 100 %_BS|BD|\
        %AI5_EndGradient";
    let shape = |light: &str| {
        format!(
            "200 20 m|200 160 L|340 160 L|340 20 L|200 20 L|Bb|{light} Bh|1 (Ball) 0 0 0 1 1 0 0 1 0 0 1 Bg|\
             60.621777176857 -35 17.5 30.3108885884285 270 90 Bm|f|0 BB"
        )
    };
    let light = "25.3108874316923 -26.1602523391139 29.7448806762695 0.575875520706177";
    let gradient = |copied: &Copied| match &paths(copied)[0].paints[0].brush {
        Brush::Gradient(g) => g.clone(),
        other => panic!("{other:?}"),
    };
    // Where the first colour is, on the page.
    let focus = |g: &bae_vector::Gradient| {
        let GradientKind::Radial {
            highlight_length,
            highlight_angle,
        } = g.kind
        else {
            panic!("{g:?}")
        };
        let turn = bae_vector::kurbo::Affine::rotate(highlight_angle.to_radians());
        let light = turn * ((g.end - g.start) * (highlight_length / 100.0)).to_point();
        (
            highlight_length,
            g.transform * (g.start + light.to_vec2()) - g.transform * g.start,
        )
    };
    let direct = read_native(native(list, &shape(light)).as_bytes()).unwrap();
    let (length, off) = focus(&gradient(&direct));
    assert!((length - 57.588).abs() < 0.01, "{length}");
    // (The page has y down.)
    assert!(
        (off.x - 25.311).abs() < 0.01 && (off.y - 26.160).abs() < 0.01,
        "{off:?}"
    );
    let without = read_native(native(list, &shape("0 0 0 0")).as_bytes()).unwrap();
    assert_eq!(focus(&gradient(&without)).0, 0.0);
    let symbol = format!(
        "{list}|%_/AI11TextDocument : ,|%_0 0 /RulerOrigin ,|%AI14_BeginSymbol|(Ball)|0 A|0 Xw|{}|\
         %AI10_EndSymbol",
        shape(light)
    );
    let used = "/SymbolInstance :|(Ball)  /SymbolRef ,|2 0 0 -2 0 0 /RTransformMatrix|,|;";
    let shown = read_native(native(&symbol, used).as_bytes()).unwrap();
    let (length, twice) = focus(&gradient(&shown));
    assert!((length - 57.588).abs() < 0.01, "{length}");
    assert!(
        (twice - off * 2.0).hypot() < 0.02,
        "{twice:?}, not twice {off:?}"
    );
}

/// A gradient mesh is an image: a patch with the colours of its corners, where the data have it.
#[test]
fn meshes_are_images() {
    let corner = |rgb: &str, [x, y]: [i32; 2], [nx, ny]: [i32; 2], [bx, by]: [i32; 2]| {
        format!("%_[{rgb} 1 {x} {y} {nx} {ny} 1 {bx} {by} 1] /N X#|")
    };
    let patch = [
        corner("1 0 0", [100, 0], [100, 10], [110, 0]),
        corner("0 1 0", [100, 30], [110, 30], [100, 20]),
        corner("0 0 1", [130, 30], [130, 20], [120, 30]),
        corner("1 1 1", [130, 0], [120, 0], [130, 10]),
    ];
    let mesh = format!(
        "0 0 m|10 0 L|10 -10 L|f|/Mesh X!|%_2 /Version X#|%_/Cartesian /Type X#|%_[1 1] /Size X#|\
         %_/Data X#|%_[0 0] /P X#|%_[0] /R X#|%_/DeviceRGB /CS X#|{}%_/E X#|/End X!|\
         %_/XMLUID : (Sky) ; (AI10_ArtUID) ,|0 0.5 0 0 0 Xy|0 0 Xd|6 () XW",
        patch.concat()
    );
    let copied = read_native(native("", &mesh).as_bytes()).unwrap();
    let [AiItem::Image(sky), AiItem::Path(first)] = &copied.doc.artboards[0].layers[0].items[..]
    else {
        panic!("{:?}", copied.doc)
    };
    assert_eq!((sky.name.as_deref(), sky.opacity), (Some("Sky"), 0.5));
    assert_eq!(sky.size, [60, 60]);
    // Its upper left corner: 100 right of the path's first point, 30 above it.
    let corner = sky.to_board * Point::ZERO;
    let [x, y] = first.subpaths[0].vertices[0];
    assert!(
        (corner - Point::new(x + 100.0, y - 30.0)).hypot() < 1e-9,
        "{corner:?}"
    );
    let pixels = sky.pixels.as_ref().unwrap();
    let at =
        |x: usize, y: usize| -> [u8; 4] { pixels[(y * 60 + x) * 4..][..4].try_into().unwrap() };
    let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 6);
    assert!(near(at(0, 0), [0, 255, 0, 255]), "{:?}", at(0, 0));
    assert!(near(at(59, 0), [0, 0, 255, 255]), "{:?}", at(59, 0));
    assert!(near(at(0, 59), [255, 0, 0, 255]), "{:?}", at(0, 59));
    assert!(near(at(59, 59), [255, 255, 255, 255]), "{:?}", at(59, 59));
    assert!(near(at(30, 30), [128, 128, 128, 255]), "{:?}", at(30, 30));
}

/// A pattern can have pictures. The colour that a graphic style has under it, on the same shape,
/// is drawn with it: what blends in the pattern blends with that.
#[test]
fn patterns_have_pictures_and_a_ground() {
    let piece = "%AI3_BeginPattern: (Photo)|(Photo) 0 0 20 20|%_u|%_%AI5_BeginRaster|%_() 1 XG|\
        %_[ 5 0 0 5 0 20 ] 0 0 2 1 2 1 8 3 1 0|%_%%BeginData: 9|XI|000~~~|%_%%EndData|%_XH|\
        %_%AI5_EndRaster|%_N|%_1 1 0 0 0 Xy|%_0 0 0 0 0 0 1 Xa|%_5 5 m|%_5 15 L|%_15 15 L|%_f|%_U|E|\
        %AI3_EndPattern";
    let pattern = "(Photo) 0 0 1 1 0 0 0 0 0 [1 0 0 1 0 0] p|0 1 0 0 0 Xy";
    let pieces = |under: &str| {
        let art = format!("u|{under}|{pattern}|{SQUARE}|f|U|9 () XW");
        let mut copied = read_native(native(piece, &art).as_bytes()).unwrap();
        let mut found = None;
        copied.fill_patterns(&mut |alone, [w, h]| {
            let items = &alone.doc.artboards[0].layers[0].items;
            let [AiItem::Group(drawing)] = items.as_slice() else {
                panic!("{items:?}")
            };
            found = Some(drawing.items.clone());
            Some(vec![0; (w * h * 4) as usize])
        });
        found.unwrap()
    };
    let items = pieces("0 0 0 0 0 1 0 Xa|50 50 m|60 60 L|f");
    let [AiItem::Path(_), AiItem::Image(photo)] = &items[..] else {
        panic!("{items:?}")
    };
    assert_eq!(photo.pixels.as_ref().unwrap()[..4], [48, 48, 48, 255]);
    let items = pieces(&format!("0 0 0 0 0 1 0 Xa|{SQUARE}|f"));
    let [AiItem::Path(_), AiItem::Image(_), AiItem::Path(ground)] = &items[..] else {
        panic!("{items:?}")
    };
    assert_eq!(ground.paints[0].brush, Brush::Solid([0.0, 1.0, 0.0, 1.0]));
    // Another pattern under it is no colour.
    let items = pieces(&format!("{pattern}|{SQUARE}|f"));
    assert_eq!(items.len(), 2, "{items:?}");
}

/// A symbol can show another one, which the data may have after it; one that is not there, or
/// shows itself, is what the PDF has.
#[test]
fn symbols_can_show_symbols() {
    let ruler = "%_/AI11TextDocument : ,|%_1000 2000 /RulerOrigin ,";
    // Drawn at (-990, 1970) of the canvas, twice as large: 10 to the right, 30 down.
    let outer = "%AI14_BeginSymbol|(Outer)|0 A|0 Xw|u|/SymbolInstance :|(Inner)  /SymbolRef ,|\
        2 0 0 -2 -990 1970 /RTransformMatrix|,|;|0 1 0 0 0 Xy|0 0 Xd|6 () XW|U|9 () XW|\
        %AI10_EndSymbol";
    let inner = "%AI14_BeginSymbol|(Inner)|0 A|0 Xw|0 0 0 0 1 0 0 Xa|0 0 m|0 5 L|20 0 L|f|\
        %AI10_EndSymbol";
    let art = "0 0 0 0 0 1 0 Xa|0 0 m|0 -50 L|60 -50 L|f|\
        /SymbolInstance :|(Outer)  /SymbolRef ,|1 0 0 -1 0 0 /RTransformMatrix|,|;";
    for symbols in [format!("{outer}|{inner}"), format!("{inner}|{outer}")] {
        let copied = read_native(native(&format!("{ruler}|{symbols}"), art).as_bytes()).unwrap();
        let drawn = paths(&copied);
        let shown = drawn
            .iter()
            .find(|p| p.paints[0].brush == Brush::Solid([1.0, 0.0, 0.0, 1.0]));
        assert_eq!(
            shown.unwrap().subpaths[0].vertices,
            [[10.0, 30.0], [10.0, 40.0], [50.0, 30.0]]
        );
    }
    for symbols in [
        outer.to_owned(),
        format!(
            "{outer}|{}",
            outer
                .replace("Inner", "Outer")
                .replacen("Outer", "Inner", 1)
        ),
    ] {
        let copied = read_native(native(&format!("{ruler}|{symbols}"), art).as_bytes());
        assert_eq!(copied.unwrap_err(), "a symbol");
    }
}

/// The gradients in a symbol or a pattern are placed on the canvas, its paths from an origin of
/// their own, y the other way: the gradient runs along the shape, from one corner to the other.
#[test]
fn gradients_in_symbols_and_patterns_are_on_their_shapes() {
    let list = "%AI5_BeginGradient: (Fade)|(Fade) 0 2 Bd|[|0 0 0 0 1 0 0 2 1 6 50 0 %_BS|\
        0 0 0 0 0 0 1 2 0 6 50 100 %_BS|BD|%AI5_EndGradient";
    let ruler = "%_/AI11TextDocument : ,|%_1000 2000 /RulerOrigin ,";
    let shape = |left: f64, [high, x, y]: [f64; 3], c: &str| {
        let right = left + 20.0;
        format!(
            "{c}{left} 20 m|{c}{left} 30 L|{c}{right} 30 L|{c}{right} 20 L|{c}Bb|\
             {c}1 (Fade) 0 0 0 1 1 0 0 1 0 0 1 Bg|{c}20 0 0 {high} {x} {y} Xm|{c}f|{c}0 BB"
        )
    };
    let runs_along = |copied: &Copied| {
        let [path] = paths(copied)[..] else {
            panic!("{:?}", copied.doc)
        };
        let x = path.subpaths[0].vertices.iter().map(|p| p[0]);
        let (left, right) = (
            x.clone().fold(f64::MAX, f64::min),
            x.fold(f64::MIN, f64::max),
        );
        let Brush::Gradient(g) = &path.paints[0].brush else {
            panic!("{path:?}")
        };
        assert_eq!((g.start.x, g.end.x), (left, right));
        let y = path.subpaths[0].vertices.iter().map(|p| p[1]);
        assert_eq!(g.start.y, y.fold(f64::MIN, f64::max));
    };
    let symbol = format!(
        "{list}|{ruler}|%AI14_BeginSymbol|(Arrow)|0 A|0 Xw|u|{}|U|9 () XW|%AI10_EndSymbol",
        shape(-5.0, [-10.0, -1005.0, 1980.0], "")
    );
    let used = "/SymbolInstance :|(Arrow)  /SymbolRef ,|2 0 0 2 100 50 /RTransformMatrix|,|;";
    let copied = read_native(native(&symbol, used).as_bytes()).unwrap();
    runs_along(&copied);
    // Of what is in the layer it is where it says.
    let art = format!("{used}|{}", shape(0.0, [10.0, 0.0, 20.0], ""));
    let both = read_native(native(&symbol, &art).as_bytes()).unwrap();
    let Brush::Gradient(g) = &paths(&both)[1].paints[0].brush else {
        panic!("{:?}", both.doc)
    };
    assert_eq!(g.end.x - g.start.x, 20.0);
    assert_eq!(g.start.x, paths(&both)[1].subpaths[0].vertices[0][0]);
    let pattern = format!(
        "{list}|{ruler}|%AI3_BeginPattern: (Bars)|(Bars) 10 20 30 50|{}|E|%AI3_EndPattern",
        shape(10.0, [-10.0, -990.0, 1980.0], "%_")
    );
    let art = format!("(Bars) 0 0 1 1 0 0 0 0 0 [1 0 0 1 0 0] p|{SQUARE}|f");
    let mut copied = read_native(native(&pattern, &art).as_bytes()).unwrap();
    let mut drawn = 0;
    copied.fill_patterns(&mut |alone, [w, h]| {
        drawn += 1;
        runs_along(alone);
        Some(vec![0; (w * h * 4) as usize])
    });
    assert_eq!(drawn, 1);
}

/// So are its images: those of a shadow in a symbol, too, and of a mask there.
#[test]
fn images_in_symbols_are_on_their_shapes() {
    let image = |c: &str| {
        format!(
            "{c}%AI5_BeginRaster|{c}() 1 XG|{c}[ 5 0 0 10 -1010 2020 ] 0 0 4 4 4 4 8 1 0 0|\
             {c}%%BeginData: 19|XI|0000111122223333|{c}%%EndData|{c}XH|{c}%AI5_EndRaster|{c}N"
        )
    };
    let mask = format!("%_X=|{}|%_X+|%_ (Art) ,|%_; (AI9_Mask) ,|%_;", image("%_"));
    let symbol = format!(
        "%_/AI11TextDocument : ,|%_1000 2000 /RulerOrigin ,|%AI14_BeginSymbol|(Badge)|0 A|0 Xw|u|\
         0 0 0 0 1 0 0 Xa|-10 -20 m|-10 20 L|10 20 L|10 -20 L|f|{}|U|\
         %_/ArtDictionary :|%_/Mask :|{mask}|9 () XW|%AI10_EndSymbol",
        image("")
    );
    let used = |matrix: &str| {
        let used =
            format!("/SymbolInstance :|(Badge)  /SymbolRef ,|{matrix} /RTransformMatrix|,|;");
        read_native(native(&symbol, &used).as_bytes()).unwrap()
    };
    // As symbols are placed, upright, and turned by a quarter.
    for matrix in ["2 0 0 -2 100 50", "0 2 2 0 100 50"] {
        let copied = used(matrix);
        let [AiItem::Group(badge)] = &copied.doc.artboards[0].layers[0].items[..] else {
            panic!("{:?}", copied.doc)
        };
        let [AiItem::Group(drawing)] = &badge.items[..] else {
            panic!("{badge:?}")
        };
        let [AiItem::Image(image), AiItem::Path(shape)] = &drawing.items[..] else {
            panic!("{drawing:?}")
        };
        let mask = drawing.mask.as_ref().or(badge.mask.as_ref()).unwrap();
        let [AiItem::Image(same)] = &mask.items[..] else {
            panic!("{mask:?}")
        };
        assert_eq!(same.to_board, image.to_board);
        // Its first pixel is where the shape has its upper left corner: the first point.
        let first = image.to_board * Point::ZERO;
        let [x, y] = shape.subpaths[0].vertices[0];
        assert!(
            (first - Point::new(x, y)).hypot() < 1e-6,
            "{matrix}: {first:?}, {x} {y}"
        );
        let last = image.to_board * Point::new(4.0, 4.0);
        let [x, y] = shape.subpaths[0].vertices[2];
        assert!(
            (last - Point::new(x, y)).hypot() < 1e-6,
            "{matrix}: {last:?}, {x} {y}"
        );
    }
}

/// Data in which something never ends: what follows would be a part of that, and nobody would know.
/// The PDF has all of it.
#[test]
fn what_is_passed_over_is_missed() {
    let pattern = |note: &str, end: &str| {
        format!(
            "%AI3_BeginPattern: (Bars)|(Bars) 0 0 20 20|%_4 As|%_300 Ar|%_0 0 m|%_0 9 L|\
             %_9 9 L|%_f|\
             %_/ArtDictionary :|{note}%_;|%_|E|{end}"
        )
    };
    let art = format!("(Bars) 0 0 1 1 0 0 0 0 0 [1 0 0 1 0 0] p|{SQUARE}|f");
    let read = |setup: &str| read_native(native(setup, &art).as_bytes());
    let end = "%AI3_EndPattern";
    assert!(read(&pattern("", end)).is_ok());
    let missed = "a part that was passed over";
    assert_eq!(read(&pattern("%_/Another :|", end)).unwrap_err(), missed);
    assert_eq!(read(&pattern("", "")).unwrap_err(), missed);
    let symbol = "%AI14_BeginSymbol|(Arrow)|0 0 m|0 9 L|9 9 L|f";
    assert_eq!(read(symbol).unwrap_err(), missed);
    // A text that does not end takes what is after it.
    let text = format!("{SQUARE}|f|/AI11Text :|0 /StoryIndex ,|{SQUARE}|f");
    assert!(read_native(native("", &text).as_bytes()).is_err());
}

/// A line without a length is a dot where its ends are round: also the only point of a closed
/// path, not that of an open one.
#[test]
fn lines_without_a_length_are_dots() {
    fn path_in(tree: &PrimTree) -> Option<&PrimTree> {
        match tree.spec.prim_type == Some(PrimType::PATH) {
            true => Some(tree),
            false => tree.children.iter().find_map(path_in),
        }
    }
    // The line's place, whether it is closed, how long it is.
    let line = |cap: u8, line: &str| {
        let square = "0 0 0 0 1 0 0 Xa|0 0 m|100 0 L|100 100 L|0 100 L|0 0 L|f";
        let art = format!("0 0 0 0 1 0 0 XA|{cap} J 30 w|{line}|{square}");
        let copied = read_native(native("", &art).as_bytes()).unwrap();
        let art = layers_in(&copied, [100.0, 100.0]).unwrap();
        let mut lines = art.layers.iter().filter_map(|layer| {
            let Value::Bezier(path) = value(path_in(layer)?, "path") else {
                return None;
            };
            let [a, b] = [path.vertices.first()?, path.vertices.last()?];
            let length = (b[0] - a[0]).hypot(b[1] - a[1]);
            (path.vertices.len() < 3).then(|| (position(layer), path.closed, length))
        });
        lines.next().unwrap()
    };
    let point = "50 50 m|50 50 L|S";
    for drawn in [point, "50 50 m|50 50 L|s", "50 50 m|s"] {
        let (at, closed, length) = line(1, drawn);
        assert_eq!((at, closed), ([50.0, 50.0], false), "{drawn}");
        assert!(length > 0.0 && length < 0.1, "{drawn}: {length}");
    }
    for (cap, drawn) in [(0, point), (2, point), (1, "50 50 m|S")] {
        assert_eq!(line(cap, drawn).2, 0.0, "{cap} {drawn}");
    }
    assert_eq!(line(1, "50 50 m|50 80 L|S").2, 30.0);
}

/// What cannot be read in a symbol matters only where the symbol is used. A mask can be.
#[test]
fn symbols_that_nothing_shows_do_not_matter() {
    fn has_mask(item: &AiItem) -> bool {
        matches!(item, AiItem::Group(g) if g.mask.is_some() || g.items.iter().any(has_mask))
    }
    let mask = "%_/Mask :|%_1 /Bool (Clipping) ,|%_0 /Bool (Inverted) ,|%_0 /Bool (Disabled) ,|%_X=|\
        %_X+|%_; (AI9_Mask) ,";
    let of_all = format!("U|{mask}");
    for (odd, why) in [
        ("1 2 Xz|U", Some("Xz")),
        (&format!("u|{SQUARE}|f|U|{mask}|U"), None),
        (&of_all, None),
    ] {
        let symbol = format!(
            "%AI14_BeginSymbol|(Arrow)|0 A|0 Xw|u|0 0 0 0 1 0 0 Xa|0 0 m|0 10 L|20 0 L|f|{odd}|\
             9 () XW|%AI10_EndSymbol"
        );
        let used = "/SymbolInstance :|(Arrow)  /SymbolRef ,|1 0 0 1 0 0 /RTransformMatrix|,|;";
        let unused = native(&symbol, "0 0 m|0 10 L|20 0 L|f");
        assert_eq!(paths(&read_native(unused.as_bytes()).unwrap()).len(), 1);
        let used = native(&symbol, used);
        match (read_native(used.as_bytes()), why) {
            (read, Some(why)) => assert_eq!(read.unwrap_err(), why),
            (read, None) => {
                let doc = read.unwrap().doc;
                assert!(doc.artboards[0].layers[0].items.iter().any(has_mask));
            }
        }
    }
}

/// An open path clips as a closed one does.
#[test]
fn open_paths_clip() {
    let art = format!("q|{SQUARE}|f|10 10 m|10 30 L|30 30 L|H|W|N|Q|9 () XW");
    let copied = read_native(native("", &art).as_bytes()).unwrap();
    let AiItem::Group(cut) = &copied.doc.artboards[0].layers[0].items[0] else {
        panic!("{:?}", copied.doc)
    };
    assert_eq!(cut.clip.as_ref().unwrap()[0].vertices.len(), 3);
}

/// An image with an effect: what that draws comes first, then in comments the image itself,
/// whose pixels are no comment. Only the first is there, and nothing sends it to the PDF, which
/// has no images.
#[test]
fn images_with_effects_stay() {
    let image = |c: &str, light: char| {
        format!(
            "{c}%AI5_BeginRaster|{c}() 1 XG|{c}[ 1 0 0 1 0 0 ] 0 0 2 1 2 1 8 1 0 0|\
             {c}%%BeginData: 5|XI|{light}{light}{c}%%EndData|{c}XH|{c}%AI5_EndRaster|{c}N"
        )
    };
    let art = format!(
        "u|{}|{}|U|%_/XMLUID : (Photo) ; (AI10_ArtUID) ,|6 () XW|{}|1 (Look) XW|{}|\
         0 0 0 0 1 0 0 Xa|{SQUARE}|f",
        image("", '\u{1}'),
        image("", '\u{2}'),
        image("%_", '\u{3}'),
        image("", '\u{4}'),
    );
    let copied = read_native(native("", &art).as_bytes()).unwrap();
    let art = layers_in(&copied, [500.0, 500.0]).unwrap();
    let light = |i: &AiImage| i.pixels.as_ref().unwrap()[0];
    let [AiItem::Path(_), AiItem::Image(after), AiItem::Group(photo)] =
        &copied.doc.artboards[0].layers[0].items[..]
    else {
        panic!("{:?}", copied.doc)
    };
    assert_eq!(photo.name.as_deref(), Some("Photo"));
    let lights = photo.items.iter().map(|i| match i {
        AiItem::Image(i) => light(i),
        other => panic!("{other:?}"),
    });
    assert_eq!(lights.collect::<Vec<_>>(), [2, 1]);
    assert_eq!(light(after), 4);
    assert!(art.warnings.is_empty());
}

/// A group with a text or a clip among other things is a comp as large as what it shows, and
/// has its opacity, blending mode and clip as a whole; one of shapes only stays one layer, and
/// one around a single image is that image, clipped.
#[test]
fn mixed_groups_are_comps() {
    let art = format!(
        "0 0 0 0 1 0 0 Xa|\
         q|{SQUARE}|f|u|q|{SQUARE}|f|10 10 m|10 30 L|30 30 L|h|W|n|Q|9 () XW|{SQUARE}|f|U|9 () XW|\
         20 0 m|20 50 L|60 50 L|60 0 L|h|W|n|Q|%_/XMLUID : (Card) ; (AI10_ArtUID) ,|\
         1 0.5 0 2 0 Xy|0 0 Xd|6 () XW|\
         u|{SQUARE}|f|u|{SQUARE}|f|U|9 () XW|U|%_/XMLUID : (Shapes) ; (AI10_ArtUID) ,|9 () XW"
    );
    let copied = read_native(native("", &art).as_bytes()).unwrap();
    let art = layers_in(&copied, [200.0, 200.0]).unwrap();
    let [shapes, card] = art.layers.as_slice() else {
        panic!("{:?}", art.layers)
    };
    assert_eq!(value(shapes, "kind"), &Value::Enum("shape".into()));
    assert_eq!(value(card, "kind"), &Value::Enum("pre_comp".into()));
    assert_eq!(value(card, "transform:opacity"), &Value::Float(50.0));
    assert_eq!(value(card, "blend_mode"), &Value::Enum("multiply".into()));
    let [(layer, comp)] = art.comps.as_slice() else {
        panic!("{:?}", art.comps)
    };
    assert_eq!(
        (layer.as_str(), comp.name.as_str(), comp.size),
        ("Card", "Card", [40, 50])
    );
    // The page is the square, in the middle of the comp; the clip is 20–60 across its lower half.
    assert_eq!(position(card), [90.0, 125.0]);
    let mask = &card
        .children
        .iter()
        .find(|c| c.name == "masks")
        .unwrap()
        .children[0];
    let Value::Bezier(path) = value(mask, "path") else {
        panic!("{mask:?}")
    };
    assert_eq!(
        path.vertices,
        [[0.0, 50.0], [0.0, 0.0], [40.0, 0.0], [40.0, 50.0]]
    );
    // Inside: its square, and the inner group, which has a clip of its own beside another square.
    let kinds: Vec<_> = comp
        .artwork
        .layers
        .iter()
        .map(|l| value(l, "kind").clone())
        .collect();
    assert_eq!(
        kinds,
        [Value::Enum("pre_comp".into()), Value::Enum("shape".into())]
    );
    assert_eq!(comp.artwork.comps.len(), 1);
    // Taken apart there are no comps.
    let flat = Placing {
        flat: true,
        ..Placing::default()
    };
    let art = artwork_layers(&copied, [200.0, 200.0], &flat).unwrap();
    assert!(art.comps.is_empty());
    assert_eq!(art.layers.len(), 5);
}

/// What blends in a comp blends with all that is below it there, a picture too, also from a plain
/// group in it.
#[test]
fn shapes_blend_with_pictures_in_comps() {
    let image = "%AI5_BeginRaster|() 1 XG|[ 9 0 0 9 0 90 ] 0 0 1 1 1 1 8 3 1 0|%%BeginData: 6|XI|000\
        |%%EndData|XH|%AI5_EndRaster|N";
    let shape = |look: &str, x: i32| format!("{look} Xy|{x} 0 m|{x} 9 L|{} 9 L|f", x + 9);
    let glass = format!(
        "u|{}|{}|U|0 1 0 2 0 Xy|0 0 Xd|6 () XW",
        shape("1 0.5 0 0 0", 0),
        shape("1 0.5 0 0 0", 20)
    );
    let art = format!(
        "u|{}|{image}|{}|{glass}|{}|U|%_/XMLUID : (Lamp) ; (AI10_ArtUID) ,|9 () XW",
        shape("0 1 0 0 0", 40),
        shape("0 1 0 0 0", 50),
        shape("0 1 0 0 0", 60)
    );
    let copied = read_native(native("", &art).as_bytes()).unwrap();
    let art = layers_in(&copied, [100.0, 100.0]).unwrap();
    let [(_, lamp)] = art.comps.as_slice() else {
        panic!("{:?}", art.comps)
    };
    let looks = lamp.artwork.layers.iter().map(|l| {
        let of = |attr: &str| l.spec.attrs.get(attr).and_then(|a| a.value.clone());
        (
            of("kind").unwrap(),
            of("blend_mode"),
            of("transform:opacity"),
        )
    });
    let looks: Vec<_> = looks.collect();
    let plain = |kind: &str| (Value::Enum(kind.into()), None, None);
    let glass = (
        Value::Enum("shape".into()),
        Some(Value::Enum("multiply".into())),
        Some(Value::Float(50.0)),
    );
    let expected = [
        plain("shape"),
        glass.clone(),
        glass,
        plain("shape"),
        plain("footage"),
        plain("shape"),
    ];
    assert_eq!(looks, expected);
}

/// A group around nothing but a group that is a comp is no comp of its own, whichever of them has
/// a look; one that is isolated keeps what blends in it from what is below.
#[test]
fn groups_around_one_group_are_no_comps() {
    let card = format!(
        "u|{SQUARE}|f|q|{SQUARE}|f|10 10 m|10 30 L|30 30 L|h|W|n|Q|9 () XW|U|\
         %_/XMLUID : (Card) ; (AI10_ArtUID) ,"
    );
    let around = |look: [&str; 3]| {
        let [inner, middle, outer] = look.map(|l| match l {
            "" => "9 () XW".to_owned(),
            look => format!("{look} Xy|0 0 Xd|6 () XW"),
        });
        let art = format!("u|u|{card}|{inner}|U|{middle}|U|{outer}|{SQUARE}|f");
        let copied = read_native(native("", &art).as_bytes()).unwrap();
        let art = layers_in(&copied, [100.0, 100.0]).unwrap();
        let [(name, comp)] = art.comps.as_slice() else {
            panic!("{:?}", art.comps)
        };
        let layer = art.layers.iter().find(|l| l.name == *name).unwrap();
        let of = |attr: &str| layer.spec.attrs.get(attr).and_then(|a| a.value.clone());
        assert_eq!(name == "Card", comp.artwork.comps.is_empty());
        (
            comp.artwork.comps.len(),
            of("transform:opacity"),
            of("blend_mode"),
        )
    };
    let half = Some(Value::Float(50.0));
    assert_eq!(around(["", "", ""]), (0, None, None));
    assert_eq!(around(["0 0.5 0 2 0", "", ""]), (0, half.clone(), None));
    assert_eq!(around(["", "0 0.5 0 2 0", ""]), (0, half.clone(), None));
    assert_eq!(around(["", "", "0 0.5 0 2 0"]), (0, half.clone(), None));
    let multiply = Some(Value::Enum("multiply".into()));
    assert_eq!(around(["1 1 0 2 0", "", ""]), (0, None, multiply));
    assert_eq!(around(["1 1 0 2 0", "", "0 1 1 2 0"]), (1, None, None));
    assert_eq!(around(["0 0.5 0 2 0", "0 0.5 0 2 0", ""]), (1, half, None));
}

/// A clipping path with a fill and a stroke, as a picture in a frame has it: the fill is below the
/// picture, the stroke above it, and neither is cut. The picture is there: nothing asks the PDF.
#[test]
fn clipping_paths_can_be_painted() {
    let image = "%AI5_BeginRaster|() 1 XG|[ 1 0 0 1 0 100 ] 0 0 1 1 1 1 8 3 1 0|%%BeginData: 6|XI|000\
        |%%EndData|XH|%AI5_EndRaster|N";
    let framed = |op: &str| {
        let art = format!(
            "q|{image}|0 0 0 0 1 1 0 Xa|0 0 0 0 0 0 1 XA|3 w|{SQUARE}|h|W|{op}|Q|\
             %_/XMLUID : (Photo) ; (AI10_ArtUID) ,|0 0.5 0 2 0 Xy|0 0 Xd|6 () XW|{SQUARE}|f"
        );
        let copied = read_native(native("", &art).as_bytes()).unwrap();
        let [AiItem::Path(_), AiItem::Group(photo)] = &copied.doc.artboards[0].layers[0].items[..]
        else {
            panic!("{:?}", copied.doc)
        };
        assert_eq!((photo.name.as_deref(), photo.opacity), (Some("Photo"), 0.5));
        photo.clone()
    };
    let is_cut = |item: &AiItem| {
        let AiItem::Group(cut) = item else {
            panic!("{item:?}")
        };
        assert_eq!(cut.clip.as_ref().map(Vec::len), Some(1));
        assert!(matches!(cut.items[..], [AiItem::Image(_)]));
    };
    let both = framed("b");
    let [AiItem::Path(line), cut, AiItem::Path(ground)] = &both.items[..] else {
        panic!("{both:?}")
    };
    is_cut(cut);
    assert!(both.clip.is_none());
    assert!(matches!(line.paints[..], [ref p] if matches!(p.kind, PaintKind::Stroke(_))));
    assert_eq!(ground.paints.len(), 1);
    assert_eq!(ground.paints[0].brush, Brush::Solid([1.0, 1.0, 0.0, 1.0]));
    let line = framed("s");
    assert!(matches!(line.items[..], [AiItem::Path(_), ref cut] if { is_cut(cut); true }));
    let ground = framed("f");
    assert!(matches!(ground.items[..], [ref cut, AiItem::Path(_)] if { is_cut(cut); true }));
    let plain = framed("n");
    is_cut(&AiItem::Group(plain));
    // Of a compound path all parts are painted.
    let art = format!("q|{SQUARE}|f|*u|{SQUARE}|h|W|b|20 20 m|20 40 L|40 40 L|h|W|b|*U|Q|9 () XW");
    let copied = read_native(native("", &art).as_bytes()).unwrap();
    let parts: Vec<usize> = paths(&copied).iter().map(|p| p.subpaths.len()).collect();
    assert_eq!(parts, [2, 1, 2]);
}

/// A compound path of groups, as letters made outlines are, has the paths of all of them, however
/// deep: made of letters, of a group and a shape, of compound paths; in a clip, as a clip, with
/// an effect.
#[test]
fn compound_paths_of_groups_are_whole() {
    let letter = |x: i32, op: &str| {
        let [a, b, c] = [x, x + 5, x + 20];
        format!("u|{a} 0 m|{a} 30 L|{c} 30 L|{op}|{b} 5 m|{b} 20 L|{c} 20 L|{op}|U|9 () XW")
    };
    let letters = |op: &str| format!("{}|{}", letter(0, op), letter(30, op));
    let all = letters("f");
    let one = letter(0, "f");
    let red = "0 0 0 0 1 0 0 Xa";
    let compound =
        |inside: &str| format!("*u|{inside}|*U|%_/XMLUID : (Whole) ; (AI10_ArtUID) ,|{red}");
    let read = |art: &str| read_native(native("", &format!("{red}|{art}")).as_bytes());
    let deep = format!("u|u|{one}|U|9 () XW|50 0 m|50 9 L|59 9 L|f|U|9 () XW");
    let nested = format!("u|*u|{one}|*U|U|9 () XW|*u|{SQUARE}|f|*U");
    let cases = [
        (compound(&all), 4),
        (compound(&letters("b")), 4),
        (compound(&format!("{one}|{SQUARE}|f")), 3),
        (compound(&format!("{SQUARE}|f|{one}")), 3),
        (compound(&deep), 3),
        (compound(&nested), 3),
        // What an effect draws of one.
        (format!("u|u|{}|U|9 () XW|U|6 () XW", compound(&all)), 4),
        // Cut by a square.
        (format!("q|{}|{SQUARE}|h|W|n|Q|9 () XW", compound(&all)), 4),
    ];
    for (art, count) in &cases {
        let copied = read(art).unwrap();
        let [whole] = paths(&copied)[..] else {
            panic!("{art}: {:?}", copied.doc)
        };
        assert_eq!(whole.subpaths.len(), *count, "{art}");
        assert_eq!(whole.name.as_deref(), Some("Whole"));
        let fill = whole
            .paints
            .iter()
            .find(|p| matches!(p.kind, PaintKind::Fill(_)));
        assert_eq!(fill.unwrap().brush, Brush::Solid([1.0, 0.0, 0.0, 1.0]));
    }
    // The other way round it cuts.
    let cut = all.replace("|f", "|h|W|n");
    let copied = read(&format!("q|{SQUARE}|f|{}|Q|9 () XW", compound(&cut))).unwrap();
    let AiItem::Group(group) = &copied.doc.artboards[0].layers[0].items[0] else {
        panic!("{:?}", copied.doc)
    };
    assert_eq!(group.clip.as_ref().unwrap().len(), 4);
    // Its paths look like the last one; what is after it is not a part of it.
    let blue = format!("{one}|0 0 0 0 0 0 1 Xa|{SQUARE}|f");
    let copied = read(&format!("{}|{SQUARE}|f", compound(&blue))).unwrap();
    let [whole, after] = paths(&copied)[..] else {
        panic!("{:?}", copied.doc)
    };
    assert_eq!(whole.paints[0].brush, Brush::Solid([0.0, 0.0, 1.0, 1.0]));
    assert_eq!((whole.subpaths.len(), after.subpaths.len()), (3, 1));
    // A shape made of a text is the PDF's.
    let text = compound(&format!("{one}|/AI11Text :|0 /StoryIndex ,|;|0 () XW"));
    assert!(read(&text).is_err());
    let clip = format!("q|{SQUARE}|f|{SQUARE}|h|W|n|Q|9 () XW|{one}");
    let why = read(&compound(&clip)).unwrap_err();
    assert_eq!(why, "a compound path of other things");
}

/// The pixels of such a comp are pixels of the comp it is in, wherever the group is, and it has
/// all of the group.
#[test]
fn comps_of_groups_are_on_whole_pixels() {
    let art = format!(
        "0 0 0 0 1 0 0 Xa|{SQUARE}|f|u|q|{SQUARE}|f|10.3 10.7 m|10.3 30.2 L|30.9 30.2 L|\
         30.9 10.7 L|h|W|n|Q|9 () XW|12.4 12 m|12.4 40.5 L|15 40.5 L|f|U|9 () XW"
    );
    let copied = read_native(native("", &art).as_bytes()).unwrap();
    // Alone in the comp, and with an artboard that is made one and a half times as large.
    let rect = copied.doc.artboards[0].size.map(|v| v.max(100.0));
    let board = Board {
        id: String::new(),
        name: String::new(),
        rect: Rect::new(0.0, 0.0, rect[0], rect[1]),
    };
    let on_a_board = Copied {
        boards: vec![board],
        ..copied.clone()
    };
    let larger = rect.map(|v| v * 1.5);
    for (copied, size, scale) in [(copied, [200.0; 2], 1.0), (on_a_board, larger, 1.5)] {
        let art = layers_in(&copied, size).unwrap();
        let (name, comp) = &art.comps[0];
        let layer = art.layers.iter().find(|l| l.name == *name).unwrap();
        let [width, height] = comp.size.map(f64::from);
        let [x, y] = position(layer);
        let (left, top) = (x - width / 2.0, y - height / 2.0);
        assert!((left - left.round()).abs() < 1e-6 && (top - top.round()).abs() < 1e-6);
        // 10.3 to 30.9 across, 10.7 to 40.5 down.
        assert!(width >= 20.6 * scale && width <= 20.6 * scale + 2.0);
        assert!(height >= 29.8 * scale && height <= 29.8 * scale + 2.0);
    }
}

/// The opacity and the blending mode of a layer: each object has them where they lie beside each
/// other, else all of them together. A hidden layer is not there.
#[test]
fn layers_have_a_look_and_can_be_hidden() {
    let layer = |art: &str, look: &str| {
        let end = "\rLB\r%AI5_EndLayer--";
        native("", art).replace(end, &format!("\r{look}\r0 0 Xd\r7 () XW{end}"))
    };
    let red = format!("0 0 0 0 1 0 0 Xa|0 1 0 0 0 Xy|{SQUARE}|f");
    let beside = format!("{red}|200 0 m|200 50 L|250 50 L|f");
    let over = format!("{red}|50 0 m|50 50 L|150 50 L|f");
    let read = |data: &str| {
        let copied = read_native(data.as_bytes()).unwrap();
        layers_in(&copied, [300.0, 300.0]).unwrap().layers
    };
    let multiply = Value::Enum("multiply".into());
    let each = read(&layer(&beside, "1 0.5 0 2 0 Xy"));
    assert_eq!(each.len(), 2);
    for l in &each {
        assert_eq!(value(l, "blend_mode"), &multiply);
        assert_eq!(value(l, "transform:opacity"), &Value::Float(50.0));
    }
    let [all] = &read(&layer(&over, "1 0.5 0 2 0 Xy"))[..] else {
        panic!("they are one layer")
    };
    assert_eq!(value(all, "name"), &Value::String("Art".into()));
    assert_eq!(value(all, "blend_mode"), &multiply);
    assert_eq!(value(all, "transform:opacity"), &Value::Float(50.0));
    // Nothing special: nothing changes.
    let plain = read(&layer(&over, "0 1 0 2 0 Xy"));
    assert_eq!(plain, read(&native("", &over)));
    // A layer in a layer has its own.
    let inner = format!(
        "{red}|%AI5_BeginLayer|1 1 1 1 0 0 1 2 79 255 79 0 50 0 Lb|(In) Ln|0 A|0 Xw|{over}|\
         0 0.4 0 2 0 Xy|0 0 Xd|7 () XW|LB|%AI5_EndLayer--"
    );
    let both = read(&native("", &inner));
    let named = |l: &&PrimTree| value(l, "name") == &Value::String("In".into());
    let inner = both.iter().find(named).unwrap();
    let group = &inner.children[0].children[0];
    assert_eq!(value(group, "transform:opacity"), &Value::Float(40.0));
    let shown = "\r1 1 1 1 0 0 1 0 79 128";
    let hidden = native("", &red).replace(shown, "\r0 1 1 1 0 0 0 0 79 128");
    assert_eq!(
        read_native(hidden.as_bytes()).unwrap_err(),
        "nothing to see"
    );
    let sub = native("", &inner_hidden(&red));
    assert_eq!(read(&sub).len(), 1);
}

/// `art` in a layer, and once more in a hidden layer in that.
fn inner_hidden(art: &str) -> String {
    format!(
        "{art}|%AI5_BeginLayer|0 1 1 1 0 0 0 2 79 255 79 0 50 0 Lb|(In) Ln|0 A|1 Xw|0 Xw|{art}|\
         LB|%AI5_EndLayer--"
    )
}

/// Pieces to be drawn: all together, each object, or the whole artboard; each knows its place.
#[test]
fn artwork_is_cut_into_pictures() {
    let boards = "%_200 -100 /RealPointRelToROrigin|%_ (PositionPoint2) ,|%_0 0 /RealPointRelToROrigin|\
        %_ (PositionPoint1) ,|%_(A) /UnicodeString (Name) ,|%_0 /Bool (IsArtboardLocked) ,|%_; ,|\
        %_; (ArtboardArray) ,";
    let art = "0 0 0 0 1 0 0 Xa|50 -40 m|50 -20 L|90 -20 L|90 -40 L|f|%_/XMLUID : (One) ; (AI10_ArtUID) ,|\
        0 0 0 0 1 0 0 XA|0 J 0 j 4 w 10 M []0 d|100 -60 m|140 -60 L|S";
    let copied = read_native(native(boards, art).as_bytes()).unwrap();
    let areas = |what| {
        let pieces = copied.pictures(what);
        let area = |p: &bae_interop_ai::Piece| (p.area.width(), p.area.height());
        pieces.iter().map(area).collect::<Vec<_>>()
    };
    assert_eq!(areas(Pictures::One), [(90.0, 42.0)]);
    assert_eq!(areas(Pictures::Objects), [(40.0, 4.0), (40.0, 20.0)]);
    assert_eq!(areas(Pictures::Board), [(200.0, 100.0)]);
    let objects = copied.pictures(Pictures::Objects);
    assert_eq!(objects[1].name.as_deref(), Some("One"));
    // Drawn alone it starts at its own corner.
    assert_eq!(
        paths(&objects[1].copied)[0].subpaths[0].vertices[0],
        [0.0, 20.0]
    );
}

/// In a group's comp shapes next to each other are one layer; what blends has its own, and so
/// has what comes after something else.
#[test]
fn shapes_side_by_side_in_a_group_are_one_layer() {
    let clipped = format!("q|{SQUARE}|f|10 10 m|10 30 L|30 30 L|h|W|n|Q|9 () XW");
    let art = format!(
        "0 0 0 0 1 0 0 Xa|u|{SQUARE}|f|{SQUARE}|f|{clipped}|0 1 0 0 0 Xy|{SQUARE}|f|\
         1 0.5 0 0 0 Xy|{SQUARE}|f|0 1 0 0 0 Xy|{SQUARE}|f|{SQUARE}|f|U|9 () XW"
    );
    let copied = read_native(native("", &art).as_bytes()).unwrap();
    let art = layers_in(&copied, [200.0, 200.0]).unwrap();
    let layers = &art.comps[0].1.artwork.layers;
    let shapes = |l: &PrimTree| {
        let contents = l.children.iter().find(|c| c.name == "contents").unwrap();
        (
            contents.children.len(),
            l.spec.attrs.contains_key("blend_mode"),
        )
    };
    let expected = [(2, false), (1, true), (1, false), (1, false), (2, false)];
    assert_eq!(layers.iter().map(shapes).collect::<Vec<_>>(), expected);
}

/// Taken apart, every path is a layer with the clips of the groups it was in.
#[test]
fn clips_stay_when_groups_are_taken_apart() {
    let clip = |x: u32| format!("{x} 0 m|{x} 90 L|90 90 L|90 0 L|h|W|n|Q|9 () XW|");
    let art = format!(
        "0 0 0 0 1 0 0 Xa|q|{SQUARE}|f|q|{SQUARE}|f|{SQUARE}|f|{}{}q|{SQUARE}|f|{}",
        clip(10),
        clip(20),
        clip(30)
    );
    let copied = read_native(native("", &art).as_bytes()).unwrap();
    let flat = Placing {
        flat: true,
        ..Placing::default()
    };
    let art = artwork_layers(&copied, [100.0, 100.0], &flat).unwrap();
    let masks: Vec<_> = (art.layers.iter())
        .map(|l| {
            let masks = l.children.iter().find(|c| c.name == "masks");
            masks.map_or(0, |m| m.children.len())
        })
        .collect();
    assert_eq!(masks, [1, 2, 2, 1]);
}

/// Numbers that only look random: the same for every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

/// Groups, clip groups and compound paths in each other, empty ones and clips of nothing
/// among them, as deep as 200; and how many paths are drawn in it.
fn jumble(dice: &mut Dice) -> (String, usize) {
    let mut art = String::from("0 0 0 0 1 0 0 Xa|");
    let mut open: Vec<char> = Vec::new();
    let mut drawn = 0;
    let deepest = [3, 10, 30, 200][dice.roll(4) as usize];
    let opens = 1 + dice.roll(6);
    let square = |dice: &mut Dice| {
        let (x, y) = (dice.roll(300), dice.roll(300));
        let (r, b) = (x + 1 + dice.roll(90), y + 1 + dice.roll(90));
        format!("{x} {y} m|{x} {b} L|{r} {b} L|{r} {y} L|{x} {y} L|")
    };
    let end = |kind: char, art: &mut String, dice: &mut Dice| match kind {
        'q' => {
            *art += &format!("{}h|W|n|Q|9 () XW|", square(dice));
        }
        _ => *art += "U|9 () XW|",
    };
    for _ in 0..20 + dice.roll(600) {
        match dice.roll(10) {
            0..6 if dice.roll(6) < opens && open.len() < deepest => {
                let kind = if dice.roll(2) == 0 { 'q' } else { 'u' };
                open.push(kind);
                art.push(kind);
                art.push('|');
            }
            0..6 => {
                art += &format!("{}f|", square(dice));
                drawn += 1;
            }
            6 => {
                let paths = 1 + dice.roll(3);
                art += "*u|";
                (0..paths).for_each(|_| art += &format!("{}f|", square(dice)));
                art += "*U|";
                drawn += paths as usize;
            }
            _ => {
                if let Some(kind) = open.pop() {
                    end(kind, &mut art, dice);
                }
            }
        }
    }
    while let Some(kind) = open.pop() {
        end(kind, &mut art, dice);
    }
    (art, drawn)
}

/// However groups and clips are nested, whichever way they are pasted: every path arrives, in
/// the comp or in one of its groups'.
#[test]
fn nothing_is_lost_in_nested_groups() {
    fn count(tree: &PrimTree) -> usize {
        let own = tree.spec.prim_type == Some(PrimType::PATH);
        usize::from(own) + tree.children.iter().map(count).sum::<usize>()
    }
    fn all(art: &Artwork) -> usize {
        let inside = art.comps.iter().map(|(_, c)| all(&c.artwork));
        art.layers.iter().map(count).chain(inside).sum()
    }
    let mut dice = Dice(0x5EED);
    for round in 0..300 {
        let (art, drawn) = jumble(&mut dice);
        if drawn == 0 {
            continue;
        }
        let copied = read_native(native("", &art).as_bytes());
        let copied = copied.unwrap_or_else(|e| panic!("round {round}: {e}"));
        assert_eq!(
            paths(&copied)
                .iter()
                .map(|p| p.subpaths.len())
                .sum::<usize>(),
            drawn
        );
        for what in [Pictures::One, Pictures::Objects] {
            let pieces = copied.pictures(what);
            let inside = |p: &bae_interop_ai::Piece| {
                let paths = paths(&p.copied);
                paths.iter().map(|p| p.subpaths.len()).sum::<usize>()
            };
            assert_eq!(pieces.iter().map(inside).sum::<usize>(), drawn, "{what:?}");
        }
        for flat in [false, true] {
            for fit in [Fit::SameShape, Fit::Whole] {
                let placing = Placing {
                    flat,
                    fit,
                    ..Placing::default()
                };
                let art = artwork_layers(&copied, [640.0, 360.0], &placing).unwrap();
                assert_eq!(all(&art), drawn, "round {round}, {placing:?}");
            }
        }
    }
}
