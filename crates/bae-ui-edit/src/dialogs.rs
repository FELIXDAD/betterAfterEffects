//! What the dialogs of the tables (`windows/dialogs-*.txt`) do: what they say when they open, and
//! the one command OK runs. What a dialog has and nobody has made yet is grey ([`missing`]).

pub(crate) mod attributes;
mod hold;
pub(crate) mod modify;
mod subclip;

use std::sync::{Mutex, PoisonError};

use bae_edit::query::{Clip, TrackKind};
use bae_edit::{Fit, Timeline};
use bae_model::{FrameRate, PrimPath, Time};
use bae_ui::theme::color as colors;
use bae_ui::{Invocation, PanelContext, tr};
use bae_ui_panels::table::{DialogSide, Listed, Part, Row, Value, Values, Window};
use egui::{Sense, Stroke, StrokeKind, Ui, vec2};
use serde_json::{Map, Value as Json, json};

use crate::actions;
use crate::captions;
use crate::effects;
use crate::export;
use crate::loud::Loudest;
use crate::markers;
use crate::media;
use crate::prefs;
use crate::session::{EditSession, SharedEdit};
use crate::still;
use crate::subclips;
use crate::sync;
use crate::timecode::{timecode, typed};

pub(crate) const NEW_SEQUENCE: &str = "pr.new_sequence";
const REFRAME: &str = "pr.auto_reframe";

/// How large a sequence of `size` is in another shape, and what is written behind its name: the
/// shorter side stays as long as it is. `None`: the user says it.
fn reframed(ratio: &str, size: [u32; 2]) -> Option<([f64; 2], &'static str)> {
    let short = f64::from(size[0].min(size[1]));
    let even = |n: f64| (n / 2.0).round() * 2.0;
    Some(match ratio {
        "square" => ([short; 2], "1x1"),
        "vertical" => ([short, even(short * 16.0 / 9.0)], "9x16"),
        "portrait" => ([short, even(short * 5.0 / 4.0)], "4x5"),
        "wide" => ([even(short * 16.0 / 9.0), short], "16x9"),
        _ => return None,
    })
}
/// What the new sequence is called follows its shape, unless the user gave it a name.
fn name_reframed(session: &EditSession, values: &mut Values) {
    let Some(t) = session.timeline() else { return };
    let named = |to: &str| {
        let (_, says) = reframed(to, t.sequence.size)?;
        Some(format!("{} ({says})", t.sequence.name))
    };
    let now = values.get("name").and_then(Value::text).unwrap_or_default();
    let all = ["square", "vertical", "portrait", "wide"];
    if !all.iter().any(|to| named(to).as_deref() == Some(now)) {
        return;
    }
    let ratio = values.get("ratio").and_then(Value::text);
    if let Some(name) = ratio.and_then(named) {
        values.insert("name", Value::Text(name));
    }
}

/// The Fit Clip window, which opens by itself.
pub(crate) const FIT: &str = "pr.fit";
/// The Marker window, which opens where a marker is already.
pub(crate) const MARKER: &str = "pr.marker";

// Covers in part: `pr:menu/file.new.adjustment-layer`, `pr:menu/file.new.black-video`, `pr:menu/file.new.color-matte`, `pr:menu/file.new.transparent-video`, `pr:PR-PRJ-020`: no bars, no countdown, nobody is asked for a name
// Covers in part: `pr:menu/file.new.sequence`: its size, its rate and how many tracks only
// Covers in part: `pr:menu/clip.speed-duration`: no pitch, no interpolation, always linked
// Covers in part: `pr:menu/clip.video-options.frame-hold-options`: no filters; what it says of a clip that holds a frame already was not measured
// Covers in part: `pr:menu/clip.audio-options.audio-gain`: not tried beside Premiere yet
// Covers in part: `pr:menu/sequence.auto-reframe-sequence`, `pr:PR-PRJ-028`: the middle of the picture, nobody follows what matters in it, nothing is nested
// Covers in part: `pr:menu/sequence.sequence-settings`: size, rate, pixels and sample rate only
// Covers in part: `pr:menu/sequence.add-tracks`, `pr:menu/sequence.delete-tracks`: no kinds of tracks
// Covers in part: `pr:menu/markers.edit-marker`: no names and values of a cue point
/// The controls a dialog has and nobody has made yet; `*`: every one that is not named here with
/// a `+`.
fn missing(window: &str) -> &'static [&'static str] {
    match window {
        "pr.speed" => &["linked", "pitch", "interpolation"],
        "pr.new_sequence" => &[
            "*",
            "+mode",
            "+rate",
            "+width",
            "+height",
            "+video_tracks",
            "+audio_tracks",
            "+name",
            "+presets",
        ],
        "pr.sequence_settings" => &["*", "+rate", "+width", "+height", "+pixels", "+sample_rate"],
        "pr.add_tracks" => &["audio_kind", "submix_at", "submix_kind"],
        "pr.delete_tracks" => &["submix", "submix_which"],
        "pr.caption_track" => &["format", "stream", "style"],
        // (A still has no rate of its own.)
        _ if is_new_item(window) => &["rate", "pixels"],
        captions::EXPORT => &["format", "rate", "styling"],
        export::EDL_WINDOW => &["*", "+title", "+start", "+video"],
        media::NEW_OFFLINE => &["pixels", "sample_rate"],
        export::PROXY_WINDOW => &["watermark"],
        // (A film is written as this computer does it best.)
        export::RENDER_WINDOW => &["source", "format", "preset", "effects"],
        sync::MULTICAM_WINDOW => &[
            "single",
            "assign",
            "marker",
            "channel",
            "preset",
            "offset",
            "move_sources",
            "audio_channels",
        ],
        sync::SYNCHRONIZE_WINDOW => &["timecode", "marker", "channel"],
        // (The system's own window asks where.)
        export::MARKERS_WINDOW => &["browse"],
        "pr.start_time" => &["default", "from_clip"],
        "pr.marker" => &["parameters", "add_parameter", "remove_parameter"],
        "pr.fit" => &["always"],
        // (Files here have two channels at most, square pixels or what they say, and no fields.)
        modify::WINDOW => &[
            "preset",
            "save_preset",
            "delete_preset",
            "clips",
            "listen",
            "play",
            "override",
            "lut",
            "pixels",
            "fields_from",
            "fields",
            "display",
            "alternate",
            "projection",
        ],
        "pr.add_guide" => &["color"],
        "pr.save_preset" => &["description"],
        REFRAME => &["tracking", "nesting"],
        "pr.frame_hold" => &["filters"],
        "pr.mismatch" => &["*"],
        attributes::PASTE | attributes::REMOVE => {
            &["vector_motion", "masks", "sound_types", "sound_list"]
        }
        _ => &[],
    }
}

