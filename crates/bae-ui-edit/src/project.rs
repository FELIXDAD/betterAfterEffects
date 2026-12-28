//! What the edit workspace answers the Project panel ([`bae_ui_panels::project`]), and what a
//! sequence is as an item of it.

use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError};

use bae_edit::query;
use bae_import::ImportDefaults;
use bae_model::{PrimPath, PrimType, Stage, Time, UNDO_GROUP, UndoGroup};
use bae_motion::cleanup;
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
use serde_json::{Map, Value, json};

use crate::actions;
use crate::captions;
use crate::dialogs;
use crate::export;
use crate::habits::Habits;
use crate::media;
use crate::pictures::Pictures;
use crate::session::{EditSession, SharedEdit};
use crate::subclips;
use crate::windows::{self, State};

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
    pub pictures: std::sync::Mutex<Pictures>,
}

/// Whether `file` is a project itself, ours or After Effects': opened, not imported.
fn is_project(file: &Path) -> bool {
    let aep = |e: &std::ffi::OsStr| e.eq_ignore_ascii_case("aep");
    bae_model::project::is_named_project_or_package(file) || file.extension().is_some_and(aep)
}

/// Another program's timelines among `files` come as sequences, captions onto a track of
/// `sequence`; what is left.
fn timelines(
    cx: &mut PanelContext<'_>,
    sequence: Option<&PrimPath>,
    files: Vec<PathBuf>,
) -> Vec<PathBuf> {
    let files = captions::import(cx, sequence, files);
    let is = |f: &PathBuf| f.is_file() && bae_interop_edit::is_timeline_file(f);
    let (timelines, files): (Vec<_>, Vec<_>) = files.into_iter().partition(is);
    let project = cx.resources.get::<bae_ui::files::ProjectFile>();
    let home = project.and_then(|p| Some(p.get()?.parent()?.to_owned()));
    for file in timelines {
        let params = json!({ "file": file, "make": "sequences", "project_dir": home });
        cx.invoke_with("timeline.import", params);
    }
    files
}

pub(crate) fn defaults(cx: &PanelContext<'_>, habits: &Habits) -> ImportDefaults {
    let prefs = cx.resources.get::<Arc<PrefsStore>>();
    let prefs = prefs.map(|p| p.current()).unwrap_or_default();
    let mut defaults = ImportDefaults::of(&prefs);
    defaults.labels = Some(habits.colors.imported);
    defaults
}

/// Files into the project, into the folder `into`: another program's timeline as sequences,
/// captions into `sequence`, everything else as footage.
fn import(
    cx: &mut PanelContext<'_>,
    (habits, sequence): (&Habits, Option<&PrimPath>),
    files: Vec<PathBuf>,
    into: Option<PrimPath>,
) {
    let files = timelines(cx, sequence, files);
    let files = crate::templates::among(cx, files);
    bae_ui_panels::import::start(cx, files, into, defaults(cx, habits));
}

/// What of `files` is neither a project, which is opened, nor another program's timeline, which
/// is imported.
pub(crate) fn not_footage(
    cx: &mut PanelContext<'_>,
    sequence: Option<&PrimPath>,
    files: Vec<PathBuf>,
) -> Vec<PathBuf> {
    match files.iter().find(|f| is_project(f)) {
        Some(project) => {
            let params = json!({ "path": project });
            cx.invoke_with(bae_ui::action::ids::OPEN_PROJECT, params);
            Vec::new()
        }
        None => timelines(cx, sequence, files),
    }
}

/// Reads footage on another thread and imports it as a step of `group`. `false`: there is no
/// window that could be told.
pub(crate) fn read(
    cx: &PanelContext<'_>,
    habits: &Habits,
    files: Vec<PathBuf>,
    group: UndoGroup,
) -> bool {
    let Some(actions) = cx.resources.get::<bae_ui::Actions>().cloned() else {
        return false;
    };
    let library = bae_ui_panels::media_library::for_reading(cx.resources);
    let defaults = defaults(cx, habits);
    let work = move || {
        for mut inv in bae_ui_panels::import::read(&files, None, &defaults, &library) {
            if inv.id == "item.import" {
                inv.params[UNDO_GROUP] = json!(group);
            }
            actions.send(inv);
        }
    };
    let thread = std::thread::Builder::new().name("import files".into());
    thread.spawn(work).is_ok()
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
    take(program, cx, files, into);
}

fn take(
    program: &SharedEdit,
    cx: &mut PanelContext<'_>,
    files: Vec<PathBuf>,
    into: Option<PrimPath>,
) {
    let (habits, sequence) = {
        let session = program.lock();
        (session.habits, session.active.clone())
    };
    import(cx, (habits, sequence.as_ref()), files, into);
}

