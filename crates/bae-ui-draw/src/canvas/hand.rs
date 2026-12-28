//! The tools as a hand uses them: the pointer goes over a canvas where a point of the screen is
//! one of the drawing, without a graphics card. The drawing, the places and what comes of it are
//! those measured in Illustrator (docs/reference/ai/interaction: selection.md,
//! direct-selection.md, group-selection.md); smart guides were on there.

use bae_draw::units::{Part, Units};
use bae_draw::{NewArt, NewKind, place, query, shape};
use bae_model::{PrimPath, Value};
use bae_ui_panels::view::Screen;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Sense, pos2};
use serde_json::json;

use super::{Canvas, Rect};
use crate::testing::{Desk, rectangle};
use crate::tools::Tool;

const NONE: Modifiers = Modifiers::NONE;
const SHIFT: Modifiers = Modifiers::SHIFT;
const ALT: Modifiers = Modifiers::ALT;

struct Hand {
    desk: Desk,
    /// (Fonts are looked for only where there is a text.)
    sources: super::sources::CanvasSources,
    canvas: Canvas,
    ctx: egui::Context,
    time: f64,
    keys: Modifiers,
    /// Those egui last heard of.
    told: Modifiers,
    at: [f64; 2],
}

/// The drawing of the measurements: A, B, C, D, then E and F in Inner, that with G in Outer, the
/// locked L and the hidden H.
fn hand(tool: Tool) -> Hand {
    let color = |c: [f64; 3]| {
        [
            ("fill:kind", Value::Enum("color".into())),
            ("fill:color", Value::Color([c[0], c[1], c[2], 1.0])),
        ]
    };
    let (red, blue) = (color([1.0, 0.0, 0.0]), color([0.0, 0.0, 1.0]));
    let named = |name: &str, art: NewArt| NewArt {
        name: Some(name.to_owned()),
        ..art
    };
    let one = |name: &str, at: [f64; 4], set: &[(&str, Value)]| named(name, rectangle(at, set));
    let group = |name: &str, objects: Vec<NewArt>| NewArt {
        kind: NewKind::Group { objects },
        name: Some(name.to_owned()),
        set: [].into(),
        mask: None,
        effects: Vec::new(),
    };
    let and = |set: &[(&'static str, Value)], attr, value| {
        let more = [(attr, Value::Bool(value))];
        set.iter().cloned().chain(more).collect::<Vec<_>>()
    };
    let line = [
        ("fill:kind", Value::Enum("none".into())),
        ("stroke:kind", Value::Enum("color".into())),
        ("stroke:width", Value::Float(2.0)),
    ];
    let inner = vec![
        one("F", [600.0, 390.0, 90.0, 100.0], &blue),
        one("E", [480.0, 390.0, 90.0, 100.0], &red),
    ];
    let outer = vec![
        one("G", [720.0, 390.0, 90.0, 100.0], &blue),
        group("Inner", inner),
    ];
    let hidden = and(&red, "visible", false);
    let locked = and(&red, "locked", true);
    let desk = Desk::new(vec![
        one("H", [940.0, 390.0, 80.0, 100.0], &hidden),
        one("L", [940.0, 140.0, 80.0, 100.0], &locked),
        group("Outer", outer),
        one("D", [180.0, 390.0, 160.0, 100.0], &line),
        one("C", [710.0, 140.0, 160.0, 100.0], &red),
        one("B", [480.0, 140.0, 100.0, 140.0], &blue),
        one("A", [180.0, 140.0, 160.0, 100.0], &red),
    ]);
    on(desk, tool)
}

fn on(desk: Desk, tool: Tool) -> Hand {
    desk.state.lock().tool = tool;
    let mut canvas = Canvas::with(desk.state.clone());
    canvas.area = Rect::from_min_size(Pos2::ZERO, egui::vec2(1200.0, 720.0));
    let mut hand = Hand {
        desk,
        sources: super::sources::CanvasSources::default(),
        canvas,
        ctx: bae_ui::testing::ctx_with_fonts(),
        time: 0.0,
        keys: NONE,
        told: NONE,
        at: [0.0; 2],
    };
    // (egui knows after a frame what is where.)
    hand.frame(Vec::new());
    hand
}

impl Hand {
    fn frame(&mut self, mut events: Vec<Event>) {
        self.time += 0.02;
        if self.keys != self.told {
            self.told = self.keys;
            events.insert(0, Event::ModifiersChanged(self.keys));
        }
        let raw = egui::RawInput {
            screen_rect: Some(self.canvas.area),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        // (As the canvas has it while something is worked on alone.)
        let alone = self.desk.state.lock().isolated(&self.desk.stage);
        let from = alone.as_ref().map_or([0.0; 2], |i| i.at);
        let mut units = Units::default();
        units.show(alone.map_or(Part::All, |i| Part::Only(i.path)));
        units.follow(&self.desk.stage, &self.desk.drawing, &self.sources, None);
        let screen = Screen::new(place_of(from), 1.0);
        let (ctx, canvas) = (&self.ctx, &mut self.canvas);
        self.desk.go(|cx| {
            let mut out = ctx.run_ui(raw, |ui| {
                let id = ui.id().with("canvas");
                let response = ui.interact(canvas.area, id, Sense::click_and_drag());
                canvas.work(ui, cx, &response, screen, &units, true);
            });
            out.textures_delta.clear();
            assert_eq!(bae_ui::testing::clashes(&out), Vec::<String>::new());
        });
    }

    fn to(&mut self, at: [f64; 2]) {
        self.at = at;
        self.frame(vec![Event::PointerMoved(place_of(at))]);
    }

    fn button(&mut self, pressed: bool) {
        let event = Event::PointerButton {
            pos: place_of(self.at),
            button: PointerButton::Primary,
            pressed,
            modifiers: self.keys,
        };
        self.frame(vec![event]);
    }

    /// Down there with `keys`, on the way to `to`, and still down.
    fn pull(&mut self, from: [f64; 2], to: [f64; 2], keys: Modifiers) {
        // (Not a double click with the one before.)
        self.time += 1.0;
        self.keys = keys;
        self.to(from);
        self.button(true);
        for part in [0.3, 0.6, 1.0] {
            self.to([0, 1].map(|k| from[k] + (to[k] - from[k]) * part));
        }
    }

    fn drag(&mut self, from: [f64; 2], to: [f64; 2], keys: Modifiers) {
        self.pull(from, to, keys);
        self.button(false);
        self.keys = NONE;
        self.frame(Vec::new());
    }

    fn click(&mut self, at: [f64; 2], keys: Modifiers) {
        self.time += 1.0;
        self.keys = keys;
        self.to(at);
        self.button(true);
        self.button(false);
        self.keys = NONE;
        self.frame(Vec::new());
    }

    fn twice(&mut self, at: [f64; 2]) {
        self.time += 1.0;
        self.to(at);
        for pressed in [true, false, true, false] {
            self.button(pressed);
        }
        self.frame(Vec::new());
    }

    fn key(&mut self, key: Key, keys: Modifiers) {
        self.keys = keys;
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: keys,
            }]);
        }
        self.keys = NONE;
        self.frame(Vec::new());
    }

    /// The names of what is selected, by the alphabet.
    fn selected(&self) -> String {
        let stage = &self.desk.stage;
        let all = self.desk.state.lock().selection(stage);
        let mut names: Vec<String> = all
            .iter()
            .map(|p| stage.prim(p).unwrap().display_name())
            .collect();
        names.sort();
        names.join(" ")
    }

    fn named(&self, name: &str) -> PrimPath {
        let stage = &self.desk.stage;
        let mut open = query::layers(stage, &self.desk.drawing);
        while let Some(path) = open.pop() {
            if stage.prim(&path).unwrap().display_name() == name {
                return path;
            }
            open.extend(query::artwork(stage, &path));
        }
        panic!("no {name}")
    }

    /// The anchors of a path in the drawing, from the left and the top.
    fn anchors(&self, path: &PrimPath) -> Vec<[f64; 2]> {
        let stage = &self.desk.stage;
        let outline = shape::outline(&stage.prim(path).unwrap()).unwrap();
        let to = place::in_drawing(stage, path);
        let at =
            |a: &bae_model::outline::Anchor| to * bae_vector::kurbo::Point::new(a.at[0], a.at[1]);
        let round = |v: f64| (v * 1000.0).round() / 1000.0;
        let all = outline.anchors().map(at);
        let mut all: Vec<_> = all.map(|p| [round(p.x), round(p.y)]).collect();
        all.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
        all
    }

    fn of(&self, name: &str) -> Vec<[f64; 2]> {
        self.anchors(&self.named(name))
    }

    /// The left top corner.
    fn corner(&self, name: &str) -> [f64; 2] {
        self.of(name)[0]
    }

    /// All paths that are seen in the drawing, how many.
    fn count(&self) -> usize {
        let stage = &self.desk.stage;
        let mut open = query::layers(stage, &self.desk.drawing);
        let mut count = 0;
        while let Some(path) = open.pop() {
            let view = stage.prim(&path).unwrap();
            count += usize::from(view.is_a(&bae_model::PrimType::ART_PATH));
            open.extend(query::artwork(stage, &path));
        }
        count
    }

    /// The anchors that are selected with the direct selection tool, and how many pieces.
    fn picked(&self) -> (Vec<[f64; 2]>, usize) {
        self.canvas.direct.all(&self.desk.stage)
    }
}

fn place_of(at: [f64; 2]) -> Pos2 {
    pos2(at[0] as f32, at[1] as f32)
}

fn box_of([x, y, w, h]: [f64; 4]) -> Vec<[f64; 2]> {
    vec![[x, y], [x, y + h], [x + w, y], [x + w, y + h]]
}

#[test]
fn clicks_and_frames_select() {
    let mut hand = hand(Tool::Selection);
    let mut click = |at, keys, then: &str| {
        hand.click(at, keys);
        assert_eq!(hand.selected(), then, "{at:?}");
    };
    // AI-SELECT-001 to 009.
    click([260.0, 190.0], NONE, "A");
    click([530.0, 210.0], SHIFT, "A B");
    click([250.0, 190.0], SHIFT, "B");
    click([98.0, 109.0], NONE, "");
    click([980.0, 200.0], NONE, "");
    click([970.0, 422.0], NONE, "");
    click([241.0, 434.0], NONE, "");
    click([180.0, 444.0], NONE, "D");
    click([530.0, 430.0], NONE, "Outer");
    // 017, 018: as near as this is on it.
    click([70.0, 110.0], NONE, "");
    click([177.4, 432.0], NONE, "D");
    click([176.6, 432.0], NONE, "");
    // 019: with Ctrl only E.
    click([522.0, 425.0], Modifiers::COMMAND, "E");
    let mut frame = |from, to, keys, then: &str| {
        hand.drag(from, to, keys);
        assert_eq!(hand.selected(), then, "{from:?}");
    };
    // 010 to 013, 020.
    frame([130.0, 90.0], [200.0, 161.0], NONE, "A");
    frame([420.0, 100.0], [500.0, 280.0], SHIFT, "A B");
    frame([920.0, 285.0], [698.0, 120.0], SHIFT, "A B C");
    frame([130.0, 320.0], [1050.0, 550.0], NONE, "D Outer");
    frame([421.0, 116.0], [593.0, 302.0], NONE, "B");
    frame([130.0, 90.0], [200.0, 161.0], SHIFT, "A B");
    frame([421.0, 116.0], [593.0, 302.0], SHIFT, "A");
}

