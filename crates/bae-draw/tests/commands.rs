//! The commands of drawings, as scripts and tools call them.

use std::collections::BTreeMap;

use bae_draw::{place, query, shape, swatches};
use bae_model::outline::Outline;
use bae_model::{
    AuthorId, CommandRegistry, PrimPath, PrimType, Stage, StyleRun, SublayerId, TextDocument, Value,
};
use bae_vector::kurbo::Affine;
use serde_json::{Value as Json, json};

struct Person {
    stage: Stage,
    commands: CommandRegistry,
    author: AuthorId,
}

fn root() -> SublayerId {
    SublayerId::root()
}

fn p(path: &Json) -> PrimPath {
    PrimPath::new(path.as_str().unwrap()).unwrap()
}

fn color(red: f64) -> Json {
    json!({"type": "color", "value": [red, 0.0, 0.0, 1.0]})
}

fn kind(kind: &str) -> Json {
    json!({"type": "enum", "value": kind})
}

fn number(v: f64) -> Json {
    json!({"type": "float", "value": v})
}

fn rectangle(name: &str, at: [f64; 2], size: [f64; 2]) -> Json {
    json!({"kind": "shape", "shape": "rectangle", "name": name, "at": at, "size": size})
}

impl Person {
    fn new(name: &str) -> Self {
        let mut commands = CommandRegistry::with_builtins();
        bae_draw::register_commands(&mut commands).unwrap();
        Person {
            stage: Stage::new(),
            commands,
            author: AuthorId::new(&format!("user:{name}")).unwrap(),
        }
    }

    fn run(&mut self, id: &str, params: Json) -> Json {
        self.tries(id, params)
            .unwrap_or_else(|e| panic!("{id}: {e}"))
    }

    fn tries(&mut self, id: &str, params: Json) -> Result<Json, String> {
        let run = self
            .commands
            .execute(&mut self.stage, &self.author, id, params);
        run.map(|out| out.output).map_err(|e| e.to_string())
    }

    fn undo(&mut self) {
        self.stage.undo(&self.author.clone()).unwrap();
    }

    fn text(&self) -> String {
        serde_json::to_string_pretty(&self.stage.flatten()).unwrap()
    }

    fn value(&self, path: &Json, attr: &str) -> Option<Value> {
        self.stage.prim(&p(path)).unwrap().value(attr).cloned()
    }

    fn takes(&mut self, other: &Person) {
        let has = self.stage.sublayer(&root()).unwrap().version();
        let layer = other.stage.sublayer(&root()).unwrap();
        let update = layer.export_updates(&has).unwrap();
        self.stage.import_updates(&root(), &update).unwrap();
    }

    /// Names of what is in `within`, topmost first; groups with what is in them.
    fn names(&self, within: &PrimPath) -> String {
        let one = |art: &PrimPath| {
            let view = self.stage.prim(art).unwrap();
            let name = view.value("name").and_then(Value::as_str).unwrap_or("?");
            match view.is_a(&PrimType::ART_PATH) {
                true => name.to_owned(),
                false => format!("{name}({})", self.names(art)),
            }
        };
        let all: Vec<String> = query::artwork(&self.stage, within)
            .iter()
            .map(one)
            .collect();
        all.join(" ")
    }

    /// Where every path of the drawing is seen, by its name.
    fn seen(&self, drawing: &Json) -> BTreeMap<String, [i64; 4]> {
        let mut out = BTreeMap::new();
        let mut open = query::layers(&self.stage, &p(drawing));
        while let Some(art) = open.pop() {
            let view = self.stage.prim(&art).unwrap();
            if let (Some(name), true) = (view.value("name"), view.is_a(&PrimType::ART_PATH)) {
                let within = place::in_drawing(&self.stage, &art.parent().unwrap());
                let is = place::bounds(&self.stage, &art, within).unwrap();
                let all = [is.x0, is.y0, is.x1, is.y1].map(|v| (v * 100.0).round() as i64);
                out.insert(name.as_str().unwrap().to_owned(), all);
            }
            open.extend(query::artwork(&self.stage, &art));
        }
        out
    }
}

fn exchange(a: &mut Person, b: &mut Person) {
    a.takes(b);
    b.takes(a);
    assert_eq!(a.text(), b.text());
}

/// A drawing with `a`, `b`, `c` in its layer, `a` on top.
fn abc(who: &mut Person) -> (Json, Json, [Json; 3]) {
    let made = who.run("drawing.create", json!({}));
    let layer = made["layer"].clone();
    let objects = json!([
        rectangle("a", [100.0, 100.0], [20.0, 20.0]),
        rectangle("b", [200.0, 100.0], [40.0, 20.0]),
        rectangle("c", [300.0, 100.0], [20.0, 60.0]),
    ]);
    let all = who.run("art.create", json!({"within": layer, "objects": objects}));
    let paths = [0, 1, 2].map(|i| all["paths"][i].clone());
    (made["path"].clone(), layer, paths)
}

#[test]
fn a_new_drawing_has_an_artboard_and_a_layer_and_is_one_step() {
    let mut me = Person::new("me");
    let empty = me.text();
    let boards = json!([{"size": [800.0, 600.0]}, {"name": "Back"}]);
    let made = me.run(
        "drawing.create",
        json!({"artboards": boards, "color_mode": "cmyk", "bleed": [9.0, 9.0, 9.0, 9.0], "units": "mm"}),
    );
    let drawing = p(&made["path"]);
    let info = query::drawing_info(&me.stage, &drawing).unwrap();
    assert_eq!((info.name.as_str(), info.cmyk), ("Drawing 1", true));
    let boards = query::artboards(&me.stage, &drawing);
    let boards = boards
        .iter()
        .map(|b| query::artboard_info(&me.stage, b).unwrap());
    let boards: Vec<_> = boards.map(|b| (b.name, b.origin, b.size)).collect();
    let expected = [
        ("Artboard 1".to_owned(), [0.0, 0.0], [800.0, 600.0]),
        ("Back".to_owned(), [820.0, 0.0], [1920.0, 1080.0]),
    ];
    assert_eq!(boards, expected);
    assert_eq!(query::layers(&me.stage, &drawing), [p(&made["layer"])]);
    assert_eq!(me.value(&made["layer"], "name"), Some("Layer 1".into()));
    let second = me.run("drawing.create", json!({}));
    assert_eq!(me.value(&second["path"], "name"), Some("Drawing 2".into()));
    me.run(
        "drawing.update",
        json!({"drawing": made["path"], "name": "Logo", "resolution": 72.0}),
    );
    assert_eq!(
        me.value(&made["path"], "raster:resolution"),
        Some(Value::Float(72.0))
    );
    assert!(
        me.tries(
            "drawing.update",
            json!({"drawing": made["path"], "units": "miles"})
        )
        .is_err()
    );
    (0..3).for_each(|_| me.undo());
    assert_eq!(me.text(), empty);
}

#[test]
fn objects_are_placed_about_their_middle() {
    let mut me = Person::new("me");
    let (drawing, layer, [_, b, _]) = abc(&mut me);
    let outline = json!([{"closed": true, "anchors": [[10.0, 10.0], [30.0, 10.0], [30.0, 50.0]]}]);
    let object = json!({"kind": "path", "name": "t", "outline": outline,
        "set": {"fill:kind": kind("color"), "fill:color": color(1.0)}});
    let group = json!({"kind": "group", "name": "g",
        "objects": [object, rectangle("r", [0.0, 0.0], [10.0, 10.0])]});
    let made = me.run(
        "art.create",
        json!({"within": layer, "above": b, "objects": [group]}),
    );
    assert_eq!(me.names(&p(&layer)), "a g(t r) b c");
    assert_eq!(me.seen(&drawing)["t"], [1000, 1000, 3000, 5000]);
    let group = p(&made["paths"][0]);
    assert_eq!(
        me.stage.prim(&group).unwrap().value("transform:position"),
        Some(&Value::Vec2([12.5, 22.5]))
    );
    let inner = query::artwork(&me.stage, &group);
    let inner = me.stage.prim(&inner[0]).unwrap();
    assert_eq!(
        inner.value("transform:position"),
        Some(&Value::Vec2([20.0, 30.0]))
    );
    let own = shape::outline(&inner).unwrap();
    assert_eq!(own.contours[0].anchors[0].at, [-10.0, -20.0]);
    // Nothing of a refused command stays.
    let before = me.text();
    let wrong = json!([rectangle("x", [0.0, 0.0], [1.0, 1.0]), {"kind": "group", "objects": []}]);
    assert!(
        me.tries("art.create", json!({"within": layer, "objects": wrong}))
            .is_err()
    );
    assert_eq!(me.text(), before);
}

#[test]
fn transforms_write_what_they_change() {
    let mut me = Person::new("me");
    let (drawing, _, [a, b, _]) = abc(&mut me);
    let numbers = |me: &Person, of: &Json| place::Placed::of(&me.stage.prim(&p(of)).unwrap());
    me.run(
        "art.transform",
        json!({"objects": [a, b], "move": [5.0, -5.0]}),
    );
    assert_eq!(numbers(&me, &a).position, [105.0, 95.0]);
    assert_eq!(me.value(&a, "transform:scale"), None);
    me.undo();
    // About the middle of both: (155, 100).
    me.run(
        "art.transform",
        json!({"objects": [a, b], "scale": [200.0, 200.0]}),
    );
    assert_eq!(me.seen(&drawing)["a"], [2500, 8000, 6500, 12000]);
    assert_eq!(me.seen(&drawing)["b"], [20500, 8000, 28500, 12000]);
    me.undo();
    me.run(
        "art.transform",
        json!({"objects": [a, b], "rotate": 90.0, "each": true}),
    );
    let seen = me.seen(&drawing);
    assert_eq!(
        (seen["a"], seen["b"]),
        ([9000, 9000, 11000, 11000], [19000, 8000, 21000, 12000])
    );
    assert_eq!(
        me.value(&b, "transform:position"),
        Some(Value::Vec2([200.0, 100.0]))
    );
    me.undo();
    // About a point given, with what is painted with as large.
    let strokes = json!({"stroke:kind": kind("color"), "stroke:width": number(3.0),
        "stroke:dashes": {"type": "float_list", "value": [4.0, 2.0]}});
    me.run("art.set_look", json!({"objects": [a], "set": strokes}));
    let twice =
        json!({"objects": [a], "about": [0.0, 0.0], "scale": [200.0, 200.0], "strokes": true});
    me.run("art.transform", twice);
    assert_eq!(me.seen(&drawing)["a"], [18000, 18000, 22000, 22000]);
    assert_eq!(me.value(&a, "stroke:width"), Some(Value::Float(6.0)));
    assert_eq!(
        me.value(&a, "stroke:dashes"),
        Some(Value::FloatList(vec![8.0, 4.0]))
    );
    assert!(
        me.tries(
            "art.transform",
            json!({"objects": [a], "scale": [0.0, 100.0]})
        )
        .is_err()
    );
}

/// A pattern goes with its object or stays on the page.
#[test]
fn patterns_stay_if_they_are_to() {
    let mut me = Person::new("me");
    let (_, _, [a, b, _]) = abc(&mut me);
    let group = me.run("art.group", json!({"objects": [a, b]}))["path"].clone();
    let inner = query::artwork(&me.stage, &p(&group));
    let set = json!({"fill:kind": kind("pattern"),
        "fill:pattern_at": {"type": "float_list", "value": [2.0, 0.0, 0.0, 2.0, 7.0, 8.0]}});
    me.run("art.set_look", json!({"objects": [inner[0]], "set": set}));
    let on_page = |me: &Person| {
        let view = me.stage.prim(&inner[0]).unwrap();
        let Some(Value::FloatList(at)) = view.value("fill:pattern_at") else {
            panic!("no pattern")
        };
        let at = bae_vector::kurbo::Affine::new(at.as_slice().try_into().unwrap());
        let at = place::in_drawing(&me.stage, &inner[0]) * at;
        at.as_coeffs().map(|v| (v * 1e4).round() as i64)
    };
    let before = on_page(&me);
    let turn = |patterns: bool| json!({"objects": [group], "rotate": 30.0, "scale": [150.0, 80.0], "patterns": patterns});
    me.run("art.transform", turn(false));
    assert_eq!(on_page(&me), before);
    me.run("art.transform", turn(true));
    assert_ne!(on_page(&me), before);
}

#[test]
fn fills_and_strokes_are_added_moved_and_removed() {
    let mut me = Person::new("me");
    let (_, _, [a, b, _]) = abc(&mut me);
    let items = |me: &Person, of: &Json| bae_draw::look::items(&me.stage.prim(&p(of)).unwrap());
    let before = me.text();
    let ink = json!({"type": "float_list", "value": [0.0, 1.0, 1.0, 0.0]});
    me.run(
        "art.set_look",
        json!({"objects": [a, b], "set": {"fill:kind": kind("color"), "fill:ink": ink}}),
    );
    // Another color, not by its ink any more.
    me.run(
        "art.set_look",
        json!({"objects": [a], "set": {"fill:color": color(0.5)}}),
    );
    assert_eq!(me.value(&a, "fill:ink"), None);
    assert!(me.value(&b, "fill:ink").is_some());
    let add = json!([{"item": "stroke", "set": {"width": number(4.0)}}, {"item": "fill", "above": "fill"}]);
    let added = me.run("art.set_look", json!({"objects": [a, b], "add": add}))["added"].clone();
    let [stroke, fill] = [0, 1].map(|i| added[i].as_str().unwrap().to_owned());
    assert_eq!(items(&me, &b), [&stroke, "stroke", &fill, "fill"]);
    assert_eq!(
        me.value(&b, &format!("{stroke}:width")),
        Some(Value::Float(4.0))
    );
    let order = json!(["fill", stroke, fill, "stroke"]);
    me.run("art.set_look", json!({"objects": [a], "order": order}));
    assert_eq!(items(&me, &a), ["fill", &stroke, &fill, "stroke"]);
    assert!(
        me.tries("art.set_look", json!({"objects": [a], "order": ["fill"]}))
            .is_err()
    );
    me.run("art.set_look", json!({"objects": [a], "remove": [stroke]}));
    assert_eq!(items(&me, &a), ["fill", &fill, "stroke"]);
    assert_eq!(me.value(&a, &format!("{stroke}:width")), None);
    let other = json!({"objects": [a], "set": {format!("{stroke}:width"): number(1.0)}});
    assert!(me.tries("art.set_look", other).is_err());
    assert!(
        me.tries(
            "art.set_look",
            json!({"objects": [a], "set": {"name": kind("x")}})
        )
        .is_err()
    );
    (0..5).for_each(|_| me.undo());
    assert_eq!(me.text(), before);
}

#[test]
fn anchors_are_counted_as_they_were() {
    let mut me = Person::new("me");
    let (_, layer, [a, ..]) = abc(&mut me);
    let points = |me: &Person, of: &Json| -> Vec<[f64; 2]> {
        let outline: Outline = shape::outline(&me.stage.prim(&p(of)).unwrap()).unwrap();
        outline.anchors().map(|a| a.at).collect()
    };
    // A live shape is a path from then on.
    let changes = json!([
        {"do": "delete", "contour": 0, "anchor": 1},
        {"do": "insert", "contour": 0, "anchor": 1, "at": [1.0, 0.0]},
        {"do": "insert", "contour": 0, "anchor": 1, "at": [2.0, 0.0]},
        {"do": "set", "contour": 0, "anchor": 3, "at": [-10.0, 12.0], "out": [0.0, -3.0]},
        {"do": "insert", "contour": 0, "anchor": 4, "at": [3.0, 0.0]},
    ]);
    me.run("art.set_path", json!({"path": a, "changes": changes}));
    let expected = [
        [-10.0, -10.0],
        [1.0, 0.0],
        [2.0, 0.0],
        [10.0, 10.0],
        [-10.0, 12.0],
        [3.0, 0.0],
    ];
    assert_eq!(points(&me, &a), expected);
    assert_eq!(me.value(&a, "shape:kind"), Some(Value::Enum("none".into())));
    me.undo();
    assert_eq!(
        me.value(&a, "shape:kind"),
        Some(Value::Enum("rectangle".into()))
    );
    let gone: Vec<Json> = (0..4)
        .map(|i| json!({"do": "delete", "contour": 0, "anchor": i}))
        .collect();
    assert!(
        me.tries("art.set_path", json!({"path": a, "changes": gone}))
            .is_err()
    );
    let far = json!([{"do": "set", "contour": 0, "anchor": 4, "at": [0.0, 0.0]}]);
    assert!(
        me.tries("art.set_path", json!({"path": a, "changes": far}))
            .is_err()
    );
    assert!(
        me.tries("art.set_path", json!({"path": layer, "changes": []}))
            .is_err()
    );
}

#[test]
fn what_is_above_what() {
    let mut me = Person::new("me");
    let (drawing, layer, [a, b, c]) = abc(&mut me);
    let within = p(&layer);
    let more = me.run(
        "art.create",
        json!({"within": layer, "objects": [rectangle("x", [0.0, 0.0], [4.0, 4.0]), rectangle("y", [9.0, 0.0], [4.0, 4.0])]}),
    );
    let [x, y] = [0, 1].map(|i| more["paths"][i].clone());
    let mut to = |objects: &[&Json], to: Json| {
        me.run("art.reorder", json!({"objects": objects, "to": to}));
        let names = me.names(&within);
        // (What changes nothing is no step.)
        if names != "x y a b c" {
            me.undo();
        }
        assert_eq!(me.names(&within), "x y a b c");
        names
    };
    assert_eq!(to(&[&c, &a], json!("front")), "a c x y b");
    assert_eq!(to(&[&a, &x], json!("back")), "y b c x a");
    assert_eq!(to(&[&b, &a], json!("forward")), "x a b y c");
    assert_eq!(to(&[&x, &a], json!("forward")), "x a y b c");
    assert_eq!(to(&[&x, &y], json!("forward")), "x y a b c");
    assert_eq!(to(&[&x, &b], json!("backward")), "y x a c b");
    assert_eq!(to(&[&b, &c], json!("backward")), "x y a b c");
    assert_eq!(to(&[&c, &x], json!({"above": b})), "y a x c b");
    assert_eq!(to(&[&y, &x], json!({"below": b})), "a b x y c");
    // Into another layer, which is moved and turned itself: it stays where it is seen.
    let other = me.run(
        "art.create_layer",
        json!({"within": drawing, "name": "other"}),
    )["path"]
        .clone();
    me.run(
        "art.transform",
        json!({"objects": [other], "about": [0.0, 0.0], "rotate": 90.0, "move": [40.0, 0.0]}),
    );
    let before = me.seen(&drawing);
    let moved = me.run(
        "art.reorder",
        json!({"objects": [b, y], "to": {"into": other}}),
    );
    assert_eq!(
        (me.names(&p(&other)), me.names(&within)),
        ("y b".into(), "x a c".into())
    );
    assert_eq!(me.seen(&drawing), before);
    assert_eq!(p(&moved["paths"][0]).parent(), Some(p(&other)));
    // Layers go into layers, not into groups, and nothing into itself.
    let sub = me.run(
        "art.reorder",
        json!({"objects": [other], "to": {"into": layer}}),
    );
    assert_eq!(me.names(&within), "other(y b) x a c");
    assert_eq!(me.seen(&drawing), before);
    let out = me.run(
        "art.reorder",
        json!({"objects": sub["paths"], "to": {"into": drawing}}),
    );
    assert_eq!(
        query::layers(&me.stage, &p(&drawing)),
        [p(&out["paths"][0]), within.clone()]
    );
    let group = me.run("art.group", json!({"objects": [a, c]}))["path"].clone();
    for (object, to) in [(&layer, &group), (&group, &group), (&x, &drawing)] {
        let into = json!({"objects": [object], "to": {"into": to}});
        assert!(me.tries("art.reorder", into).is_err());
    }
}

