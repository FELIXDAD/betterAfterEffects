//! What a save writes ([`ProjectContents`]): the open project's document
//! handles and manifest, taken in no time on the thread that edits it, then
//! encoded and written on any thread. A project of hundreds of megabytes
//! takes seconds to write, more on a NAS; the editor goes on meanwhile.

use crate::ColdSort as _;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use loro::{ExportMode, LoroDoc, VersionVector};

use super::container::{self, CopyProgress, Entries, Put, Stamp};
use super::tail::{self, AtEnd, Begun, SavingLock};
use super::{
    BaezAsset, MANIFEST, ProjectError, ProjectManifest, SUBLAYERS, UPDATES, fault_point, io_err,
    is_project_data, path_key, replace_file, sublayer_file, sync_dir, sync_parent, temp_path,
    write_atomic,
};
use crate::error::ModelError;
use crate::ids::SublayerId;

/// Documents saved next to the sublayers: bae-sync's named versions
/// (`history.loro`) and branches (`branches/…`).
#[derive(Clone, Debug)]
pub struct SideDocs {
    /// The document that lists the others.
    pub index: (String, LoroDoc),
    pub docs: Vec<(String, LoroDoc)>,
    /// Where `docs` are; `None`: only the index is written.
    pub folder: Option<SideFolder>,
}

/// A folder of [`SideDocs`], with a folder of its own for each thing the
/// index lists (`branches/<id>/`).
#[derive(Clone, Debug)]
pub struct SideFolder {
    /// `branches/`.
    pub path: String,
    /// What the index lists. The others were deleted and go, unless the index
    /// on disk knows more than ours.
    pub listed: Vec<String>,
}

impl SideFolder {
    /// `name` is in the folder of something not listed.
    fn unlisted(&self, name: &str) -> bool {
        name.strip_prefix(&self.path)
            .and_then(|rest| rest.split('/').next())
            .is_some_and(|top| !self.listed.iter().any(|l| l == top))
    }
}

/// Where the project was opened from or saved to last, as it was then.
#[derive(Clone, Debug)]
pub(super) struct Origin {
    pub path: PathBuf,
    pub stamp: Stamp,
    /// The sublayers it listed: one of these missing from the project now
    /// was removed; any other the file lists by now is somebody else's.
    pub known: Vec<SublayerId>,
    /// `None`: the file had none, an earlier version wrote it. The first save
    /// gives it one, ours or somebody else's.
    pub id: Option<String>,
    /// There are footage or fonts in it.
    pub holds_files: bool,
    /// The file it was, to know it under another name.
    pub inode: Option<super::Inode>,
}

/// How a write reports and is stopped.
#[derive(Clone, Copy, Default)]
pub struct WriteJob<'a> {
    /// Copying files in ([`ProjectContents::embed`]).
    pub progress: Option<CopyProgress<'a>>,
    /// Set to stop: nothing is replaced, [`ProjectError::Cancelled`].
    pub cancel: Option<&'a AtomicBool>,
}

impl WriteJob<'_> {
    fn check(&self) -> Result<(), ProjectError> {
        match self.cancel {
            Some(c) if c.load(Ordering::Acquire) => Err(ProjectError::Cancelled),
            _ => Ok(()),
        }
    }
}

/// A finished write ([`super::Project::saved`]).
#[derive(Clone, Debug)]
pub struct Saved {
    pub path: PathBuf,
    /// The version of each document as written, by its name in the project
    /// (`sublayers/root.loro`): edits go on while a save runs.
    pub versions: BTreeMap<String, VersionVector>,
    /// What others had saved there since, as far as it was not in what we
    /// wrote: documents by name. It is in the file now; the open project
    /// must take it in ([`super::Project::saved`], [`Saved::merged_side_docs`]).
    pub(super) merged: BTreeMap<String, Vec<u8>>,
    /// The file with the project's footage and fonts was gone: they are not
    /// in this one.
    pub lost_files: bool,
    /// The project's file was moved away (or deleted) since it was opened, and
    /// this is a new one in its place: the other stays as it was.
    pub made_again: bool,
    pub(super) origin: Origin,
}

impl Saved {
    /// The file was moved to `path` (written next to it first).
    #[must_use]
    pub fn moved_to(mut self, path: &Path) -> Self {
        self.path = path.to_owned();
        self.origin.path = path.to_owned();
        self
    }

    /// What others had saved of the documents next to the sublayers (named
    /// versions, branches) that ours lacked: for whoever keeps those.
    pub fn merged_side_docs(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.merged
            .iter()
            .filter(|(name, _)| !name.starts_with(SUBLAYERS))
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
    }

    /// The version written of sublayer `id`.
    pub fn version(&self, id: &SublayerId) -> Option<&VersionVector> {
        self.versions.get(&sublayer_file(id))
    }
}

/// What a save writes, taken from an open project ([`super::Project::contents`]).
/// `Send`: handles to its documents, not copies. What is written is each
/// document as it is when its turn comes, [`Saved::versions`] says which.
#[derive(Clone, Debug)]
pub struct ProjectContents {
    pub(super) manifest: ProjectManifest,
    pub(super) layers: Vec<(SublayerId, LoroDoc)>,
    pub(super) skipped: Vec<SublayerId>,
    pub(super) origin: Option<Origin>,
    /// The project (a single file or a folder) whose embedded files go along.
    pub(super) files_of: Option<PathBuf>,
    /// There are some.
    pub(super) holds_files: bool,
    pub(super) side: Option<SideDocs>,
    pub(super) assets: Vec<BaezAsset>,
    /// Embedded files that do not go along any more.
    pub(super) forget: Vec<String>,
}

