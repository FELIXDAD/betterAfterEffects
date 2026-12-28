//! What is taken, typed and drawn in the picture of the program monitor.

use bae_model::{PREVIEW, Value as Of};
use bae_ui::action::ids::REVERT_PREVIEW;
use egui::Key;

use super::*;
use crate::monitor::{Kit, MonitorPanel};

/// So large the picture is half as large as the sequence, 18 points from above.
const ROOM: egui::Vec2 = egui::vec2(960.0, 692.0);

fn at(x: f32, y: f32) -> Pos2 {
    pos2(x / 2.0, 18.0 + y / 2.0)
}

struct Look {
    b: Bench,
    panel: MonitorPanel,
}

impl Look {
    fn new() -> Self {
        // (How large shapes and text are.)
        bae_anim::set_source_bounds(bae_text::render::TextProvider::shared());
        let mut b = Bench::new();
        b.film(0.0, 8.0);
        let (program, _) = SharedEdit::both();
        b.session = program.clone();
        program.lock().sync(&b.stage);
        let mut app = bae_app::AppBuilder::new();
        let kit = Kit {
            sources: app.registry(),
            effects: app.registry(),
        };
        let panel = MonitorPanel::new(program.clone(), program, kit, None);
        Look { b, panel }
    }

    /// A frame of the monitor. What it asks for is done, but not what is only shown.
    fn frame(&mut self, mut events: Vec<Event>) {
        let Look { b, panel } = self;
        events.insert(0, Event::ModifiersChanged(b.keys));
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, ROOM)),
            events,
            ..Default::default()
        };
        let mut requests = PanelRequests::default();
        let ctx = b.ctx.clone();
        let mut output = ctx.run_ui(input, |ui| {
            let mut cx = PanelContext::new(
                &b.id,
                "Program",
                &b.stage,
                &b.author,
                &b.resources,
                &mut requests,
            );
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| panel.ui(ui, &mut cx));
        });
        output.textures_delta.clear();
        let is_shown = |i: &Invocation| i.id == REVERT_PREVIEW || i.params[PREVIEW] == json!(true);
        requests.invocations.retain(|i| !is_shown(i));
        b.apply(requests);
        b.session.lock().sync(&b.stage);
    }

    fn button(&mut self, at: Pos2, pressed: bool) {
        self.frame(vec![
            Event::PointerMoved(at),
            Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: self.b.keys,
            },
        ]);
    }

    fn click(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.button(at, true);
        self.button(at, false);
        self.frame(Vec::new());
    }

    /// (Long enough that the next click is no double click with the last.)
    fn wait(&mut self) {
        for _ in 0..60 {
            self.frame(Vec::new());
        }
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.frame(vec![Event::PointerMoved(from)]);
        self.button(from, true);
        self.frame(vec![Event::PointerMoved(from + (to - from) / 2.0)]);
        self.frame(vec![Event::PointerMoved(to)]);
        self.button(to, false);
        self.frame(Vec::new());
    }

    fn value(&self, prim: &PrimPath, attr: &str) -> Option<Of> {
        self.b.stage.prim(prim)?.value(attr).cloned()
    }

    /// A red rectangle at 100, 100, 400 wide and 200 high: its clip and its layer.
    fn rectangle(&mut self) -> (PrimPath, PrimPath) {
        let sequence = self.b.timeline().sequence.path.clone();
        let place = [100.0, 100.0, 400.0, 200.0];
        let new = json!({"sequence": sequence, "at": s(0.0), "place": place});
        let made = self.b.run("graphic.add_shape", new);
        let path = |key: &str| PrimPath::new(made[key].as_str().unwrap()).unwrap();
        self.b.session.lock().sync(&self.b.stage);
        (path("clip"), path("layer"))
    }
}

