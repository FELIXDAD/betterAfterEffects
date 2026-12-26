//! Vertical-rl composition. Parley supplies font fallback, styled glyph clusters
//! and hard breaks. Columns wrap at Unicode line-break opportunities, using the
//! vertical advances of the shaped glyphs and an indivisible cell for tate-chu-yoko.
//!
//! Where AE 26.2.1 puts them (`sourceRectAtTime`): upright characters are
//! centred on the column; a sideways letter has the middle of its font's
//! capitals (half the height of `H`) there. The first column of a box is as far
//! from its edge as the ascenders (`d`) then reach, and a column shows while
//! 0.45 of them still fit on its other side. Horizontal Scale is the screen's
//! horizontal one for sideways letters too.
use super::*;
use bae_model::BaselineDirection;
use icu_properties::{CodePointMapData, props::VerticalOrientation};
use icu_segmenter::LineSegmenter;
use skrifa::raw::TableProvider;

pub(super) fn vertical_forms(c: char) -> bool {
    orientation(c) != VerticalOrientation::Rotated
}

fn orientation(c: char) -> VerticalOrientation {
    CodePointMapData::<VerticalOrientation>::new().get(c)
}

/// How much of the ascenders' height has to fit to the left of a column.
const FITS: f64 = 0.45;

/// Lengths at the character's size, without its scales.
#[derive(Clone, Copy)]
struct Metrics {
    rotate: bool,
    word_char: bool,
    combine: bool,
    em: f64,
    /// Horizontal and Vertical Scale as factors.
    scale: [f64; 2],
    /// Half the height of the font's capitals: a sideways baseline is as far
    /// to the left of the column's centre.
    middle: f64,
    /// The height of the font's ascenders.
    ascender: f64,
    advance: f64,
    origin_y: f64,
    spacing: f64,
    /// How much of the space beside it goes, from 0 to 1.
    tsume: f64,
    leading: f64,
}

struct Cell {
    chars: Range<usize>,
    advance: f64,
    em: f64,
    /// How far it reaches to the right of the column's centre.
    right: f64,
    ascender: f64,
    leading: f64,
    trailing: f64,
    break_before: bool,
    word_char: bool,
}

