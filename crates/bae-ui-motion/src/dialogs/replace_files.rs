//! AE's question when Render would write over files that are already there.

use std::path::PathBuf;

use bae_ui::{PanelContext, tr};

/// The open question.
#[derive(Clone, Debug)]
pub struct ReplaceFiles {
    message: String,
}

/// Asks before the queued items replace `files`; Overwrite starts the render.
pub(crate) fn ask(cx: &PanelContext<'_>, files: &[PathBuf]) {
    super::open(
        cx.resources,
        super::Dialog::ReplaceFiles(ReplaceFiles {
            message: question(files, tr),
        }),
    );
}

/// AE's words for one, two and more files. The first is named with its
/// folder: its name alone does not say which file it is.
pub(crate) fn question(files: &[PathBuf], tr: fn(&'static str) -> &'static str) -> String {
    let template = match files.len() {
        0 | 1 => "The file “@0” already exists. Do you want to overwrite it?",
        2 => "The file “@0” and 1 other file already exist. Do you want to overwrite them?",
        _ => "The file “@0” and @1 other files already exist. Do you want to overwrite them?",
    };
    let first = files.first().map(|f| f.display().to_string());
    tr(template)
        .replace("@1", &files.len().saturating_sub(1).to_string())
        .replace("@0", &first.unwrap_or_default())
}

impl ReplaceFiles {
    /// Draws the question; returns whether it stays open.
    pub(super) fn ui(&self, ctx: &egui::Context, cx: &PanelContext<'_>) -> bool {
        use bae_ui::dialog::{self, Outcome};
        let id = egui::Id::new("bae-ui-motion.replace-files");
        let shown = dialog::window(ctx, id, tr("Overwrite Files"), |ui| {
            ui.set_max_width(420.0);
            ui.label(&self.message);
            ui.add_space(8.0);
            dialog::buttons_labeled(ui, true, tr("Overwrite"), tr("Cancel"))
        });
        let outcome = match shown {
            Some(outcome) => outcome,
            None if dialog::closed_by_title_bar(ctx, id) => Outcome::Cancel,
            None => Outcome::None,
        };
        if outcome == Outcome::Ok {
            crate::render_queue::render_now(cx);
        }
        outcome == Outcome::None
    }
}

/// Chinese strings (the questions are AE's own, from its zh_CN dictionary).
pub(crate) const ZH: &[(&str, &str)] = &[
    ("Overwrite Files", "覆盖文件"),
    ("Overwrite", "覆盖"),
    (
        "The file “@0” already exists. Do you want to overwrite it?",
        "文件“@0”已存在。是否覆盖？",
    ),
    (
        "The file “@0” and 1 other file already exist. Do you want to overwrite them?",
        "文件“@0”和另外 1 个文件已存在。是否覆盖？",
    ),
    (
        "The file “@0” and @1 other files already exist. Do you want to overwrite them?",
        "文件“@0”和另外 @1 个文件已存在。是否覆盖？",
    ),
];
