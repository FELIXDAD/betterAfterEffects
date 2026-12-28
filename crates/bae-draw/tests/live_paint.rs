//! Live paint groups: areas keep their fills while their lines are changed.

use bae_draw::{live_paint, query, shape};
use bae_model::{AuthorId, CommandRegistry, PrimPath, PrimType, Stage, Value};
use bae_vector::kurbo::Shape as _;
use serde_json::{Value as Json, json};

struct Me {
    stage: Stage,
    commands: CommandRegistry,
    layer: PrimPath,
}

fn p(path: &Json) -> PrimPath {
    PrimPath::new(path.as_str().unwrap()).unwrap()
}

fn color([r, g, b]: [f64; 3]) -> Json {
    json!({"fill:kind": {"type": "enum", "value": "color"},
        "fill:color": {"type": "color", "value": [r, g, b, 1.0]}})
}

const RED: [f64; 3] = [1.0, 0.0, 0.0];
const GREEN: [f64; 3] = [0.0, 1.0, 0.0];
const BLUE: [f64; 3] = [0.0, 0.0, 1.0];

impl Me {
    fn new() -> Self {
        let mut commands = CommandRegistry::with_builtins();
        bae_draw::register_commands(&mut commands).unwrap();
        let mut me = Me {
            stage: Stage::new(),
            commands,
            layer: PrimPath::root(),
        };
        me.layer = p(&me.run("drawing.create", json!({}))["layer"]);
        me
    }

    fn run(&mut self, id: &str, params: Json) -> Json {
        let me = AuthorId::new("user:me").unwrap();
        let run = self.commands.execute(&mut self.stage, &me, id, params);
        run.unwrap_or_else(|e| panic!("{id}: {e}")).output
    }

    fn undo(&mut self) {
        self.stage.undo(&AuthorId::new("user:me").unwrap()).unwrap();
    }

    fn make(&mut self, objects: Json) -> Vec<PrimPath> {
        let params = json!({"within": self.layer, "objects": objects});
        let made = self.run("art.create", params);
        made["paths"].as_array().unwrap().iter().map(p).collect()
    }

    /// Of each painted area how large it is, and its color.
    fn areas(&self, group: &PrimPath) -> Vec<(i64, [f64; 3])> {
        let all = live_paint::painted(&self.stage, group).into_iter();
        let one = |(face, paint): (bae_vector::kurbo::BezPath, PrimPath)| {
            let view = self.stage.prim(&paint).unwrap();
            let Some(Value::Color([r, g, b, _])) = view.value("fill:color") else {
                panic!("{paint}")
            };
            (face.area().abs().round() as i64, [*r, *g, *b])
        };
        let mut all: Vec<_> = all.map(one).collect();
        all.sort_by(|a, b| a.0.cmp(&b.0).then(a.1[0].total_cmp(&b.1[0])));
        all
    }
}

fn square(x: f64, y: f64, side: f64, set: Json) -> Json {
    let corners = [[x, y], [x + side, y], [x + side, y + side], [x, y + side]];
    json!({"kind": "path", "outline": [{"closed": true, "anchors": corners}], "set": set})
}

#[test]
fn areas_have_the_fills_of_the_topmost_and_keep_them() {
    let mut me = Me::new();
    let two = me.make(json!([
        square(50.0, 50.0, 100.0, color(BLUE)),
        square(0.0, 0.0, 100.0, color(RED)),
    ]));
    let made = me.run("live_paint.make", json!({"objects": two}));
    let group = p(&made["path"]);
    assert_eq!(me.areas(&group), [(2500, BLUE), (7500, BLUE), (7500, RED)]);
    // The paths have none themselves.
    let inside = query::artwork(&me.stage, &group);
    assert_eq!(inside.len(), 2);
    for path in &inside {
        let view = me.stage.prim(path).unwrap();
        assert_eq!(
            view.value("fill:kind").and_then(Value::as_str),
            Some("none")
        );
    }
    let middle = json!({"group": group, "points": [[75.0, 75.0]], "set": color(GREEN)});
    me.run("live_paint.paint", middle);
    assert_eq!(me.areas(&group), [(2500, GREEN), (7500, BLUE), (7500, RED)]);
    // One of the squares goes a little: the areas are others and have the same fills.
    let by = json!({"objects": [inside[0]], "by": [-10.0, -10.0]});
    me.run("art.transform", by);
    assert_eq!(me.areas(&group), [(3600, GREEN), (6400, BLUE), (6400, RED)]);
    // Not painted any more; and back.
    let none = json!({"fill:kind": {"type": "enum", "value": "none"}});
    let params = json!({"group": group, "points": [[70.0, 70.0]], "set": none});
    me.run("live_paint.paint", params);
    assert_eq!(me.areas(&group), [(6400, BLUE), (6400, RED)]);
    me.undo();
    assert_eq!(me.areas(&group).len(), 3);
}

#[test]
fn a_line_goes_into_it_and_paths_come_out_of_it() {
    let mut me = Me::new();
    let one = me.make(json!([square(0.0, 0.0, 100.0, color(RED))]));
    let made = me.run("live_paint.make", json!({"objects": one}));
    let group = p(&made["path"]);
    let line = json!({"kind": "path", "outline": [{"anchors": [[30.0, -10.0], [30.0, 96.0]]}],
        "set": {"stroke:kind": {"type": "enum", "value": "color"}}});
    let line = me.make(json!([line]));
    me.run("live_paint.merge", json!({"group": group, "objects": line}));
    // It ends four points short of the edge.
    assert_eq!(me.areas(&group), [(10_000, RED)]);
    me.run("live_paint.gaps", json!({"objects": [group], "gap": 6.0}));
    assert_eq!(live_paint::faces(&me.stage, &group).len(), 2);
    let left = json!({"group": group, "points": [[10.0, 50.0]], "set": color(GREEN)});
    me.run("live_paint.paint", left);
    assert_eq!(me.areas(&group)[0], (3000, GREEN));

    let out = me.run("live_paint.expand", json!({"objects": [group]}));
    assert_eq!(p(&out["paths"][0]), group);
    let view = me.stage.prim(&group).unwrap();
    assert!(view.value("live:kind").is_none() && live_paint::painted(&me.stage, &group).is_empty());
    // The line, and below it the areas. (The square itself was not painted.)
    let inside = query::artwork(&me.stage, &group);
    assert_eq!(inside.len(), 2);
    let faces = query::artwork(&me.stage, &inside[1]);
    let areas = faces.iter().map(|face| {
        let view = me.stage.prim(face).unwrap();
        assert!(view.is_a(&PrimType::ART_PATH));
        let outline = shape::outline(&view).unwrap();
        bae_draw::place::bez_path(&outline).area().abs().round() as i64
    });
    let mut areas: Vec<i64> = areas.collect();
    areas.sort_unstable();
    assert!(areas.contains(&3000), "{areas:?}");
    me.undo();
    let out = me.run("live_paint.release", json!({"objects": [group]}));
    assert_eq!(out["paths"].as_array().unwrap().len(), 1);
    let strokes = query::artwork(&me.stage, &group)
        .into_iter()
        .filter(|path| {
            let view = me.stage.prim(path).unwrap();
            view.value("stroke:kind").and_then(Value::as_str) == Some("color")
        });
    assert_eq!(strokes.count(), 2);
}
