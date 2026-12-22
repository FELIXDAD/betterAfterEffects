//! File ▸ Import ▸ Placeholder…: AE's New Placeholder dialog
//! (docs/reference/ae/ui/dialogs/import-file.json, relatedDialogs). OK adds a
//! placeholder item of that size, frame rate and duration to the Project panel
//! (`item.new`).

use bae_model::Time;
use bae_ui::dialog::{self, Outcome};
use bae_ui::{PanelContext, tr};
use egui::{Id, Ui};
use serde_json::json;

use super::fields;

/// The open New Placeholder dialog.
#[derive(Clone, Debug)]
pub struct NewPlaceholder {
    name: String,
    width: f64,
    height: f64,
    fps: f64,
    /// Duration in frames at `fps`.
    frames: i64,
    name_focused: bool,
    /// File ▸ Replace Footage ▸ Placeholder…: the item it takes the place of.
    pub(crate) replace: Option<bae_model::PrimPath>,
}

impl Default for NewPlaceholder {
    /// AE's defaults: "Missing Name", 1920 × 1080, 30 fps, 0:01:00:00.
    fn default() -> Self {
        NewPlaceholder {
            name: tr("Missing Name").to_owned(),
            width: 1920.0,
            height: 1080.0,
            fps: 30.0,
            frames: 60 * 30,
            name_focused: false,
            replace: None,
        }
    }
}

impl NewPlaceholder {
    /// File ▸ Replace Footage ▸ Placeholder…: the placeholder takes `item`'s
    /// place.
    pub(crate) fn replacing(item: bae_model::PrimPath) -> Self {
        NewPlaceholder {
            replace: Some(item),
            ..Self::default()
        }
    }

    pub(crate) fn ui(&mut self, ctx: &egui::Context, cx: &mut PanelContext<'_>) -> bool {
        let id = Id::new("bae-ui-motion.new-placeholder");
        let shown = dialog::window(ctx, id, tr("New Placeholder"), |ui| self.body(ui, id));
        match shown {
            Some(Outcome::Ok) => {
                let mut params = json!({
                    "kind": "placeholder",
                    "name": self.name.trim(),
                    "width": self.width as u32,
                    "height": self.height as u32,
                    "frame_rate": self.fps,
                    "duration": Time::from_seconds(self.frames as f64 / self.fps),
                });
                if let Some(old) = &self.replace {
                    params["replace"] = json!(old);
                }
                cx.invoke_with("item.new", params);
                false
            }
            Some(Outcome::Cancel) => false,
            Some(Outcome::None) => true,
            None => !dialog::closed_by_title_bar(ctx, id),
        }
    }

    fn body(&mut self, ui: &mut Ui, id: Id) -> Outcome {
        fields::rows(ui);
        let labels = ["Width:", "Height:", "Frame Rate:", "Duration:"].map(tr);
        let [width, height, rate, duration] = labels;
        let column = dialog::widest(ui, &labels).max(51.0);
        ui.set_width(318.0 + column);
        dialog::row(ui, column + 10.0, tr("Name:"), |ui| {
            let (focused, w) = (&mut self.name_focused, ui.available_width());
            fields::name_field(ui, id.with("name"), &mut self.name, w, tr("Name"), focused);
        });
        let none = &mut false;
        dialog::group(ui, tr("Size"), |ui| {
            ui.add_space(1.0);
            let px = format!(" {}", tr("px"));
            for (label, name, value) in [
                (width, tr("Width"), &mut self.width),
                (height, tr("Height"), &mut self.height),
            ] {
                dialog::row(ui, column, label, |ui| {
                    fields::value(ui, value, 4.0..=30000.0, 0, &px, name, none, 74.0);
                });
            }
        });
        dialog::group(ui, tr("Time"), |ui| {
            ui.add_space(1.0);
            dialog::row(ui, column, rate, |ui| {
                let seconds = self.frames as f64 / self.fps;
                let (fps, name) = (&mut self.fps, tr("Frame Rate"));
                if fields::value(ui, fps, 1.0..=999.0, 2, "", name, none, 81.0).changed() {
                    // The duration keeps its length in seconds.
                    self.frames = (seconds * self.fps).round().max(1.0) as i64;
                }
            });
            dialog::row(ui, column, duration, |ui| {
                let max = (3.0 * 3600.0 * self.fps) as i64;
                let (id, frames, fps) = (id.with("duration"), &mut self.frames, self.fps);
                fields::timecode_edit(ui, id, frames, fps, false, (1, max), tr("Duration"));
                ui.label(fields::time_note(self.frames, self.fps));
            });
        });
        fields::buttons(ui, !self.name.trim().is_empty())
    }
}

/// English strings of the dialog (i18n completeness test).
#[cfg(test)]
pub(crate) const STRINGS: &[&str] = &[
    "New Placeholder",
    "Missing Name",
    "Name:",
    "Name",
    "Size",
    "Width:",
    "Width",
    "Height:",
    "Height",
    "px",
    "Time",
    "Frame Rate:",
    "Frame Rate",
    "Duration:",
    "Duration",
];
