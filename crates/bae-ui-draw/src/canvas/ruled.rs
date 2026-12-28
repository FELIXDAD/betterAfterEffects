//! Guides: lines over the artwork that are not printed. They are dragged out of the rulers, or made
//! of any path.
// Covers in part: `ai:menu/showguide`, `ai:menu/lockguide`, `ai:menu/makeguide`, `ai:menu/releaseguide`, `ai:menu/clearguide`: not compared with Illustrator in a window yet, their color cannot be chosen

use std::sync::Arc;

use bae_draw::{pick, place, query, shape};
use bae_model::{Change, PrimPath, PrimType, Stage, Value};
use bae_ui::PanelContext;
use bae_ui_panels::view::{Screen, rulers};
use bae_vector::kurbo::{BezPath, ParamCurveNearest as _, Point, Shape as _};
use egui::{Color32, CursorIcon, Painter, Sense, Stroke, Ui, pos2};
use serde_json::json;

use crate::state::DrawState;

/// Illustrator's first color for them.
const CYAN: Color32 = Color32::from_rgb(74, 255, 255);
/// How far one that comes from a ruler goes each way: over all of the canvas there can be.
const LONG: f64 = 16_383.0;

/// One of them, in the drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub path: PrimPath,
    pub outline: BezPath,
}

impl Line {
    /// Where it is if it is straight across (`true`) or down.
    pub fn straight(&self) -> Option<(bool, f64)> {
        let area = self.outline.bounding_box();
        let one = self.outline.segments().count() == 1;
        match (area.width() < 1e-6, area.height() < 1e-6) {
            _ if !one => None,
            (true, false) => Some((false, area.x0)),
            (false, true) => Some((true, area.y0)),
            _ => None,
        }
    }
}

/// How the View menu has them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub hidden: bool,
    pub locked: bool,
}

/// All guides of the drawing, as they were at a revision.
#[derive(Clone, Debug, Default)]
pub struct Lines {
    at: Option<(u64, PrimPath)>,
    pub all: Arc<[Line]>,
}

impl Lines {
    pub fn look(&mut self, stage: &Stage, drawing: &PrimPath) {
        let revision = stage.revision();
        if let Some((known, of)) = &self.at
            && of == drawing
            && (*known == revision || !self.is_other(stage, *known))
        {
            self.at = Some((revision, drawing.clone()));
            return;
        }
        let mut all = Vec::new();
        let mut open = query::layers(stage, drawing);
        while let Some(path) = open.pop() {
            let Some(view) = stage.prim(&path) else {
                continue;
            };
            if view.value("visible") == Some(&Value::Bool(false)) {
                continue;
            }
            if view.value("guide") == Some(&Value::Bool(true)) {
                let to = place::in_drawing(stage, &path);
                let outline = shape::outline(&view).map(|o| to * place::bez_path(&o));
                all.extend(outline.map(|outline| Line { path, outline }));
            } else if !view.is_a(&PrimType::ART_PATH) {
                open.extend(query::artwork(stage, &path));
            }
        }
        self.all = all.into();
        self.at = Some((revision, drawing.clone()));
    }

    /// Whether what happened since `known` can be about a guide. (Of ten thousand objects not all
    /// are looked at while one of them is dragged.)
    fn is_other(&self, stage: &Stage, known: u64) -> bool {
        let is_guide = |path: &PrimPath| {
            let view = stage.prim(path);
            view.is_some_and(|v| v.value("guide") == Some(&Value::Bool(true)))
        };
        let lines = self.all.iter().map(|l| &l.path);
        let holds = stage.holds_since(known, |change| {
            let path = change.path();
            let about = match change {
                Change::AttrChanged { attr, .. } => attr == "guide" || attr == "visible",
                // (Of what is new it is asked below.)
                Change::PrimCreated { .. } => false,
                _ => true,
            };
            // (What a guide is in was moved.)
            about || is_guide(path) || lines.clone().any(|l| path.is_prefix_of(l))
        });
        !holds
    }

    /// The one at `at` that is not locked, nor on a layer that is.
    pub fn hit(&self, stage: &Stage, at: Point, reach: f64) -> Option<PrimPath> {
        let near = |line: &&Line| {
            let mut all = line.outline.segments();
            all.any(|s| s.nearest(at, 0.01).distance_sq <= reach * reach)
                && !pick::is_locked(stage, &line.path)
        };
        self.all.iter().find(near).map(|line| line.path.clone())
    }

