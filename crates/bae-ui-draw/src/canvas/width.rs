//! The width tool: pulled away from a path its stroke gets wider there, with Alt on that side only.
//! What was pulled stays a place with two handles; dragged on the path itself it goes along it.
// Covers in part: `ai:tool/Adobe Width Tool`: no dialog on a double click, no two places at one point, not compared with Illustrator in a window yet

use bae_draw::units::Units;
use bae_draw::widths::{Place, Widths};
use bae_draw::{pick, place, shape};
use bae_model::{PrimPath, PrimType, Stage, Value};
use bae_ui::PanelContext;
use bae_ui_panels::table::Step;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::{
    Affine, BezPath, ParamCurve as _, ParamCurveArclen as _, ParamCurveDeriv as _,
    ParamCurveNearest as _, PathSeg, Point, Vec2,
};
use egui::{Align2, Color32, CursorIcon, FontId, Key, Painter, Pos2, Stroke, Ui, vec2};
use serde_json::{Value as Json, json};

use super::guides::told;
use crate::paint::Shows;
use crate::state::DrawState;

const COLOR: Color32 = Color32::from_rgb(79, 128, 255);
/// Points of the screen: how near something is hit, how far the pointer goes before it drags.
const NEAR: f64 = 6.0;
const FAR: f32 = 2.0;
const HANDLE: f32 = 3.0;
/// How exactly lengths are measured, in points.
const EXACT: f64 = 0.01;

/// A path with a stroke that can be made wider.
#[derive(Clone, Debug)]
struct Line {
    art: PrimPath,
    /// Its contours, in its own coordinates, each with its length.
    contours: Vec<(Vec<PathSeg>, f64)>,
    to: Affine,
    /// Half the width of its stroke.
    half: f64,
    places: Vec<Place>,
}

/// A point on it: which contour, which part of its length, where, and the way across to the left.
#[derive(Clone, Copy, Debug)]
struct On {
    contour: usize,
    part: f64,
    at: Point,
    left: Vec2,
}

impl Line {
    fn of(stage: &Stage, art: &PrimPath) -> Option<Self> {
        let view = stage.prim(art).filter(|v| v.is_a(&PrimType::ART_PATH))?;
        let painted = view.value("stroke:kind").and_then(Value::as_str);
        painted.filter(|kind| *kind != "none")?;
        let width = view.value("stroke:width").and_then(Value::as_f64);
        let path = place::bez_path(&shape::outline(&view)?);
        let mut contours = Vec::new();
        for part in split(&path) {
            let long = part.iter().map(|s| s.arclen(EXACT)).sum::<f64>();
            if long > 0.0 {
                contours.push((part, long));
            }
        }
        let widths = Widths::of(view.value("stroke:profile"));
        let even = vec![[0.0, 1.0, 1.0], [1.0, 1.0, 1.0]];
        let line = Line {
            art: art.clone(),
            contours,
            to: place::in_drawing(stage, art),
            half: width.unwrap_or(1.0) / 2.0,
            places: widths.map_or(even, |w| w.places().to_vec()),
        };
        let real = line.half > 0.0 && !line.contours.is_empty();
        (real && line.to.determinant() != 0.0).then_some(line)
    }

    /// The point of it that is nearest to `at`, a point of its own.
    fn nearest(&self, at: Point) -> Option<(On, f64)> {
        let mut best: Option<(On, f64)> = None;
        for (contour, (segments, long)) in self.contours.iter().enumerate() {
            let mut before = 0.0;
            for segment in segments {
                let near = segment.nearest(at, EXACT);
                if best.is_none_or(|(_, far)| near.distance_sq < far) {
                    let along = before + segment.subsegment(0.0..near.t).arclen(EXACT);
                    let on = On {
                        contour,
                        part: (along / long).clamp(0.0, 1.0),
                        at: segment.eval(near.t),
                        left: across(segment, near.t),
                    };
                    best = Some((on, near.distance_sq));
                }
                before += segment.arclen(EXACT);
            }
        }
        best.map(|(on, far)| (on, far.sqrt()))
    }

