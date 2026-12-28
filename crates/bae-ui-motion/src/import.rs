//! Importing files: File > Import > File (Cmd/Ctrl+I), Import > Multiple
//! Files (Cmd/Ctrl+Alt+I) and files or folders dragged from Finder / Explorer
//! onto the Project panel.
//!
//! Files are probed here with `bae-media` (size, frame rate, duration, alpha,
//! sequences) and imported with one `item.import` (one undo step). A numbered
//! image picked or dropped on its own imports its whole sequence, named like
//! AE (`shot_[0001-0024].png`); a dropped folder keeps its structure. Files no
//! format can read are reported in an alert, like AE's import error.

use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) mod auto_reload;
mod decoder;
pub(crate) mod locate;
mod saved;
pub(crate) use auto_reload::{asset_files, located};
mod verify;
pub use decoder::DecoderDialog;
pub(crate) use verify::FrameChecks;

use crate::actions::ids;
pub use bae_import::{ImportDefaults, Probed, UnlabeledAlpha, probe, sequence_name};
use bae_import::{
    file_name, is_photoshop, is_vector, probe_file, probe_selected, settle_unlabeled,
};
pub(crate) use bae_import::{footage as script_footage, formats, guess_alpha};

/// What is in the file at `path`, or in the image sequence it is of, for
/// `item.import` and the like: for agents, who only name it. As
/// `importFile` of a script reads it.
pub fn read_footage(path: &Path, sequence: bool) -> Result<serde_json::Value, String> {
    let file = script_footage(path, sequence, false, None)?;
    serde_json::to_value(file).map_err(|e| e.to_string())
}
use bae_media::SequenceMode;
use bae_model::PrimPath;
use bae_motion::query;
use bae_ui::files::{ImportSelection, OpenRequest, SharedFilePicker};
use bae_ui::{PanelContext, tr};
use serde_json::json;

use crate::session::SharedSession;
use crate::why;

/// Animation presets dropped on a panel from the Finder or the Explorer: they
/// go on the layer under the pointer, as those dragged from Effects & Presets.
/// Whether there were any.
pub(crate) fn drop_presets(ui: &egui::Ui) -> bool {
    let over = ui.rect_contains_pointer(ui.available_rect_before_wrap());
    let dropped = ui.input(|i| {
        let mut files = i.raw.dropped_files.iter().map(|f| f.path().to_owned());
        files.find(|f| over && crate::presets::is_preset_file(f))
    });
    let Some(path) = dropped else {
        return false;
    };
    take_drop(ui.ctx());
    let source = crate::presets::PresetSource::File(path);
    let parts = source.parts();
    let drag = crate::effects::EffectDrag::Preset(source, parts);
    crate::drag_feedback::dropped(ui.ctx(), drag);
    true
}

/// Route external drops on the Composition and Timeline panels through the same
/// import command as the Project panel, including folders and image sequences;
/// the files also become layers of the open comp (AE), in the same undo step.
pub(crate) fn drop_on_panel(ui: &egui::Ui, cx: &mut PanelContext<'_>) {
    if drop_presets(ui) {
        return;
    }
    if ui.rect_contains_pointer(ui.available_rect_before_wrap()) {
        let paths = ui.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_owned())
                .collect::<Vec<_>>()
        });
        if paths.is_empty() {
            return;
        }
        bae_ui::drag::take_files(ui.ctx());
        // A project opens (an After Effects one anywhere but the Project
        // panel, as in AE); the other files are imported.
        let (projects, paths): (Vec<PathBuf>, Vec<PathBuf>) =
            paths.into_iter().partition(|p| opens_on_drop(p));
        if let Some(project) = projects.first() {
            cx.invoke_with(
                bae_ui::action::ids::OPEN_PROJECT,
                serde_json::json!({ "path": project }),
            );
        }
        if paths.is_empty() {
            return;
        }
        let comp = cx
            .resources
            .get::<crate::SharedSession>()
            .and_then(|s| s.lock().active_comp.clone());
        drop_paths(cx, &paths, None, comp);
    }
}

/// An After Effects project file (`.aep`), which a drop outside the Project
/// panel opens.
pub fn is_aep(path: &std::path::Path) -> bool {
    path.is_file()
        && path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(bae_interop_ae::AEP_EXTENSION))
}

