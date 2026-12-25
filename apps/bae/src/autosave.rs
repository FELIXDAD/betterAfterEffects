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
//!   custom folder.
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
//! and the last auto-save copy is what is left.

use bae_model::ColdSort as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, mpsc};
use std::time::{Duration, Instant, SystemTime};

use bae_prefs::{Preferences, keys};

use crate::document::{CopyJob, Document, ProjectState};

/// Folder created next to the project (AE: "Adobe After Effects Auto-Save").
pub const FOLDER: &str = "BAE Auto-Save";

/// Folder of untitled projects' copies in the application's data folder.
pub const UNTITLED_FOLDER: &str = "Auto-Save";

/// How soon a copy that failed is tried again (at most the interval).
pub const RETRY: Duration = Duration::from_secs(60);

/// How long a copy may take to reach the project's folder before one also goes
/// to this computer: a share that is away may not answer for minutes.
const NO_ANSWER: Duration = Duration::from_secs(20);

/// A copy being written on another thread, the state it holds, and where its
/// project is.
struct Running {
    rx: mpsc::Receiver<anyhow::Result<Written>>,
    state: ProjectState,
    project: Option<PathBuf>,
}

/// A copy, and whether it had to go to the application's folder instead of
/// the project's.
struct Written {
    copy: PathBuf,
    local: bool,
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
    /// The last copy had to go to the application's folder.
    away: bool,
    /// The marked copy this session made there, and of which project.
    local: Option<(PathBuf, PathBuf)>,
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
            away: false,
            local: None,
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

