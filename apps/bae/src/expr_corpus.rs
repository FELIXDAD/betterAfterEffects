//! `bae --expr-corpus <folder>`: which expressions of the AE projects under
//! a folder BAE compiles to Rust, and what keeps the others in JavaScript,
//! counted by construct and sorted. Prints no expression text, project name
//! or path (the projects are clients').

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

pub(crate) fn run(root: &Path) -> std::process::ExitCode {
    let mut files = Vec::new();
    collect(root, &mut files);
    let (mut projects, mut failed) = (0, 0);
    // Expression source → occurrences.
    let mut sources: HashMap<String, usize> = HashMap::new();
    for f in &files {
        match bae_interop_ae::read_project(f) {
            Ok(project) => {
                projects += 1;
                let json = serde_json::to_value(&project).expect("serializable");
                expressions(&json, &mut sources);
            }
            Err(_) => failed += 1,
        }
    }
    let total: usize = sources.values().sum();
    let mut compiled = (0, 0);
    let mut blockers: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for (src, n) in &sources {
        if bae_anim::expression_compiles(src) {
            compiled.0 += 1;
            compiled.1 += n;
            continue;
        }
        for b in constructs(src) {
            let e = blockers.entry(b).or_default();
            e.0 += 1;
            e.1 += n;
        }
    }
    println!("projects read {projects}, unreadable {failed}");
    println!(
        "expressions {total} ({} distinct); compiled {} ({} distinct)",
        sources.len(),
        compiled.1,
        compiled.0
    );
    println!("left to JavaScript, by construct (an expression counts once per construct it has):");
    let mut rows: Vec<_> = blockers.into_iter().collect();
    rows.sort_by_key(|(_, (_, occurrences))| std::cmp::Reverse(*occurrences));
    for (name, (distinct, occurrences)) in rows {
        println!("  {occurrences:6} occurrences {distinct:5} distinct  {name}");
    }
    std::process::ExitCode::SUCCESS
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect(&p, out);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("aep")) {
            out.push(p);
        }
    }
}

/// Every enabled expression's source in an imported project.
fn expressions(v: &serde_json::Value, out: &mut HashMap<String, usize>) {
    match v {
        serde_json::Value::Object(o) => {
            if let Some(serde_json::Value::Object(e)) = o.get("expression")
                && let Some(serde_json::Value::String(src)) = e.get("source")
                && e.get("enabled").and_then(|b| b.as_bool()).unwrap_or(true)
                && !src.trim().is_empty()
            {
                *out.entry(src.clone()).or_default() += 1;
            }
            o.values().for_each(|v| expressions(v, out));
        }
        serde_json::Value::Array(a) => a.iter().for_each(|v| expressions(v, out)),
        _ => {}
    }
}

/// The constructs in `src` the compiled path does not take (or may not).
fn constructs(src: &str) -> Vec<&'static str> {
    let has = |w: &str| {
        src.match_indices(w).any(|(i, _)| {
            let before = src[..i].chars().next_back();
            let after = src[i + w.len()..].chars().next();
            let word =
                |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$');
            !word(before) && !(w.chars().last().is_some_and(char::is_alphanumeric) && word(after))
        })
    };
    let mut out = Vec::new();
    for (name, words) in [
        ("function (declaration or expression)", &["function"][..]),
        ("arrow function", &["=>"]),
        ("for / while / do loop", &["for", "while", "do"]),
        ("try / catch / throw", &["try", "throw"]),
        ("let / const", &["let", "const"]),
        ("sourceRectAtTime", &["sourceRectAtTime"]),
        (
            "string methods (split, replace, indexOf, slice …)",
            &[
                ".split(",
                ".replace(",
                ".indexOf(",
                ".slice(",
                ".substr(",
                ".substring(",
                ".toUpperCase(",
                ".toLowerCase(",
                ".match(",
                ".charAt(",
                ".trim(",
            ],
        ),
        (
            "array methods (push, map, join, length …)",
            &[
                ".push(",
                ".map(",
                ".join(",
                ".concat(",
                ".filter(",
                ".forEach(",
                ".reduce(",
                ".sort(",
            ],
        ),
        ("Math functions", &["Math."]),
        ("posterizeTime", &["posterizeTime"]),
        (
            "createPath / points / path methods",
            &[
                "createPath",
                ".points(",
                "pointOnPath",
                "tangentOnPath",
                "normalOnPath",
                ".inTangents(",
                ".outTangents(",
            ],
        ),
        (
            "keys / markers (key, nearestKey, numKeys, marker)",
            &["key(", "nearestKey", "numKeys", "marker"],
        ),
        ("loopIn / loopOut", &["loopIn", "loopOut"]),
        ("comp() / footage()", &["comp(", "footage("]),
        (
            "propertyGroup / numProperties / propertyIndex",
            &["propertyGroup", "numProperties", "propertyIndex"],
        ),
        ("sampleImage", &["sampleImage"]),
        (
            "toComp / fromComp / toWorld …",
            &[
                "toComp",
                "fromComp",
                "toWorld",
                "fromWorld",
                "fromCompToSurface",
            ],
        ),
        (
            "text (sourceText, style, getStyleAt)",
            &["sourceText", ".style", "getStyleAt", "createStyle"],
        ),
        (
            "color (rgbToHsl, hslToRgb, hexToRgb)",
            &["rgbToHsl", "hslToRgb", "hexToRgb"],
        ),
        (
            "random / gaussRandom / noise",
            &["random(", "gaussRandom", "noise("],
        ),
        (
            "linear / ease interpolation",
            &["linear(", "ease(", "easeIn(", "easeOut("],
        ),
        ("regular expression literal or RegExp", &["RegExp"]),
        ("new (constructors)", &["new"]),
        ("this", &["this"]),
        ("typeof / instanceof", &["typeof", "instanceof"]),
    ] {
        if words.iter().any(|w| has(w)) {
            out.push(name);
        }
    }
    if out.is_empty() {
        out.push("other");
    }
    out
}
