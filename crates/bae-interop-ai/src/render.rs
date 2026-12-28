//! Illustrator and PDF files as footage (feature `render`): the first
//! artboard's artwork, or one layer's of it, drawn by bae-vector's renderer for
//! [`bae_render::VECTOR_FOOTAGE_PROVIDER`] content, sharp at any scale (AE
//! rasterizes vector footage; BAE keeps it vector).

use std::path::PathBuf;
use std::sync::Arc;

use bae_model::Time;
use bae_model::art_layer::ArtLayer;
use bae_render::{
    CustomContent, DrawingRef, EncodeContext, GpuImage, IRect, LayerSource, RenderError,
    SourceProvider, SourceRequest, VectorFootageRef,
};
use bae_vector::VectorScene;
use bae_vector::render::{ShapeSource, SourceCache};
use parking_lot::Mutex;
use rustc_hash::FxHashMap;

use crate::Layers;
use crate::drawn::{Drawn, OfLayer};
use crate::reading::{Found, Reading};

type PagesRead = FxHashMap<(PathBuf, u32), Arc<Reading<Layers>>>;

/// Draws vector footage items (`kind` `vector`).
#[derive(Default)]
pub struct VectorFootageProvider {
    /// Files, by path. Each is read once, however many show it.
    scenes: Mutex<FxHashMap<PathBuf, Arc<Reading<VectorScene>>>>,
    /// The layers of files, by path and page.
    layers: Mutex<PagesRead>,
    /// The letters and pictures of drawings.
    drawn: Drawn,
    cache: Mutex<SourceCache<ArtboardSource>>,
}

/// The artwork cropped to the artboard, like AE's footage of an Illustrator
/// file (its crop area); vectors, so sharp at any scale.
struct ArtboardSource {
    shapes: ShapeSource,
    size: [u32; 2],
    part: Option<Part>,
    /// The file is to be read again: perhaps it is still being written.
    unfinished: bool,
    /// The file, which cannot be read, and why.
    unread: Option<(String, String)>,
}

/// Of a layer of its own size: only what is there of the artboard.
struct Part {
    /// Its upper left corner on the artboard.
    corner: [f64; 2],
    /// The artwork from there on.
    drawn: Arc<dyn LayerSource>,
}

impl ArtboardSource {
    /// An export lists the file with the frames that show it.
    fn say_unread(&self) {
        if let Some((file, why)) = &self.unread {
            bae_render::footage::footage_missing(file, why);
        }
    }
}

impl LayerSource for ArtboardSource {
    fn size(&self) -> [u32; 2] {
        self.size
    }

    fn unfinished(&self) -> bool {
        self.unfinished
    }

    fn bounds(&self) -> IRect {
        match &self.part {
            Some(part) => part.drawn.bounds(),
            None => IRect::from_size(self.size[0], self.size[1]).intersect(&self.shapes.bounds()),
        }
    }

    fn content_hash(&self, time: Time) -> u64 {
        match &self.part {
            Some(part) => part.drawn.content_hash(time),
            None => self.shapes.content_hash(time),
        }
    }

    /// With Continuously Rasterize on: the artboard's artwork drawn at the
    /// layer's composition transform (AE), cropped to the artboard.
    fn placed(&self, matrix: [f64; 6], bounds: IRect) -> Option<Arc<dyn LayerSource>> {
        let corner = self.part.as_ref().map_or([0.0; 2], |part| part.corner);
        Some(from_corner(&self.shapes, corner, self.size, matrix, bounds))
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        request: &SourceRequest,
    ) -> Result<GpuImage, RenderError> {
        match &self.part {
            Some(part) => part.drawn.render(ctx, request),
            None => self.shapes.render(ctx, request),
        }
    }
}