pub(super) fn compose(layout: &mut TextLayout, doc: &TextDocument) {
    let mut bytes: Vec<_> = doc.text.char_indices().map(|(b, _)| b).collect();
    bytes.push(doc.text.len());
    let break_points: Vec<_> = LineSegmenter::new_for_non_complex_scripts(Default::default())
        .segment_str(&doc.text)
        .collect();
    let first = |c: &TextChar| {
        doc.text[bytes[c.source.start]..]
            .chars()
            .next()
            .unwrap_or(' ')
    };
    apple_vertical_forms(&mut layout.runs, |i| {
        let c = &layout.chars[i];
        doc.style_at(c.source.start).baseline_direction != BaselineDirection::TateChuYoko
            && vertical_forms(first(c))
    });
    let metrics = cluster_metrics(layout, doc, first);
    let mut placements = vec![(Affine::IDENTITY, Vec2::ZERO); layout.chars.len()];
    let mut visible = 0;
    let mut paragraph_start = 0;
    for hard_line in std::mem::take(&mut layout.lines) {
        let range = hard_line.chars.clone();
        let start = layout
            .chars
            .get(range.start)
            .map_or(bytes.len() - 1, |c| c.source.start);
        let paragraph = doc.paragraph_at(start);
        let starts_paragraph = start == paragraph_start;
        let cells = make_cells(layout, range.clone(), &metrics, &bytes, &break_points);
        let mut from = 0;
        loop {
            let first_column = starts_paragraph && from == 0;
            let indent = paragraph.left_indent
                + if first_column {
                    paragraph.first_line_indent
                } else {
                    0.
                };
            let available = layout
                .box_rect
                .map(|r| (r.height() - indent - paragraph.right_indent).max(1.));
            let end = from + column_end(&cells[from..], available);
            let group = &cells[from..end];
            let default = doc.style_at(start);
            let em = group
                .iter()
                .map(|c| c.em)
                .reduce(f64::max)
                .unwrap_or_else(|| size(default));
            let leading = group
                .iter()
                .map(|c| c.leading)
                .reduce(f64::max)
                .unwrap_or_else(|| default.leading.unwrap_or(AUTO_LEADING * default.font_size));
            let gap = if first_column {
                match start {
                    0 => 0.,
                    start => paragraph.space_before + doc.paragraph_at(start - 1).space_after,
                }
            } else {
                0.
            };
            let widest = |side: fn(&Cell) -> f64| {
                let drawn = |c: &&Cell| layout.chars[c.chars.start].kind != CharKind::LineBreak;
                group.iter().filter(drawn).map(side).reduce(f64::max)
            };
            let right = widest(|c| c.right).unwrap_or(em / 2.);
            let left = widest(|c| c.ascender).unwrap_or(em) * FITS;
            let column = layout.lines.last().map_or_else(
                || layout.box_rect.map_or(0., |r| r.x1 - right),
                |l| l.baseline - leading,
            ) - gap;
            if layout.box_rect.is_some_and(|r| column - left < r.x0 - 1e-6) {
                layout.overset = true;
                break;
            }
            let ink_end = group
                .iter()
                .rposition(|c| layout.chars[c.chars.start].kind == CharKind::Glyph);
            // As far down as it gets: with much Tsume a mark takes less than no
            // room, and what follows it starts higher up (AE).
            let width = ink_end.map_or(0., |k| {
                let (mut y, mut far) = (0., 0_f64);
                for cell in &group[..k] {
                    y += cell.advance;
                    far = far.max(y);
                }
                far.max(y + group[k].advance - group[k].trailing)
            });
            let alignment = Justification::from_token(&paragraph.justification);
            let width = if end == cells.len() && alignment.simple() != Justification::Left {
                width + ink_end.map_or(0., |k| column_kern(layout, doc, &metrics, group, k))
            } else {
                width
            };
            let justify = available.is_some()
                && alignment.is_justify()
                && (end < cells.len() || alignment == Justification::JustifyAll);
            // Kerning before the first character of all: more room there.
            let before = if first_column && start == 0 {
                size(&doc.style) * doc.first_kerning / 1000.
            } else {
                0.
            };
            let slack = available.unwrap_or(0.) - width - before;
            let extra = if justify {
                slack.max(0.) / ink_end.unwrap_or(0).max(1) as f64
            } else {
                0.
            };
            let mut y = layout.box_rect.map_or(0., |r| r.y0)
                + indent
                + before
                + if justify {
                    0.
                } else {
                    match alignment.simple() {
                        Justification::Center => slack / 2.,
                        Justification::Right => slack,
                        _ => 0.,
                    }
                };
            let top = y;
            let char_start = group.first().map_or(range.start, |c| c.chars.start);
            for cell in group {
                place_cell(
                    &mut layout.chars,
                    cell,
                    &metrics,
                    &mut placements,
                    hard_line.baseline,
                    layout.lines.len(),
                    Point::new(column, y),
                );
                y += cell.advance + extra;
            }
            visible = group.last().map_or(char_start, |c| c.chars.end);
            layout.lines.push(TextLine {
                leading: 0.,
                em_top: 0.,
                baseline: column,
                x: top,
                width: if justify {
                    width + extra * ink_end.unwrap_or(0) as f64
                } else {
                    width
                },
                ascent: em / 2.,
                descent: em / 2.,
                chars: char_start..visible,
                anchor: alignment.growth(),
            });
            if end == cells.len() {
                break;
            }
            from = end;
        }
        if layout.overset {
            break;
        }
        if let Some(last) = range.last().map(|i| &layout.chars[i])
            && matches!(first(last), '\r' | '\n')
        {
            paragraph_start = last.source.end;
        }
    }
    layout.chars.truncate(visible);
    place_glyphs(layout, &placements);
}

