//! Effects that draw something else instead of artwork: scribbles, a pathfinder over a group, a
//! shape around it, outlined strokes; and what Expand Appearance makes of these.

use std::sync::Arc;

use bae_draw::effects::Soft;
use bae_draw::scene::{Along, Painter, Sources};
use bae_draw::{effects, query};
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, TextDocument, Value};
use bae_vector::kurbo::{Affine, BezPath, Rect, Shape as _};
use bae_vector::scene::{DrawItem, FillDraw};
use bae_vector::{Brush, FillRule, Picture};
use serde_json::{Value as Json, json};

const RED: [f32; 3] = [1.0, 0.0, 0.0];
const BLUE: [f32; 3] = [0.0, 0.0, 1.0];

/// Every letter is a black box of 10 by 20 points on the line.
struct Letters;

impl Sources for Letters {
    fn text(&self, _: &PrimPath, text: &TextDocument, _: Option<&Along>) -> Option<Vec<DrawItem>> {
        let wide = text.text.chars().count() as f64 * 10.0;
        Some(vec![DrawItem::Fill(FillDraw {
            path: Rect::new(0.0, -20.0, wide, 0.0).to_path(0.1),
            transform: Affine::IDENTITY,
            rule: FillRule::NonZero,
            brush: Brush::Solid([0.0, 0.0, 0.0, 1.0]),
            opacity: 1.0,
        })])
    }

    fn picture(&self, _: &Stage, _: &PrimPath) -> Option<Arc<Picture>> {
        None
    }

    fn ink(&self, _: &PrimPath, _: [f64; 4]) -> Option<[f64; 3]> {
        None
    }

    fn soft(&self, _: &[DrawItem], _: &Soft, _: f64) -> Option<DrawItem> {
        None
    }
}

struct Me {
    stage: Stage,
    commands: CommandRegistry,
    drawing: PrimPath,
    layer: PrimPath,
}

/// Something drawn: its outline, its color, and how wide its stroke is.
#[derive(Debug)]
struct Drawn {
    path: BezPath,
    color: Option<[f32; 3]>,
    wide: Option<f64>,
}

fn p(path: &Json) -> PrimPath {
    PrimPath::new(path.as_str().unwrap()).unwrap()
}

impl Me {
    fn new() -> Self {
        let mut commands = CommandRegistry::with_builtins();
        bae_draw::register_commands(&mut commands).unwrap();
        let mut me = Me {
            stage: Stage::new(),
            commands,
            drawing: PrimPath::root(),
            layer: PrimPath::root(),
        };
        let made = me.run("drawing.create", json!({}));
        (me.drawing, me.layer) = (p(&made["path"]), p(&made["layer"]));
        me
    }

    fn run(&mut self, id: &str, params: Json) -> Json {
        let me = AuthorId::new("user:me").unwrap();
        let run = self.commands.execute(&mut self.stage, &me, id, params);
        run.unwrap_or_else(|e| panic!("{id}: {e}")).output
    }

    fn make(&mut self, object: Json) -> PrimPath {
        let params = json!({"within": self.layer, "objects": [object]});
        p(&self.run("art.create", params)["paths"][0])
    }

    fn add(&mut self, object: &PrimPath, effect: &str, params: Json) {
        let params = json!({"objects": [object], "effect": effect, "params": params});
        self.run("art.add_effect", params);
    }

    /// The lowest first.
    fn drawn(&self, art: &PrimPath) -> Vec<Drawn> {
        fn all(items: &[DrawItem], out: &mut Vec<Drawn>) {
            let flat = |brush: &Brush| match brush {
                Brush::Solid([r, g, b, _]) => Some([*r, *g, *b]),
                Brush::Gradient(_) => None,
            };
            for item in items {
                match item {
                    DrawItem::Fill(f) => out.push(Drawn {
                        path: f.transform * f.path.clone(),
                        color: flat(&f.brush),
                        wide: None,
                    }),
                    DrawItem::Stroke(s) => out.push(Drawn {
                        path: s.transform * s.path.clone(),
                        color: flat(&s.brush),
                        wide: Some(s.style.width),
                    }),
                    DrawItem::Layer(l) => all(&l.items, out),
                    DrawItem::Image(_) => {}
                }
            }
        }
        let painter = Painter::new(&self.stage, &self.drawing, &Letters);
        let mut out = Vec::new();
        all(&painter.art(art, Default::default()), &mut out);
        out
    }
}

fn paint(kind: &str, [r, g, b]: [f32; 3]) -> Json {
    json!({
        format!("{kind}:kind"): {"type": "enum", "value": "color"},
        format!("{kind}:color"): {"type": "color", "value": [r, g, b, 1.0]},
    })
}

