//! What BAE writes for Illustrator, read back. With `BAE_AI_WRITE_OUT` set to a folder the same
//! data are put there, for the real Illustrator (`tools/ai/aictl`).

use std::sync::Arc;

use bae_interop_ai::{
    AiDocument, AiGroup, AiImage, AiItem, AiLayer, AiMask, AiPath, AiText, AiTextPath, Artboard,
    read_bytes, read_native, write_native, write_pdf, write_svg,
};
use bae_model::{BaselineOption, BezierPath, StyleRun, TextDocument};
use bae_vector::kurbo::{Affine, Point};
use bae_vector::{
    BlendMode, Brush, Composite, FillRule, Gradient, GradientKind, GradientStop, LineCap, LineJoin,
    Paint, PaintKind, StrokeStyle,
};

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

fn stroke(color: [f32; 4], width: f64) -> Paint {
    let style = StrokeStyle {
        width,
        ..StrokeStyle::default()
    };
    paint(PaintKind::Stroke(style), Brush::Solid(color))
}

fn square(x: f64, y: f64, size: f64) -> BezierPath {
    BezierPath {
        vertices: vec![[x, y], [x + size, y], [x + size, y + size], [x, y + size]],
        in_tangents: vec![[0.0; 2]; 4],
        out_tangents: vec![[0.0; 2]; 4],
        closed: true,
        feather: Vec::new(),
    }
}

/// A leaf: two points with handles.
fn leaf(x: f64, y: f64) -> BezierPath {
    BezierPath {
        vertices: vec![[x, y], [x + 60.0, y + 40.0]],
        in_tangents: vec![[-10.0, 30.0], [-20.0, 5.0]],
        out_tangents: vec![[20.0, -5.0], [10.0, -30.0]],
        closed: true,
        feather: Vec::new(),
    }
}

fn stop(offset: f32, color: [f32; 4]) -> GradientStop {
    GradientStop { offset, color }
}

fn named(name: &str, mut path: AiPath) -> AiPath {
    path.name = Some(name.into());
    path
}

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.25, 1.0, 1.0];
const GREEN: [f32; 4] = [0.0, 0.5, 0.25, 1.0];

fn linear(start: [f64; 2], end: [f64; 2]) -> Gradient {
    Gradient {
        kind: GradientKind::Linear,
        start: Point::new(start[0], start[1]),
        end: Point::new(end[0], end[1]),
        stops: vec![
            stop(0.0, RED),
            stop(0.5, GREEN),
            stop(1.0, [0.0, 0.0, 1.0, 0.25]),
        ],
        transform: Affine::IDENTITY,
    }
}

