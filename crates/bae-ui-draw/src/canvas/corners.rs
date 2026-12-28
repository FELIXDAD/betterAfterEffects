//! The widgets in the corners of what is selected: dragged, a corner gets round. With the selection
//! tool those of live rectangles, with the direct selection tool those of all paths whose anchors
//! are selected. A click on one leaves that alone in work.
// Covers in part: `ai:menu/Live Corner Annotator`: no dialog, only rectangles can be told between round, inverted and cut off, sides that are curves give no widget any more once they are rounded; not compared with Illustrator in a window yet

use std::collections::BTreeSet;

use bae_draw::corners::{self, Corner, Kind};
use bae_draw::{place, shape};
use bae_model::outline::Outline;
use bae_model::{PrimPath, PrimType, Stage, Value};
use bae_ui::PanelContext;
use bae_ui_panels::table::Step;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::{Affine, Point, Vec2};
use egui::{Align2, Color32, CursorIcon, FontId, Key, Painter, Pos2, Stroke, Ui, vec2};
use serde_json::{Map, Value as Json, json};

use super::direct::Direct;
use super::guides::told;
use crate::paint::{Does, Shows};
use crate::state::DrawState;

const COLOR: Color32 = Color32::from_rgb(79, 128, 255);
/// Points of the screen: how near the pointer is to one, how far one is from its corner at least,
/// how long the sides are that have room for one, how large it is.
const NEAR: f32 = 5.0;
const OFF: f64 = 14.0;
const ROOM: f64 = 26.0;
const SIZE: f32 = 3.5;
/// The widgets of more objects than this are not drawn.
const MOST: usize = 50;

/// A corner that has a widget.
#[derive(Clone, Debug)]
struct Spot {
    path: PrimPath,
    corner: Corner,
    /// From the path's coordinates to the drawing.
    to: Affine,
    /// It is one of a live rectangle, whose numbers it goes by.
    live: bool,
}

impl Spot {
    /// Where the widget is, in the path's coordinates: in the middle of the circle, or, where that
    /// is too near, a little away from the corner.
    fn own_place(&self, screen: Screen) -> (Point, Vec2, f64) {
        let (inward, by) = self.corner.inward();
        let [a, b, c, d, ..] = self.to.as_coeffs();
        let there = Vec2::new(a * inward.x + c * inward.y, b * inward.x + d * inward.y);
        let least = OFF / (there.hypot() * screen.zoom).max(1e-9);
        let far = (self.corner.radius * by).max(least);
        (self.corner.at + inward * far, inward, by)
    }

    fn place(&self, screen: Screen) -> Pos2 {
        screen.place_of(self.to * self.own_place(screen).0)
    }

    fn has_room(&self, screen: Screen) -> bool {
        let [a, b, c, d, ..] = self.to.as_coeffs();
        let long = |v: Vec2| (a * v.x + c * v.y).hypot(b * v.x + d * v.y) * screen.zoom;
        self.corner.sides.iter().all(|s| long(*s) >= ROOM)
    }
}

/// A path that is no live shape, as it was before.
#[derive(Debug)]
struct Was {
    path: PrimPath,
    outline: Outline,
    /// Its anchors that were selected.
    anchors: BTreeSet<(usize, usize)>,
}

#[derive(Debug)]
struct Held {
    /// The one that is dragged, and the others that go with it.
    spot: Spot,
    others: Vec<Spot>,
    was: Vec<Was>,
    /// How far along its way the pointer was pressed.
    from: f64,
    /// No circle is larger.
    most: f64,
    now: f64,
    moved: bool,
    at: Pos2,
}

#[derive(Debug, Default)]
pub struct Corners {
    held: Option<Held>,
    shows: Shows,
    /// The corners that were clicked, and what was selected then.
    alone: Vec<(PrimPath, usize, usize)>,
    of: Vec<PrimPath>,
}

