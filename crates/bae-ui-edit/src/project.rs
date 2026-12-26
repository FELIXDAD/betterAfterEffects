//! What the edit workspace answers the Project panel ([`bae_ui_panels::project`]), and what a
//! sequence is as an item of it.

use std::path::PathBuf;

use bae_edit::query;
use bae_model::{PrimPath, PrimType, Stage};
use bae_ui::icons::{self, Icon};
use bae_ui::{Invocation, PanelContext, tr};
use bae_ui_panels::columns::Column;
use bae_ui_panels::project::{
    Chosen, Facts, Footer, Item, ItemKind, Kind, On, OpenFolder, ProjectPanel, ProjectSide, View,
};
use egui::{Rect, Ui, pos2, vec2};
use serde_json::{Value, json};

use crate::actions;
use crate::session::SharedEdit;

/// A sequence, for the Project panel of any workspace.
pub(crate) struct Sequences;

impl ItemKind for Sequences {
    fn type_name(&self) -> &'static str {
        "Sequence"
    }

    fn icon(&self) -> Icon {
        Icon::FilmStrip
    }

    fn facts(&self, stage: &Stage, item: &PrimPath) -> Facts {
        let Some(info) = query::sequence(stage, item) else {
            return Facts::default();
        };
        let long = query::source(stage, item).and_then(|s| s.duration);
        Facts {
            size: Some(info.size.map(f64::from)),
            rate: Some(info.frame_rate),
            start: Some(info.start_timecode),
            duration: long,
            used: None,
        }
    }

    fn home(&self) -> Option<&'static str> {
        Some("sequences")
    }
}

pub(crate) struct EditSide {
    pub program: SharedEdit,
    pub source: SharedEdit,
}

/// Files that are projects themselves: opened, not imported.
const PROJECTS: [&str; 4] = ["bae", "baez", "prproj", "aep"];

impl EditSide {
    /// A sequence with `items` in it, one behind the other.
    fn sequence_of(cx: &mut PanelContext<'_>, items: &[PrimPath]) {
        let items: Vec<_> = items.iter().map(|i| json!({ "source": i })).collect();
        cx.invoke_with("sequence.from_items", json!({ "items": items }));
    }

    /// In the folder that is selected, or that of what is.
    fn folder(&self, cx: &PanelContext<'_>) -> Option<PrimPath> {
        let first = self.program.lock().items.first()?.clone();
        let is = |p: &PrimPath| {
            let view = cx.stage.prim(p);
            view.is_some_and(|v| v.is_a(&PrimType::FOLDER))
        };
        match is(&first) {
            true => Some(first),
            false => first.parent().filter(|p| !p.is_root() && is(p)),
        }
    }

    fn new_sequence(cx: &mut PanelContext<'_>) {
        let known = cx.stage.prims_of(&PrimType::SEQUENCE).len();
        let name = format!("{} {:02}", tr("Sequence"), known + 1);
        cx.invoke_with("sequence.create", json!({ "name": name }));
    }
}

impl ProjectSide for EditSide {
    fn selected(&self, _: &PanelContext<'_>) -> Vec<PrimPath> {
        self.program.lock().items.clone()
    }

    fn select(&self, _: &PanelContext<'_>, items: Vec<PrimPath>) {
        self.program.lock().items = items;
    }

    fn begin(&self, cx: &PanelContext<'_>) {
        self.program.lock().sync(cx.stage);
    }