#[test]
fn a_shape_is_taken_moved_and_scaled() {
    let mut l = Look::new();
    let (clip, layer) = l.rectangle();
    l.frame(Vec::new());
    l.click(at(300.0, 200.0));
    {
        let session = l.b.session.lock();
        assert!(session.selected.contains(&clip), "{:?}", session.selected);
        assert_eq!(session.layers, [layer.clone()]);
    }
    l.drag(at(300.0, 200.0), at(400.0, 260.0));
    let position = l.value(&layer, "transform:position");
    assert_eq!(position, Some(Of::Vec3([400.0, 260.0, 0.0])));
    // Its lower right corner twice as far from its middle.
    l.drag(at(600.0, 360.0), at(800.0, 460.0));
    let Some(Of::Vec3([x, y, _])) = l.value(&layer, "transform:scale") else {
        panic!("not scaled");
    };
    assert!(
        (x - 200.0).abs() < 1.0 && (y - 200.0).abs() < 1.0,
        "{x} {y}"
    );
    // A click beside it leaves it, and what it lies on is not moved with one drag.
    l.b.said.clear();
    l.drag(at(1700.0, 1000.0), at(1500.0, 900.0));
    assert!(l.b.said.is_empty(), "{:?}", l.b.said);
}

/// A film has a frame around it once it was double-clicked.
#[test]
fn a_film_is_taken_with_a_double_click() {
    let mut l = Look::new();
    let film = l.b.timeline().tracks[0].clips()[0].path.clone();
    l.frame(Vec::new());
    let middle = at(960.0, 540.0);
    l.click(middle);
    assert_eq!(l.b.session.lock().handled, None);
    l.wait();
    l.click(middle);
    l.click(middle);
    assert_eq!(l.b.session.lock().handled.as_ref(), Some(&film));
    l.drag(middle, at(1060.0, 540.0));
    let position = l.value(&film, "transform:position");
    assert_eq!(position, Some(Of::Vec2([1060.0, 540.0])));
}

