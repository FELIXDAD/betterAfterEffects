//! Text layout: a [`TextDocument`] → positioned glyph runs, lines and characters
//! in layer space (AE-TXT-003/004/040..045).
//!
//! Shaping, font fallback and line breaking (UAX #14, so Chinese breaks between
//! ideographs and never before closing punctuation) come from parley; the
//! AE-specific placement is done here:
//!
//! * point text: the first baseline is at y = 0; Left starts lines at x = 0,
//!   Center centres them on x = 0, Right ends them at x = 0;
//! * paragraph text: lines wrap at the box width; the first baseline is the box
//!   top plus the first line's ascender height; lines whose baseline is below the
//!   box are overset (not drawn, not counted);
//! * baselines step down by the leading (auto = 120 % of the font size);
//! * tracking (1/1000 em) is added after every character and left out of the
//!   measured line width; baseline shift moves glyphs up.

use std::hash::{Hash, Hasher};
use std::ops::Range;

use crate::animator::CharacterAlignment;
use bae_model::{BaselineOption, FillAndStroke, TextDocument, TextJoin, TextStyle};
use bae_vector::paint::{LineJoin, Rgba, paint_color};
use kurbo::{Affine, Point, Rect, Vec2};

pub(crate) mod optical;
mod proportional;
mod vertical;
use parley::{
    Alignment, AlignmentOptions, FontData, FontFamily, FontFamilyName, FontStyle, FontWeight,
    FontWidth, GenericFamily, StyleProperty,
};
use rustc_hash::{FxHashMap, FxHasher};
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::{GlyphId, MetadataProvider};

use crate::fonts::{FontFace, FontMatch, FontSystem, OwnGlyphs};

/// Auto leading: 120 % of the font size (AE-TXT-020).
pub const AUTO_LEADING: f64 = 1.2;
/// Faux bold, in em: what it adds to a character's advance and to its box on
/// every side (AE 26.2.1, AE-TXT-023). AE strokes the outline that wide: half
/// of it lies outside, and the box is larger by all of it as with any stroke
/// ([`TextLayout::source_rect`]).
pub const FAUX_BOLD_EM: f64 = 0.027;
/// Faux italic shear angle in degrees (AE 26.2.1).
pub const FAUX_ITALIC_DEGREES: f64 = 10.0;
/// Superscript and subscript: their size and how far they stand above or below
/// the baseline, in em (AE 26.2.1).
const SCRIPT_SIZE: f64 = 0.583;
const SCRIPT_SHIFT: f64 = 0.333;
/// Small capitals made from capitals (AE 26.2.1).
const SMALL_CAPS_SIZE: f64 = 0.7;

/// Paragraph justification (AE-TXT-028).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Justification {
    #[default]
    Left,
    Center,
    Right,
    JustifyLastLeft,
    JustifyLastCenter,
    JustifyLastRight,
    JustifyAll,
}

impl Justification {
    /// From the `TextDocument.justification` token.
    pub fn from_token(token: &str) -> Self {
        match token {
            "center" => Justification::Center,
            "right" => Justification::Right,
            "justify_last_left" => Justification::JustifyLastLeft,
            "justify_last_center" => Justification::JustifyLastCenter,
            "justify_last_right" => Justification::JustifyLastRight,
            "justify_all" | "justify_last_full" => Justification::JustifyAll,
            _ => Justification::Left,
        }
    }

    /// Alignment of lines that are not justified (point text, last lines).
    fn simple(self) -> Justification {
        match self {
            Justification::JustifyLastCenter => Justification::Center,
            Justification::JustifyLastRight => Justification::Right,
            Justification::JustifyLastLeft | Justification::JustifyAll => Justification::Left,
            other => other,
        }
    }

    /// See [`TextLine::anchor`].
    fn growth(self) -> f64 {
        match self {
            _ if self.is_justify() => 0.5,
            Justification::Center => 0.5,
            Justification::Right => 1.0,
            _ => 0.0,
        }
    }

    fn is_justify(self) -> bool {
        matches!(
            self,
            Justification::JustifyLastLeft
                | Justification::JustifyLastCenter
                | Justification::JustifyLastRight
                | Justification::JustifyAll
        )
    }
}

/// How long the miter of a corner of a text stroke may be, in stroke widths,
/// before the corner is cut off (AE 26.2.1; found by comparing stroked text in
/// five fonts with limits from 1 to 20: 2.45 to 2.5 leave no corner out).
pub(crate) const MITER_LIMIT: f64 = 2.5;

/// Text stroke (AE-TXT-016). Glyph outlines are closed, so there are no caps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStroke {
    pub color: Rgba,
    /// Pixels, centred on the outline.
    pub width: f64,
    pub join: LineJoin,
    pub miter_limit: f64,
}

/// Fill and stroke of the text (one style per document until style runs land).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextPaint {
    /// `None` = no fill.
    pub fill: Option<Rgba>,
    /// `None` = no stroke.
    pub stroke: Option<TextStroke>,
    /// Per character: stroke drawn over the fill (AE-TXT-017).
    pub stroke_over_fill: bool,
    /// What an animator starts from.
    pub base: BasePaint,
}

/// A character's fill and stroke as AE has them for animators, also when one
/// is off: then it is transparent in the color it had, a stroke 0 px wide
/// (AE-TXT-062, 063).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BasePaint {
    pub fill: Rgba,
    pub stroke: TextStroke,
}

impl TextPaint {
    /// Neither fill nor stroke.
    pub const NONE: TextPaint = TextPaint {
        fill: None,
        stroke: None,
        stroke_over_fill: false,
        base: BasePaint {
            fill: [0.0; 4],
            stroke: TextStroke {
                color: [0.0; 4],
                width: 0.0,
                join: LineJoin::Miter,
                miter_limit: MITER_LIMIT,
            },
        },
    };
}

/// A glyph placed in layer space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionedGlyph {
    /// Glyph ID in the run's font.
    pub id: u32,
    /// Baseline origin, layer pixels (y down).
    pub x: f32,
    pub y: f32,
    /// Index into [`TextLayout::chars`].
    pub char_index: usize,
}

/// Glyphs sharing one font face, size and synthesis.
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphRun {
    /// Glyph-local transform in layer axes (before positioning).
    pub basis: Affine,
    pub paint: TextPaint,
    /// Font data (the same type as `vello::peniko::FontData`).
    pub font: FontData,
    /// Pixels per em of the outlines as drawn: [`Self::em`], times what AE
    /// makes of the font's units ([`outline_scale`]).
    pub font_size: f32,
    /// Pixels per em of the text: advances, metrics.
    pub em: f32,
    /// Variable font instance: normalized design coordinates as F2Dot14 bits.
    pub normalized_coords: Vec<i16>,
    /// Outline expansion per side in pixels as drawn (faux bold); the box
    /// grows by twice that ([`FAUX_BOLD_EM`]).
    pub embolden: f32,
    /// Shear angle in degrees (faux italic or synthesized oblique); positive leans right.
    pub skew_degrees: f32,
    pub glyphs: Vec<PositionedGlyph>,
}

/// How much larger than their font size AE draws `font`'s outlines (AE
/// 26.2.1): it keeps the size of a unit of PostScript outlines (`CFF `) in
/// 16.16 fixed point, 66/65536 for the usual 1/1000 em, so PingFang, Hiragino,
/// Source Han Sans and most `.otf` fonts are drawn 0.708 % larger than their
/// advances say. TrueType outlines are drawn at their size.
fn outline_scale(font: &FontData) -> f32 {
    use skrifa::raw::TableProvider as _;
    let Ok(font) = skrifa::FontRef::from_index(font.data.as_ref(), font.index) else {
        return 1.0;
    };
    if font.cff().is_err() {
        return 1.0;
    }
    font.head()
        .map_or(1.0, |head| fixed_unit_scale(head.units_per_em()))
}

/// One unit of `units_per_em` in 16.16 fixed point over its exact size.
fn fixed_unit_scale(units_per_em: u16) -> f32 {
    let units = f64::from(units_per_em.max(1));
    ((65536.0 / units).round() * units / 65536.0) as f32
}

/// A glyph's bounds at a run's size, `[x_min, y_min, x_max, y_max]` (y up).
type GlyphBox = Option<[f32; 4]>;

/// Glyph bounds by font instance and glyph id.
type GlyphBoxes = rustc_hash::FxHashMap<InstanceKey, rustc_hash::FxHashMap<u32, GlyphBox>>;

/// A run's font instance: its data, face, pixels per em and variation.
#[derive(PartialEq, Eq, Hash)]
struct InstanceKey {
    blob: u64,
    index: u32,
    size: u32,
    coords: Vec<i16>,
}

thread_local! {
    /// Glyph bounds by font instance and glyph ([`TextLayout::bounds`]).
    /// Working them out draws the glyph's outline: animated text, whose
    /// layout is new each frame, did that for every glyph each frame.
    static GLYPH_BOXES: std::cell::RefCell<(usize, GlyphBoxes)> = Default::default();
}

/// Glyph bounds [`GLYPH_BOXES`] keeps before it starts over.
const GLYPH_BOXES_LIMIT: usize = 1 << 16;

/// How far the stroke of `paint` reaches past the outline.
fn stroke_reach(paint: &TextPaint) -> f64 {
    paint.stroke.map_or(0.0, |s| {
        let k = match s.join {
            LineJoin::Miter => s.miter_limit.max(1.0),
            _ => 1.0,
        };
        s.width.max(0.0) / 2.0 * k
    })
}

/// The bounds of each glyph of `run`, in order (`None`: its font does not
/// parse).
fn glyph_boxes(run: &GlyphRun) -> Option<Vec<GlyphBox>> {
    GLYPH_BOXES.with(|cache| {
        let mut cache = cache.borrow_mut();
        let (len, by_instance) = &mut *cache;
        if *len >= GLYPH_BOXES_LIMIT {
            by_instance.clear();
            *len = 0;
        }
        let known = by_instance
            .entry(InstanceKey {
                blob: run.font.data.id(),
                index: run.font.index,
                size: run.font_size.to_bits(),
                coords: run.normalized_coords.clone(),
            })
            .or_default();
        let missing: Vec<u32> = run
            .glyphs
            .iter()
            .map(|g| g.id)
            .filter(|id| !known.contains_key(id))
            .collect();
        if !missing.is_empty() {
            let font = skrifa::FontRef::from_index(run.font.data.as_ref(), run.font.index).ok()?;
            let coords: Vec<NormalizedCoord> = run
                .normalized_coords
                .iter()
                .map(|b| NormalizedCoord::from_bits(*b))
                .collect();
            let metrics = font.glyph_metrics(Size::new(run.font_size), LocationRef::new(&coords));
            for id in missing {
                known.entry(id).or_insert_with(|| {
                    *len += 1;
                    metrics
                        .bounds(GlyphId::new(id))
                        .map(|b| [b.x_min, b.y_min, b.x_max, b.y_max])
                });
            }
        }
        Some(run.glyphs.iter().map(|g| known[&g.id]).collect())
    })
}

/// What a character is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CharKind {
    /// Has glyphs.
    Glyph,
    /// Space or other whitespace: advance, no outline.
    Space,
    /// Paragraph break or soft return: no glyph.
    LineBreak,
}

/// One animatable "character" (a shaped cluster ≈ grapheme, AE-TXT-012).
#[derive(Clone, Debug, PartialEq)]
pub struct TextChar {
    pub right_to_left: bool,
    /// Height of a tate-chu-yoko cell containing this horizontal character.
    pub combined_em: Option<f64>,
    pub paint: TextPaint,
    /// Char indices (Unicode scalar values) into `TextDocument.text`.
    pub source: Range<usize>,
    /// Index into [`TextLayout::lines`].
    pub line: usize,
    /// Word index (words are separated by whitespace and line breaks).
    pub word: usize,
    /// The start of the advance on the baseline, in layer pixels.
    pub origin: Point,
    /// Advance to the next character, including tracking, in layer pixels.
    pub advance: f64,
    /// The tracking in `advance`.
    pub tracking: f64,
    /// How far the font's kerning with the next character moves that one, in
    /// `advance`: worked out for animated text and text on a path.
    pub kern: f64,
    /// Half the font size and half the height of the font's capitals, at the
    /// vertical scale: AE's unit of Grouping Alignment up and down.
    pub rise: f64,
    pub kind: CharKind,
}

