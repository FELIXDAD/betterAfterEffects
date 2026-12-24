//! Apply sampled AE animator groups after shaping and line breaking (AE-TXT-053..072).

use bae_anim::glam::{DMat4, DVec3};
use bae_anim::text_select::Place;
use bae_anim::{EvaluatedPrim, TextAnchor, text_select};
use bae_model::{PrimType, Value};
use bae_vector::paint::{Rgba, paint_color};
use kurbo::{Affine, Vec2};

use crate::{CharKind, TextLayout, TextPaint};

/// Glyph-space adjustment in layer coordinates, and paint after all animator groups.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterStyle {
    pub transform: Affine,
    pub paint: TextPaint,
    /// Applied to the composited character, including its stroke.
    pub opacity: f32,
    /// Per-character 3D: the character's whole transform in 3D (layer
    /// space, z away from the viewer) when it leaves the layer's plane
    /// (a z, X or Y Rotation); `None` when [`Self::transform`] is all of it.
    pub matrix_3d: Option<DMat4>,
    /// Animate Text > Blur, horizontal and vertical ([`blur_sigma`]), in
    /// layer pixels.
    pub blur: [f32; 2],
    /// The part of [`Self::transform`] along the line (Position x, Tracking):
    /// on a path it goes along the path.
    pub along: f64,
}

impl CharacterStyle {
    /// A character no animator changes.
    pub fn plain(paint: TextPaint) -> Self {
        Self {
            transform: Affine::IDENTITY,
            paint,
            opacity: 1.0,
            matrix_3d: None,
            blur: [0.0; 2],
            along: 0.0,
        }
    }
}

/// The standard deviation of a Blur of `v` pixels as drawn (times the layer's
/// scale), measured in AE 26.2.1 from 1 to 100: within 0.15.
pub fn blur_sigma(v: f64) -> f64 {
    0.3712 * v + 0.45 * v.clamp(0.0, 1.0)
}

/// The Blur whose deviation is `v`'s over `scale`: what a character that its
/// 3D matrix makes `scale` times larger is blurred with before (AE blurs it
/// in its plane at its size there).
pub(crate) fn blur_before(v: f32, scale: f64) -> f32 {
    let sigma = blur_sigma(f64::from(v)) / scale.max(1e-9);
    (match sigma > blur_sigma(1.0) {
        true => (sigma - 0.45) / 0.3712,
        false => sigma / blur_sigma(1.0),
    }) as f32
}

struct Adjustment {
    anchor: Vec2,
    position: Vec2,
    scale: Vec2,
    /// Per-character 3D: the z of Anchor Point, Position and Scale, and X
    /// and Y Rotation (radians).
    anchor_z: f64,
    position_z: f64,
    scale_z: f64,
    rotation_x: f64,
    rotation_y: f64,
    skew: f64,
    skew_axis: f64,
    rotation: f64,
    /// Space before and after the character (AE-TXT-064), each with the part of
    /// it that moves its line back (Line Anchor).
    before: Tracking,
    after: Tracking,
    opacity: f64,
    fill: Option<Rgba>,
    stroke: Option<crate::TextStroke>,
    /// Line Spacing selected on this character (averaged per line).
    line_spacing: Vec2,
    blur: Vec2,
}

/// Space that Tracking adds, and how much of it its line moves back by.
#[derive(Clone, Copy, Default)]
struct Tracking {
    amount: f64,
    back: f64,
}

impl Tracking {
    fn add(&mut self, amount: f64, anchor: f64) {
        self.amount += amount;
        self.back += amount * anchor;
    }
}

/// The colour changes of one animator: RGB (interpolative), then Hue,
/// Saturation and Brightness (additive, HSB), then Opacity (interpolative),
/// AE-TXT-062/063. `prefix` is `fill` or `stroke`.
struct ColorOps {
    rgb: Option<Rgba>,
    hue: f64,
    saturation: f64,
    brightness: f64,
    opacity: Option<f64>,
}

impl ColorOps {
    fn of(group: &EvaluatedPrim, prefix: &str) -> Self {
        let f = |name: &str| group.f64(&format!("animator:{prefix}_{name}"));
        ColorOps {
            rgb: match group.get(&format!("animator:{prefix}_color")) {
                Some(Value::Color(c)) => Some(paint_color(*c)),
                _ => None,
            },
            hue: f("hue").unwrap_or(0.0),
            saturation: f("saturation").unwrap_or(0.0) / 100.0,
            brightness: f("brightness").unwrap_or(0.0) / 100.0,
            opacity: f("opacity").map(|o| o / 100.0),
        }
    }

    /// `selection`: the color's red, green and blue take one component each,
    /// all else the first (AE 26.2.1; they differ under a Wiggly Selector).
    fn apply(&self, c: &mut Rgba, selection: [f64; 3]) {
        let m = selection[0];
        if let Some(target) = self.rgb {
            for ((channel, t), m) in c.iter_mut().zip(target).zip(selection) {
                *channel = (*channel + (t - *channel) * m as f32).clamp(0.0, 1.0);
            }
        }
        if self.hue != 0.0 || self.saturation != 0.0 || self.brightness != 0.0 {
            let (h, s, v) = rgb_to_hsv([c[0], c[1], c[2]]);
            let h = (h + self.hue * m).rem_euclid(360.0);
            let s = (s + self.saturation * m).clamp(0.0, 1.0);
            let v = (v + self.brightness * m).clamp(0.0, 1.0);
            let [r, g, b] = hsv_to_rgb(h, s, v);
            c[0] = r;
            c[1] = g;
            c[2] = b;
        }
        if let Some(o) = self.opacity {
            c[3] = (c[3] + (o as f32 - c[3]) * m as f32).clamp(0.0, 1.0);
        }
    }
}

