//! How the letters of a drawing's text are laid out: at a point, in a box, in a shape or along a
//! line.

use std::sync::Arc;

use bae_model::{PrimPath, Stage, TextDocument};
use bae_text::animator::CharacterStyle;
use bae_text::path::Measured;
use bae_text::{
    FontSystem, TextChar, TextLayout, ask_fonts, char_outlines, layout_in_shape, layout_text,
};
use bae_vector::kurbo::{Affine, Point, Vec2};
use bae_vector::scene::{DrawItem, FillDraw, StrokeDraw};
use bae_vector::{Brush, FillRule, Picture, StrokeStyle};

use crate::scene::{Along, Sources};

/// The line a text runs along, measured as the letters see it.
///
/// Illustrator (30.4) does not have them as far from each other on the line as they are in a
/// straight text: outside of a curve they stand closer, inside of one farther apart, and so much
/// more or less room there is. It is by how much the line turns between them ([`OUTSIDE`],
/// [`INSIDE`], [`CORNER`]), as measured on circles of 60 and 120 points, a wave and corners, with
/// 12 to 48 points of seven fonts.
pub struct Way {
    line: Measured,
    /// Places on the line, by how far they are from its beginning, …
    at: Vec<f64>,
    /// … and how far each of them is for the letters.
    far: Vec<f64>,
    /// Where the text begins and ends, for the letters.
    from: f64,
    to: f64,
}

/// How much closer letters are on the outside of a curve, by how much that turns: of the height of
/// their em box in whole points.
const OUTSIDE: f64 = 0.2;
/// How much farther apart they are on the inside (0.508 to 0.524 were seen, more where there are
/// few letters).
const INSIDE: f64 = 0.512;
/// And where there is a corner. (Outside of one nothing is taken away; Illustrator had them a
/// fifteenth of their size closer in the one that was measured.)
const CORNER: f64 = 0.557;

/// The nearest to `values` that never goes down, by `weights`.
fn rising(values: &mut [f64], weights: &[f64]) {
    // What was joined: its mean, its weight, how many.
    let mut joined: Vec<(f64, f64, usize)> = Vec::new();
    for (value, weight) in values.iter().zip(weights) {
        let mut new = (*value, *weight, 1);
        while let Some(last) = joined.pop_if(|last| last.0 > new.0) {
            let weight = last.1 + new.1;
            let mean = (last.0 * last.1 + new.0 * new.1) / weight;
            new = (mean, weight, last.2 + new.2);
        }
        joined.push(new);
    }
    let all = joined.iter().flat_map(|j| std::iter::repeat_n(j.0, j.2));
    values.iter_mut().zip(all).for_each(|(v, to)| *v = to);
}

