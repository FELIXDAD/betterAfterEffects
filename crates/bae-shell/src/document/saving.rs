//! Saving a project without holding up the editor. What a save writes is
//! taken from the open project at once (its document handles,
//! [`bae_model::ProjectContents`]); encoding and writing it, seconds for a
//! large project and more on a NAS, runs on a thread of its own in the app
//! ([`Document::save_on_worker`]) and right here everywhere else (the command
//! line, tests). Edits made meanwhile stay unsaved: the save says which
//! version of each document it wrote.

use bae_model::ColdSort as _;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use bae_model::asset::Place;
use bae_model::loro::VersionVector;
use bae_model::project::{Saved, sublayer_file};
use bae_model::{ProjectContents, ProjectError, ProjectManifest, Stage, WriteJob};
use bae_package::embed::{self, Carried, Footage, Preparation};
use bae_package::{AssetLocator, LeftOut, PackSource};
use bae_sync::{DocKey, Line, ProjectDocs};

use super::blocks::{Needs, TakeIn};
use super::{
    Document, SavePoint, SharingNotice, StorageNotice, fault, is_baez, put_in_place, sibling,
};

/// How long an upgrade waits for our own link to let go of the project's
/// folder (Windows does not rename a folder with open files).
const LINK_LETS_GO: Duration = Duration::from_secs(10);

/// What a save is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// Save, Save As: the project is at the target from then on.
    Project,
    /// Save a Copy: the open project stays where it is, and unsaved.
    Copy,
    /// The named versions and branches only ([`Document::save_versions`]).
    /// `asked`: the user hears if they are not written.
    Versions { asked: bool },
}

/// A save, ready to run on any thread.
pub(super) struct Job {
    contents: ProjectContents,
    target: PathBuf,
    /// The target is where the project is already.
    in_place: bool,
    copy: bool,
    /// The project is a `.bae` folder that may become one file.
    upgrade: bool,
    /// The footage to look for first, for a project that carries it.
    /// (Also for one saved to another folder: its footage is somewhere else as
    /// seen from there.)
    footage: Option<(Shown, Carried)>,
    /// What was found: files to take in, and for a copy what it says about
    /// the footage (the open project itself is changed before).
    found: Preparation,
    /// What is not in the file of a project that carries its footage.
    left_out: Option<LeftOut>,
    /// The pixels of its photo documents ([`super::blocks`]), and which of them are nowhere.
    blocks: Option<TakeIn>,
    missing: Needs,
    progress: Arc<Progress>,
}

/// The open project, to list its footage on the save thread: that takes
/// going through all of it.
struct Shown {
    stage: Stage,
    manifest: ProjectManifest,
    /// Where the files embedded in it are.
    location: Option<PathBuf>,
}

impl Shown {
    fn footage(&self) -> Footage {
        Footage::of(&PackSource {
            manifest: Some(&self.manifest),
            ..PackSource::stage(&self.stage, self.location.as_deref())
        })
    }
}

/// How far a write is with copying a file full of footage.
#[derive(Debug, Default)]
pub(super) struct Progress {
    copied: AtomicU64,
    total: AtomicU64,
    pub cancel: AtomicBool,
}

impl Progress {
    pub fn report(&self, copied: u64, total: u64) {
        self.copied.store(copied, Ordering::Release);
        self.total.store(total, Ordering::Release);
    }
}

/// The save was stopped ([`Document::cancel_save`]); nothing was written.
#[derive(Debug)]
pub struct SaveCanceled;

impl std::fmt::Display for SaveCanceled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the save was canceled")
    }
}

impl std::error::Error for SaveCanceled {}

/// What a [`Job`] wrote.
pub(super) struct Written {
    saved: Saved,
    assets: AssetLocator,
    place: Place,
    /// The project is (still) a `.bae` folder.
    folder: bool,
    /// For a project that carries its footage: what is not in it.
    left_out: Option<LeftOut>,
    /// Pixels that are not in it.
    missing: Needs,
}