/// Hue in degrees, saturation and value in 0–1.
fn rgb_to_hsv([r, g, b]: [f32; 3]) -> (f64, f64, f64) {
    let (r, g, b) = (f64::from(r), f64::from(g), f64::from(b));
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if max == 0.0 { 0.0 } else { d / max };
    (h, s, max)
}

fn hsv_to_rgb(h: f64, s: f64, v: f64) -> [f32; 3] {
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [(r + m) as f32, (g + m) as f32, (b + m) as f32]
}

fn token<'a>(p: &'a EvaluatedPrim, attr: &str, default: &'a str) -> &'a str {
    p.get(attr).and_then(Value::as_str).unwrap_or(default)
}

/// A 2D affine of layer space as a 4×4 matrix (z untouched).
pub(crate) fn affine_3d(a: Affine) -> DMat4 {
    let [a, b, c, d, e, f] = a.as_coeffs();
    DMat4::from_cols_array(&[a, b, 0., 0., c, d, 0., 0., 0., 0., 1., 0., e, f, 0., 1.])
}

/// The z of a 3D animator property.
fn z(p: &EvaluatedPrim, attr: &str, default: f64) -> f64 {
    match p.get(attr) {
        Some(Value::Vec3([_, _, z])) => *z,
        _ => default,
    }
}

fn vec2(p: &EvaluatedPrim, attr: &str, default: f64) -> Vec2 {
    match p.get(attr) {
        Some(Value::Vec3([x, y, _])) => Vec2::new(*x, *y),
        Some(Value::Vec2([x, y])) => Vec2::new(*x, *y),
        Some(Value::Float(v)) => Vec2::new(0.0, *v),
        _ => Vec2::new(default, default),
    }
}

/// One selector's value `s` for a character (`None`: not counted) taken into
/// its selection by the selectors above.
fn combine(mode: &str, selection: &mut Option<[f64; 3]>, s: Option<&[f64; 3]>) {
    if let Some(s) = s {
        *selection = Some(text_select::combine(mode, *selection, *s));
    } else if selection.is_none() {
        *selection = Some([text_select::initial(mode); 3]);
    }
}

/// Combine one selector into `values` in source order (AE-TXT-069): each
/// character takes the value of its unit (character, word or line) under the
/// selector's Based On. Tracking and rendering later walk visual order, which
/// can differ within bidirectional lines.
fn select(
    layout: &TextLayout,
    order: &[usize],
    s: &EvaluatedPrim,
    place: Place,
    values: &mut [Option<[f64; 3]>],
) {
    let based_on = text_select::based_on(s);
    let mut count: usize = 0;
    let mut in_word = false;
    let mut units = Vec::with_capacity(order.len());
    for &index in order {
        let c = &layout.chars[index];
        let unit = match (based_on, c.kind) {
            (_, CharKind::LineBreak) => None,
            ("characters_excluding_spaces", CharKind::Space) => None,
            ("lines", _) => Some(c.line),
            ("words", kind) => {
                if kind == CharKind::Glyph && !in_word {
                    count += 1;
                }
                count.checked_sub(1)
            }
            _ => {
                count += 1;
                Some(count - 1)
            }
        };
        in_word = c.kind == CharKind::Glyph;
        units.push(unit);
    }
    if based_on == "lines" {
        count = layout.lines.len();
    }
    // A selector BAE cannot evaluate leaves the selection as it is.
    let Some(unit_values) = text_select::unit_values(s, place, count) else {
        return;
    };
    let mode = text_select::mode(s);
    for (&index, unit) in order.iter().zip(units) {
        combine(
            mode,
            &mut values[index],
            unit.and_then(|u| unit_values.get(u)),
        );
    }
}

/// Shape a document and apply the evaluated animator groups for this frame.
pub fn layout_animated(
    fonts: &mut crate::FontSystem,
    doc: &bae_model::TextDocument,
    groups: &[EvaluatedPrim],
) -> TextLayout {
    layout_anchored(fonts, doc, groups, TextAnchor::default())
}

fn without_kerning(doc: &bae_model::TextDocument) -> bae_model::TextDocument {
    let mut doc = doc.clone();
    doc.edit_styles(0..usize::MAX, |s| s.auto_kern = bae_model::AutoKern::None);
    doc
}

/// Works out the kerning ([`crate::TextChar::kern`]) of `doc` laid out without
/// animators.
pub(crate) fn note_kerning(
    fonts: &mut crate::FontSystem,
    doc: &bae_model::TextDocument,
    layout: &mut TextLayout,
) {
    let plain = fonts.shaped(&without_kerning(doc), false);
    if plain.chars.len() == layout.chars.len() {
        for (c, plain) in layout.chars.iter_mut().zip(&plain.chars) {
            c.kern = c.advance - plain.advance;
        }
    }
}

