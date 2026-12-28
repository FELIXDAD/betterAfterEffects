//! SVG and plain PDF files as drawings: opened, placed into another one, and as they were written.

use bae_draw::{NewArt, NewKind};
use bae_interop_ai::{AiEffect, AiGroup, AiItem, AiPath, FileKind, read_bytes, sniff};
use bae_model::{AuthorId, CommandError, CommandRegistry, PrimPath, PrimType, Stage, Value};
use bae_vector::kurbo::Rect;
use bae_vector::{Brush, GradientKind, PaintKind};
use serde_json::json;

const ART: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<!-- Something Illustrator could have written. -->
<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "svg11.dtd" [ <!ENTITY ns_svg "http://www.w3.org/2000/svg"> ]>
<svg xmlns="&ns_svg;" xmlns:xlink="http://www.w3.org/1999/xlink" width="200" height="100" viewBox="0 0 400 200">
  <style>.a { fill: #ff0000; stroke: #0000ff; stroke-width: 4 } .b { opacity: .5 }</style>
  <defs>
    <linearGradient id="base"><stop offset="0" stop-color="lime"/><stop offset="100%" stop-color="blue" stop-opacity=".5"/></linearGradient>
    <linearGradient id="turned" xlink:href="#base" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="100" y2="0"/>
    <radialGradient id="round" xlink:href="#base"/>
    <clipPath id="cut"><rect x="0" y="0" width="50" height="50"/></clipPath>
    <mask id="soft"><rect width="400" height="200" fill="white"/></mask>
    <filter id="shadow"><feOffset dx="2" dy="4"/><feGaussianBlur stdDeviation="3"/>
      <feColorMatrix type="matrix" values="0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0.25 0"/>
      <feBlend in2="SourceGraphic"/></filter>
    <pattern id="dots" width="20" height="10" patternUnits="userSpaceOnUse"><circle cx="5" cy="5" r="2"/></pattern>
    <g id="twice"><rect width="10" height="10"/></g>
  </defs>
  <rect id="Red_x20_box" class="a b" x="20" y="40" width="100" height="60"/>
  <g id="Group" transform="translate(100 0) scale(2)">
    <circle cx="10" cy="10" r="10" fill="url(#turned)"/>
    <ellipse cx="10" cy="10" rx="10" ry="5" style="fill:url(#round)"/>
  </g>
  <path d="M0 0h10v10z" clip-path="url(#cut)" mask="url(#soft)" filter="url(#shadow)"/>
  <rect id="Dotted" width="100" height="100" fill="url(#dots)"/>
  <use href="#twice" x="30" y="50" fill="tomato"/>
  <polyline points="0,0 10,10 20,0" fill="none"/>
  <text x="10" y="150" font-family="Nowhere" font-size="20"><tspan x="10" dy="0">One</tspan><tspan x="10" dy="24">Two <tspan fill="red">red</tspan></tspan></text>
</svg>"##;

fn items() -> Vec<AiItem> {
    let doc = read_bytes("art", ART.as_bytes()).unwrap();
    assert_eq!(doc.artboards.len(), 1);
    let board = &doc.artboards[0];
    assert_eq!((board.size, board.layers.len()), ([200.0, 100.0], 1));
    // As in the file: what is lowest first.
    board.layers[0].items.iter().rev().cloned().collect()
}

fn path(item: &AiItem) -> &AiPath {
    match item {
        AiItem::Path(path) => path,
        other => panic!("no path: {other:?}"),
    }
}

fn group(item: &AiItem) -> &AiGroup {
    match item {
        AiItem::Group(group) => group,
        other => panic!("no group: {other:?}"),
    }
}

fn area(path: &AiPath) -> Rect {
    use bae_vector::kurbo::Shape as _;
    let all = path.subpaths.iter().map(bae_vector::path::to_bez_path);
    all.map(|p| p.bounding_box())
        .reduce(|a, b| a.union(b))
        .unwrap()
}

#[test]
fn an_svg_is_what_it_draws() {
    assert_eq!(sniff(ART.as_bytes()), FileKind::Svg);
    let all = items();
    let names: Vec<_> = all.iter().map(|i| i.name().unwrap_or("-")).collect();
    assert_eq!(names, ["Red box", "Group", "-", "Dotted", "-", "-"]);
    // Half as large as its numbers, which is what the viewBox says; its look is that of its classes.
    let red = path(&all[0]);
    assert_eq!(area(red), Rect::new(10.0, 20.0, 60.0, 50.0));
    assert_eq!(red.opacity, 0.5);
    let [stroke, fill] = red.paints.as_slice() else {
        panic!("{:?}", red.paints)
    };
    assert_eq!(fill.brush, Brush::Solid([1.0, 0.0, 0.0, 1.0]));
    let PaintKind::Stroke(line) = &stroke.kind else {
        panic!("{stroke:?}")
    };
    assert!((line.width - 2.0).abs() < 1e-9);
    // (Nothing paints the polyline: it is not there.)
    let inside = group(&all[1]);
    let [oval, circle] = inside.items.as_slice() else {
        panic!("{inside:?}")
    };
    let gradient = |item: &AiItem| match &path(item).paints[0].brush {
        Brush::Gradient(g) => g.clone(),
        other => panic!("{other:?}"),
    };
    let line = gradient(circle);
    assert_eq!(line.kind, GradientKind::Linear);
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-6, "{a} {b}");
    // 0 and 100, twice and then half as large, from 100 / 2 on.
    near(line.start.x, 50.0);
    near(line.end.x, 150.0);
    assert_eq!(line.stops[1].color, [0.0, 0.0, 1.0, 0.5]);
    // An ellipse is a circle that is not as high.
    let round = gradient(oval);
    assert!(matches!(round.kind, GradientKind::Radial { .. }));
    let [a, _, _, d, ..] = round.transform.as_coeffs();
    near(d / a, 0.5);
}

