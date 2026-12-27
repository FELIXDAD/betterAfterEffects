//! The pixels of the project's photo documents, and the files that photo documents and drawings
//! were opened from (`docs/spec/blocks.md`): from here a save, an auto-saved copy, whoever else has
//! the project open, and its closing take them along.
//!
//! A project without such documents: nothing is made, read or asked.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bae_blocks::{Blocks, OpenBlocks, in_event, in_history, needed, originals_in, places_of};
use bae_model::project::team_folder;
use bae_model::{
    BaezAsset, BlockName, Change, EventOrigin, PrimType, ProjectContents, ProjectError, Stage,
    StageEvent,
};

use super::{Document, SharingNotice};

/// In a copy of a project (auto-save, crash): where that is. The copy has only the blocks that are
/// not in the project's file.
const COPY_OF: &str = "blocks_from";

/// The blocks of the open project, and who is to know of them.
pub struct Pixels {
    /// The folder in this computer's cache for those of all projects.
    root: PathBuf,
    blocks: Blocks,
    /// What makes pixels finds them there ([`bae_blocks::OpenBlocks`]).
    open: OpenBlocks,
    /// What named versions and the other branches need: it may be in no project that is saved.
    pinned: Mutex<BTreeSet<BlockName>>,
    /// The same of originals.
    pinned_originals: Mutex<BTreeSet<String>>,
    /// The local edits since [`Document::say_blocks`].
    edits: Arc<Mutex<Vec<StageEvent>>>,
    /// Others have it open, and they are told.
    team: Team,
    /// What was looked for in the background when the project was opened.
    absent: Arc<Mutex<Needs>>,
    /// The user knows that they cannot be written.
    told: bool,
    /// What was painted since the last save goes with the project: the user said so.
    given_up: bool,
    /// The project had documents since it was opened: its file may have what was theirs.
    had: bool,
}

#[derive(Default)]
struct Team {
    here: bool,
    /// Where what others painted is looked for.
    folder: Option<PathBuf>,
    /// They can be sent to by now: what they do not have goes there.
    ready: Arc<std::sync::atomic::AtomicBool>,
}

/// Where they are put on this computer until somebody says another place.
fn usual_folder() -> PathBuf {
    std::env::temp_dir().join("bae-blocks")
}

impl Default for Pixels {
    fn default() -> Self {
        let root = usual_folder();
        Pixels {
            blocks: new_blocks(&root, None),
            root,
            open: OpenBlocks::default(),
            pinned: Mutex::default(),
            pinned_originals: Mutex::default(),
            edits: Arc::default(),
            team: Team::default(),
            absent: Arc::default(),
            told: false,
            given_up: false,
            had: false,
        }
    }
}

/// An eighth of the computer's memory for them, half a gigabyte at least: a document of twenty
/// layers in 4K has 700 MB, and what is not in memory is read and unpacked each time it is seen.
fn new_blocks(root: &Path, project: Option<&Path>) -> Blocks {
    let blocks = Blocks::new(root, project);
    let all = bae_platform::memory::total_bytes().unwrap_or(0);
    blocks.set_memory((all / 8).max(512 << 20));
    blocks
}

fn has_photos(stage: &Stage) -> bool {
    !stage.prims_of(&PrimType::PHOTO).is_empty()
}

/// The pixels of a project that is only looked at, without a window. `None`: it has no photo
/// documents.
pub fn pixels_of(project: &bae_model::Project) -> Option<Blocks> {
    let location = project.location();
    let blocks = || new_blocks(&usual_folder(), location);
    let blocks = has_photos(&project.stage).then(blocks)?;
    if let Some(location) = location {
        blocks.look_in(&team_folder(location));
    }
    let copy_of = project.manifest.extra.get(COPY_OF);
    if let Some(of) = copy_of.and_then(serde_json::Value::as_str) {
        blocks.also_in(Path::new(of));
    }
    Some(blocks)
}

/// Documents that can have blocks, or be from a file.
fn has_documents(stage: &Stage) -> bool {
    has_photos(stage) || !stage.prims_of(&PrimType::DRAWING).is_empty()
}

