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
    fn frame(&mut self, events: Vec<Event>) {
        let Look { b, panel } = self;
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
                modifiers: Modifiers::NONE,
            },
        ]);
    }

    fn click(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.button(at, true);
        self.button(at, false);
        self.frame(Vec::new());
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
        assert_eq!(session.layer.as_ref(), Some(&layer));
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
    // (Long enough after that it is no double click with it.)
    for _ in 0..60 {
        l.frame(Vec::new());
    }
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
