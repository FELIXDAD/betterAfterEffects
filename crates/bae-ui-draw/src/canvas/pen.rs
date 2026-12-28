//! The pen: a click makes a corner, a drag an anchor with handles; at the first anchor the path is
//! closed. Each anchor is a step to undo.
// Covers in part: `ai:tool/Adobe Pen Tool`: no adding and deleting of anchors on the way, no moving of what is there, not compared with Illustrator in a window yet

use bae_draw::units::Units;
use bae_draw::{pick, place, shape};
use bae_model::outline::Outline;
use bae_model::{PrimPath, PrimType, Stage, UNDO_GROUP, UndoGroup};
use bae_ui::PanelContext;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::{Affine, CubicBez, ParamCurve as _, Point, Vec2};
use egui::{Color32, CursorIcon, Key, Pos2, Stroke, StrokeKind, Ui, vec2};
use serde_json::{Value as Json, json};

use super::guides::Guides;
use super::select::along;
use crate::state::DrawState;

/// Points of the screen beside an anchor that are still on it.
const REACH: f64 = 4.0;
/// Points the pointer goes before it pulls handles.
const FAR: f64 = 2.0;

/// The path that is drawn: an open contour, and which end goes on.
#[derive(Clone, Debug, PartialEq)]
struct Drawn {
    path: PrimPath,
    contour: usize,
    /// New anchors come before the first one.
    from_start: bool,
    /// All of it was drawn just now.
    is_new: bool,
}

#[derive(Debug, Default)]
pub struct Pen {
    drawn: Option<Drawn>,
    guides: Guides,
    /// Where the next anchor would be.
    next: Point,
    /// The name of a path that the command makes just now.
    coming: Option<String>,
    /// Where the button went down, and whether that is where the path is closed.
    pressed: Option<(Point, bool)>,
}

/// The end of the drawn contour, in the drawing.
struct End {
    outline: Outline,
    to: Affine,
    last: Point,
    /// Its handle on the side that goes on.
    out: Vec2,
    first: Point,
    count: usize,
}

impl Drawn {
    fn end(&self, stage: &Stage) -> Option<End> {
        let view = stage.prim(&self.path)?;
        let outline = shape::outline(&view)?;
        let to = place::in_drawing(stage, &self.path);
        let contour = outline.contours.get(self.contour)?;
        if contour.closed {
            return None;
        }
        let (first, last) = (contour.anchors.first()?, contour.anchors.last()?);
        let (last, first, out) = match self.from_start {
            true => (first, last, first.into),
            false => (last, first, last.out),
        };
        let point = |p: [f64; 2]| to * Point::new(p[0], p[1]);
        let count = contour.anchors.len();
        Some(End {
            last: point(last.at),
            out: point([last.at[0] + out[0], last.at[1] + out[1]]) - point(last.at),
            first: point(first.at),
            count,
            to,
            outline: outline.clone(),
        })
    }
}

impl Pen {
    pub fn is_busy(&self) -> bool {
        self.pressed.is_some()
    }

    /// A path is being drawn, whether the button is down or not.
    pub fn is_drawing(&self) -> bool {
        self.drawn.is_some() || self.coming.is_some() || self.pressed.is_some()
    }

    /// The path that is drawn is done: what comes next is another.
    pub fn stop(&mut self) {
        *self = Pen::default();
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
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        self.arrived(cx.stage, state);
        if self
            .drawn
            .as_ref()
            .is_some_and(|d| d.end(cx.stage).is_none())
        {
            self.drawn = None;
        }
        let (pressed, down, at, keys, ends) = ui.input(|i| {
            let p = &i.pointer;
            let ends = i.key_pressed(Key::Escape) || i.key_pressed(Key::Enter);
            (
                p.primary_pressed(),
                p.primary_down(),
                p.interact_pos(),
                i.modifiers,
                ends,
            )
        });
        if ends && cx.focused {
            self.stop();
            return;
        }
        let Some(at) = at else { return };
        let area = super::select::seen(response.rect, screen);
        self.guides.keep(cx.stage, state, units, area);
        // (A handle goes where it is pulled to, an anchor where something holds it.)
        let free = [self.pressed.is_none() && !keys.shift; 2];
        let mut to = self.guides.hold_point(screen.point_at(at), screen, free);
        self.next = to;
        let reach = REACH / screen.zoom;
        let Some((from, closes)) = self.pressed else {
            if pressed && response.contains_pointer() && self.coming.is_none() {
                self.press(cx.stage, units, state, to, reach, keys.shift);
            }
            return;
        };
        if keys.shift {
            to = from + along(to - from, 45.0);
        }
        if down {
            return;
        }
        self.pressed = None;
        let pulled = to - from;
        let pulled = if pulled.hypot() * screen.zoom < FAR {
            Vec2::ZERO
        } else {
            pulled
        };
        match (closes, self.drawn.clone()) {
            (true, Some(drawn)) => {
                self.close(cx, &drawn, pulled);
                self.drawn = None;
            }
            (_, Some(drawn)) => self.go_on(cx, &drawn, from, pulled),
            (_, None) => self.start(cx, state, from, pulled),
        }
    }

