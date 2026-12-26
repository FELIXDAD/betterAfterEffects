//! Importing files: File > Import > File (Cmd/Ctrl+I), Import > Multiple
//! Files (Cmd/Ctrl+Alt+I) and files or folders dragged from Finder / Explorer
//! onto the Project panel.
//!
//! Files are probed here with `bae-media` (size, frame rate, duration, alpha,
//! sequences) and imported with one `item.import` (one undo step). A numbered
//! image picked or dropped on its own imports its whole sequence, named like
//! AE (`shot_[0001-0024].png`); a dropped folder keeps its structure. Files no
//! format can read are reported in an alert, like AE's import error.

use bae_model::ColdSort as _;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

pub(crate) mod auto_reload;
mod decoder;
mod drawings;
pub(crate) mod locate;
mod verify;
pub use decoder::DecoderDialog;
pub(crate) use verify::FrameChecks;

use crate::actions::ids;
use bae_media::sequence::{ScannedItem, scan_directory};
use bae_media::{MediaFormats, OpenOptions, SequenceInfo, SequenceMode};
use bae_model::PrimPath;
use bae_motion::{ImportFile, query};
use bae_ui::files::{OpenRequest, SharedFilePicker};
use bae_ui::{PanelContext, tr};
use serde_json::json;

use crate::session::SharedSession;
use crate::why;

pub(crate) fn formats() -> &'static MediaFormats {
    static FORMATS: OnceLock<MediaFormats> = OnceLock::new();
    FORMATS.get_or_init(MediaFormats::builtin)
}

/// Probed files ready for `item.import`, and the names of those that cannot
/// be imported.
#[derive(Clone, Debug, Default)]
pub struct Probed {
    pub files: Vec<ImportFile>,
    pub photoshop: Vec<(PathBuf, Option<String>)>,
    pub failed: Vec<String>,
    needs_decoder: bool,
    notices: Vec<String>,
    sequences_to_verify: Vec<(PathBuf, String, SequenceMode)>,
    /// Indexes of `files` whose alpha the file does not label.
    unlabeled: Vec<usize>,
}

/// AE's name for a sequence item ([`bae_model::asset::sequence_name`]).
pub fn sequence_name(seq: &SequenceInfo) -> String {
    bae_model::asset::sequence_name(&seq.pattern, (seq.first, seq.last), false)
}

fn is_photoshop(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("psd") || e.eq_ignore_ascii_case("psb"))
}

/// Illustrator and PDF files, imported as vector footage.
fn is_vector(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("ai") || e.eq_ignore_ascii_case("pdf"))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Import defaults (Preferences > Import and Labels).
#[derive(Clone, Debug)]
pub struct ImportDefaults {
    /// Frames per second of image sequences.
    pub sequence_fps: f64,
    /// Drop-frame counting for unlabeled NTSC footage.
    pub ntsc_drop_frame: bool,
    /// Duration given to stills (`None`: the length of the composition).
    pub still_duration: Option<bae_model::Time>,
    /// Labels of stills, moving footage, audio and 3D models.
    pub labels: Option<[i64; 4]>,
    /// Report gaps between the first and last sequence frame.
    pub report_missing: bool,
    /// Decode each existing frame in the background to check it is readable.
    pub verify_frames: bool,
    /// Interpret Unlabeled Alpha As.
    pub unlabeled_alpha: UnlabeledAlpha,
    /// The first and the last frame of an image sequence to take; `None`: all.
    pub sequence_range: Option<(i64, i64)>,
    /// Where else a 3D model's pictures are looked for.
    pub model_pictures: Option<PathBuf>,
}

/// Preferences ▸ Import ▸ Interpret Unlabeled Alpha As: what File ▸ Import
/// does with a file that does not say whether its alpha is straight or
/// premultiplied.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum UnlabeledAlpha {
    /// Ask in AE's dialog, one file at a time.
    #[default]
    AskUser,
    /// Read it off the first frame (straight when the pixels do not tell).
    Guess,
    Ignore,
    Straight,
    /// Premultiplied, matted with this colour.
    Premultiplied([f64; 3]),
}