impl ProjectContents {
    /// Write these too. Without it the ones in the project's file stay as
    /// they are (they could not be read, or the writer does not know them).
    #[must_use]
    pub fn with_side_docs(mut self, side: SideDocs) -> Self {
        self.side = Some(side);
        self
    }

    /// Take the files embedded in the project at `path` along instead of
    /// those of the project's own place (`None`: no embedded files).
    #[must_use]
    pub fn with_files_of(mut self, path: Option<PathBuf>) -> Self {
        self.holds_files &= path.is_some();
        self.files_of = path;
        self
    }

    /// Only what is in memory: writing these asks nothing of the project's own
    /// place, which may be a share that does not answer.
    #[must_use]
    pub fn in_memory(mut self) -> Self {
        self.origin = None;
        self.with_files_of(None)
    }

    /// Copy these files in, under their names (`assets/…`, `fonts/…`).
    #[must_use]
    pub fn embed(mut self, assets: Vec<BaezAsset>) -> Self {
        self.assets = assets;
        self
    }

    /// Leave these out of the files embedded in the project. They stay when
    /// somebody else saved it meanwhile, who may need them.
    #[must_use]
    pub fn without_files(mut self, names: Vec<String>) -> Self {
        self.forget = names;
        self
    }

    /// [`ProjectContents::embed`] and [`ProjectContents::without_files`] beside what was said
    /// before.
    #[must_use]
    pub fn also(mut self, assets: Vec<BaezAsset>, forget: Vec<String>) -> Self {
        self.assets.extend(assets);
        self.forget.extend(forget);
        self
    }

    /// These contents with what `edit` changes, in documents of their own: a
    /// copy that says something else than the open project. Reads and writes
    /// every sublayer once.
    pub fn edited<E: From<ProjectError>>(
        mut self,
        edit: impl FnOnce(&mut crate::Stage) -> Result<(), E>,
    ) -> Result<Self, E> {
        let layers = self.layers.iter().map(|(id, doc)| {
            let (bytes, _) = export(doc, None)?;
            Ok(crate::Sublayer::from_snapshot(id.clone(), &bytes)?)
        });
        let layers = layers.collect::<Result<Vec<_>, ProjectError>>()?;
        let mut stage = crate::Stage::from_sublayers(layers).map_err(ProjectError::from)?;
        edit(&mut stage)?;
        self.layers = stage
            .sublayers()
            .map(|l| (l.id().clone(), l.doc().clone()))
            .collect();
        Ok(self)
    }

    /// The manifest written.
    pub fn manifest_mut(&mut self) -> &mut ProjectManifest {
        &mut self.manifest
    }

    /// Writes the project to `path`: into the folder there if it is one (a
    /// `.bae` folder of an earlier version), else as a single file.
    ///
    /// Atomic: the file is complete and on disk before it takes the place of
    /// the one there. In the project's own place, what others saved there
    /// since is kept: their edits merge into what is written (a sublayer of
    /// theirs is listed too), and another project put there meanwhile is not
    /// replaced ([`ProjectError::OtherProject`]). The folder `path` is in must
    /// be there: one that went away (a network drive) is not made again on the
    /// local disk.
    pub fn write(&self, path: &Path, job: WriteJob<'_>) -> Result<Saved, ProjectError> {
        if path.is_dir() {
            self.write_folder(path)
        } else {
            self.write_file(path, job)
        }
    }

    /// What the project's file at `path` is called now, if it was renamed.
    fn renamed(&self, path: &Path) -> Option<PathBuf> {
        let own = self.own_place(path).filter(|_| !path.exists())?;
        super::find_project(super::folder_of(path), own.id.as_deref(), own.inode)
    }

    fn moved_to(&mut self, path: &Path) {
        if let Some(origin) = &mut self.origin {
            if self.files_of.as_ref() == Some(&origin.path) {
                self.files_of = Some(path.to_owned());
            }
            origin.path = path.to_owned();
        }
    }

    pub(super) fn own_place(&self, path: &Path) -> Option<&Origin> {
        self.origin
            .as_ref()
            .filter(|o| super::same_file(&o.path, path))
    }

    // ---- single file ----

