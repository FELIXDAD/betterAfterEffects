//! What a character or paragraph panel changes about a text: one description for all commands
//! that do it (`text.set_style`, `art.set_text_style`).

use bae_model::TextDocument;
use schemars::JsonSchema;
use serde::Deserialize;

/// What a reset character has: what a new text has where nothing was chosen.
const FONT: &str = "ArialMT";
const SIZE: f64 = 72.0;

/// Character / Paragraph panel changes to the style of text layers; every field
/// left out stays as it is.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(default)]
pub struct TextStyleChange {
    /// PostScript font name (`ArialMT`).
    pub font: Option<String>,
    pub font_size: Option<f64>,
    /// Leading in pixels.
    pub leading: Option<f64>,
    /// `true`: Auto leading (120 % of the size).
    pub auto_leading: Option<bool>,
    /// Tracking in 1/1000 em.
    pub tracking: Option<f64>,
    /// Kerning by the font (`metrics`), by eye (`optical`) or `none`; what was
    /// set by hand goes.
    pub auto_kern: Option<bae_model::AutoKern>,
    /// Kerning by hand: the space after each character, in whole 1/1000 em. Its
    /// automatic kerning goes off, also with 0.
    pub kerning: Option<f64>,
    /// The same before the first character.
    pub first_kerning: Option<f64>,
    pub baseline_shift: Option<f64>,
    /// Vertical / horizontal scale in percent.
    pub vertical_scale: Option<f64>,
    pub horizontal_scale: Option<f64>,
    /// Tsume in percent.
    pub tsume: Option<f64>,
    pub fill_color: Option<[f64; 4]>,
    pub stroke_color: Option<[f64; 4]>,
    /// `false`: no stroke (AE: the swatch with the red slash), its color
    /// kept; `true`: the stroke shows, in that color unless one is given.
    pub stroke: Option<bool>,
    pub stroke_width: Option<f64>,
    pub stroke_over_fill: Option<bool>,
    pub faux_bold: Option<bool>,
    pub faux_italic: Option<bool>,
    pub all_caps: Option<bool>,
    pub small_caps: Option<bool>,
    pub baseline_direction: Option<bae_model::BaselineDirection>,
    pub baseline_option: Option<bae_model::BaselineOption>,
    pub ligatures: Option<bool>,
    pub hindi_digits: Option<bool>,
    pub no_break: Option<bool>,
    pub line_join: Option<bae_model::TextJoin>,
    /// `false`: no fill (AE's applyFill off: transparent, the color kept);
    /// `true`: the fill shows again.
    pub fill: Option<bool>,
    /// Swap Fill and Stroke: every character's fill and stroke trade colors
    /// (a missing one included).
    #[serde(default)]
    pub swap_fill_and_stroke: bool,
    /// The layers' More Options > Fill & Stroke (the Character panel's
    /// stroke menu: its last two items; its first two set Per Character
    /// Palette back).
    pub fill_and_stroke: Option<bae_model::FillAndStroke>,
    /// Character panel menu ▸ Reset Character: the selected characters take
    /// the default character settings (first, before the other fields).
    #[serde(default)]
    pub reset_character: bool,
    /// Paragraph panel menu ▸ Reset Paragraph.
    #[serde(default)]
    pub reset_paragraph: bool,
    pub hanging_punctuation: Option<bool>,
    pub top_leading: Option<bool>,
    pub every_line: Option<bool>,
    pub left_indent: Option<f64>,
    pub right_indent: Option<f64>,
    pub first_line_indent: Option<f64>,
    pub space_before: Option<f64>,
    pub space_after: Option<f64>,
    /// Paragraph alignment (`left`, `center`, `right`, `justify_last_left`, …).
    pub justification: Option<String>,
    /// Paragraph (box) text: the room left inside each edge of the box, in pixels.
    pub box_inset: Option<f64>,
    /// Where the box has its lines when there is more room than they need.
    pub box_align: Option<bae_model::BoxAlign>,
    /// How far the first baseline is from the top of the box.
    pub first_baseline: Option<bae_model::FirstBaseline>,
    /// The least it is from there, in pixels; 0: anywhere.
    pub first_baseline_min: Option<f64>,
}

