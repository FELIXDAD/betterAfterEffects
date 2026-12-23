//! What a project says when it opens without some of its footage: AE's
//! warning, the files' names, and how they are found again. (An After Effects
//! project says it with what else is missing: `ae_import`.)

use bae_ui::{PanelContext, tr};

use super::{Dialog, SharedDialogs};
use crate::footage_status::FootageStatus;

/// AE's `$$$/AE/Egg/Dialog/Progress/ProjectLoad/…`.
pub(super) const WARNINGS: &str = "Warnings were encountered while opening the project.";
const MISSING: &str = "{n} file(s) missing since the project was last saved.";
const MORE: &str = "… and {n} more";
const FIND: &str = "To find one, double-click it in the Project panel and choose its file. The others that moved along with it are found too.";

/// Names listed before the rest is only counted.
const NAMED: usize = 8;

pub(crate) const ZH: &[(&str, &str)] = &[
    (WARNINGS, "打开项目时遇到警告。"),
    (MISSING, "上次保存此项目之后，{n} 个文件丢失。"),
    (MORE, "……还有 {n} 个"),
    (
        FIND,
        "在“项目”面板里双击缺失的素材，选中它现在的文件。和它一起搬走的其他素材会自动找回。",
    ),
];

/// The part of the warning about the footage called `names`.
pub(super) fn text(names: &[&str]) -> String {
    let mut text = tr(MISSING).replace("{n}", &names.len().to_string());
    // One more takes no more room than saying so.
    let listed = if names.len() == NAMED + 1 {
        names.len()
    } else {
        names.len().min(NAMED)
    };
    for name in &names[..listed] {
        text.push_str("\n• ");
        text.push_str(name);
    }
    if listed < names.len() {
        text.push('\n');
        text.push_str(&tr(MORE).replace("{n}", &(names.len() - listed).to_string()));
    }
    text.push_str("\n\n");
    text.push_str(tr(FIND));
    text
}

impl SharedDialogs {
    /// A project was opened (`warn`: not a new one, nor one that says what is
    /// missing by itself): its footage is looked for in the background, and
    /// the user is told once what is not found.
    pub fn check_project_footage(&self, warn: bool) {
        self.lock().pending_footage = warn;
    }
}

pub(super) fn warning(
    pending: &mut bool,
    ctx: &egui::Context,
    cx: &PanelContext<'_>,
) -> Option<Dialog> {
    if !*pending {
        return None;
    }
    let items = FootageStatus::shared(ctx)
        .snapshot(cx.stage, cx.resources, ctx)?
        .missing(cx.stage);
    *pending = false;
    if items.is_empty() {
        return None;
    }
    let names: Vec<String> = items
        .iter()
        .map(|item| bae_motion::query::display_name_of(cx.stage, item))
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    Some(Dialog::Alert {
        title: tr("Open Project").to_owned(),
        message: format!("{}\n\n{}", tr(WARNINGS), text(&names)),
    })
}
