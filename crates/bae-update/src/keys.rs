//! The public keys of BAE's releases, as `cargo xtask update-key` prints them. The private ones
//! are with whoever publishes, never in this repository.

/// A package signed with any of these is BAE's. (Several, so that a key can be changed: the
/// new one goes into a release that the old one signs.)
const RELEASES: &[&str] = &[
    // From 0.2.7 on.
    "28ddfbc7680f5c090133017f798fd74bc64413d5510e7fc9470f32cb052174c1",
];

/// Those of the releases. A program that was built to try updating on releases of its own
/// (`BAE_UPDATE_KEY` set while it is compiled, never when it runs) has the key of these.
pub fn releases() -> Vec<[u8; 32]> {
    let other = option_env!("BAE_UPDATE_KEY");
    let keys = other.as_ref().map_or(RELEASES, std::slice::from_ref);
    let keys = keys
        .iter()
        .filter_map(|key| crate::signature::from_hex(key));
    keys.filter_map(|key| key.try_into().ok()).collect()
}

/// Said in the log of such a program. `cargo xtask dist` looks for these words in what it packs:
/// a package for everybody must not have them.
pub const TRYING: Option<&str> = match (
    option_env!("BAE_UPDATE_KEY"),
    option_env!("BAE_UPDATE_RELEASES"),
) {
    (None, None) => None,
    _ => Some("BAE built to try updates: it takes them from releases of its own"),
};

#[cfg(test)]
mod tests {
    /// A key that is none would make every signature a wrong one.
    #[test]
    fn every_key_is_one() {
        for key in super::RELEASES {
            let bytes = crate::signature::from_hex(key).expect("hexadecimal");
            let point = ed25519_compact::PublicKey::from_slice(&bytes).unwrap();
            point.validate().expect(key);
        }
        assert!(!super::releases().is_empty());
    }
}
