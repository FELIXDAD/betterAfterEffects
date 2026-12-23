//! Text created and edited with the Type tool (AE-TXT, Composition panel):
//! `text.create` makes a point or paragraph text layer with its text in one
//! step (what committing new text typed in the viewer does), `text.set_text`
//! replaces the characters of a text layer and keeps its style (committing an
//! edit). Character and Paragraph panel styling is separate (E's commands).

use bae_model::{
    Command, CommandError, LayerKind, PrimPath, TextDocument, Time, Transaction, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::keys::{SetAt, SetAtParams};
use crate::layer::{CreateLayer, CreateLayerParams, LayerOutput};
use crate::query;
use crate::util::{ensure_unlocked, fail, set};

/// The source text attribute of text layers.
pub const SOURCE: &str = "text:source";
/// More Options > Fill & Stroke ([`bae_model::FillAndStroke`]).
pub const FILL_AND_STROKE: &str = "text:fill_and_stroke";

/// Default font and size of new text until the Character panel provides the
/// current settings (AE uses the panel's last settings; first-run values 待核).
pub const DEFAULT_FONT: &str = "ArialMT";
pub const DEFAULT_SIZE: f64 = 72.0;

/// New text before anything was chosen in the Character panel: in a column its
/// Latin letters stand upright. In AE 26.2.1 `addText`, `addBoxText`,
/// `addVerticalText` and Layer > New > Text all give what the panel has now;
/// that is upright in the text of every project looked at but for an AE whose
/// preferences were just made anew, which lays them on their side, as Reset
/// Character does ([`bae_model::BaselineDirection::Default`]).
pub fn new_document(text: impl Into<String>, size: f64) -> TextDocument {
    let mut doc = TextDocument::new(text, DEFAULT_FONT, size);
    doc.style.baseline_direction = bae_model::BaselineDirection::UprightRoman;
    doc
}

/// `name` as projects store fonts: its PostScript name, for a family's name
/// that of its regular face; `name` where no such font is installed.
fn stored_font(name: String) -> String {
    let fonts = bae_text::system_fonts();
    let mut fonts = fonts.lock();
    let fonts = fonts.get_or_insert_with(bae_text::FontSystem::new);
    fonts.postscript_name(&name).unwrap_or(name)
}

pub struct CreateText;

#[derive(Deserialize, JsonSchema)]
pub struct CreateTextParams {
    #[serde(flatten)]
    pub defaults: crate::layer::NewLayerDefaults,
    pub comp: PrimPath,
    /// The characters (line breaks as `\n`); empty makes an empty text layer
    /// (AE keeps those, named "<empty text layer>").
    pub text: String,
    /// Point text: where the first line's baseline starts (comp pixels), the
    /// layer's Position (its anchor stays at 0, 0). Paragraph text: the box's
    /// top-left corner (the layer's Position becomes the box's center, as AE
    /// places it).
    pub position: [f64; 2],
    /// Paragraph text: the box size in pixels; omitted = point text.
    #[serde(default)]
    pub box_size: Option<[f64; 2]>,
    #[serde(default)]
    pub line_orientation: bae_model::LineOrientation,
    #[serde(default)]
    pub baseline_direction: Option<bae_model::BaselineDirection>,
    #[serde(default)]
    pub font: Option<String>,
    #[serde(default)]
    pub font_size: Option<f64>,
    /// Straight RGBA 0–1 (default white).
    #[serde(default)]
    pub fill_color: Option<[f64; 4]>,
    /// left, center, right … (default left).
    #[serde(default)]
    pub justification: Option<String>,
    /// Layer name (default: the text, as AE names text layers).
    #[serde(default)]
    pub name: Option<String>,
    /// Position in the layer stack, 0 = top (default 0).
    #[serde(default)]
    pub index: Option<usize>,
    /// The Character panel's settings for new text (AE): any of the style's
    /// fields, the others (`font` and `font_size` too) left at the defaults.
    /// `font`, `font_size` and `fill_color` above override them.
    #[serde(default)]
    pub style: Option<NewTextStyle>,
    /// The Paragraph panel's settings for new text; `justification` overrides.
    #[serde(default)]
    pub paragraph: Option<bae_model::ParagraphStyle>,
}

/// [`CreateTextParams::style`]: some of [`bae_model::TextStyle`]'s fields,
/// set over the new text's default style (Arial 72 px, white), so `font` and
/// `font_size` may be left out like the rest.
pub struct NewTextStyle(serde_json::Map<String, serde_json::Value>);

impl<'de> Deserialize<'de> for NewTextStyle {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        serde_json::Map::deserialize(d).map(NewTextStyle)
    }
}

