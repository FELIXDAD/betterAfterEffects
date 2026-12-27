//! The pencil and the paintbrush: a line that is drawn is a path of smooth curves when it is let go
//! of.
// Covers in part: `ai:tool/Adobe Freehand Tool`: new paths, no changing of the selected one, no smoothing with Alt, its options are missing, not compared with Illustrator in a window yet
// Covers in part: `ai:tool/Adobe Brush Tool`: a plain stroke, no brush along it

use bae_draw::fit;
use bae_ui::PanelContext;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::Point;
use egui::{Color32, CursorIcon, Key, Pos2, Stroke, Ui};
use serde_json::json;

use crate::state::DrawState;
use crate::tools::Tool;

/// Points of the screen the curves may be beside what was drawn (the middle of Fidelity).
const NEAR: f64 = 2.0;
/// Closed, if the end is as near to the beginning as this (Illustrator's first setting), and more
/// than that was drawn.
const CLOSE: f64 = 15.0;
/// Shorter than this it is a click.
const FAR: f64 = 3.0;

#[derive(Debug, Default)]
pub struct Freehand {
    /// In the drawing.
    drawn: Vec<Point>,
}

impl Freehand {
    pub fn is_busy(&self) -> bool {
        !self.drawn.is_empty()
    }

    pub fn stop(&mut self) {
        self.drawn.clear();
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
        let (pressed, down, at, escape, way) = ui.input(|i| {
            let p = &i.pointer;
            // (All places it was at since the last frame, not only the last one.)
            let way = i.events.iter().filter_map(|e| match e {
                egui::Event::PointerMoved(at) => Some(*at),
                _ => None,
            });
            (
                p.primary_pressed(),
                p.primary_down(),
                p.interact_pos(),
                i.key_pressed(Key::Escape),
                way.collect::<Vec<Pos2>>(),
            )
        });
        if escape {
            return self.stop();
        }
        if !self.is_busy() {
            if pressed
                && response.contains_pointer()
                && let Some(at) = at
            {
                self.drawn.push(screen.point_at(at));
            }
            return;
        }
        let new = way.into_iter().chain(at).map(|at| screen.point_at(at));
        for at in new {
            if self.drawn.last() != Some(&at) {
                self.drawn.push(at);
            }
        }
        if down {
            let color = Color32::from_rgb(79, 128, 255);
            let points = self.drawn.iter().map(|p| screen.place_of(*p)).collect();
            let p = ui.painter().with_clip_rect(response.rect);
            p.add(egui::Shape::line(points, Stroke::new(1.0, color)));
            return;
        }
        let drawn = std::mem::take(&mut self.drawn);
        let long: f64 = drawn.windows(2).map(|p| p[0].distance(p[1])).sum();
        let Some(layer) = state.layer(cx.stage).filter(|_| long * screen.zoom > FAR) else {
            return;
        };
        let ends = drawn[0].distance(drawn[drawn.len() - 1]) * screen.zoom;
        let closed = ends <= CLOSE && long * screen.zoom > CLOSE * 3.0 && tool == Tool::Pencil;
        let contour = fit::along(&drawn, NEAR / screen.zoom, closed);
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
        set.retain(|attr, _| !attr.starts_with("fill:"));
        let kind = set.get("stroke:kind").and_then(|k| k.as_str());
        if kind.is_none_or(|k| k == "none") {
            use bae_model::Value;
            set.insert("stroke:kind".into(), Value::Enum("color".into()));
            let black = Value::Color([0.0, 0.0, 0.0, 1.0]);
            set.entry("stroke:color".into()).or_insert(black);
            set.entry("stroke:width".into())
                .or_insert(Value::Float(1.0));
        }
        let name = bae_draw::commands::new_name("path");
        let params = json!({
            "within": layer,
            "prims": [name],
            "objects": [{
                "kind": "path",
                "outline": [{"closed": contour.closed, "anchors": anchors}],
                "set": set,
            }],
        });
        state.select_after(cx.stage, vec![name]);
        cx.invoke_with("art.create", params);
    }
}
