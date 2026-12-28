//! What is asked of the app from anywhere: to run a command ([`Invocation`]), to let the user
//! choose files ([`files`]). Apart from the interface that answers, so that scripts and
//! programs without a window use the same types.

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

pub mod files;
pub mod work;

/// Runs invocations from any thread as if they came from the menu, one after the other: a
/// resource of the app while it has a window. Work done in the background ends with one.
#[derive(Clone)]
pub struct Actions(Arc<dyn Fn(Invocation) + Send + Sync>);

impl Actions {
    pub fn new(send: impl Fn(Invocation) + Send + Sync + 'static) -> Self {
        Actions(Arc::new(send))
    }

    pub fn send(&self, invocation: Invocation) {
        (self.0)(invocation);
    }
}

impl fmt::Debug for Actions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Actions")
    }
}

/// A request to run a command id with JSON parameters (`Null` = no parameters;
/// model commands receive `{}` instead).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Invocation {
    pub id: String,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub params: serde_json::Value,
}

impl Invocation {
    pub fn new(id: impl Into<String>) -> Self {
        Invocation {
            id: id.into(),
            params: serde_json::Value::Null,
        }
    }

    pub fn with_params(id: impl Into<String>, params: serde_json::Value) -> Self {
        Invocation {
            id: id.into(),
            params,
        }
    }

    /// The `"id"` string parameter (`workspace.switch`, `window.panel`).
    pub fn id_param(&self) -> Option<&str> {
        self.params.get("id").and_then(|v| v.as_str())
    }
}

/// Command ids handled by the shell itself.
pub mod ids {
    /// Undo the local author's last step (`Stage::undo`).
    pub const UNDO: &str = "edit.undo";
    /// Redo the local author's last undone step (`Stage::redo`).
    pub const REDO: &str = "edit.redo";
    /// Take back what was done in the undo group of the parameters, and only that
    /// (`Stage::take_back`): work of many commands that failed.
    pub const TAKE_BACK: &str = "edit.take_back";
    /// A step to undo that changed nothing in the project (`bae_ui::own_steps`).
    pub const OWN_STEP: &str = "edit.own_step";
    /// Take back a dialog's live preview (`Stage::end_preview`; commands run
    /// as one with the `live_preview` parameter).
    pub const REVERT_PREVIEW: &str = "edit.revert_preview";
    /// Give memory or disk back (AE Edit > Purge); params `{"what": "image_cache_memory"}`.
    pub const PURGE: &str = "motion.edit.purge";
    /// Quit the application.
    pub const QUIT: &str = "app.quit";
    /// Show the About window.
    pub const ABOUT: &str = "app.about";
    /// Open the keyboard shortcut editor.
    pub const KEYBOARD_SHORTCUTS: &str = "app.keyboard_shortcuts";
    /// New / open / close / save project (handled by the shell's project owner).
    /// `file.open_project` takes an optional `{"path": "<.bae or .baez>"}` (no
    /// dialog); without it the shell shows the native open dialog.
    pub const NEW_PROJECT: &str = "file.new_project";
    pub const OPEN_PROJECT: &str = "file.open_project";
    /// Open the first project of the recent list (AE's Open Most Recent
    /// Project, Ctrl+Alt+Shift+P).
    pub const OPEN_RECENT: &str = "file.open_recent";
    pub const CLOSE_PROJECT: &str = "file.close_project";
    pub const SAVE: &str = "file.save";
    pub const SAVE_AS: &str = "file.save_as";
    /// Save a copy elsewhere; the open project keeps its location and stays
    /// unsaved if it was (AE File > Save As > Save a Copy...).
    pub const SAVE_A_COPY: &str = "file.save_a_copy";
    /// Save under the project's name with the next number and go on working
    /// in that file (AE File > Increment and Save).
    pub const INCREMENT_AND_SAVE: &str = "file.increment_and_save";
    /// Reload the last saved version, after asking (AE File > Revert).
    pub const REVERT: &str = "file.revert";
    /// Show the saved project file in Finder / Explorer (Project panel ▸
    /// Reveal Project in Finder).
    pub const REVEAL_PROJECT: &str = "file.reveal_project";
    /// Switch workspace; params `{"id": "<workspace id>"}`.
    pub const SWITCH_WORKSPACE: &str = "workspace.switch";
    /// Open what is at `{"path": "<prim>"}` (a composition, a drawing, a sequence, or
    /// something in one) and bring its workspace to the front; `"time"`: the playhead
    /// goes there (flicks). See `bae_ui::Craft::show`.
    pub const SHOW: &str = "view.show";
    /// Restore the active workspace's saved layout.
    pub const RESET_WORKSPACE: &str = "workspace.reset";
    /// Save the current layout as the active workspace's saved layout.
    pub const SAVE_WORKSPACE: &str = "workspace.save";
    /// Save the current layout as a new workspace; params `{"title": "..."}`
    /// (without params: open Edit Workspaces).
    pub const NEW_WORKSPACE: &str = "workspace.new";
    pub const ASSIGN_WORKSPACE_SHORTCUT: &str = "workspace.assign_shortcut";
    /// Open the Edit Workspaces dialog (reorder, hide, delete).
    pub const EDIT_WORKSPACES: &str = "workspace.edit";
    /// Open (or focus) a panel; params `{"id": "<panel id>"}`.
    pub const OPEN_PANEL: &str = "window.panel";
    /// Close the focused panel.
    pub const CLOSE_PANEL: &str = "window.close_panel";
    /// Maximize / restore the focused panel group (AE: `~`).
    pub const MAXIMIZE_FRAME: &str = "window.maximize_frame";
    /// The next / previous panel of the focused group to the front (AE:
    /// Alt+Shift+. / Alt+Shift+,).
    pub const NEXT_TAB: &str = "window.next_tab";
    pub const PREVIOUS_TAB: &str = "window.previous_tab";
    /// Close the focused panel and every other panel of its kind (AE:
    /// Ctrl+Shift+W, Close Current Viewer or All Viewers of Same Type).
    pub const CLOSE_SAME_KIND: &str = "window.close_same_kind";
    /// Maximize / restore the application window (AE: Cmd/Ctrl+\).
    pub const MAXIMIZE_WINDOW: &str = "window.maximize_window";
    /// Move the application window to the main monitor and maximize it there
    /// (AE: Cmd/Ctrl+Alt+Backslash).
    pub const MAXIMIZE_ON_MAIN_MONITOR: &str = "window.maximize_on_main_monitor";
    /// Minimize the main window (macOS ⌘M, a system shortcut AE keeps without a
    /// menu item).
    pub const MINIMIZE: &str = "window.minimize";
    /// Switch the UI language; params `{"id": "en" | "zh"}`.
    pub const SET_LANGUAGE: &str = "app.language";
    /// Open the help documentation.
    pub const HELP: &str = "help.docs";
    /// Say `{"text": "…"}` in the status bar: why what the user just did
    /// changed nothing. With `"action": {"label", "id", "params"}` a link after it, with
    /// `"stays": true` until something else is said.
    pub const NOTICE: &str = "ui.notice";
    /// Show `{"path": "…"}` in its folder, or the nearest folder there is.
    pub const REVEAL_FILE: &str = "ui.reveal_file";
    /// Bring the panel `{"panel": "…"}` to the front, open or not.
    pub const SHOW_PANEL: &str = "ui.show_panel";
}
