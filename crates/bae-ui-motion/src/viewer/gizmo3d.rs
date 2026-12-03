//! The 3D gizmo of a selected 3D layer, at its anchor point, as AE 26 draws
//! its 3D Gizmo modes (measured on AE 26.2):
//!
//! - Universal (the default): red X, green Y and blue Z arrows move the layer
//!   along one axis, a square on each axis scales it along that axis, and
//!   three quarter arcs with a dot in the middle turn it about one axis
//!   (Orientation).
//! - Position: the arrows, and a square in each axis plane that moves the
//!   layer in that plane.
//! - Scale: axis lines ending in squares, a triangle joining their ends whose
//!   edge bars scale the two axes they join, and a centre knob that scales all
//!   three.
//! - Rotation: three full rings, their far halves dimmed, each with an
//!   arrowhead (Orientation or X / Y / Z Rotation, the Rotation tool's Set
//!   option).
//!
//! Turning shows only the ring turned, magenta lines at the start and the
//! current angle, and the angle turned. Moving and turning use the toolbar's
//! axis mode (the layer's axes, the comp's, or the view's); scaling always the
//! layer's own.

use bae_anim::EvaluatedLayer;
use bae_anim::glam::{DVec2, DVec3};
use bae_render::camera::{Camera, Projection};
use egui::{Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, vec2};

use crate::render::{self, View};
use crate::tools::AxisMode;

/// What the gizmo shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Style {
    Universal,
    Arrows,
    Scale,
    Rings,
}

/// A part of the gizmo a press grabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// An axis arrow: move along the axis.
    Arrow(usize),
    /// The square in the plane across the axis: move in that plane.
    Plane(usize),
    /// An axis square: scale along the axis.
    Square(usize),
    /// The triangle edge across from the axis: scale the other two.
    Edge(usize),
    /// The centre knob of the Scale gizmo: scale all three.
    Center,
    /// A ring or arc: turn about the axis.
    Ring(usize),
}

/// Arrow length and ring radius on screen (points).
pub(super) const SIZE: f32 = 70.0;
/// Universal's arcs and squares, as a fraction of [`SIZE`].
const INNER: f64 = 0.6;
/// How close to a part a press picks it (points).
const PICK: f32 = 6.0;
const COLORS: [Color32; 3] = [
    Color32::from_rgb(0xf0, 0x3c, 0x3c),
    Color32::from_rgb(0x3c, 0xd2, 0x3c),
    Color32::from_rgb(0x3c, 0x78, 0xff),
];
/// The arrowheads: lighter tints of the axis colours.
const TINTS: [Color32; 3] = [
    Color32::from_rgb(0xff, 0x96, 0x96),
    Color32::from_rgb(0x96, 0xf0, 0x96),
    Color32::from_rgb(0x96, 0xb9, 0xff),
];
const KNOB: Color32 = Color32::from_rgb(0xa0, 0xa0, 0xa0);
/// The start and current angle of a turn.
const MAGENTA: Color32 = Color32::from_rgb(0xff, 0x40, 0xff);
const RING_SEGMENTS: usize = 64;
/// |cos| of the angle between an axis and the view below which the circle
/// about it is edge-on (about 80°).
const EDGE_ON: f64 = 0.17;

pub(super) struct Gizmo {
    /// The anchor point (comp space).
    pub origin: DVec3,
    /// The gizmo's unit axes (comp space).
    pub axes: [DVec3; 3],
    /// Comp-space length shown [`SIZE`] points long at the anchor.
    length: f64,
    /// From the anchor toward the viewer (unit): the near half of a ring.
    toward: DVec3,
}

impl Gizmo {
    /// The gizmo of `l` in `view`: 3D layers in front of the camera.
    pub fn of(l: &EvaluatedLayer, view: &View, mode: AxisMode) -> Option<Gizmo> {
        if !render::is_3d(l) {
            return None;
        }
        let (camera, size) = view.camera?;
        let origin = l.world_matrix.transform_point3(l.transform.anchor_point);
        let m = match mode {
            AxisMode::Local => l.world_matrix,
            AxisMode::World => bae_anim::glam::DMat4::IDENTITY,
            AxisMode::View => camera.world,
        };
        let axes = [m.x_axis, m.y_axis, m.z_axis].map(|a| a.truncate().normalize_or_zero());
        let at = camera.project(origin, size)?;
        let depth = camera.view().transform_point3(origin).z;
        let per_pixel = (camera.unproject(at + DVec2::X, depth, size)
            - camera.unproject(at, depth, size))
        .length();
        let length = f64::from(SIZE / view.scale.max(1e-6)) * per_pixel;
        let toward = match camera.projection {
            Projection::Perspective => (camera.position() - origin).normalize_or_zero(),
            Projection::Orthographic { .. } => -camera.direction(),
        };
        Some(Gizmo {
            origin,
            axes,
            length,
            toward,
        })
    }

