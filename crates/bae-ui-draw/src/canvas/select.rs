//! The Selection tool: clicking selects, dragging moves, the handles of the box scale and turn.
//! The Group Selection tool is the same for what is inside of groups, without a box.
//!
//! While something is dragged the project only shows it (`live_preview`), or, of very much, only the
//! canvas does ([`Carried`]); letting go is one command.

use std::collections::HashSet;
use std::sync::Arc;

use bae_draw::commands::TransformArtParams;
use bae_draw::units::{Carried, Units};
use bae_draw::{pick, place, query, shape};
use bae_model::{PrimPath, PrimType, Stage};
use bae_ui::PanelContext;
use bae_ui::action::ids::REVERT_PREVIEW;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::{Affine, Point, Rect, Shape as _, Vec2};
use egui::{Color32, CursorIcon, Modifiers, Pos2, Stroke, Ui, vec2};
use serde_json::{Value as Json, json};

use super::guides::{Guides, told};
use crate::state::DrawState;

/// Points of the screen: a handle each way, how near one has to be, and how far outside of a corner
/// things turn.
pub const HANDLE: f32 = 6.0;
pub const NEAR: f32 = 5.0;
const TURNS: f32 = 14.0;
/// How near an outline is hit (Illustrator 30: 2.7 points are, 3.3 are not; AI-SELECT-018).
pub const REACH: f64 = 3.0;
/// More outlines than this are not drawn for a selection, only its box.
const MOST: usize = 2000;
/// Of more pieces than this only the canvas shows where they are dragged to: the project would take
/// longer for them than a frame does.
const MANY: usize = 200;

/// The box around what is selected: a rectangle in coordinates of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub area: Rect,
    /// To the drawing: turned as the object, if it is one.
    pub to: Affine,
    /// Degrees.
    pub turned: f64,
}

impl Frame {
    /// `None`: there is nothing, or it is not known how large it is.
    pub fn of(stage: &Stage, objects: &[PrimPath]) -> Option<Self> {
        if let [one] = objects {
            let view = stage.prim(one)?;
            let turned = place::Placed::of(&view).rotation;
            if turned != 0.0 {
                let own = place::in_drawing(stage, one);
                let to = Affine::rotate(turned.to_radians());
                // (As it would lie if it were turned back.)
                let area = place::bounds_with(stage, one, to.inverse() * own)?;
                return Some(Frame { area, to, turned });
            }
        }
        let each = objects.iter().filter_map(|o| {
            let within = o.parent().map(|p| place::in_drawing(stage, &p));
            place::bounds(stage, o, within.unwrap_or(Affine::IDENTITY))
        });
        Some(Frame {
            area: each.reduce(|a, b| a.union(b))?,
            to: Affine::IDENTITY,
            turned: 0.0,
        })
    }

    /// Where it is once `by` is done to it.
    #[must_use]
    pub fn moved(&self, by: Affine) -> Self {
        let [a, b, c, d, ..] = by.as_coeffs();
        let near = |v: f64, w: f64| (v - w).abs() < 1e-9;
        let turns = near(a, d) && near(b, -c) && near(a.hypot(b), 1.0) && !near(b, 0.0);
        if turns {
            return Frame {
                area: self.area,
                to: by * self.to,
                turned: self.turned + b.atan2(a).to_degrees(),
            };
        }
        let own = self.to.inverse() * by * self.to;
        Frame {
            area: own.transform_rect_bbox(self.area),
            ..*self
        }
    }

    /// Where a handle is: 0, 0.5, 1 from left to right and from the top down.
    pub fn at(&self, [x, y]: [f64; 2]) -> Point {
        let a = &self.area;
        self.to * Point::new(a.x0 + a.width() * x, a.y0 + a.height() * y)
    }
}

pub const HANDLES: [[f64; 2]; 8] = [
    [0.0, 0.0],
    [0.5, 0.0],
    [1.0, 0.0],
    [1.0, 0.5],
    [1.0, 1.0],
    [0.5, 1.0],
    [0.0, 1.0],
    [0.0, 0.5],
];