/// What a project says that it has; or what of that is nowhere.
#[derive(Clone, Debug, Default)]
pub(super) struct Needs {
    pub blocks: Vec<BlockName>,
    pub originals: Vec<String>,
}

impl Needs {
    fn of(stage: &Stage) -> Self {
        Needs {
            blocks: needed(stage),
            originals: originals_in(stage, false),
        }
    }
}

fn in_background(name: &str, run: impl FnOnce() + Send + 'static) {
    if let Err(error) = std::thread::Builder::new().name(name.into()).spawn(run) {
        tracing::warn!("{name}: {error}");
    }
}

/// How a save, or a copy, gets the blocks: on its thread.
#[derive(Clone)]
pub(super) struct TakeIn {
    blocks: Blocks,
    pinned: Needs,
    /// Nothing but the project needs what is in its file.
    tidy: bool,
}

impl TakeIn {
    /// `contents` with the blocks that it says it has; and those that are nowhere. Its documents
    /// stand still first: whoever goes on painting changes others.
    pub fn save(&self, contents: ProjectContents) -> anyhow::Result<(ProjectContents, Needs)> {
        let (contents, names) = standing_still(contents)?;
        let blocks = names.blocks.into_iter();
        let blocks = blocks.chain(self.pinned.blocks.iter().copied());
        let save = self.blocks.for_save(blocks, self.tidy)?;
        let mut originals = names.originals;
        originals.extend(self.pinned.originals.iter().cloned());
        originals.sort_unstable();
        originals.dedup();
        let also = self.blocks.originals().for_save(&originals, self.tidy)?;
        let contents = contents.also(save.embed, save.forget);
        let missing = Needs {
            blocks: save.missing,
            originals: also.missing,
        };
        Ok((contents.also(also.embed, also.forget), missing))
    }

    /// The save is over, however it went: the project is at `path`.
    pub fn saved(&self, path: Option<&Path>) {
        self.blocks.saved(path);
    }
}

fn standing_still(contents: ProjectContents) -> Result<(ProjectContents, Needs), ProjectError> {
    let mut names = Needs::default();
    let contents = contents.edited(|stage| {
        names = Needs::of(stage);
        Ok::<_, ProjectError>(())
    })?;
    Ok((contents, names))
}

/// The blocks for a copy beside the project.
#[derive(Clone, Default)]
pub(super) struct ForCopy(Option<Blocks>);

impl ForCopy {
    /// `contents`, which knows where the project is, with those of its blocks that are not in the
    /// project's file; the files go when the copy is written.
    pub fn take_in(
        &self,
        contents: ProjectContents,
    ) -> anyhow::Result<(ProjectContents, OwnFiles)> {
        let Some(blocks) = &self.0 else {
            return Ok((contents, OwnFiles(Vec::new())));
        };
        let (contents, names) = standing_still(contents)?;
        // (The originals are in the cache; the copy says where the project is, which has them.)
        let copy = blocks.for_autosave(names.blocks)?;
        let files = OwnFiles(copy.embed.clone());
        Ok((contents.also(copy.embed, Vec::new()), files))
    }
}

/// Deleted when they are not needed any more.
pub(super) struct OwnFiles(Vec<BaezAsset>);

impl Drop for OwnFiles {
    fn drop(&mut self) {
        for file in &self.0 {
            let _ = std::fs::remove_file(&file.source);
        }
    }
}

/// A closed project's blocks.
pub(super) struct Closing {
    blocks: Blocks,
    /// What was not saved is to be found again: nobody was asked.
    keep: bool,
}

impl Closing {
    pub fn close(self) {
        self.blocks.close(self.keep);
    }
}

/// What the others, or whoever closes the project last, need from here: before the project is put
/// away.
pub(super) struct Leaving {
    blocks: Blocks,
    names: Needs,
    team: PathBuf,
    who: String,
}

impl Leaving {
    pub fn write(self) {
        self.blocks.share(Some((&self.team, &self.who)));
        self.blocks.send(self.names.blocks);
        send_originals(&self.blocks, &self.names.originals);
        self.blocks.flush();
        self.blocks.share(None);
    }
}

