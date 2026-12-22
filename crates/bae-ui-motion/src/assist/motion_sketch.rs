//! Window > Motion Sketch: capture speed, smoothing, display options, the work
//! area it records over, and Start Capture (arms the Composition panel: the
//! next drag records the selected layer's position, see `viewer::motion_sketch`).

use bae_ui::form::{self, Form, Spec};
use bae_ui::theme::color;
use bae_ui::widgets::{self, HotNumber};
use bae_ui::{Invocation, Panel, PanelContext, TabInfo, tr};
use egui::Ui;

use crate::common;
use crate::session::SketchArm;

pub struct MotionSketchPanel {
    speed: f64,
    smoothing: f64,
    wireframe: bool,
    background: bool,
    message: Option<&'static str>,
    /// The panel's width that shows the whole form.
    width: f32,
}

impl Default for MotionSketchPanel {
    fn default() -> Self {
        MotionSketchPanel {
            speed: 100.0,
            smoothing: 1.0,
            wireframe: false,
            background: true,
            message: None,
            width: 0.0,
        }
    }
}

impl Panel for MotionSketchPanel {
    fn tab(&self, _cx: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(tr("Motion Sketch")).min_size(egui::vec2(self.width, 0.0))
    }

    fn on_action(&mut self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        let session = common::session(cx.resources);
        crate::actions::handle(action, cx, &session)
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let session = common::session(cx.resources);
        let info = common::active_comp(cx.stage, &session);
        let labels = [
            tr("Capture speed at:"),
            tr("Smoothing:"),
            tr("Show:"),
            tr("Start:"),
            tr("Duration:"),
        ];
        let spec = Spec {
            labels: &labels,
            label_width: 98.0,
            control_width: 90.0,
            ..Spec::default()
        };
        self.width = Form::panel_width(ui, spec);
        Form::show(ui, spec, |ui, form| {
            form.row(ui, tr("Capture speed at:"), |ui| {
                ui.add(
                    HotNumber::new(&mut self.speed)
                        .label(tr("Capture speed at:"))
                        .range(1.0..=1000.0)
                        .suffix(" %"),
                );
            });
            form.row(ui, tr("Smoothing:"), |ui| {
                ui.add(
                    HotNumber::new(&mut self.smoothing)
                        .label(tr("Smoothing:"))
                        .range(0.0..=100.0)
                        .speed(0.1)
                        .text(&super::trimmed, &widgets::eval),
                );
            });
            form.row(ui, tr("Show:"), |ui| {
                widgets::checkbox(ui, &mut self.wireframe, tr("Wireframe"));
            });
            form.row(ui, "", |ui| {
                widgets::checkbox(ui, &mut self.background, tr("Background"));
            });
            let area = info.as_ref().map(|i| {
                let span = i.work_area.end - i.work_area.start;
                [i.work_area.start, span].map(|t| common::timecode(i, t))
            });
            let [start, duration] = area.unwrap_or_default();
            bae_ui::dialog::enabled_ui(ui, info.is_some(), |ui| {
                form.row(ui, tr("Start:"), |ui| form::text(ui, form.control, &start));
                form.row(ui, tr("Duration:"), |ui| {
                    form::text(ui, form.control, &duration)
                });
            });
            let start = bae_ui::dialog::enabled_ui(ui, info.is_some(), |ui| {
                form.end_button(ui, tr("Start Capture"))
            });
            if start.clicked() {
                let layer = session.lock().selected_layers.first().cloned();
                match layer {
                    Some(layer) if !crate::common::is_3d(cx.stage, &layer) => {
                        self.message = None;
                        session.lock().motion_sketch = Some(SketchArm {
                            layer,
                            speed: self.speed,
                            smoothing: self.smoothing,
                        });
                    }
                    Some(_) => self.message = Some("Can't motion sketch a 3D layer."),
                    None => self.message = Some("Select a layer to sketch."),
                }
            }
            if session.lock().motion_sketch.is_some() {
                ui.colored_label(color::ACCENT, tr("Click to start capture"));
            } else if let Some(m) = self.message {
                form.note(ui, tr(m));
            }
        });
    }
}
