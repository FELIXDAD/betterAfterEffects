//! Workspace presets: a dock layout plus the keymap that goes with it.
//!
//! Presets are registered in `bae_app::Registry<WorkspacePreset>` (id e.g.
//! `"motion"`, `"review"`, `"agent"`); the workspace bar lists them by
//! [`WorkspacePreset::order`]. The user's own modifications (AE's "Save Changes to
//! this Workspace") are stored separately by the shell; a preset is what "Reset"
//! goes back to when nothing was saved.

use crate::dock::{Layout, Node};

/// A registered workspace.
#[derive(Clone, Debug)]
pub struct WorkspacePreset {
    /// English title; displayed through [`crate::i18n::tr`].
    pub title: String,
    /// Id of the keymap (`Registry<Keymap>`) active in this workspace.
    pub keymap: String,
    /// Default layout. Panel ids that no module registered show a placeholder.
    pub layout: Layout,
    /// Position in the workspace bar (ascending).
    pub order: i32,
    /// One English sentence for the first-launch role picker (empty: not a role).
    pub description: String,
    /// Whose workspace it is ([`crate::Craft`]'s id): what is selected and plays is
    /// asked of that one, and only its menus show.
    pub craft: String,
    /// Panels that have no place in the layout open beside this one.
    pub beside: Option<crate::dock::PanelId>,
}

/// The craft of a workspace that does not say: BAE's own.
pub const MOTION: &str = "motion";
/// The craft of BAI's workspaces.
pub const DRAW: &str = "draw";
/// The craft of BPR's workspaces.
pub const EDIT: &str = "edit";
/// The craft of BPS's workspaces.
pub const PHOTO: &str = "photo";

impl WorkspacePreset {
    pub fn new(title: impl Into<String>, keymap: impl Into<String>, root: Node) -> Self {
        WorkspacePreset {
            title: title.into(),
            keymap: keymap.into(),
            layout: Layout {
                root,
                floating: Vec::new(),
            },
            order: 0,
            description: String::new(),
            craft: MOTION.to_owned(),
            beside: None,
        }
    }

    pub fn beside(mut self, panel: &str) -> Self {
        self.beside = Some(crate::dock::PanelId::new(panel));
        self
    }

    pub fn craft(mut self, id: impl Into<String>) -> Self {
        self.craft = id.into();
        self
    }

    /// Offer this workspace in the first-launch role picker.
    pub fn description(mut self, text: impl Into<String>) -> Self {
        self.description = text.into();
        self
    }

    pub fn order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }

    /// Every panel id in the layout (docked and floating).
    pub fn panel_ids(&self) -> Vec<crate::dock::PanelId> {
        self.layout.panel_ids()
    }
}
