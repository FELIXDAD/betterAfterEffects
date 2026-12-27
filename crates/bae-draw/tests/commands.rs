//! The commands of drawings, as scripts and tools call them.

use std::collections::BTreeMap;

use bae_draw::{place, query, shape};
use bae_model::outline::Outline;
use bae_model::{AuthorId, CommandRegistry, PrimPath, PrimType, Stage, SublayerId, Value};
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
