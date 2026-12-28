//! The tools that change paths along a line drawn over them: the eraser, the knife, the path
//! eraser, the smooth and the join tool; and the blob brush, which draws an area.
// Covers in part: `ai:tool/Adobe Blob Brush Tool`: always of one size, one fill goes into another only where they are the same, not compared with Illustrator in a window yet
// Covers in part: `ai:tool/Adobe Eraser Tool`: always of one size, not of texts and pictures, not compared with Illustrator in a window yet
// Covers in part: `ai:tool/Adobe Knife Tool`: not of open paths, not compared with Illustrator in a window yet
// Covers in part: `ai:tool/Adobe Freehand Erase Tool`: not compared with Illustrator in a window yet
// Covers in part: `ai:tool/Adobe Corner Join Tool`: two ends at a time, how near the line goes to them is not measured in Illustrator
// Covers in part: `ai:tool/Adobe Freehand Smooth Tool`: how near to a path it works and what fidelity means is not measured in Illustrator

use std::collections::BTreeMap;

use bae_draw::commands;
use bae_model::{PrimPath, Value};
use bae_ui::PanelContext;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::{self, Affine, Point, Shape as _};
use egui::{Color32, CursorIcon, Key, Modifiers, Painter, Rect, Stroke, StrokeKind, Ui};
use serde_json::json;

use super::select::along;
use super::way::{Goes, Way};
use crate::i18n::tr;
use crate::state::DrawState;
use crate::tool_options::{BLOB_BRUSH, ERASER, SMOOTH, fidelity};
use crate::tools::Tool;

/// Points of the screen from the pointer that count.
const REACH: f64 = 6.0;
/// Points of the screen a line may be beside what was drawn.
const NEAR: f64 = 1.0;
const BLUE: Color32 = Color32::from_rgb(79, 128, 255);

#[derive(Debug, Default)]
pub struct Rub {
    way: Way,
    /// Alt was down when it began: a rectangle with the eraser, a straight cut with the knife.
    straight: bool,
}

/// The eraser: how wide, how round, how turned.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Nib {
    size: f64,
    roundness: f64,
    angle: f64,
}

/// They have a nib, which the brackets make larger and smaller.
fn has_nib(tool: Tool) -> bool {
    matches!(tool, Tool::Eraser | Tool::BlobBrush)
}

/// The window that says what it is like.
fn nib_window(tool: Tool) -> &'static str {
    match tool {
        Tool::BlobBrush => BLOB_BRUSH,
        _ => ERASER,
    }
}

/// What the blob brush fills with: the color of the stroke if there is one, as in Illustrator.
fn blob_fill(state: &DrawState) -> BTreeMap<String, Value> {
    let kind = |attr: &str| state.paint.get(attr).and_then(Value::as_str);
    let item = match kind("stroke:kind") {
        None | Some("none") => "fill:",
        _ => "stroke:",
    };
    let what = ["kind", "color", "ink", "swatch", "tint"];
    let mut set: BTreeMap<String, Value> = what
        .iter()
        .filter_map(|what| {
            let value = state.paint.get(&format!("{item}{what}"))?;
            Some((format!("fill:{what}"), value.clone()))
        })
        .collect();
    // (A gradient or a pattern is not laid over a blob.)
    let plain = set.get("fill:kind").and_then(Value::as_str);
    if !matches!(plain, Some("color" | "swatch")) {
        set.clear();
        set.insert("fill:kind".into(), Value::Enum("color".into()));
        set.insert("fill:color".into(), Value::Color([0.0, 0.0, 0.0, 1.0]));
    }
    set
}

impl Nib {
    fn of(state: &DrawState, tool: Tool) -> Self {
        let window = nib_window(tool);
        let of = |id, usual| state.tool_options.number(window, id, usual);
        Nib {
            size: of("size", 10.0),
            roundness: of("roundness", 100.0),
            angle: of("angle", 0.0),
        }
    }