/// What the pointer is doing since its button went down.
#[derive(Clone, Debug, Default, PartialEq)]
enum Doing {
    #[default]
    Nothing,
    /// Not known yet: it did not move. `hit`: what is under it; `more`: with Shift.
    Pressed {
        from: Point,
        hit: Option<PrimPath>,
        more: bool,
        inside: bool,
    },
    Moving {
        from: Point,
        /// Where all of it is before, and the anchor of it that was taken hold of.
        area: Option<Rect>,
        grabbed: Option<Point>,
    },
    Framing {
        from: Point,
        inside: bool,
    },
    Scaling {
        frame: Frame,
        handle: [f64; 2],
    },
    Turning {
        frame: Frame,
        from: Point,
    },
}

/// `objects`, if they are so many pieces that they are to be [`Carried`].
pub fn carries(units: &Units, objects: &[PrimPath]) -> Option<Arc<HashSet<PrimPath>>> {
    let objects = bae_model::making::outermost(objects);
    let objects: HashSet<PrimPath> = objects.into_iter().collect();
    let pieces = units.of(&objects)?;
    let count: usize = pieces.iter().map(ExactSizeIterator::len).sum();
    (count > MANY).then(|| Arc::new(objects))
}

/// What a drag does to what is selected: the project shows it, letting go is one command.
#[derive(Debug, Default)]
pub struct Dragged {
    /// What the last frame asked for: the command, without its objects and `live_preview`.
    last: Option<Json>,
    /// What only the canvas shows.
    carries: Option<Arc<HashSet<PrimPath>>>,
    /// Names for the copies that are being dragged, the same in each frame.
    names: Vec<String>,
}

impl Dragged {
    /// `does`: the parameters of `art.transform` for where the pointer is, without `objects`.
    /// `copies`: Alt is down; whether it is when all is let go of counts (AI-SELECT-041 to 043).
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        units: &Units,
        state: &mut DrawState,
        objects: &[PrimPath],
        mut does: Json,
        copies: bool,
        down: bool,
    ) {
        if copies {
            does["copy"] = true.into();
        }
        if down && self.last.as_ref() == Some(&does) {
            return;
        }
        if self.last.is_none() {
            self.carries = carries(units, objects);
        }
        if let Some(objects) = self.carries.as_ref().filter(|_| down) {
            if let Some(by) = done(&does) {
                state.carried = Some(Carried {
                    objects: objects.clone(),
                    by,
                    copies,
                });
                ui.ctx().request_repaint();
            }
            self.last = Some(does);
            return;
        }
        let mut command = state.prefs.with(does.clone());
        command["objects"] = json!(objects);
        if copies {
            self.names.truncate(objects.len());
            while self.names.len() < objects.len() {
                self.names.push(bae_draw::commands::new_name("art"));
            }
            command["prims"] = json!(self.names);
        }
        if down {
            if self.last.is_some() {
                cx.invoke(REVERT_PREVIEW);
            }
            command[bae_model::PREVIEW] = true.into();
            cx.invoke_with("art.transform", command);
            self.last = Some(does);
            return;
        }
        if self.last.take().is_some() {
            if copies {
                state.select_after(cx.stage, std::mem::take(&mut self.names));
            }
            state.did(&command);
            cx.invoke_with("art.transform", command);
        }
        self.ends(state);
    }

    /// Nothing comes of it.
    pub fn stop(&mut self, cx: &mut PanelContext<'_>, state: &mut DrawState) {
        if self.last.take().is_some() && self.carries.is_none() {
            cx.invoke(REVERT_PREVIEW);
        }
        self.ends(state);
    }

    fn ends(&mut self, state: &mut DrawState) {
        self.names.clear();
        if self.carries.take().is_some() {
            state.carried = None;
        }
    }
}

