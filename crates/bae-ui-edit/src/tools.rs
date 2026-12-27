//! The Tools panel. The pictures are drawn here: what each tool does to two clips at a cut.

use bae_ui::theme::color as colors;
use bae_ui::{Icon, Panel, PanelContext, TabInfo, icons, tr};
use egui::{Color32, Painter, Rect, Sense, Stroke, Ui, pos2, vec2};

use crate::actions;
use crate::session::{SharedEdit, Tool};

/// A tool's plate, and from one to the next.
const CELL: f32 = 24.67;
const NEXT: f32 = 32.0;

/// Left of the first where there is a row of them.
const SIDE: f32 = 13.33;

pub(crate) struct ToolsPanel(SharedEdit);

impl ToolsPanel {
    pub fn new(session: SharedEdit) -> Self {
        ToolsPanel(session)
    }
}

impl Panel for ToolsPanel {
    fn tab(&self, cx: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(tr(cx.kind_title)).bare()
    }

    fn ui(&mut self, ui: &mut Ui, _cx: &mut PanelContext<'_>) {
        let whole = ui.available_rect_before_wrap();
        let mut session = self.0.lock();
        let tools = session.habits.tools;
        // A column in the middle; wider they lie in rows from the left.
        let across = (((whole.width() - 2.0 * SIDE + NEXT - CELL) / NEXT) as usize).max(1);
        let left = match across {
            1 => whole.center().x - CELL / 2.0,
            _ => whole.left() + SIDE,
        };
        for (i, (tool, title)) in tools.iter().enumerate() {
            let (row, column) = (i / across, i % across);
            let at = pos2(left + NEXT * column as f32, whole.top() + NEXT * row as f32);
            let rect = Rect::from_min_size(at, vec2(CELL, CELL));
            let r = ui.interact(rect, ui.id().with(("tool", i)), Sense::click());
            let on = session.tool == *tool;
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
            picture(ui.painter(), rect.shrink(3.5), *tool, color);
            if r.on_hover_text(title).clicked() {
                session.tool = *tool;
            }
        }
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