    fn write_file(&self, path: &Path, job: WriteJob<'_>) -> Result<Saved, ProjectError> {
        if let Some(now) = self.renamed(path) {
            // In the Finder, while the project was open: there it is saved,
            // not in a new file under the old name.
            let mut there = self.clone();
            there.moved_to(&now);
            return there.write_file(&now, job);
        }
        let path = &*super::real_file(path);
        container::check_names(&self.assets)?;
        // A rename would replace it all the same.
        if fs::metadata(path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(io_err(path)(std::io::ErrorKind::PermissionDenied.into()));
        }
        let own = self.own_place(path);
        let made_again = own.is_some() && !path.exists();
        // The file the footage and fonts are in was moved away or deleted. In
        // its place nothing is written without them; somewhere else at least
        // the project is saved ([`Saved::lost_files`]).
        let lost_files = self.holds_files && self.files_of.as_ref().is_some_and(|f| !f.exists());
        if lost_files && own.is_some() {
            return Err(ProjectError::FilesGone(path.to_owned()));
        }
        super::remove_old_temps(path);
        let tmp = temp_path(path);
        // Someone else saved the file while this was written: again, with theirs.
        const TRIES: usize = 5;
        let mut tried = 0;
        let in_itself = own.is_some() && self.files_of.as_deref().is_some_and(same(path));
        // A large file that is mostly waste is written anew, unless it cannot
        // be replaced: somebody on Windows reads it. Then not with every save.
        let mut tidy = !tail::is_kept_in_place(path);
        // So is one somebody else wrote into while we did.
        let mut anew = false;
        let mut lock = match in_itself {
            true => tail::lock_to_save(path, job.cancel),
            false => None,
        };
        let (stack, versions, theirs, id, stamp) = loop {
            tried += 1;
            if tried >= TRIES && lock.is_none() && own.is_some() {
                // Whoever else saves waits this time.
                lock = SavingLock::take(path, job.cancel);
            }
            let seen = container::stamp(path);
            let theirs = match own {
                Some(o) if seen.is_some() && seen != o.stamp => {
                    crate::durable::read_again(|| Theirs::read(path, o, self), ProjectError::io)?
                }
                _ => Theirs::default(),
            };
            // Every place a project is saved to is a project of its own. In
            // its own place it stays the one it is: the others who have it
            // open know it by the ID, which one of them may have given it
            // since we opened it without one.
            let id = own
                .and_then(|o| o.id.clone().or_else(|| container::file_id(path)))
                .unwrap_or_else(container::new_id);
            if let Some(lock) = &lock
                && tried < TRIES
                && !anew
            {
                let at_end = match AtEnd::begin(path, &id, seen, tidy, lock) {
                    Ok(Begun::Here(at_end)) => Some(at_end),
                    Ok(Begun::Whole) => None,
                    Ok(Begun::Changed) => continue,
                    Err(e) => return Err(io_err(path)(e)),
                };
                if let Some(at_end) = at_end {
                    let target = Target::End(at_end);
                    match self.write_container(target, &id, &theirs, job) {
                        Ok((stack, versions, Some(stamp))) => {
                            break (stack, versions, theirs, id, stamp);
                        }
                        Ok(_) => {
                            anew = true;
                            continue;
                        }
                        // It is as before; now with the share there again.
                        Err(e) if e.io().is_some_and(crate::durable::came_loose) => {
                            tracing::warn!("saving once more: {e}");
                            continue;
                        }
                        Err(e) => return Err(e),
                    }
                }
            }
            let written = self
                .write_container(Target::New(&tmp), &id, &theirs, job)
                .and_then(|w| fault_point().map(|()| w));
            let written = match written {
                Ok(w) => w,
                Err(e) => {
                    let _ = fs::remove_file(&tmp);
                    return Err(e);
                }
            };
            // Before the rename: right after it, it may be someone else's file.
            let stamp = container::stamp(&tmp);
            // Nobody saves between the last look at the file and the rename.
            let only_us = match own.is_some() && lock.is_none() {
                true => SavingLock::take(path, job.cancel),
                false => None,
            };
            // Whoever took it over from us, because this took so long, may
            // have saved since the last look.
            let ours = || {
                let lock = lock.as_ref().or(only_us.as_ref());
                lock.is_none_or(SavingLock::is_ours)
            };
            let unchanged = || tried >= TRIES || container::stamp(path) == seen;
            let still = || own.is_none() || unchanged() && ours();
            match container::put_in_place_while(&tmp, path, &still) {
                Ok(true) => break (written.0, written.1, theirs, id, stamp),
                Ok(false) if !ours() => {
                    drop(only_us);
                    if lock.take().is_some() {
                        lock = tail::lock_to_save(path, job.cancel);
                    }
                }
                Ok(false) => {}
                Err(e)
                    if in_itself
                        && container::in_use(&e)
                        && (std::mem::take(&mut tidy) | std::mem::take(&mut anew)) =>
                {
                    tail::note_kept_in_place(path);
                }
                Err(e) => {
                    if container::is_going(path) {
                        tracing::error!("what was saved stays in {}", tmp.display());
                    } else {
                        let _ = fs::remove_file(&tmp);
                    }
                    return Err(io_err(path)(e));
                }
            }
        };
        let _ = fs::remove_file(&tmp);
        fault_point()?;
        sync_parent(path);
        let holds_files = self.holds_files || !self.assets.is_empty() || theirs.holds_files;
        let merged = theirs.not_in(self, &versions);
        let mut saved = saved(path, stamp, Some(id), stack, versions);
        // The file has them; ours are at least that from now on.
        for (name, bytes) in &merged {
            if let (Some(written), Some(theirs)) = (saved.versions.get_mut(name), version_of(bytes))
            {
                written.merge(&theirs);
            }
        }
        saved.merged = merged;
        saved.origin.holds_files = holds_files && !lost_files;
        saved.lost_files = lost_files;
        saved.made_again = made_again;
        Ok(saved)
    }