    /// The point at `part` of the length of a contour.
    fn point(&self, contour: usize, part: f64) -> Option<On> {
        let (segments, long) = self.contours.get(contour)?;
        let mut left = part * long;
        for (i, segment) in segments.iter().enumerate() {
            let own = segment.arclen(EXACT);
            if left <= own || i + 1 == segments.len() {
                let t = match own > 0.0 {
                    true => segment.inv_arclen(left.clamp(0.0, own), EXACT),
                    false => 0.0,
                };
                return Some(On {
                    contour,
                    part,
                    at: segment.eval(t),
                    left: across(segment, t),
                });
            }
            left -= own;
        }
        None
    }

    /// The place at which the pointer is, `near` being a length of its own: on the path itself, or
    /// one of its handles.
    fn hit(&self, at: Point, near: f64) -> Option<(usize, usize, Part)> {
        for contour in 0..self.contours.len() {
            for (i, place) in self.places.iter().enumerate() {
                let Some(on) = self.point(contour, place[0]) else {
                    continue;
                };
                let ends = [
                    on.left * (place[1] * self.half),
                    on.left * (-place[2] * self.half),
                ];
                for (part, off) in [Part::Left, Part::Right].into_iter().zip(ends) {
                    if off.hypot() > near && (on.at + off).distance(at) <= near {
                        return Some((contour, i, part));
                    }
                }
                if on.at.distance(at) <= near {
                    return Some((contour, i, Part::Middle));
                }
            }
        }
        None
    }

    fn command(&self) -> (&'static str, Json) {
        let list = json!({"type": "float_list", "value": self.places.concat()});
        let set = json!({"stroke:profile": list});
        ("art.set_look", json!({"objects": [self.art], "set": set}))
    }
}

/// The way across a piece, to its left, one long.
fn across(segment: &PathSeg, t: f64) -> Vec2 {
    let way = match segment {
        PathSeg::Line(l) => l.p1 - l.p0,
        PathSeg::Quad(q) => q.deriv().eval(t).to_vec2(),
        PathSeg::Cubic(c) => c.deriv().eval(t).to_vec2(),
    };
    // (A handle of no length: the way to a point beside it.)
    let way = match way.hypot() > 1e-9 {
        true => way,
        false => segment.eval((t + 0.01).min(1.0)) - segment.eval((t - 0.01).max(0.0)),
    };
    match way.hypot() > 1e-12 {
        true => Vec2::new(way.y, -way.x).normalize(),
        false => Vec2::new(0.0, -1.0),
    }
}

/// The pieces of each contour.
fn split(path: &BezPath) -> Vec<Vec<PathSeg>> {
    use bae_vector::kurbo::PathEl;
    let mut out: Vec<BezPath> = Vec::new();
    for el in path.elements() {
        if matches!(el, PathEl::MoveTo(_)) {
            out.push(BezPath::new());
        }
        if let Some(last) = out.last_mut() {
            last.push(*el);
        }
    }
    out.iter().map(|part| part.segments().collect()).collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Left,
    Right,
    Middle,
}

#[derive(Debug)]
struct Held {
    /// As it was, with the place that is dragged.
    line: Line,
    contour: usize,
    index: usize,
    part: Part,
    /// It was not there before.
    new: bool,
    at: Pos2,
    moved: bool,
}

#[derive(Debug, Default)]
pub struct Width {
    held: Option<Held>,
    shows: Shows,
    /// The place under the pointer, or a point where one would be made.
    over: Option<(PrimPath, On)>,
}

impl Width {
    pub fn is_busy(&self) -> bool {
        self.held.is_some()
    }

