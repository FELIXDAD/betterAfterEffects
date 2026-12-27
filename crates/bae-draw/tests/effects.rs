//! Outlines after an effect, against what Illustrator made of the same (`data/effects.txt`).

use std::collections::BTreeMap;

use bae_draw::scene::{NoSources, Painter};
use bae_draw::{effects, query};
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Value};
use bae_vector::kurbo::{BezPath, ParamCurveNearest as _, PathEl, Point};
use bae_vector::scene::DrawItem;
use serde_json::{Value as Json, json};

const MEASURED: &str = include_str!("data/effects.txt");

/// An anchor with the points of its handles.
type Anchor = [Point; 3];

fn point(text: &str) -> Point {
    let (x, y) = text.split_once(',').unwrap();
    Point::new(x.parse().unwrap(), y.parse().unwrap())
}

fn contour(line: &str) -> (bool, Vec<Anchor>) {
    let (kind, anchors) = line.split_once(' ').unwrap();
    let one = |text: &str| match text.split_once('<') {
        None => [point(text); 3],
        Some((at, handles)) => {
            let (into, out) = handles.split_once('>').unwrap();
            [point(at), point(into), point(out)]
        }
    };
    (kind == "closed", anchors.split(' ').map(one).collect())
}

/// The anchors of `path`, the same way.
fn anchors(path: &BezPath) -> Vec<Vec<Anchor>> {
    let mut all: Vec<Vec<Anchor>> = Vec::new();
    for el in path.elements() {
        let last = all.last_mut().and_then(|c| c.last_mut());
        match *el {
            PathEl::MoveTo(p) => all.push(vec![[p; 3]]),
            PathEl::LineTo(p) => all.last_mut().unwrap().push([p; 3]),
            PathEl::QuadTo(..) => unreachable!("only cubics"),
            PathEl::CurveTo(a, b, p) => {
                last.unwrap()[2] = a;
                all.last_mut().unwrap().push([p, b, p]);
            }
            PathEl::ClosePath => {
                let contour = all.last_mut().unwrap();
                let (first, last) = (contour[0], *contour.last().unwrap());
                if contour.len() > 1 && first[0].distance(last[0]) < 1e-6 {
                    contour[0][1] = last[1];
                    contour.pop();
                }
            }
        }
    }
    all
}

struct Me {
    stage: Stage,
    commands: CommandRegistry,
}

impl Me {
    fn run(&mut self, id: &str, params: Json) -> Json {
        let me = AuthorId::new("user:me").unwrap();
        let run = self.commands.execute(&mut self.stage, &me, id, params);
        run.unwrap_or_else(|e| panic!("{id}: {e}")).output
    }

    fn undo(&mut self) {
        self.stage.undo(&AuthorId::new("user:me").unwrap()).unwrap();
    }

    fn drawn(&self, drawing: &PrimPath, art: &PrimPath) -> Vec<BezPath> {
        fn paths(items: &[DrawItem], out: &mut Vec<BezPath>) {
            for item in items {
                match item {
                    DrawItem::Fill(f) => out.push(f.transform * f.path.clone()),
                    DrawItem::Stroke(s) => out.push(s.transform * s.path.clone()),
                    DrawItem::Layer(l) => paths(&l.items, out),
                    DrawItem::Image(_) => {}
                }
            }
        }
        let painter = Painter::new(&self.stage, drawing, &NoSources);
        let mut out = Vec::new();
        paths(&painter.art(art, Default::default()), &mut out);
        out
    }
}

fn me() -> (Me, PrimPath, PrimPath) {
    let mut commands = CommandRegistry::with_builtins();
    bae_draw::register_commands(&mut commands).unwrap();
    let mut me = Me {
        stage: Stage::new(),
        commands,
    };
    let made = me.run("drawing.create", json!({}));
    let p = |path: &Json| PrimPath::new(path.as_str().unwrap()).unwrap();
    let (drawing, layer) = (p(&made["path"]), p(&made["layer"]));
    (me, drawing, layer)
}

