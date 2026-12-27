//! Text on a path (AE: Text > Path Options with a mask as the Path): every
//! character of a laid-out text moves to the point of the mask path its
//! position along the line maps to, turned with the path when Perpendicular To
//! Path is on. Lines after the first keep their distance from the first line's
//! baseline (it becomes the path). Alignment uses the margins: left text starts
//! at First Margin, right text ends Last Margin past the end, both move centered
//! text; Force Alignment spreads the characters from one margin to the other. Beyond the ends of an open path characters continue along the end
//! tangents; on a closed path they wrap around.

use bae_anim::TextPathOptions;
use bae_model::BezierPath;
use kurbo::{Affine, Point, Vec2};

use crate::animator::CharacterStyle;
use crate::layout::{CharKind, TextLayout, TextLine};

/// Steps per Bézier segment when measuring the path.
const STEPS: usize = 32;

/// A path flattened for arc-length lookups.
pub struct Measured {
    pub points: Vec<Point>,
    /// The curve's direction at both ends of each step between points.
    pub tangents: Vec<[Vec2; 2]>,
    /// Arc length at each point.
    pub lengths: Vec<f64>,
    /// The path's direction at its start and end. (The first and last steps of a
    /// tight curve are turned from it.)
    ends: [Vec2; 2],
    pub closed: bool,
}

impl Measured {
    /// `reverse`: from its end to its beginning. `None`: it has no length.
    pub fn new(shape: &BezierPath, reverse: bool) -> Option<Self> {
        let n = shape.vertices.len();
        if n < 2 {
            return None;
        }
        let v = |i: usize| Point::new(shape.vertices[i][0], shape.vertices[i][1]);
        let tan = |t: &[[f64; 2]], i: usize| t.get(i).map_or(Vec2::ZERO, |t| Vec2::new(t[0], t[1]));
        let segments = if shape.closed { n } else { n - 1 };
        let mut points = vec![v(0)];
        let mut tangents = Vec::new();
        let mut ends = [Vec2::ZERO; 2];
        for s in 0..segments {
            let (a, b) = (s, (s + 1) % n);
            let p0 = v(a);
            let p1 = p0 + tan(&shape.out_tangents, a);
            let p3 = v(b);
            let p2 = p3 + tan(&shape.in_tangents, b);
            let cubic = kurbo::CubicBez::new(p0, p1, p2, p3);
            // Along the first handle that is not in its vertex.
            let toward = |all: [Vec2; 3]| {
                let there = all.into_iter().find(|d| d.hypot() > 1e-6);
                there.map_or(Vec2::new(1.0, 0.0), Vec2::normalize)
            };
            if s == 0 {
                ends[0] = toward([p1 - p0, p2 - p0, p3 - p0]);
            }
            ends[1] = toward([p3 - p2, p3 - p1, p3 - p0]);
            let deriv = kurbo::ParamCurveDeriv::deriv(&cubic);
            let way = |k: usize, chord: Vec2| {
                let d = kurbo::ParamCurve::eval(&deriv, k as f64 / STEPS as f64).to_vec2();
                let d = if d.hypot() > 1e-6 { d } else { chord };
                d.normalize()
            };
            for k in 1..=STEPS {
                let from = points[points.len() - 1];
                let to = kurbo::ParamCurve::eval(&cubic, k as f64 / STEPS as f64);
                let chord = match to - from {
                    d if d.hypot() > 1e-12 => d,
                    _ => Vec2::new(1.0, 0.0),
                };
                tangents.push([way(k - 1, chord), way(k, chord)]);
                points.push(to);
            }
        }
        if reverse {
            points.reverse();
            tangents.reverse();
            tangents.iter_mut().for_each(|[a, b]| (*a, *b) = (-*b, -*a));
            ends = [-ends[1], -ends[0]];
        }
        let mut lengths = Vec::with_capacity(points.len());
        let mut total = 0.0;
        for (i, p) in points.iter().enumerate() {
            if i > 0 {
                total += (*p - points[i - 1]).hypot();
            }
            lengths.push(total);
        }
        (total > 1e-9).then_some(Measured {
            points,
            tangents,
            lengths,
            ends,
            closed: shape.closed,
        })
    }

    pub fn length(&self) -> f64 {
        *self.lengths.last().unwrap_or(&0.0)
    }