#[test]
fn what_is_dragged_goes_with_the_pointer() {
    let from = [250.0, 190.0];
    let by = |x: f64, y: f64| [from[0] + x, from[1] + y];
    // AI-SELECT-034 to 040, 046.
    let mut hand = hand(Tool::Selection);
    hand.drag(from, by(92.0, 38.0), NONE);
    // (Its lower edge is held by that of B.)
    assert_eq!(hand.of("A"), box_of([272.0, 180.0, 160.0, 100.0]));
    hand.desk.undo();
    assert_eq!(hand.corner("A"), [180.0, 140.0]);
    hand.click([98.0, 109.0], NONE);
    hand.drag(from, by(108.0, 23.0), SHIFT);
    assert_eq!(hand.corner("A"), [288.0, 140.0]);
    hand.desk.undo();
    hand.drag(from, by(107.0, 28.0), SHIFT);
    assert_eq!(
        (hand.corner("A"), hand.selected()),
        ([180.0, 140.0], "".into())
    );
    // 038: straight down, held by the lower edge of C.
    hand.drag(from, by(22.0, 103.0), SHIFT);
    assert_eq!(hand.corner("A"), [180.0, 240.0]);
    hand.desk.undo();
    hand.click([98.0, 109.0], NONE);
    hand.drag(from, by(90.0, 71.0), SHIFT);
    assert_eq!(hand.corner("A"), [260.5, 220.5]);
    hand.desk.undo();
    hand.pull(from, by(119.0, 56.0), NONE);
    assert_eq!(hand.corner("A"), [299.0, 196.0]);
    // (Escape does not give it up.)
    hand.key(Key::Escape, NONE);
    hand.button(false);
    assert_eq!(
        (hand.corner("A"), hand.selected()),
        ([299.0, 196.0], "A".into())
    );
    hand.desk.undo();
    assert_eq!(hand.corner("A"), [180.0, 140.0]);
    // 041, 043: a copy if Alt is down in the end.
    hand.drag(from, by(100.0, 57.0), ALT);
    assert_eq!(hand.count(), 10);
    let copy = hand.desk.state.lock().selection(&hand.desk.stage);
    assert_eq!(copy.len(), 1);
    assert_eq!(hand.anchors(&copy[0])[0], [280.0, 197.0]);
    hand.desk.undo();
    assert_eq!((hand.count(), hand.corner("A")), (9, [180.0, 140.0]));
    hand.click(from, NONE);
    hand.pull(from, by(80.0, 40.0), ALT);
    hand.keys = NONE;
    hand.to(by(111.0, 63.0));
    hand.button(false);
    assert_eq!((hand.count(), hand.corner("A")), (9, [291.0, 203.0]));
    hand.desk.undo();
    // 048: three steps.
    for (key, keys) in [
        (Key::ArrowDown, NONE),
        (Key::ArrowLeft, NONE),
        (Key::ArrowUp, SHIFT),
    ] {
        hand.key(key, keys);
    }
    assert_eq!(hand.corner("A"), [179.0, 131.0]);
    hand.desk.undo();
    assert_eq!(hand.corner("A"), [179.0, 141.0]);
}

#[test]
fn the_box_scales_and_turns() {
    let mut hand = hand(Tool::Selection);
    hand.click([250.0, 190.0], NONE);
    // The corner on the right below.
    hand.drag([340.0, 240.0], [420.0, 290.0], NONE);
    assert_eq!(hand.of("A"), box_of([180.0, 140.0, 240.0, 150.0]));
    hand.desk.undo();
    // The right side about the middle.
    hand.drag([340.0, 190.0], [380.0, 210.0], ALT);
    assert_eq!(hand.of("A"), box_of([140.0, 140.0, 240.0, 100.0]));
    hand.desk.undo();
    // Outside of a corner: a quarter.
    hand.drag([350.0, 250.0], [205.0, 280.0], SHIFT);
    assert_eq!(hand.of("A"), box_of([210.0, 110.0, 100.0, 160.0]));
    hand.desk.undo();
    assert_eq!(hand.of("A"), box_of([180.0, 140.0, 160.0, 100.0]));
}

#[test]
fn the_group_selection_goes_outwards() {
    let mut hand = hand(Tool::GroupSelection);
    let e = [526.0, 430.0];
    // AI-GROUP-001 to 014.
    for then in ["E", "Inner", "Outer", "Outer"] {
        hand.click(e, NONE);
        assert_eq!(hand.selected(), then);
    }
    for (at, keys, then) in [
        ([90.0, 90.0], NONE, ""),
        ([516.0, 433.0], NONE, "E"),
        ([643.0, 462.0], NONE, "F"),
        ([746.0, 435.0], NONE, "G"),
        ([980.0, 178.0], NONE, ""),
        ([952.0, 412.0], NONE, ""),
        ([245.0, 431.0], NONE, ""),
        ([180.0, 433.0], NONE, "D"),
        ([181.0, 141.0], NONE, "A"),
        ([522.0, 442.0], SHIFT, "A E"),
        // 017: with Ctrl all of it.
        ([753.0, 441.0], Modifiers::COMMAND, "Outer"),
    ] {
        hand.click(at, keys);
        assert_eq!(hand.selected(), then, "{at:?}");
    }
    // 018, 019, 021 to 025.
    hand.drag([102.0, 99.0], [203.0, 167.0], NONE);
    assert_eq!(hand.selected(), "A");
    hand.drag([434.0, 314.0], [630.0, 528.0], NONE);
    assert_eq!(hand.selected(), "E F");
    hand.click([90.0, 90.0], NONE);
    hand.drag(e, [574.0, 461.0], NONE);
    assert_eq!(
        (hand.selected(), hand.corner("E")),
        ("E".into(), [530.0, 421.0])
    );
    assert_eq!(hand.corner("F"), [600.0, 390.0]);
    hand.desk.undo();
    // (Held by the middle of B. 023: a copy by what it is of; 024: with Ctrl by nothing.)
    hand.pull(e, [574.0, 461.0], NONE);
    hand.keys = Modifiers::COMMAND;
    hand.to([574.0, 461.0]);
    hand.button(false);
    hand.keys = NONE;
    assert_eq!(hand.corner("E"), [528.0, 421.0]);
    hand.desk.undo();
    hand.drag(e, [574.0, 461.0], SHIFT);
    // (E was selected: Shift takes it out, as with the selection tool.)
    assert_eq!(
        (hand.selected(), hand.corner("E")),
        ("".into(), [480.0, 390.0])
    );
    hand.drag(e, [574.0, 461.0], SHIFT);
    assert_eq!(hand.corner("E"), [519.5, 429.5]);
    hand.desk.undo();
    hand.drag(e, [571.0, 461.0], ALT);
    assert_eq!((hand.count(), hand.corner("E")), (10, [480.0, 390.0]));
}

#[test]
fn single_anchors_are_selected_and_go() {
    let mut hand = hand(Tool::DirectSelection);
    let is = |hand: &Hand, anchors: &[[f64; 2]], pieces: usize| {
        assert_eq!(hand.picked(), (anchors.to_vec(), pieces));
    };
    let (first, last) = ([180.0, 140.0], [340.0, 240.0]);
    let a = box_of([180.0, 140.0, 160.0, 100.0]);
    // AI-DIRECT-001 to 008.
    hand.click(first, NONE);
    is(&hand, &[first], 0);
    hand.click(last, SHIFT);
    is(&hand, &[first, last], 0);
    hand.click(first, SHIFT);
    is(&hand, &[last], 0);
    hand.click([112.0, 100.0], NONE);
    is(&hand, &[], 0);
    hand.click([235.0, 140.0], NONE);
    is(&hand, &[], 1);
    hand.click([223.0, 203.0], NONE);
    is(&hand, &a, 0);
    hand.click([550.0, 438.0], NONE);
    assert_eq!(hand.selected(), "E");
    hand.click([622.0, 432.0], SHIFT);
    assert_eq!((hand.selected(), hand.picked().0.len()), ("E F".into(), 8));
    // 009 to 012.
    hand.drag([150.0, 109.0], [206.0, 169.0], NONE);
    is(&hand, &[first], 0);
    hand.drag([424.0, 115.0], [513.0, 186.0], SHIFT);
    is(&hand, &[first, [480.0, 140.0]], 0);
    hand.drag([151.0, 111.0], [214.0, 164.0], SHIFT);
    is(&hand, &[[480.0, 140.0]], 0);
    hand.drag([395.0, 322.0], [627.0, 519.0], NONE);
    assert_eq!((hand.selected(), hand.picked().0.len()), ("E F".into(), 6));
    // 013 to 017.
    for (at, pieces) in [
        ([980.0, 217.0], 0),
        ([977.0, 468.0], 0),
        ([256.0, 444.0], 0),
        ([180.0, 421.0], 1),
    ] {
        hand.click(at, NONE);
        is(&hand, &[], pieces);
    }
    hand.click([177.4, 140.0], NONE);
    is(&hand, &[first], 0);
    hand.click([176.6, 140.0], NONE);
    is(&hand, &[], 0);
    // 019, 020: only that anchor goes, and undo brings it back.
    let rest = &a[1..];
    let with = |new: [f64; 2]| [&[new][..], rest].concat();
    hand.drag(first, [213.0, 156.0], NONE);
    let mut now = with([213.0, 156.0]);
    now.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    assert_eq!(hand.of("A"), now);
    hand.desk.undo();
    assert_eq!(hand.of("A"), a);
    hand.click([112.0, 100.0], NONE);
    hand.drag(first, [226.0, 161.0], SHIFT);
    assert!(hand.of("A").contains(&[213.5, 173.5]), "{:?}", hand.of("A"));
    hand.desk.undo();
    // 025: a side takes both of its ends along; 026, 029: all of it.
    hand.click([112.0, 100.0], NONE);
    hand.drag([254.0, 140.0], [293.0, 179.0], NONE);
    let side = [
        [180.0, 240.0],
        [219.0, 179.0],
        [340.0, 240.0],
        [379.0, 179.0],
    ];
    assert_eq!(hand.of("A"), side);
    hand.desk.undo();
    // (Held by D's upper edge.)
    hand.drag([214.0, 169.0], [252.0, 223.0], NONE);
    assert_eq!(hand.of("A"), box_of([218.0, 190.0, 160.0, 100.0]));
    hand.desk.undo();
    hand.click([240.0, 199.0], NONE);
    hand.drag(first, [233.0, 179.0], NONE);
    assert_eq!(hand.of("A"), box_of([233.0, 180.0, 160.0, 100.0]));
    hand.desk.undo();
    // 030, 031.
    hand.click(first, NONE);
    hand.key(Key::ArrowRight, NONE);
    assert_eq!(hand.of("A"), {
        let mut now = with([181.0, 140.0]);
        now.swap(0, 1);
        now
    });
    hand.key(Key::ArrowDown, SHIFT);
    assert!(hand.of("A").contains(&[181.0, 150.0]));
    hand.desk.undo();
    hand.desk.undo();
    assert_eq!(hand.of("A"), a);
    // 032 to 034: Alt is the group selection.
    hand.click([112.0, 100.0], NONE);
    for (then, anchors) in [("E", 4), ("Inner", 8), ("Outer", 12)] {
        hand.click([530.0, 432.0], ALT);
        assert_eq!(
            (hand.selected(), hand.picked().0.len()),
            (then.into(), anchors)
        );
    }
}

/// The Delete key, as the shell hears it.
fn clear(hand: &mut Hand) {
    let state = hand.desk.state.clone();
    let partly = state.lock().partly;
    match partly {
        true => state.lock().ask(super::ids::CLEAR),
        false => _ = hand.desk.go(|cx| crate::objects::act("draw.clear", cx)),
    }
    let asked = state.lock().asked();
    for asked in asked {
        assert_eq!(asked, super::ids::CLEAR);
        let direct = &mut hand.canvas.direct;
        hand.desk.go(|cx| direct.delete(cx, &mut state.lock()));
    }
    hand.frame(Vec::new());
    hand.frame(Vec::new());
}