impl UnlabeledAlpha {
    fn of(value: &str) -> Self {
        match value {
            "guess" => Self::Guess,
            "ignore_alpha" => Self::Ignore,
            "straight_unmatted" => Self::Straight,
            "premultiplied_black" => Self::Premultiplied([0.0; 3]),
            "premultiplied_white" => Self::Premultiplied([1.0; 3]),
            _ => Self::AskUser,
        }
    }
}

impl Default for ImportDefaults {
    /// AE's factory defaults.
    fn default() -> Self {
        ImportDefaults {
            sequence_fps: 30.0,
            ntsc_drop_frame: true,
            still_duration: None,
            labels: None,
            report_missing: true,
            verify_frames: false,
            unlabeled_alpha: UnlabeledAlpha::AskUser,
            sequence_range: None,
            model_pictures: None,
        }
    }
}

impl ImportDefaults {
    pub(crate) fn of(prefs: &bae_prefs::Preferences) -> Self {
        use bae_media::MediaKind;
        ImportDefaults {
            sequence_fps: crate::prefs::sequence_fps(prefs),
            ntsc_drop_frame: prefs.str("import.indeterminate_media_ntsc") == "drop_frame",
            report_missing: prefs.bool("import.report_missing_frames"),
            verify_frames: prefs.bool("import.verify_individual_frames"),
            unlabeled_alpha: UnlabeledAlpha::of(prefs.str("import.interpret_unlabeled_alpha_as")),
            still_duration: crate::prefs::still_duration(prefs),
            labels: Some([
                crate::prefs::footage_label(prefs, MediaKind::Still),
                crate::prefs::footage_label(prefs, MediaKind::Movie),
                crate::prefs::footage_label(prefs, MediaKind::Audio),
                prefs.int("labels.label_default_3d_model"),
            ]),
            sequence_range: None,
            model_pictures: None,
        }
    }
}