/// What `art.transform` with these parameters does to all of its objects.
fn done(does: &Json) -> Option<Affine> {
    let mut all = does.clone();
    all["objects"] = json!([]);
    let all: TransformArtParams = serde_json::from_value(all).ok()?;
    all.does()
}

#[derive(Debug, Default)]
pub struct Select {
    doing: Doing,
    dragged: Dragged,
    guides: Guides,
    /// The outlines of the selection, at which revision, in the drawing.
    outlines: Option<(u64, Vec<PrimPath>, Vec<bae_vector::kurbo::BezPath>)>,
}

impl Select {
    /// One frame of the pointer over the canvas. `inside`: it takes single objects out of groups.
    #[allow(clippy::too_many_arguments)]
    pub fn pointer(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        response: &egui::Response,
        screen: Screen,
        units: &Units,
        state: &mut DrawState,
        inside: bool,
    ) {
        let (pressed, down, at, modifiers, escape) = ui.input(|i| {
            let at = i.pointer.interact_pos();
            let escape = i.key_pressed(egui::Key::Escape);
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                at,
                i.modifiers,
                escape,
            )
        });
        let Some(at) = at else { return };
        let point = screen.point_at(at);
        let selection = state.selection(cx.stage);
        if self.doing == Doing::Nothing {
            if response.hovered() && !inside {
                self.hover(ui, cx.stage, state, screen, at);
            }
            if pressed && response.contains_pointer() {
                let more = modifiers.shift;
                self.doing = match inside {
                    false => self.press(cx.stage, state, screen, units, at, more),
                    true => Doing::Pressed {
                        from: point,
                        hit: pick::leaf(
                            units,
                            cx.stage,
                            point,
                            state.prefs.tolerance / screen.zoom,
                        ),
                        more,
                        inside,
                    },
                };
                if let Doing::Scaling { .. } = self.doing {
                    let area = seen(response.rect, screen);
                    (self.guides).begin(cx.stage, state, units, area, &selection);
                }
            }
            return;
        }
        // (What is moved is not given up with it: AI-SELECT-046.)
        if escape && !matches!(self.doing, Doing::Moving { .. }) {
            return self.stop(cx, state);
        }
        if let Doing::Pressed {
            from,
            hit,
            more,
            inside,
        } = &self.doing
        {
            let (from, hit, more, inside) = (*from, hit.clone(), *more, *inside);
            // (What is dragged goes with the group that is selected.)
            let around = |hit: &PrimPath| selection.iter().any(|s| s.is_prefix_of(hit));
            let far = (screen.place_of(from) - at).length() > 3.0;
            if down && far {
                self.doing = match hit {
                    None => Doing::Framing { from, inside },
                    // What Shift takes out of the selection is not dragged (AI-SELECT-036).
                    Some(hit) if more && selection.contains(&hit) => {
                        click(state, selection, Some(hit), true);
                        Doing::Nothing
                    }
                    Some(hit) => {
                        if !around(&hit) {
                            state.select(match more {
                                true => selection.iter().cloned().chain([hit]).collect(),
                                false => vec![hit],
                            });
                        }
                        let goes = state.selection(cx.stage);
                        let area = seen(response.rect, screen);
                        (self.guides).begin(cx.stage, state, units, area, &goes);
                        let frame = state.frame(cx.stage);
                        Doing::Moving {
                            from,
                            area: frame.map(|f| f.to.transform_rect_bbox(f.area)),
                            grabbed: grabbed(
                                cx.stage,
                                &goes,
                                from,
                                state.prefs.tolerance / screen.zoom,
                            ),
                        }
                    }
                };
            } else if !down {
                let hit = match hit {
                    Some(hit) if inside && !more => Some(wider(cx.stage, &hit, &selection)),
                    hit => hit,
                };
                click(state, selection, hit, more);
                self.doing = Doing::Nothing;
            }
            return;
        }
        let selection = state.selection(cx.stage);
        let does = match &self.doing {
            Doing::Framing { from, inside } => {
                if !down {
                    let frame = Rect::from_points(*from, point);
                    let mut found = match inside {
                        true => pick::leaves_within(units, cx.stage, frame),
                        false => pick::within(units, cx.stage, frame),
                    };
                    if modifiers.shift {
                        // Those that were selected are not any more, and the others are.
                        let (gone, new): (Vec<_>, Vec<_>) =
                            found.into_iter().partition(|f| selection.contains(f));
                        found = selection
                            .into_iter()
                            .filter(|s| !gone.contains(s))
                            .collect();
                        found.extend(new);
                    }
                    state.select(found);
                    self.doing = Doing::Nothing;
                }
                return;
            }
            Doing::Moving {
                from,
                area,
                grabbed,
            } => {
                let mut by = point - *from;
                let mut free = [true; 2];
                if modifiers.shift {
                    by = along(by, 45.0);
                    // (On the way it goes, and not off it.)
                    free = [by.y.abs() < 1e-9, by.x.abs() < 1e-9];
                }
                if let Some(area) = area {
                    let grabbed = grabbed.map(|at| at + by);
                    by += self
                        .guides
                        .hold(*area + by, grabbed, screen, free, modifiers);
                }
                let units = state.units(cx.stage);
                (self.guides).tell(told(&[("dX", by.x), ("dY", by.y)], &units));
                json!({"move": [by.x, by.y]})
            }
            Doing::Scaling { frame, handle } => {
                let free = handle.map(|v| v != 0.5 && frame.turned == 0.0 && !modifiers.shift);
                let to = self.guides.hold_point(point, screen, free);
                let does = scaled(frame, *handle, to, modifiers);
                let of = |k: usize| does["scale"][k].as_f64().unwrap_or(100.0).abs() / 100.0;
                let size = [frame.area.width() * of(0), frame.area.height() * of(1)];
                let units = state.units(cx.stage);
                (self.guides).tell(told(&[("W", size[0]), ("H", size[1])], &units));
                does
            }
            Doing::Turning { frame, from } => {
                let middle = frame.at([0.5; 2]);
                let angle = |p: Point| (p - middle).atan2().to_degrees();
                let mut by = (angle(point) - angle(*from)).rem_euclid(360.0);
                if modifiers.shift {
                    by = (by / 45.0).round() * 45.0;
                }
                json!({"about": [middle.x, middle.y], "rotate": by})
            }
            Doing::Nothing | Doing::Pressed { .. } => return,
        };
        // (With the box Alt is about the middle.)
        let copies = modifiers.alt && matches!(self.doing, Doing::Moving { .. });
        let dragged = &mut self.dragged;
        dragged.step(ui, cx, units, state, &selection, does, copies, down);
        if !down {
            self.doing = Doing::Nothing;
            self.guides.end();
        }
    }

    /// Nothing comes of what is being done.
    pub fn stop(&mut self, cx: &mut PanelContext<'_>, state: &mut DrawState) {
        self.dragged.stop(cx, state);
        self.doing = Doing::Nothing;
        self.guides.end();
    }

    /// Whether something is being dragged.
    pub fn is_busy(&self) -> bool {
        !matches!(self.doing, Doing::Nothing | Doing::Pressed { .. })
    }

    fn press(
        &self,
        stage: &Stage,
        state: &mut DrawState,
        screen: Screen,
        units: &Units,
        at: Pos2,
        more: bool,
    ) -> Doing {
        let from = screen.point_at(at);
        if let Some(frame) = state.frame(stage).filter(|_| !state.viewing.no_box) {
            if let Some(handle) = handle(&frame, screen, at) {
                return Doing::Scaling { frame, handle };
            }
            if turns(&frame, screen, at) {
                return Doing::Turning { frame, from };
            }
        }
        let guide = match state.guide_lines.locked {
            true => None,
            false => state
                .lines
                .hit(stage, from, state.prefs.tolerance / screen.zoom),
        };
        Doing::Pressed {
            from,
            // (Guides are over everything.)
            hit: guide
                .or_else(|| pick::at(units, stage, from, state.prefs.tolerance / screen.zoom)),
            more,
            inside: false,
        }
    }

    fn hover(&self, ui: &Ui, stage: &Stage, state: &mut DrawState, screen: Screen, at: Pos2) {
        let Some(frame) = state.frame(stage) else {
            return;
        };
        if let Some([x, y]) = handle(&frame, screen, at) {
            // The arrow that lies as the handle's side does.
            let out = frame.to * Point::new(x - 0.5, y - 0.5);
            let angle = out.to_vec2().atan2().to_degrees().rem_euclid(180.0);
            ui.ctx().set_cursor_icon(match angle {
                a if !(22.5..157.5).contains(&a) => CursorIcon::ResizeHorizontal,
                a if a < 67.5 => CursorIcon::ResizeNwSe,
                a if a < 112.5 => CursorIcon::ResizeVertical,
                _ => CursorIcon::ResizeNeSw,
            });
        } else if turns(&frame, screen, at) {
            ui.ctx().set_cursor_icon(CursorIcon::Alias);
        }
    }

    /// Outlines of what is selected, its box (with the selection tool), and the frame that is
    /// drawn.
    pub fn paint(
        &mut self,
        p: &egui::Painter,
        stage: &Stage,
        screen: Screen,
        state: &mut DrawState,
        pointer: Option<Pos2>,
        boxed: bool,
    ) {
        let selection = state.selection(stage);
        let color = Color32::from_rgb(79, 128, 255);
        let line = Stroke::new(1.0, color);
        let revision = stage.revision();
        let known =
            matches!(&self.outlines, Some((r, of, _)) if *r == revision && *of == selection);
        if !known {
            let mut out = Vec::new();
            for object in &selection {
                outlines(stage, object, &mut out);
            }
            self.outlines = Some((revision, selection.clone(), out));
        }
        let by = state.carried.as_ref().filter(|c| !c.copies).map(|c| c.by);
        if let Some((_, _, all)) = &self.outlines {
            for path in all.iter().take(MOST) {
                match by {
                    Some(by) => draw_outline(p, &(by * path), screen, line),
                    None => draw_outline(p, path, screen, line),
                }
            }
        }
        if let (Doing::Framing { from, .. }, Some(to)) = (&self.doing, pointer) {
            let frame = egui::Rect::from_two_pos(screen.place_of(*from), to);
            let dim = Stroke::new(1.0, Color32::from_gray(0x60));
            p.rect_stroke(frame, 0.0, dim, egui::StrokeKind::Middle);
            return;
        }
        self.guides.paint(p, screen, pointer);
        let Some(frame) = state.frame(stage).filter(|_| boxed) else {
            return;
        };
        let corner = |x, y| screen.place_of(frame.at([x, y]));
        let corners = [
            corner(0.0, 0.0),
            corner(1.0, 0.0),
            corner(1.0, 1.0),
            corner(0.0, 1.0),
        ];
        p.add(egui::Shape::closed_line(corners.to_vec(), line));
        for handle in HANDLES {
            let at = screen.place_of(frame.at(handle));
            let at = egui::Rect::from_center_size(at, vec2(HANDLE, HANDLE));
            p.rect(at, 0.0, Color32::WHITE, line, egui::StrokeKind::Middle);
        }
    }
}

