//! AE's question when File ▸ Import meets an unlabeled alpha channel and
//! Preferences ▸ Import ▸ Interpret Unlabeled Alpha As is Ask User (AE 26
//! measured 2026-12-15): "Interpret Footage: <file>", "The item has an
//! unlabeled alpha channel.", the Alpha options of Interpret Footage with
//! Straight chosen, Guess, and OK / Cancel. OK imports the file so
//! interpreted; Cancel leaves it out.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bae_media::AlphaMode;
use bae_motion::ImportFile;
use bae_ui::dialog::{self, Outcome};
use bae_ui::{PanelContext, tr};
use egui::{Id, Ui};
use serde_json::json;

const ALPHA: [(&str, &str); 3] = [
    ("ignore", "Ignore"),
    ("straight", "Straight - Unmatted"),
    ("premultiplied", "Premultiplied - Matted With Color:"),
];

type Guess = Arc<Mutex<Option<Option<AlphaMode>>>>;

/// One file waiting for its alpha interpretation.
#[derive(Clone, Debug)]
pub struct UnlabeledAlpha {
    file: ImportFile,
    /// `item.import` parameters without `files` (parent, comp …).
    params: serde_json::Value,
    alpha: &'static str,
    invert: bool,
    guess: Option<Guess>,
}

impl UnlabeledAlpha {
    pub(crate) fn new(file: ImportFile, params: serde_json::Value) -> Self {
        UnlabeledAlpha {
            file,
            params,
            alpha: "straight",
            invert: false,
            guess: None,
        }
    }

    /// Draw the dialog; returns whether it stays open.
    pub(crate) fn ui(&mut self, ctx: &egui::Context, cx: &mut PanelContext<'_>) -> bool {
        let id = Id::new("bae-ui-motion.unlabeled-alpha");
        self.take_guess();
        if ctx.data_mut(|d| d.remove_temp::<()>(id.with("guess")).is_some()) {
            self.start_guess(ctx, cx);
        }
        let name = self.file.name.clone().unwrap_or_default();
        let title = format!("{}: {name}", tr("Interpret Footage"));
        let shown = dialog::window(ctx, id, &title, |ui| self.body(ui, id));
        let outcome = match shown {
            Some(o) => o,
            None if dialog::closed_by_title_bar(ctx, id) => Outcome::Cancel,
            None => Outcome::None,
        };
        match outcome {
            Outcome::None => true,
            Outcome::Cancel => false,
            Outcome::Ok => {
                let mut file = self.file.clone();
                interpret(&mut file, self.alpha, self.invert);
                let mut params = self.params.clone();
                params["files"] = json!([file]);
                cx.invoke_with("item.import", params);
                false
            }
        }
    }

    fn body(&mut self, ui: &mut Ui, id: Id) -> Outcome {
        ui.set_width(360.0);
        ui.label(tr("The item has an unlabeled alpha channel."));
        ui.add_space(6.0);
        dialog::group(ui, tr("Alpha"), |ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    for (value, label) in ALPHA {
                        ui.horizontal(|ui| {
                            if bae_ui::widgets::radio(ui, self.alpha == value, tr(label)).clicked()
                            {
                                self.alpha = value;
                            }
                            if value == "premultiplied" {
                                bae_ui::widgets::color_swatch(
                                    ui,
                                    egui::Color32::BLACK,
                                    egui::vec2(28.0, 14.0),
                                );
                            }
                        });
                    }
                    let guessing = self.guess.is_some();
                    if ui
                        .add_enabled(!guessing, egui::Button::new(tr("Guess")))
                        .clicked()
                    {
                        ui.ctx().data_mut(|d| d.insert_temp(id.with("guess"), ()));
                    }
                });
                ui.add_enabled_ui(self.alpha != "ignore", |ui| {
                    bae_ui::widgets::checkbox(ui, &mut self.invert, tr("Invert Alpha"));
                });
            });
        });
        ui.add_space(6.0);
        ui.label(tr("You can set a preference to skip this dialog."));
        ui.add_space(4.0);
        // AE previews the choice on the item's own frames; it is not in the
        // project yet here.
        ui.add_enabled_ui(false, |ui| {
            let mut off = false;
            bae_ui::widgets::checkbox(ui, &mut off, tr("Preview"));
        });
        dialog::buttons(ui, true)
    }

    /// Guess: decodes the file's first frame as stored on a worker thread.
    fn start_guess(&mut self, ctx: &egui::Context, cx: &PanelContext<'_>) {
        let Some(library) = cx.resources.get::<Arc<bae_media::MediaLibrary>>().cloned() else {
            return;
        };
        let guess: Guess = Default::default();
        self.guess = Some(guess.clone());
        let (ctx, path) = (ctx.clone(), PathBuf::from(&self.file.path));
        let spawned = std::thread::Builder::new()
            .name("bae-alpha-guess".into())
            .spawn(move || {
                *guess.lock().unwrap() = Some(guess_file(&library, &path));
                ctx.request_repaint();
            });
        if spawned.is_err() {
            self.guess = None;
        }
    }

    fn take_guess(&mut self) {
        let Some(answer) = self.guess.as_ref().and_then(|g| *g.lock().unwrap()) else {
            return;
        };
        self.guess = None;
        match answer {
            Some(AlphaMode::Premultiplied) => self.alpha = "premultiplied",
            Some(AlphaMode::Straight) => self.alpha = "straight",
            _ => {}
        }
    }
}

/// The alpha kind the first frame of `path` shows (`None`: its pixels do
/// not tell).
pub(crate) fn guess_file(library: &bae_media::MediaLibrary, path: &Path) -> Option<AlphaMode> {
    let request = bae_media::FrameRequest {
        alpha_output: bae_media::AlphaOutput::Straight,
        alpha_override: Some(AlphaMode::Straight),
        ..bae_media::FrameRequest::new(0)
    };
    library
        .frame_cpu(path, &bae_media::OpenOptions::default(), &request)
        .ok()
        .and_then(|frame| frame.guess_alpha())
}

/// Sets `file`'s alpha interpretation (`alpha_mode` ignore, straight or
/// premultiplied, with a black matte).
pub(crate) fn interpret(file: &mut ImportFile, alpha: &str, invert: bool) {
    file.attrs.insert(
        "alpha_mode".into(),
        bae_model::Value::Enum(alpha.to_owned()),
    );
    if invert && alpha != "ignore" {
        file.attrs
            .insert("invert_alpha".into(), bae_model::Value::Bool(true));
    }
}

/// English strings of the dialog (i18n completeness test).
#[cfg(test)]
pub(crate) const STRINGS: &[&str] = &[
    "The item has an unlabeled alpha channel.",
    "You can set a preference to skip this dialog.",
    "Preview",
];
