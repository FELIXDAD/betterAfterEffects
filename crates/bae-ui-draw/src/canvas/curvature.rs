//! The curvature tool: every click is a point of a curve, whose handles nobody sees. Points are
//! dragged where they are, a click between two makes another one, two clicks (or Alt) make a corner
//! of one and a curve again.
// Covers in part: `ai:tool/Adobe Curvature Tool`: the curve is a circle as far as it can be, not measured in Illustrator

use bae_draw::units::Units;
use bae_draw::{curve, place, shape};
use bae_model::outline::{Anchor, Contour, Outline};
use bae_model::{PrimPath, PrimType, Stage};
use bae_ui::PanelContext;
use bae_ui_panels::table::Step;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::{Affine, ParamCurveNearest as _, Point};
use egui::{Color32, CursorIcon, Key, Painter, Pos2, Stroke, StrokeKind, Ui, vec2};
use serde_json::{Value as Json, json};

use super::guides::Guides;
use crate::paint::Shows;
use crate::state::DrawState;

const COLOR: Color32 = Color32::from_rgb(79, 128, 255);
/// Points of the screen: how near something is hit, how far the pointer goes before it drags.
const NEAR: f64 = 6.0;
const FAR: f32 = 2.0;

/// The path whose end the next click goes on from.
#[derive(Clone, Debug, PartialEq)]
struct Drawn {
    path: PrimPath,
    contour: usize,
    /// New points come before the first one.
    from_start: bool,
}

/// What a contour is with a point more or elsewhere.
#[derive(Clone, Debug)]
struct Made {
    path: PrimPath,
    contour: usize,
    /// The point.
    index: usize,
    /// It is not in the path yet.
    new: bool,
    closes: bool,
    /// With all of it, in the path's own coordinates.
    now: Contour,
    to: Affine,
}

impl Made {
    fn of(stage: &Stage, path: &PrimPath, contour: usize) -> Option<Self> {
        let view = stage.prim(path).filter(|v| v.is_a(&PrimType::ART_PATH))?;
        let now = shape::outline(&view)?.contours.get(contour)?.clone();
        let to = place::in_drawing(stage, path);
        (to.determinant() != 0.0).then(|| Made {
            path: path.clone(),
            contour,
            index: 0,
            new: false,
            closes: false,
            now,
            to,
        })
    }

    /// The point is at `at` of the drawing.
    fn put(&mut self, at: Point) {
        let own = self.to.inverse() * at;
        self.now.anchors[self.index].at = [own.x, own.y];
    }

    fn insert(&mut self, index: usize, at: Point, smooth: bool) {
        let new = Anchor {
            smooth,
            ..Anchor::corner([0.0; 2])
        };
        self.now.anchors.insert(index, new);
        (self.index, self.new) = (index, true);
        self.put(at);
    }

    /// Has the handles follow the points.
    fn bend(&mut self) -> Vec<usize> {
        let all = curve::handles(&self.now, self.to, self.index);
        for (i, into, out) in &all {
            let anchor = &mut self.now.anchors[*i];
            (anchor.into, anchor.out) = (*into, *out);
        }
        all.into_iter().map(|(i, ..)| i).collect()
    }

    fn command(&mut self) -> (&'static str, Json) {
        let changed = self.bend();
        let mut changes = Vec::with_capacity(changed.len() + 1);
        for i in changed {
            let own = &self.now.anchors[i];
            let (kind, anchor) = match (self.new, i) {
                (true, i) if i == self.index => ("insert", i),
                // (Counted as they were before.)
                (true, i) if i > self.index => ("set", i - 1),
                _ => ("set", i),
            };
            changes.push(
                json!({"do": kind, "contour": self.contour, "anchor": anchor,
                "at": own.at, "in": own.into, "out": own.out, "smooth": own.smooth}),
            );
        }
        if self.closes {
            changes.push(json!({"do": "close", "contour": self.contour, "closed": true}));
        }
        let params = json!({"path": self.path, "changes": changes});
        ("art.set_path", params)
    }

