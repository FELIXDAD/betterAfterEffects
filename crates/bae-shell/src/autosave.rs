//! Preferences > Auto-Save, like AE: every N minutes a project with unsaved
//! changes is copied to an "Auto-Save" folder next to it (or to the custom
//! folder) as `<name> auto-save <k>.bae`, keeping the configured number of
//! copies. The open project's location and saved state do not change. The
//! copy is written on a thread of its own ([`AutoSave::on_worker`]): editing
//! goes on.
//!
//! - A copy always goes to a free name (one of `max + 1`), and the oldest
//!   copy is removed only once the new one is in place: at every moment the
//!   folder holds the last `max` complete copies, and no copy's name is ever
//!   missing or half written.
//! - In a custom folder, where projects from anywhere meet, the name carries
//!   a tag of the project's path (`<name> <tag> auto-save <k>.bae`), so two
//!   projects with the same name keep their own copies. Next to the project
//!   the file name tells them apart (`Spot`, `Spot.baez`, `Spot.aep`).
//! - Untitled projects go to the application's data folder
//!   (`Auto-Save/Untitled Project auto-save <k>.bae`) unless there is a
//!   custom folder. Those of the next one are called "Untitled Project 2":
//!   the copies of one that was lost would go for its own. They are removed
//!   after [`UNTITLED_KEPT`].
//! - Only copies BAE wrote and nobody wrote to since are ever removed
//!   ([`own`]); what a user saved into one stays, and so do the copies of
//!   earlier versions.
//! - A copy is no file to work in, newer ones take its place: opened, it is a
//!   project without a file, and Save asks where it goes ([`Document::recovered`]).
//! - The same state is not copied twice: a copy is made only when the
//!   project changed since the last one.
//! - A copy that fails is tried again after [`RETRY`]; the shell tells the
//!   user (an alert, then the status bar, then once it works again).
//! - A manual save restarts the interval, as in After Effects 26 (its
//!   Improved Auto-Save beta counts from the last auto-save instead).
//! - Copies hold the project's own files, not the media embedded in a
//!   `.baez` (AE's auto-save does not copy footage either): opened from the
//!   copy, that media is found while the package is still where it was,
//!   else it is missing and is relinked.
//! - Where the folder cannot be written or does not answer (the project is on
//!   a share that is away), the copy goes to the application's data folder, as an untitled
//!   project's does. It is marked there until the project has the changes; if
//!   the session ends before, the project offers it when it is opened next
//!   ([`AutoSave::left_copy`]).
//!
//! A process killed outright (Force Quit, `kill -9`, power loss) runs no
//! code: the panic hook's recovery copy ([`crate::emergency`]) is not made,
//! and the last auto-save copy is what is left. The next session asks about it
//! ([`left`]), and it stays until the user has opened it or does not want it.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant, SystemTime};

use bae_prefs::{Preferences, keys};
use bae_ui::Invocation;
use bae_ui::action::ids;
use bae_ui::dialog::{Alert, AlertButton, AlertKind};

#[cfg(test)]
pub use bae_host::copies::FOLDER;
pub use bae_host::copies::{CopyName, copy_name, folder, local_name};

use crate::document::{CopyJob, Document, ProjectState};
use crate::ui::PendingAlert;

pub mod left;
pub mod own;
use left::{Left, LeftCopies};

/// Folder of untitled projects' copies in the application's data folder.
pub const UNTITLED_FOLDER: &str = "Auto-Save";

/// How soon a copy that failed is tried again (at most the interval).
pub const RETRY: Duration = Duration::from_secs(60);

/// How long the copies of projects without a file stay.
const UNTITLED_KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// How long a copy may take to reach the project's folder before one also goes
/// to this computer: a share that is away may not answer for minutes.
const NO_ANSWER: Duration = Duration::from_secs(20);

/// A copy being written on another thread, the state it holds, and where its
/// project is.
struct Running {
    rx: mpsc::Receiver<anyhow::Result<Written>>,
    of: Of,
}

/// What a copy is of.
struct Of {
    state: ProjectState,
    project: Option<PathBuf>,
    generation: u64,
}

/// A copy, and why it had to go to the application's folder instead of the
/// project's (`None`: it did not).
struct Written {
    copy: PathBuf,
    away: Option<String>,
}

/// What to ask the user about ([`AutoSave::left_copy`], [`AutoSave::newest_left`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Offer {
    /// The copy, made while the project's folder could not be written.
    Away(PathBuf),
    /// The copy, the last of a session that did not end normally.
    Copy(PathBuf),
    /// The project: it has the changes of such a session in its own folder.
    Project(PathBuf),
}

