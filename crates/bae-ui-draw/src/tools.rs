//! The Tools panel, and which of its tools is in use.
// Covers in part: `ai:menu/Adobe Advanced Toolbar Menu`: only the selection, hand and zoom tools do something, the basic toolbar and toolbars of one's own are missing

use bae_model::{PrimPath, Value};
use bae_ui::theme::color;
use bae_ui::{Binding, PanelContext, PanelSpawn, tr};
use bae_ui_panels::table::{Is, Part, Side, Step, Value as Shown, Window, tool_keys};
use egui::{Color32, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, vec2};
use serde_json::json;

use crate::state::{self, SharedDraw};

/// The action of the tools' keys: `{"id": …}`.
pub const CHOOSE: &str = "draw.tool";
/// The panel.
pub const TOOLS: &str = "ai.tools";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Selection,
    // Covers in part: `ai:tool/Adobe Scroll Tool`: not compared with Illustrator in a window yet
    Hand,
    // Covers in part: `ai:tool/Adobe Zoom Tool`: not compared with Illustrator in a window yet, no frame around what is to be seen
    Zoom,
}

impl Tool {
    /// By its name in the table. `None`: it is still to be made.
    pub fn of(id: &str) -> Option<Self> {
        Some(match id {
            "selection" => Tool::Selection,
            "hand" => Tool::Hand,
            "zoom" => Tool::Zoom,
            _ => return None,
        })
    }
}

pub fn keys(window: &Window) -> Vec<Binding> {
    tool_keys(window, CHOOSE)
}

/// A key was pressed.
pub fn choose(cx: &mut PanelContext<'_>, id: &str) {
    match Tool::of(id) {
        Some(tool) => state::of(cx.resources).lock().tool = tool,
        None => cx.notice(tr("Not done yet")),
    }
}

pub struct Tools(SharedDraw);

impl Tools {
    pub fn new(spawn: &PanelSpawn<'_>) -> Self {
        Tools(state::of(spawn.resources))
    }
}

impl Side for Tools {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        match Tool::of(control.id) {
            Some(tool) => Is::Now(Shown::On(self.0.lock().tool == tool)),
            None => Is::NotDone,
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Shown, _: Step) {}

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        cx.invoke_with(CHOOSE, json!({"id": control.id}));
    }

    /// What the first of the selected objects is painted with.
    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, part: &Part) -> bool {
        let first = self.0.lock().selection(cx.stage).into_iter().next();
        let [fill, stroke] = match first {
            Some(first) => ["fill", "stroke"].map(|item| paint_of(cx, &first, item)),
            None => [Some(Color32::WHITE), Some(Color32::BLACK)],
        };
        let size = vec2(44.0, 44.0);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let back = Rect::from_min_size(rect.min + vec2(17.0, 17.0), Vec2::splat(25.0));
        let front = Rect::from_min_size(rect.min + vec2(2.0, 2.0), Vec2::splat(25.0));
        let p = ui.painter();
        let edge = Stroke::new(1.0, color::ICON);
        let none = |rect: Rect| {
            p.rect_filled(rect, 0.0, Color32::WHITE);
            let line = Stroke::new(2.0, Color32::from_rgb(0xe0, 0x20, 0x20));
            p.line_segment([rect.left_bottom(), rect.right_top()], line);
        };
        match stroke {
            Some(stroke) => {
                p.rect_filled(back, 0.0, stroke);
                p.rect_filled(back.shrink(7.0), 0.0, color::PANEL);
            }
            None => none(back),
        }
        p.rect_stroke(back, 0.0, edge, StrokeKind::Inside);
        match fill {
            Some(fill) => _ = p.rect_filled(front, 0.0, fill),
            None => none(front),
        }
        p.rect_stroke(front, 0.0, edge, StrokeKind::Inside);
        response.on_hover_text(format!("{}\n{}", part.name.get(), tr("Not done yet")));
        true
    }
}

/// `None`: with nothing.
fn paint_of(cx: &PanelContext<'_>, art: &PrimPath, item: &str) -> Option<Color32> {
    let view = cx.stage.prim(art)?;
    let of = |what: &str| view.value(&bae_draw::look::attr(item, what));
    let kind = of("kind").and_then(Value::as_str).unwrap_or("none");
    match (kind, of("color")) {
        ("none", _) => None,
        (_, Some(Value::Color(c))) => {
            let [r, g, b] = [c[0], c[1], c[2]].map(|v| (v * 255.0).round() as u8);
            Some(Color32::from_rgb(r, g, b))
        }
        _ => Some(Color32::GRAY),
    }
}
