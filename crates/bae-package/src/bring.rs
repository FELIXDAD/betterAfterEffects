//! Copying footage that is somewhere on this computer into a folder everybody
//! who has the project can see.

use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use bae_model::{AssetFile, PrimPath, PrimType, Stage};

use crate::PackageError;
use crate::collect::{AssetEntry, AssetKind};
use crate::container::ASSETS_DIR;
use crate::error::io_err;
use crate::pack::{Names, sanitize};
use crate::resolve::{AssetLocator, FileSource, Relink};

/// Copies the files of `items` into `folder` (made if need be): a sequence and
/// a model with its textures into one of their own there. A file that is
/// there already is left as it is: one of the same name gets another, the
/// same file (its size and its time) is used. Returns the references to the
/// copies. When it stops half way, or fails, nothing of it stays.
/// `progress`: bytes copied, of how many.
pub fn copy_into(
    stage: &Stage,
    locator: &AssetLocator,
    items: &[PrimPath],
    folder: &Path,
    progress: &dyn Fn(u64, u64),
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<Relink>, PackageError> {
    fs::create_dir_all(folder).map_err(io_err(folder))?;
    let there = fs::read_dir(folder).map_err(io_err(folder))?;
    let there: Vec<String> = there
        .flatten()
        .map(|e| format!("{ASSETS_DIR}{}", e.file_name().to_string_lossy()))
        .collect();
    let mut names = Names::default();
    names.reserve(&there);

    let mut plan = Vec::new();
    let mut relinks = Vec::new();
    for item in items {
        let asset = stage.prim(item).filter(|v| v.is_a(&PrimType::ASSET));
        let asset = asset.ok_or_else(|| PackageError::NotAnAsset(item.clone()))?;
        let asset = AssetEntry::from_prim(&asset);
        let Some(file) = &asset.file else { continue };
        let location = locator.locate_recorded(file);
        let Some(path) = location.path().map(Path::to_owned) else {
            continue;
        };
        let sources: Vec<PathBuf> = locator
            .files(&asset, &location)?
            .into_iter()
            .filter_map(|source| match source {
                FileSource::Disk(path) => Some(path),
                FileSource::Packaged(_) => None,
            })
            .collect();
        let main = path.file_name().unwrap_or_default().to_string_lossy();
        let own = |name: &str| folder.join(name.strip_prefix(ASSETS_DIR).unwrap_or(name));
        let copy = if asset.kind == AssetKind::Sequence || sources.len() > 1 {
            let disk: Vec<_> = sources.iter().cloned().map(FileSource::Disk).collect();
            let placed = names.place_folder(&main, &disk);
            let inside = placed[0].0.rsplit_once('/').map_or("", |(f, _)| f);
            let inside = own(inside);
            for (source, (name, fresh)) in sources.into_iter().zip(placed) {
                if fresh {
                    plan.push((source, own(&name)));
                }
            }
            inside.join(sanitize(&main))
        } else if let Some(same) = Some(folder.join(&*main)).filter(|p| same_file(&path, p)) {
            same
        } else {
            let (name, fresh) = names.place_file(&FileSource::Disk(path.clone()));
            if fresh {
                plan.push((path.clone(), own(&name)));
            }
            own(&name)
        };
        relinks.push((item.clone(), file.clone(), copy));
    }

    let size = |path: &Path| fs::metadata(path).map_or(0, |m| m.len());
    let total = plan.iter().map(|(source, _)| size(source)).sum();
    let mut made = Made::default();
    let mut done = 0;
    for (source, target) in &plan {
        let inside = target.ancestors().skip(1).take_while(|dir| *dir != folder);
        let inside: Vec<&Path> = inside.filter(|dir| !dir.exists()).collect();
        for dir in inside.into_iter().rev() {
            fs::create_dir(dir).map_err(io_err(dir))?;
            made.folders.push(dir.to_owned());
        }
        copy(source, target, &mut made, &mut |bytes| {
            done += bytes;
            progress(done, total);
            !cancelled()
        })?;
    }
    let mut out = Vec::new();
    for (path, old, copy) in relinks {
        let mut file = AssetFile::from_path(&copy, None, false).map_err(io_err(&copy))?;
        file.hash.clone_from(&old.hash);
        file.trim_start = old.trim_start;
        out.push(Relink { path, file });
    }
    made.keep();
    Ok(out)
}

/// What was written so far: taken away again unless all of it is.
#[derive(Default)]
struct Made {
    files: Vec<PathBuf>,
    folders: Vec<PathBuf>,
}

impl Made {
    fn keep(mut self) {
        self.files.clear();
        self.folders.clear();
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        for file in &self.files {
            let _ = fs::remove_file(file);
        }
        for folder in self.folders.iter().rev() {
            let _ = fs::remove_dir(folder);
        }
    }
}

/// `source` to `target`, which must not be there, with its time.
fn copy(
    source: &Path,
    target: &Path,
    made: &mut Made,
    more: &mut dyn FnMut(u64) -> bool,
) -> Result<(), PackageError> {
    let mut from = fs::File::open(source).map_err(io_err(source))?;
    let new = fs::File::options()
        .write(true)
        .create_new(true)
        .open(target);
    let mut to = new.map_err(io_err(target))?;
    made.files.push(target.to_owned());
    let mut buffer = vec![0; 1 << 20];
    loop {
        let n = from.read(&mut buffer).map_err(io_err(source))?;
        if !more(n as u64) {
            return Err(PackageError::Cancelled);
        }
        if n == 0 {
            break;
        }
        to.write_all(&buffer[..n]).map_err(io_err(target))?;
    }
    if let Ok(time) = from.metadata().and_then(|m| m.modified()) {
        // (Not every share takes it; the reference has the copy's own.)
        let _ = to.set_modified(time);
    }
    to.sync_all().map_err(io_err(target))
}

fn same_file(a: &Path, b: &Path) -> bool {
    let known = |path: &Path| {
        let meta = fs::metadata(path).ok().filter(fs::Metadata::is_file)?;
        Some((meta.len(), meta.modified().ok()?))
    };
    known(a).is_some_and(|a| known(b) == Some(a))
}
