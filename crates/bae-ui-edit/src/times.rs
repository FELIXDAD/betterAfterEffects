//! The Timecode panel: where the playhead is, how long the sequence and the marked part are, as
//! large as there is room for. How it is laid out was measured
//! (`docs/reference/pr/interaction/timecode.md`).

use bae_model::Time;
use bae_ui::theme::{self, color as colors};
use bae_ui::{Invocation, Panel, PanelContext, tr};
use egui::{Align, Align2, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};

use crate::actions;
use crate::session::SharedEdit;
use crate::timecode::{field, timecode};
use crate::windows::{self, State};

/// Beside the numbers; from the name of a row to them, and from them to the next row.
const LEFT: f32 = 14.7;
const RIGHT: f32 = 14.0;
const NAME: f32 = 37.0;
const REST: f32 = 30.7;

pub(crate) struct TimesPanel(SharedEdit);

impl TimesPanel {
    pub fn new(session: SharedEdit) -> Self {
        TimesPanel(session)
    }
}

impl Panel for TimesPanel {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let shared = self.0.clone();
        let mut session = shared.lock();
        session.tick(cx.stage, cx.resources, ui.ctx());
        let whole = ui.available_rect_before_wrap();
        ui.painter().rect_filled(whole, 0.0, colors::PANEL);
        let Some(t) = session.timeline().cloned() else {
            return;
        };
        let back = ui.interact(whole, ui.id().with("menu"), Sense::click());
        let habits = session.habits;
        let state = |_: &str, _: &serde_json::Value| State::default();
        let shown = egui::Popup::context_menu(&back)
            .show(|ui| windows::menu(ui, cx, (habits, "times"), &state));
        if let Some(done) = shown.and_then(|r| r.inner) {
            cx.invoke_with(&done.id, done.params);
        }
        let rate = t.sequence.frame_rate;
        let marked = session.marked().map_or(Time::ZERO, |m| m.end - m.start);
        let area = egui::ScrollArea::vertical().auto_shrink(false);
        area.show(ui, |ui| {
            let wide = (ui.available_width() - LEFT - RIGHT).max(60.0);
            let font = fitting(ui, wide);
            let high = font.size;
            let row = NAME + 0.72 * high + REST;
            for (i, name) in ["Current Time", "Duration", "In to Out"].iter().enumerate() {
                let size = vec2(ui.available_width(), row);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let p = ui.painter();
                let at = pos2(rect.left() + LEFT, rect.top() + 16.0);
                p.text(
                    at,
                    Align2::LEFT_CENTER,
                    tr(name),
                    theme::body(),
                    colors::TEXT,
                );
                let middle = rect.top() + NAME + 0.36 * high;
                let place = Rect::from_x_y_ranges(
                    rect.left() + LEFT..=rect.left() + LEFT + wide,
                    middle - 0.6 * high..=middle + 0.6 * high,
                );
                let look = (font.clone(), colors::TEXT);
                if i == 0 {
                    let times = (session.playhead(), t.sequence.start_timecode);
                    let id = ui.id().with("now");
                    if let Some(to) = field(ui, id, (place, Align::Max), look, rate, times) {
                        session.go_to(to);
                    }
                } else {
                    let long = if i == 1 { t.duration() } else { marked };
                    let all = timecode(rate, long);
                    let short = all.trim_start_matches(['0', ':', ';']);
                    // (Seconds and frames are always said.)
                    let text = if short.len() < 4 { &all[6..] } else { short };
                    let at = place.right_center();
                    p.text(at, Align2::RIGHT_CENTER, text, look.0, look.1);
                }
                if i < 2 {
                    let line = Stroke::new(1.33, colors::ROW);
                    let x = rect.left() + LEFT..=rect.left() + LEFT + wide;
                    ui.painter().hline(x, rect.bottom() - 0.7, line);
                }
            }
        });
    }

    fn on_action(&mut self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        actions::run(&self.0, action, cx)
    }
}

/// So large that a whole timecode is `wide`.
fn fitting(ui: &Ui, wide: f32) -> FontId {
    let one = FontId::proportional(100.0);
    let text = "00:00:00:00".to_owned();
    let long = ui
        .painter()
        .layout_no_wrap(text, one, colors::TEXT)
        .size()
        .x;
    FontId::proportional((100.0 * wide / long.max(1.0)).clamp(12.0, 400.0))
}