/// How far a [`Job`] got on its thread.
pub(super) enum Step {
    /// Footage that is not in the file yet was found: the project says so
    /// before it is written.
    Found(Box<(Preparation, Job)>),
    Written(Box<Written>),
    /// The folder's project is written as one file next to it, which may have
    /// taken long. Our link to the folder has to let go before the file takes
    /// its place: [`Upgrading::finish`].
    Upgrade(Box<Upgrading>),
    /// [`Kind::Versions`]: which version of their document was written.
    /// `None`: the project is not there any more.
    Versions(Option<VersionVector>),
}

pub(super) struct Upgrading {
    job: Job,
    file: bae_model::project::Upgrade,
}

impl Job {
    pub(super) fn run(self) -> anyhow::Result<Step> {
        let (target, progress) = (self.target.clone(), self.progress.clone());
        named(&target, &progress, self.write())
    }

    fn write(mut self) -> anyhow::Result<Step> {
        if let Some((shown, carried)) = self.footage.take() {
            let cancel = Some(&self.progress.cancel);
            let footage = shown.footage();
            let found = footage.prepare(&self.target, &carried, None, cancel)?;
            self.progress.report(0, found.bytes());
            self.left_out = is_baez(&self.target).then(|| found.left_out.clone());
            if found.edits() && !self.copy {
                return Ok(Step::Found(Box::new((found, self))));
            }
            self.found = found;
        }
        let found = std::mem::take(&mut self.found);
        if found.edits() && self.copy {
            self.contents = self.contents.edited(|stage| found.apply(stage))?;
        }
        self.contents = found.into_contents(self.contents);
        if let Some(blocks) = &self.blocks {
            (self.contents, self.missing) = blocks.save(self.contents)?;
        }
        let folder = self.target.is_dir();
        if folder && !self.in_place {
            // Another project's folder, or an empty one: the user chose to
            // replace it.
            let saved = self.reporting(|job| write_whole(&self.contents, &self.target, job))?;
            return self.written(saved).map(Step::Written);
        }
        if folder && self.upgrade {
            match self.reporting(|job| self.contents.begin_upgrade(job)) {
                Ok(Some(file)) => {
                    return Ok(Step::Upgrade(Box::new(Upgrading { job: self, file })));
                }
                Ok(None) => {}
                Err(ProjectError::Cancelled) => return Err(ProjectError::Cancelled.into()),
                // It still is a folder: saved as one.
                Err(error) => tracing::warn!("{} stays a folder: {error}", self.target.display()),
            }
        }
        let saved = self.reporting(|job| self.contents.write(&self.target, job))?;
        self.written(saved).map(Step::Written)
    }

    fn reporting<R>(&self, write: impl FnOnce(WriteJob<'_>) -> R) -> R {
        let copied = |copied: u64, total: u64, _: &str| self.progress.report(copied, total);
        write(WriteJob {
            progress: Some(&copied),
            cancel: Some(&self.progress.cancel),
        })
    }

    fn written(mut self, saved: Saved) -> anyhow::Result<Box<Written>> {
        // (Where it was renamed to while it was open.)
        let target = &saved.path.clone();
        let folder = target.is_dir();
        if folder {
            crate::file_association::mark_project_folder(target);
        }
        let mappings = self.contents.manifest_mut().path_mappings.clone();
        Ok(Box::new(Written {
            saved,
            assets: AssetLocator::for_location(Some(target), mappings)?,
            place: Place::of(target),
            folder,
            left_out: self.left_out,
            missing: self.missing,
        }))
    }
}

impl Upgrading {
    /// Puts the file in the folder's place, once `link`, ours to the folder,
    /// let go of it, unless somebody else has the folder open by now
    /// (`alone`: not as far as our link knew): then the project is saved into
    /// the folder as before.
    pub(super) fn finish(
        self,
        link: Option<bae_sync::Closing>,
        alone: bool,
    ) -> anyhow::Result<Written> {
        let (target, progress) = (self.job.target.clone(), self.job.progress.clone());
        named(&target, &progress, self.put_in_place(link, alone))
    }

