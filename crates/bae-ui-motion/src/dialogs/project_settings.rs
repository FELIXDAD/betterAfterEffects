//! Project Settings: AE's File ▸ Project Settings (Cmd/Ctrl+Alt+Shift+K) with
//! its tabs — Video Rendering and Effects, Time Display Style, Color, Audio,
//! Expressions. What the project stores (GPU acceleration or software only,
//! time display style, color depth, working space, linearize, 1.0 gamma
//! blending, expression engine) is editable; OK runs one
//! `project.set_settings`. AE's other settings are shown at their values,
//! greyed.

use bae_model::{PrimPath, Stage, Value};
use bae_motion::project_settings::WORKING_SPACES as SPACES;
use bae_ui::dialog::{self, Outcome};
use bae_ui::{PanelContext, tr};
use egui::{Id, Ui};
use serde_json::json;

use super::fields;

const TABS: [&str; 5] = [
    "Video Rendering and Effects",
    "Time Display Style",
    "Color",
    "Audio",
    "Expressions",
];

const DEPTHS: [(&str, &str); 3] = [
    ("8", "8 bits per channel"),
    ("16", "16 bits per channel"),
    ("32", "32 bits per channel (float)"),
];

const ENGINES: [(&str, &str); 2] = [
    ("extendscript", "Legacy ExtendScript"),
    ("javascript", "JavaScript"),
];

/// The open Project Settings dialog.
#[derive(Clone, Debug)]
pub struct ProjectSettings {
    tab: usize,
    software: bool,
    frames: bool,
    depth: String,
    space: String,
    linearize: bool,
    gamma_1: bool,
    engine: String,
}

impl ProjectSettings {
    pub(crate) fn new(stage: &Stage) -> Self {
        let path = PrimPath::new(bae_motion::project_settings::PROJECT).ok();
        let view = path.as_ref().and_then(|p| stage.prim(p));
        let get = |attr: &str| {
            view.as_ref()
                .and_then(|v| bae_motion::query::static_value(v, attr))
        };
        let text = |attr: &str, default: &str| match get(attr) {
            Some(Value::Enum(s) | Value::String(s)) => s,
            _ => default.to_owned(),
        };
        let flag = |attr: &str| matches!(get(attr), Some(Value::Bool(true)));
        ProjectSettings {
            tab: 0,
            software: bae_motion::project_settings::software_only(stage),
            frames: text("time_display", "timecode") == "frames",
            depth: text("bit_depth", "16"),
            space: text("working_space", ""),
            linearize: flag("linearize"),
            gamma_1: flag("blend_colors_using_gamma_1"),
            engine: text("expression_engine", "javascript"),
        }
    }

    /// Draw the dialog; returns whether it stays open.
    pub(crate) fn ui(&mut self, ctx: &egui::Context, cx: &mut PanelContext<'_>) -> bool {
        let id = Id::new("bae-ui-motion.project-settings");
        let shown = dialog::window(ctx, id, tr("Project Settings"), |ui| self.body(ui));
        let outcome = match shown {
            Some(o) => o,
            None if dialog::closed_by_title_bar(ctx, id) => Outcome::Cancel,
            None => Outcome::None,
        };
        match outcome {
            Outcome::None => true,
            Outcome::Cancel => false,
            Outcome::Ok => {
                cx.invoke_with(
                    "project.set_settings",
                    json!({
                        "gpu_acceleration": !self.software,
                        "time_display": if self.frames { "frames" } else { "timecode" },
                        "bit_depth": self.depth,
                        "working_space": self.space,
                        "linearize": self.linearize,
                        "blend_colors_using_gamma_1": self.gamma_1,
                        "expression_engine": self.engine,
                    }),
                );
                false
            }
        }
    }

    fn body(&mut self, ui: &mut Ui) -> Outcome {
        fields::rows(ui);
        ui.set_width(630.0);
        dialog::tabs(ui, &mut self.tab, &TABS.map(tr));
        ui.scope(|ui| {
            ui.set_min_height(300.0);
            ui.add_space(5.0);
            match self.tab {
                0 => {
                    let gpu = if cfg!(target_os = "macos") {
                        "Mercury GPU Acceleration (Metal)"
                    } else {
                        "Mercury GPU Acceleration (Direct3D)"
                    };
                    let names = [gpu, "Mercury Software Only"].map(tr);
                    let current = usize::from(self.software);
                    if let Some(i) = choose(ui, 71.0, "Use:", Some(current), &names) {
                        self.software = i == 1;
                    }
                }
                1 => self.time_display(ui),
                2 => self.color(ui),
                3 => fixed(ui, 71.0, "Sample Rate:", "48.000 kHz"),
                _ => {
                    let current = ENGINES.iter().position(|(v, _)| *v == self.engine);
                    let names = ENGINES.map(|(_, n)| tr(n));
                    if let Some(i) = choose(ui, 71.0, "Expressions Engine:", current, &names) {
                        self.engine = ENGINES[i].0.to_owned();
                    }
                }
            }
        });
        fields::buttons(ui, true)
    }

