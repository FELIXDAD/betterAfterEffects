//! View ▸ Simulate Output ▸ Custom…: what the composition is written as, whether the
//! device takes the numbers as they are, and what device that is. Kept across runs, and
//! chosen again as the menu's My Custom RGB, which has the name given here.

use bae_app::Resources;
use bae_ui::dialog::{self, Choice, GroupTitle, Outcome};
use bae_ui::{PanelContext, tr};
use egui::{Id, Ui};
use serde::{Deserialize, Serialize};

use crate::display_color::{self, CustomOutput, PROFILES, SimulateOutput};

/// The last OK of the dialog; profiles by name, so that a longer list keeps them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomMemory {
    /// Empty: My Custom RGB.
    pub name: String,
    pub output: String,
    pub preserve_rgb: bool,
    pub simulation: String,
}

impl CustomMemory {
    fn custom(&self) -> CustomOutput {
        let at = |name: &str| PROFILES.iter().position(|p| *p == name).unwrap_or(0);
        CustomOutput {
            output: at(&self.output),
            preserve_rgb: self.preserve_rgb,
            simulation: at(&self.simulation),
        }
    }
}

/// The settings of My Custom RGB: those of the last OK, the working space before any.
pub(crate) fn custom(resources: &Resources) -> SimulateOutput {
    let dialogs = super::shared(resources);
    let mut d = dialogs.lock();
    super::remember(resources, &mut d);
    SimulateOutput::Custom(d.simulate_output.custom())
}

/// The name given to My Custom RGB, if any. Asked while menus are built, also before the
/// app knows its folders.
pub(crate) fn custom_name(resources: &Resources) -> Option<String> {
    let dialogs = super::shared(resources);
    let mut d = dialogs.lock();
    if resources.get::<bae_platform::AppDirs>().is_some() {
        super::remember(resources, &mut d);
    }
    Some(d.simulate_output.name.clone()).filter(|n| !n.is_empty())
}

/// Open Custom Output Simulation.
pub(crate) fn open(cx: &PanelContext<'_>) {
    let dialogs = super::shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_some() {
        return;
    }
    super::remember(cx.resources, &mut d);
    let kept = &d.simulate_output;
    let new = SimulateOutputDialog {
        name: match kept.name.as_str() {
            "" => tr("My Custom RGB").to_owned(),
            name => name.to_owned(),
        },
        custom: kept.custom(),
        focused: false,
    };
    d.open = Some(super::Dialog::SimulateOutput(new));
}

#[derive(Clone, Debug)]
pub struct SimulateOutputDialog {
    pub(crate) name: String,
    pub(crate) custom: CustomOutput,
    focused: bool,
}

const FIELD: f32 = 330.0;

impl SimulateOutputDialog {
    /// Returns whether the dialog stays open.
    pub(crate) fn ui(&mut self, ctx: &egui::Context, cx: &PanelContext<'_>) -> bool {
        let id = Id::new("bae-ui-motion.simulate-output");
        let shown = dialog::window(ctx, id, tr("Custom Output Simulation"), |ui| {
            self.body(ui, id, cx)
        });
        match shown {
            Some(Outcome::Ok) => {
                self.accept(cx.resources);
                false
            }
            Some(Outcome::Cancel) => false,
            Some(Outcome::None) => true,
            None => !dialog::closed_by_title_bar(ctx, id),
        }
    }

    fn accept(&self, resources: &Resources) {
        let CustomOutput {
            output,
            preserve_rgb,
            simulation,
        } = self.custom;
        let name = self.name.trim();
        let own = name != tr("My Custom RGB");
        let dialogs = super::shared(resources);
        let mut d = dialogs.lock();
        d.simulate_output = CustomMemory {
            name: if own { name.to_owned() } else { String::new() },
            output: PROFILES[output].to_owned(),
            preserve_rgb,
            simulation: PROFILES[simulation].to_owned(),
        };
        super::memory::save(&d);
        drop(d);
        let session = crate::common::session(resources);
        session.lock().view_options.simulate_output = SimulateOutput::Custom(self.custom);
    }

    fn body(&mut self, ui: &mut Ui, id: Id, cx: &PanelContext<'_>) -> Outcome {
        dialog::tall(ui);
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 10.0);
        let labels = [
            "Name:",
            "Project Working Space:",
            "Output Profile:",
            "Simulation Profile:",
            "Monitor Profile:",
        ]
        .map(tr);
        let right = dialog::widest(ui, &labels);
        let field = right + dialog::LABEL_GAP;
        // The group's border and its inset stand left of its labels.
        ui.set_width(field + FIELD + 22.0);
        dialog::line(ui, dialog::CONTROL_H, |ui| {
            dialog::label_to(ui, right + 11.0, labels[0]);
            dialog::at_x(ui, field + 11.0);
            let focused = &mut self.focused;
            let id = id.with("name");
            dialog::name_field(ui, id, &mut self.name, 200.0, labels[0], focused);
        });
        let working = bae_render::project_working_space(cx.stage);
        let managed = crate::common::session(cx.resources)
            .lock()
            .view_options
            .display_color_management;
        let c = &mut self.custom;
        dialog::group_box(ui, GroupTitle::Text(tr("Color Flow")), |ui| {
            let row = |ui: &mut Ui, label: &str, add: &mut dyn FnMut(&mut Ui)| {
                dialog::line(ui, dialog::CONTROL_H, |ui| {
                    dialog::label_to(ui, right, label);
                    dialog::at_x(ui, field);
                    add(ui);
                });
            };
            let profiles = PROFILES.map(|p| {
                Choice::Item(match p {
                    display_color::WORKING_SPACE => tr(p),
                    p => p,
                })
            });
            let name = match &working.space {
                Some(space) if working.is_managed() => space.name.as_ref(),
                _ => tr("None"),
            };
            row(ui, labels[1], &mut |ui| {
                ui.label(name);
            });
            row(ui, "", &mut |ui| {
                ui.weak(tr("Convert To"));
            });
            row(ui, labels[2], &mut |ui| {
                dialog::dropdown(ui, labels[2], &mut c.output, &profiles, FIELD);
            });
            let then = match c.preserve_rgb {
                true => tr("Reinterpret As"),
                false => tr("Convert To"),
            };
            row(ui, "", &mut |ui| {
                ui.weak(then);
            });
            row(ui, "", &mut |ui| {
                ui.checkbox(&mut c.preserve_rgb, tr("Preserve RGB"))
                    .on_hover_text(tr("The device shows the file's numbers as its own."));
            });
            row(ui, labels[3], &mut |ui| {
                dialog::dropdown(ui, labels[3], &mut c.simulation, &profiles, FIELD);
            });
            row(ui, "", &mut |ui| {
                ui.weak(tr("Convert To"));
            });
            row(ui, labels[4], &mut |ui| {
                ui.label(display_color::monitor_profile());
            });
        });
        // Why nothing would change.
        if !working.is_managed() {
            ui.weak(tr(
                "The project has no working space (Project Settings), so no output is simulated.",
            ));
        } else if !managed {
            ui.weak(tr(
                "Use Display Color Management is off, so no output is simulated.",
            ));
        }
        dialog::buttons(ui, !self.name.trim().is_empty())
    }
}
