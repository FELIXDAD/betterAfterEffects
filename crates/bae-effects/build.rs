//! Generate the typed control tables for the shipped simulation effects, and pack the
//! effect packages (`src/packed.rs`).
use serde_json::Value;
use std::{
    collections::HashMap,
    env,
    fmt::Write as _,
    fs,
    io::Write as _,
    path::{Path, PathBuf},
};

fn checkbox(effect: &str, id: u32) -> bool {
    matches!(
        (effect, id),
        ("CC Particle World", 49 | 51 | 52 | 53 | 55 | 60 | 61 | 92)
            | ("CC Particle Systems II", 29)
            | ("CSRainfall", 16)
            | ("CSSnowfall", 15 | 26)
            | ("APC Shatter", 22 | 96 | 144)
            | ("APC CardDanceCam", 90)
            | ("CC Hair", 4)
            | ("APC Foam", 12)
            | ("APC Wave World", 92)
    )
}

/// AE's English names and popup options of every Effect menu parameter, by
/// effect matchName and parameter id (English AE 26.2).
type English = HashMap<(String, u32), (String, Vec<String>)>;

fn english_reference(path: &str) -> English {
    let mut out = English::new();
    for line in fs::read_to_string(path).unwrap().lines() {
        let effect: Value = serde_json::from_str(line).unwrap();
        let name = effect["matchName"].as_str().unwrap();
        for p in effect["properties"].as_array().unwrap() {
            let Some(id) = p["matchName"]
                .as_str()
                .and_then(|m| m.strip_prefix(name)?.strip_prefix('-')?.parse::<u32>().ok())
            else {
                continue;
            };
            let options = p["dropdownOptions"]
                .as_array()
                .map(|o| o.iter().map(|v| v.as_str().unwrap().to_owned()).collect())
                .unwrap_or_default();
            out.insert(
                (name.to_owned(), id),
                (p["name"].as_str().unwrap().to_owned(), options),
            );
        }
    }
    out
}

fn control(
    effect: &str,
    id: u32,
    p: &Value,
    english: &HashMap<&str, &str>,
    english_options: &[String],
) -> String {
    let v = &p["defaultValue"];
    let n = v.as_f64().unwrap_or_default();
    match p["propertyValueType"].as_str().unwrap() {
        "NO_VALUE" if p["name"] == "" => "GroupEnd".into(),
        "NO_VALUE" => "GroupStart".into(),
        "MASK_INDEX" => "Mask".into(),
        "LAYER_INDEX" => "Layer".into(),
        "COLOR" => format!(
            "Color({:?})",
            serde_json::from_value::<[f64; 4]>(v.clone()).unwrap()
        ),
        "TwoD_SPATIAL" => format!(
            "Point({:?})",
            serde_json::from_value::<[f64; 2]>(v.clone()).unwrap()
        ),
        _ if p["dropdownOptions"].is_array() => {
            let options = p["dropdownOptions"]
                .as_array()
                .unwrap()
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    let zh = item.as_str().unwrap();
                    let en = english_options
                        .get(i)
                        .map(String::as_str)
                        .or_else(|| english.get(zh).copied())
                        .unwrap_or(zh);
                    (en, zh)
                })
                .collect::<Vec<_>>();
            format!("Popup({}, &{options:?})", n as i64)
        }
        _ if checkbox(effect, id) => format!("Checkbox({})", n != 0.),
        _ if p["unitsText"] == "度" && p["minValue"].is_null() => format!("Angle({n:?})"),
        _ => {
            let min = p["minValue"].as_f64().unwrap_or(-1_000_000.);
            let max = p["maxValue"].as_f64().unwrap_or(1_000_000.);
            let unit = match p["unitsText"].as_str() {
                Some("度") => "degrees",
                Some("像素") => "pixels",
                Some("百分比") if matches!(effect, "CC PS Classic" | "CC PS LE Classic") => {
                    "percent"
                }
                _ => "none",
            };
            format!("Slider({n:?}, {min:?}, {max:?}, {unit:?})")
        }
    }
}

#[allow(dead_code, unused_macros)]
#[path = "../bae-gpu/src/wgsl_text.rs"]
mod wgsl_text;

/// The files below `dir`, sorted.
fn files(dir: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<_> = (fs::read_dir(dir).unwrap())
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    let below = |path: PathBuf| match path.is_dir() {
        true => files(&path),
        false => vec![path],
    };
    entries.into_iter().flat_map(below).collect()
}