impl TextStyleChange {
    /// `doc` with the change applied.
    pub fn apply(&self, doc: &mut TextDocument, range: std::ops::Range<usize>) {
        let defaults = TextDocument::new("", FONT, SIZE);
        doc.edit_styles(range.clone(), |doc| {
            if self.reset_character {
                doc.clone_from(&defaults.style);
            }
            if self.swap_fill_and_stroke {
                let fill = (doc.fill_color[3] > 0.0).then_some(doc.fill_color);
                match doc.stroke_color {
                    Some(c) => doc.fill_color = c,
                    None => doc.fill_color[3] = 0.0,
                }
                doc.stroke_color = fill;
            }
            if let Some(direction) = self.baseline_direction {
                doc.baseline_direction = direction;
            }
            if let Some(f) = &self.font {
                doc.font = stored_font(f.clone());
            }
            if let Some(v) = self.font_size {
                doc.font_size = v.clamp(0.1, 1296.0);
            }
            if let Some(v) = self.leading {
                doc.leading = Some(v.max(0.0));
            }
            if self.auto_leading == Some(true) {
                doc.leading = None;
            }
            if let Some(v) = self.tracking {
                doc.tracking = v;
            }
            if let Some(kern) = self.auto_kern {
                (doc.auto_kern, doc.kerning) = (kern, 0.0);
            }
            if let Some(v) = self.kerning {
                (doc.auto_kern, doc.kerning) = (bae_model::AutoKern::None, whole_kerning(v));
            }
            if let Some(v) = self.baseline_shift {
                doc.baseline_shift = v;
            }
            if let Some(v) = self.vertical_scale {
                doc.vertical_scale = v.clamp(1.0, 10000.0);
            }
            if let Some(v) = self.horizontal_scale {
                doc.horizontal_scale = v.clamp(1.0, 10000.0);
            }
            if let Some(v) = self.tsume {
                doc.tsume = v.clamp(0.0, 100.0);
            }
            if let Some(c) = self.fill_color {
                doc.fill_color = c;
            }
            if let Some(on) = self.fill {
                doc.fill_color[3] = if on { 1.0 } else { 0.0 };
            }
            if let Some(c) = self.stroke_color {
                doc.stroke_color = Some(c);
            }
            // Off, the stroke keeps its color, as the fill does.
            match (self.stroke, doc.stroke_color) {
                (Some(false), Some(c)) => {
                    doc.stroke_color = None;
                    doc.stroke_off_color = Some(c);
                }
                (Some(true), None) => {
                    let black = [0.0, 0.0, 0.0, 1.0];
                    doc.stroke_color = Some(doc.stroke_off_color.unwrap_or(black));
                }
                _ => {}
            }
            if doc.stroke_color.is_some() {
                doc.stroke_off_color = None;
            }
            if let Some(v) = self.stroke_width {
                doc.stroke_width = v.max(0.0);
            }
            if let Some(v) = self.stroke_over_fill {
                doc.stroke_over_fill = v;
            }
            if let Some(v) = self.faux_bold {
                doc.faux_bold = v;
            }
            if let Some(v) = self.faux_italic {
                doc.faux_italic = v;
            }
            // All Caps and Small Caps exclude each other (AE).
            if let Some(v) = self.all_caps {
                doc.all_caps = v;
                doc.small_caps &= !v;
            }
            if let Some(v) = self.small_caps {
                doc.small_caps = v;
                doc.all_caps &= !v;
            }
            if let Some(value) = self.baseline_option {
                doc.baseline_option = value;
            }
            if let Some(v) = self.ligatures {
                doc.ligatures = v;
            }
            if let Some(v) = self.hindi_digits {
                doc.hindi_digits = v;
            }
            if let Some(v) = self.no_break {
                doc.no_break = v;
            }
            if let Some(v) = self.line_join {
                doc.line_join = v;
            }
        });
        if let Some(v) = self.first_kerning {
            doc.first_kerning = whole_kerning(v);
        }
        if doc.box_size.is_some() {
            let settings = &mut doc.text_box;
            if let Some(v) = self.box_inset {
                settings.inset = v;
            }
            if let Some(v) = self.box_align {
                settings.align = v;
            }
            if let Some(v) = self.first_baseline {
                settings.first_baseline = v;
            }
            if let Some(v) = self.first_baseline_min {
                settings.first_baseline_min = v;
            }
        }
        doc.edit_paragraphs(range, |p| {
            if self.reset_paragraph {
                *p = bae_model::ParagraphStyle::default();
            }
            if let Some(v) = self.hanging_punctuation {
                p.hanging_punctuation = v;
            }
            if let Some(v) = self.top_leading {
                p.top_leading = v;
            }
            if let Some(v) = self.every_line {
                p.every_line = v;
            }
            if let Some(v) = &self.justification {
                p.justification.clone_from(v);
            }
            if let Some(v) = self.left_indent {
                p.left_indent = v;
            }
            if let Some(v) = self.right_indent {
                p.right_indent = v;
            }
            if let Some(v) = self.first_line_indent {
                p.first_line_indent = v;
            }
            if let Some(v) = self.space_before {
                p.space_before = v;
            }
            if let Some(v) = self.space_after {
                p.space_after = v;
            }
        });
    }
}

/// Kerning as AE keeps it: whole, −1000 to 1000.
fn whole_kerning(v: f64) -> f64 {
    v.round().clamp(-1000.0, 1000.0)
}

/// `name` as projects store fonts: its PostScript name, for a family's name
/// that of its regular face; `name` where no such font is installed.
pub fn stored_font(name: String) -> String {
    crate::ask_fonts(|fonts| fonts.postscript_name(&name)).unwrap_or(name)
}

#[cfg(test)]
mod style_tests {
    use super::*;

