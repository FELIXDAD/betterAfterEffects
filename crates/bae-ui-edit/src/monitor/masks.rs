//! Masks in the picture of the program monitor: they are drawn with the mask tools, and the one
//! that is selected in Effect Controls is changed by its vertices and their handles. How they
//! look was not measured.

use bae_model::{BezierPath, PrimPath, PrimType, Stage, Time, Value};
use bae_ui::PanelContext;
use egui::{
    Color32, CursorIcon, Key, PointerButton, Pos2, Rect, Response, Shape, Stroke, Ui, vec2,
};
use serde_json::json;

use super::handles::{self, Change, LINE, Lie, Place, Thing};
use crate::session::{EditSession, Tool};

/// How near something the pointer has it.
const NEAR: f32 = 7.0;
/// So far a click may go astray.
const STILL: f32 = 3.0;
/// The handles of a quarter of a circle, as part of its radius.
const ROUND: f64 = 0.552_284_75;
/// So finely a segment is looked at and drawn.
const FINE: usize = 24;

type Point = [f64; 2];

fn plus(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1]]
}

fn minus(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn between(a: Point, b: Point, t: f64) -> Point {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// The four points of a segment.
fn segment(path: &BezierPath, i: usize) -> [Point; 4] {
    let next = (i + 1) % path.vertices.len();
    let (a, b) = (path.vertices[i], path.vertices[next]);
    let out = plus(a, path.out_tangents[i]);
    [a, out, plus(b, path.in_tangents[next]), b]
}

fn segments(path: &BezierPath) -> usize {
    match path.closed {
        true => path.vertices.len(),
        false => path.vertices.len().saturating_sub(1),
    }
}

fn at(p: [Point; 4], t: f64) -> Point {
    let [a, b, c] = [0, 1, 2].map(|i| between(p[i], p[i + 1], t));
    between(between(a, b, t), between(b, c, t), t)
}

/// All of it as short lines.
fn flat(path: &BezierPath) -> Vec<Point> {
    let mut out: Vec<Point> = path.vertices.first().copied().into_iter().collect();
    for i in 0..segments(path) {
        let own = segment(path, i);
        out.extend((1..=FINE).map(|n| at(own, n as f64 / FINE as f64)));
    }
    out
}

/// Whether a point is inside.
fn has(path: &BezierPath, p: Point) -> bool {
    let all = flat(path);
    let mut inside = false;
    for (i, a) in all.iter().enumerate() {
        let b = all[(i + 1) % all.len()];
        let crosses = (a[1] > p[1]) != (b[1] > p[1]);
        if crosses && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
    }
    inside
}

/// Another vertex on a segment; the outline stays as it is.
fn split(path: &mut BezierPath, i: usize, t: f64) {
    let own = segment(path, i);
    let next = (i + 1) % path.vertices.len();
    let [a, b, c] = [0, 1, 2].map(|i| between(own[i], own[i + 1], t));
    let (d, e) = (between(a, b, t), between(b, c, t));
    let new = between(d, e, t);
    path.out_tangents[i] = minus(a, own[0]);
    path.in_tangents[next] = minus(c, own[3]);
    path.vertices.insert(i + 1, new);
    path.in_tangents.insert(i + 1, minus(d, new));
    path.out_tangents.insert(i + 1, minus(e, new));
}

fn remove(path: &mut BezierPath, i: usize) {
    path.vertices.remove(i);
    path.in_tangents.remove(i);
    path.out_tangents.remove(i);
}

/// A corner becomes round, a round one a corner.
fn turn(path: &mut BezierPath, i: usize) {
    let count = path.vertices.len();
    let corner = path.in_tangents[i] == [0.0; 2] && path.out_tangents[i] == [0.0; 2];
    let along = match corner {
        true => {
            let before = path.vertices[(i + count - 1) % count];
            let after = path.vertices[(i + 1) % count];
            let way = minus(after, before);
            [way[0] / 6.0, way[1] / 6.0]
        }
        false => [0.0; 2],
    };
    path.out_tangents[i] = along;
    path.in_tangents[i] = [-along[0], -along[1]];
}

/// What of a mask the pointer has.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Vertex(usize),
    /// The handle before the vertex, or behind it.
    In(usize),
    Out(usize),
    /// Between a vertex and the next one, at a part of the way.
    Edge(usize, f64),
    All,
}

/// The mask that is selected, as it is now.
struct Shown {
    mask: PrimPath,
    path: BezierPath,
    time: Time,
    /// From its space to the sequence's frame.
    lie: Lie,
}

struct Grip {
    mask: PrimPath,
    part: Part,
    from: Point,
    path: BezierPath,
    moved: bool,
}

#[derive(Default)]
pub(super) struct Masks {
    grip: Option<Grip>,
    /// The vertex whose handles are seen.
    vertex: Option<usize>,
    /// Where a rectangle or an ellipse is begun, in the frame.
    begun: Option<Point>,
    /// What the pen has so far, in the frame: vertices with the handle behind each.
    pen: Vec<(Point, Point)>,
}

/// The mask that is selected in Effect Controls.
pub(crate) fn chosen(stage: &Stage, session: &EditSession) -> Option<PrimPath> {
    let is = |p: &&PrimPath| stage.prim(p).is_some_and(|v| v.is_a(&PrimType::MASK));
    session.effects.iter().rev().find(is).cloned()
}

/// The path through `ends`, each a vertex with the handle behind it, in the clip's space.
fn closed(ends: &[(Point, Point)], back: Lie) -> BezierPath {
    let point = |p: Point| back.at(p);
    let vertices: Vec<Point> = ends.iter().map(|(p, _)| point(*p)).collect();
    let behind = ends
        .iter()
        .map(|(p, out)| minus(point(plus(*p, *out)), point(*p)));
    let out_tangents: Vec<Point> = behind.collect();
    BezierPath {
        in_tangents: out_tangents.iter().map(|[x, y]| [-x, -y]).collect(),
        vertices,
        out_tangents,
        closed: true,
        feather: Vec::new(),
    }
}

/// The corners of a rectangle, or an ellipse, from one corner to the other.
fn drawn(round: bool, a: Point, b: Point) -> Vec<(Point, Point)> {
    if !round {
        let corners = [a, [b[0], a[1]], b, [a[0], b[1]]];
        return corners.map(|p| (p, [0.0; 2])).into();
    }
    let middle = between(a, b, 0.5);
    let (w, h) = ((b[0] - a[0]) / 2.0, (b[1] - a[1]) / 2.0);
    [
        ([middle[0], a[1]], [w * ROUND, 0.0]),
        ([b[0], middle[1]], [0.0, h * ROUND]),
        ([middle[0], b[1]], [-w * ROUND, 0.0]),
        ([a[0], middle[1]], [0.0, -h * ROUND]),
    ]
    .into()
}

/// Makes a mask on the clip of `thing`, for an effect of it or for all of it, and has it
/// selected.
pub(crate) fn create(
    cx: &mut PanelContext<'_>,
    session: &mut EditSession,
    (clip, effect): (&PrimPath, Option<&PrimPath>),
    path: &BezierPath,
) {
    let params = json!({"layer": clip, "effect": effect, "kind": "path", "path": path});
    session.awaits_mask(cx.stage, clip);
    cx.invoke_with("mask.create", params);
}

/// One in the middle of a picture of this size, a third as high: what the buttons of Effect
/// Controls make.
pub(crate) fn usual(round: bool, [wide, high]: [f64; 2]) -> BezierPath {
    let half = high / 6.0;
    let (x, y) = (wide / 2.0, high / 2.0);
    let ends = drawn(round, [x - half, y - half], [x + half, y + half]);
    closed(&ends, Lie::SAME)
}

impl Masks {
    fn shown(
        stage: &Stage,
        session: &EditSession,
        eval: &mut bae_anim::Evaluator,
        all: &[Thing],
    ) -> Option<Shown> {
        let mask = chosen(stage, session)?;
        let (clip, lie, time) = all.iter().find_map(|t| t.picture())?;
        if !clip.is_ancestor_of(&mask) {
            return None;
        }
        // (While it is dragged it is where it is dragged.)
        let held = session
            .scrub
            .as_ref()
            .and_then(|s| s.value_for(&mask, "path"));
        let own = || eval.evaluate_attribute(stage, &mask, "path", time).ok();
        let Some(Value::Bezier(path)) = held.cloned().or_else(own) else {
            return None;
        };
        let path = (*path).clone();
        let is = path.is_consistent() && !path.vertices.is_empty();
        is.then_some(Shown {
            mask,
            path,
            time,
            lie,
        })
    }

    /// What is done with masks now. `true`: the pointer is theirs.
    pub fn ui(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        session: &mut EditSession,
        eval: &mut bae_anim::Evaluator,
        (all, place): (&[Thing], Place),
        (r, back, pointer): (&Response, &Response, Option<Pos2>),
    ) -> bool {
        let own = |t: &&Thing| t.is_selected(session) && t.picture().is_some();
        let own: Vec<Thing> = all.iter().filter(own).take(1).cloned().collect();
        if let Tool::EllipseMask | Tool::RectangleMask | Tool::PenMask = session.tool {
            if r.hovered() || r.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            }
            match own.first().and_then(Thing::picture) {
                Some((clip, lie, _)) => {
                    self.draw(ui, cx, session, (&clip, lie, place), (r, back, pointer));
                }
                None if back.clicked() || r.drag_started() => {
                    cx.notice("Select the clip that gets the mask first.");
                }
                None => {}
            }
            return true;
        }
        self.pen.clear();
        self.begun = None;
        if session.tool != Tool::Selection {
            return false;
        }
        let Some(shown) = Self::shown(cx.stage, session, eval, &own) else {
            self.grip = None;
            return false;
        };
        self.outline(ui, r.rect, &shown, place);
        self.change(ui, cx, session, (&shown, place), (r, back, pointer))
    }

    fn outline(&self, ui: &Ui, room: Rect, shown: &Shown, place: Place) {
        let p = ui.painter_at(room);
        let on = |at: Point| place.on_screen(shown.lie.at(at));
        let all: Vec<Pos2> = flat(&shown.path).into_iter().map(on).collect();
        let line = Stroke::new(1.0, LINE);
        p.add(Shape::line(all, line));
        for (i, v) in shown.path.vertices.iter().enumerate() {
            let square = Rect::from_center_size(on(*v), vec2(6.0, 6.0));
            let chosen = self.vertex == Some(i);
            if chosen {
                for tangent in [shown.path.in_tangents[i], shown.path.out_tangents[i]] {
                    if tangent != [0.0; 2] {
                        let end = on(plus(*v, tangent));
                        p.line_segment([on(*v), end], line);
                        p.circle_filled(end, 3.0, LINE);
                    }
                }
            }
            let fill = if chosen { LINE } else { Color32::WHITE };
            p.rect_filled(square, 0.0, fill);
            p.rect_stroke(square, 0.0, line, egui::StrokeKind::Inside);
        }
    }

    /// What of it is under the pointer.
    fn part(&self, shown: &Shown, place: Place, p: Pos2) -> Option<Part> {
        let on = |at: Point| place.on_screen(shown.lie.at(at));
        let near = |at: Point| on(at).distance(p) <= NEAR;
        let path = &shown.path;
        if let Some(i) = self.vertex.filter(|i| *i < path.vertices.len()) {
            for (tangent, part) in [
                (path.in_tangents[i], Part::In(i)),
                (path.out_tangents[i], Part::Out(i)),
            ] {
                if tangent != [0.0; 2] && near(plus(path.vertices[i], tangent)) {
                    return Some(part);
                }
            }
        }
        if let Some(i) = path.vertices.iter().position(|v| near(*v)) {
            return Some(Part::Vertex(i));
        }
        let own = shown.lie.back()?.at(place.in_frame(p));
        let edges = (0..segments(path)).flat_map(|i| {
            let four = segment(path, i);
            let ts = (1..FINE).map(|n| n as f64 / FINE as f64);
            ts.map(move |t| (on(at(four, t)).distance(p), i, t))
        });
        let best = edges.min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, i, t)) = best.filter(|(far, ..)| *far <= NEAR * 0.7) {
            return Some(Part::Edge(i, t));
        }
        has(path, own).then_some(Part::All)
    }

    /// The pointer on the mask that is selected.
    fn change(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        session: &mut EditSession,
        (shown, place): (&Shown, Place),
        (r, back, pointer): (&Response, &Response, Option<Pos2>),
    ) -> bool {
        let Some(p) = pointer else {
            return self.grip.is_some();
        };
        let (keys, gives_up) = ui.input(|i| (i.modifiers, i.key_pressed(Key::Escape)));
        let under = self.part(shown, place, p);
        let icon = match self.grip.as_ref().map(|g| g.part).or(under) {
            Some(Part::Edge(..)) => Some(CursorIcon::Copy),
            Some(Part::All) => Some(CursorIcon::Move),
            Some(_) if keys.command => Some(CursorIcon::NoDrop),
            Some(_) => Some(CursorIcon::PointingHand),
            None => None,
        };
        if let Some(icon) = icon.filter(|_| r.hovered() || r.dragged()) {
            ui.ctx().set_cursor_icon(icon);
        }
        let Some(own) = shown.lie.back().map(|b| b.at(place.in_frame(p))) else {
            return false;
        };
        if back.clicked() {
            // A click: a vertex is selected, turned, taken away, or there is another one.
            let mut path = shown.path.clone();
            match under {
                Some(Part::Vertex(i)) if keys.command && path.vertices.len() > 3 => {
                    remove(&mut path, i);
                    self.vertex = None;
                }
                Some(Part::Vertex(i)) => {
                    self.vertex = Some(i);
                    if keys.alt {
                        turn(&mut path, i);
                    }
                }
                Some(Part::Edge(i, t)) => {
                    split(&mut path, i, t);
                    self.vertex = Some(i + 1);
                }
                _ => {}
            }
            if path != shown.path {
                self.write(cx, session, shown, path, true);
            }
            return under.is_some();
        }
        if r.drag_started_by(PointerButton::Primary)
            && let Some(part) = under
        {
            if let Part::Vertex(i) = part {
                self.vertex = Some(i);
            }
            self.grip = Some(Grip {
                mask: shown.mask.clone(),
                part,
                from: own,
                path: shown.path.clone(),
                moved: false,
            });
        }
        let gone = self.grip.as_ref().is_some_and(|g| g.mask != shown.mask);
        if gives_up || gone {
            if self.grip.take().is_some() {
                session.scrub = None;
            }
            return under.is_some();
        }
        let Some(grip) = &mut self.grip else {
            return under.is_some();
        };
        let by = minus(own, grip.from);
        let from = place.on_screen(shown.lie.at(grip.from));
        grip.moved |= from.distance(p) > STILL;
        let mut path = grip.path.clone();
        match grip.part {
            Part::Vertex(i) => path.vertices[i] = plus(path.vertices[i], by),
            Part::All | Part::Edge(..) => {
                for v in &mut path.vertices {
                    *v = plus(*v, by);
                }
            }
            // The other handle stays opposite, unless Alt says otherwise.
            Part::In(i) | Part::Out(i) => {
                let both = [&mut path.in_tangents[i], &mut path.out_tangents[i]];
                let [own, other] = match grip.part {
                    Part::In(_) => both,
                    _ => {
                        let [a, b] = both;
                        [b, a]
                    }
                };
                *own = plus(*own, by);
                if !keys.alt {
                    *other = [-own[0], -own[1]];
                }
            }
        }
        let (moved, ends) = (grip.moved, r.drag_stopped());
        if moved {
            self.write(cx, session, shown, path, ends);
        }
        if ends || !r.dragged() {
            self.grip = None;
        }
        true
    }

    /// Shows it, and writes it when that is it.
    fn write(
        &self,
        cx: &mut PanelContext<'_>,
        session: &mut EditSession,
        shown: &Shown,
        path: BezierPath,
        done: bool,
    ) {
        let change: Change = (
            shown.mask.clone(),
            "path",
            shown.time,
            Value::Bezier(path.into()),
        );
        let all = vec![change];
        if let Some((id, params)) = handles::written(&all).filter(|_| done) {
            cx.invoke_with(id, params);
        }
        session.scrub = handles::shown(all, done.then(|| cx.stage.revision()));
    }

    /// The mask tools: from one corner to the other, or vertex after vertex until the first one
    /// is clicked again.
    fn draw(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        session: &mut EditSession,
        (clip, lie, place): (&PrimPath, Lie, Place),
        (r, back, pointer): (&Response, &Response, Option<Pos2>),
    ) {
        let (shift, gives_up, enter) = ui.input(|i| {
            let keys = |key| i.key_pressed(key);
            (i.modifiers.shift, keys(Key::Escape), keys(Key::Enter))
        });
        if gives_up {
            self.begun = None;
            self.pen.clear();
        }
        let (Some(at), Some(back_to)) = (pointer.map(|p| place.in_frame(p)), lie.back()) else {
            return;
        };
        let p = ui.painter_at(r.rect);
        let line = Stroke::new(1.0, LINE);
        let show = |ends: &[(Point, Point)], closes: bool| {
            let path = BezierPath {
                closed: closes,
                ..closed(ends, Lie::SAME)
            };
            let all = flat(&path).into_iter().map(|at| place.on_screen(at));
            p.add(Shape::line(all.collect(), line));
        };
        let ends = match session.tool {
            Tool::PenMask => {
                if r.drag_started_by(PointerButton::Primary) {
                    self.pen.push((at, [0.0; 2]));
                }
                if r.dragged()
                    && let Some((vertex, out)) = self.pen.last_mut()
                {
                    *out = minus(at, *vertex);
                }
                let first = self.pen.first().map(|(v, _)| place.on_screen(*v));
                let near = first
                    .zip(pointer)
                    .is_some_and(|(a, b)| a.distance(b) <= NEAR);
                let closes = back.clicked() && near && self.pen.len() > 2;
                if back.clicked() && !closes {
                    self.pen.push((at, [0.0; 2]));
                }
                show(&self.pen, false);
                for (v, _) in &self.pen {
                    let square = Rect::from_center_size(place.on_screen(*v), vec2(6.0, 6.0));
                    p.rect_filled(square, 0.0, Color32::WHITE);
                }
                let done = closes || enter && self.pen.len() > 2;
                done.then(|| std::mem::take(&mut self.pen))
            }
            tool => {
                if r.drag_started_by(PointerButton::Primary) {
                    self.begun = Some(at);
                }
                let Some(from) = self.begun else { return };
                let mut by = minus(at, from);
                if shift {
                    let side = by[0].abs().max(by[1].abs());
                    by = by.map(|d| side.copysign(d));
                }
                let ends = drawn(tool == Tool::EllipseMask, from, plus(from, by));
                show(&ends, true);
                let large = by.iter().all(|d| d.abs() * f64::from(place.zoom()) > 3.0);
                let stops = r.drag_stopped();
                if stops {
                    self.begun = None;
                }
                (stops && large).then_some(ends)
            }
        };
        if let Some(ends) = ends {
            let effect = session.mask_for.take();
            let path = closed(&ends, back_to);
            create(cx, session, (clip, effect.as_ref()), &path);
            session.tool = Tool::Selection;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Point, b: Point) -> bool {
        (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6
    }

    #[test]
    fn a_vertex_more_and_one_less() {
        let round = usual(true, [600.0, 600.0]);
        assert_eq!(round.vertices.len(), 4);
        assert!(has(&round, [300.0, 210.0]) && !has(&round, [215.0, 215.0]));
        let corner = usual(false, [600.0, 600.0]);
        assert!(has(&corner, [215.0, 215.0]));
        // Another vertex changes nothing of the outline.
        let mut more = round.clone();
        split(&mut more, 1, 0.25);
        assert!(more.is_consistent() && more.vertices.len() == 5);
        assert!(close(more.vertices[2], at(segment(&round, 1), 0.25)));
        assert!(close(
            at(segment(&more, 2), 0.5),
            at(segment(&round, 1), 0.625)
        ));
        // The last segment goes on to the first vertex.
        split(&mut more, 4, 0.5);
        assert!(close(at(segment(&more, 5), 1.0), round.vertices[0]));
        remove(&mut more, 2);
        assert!(more.is_consistent() && more.vertices.len() == 5);
        let mut turned = corner.clone();
        turn(&mut turned, 0);
        assert!(turned.out_tangents[0] != [0.0; 2]);
        turn(&mut turned, 0);
        assert_eq!(turned, corner);
    }

    #[test]
    fn where_a_clip_is_turned() {
        // Drawn in the frame, kept in the space of a clip that is half as large there.
        let lie = Lie([0.5, 0.0, 0.0, 0.5, 100.0, 50.0]);
        let ends = drawn(false, [150.0, 100.0], [250.0, 200.0]);
        let path = closed(&ends, lie.back().unwrap());
        assert!(close(path.vertices[0], [100.0, 100.0]));
        assert!(close(path.vertices[2], [300.0, 300.0]));
        let round = closed(
            &drawn(true, [150.0, 100.0], [250.0, 200.0]),
            lie.back().unwrap(),
        );
        assert!(close(round.out_tangents[0], [100.0 * ROUND, 0.0]));
        assert!(close(round.in_tangents[0], [-100.0 * ROUND, 0.0]));
    }
}
