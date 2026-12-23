//! Host version ranges of `<Host Name="AEFT" Version="…"/>`: `[16.0,99.9]`
//! (brackets include the bound, parentheses exclude it), or a single
//! version, which is the minimum.

use std::cmp::Ordering;

/// Compares dotted versions numerically; missing parts count as 0
/// (`26.2` = `26.2.0`).
pub fn compare(a: &str, b: &str) -> Ordering {
    let parts = |v: &str| -> Vec<u64> {
        v.trim()
            .split('.')
            .map(|p| {
                p.chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
                    .parse()
                    .unwrap_or(0)
            })
            .collect()
    };
    let (a, b) = (parts(a), parts(b));
    (0..a.len().max(b.len()))
        .map(|i| {
            a.get(i)
                .copied()
                .unwrap_or(0)
                .cmp(&b.get(i).copied().unwrap_or(0))
        })
        .find(|o| o.is_ne())
        .unwrap_or(Ordering::Equal)
}

/// A bound of a [`VersionRange`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bound {
    pub version: String,
    pub inclusive: bool,
}

/// The host versions an extension runs in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VersionRange {
    pub min: Option<Bound>,
    pub max: Option<Bound>,
}

impl VersionRange {
    /// Parses a manifest's `Version` attribute; an empty one allows every
    /// version.
    pub fn parse(text: &str) -> Self {
        let text = text.trim();
        let open = text.chars().next();
        let close = text.chars().last();
        if !matches!(open, Some('[' | '(')) {
            return VersionRange {
                min: (!text.is_empty()).then(|| Bound {
                    version: text.to_owned(),
                    inclusive: true,
                }),
                max: None,
            };
        }
        let inner = &text[1..text.len() - close.map_or(0, char::len_utf8)];
        let (low, high) = inner.split_once(',').unwrap_or((inner, ""));
        let bound = |v: &str, inclusive: bool| {
            let v = v.trim();
            (!v.is_empty()).then(|| Bound {
                version: v.to_owned(),
                inclusive,
            })
        };
        VersionRange {
            min: bound(low, open == Some('[')),
            max: bound(high, close == Some(']')),
        }
    }

    /// Whether `version` lies in the range.
    pub fn contains(&self, version: &str) -> bool {
        let above = self
            .min
            .as_ref()
            .is_none_or(|b| match compare(version, &b.version) {
                Ordering::Greater => true,
                Ordering::Equal => b.inclusive,
                Ordering::Less => false,
            });
        let below = self
            .max
            .as_ref()
            .is_none_or(|b| match compare(version, &b.version) {
                Ordering::Less => true,
                Ordering::Equal => b.inclusive,
                Ordering::Greater => false,
            });
        above && below
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_and_minimums() {
        let r = VersionRange::parse("[16.0,99.9]");
        assert!(r.contains("26.2") && r.contains("16") && r.contains("99.9"));
        assert!(!r.contains("15.9") && !r.contains("100"));
        let open = VersionRange::parse("(16.0, 26.2)");
        assert!(open.contains("26.1.5") && !open.contains("26.2") && !open.contains("16.0"));
        assert!(VersionRange::parse("22.0").contains("26.2"));
        assert!(!VersionRange::parse("27").contains("26.2"));
        assert!(VersionRange::parse("").contains("26.2"));
        assert!(VersionRange::parse("[18.0,]").contains("26.2"));
        assert_eq!(compare("26.2", "26.2.0"), Ordering::Equal);
        assert_eq!(compare("26.10", "26.9"), Ordering::Greater);
    }
}
