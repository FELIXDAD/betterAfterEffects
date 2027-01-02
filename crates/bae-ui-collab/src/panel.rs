//! Window ▸ Version History: the project's named versions and automatic
//! snapshots, newest first, under the current version. A version's details
//! list what changed since it; View shows it read-only, Restore puts the
//! project back to it (one step Edit ▸ Undo takes back), Restore This Layer
//! does the same for one layer listed there, Rename… names it
//! (an automatic snapshot is kept that way), Delete removes it. Built like
//! AE's list panels: a header row, 17 pt rows, the panel menu, a footer.

use bae_model::ColdSort as _;
use std::time::{Duration, Instant};

use bae_model::{PrimPath, Stage};
use bae_sync::{Branch, Checkpoint, CheckpointId, Line, PrimChange, PrimDiff};
use bae_ui::Accessible as _;
use bae_ui::dialog::{self, Alert, AlertButton, AlertKind, Outcome};
use bae_ui::theme::{self, color};
use bae_ui::{Panel, PanelContext, tr};
use egui::{Align2, Rect, Sense, Ui, pos2, vec2};

use crate::versions::{SharedVersions, ids, local_time};

const ROW_H: f32 = 17.0;
const HEADER_H: f32 = 20.0;
const FOOTER_H: f32 = 28.0;
/// The row with the line being edited (Branch: …).
const LINE_BAR_H: f32 = 28.0;
/// The name column; the date and author columns follow.
const NAME_W: f32 = 0.5;
const DATE_W: f32 = 112.0;
/// A changed project is compared again once it has been still this long.
const RECOMPARE_AFTER: Duration = Duration::from_millis(1500);

/// The Version History panel (`"version_history"`).
pub(crate) struct VersionHistory {
    /// The panel menu's Show Automatic Snapshots.
    show_auto: bool,
    /// `None`: the current version (the first row).
    selected: Option<CheckpointId>,
    compared: Option<Compared>,
}

/// What changed since a version, as of a revision of the project.
struct Compared {
    id: CheckpointId,
    revision: u64,
    at: Instant,
    diffs: Result<Vec<PrimDiff>, String>,
}

impl VersionHistory {
    pub(crate) fn from_state(state: Option<&serde_json::Value>) -> Self {
        VersionHistory {
            show_auto: state
                .and_then(|s| s.get("show_auto"))
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            selected: None,
            compared: None,
        }
    }

    /// Compares the selected version with the project (`stage`, the current
    /// one): again when the selection changed, or when the project changed
    /// and has been still for a moment.
    fn compare(&mut self, ui: &Ui, versions: &SharedVersions, stage: &Stage) {
        let Some(id) = &self.selected else {
            self.compared = None;
            return;
        };
        let revision = stage.revision();
        let fresh = self
            .compared
            .as_ref()
            .is_some_and(|c| c.id == *id && c.revision == revision);
        if fresh {
            return;
        }
        if let Some(c) = &self.compared
            && c.id == *id
            && c.at.elapsed() < RECOMPARE_AFTER
        {
            ui.ctx().request_repaint_after(RECOMPARE_AFTER);
            return;
        }
        let diffs = versions
            .lock()
            .history
            .diff(stage, id, None)
            .map_err(|e| e.to_string());
        self.compared = Some(Compared {
            id: id.clone(),
            revision,
            at: Instant::now(),
            diffs,
        });
    }
}

