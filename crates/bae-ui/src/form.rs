//! Panels laid out as forms (Tracker, Smoother, Wiggler, Motion Sketch, Mask
//! Interpolation, …), so that they all line up the same way.
//!
//! AE 26's rules, measured at 100 %: the labels end on one line, right-aligned;
//! the controls after them start on one line; buttons side by side are equally
//! wide and span the form; a button on its own ends at the form's right edge.
//! The form keeps its width at the panel's left edge when the panel is wider.
//! Where the panel is narrower BAE shrinks the controls instead of cutting
//! them off.
//!
//! ```
//! # use bae_ui::form::{Form, Spec};
//! # fn panel(ui: &mut egui::Ui, speed: &mut f64) {
//! let spec = Spec { labels: &["Speed:", "Smoothing:"], ..Spec::default() };
//! Form::show(ui, spec, |ui, form| {
//!     form.row(ui, "Speed:", |ui| ui.add(bae_ui::widgets::HotNumber::new(speed)));
//!     if form.end_button(ui, "Apply").clicked() {}
//! });
//! # }
//! ```

use egui::{Align, Color32, CornerRadius, Layout, Margin, Rect, Response, Sense, Ui, pos2, vec2};

use crate::a11y::Accessible as _;
use crate::icons::{self, Icon};
use crate::theme::{self, color, metrics};
use crate::widgets;

/// Height of a form's controls and buttons.
pub const ROW_H: f32 = 20.0;
/// Height of the controls and buttons in a [`column`].
pub const COLUMN_ROW_H: f32 = 24.0;
/// Space between two rows.
pub const ROW_GAP: f32 = 3.0;
/// Space between a label and its control.
pub const LABEL_GAP: f32 = 4.0;
/// Space between buttons side by side.
pub const BUTTON_GAP: f32 = 4.0;
/// Space on both sides of a button's text.
const BUTTON_PAD: f32 = 11.0;
/// A control in a panel too narrow for the form keeps this width.
const MIN_CONTROL: f32 = 56.0;

/// AE 26's panel button: a filled pill, darker while it cannot be pressed.
const PILL: Color32 = Color32::from_rgb(0x6a, 0x6a, 0x6a);
const PILL_HOVER: Color32 = Color32::from_rgb(0x4b, 0x4b, 0x4b);
const PILL_PRESSED: Color32 = Color32::from_rgb(0x3d, 0x3d, 0x3d);
const PILL_DISABLED: Color32 = Color32::from_rgb(0x30, 0x30, 0x30);
const PILL_INK: Color32 = Color32::from_rgb(0xd0, 0xd0, 0xd0);
const PILL_INK_HOVER: Color32 = Color32::from_rgb(0xeb, 0xeb, 0xeb);

/// What a form's columns have to hold (texts already translated).
#[derive(Clone, Copy)]
pub struct Spec<'a> {
    /// Every label of the form: the label column fits the longest.
    pub labels: &'a [&'a str],
    /// The label column's least width.
    pub label_width: f32,
    /// The width of the form's dropdowns.
    pub control_width: f32,
    /// Texts of the buttons that stand side by side, two to a row: the form
    /// is wide enough to give each the same width.
    pub buttons: &'a [&'a str],
}

impl Default for Spec<'_> {
    fn default() -> Self {
        Self {
            labels: &[],
            label_width: 60.0,
            control_width: 124.0,
            buttons: &[],
        }
    }
}

/// The columns of a form.
#[derive(Clone, Copy, Debug)]
pub struct Form {
    /// Width of the label column.
    pub label: f32,
    /// Width of the control column.
    pub control: f32,
}

impl Form {
    /// The columns for `spec` in a panel with `available` points for them.
    pub fn new(ui: &Ui, spec: Spec<'_>, available: f32) -> Self {
        let label = spec
            .labels
            .iter()
            .map(|l| text_width(ui, l, theme::body()))
            .fold(spec.label_width, f32::max)
            .ceil();
        let button = spec
            .buttons
            .iter()
            .map(|b| button_width(ui, b))
            .fold(0.0, f32::max);
        let control = spec
            .control_width
            .max(2.0 * button + BUTTON_GAP - label - LABEL_GAP);
        let control = control
            .min(available - label - LABEL_GAP)
            .max(MIN_CONTROL)
            .floor();
        Self { label, control }
    }