/// `src/packed.rs` reads it.
fn pack() -> Vec<u8> {
    let mut all = Vec::new();
    let mut add = |name: &str, content: &[u8]| {
        for part in [name.as_bytes(), content] {
            all.extend((part.len() as u32).to_le_bytes());
            all.extend(part);
        }
    };
    println!("cargo:rerun-if-changed=packages");
    println!("cargo:rerun-if-changed=../bae-gpu/src/wgsl_text.rs");
    let packages = Path::new("packages");
    for path in files(packages) {
        // (Git may have given the texts carriage returns.)
        let text = fs::read_to_string(&path).unwrap().replace('\r', "");
        let name: Vec<_> = (path.strip_prefix(packages).unwrap().iter())
            .map(|part| part.to_str().unwrap())
            .collect();
        match path.extension().is_some_and(|e| e == "wgsl") {
            true => add(&name.join("/"), wgsl_text::minify_text(&text).as_bytes()),
            false => add(&name.join("/"), text.as_bytes()),
        }
    }
    for table in ["secondary.bin", "vibrance.bin"] {
        let path = format!("src/effects/color/lumetri/{table}");
        println!("cargo:rerun-if-changed={path}");
        add(table, &fs::read(path).unwrap());
    }
    let mut deflate = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    deflate.write_all(&all).unwrap();
    deflate.finish().unwrap()
}

fn main() {
    let directory = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(directory.join("packed.deflate"), pack()).unwrap();
    let paths = [
        "../../docs/reference/ae/effects/simulation.json",
        "../../docs/reference/ae/effects/obsolete-hidden.json",
    ];
    let references = paths.map(|path| {
        println!("cargo:rerun-if-changed={path}");
        serde_json::from_slice::<Value>(&fs::read(path).unwrap()).unwrap()
    });
    let english_path = "../../docs/reference/ae/effects-26.2-mac.jsonl";
    println!("cargo:rerun-if-changed={english_path}");
    let english = english_reference(english_path);
    // Chinese to English for what the English export lacks (the hidden
    // obsolete CC PS effects).
    let names = ["names.tsv", "options.tsv"].map(|file| {
        let path = format!("src/categories/simulation/particles/{file}");
        println!("cargo:rerun-if-changed={path}");
        fs::read_to_string(path).unwrap()
    });
    let [control_names, option_names] = names.each_ref().map(|table| {
        table
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .collect::<HashMap<_, _>>()
    });
    for effect in references
        .iter()
        .flat_map(|r| r["effects"].as_array().unwrap())
    {
        let name = effect["matchName"].as_str().unwrap();
        if !matches!(
            name,
            "CC PS Classic"
                | "CC PS LE Classic"
                | "CC Particle World"
                | "CC Particle Systems II"
                | "CSRainfall"
                | "CSSnowfall"
                | "CC Bubbles"
                | "CC Drizzle"
                | "CC Star Burst"
                | "CC Scatterize"
                | "CC Pixel Polly"
                | "APC Shatter"
                | "APC CardDanceCam"
                | "ADBE Playgnd"
                | "CC Ball Action"
                | "CC Mr. Mercury"
                | "CC Hair"
                | "APC Foam"
                | "APC Wave World"
                | "APC Caustics"
        ) {
            continue;
        }
        let mut slots = String::new();
        let mut slot = 0;
        let mut rows = String::from("&[\n");
        for p in effect["properties"].as_array().unwrap() {
            let Some(id) = p["matchName"]
                .as_str()
                .and_then(|m| m.strip_prefix(name))
                .and_then(|m| m.strip_prefix('-'))
                .and_then(|m| m.parse::<u32>().ok())
            else {
                continue;
            };
            if name == "ADBE Playgnd" {
                writeln!(slots, "const P{id}:u32={slot}u;").unwrap();
                slot += 1;
            }
            let zh = p["name"].as_str().unwrap();
            let ae = english.get(&(name.to_owned(), id));
            let en = ae
                .map(|(en, _)| en.as_str())
                .or_else(|| control_names.get(zh).copied())
                .unwrap_or(zh);
            let kind = control(name, id, p, &option_names, ae.map_or(&[], |(_, o)| o));
            let varies = p["canVaryOverTime"].as_bool().unwrap();
            writeln!(rows, "Control {{ id: {id}, en: {en:?}, zh: {zh:?}, kind: ControlKind::{kind}, varies: {varies} }},").unwrap();
        }
        if name == "ADBE Playgnd" {
            fs::write(directory.join("playground_slots.wgsl"), slots).unwrap();
        }
        rows.push_str("]\n");
        fs::write(directory.join(format!("{name}.rs")), rows).unwrap();
    }
}