impl Panel for VersionHistory {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let Some(versions) = cx.resources.get::<SharedVersions>().cloned() else {
            return;
        };
        let (mut list, viewing, line, branches, preparing) = {
            let v = versions.lock();
            (
                v.history.checkpoints(&v.line),
                v.viewing.clone(),
                v.line.clone(),
                v.history.branches(),
                v.preparing.clone(),
            )
        };
        list.cold_sort_by(|a, b| b.created_ms.cmp(&a.created_ms).then(b.id.0.cmp(&a.id.0)));
        list.retain(|c| self.show_auto || !c.is_auto() || viewing.as_ref() == Some(&c.id));
        if self
            .selected
            .as_ref()
            .is_some_and(|id| !list.iter().any(|c| c.id == *id))
        {
            self.selected = None;
        }
        // The read-only version's stage cannot be compared with the project.
        if viewing.is_none() {
            self.compare(ui, &versions, cx.stage);
        }
        let whole = ui.available_rect_before_wrap();
        let bar = Rect::from_min_size(whole.min, vec2(whole.width(), LINE_BAR_H));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(bar));
        line_bar(&mut child, cx, &line, &branches);
        let full = Rect::from_min_max(pos2(whole.left(), bar.bottom()), whole.max);
        ui.painter().hline(
            full.x_range(),
            full.top(),
            egui::Stroke::new(1.0, color::SEPARATOR),
        );
        let footer = Rect::from_min_max(pos2(full.left(), full.bottom() - FOOTER_H), full.max);
        let details_h = (full.height() * 0.4).clamp(60.0, 240.0);
        let details = Rect::from_min_max(
            pos2(full.left(), footer.top() - details_h),
            pos2(full.right(), footer.top()),
        );
        let list_rect = Rect::from_min_max(full.min, pos2(full.right(), details.top()));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list_rect));
        self.list_ui(&mut child, cx, &list, viewing.as_ref());
        let mut child =
            ui.new_child(egui::UiBuilder::new().max_rect(details.shrink2(vec2(8.0, 4.0))));
        self.details_ui(&mut child, &list, viewing.as_ref(), cx);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(footer));
        match &preparing {
            Some(what) => preparing_ui(&mut child, cx, what),
            None => self.footer_ui(&mut child, cx, &list, viewing.as_ref()),
        }
        ui.painter().hline(
            full.x_range(),
            details.top(),
            egui::Stroke::new(1.0, color::SEPARATOR),
        );
        ui.allocate_rect(whole, Sense::hover());
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        if bae_ui::widgets::checkbox(ui, &mut self.show_auto, tr("Show Automatic Snapshots"))
            .clicked()
        {
            ui.close();
        }
        ui.separator();
        if ui.button(tr("Save Version...")).clicked() {
            cx.invoke(ids::SAVE_VERSION);
            ui.close();
        }
        ui.separator();
        let on_branch = cx
            .resources
            .get::<SharedVersions>()
            .is_some_and(|v| v.lock().line != Line::Main);
        for (id, title, enabled) in [
            (ids::NEW_BRANCH, tr("New Branch..."), true),
            (ids::MERGE_DIALOG, tr("Merge..."), true),
            (ids::RENAME_BRANCH_DIALOG, tr("Rename Branch..."), on_branch),
            (ids::DELETE_BRANCH_DIALOG, tr("Delete Branch..."), on_branch),
        ] {
            if ui.add_enabled(enabled, egui::Button::new(title)).clicked() {
                cx.invoke(id);
                ui.close();
            }
        }
    }

    fn save_state(&self) -> Option<serde_json::Value> {
        Some(serde_json::json!({ "show_auto": self.show_auto }))
    }
}

