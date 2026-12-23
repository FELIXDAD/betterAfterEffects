//! File ▸ Branches ▸ Merge…: which line goes into which, which side's change
//! stays where both changed the same thing, and a preview of what the merge
//! does (worked out by the document on another thread, `bae_sync::prepare_merge`).
//! Merging switches to the line merged into; Edit ▸ Undo takes it back.

use bae_motion::query;
use bae_sync::{ConflictKind, Line, MergeChoices, MergeConflict, MergeReport, Prefer};
use bae_ui::dialog::{self, Choice, Outcome};
use bae_ui::theme::{self, color};
use bae_ui::{PanelContext, tr};
use egui::Ui;

use crate::conflicts::property;
use crate::panel::{by_layer, change_row, owner};
use crate::versions::{MergePreview, SharedVersions, Versions, ids, line_name};

/// The merge dialog's choices.
#[derive(Clone, Debug)]
pub(crate) struct MergeForm {
    /// Every line and its name.
    lines: Vec<(Line, String)>,
    source: usize,
    target: usize,
    /// For all conflicts, and the ones set by themselves.
    choices: MergeChoices,
}

impl MergeForm {
    /// From a branch: into the line it came from; from the main line: the
    /// newest branch into it.
    pub(crate) fn new(v: &Versions) -> Self {
        let lines: Vec<(Line, String)> = v
            .history
            .lines()
            .into_iter()
            .map(|l| {
                let name = line_name(&v.history, &l);
                (l, name)
            })
            .collect();
        let at = |line: &Line| lines.iter().position(|(l, _)| l == line).unwrap_or(0);
        let (source, target) = match v.line.branch().and_then(|b| v.history.branch(b)) {
            Some(b) => (at(&v.line), at(&b.from)),
            None => (lines.len() - 1, 0),
        };
        MergeForm {
            lines,
            source,
            target,
            choices: MergeChoices::default(),
        }
    }

    pub(crate) fn ui(
        &mut self,
        ctx: &egui::Context,
        id: egui::Id,
        cx: &PanelContext<'_>,
    ) -> Option<Option<(&'static str, serde_json::Value)>> {
        let versions = cx.resources.get::<SharedVersions>()?.clone();
        let distinct = self.source != self.target;
        if distinct {
            self.ask(&versions);
        }
        let shown = dialog::window(ctx, id, tr("Merge"), |ui| {
            ui.set_width(560.0);
            self.choices(ui);
            ui.add_space(10.0);
            let ready = if distinct {
                preview(ui, &versions.lock(), cx, &mut self.choices)
            } else {
                ui.weak(tr("Choose two different branches."));
                false
            };
            ui.add_space(10.0);
            let mut out = Outcome::None;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if dialog::pill(ui, tr("Merge"), ready, true).clicked() {
                    out = Outcome::Ok;
                }
                if dialog::pill(ui, tr("Cancel"), true, false).clicked() {
                    out = Outcome::Cancel;
                }
            });
            if out == Outcome::None {
                out = dialog::keys(ui.ctx(), ready);
            }
            out
        });
        match shown {
            Some(Outcome::Ok) => Some(Some((ids::MERGE, serde_json::Value::Null))),
            Some(Outcome::Cancel) => Some(None),
            None if dialog::closed_by_title_bar(ctx, id) => Some(None),
            _ => None,
        }
    }

    /// Asks the document for this merge's preview unless it has it.
    fn ask(&self, versions: &SharedVersions) {
        let (source, target) = (&self.lines[self.source], &self.lines[self.target]);
        let mut v = versions.lock();
        if v.merge
            .as_ref()
            .is_some_and(|m| m.is(&source.0, &target.0, &self.choices))
        {
            return;
        }
        v.merge = Some(MergePreview {
            source: source.0.clone(),
            target: target.0.clone(),
            choices: self.choices.clone(),
            source_name: source.1.clone(),
            result: None,
        });
    }

    /// "Merge [line] into [line]" and which side's change stays.
    fn choices(&mut self, ui: &mut Ui) {
        let names: Vec<Choice<'_>> = self
            .lines
            .iter()
            .map(|(_, n)| Choice::Item(n.as_str()))
            .collect();
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let mut source = self.source;
        let mut target = self.target;
        dialog::line(ui, dialog::CONTROL_H, |ui| {
            dialog::label_to(ui, 52.0, tr("Merge:"));
            dialog::at_x(ui, 60.0);
            dialog::dropdown(ui, "merge-source", &mut source, &names, 180.0);
            dialog::at_x(ui, 252.0);
            dialog::label_to(ui, 284.0, tr("into:"));
            dialog::at_x(ui, 292.0);
            dialog::dropdown(ui, "merge-target", &mut target, &names, 180.0);
        });
        self.source = source;
        self.target = target;
        ui.add_space(8.0);
        let (s, t) = (&self.lines[self.source].1, &self.lines[self.target].1);
        ui.label(tr("Where both changed the same thing:"));
        ui.add_space(4.0);
        let keep = |name: &str| tr("Keep “{name}”’s change").replace("{name}", name);
        let prefer = &mut self.choices.prefer;
        let a = bae_ui::widgets::radio_value(ui, prefer, Prefer::Source, &keep(s));
        ui.add_space(2.0);
        let b = bae_ui::widgets::radio_value(ui, prefer, Prefer::Target, &keep(t));
        // For all: the choices made one by one go.
        if a.changed() || b.changed() {
            self.choices.each.clear();
        }
    }
}

