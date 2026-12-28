//! What the shell asks of a workspace, and what it tells it.
//!
//! The window, files, working together, MCP and auto-save belong to the shell and are the
//! same for everyone. What is selected, where the playhead is, what plays: that is the
//! workspace's own. A *craft* is that part of motion (`"motion"`), drawing (`"draw"`),
//! editing (`"edit"`) or photos (`"photo"`), whatever number of workspaces (layouts) it has.
//! Its module registers one [`Craft`] in `bae_app::Registry<dyn Craft>` under that id, and its
//! [`WorkspacePreset`](crate::WorkspacePreset)s say whose they are
//! ([`crate::WorkspacePreset::craft`]).
//!
//! *Asked* methods go to the craft of the workspace in front, *told* ones to every craft in
//! the program: a composition changed by someone else matters to the sequence that shows it.
//! All are called on the UI thread, some every frame: no disk, no waiting, no project walk.
//!
//! Whoever wants something shown (a double-click on the clip of a composition, a click on
//! a collaborator's face, an agent) asks the shell for it with [`crate::action::ids::SHOW`];
//! the shell asks each craft whether it is its own ([`Craft::show`]) and brings that
//! workspace to the front.

use std::time::{Duration, Instant};

use bae_model::{PrimPath, Stage, StageEvent, Time};
use serde_json::{Map, Value};

use crate::pointers::PointerAt;

/// What the user works on now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    /// What is open in front: a composition, a drawing, a sequence.
    pub open: Option<PrimPath>,
    /// Its playhead, in its own time. `None`: it has none (a drawing).
    pub time: Option<Time>,
    /// Kind by kind, each kind in the order it was selected.
    pub parts: Vec<Part>,
}

/// A project that was just opened ([`Craft::project_opened`]).
#[derive(Clone, Copy)]
pub struct Opened<'a> {
    pub resources: &'a bae_app::Resources,
    pub stage: &'a Stage,
    /// Where it is saved: a project of BAE's, or an After Effects one saved as such. `None`: a
    /// new one, or one only read from another file.
    pub place: Option<&'a std::path::Path>,
    /// What [`Craft::save_view`] wrote when it was saved, by this program or another.
    pub view: &'a Map<String, Value>,
    /// The Adobe file it was read from, when it is not one of BAE's.
    pub from: Option<&'a std::path::Path>,
    /// It comes from an auto-saved copy or from what a crash left, and is nowhere yet.
    pub recovered: bool,
}

/// One selected thing. Whatever has a prim is named by it; what is only a place in a prim
/// (an anchor point, the end of a clip) says which.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Part {
    /// An item of the Project panel: footage, a folder, a composition, a drawing, a sequence.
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

    /// An object of a drawing: path, group, text, image, instance, mesh, or a whole layer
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