/// A layer that a comp shows is shown wherever it goes.
#[test]
fn a_comp_shows_a_layer_that_goes_into_another() {
    let mut me = Person::new("me");
    let (drawing, layer, _) = abc(&mut me);
    let inner = me.run("art.create_layer", json!({"within": layer}))["path"].clone();
    let other = me.run("art.create_layer", json!({"within": drawing}))["path"].clone();
    me.run(
        "prim.create",
        json!({"path": "/shows", "prim_type": "Layer"}),
    );
    let source =
        json!({"path": "/shows", "attr": "source", "value": {"type": "prim_ref", "value": inner}});
    me.run("attr.set", source);
    let moved = me.run(
        "art.reorder",
        json!({"objects": [layer], "to": {"into": other}}),
    );
    let now = p(&inner)
        .reparent(&p(&layer), &p(&moved["paths"][0]))
        .unwrap();
    assert!(me.stage.has_prim(&now));
    assert_eq!(
        me.value(&json!("/shows"), "source"),
        Some(Value::PrimRef(now))
    );
}

#[test]
fn groups_and_masks_come_apart_as_they_were() {
    let mut me = Person::new("me");
    let (drawing, layer, [a, b, c]) = abc(&mut me);
    let within = p(&layer);
    let before = me.seen(&drawing);
    let made = me.run("art.group", json!({"objects": [c, a], "name": "g"}));
    assert_eq!(
        (me.names(&within).as_str(), me.seen(&drawing)),
        ("g(a c) b", before.clone())
    );
    me.run(
        "art.transform",
        json!({"objects": [made["path"]], "scale": [50.0, 50.0], "rotate": 90.0}),
    );
    let turned = me.seen(&drawing);
    assert_ne!(turned, before);
    let out = me.run("art.ungroup", json!({"groups": [made["path"]]}));
    assert_eq!(
        (me.names(&within).as_str(), me.seen(&drawing)),
        ("a c b", turned)
    );
    // Again, with those: what is left of the first group is in nobody's way.
    me.run("art.reorder", json!({"objects": [b], "to": "forward"}));
    assert_eq!(me.names(&within), "a b c");
    let objects = json!([out["paths"][0], out["paths"][1]]);
    let clip = me.run("art.group", json!({"objects": objects, "clip": true}));
    assert_eq!(
        me.value(&clip["objects"][0], "clips"),
        Some(Value::Bool(true))
    );
    let released = me.run("art.ungroup", json!({"groups": [clip["path"]]}));
    assert_eq!(me.value(&released["paths"][0], "clips"), None);
    assert!(me.tries("art.group", json!({"objects": [layer]})).is_err());
    assert!(me.tries("art.group", json!({"objects": []})).is_err());
    assert!(me.tries("art.ungroup", json!({"groups": [b]})).is_err());
}

/// Alt while something is dragged, and Copy in the dialogs of the Transform menu.
#[test]
fn copies_are_above_their_own_and_go_where_these_would() {
    let mut me = Person::new("me");
    let (drawing, layer, [a, b, c]) = abc(&mut me);
    let within = p(&layer);
    let group = me.run("art.group", json!({"objects": [a, b], "name": "g"}));
    let before = me.seen(&drawing);
    let text = me.text();
    let one = |me: &Person, path: &PrimPath| {
        let all = place::in_drawing(&me.stage, &path.parent().unwrap());
        let r = place::bounds(&me.stage, path, all).unwrap();
        [r.x0, r.y0].map(|v| v.round() as i64)
    };
    me.run(
        "art.transform",
        json!({"objects": [group["path"], c], "move": [0.0, 50.0], "copy": true, "prims": ["one"]}),
    );
    assert_eq!(me.names(&within), "g(a b) g(a b) c c");
    // The originals are where they were (and the lower ones), all of it is one step.
    let copy = within.child("one").unwrap();
    let [was, is] = [&p(&group["path"]), &copy].map(|path| one(&me, path));
    assert_eq!([is[0], is[1]], [was[0], was[1] + 50]);
    let inside = query::artwork(&me.stage, &copy);
    let own = query::artwork(&me.stage, &p(&group["path"]));
    let names = |all: &[PrimPath]| all.iter().map(|p| p.name().to_owned()).collect::<Vec<_>>();
    assert!(names(&inside).iter().all(|n| !names(&own).contains(n)));
    let taken = json!({"objects": [c], "copy": true, "prims": ["one"]});
    assert!(me.tries("art.transform", taken).is_err());
    me.undo();
    assert_eq!((me.text(), me.seen(&drawing)), (text, before));
}

#[test]
fn what_is_locked_stays() {
    let mut me = Person::new("me");
    let (_, layer, [a, ..]) = abc(&mut me);
    me.run(
        "art.update",
        json!({"objects": [layer], "locked": true, "color": 4}),
    );
    let before = me.text();
    let nudge = json!({"objects": [a], "move": [1.0, 0.0]});
    for (id, params) in [
        ("art.transform", nudge.clone()),
        ("art.delete", json!({"objects": [a]})),
        ("art.group", json!({"objects": [a]})),
        (
            "art.set_look",
            json!({"objects": [a], "set": {"fill:color": color(1.0)}}),
        ),
        (
            "art.create",
            json!({"within": layer, "objects": [rectangle("n", [0.0, 0.0], [1.0, 1.0])]}),
        ),
        ("art.update", json!({"objects": [a], "name": "n"})),
        ("art.update", json!({"objects": [a], "color": 1})),
    ] {
        let why = me.tries(id, params).unwrap_err();
        assert!(
            why.contains("lock") || why.contains("not a layer"),
            "{id}: {why}"
        );
    }
    assert_eq!(me.text(), before);
    me.run("art.update", json!({"objects": [layer], "locked": false}));
    me.run("art.transform", nudge);
    me.run("art.delete", json!({"objects": [a, layer]}));
    assert!(!me.stage.has_prim(&p(&layer)));
}

#[test]
fn artboards_take_the_artwork_on_them_along() {
    let mut me = Person::new("me");
    let sizes = [
        [100.0, 80.0],
        [50.0, 80.0],
        [100.0, 40.0],
        [60.0, 60.0],
        [70.0, 20.0],
    ];
    let boards: Vec<Json> = sizes.iter().map(|size| json!({"size": size})).collect();
    let made = me.run("drawing.create", json!({"artboards": boards}));
    let drawing = &made["path"];
    let origins = |me: &Person| -> Vec<[f64; 2]> {
        let all = query::artboards(&me.stage, &p(drawing));
        all.iter()
            .map(|b| query::artboard_info(&me.stage, b).unwrap().origin)
            .collect()
    };
    assert_eq!(
        origins(&me),
        [
            [0.0, 0.0],
            [120.0, 0.0],
            [190.0, 0.0],
            [310.0, 0.0],
            [390.0, 0.0]
        ]
    );
    // The numbers are those of Illustrator 30.4 for the same artboards and artwork.
    let art = |name: &str, x: f64, y: f64, w: f64, h: f64| {
        rectangle(name, [x + w / 2.0, y + h / 2.0], [w, h])
    };
    let inner = me.run("art.create_layer", json!({"within": made["layer"]}))["path"].clone();
    let objects = json!([
        art("on", 125.0, 5.0, 10.0, 10.0),
        art("off", 0.0, 500.0, 10.0, 10.0),
        art("both", 90.0, 30.0, 40.0, 10.0),
        art("more", 95.0, 50.0, 60.0, 10.0),
        art("edge", 160.0, 60.0, 60.0, 10.0),
        art("locked", 125.0, 65.0, 5.0, 5.0),
        art("hidden", 135.0, 65.0, 5.0, 5.0),
    ]);
    let all = me.run("art.create", json!({"within": inner, "objects": objects}));
    me.run(
        "art.update",
        json!({"objects": [all["paths"][5]], "locked": true}),
    );
    me.run(
        "art.update",
        json!({"objects": [all["paths"][6]], "visible": false}),
    );
    let corners = |me: &Person, names: &[&str]| -> Vec<[i64; 2]> {
        let seen = me.seen(drawing);
        names
            .iter()
            .map(|n| [seen[*n][0] / 100, seen[*n][1] / 100])
            .collect()
    };
    let arrange = |me: &mut Person, more: Json| {
        let mut all = json!({"drawing": drawing});
        all.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        me.run("artboard.rearrange", all);
        let now = origins(me);
        let art = corners(
            me,
            &["on", "off", "both", "more", "edge", "locked", "hidden"],
        );
        me.undo();
        (now, art)
    };
    let as_before = [
        [125, 5],
        [0, 500],
        [90, 30],
        [95, 50],
        [160, 60],
        [125, 65],
        [135, 65],
    ];
    let (now, art) = arrange(&mut me, json!({"columns": 2}));
    assert_eq!(
        now,
        [
            [0.0, 0.0],
            [120.0, 0.0],
            [0.0, 100.0],
            [120.0, 100.0],
            [0.0, 180.0]
        ]
    );
    assert_eq!(art, as_before);
    let (now, art) = arrange(&mut me, json!({"layout": "grid_by_column", "columns": 2}));
    assert_eq!(
        now,
        [
            [0.0, 0.0],
            [0.0, 100.0],
            [120.0, 0.0],
            [120.0, 60.0],
            [240.0, 0.0]
        ]
    );
    assert_eq!(
        art,
        [
            [5, 105],
            [0, 500],
            [90, 30],
            [95, 50],
            [40, 160],
            [125, 65],
            [135, 65]
        ]
    );
    let (now, art) = arrange(&mut me, json!({"layout": "column", "spacing": 10.0}));
    assert_eq!(
        now,
        [
            [0.0, 0.0],
            [0.0, 90.0],
            [0.0, 180.0],
            [0.0, 230.0],
            [0.0, 300.0]
        ]
    );
    assert_eq!(
        art,
        [
            [5, 95],
            [0, 500],
            [90, 30],
            [95, 50],
            [40, 150],
            [125, 65],
            [135, 65]
        ]
    );
    let (now, art) = arrange(&mut me, json!({"columns": 3, "with_artwork": false}));
    assert_eq!(
        now,
        [
            [0.0, 0.0],
            [120.0, 0.0],
            [190.0, 0.0],
            [0.0, 100.0],
            [80.0, 100.0]
        ]
    );
    assert_eq!(art, as_before);
    let (now, _) = arrange(&mut me, json!({"layout": "row", "right_to_left": true}));
    assert_eq!(
        now,
        [
            [360.0, 0.0],
            [290.0, 0.0],
            [170.0, 0.0],
            [90.0, 0.0],
            [0.0, 0.0]
        ]
    );
    // One alone takes everything on it along.
    let second = &made["artboards"][1];
    me.run(
        "artboard.update",
        json!({"artboard": second, "origin": [120.0, 200.0], "size": [300.0, 300.0]}),
    );
    assert_eq!(
        corners(&me, &["on", "both", "off"]),
        [[125, 205], [90, 230], [0, 500]]
    );
    let seen = me.seen(drawing);
    me.run("artboard.delete", json!({"artboards": [second]}));
    assert_eq!((origins(&me).len(), me.seen(drawing)), (4, seen));
    let rest: Vec<PrimPath> = query::artboards(&me.stage, &p(drawing));
    assert!(
        me.tries("artboard.delete", json!({"artboards": rest}))
            .is_err()
    );
}

// ---------------------------------------------------------------- two at once

/// Two people with the same drawing (as [`abc`]).
fn two() -> (Person, Person, Json, Json, [Json; 3]) {
    let (mut one, mut two) = (Person::new("one"), Person::new("two"));
    let (drawing, layer, abc) = abc(&mut one);
    exchange(&mut one, &mut two);
    (one, two, drawing, layer, abc)
}

#[test]
fn one_moves_what_another_turns_and_paints() {
    let (mut one, mut two, _, _, [a, ..]) = two();
    one.run(
        "art.transform",
        json!({"objects": [a], "move": [30.0, 0.0]}),
    );
    two.run("art.transform", json!({"objects": [a], "rotate": 45.0}));
    two.run(
        "art.set_look",
        json!({"objects": [a], "set": {"fill:color": color(0.7)}}),
    );
    one.run(
        "art.set_look",
        json!({"objects": [a], "add": [{"item": "stroke"}]}),
    );
    two.run(
        "art.set_look",
        json!({"objects": [a], "add": [{"item": "stroke"}]}),
    );
    exchange(&mut one, &mut two);
    assert_eq!(
        one.value(&a, "transform:position"),
        Some(Value::Vec2([130.0, 100.0]))
    );
    assert_eq!(
        one.value(&a, "transform:rotation"),
        Some(Value::Float(45.0))
    );
    let items = bae_draw::look::items(&one.stage.prim(&p(&a)).unwrap());
    assert_eq!(items.len(), 4, "{items:?}");
}

#[test]
fn one_ungroups_while_another_draws_into_the_group() {
    let (mut one, mut two, drawing, layer, [a, b, _]) = two();
    let group = one.run("art.group", json!({"objects": [a, b], "name": "g"}))["path"].clone();
    one.run(
        "art.transform",
        json!({"objects": [group], "rotate": 90.0, "move": [50.0, 0.0]}),
    );
    exchange(&mut one, &mut two);
    let new = json!({"within": group, "objects": [rectangle("new", [100.0, 100.0], [10.0, 30.0])]});
    two.run("art.create", new);
    let seen = two.seen(&drawing);
    one.run("art.ungroup", json!({"groups": [group]}));
    exchange(&mut one, &mut two);
    // It is there, where it was drawn, and can be worked on as the others.
    assert_eq!(one.seen(&drawing), seen);
    let within = p(&layer);
    let mut names: Vec<String> = one.names(&within).split(' ').map(str::to_owned).collect();
    names.sort();
    assert_eq!(names, ["a", "b", "c", "new"]);
    let late = query::artwork(&one.stage, &within);
    let late = late
        .into_iter()
        .find(|p| one.stage.prim(p).unwrap().value("name") == Some(&"new".into()));
    one.run("art.reorder", json!({"objects": [late], "to": "front"}));
    assert!(
        one.names(&within).starts_with("new "),
        "{}",
        one.names(&within)
    );
    assert_eq!(one.seen(&drawing), seen);
}

#[test]
fn one_groups_what_another_deletes_moves_or_groups() {
    let (mut one, mut two, drawing, layer, [a, b, c]) = two();
    let made = one.run("art.group", json!({"objects": [a, b], "name": "g"}));
    two.run("art.transform", json!({"objects": [b], "move": [7.0, 0.0]}));
    two.run("art.delete", json!({"objects": [c]}));
    exchange(&mut one, &mut two);
    assert_eq!(one.names(&p(&layer)), "g(a b)");
    assert_eq!(one.seen(&drawing)["b"], [18700, 9000, 22700, 11000]);
    // Both take the same into a group of their own: it is in one of them, and there once.
    let [a, b] = [0, 1].map(|i| made["objects"][i].clone());
    one.run("art.group", json!({"objects": [a], "name": "one"}));
    two.run("art.group", json!({"objects": [a, b], "name": "two"}));
    exchange(&mut one, &mut two);
    let names = one.names(&p(&layer));
    for name in ["a", "b"] {
        assert_eq!(
            names.split(['(', ')', ' ']).filter(|n| *n == name).count(),
            1,
            "{names}"
        );
    }
    assert_eq!(one.seen(&drawing)["a"], [9000, 9000, 11000, 11000]);
}

#[test]
fn both_change_the_order() {
    let (mut one, mut two, _, layer, [a, _, c]) = two();
    one.run("art.reorder", json!({"objects": [a], "to": "back"}));
    two.run("art.reorder", json!({"objects": [c], "to": "front"}));
    exchange(&mut one, &mut two);
    assert_eq!(one.names(&p(&layer)), "c b a");
}

// ---------------------------------------------------------------- how long

/// `cargo test --release -p bae-draw --test commands -- --ignored --nocapture how_long`
#[test]
#[ignore = "measures"]
fn how_long_ten_thousand_objects_take() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let set = json!({"fill:kind": kind("color"), "fill:color": color(1.0)});
    let one = |i: usize| {
        let at = [(i % 100) as f64 * 19.0, (i / 100) as f64 * 10.0];
        json!({"kind": "shape", "shape": "rectangle", "at": at, "size": [15.0, 8.0], "set": set})
    };
    let objects: Vec<Json> = (0..10_000).map(one).collect();
    let mut timed = |id: &str, params: Json| {
        let started = std::time::Instant::now();
        let out = me.run(id, params);
        let ran = started.elapsed();
        let started = std::time::Instant::now();
        me.undo();
        let undone = started.elapsed();
        me.stage.redo(&me.author.clone()).unwrap();
        println!("{id}: {ran:.1?}, undo {undone:.1?}");
        out
    };
    let all = timed(
        "art.create",
        json!({"within": made["layer"], "objects": objects}),
    );
    let all = all["paths"].as_array().unwrap().clone();
    let thousand: Vec<Json> = all.iter().step_by(10).cloned().collect();
    for objects in [&all[..1], &thousand[..], &all[..]] {
        println!("{} objects", objects.len());
        timed(
            "art.transform",
            json!({"objects": objects, "move": [3.0, 0.0]}),
        );
        timed("art.transform", json!({"objects": objects, "rotate": 10.0}));
        timed(
            "art.set_look",
            json!({"objects": objects, "set": {"fill:color": color(0.3)}}),
        );
        timed("art.reorder", json!({"objects": objects, "to": "back"}));
        let group = timed("art.group", json!({"objects": objects}));
        timed("art.ungroup", json!({"groups": [group["path"]]}));
        // (Back to the paths they had: ungrouped, they are in the layer again.)
    }
}

