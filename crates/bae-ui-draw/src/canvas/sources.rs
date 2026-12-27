//! Letters and pictures for the canvas, on its own thread.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_draw::scene::Sources;
use bae_model::{AssetFile, AssetResolver, PrimPath, Stage, TextDocument};
use bae_text::{FontSystem, char_outlines, layout_text};
use bae_ui::files::ProjectFile;
use bae_vector::kurbo::{Affine, BezPath};
use bae_vector::scene::{DrawItem, FillDraw, StrokeDraw};
use bae_vector::{Brush, FillRule, Picture, StrokeStyle};
use parking_lot::Mutex;

/// A picture as it was when its file was read, and when that was last written.
type Read = (Option<std::time::SystemTime>, Option<Arc<Picture>>);

#[derive(Default)]
pub struct CanvasSources {
    /// Where the project is: files beside it are found by that.
    project: ProjectFile,
    pictures: Mutex<HashMap<PathBuf, Read>>,
    /// (Looking for the fonts of the computer takes a while: only where there is a text.)
    fonts: Mutex<Option<FontSystem>>,
}

impl CanvasSources {
    pub fn new(project: ProjectFile) -> Self {
        CanvasSources {
            project,
            ..Self::default()
        }
    }
}

/// `None`: it cannot be read.
fn read(file: &Path) -> Option<Arc<Picture>> {
    let bytes = std::fs::read(file).ok()?;
    let png = || {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(&bytes));
        let plain = png::Transformations::EXPAND | png::Transformations::STRIP_16;
        decoder.set_transformations(plain | png::Transformations::ALPHA);
        let mut reader = decoder.read_info().ok()?;
        let mut data = vec![0; reader.output_buffer_size()?];
        let info = reader.next_frame(&mut data).ok()?;
        data.truncate(info.buffer_size());
        let pixels = match info.color_type {
            png::ColorType::GrayscaleAlpha => {
                let pairs = data.as_chunks::<2>().0.iter();
                pairs.flat_map(|[v, a]| [*v, *v, *v, *a]).collect()
            }
            _ => data,
        };
        Some((info.width, info.height, pixels))
    };
    let (width, height, pixels) = match bytes.starts_with(b"\x89PNG") {
        true => png()?,
        false => bae_media::still::rgba8(&bytes)?.ok()?,
    };
    Picture::new([width, height], pixels, true).map(Arc::new)
}

impl Sources for CanvasSources {
    /// Along a path it runs straight, so far.
    fn text(
        &self,
        _: &PrimPath,
        text: &TextDocument,
        _: Option<&BezPath>,
    ) -> Option<Vec<DrawItem>> {
        let mut fonts = self.fonts.lock();
        let fonts = fonts.get_or_insert_with(FontSystem::new);
        let layout = layout_text(fonts, text);
        let mut out = Vec::new();
        for letter in char_outlines(&layout) {
            let paint = letter.paint;
            let fill = paint.fill.map(|color| {
                DrawItem::Fill(FillDraw {
                    path: letter.path.clone(),
                    transform: Affine::IDENTITY,
                    rule: FillRule::NonZero,
                    brush: Brush::Solid(color),
                    opacity: 1.0,
                })
            });
            let stroke = paint.stroke.map(|s| {
                DrawItem::Stroke(StrokeDraw {
                    path: letter.path.clone(),
                    transform: Affine::IDENTITY,
                    style: StrokeStyle {
                        width: s.width,
                        join: s.join,
                        miter_limit: s.miter_limit,
                        ..StrokeStyle::default()
                    },
                    brush: Brush::Solid(s.color),
                    opacity: 1.0,
                    outline: None,
                })
            });
            let from = out.len();
            out.extend(fill.into_iter().chain(stroke));
            if !paint.stroke_over_fill {
                out[from..].reverse();
            }
        }
        Some(out)
    }

    fn picture(&self, stage: &Stage, asset: &PrimPath) -> Option<Arc<Picture>> {
        let file = AssetFile::from_prim(&stage.prim(asset)?)?;
        let base = self
            .project
            .get()
            .and_then(|p| Some(p.parent()?.to_owned()));
        let found = AssetResolver::new(base, Vec::new()).resolve_recorded(&file);
        let path = found.path()?.to_owned();
        let written = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        let mut all = self.pictures.lock();
        if let Some((at, picture)) = all.get(&path)
            && *at == written
        {
            return picture.clone();
        }
        let picture = read(&path);
        all.insert(path, (written, picture.clone()));
        picture
    }

    fn ink(&self, _: &PrimPath, _: [f64; 4]) -> Option<[f64; 3]> {
        None
    }
}