/// Auto-save timer.
pub struct AutoSave {
    since: Instant,
    /// Where untitled projects' copies go without a custom folder.
    untitled: Option<PathBuf>,
    /// The state the last copy holds.
    copied: Option<ProjectState>,
    /// Copies that failed in a row.
    failures: u32,
    /// Copies are written on another thread, which calls this when done.
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    running: Option<Running>,
    /// Why the last copy had to go to the application's folder.
    away: Option<String>,
    /// The marked copy this session made there, and of which project
    /// ([`Document::generation`]).
    local: Option<(u64, PathBuf)>,
    /// Copies with changes no project has.
    left: LeftCopies,
    /// What the copies of the open project are called while it has no file.
    untitled_name: (u64, Arc<OnceLock<String>>),
    /// Held as well by a thread that writes to a project's folder.
    writing: Arc<()>,
}

impl Default for AutoSave {
    fn default() -> Self {
        Self::new(None)
    }
}

impl AutoSave {
    /// Untitled projects' copies go to `untitled` (see [`untitled_folder`]).
    pub fn new(untitled: Option<PathBuf>) -> Self {
        Self {
            since: Instant::now(),
            untitled,
            copied: None,
            failures: 0,
            wake: None,
            running: None,
            away: None,
            local: None,
            left: LeftCopies::default(),
            untitled_name: Default::default(),
            writing: Arc::new(()),
        }
    }

    /// Write copies on another thread, which calls `wake` when one is done
    /// ([`AutoSave::tick`] then tells how it went).
    #[must_use]
    pub fn on_worker(mut self, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        self.wake = Some(wake);
        self
    }

    /// Note the copies no project has in `file` ([`left::FILE_NAME`]) and read what
    /// the sessions before left there. `crash`: the recovery copy of the last one.
    /// `ended_badly`: when the last one began, if it did not end normally. Call it
    /// after [`AutoSave::on_worker`].
    #[must_use]
    pub fn noted_in(
        mut self,
        file: PathBuf,
        crash: Option<PathBuf>,
        ended_badly: Option<SystemTime>,
    ) -> Self {
        let older = self.untitled.as_deref().zip(ended_badly);
        let older = older.and_then(|(dir, since)| older_version(dir, since));
        self.left = LeftCopies::read(file, crash, older, self.wake.clone());
        self
    }

    /// When the next auto-save is due (`None`: auto-save is off); sooner
    /// after a copy that failed.
    pub fn deadline(&self, prefs: &Preferences) -> Option<Instant> {
        let minutes = prefs.auto_save_minutes()?;
        let interval = Duration::from_secs(minutes * 60);
        let wait = if self.failures > 0 || self.away.is_some() {
            interval.min(RETRY)
        } else {
            interval
        };
        Some(self.since + wait)
    }

    /// Restarts the interval (after a manual save, opening a project).
    pub fn reset(&mut self) {
        self.since = Instant::now();
        // What still waits for a folder may wait for another project's.
        self.writing = Arc::new(());
    }

    /// Copies that failed in a row (0: the last one worked).
    pub fn failures(&self) -> u32 {
        self.failures
    }

    /// The last copy is on this computer: why the project's folder could not be
    /// written.
    pub fn why_away(&self) -> Option<&str> {
        self.away.as_deref()
    }

    /// Call when everything in `doc` may have been saved, sent or given up: its
    /// copy on this computer is an older version like any other then, and
    /// stays as one.
    pub fn settle(&mut self, doc: &Document) {
        // (Another project is open: whoever opened it was asked about this one.)
        let settled = |of: u64| of != doc.generation() || doc.gives_up_changes() || !doc.is_dirty();
        if self.local.as_ref().is_some_and(|(of, _)| settled(*of))
            && let Some((_, copy)) = self.local.take()
        {
            self.away = None;
            unmark(&copy);
        }
        self.left
            .settle(doc.generation(), || settled(doc.generation()));
    }

    /// The newest copy with changes the project at `location` never got, of a
    /// session that did not end normally or whose copies had to go to this
    /// computer. `opened`: the project is open now.
    pub fn left_copy(&self, location: &Path, opened: bool) -> Option<Offer> {
        // (One that is edited together has the changes in its own folder.)
        let back = opened && crate::collab::is_team_project(location);
        let left = self.left.of(location).filter(|_| !back);
        let left = left.filter(|l| left::made(&l.copy).is_some());
        left.map(|l| offer_of(&l.copy)).or_else(|| {
            let slots = Slots::local(self.untitled.as_deref()?, location, 1);
            let copies = slots.copies();
            let marked = copies.into_iter().rev().find(|copy| slots.is_marked(copy));
            marked.map(Offer::Away)
        })
    }