/// `x, y` of the anchor, then of its handles from there.
fn outline(closed: bool, anchors: &[Anchor]) -> Json {
    let one = |[at, into, out]: &Anchor| {
        let (a, b) = (*into - *at, *out - *at);
        json!([at.x, at.y, a.x, a.y, b.x, b.y])
    };
    json!([{"closed": closed, "anchors": anchors.iter().map(one).collect::<Vec<_>>()}])
}

fn shape(name: &str) -> (bool, Vec<Anchor>) {
    contour(match name {
        "square" => "closed 0,100 0,0 100,0 100,100",
        "wide" => "closed 0,50 0,0 200,0 200,50",
        "line" => "open 0,0 100,0 100,60",
        "triangle" => "closed 50,0 100,100 0,100",
        "circle" => {
            "closed 0,50<0,77.614>0,22.386 50,0<22.386,0>77.614,0 \
             100,50<100,22.386>100,77.614 50,100<77.614,100>22.386,100"
        }
        "wave" => "open 0,0<0,0>30,-40 100,0<70,40>100,0",
        other => panic!("{other}"),
    })
}

#[test]
fn outlines_are_as_in_illustrator() {
    let mut count = 0;
    for block in MEASURED.split("\n== ").skip(1) {
        let mut lines = block.lines();
        let head = lines.next().unwrap();
        let [name, params, of] = head.split(" | ").collect::<Vec<_>>()[..] else {
            panic!("{head}")
        };
        let mut numbers: BTreeMap<&str, f64> = params
            .split(' ')
            .map(|p| p.split_once('=').unwrap())
            .map(|(key, value)| (key, value.parse().unwrap()))
            .collect();
        // (What is said twice in the file, and what only says so.)
        for key in [
            "scaleH_Factor",
            "scaleV_Factor",
            "rotate_Radians",
            "randomize",
        ] {
            numbers.remove(key);
        }
        let size = numbers.get("amount").copied().unwrap_or_default();
        let wanted: Vec<_> = lines.filter(|l| !l.is_empty()).map(contour).collect();
        let (mut me, drawing, layer) = me();
        let fill = json!({"fill:kind": {"type": "enum", "value": "color"}});
        // (From the corner Illustrator begins with.)
        let square = |x: f64, y: f64, side: f64| {
            let corners = [[x, y + side], [x, y], [x + side, y], [x + side, y + side]];
            let corners = corners.map(|[x, y]| [Point::new(x, y); 3]);
            json!({"kind": "path", "outline": outline(true, &corners), "set": fill})
        };
        let path = match of {
            "group" => json!({"kind": "group",
                "objects": [square(150.0, 50.0, 50.0), square(0.0, 0.0, 100.0)]}),
            of => {
                let (closed, points) = shape(of);
                json!({"kind": "path", "outline": outline(closed, &points), "set": fill})
            }
        };
        let made = me.run("art.create", json!({"within": layer, "objects": [path]}));
        let art = PrimPath::new(made["paths"][0].as_str().unwrap()).unwrap();
        let effect = json!({"objects": [art], "effect": name, "params": numbers});
        me.run("art.add_effect", effect);
        let drawn = me.drawn(&drawing, &art);
        let now: Vec<Vec<Anchor>> = drawn.iter().flat_map(anchors).collect();
        // (There the topmost is the first.)
        let now: Vec<_> = now.into_iter().rev().collect();
        assert_eq!(now.len(), wanted.len(), "{head}");
        for ((_, wanted), now) in wanted.iter().zip(&now) {
            if name == "Adobe Twirl" {
                // It puts its anchors elsewhere, on whole numbers: they are on the curve.
                let path = drawn.iter().flat_map(|p| p.segments()).collect::<Vec<_>>();
                for [at, ..] in wanted {
                    let far = path.iter().map(|s| s.nearest(*at, 1e-3).distance_sq);
                    let far = far.fold(f64::INFINITY, f64::min).sqrt();
                    // (What is larger is coarser.)
                    let most = if of == "group" { 2.6 } else { 1.6 };
                    assert!(far < most, "{head}: {at:?} is {far} away");
                }
                continue;
            }
            let last = (name == "Adobe Zigzag").then_some(size * 0.3);
            same(head, wanted, now, last);
        }
        count += 1;
    }
    assert!(count > 35, "{count}");
}

