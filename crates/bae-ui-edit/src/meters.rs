//! The Audio Meters panel: how loud left and right of the sequence are while it plays. How it
//! is laid out was measured (`docs/reference/pr/interaction/audio-meters.md`), in points from
//! the edges.

use bae_ui::theme::{self, color as colors};
use bae_ui::{Invocation, Panel, PanelContext, TabInfo, tr};
use egui::{Align2, Color32, Mesh, Painter, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};

use crate::actions;
use crate::session::SharedEdit;

/// The lowest there is, in dB, and how far down is shown: the menu has others.
const LOW: f32 = -120.0;
const RANGES: [f32; 6] = [120.0, 96.0, 72.0, 60.0, 48.0, 24.0];
/// How fast a bar falls, in dB a second, and how long its peak stays.
const FALLS: f32 = 26.0;
const STAYS: f64 = 1.5;
/// The colours, from which level on: up to -30 dB as they were measured (PR-AUDIO-METERS-108 to
/// 112), on to -18 the same way; above that not measured.
const STOPS: [(f32, Color32); 5] = [
    (LOW, Color32::from_rgb(0x37, 0x8c, 0x46)),
    (-60.0, Color32::from_rgb(0x37, 0x8c, 0x46)),
    (-18.0, Color32::from_rgb(0x37, 0xeb, 0x46)),
    (-9.0, Color32::from_rgb(0xd8, 0xc0, 0x3a)),
    (0.0, Color32::from_rgb(0xd8, 0x4a, 0x3a)),
];
const PEAK: Color32 = Color32::from_rgb(0xff, 0xff, 0x00);

/// How loud left and right are, as bars show it: up at once, down slowly.
pub(crate) struct Levels {
    level: [f32; 2],
    /// The highest lately, and when that was.
    peak: [(f32, f64); 2],
    /// It was more than there is room for.
    over: [bool; 2],
}

impl Default for Levels {
    fn default() -> Self {
        Levels {
            level: [LOW; 2],
            peak: [(LOW, 0.0); 2],
            over: [false; 2],
        }
    }
}

impl Levels {
    /// `still`: the peaks stay until they are reset.
    pub fn follow(&mut self, peaks: [f32; 2], now: f64, gone: f32, still: bool) {
        for (i, peak) in peaks.into_iter().enumerate() {
            let db = (20.0 * peak.max(1e-6).log10()).max(LOW);
            self.level[i] = db.max(self.level[i] - FALLS * gone).max(LOW);
            self.over[i] |= db > 0.0;
            let (top, since) = self.peak[i];
            if db >= top || (!still && now - since > STAYS) {
                self.peak[i] = (db, now);
            }
        }
    }

    /// It plays no more: the bars are down at once (PR-AUDIO-METERS-113).
    pub fn rest(&mut self, still: bool) {
        self.level = [LOW; 2];
        if !still {
            self.peak = [(LOW, 0.0); 2];
        }
    }

    /// Some of it is still coming down.
    pub fn moves(&self) -> bool {
        self.level.iter().any(|l| *l > LOW)
    }

    /// One bar, `range` dB long, and its peak.
    fn bar(&self, p: &Painter, i: usize, along: &Along, range: f32, gradient: bool) {
        p.rect_filled(along.rect(0.0, 1.0), 0.0, Color32::BLACK);
        let part = |db: f32| (1.0 + db / range).clamp(0.0, 1.0);
        let level = part(self.level[i]);
        for pair in STOPS.windows(2) {
            let [(from, a), (to, b)] = pair else { continue };
            let (from, to) = (part(*from), part(*to));
            let top = to.min(level);
            if top <= from {
                continue;
            }
            let end = match gradient {
                true => theme::lerp(*a, *b, (top - from) / (to - from)),
                false => *a,
            };
            along.fill(p, (from, *a), (top, end));
        }
        let peak = part(self.peak[i].0.min(0.0));
        let thin = 1.33 / along.long();
        let from = peak.min(1.0 - thin);
        p.rect_filled(along.rect(from, from + thin), 0.0, PEAK);
    }

    /// Both of them side by side, as a mixer has them beside a fader.
    pub fn beside(&self, p: &Painter, area: Rect, range: f32) {
        let middle = area.center().x;
        let sides = [area.with_max_x(middle - 0.5), area.with_min_x(middle + 0.5)];
        for (i, area) in sides.into_iter().enumerate() {
            self.bar(p, i, &Along { area, up: true }, range, true);
        }
    }
}

pub(crate) struct MetersPanel {
    session: SharedEdit,
    levels: Levels,
    range: f32,
    gradient: bool,
    /// The peaks stay until they are reset.
    still: bool,
}