/// An outline of the drawing, as wide on the screen whatever the zoom.
pub fn draw_outline(
    p: &egui::Painter,
    path: &bae_vector::kurbo::BezPath,
    screen: Screen,
    line: Stroke,
) {
    let seen = p.clip_rect();
    let mut points = Vec::new();
    let draw = |points: &mut Vec<Pos2>| {
        let points = std::mem::take(points);
        if points.len() > 1 && egui::Rect::from_points(&points).intersects(seen) {
            p.add(egui::Shape::line(points, line));
        }
    };
    let mut first = None;
    bae_vector::kurbo::flatten(path, 0.25 / screen.zoom, |el| {
        use bae_vector::kurbo::PathEl;
        match el {
            PathEl::MoveTo(at) => {
                draw(&mut points);
                let at = screen.place_of(at);
                first = Some(at);
                points.push(at);
            }
            PathEl::LineTo(at) => points.push(screen.place_of(at)),
            PathEl::ClosePath => points.extend(first),
            _ => {}
        }
    });
    draw(&mut points);
}

/// `hit`; if it or a group around it is selected, the next group around that: that is how the
/// group selection tool goes on with each click (AI-GROUP-001 to 004).
pub fn wider(stage: &Stage, hit: &PrimPath, selected: &[PrimPath]) -> PrimPath {
    let is_group = |p: &PrimPath| {
        let view = stage.prim(p);
        view.is_some_and(|v| {
            let gone = v.value("dissolved") == Some(&bae_model::Value::Bool(true));
            v.is_a(&PrimType::ART_GROUP) && !gone
        })
    };
    let above = hit.ancestors().filter(is_group);
    let around: Vec<PrimPath> = std::iter::once(hit.clone()).chain(above).collect();
    let is = around.iter().rposition(|p| selected.contains(p));
    let next = is.map_or(0, |i| (i + 1).min(around.len() - 1));
    around[next].clone()
}

