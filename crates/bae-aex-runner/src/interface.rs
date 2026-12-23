//! What of AE's interface for plug-ins the runner has: every suite of the SDK
//! at every version, function by function. `docs/spec/aex-interface.tsv` is what
//! AE has, `gen/measured.tsv` what was compared with it; what the runner has is
//! only here, so that no file has to follow the code.

use std::collections::BTreeSet;

use crate::aegp::OTHER_SUITES;
use crate::suite_table::{FUNS, SUITES};

/// The newest version of a suite to ask for: none has come as far.
const MOST_VERSIONS: i32 = 40;

/// Whether the runner has a suite's function.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Has {
    Yes,
    /// It answers that it is not there ([`crate::aegp::missing_called`]).
    No,
    /// The suite itself is not given.
    NoSuite,
}

/// `suite`, version, function (none: a version whose functions are not known
/// here), and whether it is there.
fn rows() -> Vec<(String, i32, Option<&'static str>, Has)> {
    let stubs = crate::aegp::stubs();
    let known: BTreeSet<&[u8]> = (SUITES.iter().map(|s| s.name))
        .chain(OTHER_SUITES.iter().map(|s| s.0))
        .collect();
    let mut rows = Vec::new();
    for name in known {
        let printable = String::from_utf8_lossy(&name[..name.len() - 1]).into_owned();
        for version in 1..=MOST_VERSIONS {
            let table = crate::host::acquired(name, version);
            let sdk = SUITES
                .iter()
                .find(|s| s.name == name && s.version == version);
            let Some(sdk) = sdk else {
                // (A suite of stubs is given at any version.)
                let given = table.is_some_and(|table| {
                    // SAFETY: every suite has a function.
                    !stubs.contains(&unsafe { *table.cast::<usize>() })
                });
                if given {
                    rows.push((printable.clone(), version, None, Has::Yes));
                }
                continue;
            };
            for (slot, &function) in sdk.fns.iter().enumerate() {
                let has = table.map_or(Has::NoSuite, |table| {
                    // SAFETY: the suite of that version has that many functions.
                    let function = unsafe { *table.cast::<usize>().add(slot) };
                    match function {
                        0 => Has::No,
                        f if stubs.contains(&f) => Has::No,
                        _ => Has::Yes,
                    }
                });
                let function = FUNS[usize::from(function)].name;
                rows.push((printable.clone(), version, Some(function), has));
            }
        }
    }
    rows
}

fn lines() -> impl Iterator<Item = String> {
    rows().into_iter().map(|(suite, version, function, has)| {
        let has = match has {
            Has::Yes => "yes",
            Has::No => "no",
            Has::NoSuite => "no suite",
        };
        let function = function.unwrap_or("*");
        format!("suite\t{suite}\t{version}\t{function}\t{has}")
    })
}

/// `gen/interface.py` reads this.
#[test]
#[ignore = "prints the list"]
fn list() {
    lines().for_each(|line| println!("{line}"));
}

/// `docs/spec/aex-interface.tsv`, the names of what AE has: group, owner, version,
/// name.
fn list_of_ae() -> impl Iterator<Item = [&'static str; 4]> {
    let lines = include_str!("../../../docs/spec/aex-interface.tsv").lines();
    lines.map(|line| {
        let mut parts = line.split('\t');
        std::array::from_fn(|_| parts.next().expect("four columns"))
    })
}

/// Every suite function the runner knows the place of is in the list.
#[test]
fn the_list_has_what_the_runner_knows() {
    let there: BTreeSet<[&str; 4]> = list_of_ae().collect();
    let absent: Vec<_> = rows()
        .into_iter()
        .filter_map(|(suite, version, function, _)| Some((suite, version.to_string(), function?)))
        .filter(|(suite, version, function)| {
            !there.contains(&["suite", suite.as_str(), version.as_str(), *function])
        })
        .collect();
    assert!(absent.is_empty(), "{absent:#?}");
}

/// What `gen/measured.tsv` says was compared is something AE has, and of the suites
/// something the runner has too.
#[test]
fn what_was_compared_is_there() {
    let (list, rows): (Vec<_>, _) = (list_of_ae().collect(), rows());
    for line in include_str!("../gen/measured.tsv").lines() {
        if line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        let [group, owner, name, _] = parts[..] else {
            panic!("group, owner, name, where: {line}");
        };
        let one = |n: &str| name == "*" || n == "*" || n == name;
        let in_ae = |[g, o, _, n]: &[&str; 4]| *g == group && *o == owner && one(n);
        assert!(list.iter().any(in_ae), "AE has no {line}");
        let here = |(suite, _, function, has): &(String, i32, Option<&str>, Has)| {
            suite == owner && *has == Has::Yes && function.is_none_or(one)
        };
        assert!(
            group != "suite" || rows.iter().any(here),
            "BAE has no {line}"
        );
    }
}

/// AE 26.2.1 has "AEGP Mask Suite" 1 and not 2, "AEGP Layer Mask Suite" 2 to 7
/// and not 1. No suite is given at a version there never was.
#[test]
fn a_version_ae_does_not_have_is_refused() {
    let has = |name: &[u8], version| crate::host::acquired(name, version).is_some();
    assert_eq!([1, 2].map(|v| has(b"AEGP Mask Suite\0", v)), [true, false]);
    let masks = [1, 2, 7, 8].map(|v| has(b"AEGP Layer Mask Suite\0", v));
    assert_eq!(masks, [false, true, true, false]);
    let known = (SUITES.iter().map(|s| s.name)).chain(OTHER_SUITES.iter().map(|s| s.0));
    for name in known {
        for version in [-1, 0, MOST_VERSIONS] {
            let name = String::from_utf8_lossy(name);
            assert!(!has(name.as_bytes(), version), "{name} {version}");
        }
    }
}
