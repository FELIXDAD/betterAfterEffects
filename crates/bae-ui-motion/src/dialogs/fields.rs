//! Controls shared by the motion dialogs: timecodes (drop-frame aware,
//! [`TimeFormat`]), numbers with their units and the rows of buttons.

use bae_ui::Accessible as _;
use bae_ui::dialog::{self, Outcome};
use bae_ui::theme::color;
use bae_ui::tr;
use bae_ui::widgets::{HotNumber, TimeFormat};
use egui::{Id, Key, Response, TextEdit, Ui, vec2};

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

/// A timecode typed beside other controls: AE's fields for them are lower than
/// the others, 80 pt wide.
pub(crate) fn time_text(text: &mut String) -> TextEdit<'_> {
    dialog::text_edit(text, 82.0).margin(vec2(9.0, 3.5))
}

/// "is 0:00:05:00  Base 30" beside a duration of `frames`.
pub(crate) fn time_note(frames: i64, fps: f64) -> String {
    tr("is {time}  Base {base}")
        .replace("{time}", &TimeFormat::timecode(fps).format(frames))
        .replace("{base}", &bae_ui::widgets::timecode_base(fps).to_string())
}

/// AE's Custom Resolution box: every how many pixels across and down. The
/// first number opens edited.
pub(crate) fn custom_resolution(ctx: &egui::Context, id: Id, steps: &mut [f64; 2]) -> Outcome {
    // Not shown in the previous pass: opened now.
    let pass = ctx.cumulative_pass_nr();
    let last = ctx.data(|d| d.get_temp::<u64>(id));
    ctx.data_mut(|d| d.insert_temp(id, pass));
    let mut first = last.is_none_or(|last| last + 1 < pass);
    let shown = dialog::window(ctx, id, tr("Custom Resolution"), |ui| {
        dialog::tall(ui);
        ui.spacing_mut().item_spacing.y = 10.0;
        let every = tr("Render every");
        let texts = ["pixel(s) horizontally.", "pixel(s) vertically."].map(tr);
        let field = dialog::widest(ui, &[every]) + dialog::LABEL_GAP;
        ui.set_width(field + 61.0 + dialog::widest(ui, &texts).max(96.0));
        for (step, text) in steps.iter_mut().zip(texts) {
            dialog::line(ui, dialog::CONTROL_H, |ui| {
                ui.label(every);
                dialog::at_x(ui, field);
                value(ui, step, 1.0..=99.0, 0, "", text, &mut first, 51.0);
                dialog::at_x(ui, field + 61.0);
                ui.label(text);
            });
        }
        buttons(ui, true)
    });
    match shown {
        Some(outcome) => outcome,
        None if dialog::closed_by_title_bar(ctx, id) => Outcome::Cancel,
        None => Outcome::None,
    }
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