/// File > New: an item without a file.
fn is_new_item(window: &str) -> bool {
    NEW_ITEMS.iter().any(|(id, ..)| *id == window)
}

/// Their windows, what they are, what they are called and their colour.
type NewItem = (&'static str, &'static str, &'static str, Option<[f64; 4]>);
const NEW_ITEMS: [NewItem; 4] = [
    (
        "pr.adjustment_layer",
        "adjustment",
        "Adjustment Layer",
        None,
    ),
    (
        "pr.black_video",
        "solid",
        "Black Video",
        Some([0.0, 0.0, 0.0, 1.0]),
    ),
    ("pr.color_matte", "solid", "Color Matte", None),
    (
        "pr.transparent_video",
        "solid",
        "Transparent Video",
        Some([0.0; 4]),
    ),
];

fn is_missing(window: &str, control: &str) -> bool {
    if window == prefs::WINDOW {
        return !prefs::Prefs::has(control);
    }
    let all = missing(window);
    match all.first() {
        Some(&"*") => !all.iter().any(|m| m.strip_prefix('+') == Some(control)),
        _ => all.contains(&control),
    }
}

/// What a dialog remembers beside its values while it is open.
struct About {
    rate: FrameRate,
    /// How long the clips would be at 100 %, where that is the same for all of them.
    long: Option<Time>,
    /// The values there were at first: only what is another one afterwards is written.
    first: Values,
    /// What several clips have several values of.
    mixed: Vec<&'static str>,
    marker: Option<PrimPath>,
    /// Where what is placed ends.
    end: Option<Time>,
    /// Which frame is held is said without a time.
    no_time: bool,
    /// What of clips is pasted or removed.
    attributes: attributes::About,
    subclip: subclip::About,
    modify: modify::About,
    /// How loud the clips get, for Audio Gain.
    loudest: Loudest,
}

impl Default for About {
    fn default() -> Self {
        About {
            rate: FrameRate::FPS_25,
            long: None,
            first: Values::new(),
            mixed: Vec::new(),
            marker: None,
            end: None,
            no_time: false,
            attributes: attributes::About::default(),
            subclip: subclip::About::default(),
            modify: modify::About::default(),
            loudest: Loudest::default(),
        }
    }
}

pub(crate) struct Dialogs {
    program: SharedEdit,
    about: Mutex<About>,
}

/// The lists of effects of those two windows.
fn is_attributes(part: &Part) -> bool {
    matches!(part.id, "video_list" | "audio_list")
}

fn is_of_attributes(window: &Window) -> bool {
    matches!(window.id, attributes::PASTE | attributes::REMOVE)
}

/// `23.976` as it is meant. `None`: it is none of the list's; what has it keeps it.
fn rate_of(name: &str) -> Option<FrameRate> {
    let whole = |n| FrameRate { num: n, den: 1 };
    let less = |n: u32| FrameRate {
        num: n * 1000,
        den: 1001,
    };
    match name {
        "23.976" => Some(less(24)),
        "29.97" => Some(less(30)),
        "59.94" => Some(less(60)),
        _ => name.parse().ok().filter(|n| *n > 0).map(whole),
    }
}

fn name_of(rate: FrameRate) -> String {
    let fps = rate.as_f64();
    match fps.fract() == 0.0 {
        true => format!("{fps}"),
        false => format!("{}", (fps * 1000.0).round() / 1000.0),
    }
}

const PIXELS: &[(&str, f64)] = &[("square", 1.0)];

/// Its name, how large it is, and its rate, as the list says it.
type Preset = (&'static str, [f64; 2], &'static str);
/// What new sequences can be like, in their groups. (The first is what
/// Premiere has open at first; how those of the other groups are was not read.)
const PRESETS: &[(&str, &[Preset])] = &[
    ("Broadcast", &[]),
    (
        "HD 1080p",
        &[
            ("HD 1080p 23.976 fps", [1920.0, 1080.0], "23.976"),
            ("HD 1080p 25 fps", [1920.0, 1080.0], "25"),
            ("HD 1080p 29.97 fps", [1920.0, 1080.0], "29.97"),
            ("HD 1080p 50 fps", [1920.0, 1080.0], "50"),
            ("HD 1080p 59.94 fps", [1920.0, 1080.0], "59.94"),
        ],
    ),
    (
        "Social",
        &[
            ("Social 9x16 30 fps", [1080.0, 1920.0], "30"),
            ("Social 1x1 30 fps", [1080.0, 1080.0], "30"),
            ("Social 4x5 30 fps", [1080.0, 1350.0], "30"),
        ],
    ),
    ("UHD (4K) HDR", &[]),
    (
        "UHD (4K)",
        &[
            ("UHD (4K) 23.976 fps", [3840.0, 2160.0], "23.976"),
            ("UHD (4K) 25 fps", [3840.0, 2160.0], "25"),
            ("UHD (4K) 29.97 fps", [3840.0, 2160.0], "29.97"),
            ("UHD (4K) 50 fps", [3840.0, 2160.0], "50"),
            ("UHD (4K) 59.94 fps", [3840.0, 2160.0], "59.94"),
        ],
    ),
    ("Legacy", &[]),
];
/// The groups that are open, and the one that is chosen, as values of the dialog.
const OPEN: &str = "presets_open";
const CHOSEN: &str = "presets";

/// The rows of the presets: the groups, and what is in those that are open.
fn presets(values: &Values) -> Vec<Row> {
    let text = |key| values.get(key).and_then(Value::text).unwrap_or_default();
    let (opened, chosen) = (text(OPEN), text(CHOSEN));
    let mut out = Vec::new();
    for (group, all) in PRESETS {
        let open = opened.split('|').any(|o| o == *group);
        out.push(Row {
            id: (*group).to_owned(),
            cells: vec![tr(group).into()],
            open: Some(open && !all.is_empty()),
            off: all.is_empty(),
            ..Row::default()
        });
        for (name, ..) in all.iter().filter(|_| open) {
            out.push(Row {
                id: (*name).to_owned(),
                cells: vec![(*name).into()],
                deep: 1,
                selected: chosen == *name,
                ..Row::default()
            });
        }
    }
    out
}

fn is_presets(part: &Part) -> bool {
    part.id == CHOSEN && part.name.en == "Available Presets"
}

/// The one value all have; `None`: they have several, or there are none.
fn one<T: PartialEq>(mut all: impl Iterator<Item = T>) -> Option<T> {
    let first = all.next()?;
    all.all(|v| v == first).then_some(first)
}

/// The tracks of a kind, by their number, as a list says them.
fn tracks(t: &Timeline, kind: TrackKind) -> impl Iterator<Item = (usize, &PrimPath, String)> {
    let name = match kind {
        TrackKind::Audio => "Audio",
        TrackKind::Caption => "Captions",
        _ => "Video",
    };
    let own = t.tracks.iter().filter(move |t| t.info.kind == kind);
    own.map(move |t| {
        let info = &t.info;
        let name = format!("{} {}", tr(name), info.number);
        (info.number, &info.path, name)
    })
}

/// Set as many attributes of one thing at once, at no time in particular.
fn set(path: &PrimPath, all: Vec<(&str, bae_model::Value)>) -> Invocation {
    let one = |(attr, value): (&str, bae_model::Value)| json!({"path": path, "attr": attr, "time": Time::ZERO, "value": value});
    let edits: Vec<_> = all.into_iter().map(one).collect();
    Invocation::with_params("attr.set_many", json!({ "edits": edits }))
}

impl Dialogs {
    pub(crate) fn new(program: SharedEdit) -> Self {
        Dialogs {
            program,
            about: Mutex::default(),
        }
    }

    fn about(&self) -> std::sync::MutexGuard<'_, About> {
        self.about.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn show_marker(&self, cx: &PanelContext<'_>, values: &mut Values) {
        let session = self.program.lock();
        let mut about = self.about();
        let Some(view) = about.marker.as_ref().and_then(|m| cx.stage.prim(m)) else {
            return;
        };
        about.rate = session
            .timeline()
            .map_or(FrameRate::FPS_25, |t| t.sequence.frame_rate);
        let text = |attr: &str| {
            let own = view.value(attr).and_then(|v| Some(v.as_str()?.to_owned()));
            Value::Text(own.unwrap_or_default())
        };
        let time = |attr: &str| {
            let own = view.value(attr).and_then(bae_model::Value::as_time);
            own.unwrap_or_default()
        };
        let label = view.value("label").and_then(bae_model::Value::as_f64);
        let kind = match text("marker:type") {
            Value::Text(kind) if kind == "flash_cue" => "flash".to_owned(),
            Value::Text(kind) if !kind.is_empty() => kind,
            _ => "comment".to_owned(),
        };
        values.extend([
            ("name", text("name")),
            ("comments", text("comment")),
            (
                "duration",
                Value::Text(timecode(about.rate, time("duration"))),
            ),
            ("kind", Value::Text(kind)),
            ("url", text("url")),
            ("frame_target", text("frame_target")),
            ("color", Value::Number(label.unwrap_or(0.0))),
        ]);
    }
}

/// What the controls say.
struct Said<'a>(&'a Map<String, Json>);