    /// `origin + v · length` on screen.
    fn at(&self, view: &View, v: DVec3) -> Option<Pos2> {
        view.project(self.origin + v * self.length, true)
    }

    fn arrow(&self, view: &View, i: usize) -> Option<[Pos2; 2]> {
        Some([self.at(view, DVec3::ZERO)?, self.at(view, self.axes[i])?])
    }

    /// The other two axes, in order.
    fn plane_axes(&self, i: usize) -> (DVec3, DVec3) {
        (self.axes[(i + 1) % 3], self.axes[(i + 2) % 3])
    }

    /// Points of the circle about axis `i`, `radius` lengths, over the angles
    /// `from..=to` (radians from the next axis toward the one after), with
    /// whether each faces the viewer.
    fn circle(
        &self,
        view: &View,
        i: usize,
        radius: f64,
        (from, to): (f64, f64),
    ) -> Vec<(Pos2, bool)> {
        let (u, v) = self.plane_axes(i);
        let n = ((to - from).abs() / std::f64::consts::TAU * RING_SEGMENTS as f64).ceil() as usize;
        (0..=n.max(2))
            .filter_map(|k| {
                let t = from + (to - from) * k as f64 / n.max(2) as f64;
                let d = (u * t.cos() + v * t.sin()) * radius;
                Some((self.at(view, d)?, d.dot(self.toward) >= -1e-6))
            })
            .collect()
    }

    fn ring(&self, view: &View, i: usize) -> Vec<(Pos2, bool)> {
        self.circle(view, i, 1.0, (0.0, std::f64::consts::TAU))
    }

    /// Universal's quarter arc about axis `i`, between the other two axes.
    fn arc(&self, view: &View, i: usize) -> Vec<(Pos2, bool)> {
        self.circle(view, i, INNER, (0.0, std::f64::consts::FRAC_PI_2))
    }

    /// The grab dot in the middle of an arc.
    fn dot(&self, view: &View, i: usize) -> Option<Pos2> {
        let (u, v) = self.plane_axes(i);
        self.at(view, (u + v).normalize_or_zero() * INNER)
    }

    /// Where the square of axis `i` is.
    fn square(&self, view: &View, style: Style, i: usize) -> Option<Pos2> {
        let along = if style == Style::Universal {
            INNER
        } else {
            1.0
        };
        self.at(view, self.axes[i] * along)
    }

    /// The move-in-a-plane square across axis `i` (Position).
    fn plane(&self, view: &View, i: usize) -> Option<[Pos2; 4]> {
        let (u, v) = self.plane_axes(i);
        let (a, b) = (0.18, 0.42);
        Some([
            self.at(view, u * a + v * a)?,
            self.at(view, u * b + v * a)?,
            self.at(view, u * b + v * b)?,
            self.at(view, u * a + v * b)?,
        ])
    }

    /// The bar on the triangle edge across from axis `i` (Scale).
    fn edge(&self, view: &View, i: usize) -> Option<[Pos2; 2]> {
        let (u, v) = self.plane_axes(i);
        let (a, b) = (self.at(view, u)?, self.at(view, v)?);
        let mid = a + (b - a) * 0.5;
        Some([mid - (b - a) * 0.18, mid + (b - a) * 0.18])
    }

