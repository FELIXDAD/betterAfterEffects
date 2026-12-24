//! For build scripts (`#[path = "../bae-gpu/build_pack.rs"] mod build_pack;`): packs files for
//! `wgsl_pack::Pack`. The crate needs `flate2` among its build dependencies.
use std::{
    fs,
    io::Write as _,
    path::{Path, PathBuf},
};

#[path = "src/wgsl_text.rs"]
#[allow(dead_code)]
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

/// Each file as the length of its name, the name, its length and what is in it.
#[derive(Default)]
pub struct Files(Vec<u8>);

impl Files {
    pub fn add(&mut self, name: &str, content: &[u8]) {
        for part in [name.as_bytes(), content] {
            self.0.extend((part.len() as u32).to_le_bytes());
            self.0.extend(part);
        }
    }

    /// The texts below `dir` that `keep` wants, by their path in it. WGSL goes without what
    /// no token needs.
    pub fn add_texts(&mut self, dir: &str, keep: impl Fn(&Path) -> bool) {
        println!("cargo:rerun-if-changed={dir}");
        for path in files(Path::new(dir)).into_iter().filter(|path| keep(path)) {
            // (Git may have given the texts carriage returns.)
            let text = fs::read_to_string(&path).unwrap().replace('\r', "");
            let name: Vec<_> = (path.strip_prefix(dir).unwrap().iter())
                .map(|part| part.to_str().unwrap())
                .collect();
            match is_wgsl(&path) {
                true => self.add(&name.join("/"), wgsl_text::minify_text(&text).as_bytes()),
                false => self.add(&name.join("/"), text.as_bytes()),
            }
        }
    }

    /// `file` in the crate's output directory.
    pub fn write(self, file: &str) {
        println!("cargo:rerun-if-changed=../bae-gpu/build_pack.rs");
        println!("cargo:rerun-if-changed=../bae-gpu/src/wgsl_text.rs");
        let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join(file);
        let best = flate2::Compression::best();
        let mut deflate = flate2::write::DeflateEncoder::new(fs::File::create(out).unwrap(), best);
        deflate.write_all(&self.0).unwrap();
        deflate.finish().unwrap();
    }
}

pub fn is_wgsl(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "wgsl")
}