/// Measured: three squares in Illustrator 30.4 (red, blue, red, from below; another object
/// between the lower two), and what each button of the Pathfinder panel makes of them.
#[test]
fn pathfinder_is_as_in_illustrator() {
    let square = |name: &str, at: [f64; 2], size: [f64; 2], fill: [f64; 3], stroke: f64| {
        let color = |[r, g, b]: [f64; 3]| json!({"type": "color", "value": [r, g, b, 1.0]});
        let mut new = rectangle(name, at, size);
        new["set"] = json!({
            "fill:kind": kind("color"),
            "fill:color": color(fill),
            "stroke:kind": kind("color"),
            "stroke:color": color([stroke; 3]),
        });
        new
    };
    let (red, blue) = ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    type Seen = (&'static str, f64, [i64; 4]);
    let one = |fill, stroke, at| vec![(fill, stroke, at)];
    // The fill, the stroke (0: none) and the bounds of each piece.
    let cases: Vec<(&str, Vec<Seen>)> = vec![
        ("unite", one("red", 0.3, [10, 10, 70, 70])),
        ("intersect", one("red", 0.3, [30, 30, 40, 50])),
        (
            "exclude",
            vec![
                ("red", 0.3, [30, 30, 40, 50]),
                ("red", 0.3, [20, 50, 30, 60]),
                ("red", 0.3, [30, 30, 70, 70]),
                ("red", 0.3, [10, 10, 50, 50]),
            ],
        ),
        ("minus_front", one("red", 0.1, [10, 10, 50, 50])),
        ("minus_back", one("red", 0.3, [20, 50, 30, 60])),
        (
            "divide",
            vec![
                ("red", 0.3, [30, 30, 40, 50]),
                ("red", 0.3, [30, 50, 40, 60]),
                ("red", 0.3, [20, 20, 40, 50]),
                ("red", 0.3, [20, 50, 30, 60]),
                ("blue", 0.2, [40, 30, 50, 50]),
                ("blue", 0.2, [30, 30, 70, 70]),
                ("red", 0.1, [10, 10, 50, 50]),
            ],
        ),
        (
            "trim",
            vec![
                ("red", 0.0, [20, 20, 40, 60]),
                ("blue", 0.0, [30, 30, 70, 70]),
                ("red", 0.0, [10, 10, 50, 50]),
            ],
        ),
        (
            "merge",
            vec![
                ("red", 0.0, [10, 10, 50, 60]),
                ("blue", 0.0, [30, 30, 70, 70]),
            ],
        ),
        (
            "crop",
            vec![
                ("blue", 0.0, [30, 30, 40, 60]),
                ("red", 0.0, [20, 20, 40, 50]),
                ("none", 0.0, [20, 50, 30, 60]),
            ],
        ),
    ];
    for (how, mut wanted) in cases {
        let mut me = Person::new("me");
        let made = me.run("drawing.create", json!({}));
        let objects = json!([
            square("t", [30.0, 40.0], [20.0, 40.0], red, 0.3),
            square("b", [50.0, 50.0], [40.0, 40.0], blue, 0.2),
            square("m", [155.0, 15.0], [10.0, 10.0], blue, 0.5),
            square("a", [30.0, 30.0], [40.0, 40.0], red, 0.1),
        ]);
        let new = me.run(
            "art.create",
            json!({"within": made["layer"], "objects": objects}),
        );
        let paths = &new["paths"];
        let some = json!([paths[3], paths[0], paths[1]]);
        let before = me.text();
        let out = me.run("art.pathfinder", json!({"objects": some, "how": how}));
        let left = me.stage.children(&p(&made["layer"]));
        assert_eq!(
            left,
            [p(&out["path"]), p(&paths[2])],
            "{how}: in the place of the topmost"
        );
        let inside = query::artwork(&me.stage, &left[0]);
        let pieces = if inside.is_empty() {
            vec![left[0].clone()]
        } else {
            inside
        };
        let mut seen: Vec<Seen> = Vec::new();
        for piece in pieces {
            let view = me.stage.prim(&piece).unwrap();
            let color = |item: &str| match view.value(&format!("{item}:color")) {
                Some(Value::Color(c)) => Some(*c),
                _ => None,
            };
            let fill = match color("fill") {
                Some([r, ..]) if r > 0.5 => "red",
                Some(_) => "blue",
                None => "none",
            };
            let within = piece.parent().map(|p| place::in_drawing(&me.stage, &p));
            let is = place::bounds(&me.stage, &piece, within.unwrap()).unwrap();
            let is = [is.x0, is.y0, is.x1, is.y1].map(|v| v.round() as i64);
            seen.push((fill, color("stroke").map_or(0.0, |c| c[0]), is));
        }
        let by = |a: &Seen, b: &Seen| (a.2, a.1).partial_cmp(&(b.2, b.1)).unwrap();
        seen.sort_by(by);
        wanted.sort_by(by);
        assert_eq!(seen, wanted, "{how}");
        me.undo();
        assert_eq!(me.text(), before, "{how}");
    }
}

#[test]
fn an_offset_path_is_below_its_own() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let objects = json!([rectangle("a", [30.0, 30.0], [40.0, 20.0])]);
    let new = me.run(
        "art.create",
        json!({"within": made["layer"], "objects": objects}),
    );
    let params = json!({"objects": new["paths"], "offset": 5.0, "prims": ["path_new"]});
    let out = me.run("art.offset_path", params);
    let all = me.stage.children(&p(&made["layer"]));
    assert_eq!(all, [p(&new["paths"][0]), p(&out["paths"][0])]);
    assert_eq!(all[1].name(), "path_new");
    let is = place::bounds(&me.stage, &all[1], bae_vector::kurbo::Affine::IDENTITY).unwrap();
    let is = [is.x0, is.y0, is.x1, is.y1].map(|v| (v * 100.0).round() / 100.0);
    assert_eq!(is, [5.0, 15.0, 55.0, 45.0]);
    let gone = json!({"objects": new["paths"], "offset": -50.0});
    assert!(me.tries("art.offset_path", gone).is_err());
}

/// Measured in Illustrator 30.4 with the menu's Clear: which anchors and pieces were selected, and
/// what was left, the topmost first.
#[test]
fn points_are_deleted_as_in_illustrator() {
    let square = [
        [100.0, 100.0],
        [100.0, 200.0],
        [200.0, 200.0],
        [200.0, 100.0],
    ];
    let line = [
        [100.0, 100.0],
        [150.0, 200.0],
        [200.0, 100.0],
        [250.0, 200.0],
        [300.0, 100.0],
    ];
    type Parts<'a> = &'a [&'a [usize]];
    let cases: [(bool, &[usize], &[usize], Parts<'_>); 13] = [
        (true, &[], &[0], &[&[1, 2, 3, 0]]),
        (true, &[1], &[], &[&[2, 3, 0]]),
        (true, &[1, 2], &[], &[&[3, 0]]),
        (true, &[0, 2], &[], &[&[1], &[3]]),
        (true, &[2], &[0], &[&[1], &[3, 0]]),
        (true, &[], &[0, 2], &[&[1, 2], &[3, 0]]),
        (false, &[], &[1], &[&[0, 1], &[2, 3, 4]]),
        (false, &[], &[0], &[&[0], &[1, 2, 3, 4]]),
        (false, &[2], &[], &[&[0, 1], &[3, 4]]),
        (false, &[1], &[], &[&[0], &[2, 3, 4]]),
        (false, &[0], &[], &[&[1, 2, 3, 4]]),
        (false, &[4], &[], &[&[0, 1, 2, 3]]),
        (true, &[0, 1, 2, 3], &[], &[]),
    ];
    let corners = |all: &[[f64; 2]]| all.iter().map(|p| vec![p[0], p[1]]).collect::<Vec<_>>();
    for (closed, anchors, pieces, wanted) in cases {
        let mut me = Person::new("me");
        let made = me.run("drawing.create", json!({}));
        let points: &[[f64; 2]] = if closed { &square } else { &line };
        let path =
            json!({"kind": "path", "outline": [{"closed": closed, "anchors": corners(points)}]});
        let objects = json!([
            rectangle("above", [0.0; 2], [9.0; 2]),
            path,
            rectangle("below", [0.0; 2], [9.0; 2])
        ]);
        let new = me.run(
            "art.create",
            json!({"within": made["layer"], "objects": objects}),
        );
        let before = me.text();
        let of = |all: &[usize]| all.iter().map(|a| [0, *a]).collect::<Vec<_>>();
        let points_of =
            json!({"path": new["paths"][1], "anchors": of(anchors), "pieces": of(pieces)});
        let out = me.run(
            "art.delete_points",
            json!({"points": [points_of], "prims": ["path_x"]}),
        );
        let all = me.stage.children(&p(&made["layer"]));
        assert_eq!(all.first(), Some(&p(&new["paths"][0])));
        assert_eq!(all.last(), Some(&p(&new["paths"][2])));
        let left = &all[1..all.len() - 1];
        let said: Vec<PrimPath> = out["paths"].as_array().unwrap().iter().map(p).collect();
        assert_eq!(left, said, "{anchors:?} {pieces:?}");
        // The last one is what it was.
        assert!(left.last().is_none_or(|l| *l == p(&new["paths"][1])));
        let is = |path: &PrimPath| {
            let outline = shape::outline(&me.stage.prim(path).unwrap()).unwrap();
            assert_eq!(outline.contours.len(), 1);
            assert!(!outline.contours[0].closed);
            let to = place::in_drawing(&me.stage, path);
            let at = |a: &bae_model::outline::Anchor| {
                let p = to * bae_vector::kurbo::Point::new(a.at[0], a.at[1]);
                points
                    .iter()
                    .position(|q| (q[0] - p.x).hypot(q[1] - p.y) < 1e-6)
            };
            outline
                .anchors()
                .map(|a| at(a).unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            left.iter().map(is).collect::<Vec<_>>(),
            wanted,
            "{anchors:?} {pieces:?}"
        );
        me.undo();
        assert_eq!(me.text(), before);
    }
}

#[test]
fn a_compound_path_keeps_its_parts_and_whole_objects_go() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let ring = json!({"kind": "path", "outline": [
        {"closed": true, "anchors": [[0, 0], [0, 90], [90, 90], [90, 0]]},
        {"closed": true, "anchors": [[20, 20], [20, 50], [50, 50], [50, 20]]},
    ]});
    let objects = json!([ring, rectangle("whole", [0.0; 2], [9.0; 2])]);
    let new = me.run(
        "art.create",
        json!({"within": made["layer"], "objects": objects}),
    );
    let points =
        json!([{"path": new["paths"][0], "anchors": [[1, 1]], "pieces": [[0, 0], [0, 2]]}]);
    let all = json!({"points": points, "objects": [new["paths"][1]]});
    let out = me.run("art.delete_points", all);
    assert_eq!(out["paths"], json!([new["paths"][0]]));
    let left = me.stage.children(&p(&made["layer"]));
    assert_eq!(left, [p(&new["paths"][0])]);
    let outline = shape::outline(&me.stage.prim(&left[0]).unwrap()).unwrap();
    let is = outline.contours.iter().map(|c| (c.closed, c.anchors.len()));
    assert_eq!(is.collect::<Vec<_>>(), [(false, 2), (false, 2), (false, 3)]);
    let wrong = json!([{"path": new["paths"][0], "anchors": [[7, 0]]}]);
    assert!(
        me.tries("art.delete_points", json!({"points": wrong}))
            .is_err()
    );
}

/// Anchors of a path as Illustrator's scripts say them: the place, the handles from there.
type Said = [f64; 6];

fn said(me: &Person, path: &PrimPath) -> (bool, Vec<Said>) {
    let view = me.stage.prim(path).unwrap();
    let outline = shape::outline(&view).unwrap();
    let [contour] = outline.contours.as_slice() else {
        panic!("{outline:?}")
    };
    let to = place::in_drawing(&me.stage, path);
    let round = |v: f64| (v * 1e4).round() / 1e4 + 0.0;
    let one = |a: &bae_model::outline::Anchor| {
        let at = to * bae_vector::kurbo::Point::new(a.at[0], a.at[1]);
        [at.x, at.y, a.into[0], a.into[1], a.out[0], a.out[1]].map(round)
    };
    (contour.closed, contour.anchors.iter().map(one).collect())
}

/// `x, y`, and what of the handles there is, as `[x, y, in, in, out, out]`.
fn open_path(name: &str, anchors: &[&[f64]]) -> Json {
    json!({"kind": "path", "name": name, "outline": [{"closed": false, "anchors": anchors}]})
}

fn plain(at: &[[f64; 2]]) -> Vec<Said> {
    at.iter()
        .map(|[x, y]| [*x, *y, 0.0, 0.0, 0.0, 0.0])
        .collect()
}

/// Measured in Illustrator 30.4: the nearest ends come together, the topmost path stays, turned
/// round if it has to be.
#[test]
fn paths_are_joined_as_in_illustrator() {
    // Topmost first; the ends that are chosen; the anchors that come of it, and whether it is closed.
    type Case<'c> = (&'c str, Vec<Json>, Option<Json>, bool, Vec<Said>);
    let cases: Vec<Case<'_>> = vec![
        (
            "one",
            vec![open_path(
                "a",
                &[&[0.0, 0.0], &[100.0, 0.0], &[100.0, -100.0]],
            )],
            None,
            true,
            plain(&[[0.0, 0.0], [100.0, 0.0], [100.0, -100.0]]),
        ),
        (
            "one that comes back",
            vec![open_path(
                "a",
                &[&[0.0, 0.0], &[100.0, 0.0], &[100.0, -100.0], &[0.0, 0.0]],
            )],
            None,
            true,
            plain(&[[0.0, 0.0], [100.0, 0.0], [100.0, -100.0]]),
        ),
        (
            "one, handles outside",
            vec![open_path(
                "a",
                &[
                    &[0.0, 0.0, -9.0, 3.0, 0.0, 20.0],
                    &[50.0, 0.0, -10.0, 0.0, 10.0, 5.0],
                ],
            )],
            None,
            true,
            vec![
                [0.0, 0.0, 0.0, 0.0, 0.0, 20.0],
                [50.0, 0.0, -10.0, 0.0, 0.0, 0.0],
            ],
        ),
        (
            "nearest ends",
            vec![
                open_path("b", &[&[60.0, 10.0], &[200.0, 10.0]]),
                open_path("a", &[&[0.0, 0.0], &[50.0, 0.0]]),
            ],
            None,
            false,
            plain(&[[200.0, 10.0], [60.0, 10.0], [50.0, 0.0], [0.0, 0.0]]),
        ),
        (
            "an end and a beginning",
            vec![
                open_path("b", &[&[0.0, 60.0], &[90.0, 10.0]]),
                open_path("a", &[&[100.0, 0.0], &[50.0, 0.0]]),
            ],
            None,
            false,
            plain(&[[0.0, 60.0], [90.0, 10.0], [100.0, 0.0], [50.0, 0.0]]),
        ),
        (
            "ends that meet",
            vec![
                open_path("b", &[&[50.0, 0.0, 0.0, 10.0, 0.0, -10.0], &[50.0, -50.0]]),
                open_path("a", &[&[0.0, 0.0], &[50.0, 0.0, -10.0, 0.0, 10.0, 0.0]]),
            ],
            None,
            false,
            vec![
                [50.0, -50.0, 0.0, 0.0, 0.0, 0.0],
                [50.0, 0.0, 0.0, -10.0, -10.0, 0.0],
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            ],
        ),
        (
            "apart, handles outside",
            vec![
                open_path(
                    "b",
                    &[&[80.0, 0.0, -5.0, 10.0, 5.0, -10.0], &[100.0, -50.0]],
                ),
                open_path(
                    "a",
                    &[
                        &[0.0, 0.0, 0.0, 0.0, 0.0, 20.0],
                        &[50.0, 0.0, -10.0, 0.0, 10.0, 5.0],
                    ],
                ),
            ],
            None,
            false,
            vec![
                [100.0, -50.0, 0.0, 0.0, 0.0, 0.0],
                [80.0, 0.0, 5.0, -10.0, 0.0, 0.0],
                [50.0, 0.0, 0.0, 0.0, -10.0, 0.0],
                [0.0, 0.0, 0.0, 20.0, 0.0, 0.0],
            ],
        ),
        (
            "three",
            vec![
                open_path("c", &[&[0.0, 50.0], &[40.0, 50.0]]),
                open_path("b", &[&[60.0, 0.0], &[100.0, 0.0]]),
                open_path("a", &[&[0.0, 0.0], &[50.0, 0.0]]),
            ],
            None,
            false,
            plain(&[
                [40.0, 50.0],
                [0.0, 50.0],
                [0.0, 0.0],
                [50.0, 0.0],
                [60.0, 0.0],
                [100.0, 0.0],
            ]),
        ),
        (
            "two chosen ends",
            vec![
                open_path("b", &[&[60.0, 10.0], &[200.0, 10.0]]),
                open_path("a", &[&[0.0, 0.0], &[50.0, 0.0]]),
            ],
            Some(json!([["b", true], ["a", false]])),
            false,
            plain(&[[60.0, 10.0], [200.0, 10.0], [0.0, 0.0], [50.0, 0.0]]),
        ),
    ];
    for (what, objects, ends, closed, anchors) in cases {
        let mut me = Person::new("me");
        let made = me.run("drawing.create", json!({}));
        let within = json!({"within": made["layer"], "objects": objects});
        let new = me.run("art.create", within);
        let named = |name: &str| {
            let is = |o: &Json| o["name"].as_str() == Some(name);
            new["paths"][objects.iter().position(is).unwrap()].clone()
        };
        let mut params = json!({"objects": new["paths"]});
        if let Some(ends) = ends {
            let ends = ends.as_array().unwrap().iter();
            let ends = ends.map(|e| json!([named(e[0].as_str().unwrap()), e[1]]));
            params["ends"] = ends.collect();
        }
        let out = me.run("art.join", params);
        assert_eq!(out["paths"], json!([new["paths"][0]]), "{what}");
        let path = p(&out["paths"][0]);
        assert_eq!(said(&me, &path), (closed, anchors), "{what}");
        assert_eq!(me.stage.children(&p(&made["layer"])), [path], "{what}");
        me.stage.undo(&me.author.clone()).unwrap();
        let left = me.stage.children(&p(&made["layer"]));
        assert_eq!(left.len(), objects.len(), "{what}: one step");
    }
    // Of a group, too; and something closed cannot be joined.
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let inside = [
        open_path("a", &[&[0.0, 0.0], &[50.0, 0.0]]),
        open_path("b", &[&[60.0, 0.0], &[100.0, 0.0]]),
    ];
    let group = json!({"kind": "group", "name": "g", "objects": inside});
    let objects = json!([group, rectangle("closed", [0.0; 2], [9.0; 2])]);
    let new = me.run(
        "art.create",
        json!({"within": made["layer"], "objects": objects}),
    );
    let out = me.run("art.join", json!({"objects": [new["paths"][0]]}));
    assert_eq!(
        me.stage.children(&p(&new["paths"][0])),
        [p(&out["paths"][0])]
    );
    assert!(
        me.tries("art.join", json!({"objects": [new["paths"][1]]}))
            .is_err()
    );
}

/// The join tool: a line over two ends. What is past where the paths cross is gone, ends that are
/// short of each other go on, others get a straight piece.
#[test]
fn a_line_over_two_ends_joins_them() {
    let line = |from: [f64; 2], to: [f64; 2]| json!([from, to]);
    let cases = [
        // A corner whose sides are too long.
        (
            [[[0.0, 0.0], [105.0, 0.0]], [[100.0, 5.0], [100.0, -100.0]]],
            line([110.0, -4.0], [96.0, 10.0]),
            vec![[0.0, 0.0], [100.0, 0.0], [100.0, -100.0]],
        ),
        // One whose sides are too short.
        (
            [[[0.0, 0.0], [90.0, 0.0]], [[100.0, -10.0], [100.0, -100.0]]],
            line([88.0, 2.0], [102.0, -12.0]),
            vec![[0.0, 0.0], [100.0, 0.0], [100.0, -100.0]],
        ),
        // Side by side.
        (
            [[[0.0, 0.0], [90.0, 0.0]], [[90.0, 8.0], [0.0, 8.0]]],
            line([90.0, -2.0], [90.0, 10.0]),
            vec![[0.0, 0.0], [90.0, 0.0], [90.0, 8.0], [0.0, 8.0]],
        ),
    ];
    for (sides, over, wanted) in cases {
        let mut me = Person::new("me");
        let made = me.run("drawing.create", json!({}));
        let [a, b] = &sides;
        let objects = json!([
            open_path("a", &[&a[0], &a[1]]),
            open_path("b", &[&b[0], &b[1]]),
        ]);
        let within = json!({"within": made["layer"], "objects": objects});
        let new = me.run("art.create", within);
        let params = json!({"objects": new["paths"], "line": over, "reach": 6.0});
        let out = me.run("art.join_ends", params);
        let (closed, anchors) = said(&me, &p(&out["paths"][0]));
        assert!(!closed);
        let near = |v: f64| (v * 1e6).round() / 1e6 + 0.0;
        let mut now: Vec<[f64; 2]> = anchors.iter().map(|a| [near(a[0]), near(a[1])]).collect();
        if now[0] != wanted[0] {
            now.reverse();
        }
        assert_eq!(now, wanted);
        assert_eq!(me.stage.children(&p(&made["layer"])).len(), 1);
        me.stage.undo(&me.author.clone()).unwrap();
        assert_eq!(me.stage.children(&p(&made["layer"])).len(), 2, "one step");
        // Nowhere near two ends.
        let far = json!({"objects": new["paths"], "line": [[0.0, 0.0], [10.0, 0.0]], "reach": 2.0});
        assert!(me.tries("art.join_ends", far).is_err());
    }
}