    /// Width of the whole form.
    pub fn width(&self) -> f32 {
        self.label + LABEL_GAP + self.control
    }

    /// The width of a panel that shows the whole form.
    pub fn panel_width(ui: &Ui, spec: Spec<'_>) -> f32 {
        Self::new(ui, spec, f32::INFINITY).width() + 2.0 * metrics::PANEL_PADDING
    }

    /// Draws a form at the panel's left edge, inset as AE's.
    pub fn show<R>(ui: &mut Ui, spec: Spec<'_>, add: impl FnOnce(&mut Ui, &Form) -> R) -> R {
        let pad = metrics::PANEL_PADDING;
        let form = Self::new(ui, spec, ui.available_width() - 2.0 * pad);
        egui::Frame::new()
            .inner_margin(Margin::same(pad as i8))
            .show(ui, |ui| {
                ui.set_width(form.width());
                ui.spacing_mut().item_spacing = vec2(LABEL_GAP, ROW_GAP);
                ui.spacing_mut().interact_size.y = ROW_H;
                add(ui, &form)
            })
            .inner
    }

    /// A row: `label` at the end of the label column, then the controls.
    pub fn row<R>(&self, ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
        ui.horizontal(|ui| {
            label_to(ui, self.label, label);
            add(ui)
        })
        .inner
    }

    /// Buttons side by side, equally wide, across the form. Returns the one
    /// clicked. `buttons`: text and whether it can be pressed.
    pub fn buttons(&self, ui: &mut Ui, buttons: &[(&str, bool)]) -> Option<usize> {
        let n = buttons.len().max(1) as f32;
        let width = ((self.width() - BUTTON_GAP * (n - 1.0)) / n).floor();
        let mut clicked = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let left = ui.max_rect().left();
            for (i, (text, enabled)) in buttons.iter().enumerate() {
                let x = if i + 1 == buttons.len() && i > 0 {
                    self.width() - width
                } else {
                    i as f32 * (width + BUTTON_GAP)
                };
                ui.add_space((left + x - ui.cursor().left()).max(0.0));
                if button_enabled(ui, *enabled, text, width).clicked() {
                    clicked = Some(i);
                }
            }
        });
        clicked
    }

    /// A button on its own (Apply), ending at the form's right edge.
    pub fn end_button(&self, ui: &mut Ui, text: &str) -> Response {
        let width = button_width(ui, text).max(70.0).min(self.width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(self.width() - width);
            button(ui, text, width)
        })
        .inner
    }

    /// Checkboxes in one row across the form: the first at its left edge, the
    /// last ending at its right edge, the others evenly between. Returns the
    /// one clicked, its value already changed.
    pub fn checks(&self, ui: &mut Ui, checks: &mut [(&str, bool)]) -> Option<usize> {
        let last = checks
            .last()
            .map_or(0.0, |(text, _)| widgets::checkbox_width(ui, text));
        let widest = checks
            .iter()
            .take(checks.len().saturating_sub(1))
            .map(|(text, _)| widgets::checkbox_width(ui, text))
            .fold(0.0, f32::max);
        let steps = checks.len().saturating_sub(1).max(1) as f32;
        let pitch = ((self.width() - last) / steps).floor();
        let mut clicked = None;
        if pitch < widest + LABEL_GAP {
            // Too narrow for one row.
            for (i, (text, on)) in checks.iter_mut().enumerate() {
                if widgets::checkbox(ui, on, text).changed() {
                    clicked = Some(i);
                }
            }
            return clicked;
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let left = ui.max_rect().left();
            let count = checks.len();
            for (i, (text, on)) in checks.iter_mut().enumerate() {
                // (What is left of the whole steps goes before the last one: it ends at the edge.)
                let from = match i > 0 && i + 1 == count {
                    true => self.width() - last,
                    false => i as f32 * pitch,
                };
                ui.add_space((left + from - ui.cursor().left()).max(0.0));
                if widgets::checkbox(ui, on, text).changed() {
                    clicked = Some(i);
                }
            }
        });
        clicked
    }

    /// A line across the form between two groups of rows.
    pub fn separator(&self, ui: &mut Ui) {
        let (rect, _) = ui.allocate_exact_size(vec2(self.width(), 7.0), Sense::hover());
        ui.painter().hline(
            rect.x_range(),
            rect.center().y.round() + 0.5,
            egui::Stroke::new(1.0, color::ROW),
        );
    }

    /// A note under the controls, wrapped to the form's width.
    pub fn note(&self, ui: &mut Ui, text: &str) {
        ui.add(egui::Label::new(egui::RichText::new(text).color(color::TEXT_DIM)).wrap());
    }
}

