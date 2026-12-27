//! The tools as a hand uses them: the pointer goes over a canvas where a point of the screen is
//! one of the drawing, without a graphics card. The drawing, the places and what comes of it are
//! those measured in Illustrator (docs/reference/ai/interaction: selection.md,
//! direct-selection.md, group-selection.md), without what snaps.

use bae_draw::units::Units;
use bae_draw::{NewArt, NewKind, place, query, shape};
use bae_model::{PrimPath, Value};
use bae_ui_panels::view::Screen;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Sense, pos2};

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
        let mut units = Units::default();
        units.follow(&self.desk.stage, &self.desk.drawing, &self.sources, None);
        let screen = Screen::new(Pos2::ZERO, 1.0);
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
    assert_eq!(hand.of("A"), box_of([272.0, 178.0, 160.0, 100.0]));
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
        ("E".into(), [528.0, 421.0])
    );
    assert_eq!(hand.corner("F"), [600.0, 390.0]);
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
    hand.drag([214.0, 169.0], [252.0, 223.0], NONE);
    assert_eq!(hand.of("A"), box_of([218.0, 194.0, 160.0, 100.0]));
    hand.desk.undo();
    hand.click([240.0, 199.0], NONE);
    hand.drag(first, [233.0, 179.0], NONE);
    assert_eq!(hand.of("A"), box_of([233.0, 179.0, 160.0, 100.0]));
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
