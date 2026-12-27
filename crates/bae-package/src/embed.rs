//! What a save does about footage. A project that carries its footage
//! (`.baez`) takes in every file its assets name and the fonts its text uses,
//! unless they are in it already; the assets then name the copies
//! (`file:relative = assets/…`), which every computer finds, and no folder of
//! this one. A `.bae` saved somewhere else says where its footage is from
//! there.
//!
//! In steps around the open project: [`Footage::of`] is what it shows;
//! [`Footage::prepare`] looks for the files, on any thread;
//! [`Preparation::apply`] changes the project, and
//! [`Preparation::into_contents`] gives what is to be written the files.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use bae_model::asset::{Place, attrs, is_absolute, join_relative, shown, to_slash};
use bae_model::{
    AssetFile, AuthorId, BaezAsset, PathMapping, PrimPath, Project, ProjectContents, ProjectError,
    Stage, WriteJob,
};

use crate::collect::{AssetEntry, AssetKind, CollectOptions, Inventory, collect};
use crate::commands::{write_asset_file, write_stored_file};
use crate::container::ASSETS_DIR;
use crate::error::PackageError;
use crate::fonts::{FONTS_DIR, FontFinder};
use crate::pack::{Names, PackSource, Plan, sanitize};
use crate::report::FontStatus;
use crate::resolve::{AssetLocator, FileSource, is_baez};

/// What is not in the project's file after a save.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct LeftOut {
    /// Footage whose file is not found: its name and where it was.
    pub missing: Vec<(String, String)>,
    /// Fonts that are not installed here.
    pub missing_fonts: Vec<String>,
    /// Fonts whose license does not allow it, and the operating system's.
    pub fonts: Vec<String>,
    /// Other projects this one refers to.
    pub projects: Vec<String>,
}

impl LeftOut {
    pub fn is_empty(&self) -> bool {
        self == &LeftOut::default()
    }
}

/// The footage in a project's file that the project shows, by entry: what the
/// assets said when it was opened or saved last. A save drops the ones nothing
/// shows any more ([`Footage::prepare`]).
pub type Carried = BTreeMap<String, AssetFile>;

/// The footage `stage` shows from the project's file.
pub fn carried(stage: &Stage) -> Carried {
    references(stage)
        .filter(|(_, file)| file.is_embedded())
        .filter_map(|(_, file)| Some((file.relative.clone()?, file)))
        .collect()
}

/// The footage `stage` shows that is not in the project's file, by where it
/// was imported from on this computer (what others imported on theirs goes in
/// from there). By name, no disk access.
pub fn outside(stage: &Stage) -> HashSet<String> {
    references(stage)
        .filter(|(_, file)| !file.is_embedded() && is_absolute(&file.original))
        .map(|(_, file)| file.original)
        .collect()
}

/// Everything in `stage` that names a file.
fn references(stage: &Stage) -> impl Iterator<Item = (PrimPath, AssetFile)> {
    let assets = stage.prims_with(attrs::ORIGINAL);
    assets.into_iter().filter_map(|path| {
        let file = AssetFile::from_prim(&stage.prim(&path)?)?;
        (!file.original.is_empty()).then_some((path, file))
    })
}

/// A reference that changes with a save.
#[derive(Clone, Debug)]
struct Change {
    path: PrimPath,
    was: AssetFile,
    /// As it is stored.
    now: AssetFile,
}

/// What a save does first ([`Footage::prepare`]).
#[derive(Clone, Debug, Default)]
pub struct Preparation {
    files: Vec<BaezAsset>,
    changes: Vec<Change>,
    /// Copies nothing shows any more.
    forget: Vec<String>,
    /// All of the footage is in the file: where a team's folders are helps
    /// nobody to find any.
    complete: bool,
    pub left_out: LeftOut,
}

impl Preparation {
    /// The project itself changes.
    pub fn edits(&self) -> bool {
        !self.changes.is_empty()
    }

    /// How much there is to copy.
    pub fn bytes(&self) -> u64 {
        let size = |f: &BaezAsset| std::fs::metadata(&f.source).map_or(0, |m| m.len());
        self.files.iter().map(size).sum()
    }

