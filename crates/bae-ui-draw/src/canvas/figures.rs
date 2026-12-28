//! What the arc, spiral and grid tools draw: paths that have no numbers of their own once they are
//! there. How large and how many is what the dialog or the keys said last.
// Covers in part: `ai:tool/Adobe Arc Tool`: how round it is at a slope is not compared with Illustrator yet
// Covers in part: `ai:tool/Adobe Shape Construction Spiral Tool`: not compared with Illustrator yet
// Covers in part: `ai:tool/Adobe Rectangular Grid Tool`, `ai:tool/Adobe Polar Grid Tool`: how lines are farther apart with a skew is not compared with Illustrator yet

use std::collections::BTreeMap;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, TAU};

use bae_model::Value;
use bae_vector::kurbo::{self, BezPath, Ellipse, PathEl, Point, Rect, Shape as _, Vec2};
use egui::{Key, Modifiers, Ui};
use serde_json::{Map, Value as Json, json};

use crate::tools::Tool;

/// How far a handle is out for a quarter of a circle, of its radius.
const ROUND: f64 = 0.552_284_749_8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Figures {
    /// -1 hollow to 1 full; 0: straight.
    slope: f64,
    closed: bool,
    /// The arc leaves its beginning along the other axis.
    along_y: bool,
    /// How much of its radius is left a quarter of a turn later.
    decay: f64,
    segments: u32,
    clockwise: bool,
    /// Lines between the edges of a grid, and how much larger its last space is than its first,
    /// -5 to 5: 1 is twice as large.
    rows: u32,
    columns: u32,
    skew_rows: f64,
    skew_columns: f64,
    circles: u32,
    rays: u32,
    skew_circles: f64,
    skew_rays: f64,
    /// The edge of a grid is one rectangle.
    frame: bool,
    /// The circles are one compound path.
    compound: bool,
    fill: bool,
}

impl Default for Figures {
    /// (Illustrator's.)
    fn default() -> Self {
        Figures {
            slope: 0.5,
            closed: false,
            along_y: false,
            decay: 0.8,
            segments: 10,
            clockwise: false,
            rows: 5,
            columns: 5,
            skew_rows: 0.0,
            skew_columns: 0.0,
            circles: 5,
            rays: 5,
            skew_circles: 0.0,
            skew_rays: 0.0,
            frame: true,
            compound: false,
            fill: false,
        }
    }
}

/// Paths, the topmost first; of more than one a group is made.
#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    paths: Vec<BezPath>,
    fill: bool,
}

fn arc(from: Point, to: Point, set: &Figures) -> BezPath {
    let by = to - from;
    let slope = if set.along_y { -set.slope } else { set.slope };
    // (A quarter of an ellipse at a half.)
    let far = slope.abs().powf(-ROUND.log2());
    let (x, y) = (Vec2::new(by.x, 0.0), Vec2::new(0.0, by.y));
    let (first, last) = if slope >= 0.0 { (x, y) } else { (y, x) };
    let mut path = BezPath::new();
    path.move_to(from);
    path.curve_to(from + first * far, to - last * far, to);
    if set.closed {
        // (The corner it goes around.)
        path.line_to(from + last);
        path.close_path();
    }
    path
}

/// From the pointer inwards, a quarter of a turn a segment.
fn spiral(middle: Point, to: Point, set: &Figures) -> BezPath {
    let start = to - middle;
    let mut path = BezPath::new();
    path.move_to(to);
    let turn = if set.clockwise { FRAC_PI_2 } else { -FRAC_PI_2 };
    let (mut angle, mut radius) = (start.atan2(), start.hypot());
    for _ in 0..set.segments {
        let next = radius * set.decay;
        let (out, across) = (Vec2::from_angle(angle), Vec2::from_angle(angle + turn));
        let (a, b) = (middle + out * radius, middle + across * next);
        path.curve_to(a + across * (next * ROUND), b + out * (radius * ROUND), b);
        (angle, radius) = (angle + turn, next);
    }
    path
}

/// Where `count` lines are between 0 and 1.
fn places(count: u32, skew: f64) -> Vec<f64> {
    // (Each space is as much larger than the one before it.)
    let more = (1.0 + skew.abs()).powf(skew.signum() / f64::from(count.max(1)));
    let sizes: Vec<f64> = (0..=count).map(|i| more.powi(i as i32)).collect();
    let all: f64 = sizes.iter().sum();
    let mut far = 0.0;
    let each = sizes.iter().take(count as usize);
    each.map(|size| {
        far += size / all;
        far
    })
    .collect()
}