/// [`layout_animated`] with the layer's More Options > Anchor Point Grouping
/// and Grouping Alignment.
pub fn layout_anchored(
    fonts: &mut crate::FontSystem,
    doc: &bae_model::TextDocument,
    groups: &[EvaluatedPrim],
    anchor: TextAnchor,
) -> TextLayout {
    let individual_chars = groups.iter().filter(|g| shown(g)).any(|g| {
        g.children.iter().any(|s| {
            s.prim_type == Some(PrimType::TEXT_SELECTOR)
                && shown(s)
                && matches!(
                    token(s, "based_on", "characters"),
                    "characters" | "characters_excluding_spaces"
                )
        })
    });
    // The document as it is (not with characters an animator replaces, which
    // change from frame to frame): shaped once ([`crate::FontSystem::shaped`]).
    let mut layout = fonts.shaped(doc, individual_chars);
    let unkerned = (!groups.is_empty()).then(|| {
        let plain = without_kerning(doc);
        fonts.shaped(&plain, individual_chars)
    });
    // How far kerning moves what follows each character.
    let kerns: Vec<f64> = match &unkerned {
        Some(u) if u.chars.len() == layout.chars.len() => layout
            .chars
            .iter()
            .zip(&u.chars)
            .map(|(c, u)| c.advance - u.advance)
            .collect(),
        _ => vec![0.0; layout.chars.len()],
    };
    for (c, kern) in layout.chars.iter_mut().zip(&kerns) {
        c.kern = *kern;
    }
    let replaced = replace_characters(doc, groups);
    if let (Some(r), Some(unkerned)) = (&replaced, &unkerned) {
        // What is replaced is not kerned (AE).
        let original = layout;
        layout = crate::layout::shape_text(fonts, &without_kerning(&r.doc), individual_chars);
        let first = r
            .first
            .as_ref()
            .map(|doc| crate::layout::shape_text(fonts, &without_kerning(doc), individual_chars));
        crate::layout::keep_room(
            &mut layout,
            &crate::layout::Rooms {
                doc,
                original: &original,
                unkerned,
                first: first.as_ref(),
                how: &r.how,
                blank: &r.blank,
            },
        );
    }
    let doc = replaced.as_ref().map_or(doc, |r| &r.doc);
    // Variable Font Axes: shaped again with each character's axes moved,
    // so its advance follows (AE: 0 leaves the axis as the font has it).
    let offsets = axis_offsets(doc, groups);
    if !offsets.is_empty() {
        let chars = doc.text.chars().count();
        let targets = crate::layout::axis_targets(&layout, chars, &offsets);
        if targets.iter().any(|t| !t.is_empty()) {
            layout = crate::layout::shape_text_varied(fonts, doc, individual_chars, &targets);
        }
    }
    apply_kerned(&mut layout, groups, anchor, &kerns);
    layout
}

/// What each character turns around (AE 26.2.1): the middle of its group on
/// the baseline, moved by the Grouping Alignment. A group is as wide as its
/// characters' advances, without the tracking and kerning (`kerns`) after the
/// last one and spaces at its ends. All is the drawn text's own box, up and
/// down too.
fn pivots(layout: &TextLayout, anchor: TextAnchor, kerns: &[f64]) -> Vec<Vec2> {
    use bae_model::AnchorGrouping;
    let vertical = layout.vertical();
    let [x, y] = anchor.alignment.map(|v| v / 100.0);
    if anchor.grouping == AnchorGrouping::All
        && let Some(ink) = layout.source_rect()
    {
        let half = ink.size().to_vec2() / 2.0;
        let at = ink.center().to_vec2() + Vec2::new(x * half.x, y * half.y);
        return vec![at; layout.chars.len()];
    }
    // The middle and half width of what is between two characters' ends.
    let span = |first: usize, last: usize| {
        let kern = kerns.get(last).copied().unwrap_or(0.0);
        let (first, last) = (&layout.chars[first], &layout.chars[last]);
        let along = if vertical && first.combined_em.is_none() {
            Vec2::new(0.0, 1.0)
        } else {
            Vec2::new(1.0, 0.0)
        };
        let start = first.origin.to_vec2();
        let end = last.origin.to_vec2() + along * (last.advance - kern - last.tracking);
        let half = (end - start).dot(along) / 2.0;
        (start + along * half, along * half)
    };
    let place = |(middle, half): (Vec2, Vec2), rise: f64| {
        let across = if half.y == 0.0 {
            Vec2::new(0.0, y * rise)
        } else {
            Vec2::new(x * rise, 0.0)
        };
        middle + Vec2::new(x * half.x, y * half.y) + across
    };
    let mut out: Vec<Vec2> = layout
        .chars
        .iter()
        .enumerate()
        .map(|(i, c)| place(span(i, i), c.rise))
        .collect();
    let group = |c: &crate::TextChar| match anchor.grouping {
        AnchorGrouping::Word => Some((c.line, c.word)),
        AnchorGrouping::Line => Some((c.line, 0)),
        _ => None,
    };
    let mut from = 0;
    for chars in layout
        .chars
        .chunk_by(|a, b| group(a).is_some() && group(a) == group(b))
    {
        let glyph = |c: &&crate::TextChar| c.kind == CharKind::Glyph;
        let first = chars.iter().position(|c| glyph(&c));
        let last = chars.iter().rposition(|c| glyph(&c));
        if let (Some(first), Some(last)) = (first, last)
            && group(&chars[first]).is_some()
        {
            let rise = chars
                .iter()
                .filter(glyph)
                .map(|c| c.rise)
                .fold(0.0, f64::max);
            let at = place(span(from + first, from + last), rise);
            out[from..from + chars.len()].fill(at);
        }
        from += chars.len();
    }
    out
}

