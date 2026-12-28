//! Ducking: a sound gets quieter while another is heard, with keyframes of its level.

use std::collections::BTreeMap;

use bae_model::{Command, CommandError, Keyframe, Op, PrimPath, Time, Transaction, Value};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::attributes::unlocked;
use crate::commands::sequence_with;

const LEVEL: &str = "audio:level";

/// A clip, and when something else is heard over it, in the sequence's time.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct Ducked {
    pub clip: PrimPath,
    pub parts: Vec<(Time, Time)>,
}

pub struct DuckClips;

#[derive(Deserialize, JsonSchema)]
pub struct DuckParams {
    pub clips: Vec<Ducked>,
    /// How much louder it is meanwhile, in dB; less than 0.
    pub by: f64,
    /// How long it takes to get there and back.
    pub fade: Time,
}

/// The moments at which it changes, and how loud it is then. Two parts with no room between them
/// to get loud again are one. `ends`: of the clip.
fn moments(parts: &[(Time, Time)], (from, to): (Time, Time), fade: Time) -> Vec<(Time, bool)> {
    let mut parts: Vec<_> = parts.iter().filter(|(a, b)| a < b).copied().collect();
    parts.sort_unstable();
    let mut all: Vec<(Time, Time)> = Vec::new();
    for (a, b) in parts {
        match all.last_mut() {
            Some((_, end)) if a <= *end + fade + fade => *end = b.max(*end),
            _ => all.push((a, b)),
        }
    }
    let mut out = BTreeMap::new();
    for (a, b) in all.into_iter().filter(|(a, b)| *b > from && *a < to) {
        if a > from {
            out.insert((a - fade).max(from), false);
        }
        out.insert(a.max(from), true);
        out.insert(b.min(to), true);
        if b < to {
            out.insert((b + fade).min(to), false);
        }
    }
    out.into_iter().collect()
}

impl Command for DuckClips {
    type Params = DuckParams;
    type Output = ();
    const ID: &'static str = "clip.duck";
    const TITLE: &'static str = "Generate Keyframes";
    const DESCRIPTION: &'static str = "Make sounds quieter by `by` dB while something else is heard (`parts` of the sequence's time), with keyframes of their level in the place of those they had.";

    fn run(&self, tx: &mut Transaction<'_>, p: DuckParams) -> Result<(), CommandError> {
        let Some(first) = p.clips.first() else {
            return Ok(());
        };
        let t = sequence_with(tx.stage(), &first.clip)?;
        for ducked in &p.clips {
            let Some((track, clip)) = t.clip(&ducked.clip) else {
                let why = format!("{} is not a clip of the sequence", ducked.clip);
                return Err(CommandError::Failed(why));
            };
            unlocked(&t.tracks[track].info)?;
            let view = tx.stage().prim(&clip.path);
            let spec = view.and_then(|v| v.attr(LEVEL).cloned());
            let mut spec = spec.unwrap_or_default();
            // As loud as it was: before its first keyframe where it has some.
            let first = spec.keyframes.values().next().map(|k| &k.value);
            let usual = first.or(spec.value.as_ref()).and_then(Value::as_f64);
            let usual = usual.unwrap_or(0.0);
            let place = clip.place;
            let ends = (place.start(), place.end());
            let all = moments(&ducked.parts, ends, p.fade.max(Time(1)));
            spec.value = Some(Value::Float(usual));
            let key = |(at, quiet): (Time, bool)| {
                let level = if quiet { usual + p.by } else { usual };
                (place.clip_time(at), Keyframe::linear(Value::Float(level)))
            };
            spec.keyframes = all.into_iter().map(key).collect();
            tx.ensure_spec(&clip.path)?;
            tx.apply(Op::SetAttr {
                path: clip.path.clone(),
                attr: LEVEL.to_owned(),
                spec: Some(spec),
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn when_it_changes() {
        let parts = [(10, 20), (22, 30), (60, 70), (95, 120), (-5, 2)];
        let parts = parts.map(|(a, b)| (Time(a), Time(b)));
        let all = moments(&parts, (Time(0), Time(100)), Time(3));
        let all: Vec<_> = all.into_iter().map(|(t, quiet)| (t.0, quiet)).collect();
        let wanted = [
            // It is quiet from the start; the first two are one: six between them is no room.
            (0, true),
            (2, true),
            (5, false),
            (7, false),
            (10, true),
            (30, true),
            (33, false),
            (57, false),
            (60, true),
            (70, true),
            (73, false),
            (92, false),
            (95, true),
            (100, true),
        ];
        assert_eq!(all, wanted);
    }
}