#[test]
fn delete_is_about_what_is_selected_of_each() {
    let mut hand = hand(Tool::DirectSelection);
    let count = hand.count();
    // The upper side of A alone: it is open there, and all of it is selected.
    hand.click([260.0, 140.0], NONE);
    assert_eq!(hand.picked().1, 1);
    clear(&mut hand);
    assert_eq!((hand.count(), hand.of("A").len()), (count, 4));
    assert_eq!(hand.picked(), (box_of([180.0, 140.0, 160.0, 100.0]), 0));
    let open = |hand: &Hand| {
        let view = hand.desk.stage.prim(&hand.named("A")).unwrap();
        !shape::outline(&view).unwrap().contours[0].closed
    };
    assert!(open(&hand));
    // Once more, and it is gone.
    clear(&mut hand);
    assert_eq!(hand.count(), count - 1);
    hand.desk.undo();
    hand.desk.undo();
    assert!(!open(&hand));
    // An anchor of A, and all of C: A loses that corner, C is gone; one step.
    hand.click([600.0, 40.0], NONE);
    hand.click([180.0, 140.0], NONE);
    hand.click([790.0, 190.0], SHIFT);
    assert_eq!(hand.picked().0.len(), 5);
    clear(&mut hand);
    assert_eq!((hand.count(), hand.of("A").len()), (count - 1, 3));
    assert_eq!(hand.selected(), "A");
    hand.desk.undo();
    assert_eq!((hand.count(), hand.of("A").len()), (count, 4));
    // Two corners that are not beside each other: two paths are left.
    hand.click([600.0, 40.0], NONE);
    hand.click([180.0, 140.0], NONE);
    hand.click([340.0, 240.0], SHIFT);
    clear(&mut hand);
    assert_eq!(hand.count(), count + 1);
    assert_eq!(hand.picked().0, [[180.0, 240.0], [340.0, 140.0]]);
}

/// Another tool while something is dragged, or Escape: it is as it was, and the pointer is free.
/// What is moved is not given up with Escape, as in Illustrator.
#[test]
fn what_is_dragged_goes_back_when_it_is_given_up() {
    for (tool, from, escapes) in [
        (Tool::Selection, [260.0, 190.0], false),
        (Tool::DirectSelection, [180.0, 140.0], false),
        (Tool::Rotate, [300.0, 190.0], true),
        (Tool::Artboard, [700.0, 600.0], true),
    ] {
        for another in [true, false] {
            let mut hand = hand(tool);
            let path = hand.named("A");
            hand.desk.state.lock().select(vec![path]);
            let before = hand.of("A");
            hand.pull(from, [from[0] + 60.0, from[1] + 30.0], NONE);
            let there = hand.of("A");
            assert_ne!(there, before, "{tool:?}");
            match another {
                true => {
                    hand.desk.state.lock().tool = Tool::Zoom;
                    hand.frame(Vec::new());
                }
                false => hand.key(Key::Escape, NONE),
            }
            let goes_back = another || escapes;
            let now = if goes_back { &before } else { &there };
            assert_eq!(hand.of("A"), *now, "{tool:?} {another}");
            hand.button(false);
            hand.frame(Vec::new());
            assert_eq!(hand.of("A"), *now, "{tool:?} {another}");
            if !goes_back {
                hand.desk.undo();
                assert_eq!(hand.of("A"), before, "{tool:?}: one step");
            }
            // The next drag is another one.
            hand.desk.state.lock().tool = Tool::Selection;
            hand.drag([260.0, 190.0], [270.0, 190.0], NONE);
            assert_eq!(hand.corner("A"), [190.0, 140.0], "{tool:?} {another}");
        }
    }
}

#[test]
fn the_pen_draws_and_closes() {
    let mut hand = hand(Tool::Pen);
    let count = hand.count();
    let path = |hand: &Hand| {
        let all = hand.desk.state.lock().selection(&hand.desk.stage);
        assert_eq!(all.len(), 1);
        let view = hand.desk.stage.prim(&all[0]).unwrap();
        (all[0].clone(), shape::outline(&view).unwrap())
    };
    let clicks = [[100.0, 560.0], [160.0, 560.0], [160.0, 620.0]];
    for at in clicks {
        hand.click(at, NONE);
    }
    let (triangle, outline) = path(&hand);
    assert_eq!(hand.count(), count + 1);
    assert!(!outline.contours[0].closed);
    assert_eq!(hand.anchors(&triangle).len(), 3);
    // Each is a step, and what is undone goes on from there.
    hand.desk.undo();
    assert_eq!(hand.anchors(&triangle).len(), 2);
    hand.click(clicks[2], NONE);
    hand.click(clicks[0], NONE);
    let (_, outline) = path(&hand);
    assert!(outline.contours[0].closed);
    assert_eq!(outline.contours[0].anchors.len(), 3);
    // The next one is another path: pulled, its handles are as long on both sides.
    hand.drag([300.0, 600.0], [330.0, 600.0], NONE);
    hand.drag([400.0, 600.0], [400.0, 630.0], NONE);
    let (curve, outline) = path(&hand);
    assert_ne!(curve, triangle);
    assert_eq!(hand.count(), count + 2);
    let ends = &outline.contours[0].anchors;
    assert_eq!([ends[0].into, ends[0].out], [[-30.0, 0.0], [30.0, 0.0]]);
    assert_eq!([ends[1].into, ends[1].out], [[0.0, -30.0], [0.0, 30.0]]);
    assert!(ends[1].smooth);
    // Done with it; then it goes on from its beginning.
    hand.key(Key::Escape, NONE);
    hand.click([300.0, 600.0], NONE);
    hand.click([300.0, 660.0], SHIFT);
    let (same, outline) = path(&hand);
    assert_eq!((same, outline.contours[0].anchors.len()), (curve, 3));
    assert_eq!(hand.count(), count + 2);
}

#[test]
fn it_turns_and_scales_about_a_point() {
    let mut hand = hand(Tool::Rotate);
    let a = box_of([180.0, 140.0, 160.0, 100.0]);
    // Without anything selected a click selects; then it is the middle, or where one clicks.
    hand.click([250.0, 190.0], NONE);
    assert_eq!(hand.selected(), "A");
    hand.drag([400.0, 190.0], [262.0, 300.0], SHIFT);
    assert_eq!(hand.of("A"), box_of([210.0, 110.0, 100.0, 160.0]));
    hand.desk.undo();
    hand.click([180.0, 240.0], NONE);
    hand.drag([400.0, 240.0], [180.0, 460.0], NONE);
    assert_eq!(hand.of("A"), box_of([180.0, 240.0, 100.0, 160.0]));
    hand.desk.undo();
    // Not with Escape, and with Alt a copy.
    hand.pull([400.0, 240.0], [180.0, 460.0], NONE);
    hand.key(Key::Escape, NONE);
    hand.button(false);
    assert_eq!(hand.of("A"), a);
    hand.drag([400.0, 240.0], [180.0, 460.0], ALT);
    assert_eq!((hand.count(), hand.of("A")), (10, a.clone()));
    hand.desk.undo();
    hand.click([98.0, 109.0], NONE);

    let of = |hand: &mut Hand, tool| {
        hand.desk.state.lock().tool = tool;
        let a = hand.named("A");
        hand.desk.state.lock().select(vec![a]);
        // (The corner on the left above.)
        hand.click([180.0, 140.0], NONE);
    };
    of(&mut hand, Tool::Scale);
    hand.drag([280.0, 240.0], [380.0, 290.0], NONE);
    assert_eq!(hand.of("A"), box_of([180.0, 140.0, 320.0, 150.0]));
    hand.desk.undo();
    hand.drag([280.0, 240.0], [380.0, 250.0], SHIFT);
    assert_eq!(hand.of("A"), box_of([180.0, 140.0, 320.0, 100.0]));
    hand.desk.undo();
    of(&mut hand, Tool::Shear);
    hand.drag([280.0, 240.0], [330.0, 245.0], NONE);
    let slanted = [
        [180.0, 140.0],
        [230.0, 240.0],
        [340.0, 140.0],
        [390.0, 240.0],
    ];
    assert_eq!(hand.of("A"), slanted);
    hand.desk.undo();
    hand.drag([280.0, 240.0], [285.0, 290.0], NONE);
    let slanted = [
        [180.0, 140.0],
        [180.0, 240.0],
        [340.0, 220.0],
        [340.0, 320.0],
    ];
    assert_eq!(hand.of("A"), slanted);
    hand.desk.undo();
    // Two clicks are the axis it is mirrored about.
    of(&mut hand, Tool::Reflect);
    hand.click([180.0, 40.0], NONE);
    assert_eq!(hand.of("A"), box_of([20.0, 140.0, 160.0, 100.0]));
    hand.desk.undo();
    assert_eq!(hand.of("A"), a);
}

#[test]
fn the_eyedropper_takes_and_gives() {
    let mut hand = hand(Tool::Eyedropper);
    let look = |hand: &Hand, name: &str| {
        let stage = &hand.desk.stage;
        let view = stage.prim(&hand.named(name)).unwrap();
        ["fill:kind", "fill:color", "stroke:kind", "stroke:width"]
            .map(|attr| view.value(attr).cloned())
    };
    let (a, b, d) = (look(&hand, "A"), look(&hand, "B"), look(&hand, "D"));
    // A is as D: only a line.
    let path = hand.named("A");
    hand.desk.state.lock().select(vec![path]);
    hand.click([180.0, 440.0], NONE);
    assert_eq!(look(&hand, "A"), d);
    // And as B: its line is gone.
    hand.click([530.0, 200.0], NONE);
    assert_eq!(look(&hand, "A"), b);
    hand.desk.undo();
    hand.desk.undo();
    assert_eq!(look(&hand, "A"), a);
    // With Alt the other way round.
    hand.click([530.0, 200.0], ALT);
    assert_eq!(look(&hand, "B"), a);
}

#[test]
fn artboards_go_with_what_is_on_them() {
    let mut hand = hand(Tool::Artboard);
    let boards = |hand: &Hand| {
        let stage = &hand.desk.stage;
        let all = query::artboards(stage, &hand.desk.drawing);
        let all = all.iter().filter_map(|b| query::artboard_info(stage, b));
        all.map(|b| (b.origin, b.size)).collect::<Vec<_>>()
    };
    let first = ([0.0; 2], [1920.0, 1080.0]);
    assert_eq!(boards(&hand), [first]);
    hand.drag([700.0, 600.0], [730.0, 610.0], NONE);
    assert_eq!(boards(&hand), [([30.0, 10.0], first.1)]);
    assert_eq!(hand.corner("A"), [210.0, 150.0]);
    hand.desk.undo();
    assert_eq!(
        (boards(&hand), hand.corner("A")),
        (vec![first], [180.0, 140.0])
    );
    // Its left side, and what is on it stays.
    hand.drag([0.0, 540.0], [100.0, 560.0], NONE);
    assert_eq!(boards(&hand), [([100.0, 0.0], [1820.0, 1080.0])]);
    assert_eq!(hand.corner("A"), [180.0, 140.0]);
    // Beside it a new one, which is gone again with Delete.
    hand.drag([10.0, 20.0], [90.0, 120.0], NONE);
    assert_eq!(boards(&hand)[1], ([10.0, 20.0], [80.0, 100.0]));
    hand.click([50.0, 60.0], NONE);
    hand.desk.go(|cx| crate::objects::act("draw.clear", cx));
    assert_eq!(boards(&hand).len(), 1);
    hand.desk.go(|cx| crate::objects::act("draw.clear", cx));
    assert_eq!(boards(&hand).len(), 1);
}

