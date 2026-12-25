//! Finding asset files (ARCHITECTURE §16) and batch relinking.
//!
//! [`AssetLocator`] extends `bae_model::AssetResolver` (relative → original →
//! path mappings → search by name and fingerprint → missing) with assets embedded
//! in the `.baez` the project was opened from, which win over everything else.
//!
//! [`plan_relink`]: after the user finds one missing asset, the directory change
//! it implies ([`bae_model::asset::infer_mapping`]) and the folder it was found in
//! are used to find the other missing assets too (AE, Premiere and Blender
//! behave this way). [`plan_others`]: the same when the file found has another
//! name by now.

use std::fs;
use std::path::{Path, PathBuf};

use bae_model::asset::to_slash;
use bae_model::{AssetFile, AssetResolver, PathMapping, PrimPath, Project, Resolution};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::collect::{AssetEntry, AssetKind};
use crate::container::{ASSETS_DIR, PackageReader};
use crate::error::PackageError;
use crate::sequence;

mod nearby;
pub use nearby::{plan_others, plan_relink, plan_relink_nearby, same_series};

/// How an asset file was found on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FoundVia {
    /// `file:relative` against the project's base directory.
    Relative,
    /// `file:original`.
    Original,
    /// `file:original` rewritten by a path mapping.
    Mapped,
    /// Same name and fingerprint in a search directory.
    Searched,
}

/// Where an asset's file is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssetLocation {
    /// A file on disk.
    File {
        path: PathBuf,
        via: FoundVia,
    },
    /// An entry of the `.baez` the project was opened from.
    Packaged {
        entry: String,
    },
    Missing,
}

impl AssetLocation {
    pub fn is_missing(&self) -> bool {
        matches!(self, AssetLocation::Missing)
    }

    /// The file on disk, if the asset is on disk.
    pub fn path(&self) -> Option<&Path> {
        match self {
            AssetLocation::File { path, .. } => Some(path),
            _ => None,
        }
    }

    /// Where it is, for reports: the disk path or `<package>!/<entry>`.
    pub fn describe(&self, package: Option<&Path>) -> Option<String> {
        match self {
            AssetLocation::File { path, .. } => Some(to_slash(path)),
            AssetLocation::Packaged { entry } => Some(match package {
                Some(p) => format!("{}!/{entry}", to_slash(p)),
                None => entry.clone(),
            }),
            AssetLocation::Missing => None,
        }
    }

    fn from_resolution(r: Resolution) -> Self {
        match r {
            Resolution::Relative(path) => AssetLocation::File {
                path,
                via: FoundVia::Relative,
            },
            Resolution::Original(path) => AssetLocation::File {
                path,
                via: FoundVia::Original,
            },
            Resolution::Mapped(path) => AssetLocation::File {
                path,
                via: FoundVia::Mapped,
            },
            Resolution::Searched(path) => AssetLocation::File {
                path,
                via: FoundVia::Searched,
            },
            Resolution::Missing => AssetLocation::Missing,
        }
    }
}

/// One file of an asset (a sequence has one per frame).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileSource {
    Disk(PathBuf),
    /// Entry of the source package ([`AssetLocator::package`]).
    Packaged(String),
}

impl FileSource {
    /// File name (last path segment).
    pub fn file_name(&self) -> String {
        match self {
            FileSource::Disk(p) => p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            FileSource::Packaged(e) => e.rsplit('/').next().unwrap_or(e).to_owned(),
        }
    }
}

/// `location` is a project of BAE's in one file. (An open After Effects
/// project is a file too, with nothing in it to look in.)
fn is_single_file(location: &Path) -> bool {
    use std::io::Read as _;
    let named = location
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("bae"));
    let zip = || {
        let mut start = [0; 2];
        std::fs::File::open(location)
            .and_then(|mut f| f.read_exact(&mut start))
            .is_ok_and(|()| start == *b"PK")
    };
    location.is_file() && (named || zip())
}

/// Finds asset files for one project.
#[derive(Clone, Debug, Default)]
pub struct AssetLocator {
    pub resolver: AssetResolver,
    package: Option<PackageReader>,
}

impl AssetLocator {
    /// A locator for files relative to `base_dir`, with path mappings.
    pub fn new(base_dir: Option<PathBuf>, mappings: Vec<PathMapping>) -> Self {
        AssetLocator {
            resolver: AssetResolver::new(base_dir, mappings),
            package: None,
        }
    }

    /// The locator for an open project: its base directory and path mappings,
    /// and the files embedded in it when it is a single file.
    pub fn for_project(project: &Project) -> Result<Self, PackageError> {
        Self::for_location(project.location(), project.manifest.path_mappings.clone())
    }

    /// The locator for a project at `location` (its file, or a `.bae`
    /// directory; `None` for an unsaved project).
    pub fn for_location(
        location: Option<&Path>,
        mappings: Vec<PathMapping>,
    ) -> Result<Self, PackageError> {
        let base_dir = location.and_then(bae_model::project::base_dir);
        let package = match location {
            // A `.baez` that is not there is an error: its footage is in it.
            Some(l) if is_baez(l) || is_single_file(l) => Some(PackageReader::open(l)?),
            _ => None,
        };
        Ok(AssetLocator {
            resolver: AssetResolver::new(base_dir.map(Path::to_owned), mappings),
            package,
        })
    }

    /// Also search these directories by name and fingerprint.
    pub fn with_search_dirs(mut self, dirs: impl IntoIterator<Item = PathBuf>) -> Self {
        self.resolver.search_dirs.extend(dirs);
        self
    }

