//! The ways a value comes to a keyframe and goes on from it, in time and along a path, as the
//! menus and the dialogs of After Effects and of Premiere have them, and what `key.edit` is told
//! when one is chosen.

use bae_model::{AttrSpec, Interpolation, Keyframe, PrimPath, Stage};
use bae_motion::{KeyEdit, KeyRef, query};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Linear,
    /// Both sides bend, each for itself.
    Bezier,
    /// Both sides bend together.
    Continuous,
    /// They bend as the keyframes beside it want it.
    Auto,
    /// Nothing changes until the next one. In time only.
    Hold,
}

/// Whether `attr`'s values lie on a path.
pub fn is_spatial(attr: &str, spec: &AttrSpec) -> bool {
    bae_anim::schema::curve_kind(attr, spec) == bae_anim::CurveKind::Spatial
}

/// Some keyframes of one property, and all it has.
pub struct Of<'a> {
    pub path: &'a PrimPath,
    pub attr: &'a str,
    pub spec: &'a AttrSpec,
    pub keys: Vec<&'a KeyRef>,
}

/// `keys` by their properties, in their order.
pub fn by_property<'a>(stage: &'a Stage, keys: &'a [KeyRef]) -> Vec<Of<'a>> {
    let mut out: Vec<Of<'_>> = Vec::new();
    for k in keys {
        let known = out
            .iter_mut()
            .find(|of| *of.path == k.path && of.attr == k.attr);
        if let Some(of) = known {
            of.keys.push(k);
        } else if let Some(spec) = query::attr_spec(stage, &k.path, &k.attr) {
            out.push(Of {
                path: &k.path,
                attr: &k.attr,
                spec,
                keys: vec![k],
            });
        }
    }
    out
}

/// How values come to `key` and go on in time. `None`: one way before it, another behind.
pub fn in_time(key: &Keyframe) -> Option<Way> {
    match (key.interp_in, key.interp_out) {
        (Interpolation::Bezier, Interpolation::Bezier) => Some(match key.flags {
            f if f.temporal_auto_bezier => Way::Auto,
            f if f.temporal_continuous => Way::Continuous,
            _ => Way::Bezier,
        }),
        (Interpolation::Linear, Interpolation::Linear) => Some(Way::Linear),
        (_, Interpolation::Hold) => Some(Way::Hold),
        _ => None,
    }
}

/// How the path goes through `key`.
pub fn along_path(key: &Keyframe) -> Way {
    let straight = |t: Option<[f64; 3]>| t.is_none_or(|t| t == [0.0; 3]);
    match key.flags {
        f if f.spatial_auto_bezier => Way::Auto,
        _ if straight(key.spatial_in) && straight(key.spatial_out) => Way::Linear,
        f if f.spatial_continuous => Way::Continuous,
        _ => Way::Bezier,
    }
}

/// What `of` says of all of `keys`; `None` where it is not the same of each, or there is none.
pub fn all_of<T: PartialEq>(
    stage: &Stage,
    keys: &[KeyRef],
    of: impl Fn(&Keyframe) -> Option<T>,
) -> Option<T> {
    let mut said = None;
    for k in keys {
        let key = query::attr_spec(stage, &k.path, &k.attr)?
            .keyframes
            .get(&k.time)?;
        let now = of(key)?;
        if said.as_ref().is_some_and(|before| *before != now) {
            return None;
        }
        said = Some(now);
    }
    said
}

