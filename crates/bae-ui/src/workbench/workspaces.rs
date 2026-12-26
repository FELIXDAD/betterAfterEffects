//! Workspace management: the bar order, hidden workspaces, user-created
//! workspaces (AE: Save as New Workspace / Edit Workspaces), and the first-launch
//! role picker that chooses the starting workspace.

use bae_model::ColdSort as _;
use std::sync::Arc;

use egui::Ui;

use super::{CustomWorkspace, Workbench};
use crate::a11y::Accessible as _;
use crate::dialog::{self, Outcome};
use crate::i18n::tr;
use crate::theme::color;
use crate::workspace::WorkspacePreset;

/// Prefix of user-created workspace ids.
const CUSTOM_PREFIX: &str = "user:";

#[derive(Default)]
pub(super) struct Dialogs {
    pub edit_open: bool,
    /// The list Edit Workspaces shows; OK makes it so.
    edit: Option<EditList>,
    new_title: Option<String>,
}

impl Dialogs {
    pub(super) fn naming_workspace(&self) -> bool {
        self.new_title.is_some()
    }

    pub(super) fn start_naming(&mut self) {
        self.new_title = Some(tr("Untitled Workspace").to_owned());
    }
}

impl Workbench {
    /// Merge registered presets and user workspaces, in the user's bar order.
    pub(super) fn rebuild_workspaces(&mut self) {
        let snapshot = self.presets.snapshot();
        let mut list: Vec<(String, Arc<WorkspacePreset>)> = snapshot
            .iter()
            .map(|e| (e.id().to_string(), e.item().clone()))
            .collect();
        list.cold_sort_by(|a, b| a.1.order.cmp(&b.1.order).then_with(|| a.0.cmp(&b.0)));
        for (id, custom) in &self.state.custom {
            let mut preset = WorkspacePreset::new(
                custom.title.clone(),
                custom.keymap.clone(),
                custom.layout.root.clone(),
            )
            .craft(custom.craft.clone());
            preset.layout = custom.layout.clone();
            preset.order = i32::MAX;
            list.push((id.clone(), Arc::new(preset)));
        }
        let rank = |id: &str| {
            self.state
                .order
                .iter()
                .position(|o| o == id)
                .unwrap_or(usize::MAX)
        };
        // Stable: ids in `order` first, the rest keep preset order.
        list.cold_sort_by_key(|(id, _)| rank(id));
        self.workspaces = list;
    }

    /// "Save as New Workspace": the current layout under a new name; switches to it.
    /// Returns the new workspace id.
    pub fn save_as_new_workspace(&mut self, title: &str) -> Option<String> {
        let title = title.trim();
        if title.is_empty() {
            return None;
        }
        let mut n = self.state.custom.len() + 1;
        let id = loop {
            let id = format!("{CUSTOM_PREFIX}{n}");
            if !self.state.custom.contains_key(&id) {
                break id;
            }
            n += 1;
        };
        self.state.custom.insert(
            id.clone(),
            CustomWorkspace {
                title: title.to_owned(),
                keymap: self.keymap_id(),
                layout: self.dock.layout.clone(),
                craft: self.craft_id().to_owned(),
            },
        );
        self.rebuild_workspaces();
        self.register_workspace_menu(&id, title);
        self.switch_workspace(&id);
        Some(id)
    }

    pub(super) fn register_workspace_menu(&self, id: &str, title: &str) {
        use crate::menu::{MenuItemSpec, MenuPos};
        let workspace = id.to_owned();
        let item = MenuItemSpec::new(
            &["Window", "Workspace"],
            title,
            crate::action::ids::SWITCH_WORKSPACE,
        )
        .params(serde_json::json!({"id":id}))
        .at(vec![MenuPos::new(0, 1), MenuPos::new(0, 0).sorted()])
        .checked_when(move |cx| cx.workspace == workspace);
        self.menus
            .replace(
                bae_app::Owner::Core,
                format!("menu.window.workspace.{id}"),
                Arc::new(item),
            )
            .expect("valid custom workspace menu id");
    }