fn line(a: Point, b: Point) -> BezPath {
    let mut path = BezPath::new();
    path.move_to(a);
    path.line_to(b);
    path
}

fn grid(area: Rect, set: &Figures) -> Vec<BezPath> {
    let across = |y: f64| line(Point::new(area.x0, y), Point::new(area.x1, y));
    let down = |x: f64| line(Point::new(x, area.y0), Point::new(x, area.y1));
    // (From the bottom up, and from the left.)
    let mut rows = places(set.rows, set.skew_rows);
    let mut columns = places(set.columns, set.skew_columns);
    if !set.frame {
        rows.extend([0.0, 1.0]);
        columns.extend([0.0, 1.0]);
    }
    let rows = rows.iter().map(|v| across(area.y1 - area.height() * v));
    let columns = columns.iter().map(|v| down(area.x0 + area.width() * v));
    let mut out: Vec<BezPath> = columns.chain(rows).collect();
    if set.frame {
        out.push(area.to_path(0.1));
    }
    out
}

fn polar(area: Rect, set: &Figures) -> Vec<BezPath> {
    let (middle, half) = (area.center(), area.size() / 2.0);
    let at = |angle: f64| {
        let way = Vec2::from_angle(angle);
        middle + Vec2::new(way.x * half.width, way.y * half.height)
    };
    // The rays go from the top around with the clock.
    let mut rays = vec![0.0];
    rays.extend(places(set.rays.saturating_sub(1), set.skew_rays));
    rays.truncate(set.rays as usize);
    let rays = rays.iter().map(|v| line(middle, at(v * TAU - FRAC_PI_2)));
    let mut out: Vec<BezPath> = rays.collect();
    let mut circles = places(set.circles, set.skew_circles);
    circles.push(1.0);
    let circle = |part: &f64| {
        let radii = Vec2::new(half.width, half.height) * *part;
        // (Four curves, whatever its size.)
        Ellipse::new(middle, radii, 0.0).to_path(radii.hypot().max(1e-6) * 1e-3)
    };
    let circles = circles.iter().map(circle);
    match set.compound {
        true => {
            let mut one = BezPath::new();
            circles.for_each(|c| one.extend(c));
            out.push(one);
        }
        // (The smallest on top.)
        false => out.extend(circles),
    }
    out
}

/// `tool` dragged from `from` to `to`. `None`: it draws something else.
pub fn drawn(tool: Tool, from: Point, to: Point, keys: Modifiers, set: &Figures) -> Option<Figure> {
    let mut by = to - from;
    let one = |path: BezPath, fill: bool| Figure {
        paths: vec![path],
        fill,
    };
    if tool == Tool::Spiral {
        if keys.shift {
            by = super::select::along(by, 45.0);
        }
        return Some(one(spiral(from, from + by, set), false));
    }
    if keys.shift {
        let side = by.x.abs().max(by.y.abs());
        by = Vec2::new(side.copysign(by.x), side.copysign(by.y));
    }
    // With Alt it grows from the middle.
    let (from, to) = match keys.alt {
        true => (from - by, from + by),
        false => (from, from + by),
    };
    let area = Rect::from_points(from, to);
    Some(match tool {
        Tool::Arc => one(arc(from, to, set), set.fill),
        Tool::RectangularGrid => Figure {
            paths: grid(area, set),
            fill: set.fill,
        },
        Tool::PolarGrid => Figure {
            paths: polar(area, set),
            fill: set.fill,
        },
        _ => return None,
    })
}

impl Figure {
    /// The parameters of `art.create`, painted with `paint`.
    pub fn params(&self, within: &Json, name: &str, paint: &BTreeMap<String, Value>) -> Json {
        let mut paint = paint.clone();
        if !self.fill {
            paint.retain(|attr, _| !attr.starts_with("fill"));
        }
        // (Lines nobody would see have the stroke of what is drawn first.)
        let kind = paint.get("stroke:kind").and_then(Value::as_str);
        if !self.fill && kind.is_none_or(|kind| kind == "none") {
            let color = Value::Color([0.0, 0.0, 0.0, 1.0]);
            paint.retain(|attr, _| !attr.starts_with("stroke"));
            paint.insert("stroke:kind".into(), Value::Enum("color".into()));
            paint.insert("stroke:color".into(), color);
            paint.insert("stroke:width".into(), Value::Float(1.0));
        }
        let one = |path: &BezPath| {
            let mut paint = paint.clone();
            let area = path.bounding_box();
            let about = Rect::from_center_size(Point::ZERO, area.size());
            crate::gradient::lay(&mut paint, about);
            json!({"kind": "path", "outline": contours(path), "set": paint})
        };
        let mut all: Vec<Json> = self.paths.iter().map(one).collect();
        let object = match all.len() {
            1 => all.remove(0),
            _ => json!({"kind": "group", "objects": all}),
        };
        json!({
            "within": within,
            "in_drawing": true,
            "prims": [name],
            "objects": [object],
        })
    }

