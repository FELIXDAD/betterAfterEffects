//! The Layer panel's bottom bar, AE 26's two rows: what the panel shows of the
//! layer (the Object Matte views, the in and out points and the duration, the
//! View popup, Render and Freeze), centered, and under it the viewer's own
//! controls (magnification, transparency grid, grid and guide options, the
//! time). The Object Matte's propagation buttons, which AE only has as keys,
//! are at the right end of the second row.

use bae_ui::dialog;
use bae_ui::form;
use bae_ui::icons::{self, Icon};

use super::*;
use crate::viewer::bar as viewer_bar;

/// Height of a row.
pub(super) const ROW_H: f32 = 24.0;
/// Height of the bar.
pub(super) const HEIGHT: f32 = 2.0 * ROW_H;
/// Space between two groups of the first row.
const GROUP: f32 = 16.0;
/// Room around the text of a button in the bar's dark well style.
const WELL_PAD: f32 = 8.0;

/// Where the Object Matte's controls go in the bar.
#[derive(Clone, Copy)]
pub(crate) struct RotoSlots {
    /// The matte views with their color and opacity.
    pub views: Rect,
    /// The Freeze button.
    pub freeze: Rect,
    /// Stepping and propagating.
    pub transport: Rect,
}

/// What came of drawing the bar.
pub(super) struct Drawn {
    /// The in or out point set to the current time.
    pub edit: Option<Trim>,
    /// Where the Object Matte's controls go when the layer has one.
    pub slots: Option<RotoSlots>,
    /// The time was clicked.
    pub go_to_time: bool,
}

/// Width of the matte views: four buttons, the color, the opacity.
const VIEWS_W: f32 = 4.0 * 22.0 + 6.0 + 18.0 + 6.0 + 40.0;
/// Width of the propagation buttons.
const TRANSPORT_W: f32 = 6.0 * 22.0 + 2.0 * 9.0;

fn text_width(ui: &Ui, text: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), theme::body(), color::TEXT)
        .size()
        .x
        .ceil()
}

/// Width of a [`well_button`].
fn well_width(ui: &Ui, icon: bool, text: &str) -> f32 {
    let icon = if icon { 18.0 } else { 0.0 };
    text_width(ui, text) + icon + 2.0 * WELL_PAD
}

/// AE's button in the bar: a dark well with an icon and a text, lit while
/// `on`.
pub(super) fn well_button(ui: &Ui, rect: Rect, icon: Icon, text: &str, on: bool) -> egui::Response {
    let id = ui.id().with(("well", text));
    let resp =
        ui.interact(rect, id, Sense::click())
            .labeled_toggle(egui::WidgetType::Button, text, on);
    let p = widgets::unfaded(ui);
    let ink = widgets::field_frame(&p, rect, resp.hovered(), ui.is_enabled());
    if on && ui.is_enabled() {
        p.rect_filled(rect.shrink(1.0), 2.0, color::ROW_SELECTED);
    }
    let at = pos2(rect.left() + WELL_PAD - 2.0, rect.center().y - 8.0);
    icons::paint(&p, Rect::from_min_size(at, vec2(16.0, 16.0)), icon, ink);
    let galley = p.layout_no_wrap(text.to_owned(), theme::body(), ink);
    let y = rect.center().y - galley.size().y / 2.0;
    p.galley(pos2(rect.left() + WELL_PAD + 18.0, y), galley, ink);
    resp
}

/// The parts of the first row and what of them fits.
struct Fit {
    view: f32,
    duration: bool,
    times: bool,
    width: f32,
}