/// The eye of an animator or a selector is on: off, it is as if it were not
/// there (AE 26.2.1), but for the numbering of the others.
fn shown(prim: &EvaluatedPrim) -> bool {
    prim.get("enabled") != Some(&Value::Bool(false))
}

/// Each animated axis and its offset per source character, by the animators'
/// selection.
fn axis_offsets(
    doc: &bae_model::TextDocument,
    groups: &[EvaluatedPrim],
) -> Vec<([u8; 4], Vec<f64>)> {
    let mut out: Vec<([u8; 4], Vec<f64>)> = Vec::new();
    for (index, g) in groups
        .iter()
        .filter(|g| g.prim_type == Some(PrimType::TEXT_ANIMATOR))
        .enumerate()
        .filter(|(_, g)| shown(g))
    {
        let axes: Vec<([u8; 4], f64)> = g
            .attrs
            .iter()
            .filter_map(|(k, v)| {
                let tag: [u8; 4] = k
                    .strip_prefix(bae_model::schema::TEXT_AXIS_PREFIX)?
                    .as_bytes()
                    .try_into()
                    .ok()?;
                Some((tag, v.as_f64()?))
            })
            .filter(|(_, v)| *v != 0.0)
            .collect();
        if axes.is_empty() {
            continue;
        }
        let weights = text_weights(g, index, &doc.text);
        for (tag, value) in axes {
            let at = match out.iter().position(|(t, _)| *t == tag) {
                Some(at) => at,
                None => {
                    out.push((tag, vec![0.0; weights.len()]));
                    out.len() - 1
                }
            };
            for (o, w) in out[at].1.iter_mut().zip(&weights) {
                *o += value * w;
            }
        }
    }
    out
}

/// Each character's selection by an animator's selectors, counted in the
/// text itself (Unicode scalars; lines are hard lines), first component.
fn text_weights(group: &EvaluatedPrim, animator: usize, text: &str) -> Vec<f64> {
    let mut weights = vec![None; text.chars().count()];
    let selectors = group
        .children
        .iter()
        .filter(|p| p.prim_type == Some(PrimType::TEXT_SELECTOR));
    for (selector, s) in selectors.enumerate().filter(|(_, s)| shown(s)) {
        let (units, count) = text_select::char_units(text, text_select::based_on(s));
        let place = Place { animator, selector };
        let Some(values) = text_select::unit_values(s, place, count) else {
            continue;
        };
        let mode = text_select::mode(s);
        for (w, unit) in weights.iter_mut().zip(units) {
            combine(mode, w, unit.and_then(|u| values.get(u)));
        }
    }
    // No selector: every character fully.
    weights
        .into_iter()
        .map(|w| w.map_or(1.0, |w| w[0]))
        .collect()
}

/// Where a character that stands in for another sits (Character Alignment,
/// AE-TXT-066).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CharacterAlignment {
    /// At the left (or top), in the middle or at the right (or bottom) of the
    /// other's room: the characters around it stay where they are.
    Start,
    Center,
    End,
    /// It takes the room it needs.
    AdjustKerning,
}

/// A document with characters replaced by its animators.
struct Replaced {
    doc: bae_model::TextDocument,
    /// How each character's replacement sits (`None`: not replaced).
    how: Vec<Option<CharacterAlignment>>,
    /// Control characters: AE draws nothing for them, in no room.
    blank: Vec<bool>,
    /// The document as the first animator to change each character has it,
    /// where a later one changes some again: they sit as those did.
    first: Option<bae_model::TextDocument>,
}

/// Character Offset and Character Value (AE-TXT-066) of the animators, one
/// after the other. Spaces and line breaks never change. `None` when nothing
/// changes.
fn replace_characters(doc: &bae_model::TextDocument, groups: &[EvaluatedPrim]) -> Option<Replaced> {
    let mut chars: Vec<char> = doc.text.chars().collect();
    let mut first = chars.clone();
    let mut how = vec![None; chars.len()];
    let mut blank = vec![false; chars.len()];
    for (index, g) in groups
        .iter()
        .filter(|g| g.prim_type == Some(PrimType::TEXT_ANIMATOR))
        .enumerate()
        .filter(|(_, g)| shown(g))
    {
        let offset = g.f64("animator:character_offset").unwrap_or(0.0);
        let value = g.f64("animator:character_value").unwrap_or(0.0).max(0.0) as u32;
        if offset == 0.0 && value == 0 {
            continue;
        }
        let full = token(g, "animator:character_range", "preserve_case_digits") == "full_unicode";
        let alignment = match token(g, "animator:character_alignment", "left_or_top") {
            "center" => CharacterAlignment::Center,
            "right_or_bottom" => CharacterAlignment::End,
            "adjust_kerning" => CharacterAlignment::AdjustKerning,
            _ => CharacterAlignment::Start,
        };
        let weights = text_weights(g, index, &doc.text);
        for (i, w) in weights.into_iter().enumerate() {
            let c = chars[i];
            if c.is_whitespace() || c == '\u{3}' {
                continue;
            }
            let new = if value != 0 {
                toward(c, value, w, full)
            } else {
                shifted(c as u32, nearest(offset * w), full)
            };
            if let Some(new) = new.filter(|new| *new != c) {
                blank[i] = new.is_control();
                chars[i] = if blank[i] { '\u{a0}' } else { new };
                if how[i].is_none() {
                    how[i] = Some(alignment);
                    first[i] = chars[i];
                }
            }
        }
    }
    how.iter().any(Option::is_some).then(|| {
        let with = |chars: Vec<char>| {
            let mut out = doc.clone();
            out.text = chars.into_iter().collect();
            out
        };
        Replaced {
            first: (first != chars).then(|| with(first)),
            doc: with(chars),
            how,
            blank,
        }
    })
}

