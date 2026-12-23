//! A manual locate establishes a directory substitution. Probe the resulting paths
//! and a bounded number of preserved suffixes; never walk a share for every item.
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use bae_model::asset::{attrs, infer_mapping, is_absolute, join_relative, to_slash};
use bae_model::{AssetFile, PathMapping, PrimPath, PrimType, Stage};

use super::{AssetLocator, Relink, RelinkPlan};
use crate::{AssetEntry, PackageError, SequencePattern, sequence};

/// Relink the selected reference and optionally its missing neighbours.
pub fn plan_relink(
    stage: &Stage,
    locator: &AssetLocator,
    asset: &PrimPath,
    found: &Path,
    find_others: bool,
) -> Result<RelinkPlan, PackageError> {
    plan_relink_nearby(stage, locator, asset, found, find_others, None, || false)
}

/// Also look beside an imported project (which may still be untitled in BAE).
pub fn plan_relink_nearby(
    stage: &Stage,
    locator: &AssetLocator,
    asset: &PrimPath,
    found: &Path,
    find_others: bool,
    project_dir: Option<&Path>,
    cancelled: impl Fn() -> bool,
) -> Result<RelinkPlan, PackageError> {
    if cancelled() {
        return Err(PackageError::Cancelled);
    }
    let view = stage
        .prim(asset)
        .filter(|v| v.is_a(&PrimType::ASSET))
        .ok_or_else(|| PackageError::NotAnAsset(asset.clone()))?;
    let old = AssetFile::from_prim(&view);
    let pattern = view.value("sequence:pattern").and_then(|v| v.as_str());
    let is_sequence = view.value("kind").and_then(|v| v.as_str()) == Some("sequence");
    let chosen = selected_frame(
        found,
        old.as_ref().filter(|_| is_sequence),
        pattern,
        &cancelled,
    )?;
    let mut file = AssetFile::from_path(&chosen, locator.base_dir(), false)
        .map_err(crate::error::io_err(&chosen))?;
    if old.as_ref().is_some_and(|f| f.hash.is_some()) {
        file.hash = Some(
            bae_model::asset::hash_file_cancellable(&chosen, &cancelled)
                .map_err(crate::error::io_err(&chosen))?,
        );
    }
    let base = locator.base_dir();
    let mapping = old
        .as_ref()
        .and_then(|f| directory_change(f, base, Path::new(&file.original)));
    // An explicit replacement can have the old name but different contents:
    // the folders may have nothing to do with each other.
    let size_known = view.value(attrs::SIZE).is_some();
    let other_contents = old.as_ref().is_some_and(|old| {
        (size_known && old.size != file.size) || old.hash.is_some() && old.hash != file.hash
    });
    let directory = PathBuf::from(&file.original);
    let mut plan = RelinkPlan {
        relinks: vec![Relink {
            path: asset.clone(),
            file,
        }],
        replaced: other_contents || mapping.is_none() && !size_known,
        mapping: mapping.clone().filter(|_| !other_contents),
        still_missing: Vec::new(),
    };
    if find_others {
        let chosen = Chosen {
            asset,
            directory: &directory,
            mapping,
            recorded: !plan.replaced,
        };
        chosen.find_others(stage, locator, project_dir, &cancelled, &mut plan)?;
    }
    Ok(plan)
}

/// The other missing assets when `found`, a file of another name, takes the
/// place of `asset`: the folder it is in is where the footage went, if files
/// of the recorded names and sizes are there. `relinks` has only the others.
pub fn plan_others(
    stage: &Stage,
    locator: &AssetLocator,
    asset: &PrimPath,
    found: &Path,
    project_dir: Option<&Path>,
    cancelled: impl Fn() -> bool,
) -> Result<RelinkPlan, PackageError> {
    let mut plan = RelinkPlan {
        replaced: true,
        ..RelinkPlan::default()
    };
    let old = stage.prim(asset).and_then(|v| AssetFile::from_prim(&v));
    let Some(old) = old else {
        return Ok(plan);
    };
    let found = std::path::absolute(found).map_err(crate::error::io_err(found))?;
    let directory = found.with_file_name(old.file_name());
    let chosen = Chosen {
        asset,
        directory: &directory,
        mapping: directory_change(&old, locator.base_dir(), &directory),
        recorded: false,
    };
    chosen.find_others(stage, locator, project_dir, &cancelled, &mut plan)?;
    Ok(plan)
}

/// Where the project says the file is. Footage next to a project is only
/// named from there (`../footage/a.png`) on a computer it was not imported on.
fn recorded_path(file: &AssetFile, base: Option<&Path>) -> String {
    if is_absolute(&file.original) {
        return to_slash(Path::new(&file.original));
    }
    let relative = file.relative.as_deref().filter(|_| !file.is_embedded());
    match (base, relative) {
        (Some(base), Some(relative)) => to_slash(&join_relative(base, relative)),
        _ => file.file_name().to_owned(),
    }
}