impl VersionHistory {
    fn list_ui(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        list: &[Checkpoint],
        viewing: Option<&CheckpointId>,
    ) {
        let rect = ui.max_rect();
        let name_w = (rect.width() * NAME_W).max(120.0);
        let columns = [
            (rect.left() + 8.0, tr("Name")),
            (rect.left() + name_w, tr("Date")),
            (rect.left() + name_w + DATE_W, tr("Author")),
        ];
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER_H));
        let p = ui.painter();
        p.hline(
            header.x_range(),
            header.bottom(),
            egui::Stroke::new(1.0, color::SEPARATOR),
        );
        for (x, title) in columns {
            p.text(
                pos2(x, header.center().y),
                Align2::LEFT_CENTER,
                title,
                theme::small(),
                color::TEXT,
            );
        }
        let body = Rect::from_min_max(pos2(rect.left(), header.bottom() + 1.0), rect.max);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                let me = cx.author.clone();
                let names = bae_ui::history::AuthorNames::of(cx.resources);
                // The current version first.
                let current = tr("Current Version").to_owned();
                let resp = self.row(
                    ui,
                    &columns,
                    None,
                    &current,
                    "",
                    "",
                    viewing.is_none(),
                    false,
                );
                if bae_ui::clicks::double_clicked(&resp) && viewing.is_some() {
                    cx.invoke(ids::RETURN);
                }
                for c in list {
                    let (name, dim) = shown_name(c);
                    let author =
                        bae_ui::history::author_label_named(Some(&c.author), &me, Some(&names)).0;
                    let time = local_time(c.created_ms);
                    let shown = viewing == Some(&c.id);
                    let resp =
                        self.row(ui, &columns, Some(&c.id), &name, &time, &author, shown, dim);
                    if bae_ui::clicks::double_clicked(&resp) && !shown {
                        cx.invoke_with(ids::VIEW, serde_json::json!({ "id": c.id.0 }));
                    }
                    bae_ui::native_menu::context_menu(&resp, &mut |ui| {
                        self.selected = Some(c.id.clone());
                        row_menu(ui, cx, c, shown);
                    });
                }
            });
    }

    /// One row; clicking selects it. `shown`: the version the project shows
    /// (a check before its name, like AE's current-item marks).
    #[allow(clippy::too_many_arguments)]
    fn row(
        &mut self,
        ui: &mut Ui,
        columns: &[(f32, &str); 3],
        id: Option<&CheckpointId>,
        name: &str,
        time: &str,
        author: &str,
        shown: bool,
        dim: bool,
    ) -> egui::Response {
        let (rect, resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
        let selected = self.selected.as_ref() == id;
        if resp.clicked() || resp.secondary_clicked() {
            self.selected = id.cloned();
        }
        let p = ui.painter();
        if selected {
            p.rect_filled(rect, 0.0, color::ROW_SELECTED);
        } else if resp.hovered() {
            p.rect_filled(rect, 0.0, color::HOVER);
        }
        let ink = if dim { color::TEXT_DIM } else { color::TEXT };
        if shown {
            p.text(
                pos2(columns[0].0 - 2.0, rect.center().y),
                Align2::RIGHT_CENTER,
                "•",
                theme::body(),
                color::ACCENT,
            );
        }
        let clip = |x: f32, next: f32| {
            Rect::from_min_max(pos2(x, rect.top()), pos2(next - 6.0, rect.bottom()))
        };
        for (i, text) in [name, time, author].into_iter().enumerate() {
            let x = columns[i].0;
            let next = columns.get(i + 1).map_or(rect.right(), |c| c.0);
            p.with_clip_rect(clip(x, next)).text(
                pos2(x, rect.center().y),
                Align2::LEFT_CENTER,
                text,
                theme::body(),
                if i == 0 { ink } else { color::TEXT_DIM },
            );
        }
        let text = [name, time, author].join(" ");
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, &text)
        });
        resp
    }

    fn details_ui(
        &self,
        ui: &mut Ui,
        list: &[Checkpoint],
        viewing: Option<&CheckpointId>,
        cx: &mut PanelContext<'_>,
    ) {
        let Some(c) = self
            .selected
            .as_ref()
            .and_then(|id| list.iter().find(|c| c.id == *id))
        else {
            if let Some(id) = viewing
                && let Some(c) = list.iter().find(|c| c.id == *id)
            {
                ui.label(tr("Showing “{name}” (read-only).").replace("{name}", &shown_name(c).0));
                if ui.link(tr("Return to Current Version")).clicked() {
                    cx.invoke(ids::RETURN);
                }
            }
            return;
        };
        if !c.note.is_empty() {
            ui.label(egui::RichText::new(&c.note).color(color::TEXT_STRONG));
            ui.add_space(4.0);
        }
        if viewing.is_some() {
            ui.weak(tr(
                "Return to the current version to see what changed since this one.",
            ));
            return;
        }
        let Some(compared) = self.compared.as_ref().filter(|x| x.id == c.id) else {
            return;
        };
        match &compared.diffs {
            Err(error) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            Ok(diffs) if diffs.is_empty() => {
                ui.weak(tr("No changes since this version."));
            }
            Ok(diffs) => {
                ui.label(tr("Changes since this version:"));
                let me = cx.author.clone();
                let names = bae_ui::history::AuthorNames::of(cx.resources);
                let read_only = bae_ui::ProjectReadOnly::of(cx.resources);
                egui::ScrollArea::vertical()
                    .id_salt("version-diff")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // By layer (the comp and other items by themselves),
                        // each line what changed and who changed it.
                        for (owner, changes) in by_layer(diffs) {
                            let name = owner_name(cx.stage, &owner, &changes);
                            let restore = restorable_layer(&owner, &changes);
                            let header = ui.horizontal(|ui| {
                                let label = ui.label(
                                    egui::RichText::new(&name)
                                        .strong()
                                        .color(color::TEXT_STRONG),
                                );
                                if !restore {
                                    return false;
                                }
                                let mut asked = false;
                                bae_ui::native_menu::context_menu(&label, &mut |ui| {
                                    if ui
                                        .add_enabled(
                                            !read_only,
                                            egui::Button::new(tr(RESTORE_LAYER)),
                                        )
                                        .clicked()
                                    {
                                        asked = true;
                                        ui.close();
                                    }
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let b = ui.add_enabled(
                                            !read_only,
                                            egui::Button::new(
                                                egui::RichText::new(tr(RESTORE_LAYER))
                                                    .size(theme::metrics::SMALL_FONT_SIZE),
                                            )
                                            .small(),
                                        );
                                        asked |= b
                                            .labeled(
                                                egui::WidgetType::Button,
                                                &format!("{} {name}", tr(RESTORE_LAYER)),
                                            )
                                            .clicked();
                                    },
                                );
                                asked
                            });
                            if header.inner {
                                let name = layer_name_at(cx, c, &owner).unwrap_or(name);
                                ask(cx, Ask::RestoreLayer(c.clone(), owner.clone(), name));
                            }
                            for d in changes {
                                change_row(ui, cx.stage, &owner, d, &me, &names);
                            }
                        }
                    });
            }
        }
    }

    fn footer_ui(
        &self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        list: &[Checkpoint],
        viewing: Option<&CheckpointId>,
    ) {
        let rect = ui.max_rect();
        ui.painter().hline(
            rect.x_range(),
            rect.top(),
            egui::Stroke::new(1.0, color::SEPARATOR),
        );
        let selected = self
            .selected
            .as_ref()
            .and_then(|id| list.iter().find(|c| c.id == *id));
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(vec2(8.0, 2.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        row.spacing_mut().item_spacing.x = 6.0;
        if dialog::button(&mut row, tr("Save Version..."), 0.0).clicked() {
            cx.invoke(ids::SAVE_VERSION);
        }
        let shown = selected.is_some_and(|c| viewing == Some(&c.id));
        if let Some(c) = selected {
            let view = if shown {
                tr("Return")
            } else {
                tr("View Version")
            };
            if dialog::button(&mut row, view, 0.0).clicked() {
                if shown {
                    cx.invoke(ids::RETURN);
                } else {
                    cx.invoke_with(ids::VIEW, serde_json::json!({ "id": c.id.0 }));
                }
            }
            // The document refuses it too; greyed so that it shows.
            let writable = !bae_ui::ProjectReadOnly::of(cx.resources);
            if row
                .add_enabled_ui(writable, |ui| dialog::button(ui, tr("Restore..."), 0.0))
                .inner
                .clicked()
            {
                ask(cx, Ask::Restore(c.clone()));
            }
        } else if viewing.is_some()
            && dialog::button(&mut row, tr("Return to Current Version"), 0.0).clicked()
        {
            cx.invoke(ids::RETURN);
        }
    }
}

/// The footer while a rollback is being prepared (the version as it was
/// is being made on another thread): what, and Cancel.
fn preparing_ui(ui: &mut Ui, cx: &mut PanelContext<'_>, what: &str) {
    let rect = ui.max_rect();
    ui.painter().hline(
        rect.x_range(),
        rect.top(),
        egui::Stroke::new(1.0, color::SEPARATOR),
    );
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(vec2(8.0, 2.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    row.spacing_mut().item_spacing.x = 6.0;
    row.add(egui::Spinner::new());
    row.label(tr("Preparing “{name}”...").replace("{name}", what));
    if dialog::button(&mut row, tr("Cancel"), 0.0).clicked() {
        cx.invoke(ids::CANCEL_RESTORE);
    }
    // The spinner turns while the worker makes it.
    row.ctx()
        .request_repaint_after(std::time::Duration::from_millis(100));
}

/// The line being edited, which the list shows the versions of: a dropdown
/// that switches to another line, and New Branch… and Merge….
fn line_bar(ui: &mut Ui, cx: &mut PanelContext<'_>, line: &Line, branches: &[Branch]) {
    let rect = ui.max_rect();
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(vec2(8.0, 2.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    row.spacing_mut().item_spacing.x = 6.0;
    row.label(egui::RichText::new(tr("Branch:")).color(color::TEXT));
    let main = tr("Main Line").to_owned();
    let names: Vec<&str> = std::iter::once(main.as_str())
        .chain(branches.iter().map(|b| b.name.as_str()))
        .collect();
    let choices: Vec<dialog::Choice<'_>> = names.iter().map(|n| dialog::Choice::Item(n)).collect();
    let mut selected = line
        .branch()
        .and_then(|id| branches.iter().position(|b| b.id == *id))
        .map_or(0, |i| i + 1);
    if dialog::dropdown(
        &mut row,
        "version-history-line",
        &mut selected,
        &choices,
        160.0,
    )
    .labeled(egui::WidgetType::ComboBox, tr("Branch:"))
    .changed()
    {
        let to = selected
            .checked_sub(1)
            .map_or("", |i| branches[i].id.as_str());
        cx.invoke_with(ids::SWITCH, serde_json::json!({ "line": to }));
    }
    if dialog::button(&mut row, tr("New Branch..."), 0.0).clicked() {
        cx.invoke(ids::NEW_BRANCH);
    }
    if !branches.is_empty() && dialog::button(&mut row, tr("Merge..."), 0.0).clicked() {
        cx.invoke(ids::MERGE_DIALOG);
    }
}

/// A checkpoint's name in the list: an automatic snapshot by its kind (its
/// stored name is only for older versions of BAE), dimmed.
pub(crate) fn shown_name(c: &Checkpoint) -> (String, bool) {
    if c.is_auto() {
        (tr("Automatic Snapshot").to_owned(), true)
    } else {
        (c.name.clone(), false)
    }
}

/// A row's context menu.
fn row_menu(ui: &mut Ui, cx: &mut PanelContext<'_>, c: &Checkpoint, shown: bool) {
    let id = serde_json::json!({ "id": c.id.0 });
    if shown {
        if ui.button(tr("Return to Current Version")).clicked() {
            cx.invoke(ids::RETURN);
            ui.close();
        }
    } else if ui.button(tr("View Version")).clicked() {
        cx.invoke_with(ids::VIEW, id);
        ui.close();
    }
    let writable = !bae_ui::ProjectReadOnly::of(cx.resources);
    if ui
        .add_enabled(writable, egui::Button::new(tr("Restore...")))
        .clicked()
    {
        ask(cx, Ask::Restore(c.clone()));
        ui.close();
    }
    if ui.button(tr("New Branch from This Version...")).clicked() {
        ask(cx, Ask::NewBranch(Some(c.clone())));
        ui.close();
    }
    ui.separator();
    let rename = if c.is_auto() {
        tr("Keep Snapshot...")
    } else {
        tr("Rename...")
    };
    if ui.button(rename).clicked() {
        ask(cx, Ask::Rename(c.clone()));
        ui.close();
    }
    if ui.button(tr("Delete...")).clicked() {
        ask(cx, Ask::Delete(c.clone()));
        ui.close();
    }
}

/// The button and menu item on a layer of a version's details.
pub(crate) const RESTORE_LAYER: &str = "Restore This Layer...";

/// A layer of the details that Restore This Layer can bring back: a layer
/// (`…/layers/<layer>`, not the comp or another item) that existed in the
/// version (not one added since).
pub(crate) fn restorable_layer(owner: &PrimPath, changes: &[&PrimDiff]) -> bool {
    owner.layer().as_ref() == Some(owner)
        && !changes
            .iter()
            .any(|d| d.path == *owner && d.change == PrimChange::Added)
}

/// A layer's name at version `c` (one deleted since is not in the project).
fn layer_name_at(cx: &PanelContext<'_>, c: &Checkpoint, layer: &PrimPath) -> Option<String> {
    if cx.stage.prim(layer).is_some() {
        return None;
    }
    let versions = cx.resources.get::<SharedVersions>()?;
    let view = versions.lock().history.view(cx.stage, &c.id).ok()?;
    view.stage()
        .prim(layer)
        .map(|_| bae_motion::query::display_name_of(view.stage(), layer))
}

/// The layer a changed prim belongs to (`…/layers/<layer>`), else the prim.
pub(crate) fn owner(path: &PrimPath) -> PrimPath {
    path.layer().unwrap_or_else(|| path.clone())
}

/// The changes grouped by [`owner`], in the order they first appear. What only
/// holds others (`effects`, `comps`) is left out: nobody added or deleted that.
pub(crate) fn by_layer(diffs: &[PrimDiff]) -> Vec<(PrimPath, Vec<&PrimDiff>)> {
    let mut groups: Vec<(PrimPath, Vec<&PrimDiff>)> = Vec::new();
    for d in diffs {
        let top = d.path.parent().is_some_and(|p| p.is_root());
        let holder = match d.path.name() {
            "comps" | "assets" => top,
            _ => d.attrs.is_empty() && d.fields.is_empty() && d.name.is_none(),
        };
        if holder && matches!(d.change, PrimChange::Added | PrimChange::Removed) {
            continue;
        }
        let o = owner(&d.path);
        match groups.iter_mut().find(|(g, _)| *g == o) {
            Some((_, list)) => list.push(d),
            None => groups.push((o, vec![d])),
        }
    }
    groups
}

/// What the owner of `changes` ([`by_layer`]) is called, also when it is gone.
pub(crate) fn owner_name(stage: &Stage, owner: &PrimPath, changes: &[&PrimDiff]) -> String {
    bae_ui::names::prim(stage, owner)
        .or_else(|| changes.iter().find(|d| d.path == *owner)?.name.clone())
        .unwrap_or_else(|| owner.name().to_owned())
}

/// What attributes of a prim are called, one after the other, each name once.
pub(crate) fn listed(names: impl Iterator<Item = String>, most: usize) -> String {
    let mut list: Vec<String> = Vec::new();
    for name in names {
        if !list.contains(&name) {
            list.push(name);
        }
    }
    if list.len() > most {
        list.truncate(most);
        list.push("…".to_owned());
    }
    list.join(tr(", "))
}

/// One line under a layer: what changed (a part of it, its properties) and
/// who changed it.
pub(crate) fn change_row(
    ui: &mut Ui,
    stage: &Stage,
    owner: &PrimPath,
    d: &PrimDiff,
    me: &bae_model::AuthorId,
    names: &bae_ui::history::AuthorNames,
) {
    let change = match &d.change {
        PrimChange::Added => tr("Added"),
        PrimChange::Removed => tr("Deleted"),
        PrimChange::Modified => tr("Changed"),
        PrimChange::Moved { .. } => tr("Moved"),
    };
    let mut line = change.to_owned();
    if d.path != *owner {
        let name = bae_ui::names::prim(stage, &d.path).unwrap_or_else(|| {
            let (title, effect) = (d.name.as_deref(), d.match_name.as_deref());
            bae_ui::names::called(title, None, effect, d.path.name())
        });
        line.push_str(&format!("  {name}"));
    }
    // (All that is new of something new says nothing.)
    if matches!(d.change, PrimChange::Modified | PrimChange::Moved { .. }) {
        let attrs = (d.attrs.iter()).map(|a| bae_ui::names::property(stage, &d.path, a));
        let what = listed(attrs, usize::MAX);
        if !what.is_empty() {
            line.push_str(&format!("  {what}"));
        }
    }
    let who: Vec<String> = d
        .authors
        .iter()
        .map(|a| bae_ui::history::author_label_named(Some(a), me, Some(names)).0)
        .collect();
    if !who.is_empty() {
        line.push_str(&format!(" — {}", who.join(tr(", "))));
    }
    ui.label(
        egui::RichText::new(format!("    {line}"))
            .size(theme::metrics::SMALL_FONT_SIZE)
            .color(color::TEXT),
    );
}

/// A question or a name the panel asks for, in a dialog.
pub(crate) enum Ask {
    Teams(Box<crate::teams::List>),
    Invite(Box<crate::invite::Form>),
    Setup(Box<crate::setup::Form>),
    /// File ▸ Save Version…: a name and a note for the current version.
    Save,
    Rename(Checkpoint),
    Restore(Checkpoint),
    /// One layer (its path, its name) back to a version.
    RestoreLayer(Checkpoint, PrimPath, String),
    Delete(Checkpoint),
    /// A name and a note for a branch of the line being edited, or of a
    /// version.
    NewBranch(Option<Checkpoint>),
    RenameBranch(Branch),
    DeleteBranch(Branch),
    Merge(crate::merge::MergeForm),
    Hub(crate::hub::HubForm),
    /// Window ▸ Activity Log: the project back to before an entry.
    GoBack(crate::activity::TakeBack),
    /// Window ▸ Activity Log: one entry taken back alone.
    UndoOne(crate::activity::TakeBack),
}

/// The question before going back from the Activity Log: Cancel, or
/// `button` sending `invocation`.
fn take_back(
    ctx: &egui::Context,
    id: egui::Id,
    t: &crate::activity::TakeBack,
    (button, invocation): (&str, &'static str),
) -> Option<Option<(&'static str, serde_json::Value)>> {
    let alert = Alert::new(
        AlertKind::Warning,
        t.question.clone(),
        vec![
            AlertButton::new(tr("Cancel")).cancel(),
            AlertButton::new(button).default(),
        ],
    );
    let answer = dialog::alert(ctx, id, &alert)?;
    Some((answer == 1).then(|| (invocation, t.params())))
}

/// Opens a dialog of this crate (one at a time).
pub(crate) fn ask(cx: &PanelContext<'_>, what: Ask) {
    if let Some(dialogs) = cx.resources.get::<std::sync::Arc<crate::Dialogs>>() {
        dialogs.open(what, cx.resources);
    }
}

/// The open dialog: what it asks and the name and note typed.
pub(crate) struct OpenDialog {
    pub what: Ask,
    pub name: String,
    pub note: String,
    focused: bool,
}

impl OpenDialog {
    pub(crate) fn new(what: Ask, versions: Option<&SharedVersions>) -> Self {
        let (name, note) = match &what {
            Ask::Save => {
                let named = versions.map_or(0, |v| {
                    let v = v.lock();
                    v.history.named_checkpoints(&v.line).len()
                });
                (
                    tr("Version {n}").replace("{n}", &(named + 1).to_string()),
                    String::new(),
                )
            }
            Ask::NewBranch(_) => {
                let n = versions.map_or(0, |v| v.lock().history.branches().len());
                (
                    tr("Branch {n}").replace("{n}", &(n + 1).to_string()),
                    String::new(),
                )
            }
            Ask::RenameBranch(b) => (b.name.clone(), b.note.clone()),
            Ask::Setup(_)
            | Ask::Invite(_)
            | Ask::Teams(_)
            | Ask::DeleteBranch(_)
            | Ask::Merge(_)
            | Ask::Hub(_) => (String::new(), String::new()),
            Ask::Rename(c) if c.is_auto() => (
                tr("Snapshot {time}").replace("{time}", &local_time(c.created_ms)),
                c.note.clone(),
            ),
            Ask::Rename(c) => (c.name.clone(), c.note.clone()),
            Ask::Restore(_)
            | Ask::RestoreLayer(..)
            | Ask::Delete(_)
            | Ask::GoBack(_)
            | Ask::UndoOne(_) => (String::new(), String::new()),
        };
        OpenDialog {
            what,
            name,
            note,
            focused: false,
        }
    }

    /// Draws the dialog; `Some(invocation or none)` once it is answered.
    pub(crate) fn ui(
        &mut self,
        ctx: &egui::Context,
        cx: &PanelContext<'_>,
    ) -> Option<Option<(&'static str, serde_json::Value)>> {
        let id = egui::Id::new("bae-ui-collab.dialog");
        match &mut self.what {
            Ask::Merge(form) => form.ui(ctx, id, cx),
            Ask::Teams(list) => list.ui(ctx, id, cx),
            Ask::Setup(form) => form.ui(ctx, id.with("setup"), cx),
            Ask::Invite(form) => form.ui(ctx, id.with("invite"), cx),
            Ask::Hub(form) => form.ui(ctx, id, cx),
            Ask::DeleteBranch(b) => {
                let alert = Alert::new(
                    AlertKind::Warning,
                    tr("Delete the branch “{name}” and its versions? This cannot be undone.")
                        .replace("{name}", &b.name),
                    vec![
                        AlertButton::new(tr("Cancel")).cancel(),
                        AlertButton::new(tr("Delete")).default(),
                    ],
                );
                let answer = dialog::alert(ctx, id, &alert)?;
                Some((answer == 1).then(|| {
                    (
                        ids::DELETE_BRANCH,
                        serde_json::json!({ "id": b.id.as_str() }),
                    )
                }))
            }
            Ask::Restore(c) => {
                let alert = Alert::new(
                    AlertKind::Warning,
                    tr("Restore the project to “{name}”? Edit > Undo takes this back.")
                        .replace("{name}", &shown_name(c).0),
                    vec![
                        AlertButton::new(tr("Cancel")).cancel(),
                        AlertButton::new(tr("Restore")).default(),
                    ],
                );
                let answer = dialog::alert(ctx, id, &alert)?;
                Some((answer == 1).then(|| (ids::RESTORE, serde_json::json!({ "id": c.id.0 }))))
            }
            Ask::RestoreLayer(c, layer, name) => {
                let alert = Alert::new(
                    AlertKind::Warning,
                    tr("Restore the layer “{layer}” to how it was in “{name}”? Edit > Undo takes this back.")
                        .replace("{layer}", name)
                        .replace("{name}", &shown_name(c).0),
                    vec![
                        AlertButton::new(tr("Cancel")).cancel(),
                        AlertButton::new(tr("Restore")).default(),
                    ],
                );
                let answer = dialog::alert(ctx, id, &alert)?;
                Some((answer == 1).then(|| {
                    (
                        ids::RESTORE_LAYER,
                        serde_json::json!({ "id": c.id.0, "prim": layer.as_str(), "name": name }),
                    )
                }))
            }
            Ask::GoBack(t) => take_back(ctx, id, t, (tr("Go Back to Before"), ids::GO_BACK)),
            Ask::UndoOne(t) => take_back(ctx, id, t, (tr("Undo This Edit"), ids::UNDO_ONE)),
            Ask::Delete(c) => {
                let alert = Alert::new(
                    AlertKind::Warning,
                    tr("Delete “{name}”? The project stays as it is; this cannot be undone.")
                        .replace("{name}", &shown_name(c).0),
                    vec![
                        AlertButton::new(tr("Cancel")).cancel(),
                        AlertButton::new(tr("Delete")).default(),
                    ],
                );
                let answer = dialog::alert(ctx, id, &alert)?;
                Some((answer == 1).then(|| (ids::DELETE, serde_json::json!({ "id": c.id.0 }))))
            }
            Ask::Save | Ask::Rename(_) | Ask::NewBranch(_) | Ask::RenameBranch(_) => {
                let title = match &self.what {
                    Ask::Save => tr("Save Version"),
                    Ask::Rename(c) if c.is_auto() => tr("Keep Snapshot"),
                    Ask::NewBranch(_) => tr("New Branch"),
                    Ask::RenameBranch(_) => tr("Rename Branch"),
                    _ => tr("Rename Version"),
                };
                let shown = dialog::window(ctx, id, title, |ui| self.form(ui));
                let ok = !self.name.trim().is_empty();
                match shown {
                    Some(Outcome::Ok) if ok => {
                        let (name, note) = (self.name.trim(), self.note.trim());
                        Some(Some(match &self.what {
                            Ask::Rename(c) => (
                                ids::RENAME,
                                serde_json::json!({ "id": c.id.0, "name": name, "note": note }),
                            ),
                            Ask::NewBranch(from) => (
                                ids::CREATE_BRANCH,
                                serde_json::json!({
                                    "name": name,
                                    "note": note,
                                    "from": from.as_ref().map(|c| c.id.0.clone()),
                                }),
                            ),
                            Ask::RenameBranch(b) => (
                                ids::RENAME_BRANCH,
                                serde_json::json!({ "id": b.id.as_str(), "name": name, "note": note }),
                            ),
                            _ => (
                                ids::CREATE,
                                serde_json::json!({ "name": name, "note": note }),
                            ),
                        }))
                    }
                    Some(Outcome::Cancel) => Some(None),
                    None if dialog::closed_by_title_bar(ctx, id) => Some(None),
                    _ => None,
                }
            }
        }
    }

    /// Name and Note, AE's label column at the left.
    fn form(&mut self, ui: &mut Ui) -> Outcome {
        ui.set_width(380.0);
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        dialog::line(ui, dialog::CONTROL_H, |ui| {
            dialog::label_to(ui, 52.0, tr("Name:"));
            dialog::at_x(ui, 60.0);
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .desired_width(320.0)
                    .text_color(color::TEXT_STRONG),
            );
            let r = r.labeled(egui::WidgetType::TextEdit, tr("Name:"));
            if !self.focused {
                self.focused = true;
                r.request_focus();
            }
            dialog::select_on_entry(&r, &self.name);
        });
        ui.add_space(10.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            dialog::label_to(ui, 52.0, tr("Note:"));
            dialog::at_x(ui, 60.0);
            ui.add(
                egui::TextEdit::multiline(&mut self.note)
                    .desired_width(320.0)
                    .desired_rows(3)
                    .text_color(color::TEXT_STRONG),
            )
            .labeled(egui::WidgetType::TextEdit, tr("Note:"));
        });
        ui.add_space(10.0);
        dialog::buttons(ui, !self.name.trim().is_empty())
    }
}