impl Said<'_> {
    fn text(&self, id: &str) -> &str {
        self.0.get(id).and_then(Json::as_str).unwrap_or_default()
    }

    fn number(&self, id: &str) -> f64 {
        self.0.get(id).and_then(Json::as_f64).unwrap_or(0.0)
    }

    fn on(&self, id: &str) -> bool {
        self.0.get(id).and_then(Json::as_bool).unwrap_or(false)
    }
}

impl DialogSide for Dialogs {
    fn knows(&self, _: &str) -> bool {
        true
    }

    fn has(&self, window: &Window, control: &Part) -> bool {
        !is_missing(window.id, control.id)
    }

    fn is_mixed(&self, window: &Window, control: &Part) -> bool {
        let about = self.about();
        about.mixed.contains(&control.id)
            || is_of_attributes(window) && about.attributes.is_partly(control.id)
    }

    fn is_off(&self, window: &Window, control: &Part) -> bool {
        let about = self.about();
        match window.id {
            hold::HOLD => control.id == "frame" && about.no_time,
            _ => is_of_attributes(window) && about.attributes.is_off(window.id, control.id),
        }
    }

    fn opens(&self, cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
        if window.id == MARKER {
            let marker = markers::in_front(&self.program.lock(), cx.stage).1;
            self.about().marker = marker;
            return self.show_marker(cx, values);
        }
        if subclip::is(window) {
            let asked = subclips::asked(&mut self.program.lock());
            let mut about = self.about();
            about.mixed.clear();
            return about.subclip.opens(cx.stage, asked, window.id, values);
        }
        if window.id == prefs::WINDOW {
            let mut session = self.program.lock();
            self.about().mixed.clear();
            if let Some(page) = session.page_of_prefs.take() {
                values.insert("page", Value::Number(page));
            }
            session.prefs.follow(cx.resources);
            let all = session.prefs.all().iter();
            return values.extend(all.map(|(id, value)| (*id, value.clone())));
        }
        if window.id == modify::WINDOW {
            let mut session = self.program.lock();
            let mut about = self.about();
            about.mixed.clear();
            return about.modify.opens(cx.stage, &mut session, values);
        }
        let session = self.program.lock();
        let mut about = self.about();
        about.mixed.clear();
        let t = session.timeline();
        about.rate = t.map_or(FrameRate::FPS_25, |t| t.sequence.frame_rate);
        let numbered = |name: &str| {
            let known = cx.stage.prims_of(&bae_model::PrimType::SEQUENCE).len();
            Value::Text(format!("{} {:02}", tr(name), known + 1))
        };
        let clip = |c: &PrimPath| Some(t?.clip(c)?.1);
        match window.id {
            "pr.speed" => {
                let chosen = session.chosen();
                let places: Vec<_> = chosen.iter().filter_map(clip).map(|c| c.place).collect();
                let long = |p: &bae_edit::Place| p.duration().0 as f64 * p.speed / 100.0;
                let long = |p| Time(long(p).round() as i64);
                about.long = one(places.iter().map(long));
                let speed = one(places.iter().map(|p| p.speed));
                let reverse = one(places.iter().map(|p| p.reverse));
                let duration = one(places.iter().map(|p| p.duration()));
                let duration = duration.map(|d| Value::Text(timecode(about.rate, d)));
                for (id, value) in [
                    ("speed", speed.map(Value::Number)),
                    ("duration", duration),
                    ("reverse", reverse.map(Value::On)),
                ] {
                    match value {
                        Some(value) => _ = values.insert(id, value),
                        None => {
                            values.remove(id);
                            about.mixed.push(id);
                        }
                    }
                }
            }
            attributes::PASTE | attributes::REMOVE => {
                about.attributes = attributes::About::of(cx.stage, &session, window.id);
                about.attributes.opens(window.id, values);
            }
            hold::HOLD => {
                about.mixed = hold::opens(cx.stage, &session, values);
                about.no_time = hold::has_no_time(values);
            }
            "pr.gain" => about.loudest = Loudest::of(cx, &session),
            "pr.nest" => _ = values.insert("name", numbered("Nested Sequence")),
            REFRAME => {
                let s = t.map(|t| &t.sequence);
                let name = s.map_or("", |s| s.name.as_str());
                values.insert("name", Value::Text(format!("{name} (1x1)")));
            }
            "pr.save_preset" => {
                let name = effects::name_now(&session, cx.stage);
                values.insert("name", Value::Text(name.unwrap_or_default()));
            }
            sync::MULTICAM_WINDOW => {
                values.insert("name", Value::Text(tr("Multicam").to_owned()));
            }
            "pr.new_sequence" => {
                values.insert("name", numbered("Sequence"));
                values
                    .entry(OPEN)
                    .or_insert_with(|| Value::Text("HD 1080p".into()));
            }
            // As large as the sequence in front.
            id if is_new_item(id) || id == media::NEW_OFFLINE => {
                let size = t.map_or([1920, 1080], |t| t.sequence.size);
                let rate = t.map_or(FrameRate::FPS_25, |t| t.sequence.frame_rate);
                values.extend([
                    ("width", Value::Number(size[0].into())),
                    ("height", Value::Number(size[1].into())),
                    ("rate", Value::Text(name_of(rate))),
                ]);
            }
            "pr.add_tracks" => {
                let Some(t) = t else { return };
                for (at, kind) in [
                    ("video_at", TrackKind::Video),
                    ("audio_at", TrackKind::Audio),
                ] {
                    let last = tracks(t, kind).count();
                    values.insert(at, Value::Text(last.to_string()));
                }
            }
            "pr.start_time" => {
                let Some(t) = t else { return };
                let start = timecode(about.rate, t.sequence.start_timecode);
                values.insert("start", Value::Text(start));
            }
            export::EDL_WINDOW => {
                let Some(t) = t else { return };
                let start = timecode(about.rate, t.sequence.start_timecode);
                values.extend([
                    ("title", Value::Text(t.sequence.name.clone())),
                    ("start", Value::Text(start)),
                    ("video", Value::Text("1".into())),
                ]);
            }
            export::MARKERS_WINDOW => {
                let Some(t) = t else { return };
                values.insert("name", Value::Text(t.sequence.name.clone()));
                values
                    .entry("kind")
                    .or_insert_with(|| Value::Text("html".into()));
            }
            "pr.sequence_settings" => {
                let Some(t) = t else { return };
                let own = &t.sequence;
                let pixels = PIXELS.iter().find(|(_, a)| *a == own.pixel_aspect);
                values.extend([
                    ("rate", Value::Text(name_of(own.frame_rate))),
                    ("width", Value::Number(own.size[0].into())),
                    ("height", Value::Number(own.size[1].into())),
                    (
                        "pixels",
                        Value::Text(pixels.map_or("", |(name, _)| name).to_owned()),
                    ),
                    (
                        "sample_rate",
                        Value::Text(own.audio_sample_rate.to_string()),
                    ),
                ]);
            }
            _ => {}
        }
        about.first.clone_from(values);
    }

