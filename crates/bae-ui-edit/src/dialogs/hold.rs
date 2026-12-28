//! Frame Hold Options: which frame the pictures that are selected show all along. How it opens is
//! PR-FRAME-HOLD-101; what it does was not measured.

use bae_edit::Timeline;
use bae_edit::query::{Clip, Hold, TrackKind};
use bae_model::{FrameRate, Stage, Time};
use bae_ui_panels::table::{Value, Values};
use serde_json::{Value as Json, json};

use super::{Said, one};
use crate::session::EditSession;
use crate::timecode::{timecode, typed};

pub(super) const HOLD: &str = "pr.frame_hold";

/// Whether there is no time to type: what is held is somewhere in the clip.
pub(super) fn has_no_time(values: &Values) -> bool {
    let text = values.get("where").and_then(Value::text);
    matches!(text, Some("in" | "out" | "playhead"))
}

fn pictures(session: &EditSession) -> Option<(&Timeline, Vec<&Clip>)> {
    let t = session.timeline()?;
    let chosen = session.chosen();
    let own = chosen.iter().filter_map(|c| t.clip(c));
    let own = own.filter(|(track, _)| t.tracks[*track].info.kind == TrackKind::Video);
    let own: Vec<_> = own.map(|(_, c)| c).collect();
    (!own.is_empty()).then_some((t, own))
}

/// The rate of a clip's source, and the number of its first frame.
fn count(stage: &Stage, clip: &Clip) -> Option<(FrameRate, Time)> {
    let own = Timeline::read(stage, clip.source.as_ref()?)?.sequence;
    Some((own.frame_rate, own.start_timecode))
}

/// The playhead, or what of the clip is nearest to it.
fn near(clip: &Clip, now: Time, frame: Time) -> Time {
    let last = (clip.place.end() - frame).max(clip.place.start());
    now.clamp(clip.place.start(), last)
}

/// What it says first; what the clips have several of.
pub(super) fn opens(
    stage: &Stage,
    session: &EditSession,
    values: &mut Values,
) -> Vec<&'static str> {
    values.insert("on", Value::On(true));
    let Some((t, own)) = pictures(session) else {
        return Vec::new();
    };
    let frame = t.sequence.frame_rate.frame_duration();
    let kind = one(own.iter().map(|c| match c.hold {
        Some(Hold::In) => "in",
        Some(Hold::Out) => "out",
        Some(Hold::At(_)) | None => "source",
    }));
    let shown = one(own.iter().map(|c| {
        let (rate, zero) = count(stage, c)?;
        let at = c.shows(near(c, session.playhead(), frame), frame);
        Some(timecode(rate, at + zero))
    }));
    let mut mixed = Vec::new();
    for (id, value) in [
        ("where", kind.map(str::to_owned)),
        ("frame", shown.flatten()),
    ] {
        match value {
            Some(value) => _ = values.insert(id, Value::Text(value)),
            None => {
                values.remove(id);
                mixed.push(id);
            }
        }
    }
    mixed
}

/// Another way to say which: the time says the frame that is there now.
pub(super) fn changed(stage: &Stage, session: &EditSession, values: &mut Values) {
    let Some((t, own)) = pictures(session) else {
        return;
    };
    let frame = t.sequence.frame_rate.frame_duration();
    let first = own[0];
    let now = near(first, session.playhead(), frame);
    let (first_one, last_one) = (first.place.start(), first.place.end() - frame);
    let how = values.get("where").and_then(Value::text);
    let at = match how {
        Some("sequence") => {
            let text = timecode(t.sequence.frame_rate, now + t.sequence.start_timecode);
            values.insert("frame", Value::Text(text));
            return;
        }
        Some("in") => first_one,
        Some("out") => last_one,
        _ => now,
    };
    if let Some((rate, zero)) = count(stage, first) {
        let text = timecode(rate, first.source_at(at) + zero);
        values.insert("frame", Value::Text(text));
    }
}

/// What `attr.set_many` has to write. `None`: nothing, or nobody can tell which frame is meant.
pub(super) fn edits(stage: &Stage, session: &EditSession, said: &Said<'_>) -> Option<Json> {
    let (t, own) = pictures(session)?;
    let s = &t.sequence;
    let now = session.playhead();
    let mut edits = Vec::new();
    for clip in own {
        // (Unless its time runs in a way nobody can tell.)
        let knows = clip.remapped == clip.course.is_some();
        let at = |t: Time| knows.then(|| clip.source_at(t));
        let (kind, time) = match said.text("where") {
            _ if !said.on("on") => ("none", None),
            "in" => ("in", None),
            "out" => ("out", None),
            "source" => {
                let (rate, zero) = count(stage, clip)?;
                let shows = clip.shows(now, s.frame_rate.frame_duration());
                ("time", Some(typed(rate, said.text("frame"), shows, zero)?))
            }
            "sequence" => {
                let to = typed(s.frame_rate, said.text("frame"), now, s.start_timecode)?;
                ("time", Some(at(to)?))
            }
            "playhead" => ("time", Some(at(now)?)),
            _ => return None,
        };
        let one = |attr: &str, value| json!({"path": clip.path, "attr": attr, "time": Time::ZERO, "value": value});
        edits.push(one("frame_hold", bae_model::Value::Enum(kind.to_owned())));
        edits.extend(time.map(|t| one("frame_hold:time", bae_model::Value::Time(t))));
    }
    Some(json!({ "edits": edits }))
}