#[test]
fn anchors_are_added_turned_round_and_averaged() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let curve = open_path(
        "a",
        &[
            &[0.0, 0.0],
            &[100.0, 0.0, 0.0, 0.0, 30.0, 30.0],
            &[200.0, 0.0, -30.0, 30.0, 0.0, 0.0],
        ],
    );
    let corner = json!({"kind": "path", "outline": [{"closed": true, "anchors":
        [[0, 0], [100, 0, -9, 1, 9, -1], [100, -100], [0, -100]]}]});
    let objects = json!({"within": made["layer"], "objects": [curve, corner]});
    let new = me.run("art.create", objects);
    let (curve, corner) = (p(&new["paths"][0]), p(&new["paths"][1]));
    me.run("art.add_anchors", json!({"objects": [curve]}));
    assert_eq!(
        said(&me, &curve).1,
        [
            [0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            [50.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            [100.0, 0.0, 0.0, 0.0, 15.0, 15.0],
            [150.0, 22.5, -17.5, 0.0, 17.5, 0.0],
            [200.0, 0.0, -15.0, 15.0, 0.0, 0.0],
        ]
    );
    // A closed one still begins where it did.
    me.run("art.reverse", json!({"objects": [corner]}));
    assert_eq!(
        said(&me, &corner),
        (
            true,
            vec![
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                [0.0, -100.0, 0.0, 0.0, 0.0, 0.0],
                [100.0, -100.0, 0.0, 0.0, 0.0, 0.0],
                [100.0, 0.0, 9.0, -1.0, -9.0, 1.0],
            ]
        )
    );
    // Two of its anchors in a row; then all in one place.
    let two = json!([{"path": corner, "anchors": [[0, 0], [0, 1]]}]);
    me.run("art.average", json!({"points": two, "axis": "horizontal"}));
    let at = |me: &Person| -> Vec<[f64; 2]> {
        said(me, &corner).1.iter().map(|a| [a[0], a[1]]).collect()
    };
    assert_eq!(at(&me)[..3], [[0.0, -50.0], [0.0, -50.0], [100.0, -100.0]]);
    me.run("art.average", json!({"objects": [corner]}));
    assert!(at(&me).iter().all(|a| *a == [50.0, -50.0]), "{:?}", at(&me));
}

/// A closed path of four corners, filled red and with a blue line.
fn square(name: &str, at: [f64; 2], side: f64, wide: f64) -> Json {
    let ([x, y], s) = (at, side);
    let color = |v: [f64; 4]| json!({"type": "color", "value": v});
    let kind = json!({"type": "enum", "value": "color"});
    json!({"kind": "path", "name": name,
        "outline": [{"closed": true, "anchors": [[x, y], [x + s, y], [x + s, y - s], [x, y - s]]}],
        "set": {"fill:kind": kind, "fill:color": color([1.0, 0.0, 0.0, 1.0]),
            "stroke:kind": kind, "stroke:color": color([0.0, 0.0, 1.0, 1.0]),
            "stroke:width": {"type": "float", "value": wide}}})
}

/// All contours of a path: the places of their anchors, in the drawing.
fn places(me: &Person, path: &PrimPath) -> Vec<Vec<[f64; 2]>> {
    let outline = shape::outline(&me.stage.prim(path).unwrap()).unwrap();
    let to = place::in_drawing(&me.stage, path);
    let one = |c: &bae_model::outline::Contour| {
        let at = |a: &bae_model::outline::Anchor| {
            let at = to * bae_vector::kurbo::Point::new(a.at[0], a.at[1]);
            [at.x, at.y].map(|v| (v * 1e4).round() / 1e4 + 0.0)
        };
        c.anchors.iter().map(at).collect()
    };
    outline.contours.iter().map(one).collect()
}

/// Measured in Illustrator 30.4.
#[test]
fn anchors_go_without_a_cut_and_paths_become_one_with_holes() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let make = |me: &mut Person, objects: Json| -> Vec<PrimPath> {
        let new = me.run(
            "art.create",
            json!({"within": made["layer"], "objects": objects}),
        );
        new["paths"].as_array().unwrap().iter().map(p).collect()
    };
    let curve = open_path(
        "curve",
        &[
            &[0.0, 0.0, 0.0, 0.0, 0.0, 30.0],
            &[50.0, 40.0, -20.0, 0.0, 20.0, 0.0],
            &[100.0, 0.0, 0.0, 30.0, 0.0, 0.0],
        ],
    );
    let new = make(
        &mut me,
        json!([square("square", [0.0; 2], 100.0, 1.0), curve]),
    );
    let one = |path: &PrimPath, anchors: &[usize]| {
        let anchors: Vec<[usize; 2]> = anchors.iter().map(|a| [0, *a]).collect();
        json!({"points": [{"path": path, "anchors": anchors}]})
    };
    me.run("art.remove_anchors", one(&new[0], &[1]));
    let is = said(&me, &new[0]);
    assert_eq!(
        is,
        (true, plain(&[[0.0, 0.0], [100.0, -100.0], [0.0, -100.0]]))
    );
    me.run("art.remove_anchors", one(&new[0], &[1]));
    let is = said(&me, &new[0]);
    assert_eq!(is, (false, plain(&[[0.0, 0.0], [0.0, -100.0]])));
    me.run("art.remove_anchors", one(&new[1], &[1]));
    let is = said(&me, &new[1]);
    let ends = vec![
        [0.0, 0.0, 0.0, 0.0, 0.0, 30.0],
        [100.0, 0.0, 0.0, 30.0, 0.0, 0.0],
    ];
    assert_eq!(is, (false, ends));
    me.run("art.remove_anchors", one(&new[1], &[0, 1]));
    assert!(!me.stage.has_prim(&new[1]));
    // Three over each other, and one that has nothing to do with them between.
    let new = make(
        &mut me,
        json!([
            square("top", [30.0, -30.0], 20.0, 5.0),
            square("between", [300.0, 0.0], 9.0, 1.0),
            square("middle", [20.0, -20.0], 60.0, 5.0),
            square("low", [0.0; 2], 100.0, 2.0),
        ]),
    );
    let three = json!({"objects": [new[0], new[2], new[3]]});
    let out = me.run("art.make_compound", three);
    let one = p(&out["paths"][0]);
    assert_eq!(
        places(&me, &one),
        [
            vec![[0.0, 0.0], [100.0, 0.0], [100.0, -100.0], [0.0, -100.0]],
            vec![[20.0, -80.0], [80.0, -80.0], [80.0, -20.0], [20.0, -20.0]],
            vec![[30.0, -50.0], [50.0, -50.0], [50.0, -30.0], [30.0, -30.0]],
        ]
    );
    let wide = |me: &Person, path: &PrimPath| {
        let view = me.stage.prim(path).unwrap();
        view.value("stroke:width").and_then(Value::as_f64)
    };
    assert_eq!(wide(&me, &one), Some(2.0), "it is painted as the lowest");
    let layer = me.stage.children(&p(&made["layer"]));
    assert_eq!(
        layer[..2],
        [one.clone(), new[1].clone()],
        "where the topmost was"
    );
    let out = me.run("art.release_compound", json!({"objects": [one]}));
    let paths: Vec<PrimPath> = out["paths"].as_array().unwrap().iter().map(p).collect();
    assert_eq!(paths.len(), 3);
    assert_eq!(me.stage.children(&p(&made["layer"]))[..3], paths);
    assert_eq!(
        places(&me, &paths[0]),
        [[[30.0, -50.0], [50.0, -50.0], [50.0, -30.0], [30.0, -30.0]]]
    );
    assert!(paths.iter().all(|path| wide(&me, path) == Some(2.0)));
}

#[test]
fn what_is_below_is_divided_and_strokes_become_outlines() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let layer = p(&made["layer"]);
    let objects = json!([
        square("above", [40.0, 10.0], 20.0, 1.0),
        square("knife", [50.0, 20.0], 40.0, 5.0),
        square("low", [0.0; 2], 100.0, 2.0),
        square("beside", [300.0, 0.0], 10.0, 2.0),
    ]);
    let new = me.run("art.create", json!({"within": layer, "objects": objects}));
    let new: Vec<PrimPath> = new["paths"].as_array().unwrap().iter().map(p).collect();
    me.run("art.divide_below", json!({"path": new[1]}));
    let all = me.stage.children(&layer);
    assert_eq!((all.len(), &all[0], &all[3]), (4, &new[0], &new[3]));
    let area = |me: &Person, path: &PrimPath| {
        let view = me.stage.prim(path).unwrap();
        let outline = place::bez_path(&shape::outline(&view).unwrap());
        bae_vector::kurbo::Shape::area(&outline).abs().round()
    };
    assert_eq!(
        [area(&me, &all[1]), area(&me, &all[2])],
        [40.0 * 20.0, 10_000.0 - 800.0]
    );
    let wide = |me: &Person, path: &PrimPath, attr: &str| {
        let view = me.stage.prim(path).unwrap();
        view.value(attr).cloned()
    };
    assert_eq!(wide(&me, &all[2], "stroke:width"), Some(Value::Float(2.0)));
    // A line alone is a path; with a fill a group of both, the line on top.
    let mut line = open_path("line", &[&[0.0, 0.0], &[100.0, 0.0]]);
    line["set"] = square("", [0.0; 2], 1.0, 10.0)["set"].clone();
    line["set"]
        .as_object_mut()
        .unwrap()
        .retain(|attr, _| attr.starts_with("stroke"));
    let objects = json!([line, square("both", [0.0; 2], 100.0, 10.0)]);
    let new = me.run("art.create", json!({"within": layer, "objects": objects}));
    let out = me.run("art.outline_stroke", json!({"objects": new["paths"]}));
    let (line, both) = (p(&out["paths"][0]), p(&out["paths"][1]));
    let blue = Some(Value::Color([0.0, 0.0, 1.0, 1.0]));
    assert_eq!(area(&me, &line), 1000.0);
    assert_eq!(wide(&me, &line, "fill:color"), blue);
    assert!(!matches!(wide(&me, &line, "stroke:kind"), Some(Value::Enum(k)) if k != "none"));
    let inside = query::artwork(&me.stage, &both);
    assert_eq!(inside.len(), 2);
    assert_eq!(area(&me, &inside[0]), 110.0 * 110.0 - 90.0 * 90.0);
    assert_eq!(area(&me, &inside[1]), 10_000.0);
    assert_eq!(wide(&me, &inside[0], "fill:color"), blue);
}

/// An anchor in a curve changes nothing of it; a cut leaves both ends where they are.
#[test]
fn a_path_is_split_and_cut() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let arc = json!({"kind": "path", "outline": [
        {"closed": false, "anchors": [[0, 0, 0, 0, 0, 40], [100, 0, 0, 40, 0, 0], [200, 0]]},
    ]});
    let new = me.run(
        "art.create",
        json!({"within": made["layer"], "objects": [arc]}),
    );
    let path = p(&new["paths"][0]);
    let of = |me: &Person, path: &PrimPath| {
        let view = me.stage.prim(path).unwrap();
        shape::outline(&view).unwrap().contours[0].clone()
    };
    let was = of(&me, &path);
    let split = bae_draw::commands::split(&was, 0, 0.25).unwrap();
    let before = place::bez_path(&Outline::new(vec![was.clone()]));
    let after = place::bez_path(&Outline::new(vec![split.clone()]));
    use bae_vector::kurbo::{ParamCurve as _, Shape as _};
    let [first, second] = [&before, &after].map(|p| p.segments().next().unwrap());
    assert!(first.eval(0.25).distance(second.eval(1.0)) < 1e-9);
    assert!((before.bounding_box().y1 - after.bounding_box().y1).abs() < 1e-9);
    assert_eq!(split.anchors.len(), 4);
    assert!(split.anchors[1].smooth);
    // In two: the new one is above.
    let out = me.run("art.cut_path", json!({"path": path, "anchor": 1}));
    let paths: Vec<PrimPath> = out["paths"].as_array().unwrap().iter().map(p).collect();
    assert_eq!(paths.len(), 2);
    assert_eq!(paths[1], path);
    let ends = paths.iter().map(|path| {
        let anchors = of(&me, path).anchors;
        (anchors.len(), anchors[0].at, anchors[anchors.len() - 1].at)
    });
    let ends: Vec<_> = ends.collect();
    let [a, b, c] = [0, 1, 2].map(|i| was.anchors[i].at);
    assert_eq!(ends, [(2, b, c), (2, a, b)]);
    assert_eq!(me.stage.children(&p(&made["layer"])), paths);
    // An end has nothing on its other side.
    assert!(
        me.tries("art.cut_path", json!({"path": path, "anchor": 0}))
            .is_err()
    );
    // An anchor or a place that is not there is an error, not another one.
    let triangle = json!({"kind": "path", "outline": [
        {"closed": true, "anchors": [[0, 0], [50, 0], [50, 50]]},
    ]});
    let new = me.run(
        "art.create",
        json!({"within": made["layer"], "objects": [triangle]}),
    );
    let triangle = p(&new["paths"][0]);
    let closed = of(&me, &triangle);
    for wrong in [
        json!({"path": triangle, "anchor": 3}),
        json!({"path": triangle, "anchor": 4, "t": 0.5}),
        json!({"path": triangle, "anchor": 4, "t": 1.0}),
        json!({"path": triangle, "anchor": 0, "t": 1.5}),
        json!({"path": triangle, "anchor": 0, "t": -0.5}),
        json!({"path": triangle, "contour": 1, "anchor": 0}),
    ] {
        assert!(me.tries("art.cut_path", wrong.clone()).is_err(), "{wrong}");
        assert_eq!(of(&me, &triangle), closed);
    }
    me.undo();
    me.undo();
    assert_eq!(of(&me, &path), was);
}

/// Two squares over each other: what they share is taken out, is one with the rest, goes away.
/// How much of the drawing each of these covers, in whole points, the largest first.
fn areas(me: &Person, paths: &Json) -> Vec<i64> {
    use bae_vector::kurbo::Shape as _;
    let of = |path: &Json| {
        let view = me.stage.prim(&p(path)).unwrap();
        let outline = place::bez_path(&shape::outline(&view).unwrap());
        let to = place::in_drawing(&me.stage, &p(path));
        (to * outline).area().abs().round() as i64
    };
    let mut all: Vec<i64> = paths.as_array().unwrap().iter().map(of).collect();
    all.sort_unstable_by(|a, b| b.cmp(a));
    all
}

#[test]
fn an_eraser_takes_areas_away_and_cuts_lines() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let objects = json!([
        square("square", [0.0, 100.0], 100.0, 1.0),
        open_path("line", &[&[200.0, 50.0], &[300.0, 50.0]]),
        square("beside", [400.0, 100.0], 100.0, 1.0),
    ]);
    let layer = made["layer"].clone();
    let new = me.run("art.create", json!({"within": layer, "objects": objects}));
    let all = new["paths"].clone();
    let before = me.text();
    // Down through the square: two of it.
    let down = json!([[50.0, -20.0], [50.0, 120.0]]);
    let out = me.run(
        "art.erase",
        json!({"objects": all, "points": down, "size": 20.0}),
    );
    assert_eq!(areas(&me, &out["paths"]), [4000, 4000]);
    assert!(out["paths"].as_array().unwrap().contains(&all[0]));
    assert_eq!(query::artwork(&me.stage, &p(&layer)).len(), 4);
    let wide = |path: &Json| me.value(path, "stroke:width");
    assert!(
        out["paths"]
            .as_array()
            .unwrap()
            .iter()
            .all(|path| wide(path) == wide(&all[0]))
    );
    me.undo();
    assert_eq!(me.text(), before, "one step");
    // A dot makes a hole; a flat one is not round.
    let dot = json!({"objects": all, "points": [[50.0, 50.0]], "size": 20.0});
    let out = me.run("art.erase", dot);
    assert_eq!(out["paths"], json!([all[0]]));
    assert_eq!(areas(&me, &out["paths"]), [10_000 - 314]);
    me.undo();
    let flat = json!({"objects": all, "points": [[50.0, 50.0]], "size": 20.0, "roundness": 50.0, "angle": 90.0});
    let out = me.run("art.erase", flat);
    assert_eq!(areas(&me, &out["paths"]), [10_000 - 157]);
    let outline = shape::outline(&me.stage.prim(&p(&all[0])).unwrap()).unwrap();
    let hole = Outline::new(vec![outline.contours[1].clone()]);
    let hole = bae_vector::kurbo::Shape::bounding_box(&place::bez_path(&hole));
    let near = |v: f64, to: f64| (v - to).abs() < 0.05;
    assert!(
        near(hole.width(), 10.0) && near(hole.height(), 20.0),
        "{hole:?}"
    );
    me.undo();
    // A line falls apart where it goes over it.
    let across = json!([[250.0, 0.0], [250.0, 100.0]]);
    let out = me.run(
        "art.erase",
        json!({"objects": all, "points": across, "size": 20.0}),
    );
    let ends: Vec<_> = out["paths"]
        .as_array()
        .unwrap()
        .iter()
        .map(|path| places(&me, &p(path)))
        .collect();
    let near = |v: f64, to: f64| (v - to).abs() < 0.01;
    assert_eq!(ends.len(), 2);
    assert!(
        near(ends[0][0][0][0], 260.0) && near(ends[0][0][1][0], 300.0),
        "{ends:?}"
    );
    assert!(
        near(ends[1][0][0][0], 200.0) && near(ends[1][0][1][0], 240.0),
        "{ends:?}"
    );
    me.undo();
    // All of it, in a rectangle.
    let whole = json!({"objects": all, "area": [-10.0, -10.0, 310.0, 110.0]});
    assert_eq!(me.run("art.erase", whole)["paths"], json!([]));
    assert_eq!(me.names(&p(&layer)), "beside");
    assert!(me.tries("art.erase", json!({"objects": [all[2]]})).is_err());
    assert_eq!(me.names(&p(&layer)), "beside");
}

#[test]
fn a_knife_cuts_from_edge_to_edge() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let objects = json!([
        square("square", [0.0, 100.0], 100.0, 1.0),
        open_path("line", &[&[-50.0, 50.0], &[150.0, 50.0]]),
    ]);
    let layer = made["layer"].clone();
    let new = me.run("art.create", json!({"within": layer, "objects": objects}));
    let all = new["paths"].clone();
    let before = me.text();
    let straight = json!([[30.0, -20.0], [30.0, 120.0]]);
    let out = me.run("art.knife", json!({"objects": all, "points": straight}));
    assert_eq!(areas(&me, &out["paths"]), [7000, 3000]);
    let line = me.stage.prim(&p(&all[1])).unwrap();
    assert_eq!(
        shape::outline(&line).unwrap().contours.len(),
        1,
        "open ones stay"
    );
    let both = json!([p(&all[0])]);
    assert!(
        bae_draw::commands::knifed(
            &me.stage,
            &[p(&both[0])],
            &[[90.0, -9.0], [90.0, 20.0]],
            0.5
        )
        .is_empty()
    );
    me.undo();
    assert_eq!(me.text(), before, "one step");
    // By hand: in, out and in again, and no farther than the middle.
    let wave: Vec<[f64; 2]> = (0..=150)
        .map(f64::from)
        .map(|x| {
            [
                x - 20.0,
                50.0 + 60.0 * (x / 150.0 * std::f64::consts::TAU).sin(),
            ]
        })
        .collect();
    let out = me.run("art.knife", json!({"objects": all, "points": wave}));
    let areas = areas(&me, &out["paths"]);
    // (A corner, and two halves.)
    let whole: i64 = areas.iter().sum();
    assert!(
        areas.len() == 3 && areas[2] == 9 && whole >= 9_998,
        "{areas:?}"
    );
    me.undo();
    let short = json!([[50.0, -20.0], [50.0, 70.0]]);
    let out = me.run("art.knife", json!({"objects": all, "points": short}));
    assert_eq!(out["paths"], json!([]));
    assert_eq!(me.text(), before);
}