    /// `active`: the part hovered or dragged.
    pub fn paint(&self, painter: &Painter, view: &View, style: Style, active: Option<Part>) {
        let width = |part: Part| if active == Some(part) { 3.0 } else { 1.5 };
        match style {
            Style::Rings => {
                for (i, color) in COLORS.into_iter().enumerate() {
                    let stroke = Stroke::new(width(Part::Ring(i)), color);
                    curve(painter, &self.ring(view, i), stroke);
                    self.ring_arrowhead(painter, view, i);
                    if let Some([a, b]) = self.arrow(view, i) {
                        painter.line_segment([a, a + (b - a) * 0.25], Stroke::new(1.5, color));
                    }
                }
                self.knob(painter, view, 4.0);
            }
            Style::Universal => {
                for (i, color) in COLORS.into_iter().enumerate() {
                    if self.edge_on(i) {
                        let dim = Stroke::new(1.0, color.gamma_multiply(0.35));
                        curve(painter, &self.arc(view, i), dim);
                        continue;
                    }
                    // The quarter arcs are drawn whole, also where they bend
                    // away from the viewer.
                    let arc = self.arc(view, i).into_iter().map(|(p, _)| p).collect();
                    painter.add(Shape::line(arc, Stroke::new(width(Part::Ring(i)), color)));
                    if let Some(d) = self.dot(view, i) {
                        let r = if active == Some(Part::Ring(i)) {
                            5.5
                        } else {
                            4.0
                        };
                        painter.circle_filled(d, r, color);
                    }
                }
                for (i, color) in COLORS.into_iter().enumerate() {
                    self.paint_arrow(painter, view, i, width(Part::Arrow(i)));
                    if let Some(c) = self.square(view, style, i) {
                        let s = if active == Some(Part::Square(i)) {
                            9.0
                        } else {
                            7.0
                        };
                        painter.rect_filled(Rect::from_center_size(c, vec2(s, s)), 0.0, color);
                    }
                }
                self.knob(painter, view, 4.0);
            }
            Style::Arrows => {
                for (i, color) in COLORS.into_iter().enumerate() {
                    if let Some(q) = self.plane(view, i) {
                        let on = active == Some(Part::Plane(i));
                        let fill = color.gamma_multiply(if on { 0.5 } else { 0.25 });
                        painter.add(Shape::convex_polygon(
                            q.to_vec(),
                            fill,
                            Stroke::new(if on { 2.0 } else { 1.0 }, color),
                        ));
                        // The coloured block at the outer corner.
                        let c = q[2] + (q[0] - q[2]) * 0.25;
                        painter.add(Shape::convex_polygon(
                            vec![
                                q[2],
                                q[2] + (q[3] - q[2]) * 0.25,
                                c,
                                q[2] + (q[1] - q[2]) * 0.25,
                            ],
                            color,
                            Stroke::NONE,
                        ));
                    }
                }
                for i in 0..3 {
                    self.paint_arrow(painter, view, i, width(Part::Arrow(i)));
                }
            }
            Style::Scale => {
                let tips: Vec<Option<Pos2>> = (0..3).map(|i| self.at(view, self.axes[i])).collect();
                for (i, color) in COLORS.into_iter().enumerate() {
                    let (j, k) = ((i + 1) % 3, (i + 2) % 3);
                    if let (Some(a), Some(b)) = (tips[j], tips[k]) {
                        painter.line_segment([a, b], Stroke::new(1.0, KNOB));
                    }
                    if let Some(bar) = self.edge(view, i) {
                        let w = if active == Some(Part::Edge(i)) {
                            6.0
                        } else {
                            4.0
                        };
                        painter.line_segment(bar, Stroke::new(w, color));
                    }
                }
                for (i, color) in COLORS.into_iter().enumerate() {
                    if let Some([a, b]) = self.arrow(view, i) {
                        painter.line_segment([a, b], Stroke::new(width(Part::Square(i)), color));
                        let s = if active == Some(Part::Square(i)) {
                            9.0
                        } else {
                            7.0
                        };
                        painter.rect_filled(Rect::from_center_size(b, vec2(s, s)), 0.0, color);
                    }
                }
                self.knob(
                    painter,
                    view,
                    if active == Some(Part::Center) {
                        6.5
                    } else {
                        5.0
                    },
                );
            }
        }
    }

    fn paint_arrow(&self, painter: &Painter, view: &View, i: usize, width: f32) {
        let Some([a, b]) = self.arrow(view, i) else {
            return;
        };
        painter.line_segment([a, b], Stroke::new(width, COLORS[i]));
        if (b - a).length() > 8.0 {
            let d = (b - a).normalized();
            let n = vec2(-d.y, d.x);
            painter.add(Shape::convex_polygon(
                vec![b + d * 9.0, b + n * 4.5, b - n * 4.5],
                TINTS[i],
                Stroke::NONE,
            ));
        } else {
            // Pointing at the viewer (or away): a round end.
            painter.circle_filled(b, 5.0, TINTS[i]);
        }
    }

