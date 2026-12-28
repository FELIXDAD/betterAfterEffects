//! The sound of a sequence: each clip on an audio track from where it begins to
//! where it ends, longer where a transition takes more of it
//! (`docs/spec/pr/edit-model.md`). When that is and what it plays then is
//! `bae-edit`'s to say.

use bae_anim::{Curve, LayerTiming};
use bae_edit::query::{Clip, TrackKind};
use bae_edit::{Timeline, level};
use bae_model::{AttrSpec, PrimPath, PrimView, Stage, Time, Value};

use super::live::{Parts, Whose};
use super::loudness::{Fade, Loudness, Shape};
use super::nested::Nested;
use super::{AudioMix, Footage, Input, Place, Track, comp_item, duration_of};
use crate::audio::{footage_with_sound, imported_from};

/// How long before it is heard a clip's file is opened, and how long after
/// that it is closed.
pub(super) const BEFORE: Time = Time(2 * Time::FLICKS_PER_SECOND);
pub(super) const AFTER: Time = Time(5 * Time::FLICKS_PER_SECOND);

/// A clip as long as it is heard without a break.
struct Heard<'t> {
    clip: &'t Clip,
    from: Time,
    to: Time,
    fades: Vec<Fade>,
}

/// What a track plays: each clip once, however many stretches it is in.
fn heard<'t>(track: &'t bae_edit::Track) -> Vec<Heard<'t>> {
    let mut out: Vec<Heard<'t>> = Vec::new();
    let mut add = |clip: &'t Clip, from: Time, to: Time, fade: Option<Fade>| {
        let goes_on = |h: &Heard<'t>| std::ptr::eq(h.clip, clip) && h.to == from;
        // (Of the last ones: before them all have ended.)
        let last = out.len().saturating_sub(3);
        let at = out[last..].iter().rposition(goes_on).map(|i| last + i);
        let at = at.unwrap_or_else(|| {
            out.push(Heard {
                clip,
                from,
                to,
                fades: Vec::new(),
            });
            out.len() - 1
        });
        let known = &mut out[at];
        known.to = to;
        if let Some(fade) = fade.filter(|f| !known.fades.contains(f)) {
            known.fades.push(fade);
        }
    };
    for s in track.stretches() {
        let Some(b) = s.between else {
            add(s.clip, s.from, s.to, None);
            continue;
        };
        let fade = |comes| Fade {
            from: b.from,
            to: b.to,
            comes,
            shape: Shape::of(&b.transition.match_name),
        };
        if let Some(other) = b.other {
            add(other, s.from, s.to, Some(fade(!b.comes)));
        }
        add(s.clip, s.from, s.to, Some(fade(b.comes)));
    }
    out
}

/// A level in dB as what goes evenly from key to key ([`bae_edit::level`]).
fn even(view: &PrimView<'_>, attr: &str) -> Option<Curve> {
    level_curve(view, attr, view.attr(attr)?)
}

/// The keyframes of `spec` as what goes evenly from one to the next ([`bae_edit::level::even`]).
/// `None`: it has none.
pub fn level_curve(view: &PrimView<'_>, attr: &str, spec: &AttrSpec) -> Option<Curve> {
    let mut spec = spec.clone();
    for key in spec.keyframes.values_mut() {
        let decibels = key.value.as_f64()?;
        key.value = Value::Float(level::even(decibels));
        for ease in key.ease_in.iter_mut().chain(&mut key.ease_out) {
            ease.speed *= level::even_by_decibel(decibels);
        }
    }
    bae_anim::curve_of(view, attr, &spec)
}

/// The level `attr` of a clip or a track with keyframes has at a time, in dB. `None`: it has
/// none.
pub fn level_at(view: &PrimView<'_>, attr: &str, t: Time) -> Option<f64> {
    Some(level::decibels(even(view, attr)?.sample(t).as_f64()?))
}

/// A level: its keys, or one number in dB.
fn level_of(stage: &Stage, of: &PrimPath, attr: &str) -> (Option<Curve>, f64) {
    let view = stage.prim(of);
    let curve = view.as_ref().and_then(|v| even(v, attr));
    let fixed = view.as_ref().and_then(|v| v.value(attr)?.as_f64());
    match curve {
        Some(curve) => (Some(curve), 0.0),
        None => (None, fixed.unwrap_or(0.0)),
    }
}