fn square(x: f64, y: f64, side: f64, set: &Json) -> Json {
    let corners = [[x, y], [x + side, y], [x + side, y + side], [x, y + side]];
    let anchors = corners.map(|[x, y]| [x, y, 0.0, 0.0, 0.0, 0.0]);
    json!({"kind": "path", "outline": [{"closed": true, "anchors": anchors}], "set": set})
}

/// A red square of 100 points, and a blue one above it that covers a quarter of it.
fn two(me: &mut Me) -> PrimPath {
    let objects = json!([
        square(50.0, 50.0, 100.0, &paint("fill", BLUE)),
        square(0.0, 0.0, 100.0, &paint("fill", RED)),
    ]);
    me.make(json!({"kind": "group", "name": "both", "objects": objects}))
}

fn close(a: f64, b: f64, near: f64) -> bool {
    (a - b).abs() < near
}

#[test]
fn a_pathfinder_over_a_group_is_seen_and_changes_nothing() {
    let quarter = [0.5 * (1.0 + 0.0), 0.0, 0.5];
    // What it does; then the area of each piece and its color, the lowest first.
    type Pieces = &'static [(f64, [f32; 3])];
    let all: [(f64, Pieces); 9] = [
        (0.0, &[(17500.0, BLUE)]),
        (1.0, &[(2500.0, BLUE)]),
        (2.0, &[(15000.0, BLUE)]),
        (3.0, &[(7500.0, RED)]),
        (4.0, &[(7500.0, BLUE)]),
        (6.0, &[(7500.0, RED), (10000.0, BLUE)]),
        (7.0, &[(7500.0, RED), (10000.0, BLUE)]),
        (8.0, &[(2500.0, RED)]),
        (10.0, &[(7500.0, RED), (2500.0, [0.0; 3]), (7500.0, BLUE)]),
    ];
    for (command, wanted) in all {
        let mut me = Me::new();
        let group = two(&mut me);
        me.add(&group, effects::PATHFINDER, json!({"Command": command}));
        let now = me.drawn(&group);
        assert_eq!(now.len(), wanted.len(), "{command}: {now:?}");
        for (area, color) in wanted {
            let is = |d: &&Drawn| close(d.path.area().abs(), *area, 0.5) && d.color == Some(*color);
            assert!(now.iter().any(|d| is(&d)), "{command}: {area} {color:?}");
        }
        // (What it is of is as it was.)
        assert_eq!(query::artwork(&me.stage, &group).len(), 2);
    }
    // Divided there are three, and mixed softly the one in the middle is of both colors.
    let mut me = Me::new();
    let group = two(&mut me);
    me.add(&group, effects::PATHFINDER, json!({"Command": 5.0}));
    assert_eq!(me.drawn(&group).len(), 3);
    let effect = effects::of(&me.stage, &group)[0].clone();
    let soft = json!({"effects": [effect], "params": {"Command": 11.0, "Mix": 0.5}});
    me.run("art.set_effect", soft);
    let middle = me.drawn(&group);
    let middle = middle
        .iter()
        .find(|d| close(d.path.area().abs(), 2500.0, 0.5));
    let color = middle.unwrap().color.unwrap();
    assert!(
        (0..3).all(|i| (color[i] - quarter[i]).abs() < 1e-6),
        "{color:?}"
    );
    // Its edges alone: lines in the colors of what they are around.
    let lines = json!({"effects": [effect], "params": {"Command": 9.0}});
    me.run("art.set_effect", lines);
    let lines = me.drawn(&group);
    assert!(lines.len() == 3 && lines.iter().all(|d| d.wide.is_some()));
}

