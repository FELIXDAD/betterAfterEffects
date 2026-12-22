//! A manual locate establishes a directory substitution. Probe the resulting paths
//! and a bounded number of preserved suffixes; never walk a share for every item.
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use bae_model::asset::{attrs, infer_mapping, to_slash};
use bae_model::{AssetFile, PrimPath, PrimType, Stage};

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
    let mapping = old
        .as_ref()
        .filter(|f| bae_model::asset::is_absolute(&f.original))
        .and_then(|f| infer_mapping(&to_slash(Path::new(&f.original)), Path::new(&file.original)));
    let directory = PathBuf::from(&file.original);
    let mut plan = RelinkPlan {
        relinks: vec![Relink {
            path: asset.clone(),
            file,
        }],
        mapping,
        still_missing: Vec::new(),
    };
    // An explicit replacement can have the old name but different contents.
    // It establishes no relationship between the old and new directories.
    let conflicting_source = old.as_ref().is_some_and(|old| {
        let chosen = &plan.relinks[0].file;
        (view.value(attrs::SIZE).is_some() && old.size != chosen.size)
            || old.hash.is_some() && old.hash != chosen.hash
    });
    if conflicting_source {
        plan.mapping = None;
    }
    if !find_others || plan.mapping.is_none() {
        return Ok(plan);
    }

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
        if &path != asset && locator.locate_recorded(&file).is_missing() {
            files.push(Missing {
                path,
                file,
                size_known: prim.value(attrs::SIZE).is_some(),
                sequence: entry.sequence,
            });
        }
    }

    let base = locator.base_dir();
    let beside = base
        .filter(|p| p.extension().is_some_and(|s| s.eq_ignore_ascii_case("bae")))
        .and_then(Path::parent);
    let roots = [directory.parent(), project_dir, base, beside];
    let online = locator.resolver.search_many(
        files.iter().map(|source| (&source.path, &source.file)),
        &cancelled,
    );
    for source in files {
        if cancelled() {
            return Err(PackageError::Cancelled);
        }
        if online.contains(&source.path) {
            continue;
        }
        let mapped = plan
            .mapping
            .as_ref()
            .and_then(|m| m.apply(&source.file.original))
            .and_then(|candidate| source.accept(Path::new(&candidate), base, false, &cancelled));
        let unique = names[&source.file.file_name().to_ascii_lowercase()].len() == 1;
        let hit = mapped.or_else(|| {
            if unique {
                source.nearby(&roots, base, &cancelled)
            } else {
                None
            }
        });
        match hit {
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
    Ok(plan)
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
    file: AssetFile,
    size_known: bool,
    sequence: Option<SequencePattern>,
}

impl Missing {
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
        for (depth, part) in self.file.original.rsplit('/').take(5).enumerate() {
            if part.is_empty() || matches!(part, "." | "..") || part.ends_with(':') {
                break;
            }
            suffix = if depth == 0 {
                PathBuf::from(part)
            } else {
                Path::new(part).join(suffix)
            };
            if depth == 0 && !self.size_known && self.file.hash.is_none() {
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
