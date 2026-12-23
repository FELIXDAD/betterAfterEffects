//! Which suites there are, at which versions.

use after_effects_sys as ae;

use crate::Moment;

/// Every suite named in the bindings, and one there is not.
const NAMES: &str = include_str!("suites.txt");

pub fn ask(m: &mut Moment<'_>) {
    if !m.is(ae::PF_Cmd_GLOBAL_SETUP as u32) {
        return;
    }
    for name in NAMES.lines().filter(|l| !l.is_empty()) {
        let z = [name.as_bytes(), b"\0"].concat();
        let has = |v: i64| m.suite::<u8>(&z, v);
        let there: Vec<String> = (1..=40)
            .filter(|&v| has(v).is_ok())
            .map(|v| v.to_string())
            .collect();
        m.note(&format!("suites.{name}"), "versions", 0, there.join(" "));
        let refused = has(99).err().map_or(0, |e| e);
        m.note(&format!("suites.{name}"), "version 99", refused, "");
    }
}