/// A BAE project (a `.bae` folder or a `.baez` file), which a drop opens
/// wherever it lands.
pub fn is_bae_project(path: &std::path::Path) -> bool {
    bae_model::project::is_named_project_or_package(path)
}

/// A file a drop outside the Project panel opens instead of importing.
pub fn opens_on_drop(path: &std::path::Path) -> bool {
    is_aep(path) || bae_interop_ae::mogrt::is_template(path) || is_bae_project(path)
}

/// Import `paths` into `parent` (default the assets folder): one
/// `item.import`; unreadable files are reported in an alert.
pub(crate) fn import_paths(cx: &mut PanelContext<'_>, paths: &[PathBuf], parent: Option<PrimPath>) {
    import_into(
        cx,
        paths,
        parent,
        None,
        SequenceMode::Sequence,
        false,
        Default::default(),
    );
}

pub(crate) fn drop_paths(
    cx: &mut PanelContext<'_>,
    paths: &[PathBuf],
    parent: Option<PrimPath>,
    comp: Option<PrimPath>,
) {
    use bae_motion::photoshop::ImportKind;
    let kind = if paths.len() > 1 {
        match crate::prefs::current(cx.resources).str("import.drag_import_multiple_items_as") {
            "composition" => ImportKind::Composition,
            "composition_retain_layer_sizes" => ImportKind::RetainSize,
            _ => ImportKind::Footage,
        }
    } else {
        ImportKind::Footage
    };
    import_into(cx, paths, parent, comp, SequenceMode::Sequence, false, kind);
}

fn import_into(
    cx: &mut PanelContext<'_>,
    paths: &[PathBuf],
    parent: Option<PrimPath>,
    comp: Option<PrimPath>,
    sequence: SequenceMode,
    create_comp: bool,
    photoshop_kind: bae_model::psd::ImportKind,
) {
    // AE projects (.aep, or exported by the BAE script) come in through the
    // AE importer, each into its own folder (AE).
    let (projects, paths): (Vec<&PathBuf>, Vec<&PathBuf>) = paths
        .iter()
        .partition(|p| p.is_file() && bae_interop_ae::is_project_file(p));
    for project in projects {
        crate::dialogs::ae_import::import_path(cx, project);
    }
    // Premiere projects, Final Cut Pro XML and OpenTimelineIO become comps.
    let (timelines, paths): (Vec<&PathBuf>, Vec<&PathBuf>) = paths
        .into_iter()
        .partition(|p| p.is_file() && bae_interop_edit::is_timeline_file(p));
    for timeline in timelines {
        crate::dialogs::timeline_import::import_path(cx, timeline);
    }
    let paths: Vec<PathBuf> = paths.into_iter().cloned().collect();
    if paths.is_empty() {
        return;
    }
    let defaults = ImportDefaults::of(&crate::prefs::current(cx.resources));
    let probed = probe_selected(&paths, &defaults, sequence);
    let job = decoder::ImportJob {
        paths,
        defaults,
        sequence,
        parent,
        comp,
        create_comp,
        photoshop_kind,
    };
    if probed.needs_decoder {
        crate::dialogs::shared(cx.resources)
            .lock()
            .decoder_queue
            .push_back(DecoderDialog::new(job, probed));
    } else {
        finish_import(cx, &job, probed);
    }
}

