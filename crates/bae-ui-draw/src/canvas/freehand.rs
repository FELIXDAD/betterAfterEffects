//! The pencil and the paintbrush: a line that is drawn is a path of smooth curves when it is let go
//! of.
// Covers in part: `ai:tool/Adobe Freehand Tool`: new paths, no changing of the selected one, no smoothing with Alt, of its options those of changing paths are missing, not compared with Illustrator in a window yet
// Covers in part: `ai:tool/Adobe Brush Tool`: with calligraphic and art brushes, no changing of the selected path, not compared with Illustrator in a window yet

use bae_draw::fit;
use bae_ui::PanelContext;
use bae_ui_panels::view::Screen;
use egui::{Color32, CursorIcon, Stroke, Ui};
use serde_json::json;

use super::way::{Goes, Way};
use crate::state::DrawState;
use crate::tool_options::{PAINTBRUSH, PENCIL, fidelity};
use crate::tools::Tool;

/// Closed, if the end is as near to the beginning as this (Illustrator's first setting), and more
/// than that was drawn.
const CLOSE: f64 = 15.0;
/// Shorter than this it is a click.
const FAR: f64 = 3.0;

#[derive(Debug, Default)]
pub struct Freehand {
    way: Way,
}

impl Freehand {
    pub fn is_busy(&self) -> bool {
        self.way.is_busy()
    }

    pub fn stop(&mut self) {
        self.way.stop();
    }

    /// One frame of the pointer over the canvas.
    pub fn pointer(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        response: &egui::Response,
        screen: Screen,
        tool: Tool,
        state: &mut DrawState,
    ) {
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        let drawn = match self.way.follow(ui, response, screen) {
            Goes::Nowhere => return,
            Goes::On => {
                let color = Color32::from_rgb(79, 128, 255);
                let points = self.way.points().iter();
                let points = points.map(|p| screen.place_of(*p)).collect();
                let p = ui.painter().with_clip_rect(response.rect);
                p.add(egui::Shape::line(points, Stroke::new(1.0, color)));
                return;
            }
            Goes::Done(drawn) => drawn,
        };
        let window = match tool {
            Tool::Pencil => PENCIL,
            _ => PAINTBRUSH,
        };
        let options = &state.tool_options;
        let is_on = |id: &str, usual: bool| options.is_on(window, id, usual);
        let (fills, keeps) = (is_on("fill_new", false), is_on("keep_selected", true));
        let within = match tool == Tool::Pencil && is_on("close", true) {
            true => options.number(window, "close_within", CLOSE),
            false => 0.0,
        };
        let near = fidelity(state, window);
        let long: f64 = drawn.windows(2).map(|p| p[0].distance(p[1])).sum();
        let Some(layer) = state.layer(cx.stage).filter(|_| long * screen.zoom > FAR) else {
            return;
        };
        let ends = drawn[0].distance(drawn[drawn.len() - 1]) * screen.zoom;
        let closed = ends <= within && long * screen.zoom > within * 3.0;
        let contour = fit::along(&drawn, near / screen.zoom, closed);
        let anchor = |a: &bae_model::outline::Anchor| {
            json!([
                a.at[0],
                a.at[1],
                a.into[0],
                a.into[1],
                a.out[0],
                a.out[1],
                u8::from(a.smooth)
            ])
        };
        let anchors: Vec<_> = contour.anchors.iter().map(anchor).collect();
        // (New lines have no fill, as Illustrator has it at first; without a stroke one is not seen.)
        let mut set = state.paint.clone();
        set.retain(|attr, _| fills || !attr.starts_with("fill:"));
        let kind = set.get("stroke:kind").and_then(|k| k.as_str());
        if kind.is_none_or(|k| k == "none") {
            use bae_model::Value;
            set.insert("stroke:kind".into(), Value::Enum("color".into()));
            let black = Value::Color([0.0, 0.0, 0.0, 1.0]);
            set.entry("stroke:color".into()).or_insert(black);
            set.entry("stroke:width".into())
                .or_insert(Value::Float(1.0));
        }
        if tool == Tool::Paintbrush
            && let Some(brush) = crate::brushes::current(cx.stage, state)
        {
            set.insert("stroke:brush".into(), bae_model::Value::PrimRef(brush));
        }
        let name = bae_draw::commands::new_name("path");
        let params = json!({
            "within": layer,
            "in_drawing": true,
            "prims": [name],
            "objects": [{
                "kind": "path",
                "outline": [{"closed": contour.closed, "anchors": anchors}],
                "set": set,
            }],
        });
        match keeps {
            true => state.select_after(cx.stage, vec![name]),
            false => state.select(Vec::new()),
        }
        cx.invoke_with("art.create", params);
    }
}
