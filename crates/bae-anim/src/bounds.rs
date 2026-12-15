//! Layer content bounds for the `sourceRectAtTime` expression method. Text needs
//! font layout and shapes their geometry, which other crates own: the app
//! registers a [`SourceBounds`] once (bae-text's text provider does both).

use std::sync::{Arc, RwLock};

use bae_model::TextDocument;

use crate::{EvaluatedComp, EvaluatedLayer, EvaluatedPrim, LayerSource};

/// A layer-space rectangle: left, top, width, height.
pub type SourceRect = [f64; 4];

/// What `sourceRectAtTime` measures for text and shape layers.
pub trait SourceBounds: Send + Sync {
    /// The laid-out text's bounds; `include_extents` adds the stroke.
    fn text(&self, doc: &TextDocument, include_extents: bool) -> Option<SourceRect>;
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
/// rect without any), a null 100 × 100, footage and solids their size, other
/// layers the comp's.
pub fn layer_source_rect(
    comp: &EvaluatedComp,
    layer: &EvaluatedLayer,
    include_extents: bool,
) -> SourceRect {
    use bae_model::LayerKind as K;
    let measured = match layer.kind {
        K::Text => layer
            .text
            .as_deref()
            .and_then(|doc| source_bounds()?.text(doc, include_extents)),
        K::Shape => source_bounds().and_then(|b| b.shapes(&layer.contents, include_extents)),
        _ => None,
    };
    measured.unwrap_or_else(|| match (layer.kind, &layer.source) {
        (K::Text | K::Shape | K::Camera | K::Light, _) => [0.0; 4],
        (K::Null, _) => [0.0, 0.0, 100.0, 100.0],
        (_, LayerSource::Asset { info, .. }) => {
            [0.0, 0.0, f64::from(info.width), f64::from(info.height)]
        }
        _ => [0.0, 0.0, f64::from(comp.width), f64::from(comp.height)],
    })
}