    /// What the last session left that did not end normally, once that is known: true
    /// once, and only if there is something ([`AutoSave::newest_left`]).
    pub fn looked_at_left(&mut self) -> bool {
        self.left.looked()
    }

    /// See [`AutoSave::looked_at_left`].
    pub fn newest_left(&self) -> Option<Offer> {
        let left = self.left.newest()?;
        let project = left.project.as_ref();
        let project = project.filter(|p| crate::collab::is_team_project(p));
        Some(match (offer_of(&left.copy), project) {
            (Offer::Copy(_), Some(project)) => Offer::Project(project.clone()),
            (offer, _) => offer,
        })
    }

    /// The user does not want to be asked again about what is at `path` (an
    /// [`Offer`]'s).
    pub fn forget(&mut self, path: &Path) {
        self.left.forget(path);
        self.left.back(path);
        self.unmark_own(path);
    }

    /// The project at `path` was opened and is `doc`: if that is a copy, the user has
    /// it; if it is edited together, it has the changes of the last session.
    /// Returns the project a copy is of, if that is known.
    pub fn opened(&mut self, path: &Path, doc: &Document) -> Option<PathBuf> {
        self.unmark_own(path);
        if doc.recovered().is_some() {
            return self.left.opened(path, doc.generation());
        }
        let shared = |at: &&Path| crate::collab::is_team_project(at);
        if let Some(at) = doc.kept_at().filter(shared) {
            self.left.back(at);
        }
        None
    }

    fn unmark_own(&self, path: &Path) {
        if self.untitled.is_some() && path.parent() == self.untitled.as_deref() {
            unmark(path);
        }
    }

    /// Saves a copy when due and the project changed since it was saved
    /// and since the last copy; returns where, once it is written.
    pub fn tick(
        &mut self,
        now: Instant,
        prefs: &Preferences,
        doc: &Document,
        queue: Option<&bae_ui_motion::SharedRenderQueue>,
    ) -> Option<anyhow::Result<PathBuf>> {
        if let Some(running) = &self.running {
            let result = match running.rx.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Err(anyhow::anyhow!("the copy stopped unexpectedly"))
                }
            };
            let running = self.running.take().expect("just looked at");
            return Some(self.done(result, running.of));
        }
        let started = queue.is_some_and(|q| q.lock().take_render_start());
        let on_render = started && prefs.bool("project.auto_save_on_render_queue");
        if !on_render && self.deadline(prefs).is_none_or(|d| now < d) {
            return None;
        }
        self.since = now;
        if !doc.is_dirty() {
            return None;
        }
        let state = doc.state();
        if self.copied.as_ref() == Some(&state) {
            return None;
        }
        let mut slots = Slots::of(
            doc.kept_at(),
            &doc.display_name(),
            prefs,
            self.untitled.as_deref(),
        )?;
        slots.kept = self.left.kept();
        let project = doc.kept_at().map(Path::to_owned);
        let mut old = None;
        if project.is_none() {
            if self.untitled_name.0 != doc.generation() {
                self.untitled_name = (doc.generation(), Arc::default());
            }
            slots.name_apart(self.untitled_name.1.clone());
            old = self.untitled.clone();
        }
        let local = self.untitled.as_deref().zip(doc.kept_at());
        let local = local.map(|(dir, at)| Slots::local(dir, at, slots.max));
        let job = Arc::new(doc.copy_job());
        let writing = self.writing.clone();
        let kept = self.left.kept();
        let copy = move || {
            let written = write(slots, local, &job, writing)?;
            if let Some(dir) = old {
                remove_old(&dir, &kept);
            }
            Ok(written)
        };
        let of = Of {
            state,
            project,
            generation: doc.generation(),
        };
        let Some(wake) = self.wake.clone() else {
            return Some(self.done(copy(), of));
        };
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("bae-auto-save".into())
            .spawn(move || {
                let _ = tx.send(copy());
                wake();
            });
        match spawned {
            Ok(_) => {
                self.running = Some(Running { rx, of });
                None
            }
            Err(error) => Some(self.done(Err(error.into()), of)),
        }
    }

    fn done(&mut self, result: anyhow::Result<Written>, of: Of) -> anyhow::Result<PathBuf> {
        let written = match result {
            Ok(written) => written,
            Err(error) => {
                self.failures += 1;
                return Err(error);
            }
        };
        self.copied = Some(of.state);
        self.failures = 0;
        if written.away.is_some() {
            // The new one holds what the one before it did.
            if let Some((before_of, before)) = &self.local
                && *before_of == of.generation
            {
                unmark(before);
            }
            self.local = Some((of.generation, written.copy.clone()));
        }
        self.away = written.away;
        self.left.note(
            of.generation,
            Left {
                project: of.project,
                copy: written.copy.clone(),
            },
        );
        Ok(written.copy)
    }
}

