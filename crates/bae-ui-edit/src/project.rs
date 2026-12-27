//! What the edit workspace answers the Project panel ([`bae_ui_panels::project`]), and what a
//! sequence is as an item of it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_edit::query;
use bae_import::ImportDefaults;
use bae_model::{PrimPath, PrimType, Stage, Time};
use bae_prefs::PrefsStore;
use bae_ui::files::{OpenRequest, SharedFilePicker};
use bae_ui::icons::{self, Icon};
use bae_ui::{Invocation, PanelContext, tr, widgets};
use bae_ui_panels::columns::Column;
use bae_ui_panels::project::{
    Asked, Chosen, Facts, Footer, Item, ItemKind, Kind, Look, On, OpenFolder, ProjectPanel,
    ProjectSide, View,
};
use egui::{Color32, Rect, Ui, pos2, vec2};
use serde_json::{Value, json};

use crate::actions;
use crate::habits::Habits;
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

/// Whether `file` is a project itself, ours or After Effects': opened, not imported.
fn is_project(file: &Path) -> bool {
    let aep = |e: &std::ffi::OsStr| e.eq_ignore_ascii_case("aep");
    bae_model::project::is_named_project_or_package(file) || file.extension().is_some_and(aep)
}

/// Files into the project, into the folder `into`: another program's timeline as sequences,
/// everything else as footage.
fn import(cx: &mut PanelContext<'_>, habits: &Habits, files: Vec<PathBuf>, into: Option<PrimPath>) {
    let is = |f: &PathBuf| f.is_file() && bae_interop_edit::is_timeline_file(f);
    let (timelines, files): (Vec<_>, Vec<_>) = files.into_iter().partition(is);
    let project = cx.resources.get::<bae_ui::files::ProjectFile>();
    let home = project.and_then(|p| Some(p.get()?.parent()?.to_owned()));
    for file in timelines {
        let params = json!({ "file": file, "make": "sequences", "project_dir": home });
        cx.invoke_with("timeline.import", params);
    }
    let prefs = cx.resources.get::<Arc<PrefsStore>>();
    let prefs = prefs.map(|p| p.current()).unwrap_or_default();
    let mut defaults = ImportDefaults::of(&prefs);
    defaults.labels = Some(habits.colors.imported);
    bae_ui_panels::import::start(cx, files, into, defaults);
}

/// File > Import: which files, the user says. (Not while a frame is drawn.)
pub(crate) fn ask(program: &SharedEdit, cx: &mut PanelContext<'_>) {
    let into = folder(program, cx);
    let request = OpenRequest {
        title: tr("Import").to_owned(),
        multiple: true,
        folders: true,
        ..OpenRequest::default()
    };
    let files = SharedFilePicker::open(cx.resources, &request);
    let habits = program.lock().habits;
    import(cx, habits, files, into);
}

/// The folder that is selected, or that of what is.
fn folder(program: &SharedEdit, cx: &PanelContext<'_>) -> Option<PrimPath> {
    let first = program.lock().items.first()?.clone();
    let is = |p: &PrimPath| {
        let view = cx.stage.prim(p);
        view.is_some_and(|v| v.is_a(&PrimType::FOLDER))
    };
    match is(&first) {
        true => Some(first),
        false => first.parent().filter(|p| !p.is_root() && is(p)),
    }
}