    fn changed(&self, cx: &PanelContext<'_>, window: &Window, control: &Part, values: &mut Values) {
        if (window.id, control.id) == (hold::HOLD, "where") {
            hold::changed(cx.stage, &self.program.lock(), values);
            self.about().no_time = hold::has_no_time(values);
            return;
        }
        if (window.id, control.id) == (REFRAME, "ratio") {
            return name_reframed(&self.program.lock(), values);
        }
        let mut about = self.about();
        if is_of_attributes(window) {
            return about.attributes.changed(control.id, values);
        }
        if subclip::is(window) {
            return about.subclip.changed(control.id, values);
        }
        let long = about.long.map(|l| l.0 as f64);
        let number = |values: &Values, id| values.get(id).and_then(Value::number);
        match (window.id, control.id) {
            // The one follows from the other: the same part of the source is shown. Where the
            // clips are of several lengths it is another one for each.
            ("pr.speed", "speed") => {
                let speed = number(values, "speed").unwrap_or(100.0).max(0.01);
                match long {
                    Some(long) => {
                        let long = Time((long * 100.0 / speed).round() as i64);
                        values.insert("duration", Value::Text(timecode(about.rate, long)));
                    }
                    None => {
                        values.remove("duration");
                        about.mixed.push("duration");
                    }
                }
            }
            ("pr.speed", "duration") => {
                let text = values.get("duration").and_then(Value::text);
                let to = text.and_then(|t| typed(about.rate, t, Time::ZERO, Time::ZERO));
                match (to.filter(|to| *to > Time::ZERO), long) {
                    (Some(to), Some(long)) => {
                        let speed = long * 100.0 / to.0 as f64;
                        values.insert("speed", Value::Number((speed * 100.0).round() / 100.0));
                        values.insert("duration", Value::Text(timecode(about.rate, to)));
                    }
                    (Some(to), None) => {
                        values.remove("speed");
                        about.mixed.push("speed");
                        values.insert("duration", Value::Text(timecode(about.rate, to)));
                    }
                    // (It says again what it was.)
                    (None, _) => match about.first.get("duration") {
                        Some(was) => _ = values.insert("duration", was.clone()),
                        None => _ = values.remove("duration"),
                    },
                }
            }
            ("pr.new_sequence", "mode") => {
                let size = match values.get("mode").and_then(Value::text) {
                    Some("hd1080") => [1920.0, 1080.0],
                    Some("uhd") => [3840.0, 2160.0],
                    Some("social") => [1080.0, 1920.0],
                    _ => return,
                };
                values.insert("width", Value::Number(size[0]));
                values.insert("height", Value::Number(size[1]));
            }
            ("pr.new_sequence", "width" | "height") => {
                values.insert("mode", Value::Text("custom".into()));
            }
            _ => {}
        }
    }

