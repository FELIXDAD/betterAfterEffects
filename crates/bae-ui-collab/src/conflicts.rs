//! What the others' edits did to ours on a shared project, for people:
//! a notice when someone changed the same property at the same time (spec
//! 6.4 `ConcurrentEdit`), and after a reconnect the window listing what
//! merged, opened from the notice ("Changes While You Were Offline",
//! `MergeSummary`): our edits that
//! were kept or replaced, what became of the layers we created or deleted,
//! and what the others changed, by layer. Nothing here changes the project.

use bae_model::{AuthorId, PrimPath, Stage};
use bae_motion::query;
use bae_sync::{ConcurrentEdit, ConflictOutcome, MergeSummary, OfflinePrimChange};
use bae_ui::dialog::{self, Outcome};
use bae_ui::history::AuthorNames;
use bae_ui::theme::{self, color};
use bae_ui::tr;
use egui::Ui;

use crate::panel::{attr_name, by_layer, change_row, owner};

/// "Title ▸ Opacity": a property by its layer (or item) and name.
pub(crate) fn property(stage: &Stage, path: &PrimPath, attr: &str) -> String {
    let layer = owner(path);
    let mut parts = vec![query::display_name_of(stage, &layer)];
    if *path != layer {
        parts.push(query::display_name_of(stage, path));
    }
    parts.push(attr_name(attr));
    parts.join(" ▸ ")
}

/// A person's name for the texts: the name they go by (`names`), else
/// their account name ("Unknown" when the history does not say).
fn who(author: Option<&AuthorId>, me: &AuthorId, names: &AuthorNames) -> String {
    match author {
        Some(a) => bae_ui::history::author_label_named(Some(a), me, Some(names)).0,
        None => tr("Unknown").to_owned(),
    }
}

/// The notice for an edit someone else's met (people by the name they go
/// by, `names`).
pub fn notice_text(
    stage: &Stage,
    edit: &ConcurrentEdit,
    me: &AuthorId,
    names: &AuthorNames,
) -> String {
    let winner = who(edit.winner.as_ref(), me, names);
    let what = property(stage, &edit.path, &edit.attr);
    let (template, person, thing) = match edit.outcome {
        ConflictOutcome::Overridden if edit.concurrent => (
            "{who} changed {what} at the same time; their value is used.",
            winner,
            what,
        ),
        ConflictOutcome::Overridden => ("{who} changed {what} after you.", winner, what),
        ConflictOutcome::Kept => (
            "{who} also changed {what}; your value is used.",
            edit.others
                .iter()
                .map(|a| who(Some(a), me, names))
                .collect::<Vec<_>>()
                .join(", "),
            what,
        ),
        ConflictOutcome::PrimRemoved => (
            "{who} deleted {what}, which you were changing.",
            winner,
            query::display_name_of(stage, &owner(&edit.path)),
        ),
    };
    tr(template)
        .replace("{who}", &person)
        .replace("{what}", &thing)
}

/// The notice after a reconnect; the window ([`summary_ui`]) says more.
pub(crate) fn reconnect_text(summary: &MergeSummary) -> String {
    match summary.conflicts() {
        0 => tr("Back online. Changes made meanwhile are merged.").to_owned(),
        n => tr("Back online. {n} of your changes were replaced by others'.")
            .replace("{n}", &n.to_string()),
    }
}

/// What a reconnect merged, for who asks.
pub(crate) fn summary_ui(
    ctx: &egui::Context,
    id: egui::Id,
    summary: &MergeSummary,
    stage: &Stage,
    me: &AuthorId,
    names: &AuthorNames,
) -> Option<()> {
    let shown = dialog::window(ctx, id, tr("Changes While You Were Offline"), |ui| {
        ui.set_width(520.0);
        ui.label(
            tr("{kept} of your changes kept, {replaced} replaced by others.")
                .replace("{kept}", &summary.kept.len().to_string())
                .replace("{replaced}", &summary.conflicts().to_string()),
        );
        ui.add_space(8.0);
        egui::ScrollArea::vertical()
            .max_height(360.0)
            .auto_shrink([false, true])
            .show(ui, |ui| body(ui, summary, stage, me, names));
        ui.add_space(8.0);
        let mut out = Outcome::None;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if dialog::pill(ui, tr("OK"), true, true).clicked() {
                out = Outcome::Ok;
            }
        });
        if out == Outcome::None {
            out = dialog::keys(ui.ctx(), true);
        }
        out
    });
    match shown {
        Some(Outcome::None) => None,
        None if !dialog::closed_by_title_bar(ctx, id) => None,
        _ => Some(()),
    }
}

fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(egui::RichText::new(text).strong().color(color::TEXT_STRONG));
}