#[test]
fn a_scribble_stays_where_it_is_and_has_the_colors_of_what_it_is_in() {
    let mut me = Me::new();
    let mut set = paint("fill", RED);
    let line = paint("stroke", BLUE);
    set.as_object_mut()
        .unwrap()
        .extend(line.as_object().unwrap().clone());
    set["stroke:width"] = json!({"type": "float", "value": 10.0});
    let art = me.make(square(0.0, 0.0, 100.0, &set));
    let numbers = json!({"Angle": 30.0, "EdgeOverlap": -2.0, "EdgeOverlapVariation": 1.0,
        "StrokeWidth": 1.5, "Scribbliness": 0.0, "ScribbleVariation": 0.0,
        "Spacing": 4.0, "SpacingVariation": 0.0});
    me.add(&art, effects::SCRIBBLE, numbers);
    let now = me.drawn(&art);
    assert_eq!(now.len(), 2, "{now:?}");
    assert_eq!([now[0].color, now[1].color], [Some(RED), Some(BLUE)]);
    assert!(now.iter().all(|d| d.wide == Some(1.5)));
    // Short of the edge all along (but for its corners, where a line is shorter than that).
    let inner = Rect::new(-1.0, -1.0, 101.0, 101.0);
    let area = now[0].path.bounding_box();
    assert_eq!(area.union(inner), inner, "{area:?}");
    assert!(area.width() > 85.0 && area.height() > 85.0, "{area:?}");
    // About 137 points across the lines: a turn every four, each about as long as the square.
    let turns = now[0].path.segments().count();
    assert!((25..=45).contains(&turns), "{turns}");
    // The stroke is a ring: nothing of it is in the middle.
    let middle = Rect::new(10.0, 10.0, 90.0, 90.0);
    use bae_vector::kurbo::ParamCurve as _;
    let inside = now[1].path.segments().map(|s| s.eval(0.5));
    assert!(inside.clone().count() > 20);
    assert!(!inside.into_iter().any(|at| middle.contains(at)));
    // The same again, and gone with one step back.
    assert_eq!(me.drawn(&art)[0].path, now[0].path);
    me.stage.undo(&AuthorId::new("user:me").unwrap()).unwrap();
    assert_eq!(
        me.drawn(&art)[0].path.bounding_box(),
        Rect::new(0.0, 0.0, 100.0, 100.0)
    );
}

#[test]
fn a_shape_goes_around_all_of_a_group_and_corners_go_their_own_way() {
    let mut me = Me::new();
    let group = two(&mut me);
    me.add(
        &group,
        effects::SHAPE,
        json!({"Shape": 0.0, "RelWidth": 10.0, "RelHeight": 5.0}),
    );
    let now = me.drawn(&group);
    assert_eq!(now.len(), 2);
    let around = Rect::new(-10.0, -5.0, 160.0, 155.0);
    assert!(now.iter().all(|d| d.path.bounding_box() == around));
    // Of one path it is painted as that.
    let art = me.make(square(0.0, 0.0, 100.0, &paint("fill", RED)));
    let round = json!({"Shape": 2.0, "Absolute": 1.0, "AbsWidth": 60.0, "AbsHeight": 40.0});
    me.add(&art, effects::SHAPE, round);
    let now = me.drawn(&art);
    let area = now[0].path.bounding_box();
    assert!(
        close(area.width(), 60.0, 0.1) && close(area.height(), 40.0, 0.1),
        "{area:?}"
    );
    assert!(close(area.center().x, 50.0, 0.01) && close(area.center().y, 50.0, 0.01));

    // The box in the effect is another than the object's: only where its corners go counts.
    let art = me.make(square(0.0, 0.0, 100.0, &paint("fill", RED)));
    let corners = json!({
        "src0h": 10.0, "src0v": 30.0, "src1h": 30.0, "src1v": 30.0,
        "src2h": 10.0, "src2v": 10.0, "src3h": 30.0, "src3v": 10.0,
        "dst0h": 15.0, "dst0v": 30.0, "dst1h": 25.0, "dst1v": 30.0,
        "dst2h": 10.0, "dst2v": 10.0, "dst3h": 30.0, "dst3v": 10.0,
    });
    me.add(&art, effects::FREE_DISTORT, corners);
    let now = me.drawn(&art);
    let points: Vec<_> = (now[0].path.elements().iter())
        .filter_map(|el| el.end_point())
        .map(|p| [p.x, p.y])
        .collect();
    // Narrower at the top.
    for wanted in [[25.0, 0.0], [75.0, 0.0], [100.0, 100.0], [0.0, 100.0]] {
        let is = |p: &[f64; 2]| close(p[0], wanted[0], 1e-6) && close(p[1], wanted[1], 1e-6);
        assert!(points.iter().any(is), "{wanted:?}: {points:?}");
    }
}

#[test]
fn tweaked_anchors_go_as_far_as_it_says() {
    let mut me = Me::new();
    let art = me.make(square(0.0, 0.0, 200.0, &paint("fill", RED)));
    let numbers = json!({"horz": 5.0, "vert": 0.0, "in": 0.0, "out": 0.0});
    me.add(&art, effects::TWEAK, numbers);
    let set = &effects::sets(&me.stage, &art)[0];
    let points = set.params().find(|(key, _)| *key == "ahor");
    assert_eq!(points, Some(("ahor", 10.0)));
    let now = me.drawn(&art);
    let mut moved = 0.0_f64;
    for (el, was) in now[0].path.elements().iter().zip([0.0, 200.0, 200.0, 0.0]) {
        let at = el.end_point().unwrap();
        assert!((at.x - was).abs() <= 10.0, "{at:?}");
        assert!(close(at.y, 0.0, 1e-9) || close(at.y, 200.0, 1e-9), "{at:?}");
        moved = moved.max((at.x - was).abs());
    }
    assert!(moved > 0.5, "{moved}");
}