    fn runs(
        &self,
        cx: &PanelContext<'_>,
        window: &Window,
        command: &str,
        values: Map<String, Json>,
    ) -> Option<Invocation> {
        let said = Said(&values);
        let session = self.program.lock();
        let mut about = self.about();
        let does = |params| Some(Invocation::with_params(command, params));
        if is_of_attributes(window) {
            let own = about
                .attributes
                .runs(cx.stage, &session, window.id, &values);
            return own.map(|(id, params)| Invocation::with_params(id, params));
        }
        if subclip::is(window) {
            return does(about.subclip.runs(window.id, &said)?);
        }
        if window.id == modify::WINDOW {
            return does(about.modify.runs(&said)?);
        }
        if window.id == prefs::WINDOW {
            return does(prefs::said(&values));
        }
        let time = |id: &str| typed(about.rate, said.text(id), Time::ZERO, Time::ZERO);
        let chosen = session.chosen();
        match window.id {
            "pr.speed" if !chosen.is_empty() => {
                // (What is empty stays what it is for each of them.)
                let mut params = json!({
                    "clips": chosen, "ripple": said.on("ripple"), "linked": session.linked,
                });
                for id in ["speed", "reverse"] {
                    if let Some(value) = said.0.get(id) {
                        params[id] = value.clone();
                    }
                }
                if !said.0.contains_key("speed")
                    && let Some(long) = time("duration").filter(|t| *t > Time::ZERO)
                {
                    params["duration"] = json!(long);
                }
                does(session.along(params))
            }
            "pr.nest" if !chosen.is_empty() && !said.text("name").trim().is_empty() => {
                let name = said.text("name").trim();
                does(json!({"clips": chosen, "name": name, "linked": session.linked}))
            }
            REFRAME => {
                let s = &session.timeline()?.sequence;
                let own = || [said.number("width"), said.number("height")];
                let size = reframed(said.text("ratio"), s.size).map_or_else(own, |(size, _)| size);
                let [width, height] = size.map(|n| n.clamp(2.0, 16_384.0) as u32);
                does(json!({
                    "sequence": s.path, "name": said.text("name"), "width": width, "height": height,
                }))
            }
            "pr.new_sequence" if !said.text("name").trim().is_empty() => does(json!({
                "name": said.text("name").trim(), "width": said.0["width"], "height": said.0["height"],
                "frame_rate": rate_of(said.text("rate"))?,
                "video_tracks": said.0["video_tracks"], "audio_tracks": said.0["audio_tracks"],
            })),
            hold::HOLD => does(hold::edits(cx.stage, &session, &said)?),
            "pr.gain" => {
                let t = session.timeline()?.clone();
                let sound = |c: &PrimPath| {
                    let (track, clip) = t.clip(c)?;
                    let is = t.tracks[track].info.kind == TrackKind::Audio;
                    is.then_some(clip)
                };
                let own = |c: &Clip| {
                    let view = cx.stage.prim(&c.path);
                    let own = view.and_then(|v| v.value("audio:gain")?.as_f64());
                    own.unwrap_or(0.0)
                };
                let to = |c: &Clip| match said.text("how") {
                    "set" => Some(said.number("set")),
                    "adjust" => Some(own(c) + said.number("adjust")),
                    // (None while they are still listened to.)
                    "max_peak" => Some(said.number("peak") - about.loudest.most()?),
                    "all_peaks" => Some(said.number("peak") - about.loudest.of_clip(&c.path)?),
                    _ => None,
                };
                let one = |c: &Clip| {
                    let gain = bae_model::Value::Float(to(c)?.clamp(-96.0, 96.0));
                    Some(
                        json!({"path": c.path, "attr": "audio:gain", "time": Time::ZERO, "value": gain}),
                    )
                };
                let edits: Vec<_> = chosen.iter().filter_map(sound).filter_map(one).collect();
                if edits.is_empty() {
                    return None;
                }
                does(json!({ "edits": edits }))
            }
            "pr.add_tracks" => {
                let sequence = &session.timeline()?.sequence.path;
                let kinds = ["video", "audio", "submix"].map(|kind| {
                    let after = said.text(&format!("{kind}_at")).parse::<usize>().ok();
                    json!({"kind": kind, "count": said.0.get(kind), "after": after})
                });
                let some = kinds
                    .into_iter()
                    .filter(|k| k["count"].as_f64() > Some(0.0));
                let some: Vec<_> = some.collect();
                (!some.is_empty()).then(|| does(json!({"sequence": sequence, "all": some})))?
            }
            id if let Some((_, kind, name, color)) =
                NEW_ITEMS.iter().find(|(own, ..)| *own == id) =>
            {
                let folder = crate::project::folder_of(&session, cx.stage);
                let folder = folder.map_or("/assets".to_owned(), |f| f.to_string());
                let color = color.map_or(values.get("color").cloned(), |c| Some(json!(c)));
                let aspect = session.timeline().map(|t| t.sequence.pixel_aspect);
                does(json!({
                    "kind": kind, "name": tr(name), "parent": folder, "color": color,
                    "width": values.get("width"), "height": values.get("height"),
                    "pixel_aspect": aspect,
                }))
            }
            media::NEW_OFFLINE => {
                let folder = crate::project::folder_of(&session, cx.stage);
                let folder = folder.map_or("/assets".to_owned(), |f| f.to_string());
                does(json!({
                    "kind": "placeholder", "name": tr("Offline File"), "parent": folder,
                    "width": values.get("width"), "height": values.get("height"),
                    "frame_rate": rate_of(said.text("rate"))?.as_f64(),
                    "duration": Time::from_seconds(10.0),
                }))
            }
            // (The files are not ours to delete.)
            media::OFFLINE_WINDOW if said.text("how") != "delete" => {
                let items = media::meant(&session, cx.stage, false);
                (!items.is_empty()).then(|| does(json!({ "items": items })))?
            }
            media::FIND_WINDOW => does(json!(values)),
            export::PROXY_WINDOW => does(json!(values)),
            "pr.automate" if !session.items.is_empty() => does(json!(values)),
            export::RENDER_WINDOW if !chosen.is_empty() => does(json!(values)),
            export::SHOTS_WINDOW if !chosen.is_empty() => {
                let some = ["cut", "bin", "markers"].iter().any(|id| said.on(id));
                some.then(|| does(json!(values)))?
            }
            id @ (sync::MULTICAM_WINDOW | sync::SYNCHRONIZE_WINDOW) => {
                sync::can(&session, cx.stage, id).then(|| does(json!(values)))?
            }
            "pr.caption_track" => {
                let sequence = &session.timeline()?.sequence.path;
                does(json!({"sequence": sequence, "kind": "caption"}))
            }
            captions::EXPORT => does(json!({"what": "export", "kind": "srt"})),
            export::EDL_WINDOW => does(json!({
                "as": "edl", "title": said.text("title"), "start": said.text("start"),
                "video": said.text("video"),
            })),
            export::MARKERS_WINDOW => does(json!({
                "as": "markers", "kind": said.text("kind"), "name": said.text("name"),
            })),
            "pr.delete_tracks" => {
                let t = session.timeline()?;
                let mut gone: Vec<&PrimPath> = Vec::new();
                for (kind, name) in [
                    (TrackKind::Video, "video"),
                    (TrackKind::Audio, "audio"),
                    (TrackKind::Caption, "caption"),
                ] {
                    if !said.on(name) {
                        continue;
                    }
                    match said.text(&format!("{name}_which")) {
                        "empty" => {
                            let own = t.tracks.iter().filter(|t| t.info.kind == kind);
                            let empty = own.filter(|t| t.clips().is_empty());
                            gone.extend(empty.map(|t| &t.info.path));
                        }
                        number => gone.extend(
                            tracks(t, kind)
                                .filter(|(n, ..)| n.to_string() == number)
                                .map(|(_, path, _)| path),
                        ),
                    }
                }
                (!gone.is_empty()).then(|| does(json!({ "tracks": gone })))?
            }
            "pr.start_time" => {
                let start = bae_model::Value::Time(time("start")?);
                Some(set(
                    &session.timeline()?.sequence.path,
                    vec![("start_timecode", start)],
                ))
            }
            "pr.sequence_settings" => {
                use bae_model::Value::{Float, FrameRate, Int};
                // Only what is another one now: a rate the list does not have stays, too.
                let is_new = |id: &str| {
                    let first = about.first.get(id).map(Value::json);
                    first.as_ref() != said.0.get(id)
                };
                let whole = |id: &str| Some(Int(said.number(id) as i64));
                let pixels = PIXELS.iter().find(|(name, _)| *name == said.text("pixels"));
                let all = [
                    ("width", "width", whole("width")),
                    ("height", "height", whole("height")),
                    (
                        "rate",
                        "frame_rate",
                        rate_of(said.text("rate")).map(FrameRate),
                    ),
                    (
                        "sample_rate",
                        "audio_sample_rate",
                        said.text("sample_rate").parse().ok().map(Int),
                    ),
                    ("pixels", "pixel_aspect", pixels.map(|(_, a)| Float(*a))),
                ];
                let new = all.into_iter().filter(|(id, ..)| is_new(id));
                let new = new.filter_map(|(_, attr, value)| Some((attr, value?)));
                let new: Vec<_> = new.collect();
                // (Nothing new is nothing to undo.)
                Some(set(&session.timeline()?.sequence.path, new))
            }
            MARKER => {
                let kind = match said.text("kind") {
                    "flash" => "flash_cue",
                    kind => kind,
                };
                does(json!({
                    "path": about.marker.as_ref()?, "name": said.text("name"),
                    "comment": said.text("comments"), "duration": time("duration")?.max(Time::ZERO),
                    "kind": kind, "url": said.text("url"), "frame_target": said.text("frame_target"),
                    "label": said.0["color"],
                }))
            }
            FIT => {
                let fit: Fit = serde_json::from_value(json!(said.text("fit"))).ok()?;
                let mode = session.fits?;
                let (params, end) = actions::placing(&session, mode, Some(fit), cx.stage).ok()?;
                about.end = Some(end);
                does(session.along(params))
            }
            _ => None,
        }
    }

