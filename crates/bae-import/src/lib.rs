//! What files are, before they are in a project: movies, stills and image sequences, sound, 3D
//! models, data, drawings and Photoshop files. [`probe`] reads as much of each as the project
//! notes and gives what the command `item.import` takes. No window is needed, and nothing is
//! asked: what the user could be asked about is left in [`Probed`].

mod drawings;
pub mod photoshop;
pub mod xmp;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use bae_i18n::tr;
use bae_media::sequence::{ScannedItem, scan_directory};
use bae_media::{MediaFormats, MediaLibrary, OpenOptions, SequenceInfo, SequenceMode};
use bae_model::{ColdSort as _, Time};
use bae_motion::ImportFile;
use bae_prefs::Preferences;

pub use drawings::{ZH, become_layer, stay_layer};

pub fn formats() -> &'static MediaFormats {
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
    /// Some of `failed` can be read once the decoder of the system is installed.
    pub needs_decoder: bool,
    /// What is to be said of the others.
    pub notices: Vec<String>,
    /// Sequences whose frames are to be looked at one by one.
    pub sequences_to_verify: Vec<(PathBuf, String, SequenceMode)>,
    /// Indexes of `files` whose alpha the file does not label ([`settle_unlabeled`]).
    pub unlabeled: Vec<usize>,
    /// The layers of the Illustrator and PDF files among `files`, by path: their names from
    /// the lowest up ([`stay_layer`]).
    pub art_layers: HashMap<String, Vec<String>>,
}

/// AE's name for a sequence item ([`bae_model::asset::sequence_name`]).
pub fn sequence_name(seq: &SequenceInfo) -> String {
    bae_model::asset::sequence_name(&seq.pattern, (seq.first, seq.last), false)
}

pub fn is_photoshop(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("psd") || e.eq_ignore_ascii_case("psb"))
}

/// Illustrator and PDF files, imported as vector footage.
pub fn is_vector(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("ai") || e.eq_ignore_ascii_case("pdf"))
}

pub fn file_name(path: &Path) -> String {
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
    pub fn of(prefs: &bae_prefs::Preferences) -> Self {
        use bae_media::MediaKind;
        ImportDefaults {
            sequence_fps: sequence_fps(prefs),
            ntsc_drop_frame: prefs.str("import.indeterminate_media_ntsc") == "drop_frame",
            report_missing: prefs.bool("import.report_missing_frames"),
            verify_frames: prefs.bool("import.verify_individual_frames"),
            unlabeled_alpha: UnlabeledAlpha::of(prefs.str("import.interpret_unlabeled_alpha_as")),
            still_duration: still_duration(prefs),
            labels: Some([
                footage_label(prefs, MediaKind::Still),
                footage_label(prefs, MediaKind::Movie),
                footage_label(prefs, MediaKind::Audio),
                prefs.int("labels.label_default_3d_model"),
            ]),
            sequence_range: None,
            model_pictures: None,
        }
    }
}