impl JsonSchema for NewTextStyle {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "NewTextStyle".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        // The style's own fields, none of them required.
        let mut schema = bae_model::TextStyle::json_schema(generator);
        schema.remove("required");
        schema
    }
}

impl NewTextStyle {
    /// `base` with these fields set.
    fn over(self, base: &bae_model::TextStyle) -> Result<bae_model::TextStyle, CommandError> {
        let invalid = |e: serde_json::Error| CommandError::InvalidParams {
            command: CreateText::ID.to_owned(),
            message: format!("style: {e}"),
        };
        let mut value = serde_json::to_value(base).map_err(invalid)?;
        if let serde_json::Value::Object(fields) = &mut value {
            fields.extend(self.0);
        }
        serde_json::from_value(value).map_err(invalid)
    }
}

impl Command for CreateText {
    type Params = CreateTextParams;
    type Output = LayerOutput;
    const ID: &'static str = "text.create";
    const TITLE: &'static str = "New Text";
    const DESCRIPTION: &'static str = "Create a point or paragraph text layer with its text, like typing with the Type tool in the Composition panel: point text starts its first baseline at `position`; paragraph text fills a box whose top-left corner is `position`.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayerOutput, CommandError> {
        let style = match p.style {
            Some(style) => {
                let base = new_document("", DEFAULT_SIZE).style;
                Some(style.over(&base)?)
            }
            None => None,
        };
        let size = p
            .font_size
            .or(style.as_ref().map(|s| s.font_size))
            .unwrap_or(DEFAULT_SIZE);
        if size.is_nan() || size <= 0.0 {
            return Err(fail("font_size must be positive"));
        }
        let out = CreateLayer.run(
            tx,
            CreateLayerParams {
                comp: p.comp,
                kind: LayerKind::Text,
                name: p.name.or_else(|| {
                    p.text
                        .trim()
                        .is_empty()
                        .then(|| crate::names::localized("<empty text layer>").to_owned())
                }),
                source: None,
                index: p.index,
                color: None,
                solids_folder_name: None,
                solids_folder_label: None,
                size: None,
                text: Some(p.text.clone()),
                font_size: Some(size),
                shape: None,
                position: Some(p.position),
                defaults: crate::layer::NewLayerDefaults {
                    separate_position: false,
                    ..p.defaults
                },
                pixel_aspect: None,
                camera: None,
                light: None,

                position_3d: None,
                point_of_interest: None,
            },
        )?;
        let mut doc = new_document(p.text, size);
        if let Some(style) = style {
            doc.style = style;
            doc.style.font_size = size;
        }
        if let Some(paragraph) = p.paragraph {
            doc.paragraph = paragraph;
        }
        if let Some(font) = p.font {
            doc.style.font = font;
        }
        doc.style.font = stored_font(doc.style.font);
        doc.line_orientation = p.line_orientation;
        if let Some(direction) = p.baseline_direction {
            doc.style.baseline_direction = direction;
        }
        if let Some(c) = p.fill_color {
            doc.style.fill_color = c;
        }
        if let Some(j) = p.justification {
            doc.paragraph.justification = j;
        }
        // Paragraph text (AE 26, R1): the layer sits at the box's center and the
        // box is offset by half its size.
        let mut position = p.position;
        if let Some(b) = p.box_size {
            let (w, h) = (b[0].abs(), b[1].abs());
            doc.box_size = Some([w, h]);
            doc.box_position = Some([-w / 2.0, -h / 2.0]);
            position = [p.position[0] + w / 2.0, p.position[1] + h / 2.0];
        }
        set(tx, &out.path, SOURCE, Value::TextDocument(Box::new(doc)))?;
        set(
            tx,
            &out.path,
            "transform:anchor_point",
            Value::Vec3([0.0, 0.0, 0.0]),
        )?;
        set(
            tx,
            &out.path,
            "transform:position",
            Value::Vec3([position[0], position[1], 0.0]),
        )?;
        p.defaults.split_position(tx, &out.path)?;
        Ok(out)
    }
}