/// What the font kerns the sideways letter `last` of `group` with the end of its
/// paragraph, as along a line ([`line_end`]).
fn column_kern(
    layout: &TextLayout,
    doc: &TextDocument,
    metrics: &[Metrics],
    group: &[Cell],
    last: usize,
) -> f64 {
    let ends = |c: &Cell| layout.chars[c.chars.start].kind == CharKind::LineBreak;
    let i = group[last].chars.start;
    let source = layout.chars[i].source.start;
    let style = doc.style_at(source);
    if !group[last + 1..].iter().all(ends)
        || !metrics[i].rotate
        || !proportional::automatic(style, true)
    {
        return 0.;
    }
    let mut runs = layout.runs.iter();
    let run = runs.find(|r| r.glyphs.iter().any(|g| g.char_index == i));
    let kerned = run.zip(doc.text.chars().nth(source)).map(|(run, c)| {
        let coords = run.normalized_coords.iter();
        let coords: Vec<_> = coords.map(|&v| NormalizedCoord::from_bits(v)).collect();
        proportional::before_space(&run.font, &coords, c)
    });
    kerned.unwrap_or(0.) * metrics[i].em * metrics[i].scale[1]
}

/// Vertical forms of the characters `upright` holds for, in fonts that have them
/// in Apple's `morx` table alone (STHeiti): shaping applies those to vertical
/// lines only, and these are shaped horizontally.
fn apple_vertical_forms(runs: &mut [GlyphRun], upright: impl Fn(usize) -> bool) {
    use skrifa::raw::tables::morx::SubtableKind;
    for run in runs {
        let Ok(font) = skrifa::FontRef::from_index(run.font.data.as_ref(), run.font.index) else {
            continue;
        };
        let (Err(_), Ok(morx)) = (font.gsub(), font.morx()) else {
            continue;
        };
        let forms: Vec<_> = morx
            .chains()
            .iter()
            .flatten()
            .flat_map(|chain| chain.subtables().iter())
            .flatten()
            .filter(|t| t.is_vertical() && !t.is_all_directions())
            .filter_map(|t| match t.kind() {
                Ok(SubtableKind::NonContextual(forms)) => Some(forms),
                _ => None,
            })
            .collect();
        for g in run.glyphs.iter_mut().filter(|g| upright(g.char_index)) {
            for forms in &forms {
                let form = u16::try_from(g.id).ok().and_then(|id| forms.value(id).ok());
                if let Some(form) = form.filter(|form| *form != 0) {
                    g.id = form.into();
                }
            }
        }
    }
}

