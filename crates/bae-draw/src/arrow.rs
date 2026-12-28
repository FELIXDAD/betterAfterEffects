//! Arrowheads. As measured in what Illustrator wrote into a file: one is a symbol the document keeps
//! apart, a point as large as the stroke is wide. A line in it along its middle says where the
//! stroke ends in it, and by its last anchor but one which way it lies: that is on the path as far
//! from the end as it is from the tip, straight on. The tip is at the end of the path.

use bae_model::outline::{Anchor, Contour, Outline};
use bae_model::{PrimPath, PrimType, Stage, Value};
use bae_vector::kurbo::{
    self, Affine, BezPath, Circle, ParamCurve as _, ParamCurveDeriv as _, PathSeg, Point, Rect,
    Shape as _, Vec2,
};
use bae_vector::scene::DrawItem;
use bae_vector::{Brush, StrokeStyle};

use crate::commands::{NewArt, NewKind};

/// An arrowhead, a stroke width of 1 a point. It points to the right.
#[derive(Clone, Debug, PartialEq)]
pub struct Arrow {
    /// Its foremost point.
    tip: f64,
    /// What is on the path, too, and where the stroke ends.
    aim: f64,
    cut: f64,
    shapes: Vec<Shape>,
}

/// What it is drawn with, all in the color of the stroke.
#[derive(Clone, Debug, PartialEq)]
struct Shape {
    path: BezPath,
    /// `None`: it is filled.
    line: Option<StrokeStyle>,
}

/// Where the arrowheads of a drawing are.
pub fn all(stage: &Stage, drawing: &PrimPath) -> Vec<PrimPath> {
    let folder = drawing.child(crate::ARROWS);
    let mut all = folder.map_or(Vec::new(), |f| stage.children(&f));
    all.retain(|p| stage.prim(p).is_some_and(|v| v.is_a(&PrimType::SYMBOL)));
    all
}

/// The one that is called `name`.
pub fn find(stage: &Stage, drawing: &PrimPath, name: &str) -> Option<PrimPath> {
    let is = |path: &PrimPath| {
        let view = stage.prim(path);
        view.is_some_and(|v| v.value("name").and_then(Value::as_str) == Some(name))
    };
    all(stage, drawing).into_iter().find(is)
}

impl Arrow {
    /// `items`: how its artwork is drawn, the lowest first. `None`: there is nothing to see.
    pub fn read(items: Vec<DrawItem>) -> Option<Self> {
        let mut shapes = Vec::new();
        let mut lead: Option<[f64; 2]> = None;
        add(items, &mut lead, &mut shapes);
        let right = |s: &Shape| match &s.line {
            None => s.path.bounding_box().x1,
            Some(line) => {
                let all = kurbo::stroke(s.path.iter(), &line.to_kurbo(), &Default::default(), 0.01);
                all.bounding_box().x1
            }
        };
        let tip = shapes.iter().map(right).reduce(f64::max)?;
        let [aim, cut] = lead.unwrap_or([tip; 2]);
        Some(Arrow {
            tip,
            aim: aim.min(tip),
            cut: cut.min(tip),
            shapes,
        })
    }

    /// Puts it at the end of `path`, which ends in it then: where it is. `size`: how large it is.
    /// `beyond`: the path is as long as it was, and the arrowhead comes after it.
    fn put(&self, path: &mut Vec<PathSeg>, size: f64, beyond: bool) -> Option<Affine> {
        let last = path.last()?;
        let end = last.end();
        if beyond {
            let mut to = last.to_cubic().deriv().eval(1.0).to_vec2();
            if to.hypot2() < 1e-18 {
                to = end - last.start();
            }
            return Some(at(end, to, size, self.cut));
        }
        let (i, t) = back(path, (self.tip - self.aim) * size);
        let mut to = end - path[i].eval(t);
        if to.hypot2() < 1e-18 {
            to = end - last.start();
        }
        let (i, t) = back(path, (self.tip - self.cut) * size);
        path.truncate(i + 1);
        path[i] = path[i].subsegment(0.0..t);
        Some(at(end, to, size, self.tip))
    }

    /// What is drawn of it with `brush`, where `to` puts it.
    fn drawn(&self, to: Affine, brush: &Brush, out: &mut Vec<DrawItem>) {
        use bae_vector::scene::{FillDraw, StrokeDraw};
        let size = to.determinant().abs().sqrt();
        for shape in &self.shapes {
            let path = to * shape.path.clone();
            out.push(match &shape.line {
                None => DrawItem::Fill(FillDraw {
                    path,
                    transform: Affine::IDENTITY,
                    rule: bae_vector::FillRule::NonZero,
                    brush: brush.clone(),
                    opacity: 1.0,
                }),
                Some(line) => DrawItem::Stroke(StrokeDraw {
                    path,
                    transform: Affine::IDENTITY,
                    style: StrokeStyle {
                        width: line.width * size,
                        ..line.clone()
                    },
                    brush: brush.clone(),
                    opacity: 1.0,
                    outline: None,
                }),
            });
        }
    }
}

