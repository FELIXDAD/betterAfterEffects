//! The Preferences the motion workspace reads (bae-prefs' `Arc<PrefsStore>`
//! app resource; AE's factory defaults without one, e.g. in tests): default
//! label colors, Create Layers at Composition Start Time, and the import
//! defaults. Values are passed to the commands, which stay preference-free.

use std::sync::Arc;

use bae_app::Resources;
use bae_model::{LayerKind, Time};
use bae_prefs::{Preferences, PrefsStore};

/// The current preferences.
pub(crate) fn current(resources: &Resources) -> Arc<Preferences> {
    resources
        .get::<Arc<PrefsStore>>()
        .map(|s| s.current())
        .unwrap_or_default()
}

/// Labels page: the default label of a new layer of `kind`.
pub(crate) fn layer_label(p: &Preferences, kind: LayerKind) -> i64 {
    let key = match kind {
        LayerKind::Solid => "labels.label_default_solid",
        LayerKind::Text => "labels.label_default_text",
        LayerKind::Shape => "labels.label_default_shape",
        LayerKind::Null => "labels.label_default_null",
        LayerKind::Camera => "labels.label_default_camera",
        LayerKind::Light => "labels.label_default_light",
        LayerKind::Adjustment => "labels.label_default_adjustment",
        LayerKind::PreComp => "labels.label_default_comp",
        LayerKind::Footage => "labels.label_default_video",
        LayerKind::Audio => "labels.label_default_audio",
        // AE 26: 3D shapes take the Other 3D label.
        LayerKind::Mesh => "labels.label_default_other_3d",
    };
    p.int(key)
}

/// Labels page: the default label of new compositions.
pub(crate) fn comp_label(p: &Preferences) -> i64 {
    p.int("labels.label_default_comp")
}

/// Default label for newly created comment or segmentation markers.
pub(crate) fn marker_label(prefs: &Preferences, segment: bool) -> usize {
    prefs.int(if segment {
        "labels.label_default_marker_segmentation"
    } else {
        "labels.label_default_marker_comment"
    }) as usize
}

/// Creation preferences used by the Layer menu and the drawing tools.
pub(crate) fn apply_layer_defaults(
    resources: &Resources,
    session: &crate::session::SharedSession,
    comp: &bae_motion::query::CompInfo,
    kind: LayerKind,
    params: &mut serde_json::Value,
) {
    use serde_json::json;
    let p = current(resources);
    params["label"] = json!(layer_label(&p, kind));
    if !p.bool("composition.create_layers_at_comp_start") {
        params["start"] = json!(session.lock().time(&comp.path));
    }
    if p.bool("composition.default_position_separate_dimensions") {
        params["separate_position"] = json!(true);
    }
    if matches!(kind, LayerKind::Footage | LayerKind::Audio)
        && !p.bool("disk.create_layer_markers_from_xmp")
    {
        params["footage_markers"] = json!(false);
    }
    if !matches!(
        kind,
        LayerKind::PreComp | LayerKind::Footage | LayerKind::Audio
    ) && p.str("composition.synthetic_layers_duration_mode") == "fixed_duration"
        && let Some(frames) = bae_ui::widgets::TimeFormat::timecode(comp.frame_rate.as_f64())
            .parse(p.str("composition.synthetic_layers_duration_timecode"))
    {
        let frames = frames.clamp(1, comp.frame_rate.time_to_frame(Time::MAX));
        params["duration"] = json!(comp.frame_rate.frame_to_time(frames));
    }
}

/// Import page: frames per second of image sequences.
pub(crate) fn sequence_fps(p: &Preferences) -> f64 {
    p.float("import.sequence_footage_fps")
}

/// Import page: the duration of still footage when it is fixed (else the
/// length of the composition: `None`). The timecode counts frames at 30 fps.
pub(crate) fn still_duration(p: &Preferences) -> Option<Time> {
    if p.str("import.still_footage_duration_mode") != "fixed_duration" {
        return None;
    }
    let [h, m, s, f] = bae_prefs::parse_timecode(p.str("import.still_footage_duration_timecode"))?;
    let seconds = f64::from(h * 3600 + m * 60 + s) + f64::from(f) / 30.0;
    (seconds > 0.0).then(|| Time::from_seconds(seconds))
}

/// Labels page: the default label of imported footage.
pub(crate) fn footage_label(p: &Preferences, kind: bae_media::MediaKind) -> i64 {
    use bae_media::MediaKind;
    p.int(match kind {
        MediaKind::Still => "labels.label_default_still",
        MediaKind::Audio => "labels.label_default_audio",
        MediaKind::ImageSequence | MediaKind::Movie => "labels.label_default_video",
    })
}