    fn put_in_place(self, link: Option<bae_sync::Closing>, alone: bool) -> anyhow::Result<Written> {
        let Upgrading { job, file } = self;
        let linked = link.is_some();
        if let Some(mut link) = link {
            link.wait(LINK_LETS_GO);
        }
        let upgraded = if !alone || bae_sync::is_open(&job.target) {
            None
        } else {
            file.finish().unwrap_or_else(|error| {
                tracing::warn!("{} stays a folder: {error}", job.target.display());
                None
            })
        };
        let saved = match upgraded {
            Some(saved) => {
                // Its old folder goes when the last link is closed; here
                // there is none.
                if !linked && let Err(error) = bae_sync::fold(&job.target) {
                    tracing::warn!("{}: {error}", job.target.display());
                }
                saved
            }
            None => job.reporting(|w| job.contents.write(&job.target, w))?,
        };
        job.written(saved).map(|written| *written)
    }
}

/// The error of a save names its file; one that was stopped is
/// [`SaveCanceled`].
fn named<T>(target: &Path, progress: &Progress, result: anyhow::Result<T>) -> anyhow::Result<T> {
    result.map_err(|error| {
        if progress.cancel.load(Ordering::Acquire) {
            return anyhow::Error::new(SaveCanceled);
        }
        error.context(target.display().to_string())
    })
}

/// Writes `contents` next to `target`, then puts the file in its place,
/// whatever is there (also a folder: an earlier version's project).
pub(super) fn write_whole(
    contents: &ProjectContents,
    target: &Path,
    job: WriteJob<'_>,
) -> anyhow::Result<Saved> {
    let tmp = sibling(target, "saving");
    let _ = std::fs::remove_dir_all(&tmp);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let saved = contents.write(&tmp, job)?;
    fault::point();
    put_in_place(&tmp, target)?;
    Ok(saved.moved_to(target))
}

/// The save being written on another thread.
pub(super) struct Running {
    rx: mpsc::Receiver<anyhow::Result<Step>>,
    begun: Begun,
    progress: Arc<Progress>,
}

/// The document when a save began, to tell what it saved.
pub(super) struct Begun {
    kind: Kind,
    target: PathBuf,
    in_place: bool,
    points: Vec<(Line, SavePoint)>,
    /// The named versions then.
    named: super::Named,
    /// What working offline kept from the shared folder.
    unsent_offline: bool,
    /// Our link was closed for the save.
    relink: bool,
    /// The project it is of ([`Document::generation`]).
    generation: u64,
    /// What the project says about its footage for this save.
    applied: Preparation,
    /// To be told when it is over.
    blocks: Option<TakeIn>,
}

/// A save that ended on another thread ([`Document::poll_save`]).
#[derive(Debug)]
pub struct SaveDone {
    pub target: PathBuf,
    /// Save a Copy, or only the versions: the project itself is as it was.
    pub copy: bool,
    pub result: anyhow::Result<()>,
}

/// The saves of a [`Document`].
#[derive(Default)]
pub(super) struct Saves {
    /// Saves run on another thread; called there when one ends.
    pub(super) wake: Option<Arc<dyn Fn() + Send + Sync>>,
    running: Option<Running>,
    /// Asked for while one was running, in order.
    waiting: VecDeque<(PathBuf, Kind)>,
    /// Those of a project that is not open any more ([`Document::leave_saves`]).
    left: VecDeque<(Job, Begun)>,
    /// The footage in the project's file, as it was opened or saved last.
    carried: Carried,
    /// The footage that was not in it then.
    outside: HashSet<String>,
    /// When [`Document::save_new_footage`] looked last.
    looked: Option<Instant>,
    /// What the last save left out of a project that carries its footage,
    /// not said yet ([`Document::take_left_out`]).
    left_out: Option<LeftOut>,
    /// What was said about this project so far.
    said: LeftOut,
}

impl Document {
    /// From now on saves are written on another thread, which calls `wake`
    /// when one is done ([`Document::poll_save`]): [`Document::save`] and the
    /// others only begin them.
    pub fn save_on_worker(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.saves.wake = Some(wake);
    }

    /// A save is being written.
    pub fn is_saving(&self) -> bool {
        self.saves.running.is_some()
    }

    /// How much of a file full of footage the running save has copied, and how
    /// much there is (bytes); `None`: it copies none.
    pub fn save_progress(&self) -> Option<(u64, u64)> {
        let progress = &self.saves.running.as_ref()?.progress;
        let total = progress.total.load(Ordering::Acquire);
        (total > 0).then(|| (progress.copied.load(Ordering::Acquire).min(total), total))
    }