impl LayerPanel {
    /// Draws the bar. `roto`: the text of Freeze when the layer has an Object
    /// Matte.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn bar(
        &mut self,
        ui: &mut Ui,
        bar: Rect,
        info: &CompInfo,
        time: Time,
        effects: &[String],
        in_out: (Time, Time),
        opts: &mut crate::viewer::guides::ViewOptions,
        mag: f32,
        roto: Option<&str>,
    ) -> Drawn {
        ui.painter().rect_filled(bar, 0.0, color::PANEL);
        let rows = [0.0, ROW_H].map(|y| {
            Rect::from_min_size(bar.min + vec2(0.0, y), vec2(bar.width(), ROW_H))
                .shrink2(vec2(6.0, 2.0))
        });
        ui.painter().hline(
            bar.x_range(),
            bar.top() + ROW_H,
            Stroke::new(1.0, color::HOVER),
        );
        let row = |ui: &mut Ui, rect: Rect| {
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            child.set_clip_rect(rect.expand2(vec2(6.0, 2.0)).intersect(ui.clip_rect()));
            child
        };
        let mut first = row(ui, rows[0]);
        let (edit, slots) = self.layer_row(&mut first, info, time, effects, in_out, roto);
        let mut second = row(ui, rows[1]);
        let go_to_time = self.viewer_row(&mut second, info, time, opts, mag);
        let transport = Rect::from_min_max(
            pos2(
                (rows[1].right() - TRANSPORT_W).max(second.cursor().left()),
                rows[1].top(),
            ),
            rows[1].max,
        );
        let slots = slots.map(|(views, freeze)| RotoSlots {
            views,
            freeze,
            transport,
        });
        Drawn {
            edit,
            slots,
            go_to_time,
        }
    }

    fn layer_row(
        &mut self,
        ui: &mut Ui,
        info: &CompInfo,
        time: Time,
        effects: &[String],
        (in_point, out_point): (Time, Time),
        roto: Option<&str>,
    ) -> (Option<Trim>, Option<(Rect, Rect)>) {
        // The out point is exclusive; AE shows the last frame.
        let frame = info.frame_duration();
        let last = |out_point: Time, in_point: Time| {
            if out_point > in_point + frame {
                out_point - frame
            } else {
                in_point
            }
        };
        let (shown_in, shown_out) = match self.trim {
            Some((true, t)) => (t, last(out_point, t)),
            Some((false, t)) => (in_point, last(t, in_point)),
            None => (in_point, last(out_point, in_point)),
        };
        let times = [shown_in, shown_out].map(|t| common::timecode(info, t));
        let duration = common::timecode(info, shown_out + frame - shown_in);
        let duration = format!("Δ {duration}");
        let time_w = text_width(ui, &times[0]).max(text_width(ui, &times[1]));
        let view_label = tr("View:");
        let freeze_w = roto.map_or(0.0, |text| well_width(ui, true, text));
        let render_w = widgets::checkbox_width(ui, tr("Render"));

        // Where the row is narrower than AE's, first the View popup gets
        // shorter, then the duration goes, then the times beside the buttons.
        let fixed = roto.map_or(0.0, |_| VIEWS_W + GROUP + freeze_w + GROUP)
            + text_width(ui, view_label)
            + 6.0
            + GROUP
            + render_w;
        let duration_w = text_width(ui, &duration) + GROUP;
        let width = |view: f32, duration: bool, times: bool| {
            let times = if times { time_w + 6.0 } else { 0.0 };
            let duration = if duration { duration_w } else { 0.0 };
            fixed + view + 2.0 * (20.0 + times) + 12.0 + duration + GROUP
        };
        // `max_rect` grows with what does not fit.
        let (room, right) = (ui.max_rect().width(), ui.max_rect().right());
        let fit = [
            (180.0, true, true),
            (120.0, true, true),
            (120.0, false, true),
            (90.0, false, false),
        ]
        .map(|(view, duration, times)| Fit {
            view,
            duration,
            times,
            width: width(view, duration, times),
        });
        let fit = fit
            .iter()
            .find(|f| f.width <= room)
            .unwrap_or(&fit[fit.len() - 1]);
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(((room - fit.width) / 2.0).max(0.0).floor());
        let slot =
            |ui: &mut Ui, width: f32| ui.allocate_exact_size(vec2(width, 20.0), Sense::hover()).0;
        let views = roto.map(|_| {
            let rect = slot(ui, VIEWS_W);
            ui.add_space(GROUP);
            rect
        });
        // Set In / Out Point to Current Time, each with its time.
        let mut edit = None;
        for (glyph, tip, set, shown) in [
            (
                "{",
                "Set In Point to Current Time",
                Trim::In(time),
                &times[0],
            ),
            (
                "}",
                "Set Out Point to Current Time",
                Trim::Out(time + frame),
                &times[1],
            ),
        ] {
            let rect = slot(ui, 20.0);
            let resp = ui
                .interact(rect, ui.id().with(glyph), Sense::click())
                .labeled(egui::WidgetType::Button, tr(tip))
                .on_hover_text(format!("{}\n{shown}", tr(tip)));
            let ink = widgets::field_frame(ui.painter(), rect, resp.hovered(), true);
            let at = rect.center() - vec2(0.0, 1.0);
            ui.painter()
                .text(at, egui::Align2::CENTER_CENTER, glyph, theme::body(), ink);
            if resp.clicked() {
                edit = Some(set);
            }
            if fit.times {
                ui.add_space(6.0);
                form::text(ui, time_w, shown);
            }
            if glyph == "{" {
                ui.add_space(12.0);
            }
        }
        if fit.duration {
            ui.add_space(GROUP);
            ui.label(&duration);
        }
        ui.add_space(GROUP);
        ui.label(view_label);
        ui.add_space(6.0);
        let mut labels = vec![tr("None").to_owned(), tr("Masks").to_owned()];
        labels.extend(effects.iter().cloned());
        let items: Vec<&str> = labels.iter().map(String::as_str).collect();
        let mut i = match self.show {
            Show::Nothing => 0,
            Show::Masks => 1,
            Show::Effect(k) => (k + 2).min(items.len() - 1),
        };
        if widgets::dropdown(ui, "layer_view", &mut i, &items, fit.view).changed() {
            self.show = match i {
                0 => Show::Nothing,
                1 => Show::Masks,
                k => Show::Effect(k - 2),
            };
        }
        ui.add_space(GROUP);
        widgets::checkbox(ui, &mut self.render, tr("Render"));
        let freeze = roto.map(|_| {
            ui.add_space(GROUP);
            let at = slot(ui, freeze_w);
            // It stays reachable in a panel too narrow for the row, over what
            // is before it.
            let over = (at.right() - right).max(0.0);
            let at = at.translate(vec2(-over, 0.0));
            if over > 0.0 {
                let behind = at.expand2(vec2(6.0, 1.0));
                ui.painter().rect_filled(behind, 0.0, color::PANEL);
            }
            at
        });
        (edit, views.zip(freeze))
    }

    fn viewer_row(
        &mut self,
        ui: &mut Ui,
        info: &CompInfo,
        time: Time,
        opts: &mut crate::viewer::guides::ViewOptions,
        mag: f32,
    ) -> bool {
        ui.spacing_mut().item_spacing.x = 4.0;
        let chosen = viewer_bar::magnification(ui, self.zoom, None, mag, &mut self.zoom_edit);
        if let Some(zoom) = chosen {
            self.zoom = zoom.value();
            self.pan = egui::Vec2::ZERO;
        }
        viewer_bar::divider(ui);
        let name = tr("Toggle Transparency Grid");
        let grid = &mut self.display.grid;
        if icons::button(ui, Icon::TransparencyGrid, 20.0, *grid)
            .labeled_toggle(egui::WidgetType::Checkbox, name, *grid)
            .on_hover_text(name)
            .clicked()
        {
            *grid = !*grid;
        }
        // Choose grid and guide options (as in the Composition viewer).
        crate::viewer::guides::options_button(ui, opts, false);
        viewer_bar::divider(ui);
        viewer_bar::preview_time(ui, info, time)
    }
}