fn shapes() -> AiLayer {
    let mut layer = AiLayer::new("Shapes (1)");
    let mut dashed = stroke(RED, 6.0);
    if let PaintKind::Stroke(s) = &mut dashed.kind {
        (s.cap, s.join) = (LineCap::Round, LineJoin::Bevel);
        (s.dashes, s.dash_offset, s.miter_limit) = (vec![12.0, 8.0], 3.0, 5.0);
    }
    let mut open = leaf(200.0, 20.0);
    open.closed = false;
    // (Handles beyond its ends draw nothing, and are not written.)
    (open.in_tangents[0], open.out_tangents[1]) = ([0.0; 2], [0.0; 2]);
    let mut ring = AiPath::new(vec![square(300.0, 20.0, 80.0), square(320.0, 40.0, 40.0)]);
    ring.paints.push(paint(
        PaintKind::Fill(FillRule::EvenOdd),
        Brush::Solid(BLUE),
    ));
    let mut faint = AiPath::new(vec![leaf(20.0, 120.0)]).with_paint(fill([0.2, 0.4, 0.6, 1.0]));
    (faint.opacity, faint.blend) = (0.5, BlendMode::Multiply);
    let gradient = |g| paint(PaintKind::Fill(FillRule::NonZero), Brush::Gradient(g));
    let round = Gradient {
        kind: GradientKind::Radial {
            highlight_length: 40.0,
            highlight_angle: 30.0,
        },
        start: Point::new(250.0, 160.0),
        end: Point::new(290.0, 160.0),
        ..linear([0.0; 2], [0.0; 2])
    };
    let flat = Gradient {
        transform: Affine::translate((345.0, 160.0))
            * Affine::rotate(0.5)
            * Affine::scale_non_uniform(1.0, 0.5)
            * Affine::translate((-345.0, -160.0)),
        start: Point::new(345.0, 160.0),
        end: Point::new(385.0, 160.0),
        kind: GradientKind::Radial {
            highlight_length: 0.0,
            highlight_angle: 0.0,
        },
        ..round.clone()
    };
    let mut on_line = stroke(RED, 10.0);
    on_line.brush = Brush::Gradient(linear([20.0, 220.0], [80.0, 280.0]));
    let mut many = named("Three looks", AiPath::new(vec![square(120.0, 220.0, 60.0)]));
    many.paints = vec![stroke(RED, 2.0), stroke(BLUE, 10.0), fill(GREEN)];
    many.paints[1].opacity = 0.5;
    let items = [
        named(
            "Dashed",
            AiPath::new(vec![square(20.0, 20.0, 80.0)])
                .with_paint(dashed)
                .with_paint(fill(GREEN)),
        ),
        named(
            "Open",
            AiPath::new(vec![open]).with_paint(stroke(BLUE, 3.0)),
        ),
        named("Ring", ring),
        named("Faint", faint),
        named(
            "Linear",
            AiPath::new(vec![square(120.0, 120.0, 80.0)])
                .with_paint(gradient(linear([130.0, 130.0], [190.0, 160.0]))),
        ),
        named(
            "Round",
            AiPath::new(vec![square(210.0, 120.0, 80.0)]).with_paint(gradient(round)),
        ),
        named(
            "Flat",
            AiPath::new(vec![square(305.0, 120.0, 80.0)]).with_paint(gradient(flat)),
        ),
        named(
            "Gradient stroke",
            AiPath::new(vec![square(20.0, 220.0, 60.0)])
                .with_paint(on_line)
                .with_paint(fill([1.0, 1.0, 0.0, 1.0])),
        ),
        many,
    ];
    layer.items = items.into_iter().map(AiItem::Path).collect();
    layer
}

/// Gradients whose ends are not those of what they are on.
fn gradients() -> AiLayer {
    let mut layer = AiLayer::new("Gradients");
    let round = |x: f64, y: f64, r: f64, transform: Affine| Gradient {
        kind: GradientKind::Radial {
            highlight_length: 0.0,
            highlight_angle: 0.0,
        },
        transform,
        ..linear([x, y], [x + r, y])
    };
    let about =
        |x: f64, y: f64, m: Affine| Affine::translate((x, y)) * m * Affine::translate((-x, -y));
    let slim = Affine::rotate(0.6) * Affine::scale_non_uniform(1.0, 0.4);
    let fill = |g| paint(PaintKind::Fill(FillRule::NonZero), Brush::Gradient(g));
    let mut spikes = leaf(300.0, 440.0);
    spikes.vertices = vec![[300.0, 500.0], [320.0, 440.0], [340.0, 500.0]];
    spikes.in_tangents = vec![[0.0; 2]; 3];
    spikes.out_tangents = vec![[0.0; 2]; 3];
    let mut line = stroke(RED, 8.0);
    line.brush = Brush::Gradient(linear([300.0, 440.0], [330.0, 500.0]));
    let items = [
        (
            "Low",
            leaf(20.0, 440.0),
            fill(linear([30.0, 445.0], [60.0, 480.0])),
        ),
        (
            "Back",
            square(100.0, 430.0, 70.0),
            fill(linear([160.0, 490.0], [130.0, 450.0])),
        ),
        (
            "Off",
            square(180.0, 430.0, 40.0),
            fill(round(190.0, 435.0, 25.0, Affine::IDENTITY)),
        ),
        (
            "Slim",
            square(230.0, 430.0, 60.0),
            fill(round(250.0, 450.0, 30.0, about(250.0, 450.0, slim))),
        ),
        ("Spikes", spikes, line),
        (
            "Corner",
            square(350.0, 430.0, 40.0),
            fill(round(390.0, 470.0, 40.0, Affine::IDENTITY)),
        ),
    ];
    let item =
        |(name, path, paint)| AiItem::Path(named(name, AiPath::new(vec![path]).with_paint(paint)));
    layer.items = items.into_iter().map(item).collect();
    layer
}