fn cluster_metrics(
    layout: &TextLayout,
    doc: &TextDocument,
    first: impl Fn(&TextChar) -> char,
) -> Vec<Metrics> {
    let mut metrics: Vec<_> = layout
        .chars
        .iter()
        .map(|c| {
            let style = doc.style_at(c.source.start);
            let vo = orientation(first(c));
            let sideways = matches!(
                vo,
                VerticalOrientation::Rotated | VerticalOrientation::TransformedRotated
            );
            let em = size(style);
            Metrics {
                word_char: first(c).is_alphanumeric(),
                // A space takes its width along the column, among upright
                // letters too (AE).
                rotate: sideways
                    && (style.baseline_direction == BaselineDirection::Default
                        || c.kind == CharKind::Space),
                combine: vo == VerticalOrientation::Rotated
                    && c.kind != CharKind::LineBreak
                    && style.baseline_direction == BaselineDirection::TateChuYoko,
                em,
                scale: [style.horizontal_scale, style.vertical_scale]
                    .map(|v| (v / 100.).clamp(0.01, 100.)),
                middle: em * 0.36,
                ascender: em * 0.72,
                origin_y: em * 0.86,
                advance: em,
                spacing: spacing(style),
                tsume: style.tsume / 100.,
                leading: style
                    .leading
                    .filter(|v| *v > 0.)
                    .unwrap_or(AUTO_LEADING * style.font_size),
            }
        })
        .collect();
    let mut fonts: Vec<(&GlyphRun, Option<proportional::Proportional>)> = Vec::new();
    for run in &layout.runs {
        let Ok(font) = skrifa::FontRef::from_index(run.font.data.as_ref(), run.font.index) else {
            continue;
        };
        let coords: Vec<_> = run
            .normalized_coords
            .iter()
            .map(|&v| NormalizedCoord::from_bits(v))
            .collect();
        let location = LocationRef::new(&coords);
        // In font units, for the size of each character.
        let fm = font.metrics(Size::unscaled(), location);
        let gm = font.glyph_metrics(Size::unscaled(), location);
        let cmap = font.charmap();
        let height = |letter: char| {
            let bounds = cmap.map(letter).and_then(|id| gm.bounds(id));
            bounds.map(|b| f64::from(b.y_max)).filter(|h| *h > 0.)
        };
        let ascent = f64::from(fm.ascent);
        let ascender = height('d').unwrap_or(ascent);
        let capitals = height('H').or_else(|| fm.cap_height.map(f64::from));
        let middle = capitals.unwrap_or(ascent * 0.8) / 2.;
        let vorg = font.vorg().ok();
        let vmtx = font.vmtx().ok();
        for group in run.glyphs.chunk_by(|a, b| a.char_index == b.char_index) {
            let g = group[0];
            let id = GlyphId::new(g.id);
            let m = &mut metrics[g.char_index];
            let units = m.em / f64::from(fm.units_per_em.max(1));
            let ch = first(&layout.chars[g.char_index]);
            if orientation(ch) == VerticalOrientation::TransformedRotated
                && cmap.map(ch) != Some(id)
            {
                m.rotate = false;
            }
            m.middle = middle * units;
            m.ascender = ascender * units;
            m.origin_y = vorg
                .as_ref()
                .map(|v| f64::from(v.vertical_origin_y(id)))
                .or_else(|| {
                    Some(
                        f64::from(gm.bounds(id)?.y_max)
                            + f64::from(vmtx.as_ref()?.side_bearing(id)?),
                    )
                })
                .map_or(m.em / 2. + m.middle, |y| y * units);
            if let Some(advance) = vmtx.as_ref().and_then(|v| v.advance(id)) {
                m.advance = f64::from(advance) * units;
            }
            // Tsume takes that much of the space above and below it.
            if let Some(bounds) = gm
                .bounds(id)
                .filter(|b| m.tsume > 0. && !m.rotate && b.y_max > b.y_min)
            {
                let above = (m.origin_y - f64::from(bounds.y_max) * units).max(0.);
                let below = (m.advance - m.origin_y + f64::from(bounds.y_min) * units).max(0.);
                m.advance -= m.tsume * (above + below);
                m.origin_y -= m.tsume * above;
            }
        }
        // The upright characters one after another that are kerned automatically.
        let source = |i: usize| layout.chars[i].source.start;
        let automatic = |i: usize| proportional::automatic(doc.style_at(source(i)), true);
        let upright = |i: usize| !metrics[i].rotate && !metrics[i].combine && automatic(i);
        let mut chars: Vec<_> = run.glyphs.iter().map(|g| g.char_index).collect();
        chars.dedup();
        let same =
            |of: &GlyphRun| of.font == run.font && of.normalized_coords == run.normalized_coords;
        if !fonts.iter().any(|(of, _)| same(of)) {
            let font = proportional::Proportional::of(&run.font, &coords, true);
            fonts.push((run, font));
        }
        let font = fonts
            .iter()
            .find(|(of, _)| same(of))
            .and_then(|f| f.1.as_ref());
        let mut changes = Vec::new();
        for group in chars.chunk_by(|a, b| upright(*a) == upright(*b)) {
            if let Some(font) = font.filter(|_| upright(group[0])) {
                let text: Vec<_> = group
                    .iter()
                    .map(|i| (first(&layout.chars[*i]), *i))
                    .collect();
                changes
                    .extend(font.changes(&text, |i| !proportional::is_whole(doc, source(i), true)));
            }
        }
        for (i, change) in changes {
            let m = &mut metrics[i];
            m.advance -= change.less * m.em;
            m.origin_y -= change.back * m.em;
        }
    }
    metrics
}