    /// The path that was made is there now.
    fn arrived(&mut self, stage: &Stage, state: &mut DrawState) {
        let Some(name) = &self.coming else { return };
        let selection = state.selection(stage);
        let Some(path) = selection.into_iter().find(|p| p.name() == name) else {
            return;
        };
        self.coming = None;
        self.drawn = Some(Drawn {
            path,
            contour: 0,
            from_start: false,
            is_new: true,
        });
    }

    fn press(
        &mut self,
        stage: &Stage,
        units: &Units,
        state: &mut DrawState,
        at: Point,
        reach: f64,
        straight: bool,
    ) {
        if let Some(end) = self.drawn.as_ref().and_then(|d| d.end(stage)) {
            if end.count > 1 && end.first.distance(at) <= reach {
                self.pressed = Some((end.first, true));
                return;
            }
            let at = match straight {
                true => end.last + along(at - end.last, 45.0),
                false => at,
            };
            self.pressed = Some((at, false));
            return;
        }
        // An end of an open path goes on.
        if let Some(drawn) = end_at(stage, units, at, reach) {
            state.select(vec![drawn.path.clone()]);
            self.drawn = Some(drawn);
            return;
        }
        self.pressed = Some((at, false));
    }

    fn start(&mut self, cx: &mut PanelContext<'_>, state: &mut DrawState, at: Point, pulled: Vec2) {
        let Some(layer) = state.layer(cx.stage) else {
            return;
        };
        let name = bae_draw::commands::new_name("path");
        let params = json!({
            "within": layer,
            "in_drawing": true,
            "prims": [name],
            "objects": [{
                "kind": "path",
                "outline": [{"anchors": [anchor(at.to_vec2(), pulled)]}],
                "set": state.paint,
            }],
        });
        state.select_after(cx.stage, vec![name.clone()]);
        self.coming = Some(name);
        cx.invoke_with("art.create", params);
    }

    fn go_on(&self, cx: &mut PanelContext<'_>, drawn: &Drawn, at: Point, pulled: Vec2) {
        let Some(end) = drawn.end(cx.stage) else {
            return;
        };
        let (own, by) = own(end.to, at, pulled);
        // (Its handles: the one that goes on is where it was pulled to.)
        let (into, out) = match drawn.from_start {
            true => (by, by.map(|v| -v)),
            false => (by.map(|v| -v), by),
        };
        let index = if drawn.from_start { 0 } else { end.count };
        let new = json!({
            "do": "insert",
            "contour": drawn.contour,
            "anchor": index,
            "at": own,
            "in": into,
            "out": out,
            "smooth": pulled != Vec2::ZERO,
        });
        let mut params = json!({"path": drawn.path, "changes": [new]});
        // A gradient is over all of what is drawn, however far that reaches now.
        let again = drawn
            .is_new
            .then(|| crate::gradient::lay_again(cx.stage, &drawn.path, Point::new(own[0], own[1])));
        let Some(mut again) = again.flatten() else {
            return cx.invoke_with("art.set_path", params);
        };
        let group = UndoGroup::new();
        params[UNDO_GROUP] = json!(group);
        again[UNDO_GROUP] = json!(group);
        cx.invoke_with("art.set_path", params);
        cx.invoke_with("art.set_look", again);
    }

