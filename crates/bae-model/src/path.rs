//! Prim paths, e.g. `/comps/main/layers/title`.

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Error for a malformed path or prim name.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PathError {
    #[error("prim path must be absolute (start with '/'): {0:?}")]
    NotAbsolute(String),
    #[error("invalid prim name {0:?}: names are non-empty and use letters, digits, '_' or '-'")]
    InvalidName(String),
}

/// An absolute prim path. `/` is the pseudo-root that every top-level prim hangs from.
///
/// Prim names are identifiers (letters, digits, `_`, `-`; any Unicode letter is allowed)
/// so that paths stay unambiguous. The user-visible name of a layer or comp, which
/// may contain spaces, slashes or duplicates, is an attribute, not the prim name.
///
/// Cloning is cheap (shared string).
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PrimPath(Arc<str>);

impl PrimPath {
    /// The pseudo-root `/`.
    pub fn root() -> Self {
        thread_local! {
            static ROOT: PrimPath = PrimPath(Arc::from("/"));
        }
        ROOT.with(Clone::clone)
    }

    /// Parse and validate an absolute path. A trailing `/` is not allowed (except for the root).
    pub fn new(s: &str) -> Result<Self, PathError> {
        if !s.starts_with('/') {
            return Err(PathError::NotAbsolute(s.to_owned()));
        }
        if s == "/" {
            return Ok(Self::root());
        }
        for seg in s[1..].split('/') {
            validate_name(seg)?;
        }
        Ok(PrimPath(Arc::from(s)))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_root(&self) -> bool {
        &*self.0 == "/"
    }

    /// Last segment; empty for the root.
    pub fn name(&self) -> &str {
        match self.0.rfind('/') {
            Some(i) => &self.0[i + 1..],
            None => "",
        }
    }

    /// Parent path; `None` for the root.
    pub fn parent(&self) -> Option<PrimPath> {
        if self.is_root() {
            return None;
        }
        let i = self.0.rfind('/').expect("absolute path");
        if i == 0 {
            Some(Self::root())
        } else {
            Some(PrimPath(Arc::from(&self.0[..i])))
        }
    }

    /// Child path `self/name`.
    pub fn child(&self, name: &str) -> Result<PrimPath, PathError> {
        validate_name(name)?;
        Ok(self.child_unchecked(name))
    }

    pub(crate) fn child_unchecked(&self, name: &str) -> PrimPath {
        let mut s = String::with_capacity(self.0.len() + 1 + name.len());
        s.push_str(&self.0);
        if !self.is_root() {
            s.push('/');
        }
        s.push_str(name);
        PrimPath(Arc::from(s))
    }

    /// Number of segments (root = 0).
    pub fn depth(&self) -> usize {
        if self.is_root() {
            0
        } else {
            self.0.bytes().filter(|b| *b == b'/').count()
        }
    }

    /// Path segments, root first.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('/').filter(|s| !s.is_empty())
    }

    /// True if `self` is `other` or one of its ancestors.
    pub fn is_prefix_of(&self, other: &PrimPath) -> bool {
        if self.is_root() {
            return true;
        }
        other.0.starts_with(&*self.0)
            && (other.0.len() == self.0.len() || other.0.as_bytes()[self.0.len()] == b'/')
    }

    /// True if `self` is a strict ancestor of `other`.
    pub fn is_ancestor_of(&self, other: &PrimPath) -> bool {
        self != other && self.is_prefix_of(other)
    }

    /// Ancestors from the parent up to (and including) the root.
    pub fn ancestors(&self) -> impl Iterator<Item = PrimPath> {
        std::iter::successors(self.parent(), PrimPath::parent)
    }