/// One composed line.
#[derive(Clone, Debug, PartialEq)]
pub struct TextLine {
    /// Baseline y for a row, or centre x for a column, in layer pixels.
    pub baseline: f64,
    /// Start along the line after alignment (x for a row, y for a column).
    pub x: f64,
    /// Inline extent, excluding trailing spaces and trailing tracking.
    pub width: f64,
    /// Ascent and descent of the line's fonts in pixels (positive).
    pub ascent: f64,
    pub descent: f64,
    /// Range in [`TextLayout::chars`].
    pub chars: Range<usize>,
    /// The part of its growth that goes towards its start: 0 for lines aligned
    /// left (top), 0.5 centred and in justified paragraphs, 1 right (bottom).
    pub anchor: f64,
    /// Its leading, and how far the em boxes of its letters go above its
    /// baseline (Top-to-Top Leading).
    pub(crate) leading: f64,
    pub(crate) em_top: f64,
}

/// The result of laying out a text document: everything needed to draw it, to
/// animate it per character and to answer `sourceRectAtTime`.
#[derive(Clone, Debug, PartialEq)]
pub struct TextLayout {
    pub orientation: bae_model::LineOrientation,
    pub runs: Vec<GlyphRun>,
    pub lines: Vec<TextLine>,
    pub chars: Vec<TextChar>,
    /// Per-character drawing state, empty for plain text.
    pub styles: Vec<crate::animator::CharacterStyle>,
    pub paint: TextPaint,
    /// Paragraph text box (layer pixels); `None` for point text.
    pub box_rect: Option<Rect>,
    /// How the document's font resolved; [`FontMatch::Missing`] means a
    /// substitute was used (AE-TXT-083).
    pub font: FontMatch,
    /// Paragraph text that did not fit in the box (AE-TXT-004).
    pub overset: bool,
    /// The layer's More Options > Fill & Stroke.
    pub fill_and_stroke: FillAndStroke,
    /// The layer's More Options > Inter-Character Blending.
    pub blend: bae_vector::BlendMode,
    /// Which characters are bold or slanted without a font for it: their own
    /// has no glyph for them, and the one that does is neither.
    pub(crate) faux: Vec<Faux>,
}

/// Characters of the document and the faux styles they are drawn with though
/// their style does not say so.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Faux {
    pub source: Range<usize>,
    pub bold: bool,
    pub italic: bool,
}

impl TextLayout {
    /// About how much memory it takes.
    pub fn bytes(&self) -> u64 {
        let glyphs = |run: &GlyphRun| std::mem::size_of_val(run.glyphs.as_slice());
        (std::mem::size_of_val(self.chars.as_slice())
            + std::mem::size_of_val(self.styles.as_slice())
            + self.runs.iter().map(glyphs).sum::<usize>()) as u64
    }

    /// An empty layout (no glyphs).
    pub fn empty(paint: TextPaint) -> Self {
        Self {
            orientation: bae_model::LineOrientation::Horizontal,
            runs: Vec::new(),
            lines: Vec::new(),
            chars: Vec::new(),
            styles: Vec::new(),
            paint,
            box_rect: None,
            font: FontMatch::Missing,
            overset: false,
            fill_and_stroke: FillAndStroke::PerCharacter,
            blend: bae_vector::BlendMode::Normal,
            faux: Vec::new(),
        }
    }

    /// Whether nothing is drawn.
    pub fn is_empty(&self) -> bool {
        self.runs.iter().all(|r| r.glyphs.is_empty())
    }

    /// Nearest insertion point in source-character coordinates, including RTL runs.
    pub fn cursor_at(&self, x: f64, y: f64) -> Option<usize> {
        let distance = |l: &TextLine| {
            let r = self.line_rect(l);
            if self.vertical() {
                (r.x0 - x).max(x - r.x1).max(0.)
            } else {
                (r.y0 - y).max(y - r.y1).max(0.)
            }
        };
        let line = self
            .lines
            .iter()
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))?;
        let chars = &self.chars[line.chars.clone()];
        chars
            .iter()
            .flat_map(|c| {
                let (left, right) = if c.right_to_left {
                    (c.source.end, c.source.start)
                } else {
                    (c.source.start, c.source.end)
                };
                let right = if c.kind == CharKind::LineBreak {
                    left
                } else {
                    right
                };
                [(false, left), (true, right)].map(|(end, index)| {
                    let [a, b] = self.caret_edge(c, end);
                    let dx = (a.x.min(b.x) - x).max(x - a.x.max(b.x)).max(0.);
                    let dy = (a.y.min(b.y) - y).max(y - a.y.max(b.y)).max(0.);
                    (dx * dx + dy * dy, index)
                })
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, i)| i)
            .or_else(|| {
                self.chars
                    .get(line.chars.start.checked_sub(1)?)
                    .map(|c| c.source.end)
            })
    }

    pub fn vertical(&self) -> bool {
        self.orientation == bae_model::LineOrientation::Vertical
    }

    /// Physical rectangle of a horizontal line or vertical column.
    pub fn line_rect(&self, line: &TextLine) -> Rect {
        if self.vertical() {
            Rect::new(
                line.baseline - line.descent,
                line.x,
                line.baseline + line.ascent,
                line.x + line.width,
            )
        } else {
            Rect::new(
                line.x,
                line.baseline - line.ascent,
                line.x + line.width,
                line.baseline + line.descent,
            )
        }
    }

    /// The two endpoints of a caret at the visual start or end of a cluster.
    pub fn caret_edge(&self, c: &TextChar, end: bool) -> [Point; 2] {
        let line = &self.lines[c.line];
        let offset = if end { c.advance } else { 0. };
        if let Some(em) = c.combined_em {
            let x = c.origin.x + offset;
            return [
                Point::new(x, c.origin.y - em / 2.),
                Point::new(x, c.origin.y + em / 2.),
            ];
        }
        if self.vertical() {
            let y = c.origin.y + offset;
            [
                Point::new(c.origin.x - line.descent, y),
                Point::new(c.origin.x + line.ascent, y),
            ]
        } else {
            let x = c.origin.x + offset;
            [
                Point::new(x, c.origin.y - line.ascent),
                Point::new(x, c.origin.y + line.descent),
            ]
        }
    }

    /// Ink bounds of all glyphs in layer space; `with_stroke` adds half the stroke
    /// width (times the miter limit for miter joins). `None` when nothing is drawn.
    pub fn bounds(&self, with_stroke: bool) -> Option<Rect> {
        self.ink_bounds(Affine::IDENTITY, |paint| match with_stroke {
            true => stroke_reach(paint),
            false => 0.0,
        })
    }

    /// The text without the glyphs that do not show in `within` once `matrix` places it; those
    /// of runs that `keep` says are all there.
    pub(crate) fn shown_in(
        &self,
        matrix: Affine,
        within: Rect,
        keep: impl Fn(&GlyphRun) -> bool,
    ) -> Self {
        let mut part = self.clone();
        for (run, whole) in part.runs.iter_mut().zip(&self.runs) {
            let boxes = (!keep(whole)).then(|| glyph_boxes(whole)).flatten();
            let Some(boxes) = boxes else { continue };
            let mut boxes = boxes.into_iter();
            run.glyphs.retain(|g| {
                let b = boxes.next().flatten();
                let ink = self.glyph_ink(whole, g, b, matrix, stroke_reach);
                // (A pixel more for its soft edge.)
                ink.is_none_or(|ink| ink.inflate(1.0, 1.0).overlaps(within))
            });
        }
        part
    }

    /// AE's `sourceRectAtTime` (AE-TXT-007): the glyphs' ink, each grown by its
    /// whole stroke width whatever the join and whether the stroke is over or
    /// under the fill (AE 26.2.1).
    pub fn source_rect(&self) -> Option<Rect> {
        self.placed_rect(Affine::IDENTITY)
    }

    /// [`Self::source_rect`] of the text placed by `matrix`: the bounds of the
    /// characters' placed boxes.
    pub fn placed_rect(&self, matrix: Affine) -> Option<Rect> {
        self.ink_bounds(matrix, |paint| {
            paint.stroke.map_or(0.0, |s| s.width.max(0.0))
        })
    }

    /// Where the outlines of character `index` start and end from left to
    /// right, from its origin.
    pub fn ink_span(&self, index: usize) -> Option<(f64, f64)> {
        self.runs
            .iter()
            .filter(|run| run.glyphs.iter().any(|g| g.char_index == index))
            .filter_map(|run| Some((run, glyph_boxes(run)?)))
            .flat_map(|(run, boxes)| {
                run.glyphs
                    .iter()
                    .zip(boxes)
                    .filter(|(g, _)| g.char_index == index)
                    .filter_map(|(g, b)| {
                        let b = b?.map(f64::from);
                        let r = Rect::new(b[0], -b[3], b[2], -b[1]);
                        let r = run.basis.transform_rect_bbox(r);
                        let x = f64::from(g.x) - self.chars[index].origin.x;
                        Some((x + r.x0, x + r.x1))
                    })
                    .collect::<Vec<_>>()
            })
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    }

    fn ink_bounds(&self, matrix: Affine, stroke: impl Fn(&TextPaint) -> f64) -> Option<Rect> {
        let mut out: Option<Rect> = None;
        for run in &self.runs {
            let Some(boxes) = glyph_boxes(run) else {
                continue;
            };
            for (g, b) in run.glyphs.iter().zip(boxes) {
                let Some(r) = self.glyph_ink(run, g, b, matrix, &stroke) else {
                    continue;
                };
                out = Some(out.map_or(r, |o| o.union(r)));
            }
        }
        out
    }

    /// Where `g` of `run`, its outline in `b`, has ink once `matrix` places the text, grown by
    /// what `stroke` says of its paint.
    fn glyph_ink(
        &self,
        run: &GlyphRun,
        g: &PositionedGlyph,
        b: GlyphBox,
        matrix: Affine,
        stroke: impl Fn(&TextPaint) -> f64,
    ) -> Option<Rect> {
        let [x_min, y_min, x_max, y_max] = b?;
        if x_min >= x_max && y_min >= y_max {
            return None;
        }
        let lean = (f64::from(run.skew_degrees).to_radians().tan()).abs();
        let grow = 2.0 * f64::from(run.embolden);
        let (x, y) = (f64::from(g.x), f64::from(g.y));
        // Font units are y up; layer space is y down.
        let top = f64::from(y_max);
        let bottom = f64::from(y_min);
        let r = Rect::new(
            f64::from(x_min) - lean * bottom.abs().max(0.0) - grow,
            -top - grow,
            f64::from(x_max) + lean * top.max(0.0) + grow,
            -bottom + grow,
        );
        let style = self.styles.get(g.char_index);
        let stroke = stroke(style.map_or(&run.paint, |s| &s.paint));
        // (The character's own scale does not widen its stroke.)
        let r = run.basis.transform_rect_bbox(r).inflate(stroke, stroke) + Vec2::new(x, y);
        let place = style.map_or(matrix, |s| matrix * s.transform);
        Some(place.transform_rect_bbox(r))
    }

    /// Hash of everything that affects the pixels.
    pub fn content_hash(&self) -> u64 {
        let mut h = FxHasher::default();
        self.orientation.hash(&mut h);
        self.fill_and_stroke.hash(&mut h);
        self.blend.hash(&mut h);
        for run in &self.runs {
            run.basis.as_coeffs().map(f64::to_bits).hash(&mut h);
            hash_paint(&run.paint, &mut h);
            run.font.data.id().hash(&mut h);
            run.font.index.hash(&mut h);
            run.font_size.to_bits().hash(&mut h);
            run.em.to_bits().hash(&mut h);
            run.embolden.to_bits().hash(&mut h);
            run.skew_degrees.to_bits().hash(&mut h);
            for c in &run.normalized_coords {
                c.hash(&mut h);
            }
            for g in &run.glyphs {
                g.id.hash(&mut h);
                g.x.to_bits().hash(&mut h);
                g.y.to_bits().hash(&mut h);
                g.char_index.hash(&mut h);
            }
        }
        for style in &self.styles {
            style.opacity.to_bits().hash(&mut h);
            style.transform.as_coeffs().map(f64::to_bits).hash(&mut h);
            if let Some(m) = style.matrix_3d {
                m.to_cols_array().map(f64::to_bits).hash(&mut h);
            }
            style.blur.map(f32::to_bits).hash(&mut h);
            hash_paint(&style.paint, &mut h);
        }
        h.finish()
    }

    /// The layout with only the glyphs of the characters `keep` takes.
    pub fn subset(&self, keep: impl Fn(usize) -> bool) -> TextLayout {
        let mut out = self.clone();
        for run in &mut out.runs {
            run.glyphs.retain(|g| keep(g.char_index));
        }
        out.runs.retain(|r| !r.glyphs.is_empty());
        out
    }

    /// The characters' Blur (Animate Text > Blur), per character; empty when
    /// none is blurred.
    pub fn blurs(&self) -> Vec<[f32; 2]> {
        if self.styles.iter().all(|s| s.blur == [0.0; 2]) {
            return Vec::new();
        }
        self.styles.iter().map(|s| s.blur).collect()
    }

    /// Per-character 3D: the layout as 3D planes, `(plane → layer space,
    /// what it draws)`: each character that leaves the layer's plane on its
    /// own (drawn untransformed, its matrix doing all of it), the others
    /// together in the layer's plane. `None` when every character stays in
    /// the layer's plane.
    pub fn planes_3d(&self) -> Option<Vec<(bae_anim::glam::DMat4, TextLayout)>> {
        let three_d = |i: usize| self.styles.get(i).and_then(|s| s.matrix_3d);
        if !(0..self.chars.len()).any(|i| three_d(i).is_some()) {
            return None;
        }
        let mut out = Vec::new();
        // The characters in the layer's plane, behind the others in stacking
        // order (depth sorts them anyway).
        let flat = self.subset(|i| three_d(i).is_none());
        if !flat.runs.is_empty() {
            out.push((bae_anim::glam::DMat4::IDENTITY, flat));
        }
        for index in 0..self.chars.len() {
            let Some(matrix) = three_d(index) else {
                continue;
            };
            let Some(alone) = self.characters(index..index + 1) else {
                continue;
            };
            let mut style = self.styles[index];
            style.transform = Affine::IDENTITY;
            style.matrix_3d = None;
            let size = [matrix.x_axis, matrix.y_axis].map(|a| a.truncate().length());
            style.blur = [0, 1].map(|i| crate::animator::blur_before(style.blur[i], size[i]));
            out.push((
                matrix,
                TextLayout {
                    styles: vec![style],
                    ..alone
                },
            ));
        }
        Some(out)
    }

    /// `which` of the characters, where they are, without their styles; `None` when they draw
    /// nothing.
    fn characters(&self, which: Range<usize>) -> Option<TextLayout> {
        let of_run = |run: &GlyphRun| {
            let here = run.glyphs.iter().filter(|g| which.contains(&g.char_index));
            let glyphs: Vec<_> = here
                .map(|g| PositionedGlyph {
                    char_index: g.char_index - which.start,
                    ..*g
                })
                .collect();
            (!glyphs.is_empty()).then(|| GlyphRun {
                glyphs,
                ..run.clone()
            })
        };
        let runs: Vec<GlyphRun> = self.runs.iter().filter_map(of_run).collect();
        (!runs.is_empty()).then(|| TextLayout {
            runs,
            chars: self.chars[which.clone()].to_vec(),
            ..TextLayout::empty(self.paint)
        })
    }
}

