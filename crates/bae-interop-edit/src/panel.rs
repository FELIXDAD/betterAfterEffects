//! The panel in Premiere that keeps its timeline and BAE's comps together
//! (`bridges/pr/panel`), and where Adobe's programs look for it. It is signed
//! (`bridges/pr/sign.py`): Adobe's debug switch stays as it is.

use std::io;
use std::path::{Path, PathBuf};

const NAME: &str = "org.bae.premiere";

macro_rules! files {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_bytes!(concat!("../../../bridges/pr/panel/", $name)))),*]
    };
}

const FILES: &[(&str, &[u8])] = files![
    "CSXS/manifest.xml",
    "META-INF/signatures.xml",
    "app.js",
    "bae.js",
    "host.jsx",
    "index.html",
    "panel.css",
    "sync.js",
];

/// The user's folder of extensions, given their folder of application data
/// (`~/Library/Application Support`, `%APPDATA%`).
pub fn extensions_in(data: &Path) -> PathBuf {
    data.join("Adobe").join("CEP").join("extensions")
}

/// Whether the panel is in `extensions`, and is this one.
pub fn installed(extensions: &Path) -> Option<bool> {
    let folder = extensions.join(NAME);
    let same = |(name, bytes): &(&str, &[u8])| {
        std::fs::read(folder.join(name)).is_ok_and(|own| own == *bytes)
    };
    folder.is_dir().then(|| FILES.iter().all(same))
}

/// Puts the panel in `extensions`, in the place of an older one. Premiere has
/// it when it is started the next time.
pub fn install(extensions: &Path) -> io::Result<()> {
    let folder = extensions.join(NAME);
    let part = extensions.join(format!(".{NAME}.part"));
    if part.exists() {
        std::fs::remove_dir_all(&part)?;
    }
    for (name, bytes) in FILES {
        let file = part.join(name);
        std::fs::create_dir_all(file.parent().unwrap_or(&part))?;
        std::fs::write(file, bytes)?;
    }
    if folder.exists() {
        std::fs::remove_dir_all(&folder)?;
    }
    std::fs::rename(&part, &folder)
}
