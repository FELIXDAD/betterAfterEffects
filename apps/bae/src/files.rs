//! File ▸ New Project / Open Project / Close Project / Save / Save As, and the
//! unsaved-changes question before a project goes away (close, new, open, quit).
//!
//! The flows only talk to the user through [`FileDialogs`]: the shell passes the
//! native dialogs (`shell::dialogs`), tests pass scripted answers and paths, and
//! smoke tests pass [`NoDialogs`] so nothing ever blocks. Shortcuts follow AE:
//! New Project Cmd/Ctrl+Alt+N, Open Cmd/Ctrl+O, Save Cmd/Ctrl+S, Save As
//! Cmd/Ctrl+Shift+S (`bae_ui::presets::ae_keymap`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bae_ui::Invocation;
use bae_ui::action::ids;

use crate::document::Document;
use crate::i18n::tr;

/// The answer to "Save changes before closing?".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnsavedChoice {
    Save,
    DontSave,
    Cancel,
}

/// The answer to "Some changes have not been synced" before quitting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnsyncedChoice {
    SaveAs,
    QuitAnyway,
    Cancel,
}

/// How long quitting waits for shared links to finish sending, all of them
/// together.
pub const CLOSE_WAIT: Duration = Duration::from_secs(5);

/// Why Save As does not replace a shared project's folder (`{file}`: it).
pub const SHARED_PROJECT: &str = "“{file}” is a shared project. Replacing it would delete the edits and versions of everyone working on it. Choose another name.";

/// The dialogs the file commands need.
pub trait FileDialogs {
    /// Choose a project to open: a `.bae` folder or a `.baez` file (or the
    /// `project.json` inside a `.bae` folder), or an After Effects project
    /// (`.aep`). `None` = cancelled.
    fn pick_project(&mut self) -> Option<PathBuf>;
    /// Choose where to save; `name` is the suggested file name, `dir` the folder
    /// to start in. `None` = cancelled.
    fn pick_save_path(&mut self, name: &str, dir: Option<&Path>) -> Option<PathBuf>;
    /// Ask whether to save the changes to project `name` before it is closed.
    fn ask_unsaved(&mut self, name: &str) -> UnsavedChoice;
    /// Ask whether to replace the existing project `name` (Save As onto it).
    /// `true` = replace.
    fn confirm_replace(&mut self, name: &str) -> bool;
    /// Whether the save dialog itself already asked before returning an existing
    /// project's path (macOS app bundle: `.bae` is a package there, a file to the
    /// save panel). Then [`confirm_replace`](Self::confirm_replace) is not asked
    /// again.
    fn save_dialog_confirms_replace(&self) -> bool {
        false
    }
    /// Ask whether to drop the changes and reload the last saved version
    /// (File > Revert). `true` = revert.
    fn confirm_revert(&mut self) -> bool {
        false
    }
    /// Before quitting: some changes to project `name` may not have reached
    /// the shared folder or hub. `can_save`: Save As can keep them (they are
    /// the open project's), else only Quit Anyway or Cancel.
    fn ask_unsynced(&mut self, name: &str, can_save: bool) -> UnsyncedChoice {
        let _ = can_save;
        tracing::warn!("{name} has changes that may not be synced and no dialog can ask");
        UnsyncedChoice::Cancel
    }
    /// Before quitting, when [`Self::ask_unsynced`] is not asked (any more:
    /// the links finished since): the answer given to it earlier in this
    /// quit, if any, used up so the answers after it keep their places.
    fn replayed_unsynced(&mut self) -> Option<UnsyncedChoice> {
        None
    }
    /// Tell the user something failed.
    fn error(&mut self, message: &str);
}

/// Dialogs that never block: pickers are cancelled, unsaved changes are kept
/// (the close is cancelled), errors are logged. Smoke tests and platforms without
/// native dialogs.
#[derive(Debug, Default)]
pub struct NoDialogs;

impl FileDialogs for NoDialogs {
    fn pick_project(&mut self) -> Option<PathBuf> {
        tracing::warn!("no file dialog available; open a project with `bae <path>`");
        None
    }

    fn pick_save_path(&mut self, _name: &str, _dir: Option<&Path>) -> Option<PathBuf> {
        tracing::warn!("no file dialog available; the project was not saved");
        None
    }

    fn ask_unsaved(&mut self, name: &str) -> UnsavedChoice {
        tracing::warn!("{name} has unsaved changes and no dialog can ask about them");
        UnsavedChoice::Cancel
    }

    fn confirm_replace(&mut self, name: &str) -> bool {
        tracing::warn!("{name} exists and no dialog can ask to replace it; not saved");
        false
    }

    fn error(&mut self, message: &str) {
        tracing::error!("{message}");
    }
}

/// One answer of a file command's run, kept in the command's `answers`
/// parameter so the command runs again up to where it stopped.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// A file dialog's path (`None`: cancelled).
    Picked(Option<PathBuf>),
    Save,
    DontSave,
    Replace,
    Revert,
    SaveAs,
    QuitAnyway,
}

/// The question a run stopped at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Question {
    /// Save changes to the project before closing?
    Unsaved(String),
    /// Replace the existing project of that name?
    Replace(String),
    /// Revert to the last saved version?
    Revert,
    /// Quit although some changes may not have been synced?
    Unsynced { name: String, can_save: bool },
}

/// The parameter that carries a command's [`Answer`]s.
pub const ANSWERS: &str = "answers";

/// The app's file dialogs: the file pickers are `pickers`' (native), every
/// question is an AE-style alert ([`bae_ui::dialog::alert`]). The UI cannot wait
/// for an answer, so a run with no answer yet stops there as if cancelled (no
/// flow changes anything before it asks, except that Quit closes a shared
/// link to learn what did not get through and opens it again when it does
/// not quit: [`confirm_unsynced`]) and [`Self::alerts`] gives the alert,
/// whose buttons run the command again with the answers so far plus theirs:
/// paths already picked are not asked for again. Errors become OK alerts.
pub struct Asking<'a> {
    pickers: &'a mut dyn FileDialogs,
    replay: std::collections::VecDeque<Answer>,
    answered: Vec<Answer>,
    asked: Option<Question>,
    errors: Vec<String>,
}

impl<'a> Asking<'a> {
    /// The dialogs for a run of `inv` (with the answers it carries).
    pub fn new(pickers: &'a mut dyn FileDialogs, inv: &Invocation) -> Self {
        let replay = inv
            .params
            .get(ANSWERS)
            .and_then(|a| serde_json::from_value::<Vec<Answer>>(a.clone()).ok())
            .unwrap_or_default();
        Asking {
            pickers,
            replay: replay.into(),
            answered: Vec::new(),
            asked: None,
            errors: Vec::new(),
        }
    }

    /// The next replayed answer when `matches` it; else the question is
    /// asked (`None`). A replay that no longer fits is dropped.
    fn answer(&mut self, question: Question, matches: impl Fn(&Answer) -> bool) -> Option<Answer> {
        if self.asked.is_some() {
            return None;
        }
        match self.replay.pop_front() {
            Some(answer) if matches(&answer) => {
                self.answered.push(answer.clone());
                Some(answer)
            }
            _ => {
                self.replay.clear();
                self.asked = Some(question);
                None
            }
        }
    }

    fn pick(
        &mut self,
        show: impl FnOnce(&mut dyn FileDialogs) -> Option<PathBuf>,
    ) -> Option<PathBuf> {
        if self.asked.is_some() {
            return None;
        }
        let path = match self.replay.pop_front() {
            Some(Answer::Picked(path)) => path,
            _ => {
                self.replay.clear();
                show(&mut *self.pickers)
            }
        };
        self.answered.push(Answer::Picked(path.clone()));
        path
    }