    /// Writes the package; the layer stack and versions written, and the file
    /// as it is then: `None` if another one took its place meanwhile
    /// ([`Target::End`]).
    fn write_container(
        &self,
        target: Target<'_>,
        id: &str,
        theirs: &Theirs,
        job: WriteJob<'_>,
    ) -> Result<WrittenContainer, ProjectError> {
        let mut manifest = self.manifest.clone();
        manifest.layer_stack = theirs.stack(&manifest.layer_stack);
        let written: Vec<&SublayerId> = self.layers.iter().map(|(id, _)| id).collect();
        // A skipped sublayer's snapshot is an entry of its own: kept as it is
        // ([`super::Project::skipped_sublayers`]), unless it was the same ID
        // listed twice (written). So is one only the others have.
        let kept_layer = |name: &[u8]| {
            self.skipped
                .iter()
                .chain(&manifest.layer_stack)
                .any(|id| !written.contains(&id) && sublayer_file(id).as_bytes() == name)
        };
        let side_goes = |name: &[u8]| {
            self.side.as_ref().is_some_and(|side| {
                name == side.index.0.as_bytes()
                    || side.docs.iter().any(|(n, _)| n.as_bytes() == name)
                    || (side.goes(name) && !theirs.keeps_side(side))
            })
        };
        let forgotten = |name: &[u8]| {
            theirs.docs.is_empty() && self.forget.iter().any(|f| f.as_bytes() == name)
        };
        let drop = |name: &[u8]| {
            (is_project_data(name) && !kept_layer(name)) || side_goes(name) || forgotten(name)
        };

        // A folder's own files go in like any others.
        let from_folder = match &self.files_of {
            Some(dir) if dir.is_dir() => embedded_in_folder(dir, &self.assets)?,
            _ => Vec::new(),
        };
        let assets: Vec<BaezAsset> = self.assets.iter().cloned().chain(from_folder).collect();
        let source = match &self.files_of {
            Some(file) if !file.is_dir() => container::open_package(file)?.map(|p| (&**file, p)),
            _ => None,
        };
        // Entries that stay, too, and what only the others have.
        let side_docs = self.side.as_ref().is_some_and(|side| !side.is_empty())
            || theirs.docs.keys().any(|name| is_side_doc(name))
            || source
                .as_ref()
                .is_some_and(|(_, package)| keeps_side_docs(package, &drop));
        if side_docs {
            manifest.version = super::PROJECT_VERSION_WITH_SIDE_DOCS;
        }
        let mut versions = BTreeMap::new();
        let entries = Entries {
            source,
            drop: &drop,
            assets: &assets,
            id,
            progress: job.progress,
            cancel: job.cancel,
        };
        let data = {
            |put: Put<'_>| {
                for (name, doc) in self.docs() {
                    job.check()?;
                    let theirs = theirs.docs.get(&*name).map(Vec::as_slice);
                    let (bytes, version) = export(doc, theirs)?;
                    put(&name, &bytes)?;
                    versions.insert(name.into_owned(), version);
                }
                let json = serde_json::to_vec_pretty(&manifest).expect("manifest serializes");
                put(MANIFEST, &json)
            }
        };
        let stamp = match target {
            Target::New(tmp) => {
                container::write(tmp, entries, data)?;
                Some(container::stamp(tmp))
            }
            Target::End(at_end) => container::write_at_end(at_end, entries, data)?,
        };
        Ok((manifest.layer_stack, versions, stamp))
    }

    /// Every document written, by its name in the project.
    fn docs(&self) -> impl Iterator<Item = (std::borrow::Cow<'_, str>, &LoroDoc)> {
        let layers = self
            .layers
            .iter()
            .map(|(id, doc)| (sublayer_file(id).into(), doc));
        let side = self.side.iter().flat_map(|side| {
            std::iter::once(&side.index)
                .chain(&side.docs)
                .map(|(name, doc)| (name.as_str().into(), doc))
        });
        layers.chain(side)
    }

    // ---- folder ----

    /// Writes the project into the folder `dir`. `project.json` is the commit
    /// point: the snapshots it lists are complete and on disk before it is
    /// replaced, and snapshots are removed only after it no longer lists them,
    /// so wherever the save stops (crash, kill, power cut), the manifest on
    /// disk names snapshots that are all there (each one the previous or the
    /// new version).
    pub fn write_folder(&self, dir: &Path) -> Result<Saved, ProjectError> {
        if let Some(file) = self.files_of.as_deref().filter(|f| !f.is_dir()) {
            super::extract_embedded(file, dir)?;
        }
        let new_folder = !dir.is_dir();
        let sublayers = dir.join(SUBLAYERS);
        // Folders whose entries change before the manifest does: synced before
        // it is replaced, so no listed snapshot can be lost to a power cut
        // after the manifest that lists it reached the disk.
        let mut changed = std::collections::BTreeSet::<PathBuf>::new();
        if !sublayers.is_dir() {
            changed.insert(dir.to_owned());
        }
        fs::create_dir_all(&sublayers).map_err(io_err(dir))?;
        let mut keep: Vec<PathBuf> = Vec::new();
        let mut versions = BTreeMap::new();
        for (id, doc) in &self.layers {
            let name = sublayer_file(id);
            let file = dir.join(&name);
            let folder = file.parent().expect("under sublayers/").to_owned();
            if !folder.is_dir() {
                // New folders for an ID with `/`: their entries in the folders
                // above change too.
                changed.extend(
                    folder
                        .ancestors()
                        .skip(1)
                        .take_while(|a| a.starts_with(&sublayers))
                        .map(Path::to_owned),
                );
            }
            let (bytes, version) = export(doc, None)?;
            replace_file(&file, |f| std::io::Write::write_all(f, &bytes))?;
            versions.insert(name, version);
            changed.insert(folder);
            keep.push(file);
            fault_point()?;
        }
        for folder in &changed {
            sync_dir(folder);
        }
        fault_point()?;
        let json = serde_json::to_vec_pretty(&self.manifest).expect("manifest serializes");
        write_atomic(&dir.join(MANIFEST), &json)?;
        if new_folder {
            sync_parent(dir);
        }
        fault_point()?;
        // A shared folder (`updates/`, bae-sync) is saved into by several
        // people, each with a layer stack of their own (it is not in the CRDT,
        // `docs/spec/sync.md` 2.5): a snapshot this stack does not list may be
        // a layer someone else just added, listed by the manifest they write
        // next. Deleting it would make their project fail to open, so in a
        // shared folder snapshots are never removed.
        if !dir.join(UPDATES).is_dir() {
            keep.extend(self.skipped.iter().map(|id| dir.join(sublayer_file(id))));
            let keep = keep.iter().map(|p| path_key(p)).collect();
            super::remove_stale(&sublayers, &keep)?;
        }
        if let Some(side) = &self.side {
            versions.extend(side.write_folder(dir)?);
        }
        let stack = self.manifest.layer_stack.clone();
        Ok(saved(dir, None, None, stack, versions))
    }

    /// Turns the project's `.bae` folder (an earlier version's) into a single
    /// file in its place, in two steps: this writes the file next to it, as
    /// long as that takes, while others may work in the folder;
    /// [`Upgrade::finish`] puts it in place. The folder becomes the file's team
    /// folder ([`super::team_folder`]): the edits in its `updates/` stay
    /// readable for whoever has the project open, and go once the last of them
    /// closes it.
    ///
    /// `Ok(None)`, nothing changed: the folder holds something that is not
    /// the project's.
    pub fn begin_upgrade(&self, job: WriteJob<'_>) -> Result<Option<Upgrade>, ProjectError> {
        let Some(origin) = self.origin.as_ref().filter(|o| o.path.is_dir()) else {
            return Ok(None);
        };
        let dir = &origin.path;
        let team = super::team_folder(dir);
        if holds_other_files(dir) || team.exists() {
            return Ok(None);
        }
        super::remove_old_temps(dir);
        let before = saved_state(dir);
        let mut upgrade = Upgrade {
            dir: dir.clone(),
            team,
            tmp: temp_path(dir),
            id: container::new_id(),
            before,
            written: None,
        };
        let target = Target::New(&upgrade.tmp);
        let written = self.write_container(target, &upgrade.id, &Theirs::default(), job)?;
        fault_point()?;
        upgrade.written = Some((written.0, written.1));
        Ok(Some(upgrade))
    }

    /// Both steps of [`ProjectContents::begin_upgrade`] at once.
    pub fn upgrade_folder(&self, job: WriteJob<'_>) -> Result<Option<Saved>, ProjectError> {
        match self.begin_upgrade(job)? {
            Some(upgrade) => upgrade.finish(),
            None => Ok(None),
        }
    }
}