    /// Kerning by hand puts the automatic one out, and the other way round (AE
    /// 26.2.1), for the characters it is said for; a box's settings are its own,
    /// and text without a box has none.
    #[test]
    fn kerning_and_box_settings() {
        use bae_model::{AutoKern, BoxAlign, FirstBaseline};
        let change = |json| serde_json::from_value::<TextStyleChange>(json).unwrap();
        let mut doc = TextDocument::new("AVAV", "ArialMT", 72.0);
        change(serde_json::json!({"kerning": 40.4})).apply(&mut doc, 1..2);
        let kern = |doc: &TextDocument| -> Vec<(f64, AutoKern)> {
            (0..4)
                .map(|i| (doc.style_at(i).kerning, doc.style_at(i).auto_kern))
                .collect()
        };
        let own = (0.0, AutoKern::Metrics);
        assert_eq!(kern(&doc), [own, (40.0, AutoKern::None), own, own]);
        change(serde_json::json!({"first_kerning": -5000.0})).apply(&mut doc, 0..1);
        assert_eq!(doc.first_kerning, -1000.0);
        change(serde_json::json!({"auto_kern": "optical"})).apply(&mut doc, 0..usize::MAX);
        assert_eq!(kern(&doc), [(0.0, AutoKern::Optical); 4]);
        change(serde_json::json!({"kerning": 0.0})).apply(&mut doc, 0..usize::MAX);
        assert_eq!(kern(&doc), [(0.0, AutoKern::None); 4]);

        let settings = serde_json::json!({
            "box_inset": 12.5, "box_align": "center", "first_baseline": "leading",
            "first_baseline_min": 30.0
        });
        change(settings.clone()).apply(&mut doc, 0..usize::MAX);
        assert_eq!(doc.text_box, Default::default(), "no box");
        doc.box_size = Some([300.0, 200.0]);
        change(settings).apply(&mut doc, 0..usize::MAX);
        assert_eq!(
            doc.text_box,
            bae_model::TextBox {
                inset: 12.5,
                align: BoxAlign::Center,
                first_baseline: FirstBaseline::Leading,
                first_baseline_min: 30.0,
            }
        );
        change(serde_json::json!({"box_align": "top"})).apply(&mut doc, 0..usize::MAX);
        assert_eq!(
            (doc.text_box.align, doc.text_box.inset),
            (BoxAlign::Top, 12.5)
        );
    }

    #[test]
    fn style_changes_touch_only_what_they_name() {
        let mut doc = TextDocument::new("Hi", "ArialMT", 72.0);
        doc.style.leading = Some(80.0);
        let change: TextStyleChange = serde_json::from_value(serde_json::json!({
            "font_size": 120.0, "auto_leading": true, "stroke_color": [1.0, 0.0, 0.0, 1.0],
            "stroke_width": 3.0, "faux_bold": true, "justification": "center",
            "tsume": 140.0
        }))
        .unwrap();
        change.apply(&mut doc, 0..usize::MAX);
        assert_eq!(doc.style.font_size, 120.0);
        assert_eq!(doc.style.leading, None, "Auto leading");
        assert_eq!(doc.style.stroke_color, Some([1.0, 0.0, 0.0, 1.0]));
        assert!(doc.style.faux_bold && !doc.style.faux_italic);
        assert_eq!(doc.style.tsume, 100.0, "at most all of it");
        assert_eq!(doc.paragraph.justification, "center");
        assert_eq!(
            (doc.style.font.as_str(), doc.text.as_str()),
            ("ArialMT", "Hi")
        );
        let none: TextStyleChange =
            serde_json::from_value(serde_json::json!({"stroke": false})).unwrap();
        none.apply(&mut doc, 0..usize::MAX);
        assert_eq!(doc.style.stroke_color, None);
        // On again, the stroke has the color it had.
        let red = Some([1.0, 0.0, 0.0, 1.0]);
        assert_eq!(doc.style.stroke_off_color, red);
        let on: TextStyleChange =
            serde_json::from_value(serde_json::json!({"stroke": true})).unwrap();
        on.apply(&mut doc, 0..usize::MAX);
        assert_eq!(
            (doc.style.stroke_color, doc.style.stroke_off_color),
            (red, None)
        );
        none.apply(&mut doc, 0..usize::MAX);
        // Swap: the fill becomes the stroke, the missing stroke no fill (its
        // color kept, transparent); swapping back restores both.
        let swap: TextStyleChange =
            serde_json::from_value(serde_json::json!({"swap_fill_and_stroke": true})).unwrap();
        let fill = doc.style.fill_color;
        swap.apply(&mut doc, 0..usize::MAX);
        assert_eq!(doc.style.stroke_color, Some(fill));
        assert_eq!(doc.style.fill_color[3], 0.0);
        swap.apply(&mut doc, 0..usize::MAX);
        assert_eq!((doc.style.fill_color, doc.style.stroke_color), (fill, None));
        let off: TextStyleChange =
            serde_json::from_value(serde_json::json!({"fill": false})).unwrap();
        off.apply(&mut doc, 1..2);
        assert_eq!(doc.style_at(1).fill_color, [fill[0], fill[1], fill[2], 0.0]);
        assert_eq!(doc.style_at(0).fill_color, fill);
    }
}