#[test]
fn stretches_of_paths_go_or_get_smooth() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    // A line with a tooth every 10 points, straight at both ends.
    let teeth: Vec<Vec<f64>> = (0..=40)
        .map(|i| {
            let up = (10..=30).contains(&i) && i % 2 == 0;
            vec![f64::from(i) * 10.0, if up { 6.0 } else { 0.0 }]
        })
        .collect();
    let teeth: Vec<&[f64]> = teeth.iter().map(Vec::as_slice).collect();
    let objects = json!([
        open_path("teeth", &teeth),
        square("square", [0.0, 200.0], 100.0, 1.0)
    ]);
    let layer = made["layer"].clone();
    let new = me.run("art.create", json!({"within": layer, "objects": objects}));
    let all = new["paths"].clone();
    let along = json!([[90.0, 3.0], [310.0, 3.0]]);
    let smooth = json!({"objects": all, "points": along, "reach": 12.0, "error": 2.0});
    let out = me.run("art.smooth_path", smooth);
    assert_eq!(out["paths"], json!([all[0]]));
    let is = &places(&me, &p(&all[0]))[0];
    assert!(is.len() < 25, "{is:?}");
    assert_eq!((is[0], is[is.len() - 1]), ([0.0, 0.0], [400.0, 0.0]));
    let within = is.iter().filter(|at| (120.0..280.0).contains(&at[0]));
    assert!(within.clone().count() > 0 || is.len() < 20);
    assert!(
        within.clone().all(|at| (1.0..5.0).contains(&at[1])),
        "{is:?}"
    );
    // All around a square: a circle nearly.
    let around = json!([
        [0.0, 100.0],
        [100.0, 100.0],
        [100.0, 200.0],
        [0.0, 200.0],
        [0.0, 100.0]
    ]);
    let smooth = json!({"objects": [all[1]], "points": around, "reach": 12.0, "error": 1.0});
    me.run("art.smooth_path", smooth);
    let (closed, _) = said(&me, &p(&all[1]));
    let area = areas(&me, &json!([all[1]]))[0];
    assert!(closed && (9_000..10_000).contains(&area), "{area}");
    me.undo();
    // A corner of it is gone.
    let corner = json!([[100.0, 180.0], [100.0, 200.0], [70.0, 200.0]]);
    let gone = json!({"objects": [all[1]], "points": corner, "reach": 4.0});
    let out = me.run("art.erase_path", gone);
    assert_eq!(out["paths"], json!([all[1]]));
    let is = &places(&me, &p(&all[1]))[0];
    assert_eq!(is.len(), 5);
    let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 0.01;
    assert!(
        near(is[0], [100.0, 176.0]) && near(is[4], [66.0, 200.0]),
        "{is:?}"
    );
    assert!(!said(&me, &p(&all[1])).0);
}

#[test]
fn shapes_are_built_of_pieces() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let with = |name: &str, at: [f64; 2], red: f64| {
        let mut one = rectangle(name, at, [100.0, 100.0]);
        one["set"] = json!({"fill:kind": kind("color"), "fill:color": color(red)});
        one
    };
    let objects = json!([
        with("top", [80.0, 80.0], 1.0),
        with("low", [40.0, 40.0], 0.5)
    ]);
    let new = me.run(
        "art.create",
        json!({"within": made["layer"], "objects": objects}),
    );
    let both = new["paths"].clone();
    let [top, low] = [0, 1].map(|i| both[i].clone());
    let all: Vec<PrimPath> = both.as_array().unwrap().iter().map(p).collect();
    assert_eq!(bae_draw::commands::faces(&me.stage, &all).len(), 3);
    let size = |me: &Person, path: &Json| {
        use bae_vector::kurbo::Shape as _;
        let path = p(path);
        let view = me.stage.prim(&path).unwrap();
        let to = place::in_drawing(&me.stage, &path);
        let path = to * place::bez_path(&shape::outline(&view).unwrap());
        path.area().abs().round()
    };
    let before = me.text();
    // The middle alone.
    let middle = json!({"objects": both, "points": [[60.0, 60.0]]});
    let out = me.run("art.build_shape", middle)["paths"].clone();
    assert_eq!(out.as_array().unwrap().len(), 3);
    assert_eq!(
        [size(&me, &out[0]), size(&me, &top), size(&me, &low)],
        [3600.0, 6400.0, 6400.0]
    );
    assert_eq!(
        me.value(&out[0], "fill:color"),
        Some(Value::Color([1.0, 0.0, 0.0, 1.0]))
    );
    let children = me.stage.children(&p(&made["layer"]));
    assert_eq!(children[0], p(&out[0]));
    me.undo();
    assert_eq!(me.text(), before);
    // The middle and the lower one: nothing of that is left.
    let two = json!({"objects": both, "points": [[60.0, 60.0], [10.0, 10.0]],
        "set": {"fill:color": color(0.2)}, "prim": "new"});
    let out = me.run("art.build_shape", two)["paths"].clone();
    assert_eq!(p(&out[0]).name(), "new");
    assert_eq!([size(&me, &out[0]), size(&me, &top)], [10000.0, 6400.0]);
    assert!(!me.stage.has_prim(&p(&low)));
    assert_eq!(
        me.value(&out[0], "fill:color"),
        Some(Value::Color([0.2, 0.0, 0.0, 1.0]))
    );
    me.undo();
    // Taken away.
    let gone = json!({"objects": both, "points": [[60.0, 60.0]], "remove": true});
    let out = me.run("art.build_shape", gone)["paths"].clone();
    assert_eq!(out, both);
    assert_eq!([size(&me, &top), size(&me, &low)], [6400.0, 6400.0]);
    let none = json!({"objects": both, "points": [[500.0, 60.0]]});
    assert!(me.tries("art.build_shape", none).is_err());
}

#[test]
fn an_artboard_gets_another_place_among_the_others() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let drawing = p(&made["path"]);
    for name in ["b", "c"] {
        me.run(
            "artboard.create",
            json!({"drawing": made["path"], "name": name}),
        );
    }
    let first = query::artboards(&me.stage, &drawing);
    let before = me.text();
    me.run("artboard.update", json!({"artboard": first[2], "index": 0}));
    let now = query::artboards(&me.stage, &drawing);
    assert_eq!(now, [2, 0, 1].map(|i| first[i].clone()));
    me.undo();
    assert_eq!(query::artboards(&me.stage, &drawing), first);
    assert_eq!(me.text(), before);
}

#[test]
fn live_shapes_get_other_numbers() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let star = json!({"kind": "shape", "shape": "star", "at": [0, 0], "size": [80, 80]});
    let objects = json!([rectangle("card", [0.0; 2], [60.0, 40.0]), star]);
    let new = me.run(
        "art.create",
        json!({"within": made["layer"], "objects": objects}),
    );
    let count = |me: &Person, i: usize| {
        let view = me.stage.prim(&p(&new["paths"][i])).unwrap();
        shape::outline(&view).unwrap().contours[0].anchors.len()
    };
    let before = me.text();
    let six = json!({"type": "int", "value": 7});
    let set = json!({"corner_1": number(5.0), "corner_3": number(5.0), "sides": six});
    me.run(
        "art.set_shape",
        json!({"objects": [made["layer"]], "set": set}),
    );
    // (Two of four are round; seven points and as many between them.)
    assert_eq!([count(&me, 0), count(&me, 1)], [6, 14]);
    me.undo();
    assert_eq!(me.text(), before);
    let wrong = json!({"objects": new["paths"], "set": {"legs": six}});
    assert!(me.tries("art.set_shape", wrong).is_err());
    let none = json!({"objects": [new["paths"][0]], "set": {"sides": six}});
    assert!(me.tries("art.set_shape", none).is_err());
}

/// A color that is changed changes what is painted with it; when it goes, all looks as it did.
#[test]
fn swatches_are_kept_grouped_and_followed() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let drawing = made["path"].clone();
    let flag = |v: bool| json!({"type": "bool", "value": v});
    let new = me.run(
        "swatch.create",
        json!({"drawing": drawing, "swatches": [
            {"set": {"color": color(1.0)}},
            {"name": "Mine", "set": {"color": color(0.4), "global": flag(true)}},
        ]}),
    );
    let [red, mine] = [0, 1].map(|i| new["swatches"][i].clone());
    assert_eq!(me.value(&red, "name"), Some(Value::from("R=255 G=0 B=0")));
    let grouped = json!({"drawing": drawing, "group": "Dark", "with": [red],
        "swatches": [{"set": {"color": color(0.2)}}]});
    let group = me.run("swatch.create", grouped)["group"].clone();
    // (The next one comes before the groups.)
    me.run(
        "swatch.create",
        json!({"drawing": drawing, "swatches": [{"name": "next"}]}),
    );
    let names = |me: &Person| {
        let name = |path: &PrimPath| {
            let view = me.stage.prim(path).unwrap();
            view.value("name")
                .and_then(Value::as_str)
                .unwrap()
                .to_owned()
        };
        let all = swatches::entries(&me.stage, &p(&drawing)).into_iter();
        let all = all.map(|entry| match entry {
            swatches::Entry::Swatch(one) => name(&one),
            swatches::Entry::Group(group, inside) => {
                let inside: Vec<_> = inside.iter().map(name).collect();
                format!("{}({})", name(&group), inside.join(", "))
            }
        });
        all.collect::<Vec<_>>().join(", ")
    };
    let both = "Dark(R=255 G=0 B=0, R=51 G=0 B=0)";
    assert_eq!(names(&me), format!("Mine, next, {both}"));

    let set: serde_json::Map<String, Json> = swatches::paint(&me.stage, &p(&mine))
        .into_iter()
        .map(|(name, value)| (format!("fill:{name}"), json!(value)))
        .collect();
    let mut square = rectangle("square", [0.0; 2], [9.0; 2]);
    square["set"] = json!(set);
    let art = me.run(
        "art.create",
        json!({"within": made["layer"], "objects": [square]}),
    );
    let art = art["paths"][0].clone();
    let is = |me: &Person| {
        let view = me.stage.prim(&p(&art)).unwrap();
        match swatches::color(&me.stage, &view, "fill").0 {
            Some(Value::Color([red, ..])) => red,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(is(&me), 0.4);
    me.run(
        "swatch.update",
        json!({"swatch": mine, "name": "Yours", "set": {"color": color(0.6)}}),
    );
    assert_eq!(is(&me), 0.6);
    // A gradient is in no group.
    let ramp = json!({"name": "ramp", "set": {"swatch_kind": kind("gradient")}});
    let ramp = json!({"drawing": drawing, "into": group, "swatches": [ramp]});
    let ramp = me.run("swatch.create", ramp)["swatches"][0].clone();
    assert_eq!(names(&me), format!("Yours, next, ramp, {both}"));
    me.run("swatch.move", json!({"swatches": [ramp], "into": group}));
    assert_eq!(names(&me), format!("Yours, next, ramp, {both}"));
    me.run("swatch.delete", json!({"swatches": [ramp]}));
    // Into the group: what is painted with it finds it there.
    let moved = me.run(
        "swatch.move",
        json!({"swatches": [mine], "into": group, "before": format!("{}/{}",
            group.as_str().unwrap(), p(&red).name())}),
    );
    assert_eq!(names(&me), "next, Dark(Yours, R=255 G=0 B=0, R=51 G=0 B=0)");
    let there = moved["swatches"][0].clone();
    assert_eq!(
        me.value(&art, "fill:swatch"),
        Some(Value::PrimRef(p(&there)))
    );
    assert_eq!(is(&me), 0.6);
    me.run("swatch.ungroup", json!({"group": group}));
    assert_eq!(names(&me), "next, Yours, R=255 G=0 B=0, R=51 G=0 B=0");
    me.undo();
    assert_eq!(is(&me), 0.6);
    // Half of it, and gone.
    let half = json!({"objects": [art], "set": {"fill:tint": number(50.0)}});
    me.run("art.set_look", half);
    let before = me.text();
    me.run("swatch.delete", json!({"swatches": [group]}));
    assert_eq!(names(&me), "next");
    assert_eq!(
        me.value(&art, "fill:kind"),
        Some(Value::Enum("color".into()))
    );
    assert_eq!(
        me.value(&art, "fill:color"),
        Some(Value::Color([0.8, 0.5, 0.5, 1.0]))
    );
    assert_eq!(me.value(&art, "fill:swatch"), None);
    me.undo();
    assert_eq!(me.text(), before);
    // Not global any more: the same.
    me.run(
        "swatch.update",
        json!({"swatch": there, "set": {"global": flag(false)}}),
    );
    assert_eq!(
        me.value(&art, "fill:kind"),
        Some(Value::Enum("color".into()))
    );
    assert!(
        me.tries("swatch.delete", json!({"swatches": [art]}))
            .is_err()
    );
}

/// One paints with a color while the other changes it.
#[test]
fn a_swatch_is_changed_and_used_at_the_same_time() {
    let (mut me, mut other) = (Person::new("me"), Person::new("other"));
    let made = me.run("drawing.create", json!({}));
    let on = json!({"type": "bool", "value": true});
    let new = me.run(
        "swatch.create",
        json!({"drawing": made["path"], "swatches": [{"set": {"color": color(0.4), "global": on}}]}),
    );
    let swatch = new["swatches"][0].clone();
    let square = rectangle("square", [0.0; 2], [9.0; 2]);
    let art = me.run(
        "art.create",
        json!({"within": made["layer"], "objects": [square]}),
    );
    let art = art["paths"][0].clone();
    exchange(&mut me, &mut other);
    let of = json!({"type": "prim_ref", "value": swatch});
    let set = json!({"fill:kind": kind("swatch"), "fill:swatch": of, "fill:color": color(0.4)});
    me.run("art.set_look", json!({"objects": [art], "set": set}));
    other.run(
        "swatch.update",
        json!({"swatch": swatch, "set": {"color": color(0.9)}}),
    );
    exchange(&mut me, &mut other);
    for one in [&me, &other] {
        let view = one.stage.prim(&p(&art)).unwrap();
        let (is, _) = swatches::color(&one.stage, &view, "fill");
        assert_eq!(is, Some(Value::Color([0.9, 0.0, 0.0, 1.0])));
    }
}

/// Tints of each other, as two people or a broken file make them: painting with one ends.
#[test]
fn tints_in_a_circle_paint_something() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let one = |name: &str| json!({"name": name, "set": {"color": color(0.5), "global": {"type": "bool", "value": true}}});
    let both = [one("A"), one("B")];
    let new = me.run(
        "swatch.create",
        json!({"drawing": made["path"], "swatches": both}),
    );
    let [a, b] = [0, 1].map(|i| p(&new["swatches"][i]));
    let author = me.author.clone();
    let point = |me: &mut Person, from: &PrimPath, to: &PrimPath| {
        let to = Value::PrimRef(to.clone());
        let set = |tx: &mut bae_model::Transaction<'_>| {
            bae_model::making::set(tx, from, "tint", Value::Float(40.0))?;
            bae_model::making::set(tx, from, "swatch", to)
        };
        me.stage.transact(&author, "Tint", set).unwrap();
    };
    let of = |me: &Person, swatch: &PrimPath| {
        let all: BTreeMap<_, _> = swatches::paint(&me.stage, swatch).into_iter().collect();
        (all["swatch"].clone(), all["tint"].clone())
    };
    let tint = |v: f64| Value::Float(v);
    assert_eq!(of(&me, &a), (Value::PrimRef(a.clone()), tint(100.0)));
    point(&mut me, &a, &b);
    assert_eq!(of(&me, &a), (Value::PrimRef(b.clone()), tint(40.0)));
    point(&mut me, &b, &a);
    assert_eq!(of(&me, &a), (Value::PrimRef(b.clone()), tint(40.0)));
    assert_eq!(of(&me, &b), (Value::PrimRef(a.clone()), tint(40.0)));
    // Of itself.
    point(&mut me, &a, &a);
    assert_eq!(of(&me, &a).0, Value::PrimRef(a.clone()));
}

/// Ungroup All leaves a clipping group as it is; what is taken out keeps its order (Illustrator
/// 30.4).
#[test]
fn all_groups_come_apart_but_for_those_that_clip() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let square = |name: &str| rectangle(name, [0.0; 2], [9.0; 2]);
    let group =
        |name: &str, objects: Vec<Json>| json!({"kind": "group", "name": name, "objects": objects});
    let mut clip = square("clip");
    clip["set"] = json!({"clips": {"type": "bool", "value": true}});
    let objects = json!([group(
        "outer",
        vec![
            group("masked", vec![clip, square("content")]),
            square("in outer"),
            group(
                "inner",
                vec![square("one"), group("deep", vec![square("two")])]
            ),
            square("last"),
        ]
    )]);
    let all = me.run(
        "art.create",
        json!({"within": made["layer"], "objects": objects}),
    );
    let outer = all["paths"][0].clone();
    let names = |me: &Person, within: &PrimPath| -> Vec<String> {
        let name = |path: &PrimPath| {
            let view = me.stage.prim(path).unwrap();
            view.value("name").unwrap().as_str().unwrap().to_owned()
        };
        let all = query::artwork(&me.stage, within);
        all.iter().map(name).collect()
    };
    let layer = p(&made["layer"]);
    let out = me.run("art.ungroup", json!({"groups": [outer], "all": true}));
    let now = ["masked", "in outer", "one", "two", "last"];
    assert_eq!(names(&me, &layer), now);
    let paths = out["paths"].as_array().unwrap();
    assert_eq!(paths.len(), 5);
    assert_eq!(names(&me, &p(&paths[0])), ["clip", "content"]);
    me.undo();
    assert_eq!(names(&me, &layer), ["outer"]);
    // Without `all` one level.
    me.run("art.ungroup", json!({"groups": [all["paths"][0]]}));
    assert_eq!(names(&me, &layer), ["masked", "in outer", "inner", "last"]);
}

/// Colors go wherever they are: gradients, letters, groups; not what is locked, and a swatch only
/// when it is asked for.
#[test]
fn colors_become_others_wherever_they_are() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let new = me.run(
        "swatch.create",
        json!({"drawing": made["path"], "swatches": [
            {"name": "Mine", "set": {"color": color(0.4), "global": {"type": "bool", "value": true}}},
        ]}),
    );
    let mine = new["swatches"][0].clone();
    let with = |name: &str, set: Json| {
        let mut new = rectangle(name, [0.0; 2], [9.0; 2]);
        new["set"] = set;
        new
    };
    let list = |all: &[f64]| json!({"type": "float_list", "value": all});
    let mut text = TextDocument::new("ab", "ArialMT", 12.0);
    text.style.fill_color = [0.0, 0.0, 1.0, 1.0];
    let second = text.style.clone();
    text.runs = vec![StyleRun {
        start: 1,
        style: second,
    }];
    text.style.fill_color = [1.0, 0.0, 0.0, 0.5];
    text.style.stroke_color = Some([0.2, 0.0, 0.0, 1.0]);
    let locked = json!({"locked": {"type": "bool", "value": true},
        "fill:kind": kind("color"), "fill:color": color(1.0)});
    let objects = json!([
        {"kind": "group", "objects": [
            with("plain", json!({"fill:kind": kind("color"), "fill:color": color(1.0),
                "fill:ink": list(&[0.0, 1.0, 1.0, 0.0]),
                "stroke:kind": kind("color"), "stroke:color": color(0.2)})),
            with("locked", locked),
        ]},
        with("ramp", json!({"fill:kind": kind("gradient"),
            "fill:colors": list(&[0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.3])})),
        with("mine", json!({"fill:kind": kind("swatch"),
            "fill:swatch": {"type": "prim_ref", "value": mine}, "fill:tint": number(50.0)})),
        {"kind": "text", "at": [0.0, 0.0], "source": text},
    ]);
    let all = me.run(
        "art.create",
        json!({"within": made["layer"], "objects": objects}),
    );
    let all = all["paths"].as_array().unwrap().clone();
    let inside = query::artwork(&me.stage, &p(&all[0]));
    let inside: Vec<Json> = inside.iter().map(|path| json!(path)).collect();
    let paths: Vec<PrimPath> = all.iter().map(p).collect();
    let found = bae_draw::tones::of(&me.stage, &paths);
    let reds: Vec<[f64; 3]> = found.colors.iter().map(|tone| tone.color).collect();
    let red = |v: f64| [v, 0.0, 0.0];
    // (The stroke is looked at first; the red with inks is another one than that without.)
    assert_eq!(
        reds,
        [
            red(0.2),
            red(1.0),
            red(1.0),
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0]
        ]
    );
    assert_eq!(found.swatches, [p(&mine)]);

    let other = |red: f64| json!({"color": [red, 0.0, 0.0]});
    let printed = json!({"color": [1.0, 0.0, 0.0], "ink": [0.0, 1.0, 1.0, 0.0]});
    let half = json!({"color": [0.5, 0.5, 0.5], "ink": [0.0, 0.0, 0.0, 0.5]});
    let params = json!({"objects": all, "swatches": [[mine, other(0.6)]], "colors": [
        [printed, half], [other(1.0), other(0.9)], [other(0.2), other(0.1)],
        [json!({"color": [0.0, 1.0, 0.0]}), other(0.8)],
    ]});
    me.run("art.edit_colors", params);
    let gray = Value::Color([0.5, 0.5, 0.5, 1.0]);
    assert_eq!(me.value(&inside[0], "fill:color"), Some(gray));
    let ink = Value::FloatList(vec![0.0, 0.0, 0.0, 0.5]);
    assert_eq!(me.value(&inside[0], "fill:ink"), Some(ink));
    let red = |v: f64| Some(Value::Color([v, 0.0, 0.0, 1.0]));
    assert_eq!(me.value(&inside[0], "stroke:color"), red(0.1));
    assert_eq!(me.value(&inside[1], "fill:color"), red(1.0));
    // (What comes after the stops is the middle between them.)
    let stops = vec![0.0, 0.9, 0.0, 0.0, 1.0, 0.8, 0.0, 0.0, 0.3];
    assert_eq!(
        me.value(&all[1], "fill:colors"),
        Some(Value::FloatList(stops))
    );
    // Half of the swatch is half of its new color, and it is a color of its own.
    assert_eq!(
        me.value(&all[2], "fill:kind").unwrap().as_str(),
        Some("color")
    );
    assert_eq!(me.value(&all[2], "fill:color"), {
        let part = |v: f64| 1.0 - (1.0 - v) * 0.5;
        Some(Value::Color([part(0.6), part(0.0), part(0.0), 1.0]))
    });
    assert_eq!(me.value(&all[2], "fill:swatch"), None);
    let Some(Value::TextDocument(text)) = me.value(&all[3], "text:source") else {
        panic!("a text")
    };
    assert_eq!(text.style_at(0).fill_color, [0.9, 0.0, 0.0, 0.5]);
    assert_eq!(text.style_at(0).stroke_color, Some([0.1, 0.0, 0.0, 1.0]));
    assert_eq!(text.style_at(1).fill_color, [0.0, 0.0, 1.0, 1.0]);
    // One step; what is locked cannot be asked for itself.
    me.undo();
    assert_eq!(me.value(&inside[0], "stroke:color"), red(0.2));
    let locked = json!({"objects": [inside[1]], "colors": []});
    assert!(me.tries("art.edit_colors", locked).is_err());
}