/// The character at a code point; NUL, which draws nothing, where there is
/// none (AE).
fn at_code(code: i64) -> char {
    u32::try_from(code)
        .ok()
        .and_then(char::from_u32)
        .unwrap_or_default()
}

/// The whole number nearest `v`, halves upwards (AE: 2.5 is 3, −2.5 is −2).
fn nearest(v: f64) -> i64 {
    (v + 0.5).floor() as i64
}

/// `c` moved toward the character `value` by the selection `w`: through all
/// of Unicode, or (Preserve Case & Digits) through the letters, digits and
/// symbols only, first `c`'s own kind from it on, then `value`'s. Measured in
/// AE 26.2.1. `None` for no character.
fn toward(c: char, value: u32, w: f64, full_unicode: bool) -> Option<char> {
    if full_unicode {
        let from = f64::from(c as u32);
        return Some(at_code(nearest(from + (f64::from(value) - from) * w)));
    }
    let kind = |c: char| -> Option<Vec<char>> {
        Some(match c {
            'a'..='z' => ('a'..='z').collect(),
            'A'..='Z' => ('A'..='Z').collect(),
            '0'..='9' => ('0'..='9').collect(),
            c if c.is_ascii_punctuation() => SYMBOLS.iter().map(|b| char::from(*b)).collect(),
            _ => return None,
        })
    };
    let target = char::from_u32(value)?;
    let (own, other) = (kind(c)?, kind(target)?);
    let way = if own == other {
        own
    } else if target > c {
        [own, other].concat()
    } else {
        [other, own].concat()
    };
    let place = |c: char| way.iter().position(|w| *w == c);
    let (from, to) = (place(c)? as f64, place(target)? as f64);
    let at = nearest(from + (to - from) * w);
    usize::try_from(at).ok().and_then(|at| way.get(at).copied())
}

/// The ASCII symbols, in code order: one group of Preserve Case & Digits
/// (AE 26.2.1: Character Offset 1 turns `/` into `:`, `@` into `[`, `` ` ``
/// into `{` and `~` into `!`; 32 is a full turn).
const SYMBOLS: &[u8; 32] = b"!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~";

/// `cp` moved by `shift` code points: within its letter case, the digits or
/// the ASCII symbols (Preserve Case & Digits), else freely. `None` for no
/// character.
fn shifted(cp: u32, shift: i64, full_unicode: bool) -> Option<char> {
    let wrap = |first: u32, size: i64| {
        let k = (i64::from(cp - first) + shift).rem_euclid(size);
        char::from_u32(first + k as u32)
    };
    if !full_unicode {
        match char::from_u32(cp)? {
            'a'..='z' => return wrap('a' as u32, 26),
            'A'..='Z' => return wrap('A' as u32, 26),
            '0'..='9' => return wrap('0' as u32, 10),
            c if c.is_ascii_punctuation() => {
                let at = SYMBOLS.iter().position(|s| char::from(*s) == c)?;
                let k = (at as i64 + shift).rem_euclid(SYMBOLS.len() as i64);
                return Some(char::from(SYMBOLS[k as usize]));
            }
            _ => {}
        }
    }
    Some(at_code(i64::from(cp) + shift))
}

/// Replaces a layout's per-character styles using the evaluated groups at one time.
/// Original cluster positions remain available for editing and for sampling another frame.
pub fn apply_animators(layout: &mut TextLayout, groups: &[EvaluatedPrim], anchor: TextAnchor) {
    apply_kerned(layout, groups, anchor, &[]);
}