/// The other arrangement of AE's panels (Content-Aware Fill): one column, at
/// most `width` wide, each label above its control and every control across
/// the column.
pub fn column<R>(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui, f32) -> R) -> R {
    const INSET: f32 = 22.0;
    let room = ui.available_width();
    let inset = ((room - width) / 2.0).clamp(metrics::PANEL_PADDING, INSET);
    let width = width.min(room - 2.0 * inset).max(MIN_CONTROL).floor();
    egui::Frame::new()
        .inner_margin(Margin::symmetric(inset as i8, 6))
        .show(ui, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing = vec2(LABEL_GAP, 4.0);
            ui.spacing_mut().interact_size.y = COLUMN_ROW_H;
            add(ui, width)
        })
        .inner
}

/// A label above a [`column`]'s control.
pub fn heading(ui: &mut Ui, text: &str) -> Response {
    let resp = ui.label(text);
    ui.add_space(-2.0);
    resp
}

fn text_width(ui: &Ui, text: &str, font: egui::FontId) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), font, color::TEXT)
        .size()
        .x
}

fn button_font(ui: &Ui) -> egui::FontId {
    theme::bold(ui.ctx(), metrics::FONT_SIZE).unwrap_or_else(theme::body)
}

/// The width of a form's dropdown that fits the longest of `items`.
pub fn dropdown_width(ui: &Ui, items: &[&str]) -> f32 {
    let widest = items
        .iter()
        .map(|i| text_width(ui, i, theme::body()))
        .fold(0.0, f32::max);
    // The text's inset, a gap and the arrow's room.
    (widest + 9.0 + 24.0).ceil()
}

/// The width that fits `text` in a [`button`].
pub fn button_width(ui: &Ui, text: &str) -> f32 {
    (text_width(ui, text, button_font(ui)) + 2.0 * BUTTON_PAD).ceil()
}

/// A label whose text ends `width` points from here, greyed in a disabled `ui`.
pub fn label_to(ui: &mut Ui, width: f32, text: &str) -> Response {
    let height = ui.spacing().interact_size.y;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    if ui.is_rect_visible(rect) {
        let ink = if ui.is_enabled() {
            color::TEXT
        } else {
            widgets::DISABLED_INK
        };
        let galley = ui
            .painter()
            .layout_no_wrap(text.to_owned(), theme::body(), ink);
        let at = pos2(
            rect.right() - galley.size().x,
            rect.center().y - galley.size().y / 2.0,
        );
        widgets::unfaded(ui).galley(at, galley, ink);
    }
    resp.labeled(egui::WidgetType::Label, text)
}

/// AE 26's panel button: a filled pill with bold text, as high as the
/// controls around it. `width` 0 fits the text.
pub fn button(ui: &mut Ui, text: &str, width: f32) -> Response {
    let width = if width > 0.0 {
        width
    } else {
        button_width(ui, text)
    };
    let height = ui.spacing().interact_size.y.max(ROW_H);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let resp = resp.labeled(egui::WidgetType::Button, text);
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let hot = resp.hovered() || resp.is_pointer_button_down_on();
    let (fill, ink) = if !ui.is_enabled() {
        (PILL_DISABLED, widgets::DISABLED_INK)
    } else if theme::active_skin().is_some() {
        // The other skins have no color for AE's light pill that keeps its
        // text readable: their on and selected fills, which do.
        let fill = if hot {
            color::ROW_SELECTED
        } else {
            color::BUTTON_ON
        };
        (fill, color::TEXT_STRONG)
    } else if resp.is_pointer_button_down_on() {
        (PILL_PRESSED, PILL_INK_HOVER)
    } else if hot {
        (PILL_HOVER, PILL_INK_HOVER)
    } else {
        (PILL, PILL_INK)
    };
    let p = widgets::unfaded(ui);
    p.rect_filled(rect, CornerRadius::same((height / 2.0) as u8), fill);
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), button_font(ui), ink);
    // A panel too narrow for the text: cut it with an ellipsis.
    job.wrap.max_width = (width - 2.0 * (BUTTON_PAD - 4.0)).max(1.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = p.layout_job(job);
    let at = rect.center() - galley.size() / 2.0;
    p.galley(at, galley, ink);
    resp
}

