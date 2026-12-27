//! Small parts of lists: the field a name is changed in, the menu of a right click.

use bae_ui::theme::color;
use bae_ui::{Accessible as _, tr};
use egui::{Id, Ui};

/// An inline rename field (AE: Enter or clicking elsewhere commits, Esc cancels).
/// Returns `None` while editing, `Some(None)` when cancelled, `Some(Some(text))`
/// when committed. Focus is requested once, when the field first appears.
pub fn rename_field(
    ui: &mut Ui,
    rect: egui::Rect,
    buf: &mut String,
    id: Id,
) -> Option<Option<String>> {
    let started = ui.data(|d| d.get_temp::<bool>(id)).is_none();
    let r = ui
        .put(
            rect,
            egui::TextEdit::singleline(buf)
                .id(id.with("field"))
                .text_color(color::TEXT_STRONG),
        )
        .labeled(egui::WidgetType::TextEdit, tr("Name"));
    if started {
        r.request_focus();
        // AE selects the whole name: typing replaces it.
        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), r.id) {
            let end = egui::text::CCursor::new(buf.chars().count());
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    end,
                )));
            state.store(ui.ctx(), r.id);
        }
        ui.data_mut(|d| d.insert_temp(id, true));
        return None;
    }
    let (enter, escape) = ui.input(|i| {
        (
            i.key_pressed(egui::Key::Enter),
            i.key_pressed(egui::Key::Escape),
        )
    });
    let result = if escape {
        Some(None)
    } else if enter || r.lost_focus() || !r.has_focus() {
        Some(Some(buf.clone()))
    } else {
        None
    };
    if result.is_some() {
        ui.data_mut(|d| d.remove::<bool>(id));
    }
    result
}

/// Non-generic: egui's menu code costs several KiB for each closure type.
///
/// `resp.context_menu(add)`; scrolling in a floating panel window too small
/// for it (`bae_ui::native_menu::scroll_within_window`).
pub fn context_menu(resp: &egui::Response, add: &mut dyn FnMut(&mut Ui)) {
    resp.context_menu(|ui| bae_ui::native_menu::scroll_within_window(ui, |ui| add(ui)));
}