fn make_cells(
    layout: &TextLayout,
    range: Range<usize>,
    metrics: &[Metrics],
    bytes: &[usize],
    break_points: &[usize],
) -> Vec<Cell> {
    let mut cells = Vec::new();
    let mut i = range.start;
    while i < range.end {
        let begin = i;
        i += 1;
        if metrics[begin].combine {
            while i < range.end && metrics[i].combine {
                i += 1;
            }
        }
        let c = &layout.chars[begin];
        let group = &metrics[begin..i];
        let em = group.iter().map(|m| m.em).fold(0., f64::max);
        let leading = group.iter().map(|m| m.leading).fold(0., f64::max);
        let m = metrics[begin];
        let trailing = if c.kind == CharKind::LineBreak {
            0.
        } else {
            metrics[i - 1].spacing
        };
        let advance = if c.kind == CharKind::LineBreak {
            0.
        } else if m.combine {
            em * m.scale[1] + trailing
        } else if m.rotate {
            // Shaped at the horizontal scale, along the column now.
            (c.advance - m.spacing) * m.scale[1] / m.scale[0] + trailing
        } else {
            m.advance * m.scale[1] + trailing
        };
        cells.push(Cell {
            chars: begin..i,
            advance,
            em,
            right: group
                .iter()
                .map(|m| m.ascender - m.middle)
                .fold(0., f64::max),
            ascender: group.iter().map(|m| m.ascender).fold(0., f64::max),
            leading,
            trailing,
            word_char: m.word_char,
            break_before: break_points.binary_search(&bytes[c.source.start]).is_ok(),
        });
    }
    cells
}

fn column_end(cells: &[Cell], available: Option<f64>) -> usize {
    let Some(height) = available else {
        return cells.len();
    };
    let mut width = 0.;
    let mut last_break = None;
    for (i, cell) in cells.iter().enumerate() {
        if i > 0 && cell.break_before {
            last_break = Some(i);
        }
        width += cell.advance;
        if width - cell.trailing > height && i > 0 {
            if let Some(at) = last_break {
                return at;
            }
            // Break an overlong word at a cluster boundary. Keep
            // upright punctuation attached according to Unicode line breaking.
            if cell.word_char && cells[i - 1].word_char {
                return i;
            }
        }
    }
    cells.len()
}

fn place_glyphs(layout: &mut TextLayout, placements: &[(Affine, Vec2)]) {
    for mut run in std::mem::take(&mut layout.runs) {
        let mut glyphs = std::mem::take(&mut run.glyphs);
        glyphs.retain(|g| g.char_index < layout.chars.len());
        for batch in
            glyphs.chunk_by_mut(|a, b| placements[a.char_index].0 == placements[b.char_index].0)
        {
            let mut placed = run.clone();
            placed.basis = placements[batch[0].char_index].0 * run.basis;
            for glyph in batch.iter_mut() {
                let (basis, offset) = placements[glyph.char_index];
                let p = basis * Point::new(f64::from(glyph.x), f64::from(glyph.y)) + offset;
                glyph.x = p.x as f32;
                glyph.y = p.y as f32;
            }
            placed.glyphs.extend_from_slice(batch);
            layout.runs.push(placed);
        }
    }
}

fn place_cell(
    chars: &mut [TextChar],
    cell: &Cell,
    metrics: &[Metrics],
    placements: &mut [(Affine, Vec2)],
    old_baseline: f64,
    line: usize,
    position: Point,
) {
    let Point { x: column, y } = position;
    let combined = metrics[cell.chars.start].combine;
    let natural: f64 = chars[cell.chars.clone()]
        .iter()
        .map(|c| c.advance)
        .sum::<f64>()
        - cell.trailing;
    let mut left = column - natural / 2.;
    for i in cell.chars.clone() {
        let c = &mut chars[i];
        let m = metrics[i];
        let old = c.origin;
        let shift = old_baseline - old.y;
        let center = column + shift;
        let ink_width = (c.advance - m.spacing).max(0.);
        let [h, v] = m.scale;
        let (basis, origin) = if combined {
            let down = ((cell.em - m.em) / 2. + m.origin_y) * v;
            let origin = Point::new(left + shift, y + down);
            c.origin = Point::new(left + shift, y + cell.em * v / 2.);
            left += c.advance;
            c.combined_em = Some(cell.em);
            (Affine::IDENTITY, origin)
        } else {
            c.origin = Point::new(center, y);
            c.advance = cell.advance;
            if m.rotate {
                // Its two scales change places with its sides.
                (
                    Affine::new([0., v / h, -h / v, 0., 0., 0.]),
                    Point::new(center - m.middle * h, y),
                )
            } else {
                (
                    Affine::IDENTITY,
                    Point::new(center - ink_width / 2., y + m.origin_y * v),
                )
            }
        };
        c.line = line;
        placements[i] = (basis, origin - basis * old);
    }
}