    /// The assets name the files as the saved project has them. An asset
    /// changed since [`Footage::of`] keeps what it says: its turn is the next
    /// save. Not a step of anybody's to undo.
    pub fn apply(&self, stage: &mut Stage) -> Result<(), PackageError> {
        let current = |c: &&Change| {
            let prim = stage.prim(&c.path);
            prim.and_then(|p| AssetFile::from_prim(&p)).as_ref() == Some(&c.was)
        };
        let changes: Vec<Change> = self.changes.iter().filter(current).cloned().collect();
        if changes.is_empty() {
            return Ok(());
        }
        stage.transact(&AuthorId::system(), "Save Footage in Project", |tx| {
            for c in &changes {
                write_stored_file(tx, &c.path, &c.now)?;
            }
            Ok::<_, bae_model::CommandError>(())
        })?;
        Ok(())
    }

    /// The save came to nothing: the assets say again what they said, from
    /// where the project still is.
    pub fn take_back(&self, stage: &mut Stage) -> Result<(), PackageError> {
        let is_ours = |c: &&Change| {
            let prim = stage.prim(&c.path);
            let file = prim.and_then(|p| AssetFile::from_prim(&p));
            file.is_some_and(|f| f.relative == c.now.relative && f.size == c.now.size)
        };
        let changes: Vec<Change> = self.changes.iter().filter(is_ours).cloned().collect();
        if changes.is_empty() {
            return Ok(());
        }
        stage.transact(&AuthorId::system(), "Save Footage in Project", |tx| {
            for c in &changes {
                write_asset_file(tx, &c.path, &c.was)?;
            }
            Ok::<_, bae_model::CommandError>(())
        })?;
        Ok(())
    }

    /// `contents`, taken after [`Preparation::apply`], with the files.
    pub fn into_contents(self, mut contents: ProjectContents) -> ProjectContents {
        if self.complete {
            contents.manifest_mut().path_mappings.clear();
        }
        contents.embed(self.files).without_files(self.forget)
    }
}

/// The footage and fonts an open project shows, and where they are looked for.
#[derive(Clone, Debug)]
pub struct Footage {
    inventory: Inventory,
    /// What `file:original` says, where the asset is known better
    /// ([`bae_model::asset::known`]).
    stored: HashMap<PrimPath, String>,
    /// Where the files embedded in the project are now.
    location: Option<PathBuf>,
    mappings: Vec<PathMapping>,
}

impl Footage {
    /// Of the project `source`: its `location` is where the files embedded in
    /// it are now. No disk access.
    pub fn of(source: &PackSource<'_>) -> Self {
        let inventory = collect(source.stage, &CollectOptions::default());
        let stored = |asset: &AssetEntry| {
            let prim = source.stage.prim(&asset.path)?;
            let original = prim.value(attrs::ORIGINAL)?.as_str()?;
            let known = asset.file.as_ref()?.original != original;
            known.then(|| (asset.path.clone(), original.to_owned()))
        };
        Footage {
            stored: inventory.assets.iter().filter_map(stored).collect(),
            inventory,
            location: source.location.map(Path::to_owned),
            mappings: source
                .manifest
                .map(|m| m.path_mappings.clone())
                .unwrap_or_default(),
        }
    }

    fn assets(&self) -> impl Iterator<Item = (&AssetEntry, &AssetFile)> {
        self.inventory.assets.iter().filter_map(|asset| {
            let file = asset.file.as_ref()?;
            (!file.original.is_empty()).then_some((asset, file))
        })
    }

    /// What changes for `asset`, that is `file` now and `now` once saved.
    fn change(&self, asset: &AssetEntry, file: &AssetFile, now: AssetFile) -> Option<Change> {
        let original = self.stored.get(&asset.path).unwrap_or(&file.original);
        let same = now.original == *original
            && (&now.relative, now.size, now.mtime_ms)
                == (&file.relative, file.size, file.mtime_ms);
        (!same).then(|| Change {
            path: asset.path.clone(),
            was: file.clone(),
            now,
        })
    }

    /// What saving the project at `target` changes and takes along. The files
    /// embedded in the project stay in what is written
    /// ([`ProjectContents::with_files_of`]), but those of `carried` nothing
    /// shows any more, as long as this computer still has the file they were
    /// copied from (Undo brings the footage back).
    pub fn prepare(
        &self,
        target: &Path,
        carried: &Carried,
        fonts: Option<&dyn FontFinder>,
        cancel: Option<&AtomicBool>,
    ) -> Result<Preparation, PackageError> {
        if !is_baez(target) {
            return Ok(self.moved(target));
        }
        let location = self.location.as_deref();
        let locator = AssetLocator::for_location(location, self.mappings.clone())?;
        self.take_in(target, locator, carried, fonts, cancel)
    }

