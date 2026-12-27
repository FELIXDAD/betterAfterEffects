//! Making deltas: for the release tool and the tests.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};
use zip::write::SimpleFileOptions;

use crate::{Delta, Entry, How, LIST};

/// Smaller files go in as they are.
const WORTH_A_PATCH: usize = 4096;

/// Every file below `root`, by its path with `/`.
fn files(root: &Path) -> io::Result<BTreeMap<String, PathBuf>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder)? {
            let path = entry?.path();
            // (A link would be another file on the way back.)
            if path.is_symlink() {
                let what = format!("{} is a link", path.display());
                return Err(io::Error::new(io::ErrorKind::Unsupported, what));
            }
            if path.is_dir() {
                folders.push(path);
            } else if let Ok(name) = path.strip_prefix(root) {
                found.insert(name.to_string_lossy().replace('\\', "/"), path);
            }
        }
    }
    Ok(found)
}

/// Writes the delta that makes of the version `from` in the folder `old` the version `to` in
/// `new`, as the zip `out`.
pub fn make((from, old): (&str, &Path), (to, new): (&str, &Path), out: &Path) -> io::Result<Delta> {
    let old = files(old)?;
    let mut zip = zip::ZipWriter::new(File::create(out)?);
    // (A new one: the date of a file is not the version's.)
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(9))
        .last_modified_time(zip::DateTime::default());
    let mut list = Vec::new();
    for (path, file) in files(new)? {
        let bytes = std::fs::read(&file)?;
        let before = old.get(&path).map(std::fs::read).transpose()?;
        let how = match &before {
            Some(before) if *before == bytes => How::Same,
            Some(_) if bytes.len() >= WORTH_A_PATCH => How::Patch,
            _ => How::New,
        };
        match (how, &before) {
            (How::Patch, Some(before)) => {
                zip.start_file(format!("patch/{path}"), options)?;
                bsdiff::diff(before, &bytes, &mut zip)?;
            }
            (How::New, _) => {
                zip.start_file(format!("new/{path}"), options)?;
                zip.write_all(&bytes)?;
            }
            _ => {}
        }
        #[cfg(unix)]
        let runs = {
            use std::os::unix::fs::PermissionsExt as _;
            file.metadata()?.permissions().mode() & 0o100 != 0
        };
        #[cfg(not(unix))]
        let runs = false;
        let hash = Sha256::digest(&bytes);
        list.push(Entry {
            path,
            how,
            sha256: hash.iter().map(|b| format!("{b:02x}")).collect(),
            size: bytes.len() as u64,
            runs,
        });
    }
    let delta = Delta {
        from: from.to_owned(),
        to: to.to_owned(),
        files: list,
    };
    zip.start_file(LIST, options)?;
    zip.write_all(&serde_json::to_vec(&delta)?)?;
    zip.finish()?.sync_all()?;
    Ok(delta)
}