fn line(ui: &mut Ui, text: String) {
    ui.label(
        egui::RichText::new(format!("    {text}"))
            .size(theme::metrics::SMALL_FONT_SIZE)
            .color(color::TEXT),
    );
}

fn body(ui: &mut Ui, s: &MergeSummary, stage: &Stage, me: &AuthorId, names: &AuthorNames) {
    let replaced: Vec<_> = s.overridden.iter().collect();
    if !replaced.is_empty() {
        heading(ui, tr("Replaced by others"));
        for e in replaced {
            let by = who(e.winner.as_ref(), me, names);
            line(
                ui,
                if e.prim_removed {
                    tr("{what}: deleted by {who}")
                        .replace("{what}", &query::display_name_of(stage, &owner(&e.path)))
                } else {
                    tr("{what}: {who}'s value is used")
                        .replace("{what}", &property(stage, &e.path, &e.attr))
                }
                .replace("{who}", &by),
            );
        }
    }
    if !s.prims.is_empty() {
        heading(ui, tr("Items you added or deleted"));
        for p in &s.prims {
            let by: Vec<String> = p.by.iter().map(|a| who(Some(a), me, names)).collect();
            let text = match p.change {
                OfflinePrimChange::Added => tr("{what}: added"),
                OfflinePrimChange::AddedButRemoved => {
                    tr("{what}: added, but {who} deleted what it was in")
                }
                OfflinePrimChange::Removed => tr("{what}: deleted"),
                OfflinePrimChange::RemovedButChanged => {
                    tr("{what}: deleted, with what {who} changed in it")
                }
                OfflinePrimChange::RemovalUndone => {
                    tr("{what}: back, because {who} moved it at the same time")
                }
            };
            line(
                ui,
                text.replace("{what}", &query::display_name_of(stage, &p.path))
                    .replace("{who}", &by.join(", ")),
            );
        }
    }
    if !s.kept.is_empty() {
        heading(ui, tr("Your changes kept"));
        for e in &s.kept {
            let mut text = property(stage, &e.path, &e.attr);
            if !e.others.is_empty() {
                let others: Vec<String> =
                    e.others.iter().map(|a| who(Some(a), me, names)).collect();
                text.push_str(&tr(" (also changed by {who})").replace("{who}", &others.join(", ")));
            }
            line(ui, text);
        }
    }
    if !s.merged.is_empty() {
        heading(ui, tr("Changes by others"));
        for (layer, changes) in by_layer(&s.merged) {
            ui.label(
                egui::RichText::new(query::display_name_of(stage, &layer))
                    .color(color::TEXT_STRONG),
            );
            for d in changes {
                change_row(ui, stage, &layer, d, me, names);
            }
        }
    }
}

/// Chinese strings.
pub(crate) const ZH: &[(&str, &str)] = &[
    ("Unknown", "未知"),
    (
        "{who} changed {what} at the same time; their value is used.",
        "{who} 同时修改了 {what}，现在使用对方的值。",
    ),
    (
        "{who} changed {what} after you.",
        "{who} 在您之后修改了 {what}。",
    ),
    (
        "{who} also changed {what}; your value is used.",
        "{who} 也修改了 {what}，现在使用您的值。",
    ),
    (
        "{who} deleted {what}, which you were changing.",
        "{who} 删除了您正在修改的 {what}。",
    ),
    ("Changes While You Were Offline", "离线期间的修改"),
    (
        "Back online. Changes made meanwhile are merged.",
        "已重新连上，期间的修改都已合并。",
    ),
    (
        "Back online. {n} of your changes were replaced by others'.",
        "已重新连上，您有 {n} 项修改被别人的替换。",
    ),
    (
        "{kept} of your changes kept, {replaced} replaced by others.",
        "您的修改保留了 {kept} 项，被他人替换 {replaced} 项。",
    ),
    ("Replaced by others", "被他人替换"),
    ("{what}: deleted by {who}", "{what}：已被 {who} 删除"),
    ("{what}: {who}'s value is used", "{what}：使用 {who} 的值"),
    ("Items you added or deleted", "您添加或删除的项"),
    ("{what}: added", "{what}：已添加"),
    (
        "{what}: added, but {who} deleted what it was in",
        "{what}：已添加，但 {who} 删除了它所在的位置",
    ),
    ("{what}: deleted", "{what}：已删除"),
    (
        "{what}: deleted, with what {who} changed in it",
        "{what}：已删除，{who} 在其中的修改也随之删除",
    ),
    (
        "{what}: back, because {who} moved it at the same time",
        "{what}：已恢复，因为 {who} 同时移动了它",
    ),
    ("Your changes kept", "保留的修改"),
    (" (also changed by {who})", "（{who} 也修改过）"),
    ("Changes by others", "他人的修改"),
];
