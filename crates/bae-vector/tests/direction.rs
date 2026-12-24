//! Path direction (AE-SHP-014) against After Effects 26.2.1.
//!
//! The numbers come from frames AE rendered of a project built from scratch
//! by script (a shape layer at the centre of a 256 × 256 comp; the probe is
//! described in `docs/spec/ae/shapes.md`, AE-SHP-014): the centroid of the
//! pixels a 6 px butt-capped stroke covers when Trim Paths ends at 4 % (where
//! the path starts) and at 20 % (which way it runs), and whether a Non-Zero
//! fill covers the overlap of two paths. Pixel centroids sit half a pixel
//! before the geometry (pixel `i` covers `[i, i + 1)`).
//!
//! AE's Shape Direction 2 drew exactly like 1 in every case, a free path
//! drawn counter-clockwise included, so BAE reads both as `Normal`.

use bae_model::BezierPath;
use bae_vector::kurbo::{BezPath, ParamCurve, ParamCurveArclen, PathSeg, Point, Shape};
use bae_vector::{
    BlendMode, Brush, Composite, Direction, DrawItem, EllipseShape, FillRule, Operator, Paint,
    PaintKind, PathItem, PathSource, RectShape, ShapeGroup, ShapeItem, StarShape, StarType,
    StrokeStyle, TrimPaths, VectorScene,
};

#[derive(Clone, Copy, Debug)]
enum Kind {
    Rect,
    Ellipse,
    /// A four-point polygon (outer radius 60).
    Star,
    /// A 120 × 80 rectangle drawn as a free path from its top-left corner,
    /// clockwise or counter-clockwise.
    Path {
        clockwise: bool,
    },
}

fn source(kind: Kind, dx: f64) -> PathSource {
    match kind {
        Kind::Rect => PathSource::Rect(RectShape {
            size: [120.0, 80.0],
            position: [dx, 0.0],
            roundness: 0.0,
        }),
        Kind::Ellipse => PathSource::Ellipse(EllipseShape {
            size: [120.0, 80.0],
            position: [dx, 0.0],
        }),
        Kind::Star => PathSource::Star(StarShape {
            star_type: StarType::Polygon,
            points: 4.0,
            position: [dx, 0.0],
            outer_radius: 60.0,
            ..StarShape::default()
        }),
        Kind::Path { clockwise } => {
            let mut vertices = vec![[-60.0, -40.0], [60.0, -40.0], [60.0, 40.0], [-60.0, 40.0]];
            if !clockwise {
                vertices[1..].reverse();
            }
            for v in &mut vertices {
                v[0] += dx;
            }
            PathSource::Bezier(
                BezierPath {
                    in_tangents: vec![[0.0, 0.0]; 4],
                    out_tangents: vec![[0.0, 0.0]; 4],
                    vertices,
                    closed: true,
                    feather: Vec::new(),
                }
                .into(),
            )
        }
    }
}

fn path(kind: Kind, direction: Direction, dx: f64) -> ShapeItem {
    ShapeItem::Path(PathItem {
        source: source(kind, dx),
        direction,
    })
}

fn paint(kind: PaintKind) -> ShapeItem {
    ShapeItem::Paint(Paint {
        kind,
        brush: Brush::Solid([1.0, 1.0, 1.0, 1.0]),
        opacity: 1.0,
        blend: BlendMode::Normal,
        composite: Composite::Below,
    })
}

/// The stroked centreline with Trim Paths ending at `end` percent.
fn trimmed(kind: Kind, direction: Direction, end: f64) -> BezPath {
    let group = ShapeGroup::new()
        .with(path(kind, direction, 0.0))
        .with(ShapeItem::Operator(Operator::Trim(TrimPaths {
            end,
            ..TrimPaths::default()
        })))
        .with(paint(PaintKind::Stroke(StrokeStyle {
            width: 6.0,
            ..StrokeStyle::default()
        })));
    let scene = VectorScene::from_group(&group);
    match scene.items.as_slice() {
        [DrawItem::Stroke(s)] => s.transform * &s.path,
        other => panic!("{other:?}"),
    }
}