/// The same anchors in the same order, wherever they begin. `last`: how far the last one may be off,
/// that of a closed Zig Zag is in Illustrator.
fn same(head: &str, wanted: &[Anchor], now: &[Anchor], last: Option<f64>) {
    // (Handles along a straight line make no difference: there may be some or none.)
    let [wanted, now] = [wanted, now].map(|all| {
        let mut out = all.to_vec();
        for i in 0..all.len() {
            let k = (i + 1) % all.len();
            let ([a, _, from], [b, to, _]) = (all[i], all[k]);
            let along = (b - a).normalize();
            if [from, to]
                .iter()
                .all(|p| (*p - a).cross(along).abs() < 0.01)
            {
                (out[i][2], out[k][1]) = (a, b);
            }
        }
        out
    });
    assert_eq!(now.len(), wanted.len(), "{head}\n{now:?}");
    let n = now.len();
    let far = |from: usize, back: bool| {
        let each = (0..n).map(|i| {
            let k = if back {
                (from + n - i) % n
            } else {
                (from + i) % n
            };
            let [at, a, b] = now[k];
            let (into, out) = if back { (b, a) } else { (a, b) };
            let w = wanted[i];
            if let Some(off) = last.filter(|_| i + 1 == n) {
                return (w[0].distance(at) - off).max(0.0);
            }
            let all = [w[0].distance(at), w[1].distance(into), w[2].distance(out)];
            all.into_iter().fold(0.0, f64::max)
        });
        each.fold(0.0, f64::max)
    };
    let all = (0..n).flat_map(|from| [far(from, false), far(from, true)]);
    let least = all.fold(f64::INFINITY, f64::min);
    assert!(least < 0.06, "{head}: {least} away\n{now:?}\n{wanted:?}");
}

/// One step each; off is as without it; a group's effect goes by all that is in it.
#[test]
fn effects_are_added_changed_and_taken_off() {
    let (mut me, drawing, layer) = me();
    let fill = json!({"fill:kind": {"type": "enum", "value": "color"}});
    let square = |x: f64| {
        json!({"kind": "shape", "shape": "rectangle", "at": [x, 50.0], "size": [100.0, 100.0],
            "set": fill})
    };
    let group = json!({"kind": "group", "objects": [square(50.0), square(150.0)]});
    let made = me.run("art.create", json!({"within": layer, "objects": [group]}));
    let group = PrimPath::new(made["paths"][0].as_str().unwrap()).unwrap();
    let area = |me: &Me| {
        let all = me.drawn(&drawing, &group);
        use bae_vector::kurbo::Shape as _;
        let all = all.iter().map(|p| p.bounding_box());
        let r = all.reduce(|a, b| a.union(b)).unwrap();
        [r.x0, r.y0, r.x1, r.y1].map(|v| (v * 1e3).round() / 1e3)
    };
    let before = area(&me);
    assert_eq!(before, [0.0, 0.0, 200.0, 100.0]);
    let pucker = json!({"objects": [group], "effect": effects::PUCKER_BLOAT,
        "params": {"d_factor": -10.0}});
    let effect = me.run("art.add_effect", pucker)["paths"][0].clone();
    // Each about its own middle.
    assert_eq!(area(&me), [-5.0, -5.0, 205.0, 105.0]);
    let set = json!({"effects": [effect], "params": {"d_factor": -20.0}});
    me.run("art.set_effect", set);
    assert_eq!(area(&me), [-10.0, -10.0, 210.0, 110.0]);
    me.run(
        "art.set_effect",
        json!({"effects": [effect], "enabled": false}),
    );
    assert_eq!(area(&me), before);
    me.undo();
    me.run("art.remove_effects", json!({"effects": [effect]}));
    assert_eq!(area(&me), before);
    assert!(effects::of(&me.stage, &group).is_empty());
    me.undo();
    assert_eq!(effects::of(&me.stage, &group).len(), 1);
    // The objects are what they were, and an effect is none of them.
    assert_eq!(query::artwork(&me.stage, &group).len(), 2);
    let view = me.stage.prim(&effects::of(&me.stage, &group)[0]).unwrap();
    assert_eq!(view.value("param:0001"), Some(&Value::Float(-20.0)));
    // Of a size in percent the points are added, and the other way round.
    for (effect, said, other, wanted) in [
        (effects::ZIG_ZAG, "relAmount", "amount", 10.0),
        (effects::ZIG_ZAG, "amount", "relAmount", 2.5),
        (effects::ROUGHEN, "asiz", "size", 2.5),
        (effects::ROUGHEN, "size", "asiz", 10.0),
    ] {
        let one = json!({"objects": [group], "effect": effect, "params": {said: 5.0}});
        let made = me.run("art.add_effect", one)["paths"][0].clone();
        let made = PrimPath::new(made.as_str().unwrap()).unwrap();
        let set = effects::Set::read(&me.stage, &made).unwrap();
        let is = set.params().find(|(key, _)| *key == other).unwrap().1;
        assert_eq!(is, wanted, "{effect} {said}");
        me.undo();
    }
}