/// Of very much only the canvas shows where it is dragged to; the rest is the same.
#[test]
fn very_much_is_told_to_the_project_once() {
    let at = |i: usize| {
        [
            (i % 20) as f64 * 20.0 + 100.0,
            (i / 20) as f64 * 20.0 + 100.0,
        ]
    };
    let color = [("fill:kind", Value::Enum("color".into()))];
    let one = |i: usize| rectangle([at(i)[0], at(i)[1], 12.0, 12.0], &color);
    for tool in [Tool::Selection, Tool::DirectSelection, Tool::Rotate] {
        let mut hand = on(Desk::new((0..300).map(one).collect()), tool);
        let all = hand.desk.objects.clone();
        hand.desk.state.lock().select(all.clone());
        let x = |hand: &Hand, i: usize| {
            let now = place::bounds(&hand.desk.stage, &all[i], Default::default());
            now.unwrap().center().x
        };
        let seen = |hand: &Hand| hand.desk.state.lock().frame(&hand.desk.stage).unwrap();
        let (last, before, revision) = (x(&hand, 299), seen(&hand), hand.desk.stage.revision());
        assert_eq!(
            before.area,
            bae_vector::kurbo::Rect::new(100.0, 100.0, 492.0, 392.0)
        );
        // (An anchor of one in the middle.)
        let (from, to) = ([180.0, 180.0], [230.0, 210.0]);
        hand.pull(from, to, NONE);
        assert_eq!(hand.desk.stage.revision(), revision, "{tool:?}");
        let there = seen(&hand);
        match tool {
            Tool::Rotate => assert!(there.turned.abs() > 1.0),
            _ => assert_eq!(there.area.origin(), (150.0, 130.0).into()),
        }
        // Another tool: nothing comes of it.
        hand.desk.state.lock().tool = Tool::Zoom;
        hand.frame(Vec::new());
        assert_eq!(
            (seen(&hand), hand.desk.stage.revision()),
            (before, revision)
        );
        hand.button(false);
        hand.desk.state.lock().tool = tool;
        hand.drag(from, to, NONE);
        assert!(hand.desk.state.lock().carried.is_none());
        assert_ne!(x(&hand, 299), last);
        if tool != Tool::Rotate {
            assert_eq!(x(&hand, 299), last + 50.0);
            assert_eq!(seen(&hand), there);
        }
        hand.desk.undo();
        assert_eq!((x(&hand, 299), seen(&hand)), (last, before), "one step");
        if tool != Tool::DirectSelection {
            hand.drag(from, to, ALT);
            assert_eq!((hand.count(), x(&hand, 299)), (600, last));
            assert_eq!(
                hand.desk.state.lock().selection(&hand.desk.stage).len(),
                300
            );
        }
    }
}

/// An .ai file with so many rectangles.
fn ten_thousand() -> Vec<u8> {
    use bae_interop_ai::{AiDocument, AiItem, AiLayer, AiPath, Artboard};
    use bae_vector::{BlendMode, Brush, Composite, FillRule, Paint, PaintKind};
    let paint = Paint {
        kind: PaintKind::Fill(FillRule::NonZero),
        brush: Brush::Solid([0.2, 0.4, 0.8, 1.0]),
        opacity: 1.0,
        blend: BlendMode::Normal,
        composite: Composite::Below,
    };
    let mut layer = AiLayer::new("Art");
    for i in 0..10_000 {
        let (x, y) = (f64::from(i % 100) * 12.0, f64::from(i / 100) * 7.0);
        let path = bae_model::BezierPath {
            vertices: vec![[x, y], [x + 9.0, y], [x + 9.0, y + 5.0], [x, y + 5.0]],
            in_tangents: vec![[0.0; 2]; 4],
            out_tangents: vec![[0.0; 2]; 4],
            closed: true,
            feather: Vec::new(),
        };
        let mut path = AiPath::new(vec![path]);
        path.paints.push(paint.clone());
        layer.items.push(AiItem::Path(path));
    }
    let board = Artboard {
        name: "Page".into(),
        origin: [0.0; 2],
        size: [1200.0, 720.0],
        layers: vec![layer],
    };
    bae_interop_ai::write_native(&AiDocument {
        artboards: vec![board],
        ..AiDocument::default()
    })
}

/// What a frame takes on the thread of the UI while all of a file is dragged, in milliseconds:
/// `cargo test --release -p bae-ui-draw -- --ignored --nocapture how_long_a_drag`. With
/// `BAE_AI_FILE` that file, else one that is made here. (The canvas itself is drawn on another
/// thread: `canvas::tests::how_long_the_canvas_takes`.)
#[test]
#[ignore = "measures"]
fn how_long_a_drag_of_ten_thousand_takes() {
    use std::time::{Duration, Instant};
    let bytes = match std::env::var_os("BAE_AI_FILE") {
        Some(file) => std::fs::read(file).unwrap(),
        None => ten_thousand(),
    };
    for tool in [Tool::Selection, Tool::DirectSelection] {
        let opened = bae_interop_ai::open_drawing(&bytes).unwrap();
        let mut hand = hand(tool);
        let me = crate::testing::me();
        let make = |tx: &mut bae_model::Transaction<'_>| opened.create(tx, None, None, &[]);
        let (made, _) = hand.desk.stage.transact(&me, "Open", make).unwrap();
        hand.desk.state.lock().show(made.path.clone());
        hand.desk.drawing = made.path;
        let layers = query::layers(&hand.desk.stage, &hand.desk.drawing);
        let all = layers
            .iter()
            .flat_map(|l| query::artwork(&hand.desk.stage, l));
        let all: Vec<PrimPath> = all.collect();
        // (One in the middle: the box around all of them has handles at its corners.)
        let one = &all[all.len() / 2 + 50];
        let first = place::bounds(&hand.desk.stage, one, Default::default()).unwrap();
        // (Its middle; an anchor of it, which are what the other tool moves all by.)
        let from = match tool {
            Tool::Selection => [first.center().x, first.center().y],
            _ => [first.x0, first.y0],
        };
        println!("{tool:?}: {} objects", all.len());
        let last = all.last().unwrap().clone();
        let before = place::bounds(&hand.desk.stage, &last, Default::default()).unwrap();
        hand.desk.state.lock().select(all);
        let mut units = Units::default();
        units.follow(&hand.desk.stage, &hand.desk.drawing, &hand.sources, None);
        let mut panels = crate::selected::Selected::of(hand.desk.state.clone());
        hand.at = from;
        let mut times: Vec<[Duration; 3]> = Vec::new();
        for frame in 0..40 {
            let by = f64::from(frame) * 2.0;
            let mut events = vec![Event::PointerMoved(place_of([from[0] + by, from[1]]))];
            if frame == 0 {
                events.push(Event::PointerButton {
                    pos: place_of(from),
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: NONE,
                });
            }
            hand.time += 0.02;
            let raw = egui::RawInput {
                screen_rect: Some(hand.canvas.area),
                time: Some(hand.time),
                events,
                ..Default::default()
            };
            let (ctx, canvas) = (&hand.ctx, &mut hand.canvas);
            let screen = Screen::new(Pos2::ZERO, 1.0);
            let begun = Instant::now();
            let mut worked = Duration::ZERO;
            hand.desk.go(|cx| {
                let mut out = ctx.run_ui(raw, |ui| {
                    let id = ui.id().with("canvas");
                    let response = ui.interact(canvas.area, id, Sense::click_and_drag());
                    canvas.work(ui, cx, &response, screen, &units, true);
                });
                out.textures_delta.clear();
                worked = begun.elapsed();
            });
            let run = begun.elapsed();
            hand.desk.go(|cx| panels.look(cx));
            times.push([worked, run - worked, begun.elapsed() - run]);
        }
        // (It begins when it went far enough.)
        let begins = times[1..6].iter().map(|t| t.iter().sum::<Duration>());
        println!("  begins {:.1}", begins.max().unwrap().as_secs_f64() * 1e3);
        let middle = |k: usize| {
            let mut all: Vec<f64> = times[10..]
                .iter()
                .map(|t| t[k].as_secs_f64() * 1e3)
                .collect();
            all.sort_by(f64::total_cmp);
            all[all.len() / 2]
        };
        println!(
            "  canvas {:.1}, command {:.1}, panels {:.1}",
            middle(0),
            middle(1),
            middle(2)
        );
        let event = Event::PointerButton {
            pos: place_of([from[0] + 78.0, from[1]]),
            button: PointerButton::Primary,
            pressed: false,
            modifiers: NONE,
        };
        let begun = Instant::now();
        let raw = egui::RawInput {
            screen_rect: Some(hand.canvas.area),
            time: Some(hand.time + 0.02),
            events: vec![event],
            ..Default::default()
        };
        let (ctx, canvas) = (&hand.ctx, &mut hand.canvas);
        hand.desk.go(|cx| {
            let mut out = ctx.run_ui(raw, |ui| {
                let id = ui.id().with("canvas");
                let response = ui.interact(canvas.area, id, Sense::click_and_drag());
                let screen = Screen::new(Pos2::ZERO, 1.0);
                canvas.work(ui, cx, &response, screen, &units, true);
            });
            out.textures_delta.clear();
        });
        println!("  let go of {:.1}", begun.elapsed().as_secs_f64() * 1e3);
        let now = place::bounds(&hand.desk.stage, &last, Default::default()).unwrap();
        assert!(
            (now.x0 - before.x0 - 78.0).abs() < 1e-6,
            "all of them moved"
        );
    }
}

#[test]
fn what_is_typed_is_a_text_and_one_step() {
    bae_ui_panels::fonts::read();
    let mut hand = hand(Tool::Type);
    let count = hand.count();
    let text = |hand: &Hand| {
        let stage = &hand.desk.stage;
        let all = hand.desk.state.lock().selection(stage);
        assert_eq!(all.len(), 1);
        let Some(Value::TextDocument(doc)) = stage.prim(&all[0]).unwrap().value("text:source")
        else {
            panic!("no text")
        };
        (all[0].clone(), (**doc).clone())
    };
    let typed = |hand: &mut Hand, what: &str| {
        for letter in what.split_inclusive(' ') {
            hand.frame(vec![Event::Text(letter.into())]);
        }
        hand.frame(Vec::new());
    };
    hand.click([100.0, 560.0], NONE);
    typed(&mut hand, "Two words");
    // It is seen while it is typed; Esc is done with it.
    hand.key(Key::Escape, NONE);
    let (path, doc) = text(&hand);
    assert_eq!((doc.text.as_str(), doc.box_size), ("Two words", None));
    let at = place::in_drawing(&hand.desk.stage, &path).translation();
    assert_eq!([at.x, at.y], [100.0, 560.0]);
    assert_eq!(hand.desk.state.lock().tool, Tool::Selection);
    // Two clicks go into it; the caret is where they were.
    hand.click([90.0, 40.0], NONE);
    hand.time += 1.0;
    hand.to([101.0, 556.0]);
    for pressed in [true, false, true, false] {
        hand.button(pressed);
    }
    hand.frame(Vec::new());
    assert_eq!(hand.desk.state.lock().tool, Tool::Type);
    hand.key(Key::Home, NONE);
    typed(&mut hand, "The ");
    hand.desk.state.lock().tool = Tool::Selection;
    hand.frame(Vec::new());
    assert_eq!(text(&hand).1.text, "The Two words");
    hand.desk.undo();
    assert_eq!(text(&hand).1.text, "Two words");
    hand.desk.undo();
    assert!(
        hand.desk
            .state
            .lock()
            .selection(&hand.desk.stage)
            .is_empty()
    );
    // Nothing typed is nothing; a drag is a box.
    hand.desk.state.lock().tool = Tool::Type;
    hand.click([100.0, 560.0], NONE);
    hand.drag([300.0, 520.0], [420.0, 600.0], NONE);
    typed(&mut hand, "In a box");
    hand.key(Key::Escape, NONE);
    let (_, doc) = text(&hand);
    assert_eq!(doc.box_size, Some([120.0, 80.0]));
    assert_eq!(doc.text, "In a box");
    assert_eq!(hand.count(), count);
}