impl MetersPanel {
    pub fn new(session: SharedEdit) -> Self {
        MetersPanel {
            session,
            levels: Levels::default(),
            range: 60.0,
            gradient: true,
            still: false,
        }
    }

    fn follow(&mut self, peaks: [f32; 2], now: f64, gone: f32) {
        self.levels.follow(peaks, now, gone, self.still);
    }

    fn reset(&mut self) {
        self.levels.peak = [(LOW, 0.0); 2];
        self.levels.over = [false; 2];
    }

    fn menu(&mut self, ui: &mut Ui) {
        let later = |ui: &mut Ui, title: &str| {
            let r = ui.add_enabled(false, egui::Button::new(tr(title)));
            r.on_disabled_hover_text(tr("Not made yet"));
        };
        if ui.button(tr("Reset Indicators")).clicked() {
            self.reset();
            ui.close();
        }
        later(ui, "Show Valleys");
        let mut chosen =
            bae_ui::widgets::checkbox(ui, &mut self.gradient, tr("Show Color Gradient"));
        later(ui, "Solo in Place");
        later(ui, "Monitor Mono");
        later(ui, "Monitor Stereo Pairs");
        ui.separator();
        for range in RANGES {
            let title = tr("{n} dB Range").replace("{n}", &range.to_string());
            chosen |= ui.radio_value(&mut self.range, range, title);
        }
        ui.separator();
        for (still, title) in [(false, "Dynamic Peaks"), (true, "Static Peaks")] {
            chosen |= ui.radio_value(&mut self.still, still, tr(title));
        }
        if chosen.clicked() {
            ui.close();
        }
    }

    /// One bar, and above it the light for too much; pressed that goes out.
    fn channel(&mut self, ui: &Ui, i: usize, along: &Along) {
        let p = ui.painter();
        self.levels.bar(p, i, along, self.range, self.gradient);
        let light = along.light();
        let color = match self.levels.over[i] {
            true => STOPS[3].1,
            false => Color32::BLACK,
        };
        p.rect_filled(light, 0.0, color);
        if ui
            .interact(light, ui.id().with(("light", i)), Sense::click())
            .clicked()
        {
            self.reset();
        }
    }
}

/// Where a bar is, from nothing to all of it: upwards, or to the right.
struct Along {
    area: Rect,
    up: bool,
}

impl Along {
    fn long(&self) -> f32 {
        let size = self.area.size();
        if self.up { size.y } else { size.x }.max(1.0)
    }

    fn rect(&self, from: f32, to: f32) -> Rect {
        let a = self.area;
        match self.up {
            true => Rect::from_x_y_ranges(
                a.x_range(),
                a.bottom() - to * a.height()..=a.bottom() - from * a.height(),
            ),
            false => Rect::from_x_y_ranges(
                a.left() + from * a.width()..=a.left() + to * a.width(),
                a.y_range(),
            ),
        }
    }

    /// The light at its upper end.
    fn light(&self) -> Rect {
        let a = self.area;
        match self.up {
            true => Rect::from_x_y_ranges(a.x_range(), a.top() - 9.3..=a.top() - 1.3),
            false => Rect::from_x_y_ranges(a.right() + 1.3..=a.right() + 9.3, a.y_range()),
        }
    }

    fn fill(&self, p: &Painter, (from, a): (f32, Color32), (to, b): (f32, Color32)) {
        let r = self.rect(from, to);
        let (first, last) = match self.up {
            true => (
                [r.left_bottom(), r.right_bottom()],
                [r.left_top(), r.right_top()],
            ),
            false => (
                [r.left_top(), r.left_bottom()],
                [r.right_top(), r.right_bottom()],
            ),
        };
        let mut mesh = Mesh::default();
        first.into_iter().for_each(|at| mesh.colored_vertex(at, a));
        last.into_iter().for_each(|at| mesh.colored_vertex(at, b));
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(1, 2, 3);
        p.add(egui::Shape::mesh(mesh));
    }
}

/// S under a channel, or left of it: to hear it alone.
fn alone(ui: &Ui, i: usize, at: Pos2) {
    let p = ui.painter();
    let color = colors::TEXT_DISABLED;
    p.text(at, Align2::CENTER_CENTER, "S", theme::font(11.0), color);
    let cell = Rect::from_center_size(at, vec2(12.0, 14.0));
    let r = ui.interact(cell, ui.id().with(("alone", i)), Sense::hover());
    r.on_hover_text(format!("{}: {}", tr("Solo"), tr("Not made yet")));
}