    /// Its lines, while it is drawn.
    pub fn lines(&self) -> Vec<Vec<Point>> {
        let mut out: Vec<Vec<Point>> = Vec::new();
        for path in &self.paths {
            kurbo::flatten(path, 0.1, |el| match (el, out.last_mut()) {
                (PathEl::MoveTo(p), _) => out.push(vec![p]),
                (PathEl::LineTo(p), Some(now)) => now.push(p),
                (PathEl::ClosePath, Some(now)) => now.extend(now.first().copied()),
                _ => {}
            });
        }
        out
    }
}

/// `path` as commands have outlines.
fn contours(path: &BezPath) -> Json {
    let all = bae_vector::path::from_bez_path(path).into_iter().map(|p| {
        let sides = p.in_tangents.iter().zip(&p.out_tangents);
        let anchors = p.vertices.iter().zip(sides).map(|(at, (into, out))| {
            let long = into[0].hypot(into[1]) * out[0].hypot(out[1]);
            let straight = into[0] * out[0] + into[1] * out[1] < -0.999_999 * long;
            let smooth = f64::from(u8::from(long > 0.0 && straight));
            json!([at[0], at[1], into[0], into[1], out[0], out[1], smooth])
        });
        json!({"closed": p.closed, "anchors": anchors.collect::<Vec<_>>()})
    });
    all.collect()
}

/// The dialog that asks for its size.
pub fn dialog(tool: Tool) -> Option<&'static str> {
    Some(match tool {
        Tool::Arc => "ai.ask.arc",
        Tool::Spiral => "ai.ask.spiral",
        Tool::RectangularGrid => "ai.ask.rectangular_grid",
        Tool::PolarGrid => "ai.ask.polar_grid",
        _ => return None,
    })
}

/// What OK of one of the dialogs makes where it was clicked, and what the next one is like then.
pub fn asked(window: &str, v: &Map<String, Json>, at: Point, set: &mut Figures) -> Option<Figure> {
    let number = |id: &str, or: f64| v.get(id).and_then(Json::as_f64).unwrap_or(or);
    let count = |id: &str, or: u32| number(id, f64::from(or)).max(0.0) as u32;
    let on = |id: &str, or: bool| v.get(id).and_then(Json::as_bool).unwrap_or(or);
    let is = |id: &str, value: &str| v.get(id).and_then(Json::as_str) == Some(value);
    let (tool, size) = match window {
        "ai.ask.arc" => {
            set.slope = number("slope", 50.0) / 100.0;
            set.closed = is("type", "closed");
            set.along_y = is("along", "y");
            // (As one that is dragged up.)
            let size = Vec2::new(number("x", 100.0), -number("y", 100.0));
            (Tool::Arc, size)
        }
        "ai.ask.spiral" => {
            set.decay = number("decay", 80.0) / 100.0;
            set.segments = count("segments", 10);
            set.clockwise = is("style", "clockwise");
            (Tool::Spiral, Vec2::new(number("radius", 50.0), 0.0))
        }
        "ai.ask.rectangular_grid" => {
            (set.rows, set.columns) = (count("rows", 5), count("columns", 5));
            set.skew_rows = number("skew_rows", 0.0) / 100.0;
            set.skew_columns = number("skew_columns", 0.0) / 100.0;
            set.frame = on("outside", true);
            let size = Vec2::new(number("width", 100.0), number("height", 100.0));
            (Tool::RectangularGrid, size)
        }
        "ai.ask.polar_grid" => {
            (set.circles, set.rays) = (count("circles", 5), count("radials", 5));
            set.skew_circles = number("skew_circles", 0.0) / 100.0;
            set.skew_rays = number("skew_radials", 0.0) / 100.0;
            set.compound = on("compound", false);
            let size = Vec2::new(number("width", 100.0), number("height", 100.0));
            (Tool::PolarGrid, size)
        }
        _ => return None,
    };
    if tool != Tool::Spiral {
        set.fill = on("fill", false);
    }
    drawn(tool, at, at + size, Modifiers::NONE, set)
}