#[test]
fn clips_masks_and_shadows_are_of_a_group() {
    let all = items();
    let cut = group(&all[2]);
    assert!(cut.clip.is_some() && cut.mask.is_some());
    let [
        AiEffect::Shadow {
            offset,
            blur,
            light,
        },
    ] = cut.effects.as_slice()
    else {
        panic!("{:?}", cut.effects)
    };
    assert_eq!((*offset, *blur), ([1.0, 2.0], 1.5));
    assert_eq!((light.color, light.opacity), ([0.0; 3], 0.25));
    let AiItem::Image(dotted) = &all[3] else {
        panic!("{:?}", all[3])
    };
    let tile = dotted.tile.as_ref().unwrap();
    // (A piece has as many pixels as points on the page.)
    assert_eq!((tile.size, tile.items.len()), ([10, 5], 1));
    let used = group(&all[4]);
    let box_ = path(&used.items[0]);
    assert_eq!(area(box_), Rect::new(15.0, 25.0, 20.0, 30.0));
    assert!(matches!(box_.paints[0].brush, Brush::Solid([1.0, ..])));
}

#[test]
fn lines_of_one_text_are_one_text() {
    let all = items();
    let AiItem::Text(text) = &all[5] else {
        panic!("{:?}", all[5])
    };
    assert_eq!(text.text, "One\rTwo red");
    assert_eq!((text.font.as_str(), text.size), ("Nowhere", 20.0));
    assert_eq!((text.position, text.scale), ([5.0, 75.0], [50.0, 50.0]));
    let document = text.document.as_ref().unwrap();
    assert_eq!(document.style.leading, Some(24.0));
    let runs: Vec<_> = document.runs.iter().map(|r| r.start).collect();
    assert_eq!(runs, [8]);
    assert_eq!(document.runs[0].style.fill_color, [1.0, 0.0, 0.0, 1.0]);
}