    /// What to show after the run: an alert per error, then the question with
    /// the command again for each button that goes on (Cancel: nothing).
    pub fn alerts(self, inv: &Invocation) -> Vec<crate::ui::PendingAlert> {
        use bae_ui::dialog::{Alert, AlertButton, AlertKind};
        let mut out: Vec<crate::ui::PendingAlert> = self
            .errors
            .iter()
            .map(|message| {
                crate::ui::PendingAlert::new(Alert::ok(AlertKind::Error, message.as_str()))
            })
            .collect();
        let Some(question) = self.asked else {
            return out;
        };
        let cancel = || AlertButton::new(tr("Cancel")).cancel();
        let (message, buttons, answers) = match &question {
            Question::Unsaved(name) => (
                tr("Save changes to “{}” before closing?").replace("{}", name),
                vec![
                    AlertButton::new(tr("Save")).key('S').default(),
                    AlertButton::new(tr("Don't Save")).key('D'),
                    cancel(),
                ],
                vec![Some(Answer::Save), Some(Answer::DontSave), None],
            ),
            Question::Replace(name) => (
                format!(
                    "{}\n\n{}",
                    tr("“{}” already exists. Do you want to replace it?").replace("{}", name),
                    tr("The existing project is replaced. This cannot be undone.")
                ),
                vec![AlertButton::new(tr("Replace")).key('R').default(), cancel()],
                vec![Some(Answer::Replace), None],
            ),
            Question::Revert => (
                tr("Revert the project to the last saved version? All changes will be lost.")
                    .to_owned(),
                vec![AlertButton::new(tr("Revert")).key('R').default(), cancel()],
                vec![Some(Answer::Revert), None],
            ),
            Question::Unsynced { name, can_save } => {
                let message = tr(UNSYNCED_AT_QUIT).replace("{}", name);
                if *can_save {
                    (
                        message,
                        vec![
                            AlertButton::new(tr("Save As...")).key('S').default(),
                            AlertButton::new(tr(QUIT_ANYWAY)).key('A'),
                            cancel(),
                        ],
                        vec![Some(Answer::SaveAs), Some(Answer::QuitAnyway), None],
                    )
                } else {
                    (
                        message,
                        vec![AlertButton::new(tr(QUIT_ANYWAY)).key('A'), cancel()],
                        vec![Some(Answer::QuitAnyway), None],
                    )
                }
            }
        };
        let then = answers
            .into_iter()
            .map(|answer| {
                let mut answered = self.answered.clone();
                answered.push(answer?);
                let mut again = inv.clone();
                if !again.params.is_object() {
                    again.params = serde_json::json!({});
                }
                again.params[ANSWERS] = serde_json::to_value(answered).unwrap();
                Some(again)
            })
            .collect();
        out.push(crate::ui::PendingAlert {
            alert: Alert::new(AlertKind::Warning, message, buttons),
            then,
        });
        out
    }
}

impl FileDialogs for Asking<'_> {
    fn pick_project(&mut self) -> Option<PathBuf> {
        self.pick(|d| d.pick_project())
    }

    fn pick_save_path(&mut self, name: &str, dir: Option<&Path>) -> Option<PathBuf> {
        self.pick(|d| d.pick_save_path(name, dir))
    }

    fn ask_unsaved(&mut self, name: &str) -> UnsavedChoice {
        let question = Question::Unsaved(name.to_owned());
        match self.answer(question, |a| matches!(a, Answer::Save | Answer::DontSave)) {
            Some(Answer::Save) => UnsavedChoice::Save,
            Some(_) => UnsavedChoice::DontSave,
            None => UnsavedChoice::Cancel,
        }
    }

    fn confirm_replace(&mut self, name: &str) -> bool {
        let question = Question::Replace(name.to_owned());
        self.answer(question, |a| *a == Answer::Replace).is_some()
    }

    fn save_dialog_confirms_replace(&self) -> bool {
        self.pickers.save_dialog_confirms_replace()
    }

    fn confirm_revert(&mut self) -> bool {
        self.answer(Question::Revert, |a| *a == Answer::Revert)
            .is_some()
    }

    fn ask_unsynced(&mut self, name: &str, can_save: bool) -> UnsyncedChoice {
        let question = Question::Unsynced {
            name: name.to_owned(),
            can_save,
        };
        match self.answer(question, |a| {
            *a == Answer::QuitAnyway || (can_save && *a == Answer::SaveAs)
        }) {
            Some(Answer::SaveAs) => UnsyncedChoice::SaveAs,
            Some(_) => UnsyncedChoice::QuitAnyway,
            None => UnsyncedChoice::Cancel,
        }
    }

    fn replayed_unsynced(&mut self) -> Option<UnsyncedChoice> {
        if self.asked.is_some() {
            return None;
        }
        let choice = match self.replay.front()? {
            Answer::SaveAs => UnsyncedChoice::SaveAs,
            Answer::QuitAnyway => UnsyncedChoice::QuitAnyway,
            _ => return None,
        };
        let answer = self.replay.pop_front()?;
        self.answered.push(answer);
        Some(choice)
    }

    fn error(&mut self, message: &str) {
        tracing::error!("{message}");
        self.errors.push(message.to_owned());
    }
}

/// What a file command did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileOutcome {
    /// Another project is open now (new, open, close): the shell resets the
    /// session state that belonged to the old one.
    Replaced,
    /// Open Project: the unsaved changes were dealt with (AE asks before it
    /// reads); the shell reads the project on a worker ([`read_project`])
    /// and opens it when ready. One that does not open leaves the open
    /// project as it is.
    Read(PathBuf),
    /// The project was written.
    Saved,
    /// The user cancelled a dialog or the unsaved-changes question.
    Cancelled,
    /// It failed; the error was reported through [`FileDialogs::error`].
    Failed,
}

/// Whether `id` is one of the file commands [`run`] handles.
pub fn is_file_command(id: &str) -> bool {
    matches!(
        id,
        ids::NEW_PROJECT
            | ids::OPEN_PROJECT
            | ids::CLOSE_PROJECT
            | ids::SAVE
            | ids::SAVE_AS
            | ids::SAVE_A_COPY
            | ids::INCREMENT_AND_SAVE
            | ids::REVERT
    )
}

/// Commands that must see every edit made before them: the file commands (a
/// save must contain the value just typed) and Quit (the unsaved-changes question
/// must know about it).
pub fn waits_for_edits(id: &str) -> bool {
    is_file_command(id) || id == ids::QUIT
}

/// Holds file commands and Quit back until the edits before them are in the
/// project.
///
/// Two orderings would otherwise lose the last edit (the timeline shows it, the
/// saved file does not):
///
/// * In one UI frame, shortcuts are read before the panels draw, so typing a
///   value, Enter and Cmd/Ctrl+S in quick succession yields `[file.save,
///   attr.set_at]`. The gate runs the batch's other commands first. (macOS menu
///   clicks and key equivalents are queued behind the last frame's edits too.)
/// * Cmd/Ctrl+S while a value field is still being edited: the field commits
///   only when it loses focus (Enter or a click elsewhere, AE's rule). The shell
///   then ends the edit ([`Admitted::stop_editing`]), draws one more frame — in
///   which the field commits — and only then runs the held commands.
#[derive(Debug, Default)]
pub struct CommitGate {
    held: Vec<Invocation>,
    /// UI pass counter value when the shell was asked to end the edit; the held
    /// commands run after a later pass.
    after_pass: Option<u64>,
}

/// What [`CommitGate::admit`] lets through.
#[derive(Debug, Default, PartialEq)]
pub struct Admitted {
    /// Run these now, in order.
    pub run: Vec<Invocation>,
    /// End the text edit in progress and draw another frame.
    pub stop_editing: bool,
}

impl CommitGate {
    /// Take a batch of invocations collected since the last call. `editing`: a
    /// widget has keyboard focus (a value is being typed); `pass`: how many UI
    /// frames have run so far.
    pub fn admit(&mut self, batch: Vec<Invocation>, editing: bool, pass: u64) -> Admitted {
        let (held, mut run): (Vec<_>, Vec<_>) =
            batch.into_iter().partition(|inv| waits_for_edits(&inv.id));
        self.held.extend(held);
        let mut stop_editing = false;
        if !self.held.is_empty() {
            match self.after_pass {
                // The frame that commits the edit has not run yet.
                Some(asked) if pass <= asked => {}
                None if editing => {
                    self.after_pass = Some(pass);
                    stop_editing = true;
                }
                _ => {
                    self.after_pass = None;
                    run.append(&mut self.held);
                }
            }
        }
        Admitted { run, stop_editing }
    }

    /// Commands are held for a frame.
    pub fn is_waiting(&self) -> bool {
        !self.held.is_empty()
    }

    /// Let the held commands go without waiting for the frame (the window did
    /// not redraw in time, e.g. while minimized).
    pub fn release(&mut self) -> Vec<Invocation> {
        self.after_pass = None;
        std::mem::take(&mut self.held)
    }
}