    fn ran(&self, cx: &mut PanelContext<'_>, done: &Invocation) {
        if matches!(done.id.as_str(), "sequence.create" | "sequence.reframe") {
            self.program.lock().awaits(cx.stage);
        }
        if done.id == "clip.place" {
            let mut session = self.program.lock();
            session.fits = None;
            // On to where it ends, for the next one.
            if let Some(end) = self.about().end.take() {
                session.go_to(end);
            }
        }
    }

    fn takes(&self, control: &Part) -> bool {
        matches!(control.id, "previous" | "next" | "delete") || is_attributes(control)
    }

    fn press(&self, cx: &mut PanelContext<'_>, control: &Part, values: &mut Values) {
        let marker = self.about().marker.clone();
        let (all, _) = markers::in_front(&self.program.lock(), cx.stage);
        let all: Vec<PrimPath> = all.into_iter().map(|m| m.path).collect();
        let now = all.iter().position(|m| Some(m) == marker.as_ref());
        let to = match (control.id, now) {
            ("previous", Some(i)) => i.checked_sub(1).and_then(|i| all.get(i)),
            ("next", Some(i)) => all.get(i + 1),
            ("delete", Some(i)) => {
                cx.invoke_with("marker.delete", json!({ "markers": [all[i]] }));
                all.get(i + 1).or_else(|| all.get(i.checked_sub(1)?))
            }
            _ => None,
        };
        if to.is_some() || control.id == "delete" {
            self.about().marker = to.cloned();
            self.show_marker(cx, values);
        }
    }