/// A `.bae` folder's project written as one file, not in its place yet
/// ([`ProjectContents::begin_upgrade`]). Dropped, the file goes.
#[derive(Debug)]
pub struct Upgrade {
    dir: PathBuf,
    team: PathBuf,
    tmp: PathBuf,
    id: String,
    /// What was saved in the folder when it was read.
    before: SavedState,
    written: Option<(Vec<SublayerId>, BTreeMap<String, VersionVector>)>,
}

impl Upgrade {
    /// Puts the file in the folder's place. `Ok(None)`: somebody saved into
    /// the folder since, or has a file in it open where that keeps it from
    /// being renamed (Windows, for a few seconds a virus scanner); it stays as
    /// it is.
    ///
    /// Only while nobody else has the folder open in an earlier version, and
    /// with nothing of ours open in it, the link's threads and lock included:
    /// look right before, writing the file may have taken minutes.
    pub fn finish(mut self) -> Result<Option<Saved>, ProjectError> {
        let Some((stack, versions)) = self.written.take() else {
            return Ok(None);
        };
        let (dir, team) = (&self.dir, &self.team);
        if saved_state(dir) != self.before {
            return Ok(None);
        }
        let stamp = container::stamp(&self.tmp);
        match container::put_in_place(dir, team) {
            Ok(()) => {}
            Err(e) if container::in_use(&e) => return Ok(None),
            Err(e) => return Err(io_err(dir)(e)),
        }
        if let Err(e) = container::put_in_place(&self.tmp, dir) {
            // Back as it was. (If even that fails, opening the project does it:
            // [`super::recover_upgrade`].)
            let _ = container::put_in_place(team, dir);
            return Err(io_err(dir)(e));
        }
        super::clear_read_only(team);
        sync_parent(dir);
        let holds_files = container::open_package(dir)?.is_some_and(|p| container::holds_files(&p));
        let mut saved = saved(dir, stamp, Some(self.id.clone()), stack, versions);
        saved.origin.holds_files = holds_files;
        Ok(Some(saved))
    }
}

