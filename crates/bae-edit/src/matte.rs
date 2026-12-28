//! Track Matte Key: what lies on another track cuts a clip out, and is not seen itself. Premiere
//! has it as an effect of the clip; it names a track, not a clip.

use std::collections::BTreeMap;

use bae_model::effect::param_attr;
use bae_model::{PrimPath, Stage, Value};

/// The effect's name.
pub const TRACK_MATTE: &str = "ADBE Legacy Key Track Matte";

/// Which track cuts a clip out, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackMatte {
    /// Among the tracks of pictures, from 1.
    pub track: usize,
    /// By how light it is, instead of how opaque.
    pub luma: bool,
    pub reverse: bool,
}

impl TrackMatte {
    /// What the parameters say: the track in a menu that begins with None, in another whether it
    /// is alpha or luma, and a switch. `None`: no track.
    pub fn read(param: impl Fn(u32) -> Option<Value>) -> Option<Self> {
        let number = |id| param(id).and_then(|v| v.as_f64()).unwrap_or(0.0);
        // (Premiere writes no track as 0 or as the largest number there is.)
        let track = number(1) - 1.0;
        (1.0..=1e4).contains(&track).then(|| TrackMatte {
            track: track as usize,
            luma: number(2) >= 2.0,
            reverse: param(3).and_then(|v| v.as_bool()).unwrap_or(false),
        })
    }

    /// That of a clip or a layer, with the effect that says so: the first that is turned on.
    pub fn of(stage: &Stage, clip: &PrimPath) -> Option<(PrimPath, Self)> {
        let effects = stage.children(&clip.child("effects").ok()?);
        effects.iter().find_map(|effect| {
            let view = stage.prim(effect)?;
            let is = view.value("match_name")?.as_str() == Some(TRACK_MATTE);
            let on = view.value("enabled").and_then(Value::as_bool) != Some(false);
            let own = Self::read(|id| view.value(&param_attr(id)).cloned());
            Some((effect.clone(), own.filter(|_| is && on)?))
        })
    }

    /// What a layer of After Effects calls it.
    pub fn token(&self) -> &'static str {
        match (self.luma, self.reverse) {
            (false, false) => "alpha",
            (false, true) => "alpha_inverted",
            (true, false) => "luma",
            (true, true) => "luma_inverted",
        }
    }

    /// The parameters that say this.
    pub fn values(&self) -> BTreeMap<String, Value> {
        [
            (1, Value::Int(self.track as i64 + 1)),
            (2, Value::Int(if self.luma { 2 } else { 1 })),
            (3, Value::Bool(self.reverse)),
        ]
        .map(|(id, value)| (param_attr(id), value))
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_it_was_told() {
        for (track, luma, reverse, token) in [
            (1, false, false, "alpha"),
            (2, true, false, "luma"),
            (3, false, true, "alpha_inverted"),
            (12, true, true, "luma_inverted"),
        ] {
            let own = TrackMatte {
                track,
                luma,
                reverse,
            };
            let values = own.values();
            let read = TrackMatte::read(|id| values.get(&param_attr(id)).cloned());
            assert_eq!((read, own.token()), (Some(own), token));
        }
        // No track, as BAE and as Premiere say it, and one nobody has.
        for none in [
            Value::Int(1),
            Value::Float(0.0),
            Value::Float(4_294_967_296.0),
        ] {
            assert_eq!(TrackMatte::read(|id| (id == 1).then(|| none.clone())), None);
        }
        assert_eq!(TrackMatte::read(|_| None), None);
    }
}
