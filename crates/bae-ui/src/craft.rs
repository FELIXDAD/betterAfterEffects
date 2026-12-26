//! What the shell asks of a workspace, and what it tells it.
//!
//! The window, files, working together, MCP and auto-save belong to the shell and are the
//! same for everyone. What is selected, where the playhead is, what plays: that is the
//! workspace's own. A *craft* is that part of motion (`"motion"`), drawing (`"draw"`) or
//! editing (`"edit"`), whatever number of workspaces (layouts) it has. Its module registers
//! one [`Craft`] in `bae_app::Registry<dyn Craft>` under that id, and its
//! [`WorkspacePreset`](crate::WorkspacePreset)s say whose they are
//! ([`crate::WorkspacePreset::craft`]).
//!
//! *Asked* methods go to the craft of the workspace in front, *told* ones to every craft in
//! the program: a composition changed by someone else matters to the sequence that shows it.
//! All are called on the UI thread, some every frame: no disk, no waiting, no project walk.

use std::time::{Duration, Instant};

use bae_model::{PrimPath, Stage, StageEvent, Time};
use serde_json::{Map, Value};

use crate::pointers::PointerAt;

/// What the user works on now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    /// What is open in front: a composition, a document, a sequence.
    pub open: Option<PrimPath>,
    /// Its playhead, in its own time. `None`: it has none (a document).
    pub time: Option<Time>,
    /// In the order they were selected.
    pub parts: Vec<Part>,
}

/// One selected thing. Whatever has a prim is named by it; what is only a place in a prim
/// (an anchor point, the end of a clip) says which.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Part {
    /// An item of the Project panel: footage, a folder, a composition, a document, a sequence.
    Item(PrimPath),
    /// An effect, of whatever it is on.
    Effect(PrimPath),
    /// A property (prim, attribute).
    Property(PrimPath, String),
    /// A keyframe (prim, attribute, time in the prim's time base).
    Keyframe(PrimPath, String, Time),
    /// A marker of a composition, a sequence or a clip's source.
    Marker(PrimPath),

    /// A layer of a composition.
    Layer(PrimPath),

    /// An object of a document: path, group, text, image, instance, mesh, or a whole layer
    /// (`ArtLayer`).
    Object(PrimPath),
    /// An artboard.
    Artboard(PrimPath),
    /// An anchor point of an `ArtPath`: which of its outlines, which point of that.
    Anchor {
        path: PrimPath,
        outline: u32,
        point: u32,
    },

    /// A clip of a sequence.
    Clip(PrimPath),
    /// An edit point: an end of a clip as a trim takes it. A cut between two clips that
    /// both are trimmed (rolling) is two of them.
    Edit { clip: PrimPath, end: ClipEnd },
    /// A transition of a clip.
    Transition(PrimPath),
    /// A track of a sequence.
    Track(PrimPath),
}

/// Which end of a clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipEnd {
    In,
    Out,
}

impl Part {
    /// The prim it is, or is in.
    pub fn prim(&self) -> &PrimPath {
        match self {
            Part::Item(p)
            | Part::Effect(p)
            | Part::Property(p, _)
            | Part::Keyframe(p, ..)
            | Part::Marker(p)
            | Part::Layer(p)
            | Part::Object(p)
            | Part::Artboard(p)
            | Part::Clip(p)
            | Part::Transition(p)
            | Part::Track(p) => p,
            Part::Anchor { path, .. } => path,
            Part::Edit { clip, .. } => clip,
        }
    }
}

/// How the window has to draw while something plays.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Playback {
    pub playing: bool,
    /// Draw again then: the next picture is due. `None`: nothing to wait for.
    pub next: Option<Instant>,
    /// Every picture handed to the window has to be shown, none replaced by a newer one.
    pub every_picture: bool,
    /// The picture takes the whole window (the menu bar hides).
    pub full_screen: bool,
}

/// See the module's description.
pub trait Craft: Send + Sync {
    // ---- asked, of the craft in front -------------------------------------------------

    /// For agents (`selection_get`), the others on the project, and commands of the shell.
    fn selection(&self) -> Selection;

    /// The compositions, documents or sequences open in tabs, in their order.
    fn open(&self) -> Vec<PrimPath>;

    /// Where the user's mouse pointer is, for the others. Over a document or a sequence's
    /// picture it is [`PointerAt::Viewer`]; on a sequence's timeline
    /// [`PointerAt::Timeline`] with the clip or track as its layer.
    fn pointer(&self) -> Option<PointerAt> {
        None
    }

    /// The properties the user changed within `within`, or is changing: a drag, typing.
    /// The others see who is at it before anything is written.
    fn changing(&self, within: Duration) -> Vec<(PrimPath, String)> {
        let _ = within;
        Vec::new()
    }

    /// What a drag that is not written yet shows, for the others' screens; their
    /// [`Craft::others_drag`] gets it. A few numbers per object, a few times a second.
    fn dragging(&self) -> Vec<Value> {
        Vec::new()
    }

    fn playback(&self) -> Playback {
        Playback::default()
    }

    /// How often the screen shows a picture (millihertz) while
    /// [`Playback::every_picture`]; else `None`.
    fn set_refresh(&self, millihertz: Option<u32>) {
        let _ = millihertz;
    }

    /// The window's frame reached the screen.
    fn frame_presented(&self, at: Instant) {
        let _ = at;
    }

    // ---- told, every craft ------------------------------------------------------------

    /// Another project is open. `view` is what [`Craft::save_view`] wrote when it was
    /// saved, by this program or another. Forget the old project's selection, stop
    /// playing.
    fn project_opened(&self, stage: &Stage, view: &Map<String, Value>);

    /// Before the project is saved or closed: what is open and where the playheads are.
    /// Written under the craft's own keys of the project's `view` (motion's are `comps`
    /// and `active`, the others' one each: `draw`, `edit`); leave the others' alone. No
    /// change of the project: it does not count as unsaved.
    fn save_view(&self, view: &mut Map<String, Value>);

    /// Someone else's changes arrived and are in `stage`.
    fn others_edited(&self, stage: &Stage, events: &[StageEvent], now: Instant) {
        let _ = (stage, events, now);
    }

    /// All drags of the others now, [`Craft::dragging`]'s values from every craft: leave
    /// out what is not yours. Empty: they let go.
    fn others_drag(&self, stage: &Stage, drags: &[Value], now: Instant) {
        let _ = (stage, drags, now);
    }

    /// `attr` of `prim` in the user's words, for notices: what it is on (“Shape Layer 1”,
    /// “Path”, “clip.mov”) and its name (“Position”). `None`: not one of this craft's prims.
    fn name_of(&self, stage: &Stage, prim: &PrimPath, attr: &str) -> Option<(String, String)>;
}
