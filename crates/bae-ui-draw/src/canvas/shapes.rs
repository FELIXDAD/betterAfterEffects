//! The tools that draw a shape while they are dragged, and ask for its size when they are
//! clicked: rectangle, rounded rectangle, ellipse, polygon, star and line.
// Covers in part: `ai:tool/Adobe Rectangle Shape Tool`, `ai:tool/Adobe Rounded Rectangle Tool`, `ai:tool/Adobe Ellipse Shape Tool`: not compared with Illustrator in a window yet
// Covers in part: `ai:tool/Adobe Shape Construction Regular Polygon Tool`, `ai:tool/Adobe Shape Construction Star Tool`, `ai:tool/Adobe Line Tool`: not compared with Illustrator in a window yet

use std::collections::BTreeMap;

use bae_draw::query;
use bae_draw::units::Units;
use bae_model::{PrimType, Stage, Value};
use bae_ui::PanelContext;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::{Affine, Point, Rect, Vec2};
use egui::{Color32, CursorIcon, Key, Modifiers, Stroke, Ui};
use serde_json::{Map, Value as Json, json};

use super::figures::{self, Figure};
use super::guides::Guides;
use crate::state::DrawState;
use crate::tools::Tool;

/// Pixels of the screen that are still a click.
const CLICK: f32 = 3.0;

/// A shape as the command makes it.
#[derive(Clone, Debug, PartialEq)]
pub struct New {
    shape: &'static str,
    at: Point,
    size: [f64; 2],
    /// Degrees.
    turned: f64,
    sides: u32,
    /// Percent.
    inner: f64,
    radius: f64,
}

impl New {
    pub fn plain(shape: &'static str, at: Point, size: [f64; 2]) -> Self {
        New {
            shape,
            at,
            size,
            turned: 0.0,
            sides: 0,
            inner: 0.0,
            radius: 0.0,
        }
    }

    /// The parameters of `art.create`, painted with `paint`.
    fn params(&self, within: &Json, name: &str, paint: &BTreeMap<String, Value>) -> Json {
        let mut paint = paint.clone();
        let [w, h] = self.size.map(f64::abs);
        crate::gradient::lay(&mut paint, Rect::from_center_size(Point::ZERO, (w, h)));
        let mut set: Map<String, Json> = paint
            .iter()
            .map(|(attr, value)| (attr.clone(), json!(value)))
            .collect();
        let float = |v: f64| json!({"type": "float", "value": v});
        if self.turned != 0.0 {
            set.insert("transform:rotation".into(), float(self.turned));
        }
        if self.sides > 0 {
            let sides = json!({"type": "int", "value": self.sides});
            set.insert("shape:sides".into(), sides);
        }
        if self.shape == "star" {
            set.insert("shape:inner".into(), float(self.inner));
        }
        if self.radius > 0.0 {
            for n in 1..=4 {
                set.insert(format!("shape:corner_{n}"), float(self.radius));
            }
        }
        json!({
            "within": within,
            "in_drawing": true,
            "prims": [name],
            "objects": [{
                "kind": "shape",
                "shape": self.shape,
                "at": [self.at.x, self.at.y],
                "size": self.size,
                "set": set,
            }],
        })
    }

    /// Its outline, while it is drawn.
    fn outline(&self) -> Vec<Vec<Point>> {
        let numbers = bae_draw::shape::Numbers {
            size: self.size,
            corners: [self.radius; 4],
            sides: self.sides,
            inner: self.inner,
            pie: [0.0; 2],
        };
        let Some(outline) = bae_draw::shape::of(self.shape, &numbers) else {
            return Vec::new();
        };
        let to = Affine::translate(self.at.to_vec2()) * Affine::rotate(self.turned.to_radians());
        let path = to * bae_draw::place::bez_path(&outline);
        let mut out: Vec<Vec<Point>> = Vec::new();
        bae_vector::kurbo::flatten(&path, 0.1, |el| {
            use bae_vector::kurbo::PathEl;
            match (el, out.last_mut()) {
                (PathEl::MoveTo(p), _) => out.push(vec![p]),
                (PathEl::LineTo(p), Some(now)) => now.push(p),
                (PathEl::ClosePath, Some(now)) => now.extend(now.first().copied()),
                _ => {}
            }
        });
        out
    }
}