    fn close(&self, cx: &mut PanelContext<'_>, drawn: &Drawn, pulled: Vec2) {
        let Some(end) = drawn.end(cx.stage) else {
            return;
        };
        let mut changes = vec![json!({"do": "close", "contour": drawn.contour, "closed": true})];
        if pulled != Vec2::ZERO {
            let (_, by) = own(end.to, end.first, pulled);
            // The handle on the side of the last piece.
            let (index, side, by) = match drawn.from_start {
                true => (end.count - 1, "out", by.map(|v| -v)),
                false => (0, "in", by.map(|v| -v)),
            };
            let mut change = json!({"do": "set", "contour": drawn.contour, "anchor": index});
            change[side] = json!(by);
            changes.push(change);
        }
        cx.invoke_with(
            "art.set_path",
            json!({"path": drawn.path, "changes": changes}),
        );
    }

    /// The path as it is, and as the next anchor will make it.
    /// `band`: that is seen before the button is down, too.
    pub fn paint(
        &self,
        p: &egui::Painter,
        stage: &Stage,
        screen: Screen,
        pointer: Option<Pos2>,
        band: bool,
    ) {
        let color = Color32::from_rgb(79, 128, 255);
        let line = Stroke::new(1.0, color);
        let square = |at: Point, filled: bool| {
            let rect = egui::Rect::from_center_size(screen.place_of(at), vec2(5.0, 5.0));
            let fill = if filled { color } else { Color32::WHITE };
            p.rect(rect, 0.0, fill, line, StrokeKind::Middle);
        };
        let end = self.drawn.as_ref().and_then(|d| d.end(stage));
        if let Some(end) = &end {
            let path = end.to * place::bez_path(&end.outline);
            super::select::draw_outline(p, &path, screen, line);
            let anchors = end.outline.anchors();
            anchors.for_each(|a| square(end.to * Point::new(a.at[0], a.at[1]), false));
            square(end.last, true);
        }
        let Some(pointer) = pointer else { return };
        self.guides.paint(p, screen, Some(pointer));
        let to = match self.pressed {
            Some(_) => screen.point_at(pointer),
            None => self.next,
        };
        // The piece to the pointer; while it is pulled, to where it was pressed.
        let (at, pulled) = match self.pressed {
            Some((from, _)) => (from, to - from),
            None => (to, Vec2::ZERO),
        };
        if let Some(end) = end.as_ref().filter(|_| band || self.pressed.is_some()) {
            let piece = CubicBez::new(end.last, end.last + end.out, at - pulled, at);
            let points = (0..=24).map(|i| screen.place_of(piece.eval(f64::from(i) / 24.0)));
            p.add(egui::Shape::line(points.collect(), line));
        }
        if self.pressed.is_some() {
            let ends = [at - pulled, at + pulled].map(|p| screen.place_of(p));
            p.line_segment(ends, line);
            for end in ends {
                p.circle_filled(end, 2.5, color);
            }
            square(at, true);
        }
    }
}

/// An anchor as the commands take it.
fn anchor(at: Vec2, pulled: Vec2) -> Json {
    match pulled == Vec2::ZERO {
        true => json!([at.x, at.y]),
        false => json!([at.x, at.y, -pulled.x, -pulled.y, pulled.x, pulled.y, 1]),
    }
}

/// A point and a way of the drawing in the numbers of what lies in it by `to`.
fn own(to: Affine, at: Point, by: Vec2) -> ([f64; 2], [f64; 2]) {
    let back = to.inverse();
    let (a, b) = (back * at, back * (at + by));
    ([a.x, a.y], [b.x - a.x, b.y - a.y])
}

/// The open path that ends there.
fn end_at(stage: &Stage, units: &Units, at: Point, reach: f64) -> Option<Drawn> {
    let path = pick::leaf(units, stage, at, reach)?;
    let view = stage.prim(&path)?;
    let outline = view
        .is_a(&PrimType::ART_PATH)
        .then(|| shape::outline(&view));
    let outline = outline.flatten()?;
    let to = place::in_drawing(stage, &path);
    let open = outline
        .contours
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.closed);
    for (contour, c) in open {
        let ends = [(c.anchors.last(), false), (c.anchors.first(), true)];
        for (anchor, from_start) in ends {
            let place = to * anchor.map(|a| Point::new(a.at[0], a.at[1]))?;
            if place.distance(at) <= reach {
                return Some(Drawn {
                    path,
                    contour,
                    from_start,
                    is_new: false,
                });
            }
        }
    }
    None
}
