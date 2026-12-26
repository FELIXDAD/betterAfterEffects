//! The sound of a sequence: each clip on an audio track from where it begins to
//! where it ends, longer where a transition takes more of it
//! (`docs/spec/pr/edit-model.md`). When that is and what it plays then is
//! `bae-edit`'s to say.

use std::f64::consts::LN_10;

use bae_anim::{Curve, LayerTiming};
use bae_edit::Timeline;
use bae_edit::query::{Clip, TrackKind};
use bae_model::{PrimPath, PrimView, Stage, Time, Value};

use super::loudness::{Fade, Loudness, Shape};
use super::nested::Nested;
use super::{AudioMix, Footage, Input, Place, Track, comp_item, duration_of};
use crate::audio::{footage_with_sound, imported_from};
use crate::conform::ConformedAudio;

/// How long before it is heard a clip's file is opened, and how long after
/// that it is closed.
const BEFORE: Time = Time(2 * Time::FLICKS_PER_SECOND);
const AFTER: Time = Time(5 * Time::FLICKS_PER_SECOND);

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

/// A level in dB as amplitudes: that is what goes evenly from key to key in
/// Premiere's files.
fn amplitudes(view: &PrimView<'_>, attr: &str) -> Option<Curve> {
    let mut spec = view.attr(attr)?.clone();
    for key in spec.keyframes.values_mut() {
        let amplitude = 10_f64.powf(key.value.as_f64()? / 20.0);
        key.value = Value::Float(amplitude);
        for ease in key.ease_in.iter_mut().chain(&mut key.ease_out) {
            ease.speed *= amplitude * LN_10 / 20.0;
        }
    }
    bae_anim::curve_of(view, attr, &spec)
}

/// A level: its keys, or one number in dB.
fn level(stage: &Stage, of: &PrimPath, attr: &str) -> (Option<Curve>, f64) {
    let view = stage.prim(of);
    let curve = view.as_ref().and_then(|v| amplitudes(v, attr));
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
            let (curve, fixed) = level(stage, &track.info.path, "audio:level");
            for h in heard(track) {
                let Some(input) = input(stage, h.clip, (place, solo), outer) else {
                    continue;
                };
                let (own, level) = level(stage, &h.clip.path, "audio:level");
                let view = stage.prim(&h.clip.path);
                let number = |attr: &str| {
                    let v = view.as_ref().and_then(|v| v.value(attr)?.as_f64());
                    v.unwrap_or(0.0)
                };
                // (The balance: the side it goes away from gets quieter.)
                let pan = (number("audio:pan") / 100.0).clamp(-1.0, 1.0);
                let side = |away: f64| 20.0 * (1.0 - away.max(0.0)).max(1e-6).log10();
                let level = level + number("audio:gain") + fixed;
                tracks.push(Track {
                    input,
                    kernel: None,
                    timing: timing(&h, frame),
                    remap: None,
                    loudness: Loudness {
                        levels: [level + side(pan), level + side(-pan)],
                        clip: own,
                        track: curve.clone(),
                        fades: h.fades,
                        ..Loudness::default()
                    },
                    effects: crate::audio_fx::Rack::read(stage, &h.clip.path),
                    late: true,
                });
            }
        }
        Self {
            cache: None,
            tracks,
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
    let whole = stage.prim(&source).and_then(|v| {
        let part = v.value("kind")?.as_str()? == "subclip";
        part.then(|| v.value("subclip:of")?.as_prim_ref().cloned())?
    });
    source = whole.unwrap_or(source);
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
    let mix = AudioMix::nested(stage, &inner, &[], (place, solo), outer);
    let long = duration_of(stage, &inner);
    (!mix.is_empty()).then(|| Input::Comp(Nested::new(mix, long)))
}

impl Track {
    /// Opens its file when it is soon heard at the sample `start`, and closes it
    /// when it was. (What cannot be opened is said when it should be heard.)
    pub(super) fn come_and_go(&mut self, start: i64, rate: u32, cache: Option<&ConformedAudio>) {
        let now = crate::audio::sample_to_time(start, rate);
        let (from, to) = (self.timing.in_point, self.timing.out_point);
        if now < to && now >= from - BEFORE {
            let _ = self.input.open(cache);
        } else if let Input::File(footage) = &mut self.input
            && (now > to + AFTER || now < from - BEFORE - AFTER)
        {
            footage.file = None;
            footage.joined = Vec::new();
            footage.picked = Vec::new();
        }
    }
}