    pub fn stop(&mut self, cx: &mut PanelContext<'_>) {
        self.held = None;
        self.over = None;
        self.shows.run(cx, Vec::new(), Step::Back);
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
        let (pressed, down, at, keys, escape) = ui.input(|i| {
            let p = &i.pointer;
            (
                p.primary_pressed(),
                p.primary_down(),
                p.interact_pos(),
                i.modifiers,
                i.key_pressed(Key::Escape),
            )
        });
        if escape && self.is_busy() {
            return self.stop(cx);
        }
        self.over = None;
        let Some(at) = at else { return };
        let point = screen.point_at(at);
        let Some(held) = &mut self.held else {
            if !response.contains_pointer() {
                return;
            }
            // What is selected first: its handles can be over something else.
            let chosen = state.width_at.as_ref().map(|(art, ..)| art.clone());
            let mut all = state.selection(cx.stage);
            all.extend(chosen);
            all.extend(pick::leaf(units, cx.stage, point, NEAR / screen.zoom));
            let lines = all.iter().filter_map(|art| Line::of(cx.stage, art));
            let near = |line: &Line| {
                let [a, b, c, d, ..] = line.to.as_coeffs();
                let larger = (a * d - b * c).abs().sqrt();
                NEAR / (screen.zoom * larger).max(1e-9)
            };
            let mut found = None;
            for line in lines {
                let own = line.to.inverse() * point;
                if let Some((contour, index, part)) = line.hit(own, near(&line)) {
                    found = Some((line, contour, index, part, false));
                    break;
                }
                let Some((on, far)) = line.nearest(own) else {
                    continue;
                };
                // (Anywhere on its stroke.)
                let wide = line.half * Widths::new(line.places.clone()).map_or(1.0, |w| w.most());
                if far > near(&line).max(wide) {
                    continue;
                }
                let mut line = line;
                let now = Widths::new(line.places.clone()).map_or([1.0; 2], |w| w.at(on.part));
                let index = line.places.partition_point(|p| p[0] <= on.part);
                line.places.insert(index, [on.part, now[0], now[1]]);
                let side = (own - on.at).dot(on.left);
                let part = if side < 0.0 { Part::Right } else { Part::Left };
                found = Some((line, on.contour, index, part, true));
                break;
            }
            let Some((line, contour, index, part, new)) = found else {
                if pressed {
                    state.width_at = None;
                }
                return;
            };
            ui.ctx().set_cursor_icon(match part {
                Part::Middle => CursorIcon::Grab,
                _ => CursorIcon::Crosshair,
            });
            let place = line.places[index];
            let on = line.point(contour, place[0]);
            self.over = on.map(|on| (line.art.clone(), on));
            if pressed {
                state.width_at = Some((line.art.clone(), place[0]));
                self.held = Some(Held {
                    line,
                    contour,
                    index,
                    part,
                    new,
                    at,
                    moved: false,
                });
            }
            return;
        };
        held.moved |= (at - held.at).length() > FAR;
        if held.moved {
            let own = held.line.to.inverse() * point;
            let mut line = held.line.clone();
            let mut index = held.index;
            match held.part {
                // Along the path, between the places beside it.
                Part::Middle => {
                    if let Some((on, _)) = line
                        .nearest(own)
                        .filter(|(on, _)| on.contour == held.contour)
                    {
                        let mut place = line.places.remove(index);
                        place[0] = on.part;
                        index = line.places.partition_point(|p| p[0] <= on.part);
                        line.places.insert(index, place);
                    }
                }
                side => {
                    let part = line.places[index][0];
                    if let Some(on) = line.point(held.contour, part) {
                        let far = (own - on.at).dot(on.left);
                        let far = if side == Part::Right { -far } else { far };
                        let wide = (far.max(0.0) / line.half * 1000.0).round() / 1000.0;
                        let place = &mut line.places[index];
                        match (keys.alt, side) {
                            (true, Part::Right) => place[2] = wide,
                            (true, _) => place[1] = wide,
                            _ => (place[1], place[2]) = (wide, wide),
                        }
                    }
                }
            }
            let place = line.places[index];
            state.width_at = Some((line.art.clone(), place[0]));
            let step = if down { Step::Going } else { Step::Done };
            self.shows.run(cx, vec![line.command()], step);
            let on = line.point(held.contour, place[0]);
            self.over = on.map(|on| (line.art.clone(), on));
        }
        if !down {
            // A click selects: a place that is new is none then.
            if !held.moved && held.new {
                state.width_at = None;
                state.select(vec![held.line.art.clone()]);
            }
            self.held = None;
        }
    }

