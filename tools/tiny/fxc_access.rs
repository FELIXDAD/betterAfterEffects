//! Test-only latency harness for the same keys and bytecode as the release ZIP.
use bae_fxc::{Trial, pack};
use std::path::Path;
use std::time::Instant;

fn main() {
    let records = Path::new("trial/base/shaders/fxc/v1");
    if let Some(path) = std::env::args_os().nth(1) {
        std::fs::write(path, pack(records).unwrap()).unwrap();
        return;
    }
    let path = Path::new("trial/test/shaders.fxc");
    let mut rows = Vec::new();
    for entry in std::fs::read_dir(records).unwrap() {
        let file = entry.unwrap().path();
        if file.extension().is_some_and(|s| s == "dxbc") {
            let name = file.file_stem().unwrap().to_str().unwrap();
            let key = blake3::Hash::from_hex(name).unwrap();
            rows.push((key, std::fs::read(file).unwrap()));
        }
    }
    rows.sort_by_key(|(key, _)| *key.as_bytes());
    assert!(!rows.is_empty());
    let mut marks = vec![];
    let start = Instant::now();
    let reader = Trial::open(path).unwrap();
    let opened = start.elapsed();
    let mut total = opened;
    for (i, (key, record)) in rows.iter().enumerate() {
        let start = Instant::now();
        let value = reader.get(key).unwrap();
        total += start.elapsed();
        if [0, 15, 63, 255, rows.len() - 1].contains(&i) {
            marks.push((i + 1, total.as_micros()));
        }
        assert_eq!(value[0..], record[32..]);
    }
    println!(
        "FXC_ACCESS_US {} {} {:?}",
        std::env::var("TINY_FXC").unwrap(),
        opened.as_micros(),
        marks
    );
}