/// Run a file command (see [`is_file_command`]); `None` for other ids.
/// `file.open_project` opens `{"path": …}` without a dialog when given.
pub fn run(
    doc: &mut Document,
    dialogs: &mut dyn FileDialogs,
    inv: &Invocation,
    new_template: Option<&Path>,
) -> Option<FileOutcome> {
    Some(match inv.id.as_str() {
        ids::NEW_PROJECT | ids::CLOSE_PROJECT => {
            if inv.id == ids::NEW_PROJECT
                && let Some(path) = new_template
            {
                match Document::load_template(path) {
                    Ok(opened) => {
                        if !confirm_discard(doc, dialogs) {
                            return Some(FileOutcome::Cancelled);
                        }
                        doc.replace(opened);
                        return Some(FileOutcome::Replaced);
                    }
                    // A missing or broken template still gives a new project:
                    // a blank one, after saying why.
                    Err(error) => dialogs.error(&format!(
                        "{}\n\n{}",
                        tr("The project template could not be opened. A blank project is created instead."),
                        crate::file_error::describe_open(path, &error)
                    )),
                }
            }
            // AE: Close Project leaves an empty untitled project. A script's
            // `project.close(CloseOptions…)` discards or saves without asking.
            match inv.params.get("changes").and_then(|c| c.as_str()) {
                Some("discard") => {}
                Some("save") if doc.is_dirty() => {
                    if !matches!(save(doc, dialogs), FileOutcome::Saved) {
                        return Some(FileOutcome::Cancelled);
                    }
                }
                Some("save") => {}
                _ => {
                    if !confirm_discard(doc, dialogs) {
                        return Some(FileOutcome::Cancelled);
                    }
                }
            }
            doc.new_project();
            FileOutcome::Replaced
        }
        ids::OPEN_PROJECT => {
            let path = inv
                .params
                .get("path")
                .and_then(|p| p.as_str())
                .map(PathBuf::from);
            open(doc, dialogs, path)
        }
        ids::SAVE => save(doc, dialogs),
        ids::SAVE_AS => save_as(doc, dialogs),
        ids::SAVE_A_COPY => save_a_copy(doc, dialogs),
        ids::INCREMENT_AND_SAVE => increment_and_save(doc, dialogs),
        ids::REVERT => revert(doc, dialogs),
        _ => return None,
    })
}

/// Before the open project goes away (close, new, open, quit): when it has
/// unsaved changes, ask Save / Don't Save / Cancel. `true` = go ahead (saved or
/// discarded), `false` = keep the project open.
pub fn confirm_discard(doc: &mut Document, dialogs: &mut dyn FileDialogs) -> bool {
    if !doc.is_dirty() {
        return true;
    }
    match dialogs.ask_unsaved(&doc.display_name()) {
        UnsavedChoice::Save => save(doc, dialogs) == FileOutcome::Saved,
        UnsavedChoice::DontSave => true,
        UnsavedChoice::Cancel => false,
    }
}

/// The question before quitting with changes the shared place may not
/// have (`{}`: the project).
pub const UNSYNCED_AT_QUIT: &str =
    "Some changes to “{}” may not have been synced. If you quit now, they may be lost.";

/// The button that quits all the same.
pub const QUIT_ANYWAY: &str = "Quit Anyway";

/// What [`confirm_unsynced`] decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BeforeQuit {
    /// Nothing may be lost: go on to the unsaved-changes question.
    Proceed,
    /// Quit; what was not synced is given up (that is all a shared
    /// project's unsaved changes are, so no second question).
    Quit,
    /// Keep the app open.
    Stay,
}

/// Before quitting (spec 7.7): a shared project's link closes now, while
/// quitting can still be cancelled, and every link still closing gets up to
/// `wait` (one deadline for all; a link waited for before in this quit is
/// not waited for again). A link that failed is told. When some changes may
/// not have arrived, ask: Save As / Quit Anyway / Cancel when they are the
/// open project's (not synced, or its link still writing), Quit Anyway /
/// Cancel when only another project's link is still writing.
pub fn confirm_unsynced(
    doc: &mut Document,
    dialogs: &mut dyn FileDialogs,
    wait: Duration,
) -> BeforeQuit {
    let closing = doc.work_offline();
    doc.keep_closing(closing, true);
    doc.wait_closings(Instant::now() + wait);
    let failed = doc.reap_closings();
    for message in &failed {
        dialogs.error(message);
    }
    // Working offline (the link just closed, or before), the project's
    // unsaved changes are exactly what the shared place does not have.
    let shared_unsaved = doc.sharing().is_some() && doc.is_dirty();
    let choice = if shared_unsaved || doc.open_closing() {
        // Its own link still writing (a stalled NAS): the edits are still
        // here, Save As keeps them.
        dialogs.ask_unsynced(&doc.display_name(), true)
    } else if let Some(name) = doc.closing_names().first() {
        // Another project's link still writing: it may finish, or not.
        dialogs.ask_unsynced(name, false)
    } else if !failed.is_empty() {
        // Show what failed; the next Quit goes on.
        return BeforeQuit::Stay;
    } else if dialogs.replayed_unsynced() == Some(UnsyncedChoice::SaveAs) {
        // Asked earlier in this quit; the links finished since.
        UnsyncedChoice::SaveAs
    } else {
        return BeforeQuit::Proceed;
    };
    match choice {
        UnsyncedChoice::SaveAs => {
            if save_as(doc, dialogs) == FileOutcome::Saved {
                BeforeQuit::Proceed
            } else {
                BeforeQuit::Stay
            }
        }
        UnsyncedChoice::QuitAnyway if shared_unsaved => BeforeQuit::Quit,
        UnsyncedChoice::QuitAnyway => BeforeQuit::Proceed,
        UnsyncedChoice::Cancel => BeforeQuit::Stay,
    }
}

/// Open a project (asking for it when `path` is `None`): the unsaved-changes
/// question, then [`FileOutcome::Read`].
pub fn open(
    doc: &mut Document,
    dialogs: &mut dyn FileDialogs,
    path: Option<PathBuf>,
) -> FileOutcome {
    let Some(path) = path.or_else(|| dialogs.pick_project()) else {
        return FileOutcome::Cancelled;
    };
    if !confirm_discard(doc, dialogs) {
        return FileOutcome::Cancelled;
    }
    FileOutcome::Read(path)
}

/// Reads the project Open Project chose ([`FileOutcome::Read`]): a BAE one,
/// or an After Effects one with the report of what it could not bring over.
pub fn read_project(
    path: &Path,
    effects: bae_interop_ae::EffectLookup<'_>,
) -> anyhow::Result<(bae_package::OpenedProject, Option<crate::document::AeRead>)> {
    if is_ae_project(path) {
        let (opened, report) = Document::load_ae(path, effects)?;
        Ok((opened, Some(report)))
    } else {
        Ok((Document::load(path)?, None))
    }
}

/// The alert text when `path` does not open.
pub fn open_error(path: &Path, error: &anyhow::Error) -> String {
    format!(
        "{}\n\n{}",
        tr("Could not open the project."),
        crate::file_error::describe_open(path, error)
    )
}

/// An After Effects project file.
pub fn is_ae_project(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(bae_interop_ae::AEP_EXTENSION))
        && !path.is_dir()
}

pub fn template_path(prefs: &bae_prefs::Preferences) -> Option<&Path> {
    let path = prefs.str("project.project_template");
    (prefs.bool("project.new_project_loads_template") && !path.is_empty()).then(|| Path::new(path))
}

/// Save to the current location; an untitled project asks where (Save As).
pub fn save(doc: &mut Document, dialogs: &mut dyn FileDialogs) -> FileOutcome {
    if doc.location().is_none() {
        return save_as(doc, dialogs);
    }
    match doc.save() {
        Ok(()) => FileOutcome::Saved,
        Err(error) => {
            let location = doc.location().map(Path::to_owned).unwrap_or_default();
            report_save_error(dialogs, &location, &error);
            FileOutcome::Failed
        }
    }
}

/// Ask for a project folder, package, or AE project.
pub fn save_as(doc: &mut Document, dialogs: &mut dyn FileDialogs) -> FileOutcome {
    let location = doc.location().map(Path::to_owned);
    let name = location
        .as_deref()
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| format!("{}.bae", tr("Untitled Project")));
    let dir = location.as_deref().and_then(Path::parent);
    let Some(picked) = dialogs.pick_save_path(&name, dir) else {
        return FileOutcome::Cancelled;
    };
    let native_confirmed = dialogs.save_dialog_confirms_replace();
    save_picked(doc, dialogs, picked, native_confirmed)
}