impl Drop for Upgrade {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.tmp);
    }
}

/// Length and time of each document and the manifest in a project folder.
type SavedState = BTreeMap<PathBuf, Stamp>;

fn saved_state(dir: &Path) -> SavedState {
    let mut state = SavedState::new();
    let mut stack = vec![dir.join(SUBLAYERS), dir.join("branches")];
    for name in [MANIFEST, "history.loro"] {
        state.insert(dir.join(name), container::stamp(&dir.join(name)));
    }
    while let Some(folder) = stack.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == super::SUBLAYER_EXT) {
                let stamp = container::stamp(&path);
                state.insert(path, stamp);
            }
        }
    }
    state
}

/// Which footage and fonts of the project folder `dir` the file `file` lacks
/// (by name and size): before `dir` is deleted.
pub fn files_not_in(dir: &Path, file: &Path) -> Result<Vec<String>, ProjectError> {
    let in_folder = embedded_in_folder(dir, &[])?;
    if in_folder.is_empty() {
        return Ok(Vec::new());
    }
    let package = container::open_package(file)?;
    let size = |name: &str| {
        let package = package.as_ref()?;
        let i = package.index_for_name(name)?;
        Some(package.by_index_data(i).ok()?.size())
    };
    Ok(in_folder
        .into_iter()
        .filter(|a| {
            let wanted = fs::metadata(&a.source).ok().map(|m| m.len());
            wanted.is_none() || size(&a.name) != wanted
        })
        .map(|a| a.name)
        .collect())
}

fn saved(
    path: &Path,
    stamp: Stamp,
    id: Option<String>,
    known: Vec<SublayerId>,
    versions: BTreeMap<String, VersionVector>,
) -> Saved {
    let inode = super::inode_of(path);
    let path = path.to_owned();
    Saved {
        path: path.clone(),
        versions,
        merged: BTreeMap::new(),
        lost_files: false,
        made_again: false,
        origin: Origin {
            path,
            stamp,
            known,
            id,
            holds_files: false,
            inode,
        },
    }
}

/// Where a package is written.
enum Target<'a> {
    /// A new file.
    New(&'a Path),
    /// The end of the project's own.
    End(AtEnd<'a>),
}

type WrittenContainer = (
    Vec<SublayerId>,
    BTreeMap<String, VersionVector>,
    Option<Stamp>,
);

fn same(path: &Path) -> impl Fn(&Path) -> bool + '_ {
    move |other| super::same_file(other, path)
}

/// What others saved into the project's file since it was read or written
/// here.
#[derive(Default)]
struct Theirs {
    /// Their documents, by name.
    docs: BTreeMap<String, Vec<u8>>,
    /// Their layer stack, without the sublayers removed here.
    stack: Vec<SublayerId>,
    /// The sublayers they have that were removed here.
    removed: Vec<SublayerId>,
    /// There are footage or fonts in the file.
    holds_files: bool,
}

impl Theirs {
    fn read(path: &Path, own: &Origin, ours: &ProjectContents) -> Result<Self, ProjectError> {
        let mut file = container::ProjectDocs::open(path)?;
        let other = || Err(ProjectError::OtherProject(path.to_owned()));
        let same_id = match (&own.id, file.id()) {
            (Some(ours), Some(theirs)) if *ours != theirs => return other(),
            (Some(_), Some(_)) => true,
            // One of the two is of an earlier version, without an ID.
            _ => false,
        };
        let mut docs = BTreeMap::new();
        for name in file.names() {
            if let Some(bytes) = file.read(&name)? {
                docs.insert(name, bytes);
            }
        }
        if !same_id && !related(ours, &docs) {
            return other();
        }
        let holds_files = file.holds_files();
        let stack = match file.read(MANIFEST)? {
            Some(json) => super::parse_manifest(&json)?.layer_stack,
            None => Vec::new(),
        };
        let held = |id: &SublayerId| ours.layers.iter().any(|(o, _)| o == id);
        let (removed, stack): (Vec<_>, Vec<_>) = stack
            .into_iter()
            .filter(|id| docs.contains_key(&sublayer_file(id)) && !held(id))
            .partition(|id| own.known.contains(id));
        Ok(Theirs {
            stack,
            removed,
            docs,
            holds_files,
        })
    }

    /// Their documents that hold more than ours as written (`versions`), or
    /// that ours does not have: not those removed here.
    fn not_in(
        self,
        ours: &ProjectContents,
        versions: &BTreeMap<String, VersionVector>,
    ) -> BTreeMap<String, Vec<u8>> {
        let gone = |name: &str| {
            self.removed.iter().any(|id| sublayer_file(id) == name)
                || ours
                    .side
                    .as_ref()
                    .is_some_and(|side| side.goes(name.as_bytes()) && !self.keeps_side(side))
        };
        let more: Vec<String> = self
            .docs
            .iter()
            .filter(|(name, bytes)| {
                let theirs = version_of(bytes);
                !gone(name)
                    && match (versions.get(*name), theirs) {
                        (Some(written), Some(theirs)) => !written.includes_vv(&theirs),
                        (None, Some(_)) => true,
                        // Not a document any more.
                        (_, None) => false,
                    }
            })
            .map(|(name, _)| name.clone())
            .collect();
        let mut docs = self.docs;
        docs.retain(|name, _| more.contains(name));
        docs
    }