fn directory_change(old: &AssetFile, base: Option<&Path>, now: &Path) -> Option<PathMapping> {
    let was = recorded_path(old, base);
    infer_mapping(&was, now).filter(|_| is_absolute(&was))
}

/// The file the user chose for a missing asset.
struct Chosen<'a> {
    asset: &'a PrimPath,
    /// Where it is, under the name the project has for it.
    directory: &'a Path,
    mapping: Option<PathMapping>,
    /// It is the file the project had. If not, only files of the recorded
    /// name and size are the others.
    recorded: bool,
}

impl Chosen<'_> {
    fn find_others(
        &self,
        stage: &Stage,
        locator: &AssetLocator,
        project_dir: Option<&Path>,
        cancelled: &impl Fn() -> bool,
        plan: &mut RelinkPlan,
    ) -> Result<(), PackageError> {
        let base = locator.base_dir();
        let mut files = Vec::new();
        let mut names = HashMap::<String, HashSet<String>>::new();
        for path in stage.traverse() {
            if cancelled() {
                return Err(PackageError::Cancelled);
            }
            let Some(prim) = stage.prim(&path).filter(|v| v.is_a(&PrimType::ASSET)) else {
                continue;
            };
            let entry = AssetEntry::from_prim(&prim);
            let Some(mut file) = entry.file else { continue };
            file.original = to_slash(Path::new(&file.original));
            names
                .entry(file.file_name().to_ascii_lowercase())
                .or_default()
                .insert(file.original.clone());
            if &path != self.asset && locator.locate_recorded(&file).is_missing() {
                files.push(Missing {
                    path,
                    was: recorded_path(&file, base),
                    file,
                    size_known: prim.value(attrs::SIZE).is_some(),
                    sequence: entry.sequence,
                });
            }
        }

        let beside = base
            .filter(|p| p.extension().is_some_and(|s| s.eq_ignore_ascii_case("bae")))
            .and_then(Path::parent);
        let folder = self.directory.parent();
        let roots = [folder, project_dir, base, beside];
        let online = locator.resolver.search_many(
            files.iter().map(|source| (&source.path, &source.file)),
            cancelled,
        );
        let unique =
            |source: &Missing| names[&source.file.file_name().to_ascii_lowercase()].len() == 1;
        let mut left = Vec::new();
        for source in files {
            if cancelled() {
                return Err(PackageError::Cancelled);
            }
            if online.contains(&source.path) {
                continue;
            }
            if !self.recorded && !source.has_fingerprint() {
                plan.still_missing.push(source.path);
                continue;
            }
            let mapped = self
                .mapping
                .as_ref()
                .and_then(|m| m.apply(&source.was))
                .and_then(|candidate| source.accept(Path::new(&candidate), base, false, cancelled));
            let hit = mapped.or_else(|| {
                if unique(&source) {
                    source.nearby(&roots, base, cancelled)
                } else {
                    None
                }
            });
            match hit {
                Some(file) => plan.relinks.push(Relink {
                    path: source.path,
                    file,
                }),
                None => left.push(source),
            }
        }

        // Sorted into other folders, or by a project that only knows names.
        let sought = left.iter().filter(|source| source.has_fingerprint());
        let under = folder.map(|folder| {
            let files = sought.map(|source| (&source.path, &source.file));
            locator.resolver.search_under(folder, files, cancelled)
        });
        let mut under = under.unwrap_or_default();
        for source in left {
            let candidates = under.remove(&source.path).unwrap_or_default();
            let mut found: Vec<AssetFile> = candidates
                .iter()
                .filter_map(|path| source.accept(path, base, false, cancelled))
                .collect();
            if found.len() > 1 || !unique(&source) {
                // Of several, the one that was not touched since.
                let time = source.file.mtime_ms;
                found.retain(|file| time.is_some() && file.mtime_ms == time);
            }
            match found.pop().filter(|_| found.is_empty()) {
                Some(file) => plan.relinks.push(Relink {
                    path: source.path,
                    file,
                }),
                None => plan.still_missing.push(source.path),
            }
        }
        if cancelled() {
            return Err(PackageError::Cancelled);
        }
        Ok(())
    }
}

