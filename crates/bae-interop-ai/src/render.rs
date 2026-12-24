//! Illustrator and PDF files as footage (feature `render`): the first
//! artboard's artwork drawn by bae-vector's renderer for
//! [`bae_render::VECTOR_FOOTAGE_PROVIDER`] content, sharp at any scale (AE
//! rasterizes vector footage; BAE keeps it vector). Text and clipping are not
//! drawn yet (the reader keeps text as placeholders).

use std::path::PathBuf;
use std::sync::Arc;

use bae_model::Time;
use bae_render::{
    CustomContent, EncodeContext, GpuImage, IRect, LayerSource, RenderError, SourceProvider,
    SourceRequest, VectorFootageRef,
};
use bae_vector::VectorScene;
use bae_vector::render::{ShapeSource, SourceCache};
use parking_lot::Mutex;
use rustc_hash::FxHashMap;

/// A parsed file: its size and modification time when read, and its drawing.
type Parsed = (u64, Option<u64>, Arc<VectorScene>);

/// Draws vector footage items (`kind` `vector`).
#[derive(Default)]
pub struct VectorFootageProvider {
    /// Parsed files by path and size / modification time.
    scenes: Mutex<FxHashMap<PathBuf, Parsed>>,
    cache: Mutex<SourceCache<ArtboardSource>>,
}

/// The artwork cropped to the artboard, like AE's footage of an Illustrator
/// file (its crop area); vectors, so sharp at any scale.
struct ArtboardSource {
    shapes: ShapeSource,
    size: [u32; 2],
}

impl LayerSource for ArtboardSource {
    fn size(&self) -> [u32; 2] {
        self.size
    }

    fn bounds(&self) -> IRect {
        IRect::from_size(self.size[0], self.size[1]).intersect(&self.shapes.bounds())
    }

    fn content_hash(&self, time: Time) -> u64 {
        self.shapes.content_hash(time)
    }

    /// With Continuously Rasterize on: the artboard's artwork drawn at the
    /// layer's composition transform (AE), cropped to the artboard.
    fn placed(&self, matrix: [f64; 6], bounds: IRect) -> Option<Arc<dyn LayerSource>> {
        let [w, h] = self.size.map(f64::from);
        let artboard = bae_vector::kurbo::Rect::new(0.0, 0.0, w, h);
        Some(self.shapes.placed_within(matrix, bounds, Some(artboard)))
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        request: &SourceRequest,
    ) -> Result<GpuImage, RenderError> {
        self.shapes.render(ctx, request)
    }
}

impl std::fmt::Debug for VectorFootageProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VectorFootageProvider")
            .finish_non_exhaustive()
    }
}

impl VectorFootageProvider {
    pub fn new() -> Self {
        Self::default()
    }

    /// The first artboard of `file` as a display list (empty when the file
    /// cannot be read).
    pub fn scene(&self, file: &std::path::Path) -> Arc<VectorScene> {
        let stamp = std::fs::metadata(file).ok().map(|m| {
            let modified = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64);
            (m.len(), modified)
        });
        let (size, modified) = stamp.unwrap_or((0, None));
        if let Some((s, m, scene)) = self.scenes.lock().get(file)
            && (*s, *m) == (size, modified)
        {
            return scene.clone();
        }
        let scene = Arc::new(match crate::read_document(file) {
            Ok(doc) => doc
                .artboards
                .first()
                .map(|a| VectorScene::from_group(&a.to_shape_group()))
                .unwrap_or_default(),
            Err(e) => {
                tracing::warn!("{}: {e}", file.display());
                VectorScene::default()
            }
        });
        self.scenes
            .lock()
            .insert(file.to_owned(), (size, modified, scene.clone()));
        scene
    }
}

impl SourceProvider for VectorFootageProvider {
    fn id(&self) -> &str {
        bae_render::VECTOR_FOOTAGE_PROVIDER
    }

    fn source(&self, content: &CustomContent) -> Result<Arc<dyn LayerSource>, RenderError> {
        if let Some(hit) = self.cache.lock().get(content.hash) {
            return Ok(hit);
        }
        let footage = content
            .data
            .downcast_ref::<VectorFootageRef>()
            .ok_or_else(|| {
                RenderError::Other(format!(
                    "{}: `{}` content must be a VectorFootageRef",
                    content.prim, content.provider
                ))
            })?;
        let scene = match &footage.file {
            Some(file) => self.scene(file),
            None => Arc::new(VectorScene::default()),
        };
        // (As it is in the file it is there anyway.)
        let (scene, bytes) = match footage.color.of_drawing() {
            Some(to) => {
                let scene = scene.in_colors(&|c| to.apply(c).map(|v| v.clamp(0.0, 1.0)));
                let bytes = scene.bytes();
                (Arc::new(scene), bytes)
            }
            None => (scene, 0),
        };
        let shapes = ShapeSource::new(scene);
        let size = content.size.unwrap_or_else(|| shapes.size());
        let source = Arc::new(ArtboardSource { shapes, size });
        self.cache
            .lock()
            .insert(content.hash, source.clone(), bytes);
        Ok(source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Illustrator's own file: the artwork around the artboard, parsed once.
    #[test]
    fn an_illustrator_file_draws_its_first_artboard() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/illustrator/basic.ai");
        let provider = VectorFootageProvider::new();
        let scene = provider.scene(&file);
        let [w, h] = crate::read_document(&file).unwrap().artboards[0].size;
        let b = scene.bounds(false).expect("artwork");
        assert!(
            b.x0 < w && b.y0 < h && b.x1 > 0.0 && b.y1 > 0.0,
            "{b:?} in {w}×{h}"
        );
        assert!(Arc::ptr_eq(&scene, &provider.scene(&file)));
    }
}
