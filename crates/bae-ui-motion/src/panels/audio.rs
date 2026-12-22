//! Stereo output meters and the linked master fader.
use super::*;
use bae_ui::widgets::HotNumber;
use egui::{Color32, Stroke};

use bae_ui::dialog::{self, Outcome};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

const MINIMUMS: [i8; 8] = [-12, -24, -36, -48, -60, -72, -84, -96];

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Options {
    percentage: bool,
    minimum_db: i8,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            percentage: false,
            minimum_db: -60,
        }
    }
}

impl Options {
    fn display(self, db: f64) -> String {
        if self.percentage {
            format!("{:.1}%", 100.0 * 10.0_f64.powf(db / 20.0))
        } else {
            format!("{db:.1} dB")
        }
    }
    fn parse(self, value: &str) -> Option<f64> {
        let value = value
            .trim()
            .trim_end_matches('%')
            .trim_end_matches("dB")
            .trim()
            .parse::<f64>()
            .ok()?;
        if self.percentage {
            (value >= 0.0).then(|| (20.0 * (value / 100.0).log10()).max(f64::from(self.minimum_db)))
        } else {
            Some(value)
        }
    }
}

#[derive(Clone, Debug)]
pub struct AudioOptionsDialog {
    current: Arc<Mutex<Options>>,
    draft: Options,
}

impl AudioOptionsDialog {
    pub(crate) fn ui(&mut self, ctx: &egui::Context) -> bool {
        let outcome = dialog::window(
            ctx,
            egui::Id::new("audio-options"),
            tr("Audio Options"),
            |ui| {
                ui.set_width(290.0);
                ui.spacing_mut().item_spacing.y = 8.0;
                let labels = [tr("Units"), tr("Slider Minimum")];
                let units = [tr("Decibels (dB)"), tr("Percentage")];
                let label = labels
                    .iter()
                    .map(|l| {
                        let font = theme::body();
                        let galley = ui.painter().layout_no_wrap((*l).into(), font, color::TEXT);
                        galley.size().x
                    })
                    .fold(0.0, f32::max);
                let width = 290.0 - label - 8.0;
                let choose = |ui: &mut Ui, text: &str, id: &str, i: &mut usize, names: &[&str]| {
                    dialog::line(ui, dialog::CONTROL_H, |ui| {
                        dialog::label_to(ui, label, text);
                        dialog::at_x(ui, label + 8.0);
                        let items: Vec<_> = names.iter().map(|n| dialog::Choice::Item(n)).collect();
                        dialog::dropdown(ui, id, i, &items, width);
                    });
                };
                let mut unit = usize::from(self.draft.percentage);
                choose(ui, labels[0], "units", &mut unit, &units);
                self.draft.percentage = unit == 1;
                let texts = MINIMUMS.map(|db| format!("{db} dB"));
                let names: Vec<&str> = texts.iter().map(String::as_str).collect();
                let current = self.draft.minimum_db;
                let mut i = MINIMUMS.iter().position(|m| *m == current).unwrap_or(4);
                choose(ui, labels[1], "minimum", &mut i, &names);
                self.draft.minimum_db = MINIMUMS[i];
                dialog::buttons(ui, true)
            },
        );
        if outcome == Some(Outcome::Ok) {
            *self.current.lock().unwrap() = self.draft;
        }
        !matches!(outcome, Some(Outcome::Ok | Outcome::Cancel))
    }
}

pub(super) struct AudioPanel {
    levels: [f32; 2],
    options: Arc<Mutex<Options>>,
}

impl AudioPanel {
    pub(super) fn from_state(saved: Option<&serde_json::Value>) -> Self {
        let options: Options = saved
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .filter(|o: &Options| MINIMUMS.contains(&o.minimum_db))
            .unwrap_or_default();
        Self {
            levels: [f32::from(options.minimum_db); 2],
            options: Arc::new(Mutex::new(options)),
        }
    }

    fn options(&self) -> Options {
        *self.options.lock().unwrap()
    }
}

