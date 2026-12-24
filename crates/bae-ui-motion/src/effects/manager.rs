//! Enabled effects are a user preference, applied before the first project opens.
use bae_model::ColdSort as _;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bae_app::App;
use bae_model::EffectDef;
use bae_platform::settings::{SettingsFile, VersionedSettings};
use bae_ui::dialog::{self, Outcome};
use bae_ui::{PanelContext, tr};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Disabled(BTreeSet<String>);
impl VersionedSettings for Disabled {
    const KIND: &'static str = "disabled-effects";
    const VERSION: u32 = 1;
}

#[derive(Debug)]
struct InstalledEffect {
    def: Arc<EffectDef>,
    location: Option<PathBuf>,
}

#[derive(Debug)]
pub(super) struct Installed {
    rows: Vec<InstalledEffect>,
    at_start: Disabled,
    next_start: Mutex<Disabled>,
    file: SettingsFile<Disabled>,
}

impl Installed {
    pub(super) fn location(&self, match_name: &str) -> Option<&std::path::Path> {
        self.rows
            .iter()
            .find(|row| row.def.match_name == match_name)?
            .location
            .as_deref()
    }

    pub(super) fn disabled(&self, name: &str) -> bool {
        self.at_start.0.contains(name)
    }
}

/// Snapshots installed effects, then withdraws disabled definitions, render kernels and menu entries.
pub fn configure(app: &mut App, packages: HashMap<String, PathBuf>) {
    let Some(dirs) = app.resource::<bae_platform::AppDirs>() else {
        return;
    };
    let file = SettingsFile::<Disabled>::new(dirs.config_file("disabled-effects.json"));
    let disabled = file.load().value;
    let defs = app.registry::<EffectDef>();
    let kernels = app.registry::<dyn bae_render::Effect>();
    let menu = app.registry::<bae_ui::menu::MenuItemSpec>();
    let binary = std::env::current_exe().ok();
    let mut rows = Vec::new();
    for entry in defs.snapshot().iter() {
        let def = entry.item().clone();
        let location = match &def.plugin {
            Some(p) => packages.get(&p.id).cloned(),
            None => binary.clone(),
        };
        if disabled.0.contains(&def.match_name) {
            defs.unregister(entry.id());
            kernels.unregister(entry.id());
        }
        rows.push(InstalledEffect { def, location });
    }
    if !disabled.0.is_empty() {
        for entry in menu.snapshot().iter() {
            let spec = entry.item();
            if spec.action == super::APPLY
                && spec.params["match_name"]
                    .as_str()
                    .is_some_and(|m| disabled.0.contains(m))
            {
                menu.unregister(entry.id());
            }
        }
    }
    rows.cold_sort_by(|a, b| a.def.name.cmp(&b.def.name));
    app.insert_resource(Installed {
        rows,
        next_start: Mutex::new(disabled.clone()),
        at_start: disabled,
        file,
    });
}

/// AE 26's columns and their widths (File Path takes the rest).
const COLUMNS: [(&str, f32); 7] = [
    ("Enabled", 80.0),
    ("Name", 140.0),
    ("Category", 72.0),
    ("Version", 72.0),
    ("Last Crashed", 80.0),
    ("Support URL", 80.0),
    ("File Path", 0.0),
];
const WIDTH: f32 = 770.0;
const ROW_H: f32 = 22.0;

#[derive(Clone, Debug)]
pub struct EffectManager {
    next: Disabled,
    search: String,
    error: String,
    /// AE's "Only Show Third-Party Effects", on when the dialog opens.
    third_party_only: bool,
    /// The sorting column (an index of [`COLUMNS`]) and its direction.
    sort: usize,
    ascending: bool,
    /// OK changed what loads: the restart question shows.
    restart_question: bool,
}