/// Probe one file (or the sequence it belongs to when `sequences`).
fn probe_file(
    path: &Path,
    folder: Option<&str>,
    sequence: SequenceMode,
    defaults: &ImportDefaults,
    seen: &mut HashSet<PathBuf>,
    out: &mut Probed,
) {
    // 3D models (glTF / GLB / OBJ / FBX): read in the background from now on.
    if bae_render::model::is_model_file(path) {
        if !seen.insert(path.to_path_buf()) {
            return;
        }
        let found = match bae_render::model::probe(path, defaults.model_pictures.as_deref()) {
            Ok(found) => found,
            Err(why) => {
                out.failed.push(format!("{} — {why}", file_name(path)));
                return;
            }
        };
        let file = bae_render::model::ModelFile {
            pictures: defaults.model_pictures.clone(),
            top: bae_render::model::TopNode::InLayer,
            ..path.into()
        };
        let _ = bae_render::model::get_file(&file, false);
        let mut attrs = std::collections::BTreeMap::new();
        attrs.insert("kind".to_owned(), bae_model::Value::Enum("model".into()));
        attrs.insert("width".to_owned(), bae_model::Value::Int(1000));
        attrs.insert("height".to_owned(), bae_model::Value::Int(1000));
        // Where AE puts a new layer of the model: the middle of its box, or
        // its only top node (read from the file's bounds, not its meshes).
        let mut put = |name: &str, value| attrs.insert(format!("model:{name}"), value);
        put("top_in_layer", bae_model::Value::Bool(true));
        if let Some(a) = found.anchor {
            put("anchor", bae_model::Value::Vec3(a));
        }
        if let Some(p) = found.placement {
            put("position", bae_model::Value::Vec3(p.position));
            put("scale", bae_model::Value::Vec3(p.scale));
            put("orientation", bae_model::Value::Vec3(p.orientation));
        }
        // Replaced or reloaded: what the file has now.
        if let Ok(clips) = serde_json::to_string(&found.clips) {
            let clips = bae_model::Value::String(clips);
            attrs.insert(bae_model::asset::MODEL_CLIPS.to_owned(), clips);
        }
        out.notices.extend(crate::model_layers::notice(
            &file_name(path),
            &found.left_out,
        ));
        if let Some(d) = defaults.still_duration {
            attrs.insert("duration".into(), bae_model::Value::Time(d));
        }
        if let Some([.., model]) = defaults.labels {
            attrs.insert("label".into(), bae_model::Value::Int(model));
        }
        out.files.push(ImportFile {
            path: path.to_string_lossy().into_owned(),
            name: Some(file_name(path)),
            attrs,
            folder: folder.map(str::to_owned),
            markers: Vec::new(),
        });
        return;
    }
    // Data files (JSON, CSV, TSV, mgJSON): footage without pictures whose
    // text expressions and data layers read (AE's data-driven animation).
    if let Some(format) = path
        .extension()
        .and_then(|e| e.to_str())
        .and_then(bae_model::data::DataFormat::from_extension)
    {
        if !seen.insert(path.to_path_buf()) {
            return;
        }
        let text = std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned());
        let parsed = text
            .as_ref()
            .ok()
            .and_then(|t| bae_model::data::DataSource::parse(format, t).ok());
        let (Ok(text), Some(parsed)) = (text, parsed) else {
            out.failed.push(file_name(path));
            return;
        };
        let mut attrs = std::collections::BTreeMap::new();
        attrs.insert("kind".to_owned(), bae_model::Value::Enum("data".into()));
        attrs.insert(
            bae_model::data::FORMAT.to_owned(),
            bae_model::Value::String(format.token().into()),
        );
        attrs.insert(
            bae_model::data::SOURCE.to_owned(),
            bae_model::Value::String(text),
        );
        attrs.insert("has_video".to_owned(), bae_model::Value::Bool(false));
        attrs.insert("has_audio".to_owned(), bae_model::Value::Bool(false));
        // mgJSON has time: its samples plus one frame at 30 fps (AE 26.2.1).
        if let Some(d) = parsed.duration() {
            let fps = bae_model::FrameRate::from_fps(30.0);
            attrs.insert("frame_rate".to_owned(), bae_model::Value::FrameRate(fps));
            attrs.insert(
                "duration".to_owned(),
                bae_model::Value::Time(bae_model::Time::from_seconds(d) + fps.frame_duration()),
            );
        }
        out.files.push(ImportFile {
            path: path.to_string_lossy().into_owned(),
            name: Some(file_name(path)),
            attrs,
            folder: folder.map(str::to_owned),
            markers: Vec::new(),
        });
        return;
    }
    // Illustrator and PDF files: vector footage of their first artboard
    // (AE's Import As Footage), drawn as vectors.
    if is_vector(path) {
        if !seen.insert(path.to_path_buf()) {
            return;
        }
        let Ok(page) = bae_interop_ai::draw_page(path) else {
            out.failed.push(file_name(path));
            return;
        };
        let [w, h] = page.size;
        let notice = drawings::notice(&file_name(path), &page.lacks);
        out.notices.extend(notice);
        let mut attrs = std::collections::BTreeMap::new();
        attrs.insert("kind".to_owned(), bae_model::Value::Enum("vector".into()));
        // AE rounds the artboard up to whole pixels.
        let px = |v: f64| bae_model::Value::Int(v.ceil().clamp(1.0, 30_000.0) as i64);
        attrs.insert("width".to_owned(), px(w));
        attrs.insert("height".to_owned(), px(h));
        attrs.insert("has_video".to_owned(), bae_model::Value::Bool(true));
        attrs.insert("has_audio".to_owned(), bae_model::Value::Bool(false));
        if let Some(d) = defaults.still_duration {
            attrs.insert("duration".into(), bae_model::Value::Time(d));
        }
        if let Some([still, ..]) = defaults.labels {
            attrs.insert("label".into(), bae_model::Value::Int(still));
        }
        out.files.push(ImportFile {
            path: path.to_string_lossy().into_owned(),
            name: Some(file_name(path)),
            attrs,
            folder: folder.map(str::to_owned),
            markers: Vec::new(),
        });
        return;
    }
    if is_photoshop(path) {
        if seen.insert(path.to_owned()) {
            out.photoshop
                .push((path.to_owned(), folder.map(str::to_owned)));
        }
        return;
    }
    let options = OpenOptions {
        sequence,
        sequence_frame_rate: bae_model::FrameRate::from_fps(defaults.sequence_fps),
        sequence_range: defaults.sequence_range,
        ..Default::default()
    };
    let info = match bae_media::audio::file_info(path) {
        Some(info) => Ok(info),
        None if bae_media::audio::is_audio_file(path) && !bae_media::component::installed() => {
            Err(bae_media::MediaError::DecoderComponentRequired)
        }
        None => formats()
            .open(path, &options)
            .map(|source| source.info().clone()),
    };
    match info {
        Ok(info) => {
            // Several frames of one sequence picked: one item.
            if !seen.insert(info.path.clone()) {
                return;
            }
            let name = match &info.sequence {
                Some(seq) => {
                    let part = defaults.sequence_range.is_some();
                    let name = match part {
                        true => bae_model::asset::sequence_name(
                            &seq.pattern,
                            (seq.first, seq.last),
                            part,
                        ),
                        false => sequence_name(seq),
                    };
                    if defaults.report_missing && !seq.missing.is_empty() {
                        out.notices.push(format!(
                            "{name} — {}: {}",
                            tr("Missing frames"),
                            verify::ranges(&seq.missing)
                        ));
                    }
                    if defaults.verify_frames {
                        out.sequences_to_verify
                            .push((info.path.clone(), name.clone(), sequence));
                    }
                    name
                }
                None => file_name(path),
            };
            let mut attrs: std::collections::BTreeMap<String, bae_model::Value> = info
                .asset_attributes()
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect();
            if defaults.sequence_range.is_some() && info.sequence.is_some() {
                attrs.insert("sequence:part".into(), bae_model::Value::Bool(true));
            }
            crate::progress_metadata::import_xmp(path, &mut attrs);
            use bae_media::MediaKind;
            if info.timecode.is_none()
                && info
                    .video
                    .as_ref()
                    .and_then(|v| v.frame_rate)
                    .is_some_and(bae_media::time::is_ntsc)
            {
                attrs.insert(
                    "timecode:drop_frame".into(),
                    bae_model::Value::Bool(defaults.ntsc_drop_frame),
                );
            }
            if info.kind == MediaKind::Still
                && let Some(d) = defaults.still_duration
            {
                attrs.insert("duration".into(), bae_model::Value::Time(d));
            }
            if let Some([still, video, audio, _]) = defaults.labels {
                let label = match info.kind {
                    MediaKind::Still => still,
                    MediaKind::Audio => audio,
                    MediaKind::ImageSequence | MediaKind::Movie => video,
                };
                attrs.insert("label".into(), bae_model::Value::Int(label));
            }
            if info.video.as_ref().is_some_and(|v| v.alpha_unlabeled) {
                out.unlabeled.push(out.files.len());
            }
            out.files.push(ImportFile {
                path: info.path.to_string_lossy().into_owned(),
                name: Some(name),
                attrs,
                folder: folder.map(str::to_owned),
                // AE and Premiere write their markers into the file's XMP.
                markers: crate::progress_metadata::file_markers(&info.path),
            });
        }
        Err(
            error @ (bae_media::MediaError::HevcDecoderUnavailable
            | bae_media::MediaError::DecoderComponentRequired
            | bae_media::MediaError::UnsupportedH264422TenBit),
        ) => {
            out.needs_decoder |= !bae_media::component::installed();
            out.failed
                .push(format!("{} — {}", file_name(path), tr(&error.to_string())));
        }
        Err(bae_media::MediaError::UnsupportedRaw(name)) => out.failed.push(format!(
            "{} — {} {name}",
            file_name(path),
            tr("Unsupported camera codec")
        )),
        Err(_) => out.failed.push(file_name(path)),
    }
}