fn click(state: &mut DrawState, selection: Vec<PrimPath>, hit: Option<PrimPath>, more: bool) {
    match (hit, more) {
        (None, true) => {}
        (None, false) => state.select(Vec::new()),
        (Some(hit), false) => state.select(vec![hit]),
        (Some(hit), true) => {
            let mut now = selection;
            match now.iter().position(|s| *s == hit) {
                Some(at) => drop(now.remove(at)),
                None => now.push(hit),
            }
            state.select(now);
        }
    }
}

fn handle(frame: &Frame, screen: Screen, at: Pos2) -> Option<[f64; 2]> {
    let near = |h: &[f64; 2]| (screen.place_of(frame.at(*h)) - at).length() <= NEAR + HANDLE / 2.0;
    // (Corners first: small things have them all in one place.)
    let corners = HANDLES.into_iter().step_by(2);
    let mut all = corners.chain(HANDLES.into_iter().skip(1).step_by(2));
    all.find(near)
}

fn turns(frame: &Frame, screen: Screen, at: Pos2) -> bool {
    let point = frame.to.inverse() * screen.point_at(at);
    let outside = !frame.area.contains(point);
    let near = |h: &[f64; 2]| (screen.place_of(frame.at(*h)) - at).length() <= TURNS + NEAR;
    outside && HANDLES.iter().step_by(2).any(near)
}