    /// Delete a user-created workspace (not the active one).
    pub fn delete_workspace(&mut self, id: &str) -> bool {
        if id == self.active || self.state.custom.remove(id).is_none() {
            return false;
        }
        self.menus
            .unregister(&format!("menu.window.workspace.{id}"));
        for map in [&mut self.state.current, &mut self.state.saved] {
            map.remove(id);
        }
        self.state.order.retain(|o| o != id);
        self.state.hidden.retain(|o| o != id);
        for overrides in self.state.keymaps.values_mut() {
            overrides.add.retain(|b| {
                b.action != crate::action::ids::SWITCH_WORKSPACE
                    || b.params["id"].as_str() != Some(id)
            });
        }
        self.rebuild_workspaces();
        self.rebuild_keymap();
        true
    }

    /// Move a workspace one place left (`-1`) or right (`+1`) in the bar.
    pub fn move_workspace(&mut self, id: &str, delta: i32) {
        let mut order: Vec<String> = self.workspaces.iter().map(|(w, _)| w.clone()).collect();
        let Some(i) = order.iter().position(|w| w == id) else {
            return;
        };
        let j = (i as i32 + delta).clamp(0, order.len() as i32 - 1) as usize;
        let item = order.remove(i);
        order.insert(j, item);
        self.state.order = order;
        self.rebuild_workspaces();
    }

    /// Show or hide a workspace in the bar (it stays in the Window menu).
    pub fn set_workspace_hidden(&mut self, id: &str, hidden: bool) {
        self.state.hidden.retain(|h| h != id);
        if hidden {
            self.state.hidden.push(id.to_owned());
        }
    }

    pub(super) fn workspace_dialogs(&mut self, ctx: &egui::Context) {
        if self.dialogs.edit_open {
            let id = egui::Id::new("edit-workspaces");
            let mut list = match self.dialogs.edit.take() {
                Some(list) => list,
                None => self.edit_list(),
            };
            let inset = egui::Margin::same(15);
            let title = tr("Edit Workspaces");
            let shown = dialog::window_inset(ctx, id, title, inset, |ui| list.ui(ui));
            match shown {
                Some(Outcome::None) => self.dialogs.edit = Some(list),
                Some(Outcome::Ok) => {
                    self.dialogs.edit_open = false;
                    self.apply_edit(list);
                }
                Some(Outcome::Cancel) => self.dialogs.edit_open = false,
                None if dialog::closed_by_title_bar(ctx, id) => self.dialogs.edit_open = false,
                None => self.dialogs.edit = Some(list),
            }
        }
        if let Some(title) = self.dialogs.new_title.as_mut() {
            let id = egui::Id::new("new-workspace");
            let valid = |name: &str| !name.is_empty();
            let window = tr("New Workspace");
            match dialog::ask_name(ctx, id, window, tr("Name:"), title, valid, None) {
                Outcome::Ok => {
                    let title = self.dialogs.new_title.take().unwrap();
                    self.save_as_new_workspace(title.trim());
                    self.save_requested = true;
                }
                Outcome::Cancel => self.dialogs.new_title = None,
                Outcome::None => {}
            }
        }
    }

    /// The workspaces as they are, for Edit Workspaces.
    fn edit_list(&self) -> EditList {
        let mut rows: Vec<EditRow> = self
            .workspaces
            .iter()
            .map(|(id, preset)| EditRow {
                id: id.clone(),
                title: preset.title.clone(),
                deletable: id.starts_with(CUSTOM_PREFIX) && *id != self.active,
            })
            .collect();
        // Stable: each group keeps its order.
        rows.cold_sort_by_key(|row| self.state.hidden.contains(&row.id));
        let shown = |row: &&EditRow| !self.state.hidden.contains(&row.id);
        EditList {
            bar: rows.iter().filter(shown).count(),
            rows,
            selected: None,
            deleted: Vec::new(),
        }
    }

    /// OK in Edit Workspaces.
    fn apply_edit(&mut self, list: EditList) {
        for id in &list.deleted {
            self.delete_workspace(id);
        }
        let ids: Vec<String> = list.rows.into_iter().map(|row| row.id).collect();
        self.state.hidden = ids[list.bar..].to_vec();
        self.state.order = ids;
        self.rebuild_workspaces();
        self.save_requested = true;
    }
}

