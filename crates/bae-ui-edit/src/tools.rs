//! The Tools panel. What is in it is a table (`windows/tools.txt`): the slots of the original with
//! all of their tools, of which those nobody has made yet are grey.

use bae_ui::{Panel, PanelContext, TabInfo, tr};
use bae_ui_panels::table::{self, Is, Kind, Part, Side, Step, Value, Window};
use egui::{Ui, UiBuilder};

use crate::actions;
use crate::session::{EditSession, SharedEdit, Tool};

pub(crate) const TOOLS: &str = "edit_tools";
/// A column of them, in the middle of a panel that has no room for two.
const COLUMN: f32 = 46.0;

pub(crate) struct ToolsPanel {
    session: SharedEdit,
    window: Option<&'static Window>,
}

impl ToolsPanel {
    pub fn new(session: SharedEdit) -> Self {
        let window = crate::windows::tables().get(TOOLS);
        ToolsPanel { session, window }
    }
}

struct Tools<'a>(&'a mut EditSession);

impl Side for Tools<'_> {
    fn is(&self, _: &PanelContext<'_>, tool: &Part) -> Is {
        match Tool::of(tool.id).filter(|_| tool.kind == Kind::Tool) {
            Some(tool) => Is::Now(Value::On(self.0.tool == tool)),
            None => Is::NotDone,
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Value, _: Step) {}

    fn press(&mut self, _: &mut PanelContext<'_>, tool: &Part) {
        if let Some(tool) = Tool::of(tool.id) {
            self.0.tool = tool;
        }
    }
}

impl Panel for ToolsPanel {
    fn tab(&self, cx: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(tr(cx.kind_title)).bare()
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let Some(window) = self.window else { return };
        let mut place = ui.available_rect_before_wrap();
        let beside = (place.width() - COLUMN) / 2.0;
        if place.width() < 2.0 * COLUMN && beside > 0.0 {
            place = place.shrink2(egui::vec2(beside, 0.0));
        }
        let mut session = self.session.lock();
        ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
            table::show(ui, cx, window, &mut Tools(&mut session));
        });
    }

    fn on_action(&mut self, action: &bae_ui::Invocation, cx: &mut PanelContext<'_>) -> bool {
        actions::run(&self.session, action, cx)
    }
}
