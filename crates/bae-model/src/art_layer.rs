//! One layer of an Illustrator or PDF file as footage.
use std::hash::{Hash, Hasher};

use crate::{PrimView, Value};

/// Which layer of its file a footage item shows, and how much of the page.
///
/// A layer is known by its name and its place: the file may have changed since. After Effects
/// goes by the place while the file is the one it knows, else by the name (AE 26.2.1).
#[derive(Clone, Debug, Default)]
pub struct ArtLayer {
    /// Its place among the file's layers, 0 the lowest.
    pub index: u32,
    pub name: String,
    /// How many layers the file had: with as many, one at the place with another name is this
    /// one, renamed.
    pub of: Option<u32>,
    /// For an item of the layer's own size, what it shows: left, bottom, right and top, in
    /// points from the lower left corner of the page. It stays when the file changes (AE).
    pub area: Option<[f64; 4]>,
    /// The page it is on, 0 the first; the first one too in a file with fewer. What is on
    /// another is in the middle of the first page.
    pub page: u32,
}

impl ArtLayer {
    pub const KEY: &str = "ai:layer";
    pub const NAME: &str = "ai:layer_name";
    pub const COUNT: &str = "ai:layer_count";
    pub const AREA: &str = "ai:layer_area";
    pub const PAGE: &str = "ai:page";

    /// The layer the footage item `asset` is. `None`: it is the whole file.
    pub fn from_asset(asset: &PrimView<'_>) -> Option<Self> {
        Self::read(|key| asset.value(key))
    }

    /// The same from an item's attributes.
    pub fn read<'v>(value: impl Fn(&str) -> Option<&'v Value>) -> Option<Self> {
        let number = |key: &str| match value(key)? {
            Value::Int(n) => u32::try_from(*n).ok(),
            _ => None,
        };
        let area = match value(Self::AREA) {
            Some(Value::FloatList(area)) => <[f64; 4]>::try_from(area.as_slice()).ok(),
            _ => None,
        };
        let name = value(Self::NAME).and_then(Value::as_str);
        Some(Self {
            index: number(Self::KEY)?,
            name: name.unwrap_or_default().to_owned(),
            of: number(Self::COUNT),
            area,
            page: number(Self::PAGE).unwrap_or(0),
        })
    }

    pub fn attributes(&self) -> Vec<(&'static str, Value)> {
        let number = |n: u32| Value::Int(n.into());
        let mut out = vec![
            (Self::KEY, number(self.index)),
            (Self::NAME, Value::String(self.name.clone())),
        ];
        out.extend(self.of.map(|n| (Self::COUNT, number(n))));
        out.extend(self.area.map(|a| (Self::AREA, Value::FloatList(a.into()))));
        if self.page > 0 {
            out.push((Self::PAGE, number(self.page)));
        }
        out
    }

    /// Which of the file's layers, named `names` from the lowest up, it is now.
    pub fn among<'n>(&self, names: impl ExactSizeIterator<Item = &'n str>) -> Option<usize> {
        let count = names.len();
        let at = self.index as usize;
        let named = names.enumerate().filter(|(_, name)| *name == self.name);
        // (Of several with its name the one nearest to its place.)
        let named = named.map(|(i, _)| i).min_by_key(|i| i.abs_diff(at));
        let renamed = self.of.is_none_or(|of| of as usize == count) && at < count;
        named.or(renamed.then_some(at))
    }

    fn bits(&self) -> (u32, &str, Option<u32>, Option<[u64; 4]>, u32) {
        let area = self.area.map(|a| a.map(f64::to_bits));
        (self.index, &self.name, self.of, area, self.page)
    }
}

impl PartialEq for ArtLayer {
    fn eq(&self, other: &Self) -> bool {
        self.bits() == other.bits()
    }
}

impl Eq for ArtLayer {}

impl Hash for ArtLayer {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.bits().hash(state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(index: u32, name: &str, of: u32) -> ArtLayer {
        ArtLayer {
            index,
            name: name.into(),
            of: Some(of),
            ..ArtLayer::default()
        }
    }

    /// In a file that changed (AE 26.2.1 for the first three).
    #[test]
    fn a_layer_is_found_by_its_name_then_by_its_place() {
        let is = |l: ArtLayer, names: &[&str]| l.among(names.iter().copied());
        // Moved, and others added or gone.
        assert_eq!(is(layer(1, "B", 4), &["C", "A", "D", "B"]), Some(3));
        assert_eq!(is(layer(2, "C", 4), &["A", "C", "D"]), Some(1));
        // Gone.
        assert_eq!(is(layer(1, "B", 4), &["A", "C", "D"]), None);
        // Renamed: AE does without it, we do not.
        assert_eq!(is(layer(1, "B", 4), &["A", "B2", "C", "D"]), Some(1));
        // Two of one name: each its own.
        let two = ["bottom", "Same", "Same", "top"];
        assert_eq!(is(layer(1, "Same", 4), &two), Some(1));
        assert_eq!(is(layer(2, "Same", 4), &two), Some(2));
        assert_eq!(is(layer(0, "gone", 0), &[]), None);
    }
}
