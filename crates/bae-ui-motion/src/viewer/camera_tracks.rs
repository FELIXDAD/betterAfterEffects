use super::{Tool, View};
use crate::session::SharedSession;
use bae_anim::EvaluatedComp;
use bae_anim::camera_points::Marks;
use bae_anim::glam::{DQuat, DVec2, DVec3};
use bae_model::effect::camera_tracks::{self, BAR, DISPLAY_POINTS, EDGE, EDGE_OPACITY, EDGE_SHADE};
use bae_model::{PrimPath, Time, Value};
use bae_motion::camera_track::{MATCH_NAME, attach::Plane};
use bae_motion::query;
use bae_ui::{PanelContext, tr};
use egui::{Color32, Mesh, Painter, Pos2, Rect, Response, Shape, Stroke, Ui, vec2};
use std::{collections::BTreeSet, time::Duration};

#[derive(Default)]
pub(super) struct Selection {
    effect: Option<PrimPath>,
    ids: BTreeSet<u32>,
    start: Option<Pos2>,
    /// The selected points shown at `time` (what Delete removes).
    visible: BTreeSet<u32>,
    time: Time,
}
/// The context menu's objects: the action, the item that also creates the
/// camera, and the one after it exists.
const ONE: [(&str, &str, &str); 3] = [
    ("text", "Create Text and Camera", "Create Text"),
    ("solid", "Create Solid and Camera", "Create Solid"),
    ("null", "Create Null and Camera", "Create Null"),
];
const EACH: [(&str, &str, &str); 3] = [
    (
        "texts",
        "Create @0 Text Layers and Camera",
        "Create @0 Text Layers",
    ),
    ("solids", "Create @0 Solids and Camera", "Create @0 Solids"),
    ("nulls", "Create @0 Nulls and Camera", "Create @0 Nulls"),
];
/// With or without a camera, then with or without a light.
const SHADOW: [[&str; 2]; 2] = [
    [
        "Create Shadow Catcher, Camera and Light",
        "Create Shadow Catcher and Camera",
    ],
    ["Create Shadow Catcher and Light", "Create Shadow Catcher"],
];
pub(crate) const ZH: &[(&str, &str)] = &[
    ("Set Ground Plane and Origin", "设置地平面和原点"),
    ("Create Text and Camera", "创建文本和摄像机"),
    ("Create Solid and Camera", "创建实底和摄像机"),
    ("Create Null and Camera", "创建空白和摄像机"),
    (SHADOW[0][0], "创建阴影捕手、摄像机和光"),
    (SHADOW[0][1], "创建阴影捕手和摄像机"),
    (SHADOW[1][0], "创建阴影捕手和光"),
    (SHADOW[1][1], "创建阴影捕手"),
    ("Create Text", "创建文本"),
    ("Create Solid", "创建实底"),
    ("Create Null", "创建空白"),
    (
        "Create @0 Text Layers and Camera",
        "创建 @0 文本图层和摄像机",
    ),
    ("Create @0 Solids and Camera", "创建 @0 实底和摄像机"),
    ("Create @0 Nulls and Camera", "创建 @0 个空白和摄像机"),
    ("Create @0 Text Layers", "创建 @0 文本图层"),
    ("Create @0 Solids", "创建 @0 实底"),
    ("Create @0 Nulls", "创建 @0 个空白"),
    ("Delete Selected Point", "删除选定的点"),
    ("Delete Selected Points", "删除选定的点"),
];
/// Circles on the target, from its center to its edge.
const RINGS: usize = 10;
struct Mark {
    id: u32,
    pos: Pos2,
    size: f32,
    color: Color32,
    /// The solved point as the camera sees it, in composition pixels.
    place: Option<DVec3>,
}
impl Mark {
    /// How far from the point its mark reaches.
    fn reach(&self) -> f32 {
        (EDGE[1] * self.size * std::f32::consts::FRAC_1_SQRT_2).max(5.)
    }
    /// AE's mark: four bars along the diagonals on darker ones.
    fn paint(&self, color: Color32, shapes: &mut Vec<Shape>) {
        let dark = |c: u8| (f32::from(c) * EDGE_SHADE) as u8;
        let [r, g, b, _] = self.color.to_array();
        let edge = Color32::from_rgb(dark(r), dark(g), dark(b));
        self.bars(EDGE, edge.gamma_multiply(EDGE_OPACITY), shapes);
        self.bars(BAR, color, shapes);
    }
    fn bars(&self, bar: [f32; 3], color: Color32, shapes: &mut Vec<Shape>) {
        let [from, to, half] = bar.map(|v| v * self.size);
        for (x, y) in [(1., 1.), (1., -1.), (-1., 1.), (-1., -1.)] {
            let along = vec2(x, y) * std::f32::consts::FRAC_1_SQRT_2;
            let bar = [self.pos + along * from, self.pos + along * to];
            shapes.push(Shape::line_segment(bar, Stroke::new(2. * half, color)));
        }
    }
    /// A selected point's mark: yellow bars on a pale disc, with five dots.
    fn paint_selected(&self, shapes: &mut Vec<Shape>) {
        let pale = Color32::from_rgba_unmultiplied(255, 255, 150, 160);
        let inner = Color32::from_rgba_unmultiplied(220, 225, 40, 128);
        shapes.push(Shape::circle_filled(self.pos, 17. * self.size, pale));
        self.bars([5., 14.5, 3.7], Color32::from_rgb(255, 255, 50), shapes);
        shapes.push(Shape::circle_filled(self.pos, 7. * self.size, inner));
        for (x, y) in [(0., 0.), (1., 0.), (-1., 0.), (0., 1.), (0., -1.)] {
            let dot = self.pos + vec2(x, y) * 7. * self.size;
            shapes.push(Shape::circle_filled(
                dot,
                1.2 * self.size,
                Color32::from_black_alpha(200),
            ));
        }
    }
}
/// The target AE lays on the plane of the points: rings around a clear
/// center, seen by the camera.
fn target(plane: &Plane, radius: f64, project: impl Fn(DVec3) -> Pos2) -> Option<Shape> {
    const STEPS: usize = 96;
    // A camera pixel at the center, for smooth edges.
    let aside = plane.origin + DVec3::X * radius * 1e-3;
    let pixel = radius * 1e-3 / f64::from(project(aside).distance(project(plane.origin)));
    let color = |ring: usize| match ring {
        0 => Color32::TRANSPARENT,
        RINGS.. => Color32::TRANSPARENT,
        ring if ring % 2 == 1 => Color32::from_rgba_unmultiplied(128, 0, 0, 128),
        _ => Color32::from_rgba_unmultiplied(255, 0, 0, 128),
    };
    let mut mesh = Mesh::default();
    for circle in 1..=RINGS {
        let at = radius * circle as f64 / RINGS as f64;
        for (r, color) in [
            (at - pixel / 2., color(circle - 1)),
            (at + pixel / 2., color(circle)),
        ] {
            for step in 0..STEPS {
                let (y, x) = (step as f64 / STEPS as f64 * std::f64::consts::TAU).sin_cos();
                let p = plane.origin + plane.basis * DVec3::new(x * r, y * r, 0.);
                if p.z < 1. {
                    return None;
                }
                mesh.colored_vertex(project(p), color);
            }
        }
    }
    let row = STEPS as u32;
    for ring in 0..2 * RINGS as u32 - 1 {
        for step in 0..row {
            let (a, b) = (ring * row + step, ring * row + (step + 1) % row);
            mesh.add_triangle(a, b, a + row);
            mesh.add_triangle(b, b + row, a + row);
        }
    }
    Some(Shape::mesh(mesh))
}
/// The three neighbors around `p`: its triangle in the Delaunay triangulation
/// of `points`.
fn around(points: &[Pos2], p: Pos2) -> Option<[usize; 3]> {
    // Lifted onto a paraboloid, that is the lowest triangle over `p`. Walk
    // down to it from one that holds everything.
    const FAR: f64 = 1e7;
    let n = points.len();
    let at = |i: usize| match i.checked_sub(n) {
        None => DVec2::new(f64::from(points[i].x - p.x), f64::from(points[i].y - p.y)),
        Some(0) => DVec2::new(0., -FAR),
        Some(1) => DVec2::new(FAR, FAR),
        Some(_) => DVec2::new(-FAR, FAR),
    };
    let mut triangle = [n, n + 1, n + 2];
    for _ in 0..1000 {
        let [a, b, c] = triangle.map(at);
        let (u, v) = (b - a, c - a);
        let area = u.perp_dot(v);
        let (lift, up, vp) = (
            a.length_squared(),
            b.length_squared() - a.length_squared(),
            c.length_squared() - a.length_squared(),
        );
        let slope = DVec2::new(up * v.y - vp * u.y, vp * u.x - up * v.x) / area;
        let below = |i: &usize| {
            let q = at(*i);
            q.length_squared() - lift - slope.dot(q - a)
        };
        let lowest = (0..n)
            .filter(|i| !triangle.contains(i))
            .min_by(|i, j| below(i).total_cmp(&below(j)));
        let Some(lowest) = lowest.filter(|i| below(i) < -1e-6 * (1. + lift)) else {
            return triangle.iter().all(|i| *i < n).then_some(triangle);
        };
        triangle = (0..3).find_map(|k| {
            let mut next = triangle;
            next[k] = lowest;
            let [a, b, c] = next.map(at);
            let sides = [b.perp_dot(c), c.perp_dot(a), a.perp_dot(b)];
            let area = (b - a).perp_dot(c - a);
            (area != 0. && sides.iter().all(|s| s * area >= 0.)).then_some(next)
        })?;
    }
    None
}
impl Selection {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn frame(
        &mut self,
        ui: &Ui,
        resp: &Response,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        comp: &EvaluatedComp,
        view: &View,
        time: Time,
        painter: &Painter,
        tool: Tool,
    ) -> bool {
        let (selected, layers) = {
            let s = session.lock();
            (s.selected_effects.clone(), s.selected_layers.clone())
        };
        // Only a selected layer's selected tracker owns the Selection tool.
        let Some((layer, effect)) = crate::common::layers_in(comp, &layers).find_map(|layer| {
            layer
                .effects
                .iter()
                .find(|e| e.enabled && e.match_name == MATCH_NAME && selected.contains(&e.path))
                .map(|e| (layer, e))
        }) else {
            *self = Self::default();
            return false;
        };
        if self.effect.as_ref() != Some(&effect.path) {
            *self = Self {
                effect: Some(effect.path.clone()),
                ..Default::default()
            };
        }
        let found = bae_anim::camera_points::marks(effect.param(DISPLAY_POINTS), false);
        let Ok(found) = found else {
            // Being read on a thread of its own.
            ui.ctx().request_repaint_after(Duration::from_millis(30));
            return false;
        };
        let Some(Marks { shot, points }) = found else {
            return false;
        };
        let value = |id, default| effect.param(id).and_then(Value::as_f64).unwrap_or(default);
        let source = value(405, 2.) == 1.;
        let scale = (value(407, 100.) as f32 / 100.).max(0.);
        let half = DVec2::new(f64::from(comp.width), f64::from(comp.height)) * 0.5;
        let in_comp = |[x, y]: [f32; 2]| {
            let p = DVec3::new(f64::from(x), f64::from(y), 0.);
            layer.world_matrix.transform_point3(p).truncate()
        };
        let marks: Vec<_> = points
            .into_iter()
            .filter_map(|point| {
                let pos = view.to_screen(in_comp(point.position(source)?));
                let [r, g, b] = camera_tracks::color(point.id);
                let depth = f64::from(point.depth);
                let ray = (in_comp(point.projected) - half) / f64::from(shot.zoom);
                Some(Mark {
                    id: point.id,
                    pos,
                    size: scale * point.size(shot),
                    color: Color32::from_rgb(r, g, b),
                    place: (depth >= 0.).then(|| (ray * depth).extend(depth)),
                })
            })
            .collect();
        if marks.is_empty() || tool != Tool::Selection {
            self.visible.clear();
            let mut shapes = Vec::new();
            for mark in marks.iter().filter(|m| m.size > 0.) {
                mark.paint(mark.color, &mut shapes);
            }
            painter.extend(shapes);
            return false;
        }
        let nearest = |p: Pos2| {
            marks
                .iter()
                .filter(|m| m.pos.distance(p) <= m.reach() + 3.)
                .min_by(|a, b| a.pos.distance_sq(p).total_cmp(&b.pos.distance_sq(p)))
        };
        // Between points: the three around the pointer, which make a plane.
        let solved: Vec<_> = marks.iter().filter(|m| m.place.is_some()).collect();
        let positions: Vec<_> = solved.iter().map(|m| m.pos).collect();
        let pick = |p: Pos2| match nearest(p) {
            Some(mark) => vec![mark.id],
            None => around(&positions, p)
                .map(|t| t.map(|i| solved[i].id).to_vec())
                .unwrap_or_default(),
        };
        let modifiers = ui.input(|i| i.modifiers);
        if resp.drag_started_by(egui::PointerButton::Primary) {
            self.start = ui.input(|i| i.pointer.press_origin());
        }
        if let Some(start) = self.start
            && let Some(end) = resp.interact_pointer_pos()
        {
            let rect = Rect::from_two_pos(start, end);
            painter.rect_stroke(
                rect,
                0.,
                Stroke::new(1., Color32::WHITE),
                egui::StrokeKind::Inside,
            );
            if resp.drag_stopped() {
                if !modifiers.shift && !modifiers.alt {
                    self.ids.clear();
                }
                for mark in &marks {
                    if rect.contains(mark.pos) {
                        if modifiers.alt {
                            self.ids.remove(&mark.id);
                        } else {
                            self.ids.insert(mark.id);
                        }
                    }
                }
                self.start = None;
            }
        }
        if resp.clicked_by(egui::PointerButton::Primary)
            && let Some(pos) = resp.interact_pointer_pos()
        {
            if !modifiers.shift && !modifiers.alt {
                self.ids.clear();
            }
            for id in pick(pos) {
                if modifiers.alt {
                    self.ids.remove(&id);
                } else {
                    self.ids.insert(id);
                }
            }
        }
        let shown = |ids: &BTreeSet<u32>| -> BTreeSet<_> {
            let shown = marks.iter().map(|m| m.id);
            shown.filter(|id| ids.contains(id)).collect()
        };
        if resp.secondary_clicked()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let picked = pick(pos);
            let on_mark = picked.len() == 1 && !self.ids.contains(&picked[0]);
            if on_mark || shown(&self.ids).is_empty() {
                self.ids = picked.into_iter().collect();
            }
        }
        let visible = shown(&self.ids);
        let hovered: BTreeSet<_> = match resp.hover_pos() {
            Some(pos) if visible.is_empty() && self.start.is_none() => {
                pick(pos).into_iter().collect()
            }
            _ => BTreeSet::new(),
        };
        let places = |ids: &BTreeSet<u32>| -> Vec<_> {
            let marks = marks.iter().filter(|m| ids.contains(&m.id));
            marks.filter_map(|m| Some((m.pos, m.place?))).collect()
        };
        let solved = places(&visible);
        let aimed = if visible.is_empty() && hovered.len() == 3 {
            places(&hovered)
        } else {
            solved.clone()
        };
        let mut shapes = Vec::new();
        if let [(a, _), (b, _), (c, _)] = aimed[..] {
            let white = Color32::from_white_alpha(102);
            let triangle = vec![a, b, c];
            shapes.push(Shape::convex_polygon(triangle, white, Stroke::NONE));
        }
        let on: Vec<_> = aimed.iter().map(|(_, place)| *place).collect();
        if shot.zoom > 0.
            && let Some(plane) = Plane::through(&on, DVec3::ZERO, DQuat::IDENTITY)
        {
            let radius = f64::from(comp.height) * 0.5 * value(409, 100.) / 100.;
            let zoom = f64::from(shot.zoom);
            shapes.extend(target(&plane, radius, |p| {
                view.to_screen(p.truncate() * (zoom / p.z) + half)
            }));
        }
        for mark in marks.iter().filter(|m| m.size > 0.) {
            if visible.contains(&mark.id) {
                mark.paint_selected(&mut shapes);
            } else if hovered.contains(&mark.id) {
                mark.paint(Color32::WHITE, &mut shapes);
            } else {
                mark.paint(mark.color, &mut shapes);
            }
        }
        painter.extend(shapes);
        let mut action = None;
        if !visible.is_empty() {
            let existing = cx
                .stage
                .prim(&effect.path)
                .and_then(|v| {
                    v.value("tracker:camera")
                        .and_then(Value::as_prim_ref)
                        .cloned()
                })
                .is_some_and(|r| !r.is_root() && cx.stage.has_prim(&r));
            resp.context_menu(|ui| {
                let light = query::comp_layers(cx.stage, &comp.path)
                    .iter()
                    .any(|l| query::layer_kind(cx.stage, l).as_deref() == Some("light"));
                let count = solved.len();
                let mut item = |ui: &mut Ui, label: &str, kind, enabled| {
                    let label = tr(label).replace("@0", &count.to_string());
                    if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                        action = Some(kind);
                        ui.close();
                    }
                };
                let any = count > 0;
                for (kind, first, then) in ONE {
                    item(ui, if existing { then } else { first }, kind, any);
                }
                let shadow = SHADOW[usize::from(existing)][usize::from(light)];
                item(ui, shadow, "shadow", any);
                if count > 1 {
                    ui.separator();
                    for (kind, first, then) in EACH {
                        item(ui, if existing { then } else { first }, kind, any);
                    }
                }
                ui.separator();
                item(ui, "Set Ground Plane and Origin", "ground", any);
                ui.separator();
                let delete = if visible.len() == 1 {
                    "Delete Selected Point"
                } else {
                    "Delete Selected Points"
                };
                item(ui, delete, "delete", true);
            });
        }
        self.time = time;
        self.visible = visible;
        if let Some(action) = action {
            if action == "delete" {
                self.delete_selected(cx);
            } else {
                cx.invoke_with("camera_tracker.attach",serde_json::json!({"effect":effect.path,"time":time,"points":self.visible,"action":action}));
            }
        }
        true
    }

    /// Selected track points are shown: Delete removes them, not the layer.
    pub(super) fn has_selection(&self) -> bool {
        self.effect.is_some() && !self.visible.is_empty()
    }

    /// Deletes the selected points and solves the camera again without them.
    pub(super) fn delete_selected(&mut self, cx: &mut PanelContext<'_>) -> bool {
        let Some(effect) = self.effect.clone() else {
            return false;
        };
        if self.visible.is_empty() {
            return false;
        }
        let points = std::mem::take(&mut self.visible);
        cx.invoke_with(
            "camera_tracker.attach",
            serde_json::json!({"effect":effect,"time":self.time,"points":points,"action":"delete"}),
        );
        crate::tracker::camera::request_solve(cx.resources, &effect, cx.stage.revision());
        self.ids.clear();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pointer_between_points_picks_the_triangle_around_it() {
        let points = [(0., 0.), (100., 0.), (0., 100.), (100., 100.), (50., 20.)];
        let points = points.map(|(x, y)| Pos2::new(x, y));
        let picked = |x, y| {
            around(&points, Pos2::new(x, y)).map(|mut t| {
                t.sort_unstable();
                t
            })
        };
        assert_eq!(picked(50., 5.), Some([0, 1, 4]));
        assert_eq!(picked(50., 80.), Some([2, 3, 4]));
        assert_eq!(picked(150., 50.), None);
    }
}
