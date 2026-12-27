//! A mask's own row (AE 26.2.1, `docs/reference/ae/interaction/mask-row.md`): its
//! lock, its color, its mode and Inverted.

use std::sync::OnceLock;

use bae_model::Value;
use bae_ui::color_picker::{self, ColorEdit};

use super::*;
use crate::masks;

/// From the arrow to the name: the color is between them.
pub(super) const COLOR_W: f32 = 17.0;
/// AE's mode menu, wider only where a name needs it.
const MODE_W: f32 = 64.0;

/// The mask modes in AE's menu order: title and token (Layer ▸ Mask ▸ Mode of the
/// command catalog).
fn modes() -> &'static [(&'static str, String)] {
    static MODES: OnceLock<Vec<(&'static str, String)>> = OnceLock::new();
    MODES.get_or_init(|| {
        let Some(crate::catalog::Node::Submenu(mask)) = menus::catalog_entry("Layer", "Mask")
        else {
            return Vec::new();
        };
        let modes = mask.children.iter().find_map(|n| match n {
            crate::catalog::Node::Submenu(s) if s.title == "Mode" => Some(s.children),
            _ => None,
        });
        menus::modes_in(modes.unwrap_or_default())
    })
}

/// What is asked of a mask's row.
pub(super) struct MaskRow<'a> {
    /// The mask and its layer.
    pub mask: &'a PrimPath,
    pub layer: &'a PrimPath,
    /// What screen readers call the row.
    pub title: &'a str,
    pub rect: Rect,
    /// Left of the color.
    pub color_x: f32,
    pub base: Id,
}

impl TimelinePanel {
    /// The controls of a mask's row. What changes its mode or Inverted changes all the
    /// selected masks where it is one of them, as the switches of layers do.
    // (Tests read the controls drawn.)
    #[cfg_attr(not(test), allow(clippy::needless_pass_by_ref_mut))]
    pub(super) fn mask_controls(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        cols: &Cols,
        row: &MaskRow<'_>,
        now: Time,
    ) {
        let MaskRow {
            mask,
            layer,
            title,
            rect,
            ..
        } = *row;
        let stage = cx.stage;
        let locked = masks::locked(stage, mask);
        if cols.visible(Column::Av) {
            // The layer's lock column.
            let r = Rect::from_min_size(
                pos2(rect.left() + cols.x(Column::Av) + SW * 3.0, rect.top()),
                vec2(SW, ROW_H),
            );
            let resp = ui
                .interact(r, row.base.with("mask_lock"), Sense::click())
                .labeled_toggle(
                    egui::WidgetType::Checkbox,
                    &bae_ui::a11y::context(&[title, tr("Lock")]),
                    locked,
                );
            let cell = switches::cell(r);
            switches::paint_cell(ui.painter(), cell, true);
            if locked {
                let at = Rect::from_center_size(cell.center(), vec2(12.0, 12.0));
                icons::paint(ui.painter(), at, Icon::Lock, color::ICON);
            }
            if resp.clicked() {
                // A locked layer's is refused, and the status bar says why.
                masks::set(
                    cx,
                    std::slice::from_ref(mask),
                    now,
                    "locked",
                    Value::Bool(!locked),
                );
                if !locked && !query::is_locked(stage, layer) {
                    let id = format!("{layer}#{mask}");
                    session.lock().selected_groups.retain(|g| *g != id);
                }
            }
        }
        self.mask_color(ui, cx, row, now);

        let left = rect.left() + cols.x(Column::Switches) + 4.0;
        let all = modes();
        let names: Vec<&str> = all.iter().map(|(title, _)| tr(title)).collect();
        let current = masks::mode(stage, mask);
        let mut sel = all.iter().position(|(_, m)| *m == current).unwrap_or(0);
        let before = sel;
        let r = Rect::from_min_size(
            pos2(left, rect.top() + 1.0),
            vec2(
                widgets::dropdown_fit_width(ui, &names).max(MODE_W),
                rect.height() - 2.0,
            ),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(r)
                .id_salt(row.base.with("mask_mode")),
        );
        let menu = widgets::dropdown(
            &mut child,
            row.base.with("mode_dd"),
            &mut sel,
            &names,
            r.width(),
        )
        .labeled_value(
            egui::WidgetType::ComboBox,
            &bae_ui::a11y::context(&[title, tr("Mode")]),
            names.get(sel).copied().unwrap_or(""),
        );
        if sel != before {
            masks::set_from_row(
                cx,
                session,
                mask,
                now,
                masks::ids::MASK_MODE,
                Value::Enum(all[sel].1.clone()),
            );
        }

        // AE: a switch's dark box, and the word.
        let on = masks::inverted(stage, mask);
        let cell = Rect::from_min_size(
            pos2(menu.rect.right() + 6.0, rect.top().round() + 1.0),
            vec2(13.0, 13.0),
        );
        let word =
            ui.painter()
                .layout_no_wrap(tr("Inverted").to_owned(), theme::body(), color::TEXT);
        let at = pos2(cell.right() + 4.0, rect.center().y - word.size().y / 2.0);
        let touch = Rect::from_min_max(
            pos2(cell.left() - 2.0, rect.top()),
            pos2(at.x + word.size().x + 2.0, rect.bottom()),
        );
        let resp = ui
            .interact(touch, row.base.with("mask_inverted"), Sense::click())
            .labeled_toggle(
                egui::WidgetType::Checkbox,
                &bae_ui::a11y::context(&[title, tr("Inverted")]),
                on,
            );
        #[cfg(test)]
        self.last_mask_controls
            .push((mask.clone(), menu.rect.center(), cell.center()));
        let ink = match resp.hovered() {
            true => color::TEXT_STRONG,
            false => color::TEXT,
        };
        switches::paint_cell(ui.painter(), cell, true);
        if on {
            let at = Rect::from_center_size(cell.center(), vec2(12.0, 12.0));
            icons::paint(ui.painter(), at, Icon::Checkmark, ink);
        }
        ui.painter().galley(at, word, ink);
        if resp.clicked() {
            masks::set_from_row(
                cx,
                session,
                mask,
                now,
                masks::ids::MASK_INVERTED,
                Value::Bool(!on),
            );
        }
    }

    /// The mask's color; a click opens the Color Picker on it.
    fn mask_color(&self, ui: &Ui, cx: &mut PanelContext<'_>, row: &MaskRow<'_>, now: Time) {
        let color = crate::viewer::mask_color(cx.stage, row.mask);
        let r = Rect::from_center_size(
            pos2(row.color_x + 6.0, row.rect.center().y),
            vec2(12.0, 13.0),
        );
        let label = tr("Mask Color");
        let resp = ui
            .interact(r, row.base.with("mask_color"), Sense::click())
            .labeled(
                egui::WidgetType::ColorButton,
                &bae_ui::a11y::context(&[row.title, label]),
            );
        theme::paint_true_color(ui.painter(), r, color);
        let id = row.base.with("mask_color_picker");
        let mut rgba = color.to_array().map(|v| f64::from(v) / 255.0);
        if let ColorEdit::Commit(c) =
            color_picker::swatch_picker(ui.ctx(), id, resp.clicked(), label, &mut rgba)
        {
            masks::set(
                cx,
                std::slice::from_ref(row.mask),
                now,
                "color",
                Value::Color(c),
            );
        }
    }
}
