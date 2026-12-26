//! Letters and pictures for the canvas, on its own thread.

use std::sync::Arc;

use bae_draw::scene::Sources;
use bae_model::{PrimPath, TextDocument};
use bae_text::{FontSystem, char_outlines, layout_text};
use bae_vector::kurbo::{Affine, BezPath};
use bae_vector::scene::{DrawItem, FillDraw, StrokeDraw};
use bae_vector::{Brush, FillRule, Picture, StrokeStyle};
use parking_lot::Mutex;

#[derive(Default)]
pub struct CanvasSources {
    /// (Looking for the fonts of the computer takes a while: only where there is a text.)
    fonts: Mutex<Option<FontSystem>>,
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

    fn picture(&self, _: &PrimPath) -> Option<Arc<Picture>> {
        None
    }

    fn ink(&self, _: &PrimPath, _: [f64; 4]) -> Option<[f64; 3]> {
        None
    }
}