/// Probe a dropped folder: its sequences and files, then its subfolders, in
/// a project folder of the same name (`rel`).
fn probe_dir(
    dir: &Path,
    rel: &str,
    defaults: &ImportDefaults,
    seen: &mut HashSet<PathBuf>,
    out: &mut Probed,
) {
    let Ok(items) = scan_directory(dir, &[]) else {
        out.failed.push(file_name(dir));
        return;
    };
    for item in items {
        match item {
            ScannedItem::File(p) => {
                // Hidden and system files (".DS_Store", "Thumbs.db") are not footage.
                let name = file_name(&p);
                if name.starts_with('.') || name.eq_ignore_ascii_case("thumbs.db") {
                    continue;
                }
                probe_file(&p, Some(rel), SequenceMode::Single, defaults, seen, out);
            }
            ScannedItem::Sequence(seq) if is_photoshop(&seq.path_for(seq.first())) => {
                for &frame in &seq.frames {
                    probe_file(
                        &seq.path_for(frame),
                        Some(rel),
                        SequenceMode::Single,
                        defaults,
                        seen,
                        out,
                    );
                }
            }
            ScannedItem::Sequence(seq) => probe_file(
                &seq.path_for(seq.first()),
                Some(rel),
                SequenceMode::Sequence,
                defaults,
                seen,
                out,
            ),
        }
    }
    let mut subdirs: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|ty| ty.is_dir()))
        .map(|e| e.path())
        .filter(|p| !file_name(p).starts_with('.'))
        .collect();
    subdirs.cold_sort();
    for sub in subdirs {
        probe_dir(
            &sub,
            &format!("{rel}/{}", file_name(&sub)),
            defaults,
            seen,
            out,
        );
    }
}