fn finish_import(cx: &mut PanelContext<'_>, job: &decoder::ImportJob, mut probed: Probed) {
    let decoder::ImportJob {
        ref defaults,
        ref parent,
        ref comp,
        create_comp,
        photoshop_kind,
        ..
    } = *job;
    if let Some(cache) = cx
        .resources
        .get::<Arc<bae_media::conform::ConformedAudio>>()
    {
        for file in &probed.files {
            if file
                .attrs
                .get("has_audio")
                .and_then(bae_model::Value::as_bool)
                == Some(true)
            {
                cache.prepare(Path::new(&file.path));
            }
        }
    }
    for (path, folder) in probed.photoshop.drain(..) {
        crate::dialogs::shared(cx.resources)
            .lock()
            .photoshop_queue
            .push_back(crate::dialogs::photoshop::PhotoshopDialog::new(
                path,
                parent.clone(),
                comp.clone(),
                folder,
                defaults.clone(),
                photoshop_kind,
            ));
    }
    // Guess reads the pixels (the window has no library among its
    // resources: the guess gave up and every file came in straight).
    let library = (defaults.unlabeled_alpha == UnlabeledAlpha::Guess
        && !probed.unlabeled.is_empty())
    .then(|| crate::media_library::for_reading(cx.resources));
    let asks = settle_unlabeled(library.as_deref(), defaults.unlabeled_alpha, &mut probed);
    let mut params = json!({ "folder_label": crate::prefs::current(cx.resources).int("labels.label_default_folder") });
    if create_comp {
        params["create_comp"] = json!(true);
    }
    if let Some(p) = parent {
        params["parent"] = json!(p);
    }
    if let Some(c) = comp {
        params["comp"] = json!(c);
        params["precompose"] = json!(photoshop_kind != bae_model::psd::ImportKind::Footage);
    }
    let dialogs = crate::dialogs::shared(cx.resources);
    for file in asks {
        let ask = crate::dialogs::unlabeled_alpha::UnlabeledAlpha::new(file, params.clone());
        dialogs.lock().unlabeled_queue.push_back(ask);
    }
    params["footage_markers"] =
        json!(crate::prefs::current(cx.resources).bool("disk.create_layer_markers_from_xmp"));
    if !probed.files.is_empty() {
        params["files"] = json!(probed.files);
        cx.invoke_with("item.import", params);
    }
    verify::report(cx, tr("Import File"), probed);
}

/// Where File > Import puts the items: the folder selected in the Project
/// panel, else the default (the assets folder).
fn import_folder(cx: &PanelContext<'_>, session: &SharedSession) -> Option<PrimPath> {
    let s = session.lock();
    match s.selected_items.as_slice() {
        [item]
            if cx
                .stage
                .prim(item)
                .is_some_and(|v| v.is_a(&bae_model::PrimType::FOLDER))
                && query::comp_info(cx.stage, item).is_none() =>
        {
            Some(item.clone())
        }
        _ => None,
    }
}

/// The open panel of File > Import > File.
fn request() -> OpenRequest {
    OpenRequest {
        title: tr("Import File").to_owned(),
        filters: Vec::new(),
        multiple: true,
        folders: true,
    }
}

/// File > Import > File (Cmd/Ctrl+I): one open panel.
pub(crate) fn import_file(cx: &mut PanelContext<'_>, session: &SharedSession) {
    let folder = import_folder(cx, session);
    choose_import(cx, &request(), folder, false);
}

/// The empty Composition panel's New Composition From Footage (AE 26): the
/// Import File panel, then a composition matching the first file, with the
/// files as its layers, opens.
pub(crate) fn new_comp_from_footage(cx: &mut PanelContext<'_>, session: &SharedSession) {
    let before = query::comps(cx.stage);
    if choose_import(cx, &request(), None, true) {
        session.lock().expect(crate::session::Pending::NewComps {
            before,
            queue: false,
        });
        cx.open_panel("timeline");
        cx.open_panel("composition");
    }
}

/// The open panel, then the chosen files come in; `create_comp` makes a
/// composition of them whatever the panel's Create Composition says.
fn choose_import(
    cx: &mut PanelContext<'_>,
    request: &OpenRequest,
    folder: Option<PrimPath>,
    create_comp: bool,
) -> bool {
    let Some(picker) = cx.resources.get::<SharedFilePicker>() else {
        return false;
    };
    let selection = picker.0.import(request);
    if selection.paths.is_empty() {
        return false;
    }
    import_into(
        cx,
        &selection.paths,
        folder,
        None,
        chosen_mode(&selection),
        create_comp || selection.create_comp,
        selection.photoshop_kind,
    );
    true
}

/// How the panel's check boxes say the chosen pictures are read.
fn chosen_mode(selection: &ImportSelection) -> SequenceMode {
    if !selection.sequences {
        SequenceMode::Single
    } else if selection.alphabetical {
        SequenceMode::Alphabetical
    } else {
        SequenceMode::Sequence
    }
}