impl AudioMix {
    pub(super) fn clips_of(
        stage: &Stage,
        sequence: &PrimPath,
        (place, solo): (Place<'_>, bool),
        outer: &mut Vec<PrimPath>,
    ) -> Self {
        let Some(timeline) = Timeline::read(stage, sequence) else {
            return Self::default();
        };
        let audio = || {
            let all = timeline.tracks.iter();
            all.filter(|t| t.info.kind == TrackKind::Audio)
        };
        let alone = solo && audio().any(|t| t.info.solo);
        let frame = timeline.sequence.frame_rate.frame_duration();
        let mut tracks = Vec::new();
        for track in audio().filter(|t| !t.info.muted && (t.info.solo || !alone)) {
            let (curve, fixed) = level_of(stage, &track.info.path, "audio:level");
            let balance = |of: &PrimPath| {
                let v = stage.prim(of);
                let pan = v.and_then(|v| v.value("audio:pan")?.as_f64());
                (pan.unwrap_or(0.0) / 100.0).clamp(-1.0, 1.0)
            };
            let track_pan = balance(&track.info.path);
            for h in heard(track) {
                let Some(mut input) = input(stage, h.clip, (place, solo), outer) else {
                    continue;
                };
                let effects = crate::audio_fx::Rack::read(stage, &h.clip.path);
                let timing = timing(&h, frame);
                if let (Input::File(footage), true) = (&mut input, effects.listens()) {
                    // (As [`Track::listen`] asks for it.)
                    let ends = [timing.in_point, timing.out_point];
                    let ends = ends.map(|t| timing.layer_time(t).as_seconds());
                    let part = (ends[0].min(ends[1]).max(0.0), ends[0].max(ends[1]));
                    footage.listens = Some(part);
                }
                let (own, level) = level_of(stage, &h.clip.path, "audio:level");
                let view = stage.prim(&h.clip.path);
                let gain = view.and_then(|v| v.value("audio:gain")?.as_f64());
                let parts = Parts {
                    gain: gain.unwrap_or(0.0),
                    clip: level,
                    track: fixed,
                    pan: balance(&h.clip.path),
                    track_pan,
                };
                tracks.push(Track {
                    input,
                    kernel: None,
                    timing,
                    remap: None,
                    loudness: Loudness {
                        levels: parts.levels(),
                        clip: own,
                        track: curve.clone(),
                        fades: h.fades,
                        ..Loudness::default()
                    },
                    glides: None,
                    effects,
                    late: true,
                    whose: Some(Whose {
                        clip: h.clip.path.clone(),
                        track: track.info.path.clone(),
                        parts,
                    }),
                });
            }
        }
        Self {
            tracks,
            ..Self::default()
        }
    }
}

/// When it is heard and what of its source, as a layer has it.
fn timing(h: &Heard<'_>, frame: Time) -> LayerTiming {
    let place = &h.clip.place;
    let long = |own: Time| Time((own.0 as f64 * 100.0 / place.speed).round() as i64);
    let (start_time, stretch) = match place.reverse {
        // (The picture begins a frame before the end, the sound at the end.)
        true => (
            place.anchor + long(place.anchor_source + frame),
            -10_000.0 / place.speed,
        ),
        false => (
            place.anchor - long(place.anchor_source),
            10_000.0 / place.speed,
        ),
    };
    LayerTiming {
        start_time,
        stretch,
        in_point: h.from,
        out_point: h.to,
    }
}

/// What a clip plays.
fn input(
    stage: &Stage,
    clip: &Clip,
    (place, solo): (Place<'_>, bool),
    outer: &mut Vec<PrimPath>,
) -> Option<Input> {
    let mut source = clip.source.clone()?;
    // A part of another item plays as that one does.
    source = bae_edit::query::whole(stage, &source);
    if let Some(asset) = footage_with_sound(stage, &source) {
        let file = place(&asset).or_else(|| imported_from(&asset))?;
        let mut footage = Footage::new(file, &asset);
        let view = stage.prim(&clip.path)?;
        if let Some(Value::FloatList(channels)) = view.value("source_channels") {
            let at = |i: usize| channels.get(i).map(|c| c.max(0.0) as usize);
            let left = at(0)?;
            footage.pick = Some([left, at(1).unwrap_or(left)]);
        }
        return Some(Input::File(footage));
    }
    let inner = comp_item(stage, &source)?;
    let mut mix = AudioMix::nested(stage, &inner, &[], (place, solo), outer);
    // (Of a multi-camera clip one track is heard, where each camera has its own sound.)
    if let Some(camera) = bae_edit::multicam::audio_angle(stage, &clip.path) {
        let own = |t: &Track| t.whose.as_ref().is_some_and(|w| w.track == camera);
        mix.tracks.retain(own);
    }
    let long = duration_of(stage, &inner);
    (!mix.is_empty()).then(|| Input::Comp(Nested::new(mix, long)))
}