struct Desk {
    stage: Stage,
    me: AuthorId,
    commands: CommandRegistry,
    folder: tempfile::TempDir,
}

impl Desk {
    fn new() -> Self {
        let mut commands = CommandRegistry::with_builtins();
        bae_draw::register_commands(&mut commands).unwrap();
        bae_interop_ai::register_commands(&mut commands).unwrap();
        Self {
            stage: Stage::new(),
            me: AuthorId::new("user:me").unwrap(),
            commands,
            folder: tempfile::tempdir().unwrap(),
        }
    }

    fn run(&mut self, id: &str, params: serde_json::Value) -> serde_json::Value {
        let done = self.commands.execute(&mut self.stage, &self.me, id, params);
        done.unwrap_or_else(|e| panic!("{id}: {e}")).output
    }

    fn file(&self, name: &str, data: &[u8]) -> std::path::PathBuf {
        let file = self.folder.path().join(name);
        std::fs::write(&file, data).unwrap();
        file
    }

    fn open(&mut self, file: &std::path::Path) -> PrimPath {
        let made = self.run("drawing.open", json!({ "file": file }));
        PrimPath::new(made["path"].as_str().unwrap()).unwrap()
    }
}

#[test]
fn an_svg_opens_as_a_drawing() {
    let mut desk = Desk::new();
    let file = desk.file("art.svg", ART.as_bytes());
    let drawing = desk.open(&file);
    let stage = &desk.stage;
    let boards = bae_draw::query::artboards(stage, &drawing);
    let info = bae_draw::query::artboard_info(stage, &boards[0]).unwrap();
    assert_eq!((boards.len(), info.size), (1, [200.0, 100.0]));
    // Nothing says that it is from a file of Illustrator's.
    assert!(stage.prim(&drawing).unwrap().value("ai:of").is_none());
    let layers = bae_draw::query::layers(stage, &drawing);
    let all = bae_draw::query::artwork(stage, &layers[0]);
    assert_eq!(all.len(), 6);
    let red = stage.prim(all.last().unwrap()).unwrap();
    assert_eq!(red.display_name(), "Red box");
    assert_eq!(red.value("transform:opacity"), Some(&Value::Float(50.0)));
    assert_eq!(red.value("stroke:width"), Some(&Value::Float(2.0)));
    // The pattern is one, and what is painted with it is a path.
    let dotted = stage.prim(&all[2]).unwrap();
    assert!(dotted.is_a(&PrimType::ART_PATH));
    let kind = dotted.value("fill:kind").and_then(Value::as_str);
    assert_eq!(kind, Some("pattern"));
    let pattern = dotted.value("fill:pattern").and_then(Value::as_prim_ref);
    assert!(stage.has_prim(pattern.unwrap()));
}

#[test]
fn a_file_is_placed_as_a_group() {
    let mut desk = Desk::new();
    let file = desk.file("art.svg", ART.as_bytes());
    let made = desk.run("drawing.create", json!({ "name": "Page" }));
    let layer = made["layer"].clone();
    let params = json!({"within": layer, "file": file, "at": [100, 200], "size": [400, 200]});
    let placed = desk.run("art.place_artwork", params);
    let group = PrimPath::new(placed["paths"][0].as_str().unwrap()).unwrap();
    let stage = &desk.stage;
    assert_eq!(stage.prim(&group).unwrap().display_name(), "art.svg");
    let red = bae_draw::query::artwork(stage, &group).pop().unwrap();
    // Twice as large, from there on, and its stroke, too.
    let within = bae_draw::place::in_drawing(stage, &group);
    let area = bae_draw::place::bounds(stage, &red, within).unwrap();
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-6, "{a} {b}");
    near(area.x0, 120.0);
    near(area.y0, 240.0);
    near(area.width(), 100.0);
    let width = stage.prim(&red).unwrap().value("stroke:width").cloned();
    assert_eq!(width, Some(Value::Float(4.0)));
    // It is one step.
    desk.stage.undo(&desk.me);
    assert!(!desk.stage.has_prim(&group));
}