/// A file of the Media Browser comes into the folder that is selected in the project.
pub(crate) fn import_file(program: &SharedEdit, cx: &mut PanelContext<'_>, file: PathBuf) {
    let into = folder(program, cx);
    take(program, cx, vec![file], into);
}

/// The folder that is selected, or that of what is.
fn folder(program: &SharedEdit, cx: &PanelContext<'_>) -> Option<PrimPath> {
    folder_of(&program.lock(), cx.stage)
}

pub(crate) fn folder_of(session: &EditSession, stage: &Stage) -> Option<PrimPath> {
    let first = session.items.first()?.clone();
    let is = |p: &PrimPath| {
        let view = stage.prim(p);
        view.is_some_and(|v| v.is_a(&PrimType::FOLDER))
    };
    match is(&first) {
        true => Some(first),
        false => first.parent().filter(|p| !p.is_root() && is(p)),
    }
}

/// A new bin with `items` in it; `None`: beside the first of them.
fn bin(
    program: &SharedEdit,
    cx: &mut PanelContext<'_>,
    into: Option<&PrimPath>,
    items: &[PrimPath],
) {
    let label = program.lock().habits.colors.folder;
    let mut params = json!({ "name": tr("Bin"), "label": label, "items": items });
    let beside = items.first().and_then(PrimPath::parent);
    if let Some(folder) = into.cloned().or(beside).filter(|f| !f.is_root()) {
        params["parent"] = json!(folder);
    }
    cx.invoke_with("folder.create", params);
}

/// New Bin, or with `selected` what is selected goes into it. That is on purpose one step to
/// undo; Premiere has two (PR-PROJECT-183 and 184).
pub(crate) fn new_bin(program: &SharedEdit, cx: &mut PanelContext<'_>, selected: bool) {
    let items = program.lock().items.clone();
    match selected {
        true if items.is_empty() => cx.notice("Nothing is selected in the project panel."),
        true => bin(program, cx, None, &items),
        false => {
            let into = folder(program, cx);
            bin(program, cx, into.as_ref(), &[]);
        }
    }
}

/// Automate to Sequence, with what its window says.
pub(crate) fn automate(session: &mut EditSession, cx: &mut PanelContext<'_>, params: &Value) {
    let Some(t) = session.timeline().cloned() else {
        return cx.notice("No sequence is open.");
    };
    let usable = |i: &&PrimPath| query::source(cx.stage, i).is_some();
    let mut items: Vec<PrimPath> = session.items.iter().filter(usable).cloned().collect();
    if items.is_empty() {
        return cx.notice("Nothing is selected in the project panel.");
    }
    if params["order"] == "sort" {
        items.sort_by_key(|i| crate::name_of(cx.stage, i).to_lowercase());
    }
    let marks = |i: &PrimPath| {
        let source = session.source.as_ref().map(|s| s.lock().marks_of(i));
        source.unwrap_or_default()
    };
    let part = |i: &PrimPath| {
        let (from, to) = marks(i);
        json!({ "source": i, "source_in": from, "source_out": to })
    };
    let parts: Vec<Value> = items.iter().map(part).collect();
    let rate = t.sequence.frame_rate;
    let number = |key: &str| params[key].as_f64().unwrap_or(0.0);
    let overlap = match params["overlap_in"] == "seconds" {
        true => Time::from_seconds(number("overlap")),
        false => rate.frame_to_time(number("overlap") as i64),
    };
    let at = session.playhead();
    let times: Vec<Time> = match params["placement"] == "markers" {
        true => {
            let all = query::markers(cx.stage, &t.sequence.path).into_iter();
            all.map(|m| m.time).filter(|m| *m >= at).collect()
        }
        false => Vec::new(),
    };
    if params["placement"] == "markers" && times.is_empty() {
        return cx.notice("There are no markers in the sequence.");
    }
    let on = |key: &str| params[key] == json!(true);
    let still =
        (params["still"] == "frames").then(|| rate.frame_to_time(number("still_frames") as i64));
    let [video, audio] = session.patched();
    let fade = |key: &str, sound: usize| on(key).then(|| session.fades[sound].clone());
    let new = json!({
        "sequence": t.sequence.path, "items": parts, "at": at, "times": times,
        "video": video.filter(|_| !on("no_video")), "audio": audio.filter(|_| !on("no_audio")),
        "mode": if params["method"] == "insert" { "insert" } else { "overwrite" },
        "still": still, "overlap": overlap,
        "video_transition": fade("video_transition", 0),
        "audio_transition": fade("audio_transition", 1),
    });
    cx.invoke_with("clip.automate", new);
}