/// Writes a copy to `slots`; where that fails or does not end, to `local`,
/// marked. While the thread of an earlier copy still waits for `slots`
/// (`writing` has another holder than the timer and this one), it goes to
/// `local` at once.
fn write(
    slots: Slots,
    local: Option<Slots>,
    job: &Arc<CopyJob>,
    writing: Arc<()>,
) -> anyhow::Result<Written> {
    let Some(local) = local else {
        let copy = slots.write(job)?;
        return Ok(Written { copy, away: None });
    };
    // (By a name that no disk is asked for.)
    let there_at = slots.dir.join(format!("{}.bae", *local.name));
    let there = if Arc::strong_count(&writing) > 2 {
        Err(anyhow::anyhow!(crate::i18n::tr(SILENT)))
    } else {
        let (tx, rx) = mpsc::channel();
        let job = job.clone();
        std::thread::Builder::new()
            .name("bae-auto-save-there".into())
            .spawn(move || {
                let result = slots.write(&job);
                drop(writing);
                let _ = tx.send(result);
            })?;
        rx.recv_timeout(NO_ANSWER)
            .unwrap_or_else(|_| Err(anyhow::anyhow!(crate::i18n::tr(SILENT))))
    };
    let error = match there {
        Ok(copy) => return Ok(Written { copy, away: None }),
        Err(error) => error,
    };
    match local.write(&job.in_memory()) {
        Ok(copy) => {
            tracing::warn!("the auto-save copy goes to this computer: {error:#}");
            if let Err(error) = std::fs::write(mark(&copy), b"") {
                tracing::warn!("{} cannot be marked: {error}", copy.display());
            }
            let why = match error.chain().count() {
                1 => error.to_string(),
                _ => crate::file_error::describe_save(&there_at, &error),
            };
            Ok(Written {
                copy,
                away: Some(why),
            })
        }
        Err(own) => {
            tracing::warn!("nor can the copy be written on this computer: {own:#}");
            Err(error)
        }
    }
}

/// The newest copy in `dir` of a project without a file that a version before 0.2.7 made
/// after `since`: it noted nothing.
fn older_version(dir: &Path, since: SystemTime) -> Option<PathBuf> {
    let copies = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path());
    let copies = copies.filter(|p| {
        let copy = bae_host::copies::recovered(p).is_some();
        copy && !own::wrote_once(p) && !mark(p).exists()
    });
    let made = copies.filter_map(|p| Some((left::made(&p)?, p)));
    let newest = made.filter(|(at, _)| *at >= since).max()?;
    Some(newest.1)
}

/// See [`Offer`].
fn offer_of(copy: &Path) -> Offer {
    let copy = copy.to_owned();
    match mark(&copy).exists() {
        true => Offer::Away(copy),
        false => Offer::Copy(copy),
    }
}

/// Removes the copies in the application's folder `dir` of projects without a file that are
/// older than [`UNTITLED_KEPT`], but none that the user still is to be asked about (`kept`).
fn remove_old(dir: &Path, kept: &[PathBuf]) {
    for old in own::older_than(dir, UNTITLED_KEPT) {
        if !kept.contains(&old) && !mark(&old).exists() {
            own::remove(&old);
        }
    }
}

/// The file beside a copy on this computer that holds changes the project does
/// not have.
fn mark(copy: &Path) -> PathBuf {
    let mut name = copy.as_os_str().to_owned();
    name.push(".unsaved");
    PathBuf::from(name)
}

fn unmark(copy: &Path) {
    match std::fs::remove_file(mark(copy)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            tracing::warn!("{} stays marked: {e}", copy.display());
        }
        _ => {}
    }
}

/// What the user is told about an auto-save (the shell shows it).
#[derive(Debug, PartialEq, Eq)]
pub enum Told {
    Alert(String),
    Status(String),
}