    /// What it covers around a point of the screen.
    fn paint(self, p: &Painter, at: egui::Pos2, screen: Screen) {
        let wide = (self.size * screen.zoom / 2.0).max(1.0);
        let flat = (self.roundness / 100.0).clamp(0.01, 1.0);
        let to = Affine::translate((f64::from(at.x), f64::from(at.y)))
            * Affine::rotate(-self.angle.to_radians())
            * Affine::scale_non_uniform(wide, wide * flat);
        let mut all = Vec::new();
        kurbo::flatten(
            to * kurbo::Circle::new(Point::ZERO, 1.0).to_path(1e-3),
            0.2,
            |el| {
                let at = el.end_point();
                all.extend(at.map(|at| egui::pos2(at.x as f32, at.y as f32)));
            },
        );
        p.add(egui::Shape::line(
            all.clone(),
            Stroke::new(2.0, Color32::WHITE),
        ));
        p.add(egui::Shape::line(all, Stroke::new(1.0, Color32::BLACK)));
    }
}

/// What a tool works on: what is selected, or everything where nothing is.
pub(super) fn reached(cx: &PanelContext<'_>, state: &mut DrawState) -> Vec<PrimPath> {
    let selection = state.selection(cx.stage);
    let drawing = state.drawing(cx.stage);
    let mut all = drawing.map_or(Vec::new(), |d| commands::loose(cx.stage, &d));
    if !selection.is_empty() {
        all.retain(|path| selection.iter().any(|s| s.is_prefix_of(path)));
    }
    all
}

/// With Shift the end of a straight one is in steps of 45 degrees from where it began.
fn end(from: Point, to: Point, keys: Modifiers) -> Point {
    match keys.shift {
        true => from + along(to - from, 45.0),
        false => to,
    }
}

/// An area as wide as the nib along `points`, which goes into others of its color.
fn blob(
    cx: &mut PanelContext<'_>,
    screen: Screen,
    nib: Nib,
    points: Vec<[f64; 2]>,
    state: &mut DrawState,
) {
    let Some(layer) = state.layer(cx.stage) else {
        return;
    };
    let options = &state.tool_options;
    let only = options.is_on(BLOB_BRUSH, "merge", false);
    let keeps = options.is_on(BLOB_BRUSH, "keep_selected", false);
    let name = commands::new_name("path");
    let mut params = json!({
        "within": layer,
        "points": points,
        "size": nib.size,
        "roundness": nib.roundness,
        "angle": nib.angle,
        "error": fidelity(state, BLOB_BRUSH) / screen.zoom,
        "set": blob_fill(state),
        "prim": name,
    });
    if only {
        params["merge"] = json!(state.selection(cx.stage));
    }
    match keeps {
        true => state.select_after(cx.stage, vec![name]),
        false => state.select(Vec::new()),
    }
    cx.invoke_with("art.blob", params);
}

impl Rub {
    pub fn is_busy(&self) -> bool {
        self.way.is_busy()
    }

    pub fn stop(&mut self) {
        self.way.stop();
    }

    /// One frame of the pointer over the canvas.
    pub fn pointer(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        response: &egui::Response,
        screen: Screen,
        tool: Tool,
        state: &mut DrawState,
    ) {
        let p = ui.painter().with_clip_rect(response.rect);
        let keys = ui.input(|i| i.modifiers);
        let mut nib = Nib::of(state, tool);
        if has_nib(tool) && cx.focused {
            let pressed = |key| bae_ui::panel_key_pressed(ui, key);
            let by = f64::from(i8::from(pressed(Key::CloseBracket)))
                - f64::from(i8::from(pressed(Key::OpenBracket)));
            if by != 0.0 {
                nib.size = (nib.size + by).clamp(1.0, 1296.0);
                let window = nib_window(tool);
                state.tool_options.set(window, "size", json!(nib.size));
            }
        }
        if response.hovered() {
            ui.ctx().set_cursor_icon(match tool {
                tool if has_nib(tool) => CursorIcon::None,
                _ => CursorIcon::Crosshair,
            });
            let at = ui.input(|i| i.pointer.hover_pos());
            if let Some(at) = at.filter(|_| has_nib(tool)) {
                nib.paint(&p, at, screen);
            }
        }
        let new = !self.is_busy();
        let goes = self.way.follow(ui, response, screen);
        if new {
            self.straight = keys.alt;
        }
        let straight = self.straight && matches!(tool, Tool::Eraser | Tool::Knife);
        let way = match goes {
            Goes::Nowhere => return,
            Goes::On => {
                self.paint(&p, screen, tool, nib, straight, keys);
                return;
            }
            Goes::Done(way) => way,
        };
        let points: Vec<[f64; 2]> = match (way.first(), way.last()) {
            (Some(from), Some(to)) if straight => {
                let to = end(*from, *to, keys);
                vec![[from.x, from.y], [to.x, to.y]]
            }
            _ => way.iter().map(|at| [at.x, at.y]).collect(),
        };
        self.does(cx, screen, tool, nib, straight, points, state);
    }