#[test]
fn what_they_draw_becomes_artwork() {
    let mut me = Me::new();
    let group = two(&mut me);
    me.add(&group, effects::PATHFINDER, json!({"Command": 5.0}));
    me.add(&group, effects::FEATHER, json!({"Radius": 3.0}));
    let was = me.drawn(&group);
    let out = me.run("art.expand_appearance", json!({"objects": [group]}));
    let new = p(&out["paths"][0]);
    let inside = query::artwork(&me.stage, &new);
    assert_eq!(inside.len(), 3);
    let view = me.stage.prim(&new).unwrap();
    assert_eq!(view.value("name").and_then(Value::as_str), Some("both"));
    // The feather is one still.
    let left = effects::sets(&me.stage, &new);
    assert_eq!(
        left.iter().map(|s| s.name).collect::<Vec<_>>(),
        [effects::FEATHER]
    );
    let now = me.drawn(&new);
    let all = |drawn: &[Drawn]| -> Vec<(i64, Option<[f32; 3]>)> {
        let of = |d: &Drawn| (d.path.area().abs().round() as i64, d.color);
        drawn.iter().map(of).collect()
    };
    assert_eq!(all(&now), all(&was));
    me.stage.undo(&AuthorId::new("user:me").unwrap()).unwrap();
    assert_eq!(query::artwork(&me.stage, &me.layer), [group]);

    // A stroke as an area, and a scribble in a fill: each with the paint it had.
    let mut set = paint("stroke", BLUE);
    set["stroke:width"] = json!({"type": "float", "value": 10.0});
    let line = me.make(square(0.0, 200.0, 100.0, &set));
    me.add(&line, effects::OUTLINE_STROKE, json!({}));
    let area = me.drawn(&line);
    assert!(area.len() == 1 && area[0].wide.is_none() && area[0].color == Some(BLUE));
    let hand = me.make(square(200.0, 200.0, 100.0, &paint("fill", RED)));
    me.add(&hand, effects::SCRIBBLE, json!({}));
    let out = me.run("art.expand_appearance", json!({"objects": [line, hand]}));
    let kinds = out["paths"].as_array().unwrap().iter().map(|path| {
        let inside = query::artwork(&me.stage, &p(path));
        let view = me.stage.prim(&inside[0]).unwrap();
        let kind = |of: &str| view.value(&format!("{of}:color")).cloned();
        [kind("fill"), kind("stroke")]
    });
    let [red, blue] =
        [RED, BLUE].map(|[r, g, b]| Some(Value::Color([r, g, b, 1.0].map(f64::from))));
    // (The topmost is the first.)
    assert_eq!(kinds.collect::<Vec<_>>(), [[None, red], [blue, None]]);
}