/// The first copy that fails in a row is an alert (what failed, that it is
/// tried again, that the project itself is fine); the ones failing after it
/// go to the status bar, and so does the first that works again.
pub fn tell(result: &anyhow::Result<PathBuf>, failed_before: bool, failures: u32) -> Option<Told> {
    use crate::i18n::tr;
    match result {
        Ok(_) if failed_before => Some(Told::Status(tr(WORKS_AGAIN).to_owned())),
        Ok(_) => None,
        Err(error) => {
            let error = format!("{error:#}");
            Some(if failures <= 1 {
                Told::Alert(tr(FAILED).replace("{error}", &error))
            } else {
                Told::Status(tr(FAILED_AGAIN).replace("{error}", &error))
            })
        }
    }
}

pub(crate) const FAILED: &str = "Auto-save could not save a copy of the project: {error}\n\nBAE tries again every minute until it can. The project itself is not affected; save it with File > Save.";
pub(crate) const FAILED_AGAIN: &str = "Auto-save failed again: {error}";
pub(crate) const WORKS_AGAIN: &str = "Auto-save works again.";
/// The project's folder does not answer.
pub(crate) const SILENT: &str = "The project's folder does not answer.";
/// The project's folder cannot be written.
pub(crate) const ON_THIS_COMPUTER: &str = "{error} Auto-save put a copy on this computer: {path}";
/// Asked when the project is opened ([`Offer::Away`]).
pub(crate) const LEFT_COPY: &str = "Changes made while this project's folder could not be written are in a copy on this computer:\n\n{path}\n\nOpen the copy? The project itself stays as it is.";
/// Asked at the start or when the project is opened ([`Offer::Copy`]).
pub(crate) const UNSAVED_COPY: &str = "BAE did not quit normally last time. Changes that were not saved are in a copy made {time}:\n\n{path}\n\nOpen the copy? It opens as a project that is not saved yet; no file is overwritten.";
/// Asked at the start ([`Offer::Project`]).
pub(crate) const UNSAVED_PROJECT: &str = "BAE did not quit normally last time, and “{name}” has changes that were not saved:\n\n{path}\n\nOpen the project to get them back?";
/// The button that ends the question for good ([`FORGET`]).
pub(crate) const NOT_NEEDED: &str = "Not Needed";
/// What it runs, with the `path` of the [`Offer`].
pub(crate) const FORGET: &str = "auto_save.forget_copy";
/// Every name for a copy is taken by something that is not one.
pub(crate) const IN_USE: &str = "Auto-save destination already in use: {path}";

impl Offer {
    /// The question for the user.
    pub fn alert(&self) -> PendingAlert {
        use crate::i18n::tr;
        let (text, path, open) = match self {
            Offer::Away(path) => (LEFT_COPY, path, "Open Copy"),
            Offer::Copy(path) => (UNSAVED_COPY, path, "Open Copy"),
            Offer::Project(path) => (UNSAVED_PROJECT, path, "Open Project"),
        };
        let made = left::made(path).filter(|_| matches!(self, Offer::Copy(_)));
        let made = made.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
        let time = made.map(|t| bae_ui_collab::local_time(t.as_millis() as i64));
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let text = tr(text)
            .replace("{path}", &path.display().to_string())
            .replace("{name}", &name)
            .replace("{time}", &time.unwrap_or_default());
        let mut buttons = vec![
            AlertButton::new(tr(open)).default(),
            AlertButton::new(tr("Not Now")).cancel(),
        ];
        let with = serde_json::json!({ "path": path });
        let mut then = vec![
            Some(Invocation::with_params(ids::OPEN_PROJECT, with.clone())),
            None,
        ];
        if !matches!(self, Offer::Away(_)) {
            buttons.push(AlertButton::new(tr(NOT_NEEDED)));
            then.push(Some(Invocation::with_params(FORGET, with)));
        }
        let alert = Alert::new(AlertKind::Warning, text, buttons);
        PendingAlert { alert, then }
    }
}

/// The application's folder for untitled projects' copies.
pub fn untitled_folder(app: &bae_app::App) -> Option<PathBuf> {
    app.resource::<bae_platform::AppDirs>()
        .map(|d| d.data.join(UNTITLED_FOLDER))
}

/// One project's auto-save copies: `<dir>/<name> auto-save <k>.bae`.
#[derive(Debug)]
pub struct Slots {
    dir: PathBuf,
    name: CopyName,
    max: usize,
    /// On this computer instead of the project's folder ([`Slots::local`]).
    local: bool,
    /// Copies of earlier sessions the user is still to be asked about.
    kept: Vec<PathBuf>,
}