/// What the keys change while a shape is drawn; the next one has it, too.
#[derive(Clone, Copy, Debug)]
struct Kept {
    sides: u32,
    points: u32,
    radius: f64,
}

#[derive(Debug)]
pub struct Shapes {
    from: Option<Point>,
    guides: Guides,
    kept: Kept,
    /// The radius of the preferences that `kept` began with.
    begun: f64,
}

impl Default for Shapes {
    fn default() -> Self {
        Shapes {
            from: None,
            guides: Guides::default(),
            // (Illustrator's.)
            kept: Kept {
                sides: 6,
                points: 5,
                radius: 12.0,
            },
            begun: 12.0,
        }
    }
}

/// `tool` dragged from `from` to `to`.
fn drawn(tool: Tool, from: Point, to: Point, keys: Modifiers, kept: Kept) -> Option<New> {
    let mut by = to - from;
    let round = matches!(tool, Tool::Polygon | Tool::Star);
    if round {
        let far = by.hypot();
        let mut new = New::plain("polygon", from, [far * 2.0; 2]);
        new.sides = kept.sides;
        if tool == Tool::Star {
            (new.shape, new.sides, new.inner) = ("star", kept.points, 50.0);
        }
        // (A corner is where the pointer is; with Shift it stands upright.)
        if !keys.shift && far > 0.0 {
            new.turned = (by.atan2().to_degrees() + 90.0).rem_euclid(360.0);
        }
        return Some(new);
    }
    if keys.shift {
        by = match tool {
            Tool::Line => {
                let step = std::f64::consts::FRAC_PI_4;
                Vec2::from_angle((by.atan2() / step).round() * step) * by.hypot()
            }
            _ => {
                let side = by.x.abs().max(by.y.abs());
                Vec2::new(side.copysign(by.x), side.copysign(by.y))
            }
        };
    }
    // With Alt it grows from the middle.
    let (middle, by) = match keys.alt {
        true => (from, by * 2.0),
        false => (from + by / 2.0, by),
    };
    let size = [by.x, by.y];
    Some(match tool {
        Tool::Line => New::plain("line", middle, size),
        Tool::Ellipse => New::plain("ellipse", middle, size.map(f64::abs)),
        Tool::Rectangle => New::plain("rectangle", middle, size.map(f64::abs)),
        Tool::RoundedRectangle => New {
            radius: kept.radius,
            ..New::plain("rectangle", middle, size.map(f64::abs))
        },
        _ => return None,
    })
}

/// The dialog that asks for its size.
fn dialog(tool: Tool) -> Option<&'static str> {
    Some(match tool {
        Tool::Rectangle => "ai.ask.rectangle",
        Tool::RoundedRectangle => "ai.ask.rounded_rectangle",
        Tool::Ellipse => "ai.ask.ellipse",
        Tool::Polygon => "ai.ask.polygon",
        Tool::Star => "ai.ask.star",
        Tool::Line => "ai.ask.line",
        _ => return None,
    })
}

/// What is drawn: a live shape, or paths.
enum Drawn {
    Shape(New),
    Figure(Figure),
}

impl Drawn {
    fn lines(&self) -> Vec<Vec<Point>> {
        match self {
            Drawn::Shape(new) => new.outline(),
            Drawn::Figure(figure) => figure.lines(),
        }
    }
}

/// `art.create` for it, in the layer that is in use.
fn params(cx: &PanelContext<'_>, state: &mut DrawState, new: &Drawn) -> Option<Json> {
    let layer = json!(state.layer(cx.stage)?);
    let name = bae_draw::commands::new_name("path");
    Some(match new {
        Drawn::Shape(new) => new.params(&layer, &name, &state.paint),
        Drawn::Figure(figure) => figure.params(&layer, &name, &state.paint),
    })
}