/// A text goes by the outlines of its letters, each an object of its own: against what Illustrator
/// made of the letters I and L.
#[test]
fn letters_are_objects() {
    let measured = include_str!("data/effects_text.txt");
    let (letters, blocks) = measured.split_once("\n\n").unwrap();
    let letters: Vec<_> = letters.lines().skip(1).map(contour).collect();
    let fill = json!({"fill:kind": {"type": "enum", "value": "color"}});
    let mut count = 0;
    for block in blocks.split("== ").skip(1) {
        let mut lines = block.lines();
        let head = lines.next().unwrap();
        let mut parts = head.split(" | ");
        let (name, params) = (parts.next().unwrap(), parts.next().unwrap());
        let params: BTreeMap<&str, f64> = params
            .split(' ')
            .map(|p| p.split_once('=').unwrap())
            .map(|(key, value)| (key, value.parse().unwrap()))
            .collect();
        let (mut me, drawing, layer) = me();
        let path = |(closed, anchors): &(bool, Vec<Anchor>)| json!({"kind": "path", "outline": outline(*closed, anchors), "set": fill});
        let objects: Vec<Json> = letters.iter().map(path).collect();
        let group = json!({"kind": "group", "objects": objects});
        let made = me.run("art.create", json!({"within": layer, "objects": [group]}));
        let art = PrimPath::new(made["paths"][0].as_str().unwrap()).unwrap();
        let effect = json!({"objects": [art], "effect": name, "params": params});
        me.run("art.add_effect", effect);
        let drawn = me.drawn(&drawing, &art);
        let all: Vec<_> = drawn.iter().flat_map(|p| p.segments()).collect();
        let mut far: f64 = 0.0;
        for (_, wanted) in lines.filter(|l| !l.is_empty()).map(contour) {
            for [at, ..] in wanted {
                let near = all.iter().map(|s| s.nearest(at, 1e-3).distance_sq);
                far = far.max(near.fold(f64::INFINITY, f64::min).sqrt());
            }
        }
        // (Twist has whole numbers there, and the last one of a Zig Zag is off.)
        let most = match name {
            "Adobe Zigzag" => 3.0,
            "Adobe Twirl" => 2.0,
            _ => 0.1,
        };
        assert!(far < most, "{head}: {far} away");
        count += 1;
    }
    assert_eq!(count, 5);
}