impl Way {
    /// `high`: how far above the line the em box of the letters goes. `None`: there is no line.
    fn new(along: &Along, high: impl FnOnce() -> Option<f64>) -> Option<Self> {
        let shape = bae_vector::path::from_bez_path(&along.path);
        let shape = shape.into_iter().next().filter(|_| !along.is_area)?;
        let line = Measured::new(&shape, along.flipped)?;
        let turn = |a: Vec2, b: Vec2| a.cross(b).atan2(a.dot(b));
        // Of each step, and between it and the one before.
        let turns: Vec<f64> = line.tangents.iter().map(|[a, b]| turn(*a, *b)).collect();
        let pairs = line.tangents.windows(2);
        let corners: Vec<f64> = std::iter::once(0.0)
            .chain(pairs.map(|pair| turn(pair[0][1], pair[1][0]).min(0.0)))
            .collect();
        let is_bent = turns.iter().chain(&corners).any(|t| t.abs() > 1e-6);
        let high = if is_bent { high() } else { None };
        let high = high.map_or(0.0, f64::round);
        let (mut at, mut far) = (vec![0.0], vec![0.0]);
        let last = |far: &[f64]| far[far.len() - 1];
        // (Places are close together where some are to be skipped.)
        let corner_at = corners
            .iter()
            .zip(&line.lengths)
            .filter(|(c, _)| **c < -1e-3);
        let corner_at: Vec<f64> = corner_at.map(|(_, at)| *at).collect();
        for (i, pair) in line.lengths.windows(2).enumerate() {
            if corners[i] < -1e-3 {
                at.push(pair[0]);
                far.push(last(&far) + high * CORNER * corners[i]);
            }
            let step = pair[1] - pair[0];
            let by = if turns[i] < 0.0 { INSIDE } else { OUTSIDE };
            let long = step + high * by * turns[i];
            let is_near = |c: &f64| pair[1] > c - high && pair[0] < c + high;
            let parts = match high > 0.0 && corner_at.iter().any(is_near) {
                true => (step / high * 16.0).ceil().clamp(1.0, 1e4),
                false => 1.0,
            };
            let begins = last(&far);
            for k in 1..=parts as usize {
                let part = k as f64 / parts;
                at.push(pair[0] + step * part);
                far.push(begins + long * part);
            }
        }
        // Where it goes back there is no room for a letter: they stand before and behind that.
        let gap = |i: usize| at[i + 1] - at[i];
        let n = at.len();
        let weights: Vec<f64> = (0..n)
            .map(|i| {
                let before = i.checked_sub(1).map_or(0.0, gap);
                before + if i + 1 < n { gap(i) } else { 0.0 } + 1e-9
            })
            .collect();
        rising(&mut far, &weights);
        let first = far[0];
        far.iter_mut().for_each(|v| *v -= first);
        let mut way = Way {
            line,
            at,
            far,
            from: 0.0,
            to: 0.0,
        };
        let [from, to] = along.margins;
        way.from = way.up(from);
        way.to = way.up(way.line.length() + to);
        Some(way)
    }

    /// How much room there is.
    pub fn room(&self) -> f64 {
        self.to - self.from
    }

    /// What is `at` in `a` where it is in `b`; beyond the ends it goes on as it does there, or
    /// round again.
    fn other(&self, a: &[f64], b: &[f64], at: f64) -> f64 {
        let n = a.len();
        let (mut at, mut before) = (at, 0.0);
        if self.line.closed && a[n - 1] > 0.0 {
            let rounds = (at / a[n - 1]).floor();
            (at, before) = (at - rounds * a[n - 1], rounds * b[n - 1]);
        }
        let i = a.partition_point(|v| *v <= at).clamp(1, n - 1) - 1;
        let step = a[i + 1] - a[i];
        let part = if step > 1e-12 {
            (at - a[i]) / step
        } else {
            0.0
        };
        before + b[i] + (b[i + 1] - b[i]) * part
    }

    /// How far it is for the letters to what is `at` on the line itself.
    fn up(&self, at: f64) -> f64 {
        self.other(&self.at, &self.far, at)
    }

    /// How far along the line itself what is `x` in the straight text is.
    fn down(&self, x: f64) -> f64 {
        self.other(&self.far, &self.at, self.from + x)
    }

    /// Where `[x, y]` of the straight text is on it, `y` down from the line.
    pub fn bent(&self, [x, y]: [f64; 2]) -> Point {
        let (at, way) = self.line.at(self.down(x));
        at + Vec2::new(-way.y, way.x) * y
    }

    /// And back, from where that is nearest.
    pub fn straight(&self, at: Point) -> [f64; 2] {
        let (mut best, mut out) = (f64::INFINITY, [0.0; 2]);
        for (i, pair) in self.line.points.windows(2).enumerate() {
            let step = pair[1] - pair[0];
            if step.hypot2() < 1e-18 {
                continue;
            }
            let part = ((at - pair[0]).dot(step) / step.hypot2()).clamp(0.0, 1.0);
            let near = pair[0] + step * part;
            if near.distance(at) < best {
                best = near.distance(at);
                let along = self.line.lengths[i] + step.hypot() * part;
                out = [
                    self.up(along) - self.from,
                    step.normalize().cross(at - near),
                ];
            }
        }
        if self.line.closed && out[0] < 0.0 {
            out[0] += self.far[self.far.len() - 1];
        }
        out
    }
}