/// Characters that move together.
#[cfg(feature = "render")]
pub(crate) struct Moving {
    pub layout: TextLayout,
    pub opacity: f32,
    /// Where they are in each of the layouts.
    pub places: Vec<Affine>,
}

/// The characters of `layouts`, one text at several times, by how they move, in the order they
/// are drawn, and otherwise as in the first: as AE 26.2.1 blurs text. `None` when more than
/// their places changes that it can tell, or they are not drawn one over the other.
#[cfg(feature = "render")]
pub(crate) fn moving(layouts: &[&TextLayout]) -> Option<Vec<Moving>> {
    /// More are drawn as a whole.
    const MOST: usize = 512;
    let first = *layouts.first()?;
    let count = first.chars.len();
    let alike = |l: &&TextLayout| {
        l.runs == first.runs
            && l.styles.len() == count
            && l.styles.iter().all(|s| s.matrix_3d.is_none())
    };
    if first.fill_and_stroke != FillAndStroke::PerCharacter
        || first.blend != bae_vector::BlendMode::Normal
        || !layouts.iter().all(alike)
    {
        return None;
    }
    let places = |i: usize| layouts.iter().map(move |l| l.styles[i].transform);
    let mut out = Vec::new();
    let mut from = 0;
    while from < count {
        let mut to = from + 1;
        while to < count && places(to).eq(places(from)) {
            to += 1;
        }
        if let Some(alone) = first.characters(from..to) {
            if out.len() == MOST {
                return None;
            }
            let mut styles = first.styles[from..to].to_vec();
            for style in &mut styles {
                let [a, b, c, d, ..] = style.transform.as_coeffs();
                let size = [a.hypot(b), c.hypot(d)];
                style.blur = [0, 1].map(|i| crate::animator::blur_before(style.blur[i], size[i]));
                (style.transform, style.along) = (Affine::IDENTITY, 0.);
            }
            // (One that only fades is the same picture.)
            let opacity = match styles.as_mut_slice() {
                [one] => std::mem::replace(&mut one.opacity, 1.),
                _ => 1.,
            };
            out.push(Moving {
                layout: TextLayout { styles, ..alone },
                opacity,
                places: places(from).collect(),
            });
        }
        from = to;
    }
    Some(out)
}

/// Per source character (`chars` of them): variation settings moving its
/// font's axes by `offsets` (`(tag, offset per source character)`) from where
/// `layout` has them, within each axis's range. Characters without an offset,
/// and axes their font does not have, get none.
pub(crate) fn axis_targets(
    layout: &TextLayout,
    chars: usize,
    offsets: &[([u8; 4], Vec<f64>)],
) -> Vec<Vec<parley::FontVariation>> {
    let mut out = vec![Vec::new(); chars];
    let mut seen = vec![false; chars];
    for run in &layout.runs {
        let Ok(font) = skrifa::FontRef::from_index(run.font.data.as_ref(), run.font.index) else {
            continue;
        };
        let axes = font.axes();
        for g in &run.glyphs {
            for i in layout.chars[g.char_index].source.clone() {
                if i >= chars || std::mem::replace(&mut seen[i], true) {
                    continue;
                }
                for (tag, offs) in offsets {
                    let d = offs.get(i).copied().unwrap_or(0.0);
                    let Some(axis) = axes.iter().find(|a| a.tag().to_be_bytes() == *tag) else {
                        continue;
                    };
                    if d == 0.0 {
                        continue;
                    }
                    let n = run
                        .normalized_coords
                        .get(axis.index())
                        .map_or(NormalizedCoord::ZERO, |b| NormalizedCoord::from_bits(*b));
                    // The axis value the run has: its normalized coordinate
                    // mapped back (avar included), by bisection.
                    let skrifa_tag = axis.tag();
                    let (mut lo, mut hi) = (axis.min_value(), axis.max_value());
                    for _ in 0..24 {
                        let mid = (lo + hi) / 2.0;
                        let at = axes.location([(skrifa_tag, mid)]);
                        if at.coords().get(axis.index()).copied().unwrap_or_default() < n {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                    }
                    let value =
                        ((lo + hi) / 2.0 + d as f32).clamp(axis.min_value(), axis.max_value());
                    out[i].push(parley::FontVariation::new(
                        parley::setting::Tag::new(tag),
                        value,
                    ));
                }
            }
        }
    }
    out
}

/// The axis values of `face`, those of `moved` instead where it has them.
fn place_of(face: &FontFace, moved: &[parley::FontVariation]) -> Vec<parley::FontVariation> {
    let own = face.instance.iter().flat_map(|i| &i.variation);
    let mut out: Vec<_> = own
        .map(|(tag, value)| parley::FontVariation::new(parley::setting::Tag::new(tag), *value))
        .collect();
    for m in moved {
        match out.iter_mut().find(|v| v.tag == m.tag) {
            Some(v) => v.value = m.value,
            None => out.push(*m),
        }
    }
    out
}

fn hash_paint(p: &TextPaint, h: &mut FxHasher) {
    p.fill.map(|c| c.map(f32::to_bits)).hash(h);
    if let Some(s) = p.stroke {
        s.color.map(f32::to_bits).hash(h);
        s.width.to_bits().hash(h);
        s.join.hash(h);
        s.miter_limit.to_bits().hash(h);
    }
    p.stroke_over_fill.hash(h);
}

/// What [`keep_room`] puts a text's replaced characters by.
pub(crate) struct Rooms<'a> {
    pub doc: &'a TextDocument,
    /// The text before, and the same without kerning.
    pub original: &'a TextLayout,
    pub unkerned: &'a TextLayout,
    /// The text with the replacements that were placed first, where others
    /// replaced those.
    pub first: Option<&'a TextLayout>,
    /// How each replaced character sits, by its place in the document.
    pub how: &'a [Option<CharacterAlignment>],
    /// Those that need no room.
    pub blank: &'a [bool],
}

/// Puts the characters of `layout`, the original with some of them replaced
/// and without kerning, where AE 26.2.1 has them (AE-TXT-066): each in the
/// room the original's had, so the others stay in place, unless it takes its
/// own room. Then the line grows from where its paragraph's alignment holds
/// it, and its drawn end stays, not its last character's advance. Kerning
/// stays the original's. A line's only character always starts where the
/// original's did.
pub(crate) fn keep_room(layout: &mut TextLayout, rooms: &Rooms<'_>) {
    let Rooms {
        doc,
        original,
        unkerned,
        first,
        how,
        blank,
    } = *rooms;
    let same = |a: &TextLayout| {
        a.chars.len() == original.chars.len()
            && a.chars
                .iter()
                .zip(&original.chars)
                .all(|(a, b)| a.source == b.source)
    };
    let own_room = Some(CharacterAlignment::AdjustKerning);
    if !same(layout) || !same(unkerned) || first.is_some_and(|f| !same(f)) {
        // A ligature came or went: as shaped.
        return;
    }
    let vertical = original.vertical();
    let along = |p: Point| if vertical { p.y } else { p.x };
    let way = |v: f64| {
        if vertical {
            Vec2::new(0.0, v)
        } else {
            Vec2::new(v, 0.0)
        }
    };
    let of = |c: &TextChar| {
        how.get(c.source.clone())
            .into_iter()
            .flatten()
            .find_map(|h| *h)
    };
    // The room each character needs, and what the original's leaves of its own.
    let placed = first.unwrap_or(layout);
    let needs: Vec<f64> = placed
        .chars
        .iter()
        .map(|c| match blank.get(c.source.start) {
            Some(true) => 0.0,
            _ => c.advance,
        })
        .collect();
    let spare: Vec<f64> = unkerned
        .chars
        .iter()
        .zip(&needs)
        .map(|(c, needs)| c.advance - needs)
        .collect();
    let grows = |i: usize| {
        if of(&original.chars[i]) == own_room {
            -spare[i]
        } else {
            0.0
        }
    };
    // Where each room starts, and how far its character's glyphs move.
    let mut starts = vec![Point::ZERO; layout.chars.len()];
    let mut moves = vec![Vec2::ZERO; layout.chars.len()];
    let mut lines = original.lines.clone();
    for line in &mut lines {
        let mut order: Vec<usize> = line.chars.clone().collect();
        order.sort_by(|a, b| {
            along(original.chars[*a].origin).total_cmp(&along(original.chars[*b].origin))
        });
        let mut glyphs = order
            .iter()
            .copied()
            .filter(|i| original.chars[*i].kind == CharKind::Glyph);
        let last = glyphs.next_back();
        let alone = glyphs.next().is_none();
        // What the line gains, and how much of it goes before its start.
        let mut gain: f64 = order.iter().map(|i| grows(*i)).sum();
        let paragraph = line.chars.start;
        let paragraph = original.chars.get(paragraph).map_or(0, |c| c.source.start);
        let justification = Justification::from_token(&doc.paragraph_at(paragraph).justification);
        let before = match justification.simple() {
            Justification::Center => 0.5,
            Justification::Right => 1.0,
            _ => 0.0,
        };
        line.width += gain;
        if let Some(i) = last.filter(|i| of(&original.chars[*i]) == own_room && !vertical) {
            // From the drawn end of the character to the end of its advance.
            let rest = |l: &TextLayout| Some(l.chars[i].advance - l.ink_span(i)?.1);
            if let (Some(old), Some(new)) = (rest(unkerned), rest(placed)) {
                gain += old - new;
            }
        }
        let mut shift = -gain * before;
        line.x += shift;
        for i in order {
            let old = &original.chars[i];
            let inside = match of(old) {
                _ if alone => 0.0,
                Some(CharacterAlignment::Center) => spare[i] / 2.0,
                Some(CharacterAlignment::End) => spare[i],
                _ => 0.0,
            };
            starts[i] = old.origin + way(shift);
            moves[i] = starts[i] + way(inside) - layout.chars[i].origin;
            shift += grows(i);
        }
    }
    for g in layout.runs.iter_mut().flat_map(|r| &mut r.glyphs) {
        let v = moves[g.char_index];
        g.x += v.x as f32;
        g.y += v.y as f32;
    }
    for (i, (c, old)) in layout.chars.iter_mut().zip(&original.chars).enumerate() {
        c.origin = starts[i];
        // It turns about the middle of the original's (AE).
        c.advance = old.advance;
        c.line = old.line;
        c.word = old.word;
        c.kind = old.kind;
    }
    layout.lines = lines;
    layout.overset = original.overset;
}