/// What `params` make is selected once it is there.
pub fn select_new(cx: &PanelContext<'_>, state: &mut DrawState, params: &Json) {
    let names = params["prims"].as_array().into_iter().flatten();
    let names = names.filter_map(|n| n.as_str().map(str::to_owned));
    state.select_after(cx.stage, names.collect());
}

/// What is drawn next is painted as what was selected last.
pub fn follow_paint(state: &mut DrawState, stage: &Stage) {
    let first = state.selection(stage).into_iter().next();
    let Some(first) = first.filter(|f| state.paint_of.as_ref() != Some(f)) else {
        return;
    };
    let mut open = vec![first.clone()];
    while let Some(art) = open.pop() {
        let Some(view) = stage.prim(&art) else {
            continue;
        };
        if view.is_a(&PrimType::ART_TEXT) {
            let all = [
                "fill:kind",
                "fill:color",
                "stroke:kind",
                "stroke:color",
                "stroke:width",
            ];
            let of = |attr: &&str| Some((attr.to_string(), crate::paint::of_text(&view, attr)?));
            state.paint = all.iter().filter_map(of).collect();
            break;
        }
        if view.is_a(&PrimType::ART_PATH) {
            let names = view.attr_names().into_iter();
            // (A brush is not on what is new, as Illustrator has it at first.)
            let paint = names.filter(|n| {
                (n.starts_with("fill:") || n.starts_with("stroke:")) && *n != "stroke:brush"
            });
            let paint = paint.filter_map(|n| Some((n.to_owned(), view.value(n)?.clone())));
            state.paint = paint.collect();
            break;
        }
        open.extend(query::artwork(stage, &art).into_iter().rev());
    }
    state.paint_of = Some(first);
}

/// What OK of one of the dialogs makes.
pub fn asked(cx: &PanelContext<'_>, window: &str, v: &Map<String, Json>) -> Option<Json> {
    let number = |id: &str| v.get(id).and_then(Json::as_f64).unwrap_or(0.0);
    let state = crate::state::of(cx.resources);
    let mut state = state.lock();
    let at = state.clicked;
    if let Some(figure) = figures::asked(window, v, at, &mut state.figures) {
        return params(cx, &mut state, &Drawn::Figure(figure));
    }
    // (The click is the top left corner, or the middle of what is round.)
    let corner = |size: [f64; 2]| at + Vec2::new(size[0] / 2.0, size[1] / 2.0);
    let size = [number("width"), number("height")];
    let new = match window {
        "ai.ask.rectangle" => New::plain("rectangle", corner(size), size),
        "ai.ask.rounded_rectangle" => New {
            radius: number("radius"),
            ..New::plain("rectangle", corner(size), size)
        },
        "ai.ask.ellipse" => New::plain("ellipse", corner(size), size),
        "ai.ask.polygon" => New {
            sides: number("sides") as u32,
            ..New::plain("polygon", at, [number("radius") * 2.0; 2])
        },
        "ai.ask.star" => {
            let radii = [number("radius_1"), number("radius_2")];
            let (inner, outer) = (radii[0].min(radii[1]), radii[0].max(radii[1]));
            New {
                sides: number("points") as u32,
                inner: if outer > 0.0 {
                    inner / outer * 100.0
                } else {
                    0.0
                },
                ..New::plain("star", at, [outer * 2.0; 2])
            }
        }
        "ai.ask.line" => {
            // (Angles go up.)
            let way = Vec2::from_angle(-number("angle").to_radians()) * number("length");
            New::plain("line", at + way / 2.0, [way.x, way.y])
        }
        _ => return None,
    };
    params(cx, &mut state, &Drawn::Shape(new))
}

impl Shapes {
    /// Whether one is being drawn: the keys are its.
    pub fn is_busy(&self) -> bool {
        self.from.is_some()
    }

