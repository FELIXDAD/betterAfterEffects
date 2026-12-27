//! The Tools panel, and which of its tools is in use.
// Covers in part: `ai:menu/Adobe Advanced Toolbar Menu`: only the selection tool, hand and zoom do something, the basic toolbar and toolbars of one's own are missing

use bae_ui::{Binding, PanelContext, PanelSpawn};
use bae_ui_panels::table::{Is, Part, Side, Step, Value as Shown, Window, tool_keys};
use serde_json::json;

use crate::i18n::tr;
use crate::state::{self, SharedDraw};

/// The action of the tools' keys: `{"id": …}`.
pub const CHOOSE: &str = "draw.tool";
/// The panel.
pub const TOOLS: &str = "ai.tools";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Selection,
    // Covers in part: `ai:tool/Adobe Scroll Tool`: not compared with Illustrator in a window yet
    Hand,
    // Covers in part: `ai:tool/Adobe Zoom Tool`: not compared with Illustrator in a window yet, no frame around what is to be seen
    Zoom,
}

impl Tool {
    /// By its name in the table. `None`: it is still to be made.
    pub fn of(id: &str) -> Option<Self> {
        Some(match id {
            "selection" => Tool::Selection,
            "hand" => Tool::Hand,
            "zoom" => Tool::Zoom,
            _ => return None,
        })
    }
}

pub fn keys(window: &Window) -> Vec<Binding> {
    tool_keys(window, CHOOSE)
}

/// A key was pressed.
pub fn choose(cx: &mut PanelContext<'_>, id: &str) {
    match Tool::of(id) {
        Some(tool) => state::of(cx.resources).lock().tool = tool,
        None => cx.notice(tr("Not done yet")),
    }
}

pub struct Tools {
    state: SharedDraw,
}

impl Tools {
    pub fn new(spawn: &PanelSpawn<'_>) -> Self {
        Tools {
            state: state::of(spawn.resources),
        }
    }
}

impl Side for Tools {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        match Tool::of(control.id) {
            Some(tool) => Is::Now(Shown::On(self.state.lock().tool == tool)),
            None => Is::NotDone,
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Shown, _: Step) {}

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        cx.invoke_with(CHOOSE, json!({"id": control.id}));
    }
}

pub const ZH: &[(&str, &str)] = &[("Tools", "工具")];
