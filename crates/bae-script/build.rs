//! The AE object model scripts run in QuickJS (`HOST_JS`).
//! Deflated into `$OUT_DIR` (the executable keeps them compressed; they are
//! inflated once at run time). 2026-12-20 size cleanup.

use std::io::Write;
use std::path::PathBuf;

/// Output file and the sources joined into it (with a newline between them).
const SCRIPTS: &[(&str, &[&str])] = &[(
    "host.js.deflate",
    &[
        "src/prelude.js",
        "src/scriptui.js",
        "src/project_services.js",
        "src/property_data.js",
        "src/fonts.js",
        "src/text_ranges.js",
        "src/essential.js",
        "src/members.js",
    ],
)];

fn main() {
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    for (name, sources) in SCRIPTS {
        let mut text = Vec::new();
        for (i, source) in sources.iter().enumerate() {
            println!("cargo:rerun-if-changed={source}");
            if i > 0 {
                text.push(b'\n');
            }
            text.extend(std::fs::read(source).expect("read script"));
        }
        // Stored, not compressed: the whole program is packed afterwards, and packs this better.
        let mut deflate =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::none());
        deflate.write_all(&text).expect("deflate");
        std::fs::write(out.join(name), deflate.finish().expect("deflate")).expect("write");
    }
}