/// `x` of an arrowhead at `end`, and the arrowhead the way `to` goes.
fn at(end: Point, to: Vec2, size: f64, x: f64) -> Affine {
    Affine::translate(end.to_vec2())
        * Affine::rotate(to.atan2())
        * Affine::scale(size)
        * Affine::translate((-x, 0.0))
}

fn add(items: Vec<DrawItem>, lead: &mut Option<[f64; 2]>, out: &mut Vec<Shape>) {
    for item in items {
        match item {
            DrawItem::Fill(fill) => out.push(Shape {
                path: fill.transform * fill.path,
                line: None,
            }),
            DrawItem::Stroke(stroke) => {
                let path = stroke.transform * stroke.path;
                match along(&path).filter(|_| lead.is_none()) {
                    Some(middle) => *lead = Some(middle),
                    None => out.push(Shape {
                        path,
                        line: Some(stroke.style),
                    }),
                }
            }
            DrawItem::Layer(layer) => add(layer.items, lead, out),
            DrawItem::Image(_) => {}
        }
    }
}

/// Of a straight line along the middle: where its last anchor but one is, and the last.
fn along(path: &BezPath) -> Option<[f64; 2]> {
    let mut all: Vec<Point> = Vec::new();
    for el in path.elements() {
        all.push(el.end_point()?);
    }
    let is_middle = all.iter().all(|p| p.y.abs() < 1e-3);
    let [.., before, last] = all.as_slice() else {
        return None;
    };
    (is_middle && before.x <= last.x).then(|| match all.len() {
        // (From one end to the other: nothing else is said.)
        2 => [last.x; 2],
        _ => [before.x, last.x],
    })
}

/// The last place on `path` that is `far` from its end, straight on; its beginning if there is none.
fn back(path: &[PathSeg], far: f64) -> (usize, f64) {
    const STEPS: usize = 32;
    let Some(end) = path.last().map(PathSeg::end) else {
        return (0, 0.0);
    };
    if far <= 0.0 {
        return (path.len() - 1, 1.0);
    }
    for (i, seg) in path.iter().enumerate().rev() {
        for step in (0..STEPS).rev() {
            let mut from = step as f64 / STEPS as f64;
            if seg.eval(from).distance(end) < far {
                continue;
            }
            let mut to = from + 1.0 / STEPS as f64;
            for _ in 0..40 {
                let middle = (from + to) / 2.0;
                match seg.eval(middle).distance(end) >= far {
                    true => from = middle,
                    false => to = middle,
                }
            }
            return (i, from);
        }
    }
    (0, 0.0)
}

fn turned(path: &[PathSeg]) -> Vec<PathSeg> {
    path.iter().rev().map(PathSeg::reverse).collect()
}

/// `path` with arrowheads at its beginning and its end, each with how large it is: what is left of
/// it to be drawn, and the arrowheads in `brush`. Closed contours have none.
pub fn with(
    path: &BezPath,
    [start, end]: [Option<(&Arrow, f64)>; 2],
    beyond: bool,
    brush: &Brush,
) -> (BezPath, Vec<DrawItem>) {
    let mut line = BezPath::new();
    let mut heads = Vec::new();
    for (contour, closed) in crate::brush::contours(path) {
        let mut contour = contour;
        if !closed {
            if let Some((arrow, size)) = end
                && let Some(to) = arrow.put(&mut contour, size, beyond)
            {
                arrow.drawn(to, brush, &mut heads);
            }
            if let Some((arrow, size)) = start {
                let mut back = turned(&contour);
                if let Some(to) = arrow.put(&mut back, size, beyond) {
                    arrow.drawn(to, brush, &mut heads);
                }
                contour = turned(&back);
            }
        }
        let Some(first) = contour.first() else {
            continue;
        };
        line.move_to(first.start());
        for seg in &contour {
            line.push(seg.as_path_el());
        }
        if closed {
            line.close_path();
        }
    }
    (line, heads)
}

// ---------------------------------------------------------------- those BAI has

/// The names of the arrowheads that are always there, as documents call them.
pub const KNOWN: [&str; 12] = [
    "BAI Triangle",
    "BAI Long Triangle",
    "BAI Barbed",
    "BAI Open",
    "BAI Open Round",
    "BAI Half",
    "BAI Double",
    "BAI Dot",
    "BAI Ring",
    "BAI Square",
    "BAI Diamond",
    "BAI Bar",
];

