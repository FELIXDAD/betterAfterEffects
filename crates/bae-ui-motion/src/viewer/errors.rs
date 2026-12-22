//! AE's expression error banner along the bottom of the Composition panel:
//! "This project contains expression errors: error 1 of 2", the message, arrows
//! through the errors, expand and close.

use bae_anim::AttrError;
use bae_model::Stage;
use bae_motion::query;
use bae_ui::Accessible as _;
use bae_ui::icons::{self, Icon};
use bae_ui::theme;
use bae_ui::{PanelContext, tr};
use egui::{Color32, Rect, Sense, Ui, pos2, vec2};

use crate::session::SharedSession;

const ROW: f32 = 24.0;
/// The banner and the timeline's warning icons.
pub(crate) const YELLOW: Color32 = Color32::from_rgb(0xe8, 0xb6, 0x2c);
const INK: Color32 = Color32::from_rgb(0x1d, 0x1d, 0x1d);

#[derive(Default)]
pub(super) struct Banner {
    index: usize,
    expanded: bool,
    /// Closed for these errors: shown again when they change.
    closed: Option<Vec<AttrError>>,
}

/// AE's line for an error: property, layer and comp, the message and how AE
/// words the consequence. AE 26 keeps evaluating the expression (the frame
/// gets the value without it) yet says it was disabled: a name that does not
/// resolve reads "Expression disabled. Error at line … <message>. A property
/// expression referencing it was disabled.", any other error "Error at line …
/// Error: <message>, an expression was disabled as a result of an error.".
pub(crate) fn describe(stage: &Stage, e: &AttrError) -> String {
    let layer = query::owning_layer(stage, &e.prim);
    let comp = layer.as_ref().and_then(|l| query::owning_comp(stage, l));
    let index = match (&layer, &comp) {
        (Some(l), Some(c)) => query::comp_layers(stage, c)
            .iter()
            .position(|x| x == l)
            .map_or(0, |i| i + 1),
        _ => 0,
    };
    let three_d = layer
        .as_ref()
        .is_some_and(|l| crate::common::is_3d(stage, l));
    let name = |p: Option<&bae_model::PrimPath>| {
        p.map(|p| query::display_name_of(stage, p))
            .unwrap_or_default()
    };
    let body = e.message.strip_prefix("Error: ").unwrap_or(&e.message);
    let reference = REFERENCES.iter().any(|t| arguments(t, body).is_some());
    let head = match (e.line, reference) {
        (Some(line), false) => tr(
            "Error at line {line} in property \u{2018}{prop}\u{2019} of layer {index} (\u{2018}{layer}\u{2019}) in comp \u{2018}{comp}\u{2019}.",
        )
        .replace("{line}", &line.to_string()),
        (Some(line), true) => tr(
            "Expression disabled. Error at line {line} in property \u{2018}{prop}\u{2019} of layer {index} (\u{2018}{layer}\u{2019}) in comp \u{2018}{comp}\u{2019}.",
        )
        .replace("{line}", &line.to_string()),
        (None, _) => {
            tr("Error in property '{prop}' of layer {index} ('{layer}') in comp '{comp}'.")
                .to_owned()
        }
    };
    let head = head
        .replace(
            "{prop}",
            tr(&crate::common::attr_label(None, &e.attr, three_d)),
        )
        .replace("{index}", &index.to_string())
        .replace("{layer}", &name(layer.as_ref()))
        .replace("{comp}", &name(comp.as_ref()));
    if reference {
        format!(
            "{head} {}{}",
            message(body),
            tr(". A property expression referencing it was disabled.")
        )
    } else {
        format!(
            "{head} {}{}",
            message(&e.message),
            tr(", an expression was disabled as a result of an error.")
        )
    }
}

/// AE's expression error messages, `{a}` `{b}` `{c}` standing for the names and
/// numbers in them. The evaluation writes them in English; AE shows them in
/// its UI language (the translations are in `zh.rs`). These are the names that
/// do not resolve; [`MESSAGES`] has the rest.
pub(crate) const REFERENCES: &[&str] = &[
    "layer named \u{2018}{a}\u{2019} is missing or does not exist. It may have been renamed, moved, or deleted, or the name may have been mistyped",
    "comp named \u{2018}{a}\u{2019} is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped",
    "effect named \u{2018}{a}\u{2019} is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped",
    "mask named \u{2018}{a}\u{2019} is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped",
    "property or method named \u{2018}{a}\u{2019} in Class \u{2018}{b}\u{2019} is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped",
];

pub(crate) const MESSAGES: &[&str] = &[
    "layer index {a} out of range",
    "effect() index out of range",
    "index out of range",
    "layer() requires 1 or 2 arguments",
    "layer has no parent, can\u{2019}t use .parent",
    "this layer has no source",
    "Layer doesn\u{2019}t have time remapping on; can\u{2019}t use timeRemap property",
    "layer property named {a} only exists for 3D layers",
    "No active camera at time {a}",
    "This property has no keyframe number {a}",
    "This property has no keyframes",
    "No marker named '{a}'",
    "{a} is not a legal value for argument {b} to {c}",
    "countUp argument to propertyGroup() must be between 1 and {a} inclusive",
    "createPath requires the points, inTangents, and outTangents to contain at least 1 point, and all be the same size",
    "createPath requires an array as the first parameter",
    "couldn\u{2019}t find footage named \u{2018}{a}\u{2019}",
    "argument {a} to {b} must be of dimension {c}",
    "argument to noise() must be of dimension 1, 2, or 3",
    "argument to cross() must be either 2d or 3d",
    "one argument to mul() must be a scalar",
    "second argument to div() must be a scalar",
    "invalid numeric result (divide by zero?)",
    "couldn\u{2019}t turn result into numeric value",
    "Undefined value used in expression (could be an out of range array subscript?)",
    "Bad argument",
    // (Not AE's words: an endless loop, `bae_anim`'s `expr/limit.rs`.)
    "The expression does not come to an end (an endless loop?)",
];