    pub fn stop(&mut self) {
        self.from = None;
        self.guides.end();
    }

    /// One frame of the pointer over the canvas with `tool`.
    #[allow(clippy::too_many_arguments)]
    pub fn pointer(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        response: &egui::Response,
        screen: Screen,
        units: &Units,
        tool: Tool,
        state: &mut DrawState,
    ) {
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        if self.begun != state.prefs.corner_radius {
            self.begun = state.prefs.corner_radius;
            self.kept.radius = self.begun;
        }
        let (pressed, down, at, by, keys) = ui.input(|i| {
            let p = &i.pointer;
            (
                p.primary_pressed(),
                p.primary_down(),
                p.interact_pos(),
                p.delta(),
                i.modifiers,
            )
        });
        let Some(at) = at else { return };
        let area = super::select::seen(response.rect, screen);
        self.guides.keep(cx.stage, state, units, area);
        // (As wide as high it goes its own way.)
        let free = [!keys.shift || self.from.is_none(); 2];
        let to = self.guides.hold_point(screen.point_at(at), screen, free);
        let p = ui.painter().with_clip_rect(response.rect);
        if self.from.is_none() && response.contains_pointer() {
            self.guides.paint(&p, screen, Some(at));
        }
        let Some(mut from) = self.from else {
            if pressed && response.contains_pointer() {
                self.from = Some(to);
            }
            return;
        };
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            self.from = None;
            return;
        }
        // While Space is down the whole of it goes with the pointer.
        if ui.input(|i| i.key_down(Key::Space)) {
            from += Vec2::new(f64::from(by.x), f64::from(by.y)) / screen.zoom;
            self.from = Some(from);
        }
        self.keys(ui, tool);
        figures::keys(ui, tool, &mut state.figures);
        let new = match figures::drawn(tool, from, to, keys, &state.figures) {
            Some(figure) => Some(Drawn::Figure(figure)),
            None => drawn(tool, from, to, keys, self.kept).map(Drawn::Shape),
        };
        if down {
            if let Some(new) = &new {
                let line = Stroke::new(1.0, Color32::from_rgb(79, 128, 255));
                let [w, h] = match new {
                    Drawn::Shape(new) => new.size.map(f64::abs),
                    Drawn::Figure(_) => [(to - from).x.abs(), (to - from).y.abs()],
                };
                let units = state.units(cx.stage);
                (self.guides).tell(super::guides::told(&[("W", w), ("H", h)], &units));
                self.guides.paint(&p, screen, Some(at));
                for contour in new.lines() {
                    let points = contour.iter().map(|p| screen.place_of(*p)).collect();
                    p.add(egui::Shape::line(points, line));
                }
            }
            return;
        }
        self.from = None;
        self.guides.end();
        if (screen.place_of(from) - at).length() < CLICK {
            state.clicked = from;
            if let Some(dialog) = dialog(tool).or_else(|| figures::dialog(tool)) {
                cx.invoke(dialog);
            }
        } else if let Some(params) = new.and_then(|new| params(cx, state, &new)) {
            select_new(cx, state, &params);
            cx.invoke_with("art.create", params);
        }
    }

    /// The arrows: more or fewer sides, a rounder corner.
    fn keys(&mut self, ui: &Ui, tool: Tool) {
        let step = ui.input(|i| {
            i32::from(i.key_pressed(Key::ArrowUp)) - i32::from(i.key_pressed(Key::ArrowDown))
        });
        let count = |now: u32| now.saturating_add_signed(step).clamp(3, 1000);
        match tool {
            Tool::Polygon => self.kept.sides = count(self.kept.sides),
            Tool::Star => self.kept.points = count(self.kept.points),
            Tool::RoundedRectangle => {
                self.kept.radius = (self.kept.radius + f64::from(step)).max(0.0);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(tool: Tool, to: [f64; 2], keys: Modifiers) -> New {
        let kept = Shapes::default().kept;
        let from = Point::new(10.0, 10.0);
        drawn(tool, from, Point::new(to[0], to[1]), keys, kept).unwrap()
    }

    #[test]
    fn a_shape_is_as_the_keys_say() {
        let shift = Modifiers::SHIFT;
        let new = go(Tool::Rectangle, [30.0, 5.0], Modifiers::NONE);
        assert_eq!((new.at, new.size), (Point::new(20.0, 7.5), [20.0, 5.0]));
        // As wide as high, to the side the pointer is on.
        let new = go(Tool::Ellipse, [30.0, 5.0], shift);
        assert_eq!((new.at, new.size), (Point::new(20.0, 0.0), [20.0, 20.0]));
        let new = go(Tool::Rectangle, [30.0, 5.0], Modifiers::ALT);
        assert_eq!((new.at, new.size), (Point::new(10.0, 10.0), [40.0, 10.0]));
        let new = go(Tool::Line, [30.0, 11.0], shift);
        let near = |a: f64, b: f64| (a - b).abs() < 0.1;
        assert!(near(new.size[0], 20.0) && new.size[1].abs() < 1e-9);
        // A corner of a polygon is where the pointer is.
        let new = go(Tool::Polygon, [30.0, 10.0], Modifiers::NONE);
        assert_eq!(
            (new.at, new.size, new.turned),
            (Point::new(10.0, 10.0), [40.0; 2], 90.0)
        );
        assert!(
            new.outline()[0]
                .iter()
                .any(|p| near(p.x, 30.0) && near(p.y, 10.0))
        );
        assert_eq!(go(Tool::Star, [30.0, 10.0], shift).turned, 0.0);
    }

    /// A click asks for the size: what OK makes is that large and there, and is selected.
    #[test]
    fn a_dialog_makes_one_where_it_was_clicked() {
        let author = bae_model::AuthorId::new("user:me").unwrap();
        let mut commands = bae_model::CommandRegistry::new();
        bae_draw::register_commands(&mut commands).unwrap();
        let mut stage = Stage::new();
        let made = commands.execute(&mut stage, &author, "drawing.create", json!({}));
        made.unwrap();
        let state = crate::state::SharedDraw::default();
        state.lock().clicked = Point::new(100.0, 50.0);
        let mut resources = bae_app::Resources::new();
        resources.insert(state.clone());
        let id = bae_ui::PanelId::new("test");
        for (window, sizes, wanted) in [
            (
                "ai.ask.rectangle",
                json!({"width": 30, "height": 20}),
                [100.0, 50.0, 130.0, 70.0],
            ),
            (
                "ai.ask.ellipse",
                json!({"width": 30, "height": 20}),
                [100.0, 50.0, 130.0, 70.0],
            ),
            (
                "ai.ask.star",
                json!({"radius_1": 5, "radius_2": 10, "points": 4}),
                [90.0, 40.0, 110.0, 60.0],
            ),
            (
                "ai.ask.line",
                json!({"length": 10, "angle": 90}),
                [100.0, 40.0, 100.0, 50.0],
            ),
        ] {
            let mut requests = bae_ui::PanelRequests::default();
            let cx = PanelContext::new(&id, "Test", &stage, &author, &resources, &mut requests);
            let params = asked(&cx, window, sizes.as_object().unwrap()).unwrap();
            select_new(&cx, &mut state.lock(), &params);
            let made = commands.execute(&mut stage, &author, "art.create", params);
            made.unwrap();
            let selection = state.lock().selection(&stage);
            let [new] = selection.as_slice() else {
                panic!("{window}: {selection:?}")
            };
            let is = bae_draw::place::bounds(&stage, new, Affine::IDENTITY).unwrap();
            let is = [is.x0, is.y0, is.x1, is.y1].map(|v| (v * 1e6).round() / 1e6);
            assert_eq!(is, wanted, "{window}");
            assert_eq!(
                stage.prim(new).unwrap().value("stroke:width"),
                Some(&Value::Float(1.0))
            );
        }
    }
}