/// What the menu does with the items that are selected, or with all of the project.
pub(crate) fn run(session: &mut EditSession, cx: &mut PanelContext<'_>, id: &str, params: &Value) {
    let items = session.items.clone();
    match id {
        actions::CLEAN => {
            let (id, count, nothing) = match params["what"].as_str() {
                Some("same") => (
                    "item.consolidate",
                    cleanup::duplicate_footage(cx.stage).len(),
                    "Nothing is in the project more than once.",
                ),
                _ => (
                    "item.remove_unused",
                    cleanup::unused_footage(cx.stage).len(),
                    "All of the project is used.",
                ),
            };
            match count {
                0 => cx.notice(nothing),
                _ => cx.invoke(id),
            }
        }
        _ if items.is_empty() => cx.notice("Nothing is selected in the project panel."),
        actions::DUPLICATE => cx.invoke_with("item.duplicate", json!({ "items": items })),
        actions::SEQUENCE_OF => {
            let shows = |i: &&PrimPath| bae_edit::query::source(cx.stage, i).is_some();
            let one = |i| json!({ "source": i });
            let items: Vec<_> = items.iter().filter(shows).map(one).collect();
            if items.is_empty() {
                cx.notice("No clip is selected.");
                return;
            }
            session.awaits(cx.stage);
            cx.invoke_with("sequence.from_items", json!({ "items": items }));
        }
        _ => {}
    }
}

impl EditSide {
    /// A menu, of an item or not: what its lines do that are of the project.
    fn lines(
        &self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        name: &str,
        item: Option<Item<'_>>,
    ) -> Option<Chosen> {
        let habits = self.program.lock().habits;
        let item_is =
            |of: &PrimType| item.is_some_and(|i| matches!(i.kind, Kind::Of(k) if *k == *of));
        let sequence = item_is(&PrimType::SEQUENCE);
        let folder_is = item.is_some_and(|i| *i.kind == Kind::Folder);
        let label = item.map(|i| {
            let view = cx.stage.prim(i.path);
            let label = view.and_then(|v| v.static_value("label")?.as_f64());
            label.unwrap_or(0.0) as i64
        });
        let state = |id: &str, params: &Value| State {
            on: id == actions::CLIP_SET && params["to"].as_i64() == label,
            // (The others are of what is on the timeline.)
            off: id != actions::CLIP_SET && id != actions::IMPORT,
        };
        let own = |line: &str| {
            let there = match line {
                "file_new_bin" | "file_new_sequence" | "file_import" => true,
                "edit_clear" | "clip_rename" | "file_new_bin_from_selection" | "edit_duplicate" => {
                    item.is_some()
                }
                "open_timeline" => sequence,
                "clip_edit_subclip" => item.is_some_and(|i| *i.kind == Kind::Subclip),
                "open_source" => item.is_some() && !folder_is,
                "file_link_media" | "clip_replace_footage" | "file_make_offline" => {
                    item.is_some_and(|i| matches!(i.kind, Kind::Footage | Kind::Subclip))
                }
                "file_get_properties_for_selection" => item.is_some() && !folder_is,
                "proxy_create" | "proxy_attach" => {
                    item.is_some_and(|i| matches!(i.kind, Kind::Footage | Kind::Subclip))
                }
                "proxy_detach" => {
                    let has = |i: Item<'_>| bae_model::asset::proxy_of(cx.stage, i.path);
                    item.and_then(has).is_some()
                }
                "file_new_sequence_from_clip" | "clip_make_subclip" => item.is_some() && !folder_is,
                _ => return None,
            };
            Some(State {
                off: !there,
                on: false,
            })
        };
        let done = windows::menu_with(ui, cx, (habits, name), &state, &own)?;
        match (done.line, item) {
            ("file_new_bin", _) => new_bin(&self.program, cx, false),
            ("file_new_bin_from_selection", _) => new_bin(&self.program, cx, true),
            ("file_new_sequence", _) => cx.invoke(dialogs::NEW_SEQUENCE),
            ("file_import", _) => cx.invoke(actions::IMPORT),
            ("edit_clear", _) => {
                let items = self.selected(cx);
                self.delete(cx, items, true);
            }
            ("clip_rename", _) => return Some(Chosen::Rename),
            ("edit_duplicate", _) => cx.invoke(actions::DUPLICATE),
            ("clip_make_subclip", _) => cx.invoke(subclips::MAKE),
            ("file_link_media", _) => cx.invoke(media::LINK),
            ("proxy_create", _) => cx.invoke(export::PROXY_WINDOW),
            ("proxy_attach", _) => {
                cx.invoke_with(export::PROXIES, json!({"what": "attach"}));
            }
            ("proxy_detach", _) => {
                cx.invoke_with(export::PROXIES, json!({"what": "detach"}));
            }
            ("clip_replace_footage", _) => cx.invoke(media::REPLACE),
            ("file_make_offline", _) => cx.invoke(media::OFFLINE_WINDOW),
            ("file_get_properties_for_selection", _) => cx.open_panel(media::FACTS),
            ("clip_edit_subclip", _) => cx.invoke(subclips::EDIT),
            ("open_timeline", Some(item)) => _ = self.open(cx, item),
            ("open_source", Some(item)) => self.look_at(cx, item.path),
            ("file_new_sequence_from_clip", _) => {
                let items = self.selected(cx);
                self.sequence_of(cx, &items);
            }
            _ => {
                if let Some(does) = done.does {
                    match does.id == actions::CLIP_SET {
                        true => self.set_label(cx, &does.params),
                        false => cx.invoke_with(&does.id, does.params),
                    }
                }
            }
        }
        None
    }

