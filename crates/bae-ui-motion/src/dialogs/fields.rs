//! Controls shared by the motion dialogs: AE's blue timecode hot text
//! (drop-frame aware, [`TimeFormat`]) and a labeled hot number.

use bae_ui::Accessible as _;
use bae_ui::dialog::{self, Outcome};
use bae_ui::theme::{self, color};
use bae_ui::tr;
use bae_ui::widgets::{HotNumber, TimeFormat};
use egui::{CursorIcon, Id, Key, Response, Sense, TextEdit, Ui, vec2};

/// AE's pixel aspect ratios (English name, value), the same menu in
/// Composition Settings, Solid Settings and Interpret Footage. The values are
/// the exact ratios AE reports since CS4 (docs/spec/ae, AE-PRJ-053).
pub(crate) const PIXEL_ASPECTS: &[(&str, f64)] = &[
    ("Square Pixels", 1.0),
    ("D1/DV NTSC (0.91)", 10.0 / 11.0),
    ("D1/DV NTSC Widescreen (1.21)", 40.0 / 33.0),
    ("D1/DV PAL (1.09)", 128.0 / 117.0),
    ("D1/DV PAL Widescreen (1.46)", 512.0 / 351.0),
    ("HDV 1080/DVCPRO HD 720 (1.33)", 4.0 / 3.0),
    ("DVCPRO HD 1080 (1.5)", 1.5),
    ("Anamorphic 2:1 (2)", 2.0),
];

#[derive(Clone, Default)]
struct TimecodeState {
    editing: Option<String>,
    /// Focus the text field in the frame it first appears.
    focus: bool,
    carry: f64,
}

