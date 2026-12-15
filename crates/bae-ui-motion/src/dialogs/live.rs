//! Live preview in AE's value dialogs (Preview checked): the project shows
//! the dialog's values while it is open. Each change takes back what the
//! preview applied and applies the commands for the new values, as one step
//! of an undo group ([`bae_model::UNDO_GROUP`]); OK keeps that step (one undo
//! step, one History entry, named by the command), Cancel or unchecking
//! Preview takes it back with nothing left to redo
//! ([`bae_ui::action::ids::REVERT_PREVIEW`]).

use bae_model::{UNDO_GROUP, UndoGroup};
use bae_ui::PanelContext;
use serde_json::{Value, json};

/// The commands a dialog's values come to: `(command id, params)`.
pub(crate) type Commands = Vec<(&'static str, Value)>;

#[derive(Clone, Debug)]
pub(crate) struct LivePreview {
    group: UndoGroup,
    /// What the project shows now on top of the values the dialog opened
    /// with (empty: nothing applied).
    applied: Commands,
    /// The commands of the values the dialog opened with: they change
    /// nothing, so they show nothing.
    opened: Option<Commands>,
}

impl Default for LivePreview {
    fn default() -> Self {
        Self {
            group: UndoGroup::new(),
            applied: Vec::new(),
            opened: None,
        }
    }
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
            return;
        }
        self.revert(cx);
        for (id, params) in &commands {
            let mut params = params.clone();
            params[UNDO_GROUP] = json!(self.group);
            cx.invoke_with(id, params);
        }
        self.applied = commands;
    }

    /// Takes back what the preview applied (Cancel, Preview unchecked).
    pub fn revert(&mut self, cx: &mut PanelContext<'_>) {
        if !self.applied.is_empty() {
            cx.invoke_with(
                bae_ui::action::ids::REVERT_PREVIEW,
                json!({ UNDO_GROUP: self.group }),
            );
            self.applied.clear();
        }
    }

    /// OK: runs `commands` unless the preview shows them already (then its
    /// step is the dialog's step).
    pub fn finish(&mut self, cx: &mut PanelContext<'_>, commands: Commands) {
        if commands == self.applied {
            self.applied.clear();
            return;
        }
        self.revert(cx);
        for (id, params) in commands {
            cx.invoke_with(id, params);
        }
    }
}