/// A group of the letters, the last one on top, each in its color; the text's opacity is the
/// group's.
#[test]
fn letters_become_paths() {
    let mut me = Person::new("me");
    let (_, layer, [a, ..]) = abc(&mut me);
    let mut source = TextDocument::new("Oi b", "ArialMT", 40.0);
    let style = |red: f64| {
        let mut style = source.style.clone();
        style.fill_color = [red, 0.0, 0.0, 1.0];
        style
    };
    let [one, two] = [style(1.0), style(0.5)];
    let runs = [(1, two), (2, one.clone())];
    source.runs = runs.map(|(start, style)| StyleRun { start, style }).into();
    source.style = one;
    let text = json!({"kind": "text", "name": "words", "at": [30.0, 300.0], "source": source,
        "set": {"transform:opacity": number(50.0)}});
    let made = me.run(
        "art.create",
        json!({"within": layer, "above": a, "objects": [text]}),
    );
    let text = made["paths"][0].clone();
    let out = me.run("art.create_outlines", json!({"objects": [text]}));
    assert!(!me.stage.has_prim(&p(&text)));
    let group = out["paths"][0].clone();
    assert_eq!(query::artwork(&me.stage, &p(&layer))[0], p(&group));
    let opacity = me.value(&group, "transform:opacity");
    assert_eq!(opacity, Some(Value::Float(50.0)));
    assert_eq!(me.value(&group, "name"), None);
    let letters = query::artwork(&me.stage, &p(&group));
    let of = |path: &PrimPath| {
        let view = me.stage.prim(path).unwrap();
        let red = match view.value("fill:color") {
            Some(Value::Color([red, ..])) => *red,
            other => panic!("{other:?}"),
        };
        let place = place::in_drawing(&me.stage, &path.parent().unwrap());
        let area = place::bounds(&me.stage, path, place).unwrap();
        (red, shape::outline(&view).unwrap().contours.len(), area)
    };
    let all: Vec<_> = letters.iter().map(of).collect();
    // b, i, O: from the top down; each has two contours.
    let said: Vec<_> = all.iter().map(|(red, count, _)| (*red, *count)).collect();
    assert_eq!(said, [(1.0, 2), (0.5, 2), (1.0, 2)]);
    assert!(all[0].2.x0 > all[1].2.x1 && all[1].2.x0 > all[2].2.x1);
    assert!(all.iter().all(|(_, _, r)| r.y1 < 302.0 && r.y0 > 260.0));
    me.undo();
    assert!(me.stage.has_prim(&p(&text)));
    // Without a text there is nothing to do.
    assert!(
        me.tries("art.create_outlines", json!({"objects": [a]}))
            .is_err()
    );
}

/// Single anchors, paths nobody sees and empty texts go, and a group that has nothing else.
#[test]
fn what_nobody_sees_is_cleaned_up() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let painted = json!({"fill:kind": kind("color"), "fill:color": color(1.0)});
    let flag = json!({"type": "bool", "value": true});
    let with = |name: &str, set: Json| {
        let mut new = rectangle(name, [0.0; 2], [9.0; 2]);
        new["set"] = set;
        new
    };
    let point = |name: &str| {
        let mut one = open_path(name, &[&[5.0, 5.0]]);
        one["set"] = painted.clone();
        one
    };
    let text = |name: &str, what: &str| {
        let source = TextDocument::new(what, "ArialMT", 12.0);
        json!({"kind": "text", "name": name, "at": [0.0, 0.0], "source": source})
    };
    let group =
        |name: &str, objects: Vec<Json>| json!({"kind": "group", "name": name, "objects": objects});
    let objects = json!([
        with("seen", painted.clone()),
        with("unpainted", json!({})),
        with("guide", json!({"guide": flag})),
        with("locked", json!({"locked": flag})),
        point("point"),
        text("says", "A"),
        text("empty", ""),
        group(
            "goes",
            vec![point("p"), group("deep", vec![with("u", json!({}))])]
        ),
        group(
            "stays",
            vec![with("clip", json!({"clips": flag})), with("u2", json!({}))]
        ),
    ]);
    me.run(
        "art.create",
        json!({"within": made["layer"], "objects": objects}),
    );
    let names = |me: &Person| {
        let mut open = vec![p(&made["layer"])];
        let mut out = Vec::new();
        while let Some(path) = open.pop() {
            let mut inside = query::artwork(&me.stage, &path);
            let name = |path: &PrimPath| {
                let view = me.stage.prim(path).unwrap();
                view.value("name").unwrap().as_str().unwrap().to_owned()
            };
            out.extend(inside.iter().map(name));
            inside.reverse();
            open.append(&mut inside);
        }
        out.join(" ")
    };
    let all = names(&me);
    let some = json!({"drawing": made["path"], "points": false, "texts": false});
    me.run("art.clean_up", some);
    assert_eq!(
        names(&me),
        "seen guide locked point says empty goes stays p clip"
    );
    me.undo();
    assert_eq!(names(&me), all);
    let gone = me.run("art.clean_up", json!({"drawing": made["path"]}));
    assert_eq!(names(&me), "seen guide locked says stays clip");
    assert_eq!(gone["paths"].as_array().unwrap().len(), 5);
}

#[test]
fn a_path_becomes_a_grid() {
    let mut me = Person::new("me");
    let (_, layer, [a, b, c]) = abc(&mut me);
    let red =
        json!({"objects": [a], "set": {"fill:kind": kind("color"), "fill:color": color(1.0)}});
    me.run("art.set_look", red);
    // a and b together: 90 to 220 across, 90 to 110 down.
    let params = json!({"objects": [b, a], "rows": 2, "columns": 3, "gutters": [4.0, 5.0],
        "guides": [0.0, 0.0, 500.0, 400.0]});
    let made = me.run("art.split_grid", params);
    let cells: Vec<PrimPath> = made["paths"].as_array().unwrap().iter().map(p).collect();
    assert_eq!(cells.len(), 6);
    let area = |path: &PrimPath| {
        let within = place::in_drawing(&me.stage, &path.parent().unwrap());
        let r = place::bounds(&me.stage, path, within).unwrap();
        [r.x0, r.y0, r.x1, r.y1].map(|v| (v * 1e6).round() / 1e6)
    };
    assert_eq!(area(&cells[0]), [90.0, 90.0, 130.0, 98.0]);
    assert_eq!(area(&cells[5]), [180.0, 102.0, 220.0, 110.0]);
    for cell in &cells {
        let view = me.stage.prim(cell).unwrap();
        assert_eq!(view.value("fill:kind").unwrap().as_str(), Some("color"));
    }
    // Six guides down and four across, under the cells and above what was below them.
    let all = query::artwork(&me.stage, &p(&layer));
    assert_eq!(all.len(), 6 + 10 + 1);
    assert_eq!(all[..6], cells);
    assert_eq!(all[16], p(&c));
    assert_eq!(area(&all[6]), [90.0, 0.0, 90.0, 400.0]);
    assert_eq!(area(&all[15]), [0.0, 110.0, 500.0, 110.0]);
    assert_eq!(me.value(&json!(all[6]), "guide"), Some(Value::Bool(true)));
    me.undo();
    assert_eq!(query::artwork(&me.stage, &p(&layer)).len(), 3);
    // No room for the gutters.
    let narrow = json!({"objects": [a], "rows": 1, "columns": 9, "gutters": [0.0, 5.0]});
    assert!(me.tries("art.split_grid", narrow).is_err());
}

/// Where every path of the drawing is seen, by its name, also through instances of symbols.
fn seen_through(who: &Person, drawing: &Json) -> BTreeMap<String, Vec<[i64; 4]>> {
    let stage = &who.stage;
    let mut out: BTreeMap<String, Vec<[i64; 4]>> = BTreeMap::new();
    let layers = query::layers(stage, &p(drawing));
    let mut open: Vec<_> = layers.into_iter().map(|l| (l, Affine::IDENTITY)).collect();
    while let Some((art, to)) = open.pop() {
        let view = stage.prim(&art).unwrap();
        if view.is_a(&PrimType::ART_PATH) {
            let is = place::bounds(stage, &art, to).unwrap();
            let is = [is.x0, is.y0, is.x1, is.y1].map(|v| (v * 100.0).round() as i64);
            let name = view.value("name").unwrap().as_str().unwrap();
            out.entry(name.to_owned()).or_default().push(is);
        }
        let to = to * place::Placed::of(&view).matrix();
        let shown = view.value("source").and_then(Value::as_prim_ref);
        let inside = query::artwork(stage, shown.unwrap_or(&art));
        open.extend(inside.into_iter().map(|a| (a, to)));
    }
    out.values_mut().for_each(|all| all.sort_unstable());
    out
}

/// Symbols: made of what is there, shown elsewhere, changed, taken apart again; nothing moves.
#[test]
fn symbols_are_made_and_taken_apart() {
    let mut me = Person::new("me");
    let (drawing, layer, [a, b, c]) = abc(&mut me);
    // One of them in a group that is turned.
    let group = me.run("art.group", json!({"objects": [b]}))["path"].clone();
    me.run(
        "art.transform",
        json!({"objects": [group], "rotate": 90.0, "about": [0.0, 0.0]}),
    );
    let b = json!(query::artwork(&me.stage, &p(&group))[0]);
    let before = seen_through(&me, &drawing);
    let steps = me.text();
    let made = me.run("symbol.create", json!({"objects": [a, b], "name": "Two"}));
    assert_eq!(seen_through(&me, &drawing), before);
    let (symbol, instance) = (made["symbol"].clone(), made["instance"].clone());
    assert_eq!(me.names(&p(&symbol)), "a b");
    let first = &query::artwork(&me.stage, &p(&layer))[0];
    assert_eq!(first, &p(&instance), "where the topmost one was");
    me.undo();
    assert_eq!(me.text(), steps, "one step");
    let made = me.run("symbol.create", json!({"objects": [a, b], "name": "Two"}));
    let (symbol, instance) = (made["symbol"].clone(), made["instance"].clone());

    // A second one of that name has another; one that is made of copies leaves all as it is.
    let kept = me.run(
        "symbol.create",
        json!({"objects": [c], "name": "Two", "keep": true, "about": [0.0, 0.0]}),
    );
    assert_eq!(kept["instance"], Json::Null);
    let name = |me: &Person, s: &Json| me.value(s, "name");
    assert_eq!(
        name(&me, &kept["symbol"]),
        Some(Value::String("Two 1".into()))
    );
    assert_eq!(seen_through(&me, &drawing), before);
    let rename = |s: &Json, name: &str| json!({"symbol": s, "name": name});
    assert!(me.tries("symbol.update", rename(&symbol, "Two 1")).is_err());
    assert!(me.tries("symbol.update", rename(&symbol, " ")).is_err());
    me.run("symbol.update", rename(&symbol, "Pair"));

    // Another instance, half as large and turned: broken up it is seen as before.
    let new = json!([{"kind": "instance", "source": symbol, "at": [300.0, 200.0]}]);
    let other = me.run("art.create", json!({"within": layer, "objects": new}));
    let other = other["paths"][0].clone();
    me.run(
        "art.transform",
        json!({"objects": [other], "rotate": 30.0, "scale": [50.0, 50.0]}),
    );
    me.run(
        "art.set_look",
        json!({"objects": [other], "set": {"transform:opacity": number(60.0)}}),
    );
    let twice = seen_through(&me, &drawing);
    assert_eq!(twice["a"].len(), 2);
    let broken = me.run("art.break_symbol", json!({"instances": [other]}));
    let broken = broken["paths"][0].clone();
    assert_eq!(seen_through(&me, &drawing), twice);
    assert_eq!(
        me.value(&broken, "transform:opacity"),
        Some(Value::Float(60.0))
    );
    // Of a single object nothing else is left.
    let new = json!([{"kind": "instance", "source": kept["symbol"], "at": [9.0, 0.0]}]);
    let one = me.run("art.create", json!({"within": layer, "objects": new}));
    let one = me.run("art.break_symbol", json!({"instances": one["paths"]}));
    assert_eq!(name(&me, &one["paths"][0]), Some(Value::String("c".into())));

    // Another symbol in its place, where it is.
    me.run(
        "art.replace_symbol",
        json!({"instances": [instance], "symbol": kept["symbol"]}),
    );
    let shown = seen_through(&me, &drawing);
    assert_eq!((shown["a"].len(), shown["c"].len()), (1, 3));
    me.undo();

    // A symbol in one: it cannot show itself, however that is asked for.
    let outer = me.run("symbol.create", json!({"objects": [instance, c]}));
    assert_eq!(
        name(&me, &outer["symbol"]),
        Some(Value::String("New Symbol".into()))
    );
    let inner = query::artwork(&me.stage, &p(&outer["symbol"]));
    let ring = json!({"instances": [inner[0]], "symbol": outer["symbol"]});
    assert!(me.tries("art.replace_symbol", ring).is_err());
    let ring = json!({"symbol": symbol, "objects": [outer["instance"]]});
    assert!(me.tries("symbol.redefine", ring).is_err());

    // It goes: what showed it is what it was.
    let all = seen_through(&me, &drawing);
    me.run("symbol.delete", json!({"symbols": [symbol]}));
    assert_eq!(seen_through(&me, &drawing), all);
    me.run(
        "symbol.delete",
        json!({"symbols": [outer["symbol"]], "instances": "delete"}),
    );
    assert!(!seen_through(&me, &drawing).contains_key("b") || all["b"].len() > 1);
    assert_eq!(
        query::symbols(&me.stage, &p(&drawing)),
        [p(&kept["symbol"])]
    );
}

/// A symbol shows something else; copies of them, and another order.
#[test]
fn symbols_are_changed_and_put_in_order() {
    let mut me = Person::new("me");
    let (drawing, layer, [a, b, c]) = abc(&mut me);
    let made = me.run("symbol.create", json!({"objects": [a], "name": "S"}));
    let symbol = made["symbol"].clone();
    let new = json!([{"kind": "instance", "source": symbol, "at": [50.0, 60.0]}]);
    me.run("art.create", json!({"within": layer, "objects": new}));
    // An instance of it with something else is what it is to be: that shows what it was.
    let again = me.run(
        "symbol.redefine",
        json!({"symbol": symbol, "objects": [made["instance"], b]}),
    );
    assert_eq!(me.names(&p(&symbol)), "a b");
    let shown = seen_through(&me, &drawing);
    assert_eq!((shown["a"].len(), shown["b"].len()), (2, 2));
    assert!(again["instance"].is_string());
    let copy = me.run("symbol.duplicate", json!({"symbols": [symbol]}));
    let copy = copy["symbols"][0].clone();
    assert_eq!(me.value(&copy, "name"), Some(Value::String("S 1".into())));
    let last = me.run("symbol.create", json!({"objects": [c]}))["symbol"].clone();
    me.run(
        "symbol.move",
        json!({"symbols": [last, copy], "before": symbol}),
    );
    let order = |all: [&Json; 3]| all.map(p).to_vec();
    assert_eq!(
        query::symbols(&me.stage, &p(&drawing)),
        order([&last, &copy, &symbol])
    );
    me.run("symbol.move", json!({"symbols": [last]}));
    assert_eq!(
        query::symbols(&me.stage, &p(&drawing)),
        order([&copy, &symbol, &last])
    );
}

/// Two people at once: one changes a symbol, the other breaks an instance of it up.
#[test]
fn two_people_and_a_symbol() {
    let mut a = Person::new("a");
    let (drawing, layer, [one, ..]) = abc(&mut a);
    let made = a.run("symbol.create", json!({"objects": [one], "name": "S"}));
    let new = json!([{"kind": "instance", "source": made["symbol"], "at": [50.0, 60.0]}]);
    let second = a.run("art.create", json!({"within": layer, "objects": new}));
    let mut b = Person::new("b");
    b.takes(&a);
    let inside = query::artwork(&a.stage, &p(&made["symbol"]))[0].clone();
    a.run(
        "art.transform",
        json!({"objects": [inside], "scale": [200.0, 200.0], "about": [0.0, 0.0]}),
    );
    b.run("art.break_symbol", json!({"instances": second["paths"]}));
    exchange(&mut a, &mut b);
    let shown = seen_through(&a, &drawing);
    let wide = |r: &[i64; 4]| r[2] - r[0];
    let all: Vec<i64> = shown["a"].iter().map(wide).collect();
    assert_eq!(all.len(), 2);
    assert!(all.contains(&2000) && all.contains(&4000), "{all:?}");
    a.undo();
    let all = seen_through(&a, &drawing);
    assert!(all["a"].iter().all(|r| wide(r) == 2000), "only their own");
}

/// Letters, fonts and marks are changed in all texts at once, but not in what is hidden or locked.
#[test]
fn texts_get_other_letters_fonts_and_marks() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let flag = |v: bool| json!({"type": "bool", "value": v});
    let text = |what: &str, font: &str, set: Json| {
        let source = TextDocument::new(what, font, 12.0);
        json!({"kind": "text", "at": [0.0, 0.0], "source": source, "set": set})
    };
    let objects = json!([
        text("Red and red...", "ArialMT", json!({})),
        text("a red one", "Courier", json!({"locked": flag(true)})),
        {"kind": "group", "objects": [text("\"redder\"", "ArialMT", json!({}))]},
        text("red", "ArialMT", json!({"visible": flag(false)})),
    ]);
    let new = json!({"within": made["layer"], "objects": objects});
    let paths = me.run("art.create", new)["paths"].clone();
    let layer = p(&made["layer"]);
    let all = |me: &Person| {
        let texts = bae_draw::find::texts(&me.stage, &layer, true, true).into_iter();
        let docs = texts.filter_map(|t| bae_draw::find::document(&me.stage, &t));
        docs.collect::<Vec<_>>()
    };
    let said = |me: &Person| {
        let all = all(me).into_iter().map(|doc| doc.text);
        all.collect::<Vec<_>>().join("|")
    };
    let was = said(&me);
    let mut look = json!({"within": made["path"], "find": "red", "replace": "blue"});
    let out = me.run("art.replace_text", look.clone());
    assert_eq!(said(&me), "blue and blue...|a red one|\"blueder\"|red");
    assert_eq!(
        (&out["count"], out["paths"].as_array().unwrap().len()),
        (&json!(3), 2)
    );
    me.undo();
    assert_eq!(said(&me), was, "one step");
    for option in ["case", "whole", "hidden", "locked"] {
        look[option] = json!(true);
    }
    me.run("art.replace_text", look);
    assert_eq!(said(&me), "Red and blue...|a blue one|\"redder\"|blue");
    me.undo();
    assert!(
        me.tries(
            "art.replace_text",
            json!({"within": made["path"], "find": ""})
        )
        .is_err()
    );

    let marks = json!({"objects": [made["layer"]], "quotes": true, "ellipses": true});
    me.run("art.smart_punctuation", marks);
    assert_eq!(said(&me), "Red and red…|a red one|“redder”|red");
    let fonts = json!({"objects": [made["layer"]], "from": "ArialMT", "to": "Helvetica"});
    let out = me.run("art.replace_font", fonts);
    assert_eq!(out["count"], json!(2));
    let has: Vec<String> = all(&me).into_iter().map(|doc| doc.style.font).collect();
    assert_eq!(has, ["Helvetica", "Courier", "Helvetica", "ArialMT"]);
    // What is locked is not changed by asking for it itself.
    let locked = json!({"objects": [paths[1]], "from": "Courier", "to": "ArialMT"});
    assert!(me.tries("art.replace_font", locked).is_err());
}