/// `by` in the nearest direction that is a multiple of `step` degrees.
pub fn along(by: Vec2, step: f64) -> Vec2 {
    let angle = (by.atan2().to_degrees() / step).round() * step;
    let way = Vec2::from_angle(angle.to_radians());
    way * by.dot(way)
}

/// What of the drawing is on a canvas that is at `area` on the screen.
pub fn seen(area: egui::Rect, screen: Screen) -> Rect {
    let corners = [
        area.left_top(),
        area.right_top(),
        area.right_bottom(),
        area.left_bottom(),
    ];
    let [a, b, c, d] = corners.map(|p| screen.point_at(p));
    Rect::from_points(a, b).union(Rect::from_points(c, d))
}

/// The anchor of `objects` that is at `at`.
fn grabbed(stage: &Stage, objects: &[PrimPath], at: Point, reach: f64) -> Option<Point> {
    let mut all = Vec::new();
    objects.iter().for_each(|o| outlines(stage, o, &mut all));
    let ends = all.iter().flat_map(|path| path.elements());
    let ends = ends.filter_map(|el| el.end_point());
    let near = ends.filter(|p| (*p - at).hypot() <= reach);
    near.min_by(|a, b| (*a - at).hypot().total_cmp(&(*b - at).hypot()))
}

/// The command for a handle dragged to `to`: Alt: about the middle, Shift: as wide as high.
fn scaled(frame: &Frame, handle: [f64; 2], to: Point, modifiers: Modifiers) -> Json {
    let about = match modifiers.alt {
        true => [0.5; 2],
        false => handle.map(|v| 1.0 - v),
    };
    let own = frame.to.inverse() * to;
    let area = &frame.area;
    let from = [area.x0, area.y0];
    let size = [area.width(), area.height()];
    let mut scale = [1.0; 2];
    for (k, own) in [own.x, own.y].into_iter().enumerate() {
        let (fixed, moved) = (from[k] + size[k] * about[k], from[k] + size[k] * handle[k]);
        if handle[k] != 0.5 && (moved - fixed).abs() > 1e-9 {
            scale[k] = (own - fixed) / (moved - fixed);
        }
    }
    if modifiers.shift {
        let sides = [handle[0] != 0.5, handle[1] != 0.5];
        let larger = match sides {
            [true, false] => scale[0].abs(),
            [false, true] => scale[1].abs(),
            _ => scale[0].abs().max(scale[1].abs()),
        };
        scale = scale.map(|v| larger.copysign(v));
    }
    // (Nothing is made so small that it is gone.)
    let scale = scale.map(|v| if v.abs() < 1e-4 { 1e-4 } else { v } * 100.0);
    let about = frame.at(about);
    json!({
        "about": [about.x, about.y],
        "scale": scale,
        "scale_axis": frame.turned,
    })
}