/// Where the tip of one is, as Illustrator has them: in a box from -15 to 15.
const TIP: f64 = 14.0;

/// The artwork of one of [`KNOWN`], the topmost first: as Illustrator has its own, with a box that is
/// not painted and the line that says how it is laid.
pub fn artwork(name: &str) -> Option<Vec<NewArt>> {
    // (Behind the tip: where it is laid on the path, and where the stroke ends.)
    let lines = |all: &[&[[f64; 2]]], closed: bool| {
        let one = |points: &&[[f64; 2]]| Contour {
            closed,
            anchors: points
                .iter()
                .map(|[x, y]| Anchor::corner([TIP + x, *y]))
                .collect(),
        };
        Outline::new(all.iter().map(one).collect())
    };
    let round = |middle: f64, radius: f64| {
        let circle = Circle::new((TIP + middle, 0.0), radius).to_path(1e-4);
        crate::commands::new_outline(&circle)
    };
    let (aim, cut, shape, line) = match KNOWN.iter().position(|known| *known == name)? {
        0 => (
            -5.0,
            -4.2,
            lines(&[&[[-5.0, -2.5], [0.0, 0.0], [-5.0, 2.5]]], true),
            None,
        ),
        1 => (
            -7.0,
            -6.0,
            lines(&[&[[-7.0, -1.8], [0.0, 0.0], [-7.0, 1.8]]], true),
            None,
        ),
        2 => {
            let barbed = [[-6.0, -2.8], [0.0, 0.0], [-6.0, 2.8], [-4.4, 0.0]];
            (-4.4, -4.0, lines(&[&barbed], true), None)
        }
        3 => (
            -5.0,
            -1.0,
            lines(&[&[[-5.0, -2.8], [0.0, 0.0], [-5.0, 2.8]]], false),
            Some("miter"),
        ),
        4 => (
            -5.0,
            -0.2,
            lines(&[&[[-5.0, -2.8], [0.0, 0.0], [-5.0, 2.8]]], false),
            Some("round"),
        ),
        5 => (
            -5.0,
            -4.2,
            lines(&[&[[-5.0, -2.8], [0.0, 0.0], [-5.0, 0.5]]], true),
            None,
        ),
        6 => {
            let front: &[[f64; 2]] = &[[-4.5, -2.3], [0.0, 0.0], [-4.5, 2.3]];
            let behind: &[[f64; 2]] = &[[-9.0, -2.3], [-4.5, 0.0], [-9.0, 2.3]];
            (-9.0, -8.2, lines(&[front, behind], true), None)
        }
        7 => (-4.0, -3.5, round(-2.0, 2.0), None),
        8 => (-4.6, -4.1, round(-2.3, 1.8), Some("miter")),
        9 => {
            let square = [[-4.0, -2.0], [0.0, -2.0], [0.0, 2.0], [-4.0, 2.0]];
            (-4.0, -3.5, lines(&[&square], true), None)
        }
        10 => {
            let diamond = [[-5.0, 0.0], [-2.5, -2.5], [0.0, 0.0], [-2.5, 2.5]];
            (-5.0, -4.0, lines(&[&diamond], true), None)
        }
        _ => {
            let bar = [[-1.0, -3.0], [0.0, -3.0], [0.0, 3.0], [-1.0, 3.0]];
            (-3.0, -0.5, lines(&[&bar], true), None)
        }
    };
    let black = Value::Color([0.0, 0.0, 0.0, 1.0]);
    let kind = || Value::Enum("color".into());
    let new = |outline: Outline, set: Vec<(&str, Value)>| NewArt {
        kind: NewKind::Path { outline },
        name: None,
        set: set.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
        mask: None,
        effects: Vec::new(),
    };
    let stroke = |join: &str| {
        let cap = if join == "round" { "round" } else { "butt" };
        vec![
            ("stroke:kind", kind()),
            ("stroke:color", black.clone()),
            ("stroke:width", Value::Float(1.0)),
            ("stroke:line_join", Value::Enum(join.into())),
            ("stroke:line_cap", Value::Enum(cap.into())),
        ]
    };
    let paint = match line {
        Some(join) => stroke(join),
        None => vec![("fill:kind", kind()), ("fill:color", black.clone())],
    };
    let lead = lines(&[&[[-2.0 * TIP, 0.0], [aim, 0.0], [cut, 0.0]]], false);
    let frame = Rect::new(-15.0, -7.0, 15.0, 7.0).to_path(0.1);
    Some(vec![
        new(shape, paint),
        new(lead, stroke("miter")),
        new(crate::commands::new_outline(&frame), Vec::new()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_vector::kurbo::{CubicBez, Line};
    use bae_vector::scene::{FillDraw, StrokeDraw};

    fn solid() -> Brush {
        Brush::Solid([0.0, 0.0, 0.0, 1.0])
    }

    fn lead(points: &[f64]) -> DrawItem {
        let mut path = BezPath::new();
        path.move_to((points[0], 0.0));
        points[1..].iter().for_each(|x| path.line_to((*x, 0.0)));
        DrawItem::Stroke(StrokeDraw {
            path,
            transform: Affine::IDENTITY,
            style: StrokeStyle::default(),
            brush: solid(),
            opacity: 1.0,
            outline: None,
        })
    }

    /// One whose tip is at 14.
    fn arrow(aim: f64, cut: f64) -> Arrow {
        let mut path = BezPath::new();
        path.move_to((5.0, 5.0));
        path.line_to((14.0, 0.0));
        path.line_to((5.0, -5.0));
        path.close_path();
        let head = DrawItem::Fill(FillDraw {
            path,
            transform: Affine::IDENTITY,
            rule: bae_vector::FillRule::NonZero,
            brush: solid(),
            opacity: 1.0,
        });
        Arrow::read(vec![lead(&[-14.0, aim, cut]), head]).unwrap()
    }

    fn near(a: Point, b: (f64, f64)) -> bool {
        a.distance(Point::new(b.0, b.1)) < 1e-3
    }

    #[test]
    fn a_line_ends_in_its_arrowhead() {
        let own = arrow(6.0, 7.0);
        assert_eq!((own.tip, own.aim, own.cut), (14.0, 6.0, 7.0));
        let mut path = BezPath::new();
        path.move_to((0.0, 0.0));
        path.line_to((100.0, 0.0));
        let (line, heads) = with(&path, [None, Some((&own, 2.0))], false, &solid());
        assert!(near(line.elements()[1].end_point().unwrap(), (86.0, 0.0)));
        let [DrawItem::Fill(head)] = heads.as_slice() else {
            panic!("{heads:?}")
        };
        let is = head.path.bounding_box();
        assert!(near(is.origin(), (82.0, -10.0)) && near(Point::new(is.x1, is.y1), (100.0, 10.0)));
        // Beyond the end: the line stays.
        let (line, heads) = with(&path, [Some((&own, 1.0)), None], true, &solid());
        assert!(near(line.elements()[0].end_point().unwrap(), (0.0, 0.0)));
        let DrawItem::Fill(head) = &heads[0] else {
            panic!("{heads:?}")
        };
        let is = head.path.bounding_box();
        assert!(
            (is.x0 + 7.0).abs() < 1e-3 && (is.x1 - 2.0).abs() < 1e-3,
            "{is:?}"
        );
    }

    #[test]
    fn on_a_curve_it_lies_from_where_its_line_says() {
        let own = arrow(6.0, 7.0);
        let curve = CubicBez::new((0.0, 0.0), (50.0, -80.0), (90.0, -40.0), (100.0, 0.0));
        let mut path = vec![PathSeg::Cubic(curve)];
        let to = own.put(&mut path, 3.0, false).unwrap();
        let end = path[0].end();
        assert!((end.distance(curve.p3) - 21.0).abs() < 1e-6, "{end:?}");
        assert!(near(to * Point::new(14.0, 0.0), (100.0, 0.0)));
        let aim = to * Point::new(6.0, 0.0);
        let on = (0..=4000).map(|i| curve.eval(f64::from(i) / 4000.0).distance(aim));
        assert!(on.fold(f64::MAX, f64::min) < 0.02);
        // A line shorter than the arrowhead is all in it.
        let mut path = vec![PathSeg::Line(Line::new((0.0, 0.0), (5.0, 0.0)))];
        own.put(&mut path, 3.0, false).unwrap();
        assert!(near(path[0].end(), (0.0, 0.0)));
    }

    #[test]
    fn those_that_are_always_there_have_all_they_need() {
        for name in KNOWN {
            let all = artwork(name).unwrap();
            assert_eq!(all.len(), 3, "{name}");
            let [shape, lead, frame] = all.as_slice() else {
                panic!("{name}")
            };
            assert!(frame.set.is_empty());
            let NewKind::Path { outline } = &lead.kind else {
                panic!("{name}")
            };
            let x: Vec<f64> = outline.anchors().map(|a| a.at[0]).collect();
            assert!(x[0] < x[1] && x[1] < x[2] && x[2] < TIP, "{name} {x:?}");
            let NewKind::Path { outline } = &shape.kind else {
                panic!("{name}")
            };
            let is = crate::place::bez_path(outline).bounding_box();
            assert!((is.x1 - TIP).abs() < 1.0, "{name} {is:?}");
        }
        assert!(artwork("nothing").is_none());
    }
}