    fn at(&self, index: usize) -> Point {
        self.to * place::point(self.now.anchors[index].at)
    }
}

#[derive(Debug)]
struct Held {
    made: Made,
    at: Pos2,
    moved: bool,
}

#[derive(Debug, Default)]
pub struct Curvature {
    drawn: Option<Drawn>,
    /// The name of a path that the command makes just now.
    coming: Option<String>,
    held: Option<Held>,
    guides: Guides,
    shows: Shows,
    /// Where the next point would be; `None` over something that is there.
    next: Option<Point>,
}

impl Curvature {
    pub fn is_busy(&self) -> bool {
        self.held.is_some()
    }

    /// A curve is being drawn, whether the button is down or not.
    pub fn is_drawing(&self) -> bool {
        self.drawn.is_some() || self.coming.is_some() || self.held.is_some()
    }

    /// The curve that is drawn is done: what comes next is another.
    pub fn stop(&mut self, cx: &mut PanelContext<'_>) {
        if self.is_drawing() || self.shows.is_on() {
            self.shows.run(cx, Vec::new(), Step::Back);
            *self = Curvature::default();
        }
    }

    /// The end that goes on, if it is still there.
    fn end(&self, stage: &Stage) -> Option<(Drawn, Made)> {
        let drawn = self.drawn.clone()?;
        let mut made = Made::of(stage, &drawn.path, drawn.contour)?;
        made.index = match drawn.from_start {
            true => 0,
            false => made.now.anchors.len().checked_sub(1)?,
        };
        (!made.now.closed).then_some((drawn, made))
    }

    /// One frame of the pointer over the canvas.
    pub fn pointer(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        response: &egui::Response,
        screen: Screen,
        units: &Units,
        state: &mut DrawState,
    ) {
        self.arrived(cx.stage, state);
        if self.end(cx.stage).is_none() {
            self.drawn = None;
        }
        let (pressed, twice, down, at, keys, ends) = ui.input(|i| {
            let p = &i.pointer;
            let ends = i.key_pressed(Key::Escape) || i.key_pressed(Key::Enter);
            (
                p.primary_pressed(),
                p.button_double_clicked(egui::PointerButton::Primary),
                p.primary_down(),
                p.interact_pos(),
                i.modifiers,
                ends,
            )
        });
        if ends && cx.focused {
            return self.stop(cx);
        }
        self.next = None;
        let Some(at) = at else { return };
        let area = super::select::seen(response.rect, screen);
        self.guides.keep(cx.stage, state, units, area);
        let point = screen.point_at(at);
        let to = self.guides.hold_point(point, screen, [!keys.shift; 2]);
        if self.held.is_some() {
            return self.drag(cx, state, at, to, down, twice);
        }
        if !response.contains_pointer() || self.coming.is_some() {
            return;
        }
        let near = NEAR / screen.zoom;
        let found = self.hit(cx.stage, state, point, to, near);
        ui.ctx().set_cursor_icon(match &found {
            Some(made) if !made.new => CursorIcon::Grab,
            _ => CursorIcon::Crosshair,
        });
        if found.is_none() {
            self.next = Some(to);
        }
        if !pressed {
            return;
        }
        let made = match (found, self.end(cx.stage)) {
            (Some(mut made), _) => {
                if keys.alt && !made.new {
                    made.now.anchors[made.index].smooth ^= true;
                }
                made
            }
            (None, Some((drawn, mut made))) => {
                let index = if drawn.from_start { 0 } else { made.index + 1 };
                made.insert(index, to, !keys.alt);
                made
            }
            (None, None) => return self.start(cx, state, to, !keys.alt),
        };
        let own = [made.contour, made.index];
        state.curve_at = Some((made.path.clone(), own));
        let mut held = Held {
            made,
            at,
            moved: false,
        };
        // (A point that is new is seen at once.)
        if held.made.new {
            let shown = held.made.command();
            self.shows.run(cx, vec![shown], Step::Going);
        }
        self.held = Some(held);
    }

