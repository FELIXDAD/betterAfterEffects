//! AE's Crash Repair Options: the launch after a crash asks how to go on. BAE
//! draws it itself, the same on every platform (title, text and buttons in
//! AE 26's words), and adds Open Project when the crash left a recovery copy.

use std::path::PathBuf;

use crate::i18n::tr;
use bae_ui::dialog;
use egui::{Align, Layout, vec2};

/// The Settings-style host request the shell answers by restarting in Safe Mode.
pub const START_IN_SAFE_MODE: &str = "crash_repair.start_in_safe_mode";

/// The text: AE 26's crash alert, with what BAE's Safe Mode does.
pub const MESSAGE: &str = "We detected a crash in your last session. Crashes can potentially be caused by faulty plugins. We recommend starting a Safe Mode session in order to diagnose the problem. During a Safe Mode session installed plugins are not loaded.";
/// The recovery copy line (AE 26's words from its crash alert).
pub const COPY_SAVED: &str = "A copy of your project was saved at: {path}.";

/// What the user chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    StartInSafeMode,
    OpenCopy(PathBuf),
    Continue,
}

/// The dialog while it is open.
#[derive(Debug, Clone)]
pub struct CrashRepair {
    copy: Option<PathBuf>,
}

impl CrashRepair {
    /// `copy`: the recovery copy the crash wrote, when it is still on disk.
    pub fn new(copy: Option<PathBuf>) -> Self {
        Self { copy }
    }

    /// Draws the dialog; the choice once a button (or Enter / Esc / the close
    /// button, which mean Continue) closes it.
    pub fn show(&self, ctx: &egui::Context) -> Option<Choice> {
        let id = egui::Id::new("bae.crash-repair-options");
        let shown = dialog::window(ctx, id, tr("Crash Repair Options"), |ui| {
            ui.set_max_width(460.0);
            ui.label(tr(MESSAGE));
            if let Some(copy) = &self.copy {
                ui.add_space(4.0);
                ui.label(tr(COPY_SAVED).replace("{path}", &copy.display().to_string()));
            }
            ui.add_space(8.0);
            let mut choice = None;
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 24.0),
                Layout::right_to_left(Align::Center),
                |ui| {
                    // Right to left: Continue (the default) is the rightmost.
                    let button = |label: &str, default: bool| {
                        let text =
                            egui::RichText::new(tr(label)).color(bae_ui::theme::color::TEXT_STRONG);
                        let b = egui::Button::new(text).min_size(vec2(72.0, 22.0));
                        if default {
                            b.fill(bae_ui::theme::color::ACCENT_DIM)
                        } else {
                            b
                        }
                    };
                    if ui.add(button("Continue", true)).clicked() {
                        choice = Some(Choice::Continue);
                    }
                    if let Some(copy) = &self.copy
                        && ui.add(button("Open Project", false)).clicked()
                    {
                        choice = Some(Choice::OpenCopy(copy.clone()));
                    }
                    if ui.add(button("Start in Safe Mode", false)).clicked() {
                        choice = Some(Choice::StartInSafeMode);
                    }
                },
            );
            choice.or_else(|| {
                (dialog::keys(ui.ctx(), true) != dialog::Outcome::None).then_some(Choice::Continue)
            })
        });
        match shown {
            Some(choice) => choice,
            None if dialog::closed_by_title_bar(ctx, id) => Some(Choice::Continue),
            None => None,
        }
    }
}
