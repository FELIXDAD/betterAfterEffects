//! Deflates `command-schemas.txt` for `src/command/schemas.rs`.

use std::io::Write as _;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // A debug build does not read it: a change of the file must not build everything anew.
    if std::env::var("PROFILE").is_ok_and(|p| p == "release") {
        println!("cargo:rerun-if-changed=command-schemas.txt");
    }
    let text = std::fs::read("command-schemas.txt").expect("command-schemas.txt");
    let mut deflate = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    deflate.write_all(&text).expect("deflate");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    std::fs::write(
        out.join("command-schemas.bin"),
        deflate.finish().expect("deflate"),
    )
    .expect("write command-schemas.bin");
}