/// One file for an item that is there already, and how it is read: a numbered
/// picture as its sequence or alone, as File > Import asks it (AE).
fn choose_one(cx: &PanelContext<'_>, title: String) -> Option<(PathBuf, SequenceMode)> {
    let request = OpenRequest {
        title,
        filters: Vec::new(),
        multiple: false,
        folders: false,
    };
    let picker = cx.resources.get::<SharedFilePicker>()?;
    let selection = picker.0.import(&request);
    let mode = chosen_mode(&selection);
    Some((selection.paths.into_iter().next()?, mode))
}

/// The footage item File > Replace Footage acts on: the one selected in the
/// Project panel, else the source of the selected layer.
fn replace_target(cx: &PanelContext<'_>, session: &SharedSession) -> Option<PrimPath> {
    let footage = |p: &PrimPath| {
        cx.stage.prim(p).is_some_and(|v| {
            v.is_a(&bae_model::PrimType::ASSET)
                && !matches!(query::static_value(&v, "kind"), Some(bae_model::Value::Enum(k)) if k == "solid")
        })
    };
    let s = session.lock();
    if let Some(item) = s.selected_items.iter().find(|p| footage(p)) {
        return Some(item.clone());
    }
    let layer = s.selected_layers.first()?;
    let source = cx
        .stage
        .prim(layer)
        .and_then(|v| match query::static_value(&v, "source") {
            Some(bae_model::Value::PrimRef(p)) => Some(p),
            _ => None,
        })?;
    footage(&source).then_some(source)
}

/// Where a footage item's file is on disk (its path when imported), if it
/// is there.
pub(crate) fn footage_file(stage: &bae_model::Stage, item: &PrimPath) -> Option<PathBuf> {
    let view = stage.prim(item)?;
    let file = bae_model::asset::AssetFile::from_prim(&view)?;
    let path = PathBuf::from(file.original.replace('/', std::path::MAIN_SEPARATOR_STR));
    path.exists().then_some(path)
}

/// The footage items selected in the Project panel.
fn selected_footage(cx: &PanelContext<'_>, session: &SharedSession) -> Vec<PrimPath> {
    session
        .lock()
        .selected_items
        .iter()
        .filter(|p| {
            cx.stage.prim(p).is_some_and(|v| {
                v.is_a(&bae_model::PrimType::ASSET)
                    && !matches!(query::static_value(&v, "kind"), Some(bae_model::Value::Enum(k)) if k == "solid")
            })
        })
        .cloned()
        .collect()
}

/// How a footage item's file is read again.
fn sequence_mode(item: &bae_model::PrimView<'_>) -> SequenceMode {
    if item.value("kind").and_then(|v| v.as_str()) != Some("sequence") {
        SequenceMode::Single
    } else if item
        .value("sequence:pattern")
        .and_then(|v| v.as_str())
        .is_some_and(|s| s.starts_with("*."))
    {
        SequenceMode::Alphabetical
    } else {
        SequenceMode::Sequence
    }
}

/// The items read their files again, as one undo step; `by_itself`: as no
/// step of the user's ([`bae_model::BY_ITSELF`]).
fn apply_reloads(cx: &mut PanelContext<'_>, items: Vec<bae_motion::ReloadItem>, by_itself: bool) {
    if items.is_empty() {
        return;
    }
    for r in &items {
        auto_reload::invalidate(cx.resources, &r.file.path);
    }
    let mut params = json!({ "items": items });
    if by_itself {
        params[bae_model::BY_ITSELF] = json!(true);
    }
    cx.invoke_with("item.reload_files", params);
}

/// File > Reload Footage (Cmd/Ctrl+Alt+L): the selected items read their
/// files again (a file changed on disk); they keep their names.
pub(crate) fn reload_footage(cx: &mut PanelContext<'_>, session: &SharedSession) {
    let defaults = ImportDefaults::of(&crate::prefs::current(cx.resources));
    let mut reloads = Vec::new();
    let mut layered = Vec::new();
    let footage = selected_footage(cx, session);
    if footage.is_empty() {
        why::say(cx, ids::RELOAD_FOOTAGE, why::NO_FOOTAGE);
    }
    for item in footage {
        let Some(path) = footage_file(cx.stage, &item) else {
            continue;
        };
        if is_photoshop(&path) || is_vector(&path) {
            layered.push(item);
            continue;
        }
        let Some(view) = cx.stage.prim(&item) else {
            continue;
        };
        let sequence = sequence_mode(&view);
        let defaults = ImportDefaults {
            sequence_range: bae_model::asset::sequence_part(&view),
            model_pictures: crate::model_layers::pictures(&view),
            ..defaults.clone()
        };
        let mut probed = probe_selected(&[path], &defaults, sequence);
        if let Some(file) = probed.files.pop() {
            reloads.push(bae_motion::ReloadItem { item, file });
        }
        verify::report(cx, tr("Reload Footage"), probed);
    }
    apply_reloads(cx, reloads, false);
    auto_reload::read_again(cx.resources, layered);
}