fn groups() -> AiLayer {
    let mut layer = AiLayer::new("组合");
    let one = |x: f64, color| {
        AiItem::Path(named(
            &format!("At {x}"),
            AiPath::new(vec![square(x, 220.0, 40.0)]).with_paint(fill(color)),
        ))
    };
    let mut clip = AiGroup::new(Some("Clipped".into()));
    clip.clip = Some(vec![leaf(205.0, 222.0), square(270.0, 220.0, 20.0)]);
    clip.items = vec![one(200.0, RED), one(240.0, BLUE)];
    let mut faint = AiGroup::new(Some("Faint group".into()));
    (faint.opacity, faint.blend) = (0.4, BlendMode::Screen);
    faint.items = vec![one(300.0, RED), AiItem::Group(clip)];
    let mut seen = AiGroup::new(Some("Seen through".into()));
    seen.items = vec![one(350.0, BLUE)];
    let mut glass = linear([350.0, 220.0], [390.0, 220.0]);
    glass.stops = vec![stop(0.0, [1.0; 4]), stop(1.0, [0.0, 0.0, 0.0, 1.0])];
    seen.mask = Some(Box::new(AiMask {
        inverted: false,
        items: vec![AiItem::Path(
            AiPath::new(vec![square(350.0, 220.0, 40.0)]).with_paint(paint(
                PaintKind::Fill(FillRule::NonZero),
                Brush::Gradient(glass),
            )),
        )],
    }));
    let picture = AiImage {
        name: Some("Dots".into()),
        size: [3, 2],
        pixels: Some(Arc::new(
            (0..24_u8)
                .map(|v| if v % 4 == 3 { 255 - v } else { v * 10 })
                .collect(),
        )),
        file: None,
        to_board: Affine::translate((20.0, 300.0)) * Affine::rotate(0.2) * Affine::scale(12.0),
        opacity: 0.75,
        blend: BlendMode::Normal,
        hidden: false,
        clips: vec![vec![square(20.0, 300.0, 25.0)]],
        tile: None,
        blends: false,
    };
    layer.items = vec![
        AiItem::Group(faint),
        AiItem::Group(seen),
        AiItem::Image(picture),
    ];
    layer
}