/// Anchors are added, deleted and turned into others by the tools beside the pen, and by the pen on
/// what is selected; the scissors cut.
#[test]
fn anchors_come_and_go() {
    let mut hand = hand(Tool::AddAnchor);
    let four = box_of([180.0, 140.0, 160.0, 100.0]);
    let handles = |hand: &Hand, at: [f64; 2]| {
        let path = hand.named("A");
        let view = hand.desk.stage.prim(&path).unwrap();
        let outline = shape::outline(&view).unwrap();
        let to = place::in_drawing(&hand.desk.stage, &path).inverse();
        let at = to * bae_vector::kurbo::Point::new(at[0], at[1]);
        let is = |a: &&bae_model::outline::Anchor| (a.at[0] - at.x).hypot(a.at[1] - at.y) < 1e-6;
        let anchor = outline.anchors().find(is).unwrap();
        (anchor.into, anchor.out, anchor.smooth)
    };
    hand.click([260.0, 141.0], NONE);
    let mut five = four.clone();
    five.insert(2, [260.0, 140.0]);
    assert_eq!(hand.of("A"), five);
    // (Beside it nothing comes of it.)
    hand.click([90.0, 90.0], NONE);
    hand.desk.state.lock().tool = Tool::DeleteAnchor;
    hand.click([260.0, 140.0], NONE);
    assert_eq!(hand.of("A"), four);
    // Handles are pulled out of a corner, and go again with a click.
    hand.desk.state.lock().tool = Tool::AnchorPoint;
    hand.drag([180.0, 140.0], [210.0, 120.0], NONE);
    assert_eq!(
        handles(&hand, [180.0, 140.0]),
        ([-30.0, 20.0], [30.0, -20.0], true)
    );
    assert_eq!(hand.of("A"), four);
    hand.click([180.0, 140.0], NONE);
    assert_eq!(handles(&hand, [180.0, 140.0]), ([0.0; 2], [0.0; 2], false));
    // The pen on what is selected.
    hand.desk.state.lock().tool = Tool::Pen;
    hand.click([260.0, 240.0], NONE);
    assert_eq!((hand.of("A").len(), hand.count()), (5, 9));
    hand.click([260.0, 240.0], NONE);
    assert_eq!((hand.of("A"), hand.count()), (four, 9));
    // Beside it it draws.
    hand.click([90.0, 90.0], NONE);
    assert_eq!(hand.count(), 10);
    hand.key(Key::Escape, NONE);
    // Cut open, and then in two.
    hand.desk.state.lock().tool = Tool::Scissors;
    hand.click([340.0, 190.0], NONE);
    let outline = |hand: &Hand, path: &PrimPath| {
        let view = hand.desk.stage.prim(path).unwrap();
        shape::outline(&view).unwrap().contours[0].clone()
    };
    let is = outline(&hand, &hand.named("A"));
    assert_eq!((is.closed, is.anchors.len()), (false, 6));
    hand.click([180.0, 190.0], NONE);
    assert_eq!(hand.count(), 11);
    let both = hand.desk.state.lock().selection(&hand.desk.stage);
    let each: Vec<usize> = both
        .iter()
        .map(|p| outline(&hand, p).anchors.len())
        .collect();
    assert_eq!(each, [4, 4]);
    hand.desk.undo();
    hand.desk.undo();
    assert!(outline(&hand, &hand.named("A")).closed);
}

/// A line by hand is a few smooth curves; back to where it began it is closed.
#[test]
fn a_line_by_hand_is_a_path() {
    let mut hand = hand(Tool::Pencil);
    let new = |hand: &Hand| {
        let path = hand.desk.state.lock().selection(&hand.desk.stage).remove(0);
        let view = hand.desk.stage.prim(&path).unwrap();
        let kinds = ["fill:kind", "stroke:kind"].map(|a| view.value(a).cloned());
        (shape::outline(&view).unwrap().contours[0].clone(), kinds)
    };
    let draw = |hand: &mut Hand, points: Vec<[f64; 2]>| {
        hand.time += 1.0;
        hand.to(points[0]);
        hand.button(true);
        points[1..].iter().for_each(|p| hand.to(*p));
        hand.button(false);
        hand.frame(Vec::new());
    };
    let wave = (0..=40).map(|i| f64::from(i) * 5.0);
    let wave = wave.map(|x| [50.0 + x, 600.0 + (x / 25.0).sin() * 30.0]);
    draw(&mut hand, wave.collect());
    assert_eq!(hand.count(), 10);
    let (line, [fill, stroke]) = new(&hand);
    assert!(
        !line.closed && line.anchors.len() < 12,
        "{}",
        line.anchors.len()
    );
    assert_eq!(stroke, Some(Value::Enum("color".into())));
    assert_eq!(fill, None);
    let circle = (0..=60).map(|i| f64::from(i) / 60.0 * std::f64::consts::TAU);
    let circle = circle.map(|a| [90.0 + a.cos() * 40.0, 60.0 + a.sin() * 40.0]);
    draw(&mut hand, circle.collect());
    let (round, _) = new(&hand);
    assert!(round.closed && round.anchors.len() < 10);
    // A click is nothing.
    hand.click([90.0, 60.0], NONE);
    assert_eq!(hand.count(), 11);
}

/// Over what is selected: the pieces it goes over are one.
#[test]
fn the_shape_builder_joins_what_it_goes_over() {
    let mut hand = hand(Tool::Selection);
    // A over B.
    hand.click([250.0, 190.0], NONE);
    let a = hand.desk.state.lock().selection(&hand.desk.stage);
    let by = json!({"objects": a, "move": [200.0, 0.0]});
    hand.desk.go(|cx| cx.invoke_with("art.transform", by));
    hand.click([540.0, 270.0], SHIFT);
    assert_eq!(hand.selected(), "A B");
    hand.desk.state.lock().tool = Tool::ShapeBuilder;
    hand.drag([400.0, 190.0], [510.0, 200.0], NONE);
    hand.frame(Vec::new());
    // A and its part of B are one; of B the rest is left.
    let selection = hand.desk.state.lock().selection(&hand.desk.stage);
    assert_eq!((selection.len(), hand.count()), (2, 9));
    assert_eq!(hand.of("B").len(), 6);
    hand.desk.undo();
    hand.drag([400.0, 190.0], [401.0, 191.0], ALT);
    assert_eq!((hand.count(), hand.of("A").len()), (9, 4));
}

/// Guides are over the artwork: they hold what is dragged, are dragged themselves, are locked and
/// cleared.
#[test]
fn guides_hold_and_go() {
    let mut hand = hand(Tool::Selection);
    let layer = query::layers(&hand.desk.stage, &hand.desk.drawing)[0].clone();
    let line = json!({"within": layer, "prims": ["line"], "objects": [{"kind": "path",
        "outline": [{"anchors": [[-9000.0, 330.0], [9000.0, 330.0]]}],
        "set": {"guide": Value::Bool(true)}}]});
    hand.desk.go(|cx| cx.invoke_with("art.create", line));
    let line = layer.child("line").unwrap();
    let look = |hand: &mut Hand| {
        let mut state = hand.desk.state.lock();
        let (stage, drawing) = (&hand.desk.stage, &hand.desk.drawing);
        state.lines.look(stage, drawing);
        state
            .lines
            .all
            .iter()
            .map(|l| l.straight())
            .collect::<Vec<_>>()
    };
    assert_eq!(look(&mut hand), [Some((true, 330.0))]);
    // (C begins at 140: 187 down is 3 off.)
    hand.drag([790.0, 190.0], [790.0, 377.0], SHIFT);
    assert_eq!(hand.corner("C"), [710.0, 330.0]);
    hand.desk.undo();
    let undone = look(&mut hand);
    assert_eq!(undone.len(), 1);
    // It is taken hold of itself.
    hand.drag([60.0, 331.0], [60.0, 351.0], NONE);
    assert_eq!(look(&mut hand), [Some((true, 350.0))]);
    assert_eq!(
        hand.desk.state.lock().selection(&hand.desk.stage),
        std::slice::from_ref(&line)
    );
    hand.desk.undo();
    look(&mut hand);
    let act = |hand: &mut Hand, what: &str| {
        let state = hand.desk.state.clone();
        hand.desk
            .go(|cx| super::ruled::act(cx, &mut state.lock(), what));
    };
    hand.click([90.0, 90.0], NONE);
    act(&mut hand, super::ids::GUIDES_LOCK);
    hand.click([60.0, 330.0], NONE);
    assert_eq!(hand.selected(), "");
    // Of a path, and back.
    hand.click([250.0, 190.0], NONE);
    act(&mut hand, super::ids::GUIDES_MAKE);
    assert_eq!(look(&mut hand).len(), 2);
    act(&mut hand, super::ids::GUIDES_RELEASE);
    assert_eq!(look(&mut hand).len(), 1);
    act(&mut hand, super::ids::GUIDES_CLEAR);
    assert_eq!(look(&mut hand).len(), 0);
    assert!(!hand.desk.stage.has_prim(&line));
}

/// On a locked layer nobody takes hold of them and Clear Guides leaves them; a lock further in does
/// not keep them from being cleared (measured in Illustrator 30.4).
#[test]
fn guides_on_locked_layers() {
    let mut hand = hand(Tool::Selection);
    let first = query::layers(&hand.desk.stage, &hand.desk.drawing)[0].clone();
    let drawing = hand.desk.drawing.clone();
    let layer = json!({"within": drawing});
    hand.desk.go(|cx| cx.invoke_with("art.create_layer", layer));
    let ruled = query::layers(&hand.desk.stage, &drawing).remove(0);
    assert_ne!(ruled, first);
    for (layer, name, y) in [(&ruled, "kept", 330.0), (&first, "own", 500.0)] {
        let line = json!({"within": layer, "prims": [name], "objects": [{"kind": "path",
            "outline": [{"anchors": [[-9000.0, y], [9000.0, y]]}],
            "set": {"guide": Value::Bool(true)}}]});
        hand.desk.go(|cx| cx.invoke_with("art.create", line));
    }
    let kept = ruled.child("kept").unwrap();
    let own = first.child("own").unwrap();
    let lock = json!({"objects": [ruled, own], "locked": true});
    hand.desk.go(|cx| cx.invoke_with("art.update", lock));
    let state = hand.desk.state.clone();
    state.lock().guide_lines.locked = false;
    state.lock().lines.look(&hand.desk.stage, &drawing);
    assert_eq!(state.lock().lines.all.len(), 2);
    for y in [330.0, 500.0] {
        hand.click([60.0, y], NONE);
        assert_eq!(hand.selected(), "");
    }
    hand.desk
        .go(|cx| super::ruled::act(cx, &mut state.lock(), super::ids::GUIDES_CLEAR));
    let there = [&kept, &own].map(|path| hand.desk.stage.has_prim(path));
    assert_eq!(there, [true, false]);
}

/// A drag says where the gradient goes, whatever is selected; its ends are dragged.
#[test]
fn the_gradient_tool_lays_a_gradient() {
    use crate::gradient::Of;
    let mut hand = hand(Tool::Selection);
    hand.click([250.0, 190.0], NONE);
    hand.click([530.0, 200.0], SHIFT);
    hand.desk.state.lock().tool = Tool::Gradient;
    let ends = |hand: &Hand, name: &str| {
        let path = hand.named(name);
        let view = hand.desk.stage.prim(&path).unwrap();
        let to = place::in_drawing(&hand.desk.stage, &path);
        Of::ends(&view, "fill").map(|ends| {
            ends.map(|p| {
                let p = to * p;
                [p.x.round(), p.y.round()]
            })
        })
    };
    hand.drag([200.0, 200.0], [500.0, 220.0], NONE);
    let wanted = Some([[200.0, 200.0], [500.0, 220.0]]);
    assert_eq!([ends(&hand, "A"), ends(&hand, "B")], [wanted; 2]);
    // One end of it, straight across.
    hand.drag([500.0, 220.0], [400.0, 205.0], SHIFT);
    let wanted = Some([[200.0, 200.0], [400.0, 200.0]]);
    assert_eq!([ends(&hand, "A"), ends(&hand, "B")], [wanted; 2]);
    hand.desk.undo();
    hand.desk.undo();
    assert_eq!([ends(&hand, "A"), ends(&hand, "B")], [None; 2]);
}