/// Project panel ▸ a 3D model ▸ Find Missing Pictures…: the folder chosen is
/// looked through for the model's pictures by their names, and the model is
/// read again.
pub(crate) fn find_model_pictures(cx: &mut PanelContext<'_>, session: &SharedSession) {
    let models = selected_footage(cx, session).into_iter().find(|i| {
        let view = cx.stage.prim(i);
        view.is_some_and(|v| crate::model_layers::is_model(&v))
    });
    let file = models.and_then(|i| Some((footage_file(cx.stage, &i)?, i)));
    let Some((path, item)) = file else {
        why::say(cx, ids::FIND_MODEL_PICTURES, why::NO_FOOTAGE);
        return;
    };
    let picker = cx.resources.get::<bae_ui::files::SharedFilePicker>();
    let Some(picker) = picker.cloned() else {
        return;
    };
    let title = tr(crate::model_layers::FIND_PICTURES);
    let Some(folder) = picker.0.pick_folder(title) else {
        return;
    };
    let defaults = ImportDefaults {
        model_pictures: Some(folder.clone()),
        ..ImportDefaults::of(&crate::prefs::current(cx.resources))
    };
    let mut probed = probe_selected(&[path], &defaults, SequenceMode::Single);
    if let Some(mut file) = probed.files.pop() {
        let folder = bae_model::Value::String(folder.to_string_lossy().into_owned());
        file.attrs.insert("model:pictures".to_owned(), folder);
        apply_reloads(cx, vec![bae_motion::ReloadItem { item, file }], false);
    }
    verify::report(cx, title, probed);
}

/// File / Layer ▸ Reveal in Explorer (Finder on macOS): the file of the
/// selected footage item, else of the selected layer's source.
pub(crate) fn reveal_footage(cx: &PanelContext<'_>, session: &SharedSession) {
    if let Some(path) = its_file(cx, session, ids::REVEAL_IN_EXPLORER) {
        bae_platform::reveal(&path);
    }
}

/// The file of the footage `command` is for; without one, why there is none is said.
fn its_file(cx: &PanelContext<'_>, session: &SharedSession, command: &str) -> Option<PathBuf> {
    let item = replace_target(cx, session);
    let path = item.as_ref().and_then(|i| footage_file(cx.stage, i));
    if path.is_none() {
        let why = item.map_or(why::NO_FOOTAGE, |_| why::NO_ITEM_FILE);
        why::say(cx, command, why);
    }
    path
}

/// Edit > Edit Original (Cmd/Ctrl+E): the footage file in the application the
/// system opens it with; of layers from Illustrator, the document they are from.
pub(crate) fn edit_original(cx: &PanelContext<'_>, session: &SharedSession) {
    if session.lock().selected_items.is_empty() {
        let files = crate::artwork::follow::originals(cx, session);
        if !files.is_empty() {
            return files.iter().for_each(|f| bae_platform::open(f));
        }
    }
    if let Some(path) = its_file(cx, session, ids::EDIT_ORIGINAL) {
        bae_platform::open(&path);
    }
}

/// The footage items and comps selected in the Project panel that can have a
/// proxy (not solids or folders).
pub(crate) fn proxy_targets(cx: &PanelContext<'_>, session: &SharedSession) -> Vec<PrimPath> {
    session
        .lock()
        .selected_items
        .iter()
        .filter(|p| {
            cx.stage.prim(p).is_some_and(|v| {
                v.is_a(&bae_model::PrimType::COMP)
                    || (v.is_a(&bae_model::PrimType::ASSET)
                        && !matches!(query::static_value(&v, "kind"), Some(bae_model::Value::Enum(k)) if k == "solid"))
            })
        })
        .cloned()
        .collect()
}