    /// The layer this path is or is below, and the rest of the path from
    /// there (`effects/Glow`; empty for the layer), by the places alone:
    /// `<comp>/layers/<layer>` and below it its effects, masks … Anything may
    /// be called "layers" itself: a comp, a layer, a group of shapes. For a
    /// prim that is there its type tells (`bae_motion::query::owning_layer`).
    pub fn layer_and_rest(&self) -> Option<(PrimPath, &str)> {
        /// What a layer holds.
        const PARTS: [&str; 8] = [
            "effects",
            "masks",
            "contents",
            "animators",
            "markers",
            "motion_trackers",
            "layer_styles",
            "essential",
        ];
        // Of each name: where it starts.
        let names: Vec<(usize, &str)> = self
            .segments()
            .map(|s| (s.as_ptr() as usize - self.0.as_ptr() as usize, s))
            .collect();
        // `layers` with a comp before it and a layer after.
        let mut places = (1..names.len().saturating_sub(1)).filter(|i| names[*i].1 == "layers");
        let holds = |i: &usize| names.get(i + 2).is_none_or(|(_, n)| PARTS.contains(n));
        let at = places.clone().find(holds).or(places.next_back())?;
        let end = names[at + 1].0 + names[at + 1].1.len();
        let rest = self.0[end..].trim_start_matches('/');
        Some((Self::from_ancestor(&self.0[..end]), rest))
    }

    /// The layer this path is or is below ([`Self::layer_and_rest`]).
    pub fn layer(&self) -> Option<PrimPath> {
        self.layer_and_rest().map(|(layer, _)| layer)
    }

    /// The child of `folder` that this path is or is below.
    pub fn child_of_holding(&self, folder: &PrimPath) -> Option<PrimPath> {
        if !folder.is_ancestor_of(self) {
            return None;
        }
        let start = if folder.is_root() {
            1
        } else {
            folder.0.len() + 1
        };
        Some(match self.0[start..].find('/') {
            Some(end) => Self::from_ancestor(&self.0[..start + end]),
            None => self.clone(),
        })
    }

    /// An ancestor string from [`Self::self_and_ancestors`] as a path again
    /// (a prefix of a valid path needs no checking).
    pub(crate) fn from_ancestor(s: &str) -> PrimPath {
        PrimPath(Arc::from(s))
    }

    /// This path and its ancestors, nearest first, as strings (the root
    /// excluded): `/a/b/c`, `/a/b`, `/a`. No allocation.
    pub fn self_and_ancestors(&self) -> impl Iterator<Item = &str> {
        let mut rest = (!self.is_root()).then_some(&*self.0);
        std::iter::from_fn(move || {
            let here = rest?;
            let i = here.rfind('/').expect("absolute path");
            rest = (i > 0).then(|| &here[..i]);
            Some(here)
        })
    }

    /// Replace the prefix `from` with `to`. `None` if `from` is not a prefix of `self`.
    pub fn reparent(&self, from: &PrimPath, to: &PrimPath) -> Option<PrimPath> {
        if !from.is_prefix_of(self) {
            return None;
        }
        let rest = &self.0[if from.is_root() { 0 } else { from.0.len() }..];
        if rest.is_empty() {
            return Some(to.clone());
        }
        let rest = rest.trim_start_matches('/');
        Some(to.child_unchecked(rest))
    }
}

/// Validate a single prim name segment.
pub fn validate_name(name: &str) -> Result<(), PathError> {
    let ok = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        && !name.starts_with('-');
    if ok {
        Ok(())
    } else {
        Err(PathError::InvalidName(name.to_owned()))
    }
}

impl fmt::Display for PrimPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for PrimPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PrimPath({})", self.0)
    }
}

impl FromStr for PrimPath {
    type Err = PathError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        PrimPath::new(s)
    }
}

impl TryFrom<&str> for PrimPath {
    type Error = PathError;
    fn try_from(s: &str) -> Result<Self, Self::Error> {
        PrimPath::new(s)
    }
}

impl AsRef<str> for PrimPath {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl Serialize for PrimPath {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for PrimPath {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = Cow::<str>::deserialize(d)?;
        PrimPath::new(&s).map_err(serde::de::Error::custom)
    }
}

impl JsonSchema for PrimPath {
    fn schema_name() -> Cow<'static, str> {
        "PrimPath".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "pattern": "^/([\\p{L}\\p{N}_][\\p{L}\\p{N}_-]*(/[\\p{L}\\p{N}_][\\p{L}\\p{N}_-]*)*)?$",
            "description": "Absolute prim path, e.g. /comps/main/layers/title",
        })
    }
}

