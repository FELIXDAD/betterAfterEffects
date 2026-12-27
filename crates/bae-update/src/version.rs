//! Versions as releases have them: three numbers.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
    /// `0.2.7`, nothing before or after: `0.2.7-beta` is no release.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.').map(|part| {
            let plain = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            plain.then(|| part.parse().ok()).flatten()
        });
        let version = Version(parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(version)
    }

    /// A release's tag: `v0.2.7`.
    pub fn of_tag(tag: &str) -> Option<Self> {
        Self::parse(tag.strip_prefix('v')?)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_releases_are_versions() {
        assert_eq!(Version::of_tag("v0.2.7"), Some(Version(0, 2, 7)));
        assert!(Version(0, 2, 10) > Version(0, 2, 9) && Version(1, 0, 0) > Version(0, 99, 99));
        for other in [
            "0.2.7",
            "v0.2",
            "v0.2.7.1",
            "v0.2.7-rc1",
            "v0.2.x",
            "v",
            "v0..7",
            "v+0.2.7",
            "v0.2. 7",
        ] {
            assert_eq!(Version::of_tag(other), None, "{other}");
        }
        assert_eq!(Version(0, 2, 7).to_string(), "0.2.7");
    }
}