#[test]
fn shapes_and_text_where_the_pointer_is() {
    let mut l = Look::new();
    l.b.session.lock().tool = Tool::Ellipse;
    l.frame(Vec::new());
    l.drag(at(200.0, 200.0), at(600.0, 400.0));
    assert_eq!(l.b.said, ["graphic.add_shape"]);
    let ellipse = l.b.stage.prims_of(&bae_model::PrimType::ELLIPSE)[0].clone();
    assert_eq!(l.value(&ellipse, "size"), Some(Of::Vec2([400.0, 200.0])));
    // (Its clip is selected: a text goes into the same graphic.)
    assert_eq!(l.b.picture()[1], "V2 0-5@0");

    l.b.session.lock().tool = Tool::Type;
    l.b.said.clear();
    l.click(at(300.0, 900.0));
    l.frame(vec![Event::Text("Hi".into())]);
    assert!(l.b.said.is_empty(), "{:?}", l.b.said);
    l.frame(vec![Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    assert_eq!(l.b.said, ["graphic.add_text"]);
    let comp = l.b.stage.prims_of(&bae_model::PrimType::COMP)[0].clone();
    let texts = bae_motion::graphics::texts(&l.b.stage, &comp);
    assert_eq!(texts.len(), 1);
    assert_eq!(texts[0].1, "Hi");
    let position = l.value(&texts[0].0, "transform:position");
    assert_eq!(position, Some(Of::Vec3([300.0, 900.0, 0.0])));
    assert_eq!(l.b.session.lock().tool, Tool::Selection);
}

/// Two layers of a graphic: selected together, moved together, put beside each other and over
/// each other.
#[test]
fn layers_are_arranged() {
    let mut l = Look::new();
    let (clip, first) = l.rectangle();
    let sequence = l.b.timeline().sequence.path.clone();
    let place = [800.0, 500.0, 200.0, 100.0];
    let new = json!({"sequence": sequence, "at": s(0.0), "clip": clip, "place": place});
    let made = l.b.run("graphic.add_shape", new);
    let second = PrimPath::new(made["layer"].as_str().unwrap()).unwrap();
    let comp =
        l.b.timeline()
            .clip(&clip)
            .unwrap()
            .1
            .source
            .clone()
            .unwrap();
    l.b.session.lock().sync(&l.b.stage);
    l.frame(Vec::new());
    l.click(at(300.0, 200.0));
    l.wait();
    l.b.keys = Modifiers::SHIFT;
    l.click(at(900.0, 550.0));
    l.b.keys = Modifiers::NONE;
    let both = [first.clone(), second.clone()];
    assert_eq!(l.b.session.lock().layers, both);
    let across = |l: &Look| {
        both.clone()
            .map(|layer| match l.value(&layer, "transform:position") {
                Some(Of::Vec3([x, _, _])) => x,
                other => panic!("{other:?}"),
            })
    };
    assert_eq!(across(&l), [300.0, 900.0]);
    l.b.said.clear();
    l.drag(at(900.0, 550.0), at(950.0, 550.0));
    assert_eq!(l.b.said, ["attr.set_many"]);
    assert_eq!(across(&l), [350.0, 950.0]);

    // Without a word two are aligned to each other: from 150 on is the first.
    let align = |l: &mut Look, to: &str, edge: &str| {
        let params = json!({"what": "align", "to": to, "edge": edge});
        l.b.action("edit.arrange", params);
        across(l)
    };
    assert_eq!(align(&mut l, "", "left"), [350.0, 250.0]);
    assert_eq!(align(&mut l, "frame", "right"), [1720.0, 1820.0]);
    // Together they reach from 1520 to 1920.
    assert_eq!(align(&mut l, "group", "center"), [960.0, 1060.0]);
    // (There is nothing between two of them.)
    l.b.action(
        "edit.arrange",
        json!({"what": "distribute", "edge": "center"}),
    );
    assert_eq!(across(&l), [960.0, 1060.0]);

    // What is new is above what is there.
    let order = |l: &Look| {
        let folder = bae_motion::query::layers_folder(&comp);
        l.b.stage.children(&folder).iter().position(|p| *p == first)
    };
    assert_eq!(order(&l), Some(1));
    l.b.session.lock().layers = vec![first.clone()];
    l.b.action("edit.arrange", json!({"what": "order", "to": "front"}));
    assert_eq!(order(&l), Some(0));
    l.b.action("edit.arrange", json!({"what": "order", "to": "backward"}));
    assert_eq!(order(&l), Some(1));
    for (to, now) in [
        ("next", &second),
        ("previous", &first),
        ("previous", &second),
    ] {
        l.b.action("edit.arrange", json!({"what": "layer", "to": to}));
        assert_eq!(l.b.session.lock().layers, [now.clone()], "{to}");
    }
}

/// How large the picture is and which part of it is seen, its guides and what sticks to them.
#[test]
fn how_a_monitor_shows_it() {
    use bae_ui_panels::guides::{Guide, guides_of};

    let mut l = Look::new();
    let (_, layer) = l.rectangle();
    l.frame(Vec::new());
    // It fits at half its size. What is under the pointer stays there.
    l.b.session.lock().tool = Tool::Zoom;
    l.click(at(300.0, 200.0));
    {
        let show = l.b.session.lock().show.clone();
        assert_eq!(show.zoom, 75);
        assert!((show.off.x + 220.0).abs() < 0.1, "{:?}", show.off);
    }
    // No further than to its edge.
    l.b.session.lock().tool = Tool::Hand;
    l.drag(at(600.0, 600.0), at(1000.0, 600.0));
    let off = l.b.session.lock().show.off;
    assert!((off.x + 320.0).abs() < 0.1, "{off:?}");
    l.b.action("monitor.zoom", json!({"to": 0}));
    l.b.session.lock().tool = Tool::Selection;

    let new = json!({"position": 25, "unit": "percent", "from": "left"});
    l.b.action("monitor.add_guide", new);
    let sequence = l.b.timeline().sequence.path.clone();
    let guide = Guide {
        vertical: true,
        at: 480.0,
    };
    assert_eq!(guides_of(&l.b.stage, &sequence), [guide]);
    // Its right edge is 4 pixels from it: it goes there.
    l.b.action("monitor.show", json!({"to": 32}));
    l.wait();
    l.drag(at(300.0, 200.0), at(284.0, 200.0));
    let position = l.value(&layer, "transform:position");
    assert_eq!(position, Some(Of::Vec3([280.0, 200.0, 0.0])));
    l.b.action("monitor.clear_guides", Value::Null);
    assert!(guides_of(&l.b.stage, &sequence).is_empty());
}

/// Another time of it beside the one at the playhead.
#[test]
fn two_times_beside_each_other() {
    let mut l = Look::new();
    let is = |l: &Look, id: &str| l.b.session.lock().is_on(id, &Value::Null);
    assert_eq!(is(&l, "edit.compare"), Some(false));
    l.b.action("edit.compare", Value::Null);
    assert_eq!(is(&l, "edit.compare"), Some(true));
    l.frame(Vec::new());
    // The slider is under the left picture, a quarter of the way.
    l.click(pos2(124.0, 411.7));
    let compare = l.b.session.lock().compare.unwrap();
    assert_eq!(compare.at, s(2.0));
    assert_eq!(l.b.session.lock().playhead(), s(0.0));
    // The next cut is where the film ends, and that is no picture any more.
    l.b.action("edit.compare", json!({"what": "vertical"}));
    l.frame(Vec::new());
    l.b.action("monitor.channel", json!({"to": 4}));
    assert_eq!(is(&l, "edit.compare"), Some(false));
    let alpha =
        l.b.session
            .lock()
            .is_on("monitor.channel", &json!({"to": 4}));
    assert_eq!(alpha, Some(true));
}

/// A mask is drawn on the clip that is selected, and then its vertices are moved, there is one
/// more, and one less.
#[test]
fn masks_are_drawn_and_changed() {
    let mut l = Look::new();
    for (attr, n) in [("width", 1920), ("height", 1080)] {
        let value = json!({"type": "int", "value": n});
        l.b.run(
            "attr.set",
            json!({"path": "/film", "attr": attr, "value": value}),
        );
    }
    let film = l.b.timeline().tracks[0].clips()[0].path.clone();
    {
        let mut session = l.b.session.lock();
        session.sync(&l.b.stage);
        session.select(&film, false, false);
        session.tool = Tool::RectangleMask;
    }
    l.frame(Vec::new());
    l.b.said.clear();
    l.drag(at(400.0, 300.0), at(800.0, 500.0));
    assert_eq!(l.b.said, ["mask.create"]);
    let mask = l.b.session.lock().effects.clone();
    let [mask] = &mask[..] else {
        panic!("{mask:?}");
    };
    assert_eq!(l.b.session.lock().tool, Tool::Selection);
    let path = |l: &Look| match l.value(mask, "path") {
        Some(Of::Bezier(path)) => path.vertices.clone(),
        other => panic!("{other:?}"),
    };
    let is = |own: [f64; 2], x: f64, y: f64| {
        let near = (own[0] - x).abs() < 0.01 && (own[1] - y).abs() < 0.01;
        assert!(near, "{own:?}, not {x} {y}");
    };
    is(path(&l)[0], 400.0, 300.0);
    is(path(&l)[2], 800.0, 500.0);

    l.wait();
    l.drag(at(400.0, 300.0), at(300.0, 250.0));
    is(path(&l)[0], 300.0, 250.0);
    is(path(&l)[2], 800.0, 500.0);
    // From the inside all of it goes along; the clip under it stays.
    l.drag(at(600.0, 400.0), at(650.0, 420.0));
    is(path(&l)[0], 350.0, 270.0);
    is(path(&l)[2], 850.0, 520.0);
    assert_eq!(l.value(&film, "transform:position"), None);
    // On its upper edge there is another vertex, which goes again with Ctrl.
    l.wait();
    l.click(at(600.0, 295.0));
    assert_eq!(path(&l).len(), 5);
    is(path(&l)[1], 600.0, 295.0);
    l.wait();
    l.b.keys = Modifiers::COMMAND;
    l.click(at(600.0, 295.0));
    assert_eq!(path(&l).len(), 4);
}