    /// The project's file has another name now.
    pub fn moved_to(&mut self, location: &Path) {
        self.resolver.base_dir = bae_model::project::base_dir(location).map(Path::to_owned);
        if let Some(package) = &mut self.package {
            package.moved_to(location);
        }
    }

    /// The package the project was opened from, if any.
    pub fn package(&self) -> Option<&PackageReader> {
        self.package.as_ref()
    }

    pub fn base_dir(&self) -> Option<&Path> {
        self.resolver.base_dir.as_deref()
    }

    /// Find an asset's file.
    pub fn locate(&self, file: &AssetFile) -> AssetLocation {
        self.embedded(file)
            .unwrap_or_else(|| AssetLocation::from_resolution(self.resolver.resolve(file)))
    }

    /// Check explicit links, including package entries, without a directory walk.
    pub fn locate_recorded(&self, file: &AssetFile) -> AssetLocation {
        self.embedded(file)
            .unwrap_or_else(|| AssetLocation::from_resolution(self.resolver.resolve_recorded(file)))
    }

    fn embedded(&self, file: &AssetFile) -> Option<AssetLocation> {
        if let (Some(pkg), Some(rel)) = (&self.package, &file.relative)
            && rel.starts_with(ASSETS_DIR)
            && pkg.contains(rel)
        {
            // On the computer it was imported on nothing has to be taken out
            // of the package, as long as the file is the one that went in.
            if self.has_source(file) {
                return Some(self.locate_source(file));
            }
            return Some(AssetLocation::Packaged { entry: rel.clone() });
        }
        None
    }

    /// The file an asset was imported from is on this computer, as it was.
    pub fn has_source(&self, file: &AssetFile) -> bool {
        if file.trim_start.is_some() || !bae_model::asset::is_absolute(&file.original) {
            return false;
        }
        AssetFile::from_path(Path::new(&file.original), None, false)
            .is_ok_and(|now| now.size == file.size && now.mtime_ms == file.mtime_ms)
    }

    /// Where an asset's file is outside the package: what tells whether it
    /// changed since.
    pub fn locate_source(&self, file: &AssetFile) -> AssetLocation {
        if file.is_embedded() {
            // (Only from where it was imported.)
            let imported = AssetFile {
                relative: None,
                ..file.clone()
            };
            return AssetLocation::from_resolution(self.resolver.resolve_recorded(&imported));
        }
        AssetLocation::from_resolution(self.resolver.resolve_recorded(file))
    }

    /// Every file an asset needs at `location`: the file itself (first), with
    /// a 3D model's textures, or all frames of an image sequence.
    pub fn files(
        &self,
        asset: &AssetEntry,
        location: &AssetLocation,
    ) -> Result<Vec<FileSource>, PackageError> {
        let pattern = asset.sequence.as_ref().and_then(|s| s.pattern.as_deref());
        let is_sequence = asset.kind == AssetKind::Sequence;
        Ok(match location {
            AssetLocation::Missing => Vec::new(),
            AssetLocation::File { path, .. } if is_sequence => {
                sequence::members_on_disk(path, pattern)
                    .map_err(crate::error::io_err(path))?
                    .into_iter()
                    .map(FileSource::Disk)
                    .collect()
            }
            AssetLocation::File { path, .. } => std::iter::once(path.clone())
                .chain(crate::companions::companions(
                    path,
                    asset.pictures.as_deref(),
                ))
                .map(FileSource::Disk)
                .collect(),
            AssetLocation::Packaged { entry } if is_sequence => {
                let pkg = self
                    .package
                    .as_ref()
                    .expect("packaged location has a package");
                sequence::members_in(entry, pattern, pkg.entries().map(|e| e.name.as_str()))
                    .into_iter()
                    .map(FileSource::Packaged)
                    .collect()
            }
            AssetLocation::Packaged { entry } => {
                // A model's textures are in its folder.
                let folder = crate::container::own_folder(entry);
                let others = folder.into_iter().flat_map(|folder| {
                    let entries = self.package.iter().flat_map(PackageReader::entries);
                    entries
                        .map(|e| e.name.clone())
                        .filter(move |n| n.starts_with(&folder) && n != entry)
                });
                std::iter::once(entry.clone())
                    .chain(others)
                    .map(FileSource::Packaged)
                    .collect()
            }
        })
    }

    /// Size of a file source in bytes.
    pub fn size(&self, source: &FileSource) -> u64 {
        match source {
            FileSource::Disk(p) => fs::metadata(p).map(|m| m.len()).unwrap_or(0),
            FileSource::Packaged(e) => self
                .package
                .as_ref()
                .and_then(|p| p.entry(e))
                .map_or(0, |e| e.size),
        }
    }
}

pub(crate) fn is_baez(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(bae_model::project::BAEZ_EXTENSION))
}

/// A new file reference for an asset.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Relink {
    /// The `Asset` prim.
    pub path: PrimPath,
    /// Its new file reference.
    pub file: AssetFile,
}

/// Result of [`plan_relink`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RelinkPlan {
    /// The asset the user relinked first, then every other missing asset found
    /// through it.
    pub relinks: Vec<Relink>,
    /// The directory change the first relink implies (e.g. `Z:/` → `/Volumes/NAS/`);
    /// worth adding to the project's path mappings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mapping: Option<PathMapping>,
    /// The file is not the one the asset had (its size or contents are others,
    /// or nothing is known about them): what was read from the old one may not
    /// hold for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replaced: bool,
    /// Assets that are still missing afterwards.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub still_missing: Vec<PrimPath>,
}
