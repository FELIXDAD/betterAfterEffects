//! The Tools panel. The pictures are drawn here: what each tool does to two clips at a cut.

use bae_ui::theme::color as colors;
use bae_ui::{Icon, Panel, PanelContext, icons, tr};
use egui::{Color32, Painter, Rect, Sense, Stroke, Ui, pos2, vec2};

use crate::actions;
use crate::session::{SharedEdit, Tool};

const CELL: f32 = 30.0;

pub(crate) struct ToolsPanel(SharedEdit);

impl ToolsPanel {
    pub fn new(session: SharedEdit) -> Self {
        ToolsPanel(session)
    }
}

impl Panel for ToolsPanel {
    fn ui(&mut self, ui: &mut Ui, _cx: &mut PanelContext<'_>) {
        ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
        ui.horizontal_wrapped(|ui| {
            let mut session = self.0.lock();
            let tools = session.habits.tools;
            for (tool, title) in tools {
                let tool = *tool;
                let (rect, r) = ui.allocate_exact_size(vec2(CELL, CELL), Sense::click());
                let on = session.tool == tool;
                let title = tr(title);
                r.widget_info(|| {
                    egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, on, title)
                });
                let back = match (on, r.hovered()) {
                    (true, _) => colors::TOOL_SELECTED,
                    (false, true) => colors::HOVER,
                    _ => Color32::TRANSPARENT,
                };
                ui.painter().rect_filled(rect, 3.0, back);
                let color = if on { colors::ON_ACCENT } else { colors::ICON };
                picture(ui.painter(), rect.shrink(6.0), tool, color);
                if r.on_hover_text(title).clicked() {
                    session.tool = tool;
                }
            }
        });
    }

    fn on_action(&mut self, action: &bae_ui::Invocation, cx: &mut PanelContext<'_>) -> bool {
        actions::run(&self.0, action, cx)
    }
}

fn picture(p: &Painter, r: Rect, tool: Tool, color: Color32) {
    let line = Stroke::new(1.5, color);
    let at = |x: f32, y: f32| pos2(r.left() + r.width() * x, r.top() + r.height() * y);
    let go = |points: &[(f32, f32)]| {
        for pair in points.windows(2) {
            p.line_segment([at(pair[0].0, pair[0].1), at(pair[1].0, pair[1].1)], line);
        }
    };
    let arrow = |x: f32, y: f32, by: f32| {
        go(&[(x - by, y), (x, y)]);
        go(&[(x - by * 0.5, y - 0.18), (x, y), (x - by * 0.5, y + 0.18)]);
    };
    let bar = |from: f32, to: f32| {
        let rect = Rect::from_min_max(at(from, 0.3), at(to, 0.7));
        p.rect_stroke(rect, 0.0, line, egui::StrokeKind::Inside);
    };
    match tool {
        Tool::Selection => icons::paint(p, r, Icon::Selection, color),
        Tool::Hand => icons::paint(p, r, Icon::Hand, color),
        Tool::Zoom => icons::paint(p, r, Icon::Zoom, color),
        Tool::TrackForward => {
            arrow(0.45, 0.5, 0.4);
            arrow(1.0, 0.5, 0.4);
        }
        Tool::TrackBackward => {
            arrow(0.55, 0.5, -0.4);
            arrow(0.0, 0.5, -0.4);
        }
        // One side of the cut moves, or both.
        Tool::Ripple => {
            go(&[(0.5, 0.0), (0.5, 1.0)]);
            arrow(1.0, 0.5, 0.4);
        }
        Tool::Roll => {
            go(&[(0.5, 0.0), (0.5, 1.0)]);
            arrow(1.0, 0.5, 0.35);
            arrow(0.0, 0.5, -0.35);
        }
        Tool::Razor => {
            go(&[
                (0.15, 0.85),
                (0.6, 0.4),
                (0.8, 0.6),
                (0.35, 1.0),
                (0.15, 0.85),
            ]);
            go(&[(0.6, 0.4), (0.9, 0.1)]);
        }
        // What is in the clip moves, or the clip between its neighbours.
        Tool::Slip => {
            go(&[(0.0, 0.0), (0.0, 1.0)]);
            go(&[(1.0, 0.0), (1.0, 1.0)]);
            arrow(0.85, 0.5, 0.3);
            arrow(0.15, 0.5, -0.3);
        }
        Tool::Slide => {
            bar(0.3, 0.7);
            arrow(1.0, 0.5, 0.2);
            arrow(0.0, 0.5, -0.2);
        }
    }
}