/// An evaluation message in the UI language ("Error: " stays, as in AE).
pub(crate) fn message(text: &str) -> String {
    let (prefix, body) = text.split_at(if text.starts_with("Error: ") { 7 } else { 0 });
    REFERENCES
        .iter()
        .chain(MESSAGES)
        .find_map(|template| {
            let args = arguments(template, body)?;
            let translated = args
                .iter()
                .fold(tr(template).to_owned(), |t, (key, value)| {
                    t.replace(key, value)
                });
            Some(format!("{prefix}{translated}"))
        })
        .unwrap_or_else(|| text.to_owned())
}

/// The values of `template`'s placeholders when `text` is an instance of it.
fn arguments<'a>(template: &'static str, text: &'a str) -> Option<Vec<(&'static str, &'a str)>> {
    let mut args = Vec::new();
    let (mut template, mut text) = (template, text);
    while let Some(open) = template.find('{') {
        text = text.strip_prefix(&template[..open])?;
        let key = &template[open..open + 3];
        template = &template[open + 3..];
        let literal = &template[..template.find('{').unwrap_or(template.len())];
        let end = if literal.len() == template.len() {
            text.len().checked_sub(literal.len())?
        } else {
            text.find(literal)?
        };
        args.push((key, &text[..end]));
        text = &text[end..];
    }
    (text == template).then_some(args)
}

impl Banner {
    /// Draw the banner at the bottom of `area` when the comp has errors.
    pub(super) fn ui(
        &mut self,
        ui: &mut Ui,
        cx: &PanelContext<'_>,
        session: &SharedSession,
        area: Rect,
    ) {
        let errors = session.lock().expr_errors.clone();
        if errors.is_empty()
            || self.closed.as_ref() == Some(&errors)
            || !crate::prefs::current(cx.resources)
                .bool("scripting_expressions.show_expression_error_warning_banner")
        {
            return;
        }
        self.closed = None;
        self.index = self.index.min(errors.len() - 1);
        let text = describe(cx.stage, &errors[self.index]);
        // Collapsed AE shows the count only; expanded, the error on one line
        // cut at the panel's edge.
        let lines = if self.expanded { 2 } else { 1 };
        let rect = Rect::from_min_max(
            pos2(area.left(), area.bottom() - ROW * lines as f32),
            area.max,
        );
        ui.painter().rect_filled(rect, 0.0, YELLOW);
        let cy = rect.top() + ROW / 2.0;
        let mut x = rect.left() + 6.0;
        icons::paint(
            ui.painter(),
            Rect::from_center_size(pos2(x + 8.0, cy), vec2(16.0, 16.0)),
            Icon::Alert,
            INK,
        );
        x += 22.0;
        let button = |ui: &mut Ui, x: f32, icon: Icon, label: &str, id: &str| {
            let r = Rect::from_center_size(pos2(x, cy), vec2(18.0, 18.0));
            let resp = ui
                .interact(r, ui.id().with(("expr_banner", id)), Sense::click())
                .labeled(egui::WidgetType::Button, tr(label));
            icons::paint(ui.painter(), r.shrink(2.0), icon, INK);
            resp.on_hover_text(tr(label)).clicked()
        };
        if errors.len() > 1 {
            if button(ui, x + 9.0, Icon::ChevronLeft, "Previous Error", "prev") {
                self.index = (self.index + errors.len() - 1) % errors.len();
            }
            if button(ui, x + 29.0, Icon::ChevronRight, "Next Error", "next") {
                self.index = (self.index + 1) % errors.len();
            }
            x += 42.0;
        }
        let count = tr("This project contains expression errors: error {n} of {count}")
            .replace("{n}", &(self.index + 1).to_string())
            .replace("{count}", &errors.len().to_string());
        let right = rect.right() - 50.0;
        let galley = ui.painter().layout(
            if self.expanded {
                format!("{count}\n{text}")
            } else {
                count.clone()
            },
            theme::body(),
            INK,
            f32::INFINITY,
        );
        let clip = Rect::from_min_max(pos2(x, rect.top()), pos2(right, rect.bottom()));
        ui.painter()
            .with_clip_rect(clip)
            .galley(pos2(x, rect.top() + 4.0), galley, INK);
        ui.interact(clip, ui.id().with("expr_banner_text"), Sense::hover())
            .labeled(egui::WidgetType::Label, &format!("{count} {text}"));
        let expand = if self.expanded {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        };
        if button(ui, right + 14.0, expand, "Expand or Collapse", "expand") {
            self.expanded = !self.expanded;
        }
        if button(ui, right + 36.0, Icon::Close, "Close", "close") {
            self.closed = Some(errors);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MESSAGES, REFERENCES, arguments};

    #[test]
    fn ae_messages_have_chinese_with_the_same_arguments() {
        for en in REFERENCES.iter().chain(MESSAGES) {
            let (_, zh) = crate::viewer::ZH.iter().find(|(k, _)| k == en).unwrap();
            for key in ["{a}", "{b}", "{c}"] {
                assert_eq!(en.contains(key), zh.contains(key), "{en}");
            }
        }
        assert_eq!(
            arguments(
                MESSAGES[12],
                "\"Cycle\" is not a legal value for argument 1 to loopOut"
            ),
            Some(vec![("{a}", "\"Cycle\""), ("{b}", "1"), ("{c}", "loopOut")])
        );
        assert_eq!(arguments(MESSAGES[12], "Bad argument"), None);
    }
}