impl Slots {
    /// The copies of the project at `location` (`None` with auto-save
    /// nowhere to go: untitled, no custom folder and no `untitled` folder).
    pub fn of(
        location: Option<&Path>,
        name: &str,
        prefs: &Preferences,
        untitled: Option<&Path>,
    ) -> Option<Slots> {
        let dir = folder(location, prefs).or_else(|| untitled.map(Path::to_owned))?;
        Some(Slots {
            dir,
            name: copy_name(location, name, prefs),
            max: prefs.int(keys::AUTO_SAVE_MAX_VERSIONS).max(1) as usize,
            local: false,
            kept: Vec::new(),
        })
    }

    /// The copies are of a project without a file: they get a name no other's have
    /// ([`bae_host::copies::free_name`]), which is `own` from the first one on.
    fn name_apart(&mut self, own: Arc<OnceLock<String>>) {
        let dir = self.dir.clone();
        let base = std::mem::replace(&mut self.name, CopyName::new(Box::new(String::new)));
        self.name = CopyName::new(Box::new(move || {
            own.get_or_init(|| bae_host::copies::free_name(&dir, &base))
                .clone()
        }));
    }

    /// The copies in the application's folder `dir` of the project at
    /// `location`, while its own folder cannot be written.
    fn local(dir: &Path, location: &Path, max: usize) -> Slots {
        let name = local_name(location);
        Slots {
            dir: dir.to_owned(),
            name: CopyName::new(Box::new(|| name)),
            max,
            local: true,
            kept: Vec::new(),
        }
    }

    /// Holds changes the project does not have, as far as anybody knows.
    fn is_marked(&self, copy: &Path) -> bool {
        self.kept.iter().any(|k| k == copy) || self.local && mark(copy).exists()
    }

    fn path(&self, k: usize) -> PathBuf {
        self.dir.join(format!("{} auto-save {k}.bae", *self.name))
    }

    /// The copies there now, oldest first: every `<name> auto-save <k>.bae`
    /// in the folder, whatever `k` (a higher maximum may have used more
    /// names); an earlier version wrote them as folders. A name taken by
    /// anything that is not a project is not one of them and is left alone.
    pub fn copies(&self) -> Vec<PathBuf> {
        bae_host::copies::copies(&self.dir, &self.name)
    }

    /// The name the next copy goes to: a free one.
    pub fn next(&self) -> Option<PathBuf> {
        let copies = self.copies();
        let stay = copies.iter().filter(|c| !self.may_go(c)).count();
        (1..=self.max + 1 + stay)
            .map(|k| self.path(k))
            .find(|p| std::fs::symlink_metadata(p).is_err())
    }

    /// [`Slots::write`] of `doc` as it is now.
    #[cfg(test)]
    pub fn save(&self, doc: &Document) -> anyhow::Result<PathBuf> {
        self.write(&doc.copy_job())
    }

    /// Writes a copy to a free name, then removes the oldest copies beyond
    /// the maximum.
    fn write(&self, job: &CopyJob) -> anyhow::Result<PathBuf> {
        // Left over from an earlier run (a lower maximum, or stopped before
        // it removed the oldest): down to `max`, so one name is free.
        self.prune(None);
        let target = self.next().ok_or_else(|| {
            anyhow::anyhow!(
                "{}",
                crate::i18n::tr(IN_USE).replace("{path}", &self.path(1).display().to_string())
            )
        })?;
        job.write(&target)?;
        own::wrote(&target);
        self.prune(Some(&target));
        Ok(target)
    }

    /// Whether the copy goes when there are too many: BAE wrote it, nobody wrote to it
    /// since, and nobody is to be asked about it.
    fn may_go(&self, copy: &Path) -> bool {
        !self.is_marked(copy) && own::is(copy)
    }

    /// Removes the oldest copies beyond the maximum (never `keep`, and none
    /// that stays, [`Slots::may_go`]).
    fn prune(&self, keep: Option<&Path>) {
        let mut copies = self.copies();
        copies.retain(|copy| self.may_go(copy));
        let extra = copies.len().saturating_sub(self.max);
        for old in copies
            .iter()
            .filter(|p| Some(p.as_path()) != keep)
            .take(extra)
        {
            own::remove(old);
            crate::document::fault::point();
        }
    }
}

#[cfg(test)]
mod tests;