/// The playhead where something is ([`Craft::time_of`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct At {
    /// In the time of the composition or sequence it is in.
    pub time: Time,
    /// In the time its keyframes have: a layer's or a clip's own.
    pub own: Time,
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
pub trait Craft: Send + Sync + 'static {
    /// The workspace [`Craft::show`] opens in when none of the craft's is in front.
    fn workspace(&self) -> &str;

    // ---- asked, of the craft in front -------------------------------------------------

    /// For agents (`selection_get`), the others on the project, and commands of the shell.
    fn selection(&self) -> Selection;

    /// The compositions, drawings or sequences open in tabs, in their order.
    fn open(&self) -> Vec<PrimPath>;

    /// Where the user's mouse pointer is, for the others. Over a drawing or a sequence's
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

    /// The playhead of what `prim` is in, open or not. Goes by what the prims are: `None`
    /// when it is in none of this craft's compositions or sequences.
    fn time_of(&self, stage: &Stage, prim: &PrimPath) -> Option<At> {
        let _ = (stage, prim);
        None
    }

    fn playback(&self) -> Playback {
        Playback::default()
    }

    /// While something plays: which picture is on the screen, counted from the first one.
    /// (Dropped ones count.) For measurements.
    fn picture(&self) -> Option<u64> {
        None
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

    // ---- to one of them ---------------------------------------------------------------

    /// Opens `what` and selects it if it is this craft's: a composition, a drawing, a
    /// sequence, or something in one (then what it is in opens). `time`: where the
    /// playhead goes, in the time of what opens. `false`: not one of this craft's, and
    /// nothing happened. The shell brings the workspace to the front.
    fn show(&self, stage: &Stage, what: &PrimPath, time: Option<Time>) -> bool;

    /// Stops what plays (Esc, while it fills the screen).
    fn stop(&self) {}

    /// A command of the user's in this craft's workspace, before it runs: with automatic
    /// keyframes on, a changed value is to become one.
    fn prepare(&self, command: &mut crate::Invocation) {
        let _ = command;
    }

    /// One of the craft's workspaces came to the front, or none is any more. In the back:
    /// stop playing, and stop rendering what only the own panels show.
    fn in_front(&self, front: bool) {
        let _ = front;
    }

    /// Memory is short: give up what can be made again (pictures of frames, thumbnails).
    /// The shell asks the crafts in the back first, the one in front only when that was
    /// not enough. Returns about how many bytes that is, 0: nothing left to give.
    fn free_memory(&self) -> u64 {
        0
    }

    // ---- told, every craft ------------------------------------------------------------

    /// Another project is open. Forget the old one's selection, stop playing, and open
    /// what was open when it was saved.
    fn project_opened(&self, project: &Opened<'_>);

    /// Before the project is saved or closed: what is open and where the playheads are.
    /// Written under the craft's own keys of the project's `view` (motion's are `comps`
    /// and `active`, the others' one each: `draw`, `edit`, `photo`); leave the others' alone. No
    /// change of the project: it does not count as unsaved.
    fn save_view(&self, view: &mut Map<String, Value>);

    /// The window is about to be drawn: playheads move along, others' drags go on. Returns
    /// how long until it has to be drawn again, if nothing else happens.
    fn tick(&self, stage: &Stage, now: Instant) -> Option<Duration> {
        let _ = (stage, now);
        None
    }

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
    /// “Path”, “clip.mov”) and its name (“Position”). `None`: not one of this craft's
    /// prims. Motion is asked last: it has a name for whatever the others do not know.
    fn name_of(&self, stage: &Stage, prim: &PrimPath, attr: &str) -> Option<(String, String)>;

    /// Where someone else is, in the user's words: “Comp 1 ▸ Text 3 ▸ Position”. `None`: in
    /// nothing of this craft's.
    fn place_of(&self, stage: &Stage, who: &crate::presence::Collaborator) -> Option<String> {
        let _ = (stage, who);
        None
    }
}

/// Whether something of `of` (a menu item, a handler, shortcuts; `None`: everybody's)
/// belongs in the workspaces of `craft`.
pub fn has(of: Option<&str>, craft: &str) -> bool {
    of.is_none_or(|of| of == craft)
}

/// The crafts in a program.
pub type Crafts = bae_app::Registry<dyn Craft>;

/// `attr` of `prim` in the user's words ([`Craft::name_of`]), whichever craft knows it.
pub fn name_of(crafts: &Crafts, stage: &Stage, prim: &PrimPath, attr: &str) -> (String, String) {
    motion_last(crafts)
        .into_iter()
        .find_map(|craft| craft.name_of(stage, prim, attr))
        .unwrap_or_else(|| (prim.to_string(), attr.to_owned()))
}

/// Motion has a word for whatever the others do not know.
fn motion_last(crafts: &Crafts) -> Vec<std::sync::Arc<dyn Craft>> {
    let all = crafts.snapshot();
    let (last, first): (Vec<_>, Vec<_>) = all
        .iter()
        .partition(|e| &**e.id() == crate::workspace::MOTION);
    let all = first.into_iter().chain(last);
    all.map(|e| e.item().clone()).collect()
}

/// Where someone else is ([`Craft::place_of`]); empty when nothing tells.
pub fn place_of(crafts: &Crafts, stage: &Stage, who: &crate::presence::Collaborator) -> String {
    let mut places = motion_last(crafts).into_iter();
    places
        .find_map(|craft| craft.place_of(stage, who).filter(|place| !place.is_empty()))
        .unwrap_or_default()
}

/// The playhead of the composition or sequence `prim` is in ([`Craft::time_of`]), whichever
/// craft's it is.
pub fn time_of(
    crafts: &bae_app::Registry<dyn Craft>,
    stage: &Stage,
    prim: &PrimPath,
) -> Option<At> {
    let all = crafts.snapshot();
    all.iter().find_map(|e| e.item().time_of(stage, prim))
}
