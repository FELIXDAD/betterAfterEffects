//! Apply sampled AE animator groups after shaping and line breaking (AE-TXT-053..072).

use bae_anim::{EvaluatedPrim, text_select};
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
}

struct Adjustment {
    anchor: Vec2,
    position: Vec2,
    scale: Vec2,
    skew: f64,
    skew_axis: f64,
    rotation: f64,
    tracking: f64,
    opacity: f64,
    fill: Option<Rgba>,
    stroke: Option<crate::TextStroke>,
    /// Line Spacing selected on this character (averaged per line).
    line_spacing: Vec2,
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

    fn apply(&self, c: &mut Rgba, m: f64) {
        let lerp = m.max(0.0) as f32;
        if let Some(target) = self.rgb {
            for (channel, t) in c.iter_mut().zip(target).take(3) {
                *channel += (t - *channel) * lerp;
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
            c[3] += (o as f32 - c[3]) * lerp;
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

fn vec2(p: &EvaluatedPrim, attr: &str, default: f64) -> Vec2 {
    match p.get(attr) {
        Some(Value::Vec3([x, y, _])) => Vec2::new(*x, *y),
        Some(Value::Vec2([x, y])) => Vec2::new(*x, *y),
        Some(Value::Float(v)) => Vec2::new(0.0, *v),
        _ => Vec2::new(default, default),
    }
}

/// Combine one selector into `values` in source order (AE-TXT-069): each
/// character takes the value of its unit (character, word or line) under the
/// selector's Based On. Tracking and rendering later walk visual order, which
/// can differ within bidirectional lines.
fn select(layout: &TextLayout, order: &[usize], s: &EvaluatedPrim, values: &mut [[f64; 3]]) {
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
    // A selector BAE cannot evaluate yet (a Range shape other than Square)
    // leaves the selection as it is.
    if text_select::unit_value(s, 0, count.max(1)).is_none() {
        return;
    }
    let mode = text_select::mode(s);
    for (&index, unit) in order.iter().zip(units) {
        if let Some(unit) = unit
            && let Some(v) = text_select::unit_value(s, unit, count)
        {
            values[index] = text_select::combine(mode, values[index], v);
        }
    }
}

/// Shape a document and apply the evaluated animator groups for this frame.
pub fn layout_animated(
    fonts: &mut crate::FontSystem,
    doc: &bae_model::TextDocument,
    groups: &[EvaluatedPrim],
) -> TextLayout {
    let individual_chars = groups.iter().any(|g| {
        g.children.iter().any(|s| {
            s.prim_type == Some(PrimType::TEXT_SELECTOR)
                && matches!(
                    token(s, "based_on", "characters"),
                    "characters" | "characters_excluding_spaces"
                )
        })
    });
    let mut layout = crate::layout::shape_text(fonts, doc, individual_chars);
    apply_animators(&mut layout, groups);
    layout
}

/// Replaces a layout's per-character styles using the evaluated groups at one time.
/// Original cluster positions remain available for editing and for sampling another frame.
pub fn apply_animators(layout: &mut TextLayout, groups: &[EvaluatedPrim]) {
    layout.styles.clear();
    if groups.is_empty() || layout.chars.is_empty() {
        return;
    }
    let mut order: Vec<_> = (0..layout.chars.len()).collect();
    order.sort_by_key(|&i| layout.chars[i].source.start);
    let mut adjustments: Vec<_> = layout
        .chars
        .iter()
        .map(|c| Adjustment {
            anchor: Vec2::ZERO,
            position: Vec2::ZERO,
            scale: Vec2::new(1.0, 1.0),
            skew: 0.0,
            skew_axis: 0.0,
            rotation: 0.0,
            tracking: 0.0,
            opacity: 1.0,
            fill: c.paint.fill,
            stroke: c.paint.stroke,
            line_spacing: Vec2::ZERO,
        })
        .collect();
    for group in groups
        .iter()
        .filter(|p| p.prim_type == Some(PrimType::TEXT_ANIMATOR))
    {
        let mut selectors = group
            .children
            .iter()
            .filter(|p| p.prim_type == Some(PrimType::TEXT_SELECTOR))
            .peekable();
        // No selector: every character fully; else the first one's start.
        let start = selectors
            .peek()
            .map_or(1.0, |s| text_select::initial(text_select::mode(s)));
        let mut weights = vec![[start; 3]; order.len()];
        for s in selectors {
            select(layout, &order, s, &mut weights);
        }
        let anchor = vec2(group, "animator:anchor_point", 0.0);
        let position = vec2(group, "animator:position", 0.0);
        let scale = vec2(group, "animator:scale", 100.0) / 100.0;
        let skew = group.f64("animator:skew").unwrap_or(0.0);
        let skew_axis = group.f64("animator:skew_axis").unwrap_or(0.0);
        let rotation = group.f64("animator:rotation").unwrap_or(0.0).to_radians();
        let tracking = group.f64("animator:tracking").unwrap_or(0.0);
        let opacity = group.f64("animator:opacity").map(|v| v / 100.0);
        let fill = ColorOps::of(group, "fill");
        let stroke = ColorOps::of(group, "stroke");
        let stroke_width = group.f64("animator:stroke_width");
        let line_spacing = vec2(group, "animator:line_spacing", 0.0);
        // Vector properties take the selection's x and y; one-value ones its
        // first value, Rotation its z and Skew Axis its y (AE-TXT-053; a
        // Wiggly Selector without Lock Dimensions differs per component).
        for (adj, [w, wy, wz]) in adjustments.iter_mut().zip(weights) {
            adj.anchor += Vec2::new(anchor.x * w, anchor.y * wy);
            adj.position += Vec2::new(position.x * w, position.y * wy);
            adj.scale.x *= 1.0 + (scale.x - 1.0) * w;
            adj.scale.y *= 1.0 + (scale.y - 1.0) * wy;
            adj.skew += skew * w;
            adj.skew_axis += skew_axis * wy;
            adj.rotation += rotation * wz;
            adj.tracking += tracking * w;
            adj.line_spacing += Vec2::new(line_spacing.x * w, line_spacing.y * wy);
            if let Some(o) = opacity {
                adj.opacity += (o - adj.opacity) * w.max(0.0);
            }
            if let Some(c) = &mut adj.fill {
                fill.apply(c, w);
            }
            if let Some(s) = &mut adj.stroke {
                stroke.apply(&mut s.color, w);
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
    let mut tracking = 0.0;
    let mut previous = 0.0;
    let mut line = None;
    for (c, adj) in layout.chars.iter().zip(adjustments) {
        if line == Some(c.line) {
            tracking += (previous + adj.tracking) / 2.0;
        } else {
            tracking = 0.0;
            line = Some(c.line);
        }
        previous = adj.tracking;
        let axis = if layout.vertical() {
            Vec2::new(0., 1.)
        } else {
            Vec2::new(1., 0.)
        };
        let pivot_axis = if c.combined_em.is_some() {
            Vec2::new(1., 0.)
        } else {
            axis
        };
        let pivot = c.origin.to_vec2() + pivot_axis * c.advance * 0.5;
        let offset = line_offsets.get(c.line).copied().unwrap_or(Vec2::ZERO);
        // Skew leans along its axis: R(axis) · shear · R(-axis) (AE-TXT-058).
        let axis_angle = adj.skew_axis.to_radians();
        let skew = Affine::rotate(axis_angle)
            * Affine::skew((-adj.skew.to_radians()).tan(), 0.0)
            * Affine::rotate(-axis_angle);
        let transform = Affine::translate(adj.position + axis * tracking + offset + pivot)
            * Affine::rotate(adj.rotation)
            * skew
            * Affine::scale_non_uniform(adj.scale.x, adj.scale.y)
            * Affine::translate(-adj.anchor)
            * Affine::translate(-pivot);
        let mut paint = c.paint;
        paint.fill = adj.fill;
        paint.stroke = adj.stroke;
        let opacity = adj.opacity.clamp(0.0, 1.0) as f32;
        layout.styles.push(CharacterStyle {
            transform,
            paint,
            opacity,
        });
    }
}
