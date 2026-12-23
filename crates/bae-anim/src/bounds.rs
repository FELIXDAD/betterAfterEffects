//! Layer content bounds for the `sourceRectAtTime` expression method. Text needs
//! font layout and shapes their geometry, which other crates own: the app
//! registers a [`SourceBounds`] once (bae-text's text provider does both).

use std::sync::{Arc, RwLock};

use bae_model::{BezierPath, TextDocument};

use crate::{EvaluatedComp, EvaluatedLayer, EvaluatedPrim, LayerSource, TextPathOptions};

/// A layer-space rectangle: left, top, width, height.
pub type SourceRect = [f64; 4];

/// A text layer's text as it is drawn at a time.
pub struct SourceText<'a> {
    pub doc: &'a TextDocument,
    /// The text animators, evaluated.
    pub animators: &'a [EvaluatedPrim],
    /// What they turn characters around.
    pub anchor: crate::TextAnchor,
    /// Path Options: the mask path the text runs along.
    pub path: Option<(&'a BezierPath, &'a TextPathOptions)>,
}

/// What `sourceRectAtTime` measures for text and shape layers.
pub trait SourceBounds: Send + Sync {
    /// The laid-out text's bounds with its animators and strokes (AE counts
    /// them with or without `includeExtents`).
    fn text(&self, text: &SourceText<'_>) -> Option<SourceRect>;
    /// The drawn shapes' bounds; `include_extents` adds the strokes.
    fn shapes(&self, contents: &[EvaluatedPrim], include_extents: bool) -> Option<SourceRect>;
}

static BOUNDS: RwLock<Option<Arc<dyn SourceBounds>>> = RwLock::new(None);

/// Registers how text and shapes are measured (once, at startup).
pub fn set_source_bounds(bounds: Arc<dyn SourceBounds>) {
    *BOUNDS.write().unwrap() = Some(bounds);
}

pub(crate) fn source_bounds() -> Option<Arc<dyn SourceBounds>> {
    BOUNDS.read().unwrap().clone()
}

/// `layer.sourceRectAtTime()` of an evaluated layer (scripts), as the
/// expression method measures it: text and shapes their content (AE's empty
/// rect without any), a null 100 × 100, footage, solids and pre-comps their
/// size, other layers the comp's.
pub fn layer_source_rect(
    comp: &EvaluatedComp,
    layer: &EvaluatedLayer,
    include_extents: bool,
) -> SourceRect {
    use bae_model::LayerKind as K;
    let measured = match layer.kind {
        K::Text => layer.text.as_deref().and_then(|doc| {
            let path = layer.text_path.as_ref().and_then(|options| {
                let mask = layer.masks.iter().find(|m| m.path == options.mask)?;
                Some((&mask.shape, options))
            });
            source_bounds()?.text(&SourceText {
                doc,
                animators: &layer.text_animators,
                anchor: layer.text_anchor,
                path,
            })
        }),
        K::Shape => source_bounds().and_then(|b| b.shapes(&layer.contents, include_extents)),
        _ => None,
    };
    measured.unwrap_or_else(|| match (layer.kind, &layer.source) {
        (K::Text | K::Shape | K::Camera | K::Light, _) => [0.0; 4],
        (K::Null, _) => [0.0, 0.0, 100.0, 100.0],
        (_, LayerSource::Asset { info, .. }) => {
            [0.0, 0.0, f64::from(info.width), f64::from(info.height)]
        }
        (
            _,
            LayerSource::Comp {
                nested: Some(nested),
                ..
            },
        ) => [0.0, 0.0, f64::from(nested.width), f64::from(nested.height)],
        _ => [0.0, 0.0, f64::from(comp.width), f64::from(comp.height)],
    })
}