/// Maps keyed by `PrimPath` can be read with a `&str` (same hash and order:
/// both are the string's).
impl std::borrow::Borrow<str> for PrimPath {
    fn borrow(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_path_says_which_layer_it_is_in() {
        for (path, layer) in [
            ("/comps/main", None),
            ("/comps/main/layers", None),
            (
                "/comps/main/layers/Solid",
                Some(("/comps/main/layers/Solid", "")),
            ),
            (
                "/main/layers/Solid/masks/m",
                Some(("/main/layers/Solid", "masks/m")),
            ),
            // A comp called so, also in a folder; a folder; a layer.
            ("/layers", None),
            ("/layers/layers", None),
            ("/layers/layers/Solid", Some(("/layers/layers/Solid", ""))),
            (
                "/comps/layers/layers/Solid/effects/e",
                Some(("/comps/layers/layers/Solid", "effects/e")),
            ),
            ("/layers/main", None),
            ("/layers/main/layers/S", Some(("/layers/main/layers/S", ""))),
            ("/main/layers/layers", Some(("/main/layers/layers", ""))),
            (
                "/main/layers/layers/effects/e",
                Some(("/main/layers/layers", "effects/e")),
            ),
            // A group of shapes, and one in it.
            (
                "/main/layers/S/contents/layers/contents/layers/Rect",
                Some(("/main/layers/S", "contents/layers/contents/layers/Rect")),
            ),
            // Something of a layer's that is not in the list.
            (
                "/main/layers/S/other/x",
                Some(("/main/layers/S", "other/x")),
            ),
        ] {
            let path = PrimPath::new(path).unwrap();
            let found = path.layer_and_rest();
            let found = found.as_ref().map(|(l, rest)| (l.as_str(), *rest));
            assert_eq!(found, layer, "{path}");
        }
    }

    #[test]
    fn self_and_ancestors_are_prefixes_nearest_first() {
        let p = PrimPath::new("/comps/main/layers").unwrap();
        let all: Vec<&str> = p.self_and_ancestors().collect();
        assert_eq!(all, ["/comps/main/layers", "/comps/main", "/comps"]);
        assert_eq!(PrimPath::root().self_and_ancestors().count(), 0);
        let mut map = std::collections::HashMap::new();
        map.insert(p.clone(), 1);
        assert_eq!(map.get("/comps/main/layers"), Some(&1));
    }

    use super::*;

    fn p(s: &str) -> PrimPath {
        PrimPath::new(s).unwrap()
    }

    #[test]
    fn parse_and_navigate() {
        let path = p("/comps/main/layers/标题_1");
        assert_eq!(path.name(), "标题_1");
        assert_eq!(path.depth(), 4);
        assert_eq!(path.parent().unwrap(), p("/comps/main/layers"));
        assert_eq!(p("/comps").parent().unwrap(), PrimPath::root());
        assert_eq!(PrimPath::root().parent(), None);
        assert_eq!(PrimPath::root().child("a").unwrap(), p("/a"));
        assert_eq!(path.ancestors().count(), 4);
        assert_eq!(
            path.segments().collect::<Vec<_>>(),
            ["comps", "main", "layers", "标题_1"]
        );
    }

    #[test]
    fn rejects_bad_paths() {
        for bad in ["", "a", "/a/", "//a", "/a b", "/a.b", "/-a", "/a/../b"] {
            assert!(PrimPath::new(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn prefixes() {
        assert!(p("/a").is_prefix_of(&p("/a/b")));
        assert!(!p("/a").is_prefix_of(&p("/ab")));
        assert!(PrimPath::root().is_ancestor_of(&p("/a")));
        assert!(!p("/a").is_ancestor_of(&p("/a")));
        assert_eq!(
            p("/a/b/c").reparent(&p("/a"), &p("/x/y")).unwrap(),
            p("/x/y/b/c")
        );
        assert_eq!(p("/a").reparent(&p("/a"), &p("/z")).unwrap(), p("/z"));
        assert_eq!(
            p("/a").reparent(&PrimPath::root(), &p("/z")).unwrap(),
            p("/z/a")
        );
        assert_eq!(p("/ab").reparent(&p("/a"), &p("/z")), None);
    }

    #[test]
    fn serde_roundtrip() {
        let path = p("/a/b");
        let json = serde_json::to_string(&path).unwrap();
        assert_eq!(json, "\"/a/b\"");
        assert_eq!(serde_json::from_str::<PrimPath>(&json).unwrap(), path);
        assert!(serde_json::from_str::<PrimPath>("\"a/b\"").is_err());
    }
}