/// The paint of a document (AE-TXT-015..017).
pub fn document_paint(doc: &TextStyle) -> TextPaint {
    let off = |[r, g, b, _]: [f64; 4]| [r, g, b, 0.0];
    let base = BasePaint {
        fill: paint_color(doc.fill_color),
        stroke: TextStroke {
            color: paint_color(
                doc.stroke_color
                    .unwrap_or_else(|| off(doc.stroke_off_color.unwrap_or_default())),
            ),
            width: doc.stroke_color.map_or(0.0, |_| doc.stroke_width),
            join: match doc.line_join {
                TextJoin::Miter => LineJoin::Miter,
                TextJoin::Round => LineJoin::Round,
                TextJoin::Bevel => LineJoin::Bevel,
            },
            miter_limit: MITER_LIMIT,
        },
    };
    TextPaint {
        // Transparent: no fill (AE's applyFill off).
        fill: (doc.fill_color[3] > 0.0).then_some(base.fill),
        stroke: (doc.stroke_color.is_some() && doc.stroke_width > 0.0).then_some(base.stroke),
        stroke_over_fill: doc.stroke_over_fill,
        base,
    }
}

/// The text parley lays out, with a map back to the document's characters.
struct DisplayText {
    text: String,
    /// For every char of `text`: (byte offset in `text`, char index in the document).
    map: Vec<(usize, usize)>,
    /// Byte ranges of `text` drawn as smaller capitals.
    small: Vec<Range<usize>>,
}

impl DisplayText {
    /// Normalises breaks (CR, LF, CRLF → paragraph break `\n`; ETX → line
    /// separator) and applies All Caps, and Small Caps where the font (`own`)
    /// has none of its own.
    fn new(
        doc: &TextDocument,
        source: &str,
        start: usize,
        mut own: impl FnMut(&str) -> OwnGlyphs,
    ) -> Self {
        let mut text = String::with_capacity(source.len());
        let mut map = Vec::with_capacity(source.len());
        let mut small: Vec<Range<usize>> = Vec::new();
        let chars: Vec<char> = source.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            let mut push = |ch: char, text: &mut String| {
                map.push((text.len(), start + i));
                text.push(ch);
            };
            match c {
                '\r' if chars.get(i + 1) == Some(&'\n') => {
                    push('\n', &mut text);
                    i += 1;
                    // The LF is part of the same break.
                }
                '\r' | '\n' => push('\n', &mut text),
                '\u{3}' => push('\u{2028}', &mut text),
                // Hindi Digits: Arabic-Indic digits for 0-9, in a font that has
                // them (AE leaves those of Helvetica).
                '0'..='9'
                    if doc.style_at(start + i).hindi_digits
                        && own(&doc.style_at(start + i).font).hindi_digits =>
                {
                    let digit = char::from_u32(0x0660 + c as u32 - '0' as u32);
                    push(digit.unwrap_or(c), &mut text);
                }
                '0'..='9'
                    if doc.style_at(start + i).digit_set == bae_model::DigitSet::Farsi
                        && own(&doc.style_at(start + i).font).farsi_digits =>
                {
                    let digit = char::from_u32(0x06f0 + c as u32 - '0' as u32);
                    push(digit.unwrap_or(c), &mut text);
                }
                _ if doc.style_at(start + i).all_caps => {
                    for u in c.to_uppercase() {
                        push(u, &mut text);
                    }
                }
                _ if c.is_lowercase()
                    && doc.style_at(start + i).small_caps
                    && !own(&doc.style_at(start + i).font).small_caps =>
                {
                    let from = text.len();
                    for u in c.to_uppercase() {
                        push(u, &mut text);
                    }
                    match small.last_mut().filter(|r| r.end == from) {
                        Some(last) => last.end = text.len(),
                        None => small.push(from..text.len()),
                    }
                }
                _ => push(c, &mut text),
            }
            i += 1;
        }
        Self { text, map, small }
    }

    /// The size of the character at `byte` as a part of its style's.
    fn size_at(&self, byte: usize) -> f64 {
        let i = self.small.partition_point(|r| r.end <= byte);
        match self.small.get(i).is_some_and(|r| r.start <= byte) {
            true => SMALL_CAPS_SIZE,
            false => 1.0,
        }
    }

    /// Document char index of the display byte offset `byte`.
    fn source_at(&self, byte: usize) -> usize {
        match self.map.binary_search_by_key(&byte, |(b, _)| *b) {
            Ok(i) => self.map[i].1,
            Err(0) => 0,
            Err(i) => self.map[i - 1].1,
        }
    }

    /// Document char range of a display byte range.
    fn source_range(&self, bytes: Range<usize>, doc_len: usize) -> Range<usize> {
        if bytes.is_empty() {
            let s = self.source_at(bytes.start);
            return s..s;
        }
        let start = self.source_at(bytes.start);
        // The first display char at or after the end belongs to the next source char.
        let end = match self.map.binary_search_by_key(&bytes.end, |(b, _)| *b) {
            Ok(i) => self.map[i].1,
            Err(i) if i < self.map.len() => self.map[i].1,
            Err(_) => doc_len,
        };
        start..end.max(start + 1).min(doc_len.max(start + 1))
    }
}

/// Representative upright, sideways, punctuation and combined glyphs for the
/// background warm-up of the compositor and the editor's font collections.
pub fn vertical_warmup_document() -> TextDocument {
    let mut doc = TextDocument::new("文、A12", "Arial", 16.);
    doc.line_orientation = bae_model::LineOrientation::Vertical;
    doc.edit_styles(3..5, |s| {
        s.baseline_direction = bae_model::BaselineDirection::TateChuYoko
    });
    doc
}

/// Lays out `doc` in layer space.
pub fn layout_text(fonts: &mut FontSystem, doc: &TextDocument) -> TextLayout {
    shape_text(fonts, doc, false)
}

pub(crate) fn shape_text(
    fonts: &mut FontSystem,
    doc: &TextDocument,
    individual_chars: bool,
) -> TextLayout {
    shape_text_varied(fonts, doc, individual_chars, &[])
}

/// [`shape_text`] with font variation settings per source character (an
/// empty list leaves the character's instance as its face makes it).
pub(crate) fn shape_text_varied(
    fonts: &mut FontSystem,
    doc: &TextDocument,
    individual_chars: bool,
    variations: &[Vec<parley::FontVariation>],
) -> TextLayout {
    let out = shape_as_styled(fonts, doc, individual_chars, variations);
    if out.faux.is_empty() {
        return out;
    }
    // A Chinese character in Arial Bold: as if it were set in the font that has
    // it with Faux Bold, which is how After Effects is told of it.
    let mut doc = doc.clone();
    for faux in &out.faux {
        doc.edit_styles(faux.source.clone(), |style| {
            style.faux_bold |= faux.bold;
            style.faux_italic |= faux.italic;
        });
    }
    TextLayout {
        faux: out.faux,
        ..shape_as_styled(fonts, &doc, individual_chars, variations)
    }
}

fn shape_as_styled(
    fonts: &mut FontSystem,
    doc: &TextDocument,
    individual_chars: bool,
    variations: &[Vec<parley::FontVariation>],
) -> TextLayout {
    let mut out = TextLayout::empty(document_paint(&doc.style));
    out.orientation = doc.line_orientation;
    out.box_rect = box_rect(doc);
    out.font = fonts.resolve(&doc.style.font);
    if doc.text.is_empty() {
        return out;
    }
    let mut from = 0;
    let mut start = 0;
    for end in doc
        .text
        .char_indices()
        .filter_map(|(i, c)| match c {
            '\n' => Some(i + 1),
            '\r' if !doc.text[i + 1..].starts_with('\n') => Some(i + 1),
            _ => None,
        })
        .chain(std::iter::once(doc.text.len()))
    {
        let source = &doc.text[from..end];
        let display = DisplayText::new(doc, source, start, |font| fonts.own_glyphs(font));
        let count = source.chars().count();
        shape_paragraph(
            fonts,
            doc,
            &display,
            start..start + count,
            individual_chars,
            variations,
            &mut out,
        );
        if out.overset {
            break;
        }
        start += count;
        from = end;
    }
    if out.vertical() {
        vertical::compose(&mut out, doc);
    } else {
        align_in_box(&mut out, &doc.text_box);
    }
    out
}

fn size(style: &TextStyle) -> f64 {
    style.font_size.clamp(0.1, 1296.)
        * if style.baseline_option == BaselineOption::Normal {
            1.
        } else {
            SCRIPT_SIZE
        }
}

/// Horizontal scale as a factor.
fn h_scale(style: &TextStyle) -> f64 {
    (style.horizontal_scale / 100.).clamp(0.01, 100.)
}

/// The glyph basis of a run shaped at `h_scale` × the size: back to the
/// vertical scale.
fn scale_basis(style: &TextStyle) -> Affine {
    let v = (style.vertical_scale / 100.).clamp(0.01, 100.);
    Affine::scale_non_uniform(1., v / h_scale(style))
}

/// What tracking adds after a character.
fn tracking(style: &TextStyle) -> f64 {
    size(style) * style.tracking / 1000. * h_scale(style)
}

/// Kerning set by hand, which comes after a character as tracking does.
fn kerning(style: &TextStyle) -> f64 {
    size(style) * style.kerning / 1000. * h_scale(style)
}

/// [`tracking`], [`kerning`] and what faux bold adds to the character itself.
fn spacing(style: &TextStyle) -> f64 {
    let bold = f64::from(style.faux_bold) * FAUX_BOLD_EM;
    tracking(style) + kerning(style) + size(style) * h_scale(style) * bold
}