/// [`button`], greyed and inert unless `enabled`.
pub fn button_enabled(ui: &mut Ui, enabled: bool, text: &str, width: f32) -> Response {
    crate::dialog::enabled_ui(ui, enabled, |ui| button(ui, text, width))
}

/// A bare icon in a row of a form (the Tracker's Analyze buttons), `width`
/// wide with the space around it, `name` also its hover text.
pub fn icon_button(ui: &mut Ui, icon: Icon, width: f32, name: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::click());
    let resp = resp.labeled(egui::WidgetType::Button, name);
    if ui.is_rect_visible(rect) {
        let ink = if !ui.is_enabled() {
            widgets::DISABLED_INK
        } else if resp.hovered() {
            color::TEXT_STRONG
        } else {
            color::ICON
        };
        let glyph = Rect::from_center_size(rect.center(), vec2(16.0, 16.0));
        icons::paint(&widgets::unfaded(ui), glyph, icon, ink);
    }
    resp.on_hover_text(name).on_disabled_hover_text(name)
}

/// The value of a row that is only text, cut with an ellipsis at `width`.
pub fn text(ui: &mut Ui, width: f32, text: &str) -> Response {
    ui.allocate_ui_with_layout(
        vec2(width, ROW_H),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_height(ROW_H);
            ui.add(egui::Label::new(text).truncate())
        },
    )
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(spec: Spec<'_>, available: f32) -> Form {
        let ctx = crate::testing::ctx_with_fonts();
        let mut form = None;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            form = Some(Form::new(ui, spec, available));
        });
        out.textures_delta.clear();
        form.expect("drawn")
    }

    #[test]
    fn a_wide_panel_keeps_the_form_and_a_narrow_one_shrinks_its_controls() {
        let spec = Spec {
            labels: &["A:"],
            label_width: 78.0,
            control_width: 110.0,
            buttons: &["OK"],
        };
        let wide = form(spec, 600.0);
        assert_eq!((wide.label, wide.control), (78.0, 110.0));
        assert_eq!(form(spec, 160.0).width(), 160.0);
        assert_eq!(form(spec, 20.0).control, MIN_CONTROL);
    }

    #[test]
    fn long_texts_widen_their_columns() {
        let long = "A label a good deal longer than the column";
        let spec = Spec {
            labels: &["A:", long],
            label_width: 60.0,
            control_width: 100.0,
            buttons: &["A button text that is longer than half of the form"],
        };
        let f = form(spec, 2000.0);
        assert!(f.label > 150.0, "{f:?}");
        assert!(f.control > 150.0, "{f:?}");
    }

    /// Both rows of buttons and the checkboxes end where the controls end.
    #[test]
    fn buttons_and_checks_share_the_forms_edges() {
        // (How wide the last one is goes by the font of the computer.)
        for last in ["c", "ci", "cm", "cim", "cmm"] {
            edges_with(last);
        }
    }

    fn edges_with(last: &str) {
        let ctx = crate::testing::ctx_with_fonts();
        ctx.enable_accesskit();
        let mut width = 0.0;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            Form::show(ui, Spec::default(), |ui, form| {
                width = form.width();
                form.buttons(ui, &[("One", true), ("Two", false)]);
                form.checks(ui, &mut [("a", true), ("b", false), (last, false)]);
            });
        });
        out.textures_delta.clear();
        let update = out.platform_output.accesskit_update.expect("a11y");
        let bounds = |name: &str| {
            let (_, n) = update
                .nodes
                .iter()
                .find(|(_, n)| n.label() == Some(name))
                .expect(name);
            n.bounds().expect("bounds")
        };
        let (one, two) = (bounds("One"), bounds("Two"));
        assert!((one.width() - two.width()).abs() < 0.01);
        let right = one.x0 + f64::from(width);
        assert!((two.x1 - right).abs() < 0.01, "{two:?} {right}");
        assert!((bounds("a").x0 - one.x0).abs() < 0.01);
        let (middle, last) = (bounds("b"), bounds(last));
        assert!((last.x1 - right).abs() < 0.1, "{last:?} {right}");
        let step = middle.x0 - one.x0;
        assert!((step - step.round()).abs() < 0.01, "{middle:?}");
    }
}
