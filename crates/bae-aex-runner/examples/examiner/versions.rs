//! Versions of suites whose functions are written down nowhere: which of the known
//! version's functions they have, and where (a host has one function for one thing).

use std::ffi::c_void;

use after_effects_sys as ae;

use crate::Ask;

/// A suite, the version with its functions' names, how many those are, and the others.
const UNKNOWN: &[(&[u8], u32, usize, &[u32])] = &[
    (ae::kAEGPRegisterSuite, 6, 12, &[7, 8]),
    (ae::kAEGPTextLayerSuite, 1, 4, &[2]),
    (ae::kAEGPItemViewSuite, 1, 1, &[2]),
    (ae::kAEGPArtisanUtilSuite, 1, 6, &[2]),
    (ae::kPFANSISuite, 1, 19, &[2]),
    (ae::kDRAWBOT_SurfaceSuite, 1, 23, &[2]),
    (ae::kPFEffectCustomUISuite, 1, 1, &[2]),
    (ae::kPFWorldSuite, 1, 3, &[2]),
    (ae::kAEGPColorSettingsSuite, 7, 20, &[1, 3, 4, 5, 6]),
];

/// # Safety
/// Called in a command or the idle hook of an AE host.
pub unsafe fn ask(a: &Ask) {
    if !a.is("GLOBAL_SETUP") {
        return;
    }
    for &(name, known, count, others) in UNKNOWN {
        // SAFETY: a suite is a table of functions, at least as many as its first version has.
        unsafe {
            let Some(there) = a.suite::<*const c_void>(name, known) else {
                continue;
            };
            let there = std::slice::from_raw_parts(there, count);
            let said = String::from_utf8_lossy(&name[..name.len() - 1]).into_owned();
            for &version in others {
                let Some(table) = a.suite::<*const c_void>(name, version) else {
                    a.note(&said, &format!("version {version}"), -1, "not given");
                    continue;
                };
                // (No further than the shortest there can be.)
                let table = std::slice::from_raw_parts(table, count);
                let places: Vec<String> = table
                    .iter()
                    .map(|f| match there.iter().position(|t| t == f) {
                        Some(i) => i.to_string(),
                        None => "?".into(),
                    })
                    .collect();
                a.note(
                    &said,
                    &format!("version {version}"),
                    0,
                    format!("those of {known}: {}", places.join(" ")),
                );
            }
        }
    }
}