pub struct ConvertTextOrientation;

#[derive(Deserialize, JsonSchema)]
pub struct ConvertTextOrientationParams {
    pub layers: Vec<PrimPath>,
    pub orientation: bae_model::LineOrientation,
}

impl Command for ConvertTextOrientation {
    type Params = ConvertTextOrientationParams;
    type Output = ();
    const ID: &'static str = "text.convert_orientation";
    const TITLE: &'static str = "Text Orientation";
    const DESCRIPTION: &'static str = "Change the writing direction of the selected text layers, including every Source Text keyframe.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        ensure_unlocked(tx.stage(), p.layers.iter())?;
        for layer in p.layers {
            if query::layer_kind(tx.stage(), &layer).as_deref() != Some("text") {
                return Err(fail(format!("{layer} is not a text layer")));
            }
            let Some(mut spec) = query::attr_spec(tx.stage(), &layer, SOURCE).cloned() else {
                continue;
            };
            let mut changed = false;
            for value in spec
                .value
                .iter_mut()
                .chain(spec.keyframes.values_mut().map(|key| &mut key.value))
            {
                if let Value::TextDocument(doc) = value
                    && doc.line_orientation != p.orientation
                {
                    doc.line_orientation = p.orientation;
                    changed = true;
                }
            }
            if changed {
                crate::util::write_attr(tx, &layer, SOURCE, spec)?;
            }
        }
        Ok(())
    }
}

pub struct SetTextBox;

#[derive(Deserialize, JsonSchema)]
pub struct SetTextBoxParams {
    pub layer: PrimPath,
    /// The paragraph box's top-left corner in layer pixels.
    pub position: [f64; 2],
    /// Its width and height in layer pixels.
    pub size: [f64; 2],
}

impl Command for SetTextBox {
    type Params = SetTextBoxParams;
    type Output = ();
    const ID: &'static str = "text.set_box";
    const TITLE: &'static str = "Resize Text Box";
    const DESCRIPTION: &'static str = "Move and resize a paragraph text layer's box (AE: the Type tool's box handles); the text reflows. Every Source Text keyframe takes it.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        ensure_unlocked(tx.stage(), [&p.layer])?;
        let Some(mut spec) = query::attr_spec(tx.stage(), &p.layer, SOURCE).cloned() else {
            return Err(fail(format!("{} is not a text layer", p.layer)));
        };
        let size = [p.size[0].max(1.0), p.size[1].max(1.0)];
        for value in spec
            .value
            .iter_mut()
            .chain(spec.keyframes.values_mut().map(|key| &mut key.value))
        {
            if let Value::TextDocument(doc) = value
                && doc.box_size.is_some()
            {
                doc.box_position = Some(p.position);
                doc.box_size = Some(size);
            }
        }
        crate::util::write_attr(tx, &p.layer, SOURCE, spec)
    }
}

pub struct ConvertTextKind;

#[derive(Deserialize, JsonSchema)]
pub struct ConvertTextKindParams {
    pub layer: PrimPath,
    /// The paragraph box (top-left corner, size; layer pixels): point text
    /// becomes paragraph text. Without it, paragraph text becomes point text.
    #[serde(default)]
    pub text_box: Option<([f64; 2], [f64; 2])>,
    /// Point text: replacements, in order, on the text at `time` (AE ends
    /// each wrapped line with a return and drops what did not fit).
    #[serde(default)]
    pub edits: Vec<TextReplacement>,
    /// Point text: the Anchor Point that keeps the characters in place.
    #[serde(default)]
    pub anchor_point: Option<[f64; 3]>,
    /// Layer time of the Source Text keyframe the edits go to.
    #[serde(default)]
    pub time: Option<Time>,
}