/// Probe one file (or the sequence it belongs to when `sequences`).
pub fn probe_file(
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
        out.notices
            .extend(model_notice(&file_name(path), &found.left_out));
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
        let Ok(page) = bae_interop_ai::footage::read(path) else {
            out.failed.push(file_name(path));
            return;
        };
        let [w, h] = page.size;
        let notice = drawings::notice(&file_name(path), &page.lacks);
        out.notices.extend(notice);
        out.art_layers
            .insert(path.to_string_lossy().into_owned(), page.layers);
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
                            ranges(&seq.missing)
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
            xmp::import_xmp(path, &mut attrs);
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
                markers: xmp::file_markers(&info.path),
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
pub fn guess_alpha(library: &bae_media::MediaLibrary, path: &Path) -> Option<bae_media::AlphaMode> {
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
pub fn footage(
    path: &Path,
    sequence: bool,
    alphabetical: bool,
    range: Option<(i64, i64)>,
) -> Result<ImportFile, String> {
    if is_photoshop(path) && !sequence {
        return photoshop::merged_footage(path);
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
    let failed = out.failed.into_iter().next();
    out.files.into_iter().next().ok_or_else(|| {
        let said = failed.and_then(|f| Some(f.split_once(" \u{2014} ")?.1.to_owned()));
        let opened = || formats().open(path, &Default::default()).err();
        let why = said.or_else(|| opened().map(|e| e.to_string()));
        let why = why.map_or_else(String::new, |why| format!(": {why}"));
        format!("cannot import {} as footage{why}", path.display())
    })
}

/// Probe chosen or dropped paths: files (with their sequences) and folders.
pub fn probe(paths: &[PathBuf], defaults: &ImportDefaults) -> Probed {
    probe_selected(paths, defaults, SequenceMode::Sequence)
}

/// [`probe`], with the way a single file of a sequence is taken.
pub fn probe_selected(
    paths: &[PathBuf],
    defaults: &ImportDefaults,
    sequence: SequenceMode,
) -> Probed {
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

/// Interprets the files with unlabeled alpha as Preferences ▸ Import says;
/// returns those to ask about (taken out of `probed`), in order.
pub fn settle_unlabeled(
    library: Option<&bae_media::MediaLibrary>,
    pref: UnlabeledAlpha,
    probed: &mut Probed,
) -> Vec<ImportFile> {
    let mut asks = Vec::new();
    for i in std::mem::take(&mut probed.unlabeled).into_iter().rev() {
        let (alpha, matte) = match pref {
            UnlabeledAlpha::AskUser => {
                asks.push(probed.files.remove(i));
                continue;
            }
            UnlabeledAlpha::Guess => {
                let guessed =
                    library.and_then(|l| guess_alpha(l, Path::new(&probed.files[i].path)));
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

/// Sets `file`'s alpha interpretation (`alpha_mode` ignore, straight or
/// premultiplied, with a black matte).
pub fn interpret(file: &mut ImportFile, alpha: &str, invert: bool) {
    file.attrs.insert(
        "alpha_mode".into(),
        bae_model::Value::Enum(alpha.to_owned()),
    );
    if invert && alpha != "ignore" {
        file.attrs
            .insert("invert_alpha".into(), bae_model::Value::Bool(true));
    }
}

/// Compact contiguous frame numbers so a long missing range fits in the alert.
pub fn ranges(numbers: &[i64]) -> String {
    let mut parts = Vec::new();
    let mut numbers = numbers.iter().copied().peekable();
    while let Some(start) = numbers.next() {
        let mut end = start;
        while let Some(n) = numbers.next_if(|n| n.checked_sub(1) == Some(end)) {
            end = n;
        }
        parts.push(if end == start {
            start.to_string()
        } else {
            format!("{start}–{end}")
        });
    }
    parts.join(", ")
}

/// What of a 3D model file is not in the project, in a sentence.
pub fn model_notice(name: &str, left: &bae_render::model::LeftOut) -> Option<String> {
    let mut parts = Vec::new();
    for (count, what) in [
        (left.cameras, "{n} camera(s)"),
        (left.lights, "{n} light(s)"),
        (left.curves, "{n} curve(s) or NURBS surface(s)"),
    ] {
        if count > 0 {
            parts.push(tr(what).replace("{n}", &count.to_string()));
        }
    }
    let mut out = String::new();
    if !parts.is_empty() {
        out = tr("Not imported: {parts}.").replace("{parts}", &parts.join(", "));
    }
    if !left.pictures.is_empty() {
        let missing = tr("Pictures not found: {names}.");
        out += &missing.replace("{names}", &left.pictures.join(", "));
    }
    (!out.is_empty()).then(|| format!("{name} — {out}"))
}

/// Frames a library of its own keeps: it reads one frame at a time.
const OWN_CACHE_BYTES: u64 = 16 << 20;

/// One of its own, for a few reads.
pub fn own_library() -> Arc<MediaLibrary> {
    Arc::new(MediaLibrary::new(
        MediaFormats::builtin(),
        Arc::new(bae_media::FrameCache::new(OWN_CACHE_BYTES)),
    ))
}

/// Import page: frames per second of image sequences.
pub fn sequence_fps(p: &Preferences) -> f64 {
    p.float("import.sequence_footage_fps")
}

/// Import page: the duration of still footage when it is fixed (else the
/// length of the composition: `None`). The timecode counts frames at 30 fps.
pub fn still_duration(p: &Preferences) -> Option<Time> {
    if p.str("import.still_footage_duration_mode") != "fixed_duration" {
        return None;
    }
    let [h, m, s, f] = bae_prefs::parse_timecode(p.str("import.still_footage_duration_timecode"))?;
    let seconds = f64::from(h * 3600 + m * 60 + s) + f64::from(f) / 30.0;
    (seconds > 0.0).then(|| Time::from_seconds(seconds))
}

/// Labels page: the default label of imported footage.
pub fn footage_label(p: &Preferences, kind: bae_media::MediaKind) -> i64 {
    use bae_media::MediaKind;
    p.int(match kind {
        MediaKind::Still => "labels.label_default_still",
        MediaKind::Audio => "labels.label_default_audio",
        MediaKind::ImageSequence | MediaKind::Movie => "labels.label_default_video",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
