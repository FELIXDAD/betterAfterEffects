//! Illustrator and PDF files as footage (feature `render`): the first
//! artboard's artwork drawn by bae-vector's renderer for
//! [`bae_render::VECTOR_FOOTAGE_PROVIDER`] content, sharp at any scale (AE
//! rasterizes vector footage; BAE keeps it vector).

use std::path::PathBuf;
use std::sync::Arc;

use bae_model::Time;
use bae_render::{
    CustomContent, DrawingRef, EncodeContext, GpuImage, IRect, LayerSource, RenderError,
    SourceProvider, SourceRequest, VectorFootageRef,
};
use bae_vector::VectorScene;
use bae_vector::render::{ShapeSource, SourceCache};
use parking_lot::Mutex;
use rustc_hash::FxHashMap;

use crate::drawn::{Drawn, OfLayer};
use crate::footage::Stamp;

/// A parsed file: as it was when read, and its drawing.
type Parsed = (Option<Stamp>, Arc<VectorScene>);

/// Draws vector footage items (`kind` `vector`).
#[derive(Default)]
pub struct VectorFootageProvider {
    /// The parsed files.
    scenes: Mutex<FxHashMap<PathBuf, Parsed>>,
    /// The letters and pictures of drawings.
    drawn: Drawn,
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

    /// The first artboard of `file` as a display list. When the file cannot be
    /// read, or is being written, it is as it was before; empty if it never was.
    pub fn scene(&self, file: &std::path::Path) -> Arc<VectorScene> {
        let stamp = crate::footage::stamp(file);
        let before = self.scenes.lock().get(file).cloned();
        if let Some((read, scene)) = &before
            && *read == stamp
        {
            return scene.clone();
        }
        let scene = match crate::footage::scene(file, stamp) {
            Ok(scene) => scene,
            Err(e) => {
                tracing::warn!("{}: {e}", file.display());
                return before.map(|(_, scene)| scene).unwrap_or_default();
            }
        };
        let read = (stamp, scene.clone());
        self.scenes.lock().insert(file.to_owned(), read);
        scene
    }
}

impl VectorFootageProvider {
    /// What a layer shows of a drawing of the project. Nothing, if that is gone.
    fn drawing(&self, of: &DrawingRef) -> VectorScene {
        let shown = bae_draw::query::shown(&of.stage, &of.source, of.board.as_ref());
        let Some(shown) = shown else {
            return VectorScene::default();
        };
        let sources = OfLayer {
            drawn: &self.drawn,
            files: &of.files,
        };
        bae_draw::scene::Painter::new(&of.stage, &shown.drawing, &sources).shown(&shown)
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
        let scene = match (&footage.drawing, &footage.file) {
            (Some(drawing), _) => Arc::new(self.drawing(drawing)),
            (None, Some(file)) => self.scene(file),
            (None, None) => Arc::new(VectorScene::default()),
        };
        // (As it is in the file it is there anyway; a drawing is made for this.)
        let own = footage.drawing.is_some();
        let (scene, bytes) = match footage.color.of_drawing() {
            Some(to) => {
                let scene = scene.in_colors(&|c| to.apply(c).map(|v| v.clamp(0.0, 1.0)));
                let bytes = scene.bytes();
                (Arc::new(scene), bytes)
            }
            None if own => {
                let bytes = scene.bytes();
                (scene, bytes)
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

    /// What was read before is not read again, and half a file changes nothing.
    #[test]
    fn a_saved_file_is_drawn_from_what_was_read_of_it() {
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/illustrator");
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("art.ai");
        let put = |bytes: &[u8]| std::fs::write(&file, bytes).unwrap();
        let provider = VectorFootageProvider::new();
        put(&std::fs::read(data.join("basic.ai")).unwrap());
        let basic = provider.scene(&file);
        let paths = std::fs::read(data.join("paths.ai")).unwrap();
        put(&paths[..paths.len() / 2]);
        assert!(!crate::footage::is_whole(&file));
        put(b"");
        assert!(Arc::ptr_eq(&basic, &provider.scene(&file)));
        put(&paths);
        assert!(crate::footage::is_whole(&file));
        crate::footage::read(&file).unwrap();
        let stamp = crate::footage::stamp(&file);
        let read = provider.scene(&file);
        assert!(!read.items.is_empty() && read != basic);
        // Nobody else gets it: this reads the file.
        let again = crate::footage::scene(&file, stamp).unwrap();
        assert!(again == read && !Arc::ptr_eq(&again, &read));
    }
}
