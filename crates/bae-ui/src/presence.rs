//! The people editing a shared project with us, as panels show them: name and
//! color, what they selected and have open, where their playhead is, which
//! property they are editing, which panel is in front. The shell fills
//! [`Collaborators`] (an app resource) from the shared folder's presence;
//! panels read it to mark other people's work in their color. Nothing here
//! blocks anyone: edits meet in the document (CRDT), the marks are hints.

use std::sync::{Arc, RwLock};

use bae_model::{AuthorId, PrimPath, Time};
use egui::Color32;

/// Another person on the shared project.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Collaborator {
    /// Stable while they stay connected (their client ID).
    pub id: String,
    pub name: String,
    /// Who they are in the project's history (their edits' author), when
    /// they say ([`crate::history::AuthorNames`]).
    pub author: Option<AuthorId>,
    pub color: Color32,
    pub selection: Vec<PrimPath>,
    /// Comps open in their viewer and Timeline.
    pub open: Vec<PrimPath>,
    /// Their current comp and time.
    pub playhead: Option<(PrimPath, Time)>,
    /// The property they are editing (prim, attribute).
    pub property: Option<(PrimPath, String)>,
    /// The panel in front (panel kind).
    pub panel: Option<String>,
    /// The properties they are changing right now (prim, attribute): a drag
    /// or typing in progress, or a change a few seconds ago.
    pub editing: Vec<(PrimPath, String)>,
    /// The branch they work on when it is not the line edited here: where
    /// they are means nothing here, so nothing of it is set or shown.
    pub elsewhere: Option<String>,
}

impl Collaborator {
    /// They selected `path`.
    pub fn selects(&self, path: &PrimPath) -> bool {
        self.selection.contains(path)
    }

    /// They are editing attribute `attr` of `path`.
    pub fn edits(&self, path: &PrimPath, attr: &str) -> bool {
        self.property
            .as_ref()
            .is_some_and(|(p, a)| p == path && a == attr)
    }

    /// They are changing attribute `attr` of `path` right now.
    pub fn changing(&self, path: &PrimPath, attr: &str) -> bool {
        self.editing.iter().any(|(p, a)| p == path && a == attr)
    }

    /// They are changing a property of `prim` or of something inside it.
    pub fn changing_in(&self, prim: &PrimPath) -> bool {
        self.editing.iter().any(|(p, _)| prim.is_prefix_of(p))
    }
}

/// Everyone else on the shared project and whom the local user follows (an
/// app resource; empty while the project is not shared).
#[derive(Clone, Default)]
pub struct Collaborators(Arc<RwLock<State>>);

#[derive(Default)]
struct State {
    list: Arc<[Collaborator]>,
    following: Option<String>,
}

impl Collaborators {
    pub fn get(&self) -> Arc<[Collaborator]> {
        self.0.read().unwrap().list.clone()
    }

    /// Replaces the list; whom we follow is forgotten once they left.
    pub fn set(&self, list: Vec<Collaborator>) {
        let mut state = self.0.write().unwrap();
        if let Some(id) = &state.following
            && !list.iter().any(|c| c.id == *id)
        {
            state.following = None;
        }
        state.list = Arc::from(list);
    }

    /// The collaborator whose comp and time the local view follows.
    pub fn following(&self) -> Option<String> {
        self.0.read().unwrap().following.clone()
    }

    pub fn follow(&self, id: Option<String>) {
        self.0.write().unwrap().following = id;
    }
}
