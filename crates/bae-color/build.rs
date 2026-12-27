//! Packs the OpenColorIO configurations that come with BAE (`configs/`): without the
//! descriptions, which nothing shows, and deflated.

use std::io::Write as _;
use std::path::PathBuf;
use std::{env, fs};

/// The text without its `description: |` blocks and empty lines.
fn terse(text: &str) -> String {
    let mut out = String::new();
    // How far a description that is being left out is indented.
    let mut inside: Option<usize> = None;
    for line in text.lines() {
        let indent = line.len() - line.trim_start().len();
        if line.trim().is_empty() || inside.is_some_and(|at| indent > at) {
            continue;
        }
        inside = None;
        if let Some(what) = line.trim_start().strip_prefix("description:") {
            if what.trim() == "|" {
                inside = Some(indent);
            }
            continue;
        }
        out += line;
        out.push('\n');
    }
    out
}

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    println!("cargo::rerun-if-changed=configs");
    println!("cargo::rerun-if-changed=build.rs");
    for name in ["aces-1.2", "aces-1.3-cg-v1.0", "aces-1.3-studio-v1.0"] {
        let text = fs::read_to_string(format!("configs/{name}.ocio")).unwrap();
        let level = flate2::Compression::best();
        let mut packed = flate2::write::DeflateEncoder::new(Vec::new(), level);
        packed.write_all(terse(&text).as_bytes()).unwrap();
        fs::write(out.join(format!("{name}.z")), packed.finish().unwrap()).unwrap();
    }
}