/// Blue timecode hot text in frames: drag to scrub (Shift ×10), click to type.
/// `min` / `max` clamp the value.
pub(crate) fn timecode_field(
    ui: &mut Ui,
    id: Id,
    frames: &mut i64,
    fps: f64,
    drop_frame: bool,
    range: (i64, i64),
    label: &str,
) -> Response {
    let mut state: TimecodeState = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let format = TimeFormat::timecode_drop(fps, drop_frame);
    let text = format.format(*frames);
    if let Some(mut buf) = state.editing.take() {
        let mut resp = ui.add(
            TextEdit::singleline(&mut buf)
                .id(id.with("edit"))
                .desired_width(84.0)
                .text_color(color::TEXT_STRONG),
        );
        resp = resp.labeled(egui::WidgetType::TextEdit, label);
        if std::mem::take(&mut state.focus) {
            resp.request_focus();
        }
        let (enter, escape) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        if escape {
            ui.data_mut(|d| d.insert_temp(id, TimecodeState::default()));
        } else if enter || resp.lost_focus() {
            if let Some(v) = format.parse(&buf) {
                let v = v.clamp(range.0, range.1);
                if v != *frames {
                    *frames = v;
                    resp.mark_changed();
                }
            }
            ui.data_mut(|d| d.insert_temp(id, TimecodeState::default()));
        } else {
            state.editing = Some(buf);
            ui.data_mut(|d| d.insert_temp(id, state));
        }
        return resp;
    }
    let galley = ui
        .painter()
        .layout_no_wrap(text.clone(), theme::body(), color::ACCENT);
    let size = vec2(galley.size().x + 3.0, ui.spacing().interact_size.y);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    resp = resp.labeled_value(egui::WidgetType::DragValue, label, &text);
    let hot = resp.hovered() || resp.dragged();
    if hot {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    if resp.dragged() {
        let factor = if ui.input(|i| i.modifiers.shift) {
            10.0
        } else {
            1.0
        };
        let raw = state.carry + f64::from(resp.drag_delta().x) * 0.5 * factor;
        let step = raw.trunc();
        state.carry = raw - step;
        if step != 0.0 {
            let v = (*frames + step as i64).clamp(range.0, range.1);
            if v != *frames {
                *frames = v;
                resp.mark_changed();
            }
        }
    }
    // A click or an accessibility focus opens it for typing.
    if resp.clicked() || bae_ui::a11y::focus_requested(&resp) {
        state.editing = Some(text);
        state.focus = true;
        ui.ctx().request_repaint();
    }
    ui.data_mut(|d| d.insert_temp(id, state));
    let c = if hot {
        color::ACCENT_HOVER
    } else {
        color::ACCENT
    };
    ui.painter().galley_with_override_text_color(
        egui::pos2(rect.left() + 1.5, rect.center().y - galley.size().y / 2.0),
        galley,
        c,
    );
    resp
}

/// A timecode typed in a text field (AE's Composition Settings): the text
/// counts when the field is left or Enter is pressed, and what is no timecode
/// brings the old one back. Entering the field selects all of it.
pub(crate) fn timecode_edit(
    ui: &mut Ui,
    id: Id,
    frames: &mut i64,
    fps: f64,
    drop_frame: bool,
    range: (i64, i64),
    label: &str,
) -> Response {
    #[derive(Clone, Default)]
    struct Editing {
        text: Option<String>,
        /// Select all once the button that entered the field is up.
        select: bool,
    }
    let mut state: Editing = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let format = TimeFormat::timecode_drop(fps, drop_frame);
    let mut text = state.text.take().unwrap_or_else(|| format.format(*frames));
    let mut resp = ui
        .add(dialog::text_edit(&mut text, 80.0).id(id.with("edit")))
        .labeled(egui::WidgetType::TextEdit, label);
    if resp.gained_focus() {
        state.select = true;
    }
    if state.select && !ui.input(|i| i.pointer.any_down()) {
        state.select = false;
        dialog::select_all(ui.ctx(), resp.id, &text);
    }
    if resp.has_focus() {
        state.text = Some(text);
    } else if resp.lost_focus() {
        state = Editing::default();
        let escaped = ui.input(|i| i.key_pressed(Key::Escape));
        if let Some(v) = format.parse(&text).filter(|_| !escaped) {
            let v = v.clamp(range.0, range.1);
            if v != *frames {
                *frames = v;
                resp.mark_changed();
            }
        }
    }
    ui.data_mut(|d| d.insert_temp(id, state));
    resp
}

/// A number of a [`dialog::tall`] dialog with its unit (" px"), without the
/// panels' underline (AE).
pub(crate) fn plain(
    ui: &mut Ui,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    decimals: usize,
    unit: &str,
    label: &str,
) -> Response {
    let number = HotNumber::new(value).range(range).decimals(decimals);
    ui.add(number.suffix(unit).label(label))
}

/// A hot number with a unit label after it ("1920 px").
pub(crate) fn number(
    ui: &mut Ui,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    decimals: usize,
    unit: &str,
    label: &str,
) -> Response {
    let r = ui.add(
        HotNumber::new(value)
            .range(range)
            .decimals(decimals)
            .field_width(40.0)
            .label(label),
    );
    if !unit.is_empty() {
        ui.label(egui::RichText::new(unit).color(color::TEXT));
    }
    r
}

/// AE's number in a value dialog, in `width` pt: whole numbers without
/// decimals ("960"), others with up to `decimals` ("960.5"), then the unit
/// (" px"). `first`: the dialog's first value, which opens edited with its
/// text selected (AE); cleared once drawn.
#[allow(clippy::too_many_arguments)]
pub(crate) fn value(
    ui: &mut Ui,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    decimals: usize,
    unit: &str,
    label: &str,
    first: &mut bool,
    width: f32,
) -> Response {
    let display = move |v: f64| trimmed(v, decimals);
    let parse = |t: &str| bae_ui::widgets::eval(t);
    ui.add(
        HotNumber::new(value)
            .range(range)
            .decimals(decimals)
            .text(&display, &parse)
            .suffix(unit)
            .boxed(width)
            .label(label)
            .edit_now(std::mem::take(first)),
    )
}

/// The rows of a value dialog as AE spaces them: 24 pt high, 12 between.
pub(crate) fn rows(ui: &mut Ui) {
    dialog::tall(ui);
    ui.spacing_mut().item_spacing.y = 12.0;
}

/// The width of a value dialog's contents: AE's 178 pt, or what the row of
/// Preview, Cancel and OK takes in this language.
pub(crate) fn value_width(ui: &Ui) -> f32 {
    let button = |label: &str| (dialog::widest(ui, &[label]) + 26.0).max(53.0);
    let preview = 22.0 + dialog::widest(ui, &[tr("Preview")]) + 12.0;
    (preview + button(tr("Cancel")) + 8.0 + button(tr("OK"))).max(178.0)
}

/// OK and Cancel 12 pt below the last of [`rows`] (AE), not the usual 21.
pub(crate) fn buttons(ui: &mut Ui, ok_enabled: bool) -> Outcome {
    dialog::button_row(ui, ok_enabled, tr("OK"), tr("Cancel"))
}

/// `v` with up to `decimals` decimals and no trailing zeros ("960", "12.5").
pub(crate) fn trimmed(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    if s.contains('.') {
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s == "-0" {
            "0".to_owned()
        } else {
            s.to_owned()
        }
    } else {
        s
    }
}

/// AE's last row of a value dialog: Preview at the left (the project shows
/// the values while it is checked, [`super::live`]), OK and Cancel at the
/// right.
pub(crate) fn preview_and_buttons(ui: &mut Ui, preview: &mut bool, ok_enabled: bool) -> Outcome {
    preview_row(ui, preview, true, ok_enabled, tr("OK"))
}

/// [`preview_and_buttons`] with Preview greyed unless `can_preview` (a new
/// layer has nothing to preview) and OK called `ok`.
pub(crate) fn preview_row(
    ui: &mut Ui,
    preview: &mut bool,
    can_preview: bool,
    ok_enabled: bool,
    ok: &str,
) -> Outcome {
    let mut out = Outcome::None;
    ui.horizontal(|ui| {
        dialog::enabled_ui(ui, can_preview, |ui| {
            bae_ui::widgets::checkbox(ui, preview, tr("Preview"));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            out = dialog::button_row(ui, ok_enabled, ok, tr("Cancel"));
        });
    });
    out
}

/// [`dialog::name_field`], or its lower form in a dialog whose controls are
/// not [`dialog::tall`] yet.
pub(crate) fn name_field(
    ui: &mut Ui,
    id: Id,
    name: &mut String,
    width: f32,
    label: &str,
    focused: &mut bool,
) -> Response {
    if ui.spacing().interact_size.y >= dialog::CONTROL_H {
        return dialog::name_field(ui, id, name, width, label, focused);
    }
    let r = ui
        .add(
            TextEdit::singleline(name)
                .id(id)
                .desired_width(width)
                .text_color(color::TEXT_STRONG),
        )
        .labeled(egui::WidgetType::TextEdit, label);
    if !*focused {
        r.request_focus();
        dialog::select_all(ui.ctx(), r.id, name);
        *focused = true;
    }
    r
}