/// Interpret Footage ▸ Guess: what the pixels of the file's first frame, as
/// stored, say of its alpha.
pub(crate) fn guess_alpha(
    library: &bae_media::MediaLibrary,
    path: &Path,
) -> Option<bae_media::AlphaMode> {
    let request = bae_media::FrameRequest {
        alpha_output: bae_media::AlphaOutput::Straight,
        alpha_override: Some(bae_media::AlphaMode::Straight),
        ..bae_media::FrameRequest::new(0)
    };
    library
        .frame_cpu(path, &bae_media::OpenOptions::default(), &request)
        .ok()?
        .guess_alpha()
}

/// Probe a file that the script host has resolved within the user's chosen directory.
/// `alphabetical`: every picture of its folder, by name.
pub(crate) fn script_footage(
    path: &Path,
    sequence: bool,
    alphabetical: bool,
    range: Option<(i64, i64)>,
) -> Result<ImportFile, String> {
    if is_photoshop(path) && !sequence {
        return crate::dialogs::photoshop::merged_footage(path);
    }
    let mut out = Probed::default();
    probe_file(
        path,
        None,
        match (sequence, alphabetical) {
            (true, true) => SequenceMode::Alphabetical,
            (true, false) => SequenceMode::Sequence,
            _ => SequenceMode::Single,
        },
        &ImportDefaults {
            sequence_range: range,
            ..Default::default()
        },
        &mut HashSet::new(),
        &mut out,
    );
    out.files
        .into_iter()
        .next()
        .ok_or_else(|| format!("cannot import {} as footage", path.display()))
}

/// Probe chosen or dropped paths: files (with their sequences) and folders.
pub fn probe(paths: &[PathBuf], defaults: &ImportDefaults) -> Probed {
    probe_selected(paths, defaults, SequenceMode::Sequence)
}

fn probe_selected(paths: &[PathBuf], defaults: &ImportDefaults, sequence: SequenceMode) -> Probed {
    let mut out = Probed::default();
    let mut seen = HashSet::new();
    for path in paths {
        if path.is_dir() {
            probe_dir(path, &file_name(path), defaults, &mut seen, &mut out);
        } else {
            probe_file(path, None, sequence, defaults, &mut seen, &mut out);
        }
    }
    out
}

