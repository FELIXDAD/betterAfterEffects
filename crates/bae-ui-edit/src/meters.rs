//! The Audio Meters panel: how loud left and right of the sequence are while it plays.

use bae_ui::theme::{self, color as colors};
use bae_ui::{Invocation, Panel, PanelContext};
use egui::{Align2, Color32, Rect, Stroke, Ui, pos2};

use crate::actions;
use crate::session::SharedEdit;

/// The lowest that is shown, in dB.
const LOW: f32 = -60.0;
/// How fast a bar falls, in dB a second, and how long its peak stays.
const FALLS: f32 = 26.0;
const STAYS: f64 = 1.5;

pub(crate) struct MetersPanel {
    session: SharedEdit,
    level: [f32; 2],
    /// The highest lately, and when that was.
    peak: [(f32, f64); 2],
}

impl MetersPanel {
    pub fn new(session: SharedEdit) -> Self {
        MetersPanel {
            session,
            level: [LOW; 2],
            peak: [(LOW, 0.0); 2],
        }
    }

    fn follow(&mut self, peaks: [f32; 2], now: f64, gone: f32) {
        for (i, peak) in peaks.into_iter().enumerate() {
            let db = (20.0 * peak.max(1e-6).log10()).max(LOW);
            self.level[i] = db.max(self.level[i] - FALLS * gone).max(LOW);
            let (top, since) = self.peak[i];
            if db >= top || now - since > STAYS {
                self.peak[i] = (db, now);
            }
        }
    }
}

impl Panel for MetersPanel {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let whole = ui.available_rect_before_wrap();
        let mut session = self.session.lock();
        session.tick(cx.stage, cx.resources, ui.ctx());
        let peaks = session.transport.peaks();
        let plays = session.plays().is_some();
        drop(session);
        let (now, gone) = ui.input(|i| (i.time, i.stable_dt.min(0.1)));
        self.follow(peaks, now, gone);
        if plays || self.level.iter().any(|l| *l > LOW) {
            ui.ctx().request_repaint();
        }
        let p = ui.painter_at(whole);
        p.rect_filled(whole, 0.0, colors::PANEL);
        let area = whole.shrink2(egui::vec2(6.0, 10.0));
        let y = |db: f32| area.bottom() - area.height() * (db - LOW) / -LOW;
        let wide = ((area.width() - 22.0) / 2.0).clamp(3.0, 12.0);
        for i in 0..2 {
            let left = area.left() + i as f32 * (wide + 2.0);
            let x = left..=left + wide;
            let groove = Rect::from_x_y_ranges(x.clone(), area.y_range());
            p.rect_filled(groove, 0.0, colors::FIELD);
            // Green, yellow from -18 on, red from -6 on.
            let mut from = LOW;
            for (to, color) in [
                (-18.0, Color32::from_rgb(0x2f, 0xa8, 0x4f)),
                (-6.0, Color32::from_rgb(0xd8, 0xc0, 0x3a)),
                (0.0, Color32::from_rgb(0xd8, 0x4a, 0x3a)),
            ] {
                let top = self.level[i].min(to);
                if top > from {
                    let part = Rect::from_x_y_ranges(x.clone(), y(top)..=y(from));
                    p.rect_filled(part, 0.0, color);
                }
                from = to;
            }
            let peak = self.peak[i].0.min(0.0);
            if peak > LOW {
                p.hline(x, y(peak), Stroke::new(1.0, colors::TEXT_STRONG));
            }
        }
        let left = area.left() + 2.0 * wide + 6.0;
        for db in (0..=54).step_by(6) {
            let at = pos2(left, y(-(db as f32)));
            let text = if db == 0 {
                "0".to_owned()
            } else {
                format!("-{db}")
            };
            p.text(
                at,
                Align2::LEFT_CENTER,
                text,
                theme::font(9.0),
                colors::TEXT_DIM,
            );
        }
    }

    fn on_action(&mut self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        actions::run(&self.session, action, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_rise_at_once_and_fall_slowly() {
        let mut m = MetersPanel::new(SharedEdit::default());
        m.follow([1.0, 0.5], 0.0, 0.016);
        assert!(m.level[0].abs() < 1e-3 && (m.level[1] + 6.02).abs() < 0.01);
        m.follow([0.0, 0.0], 0.5, 0.5);
        assert!((m.level[0] + FALLS / 2.0).abs() < 1e-3);
        assert!(m.peak[0].0.abs() < 1e-3, "the peak stays");
        m.follow([0.0, 0.0], 2.0, 9.0);
        assert_eq!((m.level[0], m.peak[0].0), (LOW, LOW));
    }
}