    fn drag(
        &mut self,
        cx: &mut PanelContext<'_>,
        state: &mut DrawState,
        at: Pos2,
        to: Point,
        down: bool,
        twice: bool,
    ) {
        let Some(held) = &mut self.held else { return };
        held.moved |= (at - held.at).length() > FAR;
        if held.moved {
            held.made.put(to);
        }
        let new = held.made.new;
        if down {
            if held.moved || new {
                let shown = held.made.clone().command();
                self.shows.run(cx, vec![shown], Step::Going);
            }
            return;
        }
        let Some(mut held) = self.held.take() else {
            return;
        };
        let made = &mut held.made;
        let was = Made::of(cx.stage, &made.path, made.contour);
        let same = was.is_some_and(|was| was.now == made.now);
        if !held.moved && !new && same {
            // Two clicks turn a corner into a curve and back; one on the other end closes.
            let first = self.end(cx.stage).is_some_and(|(drawn, end)| {
                let last = end.now.anchors.len() - 1;
                let other = if drawn.from_start { last } else { 0 };
                drawn.path == made.path && made.index == other && last > 0
            });
            match (twice, first) {
                (true, _) => made.now.anchors[made.index].smooth ^= true,
                (_, true) => {
                    (made.closes, made.now.closed) = (true, true);
                    self.drawn = None;
                }
                _ => {
                    self.shows.run(cx, Vec::new(), Step::Back);
                    state.select(vec![made.path.clone()]);
                    return;
                }
            }
        }
        let command = made.command();
        self.shows.run(cx, vec![command], Step::Done);
    }

    /// The point under the pointer, or a new one in the piece there, of what is drawn or selected.
    fn hit(
        &self,
        stage: &Stage,
        state: &mut DrawState,
        at: Point,
        held: Point,
        near: f64,
    ) -> Option<Made> {
        let mut paths: Vec<PrimPath> = self.drawn.iter().map(|d| d.path.clone()).collect();
        paths.extend(state.selection(stage));
        let contours = |path: &PrimPath| -> Vec<Made> {
            let view = stage.prim(path).filter(|v| v.is_a(&PrimType::ART_PATH));
            let count = view.and_then(|v| Some(shape::outline(&v)?.contours.len()));
            let all = (0..count.unwrap_or(0)).filter_map(|c| Made::of(stage, path, c));
            all.collect()
        };
        let all: Vec<Made> = paths.iter().flat_map(contours).collect();
        for made in &all {
            for index in 0..made.now.anchors.len() {
                if made.at(index).distance(at) <= near {
                    let mut made = made.clone();
                    made.index = index;
                    return Some(made);
                }
            }
        }
        for made in all {
            let path = made.to * place::bez_path(&Outline::new(vec![made.now.clone()]));
            let mut best: Option<(usize, f64)> = None;
            for (piece, segment) in path.segments().enumerate() {
                let far = segment.nearest(at, 0.01).distance_sq;
                if best.is_none_or(|(_, b)| far < b) {
                    best = Some((piece, far));
                }
            }
            if let Some((piece, _)) = best.filter(|(_, far)| *far <= near * near) {
                let mut made = made;
                made.insert(piece + 1, held, true);
                return Some(made);
            }
        }
        None
    }

    /// The path that was made is there now.
    fn arrived(&mut self, stage: &Stage, state: &mut DrawState) {
        let Some(name) = &self.coming else { return };
        let selection = state.selection(stage);
        let Some(path) = selection.into_iter().find(|p| p.name() == name) else {
            return;
        };
        self.coming = None;
        state.curve_at = Some((path.clone(), [0, 0]));
        self.drawn = Some(Drawn {
            path,
            contour: 0,
            from_start: false,
        });
    }