/// The preview of the merge asked for; whether it can be merged.
fn preview(ui: &mut Ui, v: &Versions, cx: &PanelContext<'_>, choices: &mut MergeChoices) -> bool {
    let Some(m) = &v.merge else { return false };
    match &m.result {
        None => {
            ui.weak(tr("Comparing…"));
            ui.ctx().request_repaint();
            false
        }
        Some(Err(e)) => {
            ui.colored_label(ui.visuals().error_fg_color, e);
            false
        }
        Some(Ok(prepared)) if prepared.is_empty() => {
            ui.weak(tr("“{name}” has nothing new to merge.").replace("{name}", &m.source_name));
            false
        }
        Some(Ok(prepared)) => {
            let target = line_name(&v.history, &m.target);
            report_ui(ui, &prepared.report, &m.source_name, &target, cx, choices);
            true
        }
    }
}

fn report_ui(
    ui: &mut Ui,
    r: &MergeReport,
    source: &str,
    target: &str,
    cx: &PanelContext<'_>,
    choices: &mut MergeChoices,
) {
    ui.label(
        tr("{changes} changes, {conflicts} where both changed the same thing.")
            .replace("{changes}", &r.changes.len().to_string())
            .replace("{conflicts}", &r.conflicts.len().to_string()),
    );
    ui.add_space(6.0);
    egui::ScrollArea::vertical()
        .max_height(300.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            if !r.conflicts.is_empty() {
                heading(ui, tr("Changed on both"));
                for c in &r.conflicts {
                    line(ui, conflict_text(c, source, target, cx));
                    // This one by itself (the preview is worked out again).
                    let mut kept = c.kept;
                    ui.horizontal(|ui| {
                        ui.add_space(24.0);
                        bae_ui::widgets::radio_value(ui, &mut kept, Prefer::Source, source);
                        ui.add_space(8.0);
                        bae_ui::widgets::radio_value(ui, &mut kept, Prefer::Target, target);
                    });
                    if kept != c.kept {
                        let id = c.id();
                        choices.each.retain(|(c, _)| *c != id);
                        if kept != choices.prefer {
                            choices.each.push((id, kept));
                        }
                    }
                }
            }
            if !r.added_sublayers.is_empty() {
                heading(ui, tr("Sublayers added"));
                for id in &r.added_sublayers {
                    line(ui, id.to_string());
                }
            }
            if !r.changes.is_empty() {
                heading(ui, tr("Changes"));
                for (layer, changes) in by_layer(&r.changes) {
                    ui.label(
                        egui::RichText::new(query::display_name_of(cx.stage, &layer))
                            .color(color::TEXT_STRONG),
                    );
                    for d in changes {
                        change_row(
                            ui,
                            cx.stage,
                            &layer,
                            d,
                            cx.author,
                            &bae_ui::history::AuthorNames::of(cx.resources),
                        );
                    }
                }
            }
        });
}

