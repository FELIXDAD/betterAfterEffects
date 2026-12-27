//! Kerning set to Optical: two characters are as far apart as their outlines look, whatever the
//! font says. After Effects 26.2.1 was measured from outside, with fonts of plain bars and with
//! 99 x 99 pairs of ten real ones (`tests/ae/optical.jsx`), in 1/1000 em:
//!
//! * The gap of a pair is the least one of the rows both characters have, or less where a corner
//!   comes nearer from another row (a step up or down counts as one aside), but only from the
//!   baseline to a little above the small letters: an r goes under the bar of a T, a dash not
//!   into a C. Without a common row it is the least of all rows, a step up counting a fifth.
//! * 0.55 of it goes, and 0.45 of the gap the font has between two O comes in its place (two o
//!   for a small letter of the Latin alphabet; of each character's own font).
//! * Straight sides are set farther apart than round ones: by what the gap of most rows (55 %)
//!   is more than the least between those two letters, and is not here.
//!
//! The strings of the test end up one to three pixels from AE's at size 80, where the widths of
//! the characters alone leave them 10 to 45 pixels wide.
use super::*;

/// The rows a side is known in, of 1/100 em, and where the lowest begins.
const ROWS: usize = 125;
const LOWEST: f64 = -250.;
const ROW: f64 = 10.;
/// No outline in a row.
const NONE: f32 = f32::INFINITY;
/// How much nearer than the least gap of its rows AE sets characters whatever the font.
const NEARER: f64 = 9.2;
/// Of the gap: what goes, and what the font's own gap has for it.
const OWN: f64 = 0.55;
const FONT: f64 = 0.45;
/// The gap between two O of a font without one.
const NO_LETTER: f64 = 144.;

/// The room beside an outline, row by row: from where the character begins to it, and from it to
/// where the next begins. With the nearer rows seen aslant, too: from all rows, and from those
/// of the small letters alone.
struct Sides {
    left: [f32; ROWS],
    right: [f32; ROWS],
    near: [[f32; ROWS]; 2],
    low: [[f32; ROWS]; 2],
}

/// `side` with each row as near as another is and the way there, `slope` for each step aside.
fn aslant(side: &[f32; ROWS], slope: f64) -> [f32; ROWS] {
    let (mut out, step) = (*side, (slope * ROW) as f32);
    for i in 1..ROWS {
        out[i] = out[i].min(out[i - 1] + step);
    }
    for i in (0..ROWS - 1).rev() {
        out[i] = out[i].min(out[i + 1] + step);
    }
    out
}

impl Sides {
    /// Those of an outline in units of 1/1000 em, in a character `advance` wide of a font whose
    /// small letters are `small` high.
    fn of(outline: &kurbo::BezPath, advance: f64, small: f64) -> Option<Self> {
        let (mut least, mut most) = ([f64::INFINITY; ROWS], [f64::NEG_INFINITY; ROWS]);
        let mut line = |a: Point, b: Point| {
            let (a, b) = if a.y <= b.y { (a, b) } else { (b, a) };
            let row = |y: f64| ((y - LOWEST) / ROW).floor().clamp(0., ROWS as f64 - 1.) as usize;
            let top = LOWEST + ROW * ROWS as f64;
            if b.y < LOWEST || a.y >= top {
                return;
            }
            for i in row(a.y)..=row(b.y) {
                let low = LOWEST + ROW * i as f64;
                let at = |y: f64| match b.y - a.y {
                    0. => (a.x, b.x),
                    height => {
                        let x = a.x + (y.clamp(a.y, b.y) - a.y) * (b.x - a.x) / height;
                        (x, x)
                    }
                };
                for x in [at(low).0, at(low).1, at(low + ROW).0] {
                    least[i] = least[i].min(x);
                    most[i] = most[i].max(x);
                }
            }
        };
        let (mut start, mut last) = (Point::ZERO, Point::ZERO);
        kurbo::flatten(outline, 1., |el| match el {
            kurbo::PathEl::MoveTo(p) => (start, last) = (p, p),
            kurbo::PathEl::LineTo(p) => {
                line(last, p);
                last = p;
            }
            kurbo::PathEl::ClosePath => {
                line(last, start);
                last = start;
            }
            _ => {}
        });
        if least.iter().all(|x| x.is_infinite()) {
            return None;
        }
        let left = least.map(|x| x as f32);
        let right = most.map(|x| {
            if x.is_finite() {
                (advance - x) as f32
            } else {
                NONE
            }
        });
        let of_small = |side: &[f32; ROWS]| {
            let mut low = *side;
            for (i, x) in low.iter_mut().enumerate() {
                let y = LOWEST + ROW * i as f64;
                if y < -2. * ROW || y >= small + 5. * ROW {
                    *x = NONE;
                }
            }
            aslant(&low, 1.)
        };
        Some(Self {
            near: [aslant(&left, 1.), aslant(&right, 1.)],
            low: [of_small(&left), of_small(&right)],
            left,
            right,
        })
    }