struct EditRow {
    id: String,
    title: String,
    deletable: bool,
}

/// The list of Edit Workspaces (AE): the workspaces in the bar, then those
/// only the Window menu has. Dragging a row changes the order or the group.
struct EditList {
    rows: Vec<EditRow>,
    /// The first `bar` rows are in the bar.
    bar: usize,
    selected: Option<usize>,
    deleted: Vec<String>,
}

impl EditList {
    const ROW_H: f32 = 33.0;
    const SIZE: egui::Vec2 = egui::vec2(470.0, 377.0);

    /// Moves row `from` to `line`, a line between the drawn rows: line 1 is
    /// under the bar's heading, `bar + 2` under the other one's.
    fn move_row(&mut self, from: usize, line: usize) {
        let in_bar = line <= self.bar + 1;
        let mut to = if in_bar { line.max(1) - 1 } else { line - 2 };
        if from < to {
            to -= 1;
        }
        let row = self.rows.remove(from);
        self.bar = self.bar - usize::from(from < self.bar) + usize::from(in_bar);
        let to = to.min(self.rows.len());
        self.rows.insert(to, row);
        self.selected = Some(to);
    }

    /// The line above row `index` ([`EditList::move_row`]).
    fn line_above(&self, index: usize) -> usize {
        index + if index < self.bar { 1 } else { 2 }
    }

    fn delete_selected(&mut self) {
        let Some(index) = self.selected.take().filter(|i| self.rows[*i].deletable) else {
            return;
        };
        self.bar -= usize::from(index < self.bar);
        self.deleted.push(self.rows.remove(index).id);
    }