fn conflict_text(c: &MergeConflict, source: &str, target: &str, cx: &PanelContext<'_>) -> String {
    let kept = match c.kept {
        Prefer::Source => source,
        Prefer::Target => target,
    };
    let prim = || query::display_name_of(cx.stage, &owner(&c.path));
    let (template, what) = match &c.kind {
        ConflictKind::Value { attr, .. } => (
            tr("{what}: “{kept}”’s value is used"),
            property(cx.stage, &c.path, attr),
        ),
        ConflictKind::Moved { .. } => (tr("{what}: “{kept}”’s place is used"), prim()),
        ConflictKind::RemovedOnTarget if c.kept == Prefer::Source => (
            tr("{what}: deleted in “{target}”, changed in “{source}”; it comes back"),
            prim(),
        ),
        ConflictKind::RemovedOnTarget => (
            tr("{what}: deleted in “{target}”, changed in “{source}”; it stays deleted"),
            prim(),
        ),
        ConflictKind::RemovedOnSource if c.kept == Prefer::Target => (
            tr("{what}: deleted in “{source}”, changed in “{target}”; it stays"),
            prim(),
        ),
        ConflictKind::RemovedOnSource => (
            tr("{what}: deleted in “{source}”, changed in “{target}”; it is deleted"),
            prim(),
        ),
    };
    template
        .replace("{what}", &what)
        .replace("{kept}", kept)
        .replace("{source}", source)
        .replace("{target}", target)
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

/// Chinese strings.
pub(crate) const ZH: &[(&str, &str)] = &[
    ("Merge", "合并"),
    ("Merge:", "合并:"),
    ("into:", "到:"),
    ("Choose two different branches.", "请选择两个不同的分支。"),
    ("Where both changed the same thing:", "两边都改了同一处时:"),
    ("Keep “{name}”’s change", "保留“{name}”的修改"),
    ("Comparing…", "正在比较…"),
    (
        "“{name}” has nothing new to merge.",
        "“{name}”没有可合并的新内容。",
    ),
    (
        "{changes} changes, {conflicts} where both changed the same thing.",
        "{changes} 处修改，其中 {conflicts} 处两边都改过。",
    ),
    ("Changed on both", "两边都改过"),
    ("Sublayers added", "新增的工程层"),
    ("Changes", "修改"),
    (
        "{what}: “{kept}”’s value is used",
        "{what}：使用“{kept}”的值",
    ),
    (
        "{what}: “{kept}”’s place is used",
        "{what}：使用“{kept}”的位置",
    ),
    (
        "{what}: deleted in “{target}”, changed in “{source}”; it comes back",
        "{what}：在“{target}”中已删除，在“{source}”中有修改；恢复它",
    ),
    (
        "{what}: deleted in “{target}”, changed in “{source}”; it stays deleted",
        "{what}：在“{target}”中已删除，在“{source}”中有修改；保持删除",
    ),
    (
        "{what}: deleted in “{source}”, changed in “{target}”; it stays",
        "{what}：在“{source}”中已删除，在“{target}”中有修改；保留它",
    ),
    (
        "{what}: deleted in “{source}”, changed in “{target}”; it is deleted",
        "{what}：在“{source}”中已删除，在“{target}”中有修改；删除它",
    ),
];