impl Panel for AudioPanel {
    fn tab(&self, _cx: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(tr("Audio")).min_size(vec2(144.0, 110.0))
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        if ui.button(tr("Options...")).clicked() {
            crate::dialogs::audio_options(
                cx,
                AudioOptionsDialog {
                    current: self.options.clone(),
                    draft: self.options(),
                },
            );
            ui.close();
        }
    }

    fn save_state(&self) -> Option<serde_json::Value> {
        serde_json::to_value(self.options()).ok()
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let session = common::session(cx.resources);
        let (peaks, monitoring, mut master_db) = {
            let s = session.lock();
            (
                s.output.as_ref().map(|o| o.peaks()),
                s.monitoring_audio(),
                s.master_db,
            )
        };
        let options = self.options();
        let minimum = f32::from(options.minimum_db);
        let decay = ui.input(|i| i.stable_dt) * 32.0;
        for (channel, level) in self.levels.iter_mut().enumerate() {
            *level = peaks.map_or(minimum, |p| {
                (20.0 * p[channel].log10()).max(*level - decay).max(minimum)
            });
        }
        // AE 26: the meters at the left with their scale, the slider with its
        // own after them, its value under it.
        let area = ui.available_rect_before_wrap();
        let height = (ui.available_height() - 38.0).max(48.0);
        let top = area.top() + 14.0;
        let meters = Rect::from_min_size(pos2(area.left() + 13.0, top), vec2(19.0, height));
        let marks = marks(options, height);
        meter_bars(ui, meters, self.levels, options);
        scale(
            ui,
            meters,
            meters.center().x + 30.0,
            Align2::CENTER_CENTER,
            &marks.meters,
        );
        let line = area.left() + 100.0;
        let slide = Rect::from_min_size(pos2(line - 9.0, top), vec2(18.0, height));
        let before = master_db;
        volume_slider(ui, slide, &mut master_db, minimum..=12.0);
        scale(ui, slide, line + 14.0, Align2::LEFT_CENTER, &marks.slider);
        let value = Rect::from_center_size(pos2(line, slide.bottom() + 14.0), vec2(64.0, 18.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(value).layout(
            egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
        ));
        let display = move |db: f64| options.display(db);
        let parse = move |text: &str| options.parse(text);
        let mut db = f64::from(master_db);
        child.add(
            HotNumber::new(&mut db)
                .label(tr("Master Volume"))
                .range(f64::from(minimum)..=12.0)
                .speed(0.1)
                .decimals(1)
                .text(&display, &parse),
        );
        master_db = db as f32;
        ui.advance_cursor_after_rect(Rect::from_min_max(area.min, value.max));
        if master_db != before {
            let mut s = session.lock();
            s.master_db = master_db;
            if let Some(output) = &s.output {
                output.set_gain(10.0_f32.powf(master_db / 20.0));
            }
        }
        if monitoring || self.levels.iter().any(|level| *level > minimum) {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
        }
    }
}

/// A scale: text and how far down it is, 0 to 1.
type Marks = Vec<(f32, String)>;

struct Scales {
    /// From the slider minimum to 0 dB.
    meters: Marks,
    /// From the slider minimum to +12 dB.
    slider: Marks,
}

/// The two scales with as many steps as `height` has room for.
fn marks(options: Options, height: f32) -> Scales {
    let minimum = i32::from(options.minimum_db);
    let scale = |top: i32| {
        let span = (top - minimum) as f32;
        // Half decibels: 1.5 dB apart where the panel is high enough (AE).
        let step = [3, 6, 12, 24, 48]
            .into_iter()
            .find(|half| height / (span * 2.0) * *half as f32 >= 15.0)
            .unwrap_or(48);
        (minimum * 2..=top * 2)
            .rev()
            .filter(|half| half % step == 0)
            .map(|half| {
                let db = half as f32 / 2.0;
                let text = if options.percentage {
                    format!("{:.0}%", 100.0 * 10.0_f32.powf(db / 20.0))
                } else if step == 3 {
                    format!("{db:.1}")
                } else {
                    format!("{db:.0}")
                };
                ((top as f32 - db) / span, text)
            })
            .collect()
    };
    Scales {
        meters: scale(0),
        slider: scale(12),
    }
}

fn scale(ui: &Ui, beside: Rect, x: f32, align: Align2, marks: &Marks) {
    for (down, text) in marks {
        let y = egui::lerp(beside.top()..=beside.bottom(), *down);
        ui.painter()
            .text(pos2(x, y), align, text, theme::small(), color::TEXT);
    }
}

/// The left and right output meters: green, yellow from −6 dB, with a box on
/// top that turns red above 0 dB.
fn meter_bars(ui: &Ui, at: Rect, levels: [f32; 2], options: Options) {
    let minimum = f32::from(options.minimum_db);
    let y = |db: f32| at.bottom() - (db.clamp(minimum, 0.0) - minimum) / -minimum * at.height();
    let p = ui.painter();
    for (i, label) in ["Left output level", "Right output level"]
        .into_iter()
        .enumerate()
    {
        let left = at.left() + 10.0 * i as f32;
        let bar = Rect::from_min_size(pos2(left, at.top()), vec2(9.0, at.height()));
        p.rect_filled(bar, 0.0, color::FIELD);
        let clip = Rect::from_min_size(pos2(left, at.top() - 9.0), vec2(9.0, 8.0));
        let over = levels[i] > 0.0;
        p.rect_filled(
            clip,
            0.0,
            if over {
                Color32::LIGHT_RED
            } else {
                color::FIELD
            },
        );
        for (low, high, color) in [
            (minimum, -6.0, Color32::from_rgb(75, 175, 86)),
            (-6.0, 0.0, Color32::from_rgb(226, 187, 68)),
        ] {
            let level = levels[i].min(high);
            if level > low {
                let part = Rect::from_x_y_ranges(bar.x_range(), y(level)..=y(low));
                p.rect_filled(part, 0.0, color);
            }
        }
        ui.interact(bar.union(clip), ui.id().with(i), Sense::hover())
            .on_hover_text(format!(
                "{}  {}",
                tr(label),
                options.display(levels[i].into())
            ));
    }
}

/// AE's upright slider: a thin line with a ring on it. A double click sets it
/// back to 0 dB.
fn volume_slider(ui: &Ui, at: Rect, db: &mut f32, range: std::ops::RangeInclusive<f32>) {
    const RADIUS: f32 = 6.5;
    let span = range.end() - range.start();
    let resp = ui.interact(at, ui.id().with("master_volume"), Sense::click_and_drag());
    if bae_ui::clicks::double_clicked(&resp) {
        *db = 0.0;
    } else if let Some(p) = resp.interact_pointer_pos()
        && resp.is_pointer_button_down_on()
        && ui.input(|i| i.pointer.primary_down())
    {
        let up = ((at.bottom() - p.y) / at.height()).clamp(0.0, 1.0);
        *db = ((range.start() + up * span) * 10.0).round() / 10.0;
    }
    let up = ((*db - range.start()) / span).clamp(0.0, 1.0);
    let knob = pos2(at.center().x, at.bottom() - up * at.height());
    let p = ui.painter();
    let line = Stroke::new(1.5, color::NAVIGATOR);
    let gap = RADIUS + 3.0;
    if knob.y - gap > at.top() {
        p.vline(knob.x, at.top()..=knob.y - gap, line);
    }
    if knob.y + gap < at.bottom() {
        p.vline(knob.x, knob.y + gap..=at.bottom(), line);
    }
    let ring = if resp.hovered() || resp.dragged() {
        Color32::WHITE
    } else {
        color::TEXT_STRONG
    };
    p.circle_stroke(knob, RADIUS - 1.0, Stroke::new(2.0, ring));
    resp.labeled_value(
        egui::WidgetType::Slider,
        tr("Master Volume"),
        &format!("{db:.1} dB"),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changing_units_preserves_gain_and_clamps_silence_to_the_selected_floor() {
        let options = Options {
            percentage: true,
            minimum_db: -84,
        };
        assert_eq!(options.display(0.0), "100.0%");
        assert_eq!(options.parse("100%"), Some(0.0));
        assert_eq!(options.parse("0%"), Some(-84.0));
        assert_eq!(Options::default().parse("-12 dB"), Some(-12.0));
        assert!(MINIMUMS.contains(&Options::default().minimum_db));
    }
}
