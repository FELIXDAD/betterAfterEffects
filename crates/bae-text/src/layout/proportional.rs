//! Automatic kerning of characters as wide as the em (AE 26.2.1): the font's
//! proportional metrics (`palt`, along a column `vpal`) with its pairs (`kern`,
//! `vkrn`). A font without the first keeps its kana and punctuation as wide.
//!
//! A character is proportional while both gaps beside it are kerned
//! automatically: what comes after one set by hand has its whole width, and its
//! pair with the next all the same.
use super::*;
use bae_model::AutoKern;
use harfrust::{Buffer, Direction, Feature, Font, ShapeOptions, ShaperFont, Tag};
use skrifa::raw::TableProvider;

/// Whether the gap after a character of `style` is the font's. Optical kerning
/// is AE's own: along a line the font's metrics are the nearest to it, in a
/// column it leaves characters as wide as the em alone.
pub(super) fn automatic(style: &TextStyle, vertical: bool) -> bool {
    style.kerning == 0.
        && match style.auto_kern {
            AutoKern::Metrics => true,
            AutoKern::Optical => !vertical,
            AutoKern::None => false,
        }
}

/// Whether character `at`, kerned automatically itself, has its whole width
/// for the gap before it.
pub(super) fn is_whole(doc: &TextDocument, at: usize, vertical: bool) -> bool {
    if !automatic(doc.style_at(at), vertical) {
        return false;
    }
    if at == 0 {
        return doc.first_kerning != 0.;
    }
    // A paragraph starts afresh.
    !automatic(doc.style_at(at - 1), vertical)
        && !matches!(doc.text.chars().nth(at - 1), Some('\n' | '\r'))
}

/// What proportional metrics do to a character, in em.
#[derive(Clone, Copy, Default)]
pub(super) struct Change {
    /// How far back it is drawn.
    pub back: f64,
    /// How much less room it takes.
    pub less: f64,
}

/// A font that has proportional metrics or, for columns, pairs of its own.
pub(super) struct Proportional {
    font: Font,
    vertical: bool,
}

impl Proportional {
    pub(super) fn of(font: &FontData, coords: &[NormalizedCoord], vertical: bool) -> Option<Self> {
        let (metrics, pairs) = tags(vertical);
        let known = skrifa::FontRef::from_index(font.data.as_ref(), font.index).ok()?;
        let features = known.gpos().and_then(|gpos| gpos.feature_list()).ok()?;
        let mut tags = features.feature_records().iter().map(|r| r.feature_tag());
        if !tags.any(|tag| tag == metrics || (vertical && tag == pairs)) {
            return None;
        }
        let (data, _) = font.data.clone().into_raw_parts();
        let font = Font::new(data, font.index)?;
        let coords = coords.iter().copied();
        Some(Self {
            font: font.instance_builder().normalized_coords(coords).build(),
            vertical,
        })
    }

    /// The changes of `text`, characters each with its index, one after
    /// another: the proportional metrics of those `proportional` holds for, and
    /// along a column the pairs, which are shaped as a line's before.
    pub(super) fn changes(
        &self,
        text: &[(char, usize)],
        proportional: impl Fn(usize) -> bool,
    ) -> Vec<(usize, Change)> {
        let mut buffer = Buffer::new();
        for (i, (c, _)) in (0..).zip(text) {
            buffer.push(u32::from(*c), i);
        }
        buffer.guess_segment_properties();
        buffer.set_direction(if self.vertical {
            Direction::TopToBottom
        } else {
            Direction::LeftToRight
        });
        let (metrics, pairs) = tags(self.vertical);
        let mut features = vec![
            Feature::new(metrics, 1, ..),
            Feature::new(pairs, u32::from(self.vertical), ..),
        ];
        // Up to and without its end, which `Feature::new` takes for the last one.
        let whole = |i: u32| Feature {
            tag: metrics,
            value: 0,
            start: i,
            end: i + 1,
        };
        let each = (0..).zip(text).filter(|(_, c)| !proportional(c.1));
        features.extend(each.map(|(i, _)| whole(i)));
        let font = ShaperFont::new(&self.font);
        let options = ShapeOptions::new().features(&features);
        if harfrust::shape(&font, &mut buffer, options).is_err() {
            return Vec::new();
        }
        let em = f64::from(self.font.units_per_em().max(1));
        let glyphs = buffer.glyph_infos().iter().zip(buffer.glyph_positions());
        let changed = glyphs.map(|(glyph, at)| {
            let id = GlyphId::new(glyph.glyph_id);
            // Up is forward in the font, and a column goes down.
            let [back, less] = if self.vertical {
                let origin = font.glyph_v_origin(id).1;
                [
                    at.y_offset + origin,
                    at.y_advance - font.glyph_v_advance(id),
                ]
            } else {
                [-at.x_offset, font.glyph_h_advance(id) - at.x_advance]
            };
            let change = Change {
                back: f64::from(back) / em,
                less: f64::from(less) / em,
            };
            (text[glyph.cluster as usize].1, change)
        });
        changed.collect()
    }
}

/// What the font kerns `c` with a space, in em: AE kerns the last character of
/// a paragraph so, whose line ends that much earlier.
pub(super) fn before_space(font: &FontData, coords: &[NormalizedCoord], c: char) -> f64 {
    let (data, _) = font.data.clone().into_raw_parts();
    let Some(font) = Font::new(data, font.index) else {
        return 0.;
    };
    let coords = coords.iter().copied();
    let font = font.instance_builder().normalized_coords(coords).build();
    let mut buffer = Buffer::new();
    buffer.push(u32::from(c), 0);
    buffer.push(u32::from(' '), 1);
    buffer.guess_segment_properties();
    buffer.set_direction(Direction::LeftToRight);
    let shaper = ShaperFont::new(&font);
    if harfrust::shape(&shaper, &mut buffer, ShapeOptions::new()).is_err() || buffer.len() != 2 {
        return 0.;
    }
    let glyph = GlyphId::new(buffer.glyph_infos()[0].glyph_id);
    let kerned = buffer.glyph_positions()[0].x_advance - shaper.glyph_h_advance(glyph);
    f64::from(kerned) / f64::from(font.units_per_em().max(1))
}

/// The features of proportional metrics and of pairs.
fn tags(vertical: bool) -> (Tag, Tag) {
    if vertical {
        (Tag::new(b"vpal"), Tag::new(b"vkrn"))
    } else {
        (Tag::new(b"palt"), Tag::new(b"kern"))
    }
}