    /// The arrowhead on ring `i`, pointing the way a positive turn goes.
    fn ring_arrowhead(&self, painter: &Painter, view: &View, i: usize) {
        let (u, v) = self.plane_axes(i);
        let t = std::f64::consts::FRAC_PI_4;
        let (Some(p), Some(q)) = (
            self.at(view, u * t.cos() + v * t.sin()),
            self.at(view, u * (t + 0.15).cos() + v * (t + 0.15).sin()),
        ) else {
            return;
        };
        let d = (q - p).normalized();
        if !d.is_finite() || (q - p).length() < 0.5 {
            return;
        }
        let n = vec2(-d.y, d.x);
        let color = if (u * t.cos() + v * t.sin()).dot(self.toward) >= 0.0 {
            COLORS[i]
        } else {
            COLORS[i].gamma_multiply(0.35)
        };
        painter.add(Shape::convex_polygon(
            vec![p + d * 8.0, p + n * 4.0, p - n * 4.0],
            color,
            Stroke::NONE,
        ));
    }

    fn knob(&self, painter: &Painter, view: &View, radius: f32) {
        if let Some(c) = self.at(view, DVec3::ZERO) {
            painter.circle_filled(c, radius, KNOB);
        }
    }

    /// While ring `axis` turns: only that ring, magenta lines from the centre
    /// toward where the drag started and where the pointer is (screen), and
    /// the angle turned (degrees).
    pub fn paint_turn(
        &self,
        painter: &Painter,
        view: &View,
        axis: usize,
        pointer: [Pos2; 2],
        turned: f64,
    ) {
        curve(
            painter,
            &self.ring(view, axis),
            Stroke::new(2.5, COLORS[axis]),
        );
        let Some(c) = self.at(view, DVec3::ZERO) else {
            return;
        };
        let stroke = Stroke::new(1.5, MAGENTA);
        for p in pointer {
            let d = (p - c).normalized();
            if d.is_finite() {
                painter.line_segment([c, c + d * SIZE], stroke);
            }
        }
        let text = format!("{turned:.1}°");
        let galley = painter.layout_no_wrap(text, FontId::proportional(12.0), Color32::BLACK);
        let rect = Rect::from_min_size(c + vec2(12.0, -30.0), galley.size() + vec2(10.0, 4.0));
        painter.rect_filled(rect, 4.0, Color32::WHITE);
        painter.galley(rect.min + vec2(5.0, 2.0), galley, Color32::BLACK);
    }

    /// Whether the circle about axis `i` (and the plane across it) is seen
    /// nearly edge-on: a line on screen, not something to grab.
    fn edge_on(&self, i: usize) -> bool {
        self.axes[i].dot(self.toward).abs() < EDGE_ON
    }

    /// Whether axis `i` is long enough on screen to grab (not pointing at
    /// the viewer).
    fn grabbable(&self, view: &View, i: usize) -> bool {
        self.arrow(view, i)
            .is_some_and(|[a, b]| a.distance(b) >= 2.0 * PICK)
    }