/// What a drawing is written as is read as that again.
#[test]
fn what_was_exported_comes_back() {
    let mut desk = Desk::new();
    let red = NewArt {
        name: Some("Red".into()),
        kind: NewKind::Shape {
            shape: "rectangle".into(),
            at: [100.0, 60.0],
            size: [80.0, 40.0],
        },
        set: [
            ("fill:kind".to_owned(), Value::Enum("color".into())),
            ("fill:color".to_owned(), Value::Color([1.0, 0.0, 0.0, 1.0])),
        ]
        .into(),
        mask: None,
        effects: Vec::new(),
    };
    let new = json!({"name": "Page", "artboards": [{"size": [300, 200]}]});
    let made = desk.run("drawing.create", new);
    let drawing = PrimPath::new(made["path"].as_str().unwrap()).unwrap();
    let layer = PrimPath::new(made["layer"].as_str().unwrap()).unwrap();
    let add = |tx: &mut bae_model::Transaction<'_>| -> Result<_, CommandError> {
        bae_draw::build::artwork(tx, &layer, vec![red])
    };
    desk.stage.transact(&desk.me, "art", add).unwrap();
    let boards = bae_draw::query::artboards(&desk.stage, &drawing);
    let pages = bae_interop_ai::export::Pages::Artboards(boards);
    let sources = bae_draw::scene::NoSources;
    let doc = bae_interop_ai::export::document(&desk.stage, &drawing, &sources, &pages);
    let svg = bae_interop_ai::write_svg(&doc).into_bytes();
    let pdf = bae_interop_ai::write_plain_pdf(&doc);
    for (name, data) in [("again.svg", svg), ("again.pdf", pdf)] {
        let file = desk.file(name, &data);
        let drawing = desk.open(&file);
        let stage = &desk.stage;
        let layers = bae_draw::query::layers(stage, &drawing);
        let mut at = bae_draw::query::artwork(stage, &layers[0]);
        while let [one] = at.as_slice()
            && stage.prim(one).unwrap().is_a(&PrimType::ART_GROUP)
        {
            at = bae_draw::query::artwork(stage, one);
        }
        let red = at.pop().unwrap();
        let color = stage.prim(&red).unwrap().value("fill:color").cloned();
        assert_eq!(color, Some(Value::Color([1.0, 0.0, 0.0, 1.0])), "{name}");
        let within = bae_draw::place::in_drawing(stage, &red.parent().unwrap());
        let area = bae_draw::place::bounds(stage, &red, within).unwrap();
        for (is, was) in [(area.x0, 60.0), (area.y0, 40.0), (area.x1, 140.0)] {
            assert!((is - was).abs() < 0.01, "{name}: {area:?}");
        }
    }
}