/// A rounded fill under a stroke that is as it was; copied, moved to the whole, gone with the fill.
#[test]
fn an_effect_of_one_fill_leaves_the_others_alone() {
    let mut me = Me::new();
    let mut set = paint("fill", RED);
    let line = paint("stroke", BLUE);
    set.as_object_mut()
        .unwrap()
        .extend(line.as_object().unwrap().clone());
    let art = me.make(square(0.0, 0.0, 100.0, &set));
    let add = json!({"objects": [art], "effect": effects::OFFSET_PATH, "on": "fill",
        "params": {"ofst": 10.0}});
    me.run("art.add_effect", add);
    let large = Rect::new(-10.0, -10.0, 110.0, 110.0);
    let own = Rect::new(0.0, 0.0, 100.0, 100.0);
    let areas = |me: &Me| -> Vec<Rect> {
        me.drawn(&art)
            .iter()
            .map(|d| d.path.bounding_box())
            .collect()
    };
    assert_eq!(areas(&me), [large, own]);
    // Half seen through, with a shadow of its own: one layer.
    let half = json!({"type": "float", "value": 50.0});
    me.run(
        "art.set_look",
        json!({"objects": [art], "set": {"fill:opacity": half}}),
    );
    assert_eq!(areas(&me), [large, own]);
    let effect = effects::of(&me.stage, &art)[0].clone();
    assert_eq!(effects::item(&me.stage, &effect).as_deref(), Some("fill"));
    assert!(effects::sets(&me.stage, &art).is_empty());
    // One more fill with it on top, as Duplicate Item makes one.
    let copy = json!({"item": "fill", "set": {}, "effects": [{"effect": effects::OFFSET_PATH,
        "params": {"ofst": -10.0}}]});
    let out = me.run("art.set_look", json!({"objects": [art], "add": [copy]}));
    let small = Rect::new(10.0, 10.0, 90.0, 90.0);
    assert_eq!(areas(&me), [large, own, small]);
    let name = out["added"][0].clone();
    me.run("art.set_look", json!({"objects": [art], "remove": [name]}));
    assert_eq!(effects::of(&me.stage, &art), [effect.clone()]);
    // To all of it.
    me.run("art.place_effects", json!({"effects": [effect]}));
    assert_eq!(areas(&me), [large, large]);
    me.stage.undo(&AuthorId::new("user:me").unwrap()).unwrap();
    assert_eq!(areas(&me), [large, own]);
    // Two paths of a group, the fill as large as it was seen.
    let was = me.drawn(&art);
    let out = me.run("art.expand_appearance", json!({"objects": [art]}));
    let group = p(&out["paths"][0]);
    assert_eq!(query::artwork(&me.stage, &group).len(), 2);
    let now = me.drawn(&group);
    let same = |(a, b): (&Drawn, &Drawn)| {
        a.path.bounding_box() == b.path.bounding_box() && a.color == b.color
    };
    assert!(
        was.len() == now.len() && was.iter().zip(&now).all(same),
        "{now:?}"
    );
    // Nothing that is not there can have one.
    let me_too = AuthorId::new("user:me").unwrap();
    let wrong = json!({"objects": [group], "effect": effects::TWIST, "on": "fill_9"});
    let done = me
        .commands
        .execute(&mut me.stage, &me_too, "art.add_effect", wrong);
    assert!(done.is_err());
}

/// The box behind a title: a fill of the text below its letters, made a rectangle around them.
#[test]
fn a_text_has_a_box_behind_it_that_goes_along() {
    let mut me = Me::new();
    let source = TextDocument::new("Title", "Any", 20.0);
    let text = me.make(json!({"kind": "text", "at": [100.0, 50.0], "source": source}));
    assert_eq!(me.drawn(&text).len(), 1);
    // (Something that was said of its first fill before is no fill of the text.)
    let red = json!({"type": "color", "value": [1.0, 0.0, 0.0, 1.0]});
    let kind = json!({"type": "enum", "value": "color"});
    let stray = json!({"fill:kind": kind, "fill:color": red});
    me.run("art.set_look", json!({"objects": [text], "set": stray}));
    assert_eq!(me.drawn(&text).len(), 1);
    let shape = json!({"effect": effects::SHAPE, "params": {"RelWidth": 4.0, "RelHeight": 2.0}});
    let add = json!([{"item": "fill", "set": {"color": red}, "effects": [shape]}]);
    let added = me.run("art.set_look", json!({"objects": [text], "add": add}))["added"][0].clone();
    let order = json!(["contents", added]);
    me.run("art.set_look", json!({"objects": [text], "order": order}));
    let area = |me: &Me| -> Vec<(Rect, Option<[f32; 3]>)> {
        let all = me.drawn(&text);
        all.iter()
            .map(|d| (d.path.bounding_box(), d.color))
            .collect()
    };
    let letters = Rect::new(100.0, 30.0, 150.0, 50.0);
    let black = Some([0.0; 3]);
    assert_eq!(
        area(&me),
        [(letters.inflate(4.0, 2.0), Some(RED)), (letters, black)]
    );
    let longer = TextDocument::new("A longer title", "Any", 20.0);
    me.run("art.set_text", json!({"art": text, "source": longer}));
    let letters = Rect::new(100.0, 30.0, 240.0, 50.0);
    assert_eq!(
        area(&me),
        [(letters.inflate(4.0, 2.0), Some(RED)), (letters, black)]
    );
    // A group's own fill is around the texts in it, too.
    let group = me.run("art.group", json!({"objects": [text]}));
    let group = p(&group["path"]);
    let look = json!([{"item": "fill", "set": {"color": red}, "effects": [shape]}]);
    me.run("art.set_look", json!({"objects": [group], "add": look}));
    let all = me.drawn(&group);
    let last = all.last().unwrap();
    assert_eq!(last.path.bounding_box(), letters.inflate(4.0, 2.0));
}
