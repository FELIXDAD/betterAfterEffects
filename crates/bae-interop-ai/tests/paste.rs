//! What Illustrator copies, as layers for the comp it is pasted into. The PDFs are written
//! here as Illustrator 30 writes the clipboard's (several text frames in one text object,
//! glyphs of a fallback font without Unicode, one page as large as the selection).

use bae_interop_ai::{artwork_layers, read_clipboard};
use bae_model::{PrimTree, PrimType, Value};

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
    let art = artwork_layers(&doc, [1920., 1080.]).unwrap();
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
    let art = artwork_layers(&doc, [100., 100.]).unwrap();
    assert_eq!(art.layers.len(), 1);
    let group = &art.layers[0].children[0].children[0].children[0];
    let kinds: Vec<_> = (group
        .children
        .iter()
        .map(|c| c.spec.prim_type.clone().unwrap()))
    .collect();
    assert_eq!(kinds, [PrimType::PATH, PrimType::STROKE, PrimType::FILL]);
}

/// A clip group inside a group, and one inside another clip group, stay clipped: such a group
/// is taken apart into layers.
#[test]
fn nested_clips_stay() {
    let content = "/OC /MC0 BDC /Half gs /G Do EMC";
    let group = "q 0 0 60 60 re W n 1 0 0 rg 20 20 70 70 re f \
        q 30 0 60 90 re W n 0 1 0 rg 0 0 95 95 re f Q Q 0 0 1 rg 80 0 10 10 re f";
    let copied = read_clipboard(&pdf_with([100, 100], content, group), None, None).unwrap();
    let art = artwork_layers(&copied, [100., 100.]).unwrap();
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
    let art = artwork_layers(&copied, [100., 100.]).unwrap();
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
    let art = artwork_layers(&doc, [500., 300.]).unwrap();
    let texts: Vec<&str> = art.layers.iter().map(text).collect();
    assert_eq!(texts, ["Area text \rwraps here", "Below", "Hello 你好 0"]);
    assert_eq!(position(&art.layers[2]), [0., 100.]);
    // Another text than the PDF's changes nothing.
    let doc = read_clipboard(&bytes, None, Some("Something else")).unwrap();
    let art = artwork_layers(&doc, [500., 300.]).unwrap();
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
        let art = artwork_layers(&doc, [200., 100.]).unwrap();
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
/// packed: two artboards side by side, a layer with a guide, a group, a clip group and a text.
const NATIVE: &str = "%!PS-Adobe-3.0\r%%BeginSetup\r\
    %_100 -100 /RealPointRelToROrigin\r%_ (PositionPoint2) ,\r%_0 0 /RealPointRelToROrigin\r\
    %_ (PositionPoint1) ,\r%_(Page) /UnicodeString (Name) ,\r%_0 /Bool (IsArtboardLocked) ,\r\
    %_; ,\r%_; (ArtboardArray) ,\r\
    %_400 -200 /RealPointRelToROrigin\r%_ (PositionPoint2) ,\r%_0 0 /RealPointRelToROrigin\r\
    %_ (PositionPoint1) ,\r%_(Poster) /UnicodeString (Name) ,\r%_0 /Bool (IsArtboardLocked) ,\r\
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
    let art = artwork_layers(&copied, [800., 400.]).unwrap();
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
    let art = artwork_layers(&copied, [1000., 1000.]).unwrap();
    assert_eq!(position(&art.layers[2]), [230. + 50., 480. + 20.]);
    // Data of another document change nothing.
    let other = NATIVE.replace("40 L", "41 L").replace("-90 m", "-93 m");
    let copied = read_clipboard(&pdf, Some(other.as_bytes()), None).unwrap();
    assert!(copied.boards.is_empty());
    assert_eq!(
        artwork_layers(&copied, [800., 400.]).unwrap().layers.len(),
        3
    );
}