/// A row of controls in one of [`RotoSlots`].
pub(super) fn slot_ui(ui: &mut Ui, slot: Rect) -> Ui {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(slot)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.set_clip_rect(slot.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing.x = 0.0;
    child
}

/// An icon of the Object Matte's controls, greyed unless `enabled`.
pub(super) fn icon(ui: &mut Ui, icon: Icon, label: &str, enabled: bool, on: bool) -> bool {
    dialog::enabled_ui(ui, enabled, |ui| {
        let (rect, resp) = ui.allocate_exact_size(vec2(22.0, 20.0), Sense::click());
        let resp = if on {
            resp.labeled_toggle(egui::WidgetType::Button, label, true)
        } else {
            resp.labeled(egui::WidgetType::Button, label)
        };
        let p = widgets::unfaded(ui);
        let well = rect.shrink2(vec2(1.0, 0.0));
        if on {
            p.rect_filled(well, 3.0, color::ROW_SELECTED);
        } else if resp.hovered() && enabled {
            p.rect_filled(well, 3.0, color::HOVER);
        }
        let ink = if enabled {
            color::ICON
        } else {
            widgets::DISABLED_INK
        };
        let glyph = Rect::from_center_size(rect.center(), vec2(16.0, 16.0));
        icons::paint(&p, glyph, icon, ink);
        resp.on_hover_text(label).clicked()
    })
}
