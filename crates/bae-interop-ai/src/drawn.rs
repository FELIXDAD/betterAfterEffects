//! The letters and pictures of a drawing, for whoever draws one: the canvas, a layer that shows it
//! (feature `render`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use bae_draw::scene::Sources;
use bae_model::{PrimPath, Stage, TextDocument};
use bae_text::{FontSystem, char_outlines, layout_text};
use bae_vector::kurbo::{Affine, BezPath};
use bae_vector::scene::{DrawItem, FillDraw, StrokeDraw};
use bae_vector::{Brush, FillRule, Picture, StrokeStyle};
use parking_lot::Mutex;
use rustc_hash::FxHashMap;

/// A picture as it was when its file was read, and when that was last written.
type Read = (Option<SystemTime>, Option<Arc<Picture>>);

/// Fonts and pictures, each read once.
#[derive(Default)]
pub struct Drawn {
    pictures: Mutex<FxHashMap<PathBuf, Read>>,
    /// (Looking for the fonts of the computer takes a while: only where there is a text.)
    fonts: Mutex<Option<FontSystem>>,
}

impl std::fmt::Debug for Drawn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Drawn").finish_non_exhaustive()
    }
}

impl Drawn {
    /// `text` about where its first line begins.
    pub fn text(&self, text: &TextDocument) -> Vec<DrawItem> {
        let mut fonts = self.fonts.lock();
        letters(fonts.get_or_insert_with(FontSystem::new), text)
    }

    /// The picture in `file`, read again when that was written.
    pub fn picture(&self, file: &Path) -> Option<Arc<Picture>> {
        let written = std::fs::metadata(file).and_then(|m| m.modified()).ok();
        let mut all = self.pictures.lock();
        if let Some((at, picture)) = all.get(file)
            && *at == written
        {
            return picture.clone();
        }
        let picture = read(file);
        all.insert(file.to_owned(), (written, picture.clone()));
        picture
    }
}

/// The outlines of its letters, in their colors.
fn letters(fonts: &mut FontSystem, text: &TextDocument) -> Vec<DrawItem> {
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
    out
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

/// For a layer of a comp: the files are where the project has them.
pub(crate) struct OfLayer<'s> {
    pub drawn: &'s Drawn,
    pub files: &'s bae_render::AssetFiles,
}

impl Sources for OfLayer<'_> {
    /// Along a path it runs straight, so far.
    fn text(
        &self,
        _: &PrimPath,
        text: &TextDocument,
        _: Option<&BezPath>,
    ) -> Option<Vec<DrawItem>> {
        Some(self.drawn.text(text))
    }

    fn picture(&self, stage: &Stage, asset: &PrimPath) -> Option<Arc<Picture>> {
        let file = self.files.file(&stage.prim(asset)?).ok()??;
        self.drawn.picture(&file)
    }

    fn ink(&self, _: &PrimPath, _: [f64; 4]) -> Option<[f64; 3]> {
        None
    }
}