/// `shapes` from `corner` on, as large as `size`, where `matrix` puts that.
fn from_corner(
    shapes: &ShapeSource,
    [x, y]: [f64; 2],
    size: [u32; 2],
    matrix: [f64; 6],
    bounds: IRect,
) -> Arc<dyn LayerSource> {
    use bae_vector::kurbo::{Affine, Rect};
    let [w, h] = size.map(f64::from);
    let matrix = Affine::new(matrix) * Affine::translate((-x, -y));
    let shown = Rect::new(x, y, x + w, y + h);
    shapes.placed_within(matrix.as_coeffs(), bounds, Some(shown))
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

    /// The first artboard of `file` as a display list, or as it was when the file could last
    /// be read (empty when it never could).
    pub fn scene(&self, file: &std::path::Path) -> Arc<VectorScene> {
        self.whole(file).content.unwrap_or_default()
    }

    fn whole(&self, file: &std::path::Path) -> Found<VectorScene> {
        let key = file.to_owned();
        let known = self.scenes.lock().entry(key).or_default().clone();
        known.get(file, || {
            // (Whoever imported or relinked it just now has read it already.)
            crate::footage::scene(file, crate::footage::stamp(file))
        })
    }

    /// The layers of page `page` of `file`, each drawn alone, or as they were when the file
    /// could last be read (none when it never could).
    pub fn layers(&self, file: &std::path::Path, page: u32) -> Arc<Layers> {
        self.layered(file, page).content.unwrap_or_default()
    }

    fn layered(&self, file: &std::path::Path, page: u32) -> Found<Layers> {
        let key = (file.to_owned(), page);
        let known = self.layers.lock().entry(key).or_default().clone();
        known.get(file, || crate::draw_layers(file, page).map(Arc::new))
    }
}

/// What `layer` shows of its file, which has `all`, and where on the artboard its own corner
/// is. `None`: the file does not have it.
fn layer_of(all: &Layers, layer: &ArtLayer) -> Option<(Arc<VectorScene>, Option<[f64; 2]>)> {
    let found = layer.among(all.layers.iter().map(|l| l.name.as_str()))?;
    let [x, y] = all.corner;
    let corner = layer
        .area
        .map(|[left, _, _, top]| [left - x, all.size[1] - (top - y)]);
    Some((all.layers.get(found)?.scene.clone(), corner))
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
            hit.say_unread();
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
        let (mut unfinished, mut unread) = (false, None);
        let mut told = |file: &std::path::Path, was: bool, later: bool, why: Option<String>| {
            let name = file.display().to_string();
            // Nothing of it yet: the frame is drawn again.
            if later && !was {
                let why = why.unwrap_or_default();
                return Err(RenderError::Unfinished(format!("{name}: {why}")));
            }
            unfinished = later;
            unread = why.filter(|_| !later).map(|why| (name, why));
            Ok(())
        };
        let (scene, corner) = match (&footage.file, &footage.layer) {
            _ if footage.drawing.is_some() => {
                let drawing = footage.drawing.as_ref();
                (
                    Arc::new(drawing.map(|of| self.drawing(of)).unwrap_or_default()),
                    None,
                )
            }
            (Some(file), Some(layer)) => {
                let all = self.layered(file, layer.page);
                told(file, all.content.is_some(), all.unfinished, all.why)?;
                let found = all.content.map(|all| layer_of(&all, layer));
                if let Some(None) = &found {
                    let why = format!("no layer “{}”", layer.name);
                    unread = Some((file.display().to_string(), why));
                }
                found.flatten().unwrap_or_default()
            }
            (Some(file), None) => {
                let all = self.whole(file);
                told(file, all.content.is_some(), all.unfinished, all.why)?;
                (all.content.unwrap_or_default(), None)
            }
            (None, _) => (Arc::default(), None),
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
        let part = corner.map(|corner| {
            let [x, y] = corner;
            let there = shapes.bounds();
            let there = IRect::new(
                (f64::from(there.x0) - x).floor() as i32,
                (f64::from(there.y0) - y).floor() as i32,
                (f64::from(there.x1) - x).ceil() as i32,
                (f64::from(there.y1) - y).ceil() as i32,
            );
            let bounds = IRect::from_size(size[0], size[1]).intersect(&there);
            let as_it_is = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
            let drawn = from_corner(&shapes, corner, size, as_it_is, bounds);
            Part { corner, drawn }
        });
        let source = Arc::new(ArtboardSource {
            shapes,
            size,
            part,
            unfinished,
            unread,
        });
        if let Some((file, why)) = &source.unread {
            tracing::warn!("{file}: {why}");
        }
        source.say_unread();
        // (As it was before is not kept: it is looked at again for the next frame.)
        if !unfinished {
            let kept = source.clone();
            self.cache.lock().insert(content.hash, kept, bytes);
        }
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
