//! Live preview in AE's value dialogs (Preview checked): the project shows
//! the dialog's values while it is open. They are only shown
//! ([`bae_model::Stage::preview`]): nothing of them is saved, undone or sent
//! to the others in a shared project. OK runs the commands as one step (one
//! undo step, one History entry, named by the command); Cancel or unchecking
//! Preview shows the project as it is
//! ([`bae_ui::action::ids::REVERT_PREVIEW`]).

use bae_model::{PREVIEW, UNDO_GROUP, UndoGroup};
use bae_ui::PanelContext;
use serde_json::{Value, json};

/// The commands a dialog's values come to: `(command id, params)`.
pub(crate) type Commands = Vec<(&'static str, Value)>;

#[derive(Clone, Debug, Default)]
pub(crate) struct LivePreview {
    /// What the project shows now on top of the values the dialog opened
    /// with (empty: nothing).
    applied: Commands,
    /// The project was seen showing `applied`. An edit from elsewhere (a
    /// collaborator, an agent) ends a preview; then it is shown again.
    seen: bool,
    /// The commands of the values the dialog opened with: they change
    /// nothing, so they show nothing.
    opened: Option<Commands>,
}

impl LivePreview {
    /// A preview for a dialog that opened with the values of `commands`
    /// (they change nothing, so they show nothing).
    pub fn opened_with(commands: Commands) -> Self {
        Self {
            opened: Some(commands),
            ..Self::default()
        }
    }

    /// Shows `commands` (the dialog's current values) in the project, unless
    /// that is what it shows already.
    pub fn show(&mut self, cx: &mut PanelContext<'_>, commands: Commands) {
        if self.opened.as_ref() == Some(&commands) {
            self.revert(cx);
            return;
        }
        if commands == self.applied {
            let shown = cx.stage.has_preview();
            if shown || !self.seen {
                self.seen |= shown;
                return;
            }
        }
        self.revert(cx);
        for (id, params) in &commands {
            let mut params = params.clone();
            params[PREVIEW] = json!(true);
            cx.invoke_with(id, params);
        }
        self.applied = commands;
    }

    /// Shows the project as it is (Cancel, Preview unchecked).
    pub fn revert(&mut self, cx: &mut PanelContext<'_>) {
        if !self.applied.is_empty() {
            cx.invoke(bae_ui::action::ids::REVERT_PREVIEW);
        }
        self.applied.clear();
        self.seen = false;
    }

    /// OK: runs `commands` as one step (which ends the preview by itself).
    pub fn finish(&mut self, cx: &mut PanelContext<'_>, commands: Commands) {
        if commands.is_empty() {
            self.revert(cx);
            return;
        }
        *self = Self::default();
        let group = UndoGroup::new();
        for (id, mut params) in commands {
            params[UNDO_GROUP] = json!(group);
            cx.invoke_with(id, params);
        }
    }
}