    fn own(&self, ui: &mut Ui, _: &mut PanelContext<'_>, part: &Part, values: &mut Values) -> bool {
        match part.id {
            "loudest" => {
                let loud = self.about().loudest.most();
                let loud = loud.map_or("-∞ dB".to_owned(), |db| format!("{db:.1} dB"));
                ui.label(format!("{}: {loud}", tr(part.name.en)));
                true
            }
            "comments" => {
                let mut text = values
                    .get("comments")
                    .and_then(Value::text)
                    .unwrap_or_default()
                    .to_owned();
                let edit = egui::TextEdit::multiline(&mut text).desired_rows(6);
                let edit = edit.desired_width(ui.available_width());
                if ui.add(edit).changed() {
                    values.insert("comments", Value::Text(text));
                }
                true
            }
            "color" => {
                let all = &self.program.lock().habits.markers;
                let now = values.get("color").and_then(Value::number);
                let now = now.unwrap_or(0.0) as usize % all.len();
                ui.horizontal(|ui| {
                    for (i, (color, name)) in all.iter().enumerate() {
                        let (rect, r) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                        ui.painter().rect_filled(rect.shrink(4.0), 2.0, *color);
                        if i == now {
                            let line = Stroke::new(1.5, colors::TEXT_STRONG);
                            let around = rect.shrink(1.5);
                            ui.painter()
                                .rect_stroke(around, 3.0, line, StrokeKind::Inside);
                        }
                        r.widget_info(|| {
                            let kind = egui::WidgetType::RadioButton;
                            egui::WidgetInfo::selected(kind, true, i == now, tr(name))
                        });
                        if r.on_hover_text(tr(name)).clicked() {
                            values.insert("color", Value::Number(i as f64));
                        }
                    }
                });
                true
            }
            _ => still::own(ui, self.program.lock().habits, part),
        }
    }

