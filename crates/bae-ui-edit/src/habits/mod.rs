//! What somebody who edits is used to: what things are called, which keys do what, where the
//! panels are, their colours, and how the pointer takes hold of clips. The panels ask here and
//! know nothing of it themselves, so that another program of the same panels is another set of
//! this data (`docs/packs.md`, 7b).

mod premiere;

pub use premiere::PREMIERE;

use bae_ui::dock::Node;
use bae_ui::icons::Icon;
use bae_ui::{Binding, Keymap, WorkspacePreset};
use bae_ui_panels::columns::Column;
use bae_ui_panels::project::Look;
use egui::{Color32, Key, Modifiers};
use serde_json::Value;

use crate::session::{Deck, Tool};

/// Something that is done, with parameters as JSON (empty: none).
pub type Doing = (&'static str, &'static str);

#[derive(Debug)]
pub struct Habits {
    /// Id and title of the workspace, and of its keys.
    pub workspace: (&'static str, &'static str),
    pub keymap: (&'static str, &'static str),
    /// The panels and what they are called.
    pub panels: &'static [(&'static str, &'static str)],
    pub layout: Layout,
    /// Where the panels the workspace has no place for open: beside which, and who. All others
    /// go to the first.
    pub beside: &'static [(&'static [&'static str], &'static [&'static str])],
    /// The tools in their order, and what they are called.
    pub tools: &'static [(Tool, &'static str)],
    /// What is done, as the window of the keys lists it.
    pub actions: &'static [(&'static str, &'static str)],
    /// Of those that do several things: which, and what that is called.
    pub variants: &'static [(Doing, &'static str)],
    pub keys: &'static [(&'static str, Doing)],
    /// Keys that are there in one panel only.
    pub of_panel: &'static [(&'static str, &'static str)],
    pub zh: &'static [(&'static str, &'static str)],
    /// What the lines of the menus do, by their names in `windows/*.txt`; `timeline.…` is only of
    /// that panel.
    pub lines: &'static [(&'static str, Doing)],
    /// The buttons under the monitors: all there are, in the order of the Button Editor.
    pub buttons: &'static [Button],
    /// Which of them are there, by their ids, from left to right (empty: a space); for the
    /// program's monitor and for the source's.
    pub under: (&'static [&'static str], &'static [&'static str]),
    /// How many columns and rows the Button Editor has for each; the last is the space.
    pub editor: ((usize, usize), (usize, usize)),
    /// Of the Project panel.
    pub columns: &'static [Column],
    pub list: Look,
    pub colors: Colors,
    /// The blend modes of a clip: how the project says them and what they are called.
    pub blends: &'static [(&'static str, &'static str)],
    /// The default transitions, of pictures and of sounds, until the user has others.
    pub fades: [&'static str; 2],
    /// The colours of markers and what they are called, by their number.
    pub markers: [(Color32, &'static str); 8],
    pub ends: Ends,
    pub held: Held,
    /// The speeds the shuttle goes through, forwards and backwards.
    pub shuttle: (&'static [f64], &'static [f64]),
    /// The keys of it: backwards, stop, forwards. While that in the middle is held the others
    /// go one frame, and on as slowly as `creep` until they are let go.
    pub shuttle_keys: [Key; 3],
    pub creep: f64,
    /// Dragged up or down the picture alone changes its track, not its sound (and the other way
    /// round).
    pub tracks_apart: bool,
}

/// A button under a monitor. Without something to do it is not made yet.
#[derive(Clone, Copy, Debug)]
pub struct Button {
    pub id: &'static str,
    pub title: &'static str,
    pub face: Face,
    pub does: Option<Doing>,
    pub of: Monitors,
}

/// Which monitors have it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Monitors {
    Both,
    Program,
    Source,
}

impl Monitors {
    pub fn has(self, deck: Deck) -> bool {
        match self {
            Monitors::Both => true,
            Monitors::Program => deck == Deck::Program,
            Monitors::Source => deck == Deck::Source,
        }
    }
}

/// What a button shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Face {
    Icon(Icon),
    /// A brace, with an arrow to it or a line through it.
    Brace {
        left: bool,
        mark: Mark,
    },
    /// Frames of a film with an arrow into or out of them, and a gap that stays or closes.
    Film {
        out: bool,
        closes: bool,
    },
    /// Two pictures beside each other, one of them full.
    Halves,
    /// Tracks that stay together.
    Sync,
    Microphone,
    /// Two or three letters.
    Text(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    None,
    Arrow,
    Off,
}

/// Panels beside and below each other, by their share.
#[derive(Debug)]
pub enum Layout {
    Tabs(&'static [&'static str]),
    Row(&'static [(f32, Layout)]),
    Column(&'static [(f32, Layout)]),
}

/// Of the timeline.
#[derive(Debug)]
pub struct Colors {
    /// The colours of the labels, from 1.
    pub labels: [Color32; 16],
    /// The labels of pictures and of sounds whose source has none, and of captions.
    pub picture: usize,
    pub sound: usize,
    pub caption: usize,
    /// Of what is imported: stills, films, sounds and 3D models; and of a new folder.
    pub imported: [i64; 4],
    pub folder: usize,
    pub transition: Color32,
    /// Tracks that are a target or that a source goes to; one that is muted, and one alone.
    pub on: Color32,
    pub mute: Color32,
    pub solo: Color32,
    /// Ends that are selected; where the rest moves along.
    pub end: Color32,
    pub ripple: Color32,
}

impl Colors {
    /// `label`, and the usual grey for none.
    pub fn label(&self, label: usize) -> Color32 {
        let own = label.checked_sub(1).and_then(|n| self.labels.get(n));
        own.copied()
            .unwrap_or_else(|| bae_ui::theme::label_color(0))
    }
}

/// Where the ends of clips are taken hold of, in points from a cut.
#[derive(Clone, Copy, Debug)]
pub struct Ends {
    /// From here to `cut` it is the clip that ends there.
    pub left: f32,
    pub cut: f32,
    /// From `cut` to here the one that begins there.
    pub right: f32,
    /// With [`Held::other_trim`] both between these.
    pub both: (f32, f32),
    /// How far beside a clip its end is taken where nothing else is.
    pub beside: f32,
}

/// A key that is held while something is dragged or pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// Ctrl; on a Mac Command.
    Command,
    Alt,
    Shift,
}

impl Hold {
    pub fn on(self, keys: Modifiers) -> bool {
        match self {
            Hold::Command => keys.command,
            Hold::Alt => keys.alt,
            Hold::Shift => keys.shift,
        }
    }
}

/// What is held for what.
#[derive(Clone, Copy, Debug)]
pub struct Held {
    /// Make room instead of covering what is there.
    pub insert: Hold,
    /// A copy instead of the clip.
    pub copy: Hold,
    /// Trim the other way: ripple, and both sides of a cut.
    pub other_trim: Hold,
    /// Add to what is selected; every track.
    pub more: Hold,
    /// Only itself, not what it is linked with.
    pub alone: Hold,
    /// A rectangle takes cuts instead of clips.
    pub cuts: Hold,
    /// With the wheel: larger and smaller; with that tool: smaller.
    pub zoom: Hold,
}

pub(crate) fn params(json: &str) -> Value {
    match json {
        "" => Value::Null,
        json => serde_json::from_str(json).expect("the data of the habits"),
    }
}

impl Habits {
    /// What the line `id` of a menu does. `None`: it is not made yet.
    pub(crate) fn line(&self, id: &str) -> Option<Doing> {
        let known = self.lines.iter().find(|(line, _)| *line == id);
        known.map(|(_, doing)| *doing)
    }

    /// Beside which panels `id` opens.
    pub(crate) fn near(&self, id: &str) -> &'static [&'static str] {
        let known = self.beside.iter().find(|(_, who)| who.contains(&id));
        known.or(self.beside.first()).map_or(&[], |(near, _)| near)
    }

    pub fn tool(&self, tool: Tool) -> &'static str {
        let known = self.tools.iter().find(|(t, _)| *t == tool);
        known.map_or("", |(_, name)| name)
    }

    pub(crate) fn doings(&self) -> impl Iterator<Item = (&'static str, Value, &'static str)> {
        let tools = self.tools.iter().map(|(tool, title)| {
            let params = serde_json::json!({ "tool": tool.id() });
            (crate::actions::TOOL, params, *title)
        });
        let others = self.variants.iter();
        tools.chain(others.map(|((id, json), title)| (*id, params(json), *title)))
    }

    pub(crate) fn preset(&self) -> WorkspacePreset {
        fn node(of: &Layout) -> Node {
            let all = |parts: &[(f32, Layout)]| -> Vec<(f32, Node)> {
                parts.iter().map(|(n, part)| (*n, node(part))).collect()
            };
            match of {
                Layout::Tabs(panels) => Node::tabs(panels),
                Layout::Row(parts) => Node::row(all(parts)),
                Layout::Column(parts) => Node::column(all(parts)),
            }
        }
        WorkspacePreset::new(self.workspace.1, self.keymap.0, node(&self.layout))
            .order(0)
            .craft(crate::WORKSPACE)
    }

    pub(crate) fn keymap(&self) -> Keymap {
        let mut keys = bae_ui::basics::bindings();
        keys.extend(self.keys.iter().map(|(chord, (id, json))| {
            let mut key = Binding::new(chord, id);
            // (PR-PROJECT-178 and 181: keys of that panel. The menu bar's is everywhere.)
            if *id == crate::actions::NEW_BIN && *chord != "Cmd+/" {
                key = key.when("edit_project");
            }
            // (Keys of one panel.)
            if let Some((_, panel)) = self.of_panel.iter().find(|(own, _)| own == chord) {
                key = key.when(*panel);
            }
            match params(json) {
                Value::Null => key,
                params => key.params(params),
            }
        }));
        // (What is still to be made has its key already, and the menus show it.)
        let own = crate::windows::bindings(self);
        let free = |own: &Binding| !keys.iter().any(|k: &Binding| k.chord == own.chord);
        let own: Vec<_> = own.into_iter().filter(free).collect();
        keys.extend(own);
        Keymap::new(self.keymap.1, keys)
    }
}