/// File > Set Proxy > File… (Cmd/Ctrl+Alt+P): the chosen file becomes the
/// selected items' proxy, and is used.
pub(crate) fn set_proxy_file(cx: &mut PanelContext<'_>, session: &SharedSession) {
    let items = proxy_targets(cx, session);
    if items.is_empty() {
        why::say(cx, ids::SET_PROXY_FILE, why::NO_FOOTAGE);
        return;
    }
    let Some((path, mode)) = choose_one(cx, tr("Set Proxy File").to_owned()) else {
        return;
    };
    let defaults = ImportDefaults::of(&crate::prefs::current(cx.resources));
    let mut probed = probe_selected(&[path], &defaults, mode);
    if let Some(file) = probed.files.pop() {
        cx.invoke_with("item.set_proxy", json!({"items": items, "file": file}));
    }
    verify::report(cx, tr("Set Proxy File"), probed);
}

/// `file` (probed as for import) becomes `item`'s proxy and is used (the
/// Render Queue's Post-Render Action ▸ Set Proxy).
pub(crate) fn set_proxy_to(cx: &mut PanelContext<'_>, item: &PrimPath, file: &std::path::Path) {
    let defaults = ImportDefaults::of(&crate::prefs::current(cx.resources));
    if let Some(file) = probe(&[file.to_owned()], &defaults)
        .files
        .into_iter()
        .next()
    {
        cx.invoke_with("item.set_proxy", json!({"items": [item], "file": file}));
    }
}

/// Render Queue ▸ Post-Render Action ▸ Import (`replace` None) or Import &
/// Replace Usage (the layers using `replace` show the new item): the
/// rendered `file` becomes a footage item. `rate`: the render's frame rate;
/// `straight`: the Color its output module wrote, for a file that does not
/// label its alpha.
pub(crate) fn import_rendered(
    cx: &mut PanelContext<'_>,
    file: &Path,
    rate: bae_model::FrameRate,
    straight: bool,
    replace: Option<&PrimPath>,
) {
    let defaults = ImportDefaults {
        // A rendered image sequence plays at the render's frame rate, not
        // at Preferences ▸ Import's (AE 26.2.1: a 12 fps comp rendered at
        // 6 fps comes back at 6 fps).
        sequence_fps: rate.as_f64(),
        ..ImportDefaults::of(&crate::prefs::current(cx.resources))
    };
    // A rendered image sequence is one item (AE 26.2.1).
    let mut probed = probe_selected(&[file.to_owned()], &defaults, SequenceMode::Sequence);
    let alpha = if straight {
        "straight"
    } else {
        "premultiplied"
    };
    for i in std::mem::take(&mut probed.unlabeled) {
        bae_import::interpret(&mut probed.files[i], alpha, false);
    }
    if let Some(file) = probed.files.pop() {
        // The item goes to the Project panel's root (no `parent`), even when
        // the rendered comp is in a folder (AE 26.2.1).
        match replace {
            Some(item) => cx.invoke_with(
                "item.import_replace_usage",
                json!({ "file": file, "item": item }),
            ),
            None => cx.invoke_with("item.import", json!({ "files": [file] })),
        }
    }
    verify::report(cx, tr("Import File"), probed);
}

/// File > Replace Footage > File… (Cmd/Ctrl+H): the item takes another file.
pub(crate) fn replace_footage(cx: &mut PanelContext<'_>, session: &SharedSession) {
    let Some(item) = replace_target(cx, session) else {
        why::say(cx, ids::REPLACE_FOOTAGE, why::NO_FOOTAGE);
        return;
    };
    choose_replacement(cx, item);
}

pub(crate) fn choose_replacement(cx: &mut PanelContext<'_>, item: PrimPath) {
    // Which file is asked for, of several that are missing.
    let name = cx.stage.prim(&item).map(|v| query::display_name(&v));
    let title = tr("Replace Footage File");
    let title = name.map_or_else(|| title.to_owned(), |name| format!("{title} ({name})"));
    let Some((path, mode)) = choose_one(cx, title) else {
        return;
    };
    if locate::start(cx, &item, &path, mode) {
        return;
    }
    replace_individual(cx, item, path, mode, None);
}

