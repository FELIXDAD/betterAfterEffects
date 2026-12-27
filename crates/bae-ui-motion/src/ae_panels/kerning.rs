//! The kerning field of the Character and Properties panels (AE 26.2.1). With the
//! insertion point between two characters it is theirs: a number, or Metrics or
//! Optical by the font. Over selected characters it can only be one of those or
//! 0, and AE points to the tracking for the rest.

use bae_model::{AutoKern, TextDocument};
use bae_ui::icons::{self, Icon};
use bae_ui::{PanelContext, tr};
use egui::{Id, Sense, Ui, vec2};
use serde_json::{Value as Json, json};
use std::ops::Range;

use super::character::{Gesture, TRACKING, disabled_value, number_shown, with_fonts};
use super::text_menu::Selection;

/// The most kerning there is, either way (AE).
const MOST: f64 = 1000.0;

/// The kerning at the insertion point `at` of `doc`, in 1/1000 em, and whether the
/// font's or by eye it is; `None`: set by hand.
pub(crate) fn between(doc: &TextDocument, at: usize) -> (f64, Option<AutoKern>) {
    let Some(before) = at.checked_sub(1) else {
        return (doc.first_kerning, None);
    };
    let style = doc.style_at(before);
    if style.kerning != 0.0 || style.auto_kern == AutoKern::None {
        return (style.kerning, None);
    }
    let own = with_fonts(|fonts| bae_text::pair_kerning(fonts, doc, before));
    (own.unwrap_or_default(), Some(style.auto_kern))
}

/// The change that sets the kerning at the insertion point `at` to `v`, and the
/// characters it is for: it is kept with the one before.
pub(crate) fn at_caret(v: f64, at: usize) -> (Json, Range<usize>) {
    let v = v.round().clamp(-MOST, MOST);
    match at.checked_sub(1) {
        Some(before) => (json!({ "kerning": v }), before..at),
        None => (json!({ "first_kerning": v }), 0..1),
    }
}

fn word(kern: AutoKern) -> &'static str {
    match kern {
        AutoKern::Metrics => tr("Metrics"),
        AutoKern::Optical => tr("Optical"),
        AutoKern::None => "0",
    }
}

/// The value, at the cursor, and its menu at `arrow`. What the user chose and
/// which characters it is for (`None`: as every other field).
pub(crate) fn field(
    ui: &mut Ui,
    cx: &PanelContext<'_>,
    gesture: &mut Gesture,
    id: Id,
    selection: &Selection,
    to_arrow: impl FnOnce(&mut Ui),
) -> Option<(Json, Option<Range<usize>>)> {
    let label = tr("Set the kerning between two characters");
    let caret = selection.caret;
    let mut chosen = None;
    match caret {
        Some(at) => {
            let (now, auto) = between(&selection.doc, at);
            let range = -MOST..=MOST;
            let shown = auto.map(word);
            if let Some(v) = number_shown(ui, gesture, id, Some(now), "", range, 0, label, shown) {
                let (change, range) = at_caret(v, at);
                chosen = Some((change, Some(range)));
            }
        }
        None => {
            let now = selection.styles().character(|s| (s.auto_kern, s.kerning));
            let shown = match now {
                Some((_, by)) if by != 0.0 => bae_ui_panels::values::trimmed(by, 0),
                Some((kern, _)) => word(kern).to_owned(),
                None => String::new(),
            };
            if selection.range.is_none() {
                // A whole layer's can only be chosen (AE).
                disabled_value(ui, &shown);
            } else {
                let by = now.map_or(0.0, |(_, by)| by);
                let mut own = Gesture::None;
                let range = -MOST..=MOST;
                let v = number_shown(
                    ui,
                    &mut own,
                    id,
                    Some(by),
                    "",
                    range,
                    0,
                    label,
                    Some(&shown),
                );
                match v {
                    Some(0.0) => chosen = Some((json!({ "kerning": 0.0 }), None)),
                    Some(_) if !matches!(own, Gesture::Live) => crate::dialogs::alert(
                        cx,
                        tr("Kerning"),
                        tr("Kerning on extended selections can only be set to Metrics or 0. To modify spacing between multiple characters, use the Tracking option.").to_owned(),
                    ),
                    _ => {}
                }
            }
        }
    }
    to_arrow(ui);
    let (r, resp) = ui.allocate_exact_size(vec2(12.0, 16.0), Sense::click());
    use bae_ui::a11y::Accessible as _;
    let resp = resp.labeled(egui::WidgetType::ComboBox, tr("Kerning"));
    icons::paint(
        ui.painter(),
        r,
        Icon::ChevronDown,
        bae_ui::theme::color::ICON,
    );
    egui::Popup::menu(&resp).id(id.with("menu")).show(|ui| {
        for kern in [AutoKern::Metrics, AutoKern::Optical] {
            if ui.button(word(kern)).clicked() {
                let range = caret.and_then(|at| at.checked_sub(1)).map(|b| b..b + 1);
                chosen = Some((json!({ "auto_kern": kern }), range));
            }
        }
        let numbers: &[f64] = if caret.is_some() { &TRACKING } else { &[0.0] };
        for v in numbers {
            if ui.button(format!("{v}")).clicked() {
                chosen = Some(match caret {
                    Some(at) => {
                        let (change, range) = at_caret(*v, at);
                        (change, Some(range))
                    }
                    None => (json!({ "kerning": v }), None),
                });
            }
        }
    });
    chosen
}