/// The corners with a widget: of `picked`, the anchors that are selected of each path, or of the
/// live rectangles that are selected.
fn spots(
    stage: &Stage,
    state: &mut DrawState,
    direct: Option<&Direct>,
    screen: Screen,
) -> Vec<Spot> {
    let selection = state.selection(stage);
    let mut out = Vec::new();
    let mut add = |path: &PrimPath, anchors: Option<&dyn Fn(usize, usize) -> bool>| {
        let Some(view) = stage.prim(path).filter(|v| v.is_a(&PrimType::ART_PATH)) else {
            return;
        };
        let to = place::in_drawing(stage, path);
        let is_guide = view.value("guide") == Some(&Value::Bool(true));
        if to.determinant() == 0.0 || is_guide {
            return;
        }
        let live = corners::of_rectangle(&view);
        let is_live = live.is_some();
        let all: Vec<Corner> = match (live, anchors) {
            (Some(all), None) => all.to_vec(),
            (Some(all), Some(is)) => {
                // (A round one has two anchors.)
                let mut next = 0;
                let own = all.into_iter().filter(|corner| {
                    let first = next;
                    next += if corner.radius > 0.0 { 2 } else { 1 };
                    (first..next).any(|a| is(0, a))
                });
                own.collect()
            }
            (None, Some(is)) => {
                let Some(outline) = shape::outline(&view) else {
                    return;
                };
                let all = corners::all(&outline).into_iter();
                let own = all.filter(|k| {
                    let count = outline.contours[k.contour].anchors.len();
                    is(k.contour, k.anchor) || k.round && is(k.contour, (k.anchor + 1) % count)
                });
                own.collect()
            }
            (None, None) => return,
        };
        let new = all.into_iter().map(|corner| Spot {
            path: path.clone(),
            corner,
            to,
            live: is_live,
        });
        out.extend(new.filter(|s| s.has_room(screen)));
    };
    match direct {
        Some(direct) => {
            for (path, anchors) in direct.selected().take(MOST) {
                add(path, Some(&|c, a| anchors.contains(&(c, a))));
            }
        }
        None if selection.len() <= MOST => selection.iter().for_each(|path| add(path, None)),
        None => {}
    }
    out
}

/// The largest radius that all of `spots` can have together, those of one path beside each other.
fn most(spots: &[&Spot]) -> f64 {
    let one = |spot: &&Spot| {
        let corner = &spot.corner;
        let half = [0, 1].map(|side| {
            // The corner at the other end of that side.
            let end = corner.at + corner.sides[side];
            let beside = spots.iter().any(|o| {
                let reach = o.corner.radius + 1e-6;
                o.path == spot.path
                    && o.corner.at != corner.at
                    && o.corner.at.distance(end) <= reach
            });
            corner.sides[side] * if beside { 0.5 } else { 1.0 }
        });
        Corner {
            sides: half,
            ..*corner
        }
        .largest()
    };
    spots.iter().map(one).fold(f64::INFINITY, f64::min)
}

impl Corners {
    pub fn is_busy(&self) -> bool {
        self.held.is_some()
    }

    pub fn stop(&mut self, cx: &mut PanelContext<'_>) {
        self.held = None;
        self.shows.run(cx, Vec::new(), Step::Back);
    }

    fn is_alone(&self, spot: &Spot) -> bool {
        let (path, corner) = (&spot.path, &spot.corner);
        let same = |(p, c, a): &(PrimPath, usize, usize)| {
            (p, *c, *a) == (path, corner.contour, corner.anchor)
        };
        self.alone.is_empty() || self.alone.iter().any(same)
    }