    /// The point at arc length `s` and the path's direction there.
    pub fn at(&self, s: f64) -> (Point, Vec2) {
        let len = self.length();
        let s = if self.closed { s.rem_euclid(len) } else { s };
        let n = self.points.len();
        if s <= 0.0 {
            let d = self.ends[0];
            return (self.points[0] + d * s, d);
        }
        if s >= len {
            let d = self.ends[1];
            return (self.points[n - 1] + d * (s - len), d);
        }
        let i = self.lengths.partition_point(|&l| l <= s).clamp(1, n - 1) - 1;
        let (a, b) = (self.points[i], self.points[i + 1]);
        let span = self.lengths[i + 1] - self.lengths[i];
        let t = if span > 1e-12 {
            (s - self.lengths[i]) / span
        } else {
            0.0
        };
        // The curve's own direction there: AE's, to well under a degree.
        let [from, to] = self.tangents[i];
        let way = from.lerp(to, t);
        let way = if way.hypot() > 1e-6 { way } else { from };
        (a.lerp(b, t), way.normalize())
    }
}

/// Force Alignment: where on the path the middles (`centers`, along the line) of
/// `line`'s characters go. What is drawn reaches from `first` to `last`, with
/// the same added to every gap; spaces at the end hang outside (AE 26.2).
fn spread(
    layout: &TextLayout,
    line: &TextLine,
    centers: &[f64],
    first: f64,
    last: f64,
) -> Option<Vec<f64>> {
    let mut order: Vec<usize> = (0..centers.len()).collect();
    order.sort_by(|&a, &b| centers[a].total_cmp(&centers[b]));
    let drawn = |k: &usize| layout.chars[line.chars.start + k].kind == CharKind::Glyph;
    let a = order.iter().position(drawn)?;
    let b = order.iter().rposition(drawn)?;
    // The ends of what is drawn of a character, on the line.
    let ends = |place: usize| {
        let i = line.chars.start + order[place];
        let c = &layout.chars[i];
        match layout.vertical() {
            true => (c.origin.y, c.origin.y + c.advance - c.tracking),
            false => {
                let (from, to) = layout.ink_span(i).unwrap_or((0.0, c.advance - c.tracking));
                (c.origin.x + from, c.origin.x + to)
            }
        }
    };
    let (from, to) = (ends(a).0, ends(b).1);
    let gap = match b - a {
        0 => 0.0,
        gaps => (last - first - (to - from)) / gaps as f64,
    };
    let mut at = vec![0.0; centers.len()];
    for (place, &k) in order.iter().enumerate() {
        at[k] = first + (centers[k] - from) + gap * (place as f64 - a as f64);
    }
    Some(at)
}

/// How long `shape` is.
pub fn length(shape: &BezierPath) -> f64 {
    Measured::new(shape, false).map_or(0., |path| path.length())
}