impl Command for ConvertTextKind {
    type Params = ConvertTextKindParams;
    type Output = ();
    const ID: &'static str = "text.convert_kind";
    const TITLE: &'static str = "Convert Text";
    const DESCRIPTION: &'static str = "AE's Convert to Paragraph Text / Convert to Point Text (the Type tool's menu): every Source Text value takes the box or loses it; for point text the replacements apply to the value at `time` and the Anchor Point keeps the characters in place.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        ensure_unlocked(tx.stage(), [&p.layer])?;
        let Some(mut spec) = query::attr_spec(tx.stage(), &p.layer, SOURCE).cloned() else {
            return Err(fail(format!("{} is not a text layer", p.layer)));
        };
        let time = p.time.unwrap_or(Time::ZERO);
        let edited = spec
            .keyframes
            .range(..=time)
            .next_back()
            .or_else(|| spec.keyframes.iter().next())
            .map(|(t, _)| *t);
        let mut docs: Vec<(Option<Time>, &mut Value)> = spec
            .value
            .iter_mut()
            .map(|v| (None, v))
            .chain(
                spec.keyframes
                    .iter_mut()
                    .map(|(t, k)| (Some(*t), &mut k.value)),
            )
            .collect();
        for (at, value) in &mut docs {
            let Value::TextDocument(doc) = value else {
                continue;
            };
            match p.text_box {
                Some((position, size)) => {
                    doc.box_position = Some(position);
                    doc.box_size = Some(size);
                }
                None => {
                    doc.box_position = None;
                    doc.box_size = None;
                    if *at == edited {
                        for e in &p.edits {
                            doc.replace_range(e.range.clone(), &e.text);
                        }
                    }
                }
            }
        }
        tx.set_undo_label(if p.text_box.is_some() {
            "Convert to Paragraph Text"
        } else {
            "Convert to Point Text"
        });
        crate::util::write_attr(tx, &p.layer, SOURCE, spec)?;
        if let Some(a) = p.anchor_point {
            SetAt.run(
                tx,
                SetAtParams {
                    auto_key: false,
                    path: p.layer.clone(),
                    attr: "transform:anchor_point".into(),
                    time,
                    value: Value::Vec3(a),
                },
            )?;
        }
        Ok(())
    }
}

pub struct SetText;

/// One replacement captured by the viewer in character coordinates.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct TextReplacement {
    pub range: std::ops::Range<usize>,
    pub text: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct SetTextParams {
    /// The text layer.
    pub layer: PrimPath,
    /// The new characters (line breaks as `\n`).
    pub text: String,
    #[serde(default)]
    pub edits: Vec<TextReplacement>,
    /// Keyframe time in flicks (layer time) when Source Text is animated.
    #[serde(default)]
    pub time: Option<Time>,
}

/// Output of `text.set_text`.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct SetTextOutput {
    pub changed: bool,
}