/// [`apply_animators`], with the kerning after each character.
fn apply_kerned(
    layout: &mut TextLayout,
    groups: &[EvaluatedPrim],
    anchor: TextAnchor,
    kerns: &[f64],
) {
    layout.styles.clear();
    if groups.is_empty() || layout.chars.is_empty() {
        return;
    }
    let mut order: Vec<_> = (0..layout.chars.len()).collect();
    order.sort_by_key(|&i| layout.chars[i].source.start);
    // A fill or stroke that is off takes part too when an animator has a
    // property of it (AE-TXT-062, 063).
    let has = |prefix: &str| {
        groups
            .iter()
            .any(|g| g.attrs.keys().any(|a| a.starts_with(prefix)))
    };
    let (fills, strokes) = (has("animator:fill_"), has("animator:stroke_"));
    let mut adjustments: Vec<_> = layout
        .chars
        .iter()
        .map(|c| Adjustment {
            anchor: Vec2::ZERO,
            position: Vec2::ZERO,
            scale: Vec2::new(1.0, 1.0),
            anchor_z: 0.0,
            position_z: 0.0,
            scale_z: 1.0,
            rotation_x: 0.0,
            rotation_y: 0.0,
            skew: 0.0,
            skew_axis: 0.0,
            rotation: 0.0,
            before: Tracking::default(),
            after: Tracking::default(),
            opacity: 1.0,
            fill: c.paint.fill.or(fills.then_some(c.paint.base.fill)),
            stroke: c.paint.stroke.or(strokes.then_some(c.paint.base.stroke)),
            line_spacing: Vec2::ZERO,
            blur: Vec2::ZERO,
        })
        .collect();
    for (animator, group) in groups
        .iter()
        .filter(|p| p.prim_type == Some(PrimType::TEXT_ANIMATOR))
        .enumerate()
        .filter(|(_, g)| shown(g))
    {
        let selectors = group
            .children
            .iter()
            .filter(|p| p.prim_type == Some(PrimType::TEXT_SELECTOR));
        let mut weights = vec![None; order.len()];
        for (selector, s) in selectors.enumerate().filter(|(_, s)| shown(s)) {
            let place = Place { animator, selector };
            select(layout, &order, s, place, &mut weights);
        }
        let anchor = vec2(group, "animator:anchor_point", 0.0);
        let position = vec2(group, "animator:position", 0.0);
        let scale = vec2(group, "animator:scale", 100.0) / 100.0;
        let skew = group.f64("animator:skew").unwrap_or(0.0);
        let skew_axis = group.f64("animator:skew_axis").unwrap_or(0.0);
        let rotation = group.f64("animator:rotation").unwrap_or(0.0).to_radians();
        let anchor_z = z(group, "animator:anchor_point", 0.0);
        let position_z = z(group, "animator:position", 0.0);
        let scale_z = z(group, "animator:scale", 100.0) / 100.0;
        let rotation_x = group.f64("animator:rotation_x").unwrap_or(0.0).to_radians();
        let rotation_y = group.f64("animator:rotation_y").unwrap_or(0.0).to_radians();
        let tracking = group.f64("animator:tracking").unwrap_or(0.0);
        let [before, after] = match token(group, "animator:tracking_type", "before_and_after") {
            "before" => [tracking, 0.0],
            "after" => [0.0, tracking],
            _ => [tracking / 2.0; 2],
        };
        // Without a Line Anchor the side the line is aligned to stays (AE).
        let line_anchor = group.f64("animator:line_anchor").map(|v| v / 100.0);
        let opacity = group.f64("animator:opacity").map(|v| v / 100.0);
        let fill = ColorOps::of(group, "fill");
        let stroke = ColorOps::of(group, "stroke");
        let stroke_width = group.f64("animator:stroke_width");
        let line_spacing = vec2(group, "animator:line_spacing", 0.0);
        let blur = match group.get("animator:blur") {
            Some(Value::Float(v)) => Vec2::new(*v, *v),
            _ => vec2(group, "animator:blur", 0.0),
        };
        // Vector properties take the selection's x, y and z, one-value ones
        // its first value (AE-TXT-053; a Wiggly Selector without Lock
        // Dimensions differs per component). No selector: fully.
        for ((adj, selection), c) in adjustments.iter_mut().zip(weights).zip(&layout.chars) {
            let selection = selection.unwrap_or([1.0; 3]);
            let [w, wy, wz] = selection;
            adj.anchor += Vec2::new(anchor.x * w, anchor.y * wy);
            adj.position += Vec2::new(position.x * w, position.y * wy);
            adj.scale.x *= 1.0 + (scale.x - 1.0) * w;
            adj.scale.y *= 1.0 + (scale.y - 1.0) * wy;
            adj.skew += skew * w;
            adj.skew_axis += skew_axis * w;
            adj.rotation += rotation * w;
            adj.anchor_z += anchor_z * wz;
            adj.position_z += position_z * wz;
            adj.scale_z *= 1.0 + (scale_z - 1.0) * wz;
            adj.rotation_x += rotation_x * w;
            adj.rotation_y += rotation_y * w;
            let anchor = line_anchor
                .or_else(|| layout.lines.get(c.line).map(|l| l.anchor))
                .unwrap_or(0.0);
            adj.before.add(before * w, anchor);
            adj.after.add(after * w, anchor);
            adj.line_spacing += Vec2::new(line_spacing.x * w, line_spacing.y * wy);
            adj.blur += Vec2::new(blur.x * w, blur.y * wy);
            if let Some(o) = opacity {
                adj.opacity += (o - adj.opacity) * w;
            }
            if let Some(c) = &mut adj.fill {
                fill.apply(c, selection);
            }
            if let Some(s) = &mut adj.stroke {
                stroke.apply(&mut s.color, selection);
                if let Some(width) = stroke_width {
                    s.width = (s.width + width * w).max(0.0);
                }
            }
        }
    }
    // Line Spacing (AE-TXT-065): each line moves by the average selected on
    // its characters, added up from the second line on.
    let lines = layout.lines.len().max(1);
    let mut per_line = vec![(Vec2::ZERO, 0usize); lines];
    for (c, adj) in layout.chars.iter().zip(&adjustments) {
        if let Some(l) = per_line.get_mut(c.line) {
            l.0 += adj.line_spacing;
            l.1 += 1;
        }
    }
    let mut line_offsets = vec![Vec2::ZERO; lines];
    for k in 1..lines {
        let (sum, n) = per_line[k];
        let average = if n == 0 { Vec2::ZERO } else { sum / n as f64 };
        line_offsets[k] = line_offsets[k - 1] + average;
    }
    // Line Anchor: each line moves back by the anchored part of the tracking
    // it gained, accumulated like the tracking itself.
    let mut line_anchor_shift = vec![0.0; lines];
    {
        let (mut acc, mut previous, mut line) = (0.0, 0.0, None);
        for (c, adj) in layout.chars.iter().zip(&adjustments) {
            if line == Some(c.line) {
                acc += previous + adj.before.back;
            } else {
                acc = 0.0;
                line = Some(c.line);
            }
            previous = adj.after.back;
            // Spaces at the end of a line hang outside it.
            if c.kind == crate::CharKind::Glyph
                && let Some(shift) = line_anchor_shift.get_mut(c.line)
            {
                *shift = acc;
            }
        }
    }
    let pivots = pivots(layout, anchor, kerns);
    let mut tracking = 0.0;
    let mut previous = 0.0;
    let mut line = None;
    for ((c, adj), pivot) in layout.chars.iter().zip(adjustments).zip(pivots) {
        if line == Some(c.line) {
            tracking += previous + adj.before.amount;
        } else {
            tracking = 0.0;
            line = Some(c.line);
        }
        previous = adj.after.amount;
        let axis = if layout.vertical() {
            Vec2::new(0., 1.)
        } else {
            Vec2::new(1., 0.)
        };
        let offset = line_offsets.get(c.line).copied().unwrap_or(Vec2::ZERO);
        let tracked = tracking - line_anchor_shift.get(c.line).copied().unwrap_or(0.0);
        // Skew leans along its axis: R(-axis) · shear · R(axis) (AE-TXT-058),
        // as in a shape group.
        let axis_angle = -adj.skew_axis.to_radians();
        let skew = Affine::rotate(axis_angle)
            * Affine::skew((-adj.skew.to_radians()).tan(), 0.0)
            * Affine::rotate(-axis_angle);
        let to = adj.position + axis * tracked + offset + pivot;
        let transform = Affine::translate(to)
            * Affine::rotate(adj.rotation)
            * skew
            * Affine::scale_non_uniform(adj.scale.x, adj.scale.y)
            * Affine::translate(-adj.anchor)
            * Affine::translate(-pivot);
        // Per-character 3D: the same, with AE's layer rotation order (X, Y,
        // then Z) and the z parts.
        let three_d = adj.anchor_z != 0.0
            || adj.position_z != 0.0
            || adj.scale_z != 1.0
            || adj.rotation_x != 0.0
            || adj.rotation_y != 0.0;
        let matrix_3d = three_d.then(|| {
            DMat4::from_translation(DVec3::new(to.x, to.y, adj.position_z))
                * DMat4::from_rotation_x(adj.rotation_x)
                * DMat4::from_rotation_y(adj.rotation_y)
                * DMat4::from_rotation_z(adj.rotation)
                * affine_3d(skew)
                * DMat4::from_scale(DVec3::new(adj.scale.x, adj.scale.y, adj.scale_z))
                * DMat4::from_translation(DVec3::new(
                    -adj.anchor.x - pivot.x,
                    -adj.anchor.y - pivot.y,
                    -adj.anchor_z,
                ))
        });
        let mut paint = c.paint;
        paint.fill = adj.fill.filter(|c| c[3] > 0.0);
        paint.stroke = adj.stroke.filter(|s| s.width > 0.0 && s.color[3] > 0.0);
        let opacity = adj.opacity.clamp(0.0, 1.0) as f32;
        layout.styles.push(CharacterStyle {
            transform,
            paint,
            opacity,
            matrix_3d,
            blur: [adj.blur.x.max(0.0) as f32, adj.blur.y.max(0.0) as f32],
            along: adj.position.dot(axis) + tracked,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The spread of an edge blurred in AE 26.2.1.
    #[test]
    fn blur_is_as_strong_as_ae() {
        let ae = [
            (1.0, 0.71),
            (4.0, 2.07),
            (8.0, 3.43),
            (32.0, 12.31),
            (100.0, 37.39),
        ];
        for (blur, sigma) in ae {
            assert!((blur_sigma(blur) - sigma).abs() < 0.2, "{blur}");
        }
        assert_eq!(blur_sigma(0.0), 0.0);
    }

    fn prim(ty: PrimType, attrs: &[(&str, Value)], children: Vec<EvaluatedPrim>) -> EvaluatedPrim {
        EvaluatedPrim {
            path: bae_model::PrimPath::new("/a").unwrap(),
            prim_type: Some(ty),
            attrs: attrs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
            children: children.into(),
        }
    }

    /// The eye of an animator and of a selector (AE 26.2.1): an animator that
    /// is off changes nothing; of one whose only selector is off, all text is
    /// selected, as if it had none.
    #[test]
    fn what_is_off_is_as_if_it_were_not_there() {
        let off = ("enabled", Value::Bool(false));
        let half = [("start", Value::Float(0.0)), ("end", Value::Float(50.0))];
        let text = |animator_on: bool, selector_on: bool| {
            let doc = bae_model::TextDocument::new("abcd", "ArialMT", 20.0);
            let mut selector = half.to_vec();
            if !selector_on {
                selector.push(off.clone());
            }
            let mut animator = vec![("animator:character_offset", Value::Float(1.0))];
            if !animator_on {
                animator.push(off.clone());
            }
            let selector = prim(PrimType::TEXT_SELECTOR, &selector, Vec::new());
            let group = prim(PrimType::TEXT_ANIMATOR, &animator, vec![selector]);
            replace_characters(&doc, &[group]).map(|r| r.doc.text)
        };
        assert_eq!(text(true, true).as_deref(), Some("bccd"));
        assert_eq!(text(true, false).as_deref(), Some("bcde"));
        assert_eq!(text(false, true), None);
    }

    /// Adobe's examples (AE-TXT-066): Character Offset 5 turns "offset" into
    /// "tkkxjy"; Character Value 65 turns "value" into "AAAAA".
    #[test]
    fn character_offset_and_value_follow_adobes_examples() {
        let all = || prim(PrimType::TEXT_SELECTOR, &[], Vec::new());
        let text = |s: &str, attr: &str, v: f64| {
            let doc = bae_model::TextDocument::new(s, "ArialMT", 20.0);
            let group = prim(
                PrimType::TEXT_ANIMATOR,
                &[(attr, Value::Float(v))],
                vec![all()],
            );
            replace_characters(&doc, &[group]).map(|r| r.doc.text)
        };
        assert_eq!(
            text("offset", "animator:character_offset", 5.0).as_deref(),
            Some("tkkxjy")
        );
        assert_eq!(
            text("value", "animator:character_value", 65.0).as_deref(),
            Some("AAAAA")
        );
        // Digits and capitals wrap within themselves; spaces stay.
        assert_eq!(
            text("Z9 a", "animator:character_offset", 1.0).as_deref(),
            Some("A0 b")
        );
        assert_eq!(text("abc", "animator:character_offset", 0.0), None);
    }

    /// Character Value by the selection, as AE 26.2.1 draws it: through all of
    /// Unicode, or through letters, digits and symbols only.
    #[test]
    fn character_value_is_reached_through_the_characters_between() {
        for (c, to, full, ws) in [
            (
                'i',
                'W',
                true,
                "0i 10g 20e 30d 40b 50` 60^ 75\\ 90Y 100W -50r",
            ),
            (
                'i',
                'W',
                false,
                "0i 10h 20g 30e 40d 50c 60b 75Z 90X 100W -50o -100u",
            ),
            ('a', 'z', false, "10d 20f 50n 75t 100z -50a"),
        ] {
            for w in ws.split(' ') {
                let at = w.find(|c: char| !c.is_ascii_digit() && c != '-').unwrap();
                let (w, want) = w.split_at(at);
                let got = toward(c, to as u32, w.parse::<f64>().unwrap() / 100.0, full);
                let want = want.chars().next().unwrap();
                assert_eq!(got.unwrap_or(c), want, "{c} to {to} at {w} %, full: {full}");
            }
        }
        // From one kind to another, a quarter, half and three quarters on.
        for (c, to, want) in [
            ('a', '5', "986"),
            ('5', 'a', "689"),
            ('!', 'A', ");]"),
            ('a', '!', "];)"),
            ('A', '~', "O$<"),
            ('~', '0', "@,!"),
            ('5', '!', "{>*"),
            ('Z', 'a', "Zaa"),
            ('0', '9', "257"),
        ] {
            let got: String = [0.25, 0.5, 0.75]
                .iter()
                .map(|w| toward(c, to as u32, *w, false).unwrap())
                .collect();
            assert_eq!(got, want, "{c} to {to}");
        }
        // Half a step up goes up: 2.5 is 3, -2.5 is -2.
        assert_eq!((nearest(2.5), nearest(-2.5)), (3, -2));
    }

    /// Preserve Case & Digits keeps the ASCII symbols among themselves, in
    /// code order, wrapping after `~` (what AE 26.2.1 draws: before, `{`
    /// moved past `~` to characters no font has, shown as boxes). Full
    /// Unicode still moves them freely.
    #[test]
    fn symbols_offset_among_themselves() {
        let all = || prim(PrimType::TEXT_SELECTOR, &[], Vec::new());
        let text = |s: &str, v: f64, range: &str| {
            let doc = bae_model::TextDocument::new(s, "ArialMT", 20.0);
            let group = prim(
                PrimType::TEXT_ANIMATOR,
                &[
                    ("animator:character_offset", Value::Float(v)),
                    ("animator:character_range", Value::Enum(range.into())),
                ],
                vec![all()],
            );
            replace_characters(&doc, &[group]).map(|r| r.doc.text)
        };
        let symbols = "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~";
        let keep = "preserve_case_digits";
        assert_eq!(
            text(symbols, 1.0, keep).as_deref(),
            Some("\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~!")
        );
        assert_eq!(
            text(symbols, 5.0, keep).as_deref(),
            Some("&'()*+,-./:;<=>?@[\\]^_`{|}~!\"#$%")
        );
        assert_eq!(text(symbols, 32.0, keep), None);
        assert_eq!(text("{}[];", -1.0, keep).as_deref(), Some("`|@\\:"));
        assert_eq!(text("{", 5.0, "full_unicode").as_deref(), Some("\u{a0}"));
    }
}
