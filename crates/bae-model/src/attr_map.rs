//! The attributes of a prim by name: sorted, and no larger than what is in them. A project of
//! large drawings has hundreds of thousands of prims with two or three attributes each, for
//! which a B-tree takes the room of eleven.

use std::borrow::Borrow;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::ops::{Deref, Index};
use std::sync::Arc;

use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::attr::AttrSpec;

/// The name of an attribute. All prims with an attribute of that name share it.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AttrName(Arc<str>);

impl AttrName {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The name itself, shared.
    pub fn shared(&self) -> &Arc<str> {
        &self.0
    }
}

impl From<&str> for AttrName {
    fn from(name: &str) -> Self {
        thread_local! {
            static NAMES: RefCell<HashSet<Arc<str>>> = RefCell::default();
        }
        NAMES.with_borrow_mut(|names| match names.get(name) {
            Some(known) => AttrName(known.clone()),
            None => {
                let new: Arc<str> = name.into();
                // (Names somebody makes up, by the thousand, are not all to be kept.)
                if names.len() < 20_000 {
                    names.insert(new.clone());
                }
                AttrName(new)
            }
        })
    }
}

impl From<String> for AttrName {
    fn from(name: String) -> Self {
        name.as_str().into()
    }
}

impl From<&String> for AttrName {
    fn from(name: &String) -> Self {
        name.as_str().into()
    }
}

impl From<AttrName> for String {
    fn from(name: AttrName) -> Self {
        name.as_str().to_owned()
    }
}

impl Deref for AttrName {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl Borrow<str> for AttrName {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for AttrName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl PartialEq<str> for AttrName {
    fn eq(&self, other: &str) -> bool {
        &*self.0 == other
    }
}

impl PartialEq<&str> for AttrName {
    fn eq(&self, other: &&str) -> bool {
        &*self.0 == *other
    }
}

impl PartialEq<String> for AttrName {
    fn eq(&self, other: &String) -> bool {
        &*self.0 == other.as_str()
    }
}

impl PartialEq<AttrName> for String {
    fn eq(&self, other: &AttrName) -> bool {
        other == self
    }
}

impl PartialEq<AttrName> for str {
    fn eq(&self, other: &AttrName) -> bool {
        other == self
    }
}

impl fmt::Display for AttrName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(&self.0)
    }
}

impl fmt::Debug for AttrName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&*self.0, f)
    }
}

impl Serialize for AttrName {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self)
    }
}

/// See the module; it is used like a `BTreeMap`.
#[derive(Clone, Default, PartialEq)]
pub struct AttrMap(Vec<(AttrName, AttrSpec)>);

impl AttrMap {
    pub fn new() -> Self {
        Self::default()
    }

    fn at(&self, name: &str) -> Result<usize, usize> {
        self.0.binary_search_by(|(n, _)| n.as_str().cmp(name))
    }

    /// Of attributes in the order of their names, each once.
    pub(crate) fn of_sorted(mut attrs: Vec<(AttrName, AttrSpec)>) -> Self {
        debug_assert!(attrs.is_sorted_by(|a, b| a.0 < b.0));
        attrs.shrink_to_fit();
        Self(attrs)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn contains_key(&self, name: &str) -> bool {
        self.at(name).is_ok()
    }

    pub fn get(&self, name: &str) -> Option<&AttrSpec> {
        self.at(name).ok().map(|i| &self.0[i].1)
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut AttrSpec> {
        self.at(name).ok().map(|i| &mut self.0[i].1)
    }

    pub fn insert(&mut self, name: AttrName, spec: AttrSpec) -> Option<AttrSpec> {
        match self.at(&name) {
            Ok(i) => Some(std::mem::replace(&mut self.0[i].1, spec)),
            Err(i) => {
                self.0.reserve_exact(1);
                self.0.insert(i, (name, spec));
                None
            }
        }
    }

    pub fn remove(&mut self, name: &str) -> Option<AttrSpec> {
        let i = self.at(name).ok()?;
        Some(self.0.remove(i).1)
    }

    pub fn remove_entry(&mut self, name: &str) -> Option<(AttrName, AttrSpec)> {
        let i = self.at(name).ok()?;
        Some(self.0.remove(i))
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&AttrName, &mut AttrSpec) -> bool) {
        self.0.retain_mut(|(name, spec)| keep(name, spec));
    }

    pub fn entry(&mut self, name: AttrName) -> Entry<'_> {
        let at = self.at(&name);
        Entry {
            map: self,
            name,
            at,
        }
    }

