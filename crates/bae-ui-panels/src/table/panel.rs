//! A panel of the dock whose controls are a table's.

use bae_ui::{Panel, PanelContext, TabInfo};
use egui::Ui;

use super::{Side, Window};

pub struct TablePanel<S> {
    window: &'static Window,
    side: S,
}

impl<S: Side + 'static> TablePanel<S> {
    pub fn new(window: &'static Window, side: S) -> Self {
        TablePanel { window, side }
    }
}

impl<S: Side + 'static> Panel for TablePanel<S> {
    /// (By the table: another craft can have another word for the same English one.)
    fn tab(&self, _: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(self.window.title.get())
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        super::show(ui, cx, self.window, &mut self.side);
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        super::menu(ui, cx, self.window, &mut self.side);
    }
}