    fn time_display(&mut self, ui: &mut Ui) {
        let labels = ["Footage Start Time:", "Default Base:", "Frame Count:"].map(tr);
        let column = 42.0 + dialog::widest(ui, &labels);
        let mut choice = |ui: &mut Ui, frames: bool, label: &str| {
            dialog::line(ui, dialog::CONTROL_H, |ui| {
                dialog::at_x(ui, 20.0);
                if bae_ui::widgets::radio(ui, self.frames == frames, tr(label)).clicked() {
                    self.frames = frames;
                }
            });
        };
        choice(ui, false, "Timecode");
        fixed(ui, column, "Footage Start Time:", "Use Media Source");
        fixed(ui, column, "Default Base:", "30");
        choice(ui, true, "Frames");
        dialog::line(ui, dialog::CONTROL_H, |ui| {
            dialog::at_x(ui, 42.0);
            dialog::fixed_check(ui, false, tr("Use Feet + Frames:"));
        });
        fixed(ui, column, "Frame Count:", "Timecode Conversion");
    }

    fn color(&mut self, ui: &mut Ui) {
        let labels = ["Color Engine:", "Bit Depth:", "Working Color Space:"].map(tr);
        let column = 20.0 + dialog::widest(ui, &labels);
        fixed(ui, column, "Color Engine:", "Adobe color managed");
        let current = DEPTHS.iter().position(|(v, _)| *v == self.depth);
        let names = DEPTHS.map(|(_, n)| tr(n));
        if let Some(i) = choose(ui, column, "Bit Depth:", current, &names) {
            self.depth = DEPTHS[i].0.to_owned();
        }
        let current = SPACES.iter().position(|s| *s == self.space);
        let names = SPACES.map(|s| if s.is_empty() { tr("None") } else { s });
        if let Some(i) = choose(ui, column, "Working Color Space:", current, &names) {
            self.space = SPACES[i].to_owned();
        }
        let check = |ui: &mut Ui, on: &mut bool, label: &str| {
            dialog::line(ui, dialog::CONTROL_H, |ui| {
                dialog::at_x(ui, 20.0);
                bae_ui::widgets::checkbox(ui, on, tr(label));
            });
        };
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            dialog::enabled_ui(ui, !self.space.is_empty(), |ui| {
                check(ui, &mut self.linearize, "Linearize Working Space");
            });
            check(ui, &mut self.gamma_1, "Blend Colors Using 1.0 Gamma");
            dialog::enabled_ui(ui, false, |ui| {
                check(ui, &mut true, "Compensate for Scene-referred Profiles");
            });
        });
    }
}

/// A setting BAE does not have, its label ending at `column` or as the label
/// needs.
fn fixed(ui: &mut Ui, column: f32, label: &str, value: &str) {
    let column = column.max(20.0 + dialog::widest(ui, &[tr(label)]));
    dialog::row(ui, column, tr(label), |ui| {
        dialog::fixed_dropdown(ui, label, tr(value), MENU_W);
    });
}

/// A row with a menu of `names`; what was chosen.
fn choose(
    ui: &mut Ui,
    column: f32,
    label: &str,
    current: Option<usize>,
    names: &[&str],
) -> Option<usize> {
    let column = column.max(20.0 + dialog::widest(ui, &[tr(label)]));
    let items: Vec<Option<&str>> = names.iter().copied().map(Some).collect();
    let shown = current.map_or("", |i| names[i]);
    dialog::row(ui, column, tr(label), |ui| {
        let id = ui.id().with(label);
        bae_ui::widgets::menu_dropdown(ui, id, shown, &items, MENU_W, tr(label))
    })
}

const MENU_W: f32 = 260.0;

/// English strings of Project Settings (i18n completeness test).
#[cfg(test)]
pub(crate) const STRINGS: &[&str] = &[
    "Project Settings",
    "Video Rendering and Effects",
    "Time Display Style",
    "Color",
    "Audio",
    "Expressions",
    "Use:",
    "Timecode",
    "Frames",
    "Footage Start Time:",
    "Use Media Source",
    "Default Base:",
    "Use Feet + Frames:",
    "Frame Count:",
    "Timecode Conversion",
    "Color Engine:",
    "Bit Depth:",
    "8 bits per channel",
    "16 bits per channel",
    "32 bits per channel (float)",
    "Working Color Space:",
    "Linearize Working Space",
    "Blend Colors Using 1.0 Gamma",
    "Compensate for Scene-referred Profiles",
    "Sample Rate:",
    "Expressions Engine:",
    "Legacy ExtendScript",
    "Mercury GPU Acceleration (Metal)",
    "Mercury GPU Acceleration (Direct3D)",
    "Mercury Software Only",
];