impl Command for SetText {
    type Params = SetTextParams;
    type Output = SetTextOutput;
    const ID: &'static str = "text.set_text";
    const TITLE: &'static str = "Edit Text";
    const DESCRIPTION: &'static str = "Replace the characters of a text layer and keep its style (committing an edit made with the Type tool): a Source Text keyframe at `time` when it is animated.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<SetTextOutput, CommandError> {
        if query::layer_kind(tx.stage(), &p.layer).as_deref() != Some("text") {
            return Err(fail(format!("{} is not a text layer", p.layer)));
        }
        ensure_unlocked(tx.stage(), [&p.layer])?;
        let time = p.time.unwrap_or(Time::ZERO);
        let spec = query::attr_spec(tx.stage(), &p.layer, SOURCE).cloned();
        let current = spec.as_ref().and_then(|s| {
            if s.is_animated() {
                // The keyframe at or before `time` (Source Text holds).
                s.keyframes
                    .range(..=time)
                    .next_back()
                    .or_else(|| s.keyframes.iter().next())
                    .map(|(_, k)| k.value.clone())
            } else {
                s.value.clone()
            }
        });
        let mut doc = match current {
            Some(Value::TextDocument(d)) => *d,
            _ => TextDocument::new("", DEFAULT_FONT, DEFAULT_SIZE),
        };
        let original = doc.clone();
        if p.edits.is_empty() {
            doc.set_text(&p.text);
        } else {
            for edit in p.edits {
                doc.replace_range(edit.range, &edit.text);
            }
            // The edits were made on what the editor showed (an expression's
            // result can differ from the stored text): keep the typing as a
            // whole-text change instead of dropping it.
            if doc.text != p.text {
                doc = original.clone();
                doc.set_text(&p.text);
            }
        }
        if doc == original {
            return Ok(SetTextOutput { changed: false });
        }
        SetAt.run(
            tx,
            SetAtParams {
                auto_key: false,
                path: p.layer,
                attr: SOURCE.into(),
                time,
                value: Value::TextDocument(Box::new(doc)),
            },
        )?;
        Ok(SetTextOutput { changed: true })
    }
}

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
        let defaults = TextDocument::new("", DEFAULT_FONT, DEFAULT_SIZE);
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

pub struct SetTextStyle;

#[derive(Deserialize, JsonSchema)]
pub struct SetTextStyleParams {
    /// Text layers (others are ignored).
    pub layers: Vec<PrimPath>,
    /// Comp time of the change: a Source Text keyframe there when it is animated.
    #[serde(default)]
    pub time: Option<Time>,
    pub style: TextStyleChange,
    /// Selected character interval; omitted applies to every character and paragraph.
    pub range: Option<std::ops::Range<usize>>,
}

impl Command for SetTextStyle {
    type Params = SetTextStyleParams;
    type Output = ();
    const ID: &'static str = "text.set_style";
    const TITLE: &'static str = "Change Text Style";
    const DESCRIPTION: &'static str = "Character and Paragraph panel settings (font, size, leading, tracking, colors, stroke, faux styles, caps, alignment) on whole text layers, one undo step; a Source Text keyframe at `time` when it is animated.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let layers: Vec<PrimPath> = p
            .layers
            .into_iter()
            .filter(|l| query::layer_kind(tx.stage(), l).as_deref() == Some("text"))
            .collect();
        ensure_unlocked(tx.stage(), layers.iter())?;
        for layer in layers {
            if let Some(order) = p.style.fill_and_stroke
                && query::attr_spec(tx.stage(), &layer, FILL_AND_STROKE)
                    .and_then(|s| s.value.as_ref()?.as_str())
                    .map_or(bae_model::FillAndStroke::default(), |t| {
                        bae_model::FillAndStroke::from_token(t)
                    })
                    != order
            {
                set(
                    tx,
                    &layer,
                    FILL_AND_STROKE,
                    Value::Enum(order.token().into()),
                )?;
            }
            let time = query::to_key_time(tx.stage(), &layer, p.time.unwrap_or(Time::ZERO));
            let spec = query::attr_spec(tx.stage(), &layer, SOURCE).cloned();
            let current = spec.as_ref().and_then(|s| {
                if s.is_animated() {
                    s.keyframes
                        .range(..=time)
                        .next_back()
                        .or_else(|| s.keyframes.iter().next())
                        .map(|(_, k)| k.value.clone())
                } else {
                    s.value.clone()
                }
            });
            let mut doc = match current {
                Some(Value::TextDocument(d)) => *d,
                _ => TextDocument::new("", DEFAULT_FONT, DEFAULT_SIZE),
            };
            let before = doc.clone();
            p.style
                .apply(&mut doc, p.range.clone().unwrap_or(0..usize::MAX));
            if doc == before {
                continue;
            }
            SetAt.run(
                tx,
                SetAtParams {
                    auto_key: false,
                    path: layer,
                    attr: SOURCE.into(),
                    time,
                    value: Value::TextDocument(Box::new(doc)),
                },
            )?;
        }
        Ok(())
    }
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