pub(crate) fn save_picked(
    doc: &mut Document,
    dialogs: &mut dyn FileDialogs,
    picked: PathBuf,
    native_confirmed: bool,
) -> FileOutcome {
    let location = doc.location().map(Path::to_owned);
    let picked = with_project_extension(picked);
    // Issue #126: a path inside an existing `.bae` project folder (Windows save
    // dialogs walk into such folders) means that project — never a project
    // nested in another.
    let path = save_target(&picked);
    let is_open_project = location
        .as_deref()
        .is_some_and(|l| crate::document::same_path(l, &path));
    if is_ae_project(&path)
        && path.exists()
        && !is_open_project
        && !native_confirmed
        && !dialogs.confirm_replace(&path.file_name().expect("file").to_string_lossy())
    {
        return FileOutcome::Cancelled;
    }
    let result = if is_bae_project_dir(&path) && !is_open_project {
        // #737 D: a shared folder keeps everyone's edits and versions since
        // its last save in `updates/`; replacing it deletes them. Refused
        // even when the save panel or a script already said "replace".
        if crate::collab::was_shared(&path) {
            dialogs.error(&format!(
                "{}\n\n{}",
                tr("Could not save the project."),
                tr(SHARED_PROJECT).replace("{file}", &path.display().to_string())
            ));
            return FileOutcome::Failed;
        }
        let native_asked = path == picked && native_confirmed;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !native_asked && !dialogs.confirm_replace(&name) {
            return FileOutcome::Cancelled;
        }
        doc.save_as_replacing(&path)
    } else if is_foreign_folder(&path) {
        dialogs.error(&format!(
            "{}\n\n{}",
            tr("Could not save the project."),
            tr("“{file}” is a folder but not a BAE project. Choose another name.")
                .replace("{file}", &path.display().to_string())
        ));
        return FileOutcome::Failed;
    } else {
        doc.save_as(&path)
    };
    match result {
        Ok(()) => {
            tracing::info!("saved {}", path.display());
            FileOutcome::Saved
        }
        Err(error) => {
            report_save_error(dialogs, &path, &error);
            FileOutcome::Failed
        }
    }
}

/// Save a Copy: ask for a location and write the project there; the open
/// project keeps its location and its unsaved state (AE).
pub fn save_a_copy(doc: &Document, dialogs: &mut dyn FileDialogs) -> FileOutcome {
    let location = doc.location().map(Path::to_owned);
    let stem = location
        .as_deref()
        .and_then(Path::file_stem)
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| tr("Untitled Project").to_owned());
    let name = format!("{stem} {}.bae", tr("copy"));
    let dir = location.as_deref().and_then(Path::parent);
    let Some(picked) = dialogs.pick_save_path(&name, dir) else {
        return FileOutcome::Cancelled;
    };
    let path = save_target(&with_project_extension(picked));
    if location
        .as_deref()
        .is_some_and(|l| crate::document::same_path(l, &path))
        || is_bae_project_dir(&path)
        || (is_ae_project(&path) && path.exists())
        || is_foreign_folder(&path)
    {
        // A copy never replaces a project (the open one or another).
        dialogs.error(&format!(
            "{}\n\n{}",
            tr("Could not save the project."),
            tr("“{file}” already exists. Choose another name.")
                .replace("{file}", &path.display().to_string())
        ));
        return FileOutcome::Failed;
    }
    match doc.save_a_copy(&path) {
        Ok(()) => {
            tracing::info!("saved a copy at {}", path.display());
            FileOutcome::Saved
        }
        Err(error) => {
            report_save_error(dialogs, &path, &error);
            FileOutcome::Failed
        }
    }
}

/// Increment and Save (AE): save next to the project under its name with the
/// next number (“Project 2.bae”, then “Project 3.bae”) and go on working in
/// that file. An untitled project asks where first (Save As).
pub fn increment_and_save(doc: &mut Document, dialogs: &mut dyn FileDialogs) -> FileOutcome {
    let Some(location) = doc.location().map(Path::to_owned) else {
        return save_as(doc, dialogs);
    };
    let path = incremented(&location);
    match doc.save_as(&path) {
        Ok(()) => {
            tracing::info!("saved {}", path.display());
            FileOutcome::Saved
        }
        Err(error) => {
            report_save_error(dialogs, &path, &error);
            FileOutcome::Failed
        }
    }
}

/// The first free name after `path` for Increment and Save: a trailing number
/// goes up by one (keeping its zero padding), otherwise “ 2” is appended.
pub fn incremented(path: &Path) -> PathBuf {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned());
    let base = stem.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = &stem[base.len()..];
    let (base, width, mut n) = match digits.parse::<u64>() {
        Ok(n) => (base.to_owned(), digits.len(), n + 1),
        Err(_) => (format!("{stem} "), 1, 2),
    };
    loop {
        let name = match &ext {
            Some(ext) => format!("{base}{n:0width$}.{ext}"),
            None => format!("{base}{n:0width$}"),
        };
        let candidate = path.with_file_name(name);
        if !candidate.exists() {
            return candidate;
        }
        n += 1;
    }
}

/// Revert (AE): after asking, reload the saved project and drop the changes
/// made since. Nothing to do for an untitled or unchanged project.
pub fn revert(doc: &mut Document, dialogs: &mut dyn FileDialogs) -> FileOutcome {
    let Some(path) = doc.location().map(Path::to_owned) else {
        return FileOutcome::Cancelled;
    };
    if !doc.is_dirty() || !dialogs.confirm_revert() {
        return FileOutcome::Cancelled;
    }
    match doc.open(&path) {
        Ok(()) => {
            tracing::info!("reverted {}", path.display());
            FileOutcome::Replaced
        }
        Err(error) => {
            dialogs.error(&open_error(&path, &error));
            FileOutcome::Failed
        }
    }
}

/// Where Save As writes `picked`: the outermost `.bae` project folder it lies
/// in, or `picked` itself.
pub fn save_target(picked: &Path) -> PathBuf {
    let mut chain: Vec<&Path> = picked.ancestors().collect();
    chain.reverse(); // root first
    chain
        .into_iter()
        .find(|p| is_bae_project_dir(p))
        .unwrap_or(picked)
        .to_owned()
}

/// A `.bae` folder holding a project.
pub fn is_bae_project_dir(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("bae"))
        && path.join("project.json").is_file()
}

/// A non-empty folder named like a project that is not one (writing there
/// would mix the project into someone else's files).
fn is_foreign_folder(path: &Path) -> bool {
    path.is_dir()
        && !is_bae_project_dir(path)
        && std::fs::read_dir(path).is_ok_and(|mut d| d.next().is_some())
}

/// `MyFilm` → `MyFilm.bae`; `.bae` and `.baez` names are kept (the extension
/// lower-cased: the model recognizes exactly `.baez`).
fn with_project_extension(path: PathBuf) -> PathBuf {
    if is_ae_project(&path) {
        return path;
    }
    let known = path.extension().and_then(|e| e.to_str()).and_then(|e| {
        ["bae", "baez"]
            .into_iter()
            .find(|k| e.eq_ignore_ascii_case(k))
    });
    match known {
        Some(ext) => path.with_extension(ext),
        None => {
            let mut name = path.into_os_string();
            name.push(".bae");
            PathBuf::from(name)
        }
    }
}

