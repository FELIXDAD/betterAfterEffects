//! The live paint bucket: every area the lines of a live paint group enclose gets the current fill
//! with a click; with the button down all that the pointer goes over. What is selected and no such
//! group yet becomes one first.
// Covers in part: `ai:tool/Adobe Planar Paintbucket Tool`: areas only, no lines; no swatches at the pointer, not compared with Illustrator in a window yet

use std::collections::BTreeMap;

use bae_draw::commands::new_name;
use bae_draw::live_paint::{self, LivePaint};
use bae_draw::units::Units;
use bae_draw::{pick, place, query};
use bae_model::{PrimPath, PrimType, Stage, Value};
use bae_ui::PanelContext;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::{BezPath, Point, Rect, Shape as _};
use egui::{Align2, Color32, CursorIcon, FontId, Key, Painter, Pos2, Stroke, Ui, vec2};
use serde_json::json;

use crate::i18n::tr;
use crate::state::DrawState;

const OPTIONS: &str = "ai.tool.live_paint";
/// As measured: what is under the pointer has a line of this color and width around it.
const COLOR: Color32 = Color32::from_rgb(255, 79, 79);
const WIDTH: f64 = 4.0;

const MAKE: &str = "Click to make a Live Paint group";
pub const ZH: &[(&str, &str)] = &[(MAKE, "点一下，建立实时上色组")];

#[derive(Debug, Default)]
pub struct Bucket {
    /// The areas of a group, in the drawing, and at which revision.
    of: Option<(u64, PrimPath)>,
    faces: Vec<BezPath>,
    /// The one under the pointer.
    over: Option<usize>,
    /// Those it went over since the button is down, each with a point in it.
    went: Vec<(usize, Point)>,
    /// A group that the command makes just now, and where it is painted then.
    coming: Option<(String, Point)>,
    /// A click makes a group of what is selected.
    makes: bool,
}

/// The live paint group that is at `at`: also where nothing of it is painted yet.
fn group_at(units: &Units, stage: &Stage, at: Point) -> Option<PrimPath> {
    let is = |path: &PrimPath| {
        let view = stage.prim(path);
        view.is_some_and(|v| LivePaint::of(&v).is_some())
    };
    let of = |path: PrimPath| std::iter::successors(Some(path), PrimPath::parent).find(is);
    if let Some(hit) = pick::leaf(units, stage, at, 0.0) {
        return of(hit);
    }
    let is_free = |path: &PrimPath| {
        let mut all = std::iter::successors(Some(path.clone()), PrimPath::parent);
        !all.any(|path| {
            let view = stage.prim(&path);
            view.is_some_and(|v| v.value("locked") == Some(&Value::Bool(true)))
        })
    };
    let near = units.within(Rect::from_center_size(at, (1.0, 1.0)));
    let near = near.iter().rev();
    let mut all = near.filter_map(|i| of(units.list()[*i as usize].path.clone()));
    all.find(is_free)
}

/// Whether there is a path in `objects`, and no live paint group.
fn can_be_one(stage: &Stage, objects: &[PrimPath]) -> bool {
    let mut open = objects.to_vec();
    let mut has_path = false;
    while let Some(art) = open.pop() {
        let Some(view) = stage.prim(&art) else {
            continue;
        };
        if view.value("live:kind").is_some() || view.is_a(&PrimType::ART_LAYER) {
            return false;
        }
        has_path |= view.is_a(&PrimType::ART_PATH);
        open.extend(query::artwork(stage, &art));
    }
    has_path
}

/// The fill that is painted with.
fn fill(state: &DrawState) -> BTreeMap<String, Value> {
    let all = state.paint.iter().filter(|(a, _)| a.starts_with("fill:"));
    let mut set: BTreeMap<String, Value> = all.map(|(a, v)| (a.clone(), v.clone())).collect();
    set.entry("fill:kind".into())
        .or_insert(Value::Enum("none".into()));
    set
}

impl Bucket {
    pub fn is_busy(&self) -> bool {
        !self.went.is_empty()
    }