    /// When the next auto-save is due (`None`: auto-save is off); sooner
    /// after a copy that failed.
    pub fn deadline(&self, prefs: &Preferences) -> Option<Instant> {
        let minutes = prefs.auto_save_minutes()?;
        let interval = Duration::from_secs(minutes * 60);
        let wait = if self.failures > 0 || self.away {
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

    /// The last copy is on this computer: the project's folder could not be
    /// written.
    pub fn is_away(&self) -> bool {
        self.away
    }

    /// Call when everything in `doc` may have been saved, sent or given up: its
    /// copy on this computer is an older version like any other then, and
    /// stays as one.
    pub fn settle(&mut self, doc: &Document) {
        let settled = self.local.as_ref().is_some_and(|(project, _)| {
            doc.location() == Some(project) && (doc.gives_up_changes() || !doc.is_dirty())
        });
        if settled && let Some((_, copy)) = self.local.take() {
            self.away = false;
            unmark(&copy);
        }
    }

    /// The newest copy on this computer with changes the project at `location`
    /// never got: made while its folder could not be reached, by a session that
    /// ended then.
    pub fn left_copy(&self, location: &Path) -> Option<PathBuf> {
        let slots = Slots::local(self.untitled.as_deref()?, location, 1);
        let copies = slots.copies();
        copies.into_iter().rev().find(|copy| slots.is_marked(copy))
    }

    /// The project at `path` was opened: if that is a marked copy, the user
    /// has it.
    pub fn opened(&self, path: &Path) {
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
            return Some(self.done(result, running.state, running.project));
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
        let slots = Slots::of(
            doc.location(),
            &doc.display_name(),
            prefs,
            self.untitled.as_deref(),
        )?;
        let project = doc.location().map(Path::to_owned);
        let local = self.untitled.as_deref().zip(doc.location());
        let local = local.map(|(dir, at)| Slots::local(dir, at, slots.max));
        let job = Arc::new(doc.copy_job());
        let writing = self.writing.clone();
        let copy = move || write(slots, local, &job, writing);
        let Some(wake) = self.wake.clone() else {
            return Some(self.done(copy(), state, project));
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
                self.running = Some(Running { rx, state, project });
                None
            }
            Err(error) => Some(self.done(Err(error.into()), state, project)),
        }
    }

    fn done(
        &mut self,
        result: anyhow::Result<Written>,
        state: ProjectState,
        project: Option<PathBuf>,
    ) -> anyhow::Result<PathBuf> {
        let written = match result {
            Ok(written) => written,
            Err(error) => {
                self.failures += 1;
                return Err(error);
            }
        };
        self.copied = Some(state);
        self.failures = 0;
        self.away = written.local;
        if written.local
            && let Some(project) = project
        {
            // The new one holds what the one before it did.
            if let Some((of, before)) = &self.local
                && *of == project
            {
                unmark(before);
            }
            self.local = Some((project, written.copy.clone()));
        }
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
        return Ok(Written { copy, local: false });
    };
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
        Ok(copy) => return Ok(Written { copy, local: false }),
        Err(error) => error,
    };
    match local.write(&job.in_memory()) {
        Ok(copy) => {
            tracing::warn!("the auto-save copy goes to this computer: {error:#}");
            if let Err(error) = std::fs::write(mark(&copy), b"") {
                tracing::warn!("{} cannot be marked: {error}", copy.display());
            }
            Ok(Written { copy, local: true })
        }
        Err(own) => {
            tracing::warn!("nor can the copy be written on this computer: {own:#}");
            Err(error)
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
pub(crate) const ON_THIS_COMPUTER: &str =
    "The project's folder cannot be reached. Auto-save put a copy on this computer: {path}";
/// Asked when the project is opened ([`AutoSave::left_copy`]).
pub(crate) const LEFT_COPY: &str = "Changes made while this project's folder could not be reached are in a copy on this computer:\n\n{path}\n\nOpen the copy? The project itself stays as it is.";
/// Every name for a copy is taken by something that is not one.
pub(crate) const IN_USE: &str = "Auto-save destination already in use: {path}";

/// The application's folder for untitled projects' copies.
pub fn untitled_folder(app: &bae_app::App) -> Option<PathBuf> {
    app.resource::<bae_platform::AppDirs>()
        .map(|d| d.data.join(UNTITLED_FOLDER))
}

/// The auto-save folder of the project at `location`: the custom folder of
/// the preferences, else "BAE Auto-Save" next to the project (`None` for an
/// untitled project without a custom folder).
pub fn folder(location: Option<&Path>, prefs: &Preferences) -> Option<PathBuf> {
    match custom_folder(prefs) {
        Some(dir) => Some(dir),
        None => Some(location?.parent()?.join(FOLDER)),
    }
}

fn custom_folder(prefs: &Preferences) -> Option<PathBuf> {
    (prefs.str(keys::AUTO_SAVE_LOCATION) == keys::CUSTOM_LOCATION
        && !prefs.str(keys::AUTO_SAVE_FOLDER).is_empty())
    .then(|| PathBuf::from(prefs.str(keys::AUTO_SAVE_FOLDER)))
}

/// How a project's copies are named in `folder(location)`: the file name
/// (a `.bae` without its extension), with a tag of the full path in
/// a custom folder; `name` for an untitled project. The first look at it
/// resolves the path on disk: not on the UI thread.
pub fn copy_name(location: Option<&Path>, name: &str, prefs: &Preferences) -> CopyName {
    let Some(path) = location else {
        let name = name.to_owned();
        return CopyName::new(Box::new(|| name));
    };
    let base = base_name(path, name);
    let tagged = custom_folder(prefs).is_some().then(|| path.to_owned());
    CopyName::new(Box::new(move || match tagged {
        Some(path) => {
            let full = std::fs::canonicalize(&path).unwrap_or(path);
            format!("{base} {}", path_tag(&full))
        }
        None => base,
    }))
}

/// How the copies on this computer of the project at `path` are named, while
/// those in its folder cannot be written. Asks no disk about the project: the
/// share it is on may not answer.
pub fn local_name(path: &Path) -> String {
    format!("{} {}", base_name(path, ""), path_tag(path))
}

fn base_name(path: &Path, name: &str) -> String {
    let base = if path.extension().is_some_and(|e| e == "bae") {
        path.file_stem()
    } else {
        path.file_name()
    }
    .map_or_else(|| name.to_owned(), |s| s.to_string_lossy().into_owned());
    // The copies' names are longer than the project's.
    bae_model::project::shortened(&base, 120).unwrap_or(base)
}

/// See [`copy_name`].
pub type CopyName = LazyLock<String, Box<dyn FnOnce() -> String + Send>>;

/// Eight hex digits of the project's absolute path (FNV-1a: the same in
/// every build and on every machine).
fn path_tag(full: &Path) -> String {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in full.to_string_lossy().bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    format!("{hash:08x}")
}

/// One project's auto-save copies: `<dir>/<name> auto-save <k>.bae`.
#[derive(Debug)]
pub struct Slots {
    dir: PathBuf,
    name: CopyName,
    max: usize,
    /// On this computer instead of the project's folder ([`Slots::local`]).
    local: bool,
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
        })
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
        }
    }

    /// Holds changes the project does not have, as far as anybody knows.
    fn is_marked(&self, copy: &Path) -> bool {
        self.local && mark(copy).exists()
    }

    fn path(&self, k: usize) -> PathBuf {
        self.dir.join(format!("{} auto-save {k}.bae", *self.name))
    }

    /// The copies there now, oldest first: every `<name> auto-save <k>.bae`
    /// in the folder, whatever `k` (a higher maximum may have used more
    /// names); an earlier version wrote them as folders. A name taken by
    /// anything that is not a project is not one of them and is left alone.
    pub fn copies(&self) -> Vec<PathBuf> {
        let prefix = format!("{} auto-save ", *self.name);
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut found: Vec<(SystemTime, PathBuf)> = entries
            .flatten()
            .filter(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                name.strip_prefix(&prefix)
                    .and_then(|rest| rest.strip_suffix(".bae"))
                    .is_some_and(|k| !k.is_empty() && k.bytes().all(|b| b.is_ascii_digit()))
            })
            .filter_map(|e| {
                let p = e.path();
                let written = if e.file_type().ok()?.is_dir() {
                    std::fs::metadata(p.join("project.json"))
                } else if bae_model::project::file_id(&p).is_some() {
                    e.metadata()
                } else {
                    return None;
                };
                Some((written.and_then(|m| m.modified()).ok()?, p))
            })
            .collect();
        found.cold_sort();
        found.into_iter().map(|(_, p)| p).collect()
    }

    /// The name the next copy goes to: a free one.
    pub fn next(&self) -> Option<PathBuf> {
        let marked = match self.local {
            true => self.copies().iter().filter(|c| self.is_marked(c)).count(),
            false => 0,
        };
        (1..=self.max + 1 + marked)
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
        self.prune(Some(&target));
        Ok(target)
    }

    /// Removes the oldest copies beyond the maximum (never `keep`, and none
    /// that is marked).
    fn prune(&self, keep: Option<&Path>) {
        let mut copies = self.copies();
        copies.retain(|copy| !self.is_marked(copy));
        let extra = copies.len().saturating_sub(self.max);
        for old in copies
            .iter()
            .filter(|p| Some(p.as_path()) != keep)
            .take(extra)
        {
            let removed = if old.is_dir() {
                std::fs::remove_dir_all(old)
            } else {
                std::fs::remove_file(old)
            };
            if let Err(error) = removed {
                tracing::warn!("could not remove {}: {error}", old.display());
            }
            crate::document::fault::point();
        }
    }
}

#[cfg(test)]
mod tests;