    /// The project, one that does not carry its footage, goes to another
    /// folder or gets its first: its footage as it is named from there. No
    /// footage is looked for.
    pub fn moved(&self, target: &Path) -> Preparation {
        let from = self.location.as_deref();
        if from.is_some_and(|l| bae_model::project::same_file(l, target)) {
            return Preparation::default();
        }
        let base = from.and_then(bae_model::project::base_dir);
        let place = Place::of(target);
        let changes = self.assets().filter_map(|(asset, was)| {
            let mut file = was.clone();
            // Known only from where the project was.
            if !file.is_embedded()
                && !is_absolute(&file.original)
                && let (Some(base), Some(relative)) = (base, &file.relative)
            {
                file.original = to_slash(&join_relative(base, relative));
            }
            self.change(asset, was, file.stored_at(&place))
        });
        Preparation {
            changes: changes.collect(),
            ..Preparation::default()
        }
    }

    fn take_in(
        &self,
        target: &Path,
        locator: AssetLocator,
        carried: &Carried,
        fonts: Option<&dyn FontFinder>,
        cancel: Option<&AtomicBool>,
    ) -> Result<Preparation, PackageError> {
        let stopped = || cancel.is_some_and(|c| c.load(Ordering::Acquire));
        let mut out = Preparation::default();
        let place = Place::of(target);
        let embedded = |file: &AssetFile| in_file_already(&locator, file);
        let still = self.assets().filter(|(_, file)| embedded(file));
        let still = still.filter_map(|(_, file)| file.relative.as_deref().map(whole));
        out.forget = unused(&locator, carried, &still.collect());
        let mut there = entries(&locator, self.location.as_deref());
        there.retain(|e| !out.forget.contains(e));
        let mut names = Names::default();
        names.reserve(&there);
        // One walk through the folders around the project for all that are not
        // where they should be, instead of one for each.
        let lost = self.assets().filter_map(|(asset, file)| {
            let lost = !embedded(file) && locator.locate_source(file).is_missing();
            lost.then_some((&asset.path, file))
        });
        let elsewhere = locator.resolver.search_many(lost, stopped);
        let mut copied = HashSet::new();
        for (asset, file) in self.assets() {
            if stopped() {
                return Err(PackageError::Cancelled);
            }
            if embedded(file) {
                // Earlier versions said the folder it was imported from.
                out.changes
                    .extend(self.change(asset, file, file.stored_at(&place)));
                continue;
            }
            let on_disk = match elsewhere.contains(&asset.path) {
                true => locator.locate(file),
                false => locator.locate_source(file),
            };
            let found = on_disk
                .path()
                .and_then(|path| AssetFile::from_path(path, None, false).ok());
            let (Some(path), Some(found)) = (on_disk.path(), found) else {
                let name = asset.name.clone();
                let name = name.unwrap_or_else(|| file.file_name().to_owned());
                let missing = (name, shown(&file.original).into_owned());
                if !out.left_out.missing.contains(&missing) {
                    out.left_out.missing.push(missing);
                }
                out.changes
                    .extend(self.change(asset, file, file.stored_at(&place)));
                continue;
            };
            let sources = locator.files(asset, &on_disk)?;
            let referenced = FileSource::Disk(path.to_owned()).file_name();
            // In a folder of its own: a sequence, a model with textures.
            let placed = match asset.kind == AssetKind::Sequence || sources.len() > 1 {
                true => names.place_folder(&referenced, &sources),
                false => vec![names.place_file(&sources[0])],
            };
            let entry = match asset.kind {
                AssetKind::Sequence => {
                    let folder = placed[0].0.rsplit_once('/').map_or("", |(f, _)| f);
                    format!("{folder}/{}", sanitize(&referenced))
                }
                _ => placed[0].0.clone(),
            };
            for (file, (name, fresh)) in sources.into_iter().zip(placed) {
                if let FileSource::Disk(path) = file
                    && fresh
                    && copied.insert(name.clone())
                {
                    out.files.push(BaezAsset { name, source: path });
                }
            }
            let same = file.size == found.size && file.mtime_ms == found.mtime_ms;
            let now = AssetFile {
                relative: Some(entry),
                // Somebody else's: they know where theirs is.
                original: match is_absolute(&file.original) {
                    true => found.original,
                    false => file.original.clone(),
                },
                size: found.size,
                mtime_ms: found.mtime_ms,
                hash: file.hash.clone().filter(|_| same),
                trim_start: file.trim_start,
            };
            out.changes
                .extend(self.change(asset, file, now.stored_at(&place)));
        }
        out.complete = out.left_out.missing.is_empty();
        out.left_out.projects = self.inventory.external_projects.clone();
        let folder = self.location.as_deref().filter(|l| l.is_dir());
        let plan = Plan::fonts_only(
            fonts,
            self.location.as_deref(),
            locator,
            self.inventory.clone(),
            names,
        );
        for (font, planned) in plan.inventory.fonts.iter().zip(&plan.fonts) {
            match planned.status {
                FontStatus::Embedded => {}
                FontStatus::Missing => out.left_out.missing_fonts.push(font.name.clone()),
                _ => out.left_out.fonts.push(font.name.clone()),
            }
        }
        for f in plan.files {
            // The ones in the project's own file or folder go along anyway.
            if let FileSource::Disk(path) = f.source
                && !folder.is_some_and(|dir| path.starts_with(dir))
            {
                out.files.push(BaezAsset {
                    name: f.name,
                    source: path,
                });
            }
        }
        Ok(out)
    }
}