    fn rows(&self, _: &PanelContext<'_>, part: &Part, values: &Values) -> usize {
        if is_attributes(part) {
            return self.about().attributes.rows(part.id);
        }
        if modify::is_matrix(part) {
            return modify::rows(values);
        }
        match is_presets(part) {
            true => presets(values).len(),
            false => still::rows(part).len(),
        }
    }

    fn row(&self, _: &PanelContext<'_>, part: &Part, i: usize, values: &Values) -> Row {
        if is_attributes(part) {
            return self.about().attributes.row(part.id, i, values);
        }
        if modify::is_matrix(part) {
            return modify::row(i, values);
        }
        match is_presets(part) {
            true => presets(values).swap_remove(i),
            false => still::rows(part).swap_remove(i),
        }
    }

    fn listed(&self, _: &mut PanelContext<'_>, part: &Part, did: Listed, values: &mut Values) {
        if is_attributes(part) {
            return self.about().attributes.listed(part.id, &did, values);
        }
        if modify::is_matrix(part) {
            return modify::listed(&did, values);
        }
        if !is_presets(part) {
            return;
        }
        match did {
            Listed::Open { row, open } => {
                let was = values.get(OPEN).and_then(Value::text).unwrap_or_default();
                let mut all: Vec<&str> = was.split('|').filter(|o| *o != row).collect();
                if open {
                    all.push(&row);
                }
                let all = all.join("|");
                values.insert(OPEN, Value::Text(all));
            }
            Listed::Select(rows) => {
                let known = PRESETS.iter().flat_map(|(_, all)| all.iter());
                let mut known = known.filter(|(name, ..)| rows.iter().any(|r| r == name));
                if let Some((name, size, rate)) = known.next() {
                    values.extend([
                        (CHOSEN, Value::Text((*name).to_owned())),
                        ("mode", Value::Text("custom".into())),
                        ("rate", Value::Text((*rate).to_owned())),
                        ("width", Value::Number(size[0])),
                        ("height", Value::Number(size[1])),
                    ]);
                }
            }
            _ => {}
        }
    }

    fn choices(&self, _: &PanelContext<'_>, control: &Part) -> Option<Vec<(String, String)>> {
        if control.name.en == "Clip Channel Format:" {
            let all = [("stereo", "Stereo"), ("mono", "Mono")];
            return Some(
                all.map(|(id, name)| (id.to_owned(), tr(name).to_owned()))
                    .into(),
            );
        }
        let kind = match control.id {
            "video_at" | "video_which" | "video" => TrackKind::Video,
            "audio_at" | "audio_which" => TrackKind::Audio,
            "caption_which" => TrackKind::Caption,
            _ => return None,
        };
        let session = self.program.lock();
        let t = session.timeline()?;
        let all = tracks(t, kind);
        if control.id == "video" {
            return Some(all.map(|(n, _, name)| (n.to_string(), name)).collect());
        }
        Some(match control.id.ends_with("_at") {
            true => {
                let first = ("0".to_owned(), tr("Before First Track").to_owned());
                let after = |name: String| tr("After {}").replace("{}", &name);
                let rest = all.map(|(n, _, name)| (n.to_string(), after(name)));
                std::iter::once(first).chain(rest).collect()
            }
            false => {
                let empty = ("empty".to_owned(), tr("All Empty Tracks").to_owned());
                let rest = all.map(|(n, _, name)| (n.to_string(), name));
                std::iter::once(empty).chain(rest).collect()
            }
        })
    }
}