    /// The gap between this character and the next, and how much more it is in most of their
    /// common rows.
    fn gap(&self, next: &Self) -> (f64, Option<f64>) {
        let common = |y: &usize| self.right[*y] < NONE && next.left[*y] < NONE;
        let first = (0..ROWS).find(common);
        let Some((first, last)) = first.zip((0..ROWS).rev().find(common)) else {
            let steps = aslant(&next.left, 0.2);
            let gaps = self.right.iter().zip(steps).map(|(a, b)| a + b);
            return (f64::from(gaps.fold(NONE, f32::min)), None);
        };
        let rows = first..=last;
        let least = rows.clone().map(|y| {
            let corner = self.low[1][y] + next.low[0][y];
            corner.min(self.right[y] + next.left[y])
        });
        let least = least.fold(NONE, f32::min);
        let mut gaps = [0.; ROWS];
        let gaps = &mut gaps[rows];
        for (y, gap) in (first..).zip(gaps.iter_mut()) {
            *gap = (self.near[1][y] + next.near[0][y]).max(least);
        }
        gaps.sort_unstable_by(f32::total_cmp);
        let at = (gaps.len() - 1) as f64 * 0.55;
        let (i, part) = (at as usize, at.fract());
        let above = f64::from(gaps[(i + 1).min(gaps.len() - 1)]);
        let most = f64::from(gaps[i]) * (1. - part) + above * part;
        let least = f64::from(least);
        (least, Some((most - least).min(130.)))
    }
}

/// The gap between two O and that between two o, each with how much more it is in most rows.
/// And how high an x is.
#[derive(Clone, Copy)]
struct Letters {
    large: [f64; 2],
    small: [f64; 2],
    height: f64,
}

/// A character as it is set.
pub(super) struct Letter<'a> {
    pub font: &'a FontData,
    pub coords: &'a [NormalizedCoord],
    pub glyph: u32,
    pub c: char,
    /// Its size.
    pub em: f64,
}

impl Letter<'_> {
    fn face(&self) -> u64 {
        let mut h = FxHasher::default();
        (self.font.data.id(), self.font.index).hash(&mut h);
        self.coords.iter().for_each(|c| c.to_bits().hash(&mut h));
        h.finish()
    }

    /// Whether AE measures it by the o of its font.
    fn is_small(&self) -> bool {
        self.c.is_lowercase() && self.c < '\u{250}' && !matches!(self.c, 'ª' | 'º' | 'µ')
    }
}

/// What is known of fonts' characters and pairs.
#[derive(Default)]
pub(crate) struct Optical {
    sides: FxHashMap<(u64, u32, u64), Option<Box<Sides>>>,
    letters: FxHashMap<u64, Letters>,
    pairs: FxHashMap<u64, f64>,
}

impl Optical {
    /// What is added between `a` and `b`, the next in the line, in em of `a`.
    pub(super) fn kerning(&mut self, a: &Letter<'_>, b: &Letter<'_>) -> f64 {
        let (faces, times) = ([a.face(), b.face()], b.em / a.em.max(1e-6));
        let mut key = FxHasher::default();
        (faces, a.glyph, b.glyph, times.to_bits()).hash(&mut key);
        (a.is_small(), b.is_small()).hash(&mut key);
        let key = key.finish();
        if let Some(known) = self.pairs.get(&key) {
            return *known;
        }
        // (3 KB a character.)
        if self.sides.len() > 2048 {
            self.sides.clear();
        }
        if self.pairs.len() > 1 << 16 {
            self.pairs.clear();
        }
        let kerning = self.measure([a, b], faces, times).unwrap_or(0.) / 1000.;
        self.pairs.insert(key, kerning);
        kerning
    }

