//! What a workspace's library has to do with the program as a whole, whichever workspace is in
//! front: where sound goes, the screen's colors, what is said of a file that was opened.
//! What goes by the workspace in front (selection, playing, menus) is [`crate::Craft`]'s.
//!
//! A module registers its part in `bae_app::Registry<dyn ShellPart>`; the shell calls all of
//! them, on the UI thread. Every method does nothing unless said otherwise.

use std::any::Any;
use std::path::PathBuf;
use std::sync::Arc;

use bae_app::{App, Resources};
use bae_model::Stage;

use crate::Invocation;

/// The extended (HDR) range a window's picture is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExtendedDisplay {
    /// Linear Rec.709 primaries (EDR on macOS, scRGB on Windows).
    LinearSrgb,
    /// Display P3 primaries with the sRGB curve, extended range (macOS).
    DisplayP3,
}

/// Whether a command works over the Home screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverHome {
    #[default]
    No,
    Works,
    /// It opens, starts or imports a project: Home goes away, for all of this run.
    OpensProject,
}

/// Where sound goes now, for Preferences ▸ Audio Hardware.
#[derive(Clone, Debug, Default)]
pub struct AudioOutput {
    /// The device in use, its channels and its samples a second.
    pub device: Option<(String, u16, u32)>,
    pub buffer_ms: Option<f64>,
    /// The system's.
    pub default_name: String,
    /// All there are: id and name.
    pub outputs: Arc<[(String, String)]>,
    /// Devices are looked for, or another one is being opened: ask again soon.
    pub pending: bool,
}

pub trait ShellPart: Send + Sync + 'static {
    /// The program starts, its preferences are there (`bae_prefs::PrefsStore`).
    fn started(&self, app: &App) {
        let _ = app;
    }

    /// It has a window the user works in, not one of a test: the system's clipboard and dialogs
    /// are theirs. What the shell offers for that is among the app's resources.
    fn in_window(&self, app: &mut App) {
        let _ = app;
    }

    /// The windows' pictures are in this range now; `None`: 8 bits a channel. Whether that is
    /// new, so that they are drawn again.
    fn screen(&self, space: Option<ExtendedDisplay>) -> bool {
        let _ = space;
        false
    }

    /// The project that was just opened is an After Effects one: `report`, a
    /// `bae_interop_ae::ImportReport`, says what of it was not read. `true`: the user hears of
    /// it.
    fn read_from_ae(&self, app: &App, report: &dyn Any) -> bool {
        let _ = (app, report);
        false
    }

    /// Where sound goes. `look`: look for devices again (the page was just opened).
    fn audio_output(&self, look: bool) -> Option<AudioOutput> {
        let _ = look;
        None
    }

    /// The command that imports `files` (opened from outside: dropped on the program's icon).
    fn import(&self, files: &[PathBuf]) -> Option<Invocation> {
        let _ = files;
        None
    }

    /// What New and Open on the Home screen do in `workspace`, where that is not a project of
    /// BAE's own.
    fn home(&self, workspace: &str) -> Option<[Invocation; 2]> {
        let _ = workspace;
        None
    }

    /// Whether `command` works while Home shows.
    fn over_home(&self, command: &str) -> OverHome {
        let _ = command;
        OverHome::No
    }

    /// Whether nothing is said when nobody takes the command `command` (the arrow keys).
    fn is_quiet(&self, command: &str) -> bool {
        let _ = command;
        false
    }

    /// The commands that make a small project which shows what the workspace can do, for
    /// pictures of it.
    fn demo(&self) -> Vec<Invocation> {
        Vec::new()
    }

    /// Opens what [`ShellPart::demo`] made.
    fn show_demo(&self, resources: &Resources, stage: &Stage) {
        let _ = (resources, stage);
    }

    /// A command only pictures without a window use: what is selected in them, at which time.
    fn pose(&self, resources: &Resources, stage: &Stage, command: &Invocation) -> bool {
        let _ = (resources, stage, command);
        false
    }
}

/// Every part `app` has.
pub fn parts(app: &App) -> Vec<Arc<dyn ShellPart>> {
    app.get_registry::<dyn ShellPart>()
        .map(|all| all.snapshot().iter().map(|e| e.item().clone()).collect())
        .unwrap_or_default()
}