    /// Stops the running save: the project's file stays as it was. Others
    /// waiting for it do not begin.
    pub fn cancel_save(&mut self) {
        if let Some(running) = &self.saves.running {
            running.progress.cancel.store(true, Ordering::Release);
            self.saves.waiting.clear();
            self.saves.left.clear();
        }
    }

    /// Another project is about to be opened: the saves of this one that wait
    /// for the one being written are of what it is now. (Of its versions, an
    /// edited project's go with its save only.)
    pub(super) fn leave_saves(&mut self) {
        for (target, kind) in std::mem::take(&mut self.saves.waiting) {
            if !matches!(kind, Kind::Versions { .. }) {
                let save = self.prepare_save(&target, kind);
                self.saves.left.push_back(save);
            }
        }
    }

    /// Files a save could not put into a project that carries its footage
    /// (`.baez`), once: again only when others are missing.
    pub fn take_left_out(&mut self) -> Option<LeftOut> {
        self.saves.left_out.take()
    }

    /// The project carries its footage, and has some since it was opened or
    /// saved that is not in its file. Edits reach the file without a save when
    /// others have it open too; footage does not.
    pub fn has_new_footage(&self) -> bool {
        self.project.location().is_some_and(is_baez)
            && !self.folder
            && !embed::outside(self.main_stage()).is_subset(&self.saves.outside)
    }

    /// With others in a project that carries its footage, what was imported
    /// here goes into it by itself: until it is there they see its name only.
    /// For every turn of the event loop; looks once a second.
    pub fn save_new_footage(&mut self) {
        const EVERY: Duration = Duration::from_secs(1);
        let together = self.sharing.as_ref().is_some_and(|s| s.others_here);
        let looked = self.saves.looked;
        if !together || self.is_saving() || looked.is_some_and(|at| at.elapsed() < EVERY) {
            return;
        }
        self.saves.looked = Some(Instant::now());
        if self.has_new_footage()
            && let Err(error) = self.save()
        {
            tracing::warn!("the new footage was not saved: {error:#}");
        }
    }

    /// Another project is open, or this one was saved, at `place`.
    pub(super) fn note_footage(&mut self, opened: bool, place: Option<Place>) {
        self.saves.carried = embed::carried(self.main_stage());
        self.saves.outside = match self.project.location().is_some_and(is_baez) {
            true => embed::outside(self.main_stage()),
            false => HashSet::new(),
        };
        if opened {
            self.saves.said = LeftOut::default();
            self.saves.left_out = None;
        }
        bae_model::asset::project_is_at(place);
    }

    /// Notes what a save left out, for [`Document::take_left_out`]. Saving in
    /// place again is silent about what was said before.
    fn say_left_out(&mut self, left_out: LeftOut, in_place: bool) {
        fn new<T: PartialEq>(now: &[T], said: &[T]) -> bool {
            now.iter().any(|n| !said.contains(n))
        }
        let said = &self.saves.said;
        let news = !in_place
            || new(&left_out.missing, &said.missing)
            || new(&left_out.missing_fonts, &said.missing_fonts)
            || new(&left_out.fonts, &said.fonts)
            || new(&left_out.projects, &said.projects);
        self.saves.said.clone_from(&left_out);
        self.saves.left_out = Some(left_out).filter(|l| news && !l.is_empty());
    }

