//! Saving a project without holding up the editor. What a save writes is
//! taken from the open project at once (its document handles,
//! [`bae_model::ProjectContents`]); encoding and writing it, seconds for a
//! large project and more on a NAS, runs on a thread of its own in the app
//! ([`Document::save_on_worker`]) and right here everywhere else (the command
//! line, tests). Edits made meanwhile stay unsaved: the save says which
//! version of each document it wrote.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use anyhow::Context as _;
use bae_model::project::{Saved, sublayer_file};
use bae_model::{ProjectContents, ProjectError, WriteJob};
use bae_package::AssetLocator;
use bae_sync::{DocKey, Line, ProjectDocs};

use super::{Document, SavePoint, SharingNotice, StorageNotice, fault, put_in_place, sibling};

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
}

/// A save, ready to run on any thread.
pub(super) struct Job {
    contents: ProjectContents,
    target: PathBuf,
    /// The target is where the project is already.
    in_place: bool,
    /// The project is a `.bae` folder that may become one file.
    upgrade: bool,
    progress: Arc<Progress>,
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
    /// The project is (still) a `.bae` folder.
    folder: bool,
}

/// How far a [`Job`] got on its thread.
pub(super) enum Step {
    Written(Box<Written>),
    /// The folder's project is written as one file next to it, which may have
    /// taken long. Our link to the folder has to let go before the file takes
    /// its place: [`Upgrading::finish`].
    Upgrade(Box<Upgrading>),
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

    fn write(self) -> anyhow::Result<Step> {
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
            folder,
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
}

/// A save that ended on another thread ([`Document::poll_save`]).
#[derive(Debug)]
pub struct SaveDone {
    pub target: PathBuf,
    /// Save a Copy.
    pub copy: bool,
    pub result: anyhow::Result<()>,
}

/// The saves of a [`Document`].
#[derive(Default)]
pub(super) struct Saves {
    /// Saves run on another thread; called there when one ends.
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    running: Option<Running>,
    /// Asked for while one was running, in order.
    waiting: std::collections::VecDeque<(PathBuf, Kind)>,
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
        }
    }

    /// The save that ended since the last call, and begins the next one asked
    /// for. Does not block.
    pub fn poll_save(&mut self) -> Option<SaveDone> {
        let running = self.saves.running.as_ref()?;
        let result = match running.rx.try_recv() {
            Ok(Ok(Step::Upgrade(upgrading))) => match self.finish_upgrade(upgrading) {
                Ok(()) => return None,
                Err(error) => Err(error),
            },
            Ok(Ok(Step::Written(written))) => Ok(*written),
            Ok(Err(error)) => Err(error),
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("the save stopped unexpectedly"))
            }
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
        let result = self.finish_save(begun, result);
        if let Some((target, kind)) = self.saves.waiting.pop_front()
            && let Err(error) = self.begin_save(&target, kind)
        {
            return Some(SaveDone {
                target,
                copy: kind == Kind::Copy,
                result: Err(error),
            });
        }
        Some(SaveDone {
            target,
            copy,
            result,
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
        let (job, begun) = self.prepare_save(target, kind);
        let progress = job.progress.clone();
        if self.saves.wake.is_none() {
            let mut begun = begun;
            let result = job.run().and_then(|step| match step {
                Step::Written(written) => Ok(*written),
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
        let job = Job {
            contents: self.contents(),
            target: target.to_owned(),
            in_place,
            upgrade,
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

    fn finish_save(&mut self, begun: Begun, result: anyhow::Result<Written>) -> anyhow::Result<()> {
        if begun.generation != self.generation || begun.kind == Kind::Copy {
            // Another project is open by now, or it was a copy.
            return result.map(drop);
        }
        let written = match result {
            Ok(written) => written,
            Err(error) => {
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
        self.folder = written.folder;
        self.assets = written.assets;
        self.aep = None;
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
        theirs.sort_by_key(|(doc, _)| *doc != DocKey::History);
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