/// What `art` covers where it is seen, in hundredths, and the red of each color in it.
fn covers(who: &Person, drawing: &Json, art: &PrimPath) -> ([i64; 4], Vec<i64>) {
    use bae_vector::scene::DrawItem;
    let painter =
        bae_draw::scene::Painter::new(&who.stage, &p(drawing), &bae_draw::scene::NoSources);
    let within = place::in_drawing(&who.stage, &art.parent().unwrap());
    let items = painter.art(art, within);
    let is = bae_draw::scene::bounds(&items).unwrap();
    let reds = items.iter().filter_map(|item| match item {
        DrawItem::Fill(fill) => match fill.brush {
            bae_vector::Brush::Solid([r, ..]) => Some((r * 100.0).round() as i64),
            bae_vector::Brush::Gradient(_) => None,
        },
        _ => None,
    });
    let all = [is.x0, is.y0, is.x1, is.y1].map(|v| (v * 100.0).round() as i64);
    (all, reds.collect())
}

/// A brush is made of artwork, a line is drawn with it, and both change.
#[test]
fn strokes_are_drawn_with_brushes() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let (drawing, layer) = (made["path"].clone(), made["layer"].clone());
    let mut line = open_path("line", &[&[0.0, 0.0], &[200.0, 0.0]]);
    line["set"] = json!({"stroke:kind": kind("color"), "stroke:color": color(1.0),
        "stroke:width": number(2.0)});
    let grey = json!({"fill:kind": kind("color"), "fill:color": color(0.0)});
    let mut sheet = rectangle("sheet", [500.0, 500.0], [40.0, 10.0]);
    sheet["set"] = grey;
    let objects = json!([line, sheet]);
    let new = me.run("art.create", json!({"within": layer, "objects": objects}));
    let [line, sheet] = [0, 1].map(|i| new["paths"][i].clone());
    let line_at = p(&line);

    // An ellipse 6 wide and 3 high at a width of 1.
    let round = json!({"diameter": number(6.0), "roundness": number(50.0)});
    let nib = me.run("brush.create", json!({"drawing": drawing, "set": round}))["brush"].clone();
    let with = |brush: &Json| json!({"type": "prim_ref", "value": brush});
    let set = |brush: &Json| json!({"objects": [line], "set": {"stroke:brush": with(brush)}});
    me.run("art.set_look", set(&nib));
    let near = |a: [i64; 4], b: [i64; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 4);
    let is = covers(&me, &drawing, &line_at);
    assert!(near(is.0, [-600, -300, 20600, 300]), "{is:?}");

    // Artwork, along the line from end to end; its height is that of a line a point wide.
    let art = json!({"brush_kind": kind("art"), "tint": kind("tints")});
    let new = json!({"drawing": drawing, "name": "Sheet", "set": art, "objects": [sheet]});
    let art = me.run("brush.create", new.clone())["brush"].clone();
    assert!(me.stage.has_prim(&p(&sheet)), "it stays");
    assert_eq!(me.value(&art, "size"), Some(Value::Vec2([40.0, 10.0])));
    let other = me.run("brush.create", new)["brush"].clone();
    assert_eq!(
        me.value(&other, "name"),
        Some(Value::String("Sheet 1".into()))
    );
    me.run("art.set_look", set(&art));
    let is = covers(&me, &drawing, &line_at);
    assert!(near(is.0, [0, -1000, 20000, 1000]), "{is:?}");
    // (Black is the color of the line.)
    assert_eq!(is.1, [100]);
    me.run(
        "brush.update",
        json!({"brush": art, "set": {"scale": number(50.0), "tint": kind("none")}}),
    );
    let is = covers(&me, &drawing, &line_at);
    assert!(near(is.0, [0, -500, 20000, 500]) && is.1 == [0], "{is:?}");

    // Expanded it is a path that covers the same.
    let out = me.run("art.expand_appearance", json!({"objects": [line]}));
    let group = p(&out["paths"][0]);
    let now = covers(&me, &drawing, &group);
    assert!(
        near(now.0, [0, -500, 20000, 500]) && now.1 == [0],
        "{now:?}"
    );
    me.undo();
    // Without the brush the line is plain again, in one step.
    me.run("brush.delete", json!({"brushes": [art]}));
    assert_eq!(me.value(&line, "stroke:brush"), None);
    let plain = covers(&me, &drawing, &line_at);
    assert!(near(plain.0, [0, -100, 20000, 100]), "{plain:?}");
    me.undo();
    assert!(covers(&me, &drawing, &line_at).1 == [0]);
    let paths = me.run("brush.duplicate", json!({"brushes": [art]}))["brushes"].clone();
    me.run("brush.move", json!({"brushes": paths, "before": nib}));
    let all = bae_draw::brush::all(&me.stage, &p(&drawing));
    assert_eq!(all, [&paths[0], &nib, &art, &other].map(p));
    let wrong = json!({"drawing": drawing, "set": {"brush_kind": kind("art")}});
    assert!(me.tries("brush.create", wrong).is_err(), "without artwork");
}

/// One makes a brush thicker while another gives it to a second line.
#[test]
fn two_people_and_a_brush() {
    let mut a = Person::new("a");
    let (drawing, _, [one, two, _]) = abc(&mut a);
    let width = json!({"diameter": number(4.0)});
    let brush = a.run("brush.create", json!({"drawing": drawing, "set": width}))["brush"].clone();
    let with = |art: &Json| {
        let brush = json!({"type": "prim_ref", "value": brush});
        let set = json!({"stroke:kind": kind("color"), "stroke:color": color(1.0),
            "stroke:width": number(1.0), "stroke:brush": brush});
        json!({"objects": [art], "set": set})
    };
    a.run("art.set_look", with(&one));
    let mut b = Person::new("b");
    b.takes(&a);
    let thick = json!({"brush": brush, "set": {"diameter": number(10.0)}});
    a.run("brush.update", thick);
    b.run("art.set_look", with(&two));
    exchange(&mut a, &mut b);
    // (a is 20 × 20 about 100, 100; b 40 × 20 about 200, 100.)
    let seen = |who: &Person, art: &Json| covers(who, &drawing, &p(art)).0;
    for who in [&a, &b] {
        assert_eq!(seen(who, &one), [8500, 8500, 11500, 11500]);
        assert_eq!(seen(who, &two), [17500, 8500, 22500, 11500]);
    }
    a.undo();
    assert_eq!(
        seen(&a, &two),
        [17800, 8800, 22200, 11200],
        "only their own"
    );
}

/// A style is the look of an object: others get it, and follow it until they are changed by hand.
#[test]
fn styles_are_made_given_and_followed() {
    let mut me = Person::new("me");
    let (drawing, _, [a, b, c]) = abc(&mut me);
    let vec2 = |x: f64, y: f64| json!({"type": "vec2", "value": [x, y]});
    // (a is 20 × 20, b 40 × 20: the gradient goes from side to side.)
    let ramp = json!({"fill:kind": kind("gradient"), "fill:start_point": vec2(-10.0, 0.0),
        "fill:end_point": vec2(10.0, 0.0), "stroke:kind": kind("color"),
        "stroke:color": color(1.0), "stroke:width": number(3.0),
        "transform:opacity": number(50.0)});
    me.run("art.set_look", json!({"objects": [a], "set": ramp}));
    let round = json!({"objects": [a], "effect": "Adobe Round Corners", "params": {"radius": 4.0}});
    me.run("art.add_effect", round);
    let new = json!({"drawing": drawing, "name": "Card", "from": a});
    let style = me.run("style.create", new.clone())["style"].clone();
    let again = me.run("style.create", new)["style"].clone();
    assert_eq!(
        me.value(&again, "name"),
        Some(Value::String("Card 1".into()))
    );
    me.run("style.delete", json!({"styles": [again]}));
    assert_eq!(me.value(&a, "style"), None, "that was the last it had");
    let corner = Value::Vec2([50.0, 0.0]);
    assert_eq!(me.value(&style, "fill:end_point"), Some(corner));

    let group = me.run("art.group", json!({"objects": [b, c]}));
    let [b, c] = [0, 1].map(|i| group["objects"][i].clone());
    me.run(
        "art.apply_style",
        json!({"objects": [group["path"]], "style": style}),
    );
    assert_eq!(
        me.value(&b, "fill:end_point"),
        Some(Value::Vec2([20.0, 0.0])),
        "as wide as it is"
    );
    let effects = |me: &Person, art: &Json| {
        let sets = bae_draw::effects::sets(&me.stage, &p(art)).into_iter();
        sets.map(|s| (s.name, s.values)).collect::<Vec<_>>()
    };
    assert_eq!(effects(&me, &b), [("Adobe Round Corners", vec![4.0])]);
    assert_eq!(effects(&me, &c), effects(&me, &b));
    let half = Some(Value::Float(50.0));
    assert_eq!(me.value(&c, "transform:opacity"), half);
    // Changed by hand it does not follow any more; the other one does.
    let red =
        json!({"objects": [c], "set": {"fill:kind": kind("color"), "fill:color": color(1.0)}});
    me.run("art.set_look", red);
    assert_eq!(me.value(&c, "style"), None);
    let plain =
        json!({"objects": [a], "set": {"fill:kind": kind("color"), "fill:color": color(0.25)}});
    me.run("art.set_look", plain);
    me.run(
        "style.update",
        json!({"style": style, "from": a, "name": "Plate"}),
    );
    assert_eq!(me.value(&b, "fill:color"), me.value(&a, "fill:color"));
    assert_eq!(
        me.value(&c, "fill:color"),
        Some(Value::Color([1.0, 0.0, 0.0, 1.0]))
    );
    assert_eq!(me.value(&b, "style"), me.value(&a, "style"));
    me.undo();
    assert_eq!(
        me.value(&b, "fill:kind"),
        Some(Value::Enum("gradient".into()))
    );

    let copy = me.run("style.duplicate", json!({"styles": [style]}))["styles"][0].clone();
    me.run("style.move", json!({"styles": [copy], "before": style}));
    let all = query::styles(&me.stage, &p(&drawing));
    assert_eq!(all, [&copy, &style].map(p));
    assert_eq!(effects(&me, &copy), effects(&me, &b));
    me.run("art.break_style", json!({"objects": [b]}));
    assert_eq!(me.value(&b, "style"), None);
    assert_eq!(
        me.value(&b, "transform:opacity"),
        half,
        "it looks as it did"
    );
}

/// A line gets arrowheads; it ends in them, and they are as large as it is wide.
#[test]
fn lines_have_arrowheads() {
    let mut me = Person::new("me");
    let made = me.run("drawing.create", json!({}));
    let (drawing, layer) = (made["path"].clone(), made["layer"].clone());
    let mut line = open_path("line", &[&[0.0, 0.0], &[200.0, 0.0]]);
    line["set"] = json!({"stroke:kind": kind("color"), "stroke:color": color(1.0),
        "stroke:width": number(2.0)});
    let new = json!({"within": layer, "objects": [line, open_path("other", &[&[0.0, 9.0], &[9.0, 9.0]])]});
    let new = me.run("art.create", new);
    let line = new["paths"][0].clone();
    let end = json!({"named": "BAI Triangle"});
    me.run("art.set_arrows", json!({"objects": [line], "end": end}));
    // (5 × 5 at a width of 1; its tip is where the line ended.)
    let near = |a: [i64; 4], b: [i64; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 4);
    let is = covers(&me, &drawing, &p(&line));
    assert!(near(is.0, [0, -500, 20000, 500]), "{is:?}");
    assert_eq!(is.1, [100], "in its color");
    let all = |me: &Person| bae_draw::arrow::all(&me.stage, &p(&drawing)).len();
    assert_eq!(all(&me), 1);
    assert!(
        query::symbols(&me.stage, &p(&drawing)).is_empty(),
        "no panel shows it"
    );
    // The same again needs no second one. Twice as large, and after the line.
    let both = json!({"objects": [line], "start": end, "start_scale": 200.0, "beyond": true});
    me.run("art.set_arrows", both);
    assert_eq!(all(&me), 1);
    let is = covers(&me, &drawing, &p(&line));
    assert!(near(is.0, [-1680, -1000, 20840, 1000]), "{is:?}");
    me.undo();
    // As outlines, and expanded: what is seen stays.
    let was = covers(&me, &drawing, &p(&line)).0;
    for (command, objects) in [("art.outline_stroke", 1), ("art.expand_appearance", 2)] {
        let out = me.run(command, json!({"objects": [line]}));
        let new = p(&out["paths"][0]);
        let now = covers(&me, &drawing, &new).0;
        assert!(near(now, was), "{command}: {now:?} {was:?}");
        let mut count = 0;
        let mut open = vec![new];
        while let Some(art) = open.pop() {
            open.extend(query::artwork(&me.stage, &art));
            count += usize::from(me.stage.prim(&art).unwrap().is_a(&PrimType::ART_PATH));
        }
        assert_eq!(count, objects, "{command}");
        me.undo();
    }
    me.run("art.set_arrows", json!({"objects": [line], "end": "none"}));
    assert_eq!(me.value(&line, "stroke:arrow_end"), None);
    let wrong = json!({"objects": [line], "end": {"named": "nobody's"}});
    assert!(me.tries("art.set_arrows", wrong).is_err());
}

/// Objects become a pattern with a swatch; what is filled with it changes when they do.
#[test]
fn a_pattern_is_made_of_objects() {
    let mut me = Person::new("me");
    let (drawing, layer, [a, b, c]) = abc(&mut me);
    let fill = |red: f64| json!({"fill:kind": kind("color"), "fill:color": color(red)});
    me.run("art.set_look", json!({"objects": [a, b], "set": fill(1.0)}));
    // (a is 20 × 20 about 100, 100; b 40 × 20 about 200, 100: 90 to 220 across.)
    let made = me.run(
        "pattern.create",
        json!({"drawing": drawing, "objects": [a, b], "name": "Two"}),
    );
    let pattern = made["pattern"].clone();
    assert_eq!(made["at"], json!([90.0, 90.0]));
    let size = Some(Value::Vec2([130.0, 20.0]));
    assert_eq!(me.value(&pattern, "tile_size"), size);
    assert_eq!(me.names(&p(&pattern)), "a b");
    let swatch = made["swatch"].clone();
    let of = Value::PrimRef(p(&pattern));
    assert_eq!(me.value(&swatch, "pattern"), Some(of));
    assert!(me.stage.has_prim(&p(&a)), "they stay");

    let with = json!({"type": "prim_ref", "value": pattern});
    let at = json!({"type": "float_list", "value": [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]});
    let set = json!({"fill:kind": kind("pattern"), "fill:pattern": with, "fill:pattern_at": at});
    me.run("art.set_look", json!({"objects": [c], "set": set}));
    let pieces = |me: &Person| {
        use bae_vector::scene::DrawItem;
        let within = place::in_drawing(&me.stage, &p(&layer));
        let painter =
            bae_draw::scene::Painter::new(&me.stage, &p(&drawing), &bae_draw::scene::NoSources);
        match painter.art(&p(&c), within).as_slice() {
            [DrawItem::Layer(all)] => all.items.len(),
            other => panic!("{other:?}"),
        }
    };
    // (c is 20 × 60 about its middle: two pieces across and four down, of two objects each.)
    assert_eq!(pieces(&me), 16);
    // Its artwork is edited as any other; a larger piece.
    let inside = query::artwork(&me.stage, &p(&pattern));
    me.run("art.delete", json!({"objects": [inside[0]]}));
    assert_eq!(pieces(&me), 8);
    let more = json!({"within": pattern, "objects": [rectangle("d", [5.0, 5.0], [4.0, 4.0])]});
    me.run("art.create", more);
    assert_eq!(me.names(&p(&pattern)), "d b");
    me.run(
        "pattern.update",
        json!({"pattern": pattern, "name": "One", "size": [130.0, 60.0]}),
    );
    assert_eq!(pieces(&me), 4, "two across, two down");
    let none = json!({"drawing": drawing, "objects": []});
    assert!(me.tries("pattern.create", none).is_err());
}

/// What the blend draws, from the lowest up: where each of its steps is, and how red it is.
fn blend_steps(me: &Person, drawing: &Json, blend: &Json) -> Vec<([i64; 4], i64)> {
    use bae_vector::Brush;
    use bae_vector::scene::DrawItem;
    let path = p(blend);
    let within = place::in_drawing(&me.stage, &path.parent().unwrap());
    let painter =
        bae_draw::scene::Painter::new(&me.stage, &p(drawing), &bae_draw::scene::NoSources);
    let one = |item: &DrawItem| {
        let DrawItem::Fill(fill) = item else {
            panic!("{item:?}")
        };
        let Brush::Solid([red, ..]) = fill.brush else {
            panic!("{:?}", fill.brush)
        };
        let is = bae_draw::scene::bounds(std::slice::from_ref(item)).unwrap();
        let is = [is.x0, is.y0, is.x1, is.y1].map(|v| (v * 10.0).round() as i64);
        (is, (f64::from(red) * 100.0).round() as i64)
    };
    painter.art(&path, within).iter().map(one).collect()
}