    /// The places of what is selected or under the pointer.
    pub fn paint(
        &self,
        p: &Painter,
        stage: &Stage,
        screen: Screen,
        state: &mut DrawState,
        pointer: Option<Pos2>,
    ) {
        let mut all = state.selection(stage);
        all.extend(self.over.as_ref().map(|(art, _)| art.clone()));
        all.extend(state.width_at.as_ref().map(|(art, _)| art.clone()));
        all.sort_unstable();
        all.dedup();
        let line_of = Stroke::new(1.0, COLOR);
        let put = |to: Affine, on: &On, sides: [f64; 2], fill: Color32| {
            let place = |v: Vec2| screen.place_of(to * (on.at + v));
            let ends = [place(on.left * sides[0]), place(on.left * -sides[1])];
            p.line_segment(ends, line_of);
            for end in ends {
                p.circle(end, HANDLE, Color32::WHITE, line_of);
            }
            p.circle(place(Vec2::ZERO), HANDLE + 0.5, fill, line_of);
        };
        for art in all.iter().take(20) {
            let Some(line) = Line::of(stage, art) else {
                continue;
            };
            for contour in 0..line.contours.len() {
                for place in &line.places {
                    let chosen = matches!(&state.width_at, Some((of, part)) if of == art && *part == place[0]);
                    if let Some(on) = line.point(contour, place[0]) {
                        let sides = [place[1], place[2]].map(|w| w * line.half);
                        let fill = if chosen { COLOR } else { Color32::WHITE };
                        put(line.to, &on, sides, fill);
                    }
                }
            }
            if let Some((of, on)) = self.over.as_ref().filter(|_| self.held.is_none())
                && of == art
            {
                let widths = Widths::new(line.places.clone());
                let now = widths.map_or([1.0; 2], |w| w.at(on.part));
                put(line.to, on, now.map(|w| w * line.half), Color32::WHITE);
            }
        }
        let Some((held, at)) = self.held.as_ref().filter(|h| h.moved).zip(pointer) else {
            return;
        };
        let Some((line, (_, part))) = Line::of(stage, &held.line.art).zip(state.width_at.clone())
        else {
            return;
        };
        let now = Widths::new(line.places).map_or([1.0; 2], |w| w.at(part));
        let all = [("W", (now[0] + now[1]) * line.half)];
        let text = told(&all, &state.units(stage));
        let font = FontId::proportional(11.0);
        let text = p.layout_no_wrap(text, font, Color32::WHITE);
        let area = Align2::LEFT_TOP.anchor_size(at + vec2(14.0, 14.0), text.size());
        let back = Color32::from_black_alpha(200);
        p.rect_filled(area.expand2(vec2(5.0, 3.0)), 3.0, back);
        p.galley(area.min, text, Color32::WHITE);
    }
}

/// Delete with the tool: the place that was clicked last is gone. `None`: there is none.
pub fn without(stage: &Stage, state: &mut DrawState) -> Option<(&'static str, Json)> {
    let (art, part) = state.width_at.take()?;
    let mut line = Line::of(stage, &art)?;
    let before = line.places.len();
    line.places.retain(|p| p[0] != part);
    // (Alone at both ends it is as wide as it says.)
    if Widths::new(line.places.clone()).is_none() {
        line.places.clear();
    }
    (line.places.len() < before).then(|| line.command())
}