pub(crate) fn open(cx: &PanelContext<'_>) {
    let Some(installed) = cx.resources.get::<Installed>() else {
        return;
    };
    let dialogs = crate::dialogs::shared(cx.resources);
    dialogs.lock().open = Some(crate::dialogs::Dialog::EffectManager(Box::new(
        EffectManager {
            next: installed.next_start.lock().unwrap().clone(),
            search: String::new(),
            error: String::new(),
            third_party_only: true,
            sort: 0,
            ascending: true,
            restart_question: false,
        },
    )));
}

impl EffectManager {
    /// The rows the table shows: the filter, the search and the sort.
    fn shown<'a>(&self, installed: &'a Installed) -> Vec<&'a InstalledEffect> {
        let query = self.search.trim().to_lowercase();
        let mut rows: Vec<&InstalledEffect> = installed
            .rows
            .iter()
            .filter(|row| !self.third_party_only || row.def.plugin.is_some())
            .filter(|row| {
                let def = &row.def;
                query.is_empty()
                    || [tr(&def.name), &def.name, &def.match_name]
                        .iter()
                        .any(|n| n.to_lowercase().contains(&query))
            })
            .collect();
        let text = |row: &InstalledEffect, column: usize| -> String {
            match column {
                1 => tr(&row.def.name).to_owned(),
                2 => tr(super::listed_category(&row.def.category)).to_owned(),
                3 => version(row).to_owned(),
                6 => path(row),
                _ => String::new(),
            }
        };
        rows.cold_sort_by(|a, b| {
            let order = if self.sort == 0 {
                let on = |r: &InstalledEffect| !self.next.0.contains(&r.def.match_name);
                on(a).cmp(&on(b))
            } else {
                text(a, self.sort).cmp(&text(b, self.sort))
            };
            let order = order.then_with(|| text(a, 1).cmp(&text(b, 1)));
            if self.ascending {
                order
            } else {
                order.reverse()
            }
        });
        rows
    }

    pub(crate) fn ui(&mut self, ctx: &egui::Context, cx: &mut PanelContext<'_>) -> bool {
        let Some(installed) = cx.resources.get::<Installed>() else {
            return false;
        };
        if self.restart_question {
            return self.restart(ctx, cx);
        }
        let id = egui::Id::new("effect-manager");
        let shown: Vec<String> = self
            .shown(installed)
            .iter()
            .map(|r| r.def.match_name.clone())
            .collect();
        let out = dialog::window(ctx, id, tr("Effect Manager"), |ui| {
            ui.set_width(WIDTH);
            ui.horizontal(|ui| {
                bae_ui::widgets::search_field(ui, &mut self.search, 420.0);
                ui.add_space(10.0);
                bae_ui::widgets::checkbox(
                    ui,
                    &mut self.third_party_only,
                    tr("Only Show Third-Party Effects"),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Both act on the rows shown (the filter and the search).
                    if dialog::pill(ui, tr("Disable All"), false, true).clicked() {
                        self.next.0.extend(shown.iter().cloned());
                    }
                    if dialog::pill(ui, tr("Enable All"), false, true).clicked() {
                        for name in &shown {
                            self.next.0.remove(name);
                        }
                    }
                });
            });
            ui.add_space(10.0);
            self.header(ui);
            self.table(ui, installed);
            if !self.error.is_empty() {
                ui.label(egui::RichText::new(&self.error).color(bae_ui::theme::color::TEXT_DIM));
            }
            ui.add_space(8.0);
            dialog::buttons(ui, true)
        });
        match out {
            Some(Outcome::Ok) => {
                let changed = *installed.next_start.lock().unwrap() != self.next;
                match installed.file.save(&self.next) {
                    Ok(()) => {
                        *installed.next_start.lock().unwrap() = self.next.clone();
                        // AE: "You need to restart After Effects for the
                        // changes to take effect."
                        self.restart_question = changed;
                        changed
                    }
                    Err(error) => {
                        self.error = error.to_string();
                        true
                    }
                }
            }
            Some(Outcome::Cancel) => false,
            _ => !dialog::closed_by_title_bar(ctx, id),
        }
    }

    /// The column titles; a click sorts by the column (again: the other way),
    /// the arrow shows which (AE: "Enabled ↑").
    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (n, (title, width)) in COLUMNS.iter().enumerate() {
                let width = if *width > 0.0 {
                    *width
                } else {
                    ui.available_width()
                };
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(width, ROW_H), egui::Sense::click());
                let font = bae_ui::theme::bold(ui.ctx(), bae_ui::theme::metrics::FONT_SIZE)
                    .unwrap_or_else(bae_ui::theme::body);
                let painter = ui.painter_at(rect);
                // AE cuts a title that does not fit with "…" ("Last Crash…").
                let room = width - 16.0 - if self.sort == n { 20.0 } else { 6.0 };
                let mut shown = tr(title).to_owned();
                let fits = |t: &str| {
                    painter
                        .layout_no_wrap(t.to_owned(), font.clone(), egui::Color32::WHITE)
                        .size()
                        .x
                        <= room
                };
                if !fits(&shown) {
                    while shown.pop().is_some() && !fits(&format!("{shown}…")) {}
                    shown.push('…');
                }
                let text = painter.text(
                    rect.left_center() + egui::vec2(16.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    shown,
                    font,
                    bae_ui::theme::color::TEXT_STRONG,
                );
                if self.sort == n {
                    painter.text(
                        egui::pos2(text.right() + 6.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        if self.ascending { "↑" } else { "↓" },
                        egui::FontId::proportional(12.0),
                        bae_ui::theme::color::TEXT_STRONG,
                    );
                }
                if bae_ui::a11y::Accessible::labeled(resp, egui::WidgetType::Button, tr(title))
                    .clicked()
                {
                    if self.sort == n {
                        self.ascending = !self.ascending;
                    } else {
                        (self.sort, self.ascending) = (n, true);
                    }
                }
            }
        });
    }

    /// The effects in AE's dark well, one row each.
    fn table(&mut self, ui: &mut egui::Ui, installed: &Installed) {
        let rows = self.shown(installed);
        egui::Frame::new()
            .fill(bae_ui::theme::color::FIELD)
            .stroke(egui::Stroke::new(1.0, bae_ui::theme::color::FIELD_BORDER))
            .corner_radius(4.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .min_scrolled_height(440.0)
                    .max_height(440.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for row in rows {
                            self.row(ui, row);
                        }
                    });
            });
    }

    fn row(&mut self, ui: &mut egui::Ui, row: &InstalledEffect) {
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), ROW_H),
            egui::Sense::hover(),
        );
        let mut x = rect.left();
        for (n, (_, width)) in COLUMNS.iter().enumerate() {
            let width = if *width > 0.0 {
                *width
            } else {
                rect.right() - x
            };
            let cell =
                egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(width, ROW_H))
                    .shrink2(egui::vec2(16.0, 0.0));
            x += width;
            if n == 0 {
                let mut enabled = !self.next.0.contains(&row.def.match_name);
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(cell)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                if bae_ui::widgets::checkbox(&mut child, &mut enabled, "").changed() {
                    if enabled {
                        self.next.0.remove(&row.def.match_name);
                    } else {
                        self.next.0.insert(row.def.match_name.clone());
                    }
                }
                continue;
            }
            let text = match n {
                1 => tr(&row.def.name).to_owned(),
                2 => tr(super::listed_category(&row.def.category)).to_owned(),
                3 => version(row).to_owned(),
                6 => path(row),
                // BAE keeps no crash record or support link per effect.
                _ => String::new(),
            };
            ui.put(
                cell,
                egui::Label::new(egui::RichText::new(text).color(bae_ui::theme::color::TEXT))
                    .truncate(),
            );
        }
    }

    /// AE's question after OK changed which effects load: restart now, or
    /// later (the change waits for the next start).
    fn restart(&self, ctx: &egui::Context, cx: &mut PanelContext<'_>) -> bool {
        use bae_ui::dialog::{Alert, AlertButton, AlertKind};
        let alert = Alert::new(
            AlertKind::Info,
            tr("You need to restart BAE for the changes to take effect."),
            vec![
                AlertButton::new(tr("Restart BAE")).default(),
                AlertButton::new(tr("Restart Later")).cancel(),
            ],
        );
        match bae_ui::dialog::alert(ctx, egui::Id::new("effect-manager-restart"), &alert) {
            Some(0) => {
                cx.invoke_with(
                    bae_ui::action::ids::QUIT,
                    serde_json::json!({ "restart": true }),
                );
                false
            }
            Some(_) => false,
            None => true,
        }
    }
}