/// Between two objects are steps; they follow what is done to these, lie on a path that is given
/// to them, and can become objects of their own.
#[test]
fn a_blend_goes_from_one_object_to_another() {
    let mut me = Person::new("me");
    let (drawing, layer, [a, b, c]) = abc(&mut me);
    let fill = |red: f64| json!({"fill:kind": kind("color"), "fill:color": color(red)});
    me.run("art.set_look", json!({"objects": [a], "set": fill(1.0)}));
    me.run("art.set_look", json!({"objects": [b], "set": fill(0.0)}));
    let made = me.run(
        "blend.make",
        json!({"objects": [a, b], "spacing": "steps", "steps": 3, "prim": "mix"}),
    );
    let blend = made["path"].clone();
    let [a, b] = [0, 1].map(|i| made["objects"][i].clone());
    assert_eq!(me.names(&p(&layer)), "?(a b) c");
    let steps = blend_steps(&me, &drawing, &blend);
    let across = [
        ([1800, 900, 2200, 1100], 0),
        ([1575, 900, 1925, 1100], 25),
        ([1350, 900, 1650, 1100], 50),
        ([1125, 900, 1375, 1100], 75),
        ([900, 900, 1100, 1100], 100),
    ];
    assert_eq!(steps, across);
    // What is done to one of them is done to the steps, as far as they are from it.
    me.run(
        "art.transform",
        json!({"objects": [b], "move": [0.0, 40.0]}),
    );
    assert_eq!(
        blend_steps(&me, &drawing, &blend)[2].0,
        [1350, 1100, 1650, 1300]
    );
    me.undo();
    // As far as they are from each other, or as many as there are colors.
    let count = |me: &Person| blend_steps(me, &drawing, &blend).len() - 2;
    me.run(
        "blend.set",
        json!({"objects": [blend], "spacing": "distance", "distance": 10}),
    );
    assert_eq!(count(&me), 9);
    me.run(
        "blend.set",
        json!({"objects": [blend], "spacing": "smooth"}),
    );
    assert_eq!(count(&me), 254);
    me.undo();
    me.undo();
    let wrong = json!({"objects": [blend], "steps": 1001});
    assert!(me.tries("blend.set", wrong).is_err());
    assert!(
        me.tries("blend.set", json!({"objects": [c], "steps": 2}))
            .is_err()
    );

    // The other way round on its line; the lowest on top.
    let run = |me: &mut Person, id: &str| me.run(id, json!({"objects": [blend]}));
    run(&mut me, "blend.reverse");
    let steps = blend_steps(&me, &drawing, &blend);
    assert_eq!((steps[0].0, steps[0].1), ([800, 900, 1200, 1100], 0));
    assert_eq!((steps[4].0, steps[4].1), ([1900, 900, 2100, 1100], 100));
    me.undo();
    me.run("blend.reverse", json!({"objects": [blend], "order": true}));
    let mut other: Vec<_> = blend_steps(&me, &drawing, &blend);
    other.reverse();
    assert_eq!(other, across);
    assert_eq!(me.names(&p(&blend)), "b a");
    me.undo();

    // On a path: the first where it begins, the last where it ends, turned with it.
    let line = open_path("line", &[&[0.0, 0.0], &[0.0, 300.0]]);
    let line = me.run("art.create", json!({"within": layer, "objects": [line]}));
    me.run(
        "blend.replace_spine",
        json!({"objects": [line["paths"][0], blend]}),
    );
    assert_eq!(me.names(&p(&layer)), "?(a b line) c");
    let steps = blend_steps(&me, &drawing, &blend);
    assert_eq!(steps[0].0, [-200, -100, 200, 100]);
    assert_eq!(steps[1].0, [-175, 650, 175, 850]);
    assert_eq!(steps[4].0, [-100, 2900, 100, 3100]);
    me.run(
        "blend.set",
        json!({"objects": [blend], "orientation": "path"}),
    );
    let turned = blend_steps(&me, &drawing, &blend);
    assert_eq!(turned[0].0, [-100, -200, 100, 200]);

    // Objects of their own look as the steps did.
    run(&mut me, "blend.expand");
    assert_eq!(me.names(&p(&layer)), "?(a ? ? ? b) c");
    assert_eq!(me.value(&blend, "live:kind"), None);
    assert_eq!(blend_steps(&me, &drawing, &blend), turned);
    me.undo();
    // And without the steps there is what it was made of, where it is.
    run(&mut me, "blend.release");
    assert_eq!(me.names(&p(&layer)), "a b line c");
    assert_eq!(me.seen(&drawing)["a"], [-1000, 29000, 1000, 31000]);
    assert!(me.tries("blend.make", json!({"objects": [a]})).is_err());
    assert!(me.tries("blend.release", json!({"objects": [b]})).is_err());
}

/// Artwork is seen around a point, side by side, in a mirror; it is there once, until it is
/// expanded.
#[test]
fn a_repeat_shows_its_artwork_over_and_over() {
    let mut me = Person::new("me");
    let (drawing, layer, [a, b, _]) = abc(&mut me);
    let set = json!({"fill:kind": kind("color"), "fill:color": color(1.0)});
    me.run("art.set_look", json!({"objects": [a, b], "set": set}));
    let made = me.run(
        "repeat.make",
        json!({"objects": [a], "kind": "radial", "instances": 4, "radius": 50, "prim": "around"}),
    );
    let art = made["path"].clone();
    let there = |me: &Person| -> Vec<[i64; 4]> {
        let steps = blend_steps(me, &drawing, &art).into_iter();
        steps.map(|(is, _)| is.map(|v| v / 10)).collect()
    };
    let around = [
        [90, 90, 110, 110],
        [140, 140, 160, 160],
        [90, 190, 110, 210],
        [40, 140, 60, 160],
    ];
    assert_eq!(there(&me), around);
    // (The first is on top.)
    me.run(
        "repeat.set",
        json!({"objects": [art], "reverse_overlap": true}),
    );
    assert_eq!(there(&me).last(), Some(&around[0]));
    me.undo();
    // What is done to all of it, and what to the artwork in it.
    me.run(
        "art.transform",
        json!({"objects": [art], "move": [100.0, 0.0]}),
    );
    assert_eq!(there(&me)[3], [140, 140, 160, 160]);
    me.undo();
    let inside = query::artwork(&me.stage, &p(&art));
    me.run(
        "art.transform",
        json!({"objects": [inside[0]], "move": [0.0, 10.0]}),
    );
    assert_eq!(there(&me)[2], [90, 180, 110, 200], "the point stays");
    me.undo();

    me.run("repeat.expand", json!({"objects": [art]}));
    assert_eq!(me.names(&p(&layer)), "?(a a a a) b c");
    assert_eq!(there(&me), around);
    me.undo();

    // It becomes a grid: as many as there is room for.
    let grid = json!({"objects": [art], "kind": "grid", "vertical": 5, "size": [50, 20]});
    me.run("repeat.set", grid);
    assert_eq!(there(&me), [[90, 90, 110, 110], [120, 90, 140, 110]]);
    me.run("repeat.set", json!({"objects": [art], "size": [40, 20]}));
    me.run("repeat.expand", json!({"objects": [art]}));
    assert_eq!(me.names(&p(&art)), "? a a", "cut where the grid ends");
    let clip = query::artwork(&me.stage, &p(&art))[0].clone();
    assert_eq!(me.value(&json!(clip), "clips"), Some(Value::Bool(true)));
    me.undo();

    me.run("repeat.set", json!({"objects": [art], "kind": "mirror"}));
    assert_eq!(there(&me), [[90, 90, 110, 110], [130, 90, 150, 110]]);
    me.run(
        "repeat.set",
        json!({"objects": [art], "axis": 0, "at": [0, 150]}),
    );
    assert_eq!(there(&me)[1], [90, 190, 110, 210]);
    me.run("repeat.release", json!({"objects": [art]}));
    assert_eq!(me.names(&p(&layer)), "a b c");
    assert!(
        me.tries("repeat.set", json!({"objects": [b], "axis": 0}))
            .is_err()
    );
    let wrong = json!({"objects": [b], "kind": "radial", "instances": 101});
    assert!(me.tries("repeat.make", wrong).is_err());
}

/// Artwork is bent by a warp or into another object, is still what it was, and can become outlines.
#[test]
fn an_envelope_bends_what_is_in_it() {
    let mut me = Person::new("me");
    let (drawing, layer, [a, b, c]) = abc(&mut me);
    let set = json!({"fill:kind": kind("color"), "fill:color": color(1.0)});
    me.run("art.set_look", json!({"objects": [a, b, c], "set": set}));
    let there = |me: &Person, art: &Json| -> Vec<[i64; 4]> {
        let steps = blend_steps(me, &drawing, art).into_iter();
        steps.map(|(is, _)| is).collect()
    };
    // As the effect of that name does it.
    let warp = json!({"objects": [b], "style": "rise", "bend": 100, "prim": "bent"});
    let made = me.run("envelope.make", warp);
    let art = made["path"].clone();
    let bent = there(&me, &art);
    assert_eq!(bent.len(), 1);
    assert_ne!(bent[0], [1800, 900, 2200, 1100]);
    // What there is around it is that of what is seen.
    let is = place::bounds(&me.stage, &p(&art), Affine::IDENTITY).unwrap();
    let is = [is.x0, is.y0, is.x1, is.y1].map(|v| (v * 10.0).round() as i64);
    assert_eq!(is, bent[0]);
    me.run("envelope.set", json!({"objects": [art], "bend": 0}));
    assert_eq!(there(&me, &art), [[1800, 900, 2200, 1100]]);
    me.undo();
    me.run("envelope.expand", json!({"objects": [art]}));
    assert_eq!(there(&me, &art), bent);
    assert_eq!(me.value(&art, "live:kind"), None);
    me.undo();
    me.run("envelope.release", json!({"objects": [art]}));
    assert_eq!(me.names(&p(&layer)), "a b c");
    let wrong = json!({"objects": [b], "bend": 101});
    assert!(me.tries("envelope.make", wrong).is_err());

    // Into the topmost: b is 40 × 20, a 20 × 20 about 100, 100.
    let made = me.run(
        "envelope.make",
        json!({"objects": [a, b, c], "top": true, "prim": "into"}),
    );
    let art = made["path"].clone();
    // (c, 20 × 60, is lower and to the right; all of it goes where a is.)
    let into = there(&me, &art);
    assert_eq!(into, [[1069, 900, 1100, 1100], [900, 967, 962, 1033]]);
    me.run("envelope.release", json!({"objects": [art]}));
    assert_eq!(me.names(&p(&layer)), "a b c");
    assert_eq!(me.seen(&drawing)["c"], [29000, 7000, 31000, 13000]);
    let alone = json!({"objects": [a], "top": true});
    assert!(me.tries("envelope.make", alone).is_err());
}

/// Live shapes become paths and are found again; what is turned gets an upright box; blends and
/// strokes become plain paths.
#[test]
fn objects_become_plain_ones_and_shapes_again() {
    let mut me = Person::new("me");
    let (drawing, _, [a, b, c]) = abc(&mut me);
    let before = me.seen(&drawing);
    let one = |me: &mut Person, id: &str, object: &Json| me.run(id, json!({"objects": [object]}));
    one(&mut me, "art.expand_shape", &b);
    assert_eq!(me.value(&b, "shape:kind"), Some(Value::Enum("none".into())));
    assert!(me.value(&b, "path").is_some());
    assert_eq!(me.seen(&drawing), before);
    assert!(
        me.tries("art.expand_shape", json!({"objects": [b]}))
            .is_err()
    );
    one(&mut me, "art.to_shape", &b);
    assert_eq!(me.value(&b, "shape:size"), Some(Value::Vec2([40.0, 20.0])));
    assert_eq!(me.seen(&drawing), before);

    // Turned by a quarter: the box is upright again, and it looks the same.
    me.run("art.transform", json!({"objects": [b], "rotate": 30.0}));
    let turned = me.seen(&drawing);
    one(&mut me, "art.reset_box", &b);
    assert_eq!(me.value(&b, "transform:rotation"), Some(Value::Float(0.0)));
    assert_eq!(me.seen(&drawing), turned);
    let group = me.run("art.group", json!({"objects": [a, c]}))["path"].clone();
    me.run("art.transform", json!({"objects": [group], "rotate": 90.0}));
    let turned = me.seen(&drawing);
    one(&mut me, "art.reset_box", &group);
    assert_eq!(
        me.value(&group, "transform:rotation"),
        Some(Value::Float(0.0))
    );
    assert_eq!(me.seen(&drawing), turned);
    let made = one(&mut me, "art.trim_marks", &b);
    let marks = query::artwork(&me.stage, &p(&made["paths"][0]));
    assert_eq!(marks.len(), 8);

    // All of it: a blend with strokes.
    let mut me = Person::new("me");
    let (_, _, [a, b, _]) = abc(&mut me);
    let set = json!({"fill:kind": kind("none"), "stroke:kind": kind("color"), "stroke:width": number(2.0)});
    me.run("art.set_look", json!({"objects": [a, b], "set": set}));
    let blend = json!({"objects": [a, b], "spacing": "steps", "steps": 2});
    let blend = me.run("blend.make", blend)["path"].clone();
    let only = json!({"objects": [blend], "stroke": false});
    me.run("art.expand", only);
    let inside = query::artwork(&me.stage, &p(&blend));
    assert_eq!(inside.len(), 4);
    let stroked = |me: &Person| {
        let all = query::artwork(&me.stage, &p(&blend)).into_iter();
        all.filter(|o| {
            let kind = me.value(&json!(o), "stroke:kind");
            kind == Some(Value::Enum("color".into()))
        })
        .count()
    };
    assert_eq!(stroked(&me), 4);
    one(&mut me, "art.expand", &blend);
    assert_eq!(stroked(&me), 0);
}

/// Outlines are pushed about by a brush; an area along a line goes into what has its color.
#[test]
fn paths_are_pushed_and_blobs_are_drawn() {
    let mut me = Person::new("me");
    let (drawing, layer, [a, b, _]) = abc(&mut me);
    let before = me.seen(&drawing);
    // (a is 20 × 20 about 100, 100.)
    let way = json!([[100, 100, 0.1], [103, 100, 0.1], [106, 100, 0.1]]);
    let brush = json!({"push": "warp", "width": 30, "height": 30});
    let done = me.run(
        "art.push",
        json!({"objects": [a, b], "brush": brush, "way": way}),
    );
    assert_eq!(done["paths"], json!([a]), "b is far away");
    let now = me.seen(&drawing);
    assert!(now["a"][2] > before["a"][2] + 100, "{:?}", now["a"]);
    assert_eq!(now["b"], before["b"]);
    assert_eq!(me.value(&a, "shape:kind"), Some(Value::Enum("none".into())));
    me.undo();

    let fill = json!({"fill:kind": kind("color"), "fill:color": color(1.0)});
    me.run("art.set_look", json!({"objects": [b], "set": fill}));
    let line = json!([[150, 100], [195, 100]]);
    let blob = json!({"within": layer, "points": line, "size": 10, "set": fill});
    me.run("art.blob", blob.clone());
    // (It is one with b, where that was; it has no name.)
    assert_eq!(me.names(&p(&layer)), "a ? c");
    me.undo();
    let mut alone = blob;
    alone["merge"] = json!([]);
    me.run("art.blob", alone);
    assert_eq!(me.names(&p(&layer)), "? a b c");
}

/// Each object gets a layer of its own, layers become one again, in the same order.
#[test]
fn objects_are_released_to_layers_and_these_merged() {
    let mut me = Person::new("me");
    let (drawing, layer, [a, b, c]) = abc(&mut me);
    let before = me.seen(&drawing);
    let release = json!({"within": layer, "named": "L{n}"});
    me.run("art.release_to_layers", release);
    assert_eq!(me.names(&p(&layer)), "L3(a) L2(b) L1(c)");
    assert_eq!(me.seen(&drawing), before);
    let all: Vec<PrimPath> = query::artwork(&me.stage, &p(&layer));
    me.run("art.merge_layers", json!({"layers": all, "into": all[1]}));
    assert_eq!(me.names(&p(&layer)), "L2(a b c)");
    me.undo();
    me.undo();
    // Built up: each has all that is below.
    me.run(
        "art.release_to_layers",
        json!({"within": layer, "build": true}),
    );
    assert_eq!(
        me.names(&p(&layer)),
        "Layer 3(a b c) Layer 2(b c) Layer 1(c)"
    );
    me.undo();

    // A blend is released step by step, where it was.
    let blend = json!({"objects": [a, b], "spacing": "steps", "steps": 1, "prim": "mix"});
    let made = me.run("blend.make", blend);
    let release = json!({"within": made["path"], "named": "S{n}"});
    me.run("art.release_to_layers", release);
    assert_eq!(me.names(&p(&layer)), "S3(a) S2(?) S1(b) c");
    me.undo();
    me.undo();

    // Two of them in a new layer; the other way round; and one that clips.
    me.run(
        "art.collect_in_layer",
        json!({"objects": [c, a], "named": "New"}),
    );
    assert_eq!(me.names(&p(&layer)), "New(a c) b");
    me.undo();
    me.run("art.reverse_order", json!({"objects": [a, c]}));
    assert_eq!(me.names(&p(&layer)), "c b a");
    me.run("art.clip_layer", json!({"within": layer, "clip": true}));
    assert_eq!(me.value(&c, "clips"), Some(Value::Bool(true)));
    me.run("art.clip_layer", json!({"within": layer, "clip": false}));
    assert_eq!(me.value(&c, "clips"), None);
    // Hidden with its layer, hidden without it.
    let two = me.run(
        "art.create_layer",
        json!({"within": drawing, "name": "Two"}),
    );
    let one = rectangle("d", [5.0, 5.0], [4.0, 4.0]);
    me.run(
        "art.create",
        json!({"within": two["path"], "objects": [one]}),
    );
    me.run(
        "art.update",
        json!({"objects": [two["path"]], "visible": false}),
    );
    me.run(
        "art.merge_layers",
        json!({"layers": [layer, two["path"]], "into": layer}),
    );
    assert_eq!(me.names(&p(&layer)), "d c b a");
    let d = query::artwork(&me.stage, &p(&layer))[0].clone();
    assert_eq!(me.value(&json!(d), "visible"), Some(Value::Bool(false)));
}

/// Four corners go anywhere, and what is between them along.
#[test]
fn what_is_in_a_box_goes_with_its_corners() {
    let mut me = Person::new("me");
    let (drawing, _, [a, b, _]) = abc(&mut me);
    // The box around both: 90 to 220, 90 to 110.
    let from = json!([[90, 90], [220, 90], [220, 110], [90, 110]]);
    let to = json!([[90, 90], [220, 70], [220, 130], [90, 110]]);
    let params = json!({"objects": [a, b], "from": from, "to": to});
    me.run("art.distort", params);
    let seen = me.seen(&drawing);
    assert_eq!(seen["b"], [18000, 7000, 22000, 13000]);
    let up: f64 = 9000.0 - 2000.0 * 20.0 / 130.0;
    assert_eq!(seen["a"][1], up.round() as i64);
    let flat = json!({"objects": [a], "from": [[0, 0], [1, 0], [2, 0], [3, 0]], "to": to});
    assert!(me.tries("art.distort", flat).is_err());
}

/// Bricks and hexagons: what is painted with them, and the same as a plain grid.
#[test]
fn a_pattern_of_bricks_is_also_a_plain_one() {
    let mut me = Person::new("me");
    let (drawing, layer, [a, _, c]) = abc(&mut me);
    let fill = json!({"fill:kind": kind("color"), "fill:color": color(1.0)});
    me.run("art.set_look", json!({"objects": [a], "set": fill}));
    let made = me.run(
        "pattern.create",
        json!({"drawing": drawing, "objects": [a]}),
    );
    let pattern = made["pattern"].clone();
    let with = json!({"type": "prim_ref", "value": pattern});
    let set = json!({"fill:kind": kind("pattern"), "fill:pattern": with});
    me.run("art.set_look", json!({"objects": [c], "set": set}));
    // Where the pieces are: each is a red square, 20 by 20.
    let pieces = |me: &Person| {
        use bae_vector::scene::DrawItem;
        fn go(items: &[DrawItem], out: &mut Vec<[i64; 2]>) {
            for item in items {
                match item {
                    DrawItem::Layer(l) => go(&l.items, out),
                    DrawItem::Fill(f) => {
                        use bae_vector::kurbo::Shape as _;
                        let is = (f.transform * f.path.clone()).bounding_box();
                        out.push([is.x0.round() as i64, is.y0.round() as i64]);
                    }
                    other => panic!("{other:?}"),
                }
            }
        }
        let within = place::in_drawing(&me.stage, &p(&layer));
        let painter =
            bae_draw::scene::Painter::new(&me.stage, &p(&drawing), &bae_draw::scene::NoSources);
        let mut out = Vec::new();
        go(&painter.art(&p(&c), within), &mut out);
        out.sort_unstable();
        out.dedup();
        out
    };
    let grid = pieces(&me);
    let bricks = json!({"pattern": pattern, "tile": "brick_row", "offset": 0.5});
    me.run("pattern.update", bricks);
    let is = pieces(&me);
    assert_ne!(is, grid);
    me.stage
        .transact(&me.author.clone(), "Plain", |tx| {
            bae_draw::commands::plain_pattern(tx, &p(&pattern))
        })
        .unwrap();
    let size = Some(Value::Vec2([20.0, 40.0]));
    assert_eq!(me.value(&pattern, "tile_size"), size);
    // (What only touches the outline can be there as well.)
    let now = pieces(&me);
    assert!(is.iter().all(|at| now.contains(at)), "{is:?} {now:?}");
    let wrong = json!({"pattern": pattern, "offset": 1.5});
    assert!(me.tries("pattern.update", wrong).is_err());
}