    /// The part under `pos`. Parts seen end-on or edge-on are left to the
    /// layer below (a drag along them would not move).
    pub fn hit(&self, view: &View, pos: Pos2, style: Style) -> Option<Part> {
        let near = |p: Option<Pos2>, r: f32| p.is_some_and(|p| p.distance(pos) <= r);
        let to_curve = |c: &[(Pos2, bool)]| {
            c.windows(2)
                .map(|w| segment_distance(pos, w[0].0, w[1].0))
                .fold(f32::INFINITY, f32::min)
        };
        let to_arrow = |i: usize| {
            self.arrow(view, i)
                .map_or(f32::INFINITY, |[a, b]| segment_distance(pos, a, b))
        };
        let axes = || (0..3).filter(|&i| self.grabbable(view, i));
        let nearest = |parts: &mut dyn Iterator<Item = (Part, f32)>| {
            parts
                .filter(|(_, d)| *d <= PICK)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(p, _)| p)
        };
        let square = || axes().find(|&i| near(self.square(view, style, i), PICK));
        match style {
            // A ring turns by the angle about the centre on screen: one seen
            // edge-on still turns (nothing else is there to grab).
            Style::Rings => {
                nearest(&mut (0..3).map(|i| (Part::Ring(i), to_curve(&self.ring(view, i)))))
            }
            Style::Universal => {
                let arcs = || (0..3).filter(|&i| !self.edge_on(i));
                if let Some(i) = arcs().find(|&i| near(self.dot(view, i), PICK + 1.0)) {
                    return Some(Part::Ring(i));
                }
                if let Some(i) = square() {
                    return Some(Part::Square(i));
                }
                // An arrow before an arc it crosses.
                nearest(
                    &mut axes()
                        .map(|i| (Part::Arrow(i), to_arrow(i)))
                        .chain(arcs().map(|i| (Part::Ring(i), to_curve(&self.arc(view, i)) + 1.0))),
                )
            }
            Style::Arrows => {
                if let Some(i) = (0..3).filter(|&i| !self.edge_on(i)).find(|&i| {
                    self.plane(view, i)
                        .is_some_and(|q| render::quad_contains(&q, pos))
                }) {
                    return Some(Part::Plane(i));
                }
                nearest(&mut axes().map(|i| (Part::Arrow(i), to_arrow(i))))
            }
            Style::Scale => {
                if let Some(i) = square() {
                    return Some(Part::Square(i));
                }
                if near(self.at(view, DVec3::ZERO), PICK + 1.0) {
                    return Some(Part::Center);
                }
                nearest(
                    &mut (0..3)
                        .map(|i| {
                            let d = self
                                .edge(view, i)
                                .map_or(f32::INFINITY, |[a, b]| segment_distance(pos, a, b));
                            (Part::Edge(i), d)
                        })
                        .chain(axes().map(|i| (Part::Square(i), to_arrow(i)))),
                )
            }
        }
    }
}

/// A polyline whose points facing away from the viewer are dimmed.
fn curve(painter: &Painter, points: &[(Pos2, bool)], stroke: Stroke) {
    let back = Stroke::new(stroke.width.min(1.5), stroke.color.gamma_multiply(0.35));
    for w in points.windows(2) {
        let s = if w[0].1 && w[1].1 { stroke } else { back };
        painter.line_segment([w[0].0, w[1].0], s);
    }
}

fn segment_distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// The pointer's ray through comp pixel `p`: origin and unit direction.
pub(super) fn ray(camera: &Camera, size: DVec2, p: DVec2) -> (DVec3, DVec3) {
    match camera.projection {
        Projection::Perspective => {
            let eye = camera.position();
            (eye, (camera.unproject(p, 1.0, size) - eye).normalize())
        }
        Projection::Orthographic { .. } => (camera.unproject(p, 0.0, size), camera.direction()),
    }
}

/// Where along the line `origin + dir · t` the pointer at comp pixel `p` is:
/// the point closest to its ray (`None` when the line points along the ray).
pub(super) fn along(
    camera: &Camera,
    size: DVec2,
    p: DVec2,
    origin: DVec3,
    dir: DVec3,
) -> Option<f64> {
    let (o, r) = ray(camera, size, p);
    let w = origin - o;
    let (a, b, c) = (dir.dot(dir), dir.dot(r), r.dot(r));
    let den = a * c - b * b;
    (den.abs() > 1e-9 * a * c).then(|| (b * r.dot(w) - c * dir.dot(w)) / den)
}

/// Where the pointer at comp pixel `p` meets the plane through `origin`
/// across `normal` (`None` when the plane is edge-on).
pub(super) fn on_plane(
    camera: &Camera,
    size: DVec2,
    p: DVec2,
    origin: DVec3,
    normal: DVec3,
) -> Option<DVec3> {
    let (o, r) = ray(camera, size, p);
    let den = r.dot(normal);
    (den.abs() > 1e-6).then(|| o + r * ((origin - o).dot(normal) / den))
}

/// The sign that turns a clockwise drag on screen into the rotation about
/// `axis` (positive when the axis points away from the viewer).
pub(super) fn spin_sign(camera: &Camera, origin: DVec3, axis: DVec3) -> f64 {
    let view_dir = match camera.projection {
        Projection::Perspective => origin - camera.position(),
        Projection::Orthographic { .. } => camera.direction(),
    };
    if axis.dot(view_dir) >= 0.0 { 1.0 } else { -1.0 }
}