    /// Up / Down select; with Alt they move the selected row.
    fn keys(&mut self, ui: &Ui) {
        let pressed = |modifiers, key| ui.input_mut(|i| i.consume_key(modifiers, key));
        for (key, down) in [(egui::Key::ArrowUp, false), (egui::Key::ArrowDown, true)] {
            if pressed(egui::Modifiers::ALT, key)
                && let Some(index) = self.selected
            {
                let line = self.line_above(index);
                let last = self.rows.len() + 1;
                if down && line < last {
                    self.move_row(index, line + 2);
                } else if !down && line > 1 {
                    self.move_row(index, line - 1);
                }
            } else if pressed(egui::Modifiers::NONE, key) {
                let last = self.rows.len().saturating_sub(1);
                self.selected = Some(match self.selected {
                    Some(index) if down => (index + 1).min(last),
                    Some(index) => index.saturating_sub(1),
                    None => 0,
                });
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui) -> Outcome {
        dialog::tall(ui);
        ui.set_width(Self::SIZE.x);
        self.keys(ui);
        egui::Frame::new()
            .fill(color::FIELD)
            .stroke(egui::Stroke::new(1.0, color::FIELD_BORDER))
            .corner_radius(4.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(Self::SIZE.y)
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.rows_ui(ui));
            });
        ui.label(tr(
            "Drag the workspaces into the order you want. Those in the second group are only in the Window menu.",
        ));
        ui.add_space(9.0);
        let mut outcome = Outcome::None;
        ui.horizontal(|ui| {
            let deletable = self.selected.is_some_and(|i| self.rows[i].deletable);
            let delete = |ui: &mut Ui| dialog::button(ui, tr("Delete"), 0.0);
            if dialog::enabled_ui(ui, deletable, delete).clicked() {
                self.delete_selected();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                outcome = dialog::buttons(ui, true);
            });
        });
        outcome
    }

    fn rows_ui(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let top = ui.cursor().top();
        let mut dropped = None;
        for index in 0..=self.rows.len() {
            if index == 0 {
                Self::heading(ui, tr("Bar:"));
            }
            if index == self.bar {
                Self::heading(ui, tr("Not in the Bar:"));
            }
            let Some(row) = self.rows.get(index) else {
                break;
            };
            let size = egui::vec2(ui.available_width(), Self::ROW_H);
            let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
            let selected = self.selected == Some(index);
            let title = tr(&row.title);
            let resp = resp.labeled_toggle(egui::WidgetType::SelectableLabel, title, selected);
            if resp.clicked() || resp.drag_started() {
                self.selected = Some(index);
            }
            if selected || resp.hovered() {
                let fill = if selected {
                    color::ROW_SELECTED
                } else {
                    color::FIELD_HOVER
                };
                ui.painter().rect_filled(rect, 0.0, fill);
            }
            let ink = if selected {
                color::TEXT_STRONG
            } else {
                color::TEXT
            };
            Self::text(ui, rect, 36.0, title, ink);
            if let Some(at) = resp.interact_pointer_pos()
                && (resp.dragged() || resp.drag_stopped())
            {
                let last = self.rows.len() + 2;
                let line = ((at.y - top) / Self::ROW_H).round().max(1.0) as usize;
                let line = line.min(last);
                let y = top + line as f32 * Self::ROW_H;
                let stroke = egui::Stroke::new(2.0, color::ACCENT);
                ui.painter().hline(rect.x_range(), y, stroke);
                if resp.drag_stopped() {
                    dropped = Some((index, line));
                }
            }
        }
        if let Some((from, line)) = dropped {
            self.move_row(from, line);
        }
    }

    fn heading(ui: &mut Ui, text: &str) {
        let size = egui::vec2(ui.available_width(), Self::ROW_H);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        Self::text(ui, rect, 12.0, text, color::TEXT_DIM);
    }

    /// `text` in the row `rect`, and the line under it.
    fn text(ui: &Ui, rect: egui::Rect, x: f32, text: &str, ink: egui::Color32) {
        let p = ui.painter();
        p.text(
            rect.left_center() + egui::vec2(x, 0.0),
            egui::Align2::LEFT_CENTER,
            text,
            crate::theme::body(),
            ink,
        );
        let line = egui::Stroke::new(1.0, color::FIELD_BORDER);
        p.hline(rect.x_range(), rect.bottom() - 0.5, line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(bar: &[&str], menu: &[&str]) -> EditList {
        let row = |id: &&str| EditRow {
            id: (*id).to_owned(),
            title: (*id).to_owned(),
            deletable: *id != "a",
        };
        EditList {
            rows: bar.iter().chain(menu).map(row).collect(),
            bar: bar.len(),
            selected: None,
            deleted: Vec::new(),
        }
    }

    fn shown(list: &EditList) -> (String, String) {
        let ids = |rows: &[EditRow]| rows.iter().map(|r| r.id.as_str()).collect::<String>();
        (ids(&list.rows[..list.bar]), ids(&list.rows[list.bar..]))
    }

    /// Where a dragged row goes, in its group and to the other one. The drawn
    /// lines: heading, a, b, c, heading, x, y.
    #[test]
    fn a_dragged_workspace_goes_where_the_line_is() {
        for (from, line, bar, menu) in [
            (0, 1, "abc", "xy"),
            (0, 2, "abc", "xy"),
            (0, 3, "bac", "xy"),
            (0, 4, "bca", "xy"),
            (2, 1, "cab", "xy"),
            (0, 5, "bc", "axy"),
            (0, 7, "bc", "xya"),
            (4, 1, "yabc", "x"),
            (4, 4, "abcy", "x"),
            (4, 5, "abc", "yx"),
            (3, 7, "abc", "yx"),
        ] {
            let mut list = list(&["a", "b", "c"], &["x", "y"]);
            list.move_row(from, line);
            let want = (bar.to_owned(), menu.to_owned());
            assert_eq!(shown(&list), want, "{from} to {line}");
        }
        // Both groups can be empty.
        let mut one = list(&["a"], &[]);
        one.move_row(0, 3);
        assert_eq!(shown(&one), (String::new(), "a".into()));
        one.move_row(0, 1);
        assert_eq!(shown(&one), ("a".into(), String::new()));
    }

    #[test]
    fn deleting_waits_for_ok_and_spares_what_cannot_be_deleted() {
        let mut list = list(&["a", "b"], &["x"]);
        list.selected = Some(0);
        list.delete_selected();
        assert_eq!(shown(&list), ("ab".into(), "x".into()));
        list.selected = Some(1);
        list.delete_selected();
        assert_eq!(shown(&list), ("a".into(), "x".into()));
        assert_eq!(list.deleted, ["b"]);
    }
}