    /// `ours` with the sublayers only they have: they were made since, and go
    /// on top like any new sublayer.
    fn stack(&self, ours: &[SublayerId]) -> Vec<SublayerId> {
        let new = self
            .stack
            .iter()
            .filter(|id| !ours.iter().any(|o| o.same_file_as(id)));
        new.chain(ours).cloned().collect()
    }

    /// Their list of side documents knows more than ours: what we do not have
    /// was made by them, not deleted by us.
    fn keeps_side(&self, side: &SideDocs) -> bool {
        self.docs.get(&side.index.0).is_some_and(|bytes| {
            version_of(bytes).is_none_or(|v| !side.index.1.oplog_vv().includes_vv(&v))
        })
    }
}

/// Named versions and branches (bae-sync's `history.loro`, `branches/…`): the
/// documents that `project.json` does not list.
fn is_side_doc(name: &str) -> bool {
    name.ends_with(".loro")
        && !name.starts_with(SUBLAYERS)
        && !container::FILE_DIRS.iter().any(|dir| name.starts_with(dir))
}

fn keeps_side_docs(package: &container::Package, drop: &dyn Fn(&[u8]) -> bool) -> bool {
    let names = package.file_names().filter_map(Result::ok);
    names
        .into_iter()
        .any(|name| is_side_doc(&name) && !drop(name.as_bytes()))
}

impl SideDocs {
    /// Nothing was ever put into them.
    fn is_empty(&self) -> bool {
        self.docs.is_empty() && self.index.1.oplog_vv().is_empty()
    }

    /// The entry `name` is of something deleted.
    fn goes(&self, name: &[u8]) -> bool {
        let folder = self.folder.as_ref().zip(std::str::from_utf8(name).ok());
        folder.is_some_and(|(folder, name)| folder.unlisted(name))
    }

    /// Writes them into the folder `dir`, the index first, then removes the
    /// ones it no longer has.
    fn write_folder(&self, dir: &Path) -> Result<BTreeMap<String, VersionVector>, ProjectError> {
        let mut versions = BTreeMap::new();
        for (name, doc) in std::iter::once(&self.index).chain(&self.docs) {
            let (bytes, version) = export(doc, None)?;
            replace_file(&dir.join(name), |f| std::io::Write::write_all(f, &bytes))?;
            versions.insert(name.clone(), version);
        }
        if let Some(folder) = &self.folder {
            let entries = fs::read_dir(dir.join(&folder.path));
            for entry in entries.into_iter().flatten().flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                if path.is_dir() && !folder.listed.contains(&name) {
                    fs::remove_dir_all(&path).map_err(io_err(&path))?;
                }
            }
        }
        Ok(versions)
    }
}

/// Writes `side` into the project at `location` (its file or folder) and
/// nothing else of it: named versions made while the project itself has
/// unsaved changes, or by a program that only has them.
pub fn write_side_docs(location: &Path, side: &SideDocs) -> Result<(), ProjectError> {
    if location.is_dir() {
        side.write_folder(location)?;
        return Ok(());
    }
    let location = &*super::real_file(location);
    let tmp = temp_path(location);
    // Someone else saved the project while this was written: again, with
    // what they have.
    let lock = tail::lock_to_save(location, None);
    let anew = std::cell::Cell::new(false);
    let write = |last: bool| -> Result<bool, ProjectError> {
        let seen = container::stamp(location);
        let mut there = container::ProjectDocs::open(location)?;
        let package = container::open_package(location)?
            .ok_or_else(|| ProjectError::NotAProject(location.to_owned()))?;
        let id = container::id_of(&package).unwrap_or_else(container::new_id);
        let index = there.read(&side.index.0)?;
        // Their list knows more than ours: what we do not have is theirs.
        let ours = side.index.1.oplog_vv();
        let theirs = index.as_deref().and_then(version_of);
        let keep = theirs.is_some_and(|theirs| !ours.includes_vv(&theirs));
        let drop = |name: &[u8]| {
            name == side.index.0.as_bytes()
                || side.docs.iter().any(|(n, _)| n.as_bytes() == name)
                || (side.goes(name) && !keep)
                || name == MANIFEST.as_bytes()
        };
        let entries = Entries {
            source: Some((location, package)),
            drop: &drop,
            assets: &[],
            id: &id,
            progress: None,
            cancel: None,
        };
        let data = |put: Put<'_>| {
            for (name, doc) in std::iter::once(&side.index).chain(&side.docs) {
                let theirs = there.read(name)?;
                put(name, &export(doc, theirs.as_deref())?.0)?;
            }
            let manifest = there
                .read(MANIFEST)?
                .ok_or_else(|| ProjectError::NotAProject(location.to_owned()))?;
            put(MANIFEST, &with_side_docs(manifest)?)
        };
        if let Some(lock) = lock.as_ref().filter(|_| !last && !anew.get()) {
            match AtEnd::begin(location, &id, seen, false, lock).map_err(io_err(location))? {
                Begun::Here(at_end) => {
                    let written = container::write_at_end(at_end, entries, data)?.is_some();
                    anew.set(!written);
                    return Ok(written);
                }
                Begun::Changed => return Ok(false),
                Begun::Whole => {}
            }
        }
        container::write(&tmp, entries, data)?;
        let _only_us = match &lock {
            Some(_) => None,
            None => SavingLock::take(location, None),
        };
        let still = || last || container::stamp(location) == seen;
        container::put_in_place_while(&tmp, location, &still).map_err(io_err(location))
    };
    let written = (1..=5).try_fold(false, |done, tried| match done {
        true => Ok(true),
        false => write(tried == 5),
    });
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written?;
    sync_parent(location);
    Ok(())
}