    /// One frame of the pointer over the canvas; `direct`: with the direct selection tool. `true`:
    /// it is on a widget, and nothing else is to be done with it.
    pub fn pointer(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        response: &egui::Response,
        screen: Screen,
        state: &mut DrawState,
        mut direct: Option<&mut Direct>,
    ) -> bool {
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
        if escape && let Some(held) = self.held.take() {
            if let Some(direct) = direct {
                for was in held.was {
                    let count = was.outline.anchors().count();
                    direct.take(&was.path, was.anchors, count);
                }
            }
            self.stop(cx);
            return true;
        }
        if state.viewing.no_corners {
            return false;
        }
        let selection = state.selection(cx.stage);
        if self.of != selection {
            self.alone.clear();
            self.of = selection;
        }
        let Some(at) = at else { return self.is_busy() };
        if self.held.is_none() {
            if !response.contains_pointer() || keys.command {
                return false;
            }
            let all = spots(cx.stage, state, direct.as_deref(), screen);
            let far = |s: &Spot| (s.place(screen) - at).length();
            let near = all.iter().filter(|s| far(s) <= NEAR);
            let Some(spot) = near.min_by(|a, b| far(a).total_cmp(&far(b))) else {
                return false;
            };
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            if !pressed {
                return true;
            }
            if keys.alt {
                self.next_kind(cx, spot, &all);
                return true;
            }
            let id = (spot.path.clone(), spot.corner.contour, spot.corner.anchor);
            if keys.shift && !self.alone.is_empty() && !self.alone.contains(&id) {
                self.alone.push(id);
            } else if !self.is_alone(spot) {
                self.alone.clear();
            }
            let same = |o: &&Spot| {
                (&o.path, o.corner.at) != (&spot.path, spot.corner.at) && self.is_alone(o)
            };
            let others: Vec<Spot> = all.iter().filter(same).cloned().collect();
            let together: Vec<&Spot> = others.iter().chain([spot]).collect();
            let selected = direct.iter().flat_map(|d| d.selected());
            let was = selected.filter(|(path, _)| together.iter().any(|s| s.path == **path));
            let was = was.filter_map(|(path, anchors)| {
                Some(Was {
                    path: path.clone(),
                    outline: shape::outline(&cx.stage.prim(path)?)?,
                    anchors: anchors.clone(),
                })
            });
            self.held = Some(Held {
                from: along(spot, screen, at),
                most: most(&together),
                now: spot.corner.radius,
                spot: spot.clone(),
                was: was.collect(),
                others,
                moved: false,
                at,
            });
            return true;
        }
        let Some(held) = &mut self.held else {
            return false;
        };
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        held.moved |= (at - held.at).length() > 2.0;
        if held.moved {
            let (_, by) = held.spot.corner.inward();
            let more = (along(&held.spot, screen, at) - held.from) / by;
            let new = (held.spot.corner.radius + more).clamp(0.0, held.most);
            held.now = (new * 1000.0).round() / 1000.0;
            let commands = commands(held, direct.as_deref_mut());
            let step = if down { Step::Going } else { Step::Done };
            self.shows.run(cx, commands, step);
        }
        if !down {
            // A click: from now on that one alone.
            if !held.moved {
                let corner = &held.spot.corner;
                let id = (held.spot.path.clone(), corner.contour, corner.anchor);
                if !keys.shift {
                    self.alone = vec![id];
                }
            }
            self.held = None;
        }
        true
    }

    /// Round, inverted, cut off, and round again: of a live rectangle.
    fn next_kind(&self, cx: &mut PanelContext<'_>, spot: &Spot, all: &[Spot]) {
        if !spot.live {
            return;
        }
        let of = |n: usize| format!("corner_kind_{}", n + 1);
        let view = cx.stage.prim(&spot.path);
        let now = view.and_then(|v| {
            let kind = v.value(&format!("shape:{}", of(spot.corner.anchor)))?;
            kind.as_str().map(str::to_owned)
        });
        let now = Kind::ALL
            .iter()
            .position(|k| Some(k.token()) == now.as_deref());
        let next = Kind::ALL[(now.unwrap_or(0) + 1) % Kind::ALL.len()].token();
        let own = |o: &&Spot| o.path == spot.path && self.is_alone(o);
        let kinds = all.iter().filter(own).map(|o| (of(o.corner.anchor), next));
        let set: Map<String, Json> = kinds
            .map(|(name, kind)| (name, json!(Value::Enum(kind.into()))))
            .collect();
        cx.invoke_with("art.set_shape", json!({"objects": [spot.path], "set": set}));
    }