/// As large as its file says where it is clicked, as large as the frame where one is drawn, and
/// where it was let go of; one file is one footage.
#[test]
fn a_picture_goes_where_it_is_put() {
    use super::placing::{self, Loaded};
    let folder = std::env::temp_dir().join(format!("bae-place-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("A picture.png");
    let mut encoder = png::Encoder::new(std::fs::File::create(&file).unwrap(), 20, 10);
    encoder.set_color(png::ColorType::Rgb);
    let to_meter = (144.0f64 / 0.0254).round() as u32;
    encoder.set_pixel_dims(Some(png::PixelDimensions {
        xppu: to_meter,
        yppu: to_meter,
        unit: png::Unit::Meter,
    }));
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[200; 600]).unwrap();
    writer.finish().unwrap();
    let found = bae_interop_ai::place::look(&file).unwrap();
    assert_eq!((found.size, found.points()), ([20, 10], [10.0, 5.0]));
    let loaded = Loaded::picture(file, found);

    let mut hand = hand(Tool::Rectangle);
    let layer = hand.desk.objects[0].parent().unwrap();
    let objects = |hand: &Hand| query::artwork(&hand.desk.stage, &layer).len();
    let count = objects(&hand);
    hand.desk.state.lock().placing = vec![loaded.clone(), loaded.clone(), loaded.clone()];
    let area = |hand: &Hand| {
        let stage = &hand.desk.stage;
        let all = hand.desk.state.lock().selection(stage);
        assert_eq!(all.len(), 1);
        let within = place::in_drawing(stage, &all[0].parent().unwrap());
        let r = place::bounds(stage, &all[0], within).unwrap();
        [r.x0, r.y0, r.x1, r.y1].map(|v| (v * 1e6).round() / 1e6)
    };
    hand.click([100.0, 560.0], NONE);
    assert_eq!(area(&hand), [100.0, 560.0, 110.0, 565.0]);
    hand.drag([300.0, 520.0], [340.0, 530.0], NONE);
    assert_eq!(area(&hand), [300.0, 520.0, 340.0, 540.0]);
    assert_eq!(objects(&hand), count + 2);
    let assets = hand.desk.stage.children(&PrimPath::new("/assets").unwrap());
    assert_eq!(assets.len(), 1);
    // The third one is let go of: then the tool is there again.
    hand.key(Key::Escape, NONE);
    assert!(hand.desk.state.lock().placing.is_empty());
    hand.drag([400.0, 520.0], [440.0, 530.0], NONE);
    assert_eq!(area(&hand), [400.0, 520.0, 440.0, 530.0]);
    let state = hand.desk.state.clone();
    let at = bae_vector::kurbo::Point::new(50.0, 50.0);
    hand.desk
        .go(|cx| placing::drop_at(cx, &mut state.lock(), at, vec![loaded]));
    assert_eq!(area(&hand), [45.0, 47.5, 55.0, 52.5]);
    hand.desk.undo();
    assert_eq!(objects(&hand), count + 3);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// AI-WAND-014 to 026.
#[test]
fn the_magic_wand_selects_what_looks_alike() {
    let mut hand = hand(Tool::MagicWand);
    // (A, C, the locked L and the hidden H are red here.)
    for (name, rgb) in [
        ("B", [25, 95, 210]),
        ("F", [5, 85, 170]),
        ("E", [40, 160, 80]),
        ("G", [140, 60, 170]),
    ] {
        let color = rgb.map(|v| f64::from(v) / 255.0);
        let color = [color[0], color[1], color[2], 1.0];
        let set = json!({"fill:color": {"type": "color", "value": color}});
        let path = hand.named(name);
        hand.desk
            .go(|cx| cx.invoke_with("art.set_look", json!({"objects": [path], "set": set})));
    }
    let alt = Modifiers::ALT;
    for (at, keys, then) in [
        ([249.0, 182.0], NONE, "A C"),
        ([527.0, 212.0], SHIFT, "A B C F"),
        ([768.0, 187.0], alt, "B F"),
        ([97.0, 102.0], NONE, ""),
        ([981.0, 194.0], NONE, ""),
        ([960.0, 450.0], NONE, ""),
        ([246.0, 428.0], NONE, ""),
        ([180.0, 461.0], NONE, "D"),
        ([656.0, 421.0], NONE, "B F"),
        ([516.0, 219.0], NONE, "B F"),
        ([531.0, 451.0], NONE, "E"),
    ] {
        hand.click(at, keys);
        assert_eq!(hand.selected(), then, "{at:?}");
    }
    hand.drag([90.0, 98.0], [610.0, 310.0], NONE);
    assert_eq!(hand.selected(), "");
    // (By where it was pressed.)
    hand.drag([236.0, 171.0], [541.0, 218.0], NONE);
    assert_eq!(hand.selected(), "A C");
    // Only what is asked for counts.
    hand.desk.state.lock().wand.fill = Some(0.0);
    hand.click([527.0, 212.0], NONE);
    assert_eq!(hand.selected(), "B");
}

/// AI-LASSO-002 to 025.
#[test]
fn the_lasso_takes_what_it_is_around() {
    let mut hand = hand(Tool::Lasso);
    let alt = Modifiers::ALT;
    let around = |hand: &mut Hand, way: &[[f64; 2]], keys: Modifiers| {
        hand.time += 1.0;
        hand.to(way[0]);
        hand.button(true);
        way[1..].iter().for_each(|at| hand.to(*at));
        hand.keys = keys;
        hand.button(false);
        hand.keys = NONE;
        hand.frame(Vec::new());
        let (anchors, pieces) = hand.picked();
        (hand.selected(), anchors.len(), pieces)
    };
    let ring = |x0: f64, y0: f64, x1: f64, y1: f64| {
        [[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0 + 1.0]]
    };
    let corner = ring(151.0, 111.0, 208.0, 169.0);
    let is = |name: &str, anchors, pieces| (name.to_owned(), anchors, pieces);
    assert_eq!(around(&mut hand, &corner, NONE), is("A", 1, 0));
    // Clicks take it back; inside the fill, or where nothing is.
    for at in [[240.0, 185.0], [180.0, 140.0], [140.0, 95.0]] {
        around(&mut hand, &corner, NONE);
        hand.click(at, NONE);
        assert_eq!(hand.selected(), "", "{at:?}");
    }
    let inside = ring(221.0, 162.0, 300.0, 208.0);
    assert_eq!(around(&mut hand, &inside, NONE), is("", 0, 0));
    let edge = ring(231.0, 110.0, 296.0, 180.0);
    assert_eq!(around(&mut hand, &edge, NONE), is("A", 0, 1));
    let top = ring(150.0, 110.0, 363.0, 169.0);
    assert_eq!(around(&mut hand, &top, NONE), is("A", 2, 0));
    let whole = ring(151.0, 111.0, 365.0, 265.0);
    assert_eq!(around(&mut hand, &whole, NONE), is("A", 4, 0));
    // (Alt when it is let go of takes away, Shift adds: 012, 013.)
    assert_eq!(around(&mut hand, &corner, alt), is("A", 3, 0));
    assert_eq!(around(&mut hand, &corner, SHIFT), is("A", 4, 0));
    // 010: open, it ends where it began.
    let open = [[219.0, 110.0], [150.0, 111.0], [150.0, 189.0]];
    assert_eq!(around(&mut hand, &open, NONE), is("A", 1, 0));
    // 014, 015: beside another one.
    let b = ring(450.0, 110.0, 600.0, 300.0);
    assert_eq!(around(&mut hand, &b, NONE), is("B", 4, 0));
    assert_eq!(around(&mut hand, &corner, alt), is("B", 4, 0));
    assert_eq!(around(&mut hand, &corner, SHIFT), is("A B", 5, 0));
    // 023 to 025: what is locked or hidden is not, what is in groups is.
    let off = ring(920.0, 114.0, 1040.0, 514.0);
    assert_eq!(around(&mut hand, &off, NONE), is("", 0, 0));
    let e = ring(459.0, 363.0, 505.0, 417.0);
    assert_eq!(around(&mut hand, &e, NONE), is("E", 1, 0));
    let both = ring(455.0, 365.0, 707.0, 514.0);
    assert_eq!(around(&mut hand, &both, NONE), is("E F", 8, 0));
}

/// The eraser, the knife, the path eraser and the smooth tool over A.
#[test]
fn paths_are_changed_along_a_line() {
    let mut hand = hand(Tool::Eraser);
    let wide = |hand: &Hand| {
        let view = hand.desk.stage.prim(&hand.named("A")).unwrap();
        let outline = shape::outline(&view).unwrap();
        let all = &outline.contours;
        (all.len(), all[0].closed, all[0].anchors.len())
    };
    // Down through A: what is selected afterwards is what was, nothing.
    hand.drag([260.0, 100.0], [260.0, 300.0], NONE);
    hand.frame(Vec::new());
    assert_eq!((hand.count(), hand.selected()), (10, String::new()));
    hand.desk.undo();
    assert_eq!((hand.count(), wide(&hand)), (9, (1, true, 4)));
    // Only what is selected; locked and hidden ones never.
    let b = hand.named("B");
    hand.desk.state.lock().select(vec![b]);
    hand.drag([260.0, 100.0], [260.0, 300.0], NONE);
    assert_eq!(hand.count(), 9);
    hand.desk.state.lock().select(Vec::new());
    hand.drag([980.0, 100.0], [980.0, 500.0], NONE);
    assert_eq!(hand.count(), 9);
    // With Alt a rectangle; a click makes a hole as wide as the keys say.
    hand.drag([170.0, 130.0], [260.0, 250.0], ALT);
    let left = |hand: &Hand| hand.of("A").iter().map(|at| at[0]).fold(f64::MAX, f64::min);
    assert!((left(&hand) - 260.0).abs() < 1e-6, "{:?}", hand.of("A"));
    hand.desk.undo();
    hand.key(Key::CloseBracket, NONE);
    let size = hand
        .desk
        .state
        .lock()
        .tool_options
        .number("ai.tool.eraser", "size", 10.0);
    assert_eq!(size, 11.0);
    hand.click([260.0, 190.0], NONE);
    assert_eq!(wide(&hand), (2, true, 4));
    hand.desk.undo();
    // The knife; the pieces are selected.
    hand.desk.state.lock().tool = Tool::Knife;
    hand.drag([260.0, 100.0], [270.0, 300.0], ALT);
    hand.frame(Vec::new());
    assert_eq!((hand.count(), hand.selected()), (10, "A A".into()));
    hand.desk.undo();
    hand.drag([260.0, 100.0], [260.0, 200.0], ALT);
    assert_eq!(hand.count(), 9);
    // Along the top edge of what is selected.
    hand.desk.state.lock().tool = Tool::PathEraser;
    let a = hand.named("A");
    hand.desk.state.lock().select(vec![a]);
    hand.drag([200.0, 140.0], [320.0, 141.0], NONE);
    assert_eq!(wide(&hand), (1, false, 6));
    hand.desk.undo();
    hand.desk.state.lock().tool = Tool::Smooth;
    hand.drag([330.0, 142.0], [340.0, 142.0], NONE);
    let (contours, closed, _) = wide(&hand);
    assert!(contours == 1 && closed && hand.of("A") != [[180.0, 140.0]; 4]);
}

/// A click on a path makes a text that runs along it, from there on.
#[test]
fn a_text_is_typed_along_a_path() {
    let mut hand = hand(Tool::Type);
    let line = json!({"within": query::layers(&hand.desk.stage, &hand.desk.drawing)[0],
        "prims": ["line"], "objects": [{"kind": "path", "name": "Line",
            "outline": [{"anchors": [[100.0, 600.0], [500.0, 600.0]]}],
            "set": {"stroke:kind": Value::Enum("color".into()), "stroke:width": Value::Float(1.0)}}]});
    hand.desk.go(|cx| cx.invoke_with("art.create", line));
    let count = hand.count();
    let text = |hand: &Hand| {
        let selection = hand.desk.state.lock().selection(&hand.desk.stage);
        let view = hand.desk.stage.prim(&selection[0]).unwrap();
        let Some(Value::TextDocument(doc)) = view.value("text:source") else {
            panic!("{selection:?}")
        };
        let along = bae_draw::scene::Along::of(&hand.desk.stage, &selection[0]).unwrap();
        (doc.text.clone(), along.margins, along.is_area)
    };
    hand.click([200.0, 601.0], NONE);
    hand.frame(vec![Event::Text("Along".into())]);
    hand.frame(Vec::new());
    hand.key(Key::Escape, NONE);
    hand.frame(Vec::new());
    assert_eq!(hand.count(), count);
    let (is, [from, to], area) = text(&hand);
    assert_eq!((is.as_str(), to, area), ("Along", 0.0, false));
    assert!((from - 100.0).abs() < 1e-3, "{from}");
    hand.desk.undo();
    assert!(hand.desk.stage.prim(&hand.named("Line")).is_some());
    // Round a closed one with the tool for it, until it is there again.
    hand.desk.state.lock().tool = Tool::PathType;
    hand.click([180.0, 190.0], NONE);
    hand.frame(vec![Event::Text("Round".into())]);
    hand.frame(Vec::new());
    hand.key(Key::Escape, NONE);
    hand.frame(Vec::new());
    let (is, [from, to], _) = text(&hand);
    assert_eq!(is, "Round");
    assert!((from - to).abs() < 1e-9 && from > 1.0);
    hand.desk.undo();
    // In it with the type tool, as in a box here.
    hand.desk.state.lock().tool = Tool::Type;
    hand.click([180.0, 190.0], NONE);
    hand.frame(vec![Event::Text("Inside".into())]);
    hand.frame(Vec::new());
    hand.key(Key::Escape, NONE);
    hand.frame(Vec::new());
    let (is, _, area) = text(&hand);
    assert_eq!((is.as_str(), area, hand.count()), ("Inside", true, count));
    // Beside all of them nothing is typed.
    hand.desk.state.lock().tool = Tool::PathType;
    hand.click([1100.0, 50.0], NONE);
    hand.frame(vec![Event::Text("Nowhere".into())]);
    assert_eq!(hand.count(), count);
}

/// Outlines are clicked on alone; the grid and whole points hold what is dragged.
#[test]
fn it_is_looked_at_in_other_ways() {
    use super::viewing::act;
    let mut hand = hand(Tool::Selection);
    let turn = |hand: &Hand, id: &str| assert!(act(&mut hand.desk.state.lock(), id));
    let left = |hand: &Hand| {
        let all = hand.of("A");
        all.iter().map(|at| at[0]).fold(f64::MAX, f64::min)
    };
    // Nothing holds but whole points.
    (
        hand.desk.state.lock().guides.lines,
        hand.desk.state.lock().guides.points,
    ) = (false, false);
    hand.click([250.0, 190.0], NONE);
    turn(&hand, super::ids::PIXEL_SNAP);
    hand.drag([250.0, 190.0], [263.4, 190.3], NONE);
    assert_eq!(left(&hand), 193.0);
    hand.desk.undo();
    turn(&hand, super::ids::PIXEL_SNAP);
    // 180 is a line of the grid, 198 the next but one.
    turn(&hand, super::ids::GRID_SNAP);
    hand.drag([250.0, 190.0], [266.0, 190.0], NONE);
    assert_eq!(left(&hand), 198.0);
    hand.desk.undo();
    turn(&hand, super::ids::GRID_SNAP);
    // Without its box it is not made larger: a drag from the corner moves it.
    turn(&hand, super::ids::BOUNDING_BOX);
    let wide = |hand: &Hand| {
        let all = hand.of("A");
        let of = all.iter().map(|at| at[0]);
        of.clone().fold(f64::MIN, f64::max) - of.fold(f64::MAX, f64::min)
    };
    let was = wide(&hand);
    hand.drag([340.0, 240.0], [380.0, 260.0], NONE);
    assert_eq!(wide(&hand), was);
}

/// Two clicks on a group: it is worked on alone, and what is in it is by itself; beside it nothing
/// is hit, and two clicks there end it.
#[test]
fn two_clicks_work_on_a_group_alone() {
    let mut hand = hand(Tool::Selection);
    let way = |hand: &Hand| {
        let mut state = hand.desk.state.lock();
        let way = state.way(&hand.desk.stage);
        way.into_iter().map(|(_, name)| name).collect::<Vec<_>>()
    };
    hand.click([530.0, 430.0], NONE);
    assert_eq!(hand.selected(), "Outer");
    hand.twice([530.0, 430.0]);
    assert_eq!(
        (way(&hand).pop(), hand.selected()),
        (Some("Outer".into()), "".into())
    );
    let mut click = |at, then: &str| {
        hand.click(at, NONE);
        assert_eq!(hand.selected(), then, "{at:?}");
    };
    click([530.0, 430.0], "Inner");
    click([260.0, 190.0], "");
    click([750.0, 430.0], "G");
    hand.drag([460.0, 370.0], [830.0, 500.0], NONE);
    assert_eq!(hand.selected(), "G Inner");
    hand.desk
        .go(|cx| crate::objects::act("draw.select_all", cx));
    assert_eq!(hand.selected(), "G Inner");
    // Deeper, a step back, and a path alone.
    hand.twice([530.0, 430.0]);
    assert_eq!(
        way(&hand).split_off(way(&hand).len() - 2),
        ["Outer", "Inner"]
    );
    hand.click([530.0, 430.0], NONE);
    assert_eq!(hand.selected(), "E");
    hand.desk.state.lock().leave(&hand.desk.stage, false);
    assert_eq!(way(&hand).pop(), Some("Outer".into()));
    hand.twice([750.0, 430.0]);
    assert_eq!(way(&hand).pop(), Some("G".into()));
    hand.key(Key::Escape, NONE);
    assert!(way(&hand).is_empty());

    // What is drawn goes into the group, where the pointer was, though that is turned.
    let outer = hand.named("Outer");
    let turned = json!({"objects": [outer], "rotate": 90.0, "about": [600.0, 400.0]});
    hand.desk.go(|cx| cx.invoke_with("art.transform", turned));
    hand.desk
        .state
        .lock()
        .isolate(&hand.desk.stage, outer.clone(), None);
    hand.desk.state.lock().tool = Tool::Rectangle;
    hand.drag([100.0, 600.0], [180.0, 640.0], NONE);
    let new = hand.desk.state.lock().selection(&hand.desk.stage);
    assert_eq!(new[0].parent(), Some(outer));
    assert_eq!(hand.anchors(&new[0]), box_of([100.0, 600.0, 80.0, 40.0]));
    hand.desk.state.lock().tool = Tool::Selection;
    hand.twice([40.0, 40.0]);
    assert!(way(&hand).is_empty());
}

/// Two clicks on an instance: the symbol is worked on where that is, and all instances follow.
#[test]
fn two_clicks_on_an_instance_go_into_its_symbol() {
    let mut hand = hand(Tool::Selection);
    let a = hand.named("A");
    let make = json!({"objects": [a], "name": "S", "instance": "instance_here"});
    hand.desk.go(|cx| cx.invoke_with("symbol.create", make));
    hand.twice([260.0, 190.0]);
    let symbol = query::symbols(&hand.desk.stage, &hand.desk.drawing)[0].clone();
    let alone = hand.desk.state.lock().isolated(&hand.desk.stage).unwrap();
    assert_eq!((&alone.path, alone.at), (&symbol, [260.0, 190.0]));
    hand.click([260.0, 190.0], NONE);
    assert_eq!(hand.selected(), "A");
    hand.drag([260.0, 190.0], [270.0, 230.0], ALT);
    assert_eq!(query::artwork(&hand.desk.stage, &symbol).len(), 2);
    assert_eq!(hand.selected(), "A");
    // New things are in the symbol, too; beside all of it it ends.
    hand.desk.state.lock().tool = Tool::Ellipse;
    hand.drag([400.0, 300.0], [420.0, 340.0], NONE);
    assert_eq!(query::artwork(&hand.desk.stage, &symbol).len(), 3);
    hand.desk.state.lock().tool = Tool::Selection;
    hand.twice([40.0, 40.0]);
    assert_eq!(hand.desk.state.lock().isolated(&hand.desk.stage), None);
}

/// A click on one object, then on another; each more goes in, too. Chosen again it begins anew.
#[test]
fn the_blend_tool_takes_one_object_after_another() {
    let mut hand = hand(Tool::Blend);
    let blend = |hand: &Hand| {
        let all = hand.desk.state.lock().selection(&hand.desk.stage);
        assert_eq!(all.len(), 1);
        let (_, objects) = bae_draw::blend::parts(&hand.desk.stage, &all[0]);
        objects.len()
    };
    hand.click([200.0, 160.0], NONE);
    assert_eq!(hand.selected(), "A");
    hand.click([30.0, 30.0], NONE);
    assert_eq!(
        hand.selected(),
        "A",
        "beside everything nothing comes of it"
    );
    hand.click([500.0, 200.0], NONE);
    assert_eq!(blend(&hand), 2);
    hand.click([760.0, 180.0], NONE);
    assert_eq!(blend(&hand), 3);
    hand.desk.go(|cx| crate::tools::choose(cx, "blend"));
    hand.click([750.0, 440.0], NONE);
    assert_eq!(hand.selected(), "Outer");
}

/// The right side of a grid is dragged: there are as many as there is room for.
#[test]
fn a_repeat_is_made_larger_by_its_handles() {
    use bae_draw::repeat::Repeat;
    let mut hand = hand(Tool::Selection);
    let art = hand.named("A");
    let new = json!({"objects": [art], "kind": "grid", "size": [160, 100], "prim": "grid"});
    hand.desk.go(|cx| cx.invoke_with("repeat.make", new));
    let art = hand.named("A").parent().unwrap();
    hand.desk.state.lock().select(vec![art.clone()]);
    let area = |hand: &Hand| match Repeat::of(&hand.desk.stage.prim(&art).unwrap()) {
        Some(Repeat::Grid { area, .. }) => [area.x0, area.y0, area.x1, area.y1],
        other => panic!("{other:?}"),
    };
    assert_eq!(area(&hand), [180.0, 140.0, 340.0, 240.0]);
    hand.drag([340.0, 190.0], [520.0, 190.0], NONE);
    assert_eq!(area(&hand), [180.0, 140.0, 520.0, 240.0]);
    // (One step, whatever was shown on the way.)
    hand.desk.undo();
    assert_eq!(area(&hand), [180.0, 140.0, 340.0, 240.0]);
    let mirror = json!({"objects": [art], "kind": "mirror", "at": [400, 190]});
    hand.desk.go(|cx| cx.invoke_with("repeat.set", mirror));
    hand.drag([400.0, 190.0], [380.0, 190.0], NONE);
    let is = Repeat::of(&hand.desk.stage.prim(&art).unwrap());
    let Some(Repeat::Mirror { through, .. }) = is else {
        panic!("{is:?}")
    };
    assert_eq!((through.x, through.y), (380.0, 190.0));
}

/// The brush goes over the right side of A and takes it along; nothing else is changed.
#[test]
fn a_warp_pushes_the_outline_that_the_brush_goes_over() {
    let mut hand = hand(Tool::Warp);
    let before = hand.of("B");
    hand.drag([330.0, 190.0], [370.0, 190.0], NONE);
    let a = hand.named("A");
    let to = place::in_drawing(&hand.desk.stage, &a.parent().unwrap());
    let is = place::bounds(&hand.desk.stage, &a, to).unwrap();
    assert!(is.x1 > 345.0 && is.x0 == 180.0, "{is:?}");
    assert_eq!(hand.of("B"), before);
    hand.desk.undo();
    assert_eq!(hand.of("A"), box_of([180.0, 140.0, 160.0, 100.0]));
    // Beside everything nothing comes of it.
    hand.drag([60.0, 600.0], [90.0, 600.0], NONE);
    // Alt and a drag: another size.
    hand.drag([600.0, 600.0], [620.0, 600.0], ALT);
    let state = hand.desk.state.lock();
    assert_eq!(
        state.tool_options.number("ai.tool.twirl", "width", 100.0),
        140.0
    );
}

/// What the blob brush draws over something of its color goes into that.
#[test]
fn a_blob_goes_into_what_has_its_color() {
    let mut hand = hand(Tool::BlobBrush);
    let red = [
        ("fill:kind".to_owned(), Value::Enum("color".into())),
        ("fill:color".to_owned(), Value::Color([1.0, 0.0, 0.0, 1.0])),
    ];
    hand.desk.state.lock().paint = red.into();
    let count = hand.count();
    hand.drag([60.0, 600.0], [160.0, 600.0], NONE);
    assert_eq!(hand.count(), count + 1);
    // From inside of A to the left.
    hand.drag([200.0, 200.0], [120.0, 200.0], NONE);
    assert_eq!(hand.count(), count + 1, "it is one with A");
    // Over B, which is blue.
    hand.drag([530.0, 200.0], [530.0, 340.0], NONE);
    assert_eq!(hand.count(), count + 2);
}

/// With Command a corner of the box goes its own way.
#[test]
fn a_corner_is_dragged_alone_with_the_free_transform_tool() {
    let mut hand = hand(Tool::FreeTransform);
    let a = hand.named("A");
    hand.desk.state.lock().select(vec![a]);
    let [left, top, wide, high] = [180.0, 140.0, 160.0, 100.0];
    hand.drag([left + wide, top], [400.0, 120.0], Modifiers::COMMAND);
    let wanted = vec![
        [left, top],
        [left, top + high],
        [left + wide, top + high],
        [400.0, 120.0],
    ];
    assert_eq!(hand.of("A"), wanted);
    hand.desk.undo();
    // Without it all of it is scaled.
    hand.drag([left + wide, top + high], [500.0, 340.0], NONE);
    assert_eq!(hand.of("A"), box_of([left, top, 320.0, 200.0]));
}

/// The widget of a corner is 14 points away from it on the screen, on the way to the middle of its
/// circle: dragged with the selection tool all four corners of a live rectangle get round, with the
/// direct selection tool those of a path that are selected.
#[test]
fn a_corner_is_dragged_round() {
    let mut hand = hand(Tool::Selection);
    let art = hand.desk.objects[6].clone();
    hand.desk.state.lock().select(vec![art.clone()]);
    let to = place::in_drawing(&hand.desk.stage, &art);
    let view = hand.desk.stage.prim(&art).unwrap();
    let corner = bae_draw::corners::of_rectangle(&view).unwrap()[0];
    let own = |far: f64| {
        let p = to * (corner.at + corner.inward().0 * far);
        [p.x, p.y]
    };
    hand.drag(own(14.0), own(24.0), NONE);
    let radius = |hand: &Hand, n: usize| {
        let view = hand.desk.stage.prim(&art).unwrap();
        let attr = format!("shape:corner_{n}");
        view.value(&attr).and_then(Value::as_f64).unwrap_or(0.0)
    };
    let wanted = 10.0 / 2f64.sqrt();
    for n in 1..=4 {
        let is = radius(&hand, n);
        assert!(
            (is - wanted).abs() < 0.1 * wanted,
            "{n}: {is}, not {wanted}"
        );
    }
    hand.desk.undo();
    assert_eq!(radius(&hand, 1), 0.0);
}

/// The width tool: pulled away from a path its stroke is as wide there as the pointer is away, on
/// both sides; with Alt on one. Delete takes that place away again.
#[test]
fn a_stroke_is_pulled_wider() {
    use bae_draw::widths::Widths;
    let mut hand = hand(Tool::Width);
    let art = hand.desk.objects[3].clone();
    let widths = |hand: &Hand| {
        let view = hand.desk.stage.prim(&art).unwrap();
        Widths::of(view.value("stroke:profile")).map(|w| w.places().to_vec())
    };
    // The upper side of D, 180 to 340 at 390: its stroke is 2 wide, its way round 520.
    hand.drag([260.0, 390.0], [260.0, 380.0], NONE);
    let now = widths(&hand).unwrap();
    assert_eq!(now.len(), 3);
    let [part, left, right] = now[1];
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-3, "{a} {b}");
    near(part, 80.0 / 520.0);
    near(left, 10.0);
    near(right, 10.0);
    // One of its handles again, with Alt: that side alone.
    hand.drag([260.0, 380.0], [260.0, 385.0], ALT);
    let now = widths(&hand).unwrap();
    near(now[1][1], 5.0);
    near(now[1][2], 10.0);
    // On the path it goes along.
    hand.drag([260.0, 390.0], [300.0, 390.0], NONE);
    near(widths(&hand).unwrap()[1][0], 120.0 / 520.0);
    let act = |cx: &mut bae_ui::PanelContext<'_>| crate::objects::act("draw.clear", cx);
    assert!(hand.desk.go(act));
    assert_eq!(widths(&hand), None);
}

/// The curvature tool: four clicks and one on the first are a circle, as near as four pieces come
/// to one. A point is dragged, two clicks make a corner of it, a click on the curve is one more.
#[test]
fn a_curve_goes_through_what_is_clicked() {
    use bae_vector::kurbo::{ParamCurve as _, Point};
    let mut hand = hand(Tool::Curvature);
    let count = hand.count();
    let points = [
        [960.0, 560.0],
        [900.0, 620.0],
        [840.0, 560.0],
        [900.0, 500.0],
    ];
    for at in points {
        hand.click(at, NONE);
    }
    assert_eq!(hand.count(), count + 1);
    let all = hand.desk.state.lock().selection(&hand.desk.stage);
    let [path] = all.as_slice() else {
        panic!("{all:?}")
    };
    let path = path.clone();
    let outline = |hand: &Hand| shape::outline(&hand.desk.stage.prim(&path).unwrap()).unwrap();
    assert!(!outline(&hand).contours[0].closed);
    hand.click(points[0], NONE);
    let now = outline(&hand);
    assert!(now.contours[0].closed && now.contours[0].anchors.len() == 4);
    let to = place::in_drawing(&hand.desk.stage, &path);
    let seen = to * place::bez_path(&now);
    for segment in seen.segments() {
        for t in [0.25, 0.5, 0.75] {
            let far = segment.eval(t).distance(Point::new(900.0, 560.0));
            assert!((far - 60.0).abs() < 0.5, "{far}");
        }
    }
    // One of them elsewhere: the same number of points.
    hand.drag(points[3], [900.0, 470.0], NONE);
    let anchors = hand.anchors(&path);
    assert!(
        anchors.contains(&[900.0, 470.0]) && anchors.len() == 4,
        "{anchors:?}"
    );
    hand.desk.undo();
    // One more, where the curve is.
    let at = 60.0 * 0.5_f64.sqrt();
    hand.click([900.0 + at, 560.0 + at], NONE);
    assert_eq!(hand.anchors(&path).len(), 5);
    let key = |cx: &mut bae_ui::PanelContext<'_>| crate::objects::act("draw.clear", cx);
    assert!(hand.desk.go(key));
    assert_eq!(hand.anchors(&path).len(), 4);
    let smooth = |hand: &Hand| {
        let all = outline(hand);
        all.contours[0].anchors.iter().filter(|a| a.smooth).count()
    };
    assert_eq!(smooth(&hand), 4);
    hand.twice(points[1]);
    assert_eq!(smooth(&hand), 3);
    hand.twice(points[1]);
    assert_eq!(smooth(&hand), 4);
    // What is clicked now is another one.
    hand.click([100.0, 600.0], NONE);
    assert_eq!(hand.count(), count + 2);
}

/// The reshape tool: a line is pulled at a point of its own, its ends stay; one step to undo.
#[test]
fn a_line_is_pulled_and_its_ends_stay() {
    let mut hand = hand(Tool::Reshape);
    let line = json!({"within": query::layers(&hand.desk.stage, &hand.desk.drawing)[0],
        "objects": [{"kind": "path", "name": "Line",
            "outline": [{"anchors": [[100.0, 600.0], [200.0, 600.0], [300.0, 600.0]]}],
            "set": {"stroke:kind": Value::Enum("color".into()), "stroke:width": Value::Float(1.0)}}]});
    hand.desk.go(|cx| cx.invoke_with("art.create", line));
    hand.frame(Vec::new());
    let before = hand.of("Line");
    // It is not selected: pressed on, it is.
    hand.drag([200.0, 600.0], [200.0, 640.0], NONE);
    assert_eq!(hand.selected(), "Line");
    assert_eq!(
        hand.of("Line"),
        [[100.0, 600.0], [200.0, 640.0], [300.0, 600.0]]
    );
    hand.desk.undo();
    assert_eq!(hand.of("Line"), before);
    // Between two anchors there is one more, and the next one goes along half the way.
    hand.drag([150.0, 600.0], [150.0, 630.0], NONE);
    let now = hand.of("Line");
    assert_eq!(now.len(), 4);
    assert_eq!([now[1], now[2]], [[150.0, 630.0], [200.0, 620.0]]);
}

/// The live paint bucket: what is selected becomes a group with the first click and is painted
/// there; then each area is painted by itself, several with one drag.
#[test]
fn areas_are_painted_with_a_bucket() {
    use bae_draw::live_paint;
    let mut hand = hand(Tool::LivePaint);
    let [a, b] = ["A", "B"].map(|name| hand.named(name));
    // B over A: two areas and what they have in common.
    let by = json!({"objects": [b], "by": [-220.0, 40.0]});
    hand.desk.go(|cx| cx.invoke_with("art.transform", by));
    let green = Value::Color([0.0, 1.0, 0.0, 1.0]);
    {
        let mut state = hand.desk.state.lock();
        state.select(vec![a, b]);
        state
            .paint
            .insert("fill:kind".into(), Value::Enum("color".into()));
        state.paint.insert("fill:color".into(), green.clone());
    }
    hand.frame(Vec::new());
    let count = hand.count();
    // Where only A is.
    hand.click([200.0, 160.0], NONE);
    hand.frame(Vec::new());
    hand.frame(Vec::new());
    assert_eq!(hand.count(), count - 1);
    let all = hand.desk.state.lock().selection(&hand.desk.stage);
    let [group] = all.as_slice() else {
        panic!("{all:?}")
    };
    let group = group.clone();
    let greens = |hand: &Hand| {
        let stage = &hand.desk.stage;
        let all = live_paint::painted(stage, &group).into_iter();
        let is = |paint: &PrimPath| stage.prim(paint).unwrap().value("fill:color") == Some(&green);
        all.filter(|(_, paint)| is(paint)).count()
    };
    assert_eq!(live_paint::painted(&hand.desk.stage, &group).len(), 3);
    assert_eq!(greens(&hand), 1);
    // Over the two others.
    hand.drag([300.0, 200.0], [320.0, 300.0], NONE);
    assert_eq!(greens(&hand), 3);
    hand.desk.undo();
    assert_eq!(greens(&hand), 1);
}