/// The `project.json` of a file that gets side documents
/// ([`super::PROJECT_VERSION_WITH_SIDE_DOCS`]), all else as it is.
fn with_side_docs(manifest: Vec<u8>) -> Result<Vec<u8>, ProjectError> {
    let mut json: serde_json::Value =
        crate::read_json(&manifest).map_err(|e| ProjectError::Manifest(e.to_string()))?;
    json["version"] = super::PROJECT_VERSION_WITH_SIDE_DOCS.into();
    Ok(serde_json::to_vec_pretty(&json).expect("it was JSON"))
}

/// Whether the documents `theirs` are versions of the project's: some have
/// edits of the same origin, or there is nothing to compare.
fn related(ours: &ProjectContents, theirs: &BTreeMap<String, Vec<u8>>) -> bool {
    let mut compared = false;
    for (id, doc) in &ours.layers {
        let Some(theirs) = theirs.get(&sublayer_file(id)).and_then(|b| version_of(b)) else {
            continue;
        };
        let ours = doc.oplog_vv();
        if ours.is_empty() || theirs.is_empty() {
            continue;
        }
        if ours.iter().any(|(peer, _)| theirs.get(peer).is_some()) {
            return true;
        }
        compared = true;
    }
    !compared
}

/// `doc`'s snapshot and its version, with what `theirs` (a snapshot of the
/// same document) has and it lacks (not in the version: [`Theirs::not_in`]).
fn export(doc: &LoroDoc, theirs: Option<&[u8]>) -> Result<(Vec<u8>, VersionVector), ProjectError> {
    let (bytes, version) = crate::sublayer::export_in_steps(doc)?;
    let Some(theirs) = theirs else {
        return Ok((bytes, version));
    };
    if version_of(theirs).is_some_and(|v| version.includes_vv(&v)) {
        return Ok((bytes, version));
    }
    let both = LoroDoc::new();
    both.import(&bytes).map_err(ModelError::from)?;
    if both.import(theirs).is_err() {
        // Not a document any more: nothing to take from it.
        return Ok((bytes, version));
    }
    let bytes = both
        .export(ExportMode::Snapshot)
        .map_err(|e| ModelError::Storage(e.to_string()))?;
    // What is written of ours: the rest still has to come into the project.
    Ok((bytes, version))
}

/// The version a snapshot holds (from its header).
fn version_of(bytes: &[u8]) -> Option<VersionVector> {
    LoroDoc::decode_import_blob_meta(bytes, false)
        .ok()
        .map(|m| m.partial_end_vv)
}

/// The files in a project folder's `assets/` and `fonts/`, as entries of a
/// single file; not one `assets` replaces.
///
/// Fails if some of it cannot be read: the folder may be deleted once its
/// files are in the project's file.
fn embedded_in_folder(dir: &Path, assets: &[BaezAsset]) -> Result<Vec<BaezAsset>, ProjectError> {
    let mut out = Vec::new();
    for root in container::FILE_DIRS {
        let root = root.trim_end_matches('/');
        let mut stack = Vec::new();
        match fs::symlink_metadata(dir.join(root)) {
            Ok(_) => stack.push(root.to_owned()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_err(&dir.join(root))(e)),
        }
        while let Some(rel) = stack.pop() {
            let folder = dir.join(&rel);
            for entry in fs::read_dir(&folder).map_err(io_err(&folder))? {
                let entry = entry.map_err(io_err(&folder))?;
                let name = format!("{rel}/{}", entry.file_name().to_string_lossy());
                let path = entry.path();
                if fs::metadata(&path).map_err(io_err(&path))?.is_dir() {
                    stack.push(name);
                } else if !is_clutter(&entry.file_name().to_string_lossy())
                    && !assets.iter().any(|a| a.name == name)
                {
                    out.push(BaezAsset { name, source: path });
                }
            }
        }
    }
    out.cold_sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Files systems and file managers leave in folders.
fn is_clutter(name: &str) -> bool {
    matches!(name, ".DS_Store" | "desktop.ini" | "Thumbs.db")
}

/// Whether a project folder holds anything besides the project's own files.
fn holds_other_files(dir: &Path) -> bool {
    const OURS: [&str; 9] = [
        MANIFEST,
        SUBLAYERS,
        UPDATES,
        "presence",
        "branches",
        "history.loro",
        "cache",
        "assets",
        "fonts",
    ];
    fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            // Our own temporary files, of a save that was cut off.
            !OURS.contains(&name.as_str()) && !is_clutter(&name) && !name.contains(".tmp-")
        })
    })
}