    /// Shows an item in the source monitor.
    fn look_at(&self, cx: &mut PanelContext<'_>, item: &PrimPath) {
        self.source.lock().show(item);
        cx.open_panel("edit_source");
    }

    /// Gives what is selected here a label ([`actions::CLIP_SET`]).
    fn set_label(&self, cx: &mut PanelContext<'_>, params: &Value) {
        let value = json!(actions::set_to(params));
        let one = |i| json!({"path": i, "attr": "label", "time": Time::ZERO, "value": value});
        let edits: Vec<_> = self.program.lock().items.iter().map(one).collect();
        if !edits.is_empty() {
            cx.invoke_with("attr.set_many", json!({ "edits": edits }));
        }
    }

    /// A sequence with `items` in it, one behind the other.
    fn sequence_of(&self, cx: &mut PanelContext<'_>, items: &[PrimPath]) {
        self.program.lock().awaits(cx.stage);
        let items: Vec<_> = items.iter().map(|i| json!({ "source": i })).collect();
        cx.invoke_with("sequence.from_items", json!({ "items": items }));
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
        bin(&self.program, cx, into, &[]);
    }

    /// What a file shows first; the rest have their icon.
    fn thumbnail(&self, ui: &mut Ui, cx: &PanelContext<'_>, item: Item<'_>, at: Rect) -> bool {
        let of = (cx.stage, cx.resources);
        let mut pictures = self.pictures.lock().unwrap_or_else(PoisonError::into_inner);
        let first = || Some(query::source(cx.stage, item.path)?.part?.0);
        let first = match *item.kind {
            Kind::Subclip => first().unwrap_or_default(),
            _ => Time::ZERO,
        };
        let Some(picture) = pictures.of(ui.ctx(), of, item.path, first) else {
            return false;
        };
        let size = picture.size_vec2();
        let fits = (at.width() / size.x).min(at.height() / size.y);
        let place = Rect::from_center_size(at.center(), size * fits);
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter()
            .image(picture.id(), place, whole, Color32::WHITE);
        true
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
            cx.invoke(dialogs::NEW_SEQUENCE);
        }
        footer.delete = button(ui, right(0.0), Icon::Trash, "Clear", true).clicked();
        footer
    }

    /// The lines are the tables' (`windows/context-more.txt`), which of them do something is said
    /// here; the rest the habits do, or a dialog.
    fn menu(&self, ui: &mut Ui, cx: &mut PanelContext<'_>, on: On<'_>) -> Option<Chosen> {
        match on {
            On::Item(item) => self.lines(ui, cx, "item", Some(item)),
            On::Blank => self.lines(ui, cx, "blank", None),
        }
    }

    fn panel_menu(&self, ui: &mut Ui, cx: &mut PanelContext<'_>, _: &mut Map<String, Value>) {
        ui.separator();
        // (Which one is renamed only its row can say.)
        _ = self.lines(ui, cx, "panel_project", None);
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
                self.look_at(cx, item.path);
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
            self.sequence_of(cx, &items);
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
        let (habits, sequence) = {
            let session = self.program.lock();
            (session.habits, session.active.clone())
        };
        let files = not_footage(cx, sequence.as_ref(), files);
        import(cx, (habits, sequence.as_ref()), files, into);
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
                self.set_label(cx, &action.params);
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
        import(&mut cx, (habits, None), vec![file.clone(), picture], None);
        let [one] = &requests.invocations[..] else {
            panic!("{:?}", requests.invocations);
        };
        assert_eq!(one.id, "timeline.import");
        assert_eq!(one.params["make"], "sequences");
        assert_eq!(one.params["project_dir"], "/films");
        assert_eq!(one.params["file"], json!(file));
    }
}