/// Saves the open project where it is; one that carries its footage with the
/// files it shows by now.
pub fn save(project: &mut Project) -> Result<LeftOut, PackageError> {
    let place = project.location().map(Path::to_owned);
    save_as(project, &place.ok_or(ProjectError::NoLocation)?)
}

/// [`Project::save_as`] with the project's footage: in the file (`.baez`), or
/// named from its new place.
pub fn save_as(project: &mut Project, target: &Path) -> Result<LeftOut, PackageError> {
    let footage = Footage::of(&PackSource::project(project));
    let prepared = footage.prepare(target, &Carried::new(), None, None)?;
    prepared.apply(&mut project.stage)?;
    let left_out = prepared.left_out.clone();
    let contents = prepared.clone().into_contents(project.contents());
    let saved = match contents.write(target, WriteJob::default()) {
        Ok(saved) => saved,
        Err(error) => {
            prepared.take_back(&mut project.stage)?;
            return Err(error.into());
        }
    };
    project.saved(&saved);
    bae_model::asset::project_is_at(project.location().map(Place::of));
    project.settle(saved);
    Ok(left_out)
}

/// The names of the files embedded in the project as it is.
fn entries(locator: &AssetLocator, location: Option<&Path>) -> Vec<String> {
    if let Some(package) = locator.package() {
        return package.entries().map(|e| e.name.clone()).collect();
    }
    let Some(dir) = location.filter(|l| l.is_dir()) else {
        return Vec::new();
    };
    [ASSETS_DIR, FONTS_DIR]
        .iter()
        .flat_map(|folder| {
            std::fs::read_dir(dir.join(folder))
                .into_iter()
                .flatten()
                .flatten()
                .map(move |e| format!("{folder}{}", e.file_name().to_string_lossy()))
        })
        .collect()
}

/// The asset names an entry of the project's file.
fn in_file_already(locator: &AssetLocator, file: &AssetFile) -> bool {
    let Some(relative) = file.relative.as_deref().filter(|_| file.is_embedded()) else {
        return false;
    };
    match locator.package() {
        Some(package) => package.contains(relative),
        // A folder's own files go along with it.
        None => locator
            .base_dir()
            .is_some_and(|dir| dir.join("project.json").is_file() && dir.join(relative).is_file()),
    }
}

/// What goes with an entry: a sequence's frames, a model's textures.
fn whole(entry: &str) -> String {
    crate::container::own_folder(entry).unwrap_or_else(|| entry.to_owned())
}

/// The entries of the copies in `carried` that nothing shows any more, where
/// the file each was made from is still here. `still`: the ones shown, as
/// [`whole`] has them.
fn unused(locator: &AssetLocator, carried: &Carried, still: &HashSet<String>) -> Vec<String> {
    let Some(package) = locator.package() else {
        return Vec::new();
    };
    let gone: HashSet<String> = carried
        .iter()
        .map(|(entry, file)| (whole(entry), file))
        .filter(|(whole, file)| !still.contains(whole) && !locator.locate_source(file).is_missing())
        .map(|(whole, _)| whole)
        .collect();
    package
        .entries()
        .filter(|e| gone.contains(&whole(&e.name)))
        .map(|e| e.name.clone())
        .collect()
}