    pub fn stop(&mut self) {
        *self = Bucket::default();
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
        self.arrived(cx, state);
        let (pressed, down, at, escape) = ui.input(|i| {
            let p = &i.pointer;
            let escape = i.key_pressed(Key::Escape);
            (
                p.primary_pressed(),
                p.primary_down(),
                p.interact_pos(),
                escape,
            )
        });
        if escape && self.is_busy() {
            return self.stop();
        }
        (self.over, self.makes) = (None, false);
        let Some(at) = at else { return };
        let point = screen.point_at(at);
        if !self.is_busy() {
            if !response.contains_pointer() || self.coming.is_some() {
                return;
            }
            let Some(group) = group_at(units, cx.stage, point) else {
                let selection = state.selection(cx.stage);
                self.makes = can_be_one(cx.stage, &selection);
                if pressed && self.makes {
                    let name = new_name("live_paint");
                    state.select_after(cx.stage, vec![name.clone()]);
                    let params = json!({"objects": selection, "prim": name});
                    self.coming = Some((name, point));
                    cx.invoke_with("live_paint.make", params);
                }
                return;
            };
            self.look(cx.stage, group);
        }
        self.over = self.faces.iter().position(|f| f.winding(point) != 0);
        let Some((_, group)) = &self.of else { return };
        if let Some(over) = self.over.filter(|_| pressed || self.is_busy())
            && !self.went.iter().any(|(i, _)| *i == over)
        {
            self.went.push((over, point));
        }
        if !down && self.is_busy() {
            let points: Vec<[f64; 2]> = self.went.drain(..).map(|(_, p)| [p.x, p.y]).collect();
            let params = json!({"group": group, "points": points, "set": fill(state)});
            cx.invoke_with("live_paint.paint", params);
        }
    }

    fn look(&mut self, stage: &Stage, group: PrimPath) {
        let of = Some((stage.revision(), group));
        if self.of == of {
            return;
        }
        if let Some((_, group)) = &of {
            let to = place::in_drawing(stage, group);
            let faces = live_paint::faces(stage, group).into_iter();
            self.faces = faces.map(|face| to * face).collect();
        }
        self.of = of;
    }

    /// The group that was made is there: it is painted where it was clicked.
    fn arrived(&mut self, cx: &mut PanelContext<'_>, state: &mut DrawState) {
        let Some((name, at)) = &self.coming else {
            return;
        };
        let selection = state.selection(cx.stage);
        let Some(group) = selection.into_iter().find(|p| p.name() == name) else {
            return;
        };
        let at = *at;
        self.coming = None;
        if live_paint::face_at(cx.stage, &group, at).is_some() {
            let params = json!({"group": group, "points": [[at.x, at.y]], "set": fill(state)});
            cx.invoke_with("live_paint.paint", params);
        }
    }

    /// The areas under the pointer, or what a click does.
    pub fn paint(&self, p: &Painter, screen: Screen, state: &DrawState, pointer: Option<Pos2>) {
        let Some(pointer) = pointer else { return };
        if self.makes {
            let font = FontId::proportional(11.0);
            let text = p.layout_no_wrap(tr(MAKE).to_owned(), font, Color32::WHITE);
            let at = pointer + vec2(14.0, 14.0);
            let area = Align2::LEFT_TOP.anchor_size(at, text.size());
            let back = Color32::from_black_alpha(200);
            p.rect_filled(area.expand2(vec2(5.0, 3.0)), 3.0, back);
            p.galley(area.min, text, Color32::WHITE);
            return;
        }
        let options = &state.tool_options;
        if !options.is_on(OPTIONS, "highlight", true) {
            return;
        }
        let width = options.number(OPTIONS, "highlight_width", WIDTH);
        let line = Stroke::new(width.clamp(1.0, 72.0) as f32, COLOR);
        let went = self.went.iter().map(|(i, _)| *i);
        let mut seen: Vec<usize> = went.chain(self.over).collect();
        seen.dedup();
        for face in seen.into_iter().filter_map(|i| self.faces.get(i)) {
            super::select::draw_outline(p, face, screen, line);
        }
    }
}

/// The gaps of the live paint groups of a drawing that are closed.
pub fn gaps(p: &Painter, stage: &Stage, drawing: &PrimPath, screen: Screen) {
    let mut open = query::layers(stage, drawing);
    while let Some(art) = open.pop() {
        let Some(view) = stage.prim(&art) else {
            continue;
        };
        if view.value("visible") == Some(&Value::Bool(false)) {
            continue;
        }
        if LivePaint::of(&view).is_some_and(|live| live.gap > 0.0) {
            for ends in live_paint::gaps(stage, &art) {
                let ends = ends.map(|at| screen.place_of(at));
                p.line_segment(ends, Stroke::new(2.0, Color32::RED));
            }
        } else if !view.is_a(&PrimType::ART_PATH) {
            open.extend(query::artwork(stage, &art));
        }
    }
}