/// Length-weighted centroid of a path, as AE's pixel centroid (half a pixel
/// before the geometry).
fn centroid(path: &BezPath) -> [f64; 2] {
    let (mut sx, mut sy, mut total) = (0.0, 0.0, 0.0);
    for seg in path.segments() {
        let n = 64;
        for i in 0..n {
            let (t0, t1) = (i as f64 / n as f64, (i + 1) as f64 / n as f64);
            let piece: PathSeg = seg.subsegment(t0..t1);
            let len = piece.arclen(1e-6);
            let mid = piece.eval(0.5);
            sx += mid.x * len;
            sy += mid.y * len;
            total += len;
        }
    }
    [sx / total - 0.5, sy / total - 0.5]
}

fn close(got: [f64; 2], ae: [f64; 2]) -> bool {
    (got[0] - ae[0]).hypot(got[1] - ae[1]) <= 1.0
}

/// Shape Direction 1 and 2 (`Normal`) and 3 (`Reversed`): where a trimmed
/// stroke starts and which way it runs.
#[test]
fn trim_paths_start_and_run_as_in_after_effects() {
    let cw = Kind::Path { clockwise: true };
    let ccw = Kind::Path { clockwise: false };
    // (kind, direction, AE start centroid, AE 20 % centroid)
    #[allow(clippy::type_complexity)]
    let cases: [(Kind, Direction, [f64; 2], [f64; 2]); 10] = [
        (Kind::Rect, Direction::Normal, [59.5, -32.5], [59.5, -0.5]),
        (
            Kind::Rect,
            Direction::Reversed,
            [51.5, -40.5],
            [19.5, -40.5],
        ),
        (
            Kind::Ellipse,
            Direction::Normal,
            [5.9, -40.3],
            [29.6, -32.5],
        ),
        (
            Kind::Ellipse,
            Direction::Reversed,
            [-6.9, -40.3],
            [-30.6, -32.5],
        ),
        (Kind::Star, Direction::Normal, [4.3, -55.7], [23.5, -36.5]),
        (
            Kind::Star,
            Direction::Reversed,
            [-5.3, -55.7],
            [-24.5, -36.5],
        ),
        (cw, Direction::Normal, [-52.5, -40.5], [-20.5, -40.5]),
        (cw, Direction::Reversed, [-60.5, -32.5], [-60.5, -0.5]),
        (ccw, Direction::Normal, [-60.5, -32.5], [-60.5, -0.5]),
        (ccw, Direction::Reversed, [-52.5, -40.5], [-20.5, -40.5]),
    ];
    for (kind, direction, start, run) in cases {
        let s = centroid(&trimmed(kind, direction, 4.0));
        let r = centroid(&trimmed(kind, direction, 20.0));
        assert!(
            close(s, start) && close(r, run),
            "{kind:?} {direction:?}: start {s:?} (AE {start:?}), run {r:?} (AE {run:?})"
        );
    }
}

/// Two overlapping paths under one Non-Zero fill: the overlap is a hole when
/// they run opposite ways. The first path is always the default direction
/// (for the free path, drawn clockwise); the second is moved right by 60.
#[test]
fn non_zero_overlap_is_a_hole_only_for_opposite_directions_as_in_after_effects() {
    let cw = Kind::Path { clockwise: true };
    let ccw = Kind::Path { clockwise: false };
    // (first, second, second's direction, AE filled the overlap)
    let cases = [
        (Kind::Rect, Kind::Rect, Direction::Normal, true),
        (Kind::Rect, Kind::Rect, Direction::Reversed, false),
        (Kind::Ellipse, Kind::Ellipse, Direction::Normal, true),
        (Kind::Ellipse, Kind::Ellipse, Direction::Reversed, false),
        (cw, cw, Direction::Normal, true),
        (cw, cw, Direction::Reversed, false),
        (cw, ccw, Direction::Normal, false),
        (cw, ccw, Direction::Reversed, true),
    ];
    for (first, second, direction, filled) in cases {
        let group = ShapeGroup::new()
            .with(path(first, Direction::Normal, -30.0))
            .with(path(second, direction, 30.0))
            .with(paint(PaintKind::Fill(FillRule::NonZero)));
        let scene = VectorScene::from_group(&group);
        let [DrawItem::Fill(f)] = scene.items.as_slice() else {
            panic!("{:?}", scene.items);
        };
        let winding = (f.transform * &f.path).winding(Point::ZERO);
        assert_eq!(
            winding != 0,
            filled,
            "{first:?} + {second:?} {direction:?}: winding {winding}"
        );
        // Outside the overlap both cover it once.
        assert_ne!((f.transform * &f.path).winding(Point::new(-60.0, 0.0)), 0);
    }
}