    fn start(&mut self, cx: &mut PanelContext<'_>, state: &mut DrawState, at: Point, smooth: bool) {
        let Some(layer) = state.layer(cx.stage) else {
            return;
        };
        let name = bae_draw::commands::new_name("path");
        let anchor = match smooth {
            true => json!([at.x, at.y, 0.0, 0.0, 0.0, 0.0, 1]),
            false => json!([at.x, at.y]),
        };
        let params = json!({
            "within": layer,
            "in_drawing": true,
            "prims": [name],
            "objects": [{
                "kind": "path",
                "outline": [{"anchors": [anchor]}],
                "set": state.paint,
            }],
        });
        state.select_after(cx.stage, vec![name.clone()]);
        self.coming = Some(name);
        cx.invoke_with("art.create", params);
    }

    /// The points of what is drawn or selected, and the curve as the next click will make it.
    pub fn paint(
        &self,
        p: &Painter,
        stage: &Stage,
        screen: Screen,
        state: &mut DrawState,
        pointer: Option<Pos2>,
    ) {
        let line = Stroke::new(1.0, COLOR);
        let mut paths = state.selection(stage);
        paths.extend(self.drawn.as_ref().map(|d| d.path.clone()));
        paths.sort_unstable();
        paths.dedup();
        for path in paths.iter().take(50) {
            let Some(view) = stage.prim(path).filter(|v| v.is_a(&PrimType::ART_PATH)) else {
                continue;
            };
            let Some(outline) = shape::outline(&view) else {
                continue;
            };
            let to = place::in_drawing(stage, path);
            let whole = to * place::bez_path(&outline);
            super::select::draw_outline(p, &whole, screen, line);
            for (c, contour) in outline.contours.iter().enumerate() {
                for (a, anchor) in contour.anchors.iter().enumerate() {
                    let at = screen.place_of(to * place::point(anchor.at));
                    let is = |(of, own): &(PrimPath, [usize; 2])| of == path && *own == [c, a];
                    let fill = match state.curve_at.as_ref().is_some_and(is) {
                        true => COLOR,
                        false => Color32::WHITE,
                    };
                    // (A corner is a square.)
                    match anchor.smooth {
                        true => _ = p.circle(at, 3.0, fill, line),
                        false => {
                            let rect = egui::Rect::from_center_size(at, vec2(5.5, 5.5));
                            p.rect(rect, 0.0, fill, line, StrokeKind::Middle);
                        }
                    }
                }
            }
        }
        if self.held.is_some() {
            return;
        }
        self.guides.paint(p, screen, pointer);
        if let Some(((drawn, mut made), next)) = self.end(stage).zip(self.next)
            && pointer.is_some()
            && state.prefs.rubber_curvature
        {
            let index = if drawn.from_start { 0 } else { made.index + 1 };
            made.insert(index, next, true);
            made.bend();
            let path = made.to * place::bez_path(&Outline::new(vec![made.now]));
            super::select::draw_outline(p, &path, screen, line);
        }
    }
}

/// Delete with the tool: the point that was clicked last is gone, and the curve goes on without it.
/// `None`: there is none.
pub fn without(stage: &Stage, state: &mut DrawState) -> Option<(&'static str, Json)> {
    let (path, [contour, index]) = state.curve_at.take()?;
    let mut made = Made::of(stage, &path, contour)?;
    if index >= made.now.anchors.len() {
        return None;
    }
    if made.now.anchors.len() < 2 {
        return Some(("art.delete", json!({"objects": [path]})));
    }
    made.now.anchors.remove(index);
    // Those beside it have other handles.
    let count = made.now.anchors.len();
    let mut changes = vec![json!({"do": "delete", "contour": contour, "anchor": index})];
    for at in [(index + count - 1) % count, index % count] {
        for (i, into, out) in curve::handles(&made.now, made.to, at) {
            let was = if i >= index { i + 1 } else { i };
            changes.push(json!({"do": "set", "contour": contour, "anchor": was,
                "in": into, "out": out}));
        }
    }
    Some(("art.set_path", json!({"path": path, "changes": changes})))
}