fn report_save_error(dialogs: &mut dyn FileDialogs, path: &Path, error: &anyhow::Error) {
    let mut reason = crate::file_error::describe_save(path, error);
    if is_ae_project(path) {
        match error.downcast_ref::<std::io::Error>().map(std::io::Error::kind) {
            Some(std::io::ErrorKind::AlreadyExists) => reason=tr("The file changed on disk. Save as a different file to keep both versions.").to_owned(),
            None => reason=tr("This edit cannot be saved in an After Effects project. Save as a BAE project to keep it.").to_owned(),
            _=>{}
        }
    }
    dialogs.error(&format!(
        "{}\n\n{}",
        tr("Could not save the project."),
        reason
    ));
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::fs;

    use super::*;
    use crate::document::Outcome;

    /// Scripted dialogs: queued paths and answers; records what was asked.
    #[derive(Default)]
    struct Script {
        open: VecDeque<Option<PathBuf>>,
        save: VecDeque<Option<PathBuf>>,
        answers: VecDeque<UnsavedChoice>,
        asked: Vec<String>,
        suggested: Vec<String>,
        /// The folders the save dialog started in.
        save_dirs: Vec<Option<PathBuf>>,
        errors: Vec<String>,
        /// Answers to "replace the existing project?" and who was asked.
        replace: VecDeque<bool>,
        asked_replace: Vec<String>,
        /// Answers to "revert to the last saved version?".
        revert: VecDeque<bool>,
        /// Answers to "some changes may not have been synced" and who was
        /// asked (whether Save As was offered).
        unsynced: VecDeque<UnsyncedChoice>,
        asked_unsynced: Vec<(String, bool)>,
    }

    impl FileDialogs for Script {
        fn pick_project(&mut self) -> Option<PathBuf> {
            self.open.pop_front().expect("unexpected open dialog")
        }
        fn pick_save_path(&mut self, name: &str, dir: Option<&Path>) -> Option<PathBuf> {
            self.suggested.push(name.to_owned());
            self.save_dirs.push(dir.map(Path::to_owned));
            self.save.pop_front().expect("unexpected save dialog")
        }
        fn ask_unsaved(&mut self, name: &str) -> UnsavedChoice {
            self.asked.push(name.to_owned());
            self.answers
                .pop_front()
                .expect("unexpected unsaved question")
        }
        fn confirm_replace(&mut self, name: &str) -> bool {
            self.asked_replace.push(name.to_owned());
            self.replace
                .pop_front()
                .expect("unexpected replace question")
        }
        fn confirm_revert(&mut self) -> bool {
            self.revert.pop_front().expect("unexpected revert question")
        }
        fn ask_unsynced(&mut self, name: &str, can_save: bool) -> UnsyncedChoice {
            self.asked_unsynced.push((name.to_owned(), can_save));
            self.unsynced
                .pop_front()
                .expect("unexpected unsynced question")
        }
        fn error(&mut self, message: &str) {
            self.errors.push(message.to_owned());
        }
    }

    /// The files under `dir` and their bytes.
    fn tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        let mut todo = vec![dir.to_owned()];
        while let Some(d) = todo.pop() {
            for entry in fs::read_dir(&d).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    todo.push(path);
                } else {
                    let bytes = fs::read(&path).unwrap();
                    out.push((path, bytes));
                }
            }
        }
        out.sort();
        out
    }

    /// A project saved as `dir/name`, shared, and changed while its link was
    /// still connecting (nothing was handed to it).
    fn shared_with_an_edit_not_sent(dir: &Path, name: &str) -> Document {
        let mut doc = Document::new(None);
        edit(&mut doc, "/Comp1");
        doc.save_as(&dir.join(name)).unwrap();
        doc.share(
            bae_sync::ClientId::new("alice").unwrap(),
            std::sync::Arc::new(|| {}),
        )
        .unwrap();
        edit(&mut doc, "/Comp2");
        doc
    }

    /// #737 D, #892-3: Save As onto a shared project's folder is refused,
    /// also when the save panel or a script already said "replace", and
    /// the folder (with everyone's edits and versions in `updates/`) stays
    /// as it was.
    #[test]
    fn save_as_never_replaces_a_shared_project_folder() {
        let dir = tempfile::tempdir().unwrap();
        let shared = dir.path().join("Shared.bae");
        let mut owner = Document::new(None);
        edit(&mut owner, "/Theirs");
        owner.save_as(&shared).unwrap();
        fs::create_dir_all(shared.join("updates").join("root")).unwrap();
        fs::write(shared.join("updates").join("root").join("bob.log"), b"bob").unwrap();
        let before = tree(&shared);

        let mut doc = Document::new(None);
        edit(&mut doc, "/Mine");
        let mut d = Script::default();
        d.save.push_back(Some(shared.clone()));
        assert_eq!(cmd(&mut doc, &mut d, ids::SAVE_AS), FileOutcome::Failed);
        assert!(d.asked_replace.is_empty());
        assert_eq!(d.errors.len(), 1);
        assert!(
            d.errors[0].contains("is a shared project") && d.errors[0].contains("Shared.bae"),
            "{}",
            d.errors[0]
        );
        // A path inside the folder (Windows save dialogs walk into it).
        d.save
            .push_back(Some(shared.join("sublayers").join("Mine.bae")));
        assert_eq!(cmd(&mut doc, &mut d, ids::SAVE_AS), FileOutcome::Failed);
        // The save panel (macOS) or a script already confirmed.
        assert_eq!(
            save_picked(&mut doc, &mut d, shared.clone(), true),
            FileOutcome::Failed
        );
        assert_eq!(d.errors.len(), 3);
        assert_eq!(tree(&shared), before);
        assert!(doc.location().is_none() && doc.is_dirty());
    }

    /// #737 C: quitting a shared project with changes its folder may not
    /// have asks Save As / Quit Anyway / Cancel (the link closed to ask).
    /// Quit Anyway quits with no second question; Save As keeps the changes
    /// in a project of their own, which is not shared.
    #[test]
    fn quitting_with_unsynced_shared_changes_asks_first() {
        let dir = tempfile::tempdir().unwrap();
        let quit = Invocation::new(bae_ui::action::ids::QUIT);
        let wait = Duration::from_secs(5);

        let mut doc = shared_with_an_edit_not_sent(dir.path(), "Shared.bae");
        let mut pickers = Script::default();
        let mut asking = Asking::new(&mut pickers, &quit);
        assert_eq!(
            confirm_unsynced(&mut doc, &mut asking, wait),
            BeforeQuit::Stay
        );
        let alerts = asking.alerts(&quit);
        assert_eq!(alerts.len(), 1);
        assert_eq!(
            alerts[0].alert.message,
            "Some changes to “Shared.bae” may not have been synced. If you quit now, they may be lost."
        );
        let labels: Vec<_> = alerts[0]
            .alert
            .buttons
            .iter()
            .map(|b| b.label.clone())
            .collect();
        assert_eq!(labels, ["Save As...", "Quit Anyway", "Cancel"]);
        assert!(alerts[0].then[2].is_none());
        assert!(doc.is_offline() && doc.is_dirty());

        let again = alerts[0].then[1].clone().unwrap();
        let mut asking = Asking::new(&mut pickers, &again);
        assert_eq!(
            confirm_unsynced(&mut doc, &mut asking, wait),
            BeforeQuit::Quit
        );
        assert!(asking.alerts(&again).is_empty());

        let mut doc = shared_with_an_edit_not_sent(dir.path(), "Second.bae");
        let mut asking = Asking::new(&mut pickers, &quit);
        assert_eq!(
            confirm_unsynced(&mut doc, &mut asking, wait),
            BeforeQuit::Stay
        );
        let alerts = asking.alerts(&quit);
        let again = alerts[0].then[0].clone().unwrap();
        let local = dir.path().join("Local.bae");
        pickers.save.push_back(Some(local.clone()));
        let mut asking = Asking::new(&mut pickers, &again);
        assert_eq!(
            confirm_unsynced(&mut doc, &mut asking, wait),
            BeforeQuit::Proceed
        );
        assert!(doc.sharing().is_none() && !doc.is_dirty());
        assert_eq!(doc.location(), Some(local.as_path()));
        let mut reopened = Document::new(None);
        reopened.open(&local).unwrap();
        assert!(has(&reopened, "/Comp2"));
    }

    /// #737 C: Quit Anyway given to "may not have been synced" stays in its
    /// place when Quit runs again with the next answer and that question is
    /// not asked any more (the link finished since): the "Save changes?"
    /// answer after it is taken, not asked again.
    #[test]
    fn an_unsynced_answer_no_longer_asked_keeps_the_next_answer_in_place() {
        let mut doc = Document::new(None);
        edit(&mut doc, "/Comp1");
        let mut quit = Invocation::new(bae_ui::action::ids::QUIT);
        quit.params[ANSWERS] =
            serde_json::to_value([Answer::QuitAnyway, Answer::DontSave]).unwrap();
        let mut pickers = Script::default();
        let mut asking = Asking::new(&mut pickers, &quit);
        assert_eq!(
            confirm_unsynced(&mut doc, &mut asking, Duration::ZERO),
            BeforeQuit::Proceed
        );
        assert!(confirm_discard(&mut doc, &mut asking));
        assert!(asking.alerts(&quit).is_empty());
    }

    /// #737 C: a shared project its folder has everything of quits without
    /// a question about it: its link closes and is waited for.
    #[test]
    fn quitting_a_synced_shared_project_asks_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let mut doc = Document::new(None);
        edit(&mut doc, "/Comp1");
        doc.save_as(&path).unwrap();
        doc.share(
            bae_sync::ClientId::new("alice").unwrap(),
            std::sync::Arc::new(|| {}),
        )
        .unwrap();
        edit(&mut doc, "/Comp2");
        let deadline = Instant::now() + Duration::from_secs(60);
        while doc.is_dirty()
            || !doc
                .sharing()
                .and_then(|s| s.connection())
                .is_some_and(|c| c.is_online())
        {
            assert!(Instant::now() < deadline, "did not sync");
            doc.pump_sync();
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut d = Script::default();
        assert_eq!(
            confirm_unsynced(&mut doc, &mut d, Duration::from_secs(10)),
            BeforeQuit::Proceed
        );
        assert!(d.asked_unsynced.is_empty() && d.errors.is_empty());
        assert!(doc.is_offline() && !doc.has_closings());
        assert!(confirm_discard(&mut doc, &mut d));
    }

    fn edit(doc: &mut Document, path: &str) {
        let inv = Invocation::with_params(
            "prim.create",
            serde_json::json!({ "path": path, "prim_type": "Comp" }),
        );
        assert!(matches!(doc.run(&inv), Outcome::Changed));
    }

    fn has(doc: &Document, path: &str) -> bool {
        doc.stage().prim(&path.parse().unwrap()).is_some()
    }

    /// `id` as the shell runs it: an opened project is read and replaces
    /// the open one ([`finish`]).
    fn cmd(doc: &mut Document, d: &mut Script, id: &str) -> FileOutcome {
        let outcome = run(doc, d, &Invocation::new(id), None).expect("file command");
        finish(doc, d, outcome)
    }

    /// What the shell does with [`FileOutcome::Read`] (on a worker there).
    fn finish(doc: &mut Document, d: &mut dyn FileDialogs, outcome: FileOutcome) -> FileOutcome {
        let FileOutcome::Read(path) = outcome else {
            return outcome;
        };
        match read_project(&path, &|_| None) {
            Ok((opened, Some((source, _)))) => doc.replace_from_ae(opened, source),
            Ok((opened, None)) => doc.replace(opened),
            Err(error) => {
                d.error(&open_error(&path, &error));
                return FileOutcome::Failed;
            }
        }
        FileOutcome::Replaced
    }

    /// bae-interop-ae's `.aep` fixture `name` written to `path`.
    fn aep_fixture(name: &str, path: &Path) {
        use std::io::Read as _;
        let gz = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/bae-interop-ae/tests/aep")
            .join(format!("{name}.aep.gz"));
        let mut bytes = Vec::new();
        flate2::read::GzDecoder::new(fs::File::open(gz).unwrap())
            .read_to_end(&mut bytes)
            .unwrap();
        fs::write(path, bytes).unwrap();
    }

    /// Open, Save in place, Save As a native folder and reopen the recent file.
    #[test]
    fn after_effects_projects_save_in_place_and_can_switch_to_bae() {
        let dir = tempfile::tempdir().unwrap();
        let aep = dir.path().join("Film.aep");
        aep_fixture("t1", &aep);
        let original = fs::read(&aep).unwrap();
        let mut doc = Document::new(None);
        let mut d = Script::default();
        edit(&mut doc, "/Comp1");

        d.open.push_back(Some(aep.clone()));
        d.answers.push_back(UnsavedChoice::Cancel);
        assert_eq!(
            cmd(&mut doc, &mut d, ids::OPEN_PROJECT),
            FileOutcome::Cancelled
        );
        assert_eq!(d.asked, ["Untitled Project"]);
        assert!(has(&doc, "/Comp1"));

        d.open.push_back(Some(aep.clone()));
        d.answers.push_back(UnsavedChoice::DontSave);
        assert_eq!(
            cmd(&mut doc, &mut d, ids::OPEN_PROJECT),
            FileOutcome::Replaced
        );
        let (_, report) = read_project(&aep, &|_| None).unwrap();
        assert_eq!(report.unwrap().1.comps.len(), 3);
        assert!(has(&doc, "/Top_Folder/Main_Comp") && !has(&doc, "/Comp1"));
        assert_eq!(doc.display_name(), "Film.aep");
        assert!(doc.title().ends_with("Film.aep"), "{}", doc.title());
        assert!(!doc.is_dirty());
        assert_eq!(doc.location(), Some(aep.as_path()));
        assert_eq!(doc.origin(), Some(aep.as_path()));

        assert_eq!(cmd(&mut doc, &mut d, ids::SAVE), FileOutcome::Saved);
        assert!(d.suggested.is_empty());
        let backup = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.to_string_lossy().contains("BAE 备份"))
            .unwrap();
        assert_eq!(fs::read(backup).unwrap(), original);
        let other = dir.path().join("Other.aep");
        d.save.push_back(Some(other.clone()));
        assert_eq!(cmd(&mut doc, &mut d, ids::SAVE_AS), FileOutcome::Saved);
        assert_eq!(fs::read(&other).unwrap(), original);
        assert_eq!(doc.location(), Some(other.as_path()));
        d.save.push_back(Some(dir.path().join("Film.bae")));
        assert_eq!(cmd(&mut doc, &mut d, ids::SAVE_AS), FileOutcome::Saved);
        assert_eq!(d.suggested.last().map(String::as_str), Some("Other.aep"));
        assert_eq!(d.save_dirs.last(), Some(&Some(dir.path().to_owned())));
        assert_eq!(doc.location(), Some(dir.path().join("Film.bae").as_path()));
        assert!(doc.origin().is_none());
        assert_eq!(fs::read(&aep).unwrap(), original);

        // From the recent list (a path, no dialog): read again.
        let inv = Invocation::with_params(
            ids::OPEN_PROJECT,
            serde_json::json!({ "path": aep.to_string_lossy() }),
        );
        assert_eq!(
            run(&mut doc, &mut d, &inv, None),
            Some(FileOutcome::Read(aep.clone()))
        );
        assert!(d.errors.is_empty(), "{:?}", d.errors);

        // In the app the question is an alert: Don't Save runs Open Project
        // again with the .aep already picked, and it is read.
        edit(&mut doc, "/Comp2");
        d.open.push_back(Some(aep.clone()));
        let (outcome, alerts) = ask(&mut doc, &mut d, &Invocation::new(ids::OPEN_PROJECT));
        assert_eq!(outcome, FileOutcome::Cancelled);
        let dont = alerts[0].then[1].clone().expect("Don't Save");
        assert_eq!(
            ask(&mut doc, &mut d, &dont).0,
            FileOutcome::Read(aep.clone())
        );
        assert!(d.open.is_empty(), "the .aep is picked once");
    }

    #[test]
    fn stale_ae_save_refuses_to_close_or_replace_the_external_edit() {
        let dir = tempfile::tempdir().unwrap();
        let aep = dir.path().join("Film.aep");
        aep_fixture("t1", &aep);
        let mut doc = Document::new(None);
        doc.open(&aep).unwrap();
        let mut d = Script::default();
        let rename = Invocation::with_params(
            "attr.set",
            serde_json::json!({"path":"/Top_Folder/Main_Comp","attr":"name","value":{"type":"string","value":"Revised"}}),
        );
        assert!(matches!(doc.run(&rename), Outcome::Changed));
        std::fs::write(&aep, b"external").unwrap();
        assert_eq!(cmd(&mut doc, &mut d, ids::SAVE), FileOutcome::Failed);
        assert_eq!(fs::read(&aep).unwrap(), b"external");
        assert!(doc.is_dirty());
        assert!(d.errors[0].contains("changed on disk"));
        assert_eq!(doc.location(), Some(aep.as_path()));
    }

    #[test]
    fn close_alert_and_quit_save_changes_in_place() {
        for action in ["close", "alert", "quit"] {
            let dir = tempfile::tempdir().unwrap();
            let aep = dir.path().join("Film.aep");
            aep_fixture("t1", &aep);
            let original = fs::read(&aep).unwrap();
            let mut doc = Document::new(None);
            let mut d = Script::default();
            doc.open(&aep).unwrap();
            let rename = Invocation::with_params(
                "attr.set",
                serde_json::json!({
                    "path":"/Top_Folder/Main_Comp","attr":"name",
                    "value":{"type":"string","value":"Renamed"}
                }),
            );
            assert!(matches!(doc.run(&rename), Outcome::Changed));
            assert!(doc.is_dirty());
            if action == "alert" {
                let (outcome, alerts) = ask(&mut doc, &mut d, &Invocation::new(ids::CLOSE_PROJECT));
                assert_eq!(outcome, FileOutcome::Cancelled);
                let save = alerts[0].then[0].clone().expect("Save");
                assert_eq!(
                    ask(&mut doc, &mut d, &save).0,
                    FileOutcome::Replaced,
                    "{:?}",
                    d.errors
                );
            } else {
                d.answers.push_back(UnsavedChoice::Save);
                if action == "quit" {
                    assert!(confirm_discard(&mut doc, &mut d));
                } else {
                    assert_eq!(
                        cmd(&mut doc, &mut d, ids::CLOSE_PROJECT),
                        FileOutcome::Replaced,
                        "{:?}",
                        d.errors
                    );
                }
            }
            assert!(d.suggested.is_empty());
            let mut reopened = Document::new(None);
            reopened.open(&aep).unwrap();
            assert!(has(&reopened, "/Top_Folder/Renamed"));
            let backup = fs::read_dir(dir.path())
                .unwrap()
                .map(|e| e.unwrap().path())
                .find(|p| p.to_string_lossy().contains("BAE 备份"))
                .unwrap();
            assert_eq!(fs::read(backup).unwrap(), original);
        }
    }

    /// Increment and Save goes on in “Film 2.bae”, then “Film 3.bae”; Revert
    /// asks, then drops the changes since the last save (AE).
    #[test]
    fn increment_and_save_and_revert() {
        let dir = tempfile::tempdir().unwrap();
        let mut doc = Document::new(None);
        let mut d = Script::default();
        edit(&mut doc, "/Comp1");
        d.save.push_back(Some(dir.path().join("Film")));
        assert_eq!(cmd(&mut doc, &mut d, ids::SAVE), FileOutcome::Saved);
        assert_eq!(
            cmd(&mut doc, &mut d, ids::INCREMENT_AND_SAVE),
            FileOutcome::Saved
        );
        assert_eq!(
            doc.location(),
            Some(dir.path().join("Film 2.bae").as_path())
        );
        assert_eq!(
            cmd(&mut doc, &mut d, ids::INCREMENT_AND_SAVE),
            FileOutcome::Saved
        );
        assert_eq!(
            doc.location(),
            Some(dir.path().join("Film 3.bae").as_path())
        );
        assert!(is_bae_project_dir(&dir.path().join("Film.bae")));
        assert_eq!(
            incremented(Path::new("/x/Shot_v09.baez")),
            Path::new("/x/Shot_v10.baez")
        );
        // Revert: nothing to do without changes; Cancel keeps them.
        assert_eq!(cmd(&mut doc, &mut d, ids::REVERT), FileOutcome::Cancelled);
        edit(&mut doc, "/Comp2");
        d.revert.push_back(false);
        assert_eq!(cmd(&mut doc, &mut d, ids::REVERT), FileOutcome::Cancelled);
        assert!(has(&doc, "/Comp2"));
        d.revert.push_back(true);
        assert_eq!(cmd(&mut doc, &mut d, ids::REVERT), FileOutcome::Replaced);
        assert!(has(&doc, "/Comp1") && !has(&doc, "/Comp2") && !doc.is_dirty());
        assert_eq!(
            doc.location(),
            Some(dir.path().join("Film 3.bae").as_path())
        );
    }

    /// Save a Copy writes the project elsewhere; the open one keeps its
    /// location and stays unsaved (AE).
    #[test]
    fn save_a_copy_keeps_the_open_project() {
        let dir = tempfile::tempdir().unwrap();
        let mut doc = Document::new(None);
        let mut d = Script::default();
        edit(&mut doc, "/Comp1");
        d.save.push_back(Some(dir.path().join("Film")));
        assert_eq!(cmd(&mut doc, &mut d, ids::SAVE), FileOutcome::Saved);
        edit(&mut doc, "/Comp2");
        d.save.push_back(Some(dir.path().join("Backup")));
        assert_eq!(cmd(&mut doc, &mut d, ids::SAVE_A_COPY), FileOutcome::Saved);
        assert_eq!(
            d.suggested.last().map(String::as_str),
            Some("Film copy.bae")
        );
        assert_eq!(doc.location(), Some(dir.path().join("Film.bae").as_path()));
        assert!(doc.is_dirty(), "the copy does not save the open project");
        let mut copy = Document::new(None);
        d.open.push_back(Some(dir.path().join("Backup.bae")));
        assert_eq!(
            cmd(&mut copy, &mut d, ids::OPEN_PROJECT),
            FileOutcome::Replaced
        );
        assert!(has(&copy, "/Comp1") && has(&copy, "/Comp2"));
        // A copy never replaces a project.
        d.save.push_back(Some(dir.path().join("Film.bae")));
        assert_eq!(cmd(&mut doc, &mut d, ids::SAVE_A_COPY), FileOutcome::Failed);
    }

    #[test]
    fn save_as_then_open_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let mut doc = Document::new(None);
        let mut d = Script::default();
        edit(&mut doc, "/Comp1");

        // Save on an untitled project asks where; the extension is added.
        d.save.push_back(Some(dir.path().join("Film")));
        assert_eq!(cmd(&mut doc, &mut d, ids::SAVE), FileOutcome::Saved);
        let path = dir.path().join("Film.bae");
        assert_eq!(doc.location(), Some(path.as_path()));
        assert_eq!(d.suggested, ["Untitled Project.bae"]);
        assert!(!doc.is_dirty());

        // Save again writes in place without a dialog.
        edit(&mut doc, "/Comp2");
        assert_eq!(cmd(&mut doc, &mut d, ids::SAVE), FileOutcome::Saved);

        // New project (nothing unsaved: no question), then open the saved one.
        assert_eq!(
            cmd(&mut doc, &mut d, ids::NEW_PROJECT),
            FileOutcome::Replaced
        );
        assert!(doc.location().is_none() && !has(&doc, "/Comp1"));
        d.open.push_back(Some(path.clone()));
        assert_eq!(
            cmd(&mut doc, &mut d, ids::OPEN_PROJECT),
            FileOutcome::Replaced
        );
        assert!(has(&doc, "/Comp1") && has(&doc, "/Comp2"));
        assert!(d.asked.is_empty(), "no unsaved changes, no question");

        // Save As to a package, then open it through the command's path param.
        d.save.push_back(Some(dir.path().join("Film.baez")));
        assert_eq!(cmd(&mut doc, &mut d, ids::SAVE_AS), FileOutcome::Saved);
        assert_eq!(d.suggested.last().map(String::as_str), Some("Film.bae"));
        let mut other = Document::new(None);
        let inv = Invocation::with_params(
            ids::OPEN_PROJECT,
            serde_json::json!({ "path": dir.path().join("Film.baez") }),
        );
        let outcome = run(&mut other, &mut d, &inv, None).unwrap();
        assert_eq!(outcome, FileOutcome::Read(dir.path().join("Film.baez")));
        assert_eq!(finish(&mut other, &mut d, outcome), FileOutcome::Replaced);
        assert!(has(&other, "/Comp2"));
        assert!(d.errors.is_empty(), "{:?}", d.errors);
        assert_eq!(
            run(&mut other, &mut d, &Invocation::new(ids::UNDO), None),
            None
        );
    }

    /// #677: a missing project template still gives a new project (blank),
    /// after saying why.
    #[test]
    fn a_missing_template_falls_back_to_a_blank_project() {
        let dir = tempfile::tempdir().unwrap();
        let mut doc = Document::new(None);
        let mut d = Script::default();
        edit(&mut doc, "/Old");
        d.answers.push_back(UnsavedChoice::DontSave);
        let missing = dir.path().join("Template.bae");
        let inv = Invocation::new(ids::NEW_PROJECT);
        assert_eq!(
            run(&mut doc, &mut d, &inv, Some(&missing)),
            Some(FileOutcome::Replaced)
        );
        assert_eq!(d.errors.len(), 1);
        assert!(!has(&doc, "/Old") && doc.location().is_none());
    }

    #[test]
    fn unsaved_changes_ask_before_the_project_goes_away() {
        let dir = tempfile::tempdir().unwrap();
        let saved = dir.path().join("Saved.bae");
        let mut doc = Document::new(None);
        let mut d = Script::default();
        edit(&mut doc, "/Keep");

        // Cancel keeps the project and its changes.
        d.answers.push_back(UnsavedChoice::Cancel);
        assert_eq!(
            cmd(&mut doc, &mut d, ids::CLOSE_PROJECT),
            FileOutcome::Cancelled
        );
        assert!(has(&doc, "/Keep") && doc.is_dirty());
        assert_eq!(d.asked, ["Untitled Project"]);

        // Save, but cancel the Save As dialog: still nothing closes.
        d.answers.push_back(UnsavedChoice::Save);
        d.save.push_back(None);
        assert_eq!(
            cmd(&mut doc, &mut d, ids::NEW_PROJECT),
            FileOutcome::Cancelled
        );
        assert!(has(&doc, "/Keep"));

        // Save for real, then the new project replaces it.
        d.answers.push_back(UnsavedChoice::Save);
        d.save.push_back(Some(saved.clone()));
        assert_eq!(
            cmd(&mut doc, &mut d, ids::NEW_PROJECT),
            FileOutcome::Replaced
        );
        assert!(!has(&doc, "/Keep"));
        let mut check = Document::new(None);
        check.open(&saved).unwrap();
        assert!(has(&check, "/Keep"));

        // AE asks before it reads: a file that does not open is reported
        // after the question, and the open project stays as it was.
        edit(&mut doc, "/Scratch");
        d.open.push_back(Some(dir.path().join("missing.bae")));
        d.answers.push_back(UnsavedChoice::DontSave);
        assert_eq!(
            cmd(&mut doc, &mut d, ids::OPEN_PROJECT),
            FileOutcome::Failed
        );
        assert_eq!(d.errors.len(), 1);
        assert_eq!(d.asked.len(), 4);
        assert!(has(&doc, "/Scratch") && doc.is_dirty());
        d.open.push_back(Some(saved.clone()));
        d.answers.push_back(UnsavedChoice::DontSave);
        assert_eq!(
            cmd(&mut doc, &mut d, ids::OPEN_PROJECT),
            FileOutcome::Replaced
        );
        assert!(has(&doc, "/Keep") && !has(&doc, "/Scratch"));

        // Cancelling the open dialog does nothing (and asks nothing).
        edit(&mut doc, "/More");
        d.open.push_back(None);
        assert_eq!(
            cmd(&mut doc, &mut d, ids::OPEN_PROJECT),
            FileOutcome::Cancelled
        );
        assert_eq!(d.asked.len(), 5);

        // Quit: the same question; Save writes in place (the project has a location).
        d.answers.push_back(UnsavedChoice::Save);
        assert!(confirm_discard(&mut doc, &mut d));
        assert!(!doc.is_dirty());
        assert!(confirm_discard(&mut doc, &mut d), "clean: no question");
        assert_eq!(
            d.asked,
            [
                "Untitled Project",
                "Untitled Project",
                "Untitled Project",
                "Untitled Project",
                "Untitled Project",
                "Saved.bae"
            ]
        );
    }

    #[test]
    fn failures_are_reported_and_keep_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let mut doc = Document::new(None);
        let mut d = Script::default();
        edit(&mut doc, "/Comp1");
        // A regular file where the .bae folder should go.
        let blocked = dir.path().join("Blocked.bae");
        fs::write(&blocked, "x").unwrap();
        d.save.push_back(Some(blocked));
        assert_eq!(cmd(&mut doc, &mut d, ids::SAVE_AS), FileOutcome::Failed);
        assert_eq!(d.errors.len(), 1);
        assert!(doc.is_dirty() && doc.location().is_none());
        // Quitting after a failed save keeps the app open.
        d.answers.push_back(UnsavedChoice::Save);
        d.save.push_back(Some(dir.path().join("Blocked.bae")));
        assert!(!confirm_discard(&mut doc, &mut d));
        // The non-interactive dialogs never discard changes.
        assert!(!confirm_discard(&mut doc, &mut NoDialogs));
        assert_eq!(open(&mut doc, &mut NoDialogs, None), FileOutcome::Cancelled);
        assert!(has(&doc, "/Comp1"));
    }

    /// Issue #126: paths inside an existing `.bae` project mean that project.
    #[test]
    fn save_targets_never_nest_projects() {
        let dir = tempfile::tempdir().unwrap();
        let outer = dir.path().join("outer.bae");
        fs::create_dir_all(outer.join("sublayers")).unwrap();
        fs::write(outer.join("project.json"), "{}").unwrap();
        // The project folder itself, a project picked inside it, any path inside.
        assert_eq!(save_target(&outer), outer);
        assert_eq!(save_target(&outer.join("outer.bae")), outer);
        assert_eq!(save_target(&outer.join("sublayers/x.bae")), outer);
        // Elsewhere: unchanged. A `.bae` folder without project.json is not a project.
        let plain = dir.path().join("new.bae");
        assert_eq!(save_target(&plain), plain);
        let fake = dir.path().join("fake.bae");
        fs::create_dir(&fake).unwrap();
        assert_eq!(save_target(&fake.join("a.bae")), fake.join("a.bae"));
        assert!(is_bae_project_dir(&outer) && !is_bae_project_dir(&fake));
    }

    #[test]
    fn project_extensions() {
        assert_eq!(with_project_extension("a".into()), PathBuf::from("a.bae"));
        assert_eq!(
            with_project_extension("a.BAE".into()),
            PathBuf::from("a.bae")
        );
        assert_eq!(
            with_project_extension("a.Baez".into()),
            PathBuf::from("a.baez")
        );
        assert_eq!(
            with_project_extension("a.baez".into()),
            PathBuf::from("a.baez")
        );
        assert_eq!(
            with_project_extension("a.v2".into()),
            PathBuf::from("a.v2.bae")
        );
    }

    /// One run of `inv` with the app's alert dialogs: the outcome and the
    /// alerts it leaves.
    fn ask(
        doc: &mut Document,
        d: &mut Script,
        inv: &Invocation,
    ) -> (FileOutcome, Vec<crate::ui::PendingAlert>) {
        let mut asking = Asking::new(d, inv);
        let outcome = run(doc, &mut asking, inv, None).expect("file command");
        (outcome, asking.alerts(inv))
    }

    /// The app asks in an alert: the run stops at the question (nothing
    /// closes), and the alert's Save / Don't Save run the command again with
    /// the answer; Cancel runs nothing. The save dialog is not shown twice.
    #[test]
    fn alerts_ask_and_run_the_command_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut doc = Document::new(None);
        let mut d = Script::default();
        edit(&mut doc, "/Keep");

        let close = Invocation::new(ids::CLOSE_PROJECT);
        let (outcome, alerts) = ask(&mut doc, &mut d, &close);
        assert_eq!(outcome, FileOutcome::Cancelled);
        assert!(has(&doc, "/Keep") && doc.is_dirty());
        let [question] = alerts.as_slice() else {
            panic!("one alert: {alerts:?}")
        };
        assert_eq!(
            question.alert.message,
            "Save changes to “Untitled Project” before closing?"
        );
        let labels: Vec<_> = question
            .alert
            .buttons
            .iter()
            .map(|b| b.label.as_str())
            .collect();
        assert_eq!(labels, ["Save", "Don't Save", "Cancel"]);
        assert!(question.alert.buttons[0].default && question.alert.buttons[2].cancel);
        assert!(question.then[2].is_none(), "Cancel runs nothing");

        // Save: an untitled project asks where, once, then closes.
        let save = question.then[0].clone().expect("Save runs the command");
        d.save.push_back(Some(dir.path().join("Kept")));
        let (outcome, alerts) = ask(&mut doc, &mut d, &save);
        assert_eq!(outcome, FileOutcome::Replaced);
        assert!(alerts.is_empty());
        assert!(dir.path().join("Kept.bae").exists() && !has(&doc, "/Keep"));

        // Save As onto it: the replace question, then the same path again
        // without a second save dialog.
        edit(&mut doc, "/Other");
        d.save.push_back(Some(dir.path().join("Kept.bae")));
        let save_as = Invocation::new(ids::SAVE_AS);
        let (outcome, alerts) = ask(&mut doc, &mut d, &save_as);
        assert_eq!(outcome, FileOutcome::Cancelled);
        assert_eq!(alerts.len(), 1);
        assert!(
            alerts[0]
                .alert
                .message
                .starts_with("“Kept.bae” already exists.")
        );
        let replace = alerts[0].then[0].clone().expect("Replace");
        let (outcome, alerts) = ask(&mut doc, &mut d, &replace);
        assert_eq!(outcome, FileOutcome::Saved);
        assert!(alerts.is_empty() && d.save.is_empty());
        assert_eq!(d.suggested.len(), 2, "one save dialog per Save As");

        // Don't Save drops the changes.
        edit(&mut doc, "/Dropped");
        let (_, alerts) = ask(&mut doc, &mut d, &Invocation::new(ids::NEW_PROJECT));
        let dont = alerts[0].then[1].clone().expect("Don't Save");
        assert_eq!(ask(&mut doc, &mut d, &dont).0, FileOutcome::Replaced);
        assert!(!has(&doc, "/Dropped"));
    }

    /// Errors are OK alerts (AE: "Could not open the project.").
    #[test]
    fn errors_are_alerts() {
        let dir = tempfile::tempdir().unwrap();
        let mut doc = Document::new(None);
        let mut d = Script::default();
        let open = Invocation::with_params(
            ids::OPEN_PROJECT,
            serde_json::json!({ "path": dir.path().join("Missing.bae") }),
        );
        let mut asking = Asking::new(&mut d, &open);
        let outcome = run(&mut doc, &mut asking, &open, None).unwrap();
        assert_eq!(finish(&mut doc, &mut asking, outcome), FileOutcome::Failed);
        let alerts = asking.alerts(&open);
        let [error] = alerts.as_slice() else {
            panic!("one alert: {alerts:?}")
        };
        assert_eq!(error.alert.kind, bae_ui::dialog::AlertKind::Error);
        assert!(
            error.alert.message.contains("Missing.bae"),
            "{}",
            error.alert.message
        );
        assert_eq!(error.alert.buttons.len(), 1);
        assert!(error.then.iter().all(Option::is_none));
    }
}