/// The font's own kerning between character `at` of `doc` and the next, in 1/1000
/// em: what is there while it is not set by hand.
pub fn pair_kerning(fonts: &mut FontSystem, doc: &TextDocument, at: usize) -> f64 {
    let pair: String = doc.text.chars().skip(at).take(2).collect();
    if pair.chars().count() < 2 || pair.contains(['\n', '\r']) {
        return 0.;
    }
    let first = pair.chars().take(1).collect();
    let mut advance = |text| {
        let doc = TextDocument::new(text, doc.style_at(at).font.clone(), 1000.);
        let layout = layout_text(fonts, &doc);
        layout.chars.first().map_or(0., |c| c.advance)
    };
    (advance(pair) - advance(first)).round()
}

/// What the font kerns the last letter of `line` with the end of its
/// paragraph: as with a space.
fn line_end<B: parley::Brush>(
    known: &mut FxHashMap<u64, f64>,
    line: &parley::Line<'_, B>,
    doc: &TextDocument,
    display: &DisplayText,
) -> f64 {
    let bytes = line.text_range();
    let is_end = |c: char| matches!(c, '\n' | '\r' | '\u{3}');
    let text = &display.text[bytes.clone()];
    let letters = text.trim_end_matches(is_end);
    let Some((at, c)) = letters.char_indices().next_back() else {
        return 0.;
    };
    let (at, whole) = (bytes.start + at, bytes.end == display.text.len());
    let style = doc.style_at(display.source_at(at));
    if !(whole || letters.len() < text.len())
        || style.auto_kern != bae_model::AutoKern::Metrics
        || style.kerning != 0.
    {
        return 0.;
    }
    let mut runs = line.runs();
    let Some(run) = runs.find(|run| !run.is_rtl() && run.text_range().contains(&at)) else {
        return 0.;
    };
    let coords = run.normalized_coords().iter().map(|c| c.to_bits());
    let coords: Vec<_> = coords.map(NormalizedCoord::from_bits).collect();
    let font = run.font();
    let mut key = FxHasher::default();
    (font.data.id(), font.index, c).hash(&mut key);
    coords.iter().for_each(|c| c.to_bits().hash(&mut key));
    if known.len() > 4096 {
        known.clear();
    }
    let kerned = known.entry(key.finish());
    let kerned = kerned.or_insert_with(|| proportional::before_space(font, &coords, c));
    *kerned * f64::from(run.font_size())
}

/// How a justified line without spaces fills its box (AE).
struct Filling {
    /// How much farther each character is from the next.
    each: f64,
    gaps: usize,
    /// Where the last one begins in the display text.
    last: usize,
}

/// The [`Filling`] of `line` with `left` more room.
fn filling<B: parley::Brush>(line: &parley::Line<'_, B>, text: &str, left: f64) -> Option<Filling> {
    let bytes = line.text_range();
    let end = bytes.start + text[bytes.clone()].trim_end().len();
    if left <= 0. || text[bytes.start..end].contains(char::is_whitespace) {
        return None;
    }
    let mut starts = Vec::new();
    for run in line.runs() {
        if run.is_rtl() {
            return None;
        }
        starts.extend(run.clusters().map(|c| c.text_range().start));
    }
    starts.retain(|at| *at < end);
    let gaps = starts.len().checked_sub(1).filter(|gaps| *gaps > 0)?;
    Some(Filling {
        each: left / gaps as f64,
        gaps,
        last: starts[gaps],
    })
}

/// The box `b` without the room its text leaves at each edge; less than none
/// lets the text out of it (AE).
fn within(b: Rect, settings: &bae_model::TextBox) -> Rect {
    let inset = |length: f64| settings.inset.min((length - 1.).max(0.) / 2.);
    let (x, y) = (inset(b.width()), inset(b.height()));
    Rect::new(b.x0 + x, b.y0 + y, b.x1 - x, b.y1 - y)
}

/// How far below the top of its box the letters of `run`, `nominal_size` high
/// (glyph scaling changes only the ink around the baseline), have the first
/// baseline, on a line with this leading. As AE 26.2.1 has it
/// (`tests/ae/layouts.json`).
fn first_baseline(
    first: bae_model::FirstBaseline,
    run: &parley::layout::Run<'_, impl parley::Brush>,
    nominal_size: f64,
    leading: f64,
) -> Option<f64> {
    use bae_model::FirstBaseline as First;
    use skrifa::raw::TableProvider;
    let em_box = || Some((nominal_size + letter_height(run, 'H', nominal_size)?) / 2.);
    // A height in the font's tables, in its units.
    let table = |height: fn(&skrifa::FontRef<'_>) -> Option<i16>| {
        let data = run.font();
        let font = skrifa::FontRef::from_index(data.data.as_ref(), data.index).ok()?;
        let units = f64::from(font.head().ok()?.units_per_em());
        Some(f64::from(height(&font)?) / units * nominal_size)
    };
    match first {
        First::Minimum => Some(0.),
        First::Ascent => letter_height(run, 'd', nominal_size),
        First::CapHeight => letter_height(run, 'H', nominal_size),
        First::XHeight => letter_height(run, 'x', nominal_size),
        First::Leading => Some(leading),
        First::EmBox => em_box(),
        First::MinimumAsian => Some(em_box()? - nominal_size),
        First::Legacy => table(|f| Some(f.head().ok()?.y_max())),
        First::TypoAscent => table(|f| Some(f.os2().ok()?.s_typo_ascender())),
    }
}

/// Puts the lines of a box, laid out from its top, where it has them when
/// there is room left (AE leaves them when some do not fit).
fn align_in_box(out: &mut TextLayout, settings: &bae_model::TextBox) {
    use bae_model::BoxAlign;
    /// What AE leaves below the last baseline.
    const LEFT: f64 = 0.05;
    let Some(b) = out.box_rect.filter(|_| !out.overset) else {
        return;
    };
    let count = out.lines.len();
    let Some(last) = out.lines.last() else {
        return;
    };
    let room = within(b, settings).y1 - last.baseline;
    if room <= 0. || settings.align == BoxAlign::Top {
        return;
    }
    let shift = |line: usize| match settings.align {
        BoxAlign::Center => room / 2.,
        BoxAlign::Bottom => room - LEFT,
        BoxAlign::Justify if count > 1 => (room - LEFT) * line as f64 / (count - 1) as f64,
        BoxAlign::Top | BoxAlign::Justify => 0.,
    };
    for run in &mut out.runs {
        for g in &mut run.glyphs {
            g.y += shift(out.chars[g.char_index].line) as f32;
        }
    }
    for c in &mut out.chars {
        c.origin.y += shift(c.line);
    }
    for (i, line) in out.lines.iter_mut().enumerate() {
        line.baseline += shift(i);
    }
}

/// The height of `letter` in the font of `run` at `nominal_size`; the font's
/// ascent when it has no such letter.
fn letter_height(
    run: &parley::layout::Run<'_, impl parley::Brush>,
    letter: char,
    nominal_size: f64,
) -> Option<f64> {
    let data = run.font();
    let font = skrifa::FontRef::from_index(data.data.as_ref(), data.index).ok()?;
    let coords: Vec<_> = run
        .normalized_coords()
        .iter()
        .map(|c| NormalizedCoord::from_bits(c.to_bits()))
        .collect();
    let location = LocationRef::new(&coords);
    let size = Size::new(nominal_size as f32);
    let height = font
        .charmap()
        .map(letter)
        .and_then(|id| font.glyph_metrics(size, location).bounds(id))
        .map_or_else(
            || font.metrics(size, location).ascent,
            |bounds| bounds.y_max,
        );
    Some(f64::from(height))
}

/// A character spaced on its own. With Tsume AE takes that much of the space on
/// both sides of its outline off its advance, and moves it back by the part on
/// its left; after a gap kerned by hand it has its whole width
/// ([`proportional`]).
struct Tight {
    /// Its bytes in the display text.
    at: Range<usize>,
    /// Its letter spacing, with that, and the pair kerning and proportional
    /// metrics that are lost when characters are spaced one by one.
    spacing: f32,
    back: f64,
    /// Optical kerning with the next character, part of its spacing.
    optical: f64,
}

/// Whether what comes after a character of `style` is kerned by the outlines.
fn is_optical(style: &TextStyle) -> bool {
    style.auto_kern == bae_model::AutoKern::Optical && style.kerning == 0.
}

/// Optical kerning of the characters of a line, by where they begin in the display text.
fn optically_kerned<B: parley::Brush>(
    layout: &parley::Layout<B>,
    doc: &TextDocument,
    display: &DisplayText,
    known: &mut optical::Optical,
) -> FxHashMap<usize, f64> {
    let mut kerned = FxHashMap::default();
    let style = |at: usize| doc.style_at(display.source_at(at));
    let mut styles = std::iter::once(&doc.style).chain(doc.runs.iter().map(|r| &r.style));
    if !styles.any(is_optical) {
        return kerned;
    }
    for line in layout.lines() {
        // The character before, if the two are set side by side.
        let mut before: Option<(usize, u32, char, f64, FontData, Vec<NormalizedCoord>)> = None;
        for run in line.runs() {
            let coords = run.normalized_coords().iter().map(|c| c.to_bits());
            let coords: Vec<_> = coords.map(NormalizedCoord::from_bits).collect();
            for cluster in run.clusters() {
                let at = cluster.text_range().start;
                let mut glyphs = cluster.glyphs();
                let c = display.text[cluster.text_range()].chars().next();
                let seen = c.filter(|c| !c.is_whitespace() && !run.is_rtl());
                let (Some(c), Some(glyph), None) = (seen, glyphs.next(), glyphs.next()) else {
                    before = None;
                    continue;
                };
                // (Superscripts and subscripts count as large as the others.)
                let em = style(at).font_size * h_scale(style(at)) * display.size_at(at);
                let letter = |font, coords, glyph, c, em| optical::Letter {
                    font,
                    coords,
                    glyph,
                    c,
                    em,
                };
                if let Some((first, id, c0, em0, font0, coords0)) = &before
                    && is_optical(style(*first))
                {
                    let a = letter(font0, coords0, *id, *c0, *em0);
                    let b = letter(run.font(), &coords, glyph.id, c, em);
                    let kerning = known.kerning(&a, &b) * em0;
                    if kerning != 0. {
                        kerned.insert(*first, kerning);
                    }
                }
                before = Some((at, glyph.id, c, em, run.font().clone(), coords.clone()));
            }
        }
    }
    kerned
}

fn tightened<B: parley::Brush>(
    layout: &parley::Layout<B>,
    doc: &TextDocument,
    display: &DisplayText,
    vertical: bool,
    optical: &mut optical::Optical,
) -> Vec<Tight> {
    let mut tight = Vec::new();
    let kerned = match vertical {
        true => FxHashMap::default(),
        false => optically_kerned(layout, doc, display, optical),
    };
    let runs = layout
        .lines()
        .flat_map(|line| line.runs().collect::<Vec<_>>());
    // Characters that join are shaped together, and stay as they are.
    for run in runs.filter(|run| !run.is_rtl()) {
        let data = run.font();
        let Ok(font) = skrifa::FontRef::from_index(data.data.as_ref(), data.index) else {
            continue;
        };
        let coords: Vec<_> = run
            .normalized_coords()
            .iter()
            .map(|c| NormalizedCoord::from_bits(c.to_bits()))
            .collect();
        let size = run.font_size();
        let metrics = font.glyph_metrics(Size::new(size), LocationRef::new(&coords));
        let mut proportions = None;
        for cluster in run.clusters() {
            let at = cluster.text_range();
            let source = display.source_at(at.start);
            let tsume = doc.style_at(source).tsume.max(0.) / 100.;
            // An upright character of a column loses what is above and below it.
            let upright = |c| vertical && vertical::vertical_forms(c);
            let whole = !vertical && proportional::is_whole(doc, source);
            let whole = whole.then(|| {
                let of = || proportional::Proportional::of(data, &coords, false);
                let font = proportions.get_or_insert_with(of).as_ref()?;
                let text = display.text[at.clone()].chars().map(|c| (c, 0));
                let changes = font.changes(&text.collect::<Vec<_>>(), |_| true);
                let less: f64 = changes.iter().map(|(_, c)| c.less).sum();
                (less != 0.).then_some(less * f64::from(size))
            });
            let whole = whole.flatten();
            let optical = kerned.get(&at.start).copied().unwrap_or(0.);
            let as_it_is = tsume <= 0. && whole.is_none() && optical == 0.;
            if as_it_is || display.text[at.clone()].chars().any(upright) {
                continue;
            }
            let mut glyphs = cluster.glyphs();
            let (Some(glyph), None) = (glyphs.next(), glyphs.next()) else {
                continue;
            };
            let id = GlyphId::new(glyph.id);
            let Some(advance) = metrics.advance_width(id) else {
                continue;
            };
            // Spaces have no outline and keep their width, and what is wider than
            // its advance is not moved apart.
            let (left, right) = metrics
                .bounds(id)
                .filter(|b| b.x_max > b.x_min)
                .map_or((0., 0.), |b| (b.x_min.max(0.), (advance - b.x_max).max(0.)));
            // Its metrics go when it is spaced alone, and come back unless it has
            // its whole width.
            let shift = whole.map_or(-f64::from(glyph.x), |_| 0.);
            tight.push(Tight {
                at,
                spacing: cluster.advance() - advance - tsume as f32 * (left + right)
                    + (whole.unwrap_or(0.) + optical) as f32,
                back: tsume * f64::from(left) + shift,
                optical,
            });
        }
    }
    tight.sort_by_key(|t| t.at.start);
    tight
}