/// Another file for `item`, in one undo step with the rest of `group`.
fn replace_individual(
    cx: &mut PanelContext<'_>,
    item: PrimPath,
    path: PathBuf,
    sequence: SequenceMode,
    group: Option<bae_model::UndoGroup>,
) {
    let defaults = ImportDefaults::of(&crate::prefs::current(cx.resources));
    if queue_psd_replace(cx, &path, &item, &defaults) {
        return;
    }
    let mut probed = probe_selected(&[path], &defaults, sequence);
    if let Some(mut file) = probed.files.pop() {
        if let Some(view) = cx.stage.prim(&item)
            && !bae_import::become_layer(&view, &mut file, &probed)
        {
            let why = tr("Matching layer could not be identified.");
            let text = format!("{}\n{why}", file.path);
            crate::dialogs::alert(cx, tr("Replace Footage File"), text);
            return;
        }
        auto_reload::invalidate(cx.resources, &file.path);
        let keep = crate::prefs::current(cx.resources)
            .str("import.footage_interpretation_on_replace")
            == "remember";
        let mut params = json!({ "item": item, "file": file, "keep_interpretation": keep });
        if let Some(group) = group {
            params[bae_model::UNDO_GROUP] = json!(group);
        }
        cx.invoke_with("item.replace_file", params);
    }
    verify::report(cx, tr("Replace Footage File"), probed);
}

/// File > Replace Footage > With Layered Comp: a Photoshop file imported as one picture
/// becomes a composition of its layers, wherever it is used.
pub(crate) fn replace_with_layered_comp(cx: &PanelContext<'_>, session: &SharedSession) {
    let item = replace_target(cx, session);
    // One layer of a file stays what it is (AE).
    let whole = |v: &bae_model::PrimView<'_>| bae_model::psd::LayerImage::from_asset(v).is_none();
    let file = |item: &PrimPath| {
        cx.stage.prim(item).filter(whole)?;
        footage_file(cx.stage, item).filter(|p| is_photoshop(p))
    };
    let Some((item, path)) = item.and_then(|item| file(&item).map(|path| (item, path))) else {
        why::say(cx, ids::REPLACE_WITH_LAYERS, why::NO_LAYERED);
        return;
    };
    let defaults = ImportDefaults::of(&crate::prefs::current(cx.resources));
    let parent = item.parent();
    let kind = Default::default();
    let mut job =
        crate::dialogs::photoshop::PhotoshopDialog::new(path, parent, None, None, defaults, kind);
    job.replace_with_comp(item);
    let dialogs = crate::dialogs::shared(cx.resources);
    dialogs.lock().photoshop_queue.push_back(job);
}

fn queue_psd_replace(
    cx: &PanelContext<'_>,
    path: &Path,
    item: &PrimPath,
    defaults: &ImportDefaults,
) -> bool {
    if !is_photoshop(path) {
        return false;
    }
    let Some(view) = cx.stage.prim(item) else {
        return false;
    };
    let mut job = crate::dialogs::photoshop::PhotoshopDialog::new(
        path.to_owned(),
        None,
        None,
        None,
        defaults.clone(),
        Default::default(),
    );
    job.replace(item.clone(), &view);
    crate::dialogs::shared(cx.resources)
        .lock()
        .photoshop_queue
        .push_back(job);
    true
}

/// File > Import > Multiple Files (Cmd/Ctrl+Alt+I): the open panel comes back
/// after each import until it is cancelled (AE).
pub(crate) fn import_multiple(cx: &mut PanelContext<'_>, session: &SharedSession) {
    let folder = import_folder(cx, session);
    let mut request = request();
    request.title = tr("Import Multiple Files").to_owned();
    // A guard against a picker that never cancels (a script).
    for _ in 0..1000 {
        if !choose_import(cx, &request, folder.clone(), false) {
            break;
        }
    }
}