    fn measure(&mut self, [a, b]: [&Letter<'_>; 2], faces: [u64; 2], times: f64) -> Option<f64> {
        let letters = [(a, faces[0], 1.), (b, faces[1], times)].map(|(l, face, times)| {
            let of = *(self.letters.entry(face)).or_insert_with(|| letters(l.font, l.coords));
            let font = if l.is_small() { of.small } else { of.large };
            let sides = self.sides.entry((face, l.glyph, times.to_bits()));
            let glyph = GlyphId::new(l.glyph);
            sides.or_insert_with(|| sides_of(l.font, l.coords, glyph, times, of.height));
            font.map(|x| x * times)
        });
        let known = |face, l: &Letter<'_>, times: f64| {
            let sides = self.sides.get(&(face, l.glyph, times.to_bits()))?;
            sides.as_deref()
        };
        let (a, b) = (known(faces[0], a, 1.)?, known(faces[1], b, times)?);
        let (gap, more) = a.gap(b);
        let [font, round] = [0, 1].map(|i| (letters[0][i] + letters[1][i]) / 2.);
        let apart = more.map_or(0., |more| (0.34 * (round - more)).max(0.));
        let kerning = FONT * font - OWN * gap - NEARER * (1. + times) / 2. + apart;
        Some(kerning.clamp(-1000., 1000.))
    }
}

/// The outline of `glyph` in 1/1000 em, `times` larger, and its advance.
fn outline_of(
    font: &FontData,
    coords: &[NormalizedCoord],
    glyph: GlyphId,
    times: f64,
) -> Option<(kurbo::BezPath, f64)> {
    let font = skrifa::FontRef::from_index(font.data.as_ref(), font.index).ok()?;
    let em = f64::from(
        font.metrics(Size::unscaled(), LocationRef::new(coords))
            .units_per_em,
    );
    let location = LocationRef::new(coords);
    let mut pen = crate::outline::KurboPen(kurbo::BezPath::new());
    let settings = skrifa::outline::DrawSettings::unhinted(Size::unscaled(), location);
    let outlines = font.outline_glyphs();
    outlines.get(glyph)?.draw(settings, &mut pen).ok()?;
    let advance = font
        .glyph_metrics(Size::unscaled(), location)
        .advance_width(glyph)?;
    let scale = 1000. / em.max(1.) * times;
    Some((Affine::scale(scale) * pen.0, f64::from(advance) * scale))
}

fn sides_of(
    font: &FontData,
    coords: &[NormalizedCoord],
    glyph: GlyphId,
    times: f64,
    small: f64,
) -> Option<Box<Sides>> {
    let (outline, advance) = outline_of(font, coords, glyph, times)?;
    Sides::of(&outline, advance, small * times).map(Box::new)
}

fn letters(font: &FontData, coords: &[NormalizedCoord]) -> Letters {
    let glyph = |c: char| {
        let known = skrifa::FontRef::from_index(font.data.as_ref(), font.index).ok()?;
        known.charmap().map(c)
    };
    let x = glyph('x').and_then(|x| outline_of(font, coords, x, 1.));
    let height = x.map_or(500., |(x, _)| kurbo::Shape::bounding_box(&x).y1);
    let between = |c: char| {
        let sides = sides_of(font, coords, glyph(c)?, 1., height)?;
        Some(sides.gap(&sides))
    };
    let (large, small) = (between('O'), between('o'));
    let of = |letter: Option<(f64, Option<f64>)>| {
        letter.map_or([NO_LETTER, 0.], |(gap, more)| [gap, more.unwrap_or(0.)])
    };
    Letters {
        large: of(large),
        small: of(small.or(large)),
        height,
    }
}