fn selected_frame(
    found: &Path,
    old: Option<&AssetFile>,
    pattern: Option<&str>,
    cancelled: &impl Fn() -> bool,
) -> Result<PathBuf, PackageError> {
    let meta = fs::metadata(found).map_err(crate::error::io_err(found))?;
    if !meta.is_file() {
        return Err(crate::error::io_err(found)(
            std::io::ErrorKind::InvalidInput.into(),
        ));
    }
    let mut chosen = found.to_owned();
    if let Some(old) = old {
        let stored = to_slash(Path::new(&old.original));
        let name = stored.rsplit('/').next().unwrap_or_default();
        if found
            .file_name()
            .is_some_and(|s| !s.eq_ignore_ascii_case(name))
        {
            // Selecting frame 1002 still locates the saved reference frame 1001.
            if !same_series(name, found, pattern) {
                return Err(PackageError::Unsupported(
                    "Choose a frame from the original image sequence.".into(),
                ));
            }
            chosen.set_file_name(name);
        }
        if !chosen.is_file() || !has_other_frame(&chosen, pattern, cancelled) {
            return Err(PackageError::Unsupported(
                "Could not locate the image sequence.".into(),
            ));
        }
    }
    Ok(chosen)
}

struct Missing {
    path: PrimPath,
    /// Where it was ([`recorded_path`]).
    was: String,
    file: AssetFile,
    size_known: bool,
    sequence: Option<SequencePattern>,
}

impl Missing {
    fn has_fingerprint(&self) -> bool {
        self.size_known || self.file.hash.is_some()
    }

    fn accept(
        &self,
        path: &Path,
        base: Option<&Path>,
        basename_only: bool,
        cancelled: &impl Fn() -> bool,
    ) -> Option<AssetFile> {
        if self.file.trim_start.is_some() || !path.is_file() {
            return None;
        }
        let mut file = AssetFile::from_path(path, base, false).ok()?;
        if self.size_known && file.size != self.file.size {
            return None;
        }
        if let Some(hash) = &self.file.hash {
            file.hash = Some(bae_model::asset::hash_file_cancellable(path, cancelled).ok()?);
            if file.hash.as_ref() != Some(hash) {
                return None;
            }
        } else if basename_only
            && (!self.size_known
                || self.file.mtime_ms.is_none()
                || self.file.mtime_ms != file.mtime_ms)
        {
            return None;
        }
        if let Some(sequence) = &self.sequence
            && !has_other_frame(path, sequence.pattern.as_deref(), cancelled)
        {
            return None;
        }
        Some(file)
    }

    /// Only probe exact trailing components under these roots. With no recorded
    /// fingerprint (common in AEPs), at least one directory must match as well.
    fn nearby(
        &self,
        roots: &[Option<&Path>],
        base: Option<&Path>,
        cancelled: &impl Fn() -> bool,
    ) -> Option<AssetFile> {
        let mut seen = HashSet::new();
        let mut hit: Option<AssetFile> = None;
        let mut suffix = PathBuf::new();
        for (depth, part) in self.was.rsplit('/').take(5).enumerate() {
            if part.is_empty() || matches!(part, "." | "..") || part.ends_with(':') {
                break;
            }
            suffix = if depth == 0 {
                PathBuf::from(part)
            } else {
                Path::new(part).join(suffix)
            };
            if depth == 0 && !self.has_fingerprint() {
                continue;
            }
            for root in roots.iter().flatten() {
                if cancelled() {
                    return None;
                }
                let candidate = root.join(&suffix);
                if !seen.insert(candidate.clone()) {
                    continue;
                }
                if let Some(file) = self.accept(&candidate, base, depth == 0, cancelled) {
                    if hit
                        .as_ref()
                        .is_some_and(|prev| prev.original != file.original)
                    {
                        return None;
                    }
                    hit = Some(file);
                }
            }
        }
        hit
    }
}

/// Whether a picker selection belongs to the saved numbered or alphabetical sequence.
pub fn same_series(reference: &str, candidate: &Path, pattern: Option<&str>) -> bool {
    let Some(name) = candidate.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    if let Some(ext) = pattern.and_then(|p| p.strip_prefix("*.")) {
        return !name.starts_with('.')
            && candidate
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(ext));
    }
    sequence::parse(reference)
        .zip(sequence::parse(name))
        .is_some_and(|(a, b)| a.same_sequence(&b))
}

fn has_other_frame(file: &Path, pattern: Option<&str>, cancelled: &impl Fn() -> bool) -> bool {
    let Some(name) = file.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let Some(entries) = file.parent().and_then(|d| fs::read_dir(d).ok()) else {
        return false;
    };
    for entry in entries.take(5000).flatten() {
        if cancelled() {
            return false;
        }
        if entry.file_name() != file.file_name().unwrap()
            && same_series(name, &entry.path(), pattern)
            && entry.path().is_file()
        {
            return true;
        }
    }
    false
}