/// The edits that let `keys` go the way `time`, and those on a path `path` too; `None` leaves
/// that as it is. A side that did not bend before starts as Auto Bezier has it.
pub fn edits(stage: &Stage, keys: &[KeyRef], time: Option<Way>, path: Option<Way>) -> Vec<KeyEdit> {
    let mut edits = Vec::new();
    for of in by_property(stage, keys) {
        let spatial = is_spatial(of.attr, of.spec);
        let auto = {
            let autos = of.keys.iter().map(|k| {
                let mut e = KeyEdit::new((*k).clone());
                e.auto_bezier = Some(true);
                if spatial {
                    e.spatial_auto_bezier = Some(true);
                }
                e
            });
            let autos: Vec<KeyEdit> = autos.collect();
            let refs: Vec<&KeyEdit> = autos.iter().collect();
            bae_motion::apply_key_edits(of.attr, of.spec, &refs).0
        };
        for k in of.keys {
            let known = (of.spec.keyframes.get(&k.time), auto.keyframes.get(&k.time));
            let (Some(own), Some(auto)) = known else {
                continue;
            };
            let mut e = KeyEdit::new(k.clone());
            match time {
                Some(way @ (Way::Linear | Way::Hold)) => {
                    let i = match way {
                        Way::Hold => Interpolation::Hold,
                        _ => Interpolation::Linear,
                    };
                    e.interp_in = Some(i);
                    e.interp_out = Some(i);
                    e.auto_bezier = Some(false);
                    e.continuous = Some(false);
                }
                Some(way @ (Way::Bezier | Way::Continuous)) => {
                    e.interp_in = Some(Interpolation::Bezier);
                    e.interp_out = Some(Interpolation::Bezier);
                    e.auto_bezier = Some(false);
                    e.continuous = Some(way == Way::Continuous);
                    if own.interp_in != Interpolation::Bezier {
                        e.ease_in = Some(auto.ease_in.clone());
                    }
                    if own.interp_out != Interpolation::Bezier {
                        e.ease_out = Some(auto.ease_out.clone());
                    }
                }
                Some(Way::Auto) => e.auto_bezier = Some(true),
                None => {}
            }
            match path.filter(|_| spatial) {
                Some(Way::Linear) => {
                    e.spatial_in = Some([0.0; 3]);
                    e.spatial_out = Some([0.0; 3]);
                    e.spatial_auto_bezier = Some(false);
                    e.spatial_continuous = Some(false);
                }
                Some(way @ (Way::Bezier | Way::Continuous)) => {
                    let zero = |t: Option<[f64; 3]>| t.is_none_or(|t| t == [0.0; 3]);
                    if zero(own.spatial_in) && zero(own.spatial_out) {
                        e.spatial_in = auto.spatial_in.or(Some([0.0; 3]));
                        e.spatial_out = auto.spatial_out.or(Some([0.0; 3]));
                    }
                    e.spatial_auto_bezier = Some(false);
                    e.spatial_continuous = Some(way == Way::Continuous);
                }
                Some(Way::Auto) => e.spatial_auto_bezier = Some(true),
                Some(Way::Hold) | None => {}
            }
            edits.push(e);
        }
    }
    edits
}

#[cfg(test)]
mod tests {
    use bae_model::Value;

    use super::*;

    /// What a keyframe is made is what it says it is.
    #[test]
    fn a_way_is_known_again() {
        let mut key = Keyframe::linear(Value::Float(1.0));
        assert_eq!(in_time(&key), Some(Way::Linear));
        assert_eq!(along_path(&key), Way::Linear);
        (key.interp_in, key.interp_out) = (Interpolation::Bezier, Interpolation::Bezier);
        assert_eq!(in_time(&key), Some(Way::Bezier));
        key.flags.temporal_continuous = true;
        assert_eq!(in_time(&key), Some(Way::Continuous));
        key.flags.temporal_auto_bezier = true;
        assert_eq!(in_time(&key), Some(Way::Auto));
        key.interp_out = Interpolation::Hold;
        assert_eq!(in_time(&key), Some(Way::Hold));
        (key.interp_in, key.interp_out) = (Interpolation::Bezier, Interpolation::Linear);
        assert_eq!(in_time(&key), None);
        key.spatial_out = Some([4.0, 0.0, 0.0]);
        assert_eq!(along_path(&key), Way::Bezier);
        key.flags.spatial_continuous = true;
        assert_eq!(along_path(&key), Way::Continuous);
    }
}
