//! What keys do in small steps to what is selected (its level, which part of its source it shows,
//! where it lies between its neighbours), and what they show and play around the playhead. The
//! keys are Premiere's (`docs/reference/pr/shortcuts.json`); what they do was not measured where
//! it says so.

use bae_edit::query::{Clip, TrackKind};
use bae_model::{PrimPath, Stage, Time, TimeRange, Value as Of};
use bae_ui::PanelContext;
use serde_json::{Value, json};

use crate::session::EditSession;

pub(crate) const VOLUME: &str = "edit.volume";
pub(crate) const SLIP: &str = "edit.slip";
pub(crate) const SLIDE: &str = "edit.slide";
pub(crate) const PAGE: &str = "edit.page";
pub(crate) const PLAY_AROUND: &str = "edit.play_around";
pub(crate) const NESTED: &str = "edit.show_nested";

const LEVEL: &str = "audio:level";
/// No level is higher, and below the other one a clip is silent.
const LEVELS: (f64, f64) = (-96.0, 15.0);

/// Does `id` if it is one of these. `false`: it is not.
pub(crate) fn run(
    session: &mut EditSession,
    cx: &mut PanelContext<'_>,
    id: &str,
    params: &Value,
) -> bool {
    let number = |key: &str| params.get(key).and_then(Value::as_i64).unwrap_or(0);
    let Some(t) = session.timeline().cloned() else {
        return false;
    };
    let chosen = session.chosen();
    let own: Vec<(TrackKind, &Clip)> = {
        let own = chosen.iter().filter_map(|c| t.clip(c));
        own.map(|(track, c)| (t.tracks[track].info.kind, c))
            .collect()
    };
    let frame = t.sequence.frame_rate.frame_duration();
    let steps = Time(frame.0 * number("frames"));
    match id {
        VOLUME | SLIP | SLIDE if own.is_empty() => cx.notice("No clip is selected."),
        VOLUME => {
            let sounds = own.iter().filter(|(kind, _)| *kind == TrackKind::Audio);
            let sounds: Vec<&Clip> = sounds.map(|(_, c)| *c).collect();
            let many = session.prefs.number("large_step") * number("many") as f64;
            let by = number("by") as f64 + many;
            let edits = louder(cx.stage, &sounds, session.playhead(), by);
            match edits.is_empty() {
                true => cx.notice("There is no sound among the selected clips."),
                false => cx.invoke_with("attr.set_many", json!({ "edits": edits })),
            }
        }
        // (To the right the picture is moved to the right in its clip: it shows what was earlier.
        // Not measured.)
        SLIP => {
            let params = json!({"clips": chosen, "by": Time(-steps.0), "linked": false});
            cx.invoke_with("clip.slip", params);
        }
        SLIDE => match &own[..] {
            [(_, one)] => {
                let params = json!({"clip": one.path, "by": steps});
                cx.invoke_with("clip.slide", params);
            }
            // (A picture and its sound go together.)
            [(_, one), (_, other)] if one.link.is_some() && one.link == other.link => {
                let params = json!({"clip": one.path, "by": steps, "linked": true});
                cx.invoke_with("clip.slide", params);
            }
            _ => cx.notice("Select one clip to slide it."),
        },
        PAGE => {
            if let Some(view) = session.view() {
                let page = Time::from_seconds(f64::from(view.wide) / view.scale.max(1e-9));
                let to = view.from + Time(page.0 * number("by"));
                view.from = to.clamp(Time::ZERO, t.duration().max(Time::ZERO));
            }
        }
        PLAY_AROUND => {
            let now = session.playhead();
            let marked = session.marked();
            // How long before and behind something it plays (Preroll and Postroll).
            let rolls = ["preroll", "postroll"].map(|id| session.prefs.seconds(id));
            let around = |from: Time, to: Time| {
                TimeRange::new((from - rolls[0]).max(Time::ZERO), to + rolls[1])
            };
            let range = match (params["what"].as_str(), marked) {
                (Some("to_out"), Some(marked)) if now < marked.end => {
                    TimeRange::new(now, marked.end)
                }
                (Some("to_out"), _) => return true,
                (Some("marks"), Some(marked)) => around(marked.start, marked.end),
                _ => around(now, now),
            };
            let end = t.duration();
            let range = TimeRange::new(range.start.max(Time::ZERO), range.end.min(end));
            if range.start < range.end {
                session.play_range(range);
            }
        }
        NESTED => {
            let now = session.playhead();
            let here = t.clips().map(|(_, c)| c).filter(|c| c.place.contains(now));
            let all = own.iter().map(|(_, c)| *c).chain(here);
            let is = |c: &&Clip| nested(cx.stage, c).is_some();
            let Some(clip) = { all }.find(is) else {
                cx.notice("There is no nested sequence here.");
                return true;
            };
            let at = clip.shows(now, frame);
            if let Some(sequence) = nested(cx.stage, clip) {
                let within = clip.place.contains(now);
                session.show(&sequence);
                if within {
                    session.look_at(at);
                }
            }
        }
        _ => return false,
    }
    true
}

/// The sequence a clip shows.
fn nested(stage: &Stage, clip: &Clip) -> Option<PrimPath> {
    let source = clip.source.as_ref()?;
    bae_edit::query::is_sequence(stage, source).then(|| source.clone())
}

/// The levels of `clips` `by` decibels higher. One with keyframes gets one more, at the playhead
/// (not measured).
fn louder(stage: &Stage, clips: &[&Clip], now: Time, by: f64) -> Vec<Value> {
    let one = |clip: &&Clip| {
        let view = stage.prim(&clip.path);
        let last = clip.place.end() - Time(1);
        let at = clip.place.clip_time(now.clamp(clip.place.start(), last));
        let keyed = view.as_ref().and_then(|v| v.attr(LEVEL));
        let keyed = keyed.is_some_and(|a| !a.keyframes.is_empty());
        let heard = view.as_ref().and_then(|v| match keyed {
            true => bae_media::mix::level_at(v, LEVEL, at),
            false => v.value(LEVEL)?.as_f64(),
        });
        let was = heard.unwrap_or(0.0).max(LEVELS.0);
        let to = (was + by).clamp(LEVELS.0, LEVELS.1);
        let at = if keyed { at } else { Time::ZERO };
        json!({"path": clip.path, "attr": LEVEL, "time": at, "value": Of::Float(to)})
    };
    clips.iter().map(one).collect()
}