/// Route external drops on the Composition and Timeline panels through the same
/// import command as the Project panel, including folders and image sequences;
/// the files also become layers of the open comp (AE), in the same undo step.
pub(crate) fn drop_on_panel(ui: &egui::Ui, cx: &mut PanelContext<'_>) {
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
        take_drop(ui.ctx());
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
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("bae") || e.eq_ignore_ascii_case("baez"))
}

/// A file a drop outside the Project panel opens instead of importing.
pub fn opens_on_drop(path: &std::path::Path) -> bool {
    is_aep(path) || bae_interop_ae::mogrt::is_template(path) || is_bae_project(path)
}

const DROP_TAKEN: &str = "bae-ui-motion.drop-taken";

/// A panel took this frame's dropped files (the Project panel imports them,
/// a comp or the timeline imports or opens them).
pub(crate) fn take_drop(ctx: &egui::Context) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(DROP_TAKEN), pass));
}

/// A project dropped this frame where no panel took it (the window's other
/// parts): the window opens it (`file.open_project`).
pub fn untaken_project_drop(ctx: &egui::Context) -> Option<PathBuf> {
    let pass = ctx.cumulative_pass_nr();
    if ctx.data(|d| d.get_temp::<u64>(egui::Id::new(DROP_TAKEN))) == Some(pass) {
        return None;
    }
    ctx.input(|i| {
        i.raw
            .dropped_files
            .iter()
            .map(|f| f.path().to_owned())
            .find(|p| opens_on_drop(p))
    })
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

/// Interprets the files with unlabeled alpha as Preferences ▸ Import says;
/// returns those to ask about (taken out of `probed`), in order.
fn settle_unlabeled(
    library: Option<&bae_media::MediaLibrary>,
    pref: UnlabeledAlpha,
    probed: &mut Probed,
) -> Vec<ImportFile> {
    use crate::dialogs::unlabeled_alpha::{guess_file, interpret};
    let mut asks = Vec::new();
    for i in std::mem::take(&mut probed.unlabeled).into_iter().rev() {
        let (alpha, matte) = match pref {
            UnlabeledAlpha::AskUser => {
                asks.push(probed.files.remove(i));
                continue;
            }
            UnlabeledAlpha::Guess => {
                let guessed = library.and_then(|l| guess_file(l, Path::new(&probed.files[i].path)));
                match guessed {
                    Some(bae_media::AlphaMode::Premultiplied) => ("premultiplied", None),
                    _ => ("straight", None),
                }
            }
            UnlabeledAlpha::Ignore => ("ignore", None),
            UnlabeledAlpha::Straight => ("straight", None),
            UnlabeledAlpha::Premultiplied(matte) => ("premultiplied", Some(matte)),
        };
        let file = &mut probed.files[i];
        interpret(file, alpha, false);
        if let Some([r, g, b]) = matte {
            file.attrs.insert(
                "premultiply_color".into(),
                bae_model::Value::Color([r, g, b, 1.0]),
            );
        }
    }
    asks.reverse();
    asks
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
        if !selection.sequences {
            SequenceMode::Single
        } else if selection.alphabetical {
            SequenceMode::Alphabetical
        } else {
            SequenceMode::Sequence
        },
        create_comp || selection.create_comp,
        selection.photoshop_kind,
    );
    true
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
        if is_photoshop(&path) {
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
/// system opens it with.
pub(crate) fn edit_original(cx: &PanelContext<'_>, session: &SharedSession) {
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
    let request = OpenRequest {
        title: tr("Set Proxy File").to_owned(),
        filters: Vec::new(),
        multiple: false,
        folders: false,
    };
    let Some(path) = SharedFilePicker::open(cx.resources, &request)
        .into_iter()
        .next()
    else {
        return;
    };
    let defaults = ImportDefaults::of(&crate::prefs::current(cx.resources));
    let mut probed = probe(&[path], &defaults);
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
        crate::dialogs::unlabeled_alpha::interpret(&mut probed.files[i], alpha, false);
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
    let request = OpenRequest {
        title: name.map_or_else(|| title.to_owned(), |name| format!("{title} ({name})")),
        filters: Vec::new(),
        multiple: false,
        folders: false,
    };
    let Some(path) = SharedFilePicker::open(cx.resources, &request)
        .into_iter()
        .next()
    else {
        return;
    };
    if locate::start(cx, &item, &path) {
        return;
    }
    replace_individual(cx, item, path, None);
}

/// Another file for `item`, in one undo step with the rest of `group`.
fn replace_individual(
    cx: &mut PanelContext<'_>,
    item: PrimPath,
    path: PathBuf,
    group: Option<bae_model::UndoGroup>,
) {
    let defaults = ImportDefaults::of(&crate::prefs::current(cx.resources));
    if queue_psd_replace(cx, &path, &item, &defaults) {
        return;
    }
    let mut probed = probe(&[path], &defaults);
    if let Some(file) = probed.files.pop() {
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
    ("Unsupported camera codec", "暂不支持这种相机编码"),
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
    ("Missing frames", "缺少帧"),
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
    bae_ui::i18n::register(drawings::ZH);
    let watcher = Arc::new(auto_reload::FocusReload::default());
    app.insert_resource(watcher.clone());
    let _ = app.register_arc::<dyn bae_gpu::WarmUp>("bae.media/focus-reload", watcher);
    let _ = app.register_arc::<dyn bae_gpu::WarmUp>(
        "bae.media/import-formats",
        Arc::new(verify::FormatWarmUp),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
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

    #[cfg(windows)]
    #[test]
    fn component_import_keeps_a_mixed_selection_in_one_batch() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../bae-media/tests/fixtures");
        let plain = dir.join("h264-192x128.mp4");
        let paths = [plain.clone(), dir.join("h264-422-10.mp4"), plain];
        let result = probe(&paths, &ImportDefaults::default());
        let available = bae_media::component::installed();
        assert_eq!(result.needs_decoder, !available);
        assert_eq!(result.files.len(), 1 + usize::from(available));
        assert_eq!(result.failed.len(), usize::from(!available));
    }

    #[test]
    #[ignore = "requires the additional decoder samples and the offline component"]
    fn component_import_probes_added_movie_and_audio_extensions() {
        let root = PathBuf::from(std::env::var_os("BAE_DECODER_SAMPLES").unwrap());
        let paths = [
            "movie.mpg",
            "dvd.vob",
            "sorenson.flv",
            "pal.dv",
            "ntsc.dv",
            "theora.ogv",
            "tone-dolby.ac3",
            "tone-lossless.ape",
            "tone-pcm.w64",
            "tone-float.caf",
            "tone-surround.dts",
            "tone-narrow.amr",
            "tone-wide.awb",
        ]
        .map(|name| root.join(name));
        let result = probe(&paths, &ImportDefaults::default());
        assert!(result.failed.is_empty(), "{:?}", result.failed);
        assert!(!result.needs_decoder);
        assert_eq!(result.files.len(), paths.len());
        for (i, file) in result.files.iter().enumerate() {
            assert_eq!(
                file.attrs.get("has_video"),
                Some(&bae_model::Value::Bool(i < 6))
            );
            if i >= 6 {
                assert_eq!(
                    file.attrs.get("has_audio"),
                    Some(&bae_model::Value::Bool(true))
                );
            }
        }
    }

    #[test]
    fn component_import_names_unsupported_camera_raw_without_suggesting_a_download() {
        let path = PathBuf::from("clip.braw");
        let mut result = Probed::default();
        probe_file(
            &path,
            None,
            SequenceMode::Single,
            &ImportDefaults::default(),
            &mut HashSet::new(),
            &mut result,
        );
        assert!(!result.needs_decoder);
        assert!(result.failed[0].contains("Blackmagic RAW"));
    }

    #[test]
    fn sequence_names_follow_ae() {
        let seq = |pattern: &str, first, last| SequenceInfo {
            pattern: pattern.into(),
            first,
            last,
            missing: Vec::new(),
        };
        assert_eq!(
            sequence_name(&seq("shot_####.png", 1, 24)),
            "shot_[0001-0024].png"
        );
        assert_eq!(sequence_name(&seq("f#.exr", 7, 120)), "f[7-120].exr");
        assert_eq!(sequence_name(&seq("plain.png", 0, 0)), "plain.png");
    }

    /// Labels ▸ 3D Model: an imported 3D model takes its own default label
    /// (AE: Cyan), not the stills'.
    #[test]
    fn a_3d_model_takes_the_3d_model_label() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tri.obj");
        std::fs::write(&path, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        let prefs = bae_prefs::Preferences::default();
        let probed = probe(&[path], &ImportDefaults::of(&prefs));
        let label = probed.files[0].attrs.get("label");
        assert_eq!(
            label,
            Some(&bae_model::Value::Int(
                prefs.int("labels.label_default_3d_model")
            ))
        );
        assert_ne!(
            label,
            Some(&bae_model::Value::Int(
                prefs.int("labels.label_default_still")
            ))
        );
    }

    /// An 8×1 RGBA TIFF without `ExtraSamples`: its alpha is unlabeled.
    fn unlabeled_tiff(path: &Path) {
        let (w, pixels) = (8_u32, [[255_u8, 0, 0, 128]; 8].concat());
        let entries: [(u16, u16, u32); 9] = [
            (256, 4, w),
            (257, 4, 1),
            (258, 3, 8),
            (259, 3, 1),
            (262, 3, 2),
            (273, 4, 8 + 2 + 9 * 12 + 4),
            (277, 3, 4),
            (278, 4, 1),
            (279, 4, pixels.len() as u32),
        ];
        let mut out = b"II*\0".to_vec();
        out.extend(8_u32.to_le_bytes());
        out.extend(9_u16.to_le_bytes());
        for (tag, kind, value) in entries {
            out.extend(tag.to_le_bytes());
            out.extend(kind.to_le_bytes());
            out.extend(1_u32.to_le_bytes());
            out.extend(value.to_le_bytes());
        }
        out.extend(0_u32.to_le_bytes());
        out.extend(pixels);
        std::fs::write(path, out).unwrap();
    }

    /// Preferences ▸ Import ▸ Interpret Unlabeled Alpha As (AE 26): Ask User
    /// keeps the file for the dialog; the others interpret it at once.
    #[test]
    fn unlabeled_alpha_follows_the_preference() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("matte.tif");
        unlabeled_tiff(&path);
        let probed = || probe(std::slice::from_ref(&path), &ImportDefaults::default());
        let mut ask = probed();
        assert_eq!(ask.unlabeled, [0]);
        let asks = settle_unlabeled(None, UnlabeledAlpha::AskUser, &mut ask);
        assert_eq!((asks.len(), ask.files.len()), (1, 0));
        let attr = |p: &Probed, key: &str| p.files[0].attrs.get(key).cloned();
        let mut white = probed();
        settle_unlabeled(None, UnlabeledAlpha::Premultiplied([1.0; 3]), &mut white);
        assert_eq!(
            attr(&white, "alpha_mode"),
            Some(bae_model::Value::Enum("premultiplied".into()))
        );
        assert_eq!(
            attr(&white, "premultiply_color"),
            Some(bae_model::Value::Color([1.0; 4]))
        );
        let mut ignore = probed();
        settle_unlabeled(None, UnlabeledAlpha::Ignore, &mut ignore);
        assert_eq!(
            attr(&ignore, "alpha_mode"),
            Some(bae_model::Value::Enum("ignore".into()))
        );
        // Guess: red brighter than its alpha can only be straight.
        let library = bae_media::MediaLibrary::new(
            bae_media::MediaFormats::builtin(),
            Arc::new(bae_media::FrameCache::new(1 << 20)),
        );
        let mut guess = probed();
        settle_unlabeled(Some(&library), UnlabeledAlpha::Guess, &mut guess);
        assert_eq!(
            attr(&guess, "alpha_mode"),
            Some(bae_model::Value::Enum("straight".into()))
        );
    }
}