    pub fn paint(&self, p: &Painter, screen: Screen, selection: &[PrimPath], color: Color32) {
        for line in self.all.iter() {
            let selected = selection.contains(&line.path);
            let color = if selected {
                Color32::from_rgb(79, 128, 255)
            } else {
                color
            };
            super::select::draw_outline(p, &line.outline, screen, Stroke::new(1.0, color));
        }
    }
}

/// A guide that is on its way out of a ruler: across, or down.
#[derive(Debug, Default)]
pub struct Pulled(Option<bool>);

impl Pulled {
    /// One frame of the pointer over the rulers, which are above and on the left of `area`.
    pub fn frame(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        area: egui::Rect,
        screen: Screen,
        state: &mut DrawState,
    ) {
        if !state.rulers {
            return;
        }
        let wide = rulers::WIDTH;
        let top = egui::Rect::from_min_max(pos2(area.left(), area.top() - wide), area.right_top());
        let left =
            egui::Rect::from_min_max(pos2(area.left() - wide, area.top()), area.left_bottom());
        for (across, bar) in [(true, top), (false, left)] {
            let id = ui.id().with(("ruler", across));
            let response = ui.interact(bar, id, Sense::drag());
            if response.drag_started() {
                self.0 = Some(across);
            }
            let Some(of) = self
                .0
                .filter(|_| response.dragged() || response.drag_stopped())
            else {
                continue;
            };
            let (at, turned) = ui.input(|i| (i.pointer.interact_pos(), i.modifiers.alt));
            let Some(at) = at else { continue };
            // (With Alt it lies the other way.)
            let across = of != turned;
            ui.ctx().set_cursor_icon(match across {
                true => CursorIcon::ResizeVertical,
                false => CursorIcon::ResizeHorizontal,
            });
            let p = ui.painter().with_clip_rect(area);
            let line = Stroke::new(1.0, CYAN);
            let to = screen.point_at(at);
            if response.dragged() {
                match across {
                    true => p.hline(area.x_range(), at.y, line),
                    false => p.vline(at.x, area.y_range(), line),
                };
            }
            if response.drag_stopped() {
                self.0 = None;
                // (Let go of on the ruler it is none.)
                if area.contains(at) {
                    add(cx, state, across, to);
                }
            }
        }
    }
}

fn add(cx: &mut PanelContext<'_>, state: &mut DrawState, across: bool, at: Point) {
    let Some(layer) = state.own_layer(cx.stage) else {
        return;
    };
    let ends = match across {
        true => [[-LONG, at.y], [LONG, at.y]],
        false => [[at.x, -LONG], [at.x, LONG]],
    };
    let name = bae_draw::commands::new_name("path");
    let params = json!({
        "within": layer,
        "prims": [name],
        "objects": [{
            "kind": "path",
            "outline": [{"anchors": ends}],
            "set": {"guide": Value::Bool(true)},
        }],
    });
    state.guide_lines.hidden = false;
    state.select_after(cx.stage, vec![name]);
    cx.invoke_with("art.create", params);
}

/// What the Guides menu does.
pub fn act(cx: &mut PanelContext<'_>, state: &mut DrawState, action: &str) {
    let selection = state.selection(cx.stage);
    let is_guide = |path: &PrimPath| {
        let view = cx.stage.prim(path);
        view.is_some_and(|v| v.value("guide") == Some(&Value::Bool(true)))
    };
    let (guides, others): (Vec<_>, Vec<_>) = selection.into_iter().partition(is_guide);
    match action {
        super::ids::GUIDES_SHOW => state.guide_lines.hidden = !state.guide_lines.hidden,
        super::ids::GUIDES_LOCK => state.guide_lines.locked = !state.guide_lines.locked,
        super::ids::GUIDES_MAKE => {
            // (Of paths only.)
            let mut paths = Vec::new();
            let mut open = others;
            while let Some(path) = open.pop() {
                let view = cx.stage.prim(&path);
                match view.is_some_and(|v| v.is_a(&PrimType::ART_PATH)) {
                    true => paths.push(path),
                    false => open.extend(query::artwork(cx.stage, &path)),
                }
            }
            if !paths.is_empty() {
                state.guide_lines.hidden = false;
                cx.invoke_with("art.update", json!({"objects": paths, "guide": true}));
            }
        }
        super::ids::GUIDES_RELEASE if !guides.is_empty() => {
            cx.invoke_with("art.update", json!({"objects": guides, "guide": false}));
        }
        super::ids::GUIDES_CLEAR => {
            if let Some(drawing) = state.drawing(cx.stage) {
                cx.invoke_with("art.clear_guides", json!({"drawing": drawing}));
            }
        }
        _ => {}
    }
}