    pub fn iter(&self) -> Iter<'_> {
        Iter(self.0.iter())
    }

    pub fn iter_mut(&mut self) -> IterMut<'_> {
        IterMut(self.0.iter_mut())
    }

    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &AttrName> + ExactSizeIterator + Clone {
        self.0.iter().map(|(name, _)| name)
    }

    pub fn values(&self) -> impl DoubleEndedIterator<Item = &AttrSpec> + ExactSizeIterator + Clone {
        self.0.iter().map(|(_, spec)| spec)
    }

    pub fn values_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut AttrSpec> {
        self.0.iter_mut().map(|(_, spec)| spec)
    }

    pub fn into_keys(self) -> impl Iterator<Item = AttrName> {
        self.0.into_iter().map(|(name, _)| name)
    }

    pub fn into_values(self) -> impl Iterator<Item = AttrSpec> {
        self.0.into_iter().map(|(_, spec)| spec)
    }
}

/// A place in an [`AttrMap`], taken or not.
pub struct Entry<'m> {
    map: &'m mut AttrMap,
    name: AttrName,
    at: Result<usize, usize>,
}

impl<'m> Entry<'m> {
    pub fn or_default(self) -> &'m mut AttrSpec {
        self.or_insert_with(AttrSpec::default)
    }

    pub fn or_insert(self, spec: AttrSpec) -> &'m mut AttrSpec {
        self.or_insert_with(|| spec)
    }

    pub fn or_insert_with(self, spec: impl FnOnce() -> AttrSpec) -> &'m mut AttrSpec {
        let i = self.at.unwrap_or_else(|i| {
            self.map.0.reserve_exact(1);
            self.map.0.insert(i, (self.name, spec()));
            i
        });
        &mut self.map.0[i].1
    }

    #[must_use]
    pub fn and_modify(self, change: impl FnOnce(&mut AttrSpec)) -> Self {
        if let Ok(i) = self.at {
            change(&mut self.map.0[i].1);
        }
        self
    }
}

/// [`AttrMap::iter`].
#[derive(Clone)]
pub struct Iter<'m>(std::slice::Iter<'m, (AttrName, AttrSpec)>);

impl<'m> Iterator for Iter<'m> {
    type Item = (&'m AttrName, &'m AttrSpec);
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|(name, spec)| (name, spec))
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}

impl DoubleEndedIterator for Iter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.0.next_back().map(|(name, spec)| (name, spec))
    }
}

impl ExactSizeIterator for Iter<'_> {}

impl<'m> IntoIterator for &'m AttrMap {
    type Item = (&'m AttrName, &'m AttrSpec);
    type IntoIter = Iter<'m>;
    fn into_iter(self) -> Iter<'m> {
        self.iter()
    }
}

/// [`AttrMap::iter_mut`].
pub struct IterMut<'m>(std::slice::IterMut<'m, (AttrName, AttrSpec)>);

impl<'m> Iterator for IterMut<'m> {
    type Item = (&'m AttrName, &'m mut AttrSpec);
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|(name, spec)| (&*name, spec))
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}

impl<'m> IntoIterator for &'m mut AttrMap {
    type Item = (&'m AttrName, &'m mut AttrSpec);
    type IntoIter = IterMut<'m>;
    fn into_iter(self) -> IterMut<'m> {
        self.iter_mut()
    }
}

