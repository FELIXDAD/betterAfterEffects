//! What BAE keeps in an agent proposal sublayer's (`agent/…`) own metadata
//! ([`Sublayer::meta`], `docs/spec/data-model.md` "提案的指纹"):
//!
//! - `cover <attr> <path>` → fingerprint of the opinion the proposal covered
//!   when it first set the attribute: the strongest one in the weaker
//!   sublayers that are not proposals ([`covered`]).
//!   [`Transaction::apply`](crate::Transaction::apply) records it, when there
//!   is one. `proposal.accept` compares it with what is there now: when they
//!   differ, someone changed the value after the agent proposed, and their
//!   value is kept. Without a fingerprint (nothing was covered, or a proposal
//!   from before BAE recorded them) any value there counts as changed.
//! - `kept <attr> <path>` → JSON of [`Kept`]: a proposed opinion accept set
//!   aside that way, until the person picks it or drops it.
//!
//! Attribute names have no spaces, so the key splits at its first two.

use serde::{Deserialize, Serialize};

use crate::attr::AttrSpec;
use crate::ids::SublayerId;
use crate::path::PrimPath;
use crate::stage::Stage;
use crate::sublayer::Sublayer;

/// Key prefix of fingerprints.
pub const COVER: &str = "cover ";
/// Key prefix of set-aside proposed opinions.
pub const KEPT: &str = "kept ";

/// The key of `path`.`attr` under `prefix` ([`COVER`] or [`KEPT`]).
pub fn key(prefix: &str, path: &PrimPath, attr: &str) -> String {
    format!("{prefix}{attr} {path}")
}

/// The attribute a key under `prefix` is about.
pub fn parse_key(prefix: &str, key: &str) -> Option<(PrimPath, String)> {
    let (attr, path) = key.strip_prefix(prefix)?.split_once(' ')?;
    Some((PrimPath::new(path).ok()?, attr.to_owned()))
}

/// The entries of `layer` under `prefix` about `under` or its descendants
/// (all when `None`): their keys and attributes.
pub fn entries_under(
    layer: &Sublayer,
    prefix: &str,
    under: Option<&PrimPath>,
) -> Vec<(String, PrimPath, String)> {
    layer
        .meta_with_prefix(prefix)
        .filter_map(|(k, _)| {
            let (path, attr) = parse_key(prefix, k)?;
            under
                .is_none_or(|u| u.is_prefix_of(&path))
                .then(|| (k.to_owned(), path, attr))
        })
        .collect()
}

/// The opinion `proposal` covers on `path`.`attr`: the strongest one in the
/// sublayers weaker than it that are not proposals (what the person sees
/// without any agent's proposal), if any.
pub fn covered<'s>(
    stage: &'s Stage,
    proposal: &SublayerId,
    path: &PrimPath,
    attr: &str,
) -> Option<&'s AttrSpec> {
    let stack = stage.layer_stack();
    let at = stack.iter().position(|s| s == proposal)?;
    stack[at + 1..]
        .iter()
        .filter(|id| !id.is_agent_proposal())
        .find_map(|id| stage.sublayer(id)?.attr(path, attr))
}

/// A fingerprint of an opinion: equal opinions have equal fingerprints.
/// Stable across builds (FNV-1a over the opinion's JSON), so a project
/// saved by one build compares right in the next.
pub fn fingerprint(spec: Option<&AttrSpec>) -> String {
    let Some(spec) = spec.filter(|s| !s.is_empty()) else {
        return "none".to_owned();
    };
    let json = serde_json::to_vec(spec).expect("attribute opinions serialize");
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in json {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// A proposed opinion `proposal.accept` set aside ([`KEPT`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    /// The sublayer accept wrote into; picking the proposed value writes it there.
    pub into: SublayerId,
    /// The proposed opinion.
    pub spec: AttrSpec,
}

impl Kept {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("kept opinions serialize")
    }

    pub fn from_json(s: &str) -> Option<Self> {
        serde_json::from_str(s).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::Value;

    #[test]
    fn keys_round_trip() {
        let path = PrimPath::new("/comps/a_b/layers/x").unwrap();
        let k = key(COVER, &path, "transform:position");
        assert_eq!(k, "cover transform:position /comps/a_b/layers/x");
        assert_eq!(
            parse_key(COVER, &k),
            Some((path, "transform:position".to_owned()))
        );
        assert_eq!(parse_key(KEPT, &k), None);
    }

    #[test]
    fn fingerprints_tell_opinions_apart() {
        let a = AttrSpec {
            value: Some(Value::Float(1.0)),
            ..Default::default()
        };
        let b = AttrSpec {
            value: Some(Value::Float(2.0)),
            ..Default::default()
        };
        assert_eq!(fingerprint(Some(&a)), fingerprint(Some(&a.clone())));
        assert_ne!(fingerprint(Some(&a)), fingerprint(Some(&b)));
        assert_eq!(fingerprint(None), fingerprint(Some(&AttrSpec::default())));
        assert_ne!(fingerprint(None), fingerprint(Some(&a)));
        // Pinned: a change here breaks the fingerprints in saved projects.
        assert_eq!(fingerprint(Some(&a)), "490cfe9d032c3094");
    }
}