impl EditSide {
    /// A sequence with `items` in it, one behind the other.
    fn sequence_of(cx: &mut PanelContext<'_>, items: &[PrimPath]) {
        let items: Vec<_> = items.iter().map(|i| json!({ "source": i })).collect();
        cx.invoke_with("sequence.from_items", json!({ "items": items }));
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

    fn asked(&self, _: &PanelContext<'_>) -> Asked {
        Asked {
            reveal: self.program.lock().reveal.take(),
            ..Asked::default()
        }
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

    fn look(&self) -> Look {
        self.program.lock().habits.list
    }

    fn title(&self, cx: &PanelContext<'_>) -> Option<String> {
        let saved = cx.resources.get::<bae_ui::files::ProjectFile>();
        let name = saved.and_then(|p| Some(p.get()?.file_stem()?.to_string_lossy().into_owned()));
        let name = name.unwrap_or_else(|| tr("Untitled Project").to_owned());
        Some(tr("Project: {}").replace("{}", &name))
    }

    fn beside(&self, ui: &mut Ui, _: &PanelContext<'_>, shown: usize) {
        let selected = self.program.lock().items.len();
        let text = match selected {
            0 => tr("{} items").replace("{}", &shown.to_string()),
            _ => {
                let text = tr("{} of {} items selected");
                let text = text.replacen("{}", &selected.to_string(), 1);
                text.replacen("{}", &shown.to_string(), 1)
            }
        };
        let text = egui::RichText::new(text).color(bae_ui::theme::color::TEXT_DIM);
        ui.add(egui::Label::new(text).truncate());
    }

    fn label_color(&self, label: usize) -> Color32 {
        self.program.lock().habits.colors.label(label)
    }

    fn new_folder(&self, cx: &mut PanelContext<'_>, into: Option<&PrimPath>) {
        let label = self.program.lock().habits.colors.folder;
        let mut params = json!({ "name": tr("Bin"), "label": label });
        if let Some(folder) = into {
            params["parent"] = json!(folder);
        }
        cx.invoke_with("folder.create", params);
    }

    fn footer(&self, ui: &mut Ui, cx: &mut PanelContext<'_>, at: Rect) -> Footer {
        let mut footer = Footer::default();
        let button = |ui: &mut Ui, x: f32, icon: Icon, tip: &str, works: bool| {
            let place = Rect::from_center_size(pos2(x, at.center().y), vec2(24.0, 22.0));
            let put = ui.scope_builder(egui::UiBuilder::new().max_rect(place), |ui| {
                ui.add_enabled_ui(works, |ui| icons::button(ui, icon, 22.0, false))
                    .inner
            });
            let r = put.inner;
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, works, tr(tip)));
            let r = r.on_hover_text(tr(tip));
            r.on_disabled_hover_text(format!("{}: {}", tr(tip), tr("Not made yet")))
        };
        // (From the left as they were measured, from the right as they are there.)
        let left = |x: f32| at.left() + x;
        let right = |n: f32| at.right() - 16.0 - n * 28.0;
        button(
            ui,
            left(30.0),
            Icon::Pen,
            "The project can be changed",
            false,
        );
        if button(ui, left(62.0), Icon::PaneSwitches, "List View", true).clicked() {
            footer.view = Some(View::List);
        }
        if button(ui, left(94.0), Icon::CompButton, "Icon View", true).clicked() {
            footer.view = Some(View::Icons);
        }
        // (What does nothing yet goes first where there is no room.)
        let room = right(5.0);
        if room > left(126.0) {
            button(
                ui,
                left(126.0),
                Icon::RegionOfInterest,
                "Freeform View",
                false,
            );
        }
        if room > left(225.0) {
            let place = Rect::from_x_y_ranges(left(148.0)..=left(225.0), at.y_range());
            ui.add_enabled_ui(false, |ui| {
                let name = tr("Size of the pictures");
                widgets::ae_slider(ui, place, &mut 0.3, 0.0..=1.0, name)
                    .on_disabled_hover_text(format!("{name}: {}", tr("Not made yet")));
            });
        }
        if room > left(253.0) {
            button(ui, left(253.0), Icon::SortUp, "Sort Icons", false);
        }
        if right(4.0) > left(110.0) {
            button(
                ui,
                right(4.0),
                Icon::DistributeLeftEdge,
                "Automate to Sequence",
                false,
            );
        }
        button(ui, right(3.0), Icon::Search, "Find...", false);
        footer.new_folder = button(ui, right(2.0), Icon::Folder, "New Bin", true).clicked();
        let new = button(ui, right(1.0), Icon::Add, "New Sequence", true);
        footer.new_from = Some(new.rect);
        if new.clicked() {
            Self::new_sequence(cx);
        }
        footer.delete = button(ui, right(0.0), Icon::Trash, "Clear", true).clicked();
        footer
    }

    fn menu(&self, ui: &mut Ui, cx: &mut PanelContext<'_>, on: On<'_>) -> Option<Chosen> {
        let mut chosen = None;
        let line = |ui: &mut Ui, title: &str, done: &mut dyn FnMut()| {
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
            let into = folder(&self.program, cx);
            self.new_folder(cx, into.as_ref());
        });
        line(ui, "New Sequence", &mut || Self::new_sequence(cx));
        ui.separator();
        line(ui, "Import...", &mut || cx.invoke(actions::IMPORT));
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
        into: Option<PrimPath>,
    ) {
        match files.iter().find(|f| is_project(f)) {
            Some(project) => {
                let params = json!({ "path": project });
                cx.invoke_with(bae_ui::action::ids::OPEN_PROJECT, params);
            }
            None => {
                let habits = self.program.lock().habits;
                import(cx, habits, files, into);
            }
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
            // (A label is the item's here.)
            actions::CLIP_SET if word(action, "attr") == Some("label") => {
                let value = json!(actions::set_to(&action.params));
                let one =
                    |i| json!({"path": i, "attr": "label", "time": Time::ZERO, "value": value});
                let edits: Vec<_> = self.selected(cx).iter().map(one).collect();
                if !edits.is_empty() {
                    cx.invoke_with("attr.set_many", json!({ "edits": edits }));
                }
            }
            // (Clips are not what is copied here.)
            actions::CUT | actions::COPY | actions::PASTE => {
                cx.notice(tr("Not made yet"));
            }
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

#[cfg(test)]
mod tests {
    use std::path::Path;

    use bae_app::Resources;
    use bae_model::AuthorId;
    use bae_ui::PanelId;
    use bae_ui::panel::PanelRequests;

    use super::*;

    /// Another program's timeline comes as sequences, beside where the project is saved; what is
    /// footage goes the way all programs share.
    #[test]
    fn a_timeline_comes_as_sequences() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../bae-interop-edit/tests/data/premiere_sample.prproj");
        let (stage, mut resources) = (Stage::new(), Resources::default());
        let saved = bae_ui::files::ProjectFile::default();
        saved.set(Some("/films/cut.bae".into()));
        resources.insert(saved);
        let author = AuthorId::new("user:test").unwrap();
        let mut requests = PanelRequests::default();
        let id = PanelId::from("edit_project");
        let mut cx = PanelContext::new(&id, "Project", &stage, &author, &resources, &mut requests);
        let picture = PathBuf::from("/films/beach.png");
        let habits = &crate::habits::PREMIERE;
        import(&mut cx, habits, vec![file.clone(), picture], None);
        let [one] = &requests.invocations[..] else {
            panic!("{:?}", requests.invocations);
        };
        assert_eq!(one.id, "timeline.import");
        assert_eq!(one.params["make"], "sequences");
        assert_eq!(one.params["project_dir"], "/films");
        assert_eq!(one.params["file"], json!(file));
    }
}