impl IntoIterator for AttrMap {
    type Item = (AttrName, AttrSpec);
    type IntoIter = std::vec::IntoIter<(AttrName, AttrSpec)>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<N: Into<AttrName>> Extend<(N, AttrSpec)> for AttrMap {
    fn extend<T: IntoIterator<Item = (N, AttrSpec)>>(&mut self, attrs: T) {
        for (name, spec) in attrs {
            self.insert(name.into(), spec);
        }
    }
}

impl<N: Into<AttrName>> FromIterator<(N, AttrSpec)> for AttrMap {
    fn from_iter<T: IntoIterator<Item = (N, AttrSpec)>>(attrs: T) -> Self {
        let mut out = AttrMap::new();
        out.extend(attrs);
        out
    }
}

impl<N: Into<AttrName>, const COUNT: usize> From<[(N, AttrSpec); COUNT]> for AttrMap {
    fn from(attrs: [(N, AttrSpec); COUNT]) -> Self {
        attrs.into_iter().collect()
    }
}

impl From<BTreeMap<String, AttrSpec>> for AttrMap {
    fn from(attrs: BTreeMap<String, AttrSpec>) -> Self {
        attrs.into_iter().collect()
    }
}

impl<N: AsRef<str> + ?Sized> Index<&N> for AttrMap {
    type Output = AttrSpec;
    fn index(&self, name: &N) -> &AttrSpec {
        self.get(name.as_ref()).expect("no attribute of that name")
    }
}

impl fmt::Debug for AttrMap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self).finish()
    }
}

impl Serialize for AttrMap {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self)
    }
}

impl<'de> Deserialize<'de> for AttrMap {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = AttrMap;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("attributes by name")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<AttrMap, A::Error> {
                let mut out = AttrMap::new();
                while let Some(name) = map.next_key::<String>()? {
                    out.insert(name.into(), map.next_value()?);
                }
                Ok(out)
            }
        }
        deserializer.deserialize_map(Visitor)
    }
}

impl JsonSchema for AttrMap {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        BTreeMap::<String, AttrSpec>::schema_name()
    }
    fn schema_id() -> std::borrow::Cow<'static, str> {
        BTreeMap::<String, AttrSpec>::schema_id()
    }
    fn inline_schema() -> bool {
        BTreeMap::<String, AttrSpec>::inline_schema()
    }
    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        BTreeMap::<String, AttrSpec>::json_schema(generator)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Value;

    /// The same as a B-tree, whatever is done with it.
    #[test]
    fn it_does_what_a_b_tree_does() {
        let mut dice = 7_u32;
        let mut roll = |n: u32| {
            dice = dice.wrapping_mul(1_103_515_245).wrapping_add(12_345) % (1 << 31);
            dice / 65_536 % n
        };
        let (mut ours, mut theirs) = (AttrMap::new(), BTreeMap::new());
        for step in 0..4000 {
            let name = format!("a{}", roll(30));
            let spec = AttrSpec::with_value(Value::Int(step));
            match roll(6) {
                0 | 1 => assert_eq!(
                    ours.insert((&name).into(), spec.clone()),
                    theirs.insert(name, spec)
                ),
                2 => assert_eq!(ours.remove(&name), theirs.remove(&name)),
                3 => {
                    ours.entry((&name).into()).or_default().value = spec.value.clone();
                    theirs.entry(name).or_default().value = spec.value;
                }
                4 => assert_eq!(ours.get(&name), theirs.get(&name)),
                _ => {
                    let odd = i64::from(roll(5));
                    let keep = |s: &AttrSpec| s.value != Some(Value::Int(odd));
                    ours.retain(|_, s| keep(s));
                    theirs.retain(|_, s| keep(s));
                }
            }
            assert!(ours.keys().eq(theirs.keys()) && ours.values().eq(theirs.values()));
        }
        assert!(ours.len() > 3);
        let json = serde_json::to_string(&ours).unwrap();
        assert_eq!(json, serde_json::to_string(&theirs).unwrap());
        assert_eq!(serde_json::from_str::<AttrMap>(&json).unwrap(), ours);
        let schema = |s: Schema| serde_json::to_value(s).unwrap();
        assert_eq!(
            schema(schemars::schema_for!(AttrMap)),
            schema(schemars::schema_for!(BTreeMap<String, AttrSpec>))
        );
    }

    #[test]
    fn a_name_is_there_once() {
        let [a, b] = ["scale", "scale"].map(AttrName::from);
        assert!(Arc::ptr_eq(a.shared(), b.shared()));
    }
}