/// What is copied for Illustrator is what is pasted from there: only what was copied, still live.
#[test]
fn a_copy_for_other_programs_is_pasted_again() {
    let mut desk = Desk::new();
    let file = desk.file("art.svg", ART.as_bytes());
    let drawing = desk.open(&file);
    let layer = bae_draw::query::layers(&desk.stage, &drawing).remove(0);
    let all = bae_draw::query::artwork(&desk.stage, &layer);
    // The red box, and the circle in the group below it in the list.
    let red = all[5].clone();
    let circle = bae_draw::query::artwork(&desk.stage, &all[4])
        .pop()
        .unwrap();
    let sources = bae_draw::scene::NoSources;
    let of = [red, circle];
    let [native, pdf] = bae_interop_ai::copy_of(&desk.stage, &drawing, &of, &sources).unwrap();
    let paint = |desk: &Desk, path: &PrimPath| {
        let view = desk.stage.prim(path).unwrap();
        let kind = view.value("fill:kind").and_then(Value::as_str);
        kind.unwrap_or("none").to_owned()
    };
    let made = desk.run("drawing.create", json!({ "name": "Page" }));
    let page = made["layer"].clone();
    for (own, pdf) in [(Some(native.as_slice()), None), (None, Some((pdf, None)))] {
        let is_own = own.is_some();
        let read = bae_interop_ai::copied_drawing(own, || pdf).unwrap();
        let read = bae_interop_ai::read_ahead(read);
        let params = json!({"within": page, "read": read, "middle": [500, 400]});
        let done = desk.run("art.place_artwork", params);
        let paths: Vec<PrimPath> = done["paths"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| PrimPath::new(p.as_str().unwrap()).unwrap())
            .collect();
        let mut leaves = Vec::new();
        let mut open = paths.clone();
        while let Some(path) = open.pop() {
            match desk.stage.prim(&path).unwrap().is_a(&PrimType::ART_GROUP) {
                true => open.extend(bae_draw::query::artwork(&desk.stage, &path)),
                false => leaves.push(paint(&desk, &path)),
            }
        }
        leaves.sort_unstable();
        assert_eq!(leaves, ["color", "gradient"], "own data: {is_own}");
        let area = paths.iter().filter_map(|path| {
            let within = bae_draw::place::in_drawing(&desk.stage, &path.parent().unwrap());
            bae_draw::place::bounds(&desk.stage, path, within)
        });
        let area = area.reduce(|a, b| a.union(b)).unwrap();
        let middle = area.center();
        assert!((middle.x - 500.0).abs() < 1e-3 && (middle.y - 400.0).abs() < 1e-3);
        desk.stage.undo(&desk.me);
    }
}

/// File ▸ Document Color Mode: every color gets inks and looks as these do; in RGB they are gone,
/// and it goes on looking so. An .ai file is what the drawing is.
#[test]
fn a_drawing_gets_inks_and_loses_them() {
    let mut desk = Desk::new();
    let file = desk.file("art.svg", ART.as_bytes());
    let drawing = desk.open(&file);
    let layer = bae_draw::query::layers(&desk.stage, &drawing).remove(0);
    let all = bae_draw::query::artwork(&desk.stage, &layer);
    let circle = bae_draw::query::artwork(&desk.stage, &all[4])
        .pop()
        .unwrap();
    let of = |desk: &Desk, path: &PrimPath, attr: &str| {
        desk.stage.prim(path).unwrap().value(attr).cloned()
    };
    let saved = |desk: &Desk| {
        let sources = bae_draw::scene::NoSources;
        let saved = bae_interop_ai::save_drawing(&desk.stage, &drawing, &sources, None);
        bae_interop_ai::open_drawing(&saved.unwrap().data)
            .unwrap()
            .cmyk
    };
    assert!(!saved(&desk));
    let mode = |mode: &str| json!({ "drawing": drawing, "mode": mode });
    desk.run("drawing.set_color_mode", mode("cmyk"));
    let Some(Value::FloatList(ink)) = of(&desk, &all[5], "fill:ink") else {
        panic!("no inks")
    };
    // (Red is magenta and yellow.)
    assert!(ink[1] > 0.8 && ink[2] > 0.8 && ink[0] < 0.2, "{ink:?}");
    let Some(Value::FloatList(inks)) = of(&desk, &circle, "fill:color_inks") else {
        panic!("no inks")
    };
    assert_eq!(inks.len(), 8);
    let red = of(&desk, &all[5], "fill:color");
    assert_ne!(red, Some(Value::Color([1.0, 0.0, 0.0, 1.0])));
    assert!(saved(&desk));
    desk.run("drawing.set_color_mode", mode("rgb"));
    assert_eq!(of(&desk, &all[5], "fill:ink"), None);
    assert_eq!(of(&desk, &circle, "fill:color_inks"), None);
    assert_eq!(of(&desk, &all[5], "fill:color"), red);
    assert!(!saved(&desk));
}