/// The outlines of all paths in `art`, in the drawing.
fn outlines(stage: &Stage, art: &PrimPath, out: &mut Vec<bae_vector::kurbo::BezPath>) {
    if out.len() > MOST {
        return;
    }
    let Some(view) = stage.prim(art) else { return };
    if view.is_a(&PrimType::ART_PATH) {
        let to = place::in_drawing(stage, art);
        out.extend(shape::outline(&view).map(|o| to * place::bez_path(&o)));
    } else if view.is_a(&PrimType::ART_IMAGE) || view.is_a(&PrimType::ART_TEXT) {
        let within = art
            .parent()
            .map_or(Affine::IDENTITY, |p| place::in_drawing(stage, &p));
        let area = place::bounds(stage, art, within);
        out.extend(area.filter(|a| a.area() > 0.0).map(|a| a.to_path(0.1)));
    }
    for inside in query::artwork(stage, art) {
        outlines(stage, &inside, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_leaves_the_other_side_where_it_is() {
        let frame = Frame {
            area: Rect::new(10.0, 20.0, 30.0, 40.0),
            to: Affine::IDENTITY,
            turned: 0.0,
        };
        let none = Modifiers::NONE;
        let of = |handle, to: (f64, f64), modifiers| {
            let all = scaled(&frame, handle, to.into(), modifiers);
            let two = |k: &str| [0, 1].map(|i| all[k][i].as_f64().unwrap());
            (two("about"), two("scale"))
        };
        assert_eq!(
            of([1.0, 1.0], (50.0, 30.0), none),
            ([10.0, 20.0], [200.0, 50.0])
        );
        assert_eq!(
            of([0.0, 0.5], (20.0, 90.0), none),
            ([30.0, 30.0], [50.0, 100.0])
        );
        // Through the other side: mirrored.
        assert_eq!(of([1.0, 0.5], (0.0, 0.0), none).1, [-50.0, 100.0]);
        let shift = Modifiers::SHIFT;
        assert_eq!(of([1.0, 1.0], (50.0, 30.0), shift).1, [200.0, 200.0]);
        assert_eq!(of([1.0, 0.5], (50.0, 30.0), shift).1, [200.0, 200.0]);
        assert_eq!(
            of([1.0, 1.0], (40.0, 50.0), Modifiers::ALT),
            ([20.0, 30.0], [200.0, 200.0])
        );
        let by = along(Vec2::new(10.0, 1.0), 45.0);
        assert!((by - Vec2::new(10.0, 0.0)).hypot() < 1e-9);
    }
}
