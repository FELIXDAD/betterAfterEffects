//! File ▸ Export ▸ Frame as PDF… / SVG…: what becomes of the texts. OK asks for the file.

use bae_ui::dialog::{self, Outcome};
use bae_ui::{PanelContext, tr};
use egui::{Id, Ui};
use serde_json::json;

use super::fields;
use crate::artwork::Format;
use crate::session::SharedSession;

/// The open dialog.
#[derive(Clone, Copy, Debug)]
pub struct FrameExport {
    format: Format,
    outlines: bool,
}

impl FrameExport {
    pub(crate) fn new(format: Format) -> Self {
        FrameExport {
            format,
            outlines: false,
        }
    }

    pub(crate) fn ui(
        &mut self,
        ctx: &egui::Context,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
    ) -> bool {
        let id = Id::new("bae-ui-motion.frame-export");
        let title = tr(self.format.title());
        match dialog::window(ctx, id, title, |ui| self.body(ui)) {
            Some(Outcome::Ok) => {
                let params = json!({ "outlines": self.outlines });
                crate::artwork::export(cx, session, self.format, &params);
                false
            }
            Some(Outcome::Cancel) => false,
            Some(Outcome::None) => true,
            None => !dialog::closed_by_title_bar(ctx, id),
        }
    }

    fn body(&mut self, ui: &mut Ui) -> Outcome {
        fields::rows(ui);
        ui.set_width(340.0);
        dialog::group(ui, tr("Text"), |ui| {
            for (outlines, label) in [(false, KEEP), (true, OUTLINES)] {
                bae_ui::widgets::radio_value(ui, &mut self.outlines, outlines, tr(label));
            }
        });
        ui.add_space(6.0);
        ui.add(egui::Label::new(tr(PICTURES)).wrap());
        fields::buttons(ui, true)
    }
}

const KEEP: &str = "Keep as text that can be edited";
const OUTLINES: &str = "Convert to outlines";
const PICTURES: &str = "Layers that cannot be outlines (effects, footage, 3D) are placed as pictures and listed afterwards.";

/// English strings of the dialog (i18n completeness test).
#[cfg(test)]
pub(crate) const STRINGS: &[&str] = &[
    "Export Frame as PDF",
    "Export Frame as SVG",
    "Text",
    KEEP,
    OUTLINES,
    PICTURES,
];
