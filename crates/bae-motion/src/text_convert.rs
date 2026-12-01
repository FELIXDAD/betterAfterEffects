//! Layer ▸ Create ▸ Convert to Editable Text (AE-TXT-079): a layer showing a
//! Photoshop type layer (imported as its pixels, like AE) becomes a text layer
//! with the type's text, font, size, colour, tracking, leading and alignment,
//! in the same place. The PSD importer stores the type on the layer's footage
//! item ([`PSD_TEXT`], [`PSD_TEXT_ORIGIN`]).
//!
//! As in AE, the layer stays where it is with its name, switches, timing,
//! transform, masks and effects; it no longer uses the footage. Photoshop
//! layer styles become the layer's own editable styles first (Layer ▸ Layer
//! Styles ▸ Convert to Editable Styles). The anchor point moves by the type's
//! baseline origin so the text sits where the pixels were.

use bae_model::{Command, CommandError, PrimPath, Stage, Transaction, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::query;
use crate::util::{ensure_unlocked, set, write_attr};

/// Footage item attribute: the Photoshop type of the layer it shows.
pub const PSD_TEXT: &str = "psd:text";
/// Footage item attribute: where the type's first baseline starts, in the
/// footage's pixels.
pub const PSD_TEXT_ORIGIN: &str = "psd:text_origin";

/// The Photoshop type `layer` shows and where its baseline starts in the
/// layer, if it shows a Photoshop type layer.
pub fn photoshop_text(
    stage: &Stage,
    layer: &PrimPath,
) -> Option<(bae_model::TextDocument, [f64; 2])> {
    if query::layer_kind(stage, layer).as_deref() == Some("text") {
        return None;
    }
    let view = stage.prim(layer)?;
    let source = query::static_value(&view, "source")?;
    let asset = stage.prim(source.as_prim_ref()?)?;
    let Some(Value::TextDocument(doc)) = query::static_value(&asset, PSD_TEXT) else {
        return None;
    };
    let origin = match query::static_value(&asset, PSD_TEXT_ORIGIN) {
        Some(Value::Vec2(v)) => v,
        _ => [0.0, 0.0],
    };
    Some((*doc, origin))
}

pub struct ConvertToEditableText;

#[derive(Deserialize, JsonSchema)]
pub struct ConvertToEditableTextParams {
    /// Layers showing Photoshop type layers; others are skipped.
    pub layers: Vec<PrimPath>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ConvertToEditableTextOutput {
    /// The layers that became text layers.
    pub layers: Vec<PrimPath>,
}

impl Command for ConvertToEditableText {
    type Params = ConvertToEditableTextParams;
    type Output = ConvertToEditableTextOutput;
    const ID: &'static str = "layer.convert_to_editable_text";
    const TITLE: &'static str = "Convert to Text Layer";
    const DESCRIPTION: &'static str = "Layer > Create > Convert to Editable Text: layers showing imported Photoshop type layers become text layers with that type (text, font, size, colour, tracking, leading, alignment) in the same place; Photoshop layer styles become editable styles.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<ConvertToEditableTextOutput, CommandError> {
        let mut layers = Vec::new();
        for layer in &p.layers {
            let Some((doc, [ox, oy])) = photoshop_text(tx.stage(), layer) else {
                continue;
            };
            ensure_unlocked(tx.stage(), [layer])?;
            crate::layer_styles::EditStyles.run(
                tx,
                crate::layer_styles::Params {
                    layers: vec![layer.clone()],
                    operation: crate::layer_styles::Operation::Convert,
                },
            )?;
            // Footage layer space starts at the pixels' top-left corner, text
            // layer space at the first baseline: the same point keeps its
            // place when the anchor point moves with it.
            const ANCHOR: &str = "transform:anchor_point";
            let mut anchor = query::attr_spec(tx.stage(), layer, ANCHOR)
                .cloned()
                .unwrap_or_default();
            let shift = |v: &mut Value| {
                if let Value::Vec3([x, y, _]) = v {
                    *x -= ox;
                    *y -= oy;
                }
            };
            if anchor.value.is_none() && anchor.keyframes.is_empty() {
                anchor.value = Some(Value::Vec3([0.0; 3]));
            }
            if let Some(v) = &mut anchor.value {
                shift(v);
            }
            for k in anchor.keyframes.values_mut() {
                shift(&mut k.value);
            }
            write_attr(tx, layer, ANCHOR, anchor)?;
            write_attr(tx, layer, "source", bae_model::AttrSpec::default())?;
            set(tx, layer, "kind", Value::Enum("text".into()))?;
            set(
                tx,
                layer,
                crate::text::SOURCE,
                Value::TextDocument(Box::new(doc)),
            )?;
            layers.push(layer.clone());
        }
        Ok(ConvertToEditableTextOutput { layers })
    }
}