/// Puts `layout`'s characters on `shape` (layer space) as AE's Path Options
/// say. `justification` is the document's paragraph alignment, `grouping` the
/// Grouping Alignment of characters (0–1).
pub fn place_on_path(
    layout: &mut TextLayout,
    shape: &BezierPath,
    options: &TextPathOptions,
    justification: &str,
    grouping: [f64; 2],
) {
    let Some(path) = Measured::new(shape, options.reverse) else {
        return;
    };
    if layout.chars.is_empty() || layout.lines.is_empty() {
        return;
    }
    if layout.styles.len() != layout.chars.len() {
        layout.styles = layout
            .chars
            .iter()
            .map(|c| CharacterStyle::plain(c.paint))
            .collect();
    }
    let len = path.length();
    let first = options.first_margin;
    // Last Margin moves the end on, past the path's (AE).
    let last = len + options.last_margin;
    let vertical = layout.vertical();
    let axis = match vertical {
        true => Vec2::new(0., 1.),
        false => Vec2::new(1., 0.),
    };
    // The first line stands on the path; in a paragraph box the box's top
    // edge lies on it (AE).
    let baseline = match layout.box_rect {
        Some(rect) if !vertical => rect.y0,
        _ => layout.lines[0].baseline,
    };
    for line in &layout.lines {
        let chars = line.chars.clone();
        if chars.is_empty() {
            continue;
        }
        // A character stands on the path with the middle of its own width, or
        // where the Grouping Alignment puts its anchor: tracking and kerning
        // come after it (AE 26.2).
        let centers: Vec<f64> = layout.chars[chars.clone()]
            .iter()
            .map(|c| {
                let half = (c.advance - c.tracking - c.kern) / 2.;
                match vertical {
                    true if c.combined_em.is_some() => c.origin.y,
                    true => c.origin.y + half * (1. + grouping[1]),
                    false => c.origin.x + half * (1. + grouping[0]),
                }
            })
            .collect();
        let start = match justification {
            // Without a box a justified line is aligned left.
            _ if justification.starts_with("justify") && layout.box_rect.is_none() => first,
            // Both margins move it (AE).
            "center" | "justify_last_center" => (len - line.width) / 2.0 + first + last - len,
            "right" | "justify_last_right" => last - line.width,
            _ => first,
        };
        let forced = options.force_alignment.then(|| {
            let spread = spread(layout, line, &centers, first, last);
            spread.unwrap_or_default()
        });
        for (k, i) in chars.enumerate() {
            let along = layout.styles[i].along;
            let s = match forced.as_ref().and_then(|at| at.get(k)) {
                Some(at) => at + along,
                None => start + (centers[k] - line.x) + along,
            };
            let (p, dir) = path.at(s);
            let angle = if options.perpendicular {
                dir.y.atan2(dir.x)
                    - if vertical {
                        std::f64::consts::FRAC_PI_2
                    } else {
                        0.
                    }
            } else {
                0.0
            };
            let pivot = if vertical {
                Vec2::new(baseline, centers[k])
            } else {
                Vec2::new(centers[k], baseline)
            };
            let place = Affine::translate(p.to_vec2())
                * Affine::rotate(angle)
                * Affine::translate(-pivot - axis * along);
            let style = &mut layout.styles[i];
            style.transform = place * style.transform;
            style.matrix_3d = style
                .matrix_3d
                .map(|m| crate::animator::affine_3d(place) * m);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_path(len: f64) -> BezierPath {
        BezierPath {
            vertices: vec![[0.0, 0.0], [len, 0.0]],
            in_tangents: vec![[0.0, 0.0]; 2],
            out_tangents: vec![[0.0, 0.0]; 2],
            closed: false,
            feather: Vec::new(),
        }
    }

    #[test]
    fn measures_and_samples_paths() {
        let m = Measured::new(&line_path(100.0), false).unwrap();
        assert!((m.length() - 100.0).abs() < 1e-6);
        let (p, d) = m.at(25.0);
        assert!((p.x - 25.0).abs() < 1e-6 && d.x > 0.99);
        // Past the end: along the end tangent.
        assert!((m.at(120.0).0.x - 120.0).abs() < 1e-6);
        let r = Measured::new(&line_path(100.0), true).unwrap();
        assert!((r.at(0.0).0.x - 100.0).abs() < 1e-6, "reversed");
        // A vertical path turns characters by 90°.
        let mut up = line_path(0.0);
        up.vertices[1] = [0.0, 50.0];
        let (_, d) = Measured::new(&up, false).unwrap().at(10.0);
        assert!((d.y.atan2(d.x) - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
    }

    /// What AE 26.2 does with 60 px Arial on a straight 600 px path: where its
    /// characters are drawn from and to.
    #[test]
    fn margins_and_force_alignment_follow_ae() {
        let mut fonts = crate::FontSystem::new();
        let mut path = line_path(600.0);
        path.vertices = vec![[-300.0, 0.0], [300.0, 0.0]];
        let mut drawn = |just: &str, force_alignment, [first_margin, last_margin]: [f64; 2]| {
            let mut doc = bae_model::TextDocument::new("HiH ", "ArialMT", 200.0);
            doc.paragraph.justification = just.into();
            let mut layout = crate::layout_text(&mut fonts, &doc);
            let options = TextPathOptions {
                force_alignment,
                first_margin,
                last_margin,
                ..options()
            };
            let one = layout.source_rect()?.width();
            place_on_path(&mut layout, &path, &options, just, [0.; 2]);
            let all = layout.source_rect()?;
            Some((all.x0, all.x1, one))
        };
        let Some((x0, x1, width)) = drawn("left", true, [0.0, 0.0]) else {
            return; // no font here
        };
        let near = |a: f64, b: f64| assert!((a - b).abs() < 0.5, "{a} {b}");
        near(x0, -300.0);
        near(x1, 300.0);
        // Last Margin moves the end on; justification makes no difference.
        for just in ["left", "center", "right"] {
            let (x0, x1, _) = drawn(just, true, [30.0, 20.0]).unwrap();
            near(x0, -270.0);
            near(x1, 320.0);
        }
        // Without it, both margins move a centred line, each its own end's.
        for (just, moved) in [("left", 30.0), ("center", 50.0), ("right", 20.0)] {
            let (a, _, _) = drawn(just, false, [0.0, 0.0]).unwrap();
            let (b, x1, _) = drawn(just, false, [30.0, 20.0]).unwrap();
            near(b - a, moved);
            near(x1 - b, width);
        }
    }

    /// Position and Tracking of an animator go along the path; a paragraph's
    /// box lies on it with its top edge.
    #[test]
    fn animators_go_along_the_path() {
        let mut fonts = crate::FontSystem::new();
        let mut corner = line_path(100.0);
        corner.vertices.push([100.0, 400.0]);
        corner.in_tangents.push([0.0; 2]);
        corner.out_tangents.push([0.0; 2]);
        let doc = bae_model::TextDocument::new("H", "ArialMT", 40.0);
        let mut layout = crate::layout_text(&mut fonts, &doc);
        if layout.is_empty() {
            return; // no font here
        }
        let mut style = CharacterStyle::plain(layout.paint);
        style.along = 300.0;
        style.transform = Affine::translate((300.0, 0.0));
        layout.styles = vec![style; layout.chars.len()];
        place_on_path(&mut layout, &corner, &options(), "left", [0.; 2]);
        // 200 px down the second side, turned with it.
        let at = layout.source_rect().unwrap();
        assert!(at.x0 > 99.0 && at.y0 > 199.0 && at.y1 < 240.0, "{at:?}");

        let mut doc = doc;
        doc.box_size = Some([300.0, 200.0]);
        let mut layout = crate::layout_text(&mut fonts, &doc);
        let below = layout.lines[0].baseline - layout.box_rect.unwrap().y0;
        place_on_path(&mut layout, &line_path(500.0), &options(), "left", [0.; 2]);
        let at = layout.source_rect().unwrap();
        assert!(below > 20.0 && (at.y1 - below).abs() < 0.5, "{at:?}");
    }

    /// Characters pushed off the path show a direction that is a step's, not
    /// the curve's: 60 px away by up to 1.5 px.
    #[test]
    fn a_character_goes_as_the_curve_does_there() {
        let (r, k) = (140.0, 140.0 * 0.5523);
        let circle = BezierPath {
            vertices: vec![[0.0, -r], [r, 0.0], [0.0, r], [-r, 0.0]],
            in_tangents: vec![[-k, 0.0], [0.0, -k], [k, 0.0], [0.0, k]],
            out_tangents: vec![[k, 0.0], [0.0, k], [-k, 0.0], [0.0, -k]],
            closed: true,
            feather: vec![],
        };
        for reverse in [false, true] {
            let m = Measured::new(&circle, reverse).unwrap();
            for s in 0..200 {
                let (p, way) = m.at(m.length() * f64::from(s) / 200.0);
                let off = p.to_vec2().normalize().dot(way);
                assert!(off.abs() < 0.003, "at {s}: {off}");
            }
        }
    }

    /// AE 26.2.1 stands a character on the path with the middle of its own
    /// width; the tracking after it does not count.
    #[test]
    fn a_tracked_character_stands_on_its_own_middle() {
        let mut fonts = crate::FontSystem::new();
        let mut doc = bae_model::TextDocument::new("HILTE", "ArialMT", 60.0);
        doc.style.tracking = 600.0;
        let mut layout = crate::layout_text(&mut fonts, &doc);
        if layout.is_empty() {
            return; // no font here
        }
        let (r, k) = (140.0, 140.0 * 0.5523);
        let circle = BezierPath {
            vertices: vec![[0.0, -r], [r, 0.0], [0.0, r], [-r, 0.0]],
            in_tangents: vec![[-k, 0.0], [0.0, -k], [k, 0.0], [0.0, k]],
            out_tangents: vec![[k, 0.0], [0.0, k], [-k, 0.0], [0.0, -k]],
            closed: true,
            feather: vec![],
        };
        let baseline = layout.lines[0].baseline;
        place_on_path(&mut layout, &circle, &options(), "left", [0.; 2]);
        for (c, style) in layout.chars.iter().zip(&layout.styles) {
            let own = (c.advance - c.tracking) / 2.0;
            assert!(c.tracking > 30.0 && own < 30.0);
            // (18 px beside its middle the circle is 1.2 px further away.)
            let middle = style.transform * Point::new(c.origin.x + own, baseline);
            assert!((middle.to_vec2().hypot() - r).abs() < 0.2, "{middle:?}");
        }
    }

    fn options() -> TextPathOptions {
        TextPathOptions {
            mask: bae_model::PrimPath::new("/m").unwrap(),
            reverse: false,
            perpendicular: true,
            force_alignment: false,
            first_margin: 0.0,
            last_margin: 0.0,
        }
    }
}