    fn columns(&self) -> &'static [Column] {
        self.program.lock().habits.columns
    }

    fn sorts(&self) -> bool {
        true
    }

    fn views(&self) -> &'static [View] {
        &[View::List, View::Icons]
    }

    fn footer(&self, ui: &mut Ui, cx: &mut PanelContext<'_>, at: Rect) -> Footer {
        let mut footer = Footer::default();
        let button = |ui: &mut Ui, x: f32, icon: Icon, tip: &str| {
            let place = Rect::from_center_size(pos2(x, at.center().y), vec2(22.0, 22.0));
            let r = ui.put(place, |ui: &mut Ui| icons::button(ui, icon, 22.0, false));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr(tip)));
            r.on_hover_text(tr(tip))
        };
        let left = at.left();
        if button(ui, left + 16.0, Icon::PaneSwitches, "List View").clicked() {
            footer.view = Some(View::List);
        }
        if button(ui, left + 40.0, Icon::CompButton, "Icon View").clicked() {
            footer.view = Some(View::Icons);
        }
        let right = at.right();
        footer.new_folder = button(ui, right - 64.0, Icon::Folder, "New Bin").clicked();
        let new = button(ui, right - 40.0, Icon::Add, "New Sequence");
        footer.new_from = Some(new.rect);
        if new.clicked() {
            Self::new_sequence(cx);
        }
        footer.delete = button(ui, right - 16.0, Icon::Trash, "Clear").clicked();
        footer
    }

    fn menu(&self, ui: &mut Ui, cx: &mut PanelContext<'_>, on: On<'_>) -> Option<Chosen> {
        let mut chosen = None;
        let mut line = |ui: &mut Ui, title: &str, done: &mut dyn FnMut()| {
            if ui.button(tr(title)).clicked() {
                done();
                ui.close();
            }
        };
        if let On::Item(item) = on {
            let open = match item.kind {
                Kind::Of(of) if *of == PrimType::SEQUENCE => "Open in Timeline",
                _ => "Open in Source Monitor",
            };
            if *item.kind != Kind::Folder {
                line(ui, open, &mut || {
                    self.open(cx, item);
                });
                line(ui, "New Sequence From Clip", &mut || {
                    let items = self.selected(cx);
                    Self::sequence_of(cx, &items);
                });
                ui.separator();
            }
            line(ui, "Rename", &mut || chosen = Some(Chosen::Rename));
            line(ui, "Clear", &mut || {
                let items = self.selected(cx);
                self.delete(cx, items, true);
            });
            ui.separator();
        }
        line(ui, "New Bin", &mut || {
            let into = self.folder(cx);
            self.new_folder(cx, into.as_ref());
        });
        line(ui, "New Sequence", &mut || Self::new_sequence(cx));
        chosen
    }

    fn open(&self, cx: &mut PanelContext<'_>, item: Item<'_>) -> bool {
        match item.kind {
            Kind::Folder => false,
            Kind::Of(of) if *of == PrimType::SEQUENCE => {
                self.program.lock().show(item.path);
                cx.open_panel("edit_timeline");
                true
            }
            // (What cannot be a clip opens where it is from.)
            _ if query::source(cx.stage, item.path).is_none() => false,
            _ => {
                self.source.lock().show(item.path);
                cx.open_panel("edit_source");
                true
            }
        }
    }

    fn open_folder(&self) -> OpenFolder {
        OpenFolder::Enters
    }

    fn new_from(&self, cx: &mut PanelContext<'_>, items: &[PrimPath], now: bool) -> bool {
        let usable = |i: &&PrimPath| query::source(cx.stage, i).is_some();
        let items: Vec<PrimPath> = items.iter().filter(usable).cloned().collect();
        if now && !items.is_empty() {
            Self::sequence_of(cx, &items);
        }
        !items.is_empty()
    }

    fn files_dropped(
        &self,
        _: &egui::Context,
        cx: &mut PanelContext<'_>,
        files: Vec<PathBuf>,
        _: Option<PrimPath>,
    ) {
        let is = |f: &&PathBuf| {
            let of = f.extension().and_then(|e| e.to_str());
            of.is_some_and(|e| PROJECTS.iter().any(|p| e.eq_ignore_ascii_case(p)))
        };
        match files.iter().find(is) {
            Some(project) => {
                let params = json!({ "path": project });
                cx.invoke_with(bae_ui::action::ids::OPEN_PROJECT, params);
            }
            None => cx.notice(tr("Importing files is not made yet.")),
        }
    }

    fn action(
        &self,
        panel: &mut ProjectPanel,
        action: &Invocation,
        cx: &mut PanelContext<'_>,
    ) -> bool {
        match action.id.as_str() {
            actions::CLEAR => panel.delete_selected(cx, true),
            actions::SELECT_ALL => {
                let all = panel.shown(cx.stage, &|_| None);
                self.select(cx, all);
            }
            actions::DESELECT => self.select(cx, Vec::new()),
            // Up and down: to the item above and below, not to another cut.
            actions::GO if matches!(word(action, "to"), Some("next" | "previous")) => {
                panel.step(cx, word(action, "to") == Some("next"), false);
            }
            _ => return actions::run(&self.program, action, cx),
        }
        true
    }
}

fn word<'a>(action: &'a Invocation, key: &str) -> Option<&'a str> {
    action.params.get(key).and_then(Value::as_str)
}