fn shape_paragraph(
    fonts: &mut FontSystem,
    doc: &TextDocument,
    display: &DisplayText,
    source: Range<usize>,
    individual_chars: bool,
    variations: &[Vec<parley::FontVariation>],
    out: &mut TextLayout,
) {
    let doc_len = source.end;
    let p = doc.paragraph_at(source.start);
    let paragraph = out
        .box_rect
        .filter(|_| !out.vertical())
        .map(|b| within(b, &doc.text_box));
    // Kerning before the first character of all: more room there.
    let before = if source.start == 0 && !out.vertical() {
        size(&doc.style) * doc.first_kerning / 1000.
    } else {
        0.
    };
    let justification = match Justification::from_token(&p.justification) {
        // Without a box there is nothing to fill (AE).
        j if j.is_justify() && out.box_rect.is_none() => Justification::Left,
        j => j,
    };
    let base = doc.style_at(source.start);
    let relevant = doc.runs.partition_point(|r| r.start <= source.start)
        ..doc.runs.partition_point(|r| r.start < source.end);
    let faces: Vec<_> = std::iter::once((source.start, base))
        .chain(doc.runs[relevant].iter().map(|r| (r.start, &r.style)))
        .map(|(start, style)| (start, style, fonts.resolve(&style.font)))
        .collect();
    let byte = |index| {
        display
            .map
            .get(display.map.partition_point(|(_, c)| *c < index))
            .map_or(display.text.len(), |(b, _)| *b)
    };
    let range_of =
        |i: usize| byte(faces[i].0)..faces.get(i + 1).map_or(display.text.len(), |f| byte(f.0));
    // A missing font's characters: the families that have their glyphs.
    let substitutes: Vec<Vec<String>> = (0..faces.len())
        .map(|i| {
            let mut names: Vec<String> = Vec::new();
            if faces[i].2 == FontMatch::Missing {
                for ch in display.text[range_of(i)]
                    .chars()
                    .filter(|c| !c.is_control())
                {
                    if let Some(name) = fonts.substitute(ch)
                        && !names.iter().any(|n| n == name)
                    {
                        names.push(name.to_owned());
                    }
                }
            }
            names
        })
        .collect();
    let locale = fonts.locale().to_owned();
    let FontSystem {
        fcx,
        lcx,
        ends,
        optical,
        ..
    } = fonts;
    let tags = |style: &TextStyle, proportional: bool| {
        let mut tags: Vec<&str> = Vec::new();
        if individual_chars || faces.len() > 1 || out.vertical() || !style.ligatures {
            tags.extend([r#""liga" 0"#, r#""clig" 0"#, r#""dlig" 0"#]);
        }
        // A font without them has capitals there already ([`DisplayText`]).
        if style.small_caps {
            tags.push(r#""smcp" 1"#);
        }
        // Kerning None (AE's NO_AUTO_KERN), by hand or by the outlines: the font's pairs off.
        let by_outlines = is_optical(style) && !out.vertical();
        if style.auto_kern == bae_model::AutoKern::None || style.kerning != 0. || by_outlines {
            tags.push(r#""kern" 0"#);
        } else if proportional && !out.vertical() {
            tags.push(r#""palt" 1"#);
        }
        tags
    };
    let mut shape = |tight: &[Tight]| {
        let mut builder = lcx.ranged_builder(fcx, &display.text, 1.0, false);
        if let Ok(lang) = fontique::Language::parse(&locale) {
            builder.push_default(StyleProperty::Locale(Some(lang)));
        }
        builder.push_default(StyleProperty::FontSize(size(base) as f32));
        for (i, (_, style, face)) in faces.iter().enumerate() {
            let range = range_of(i);
            if let FontMatch::Found(face) = face {
                builder.push(
                    StyleProperty::FontWeight(FontWeight::new(face.weight)),
                    range.clone(),
                );
                builder.push(
                    StyleProperty::FontStyle(if face.italic {
                        FontStyle::Italic
                    } else {
                        FontStyle::Normal
                    }),
                    range.clone(),
                );
                builder.push(
                    StyleProperty::FontWidth(FontWidth::from_ratio(face.width)),
                    range.clone(),
                );
                let families = vec![
                    FontFamilyName::Named(face.family.as_str().into()),
                    FontFamilyName::Generic(GenericFamily::SansSerif),
                ];
                builder.push(
                    StyleProperty::FontFamily(FontFamily::List(families.into())),
                    range.clone(),
                );
                let place = place_of(face, &[]);
                if !place.is_empty() {
                    builder.push(
                        StyleProperty::FontVariations(parley::FontVariations::List(place.into())),
                        range.clone(),
                    );
                }
            } else {
                let families: Vec<_> =
                    std::iter::once(FontFamilyName::Generic(GenericFamily::SansSerif))
                        .chain(
                            substitutes[i]
                                .iter()
                                .map(|n| FontFamilyName::Named(n.as_str().into())),
                        )
                        .collect();
                builder.push(
                    StyleProperty::FontFamily(FontFamily::List(families.into())),
                    range.clone(),
                );
            }
            // Horizontal scale: shaped at that much larger a size (advances,
            // line breaks and alignment follow); the glyphs are then drawn
            // squeezed back vertically (`scale_basis`).
            builder.push(
                StyleProperty::FontSize((size(style) * h_scale(style)) as f32),
                range.clone(),
            );
            builder.push(
                StyleProperty::LetterSpacing(spacing(style) as f32),
                range.clone(),
            );
            let small = display.small.iter();
            for r in small.map(|r| r.start.max(range.start)..r.end.min(range.end)) {
                if !r.is_empty() {
                    let em = size(style) * SMALL_CAPS_SIZE;
                    builder.push(
                        StyleProperty::FontSize((em * h_scale(style)) as f32),
                        r.clone(),
                    );
                    builder.push(
                        StyleProperty::LetterSpacing((spacing(style) * SMALL_CAPS_SIZE) as f32),
                        r,
                    );
                }
            }
            builder.push(
                StyleProperty::LineHeight(parley::LineHeight::FontSizeRelative(
                    AUTO_LEADING as f32,
                )),
                range.clone(),
            );
            let tags = tags(style, true);
            let features = (!tags.is_empty()).then(|| tags.join(", "));
            if out.vertical() {
                // Apply vertical substitutions only to upright spans. A combined
                // cell still shapes with the normal horizontal font features.
                let mut spans = display.text[range.clone()].char_indices().peekable();
                while let Some((start, c)) = spans.next() {
                    let upright = vertical::vertical_forms(c);
                    while spans
                        .next_if(|(_, ch)| vertical::vertical_forms(*ch) == upright)
                        .is_some()
                    {}
                    let end = spans.peek().map_or(range.len(), |(i, _)| *i);
                    let span = range.start + start..range.start + end;
                    if upright {
                        let tags = match &features {
                            Some(f) => format!(r#"{f}, "vert" 1, "vrt2" 1"#),
                            None => r#""vert" 1, "vrt2" 1"#.into(),
                        };
                        builder.push(StyleProperty::FontFeatures(tags.as_str().into()), span);
                    } else if let Some(f) = &features {
                        builder.push(StyleProperty::FontFeatures(f.as_str().into()), span);
                    }
                }
            } else if let Some(f) = &features {
                builder.push(
                    StyleProperty::FontFeatures(f.as_str().into()),
                    range.clone(),
                );
            }
            if style.no_break {
                let whole = StyleProperty::TextWrapMode(parley::TextWrapMode::NoWrap);
                builder.push(whole, range);
            }
        }
        // Variable font axes animated per character (Animate Text > Variable
        // Font Axes): runs of characters with the same settings.
        let byte = |index| {
            display
                .map
                .get(display.map.partition_point(|(_, c)| *c < index))
                .map_or(display.text.len(), |(b, _)| *b)
        };
        let mut i = source.start;
        while i < source.end && !variations.is_empty() {
            let k = faces.partition_point(|f| f.0 <= i);
            let end = faces.get(k).map_or(source.end, |f| f.0.min(source.end));
            let mut j = i + 1;
            while j < end && variations.get(j) == variations.get(i) {
                j += 1;
            }
            if let Some(v) = variations.get(i).filter(|v| !v.is_empty()) {
                let v = match faces.get(k.wrapping_sub(1)).map(|f| &f.2) {
                    Some(FontMatch::Found(face)) => place_of(face, v),
                    _ => v.clone(),
                };
                builder.push(
                    StyleProperty::FontVariations(parley::FontVariations::List(v.into())),
                    byte(i)..byte(j),
                );
            }
            i = j;
        }
        for t in tight {
            builder.push(StyleProperty::LetterSpacing(t.spacing), t.at.clone());
            if !out.vertical() {
                let style = doc.style_at(display.source_at(t.at.start));
                let tags = tags(style, false).join(", ");
                builder.push(
                    StyleProperty::FontFeatures(tags.as_str().into()),
                    t.at.clone(),
                );
            }
        }
        builder.build(&display.text)
    };
    let mut layout = shape(&[]);
    let mut tight = Vec::new();
    let whole = |f: &(usize, &TextStyle, FontMatch)| {
        !out.vertical() && (proportional::is_whole(doc, f.0) || is_optical(f.1))
    };
    if faces.iter().any(|f| f.1.tsume > 0. || whole(f)) {
        // What goes beside a character shows once it is shaped.
        layout.break_all_lines(None);
        tight = tightened(&layout, doc, display, out.vertical(), optical);
        if !tight.is_empty() {
            layout = shape(&tight);
        }
    }
    let first_line_indent = p.first_line_indent + before;
    layout.set_text_indent(first_line_indent as f32, Default::default());
    let box_width = paragraph.map(|r| (r.width() - p.left_indent - p.right_indent).max(1.) as f32);
    if let (Some(_), true) = (box_width, justification.is_justify()) {
        let last = match justification.simple() {
            Justification::Center => Alignment::Center,
            Justification::Right => Alignment::Right,
            _ if justification == Justification::JustifyAll => Alignment::Justify,
            _ => Alignment::Left,
        };
        layout.set_alignment(
            Alignment::Justify,
            AlignmentOptions {
                align_when_overflowing: false,
                last_line_alignment: Some(last),
            },
        );
    } else {
        layout.set_alignment(Alignment::Left, AlignmentOptions::default());
    }
    layout.break_all_lines(box_width);
    if p.every_line
        && let Some(width) = box_width
        && layout.len() > 1
    {
        compose_lines(&mut layout, &display.text, width, first_line_indent as f32);
    }

    let mut word = out.chars.last().map_or(0, |c| c.word);
    let mut prev_breaks_word = true;
    for (local_line, line) in layout.lines().enumerate() {
        if local_line > 0 && line.text_range().is_empty() && display.text.ends_with('\n') {
            break;
        }
        let line_index = out.lines.len();
        let bytes = line.text_range();
        let line_style = |i| doc.style_at(display.source_at(i));
        let mut leading = 0.0_f64;
        for run in line.runs() {
            for cluster in run.clusters() {
                let style = line_style(cluster.text_range().start);
                leading = leading.max(
                    style
                        .leading
                        .filter(|n| *n > 0.)
                        .unwrap_or(AUTO_LEADING * style.font_size),
                );
            }
        }
        if leading == 0. {
            leading = base.leading.unwrap_or(AUTO_LEADING * base.font_size);
        }
        // The em box around the middle of the capitals, of the largest letters.
        let em_top = line
            .runs()
            .filter_map(|run| {
                let clusters = run.clusters();
                let sizes = clusters.map(|c| line_style(c.text_range().start).font_size);
                let size = sizes.reduce(f64::max)?;
                Some((size + letter_height(&run, 'H', size)?) / 2.)
            })
            .reduce(f64::max)
            .unwrap_or(base.font_size);
        let letter_spacing = display.text[bytes.clone()]
            .trim_end()
            .char_indices()
            .next_back()
            .map_or(0., |(i, _)| {
                let at = bytes.start + i;
                let next = tight.binary_search_by_key(&at, |t| t.at.start);
                (tracking(line_style(at)) + kerning(line_style(at))) * display.size_at(at)
                    + next.map_or(0., |i| tight[i].optical)
            });
        let m = line.metrics();
        // Metrics of fonts shaped at the horizontal scale, back to the
        // vertical one.
        let k = scale_basis(line_style(bytes.start)).as_coeffs()[3];
        let ascent = f64::from(m.baseline - m.content_block_min_coord).max(0.0) * k;
        let descent = f64::from(m.content_block_max_coord - m.baseline).max(0.0) * k;
        let baseline = match (line_index, paragraph) {
            (0, Some(b)) => {
                let first = doc.text_box.first_baseline;
                let height = line
                    .runs()
                    .filter_map(|run| {
                        let styles = || {
                            let clusters = run.clusters();
                            clusters.map(|cluster| line_style(cluster.text_range().start))
                        };
                        let nominal_size = styles().map(|s| s.font_size).reduce(f64::max)?;
                        // Faux bold letters stand half of what they grow lower (AE).
                        let bold = styles().filter(|s| s.faux_bold).map(|s| s.font_size);
                        let grown = bold.fold(0., f64::max) * FAUX_BOLD_EM / 2.;
                        Some(first_baseline(first, &run, nominal_size, leading)? + grown)
                    })
                    // The largest letters': the lowest, or of what is above the
                    // box the highest.
                    .reduce(|a, b| if a < 0. { a.min(b) } else { a.max(b) })
                    .unwrap_or(ascent);
                let least = doc.text_box.first_baseline_min;
                b.y0 + if least > 0. {
                    height.max(least)
                } else {
                    height
                }
            }
            (0, None) => 0.0,
            // Top-to-Top: the previous line's leading, from the top of its em
            // boxes to that of this one's.
            _ if p.top_leading => {
                let above = &out.lines[line_index - 1];
                above.baseline + above.leading + em_top - above.em_top
            }
            // What is above the box is so of the first line only.
            (1, Some(b)) => out.lines[0].baseline.max(b.y0) + leading,
            _ => out.lines[line_index - 1].baseline + leading,
        } + if local_line == 0 {
            // The first paragraph starts at the top all the same (AE).
            match source.start {
                0 => 0.,
                start => p.space_before + doc.paragraph_at(start - 1).space_after,
            }
        } else {
            0.
        };
        if let Some(b) = paragraph
            && line_index > 0
            // Its baseline has to be in the box, its descenders not (AE).
            && baseline > b.y1 + 1e-6
        {
            out.overset = true;
            break;
        }
        // Width for alignment: trailing spaces hang, trailing tracking is excluded.
        let visible = f64::from(m.advance - m.hanging_advance);
        // What does not break and is longer than the box does not show, nor
        // what comes after it (AE).
        if let Some(room) = box_width
            && visible - letter_spacing > f64::from(room) + 0.01
            && bytes
                .clone()
                .any(|i| display.text.is_char_boundary(i) && line_style(i).no_break)
        {
            out.overset = true;
            break;
        }
        let has_glyphs = line.runs().any(|r| !r.is_empty());
        // Roman Hanging Punctuation: punctuation at either end sits outside
        // the margin, so the rest of the line aligns to it.
        let (left_hang, right_hang) = if p.hanging_punctuation {
            let mut clusters = line
                .runs()
                .flat_map(|r| r.visual_clusters().collect::<Vec<_>>())
                .filter(|c| !c.is_space_or_nbsp() && !c.is_hard_line_break());
            let first = clusters.next();
            let last = clusters.last();
            let left = first.as_ref().map_or(0., |c| hanging_advance(display, c));
            (
                left,
                last.as_ref().map_or(left, |c| hanging_advance(display, c)),
            )
        } else {
            (0., 0.)
        };
        // The end of a paragraph kerns as a space does (AE).
        let end = if justification.simple() == Justification::Left {
            0.
        } else {
            line_end(ends, &line, doc, display)
        };
        let width = if has_glyphs {
            (visible - letter_spacing - left_hang - right_hang + end).max(0.0)
        } else {
            0.0
        };
        let justified_line = paragraph.is_some() && justification.is_justify();
        // A line without spaces is filled by its characters.
        let goes_on = matches!(
            line.break_reason(),
            parley::BreakReason::Regular | parley::BreakReason::Emergency
        );
        let filling = box_width
            .filter(|_| justified_line && (goes_on || justification == Justification::JustifyAll))
            .and_then(|room| {
                let indent = if local_line == 0 {
                    first_line_indent
                } else {
                    0.
                };
                filling(&line, &display.text, f64::from(room) - indent - width)
            });
        let width = width + filling.as_ref().map_or(0., |f| f.each * f.gaps as f64);
        let (indent, before) = match local_line {
            0 if paragraph.is_some() => (first_line_indent, 0.),
            0 => (p.first_line_indent, before),
            _ => (0., 0.),
        };
        let x = if justified_line {
            let aligned = match justification.simple() {
                Justification::Center => end / 2.,
                Justification::Right => end,
                _ => 0.,
            };
            paragraph.map_or(0.0, |b| b.x0) + p.left_indent + f64::from(m.offset) - aligned
        } else {
            let (start, avail) = match paragraph {
                Some(b) => (
                    b.x0 + p.left_indent + indent,
                    b.width() - p.left_indent - p.right_indent - indent,
                ),
                // Point text: the side it is aligned to counts (AE).
                None => match justification {
                    Justification::Center => (indent, 0.0),
                    Justification::Right => (indent - p.right_indent, 0.0),
                    _ => (p.left_indent + indent, 0.0),
                },
            };
            match (justification.simple(), paragraph.is_some()) {
                (Justification::Center, true) => start + (avail - width) / 2.0,
                (Justification::Right, true) => start + avail - width,
                (Justification::Center, false) => start - (width - before) / 2.0,
                (Justification::Right, false) => start - width,
                _ => start + before,
            }
        };
        // parley positions are relative to its own line origin (offset included
        // when justifying); place them at (x, baseline).
        let mut pen = if justified_line { x } else { x - left_hang };
        let line_chars_start = out.chars.len();
        for run in line.runs() {
            let synthesis = run.synthesis();
            let mut clusters = run.visual_clusters().peekable();
            while let Some(first) = clusters.peek() {
                let style = line_style(first.text_range().start);
                let part = display.size_at(first.text_range().start);
                let paint = document_paint(style);
                let script = SCRIPT_SHIFT * style.font_size * style.vertical_scale / 100.;
                let shift = style.baseline_shift
                    + match style.baseline_option {
                        BaselineOption::Normal => 0.,
                        BaselineOption::Superscript => script,
                        BaselineOption::Subscript => -script,
                    };
                let mut out_run = GlyphRun {
                    basis: scale_basis(style),
                    paint,
                    font: run.font().clone(),
                    font_size: run.font_size() * outline_scale(run.font()),
                    em: run.font_size(),
                    normalized_coords: run
                        .normalized_coords()
                        .iter()
                        .map(|c| c.to_bits())
                        .collect(),
                    embolden: (f64::from(style.faux_bold) * FAUX_BOLD_EM / 2.0
                        * h_scale(style)
                        * part
                        * size(style)) as f32,
                    skew_degrees: if style.faux_italic {
                        FAUX_ITALIC_DEGREES as f32
                    } else {
                        0.
                    },
                    glyphs: Vec::new(),
                };
                let bold = synthesis.embolden() && !style.faux_bold;
                let italic = synthesis.skew().is_some() && !style.faux_italic;
                let nominal = size(style) * part;
                let capitals = letter_height(&run, 'H', nominal).unwrap_or(nominal);
                let rise =
                    (nominal + capitals) / 2.0 * (style.vertical_scale / 100.).clamp(0.01, 100.);
                let tracking = nominal * (style.tracking + style.kerning) / 1000. * h_scale(style);
                while let Some(cluster) = clusters.next_if(|c| {
                    let at = c.text_range().start;
                    std::ptr::eq(style, line_style(at)) && display.size_at(at) == part
                }) {
                    let src = display.source_range(cluster.text_range(), doc_len);
                    let kind = if cluster.is_hard_line_break() || is_break(display, &cluster) {
                        CharKind::LineBreak
                    } else if cluster.is_space_or_nbsp()
                        || display.text[cluster.text_range()]
                            .chars()
                            .all(char::is_whitespace)
                    {
                        CharKind::Space
                    } else {
                        CharKind::Glyph
                    };
                    let starts_word = kind == CharKind::Glyph && prev_breaks_word;
                    if starts_word && !out.chars.is_empty() {
                        word += 1;
                    }
                    prev_breaks_word = kind != CharKind::Glyph;
                    let char_index = out.chars.len();
                    let origin = Point::new(pen, baseline - shift);
                    let start = cluster.text_range().start;
                    let back = tight
                        .binary_search_by_key(&start, |t| t.at.start)
                        .map_or(0., |i| tight[i].back);
                    let mut gx = pen - back;
                    for g in cluster.glyphs() {
                        if kind == CharKind::Glyph {
                            out_run.glyphs.push(PositionedGlyph {
                                id: g.id,
                                x: (gx + f64::from(g.x)) as f32,
                                y: (baseline + f64::from(g.y) - shift) as f32,
                                char_index,
                            });
                        }
                        gx += f64::from(g.advance);
                    }
                    let more = filling.as_ref().filter(|f| start < f.last);
                    let advance = f64::from(cluster.advance()) + more.map_or(0., |f| f.each);
                    pen += advance;
                    if (bold || italic) && kind == CharKind::Glyph {
                        out.faux.push(Faux {
                            source: src.clone(),
                            bold,
                            italic,
                        });
                    }
                    out.chars.push(TextChar {
                        right_to_left: run.is_rtl(),
                        combined_em: None,
                        paint,
                        source: src,
                        line: line_index,
                        word,
                        origin,
                        advance,
                        tracking,
                        kern: 0.,
                        rise,
                        kind,
                    });
                }
                if !out_run.glyphs.is_empty() {
                    out.runs.push(out_run);
                }
            }
        }
        out.lines.push(TextLine {
            baseline,
            x,
            width,
            ascent,
            descent,
            leading,
            em_top,
            chars: line_chars_start..out.chars.len(),
            anchor: justification.growth(),
        });
    }
}

/// Whether a cluster is a paragraph break or soft return in the display text.
/// The advance a punctuation cluster hangs by (Roman Hanging Punctuation).
fn hanging_advance<B: parley::Brush>(
    display: &DisplayText,
    cluster: &parley::Cluster<'_, B>,
) -> f64 {
    let hangs = |c: char| {
        matches!(
            c,
            ',' | '.'
                | ':'
                | ';'
                | '!'
                | '?'
                | '\''
                | '"'
                | '('
                | ')'
                | '['
                | ']'
                | '\u{2018}'
                | '\u{2019}'
                | '\u{201c}'
                | '\u{201d}'
                | '\u{ab}'
                | '\u{bb}'
        )
    };
    let text = &display.text[cluster.text_range()];
    if !text.is_empty() && text.chars().all(hangs) {
        f64::from(cluster.advance())
    } else {
        0.0
    }
}

/// Adobe Every-line Composer: of all ways to break the text into lines, the
/// one that leaves the least room at their ends, each to the power of three;
/// the last line does not count. `layout` is broken at `width` one line after
/// the other (Single-line Composer), its first line indented.
///
/// Of 317 paragraphs that AE 26.2.1 broke, 301 break the same way (254 as
/// with the Single-line Composer); of the others AE leaves most as that one
/// has them.
fn compose_lines<B: parley::Brush>(
    layout: &mut parley::Layout<B>,
    text: &str,
    width: f32,
    indent: f32,
) {
    /// What no line can end in: its advance, that without the spaces after
    /// it, its characters, and whether a line has to end there.
    struct Piece {
        advance: f64,
        ink: f64,
        chars: usize,
        ends: bool,
    }
    layout.break_all_lines(Some(0.));
    let mut pieces: Vec<Piece> = Vec::new();
    let mut within = false;
    for line in layout.lines() {
        let m = line.metrics();
        let advance = f64::from(m.advance);
        let ink = f64::from(m.advance - m.hanging_advance);
        let chars = text[line.text_range()].chars().count();
        let ends = line.break_reason() == parley::BreakReason::Explicit;
        match pieces.last_mut().filter(|_| within) {
            Some(last) => {
                last.ink = last.advance + ink;
                last.advance += advance;
                last.chars += chars;
                last.ends = ends;
            }
            None => pieces.push(Piece {
                advance,
                ink,
                chars,
                ends,
            }),
        }
        // A word longer than the line, broken anywhere.
        within = line.break_reason() == parley::BreakReason::Emergency;
    }
    let (room, indent) = (f64::from(width), f64::from(indent));
    let fits = |ink: f64| ink <= room + 1e-3;
    if pieces.iter().any(|p| !fits(p.ink)) {
        layout.break_all_lines(Some(width));
        return;
    }
    // From the last piece back: the least that is left from each on, and
    // where its line ends.
    let mut best = vec![(0.0_f64, 0_usize); pieces.len() + 1];
    for from in (0..pieces.len()).rev() {
        let mut found = (f64::INFINITY, from + 1);
        let mut length = if from == 0 { indent } else { 0. };
        for (to, piece) in pieces.iter().enumerate().skip(from) {
            let ink = length + piece.ink;
            if to > from && !fits(ink) {
                break;
            }
            length += piece.advance;
            let last = to + 1 == pieces.len() || piece.ends;
            let left = if last { 0. } else { (room - ink).max(0.) };
            let cost = left.powi(3) + best[to + 1].0;
            // As much in the first lines as there can be.
            if cost <= found.0 {
                found = (cost, to + 1);
            }
            if last {
                break;
            }
        }
        best[from] = found;
    }
    let mut breaker = layout.break_lines();
    breaker.state_mut().set_layout_max_advance(width);
    let mut from = 0;
    while from < pieces.len() {
        let to = best[from].1;
        let chars: usize = pieces[from..to].iter().map(|p| p.chars).sum();
        // The whole width, which justified lines fill.
        breaker.state_mut().set_line_max_advance(width);
        if breaker.break_next_with_length(chars as u32).is_none() {
            break;
        }
        from = to;
    }
    breaker.finish();
}

fn is_break<B: parley::Brush>(display: &DisplayText, cluster: &parley::Cluster<'_, B>) -> bool {
    display.text[cluster.text_range()]
        .chars()
        .all(|c| matches!(c, '\n' | '\u{2028}'))
        && !cluster.text_range().is_empty()
}

/// The paragraph box in layer pixels, if the document is paragraph text.
pub fn box_rect(doc: &TextDocument) -> Option<Rect> {
    let [w, h] = doc.box_size?;
    let [x, y] = doc.box_position.unwrap_or([0.0, 0.0]);
    Some(Rect::new(x, y, x + w.max(1.0), y + h.max(1.0)))
}

#[cfg(test)]
mod tests {
    /// [`super::TextLayout::bounds`] as it was before glyph bounds were
    /// kept: every glyph's bounds worked out from its outline.
    fn bounds_from_outlines(layout: &super::TextLayout, with_stroke: bool) -> Option<super::Rect> {
        use super::*;
        let mut out: Option<Rect> = None;
        for run in &layout.runs {
            let stroke = match (with_stroke, run.paint.stroke) {
                (true, Some(s)) => {
                    let k = match s.join {
                        LineJoin::Miter => s.miter_limit.max(1.0),
                        _ => 1.0,
                    };
                    s.width.max(0.0) / 2.0 * k
                }
                _ => 0.0,
            };
            let Ok(font) = skrifa::FontRef::from_index(run.font.data.as_ref(), run.font.index)
            else {
                continue;
            };
            let coords: Vec<NormalizedCoord> = run
                .normalized_coords
                .iter()
                .map(|b| NormalizedCoord::from_bits(*b))
                .collect();
            let metrics = font.glyph_metrics(Size::new(run.font_size), LocationRef::new(&coords));
            let lean = (f64::from(run.skew_degrees).to_radians().tan()).abs();
            let grow = 2.0 * f64::from(run.embolden);
            for g in &run.glyphs {
                let Some(b) = metrics.bounds(GlyphId::new(g.id)) else {
                    continue;
                };
                if b.x_min >= b.x_max && b.y_min >= b.y_max {
                    continue;
                }
                let (x, y) = (f64::from(g.x), f64::from(g.y));
                let top = f64::from(b.y_max);
                let bottom = f64::from(b.y_min);
                let r = Rect::new(
                    f64::from(b.x_min) - lean * bottom.abs().max(0.0) - grow,
                    -top - grow,
                    f64::from(b.x_max) + lean * top.max(0.0) + grow,
                    -bottom + grow,
                );
                // (The character's own scale does not widen its stroke.)
                let r = run.basis.transform_rect_bbox(r).inflate(stroke, stroke) + Vec2::new(x, y);
                let r = layout
                    .styles
                    .get(g.char_index)
                    .map_or(r, |s| s.transform.transform_rect_bbox(r));
                out = Some(out.map_or(r, |o| o.union(r)));
            }
        }
        out
    }

    /// Per-character 3D: AE 26.2.1 blurs a character in its plane at its size
    /// there. One 20 times as high with a Blur of 194 px stays bright (0.85 of
    /// 1; 0.31 blurred before it is made larger).
    #[test]
    fn a_stretched_character_in_3d_is_blurred_at_its_size() {
        use bae_anim::glam::{DMat4, DVec3};
        let mut fonts = crate::FontSystem::new();
        let doc = bae_model::TextDocument::new("I", "ArialMT", 100.0);
        let mut layout = super::layout_text(&mut fonts, &doc);
        if layout.is_empty() {
            return; // no font here
        }
        let mut style = crate::animator::CharacterStyle::plain(layout.paint);
        style.blur = [8.0, 194.0];
        let turned = DMat4::from_rotation_x(std::f64::consts::FRAC_PI_2);
        style.matrix_3d = Some(turned * DMat4::from_scale(DVec3::new(1.0, 20.0, 1.0)));
        layout.styles = vec![style; layout.chars.len()];
        let planes = layout.planes_3d().unwrap();
        let sigma = |v: f32| crate::animator::blur_sigma(f64::from(v));
        let [x, y] = planes[0].1.styles[0].blur.map(sigma);
        assert!((x - sigma(8.0)).abs() < 1e-4, "{x}");
        assert!((20.0 * y - sigma(194.0)).abs() < 1e-3, "{y}");
    }

    /// Bounds from kept glyph bounds are the ones worked out from the
    /// outlines, the first time (nothing kept yet) and again (all kept), with
    /// and without the stroke, for Latin, CJK, faux bold and italic text.
    #[test]
    fn bounds_from_kept_glyph_bounds_are_the_outlines_bounds() {
        let mut fonts = crate::FontSystem::new();
        let mut styled = bae_model::TextDocument::new("Faux 粗斜", "Arial", 64.0);
        styled.style.faux_bold = true;
        styled.style.faux_italic = true;
        styled.style.stroke_width = 3.0;
        for doc in [
            bae_model::TextDocument::new("动效预览 Motion 07", "Arial", 56.0),
            bae_model::TextDocument::new("Line one\rLine two", "ArialMT", 30.0),
            styled,
        ] {
            let layout = super::layout_text(&mut fonts, &doc);
            for _ in 0..2 {
                for stroke in [false, true] {
                    assert_eq!(
                        layout.bounds(stroke),
                        bounds_from_outlines(&layout, stroke),
                        "{:?} stroke {stroke}",
                        doc.text
                    );
                }
            }
        }
    }

    use super::*;

    fn doc(text: &str) -> TextDocument {
        serde_json_like(text)
    }

    fn serde_json_like(text: &str) -> TextDocument {
        TextDocument::new(text, "ArialMT", 36.0)
    }

    #[test]
    fn display_text_normalises_breaks_and_caps() {
        let mut d = doc("ab\r\ncd\u{3}eß");
        d.style.all_caps = true;
        let t = DisplayText::new(&d, &d.text, 0, |_| OwnGlyphs::default());
        assert_eq!(t.text, "AB\nCD\u{2028}ESS");
        // "SS" both map back to "ß" (char 8).
        assert_eq!(t.source_at(t.text.len() - 1), 8);
        assert_eq!(t.source_at(2), 2, "CRLF break maps to the CR");
        assert_eq!(t.source_range(3..4, 9), 4..5, "C after CRLF is char 4");
    }

    /// Character panel menu: Hindi Digits keep their source indices; Line
    /// Join reaches the stroke.
    #[test]
    fn hindi_digits_and_line_join() {
        let mut d = doc("A19");
        d.style.hindi_digits = true;
        d.style.line_join = TextJoin::Round;
        d.style.stroke_color = Some([1.; 4]);
        d.style.stroke_width = 2.;
        let has = |hindi_digits| {
            move |_: &str| OwnGlyphs {
                hindi_digits,
                ..OwnGlyphs::default()
            }
        };
        let t = DisplayText::new(&d, &d.text, 0, has(false));
        assert_eq!(t.text, "A19");
        let t = DisplayText::new(&d, &d.text, 0, has(true));
        assert_eq!(t.text, "A\u{661}\u{669}");
        assert_eq!(t.source_at(3), 2);
        assert_eq!(
            document_paint(&d.style).stroke.unwrap().join,
            LineJoin::Round
        );
    }

    #[test]
    fn justification_tokens() {
        assert_eq!(Justification::from_token("center"), Justification::Center);
        assert_eq!(
            Justification::from_token("justify_last_right").simple(),
            Justification::Right
        );
        assert!(Justification::from_token("justify_all").is_justify());
        assert_eq!(Justification::from_token("bogus"), Justification::Left);
    }

    #[test]
    fn paint_and_box() {
        let mut d = doc("x");
        d.style.stroke_color = Some([0.0, 0.0, 0.0, 1.0]);
        d.style.stroke_width = 3.0;
        let p = document_paint(&d.style);
        assert_eq!(p.stroke.map(|s| s.width), Some(3.0));
        d.style.stroke_width = 0.0;
        assert!(document_paint(&d.style).stroke.is_none());
        assert!(box_rect(&d).is_none());
        d.box_size = Some([200.0, 100.0]);
        d.box_position = Some([-100.0, -50.0]);
        assert_eq!(box_rect(&d), Some(Rect::new(-100.0, -50.0, 100.0, 50.0)));
    }

    #[test]
    fn empty_text_lays_out_nothing() {
        let mut fonts = FontSystem::without_system_fonts();
        let l = layout_text(&mut fonts, &doc(""));
        assert!(l.is_empty());
        assert!(l.bounds(true).is_none());
    }
}