/// Chinese strings of this module (keys are the English text, see
/// `bae_ui::i18n`).
pub(crate) const ZH: &[(&str, &str)] = &[
    (
        "This media requires the optional FFmpeg decoder component.",
        "素材需要安装可选的 FFmpeg 解码组件。",
    ),
    (
        "Some files require the optional FFmpeg decoder component.",
        "部分素材需要安装可选的 FFmpeg 解码组件。",
    ),
    ("Download decoder component", "下载解码组件"),
    ("Downloading the decoder component…", "正在下载解码组件…"),
    (
        "Download the Windows x64 LGPL shared build from BtbN (82 MB). BAE will retry the import automatically.",
        "从 BtbN 下载 Windows x64 LGPL 动态库（82 MB）。安装后 BAE 会自动重试导入。",
    ),
    (
        "BAE could not install the decoder. Check the network or install it offline.",
        "解码组件安装失败。请检查网络或离线安装。",
    ),
    (
        "For offline installation, place the FFmpeg 8.1 shared libraries in this folder, then retry.",
        "离线安装时，请将 FFmpeg 8.1 动态库放入下方目录，再点“重试”。",
    ),
    ("Retry", "重试"),
    ("Skip unavailable files", "跳过无法读取的文件"),
    ("Relink Assets", "批量重新链接素材"),
    ("Finding missing footage…", "正在查找缺失素材…"),
    ("Additional footage items found:", "自动找回的其他素材："),
    ("Still missing:", "仍缺失的素材："),
    (
        "Choose a frame from the original image sequence.",
        "请选择原始图像序列中的一帧。",
    ),
    (
        "Could not locate the image sequence.",
        "找不到完整的图像序列。",
    ),
    ("Unreadable frames", "无法读取的帧"),
    ("Could not verify the image sequence.", "无法校验图像序列。"),
    // File > Import and dropped files (`import`).
    ("Force alphabetical order", "强制按字母顺序排列"),
    ("Import As:", "导入为："),
    ("Create Composition", "创建合成"),
    ("Render Queue Complete", "渲染队列已完成"),
    ("Import File", "导入文件"),
    ("After Effects Project...", "After Effects 项目..."),
    ("Import Multiple Files", "导入多个文件"),
    ("File", "文件"),
    ("File...", "文件..."),
    ("Multiple Files...", "多个文件..."),
    ("Import", "导入"),
    ("Replace Footage File", "替换素材文件"),
    ("Replace with Layered Comp", "替换为带分层的合成"),
    ("Reload Footage", "重新加载素材"),
    (
        auto_reload::GONE,
        "Photoshop 文件里已经没有下面这些图层。用到它们的素材显示为缺失，文件里重新有了这些图层就会恢复。",
    ),
    ("Scan for Changed Footage", "扫描更改的素材"),
    (
        "Show Frame File Name in Info Panel",
        "在信息面板中显示帧素材的文件名",
    ),
    ("Reveal in Explorer", "在资源管理器中显示"),
    (
        "These files could not be imported because their format is not supported:",
        "以下文件的格式不受支持，无法导入：",
    ),
];

/// Registers this module's Chinese strings (`MotionUiModule::build`).
pub(crate) fn register(app: &mut bae_app::AppBuilder) {
    bae_ui::i18n::register(ZH);
    bae_ui::i18n::register(crate::artwork::follow::ZH);
    app.insert_resource(Arc::new(crate::artwork::follow::Followers::default()));
    bae_ui::i18n::register(bae_import::ZH);
    let watcher = Arc::new(auto_reload::FocusReload::default());
    app.insert_resource(watcher.clone());
    let _ = app.register_arc::<dyn bae_gpu::WarmUp>("bae.media/focus-reload", watcher);
    let _ = app.register_arc::<dyn bae_gpu::WarmUp>(
        "bae.media/import-formats",
        Arc::new(verify::FormatWarmUp),
    );
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn h264_422_10_import_explains_how_to_convert_the_clip() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../bae-media/tests/fixtures/h264-422-10.mp4");
        let result = probe(&[path], &ImportDefaults::default());
        if bae_media::component::installed() {
            assert_eq!(result.files.len(), 1);
            assert!(!result.needs_decoder);
            return;
        }
        assert!(result.needs_decoder);
        let message = bae_media::MediaError::UnsupportedH264422TenBit.to_string();
        assert!(result.files.is_empty());
        assert_eq!(
            result.failed,
            [format!("h264-422-10.mp4 — {}", tr(&message))]
        );
        assert!(crate::render_queue::ZH.iter().any(|(en, zh)| *en == message
            && zh.contains("H.264 4:2:2 10 位")
            && zh.contains("ProRes")));
    }
}