fn texts() -> AiLayer {
    let mut layer = AiLayer::new("Texts");
    let text = |name: &str, document: TextDocument, place: Affine| {
        let mut text = AiText::new(
            &*document.text,
            &*document.style.font,
            document.style.font_size,
        );
        text.name = Some(name.into());
        text.document = Some(Box::new(document));
        text.placed(place).expect("a place for letters")
    };
    let font = "HelveticaNeue-Bold";
    let mut mixed = TextDocument::new("Hello (you) 你好\rline 2", font, 24.0);
    mixed.style.fill_color = [1.0, 0.0, 0.0, 1.0];
    mixed.paragraph.justification = "center".into();
    let mut other = mixed.style.clone();
    (other.font, other.font_size) = ("PingFangSC-Regular".into(), 30.0);
    other.fill_color = [0.0, 0.0, 1.0, 1.0];
    other.tracking = 50.0;
    mixed.runs = vec![StyleRun {
        start: 12,
        style: other,
    }];
    let mut boxed = TextDocument::new("A box of text that runs on to its next lines", font, 14.0);
    (boxed.box_size, boxed.box_position) = (Some([120.0, 60.0]), Some([-10.0, -5.0]));
    boxed.style.leading = Some(18.0);
    boxed.style.stroke_color = Some([0.0, 0.5, 0.0, 1.0]);
    boxed.style.stroke_width = 0.5;
    let along = TextDocument::new("on a line", font, 16.0);
    let mut along = text("Along", along, Affine::translate((280.0, 380.0)));
    along.path = Some(Box::new(AiTextPath {
        path: BezierPath {
            vertices: vec![[0.0, 0.0], [100.0, 0.0]],
            in_tangents: vec![[0.0; 2], [-30.0, -40.0]],
            out_tangents: vec![[30.0, -40.0], [0.0; 2]],
            closed: false,
            feather: Vec::new(),
        },
        margins: [10.0, 0.0],
        reversed: false,
    }));
    let lean = Affine::new([1.0, 0.0, -0.3, 1.0, 0.0, 0.0]);
    let turned = Affine::translate((120.0, 350.0)) * Affine::rotate(-0.2) * Affine::scale(1.2);
    layer.items = vec![
        AiItem::Text(text("Mixed", mixed, turned * lean)),
        AiItem::Text(text("Boxed", boxed, Affine::translate((240.0, 300.0)))),
        AiItem::Text(along),
    ];
    layer
}

/// Everything there is a way to write, on an artboard of 400 × 520.
fn sample() -> AiDocument {
    let mut board = Artboard::new("Frame", [400.0, 520.0]);
    let mut away = AiLayer::new("Away_too");
    (away.visible, away.locked) = (false, true);
    away.items.push(AiItem::Path(
        AiPath::new(vec![square(0.0, 0.0, 400.0)]).with_paint(fill(RED)),
    ));
    board.layers = vec![texts(), groups(), shapes(), gradients(), away];
    AiDocument {
        name: "BAE sample".into(),
        artboards: vec![board],
        ..AiDocument::default()
    }
}