/// A text that runs along a line, still on a straight one.
pub struct OnLine {
    /// Only what there is room for. Its `x` are how far it is from where the text begins.
    pub layout: TextLayout,
    pub way: Way,
}

/// As measured in Illustrator 30.4: a text along a line is set as in a box as wide as there is
/// room on it, and only the first line of it is seen. `None`: it is at a point or in an area, or
/// there is no line.
pub fn on_line(fonts: &mut FontSystem, text: &TextDocument, along: &Along) -> Option<OnLine> {
    let way = Way::new(along, || {
        let mut free = text.clone();
        (free.box_position, free.box_size) = (None, None);
        layout_text(fonts, &free).em_top()
    })?;
    let room = way.room();
    let mut boxed = text.clone();
    (boxed.box_position, boxed.box_size) = (None, Some([room.max(1.0), 1e6]));
    boxed.text_box = Default::default();
    let mut layout = layout_text(fonts, &boxed);
    let is_long = |l: &TextLayout| l.lines.first().is_some_and(|l| l.width > room + 1e-3);
    if is_long(&layout) {
        // (A word that is longer than the line goes as far as there is room, letter by letter.)
        boxed.paragraph.justification = "left".into();
        layout = layout_text(fonts, &boxed);
    }
    let mut end = layout.lines.first().map_or(0, |l| l.chars.end);
    if is_long(&layout) {
        let begins = layout.lines[0].x;
        let beside = |c: &TextChar| c.origin.x + c.advance - c.tracking - begins > room + 1e-3;
        let first = layout.chars[..end].iter().position(beside);
        end = first.unwrap_or(end);
        layout.lines[0].chars.end = end;
    }
    if layout.chars.len() > end {
        layout = layout.subset(|i| i < end);
        layout.chars.truncate(end);
        layout.lines.truncate(1);
        layout.styles.truncate(end);
        layout.overset = true;
    }
    layout.box_rect = None;
    Some(OnLine { layout, way })
}

/// `text` with its letters where they are seen. `along`: what it runs along or is in.
pub fn laid_out(fonts: &mut FontSystem, text: &TextDocument, along: Option<&Along>) -> TextLayout {
    let Some(along) = along else {
        return layout_text(fonts, text);
    };
    if along.is_area {
        return layout_in_shape(fonts, text, &along.path);
    }
    let Some(mut on) = on_line(fonts, text, along) else {
        return layout_text(fonts, text);
    };
    let OnLine { layout, way } = &mut on;
    if layout.styles.len() != layout.chars.len() {
        let plain = layout.chars.iter().map(|c| CharacterStyle::plain(c.paint));
        layout.styles = plain.collect();
    }
    let high = layout.lines.first().map_or(0.0, |l| l.baseline);
    for (c, style) in layout.chars.iter().zip(&mut layout.styles) {
        // (It stands on the line with the middle of its own width.)
        let middle = c.origin.x + (c.advance - c.tracking - c.kern) / 2.0;
        let (at, along) = way.line.at(way.down(middle));
        let place = Affine::translate(at.to_vec2())
            * Affine::rotate(along.atan2())
            * Affine::translate((-middle, -high));
        style.transform = place * style.transform;
    }
    on.layout
}

/// The outlines of its letters, in their colors.
pub fn drawn(fonts: &mut FontSystem, text: &TextDocument, along: Option<&Along>) -> Vec<DrawItem> {
    let layout = laid_out(fonts, text, along);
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

/// The fonts that are installed: for commands, which nobody gives any. Pictures are not drawn.
pub struct Installed;

impl Sources for Installed {
    fn text(
        &self,
        _: &PrimPath,
        text: &TextDocument,
        along: Option<&Along>,
    ) -> Option<Vec<DrawItem>> {
        ask_fonts(|fonts| {
            let all = drawn(fonts, text, along);
            (!all.is_empty()).then_some(all)
        })
    }

    fn picture(&self, _: &Stage, _: &PrimPath) -> Option<Arc<Picture>> {
        None
    }

    fn ink(&self, _: &PrimPath, _: [f64; 4]) -> Option<[f64; 3]> {
        None
    }
}