    pub fn paint(
        &self,
        p: &Painter,
        stage: &Stage,
        screen: Screen,
        state: &mut DrawState,
        direct: Option<&Direct>,
        pointer: Option<Pos2>,
    ) {
        if state.viewing.no_corners {
            return;
        }
        let line = Stroke::new(1.0, COLOR);
        for spot in spots(stage, state, direct, screen) {
            let at = spot.place(screen);
            let near = pointer.is_some_and(|p| (p - at).length() <= NEAR);
            let picked = self.is_alone(&spot) && !self.alone.is_empty();
            let fill = match picked || near || self.held.is_some() {
                true => COLOR,
                false => Color32::WHITE,
            };
            p.circle(at, SIZE, fill, line);
            if fill == Color32::WHITE {
                p.circle_filled(at, 1.0, COLOR);
            }
        }
        if let (Some(held), Some(at)) = (self.held.as_ref().filter(|h| h.moved), pointer) {
            let text = told(&[("R", held.now)], &state.units(stage));
            let font = FontId::proportional(11.0);
            let text = p.layout_no_wrap(text, font, Color32::WHITE);
            let area = Align2::LEFT_TOP.anchor_size(at + vec2(14.0, 14.0), text.size());
            let back = Color32::from_black_alpha(200);
            p.rect_filled(area.expand2(vec2(5.0, 3.0)), 3.0, back);
            p.galley(area.min, text, Color32::WHITE);
        }
    }
}

/// How far the pointer is along the way of the widget from its corner on, in the path's points.
fn along(spot: &Spot, screen: Screen, at: Pos2) -> f64 {
    let (inward, _) = spot.corner.inward();
    let own = spot.to.inverse() * screen.point_at(at);
    (own - spot.corner.at).dot(inward)
}

/// What gives all corners of `held` its radius; `direct` hears which anchors are selected then.
fn commands(held: &Held, mut direct: Option<&mut Direct>) -> Vec<Does> {
    let mut all: Vec<&Spot> = held.others.iter().chain([&held.spot]).collect();
    all.sort_by(|a, b| a.path.cmp(&b.path));
    let mut out = Vec::new();
    for of_one in all.chunk_by(|a, b| a.path == b.path) {
        let path = &of_one[0].path;
        if of_one[0].live {
            let radius = json!(Value::Float(held.now));
            let set: Map<String, Json> = of_one
                .iter()
                .map(|s| (format!("corner_{}", s.corner.anchor + 1), radius.clone()))
                .collect();
            out.push(("art.set_shape", json!({"objects": [path], "set": set})));
            continue;
        }
        let corners: Vec<Json> = of_one
            .iter()
            .map(|s| {
                let corner = &s.corner;
                json!({"contour": corner.contour, "anchor": corner.anchor, "radius": held.now})
            })
            .collect();
        let does = json!({"path": path, "corners": corners});
        out.push(("art.round_corners", does));
        let was = held.was.iter().find(|w| w.path == *path);
        let (Some(direct), Some(was)) = (direct.as_deref_mut(), was) else {
            continue;
        };
        let corners: Vec<Corner> = of_one
            .iter()
            .map(|s| Corner {
                radius: held.now,
                ..s.corner
            })
            .collect();
        let (new, there) = corners::made(&was.outline, &corners, Kind::Round);
        let all = new.contours.iter().enumerate();
        let all = all.flat_map(|(c, contour)| (0..contour.anchors.len()).map(move |a| (c, a)));
        let count = new.anchors().count();
        let whole = was.anchors.len() == was.outline.anchors().count();
        let anchors = if whole {
            all.collect()
        } else {
            there.into_iter().collect()
        };
        direct.take(path, anchors, count);
    }
    out
}