fn version(row: &InstalledEffect) -> &str {
    row.def
        .plugin
        .as_ref()
        .map_or(bae_platform::VERSION, |p| &p.version)
}

fn path(row: &InstalledEffect) -> String {
    row.location
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabling_removes_kernel_and_definition_until_reenabled() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = bae_platform::AppDirs::under_root(dir.path());
        let file = SettingsFile::new(dirs.config_file("disabled-effects.json"));
        let name = "ADBE Gaussian Blur 2";
        let key = bae_render::effect::registry_id(name);
        for enabled in [false, true] {
            let mut app = bae_app::AppBuilder::new();
            app.add_module(bae_effects::EffectsModule);
            let mut app = app.build();
            app.insert_resource(dirs.clone());
            let disabled = if enabled {
                Disabled::default()
            } else {
                Disabled([name.to_owned()].into_iter().collect())
            };
            file.save(&disabled).unwrap();
            configure(&mut app, HashMap::new());
            assert_eq!(app.registry::<EffectDef>().get(&key).is_some(), enabled);
            assert_eq!(
                app.registry::<dyn bae_render::Effect>().get(&key).is_some(),
                enabled
            );
            let installed = app.resource::<Installed>().unwrap();
            assert!(installed.rows.iter().any(|row| row.def.match_name == name));
            assert_eq!(installed.disabled(name), !enabled);
        }
    }

    /// AE opens with "Only Show Third-Party Effects" on: the built-in effects
    /// are not listed until it is off; the search and the column sort apply.
    #[test]
    fn third_party_filter_search_and_sort() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = bae_app::AppBuilder::new();
        app.add_module(bae_effects::EffectsModule);
        let mut app = app.build();
        app.insert_resource(bae_platform::AppDirs::under_root(dir.path()));
        configure(&mut app, HashMap::new());
        let installed = app.resource::<Installed>().unwrap();
        let mut m = EffectManager {
            next: Disabled::default(),
            search: String::new(),
            error: String::new(),
            third_party_only: true,
            sort: 0,
            ascending: true,
            restart_question: false,
        };
        assert!(
            m.shown(installed).is_empty(),
            "built-ins are not third-party"
        );
        m.third_party_only = false;
        let names = |m: &EffectManager| -> Vec<String> {
            m.shown(installed)
                .iter()
                .map(|r| tr(&r.def.name).to_owned())
                .collect()
        };
        let all = names(&m);
        assert!(all.len() > 10 && all.windows(2).all(|w| w[0] <= w[1]));
        (m.sort, m.ascending) = (1, false);
        assert!(names(&m).windows(2).all(|w| w[0] >= w[1]));
        m.search = "gaussian".into();
        assert!(names(&m).iter().any(|n| n.contains("Gaussian")));
        assert!(names(&m).len() < 5);
        // Disabled ones first when sorted by Enabled, ascending.
        m.search.clear();
        (m.sort, m.ascending) = (0, true);
        let last = installed.rows.last().unwrap().def.match_name.clone();
        m.next.0.insert(last.clone());
        assert_eq!(m.shown(installed)[0].def.match_name, last);
    }
}