    /// The save that ended since the last call, and begins the next one asked
    /// for. Does not block.
    pub fn poll_save(&mut self) -> Option<SaveDone> {
        let running = self.saves.running.as_ref()?;
        let step = match running.rx.try_recv() {
            Ok(step) => step,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("the save stopped unexpectedly"))
            }
        };
        if let Kind::Versions { .. } = running.begun.kind {
            let begun = self.saves.running.take().expect("just polled").begun;
            let target = begun.target.clone();
            let result = self.finish_versions(begun, step);
            return Some(self.begin_waiting().unwrap_or(SaveDone {
                target,
                copy: true,
                result,
            }));
        }
        let result = match step {
            Ok(Step::Found(found)) => {
                let (found, job) = *found;
                let running = self.saves.running.take().expect("just polled");
                let (target, kind) = (running.begun.target.clone(), running.begun.kind);
                let Err(error) = self.write_found(found, job, running.begun) else {
                    return None;
                };
                self.begin_waiting();
                return Some(SaveDone {
                    target,
                    copy: kind != Kind::Project,
                    result: Err(error),
                });
            }
            Ok(Step::Versions(_)) => unreachable!("handled above"),
            Ok(Step::Upgrade(upgrading)) => match self.finish_upgrade(upgrading) {
                Ok(()) => return None,
                Err(error) => Err(error),
            },
            Ok(Step::Written(written)) => Ok(*written),
            Err(error) => Err(error),
        };
        let begun = self.saves.running.take().expect("just polled").begun;
        let (old, copy) = (begun.target.clone(), begun.kind == Kind::Copy);
        // (Renamed while it was open.)
        let written = result.as_ref().map(|written| written.saved.path.clone());
        let target = written.unwrap_or_else(|_| old.clone());
        for (next, _) in &mut self.saves.waiting {
            if *next == old {
                next.clone_from(&target);
            }
        }
        for (job, begun) in &mut self.saves.left {
            if begun.target == old {
                job.target.clone_from(&target);
                begun.target.clone_from(&target);
            }
        }
        let result = self.finish_save(begun, result);
        if let Some(failed) = self.begin_waiting() {
            return Some(failed);
        }
        Some(SaveDone {
            target,
            copy,
            result,
        })
    }

    /// Where the project is once the saves asked for are written.
    pub(super) fn goes_to(&self) -> Option<PathBuf> {
        // (Not that of the project that was open before.)
        let running = self.saves.running.as_ref();
        let running = running.filter(|r| r.begun.generation == self.generation);
        let running = running.map(|r| (&r.begun.target, r.begun.kind));
        let waiting = self.saves.waiting.iter().map(|(to, kind)| (to, *kind));
        let mut saves = running.into_iter().chain(waiting);
        let last = saves.rfind(|(_, kind)| *kind == Kind::Project);
        let there = last.map(|(target, _)| target.clone());
        let here = self.project.location().filter(|_| self.recovered.is_none());
        there.or_else(|| here.map(Path::to_owned))
    }

    /// Begins the save asked for next; it, if it did not even begin.
    fn begin_waiting(&mut self) -> Option<SaveDone> {
        let (target, kind, begun) = if let Some((job, begun)) = self.saves.left.pop_front() {
            (begun.target.clone(), begun.kind, self.run_save(job, begun))
        } else {
            let (target, kind) = self.saves.waiting.pop_front()?;
            let begun = self.begin_save(&target, kind);
            (target, kind, begun)
        };
        let error = begun.err()?;
        Some(SaveDone {
            target,
            copy: kind != Kind::Project,
            result: Err(error),
        })
    }

    /// [`Document::poll_save`], waiting for the save (a script goes on only
    /// once its project is saved). `None`: nothing is being saved.
    pub fn wait_save(&mut self) -> Option<SaveDone> {
        while self.is_saving() {
            if let Some(done) = self.poll_save() {
                return Some(done);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        None
    }

    /// Writes the project to `target`, here or on the save thread.
    pub(super) fn begin_save(&mut self, target: &Path, kind: Kind) -> anyhow::Result<()> {
        if self.saves.running.is_some() {
            // The same again (Save pressed twice): once, after this one.
            let next = (target.to_owned(), kind);
            if self.saves.waiting.back() != Some(&next) {
                self.saves.waiting.push_back(next);
            }
            return Ok(());
        }
        if let Kind::Versions { .. } = kind {
            return self.begin_versions(target, kind);
        }
        let (job, begun) = self.prepare_save(target, kind);
        self.run_save(job, begun)
    }

    fn shown(&self) -> Shown {
        // An untitled project may have some from its template.
        let package = self.assets.package().map(bae_package::PackageReader::path);
        Shown {
            stage: self.main_stage().reading_copy(),
            manifest: self.project.manifest.clone(),
            location: package.or(self.project.location()).map(Path::to_owned),
        }
    }

    /// The save goes on: the project says where the footage found for it is,
    /// and is written as it is by now.
    fn write_found(
        &mut self,
        found: Preparation,
        mut job: Job,
        begun: Begun,
    ) -> anyhow::Result<()> {
        if begun.generation != self.generation {
            // Another project is open: the one being saved is only known by
            // what was taken from it.
            job.copy = true;
            job.found = found;
            return self.run_save(job, begun);
        }
        self.with_main(|p| found.apply(&mut p.stage))?;
        let (progress, left_out) = (job.progress, job.left_out);
        let (job, mut begun) = self.prepare_save(&begun.target, begun.kind);
        begun.applied.clone_from(&found);
        let job = Job {
            footage: None,
            found,
            left_out,
            progress,
            ..job
        };
        self.run_save(job, begun)
    }

    fn run_save(&mut self, job: Job, mut begun: Begun) -> anyhow::Result<()> {
        let progress = job.progress.clone();
        if self.saves.wake.is_none() {
            let step = match job.run() {
                Ok(Step::Found(found)) => {
                    let (found, job) = *found;
                    return self.write_found(found, job, begun);
                }
                step => step,
            };
            let result = step.and_then(|step| match step {
                Step::Written(written) => Ok(*written),
                Step::Found(_) | Step::Versions(_) => unreachable!("handled above"),
                Step::Upgrade(upgrading) => {
                    let (link, alone) = self.let_go_to_upgrade(&mut begun);
                    upgrading.finish(link, alone)
                }
            });
            return self.finish_save(begun, result);
        }
        let rx = self.on_save_thread(move || job.run())?;
        self.saves.running = Some(Running {
            rx,
            begun,
            progress,
        });
        Ok(())
    }

    fn on_save_thread(
        &self,
        run: impl FnOnce() -> anyhow::Result<Step> + Send + 'static,
    ) -> anyhow::Result<mpsc::Receiver<anyhow::Result<Step>>> {
        let wake = self.saves.wake.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("bae-save".into())
            .spawn(move || {
                let _ = tx.send(run());
                if let Some(wake) = wake {
                    wake();
                }
            })
            .context("could not start saving")?;
        Ok(rx)
    }

    /// The file is written: our link lets go of the folder, and the file takes
    /// its place on the save thread.
    fn finish_upgrade(&mut self, upgrading: Box<Upgrading>) -> anyhow::Result<()> {
        let mut running = self.saves.running.take().expect("just polled");
        let (link, alone) = self.let_go_to_upgrade(&mut running.begun);
        let written = move || {
            let written = upgrading.finish(link, alone)?;
            Ok(Step::Written(Box::new(written)))
        };
        match self.on_save_thread(written) {
            Ok(rx) => {
                running.rx = rx;
                self.saves.running = Some(running);
                Ok(())
            }
            Err(error) => {
                self.saves.running = Some(running);
                Err(error)
            }
        }
    }

    /// Closes our link to the project's folder unless somebody else has it
    /// open by now (it comes back after the save).
    fn let_go_to_upgrade(&mut self, begun: &mut Begun) -> (Option<bae_sync::Closing>, bool) {
        if begun.generation != self.generation || !self.alone() {
            return (None, false);
        }
        let link = self.close_link_to_move();
        begun.relink = link.is_some();
        (link, true)
    }

    /// Writes the versions and the branches into the project at `target`, if
    /// that is as it is here but for them ([`Document::save_versions`]).
    fn begin_versions(&mut self, target: &Path, kind: Kind) -> anyhow::Result<()> {
        // (It may be somewhere else since this was asked for.)
        let here = self.project.location() == Some(target) && self.origin().is_none();
        let by_link = self.sharing.is_some() && !self.folder && !self.in_hub();
        // Nothing is written while the project's own could not be read
        // ([`super::stored`]).
        if !here || by_link || self.project_changed() || self.unread.first().is_some() {
            return Ok(());
        }
        let versions = self.versions.lock();
        let history = &versions.history;
        let side = self
            .lines
            .side_docs(history, &versions.line, &self.project.stage);
        let begun = Begun {
            kind,
            target: target.to_owned(),
            in_place: true,
            points: Vec::new(),
            named: super::Named::of(history),
            unsent_offline: false,
            relink: false,
            generation: self.generation,
            applied: Preparation::default(),
            blocks: None,
        };
        let version = history.version();
        drop(versions);
        let to = target.to_owned();
        let write = move || {
            if !to.exists() {
                return Ok(Step::Versions(None));
            }
            bae_model::project::write_side_docs(&to, &side)
                .with_context(|| to.display().to_string())?;
            Ok(Step::Versions(Some(version)))
        };
        if self.saves.wake.is_none() {
            return self.finish_versions(begun, write());
        }
        let rx = self.on_save_thread(write)?;
        self.saves.running = Some(Running {
            rx,
            begun,
            progress: Arc::default(),
        });
        Ok(())
    }

    fn finish_versions(&self, begun: Begun, result: anyhow::Result<Step>) -> anyhow::Result<()> {
        match result {
            Err(error) if begun.kind == (Kind::Versions { asked: true }) => return Err(error),
            Err(error) => tracing::warn!("versions not saved: {error:#}"),
            Ok(Step::Versions(Some(version))) if begun.generation == self.generation => {
                self.versions.lock().mark_saved_at(version);
                self.named_saved.replace(begun.named);
            }
            Ok(_) => {}
        }
        Ok(())
    }

    fn prepare_save(&mut self, target: &Path, kind: Kind) -> (Job, Begun) {
        self.reread_stored();
        let in_place = self
            .project
            .location()
            .is_some_and(|l| super::same_path(l, target));
        let unsent_offline = self.unsent_offline();
        let points = self.save_points();
        // The project's own folder becomes one file, unless somebody else
        // has it open (they may run an earlier version, which would lose the
        // folder under it), or something in it could not be read (it would
        // not be in the file).
        let upgrade = kind == Kind::Project
            && in_place
            && self.folder
            && self.unread.first().is_none()
            && self.alone();
        let alone = self.sharing.as_ref().is_none_or(|s| !s.others_here);
        let blocks = self.blocks_to_save(alone);
        let job = Job {
            contents: self.contents(),
            target: target.to_owned(),
            in_place,
            copy: kind == Kind::Copy,
            upgrade,
            footage: (is_baez(target) || !in_place)
                .then(|| (self.shown(), self.saves.carried.clone())),
            found: Preparation::default(),
            left_out: None,
            blocks: blocks.clone(),
            missing: Needs::default(),
            progress: Arc::default(),
        };
        let begun = Begun {
            kind,
            target: target.to_owned(),
            in_place,
            points,
            named: super::Named::of(&self.versions.lock().history),
            unsent_offline,
            relink: false,
            generation: self.generation,
            applied: Preparation::default(),
            blocks,
        };
        (job, begun)
    }

    /// What a save writes: the main line's project, its versions and
    /// branches, and the files embedded where it is now.
    pub(super) fn contents(&self) -> ProjectContents {
        let files_of = self
            .assets
            .package()
            .map(|p| p.path().to_owned())
            .or_else(|| {
                let location = self.project.location().filter(|_| self.folder)?;
                Some(location.to_owned())
            });
        let contents = self
            .project
            .contents_of(self.main_stage())
            .with_files_of(files_of);
        // Ones that could not be read are left as they are ([`super::stored`]).
        if self.unread.first().is_some() {
            return contents;
        }
        let versions = self.versions.lock();
        contents.with_side_docs(self.lines.side_docs(
            &versions.history,
            &versions.line,
            &self.project.stage,
        ))
    }

    fn finish_save(
        &mut self,
        mut begun: Begun,
        mut result: anyhow::Result<Written>,
    ) -> anyhow::Result<()> {
        let blocks = begun.blocks.take();
        if let Some(blocks) = &blocks {
            // (Of a project that was closed meanwhile it does not matter.)
            let here = begun.generation == self.generation && begun.kind == Kind::Project;
            let now = result.as_ref().ok().filter(|_| here);
            blocks.saved(now.map_or(self.project.location(), |w| Some(&w.saved.path)));
        }
        if let Ok(written) = &mut result
            && begun.generation == self.generation
            && let Some(left_out) = written.left_out.take()
        {
            self.say_left_out(left_out, begun.in_place && begun.kind == Kind::Project);
        }
        if begun.generation != self.generation || begun.kind == Kind::Copy {
            // Another project is open by now, or it was a copy.
            return result.map(|written| {
                if written.saved.lost_files {
                    self.notices.push(SharingNotice::FootageLeftBehind);
                }
            });
        }
        let written = match result {
            Ok(written) => written,
            Err(error) => {
                // It is not there, nor is the footage in it.
                if let Err(error) = self.with_main(|p| begun.applied.take_back(&mut p.stage)) {
                    tracing::warn!("{error}");
                }
                // The user hears why; closing the project must not try again
                // and again.
                self.saves.outside = embed::outside(self.main_stage());
                if begun.relink {
                    self.work_online();
                }
                return Err(error);
            }
        };
        // What others had saved there meanwhile is in the file now, and here.
        let linked = self
            .sharing
            .as_ref()
            .is_some_and(|s| s.connection.is_some());
        self.with_main(|p| match linked {
            true => p.saved_while_linked(&written.saved),
            false => p.saved(&written.saved),
        });
        if blocks.is_some() {
            self.blocks_saved(&written.missing);
        }
        self.take_in_side_docs(&written.saved);
        if begun.in_place && written.saved.path != begun.target {
            self.follow_to(written.saved.path.clone());
        }
        if written.saved.made_again {
            self.notices.push(SharingNotice::MadeAgain);
        }
        if written.saved.lost_files {
            self.notices.push(SharingNotice::FootageLeftBehind);
        }
        self.recovered = None;
        self.folder = written.folder;
        self.assets = written.assets;
        self.note_footage(false, Some(written.place));
        // The whole After Effects project: milliseconds.
        if let Some(aep) = self.aep.take() {
            std::thread::spawn(move || drop(aep));
        }
        let versions = &written.saved.versions;
        self.saved = begun.points;
        for (line, SavePoint(layers)) in &mut self.saved {
            for (id, version) in layers {
                let name = match line {
                    Line::Main => sublayer_file(id),
                    Line::Branch(b) => format!("{}/{b}/{id}.loro", bae_sync::BRANCHES_DIR),
                };
                if let Some(written) = versions.get(&name) {
                    version.clone_from(written);
                }
            }
        }
        self.lost_on_close = false;
        self.closing.disown();
        // Ones that could not be read are not saved: the user was told, and
        // is told again in the status bar.
        match versions.get(bae_sync::history::HISTORY_FILE) {
            Some(version) => {
                self.versions.lock().mark_saved_at(version.clone());
                self.named_saved.replace(begun.named);
            }
            None => self.mark_versions_saved(),
        }
        if let Some(text) = self.unread.not_saved() {
            self.unread
                .notice
                .get_or_insert(StorageNotice::NotSaved(text));
        }
        if !self.folder && !self.project_changed() && !self.versions.lock().unsaved() {
            // All of it is in the file, which the others read: nothing of ours
            // waits for the link any more.
            let state = self.state();
            if let Some(sharing) = self.sharing.as_mut() {
                sharing.clean = Some(state);
            }
        }
        if begun.relink {
            self.work_online();
        }
        self.leave_if_moved(begun.unsent_offline);
        Ok(())
    }

    /// Named versions and branches others saved into the file since it was
    /// read here.
    fn take_in_side_docs(&mut self, saved: &Saved) {
        use bae_sync::DocSet as _;
        let mut theirs: Vec<(DocKey, &[u8])> = saved
            .merged_side_docs()
            .filter_map(|(name, bytes)| Some((bae_sync::document_of(name)?, bytes)))
            .collect();
        if theirs.is_empty() {
            return;
        }
        // The list of branches first.
        theirs.cold_sort_by_key(|(doc, _)| *doc != DocKey::History);
        let mut guard = self.versions.lock();
        let versions = &mut *guard;
        for (doc, bytes) in theirs {
            let mut docs = ProjectDocs::with_lines(
                &mut self.project.stage,
                &mut versions.history,
                &versions.line,
                &mut self.lines,
            );
            if let Err(error) = docs.import(&doc, bytes) {
                tracing::warn!("{doc:?}: what others saved is not here: {error}");
            }
            if doc == DocKey::History
                && let Err(error) =
                    self.lines
                        .refresh(&versions.history, &versions.line, &mut self.project.stage)
            {
                tracing::warn!("branches others saved: {error}");
            }
        }
    }

    /// As far as is known here, nobody else has the project open.
    fn alone(&self) -> bool {
        match &self.sharing {
            None => true,
            Some(sharing) => sharing
                .connection
                .as_ref()
                .is_some_and(|c| c.is_online() && c.presence().is_empty()),
        }
    }
}
