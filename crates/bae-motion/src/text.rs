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
        doc.style.font = bae_text::stored_font(doc.style.font);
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
        let size = p
            .size
            .map(|side| tx.within(&p.layer, "size", side, [1.0, f64::INFINITY]));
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

pub use bae_model::TextReplacement;
pub use bae_text::TextStyleChange;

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
        let original = match current {
            Some(Value::TextDocument(d)) => *d,
            _ => TextDocument::new("", DEFAULT_FONT, DEFAULT_SIZE),
        };
        let doc = original.retyped(&p.text, &p.edits);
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