/// For the real Illustrator, where somebody asks for it.
fn put(name: &str, data: &[u8]) {
    if let Some(folder) = std::env::var_os("BAE_AI_WRITE_OUT") {
        std::fs::write(std::path::Path::new(&folder).join(name), data).unwrap();
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3
}

fn same_path(a: &BezierPath, b: &BezierPath, by: [f64; 2]) -> bool {
    let points = |a: &[[f64; 2]], b: &[[f64; 2]], by: [f64; 2]| {
        a.len() == b.len()
            && (a.iter().zip(b)).all(|(a, b)| near(a[0], b[0] + by[0]) && near(a[1], b[1] + by[1]))
    };
    a.closed == b.closed
        && points(&a.vertices, &b.vertices, by)
        && points(&a.in_tangents, &b.in_tangents, [0.0; 2])
        && points(&a.out_tangents, &b.out_tangents, [0.0; 2])
}

/// Every object of `items` with the way to it.
fn all<'i>(items: &'i [AiItem], within: &str, out: &mut Vec<(String, &'i AiItem)>) {
    for item in items {
        let name = format!("{within}/{}", item.name().unwrap_or("-"));
        if let AiItem::Group(g) = item {
            all(&g.items, &name, out);
        }
        out.push((name, item));
    }
}

#[test]
fn what_is_written_is_read_back() {
    let doc = sample();
    let data = write_native(&doc);
    put("sample.ai", &data);
    let read = read_native(&data).expect("the native data say all of it");
    assert!(read.doc.warnings.is_empty(), "{:?}", read.doc.warnings);
    assert!(read.doc.unlike.is_empty(), "{:?}", read.doc.unlike);
    assert_eq!(read.board_size(), Some([400.0, 520.0]));
    let board = &doc.artboards[0];
    let page = &read.doc.artboards[0];
    // (The page is around the artwork; the hidden layer is not there.)
    let by = {
        let at = &read.boards[0].rect;
        [at.x0, at.y0]
    };
    let names =
        |layers: &[AiLayer]| -> Vec<String> { layers.iter().map(|l| l.name.clone()).collect() };
    assert_eq!(names(&page.layers), names(&board.layers[..4]));
    let (mut before, mut after) = (Vec::new(), Vec::new());
    for (a, b) in board.layers.iter().zip(&page.layers) {
        all(&a.items, &a.name, &mut before);
        all(&b.items, &b.name, &mut after);
    }
    let paths = |all: &[(String, &AiItem)]| -> Vec<(String, AiPath)> {
        let one = |(n, i): &(String, &AiItem)| match i {
            AiItem::Path(p) => Some((n.clone(), p.clone())),
            _ => None,
        };
        all.iter().filter_map(one).collect()
    };
    let (paths_before, paths_after) = (paths(&before), paths(&after));
    // (Three looks are three objects.)
    let of = |n: &str| paths_after.iter().filter(|(m, _)| m.starts_with(n)).count();
    assert_eq!(of("Shapes (1)/Three looks/"), 3);
    for (name, path) in &paths_before {
        let Some((_, found)) = paths_after.iter().find(|(n, _)| n == name) else {
            // (What has a mask is alone in a group that has it.)
            if name == "组合/Seen through/At 350" {
                continue;
            }
            let there: Vec<_> = paths_after.iter().map(|(n, _)| n).collect();
            assert_eq!(name, "Shapes (1)/Three looks", "{there:?}");
            continue;
        };
        for (a, b) in found.subpaths.iter().zip(&path.subpaths) {
            assert!(same_path(a, b, by), "{name}: {a:?} {b:?}");
        }
        assert_eq!((found.opacity, found.blend), (path.opacity, path.blend));
        assert_eq!(found.paints.len(), path.paints.len(), "{name}");
        for (a, b) in found.paints.iter().zip(&path.paints) {
            assert_eq!(a.kind, b.kind, "{name}");
            match (&a.brush, &b.brush) {
                (Brush::Solid(a), Brush::Solid(b)) => assert_eq!(a, b, "{name}"),
                (Brush::Gradient(a), Brush::Gradient(b)) => {
                    assert_eq!(a.stops, b.stops, "{name}");
                    let ends = |g: &Gradient| {
                        let whole = g.linear_ends();
                        [whole.0.x, whole.0.y, whole.1.x, whole.1.y]
                    };
                    if a.kind == GradientKind::Linear {
                        for (i, (a, b)) in ends(a).iter().zip(ends(b)).enumerate() {
                            assert!(near(*a, b + by[i % 2]), "{name}: {a} {b}");
                        }
                    }
                }
                other => panic!("{name}: {other:?}"),
            }
        }
    }
    let texts = |all: &[(String, &AiItem)]| -> Vec<AiText> {
        let one = |(_, i): &(String, &AiItem)| match i {
            AiItem::Text(t) => Some(t.clone()),
            _ => None,
        };
        all.iter().filter_map(one).collect()
    };
    let (texts_before, texts_after) = (texts(&before), texts(&after));
    assert_eq!(texts_after.len(), 3);
    for (a, b) in texts_after.iter().zip(&texts_before) {
        let name = b.name.as_deref();
        assert_eq!(a.name.as_deref(), name);
        assert_eq!(a.text, b.text);
        assert!(
            near(a.rotation, b.rotation) && near(a.slant, b.slant),
            "{name:?}"
        );
        assert!(near(a.scale[0], b.scale[0]) && near(a.scale[1], b.scale[1]));
        let (a, b) = (a.document.as_ref().unwrap(), b.document.as_ref().unwrap());
        assert_eq!(a.box_size, b.box_size);
        assert_eq!(a.runs.len(), b.runs.len(), "{name:?}");
        let end = b.text.chars().count() - 1;
        for i in [0, end] {
            let (a, b) = (a.style_at(i), b.style_at(i));
            assert_eq!((&a.font, a.font_size), (&b.font, b.font_size), "{name:?}");
            assert_eq!((a.fill_color, a.tracking), (b.fill_color, b.tracking));
            assert_eq!(a.leading, b.leading);
            assert_eq!(a.stroke_color, b.stroke_color);
        }
        assert_eq!(a.paragraph.justification, b.paragraph.justification);
    }
    let along = texts_after[2].path.as_ref().expect("on its line");
    assert!(near(along.margins[0], 10.0), "{:?}", along.margins);
    let images = read.images();
    let [dots] = images.as_slice() else {
        panic!("{images:?}")
    };
    let AiItem::Image(given) = &board.layers[1].items[2] else {
        unreachable!()
    };
    assert_eq!(dots.pixels, given.pixels);
    assert_eq!(dots.opacity, 0.75);
    let (a, b) = (dots.to_board.as_coeffs(), given.to_board.as_coeffs());
    assert!((0..6).all(|i| near(a[i], b[i] + if i > 3 { by[i - 4] } else { 0.0 })));
    let group = |name: &str| {
        let found = after.iter().find(|(n, _)| n == name);
        match found.unwrap_or_else(|| panic!("no {name}")).1 {
            AiItem::Group(g) => g,
            other => panic!("{other:?}"),
        }
    };
    let faint = group("组合/Faint group");
    assert_eq!((faint.opacity, faint.blend), (0.4, BlendMode::Screen));
    let clip = group("组合/Faint group/Clipped").clip.as_ref().unwrap();
    assert_eq!(clip.len(), 2);
    assert!(same_path(&clip[0], &leaf(205.0, 222.0), by));
    let mask = group("组合/Seen through").mask.as_ref().unwrap();
    assert!(!mask.inverted && !mask.items.is_empty());
}

/// Every program reads the page itself; that is what BAE reads of it.
#[test]
fn a_pdf_has_the_layers_and_what_is_on_them() {
    let doc = sample();
    let data = write_pdf(&doc);
    put("sample.pdf", &data);
    let read = read_bytes("sample", &data).unwrap();
    let (page, board) = (&read.artboards[0], &doc.artboards[0]);
    assert_eq!(page.size, board.size);
    let about = |l: &AiLayer| (l.name.clone(), l.visible);
    assert_eq!(
        page.layers.iter().map(about).collect::<Vec<_>>(),
        board.layers.iter().map(about).collect::<Vec<_>>()
    );
    let find = |name: &str| page.layers.iter().find(|l| l.name == name).unwrap();
    let paths = |layer: &AiLayer| -> Vec<AiPath> {
        let mut found = Vec::new();
        all(&layer.items, "", &mut found);
        let path = |(_, i): &(String, &AiItem)| match i {
            AiItem::Path(p) => Some(p.clone()),
            _ => None,
        };
        found.iter().filter_map(path).collect()
    };
    let shapes = paths(find("Shapes (1)"));
    let AiItem::Path(dashed) = &board.layers[2].items[0] else {
        unreachable!()
    };
    assert!(same_path(
        &shapes[0].subpaths[0],
        &dashed.subpaths[0],
        [0.0; 2]
    ));
    assert_eq!(shapes[0].paints[0].kind, dashed.paints[0].kind);
    let gradients = |all: &[AiPath]| {
        let brushes = all.iter().flat_map(|p| &p.paints).map(|p| &p.brush);
        brushes.filter(|b| matches!(b, Brush::Gradient(_))).count()
    };
    assert_eq!(gradients(&shapes), 4);
    assert_eq!(gradients(&paths(find("Gradients"))), 6);
    // (Letters are outlines there.)
    assert!(paths(find("Texts")).len() > 40);
}

#[test]
fn an_svg_has_a_group_for_each_layer() {
    let svg = write_svg(&sample());
    put("sample.svg", svg.as_bytes());
    let mut open = Vec::new();
    let mut layers = Vec::new();
    let mut rest = svg.as_str();
    while let Some(at) = rest.find('<') {
        let end = at + rest[at..].find('>').expect("a tag ends");
        let tag = &rest[at + 1..end];
        rest = &rest[end + 1..];
        if tag.starts_with('?') || tag.ends_with('/') {
            continue;
        }
        let name = tag.trim_start_matches('/').split(' ').next().unwrap();
        if tag.starts_with('/') {
            assert_eq!(open.pop(), Some(name.to_owned()), "{tag}");
            continue;
        }
        assert_eq!(
            tag.contains("i:layer"),
            open.len() == 1 && name == "g",
            "{tag}"
        );
        let of = tag
            .split_once("data-name=\"")
            .map(|(_, n)| n.split_once('"').unwrap().0);
        if open.len() == 1 && name == "g" {
            layers.extend(of.map(str::to_owned));
        }
        open.push(name.to_owned());
    }
    assert!(open.is_empty(), "{open:?}");
    let wanted = ["Away_too", "Gradients", "Shapes (1)", "组合", "Texts"];
    assert_eq!(layers, wanted);
    assert!(svg.contains(">Hello (you) </tspan>") && svg.contains("stop-opacity=\"0.25\""));
}

#[test]
fn stretched_and_raised_letters_are_the_same_in_an_svg() {
    let mut document = TextDocument::new("wide2", "HelveticaNeue-Bold", 40.0);
    document.style.horizontal_scale = 150.0;
    let mut raised = document.style.clone();
    raised.horizontal_scale = 100.0;
    raised.baseline_option = BaselineOption::Superscript;
    document.runs = vec![StyleRun {
        start: 4,
        style: raised,
    }];
    let mut text = AiText::new("wide2", "HelveticaNeue-Bold", 40.0);
    text.document = Some(Box::new(document));
    let place = Affine::translate((20.0, 100.0));
    let mut layer = AiLayer::new("Letters");
    layer.items = vec![AiItem::Text(text.placed(place).expect("a place"))];
    let mut board = Artboard::new("Frame", [300.0, 150.0]);
    board.layers = vec![layer];
    let svg = write_svg(&AiDocument {
        artboards: vec![board],
        ..AiDocument::default()
    });
    put("stretched.svg", svg.as_bytes());
    // One text for each way to stretch, both in one group.
    assert!(svg.contains("matrix(1.5 0 0 1 20 100)"), "{svg}");
    assert!(svg.contains("matrix(1 0 0 1 20 100)"), "{svg}");
    let raised = svg.lines().find(|l| l.contains(">2</tspan>")).unwrap();
    let number = |name: &str| -> f64 {
        let (_, rest) = raised.split_once(&format!(" {name}=\"")).unwrap();
        rest.split_once('"').unwrap().0.parse().unwrap()
    };
    assert!(number("x") > 80.0 && number("y") < -5.0, "{raised}");
    assert!(near(number("font-size"), 40.0 * 0.583), "{raised}");
}

#[test]
fn a_thousand_objects_are_written_at_once() {
    let mut layer = AiLayer::new("Many");
    let one = |i: usize| {
        let (x, y) = ((i % 40) as f64 * 10.0, (i / 40) as f64 * 10.0);
        let path =
            AiPath::new(vec![leaf(x, y)]).with_paint(fill([i as f32 / 1000.0, 0.5, 0.0, 1.0]));
        AiItem::Path(named(&format!("Leaf {i}"), path))
    };
    layer.items = (0..1000).map(one).collect();
    let mut board = Artboard::new("Frame", [400.0, 300.0]);
    board.layers.push(layer);
    let doc = AiDocument {
        artboards: vec![board],
        ..AiDocument::default()
    };
    let began = std::time::Instant::now();
    let data = write_native(&doc);
    let native = began.elapsed();
    println!("1000 objects: {native:?}, {} bytes", data.len());
    put("many.ai", &data);
    let read = read_native(&data).unwrap();
    assert_eq!(read.doc.artboards[0].layers[0].items.len(), 1000);
}