    #[allow(clippy::too_many_arguments)]
    fn does(
        &self,
        cx: &mut PanelContext<'_>,
        screen: Screen,
        tool: Tool,
        nib: Nib,
        straight: bool,
        points: Vec<[f64; 2]>,
        state: &mut DrawState,
    ) {
        let near = NEAR / screen.zoom;
        let reach = REACH / screen.zoom;
        let selected = !state.selection(cx.stage).is_empty();
        let objects = reached(cx, state);
        let far = points.len() > 1 && points[0] != points[points.len() - 1];
        if tool == Tool::BlobBrush {
            return blob(cx, screen, nib, points, state);
        }
        let (command, params) = match tool {
            Tool::Eraser if straight => {
                let ([x0, y0], [x1, y1]) = (points[0], points[1]);
                if x0 == x1 || y0 == y1 {
                    return;
                }
                let area = [x0, y0, x1, y1];
                ("art.erase", json!({"objects": objects, "area": area}))
            }
            Tool::Eraser => {
                let params = json!({
                    "objects": objects,
                    "points": points,
                    "size": nib.size,
                    "roundness": nib.roundness,
                    "angle": nib.angle,
                    "error": near,
                });
                ("art.erase", params)
            }
            Tool::Knife => {
                let cut = commands::knifed(cx.stage, &objects, &points, near);
                if !far || cut.is_empty() {
                    return;
                }
                // (The pieces are selected then.)
                state.select(cut.clone());
                state.select_new_after(cx.stage);
                let params = json!({"objects": cut, "points": points, "error": near});
                return cx.invoke_with("art.knife", params);
            }
            Tool::Join => {
                // (Ends it goes past, as a hand does; where there are no two nothing is said.)
                let reach = reach * 3.0;
                if !far || !commands::joins(cx.stage, &objects, &points, reach) {
                    return;
                }
                let params = json!({"objects": objects, "line": points, "reach": reach});
                ("art.join_ends", params)
            }
            _ if !selected => return cx.notice(tr("Select a path first")),
            Tool::PathEraser => {
                let params = json!({"objects": objects, "points": points, "reach": reach});
                ("art.erase_path", params)
            }
            _ => {
                let error = fidelity(state, SMOOTH) / screen.zoom;
                let params =
                    json!({"objects": objects, "points": points, "reach": reach, "error": error});
                ("art.smooth_path", params)
            }
        };
        if objects.is_empty() {
            return;
        }
        if selected {
            state.select_new_after(cx.stage);
        }
        cx.invoke_with(command, params);
    }

    /// Where it went.
    fn paint(
        &self,
        p: &Painter,
        screen: Screen,
        tool: Tool,
        nib: Nib,
        straight: bool,
        keys: Modifiers,
    ) {
        let points = self.way.points();
        let (Some(first), Some(last)) = (points.first(), points.last()) else {
            return;
        };
        let line: Vec<egui::Pos2> = match straight {
            true => [*first, end(*first, *last, keys)]
                .map(|at| screen.place_of(at))
                .to_vec(),
            false => points.iter().map(|at| screen.place_of(*at)).collect(),
        };
        if straight && tool == Tool::Eraser {
            let area = Rect::from_two_pos(line[0], line[1]);
            p.rect_stroke(area, 0.0, Stroke::new(1.0, BLUE), StrokeKind::Middle);
            return;
        }
        if !has_nib(tool) {
            p.add(egui::Shape::line(line, Stroke::new(1.0, BLUE)));
            return;
        }
        // (As if it was gone already.)
        let wide = (nib.size * screen.zoom) as f32;
        let white = match tool {
            Tool::Eraser => Color32::from_white_alpha(200),
            _ => Color32::from_rgba_unmultiplied(79, 128, 255, 120),
        };
        for at in &line {
            p.circle_filled(*at, wide / 2.0, white);
        }
        p.add(egui::Shape::line(line, Stroke::new(wide, white)));
    }
}