/// The keys while one is drawn, as in Illustrator: the arrows for more or fewer, letters for how
/// they lie.
pub fn keys(ui: &Ui, tool: Tool, set: &mut Figures) {
    let pressed = |key: Key| ui.input(|i| i.key_pressed(key));
    let step = |more: Key, less: Key| i32::from(pressed(more)) - i32::from(pressed(less));
    let (up, right) = (
        step(Key::ArrowUp, Key::ArrowDown),
        step(Key::ArrowRight, Key::ArrowLeft),
    );
    let count = |now: &mut u32, step: i32| *now = now.saturating_add_signed(step).min(999);
    let skew = |now: &mut f64, step: i32| *now = (*now + 0.1 * f64::from(step)).clamp(-5.0, 5.0);
    match tool {
        Tool::Arc => {
            set.slope = (set.slope + 0.1 * f64::from(up)).clamp(-1.0, 1.0);
            set.closed ^= pressed(Key::C);
            set.along_y ^= pressed(Key::X) || pressed(Key::F);
        }
        Tool::Spiral => {
            set.segments = set.segments.saturating_add_signed(up).clamp(2, 1000);
            set.clockwise ^= pressed(Key::R);
        }
        Tool::RectangularGrid => {
            count(&mut set.rows, up);
            count(&mut set.columns, right);
            skew(&mut set.skew_rows, step(Key::V, Key::F));
            skew(&mut set.skew_columns, step(Key::C, Key::X));
        }
        Tool::PolarGrid => {
            count(&mut set.circles, up);
            count(&mut set.rays, right);
            skew(&mut set.skew_rays, step(Key::V, Key::F));
            skew(&mut set.skew_circles, step(Key::C, Key::X));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers::NONE;

    fn go(tool: Tool, to: [f64; 2], set: &Figures) -> Vec<BezPath> {
        let is = drawn(tool, Point::ZERO, Point::new(to[0], to[1]), NONE, set);
        is.unwrap().paths
    }

    #[test]
    fn an_arc_is_a_quarter_of_an_ellipse() {
        let mut set = Figures::default();
        let is = go(Tool::Arc, [100.0, 100.0], &set);
        // Around 0, 100: every place is as far from it.
        let middle = Point::new(0.0, 100.0);
        for t in [0.1, 0.5, 0.9] {
            let at = kurbo::ParamCurve::eval(&is[0].segments().next().unwrap(), t);
            assert!((at.distance(middle) - 100.0).abs() < 0.1, "{at:?}");
        }
        set.closed = true;
        let area = go(Tool::Arc, [100.0, 100.0], &set)[0].area().abs();
        assert!((area - 100.0 * 100.0 * FRAC_PI_4).abs() < 10.0, "{area}");
        // Nothing between its ends: straight.
        (set.slope, set.closed) = (0.0, false);
        let is = go(Tool::Arc, [100.0, 50.0], &set);
        assert!(is[0].area().abs() < 1e-9 && is[0].bounding_box().width() == 100.0);
    }

    #[test]
    fn a_spiral_gets_narrower_with_each_quarter() {
        let set = Figures {
            segments: 4,
            decay: 0.5,
            ..Figures::default()
        };
        let is = go(Tool::Spiral, [100.0, 0.0], &set);
        let ends: Vec<Point> = is[0]
            .segments()
            .map(|s| kurbo::ParamCurve::end(&s))
            .collect();
        let wanted = [(0.0, -50.0), (-25.0, 0.0), (0.0, 12.5), (6.25, 0.0)];
        for (end, wanted) in ends.iter().zip(wanted) {
            assert!(end.distance(Point::from(wanted)) < 1e-9, "{ends:?}");
        }
    }

    #[test]
    fn grids_have_their_lines() {
        let mut set = Figures {
            rows: 1,
            columns: 3,
            ..Figures::default()
        };
        let is = go(Tool::RectangularGrid, [40.0, 10.0], &set);
        assert_eq!(is.len(), 5);
        assert_eq!(is[0], line(Point::new(10.0, 0.0), Point::new(10.0, 10.0)));
        set.frame = false;
        assert_eq!(go(Tool::RectangularGrid, [40.0, 10.0], &set).len(), 8);
        // The last space is twice as large as the first.
        let at = places(3, 1.0);
        let sizes = [at[0], 1.0 - at[2]];
        assert!((sizes[1] / sizes[0] - 2.0).abs() < 1e-9, "{at:?}");
        (set.circles, set.rays) = (2, 4);
        let is = go(Tool::PolarGrid, [40.0, 10.0], &set);
        assert_eq!(is.len(), 7);
        let ray = is[1].bounding_box();
        assert!(
            (ray.width() - 20.0).abs() < 1e-9 && ray.height() < 1e-9,
            "{ray:?}"
        );
        set.compound = true;
        assert_eq!(go(Tool::PolarGrid, [40.0, 10.0], &set).len(), 5);
    }
}