impl Panel for MetersPanel {
    fn tab(&self, cx: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(tr(cx.kind_title)).bare()
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let whole = ui.available_rect_before_wrap();
        let mut session = self.session.lock();
        session.tick(cx.stage, cx.resources, ui.ctx());
        let peaks = session.transport.peaks();
        let plays = session.plays().is_some();
        drop(session);
        let (now, gone) = ui.input(|i| (i.time, i.stable_dt.min(0.1)));
        match plays {
            true => self.follow(peaks, now, gone),
            false => self.levels.rest(self.still),
        }
        if plays || self.levels.moves() {
            ui.ctx().request_repaint();
        }
        let back = ui.interact(whole, ui.id().with("meters"), Sense::click());
        egui::Popup::context_menu(&back).show(|ui| self.menu(ui));
        let p = ui.painter_at(whole);
        p.rect_filled(whole, 0.0, colors::PANEL);

        // Wider than high the two lie over each other and go to the right.
        let up = whole.width() <= whole.height();
        let small = up && whole.width() < 76.0;
        let area = match (up, small) {
            (true, false) => {
                Rect::from_min_max(whole.min + vec2(14.0, 11.0), whole.max - vec2(39.0, 36.7))
            }
            (true, true) => {
                Rect::from_min_max(whole.min + vec2(12.0, 11.0), whole.max - vec2(12.0, 36.7))
            }
            (false, _) => {
                Rect::from_min_max(whole.min + vec2(46.0, 11.0), whole.max - vec2(26.0, 27.0))
            }
        };
        if area.width() < 4.0 || area.height() < 20.0 {
            return;
        }
        let [first, second] = match up {
            true => {
                let middle = area.center().x;
                [
                    area.with_max_x(middle - 0.67),
                    area.with_min_x(middle + 0.67),
                ]
            }
            false => {
                let middle = area.center().y;
                [
                    area.with_max_y(middle - 0.67),
                    area.with_min_y(middle + 0.67),
                ]
            }
        };
        for (i, area) in [first, second].into_iter().enumerate() {
            self.channel(ui, i, &Along { area, up });
            let at = match up {
                true => pos2(area.center().x, whole.bottom() - 22.3),
                false => pos2(whole.left() + 32.0, area.center().y),
            };
            alone(ui, i, at);
        }
        if small {
            return;
        }
        // Every three dB, or as many as there is room for.
        let long = if up { area.height() } else { area.width() };
        let least = if up { 14.0 } else { 26.0 };
        let steps = [3.0, 6.0, 12.0, 24.0];
        let step = steps.into_iter().find(|s| s / self.range * long >= least);
        let step = step.unwrap_or(48.0);
        let font = theme::font(11.0);
        let place = |part: f32| match up {
            true => pos2(area.right() + 1.0, area.bottom() - part * area.height()),
            false => pos2(area.left() + part * area.width(), whole.bottom() - 16.7),
        };
        let align = match up {
            true => Align2::LEFT_CENTER,
            false => Align2::CENTER_CENTER,
        };
        let mut db = 0.0;
        while db < self.range - step / 2.0 {
            let text = if db == 0.0 {
                "0".to_owned()
            } else {
                format!("-{db}")
            };
            let at = place(1.0 - db / self.range);
            p.text(at, align, text, font.clone(), colors::TEXT);
            db += step;
        }
        if up {
            let at = pos2(area.right() + 9.0, area.bottom() - 4.0);
            p.text(at, Align2::LEFT_CENTER, "dB", font, colors::TEXT);
        } else {
            p.text(place(0.0), align, "dB", font, colors::TEXT);
        }
        let line = Stroke::new(0.67, colors::SEPARATOR);
        if !up {
            p.vline(area.left() - 0.5, area.y_range(), line);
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
        m.follow([1.1, 0.5], 0.0, 0.016);
        assert!((m.levels.level[0] - 0.83).abs() < 0.01 && (m.levels.level[1] + 6.02).abs() < 0.01);
        assert_eq!(m.levels.over, [true, false]);
        let top = m.levels.level[0];
        m.follow([0.0, 0.0], 0.5, 0.5);
        assert!((m.levels.level[0] - top + FALLS / 2.0).abs() < 1e-3);
        assert!(m.levels.peak[0].0 == top, "the peak stays");
        m.follow([0.0, 0.0], 2.0, 9.0);
        assert_eq!((m.levels.level[0], m.levels.peak[0].0), (LOW, LOW));
        // Until it is reset, where that is asked for.
        m.still = true;
        m.follow([0.5, 0.5], 3.0, 0.016);
        m.follow([0.0, 0.0], 9.0, 9.0);
        assert!((m.levels.peak[1].0 + 6.02).abs() < 0.01 && m.levels.over[0]);
        m.reset();
        assert_eq!((m.levels.peak[1].0, m.levels.over), (LOW, [false; 2]));
        // Stopped they are down at once.
        m.follow([0.5, 0.5], 10.0, 0.016);
        m.levels.rest(false);
        assert!(!m.levels.moves() && m.levels.peak[0].0 == LOW);
    }
}