/// As measured in Illustrator 30.4 what is there afterwards; and it looks as before.
#[test]
fn an_appearance_becomes_paths() {
    let (mut me, drawing, layer) = me();
    let kind = json!({"type": "enum", "value": "color"});
    let red = json!({"type": "color", "value": [1.0, 0.0, 0.0, 1.0]});
    let fill = json!({"fill:kind": kind, "fill:color": red});
    let mut both = fill.clone();
    both["stroke:kind"] = kind.clone();
    both["stroke:width"] = json!({"type": "float", "value": 4.0});
    both["transform:opacity"] = json!({"type": "float", "value": 50.0});
    let square = |name: &str, x: f64, set: &Json| {
        json!({"kind": "shape", "shape": "rectangle", "at": [x, 50.0], "size": [100.0, 60.0],
            "name": name, "set": set})
    };
    let objects = json!([
        square("fill", 100.0, &fill),
        square("both", 300.0, &both),
        {"kind": "group", "name": "group",
            "objects": [square("h", 500.0, &both), square("i", 700.0, &fill)]},
        square("plain", 900.0, &both),
        square("shadow", 1100.0, &fill),
        square("copies", 1300.0, &fill),
    ]);
    let made = me.run("art.create", json!({"within": layer, "objects": objects}));
    let all: Vec<PrimPath> = (0..6)
        .map(|i| PrimPath::new(made["paths"][i].as_str().unwrap()).unwrap())
        .collect();
    let mut add = |of: &[usize], effect: &str, params: Json| {
        let objects: Vec<&PrimPath> = of.iter().map(|i| &all[*i]).collect();
        let params = json!({"objects": objects, "effect": effect, "params": params});
        me.run("art.add_effect", params);
    };
    add(
        &[0, 1, 2, 4],
        effects::ROUND_CORNERS,
        json!({"radius": 10.0}),
    );
    add(&[4], effects::SHADOW, json!({}));
    let turn = json!({"moveH_Pts": 0.0, "moveV_Pts": -80.0, "numCopies": 2.0});
    add(&[5], effects::TRANSFORM, turn);
    let look = |me: &Me, art: &PrimPath| -> String {
        let view = me.stage.prim(art).unwrap();
        let name = view.value("name").and_then(Value::as_str).unwrap_or("");
        let inside = query::artwork(&me.stage, art);
        let inside: Vec<String> = inside
            .iter()
            .map(|path| {
                let view = me.stage.prim(path).unwrap();
                let has = |kind: &str| view.value(&format!("{kind}:kind")).is_some();
                let has = ["stroke", "fill"].into_iter().filter(|k| has(k));
                let name = view.value("name").and_then(Value::as_str).unwrap_or("");
                format!("{name}{}", has.collect::<Vec<_>>().join("+"))
            })
            .collect();
        let opacity = view.value("transform:opacity").and_then(Value::as_f64);
        let effects = effects::of(&me.stage, art).len();
        let opacity = opacity.map_or(String::new(), |v| format!(" {v}%"));
        format!("{name}[{}]{opacity} {effects}", inside.join(" "))
    };
    let seen = |me: &Me, art: &PrimPath| -> Vec<Vec<[i64; 2]>> {
        let near = |p: Point| [p.x, p.y].map(|v| (v * 100.0).round() as i64);
        let all = me.drawn(&drawing, art);
        let ends = |path: &BezPath| {
            let points = path.elements().iter().filter_map(|el| el.end_point());
            let mut points: Vec<[i64; 2]> = points.map(near).collect();
            // (Where a closed one begins can be said twice.)
            while points.len() > 1 && points.first() == points.last() {
                points.pop();
            }
            points
        };
        all.iter().map(ends).collect()
    };
    let before: Vec<_> = all.iter().map(|art| seen(&me, art)).collect();
    let out = me.run("art.expand_appearance", json!({"objects": all}));
    let now: Vec<PrimPath> = query::artwork(&me.stage, &layer);
    let looks: Vec<String> = now.iter().map(|art| look(&me, art)).collect();
    assert_eq!(
        looks,
        [
            "fill[] 0",
            "both[stroke fill] 50% 0",
            "group[hstroke+fill ifill] 0",
            "plain[] 50% 0",
            "shadow[] 1",
            "copies[fill fill fill] 0",
        ]
    );
    // (The plain one is as it was.)
    assert_eq!(out["paths"].as_array().unwrap().len(), 5);
    for i in [0, 1, 2, 3, 5] {
        assert_eq!(seen(&me, &now[i]), before[i], "{}", looks[i]);
    }
    me.undo();
    assert_eq!(query::artwork(&me.stage, &layer), all);
    let again: Vec<_> = all.iter().map(|art| seen(&me, art)).collect();
    assert_eq!(again, before);
}