/// To the others, or to whoever closes the project last. On a thread that may wait.
fn send_originals(blocks: &Blocks, names: &[String]) {
    if let Err(error) = blocks.originals().send(names) {
        tracing::warn!("an original file did not get to the team folder: {error}");
    }
}

impl Document {
    /// Where they are put on this computer (Preferences > Media & Disk Cache), for the projects
    /// opened from now on; what is there of programs that ended long ago is deleted.
    pub fn set_blocks_folder(&mut self, root: PathBuf) {
        if self.pixels.root == root {
            return;
        }
        self.pixels.root.clone_from(&root);
        if self.location().is_none() && !has_documents(self.stage()) {
            self.renew_blocks(false);
        }
        in_background("bae-blocks-clean", move || Blocks::clean(&root));
    }

    /// The blocks of whatever project is open, for those who work with them.
    pub fn open_blocks(&self) -> OpenBlocks {
        self.pixels.open.clone()
    }

    /// Commands that make pixels put them there (the app's modules made it).
    pub(super) fn blocks_go_to(&mut self, open: OpenBlocks) {
        open.set(Some(self.pixels.blocks.clone()));
        self.pixels.open = open;
    }

    /// Another project is open, or the same one read again. `unsaved`: what was painted in the one
    /// before is saved nowhere, and nobody was asked.
    pub(super) fn renew_blocks(&mut self, unsaved: bool) {
        let location = self.project.location().map(Path::to_owned);
        let new = new_blocks(&self.pixels.root, location.as_deref());
        self.pixels.open.set(Some(new.clone()));
        let old = std::mem::replace(&mut self.pixels.blocks, new.clone());
        let old = Closing {
            blocks: old,
            keep: unsaved,
        };
        in_background("bae-blocks-close", move || old.close());
        self.pixels.pinned.lock().unwrap().clear();
        self.pixels.pinned_originals.lock().unwrap().clear();
        self.pixels.edits.lock().unwrap().clear();
        self.pixels.team = Team::default();
        self.pixels.absent = Arc::default();
        self.pixels.told = false;
        self.pixels.given_up = false;
        let copy_of = self.project.manifest.extra.remove(COPY_OF);
        self.pixels.had = has_documents(&self.project.stage);
        if !self.pixels.had {
            return;
        }
        if let Some(of) = copy_of.as_ref().and_then(serde_json::Value::as_str) {
            new.also_in(Path::new(of));
        }
        let names = Needs::of(&self.project.stage);
        let absent = self.pixels.absent.clone();
        let wake = self.saves.wake.clone();
        in_background("bae-blocks-look", move || {
            let mut originals = names.originals;
            originals.retain(|name| new.originals().is_gone(name));
            *absent.lock().unwrap() = Needs {
                blocks: new.absent(names.blocks),
                originals,
            };
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    /// Local edits are noted for [`Document::say_blocks`].
    pub(super) fn watch_blocks(&mut self) {
        let edits = self.pixels.edits.clone();
        let watch = move |event: &StageEvent| {
            let of_others = matches!(event.origin, EventOrigin::Remote | EventOrigin::Preview);
            let may = |change: &Change| match change {
                Change::AttrChanged { attr, .. } => attr == "pixels",
                Change::PrimCreated { .. } | Change::Resynced { .. } => true,
                _ => false,
            };
            if of_others || !event.changes.iter().any(may) {
                return;
            }
            // (Not all of it: an import can be about a hundred thousand things.)
            let changes = event.changes.iter().filter(|c| may(c)).cloned().collect();
            edits.lock().unwrap().push(StageEvent {
                origin: event.origin,
                author: None,
                sublayers: Vec::new(),
                changes,
                notes: Vec::new(),
            });
        };
        self.watching.push(self.project.stage.subscribe(watch));
    }

    /// The blocks that the local edits speak of are in the project from now on: others get them,
    /// also those that an undo brought back.
    pub(super) fn say_blocks(&self) {
        let edits = std::mem::take(&mut *self.pixels.edits.lock().unwrap());
        let stage = &self.project.stage;
        let opened = |event: &StageEvent| {
            let new = event.changes.iter().filter_map(|change| match change {
                Change::PrimCreated { path } | Change::Resynced { path } => stage.prim(path),
                _ => None,
            });
            let kinds = [PrimType::DRAWING, PrimType::PHOTO];
            new.into_iter()
                .any(|v| kinds.iter().any(|kind| v.is_a(kind)))
        };
        if self.pixels.team.here && edits.iter().any(opened) {
            self.send_originals();
        }
        for event in &edits {
            let names = in_event(stage, event);
            if !names.is_empty() {
                self.pixels.blocks.said(names);
            }
        }
    }

    /// What is on screen now is needed after it is painted over, too: a version was made of it, or
    /// another branch is edited.
    pub(super) fn pin_blocks(&self) {
        if has_documents(&self.project.stage) {
            let names = Needs::of(&self.project.stage);
            self.pixels.pinned.lock().unwrap().extend(names.blocks);
            let mut originals = self.pixels.pinned_originals.lock().unwrap();
            originals.extend(names.originals);
        }
    }

    /// For a save; `None`: there are none. `alone`: nobody else has the project open.
    pub(super) fn blocks_to_save(&mut self, alone: bool) -> Option<TakeIn> {
        self.say_blocks();
        self.pixels.had |= has_documents(self.main_stage());
        let stage = self.main_stage();
        let pinned = self.pixels.pinned.lock().unwrap();
        let originals = self.pixels.pinned_originals.lock().unwrap();
        let mut pinned = Needs {
            blocks: pinned.iter().copied().collect(),
            originals: originals.iter().cloned().collect(),
        };
        let none = pinned.blocks.is_empty() && pinned.originals.is_empty();
        if !self.pixels.had && none {
            return None;
        }
        // (The branch that is edited is not the project that is saved.)
        if !std::ptr::eq(stage, &raw const self.project.stage) {
            let shown = Needs::of(&self.project.stage);
            pinned.blocks.extend(shown.blocks);
            pinned.originals.extend(shown.originals);
        }
        let versions = self.versions.lock();
        let plain = super::Named::of(&versions.history).is_empty() && none;
        drop(versions);
        Some(TakeIn {
            blocks: self.pixels.blocks.clone(),
            pinned,
            tidy: alone && plain,
        })
    }

    /// What the project, its versions and an undo in any of its lines need: each line keeps its
    /// undo steps while another one is edited.
    pub(super) fn blocks_in_use(&self) -> Vec<BlockName> {
        let kept = (self.lines.lines()).filter_map(|line| self.lines.stage(line));
        let mut in_use = Vec::new();
        for stage in std::iter::once(&self.project.stage).chain(kept) {
            in_use.extend(in_history(stage));
            in_use.extend(needed(stage));
        }
        in_use.extend(self.pixels.pinned.lock().unwrap().iter());
        in_use
    }

    /// The project was saved: the user is told what is not in it, and what the disk does not need
    /// to hold any more goes.
    pub(super) fn blocks_saved(&mut self, missing: &Needs) {
        self.tell_missing(missing, true);
        let blocks = self.pixels.blocks.clone();
        let in_use = self.blocks_in_use();
        in_background("bae-blocks-clear", move || {
            if let Err(error) = blocks.clear(in_use) {
                tracing::warn!("the scratch stays as it is: {error}");
            }
        });
    }

    fn tell_missing(&mut self, names: &Needs, saved: bool) {
        if !names.originals.is_empty() {
            let count = names.originals.len();
            self.notices.push(SharingNotice::MissingOriginals { count });
        }
        let places = places_of(self.main_stage(), &names.blocks);
        let mut layers: Vec<String> = Vec::new();
        for (path, ..) in &places {
            let view = self.main_stage().prim(path);
            let name = view.and_then(|v| Some(v.value("name")?.as_str()?.to_owned()));
            let name = name.unwrap_or_else(|| path.name().to_owned());
            if !layers.contains(&name) {
                layers.push(name);
            }
        }
        if !places.is_empty() {
            self.notices.push(SharingNotice::MissingPixels {
                places: places.len(),
                layers,
                saved,
            });
        }
    }

    /// For a copy of the project that is written beside it; it knows from then on where the
    /// project is.
    pub(super) fn blocks_for_copy(&self, contents: &mut ProjectContents) -> ForCopy {
        if !has_documents(self.main_stage()) {
            return ForCopy(None);
        }
        note_original(contents.manifest_mut(), self.project.location());
        ForCopy(Some(self.pixels.blocks.clone()))
    }

    /// As [`Document::blocks_for_copy`], for the copy of a crash, which has none: they are where
    /// they were put, and in the project's file.
    pub(super) fn note_copy_of(&self, manifest: &mut bae_model::ProjectManifest) {
        if has_documents(self.main_stage()) {
            note_original(manifest, self.project.location());
        }
    }

    /// Once a turn: others came or went, and what the user is to know.
    pub fn poll_blocks(&mut self) {
        use std::sync::atomic::Ordering;
        self.say_blocks();
        let absent = std::mem::take(&mut *self.pixels.absent.lock().unwrap());
        self.tell_missing(&absent, false);
        let trouble = self.pixels.blocks.trouble();
        if let Some(why) = trouble.as_ref().filter(|_| !self.pixels.told) {
            self.notices
                .push(SharingNotice::PixelsNotWritten { why: why.clone() });
        }
        self.pixels.told = trouble.is_some();
        let team = self.blocks_team();
        let folder = team.as_ref().map(|(folder, _)| folder);
        if folder.is_some() && folder != self.pixels.team.folder.as_ref() {
            self.pixels.team.folder = folder.cloned();
            folder
                .into_iter()
                .for_each(|f| self.pixels.blocks.look_in(f));
        }
        if self.pixels.team.ready.swap(false, Ordering::AcqRel) {
            // (Counted after they were there: what is painted since goes by itself.)
            self.pixels.blocks.send(needed(&self.project.stage));
            self.send_originals();
        }
        let here = has_documents(&self.project.stage)
            && self.sharing.as_ref().is_some_and(|s| s.others_here);
        if here == self.pixels.team.here {
            return;
        }
        self.pixels.team = Team {
            here,
            folder: self.pixels.team.folder.take(),
            ..Team::default()
        };
        let blocks = self.pixels.blocks.clone();
        let Some((team, who)) = team.filter(|_| here) else {
            in_background("bae-blocks-alone", move || {
                blocks.flush();
                blocks.share(None);
            });
            return;
        };
        let ready = self.pixels.team.ready.clone();
        let wake = self.saves.wake.clone();
        in_background("bae-blocks-team", move || {
            blocks.share(Some((&team, &who)));
            ready.store(true, Ordering::Release);
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    /// The others get the files that documents here are from.
    fn send_originals(&self) {
        let names = originals_in(&self.project.stage, false);
        if !names.is_empty() {
            let blocks = self.pixels.blocks.clone();
            in_background("bae-originals", move || send_originals(&blocks, &names));
        }
    }

    /// The team folder of the project that is edited together, and who we are there.
    fn blocks_team(&self) -> Option<(PathBuf, String)> {
        let sharing = self.sharing.as_ref()?;
        let super::SharedPlace::Folder(place) = &sharing.place else {
            return None;
        };
        let who = sharing.client.as_str().to_owned();
        (!self.folder).then(|| (team_folder(place), who))
    }

    /// Before the project is put away: its edits go from the team folder into its file, and need
    /// their pixels there.
    pub(super) fn blocks_to_leave(&self) -> Option<Leaving> {
        self.say_blocks();
        if !has_documents(&self.project.stage) {
            return None;
        }
        let (team, who) = self.blocks_team()?;
        Some(Leaving {
            blocks: self.pixels.blocks.clone(),
            names: Needs::of(&self.project.stage),
            team,
            who,
        })
    }

    pub(super) fn blocks_given_up(&mut self, yes: bool) {
        self.pixels.given_up |= yes;
    }

    /// The program ends.
    pub(super) fn blocks_to_close(&self) -> Closing {
        Closing {
            blocks: self.pixels.blocks.clone(),
            keep: self.is_dirty() && !self.pixels.given_up,
        }
    }
}

fn note_original(manifest: &mut bae_model::ProjectManifest, project: Option<&Path>) {
    if let Some(project) = project.and_then(Path::to_str) {
        manifest.extra.insert(COPY_OF.to_owned(), project.into());
    }
}

#[cfg(test)]
mod tests;
