//! The reshape tool: a path is pulled where it is pressed, and the rest of it goes along the less
//! the further it is from there.
// Covers in part: `ai:tool/Adobe Reshape Tool`: the whole path and not only selected anchors, one point at a time, not measured in Illustrator

use bae_draw::units::Units;
use bae_draw::{pick, place, pull, shape};
use bae_model::outline::Contour;
use bae_model::{PrimPath, PrimType, Stage};
use bae_ui::PanelContext;
use bae_ui_panels::table::Step;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::{Affine, Point};
use egui::{Color32, CursorIcon, Key, Painter, Pos2, Stroke, StrokeKind, Ui, vec2};
use serde_json::json;

use crate::paint::{Does, Shows};
use crate::state::DrawState;

/// Points of the screen: how near something is hit, how far the pointer goes before it drags.
const NEAR: f64 = 6.0;
const FAR: f32 = 2.0;

#[derive(Debug)]
struct Held {
    path: PrimPath,
    to: Affine,
    contour: usize,
    /// With the point that is held.
    was: Contour,
    anchor: usize,
    from: Point,
    at: Pos2,
    moved: bool,
}

#[derive(Debug, Default)]
pub struct Pull {
    held: Option<Held>,
    shows: Shows,
}

impl Held {
    /// The point of the paths that is nearest to `at`, if it is near.
    fn find(stage: &Stage, paths: &[PrimPath], at: Point, zoom: f64) -> Option<(Self, f64)> {
        let mut best: Option<(Held, f64)> = None;
        for path in paths {
            let view = stage.prim(path).filter(|v| v.is_a(&PrimType::ART_PATH));
            let Some(outline) = view.and_then(|v| shape::outline(&v)) else {
                continue;
            };
            let to = place::in_drawing(stage, path);
            let larger = to.determinant().abs().sqrt();
            if larger == 0.0 {
                continue;
            }
            let near = NEAR / (zoom * larger);
            for (contour, was) in outline.contours.iter().enumerate() {
                let own = to.inverse() * at;
                let Some((was, anchor, far)) = pull::hold(was, own, near) else {
                    continue;
                };
                if far > near || best.as_ref().is_some_and(|(_, b)| *b <= far * larger) {
                    continue;
                }
                let held = Held {
                    path: path.clone(),
                    to,
                    contour,
                    was,
                    anchor,
                    from: at,
                    at: Pos2::ZERO,
                    moved: false,
                };
                best = Some((held, far * larger));
            }
        }
        best
    }

    /// The path where the pointer is at `at`.
    fn command(&self, stage: &Stage, at: Point) -> Option<Does> {
        let back = self.to.inverse();
        let by = back * at - back * self.from;
        let now = pull::pulled(&self.was, self.anchor, by);
        let mut outline = shape::outline(&stage.prim(&self.path)?)?;
        *outline.contours.get_mut(self.contour)? = now;
        let params = json!({"path": self.path, "outline": outline});
        Some(("art.set_path", params))
    }
}

impl Pull {
    pub fn is_busy(&self) -> bool {
        self.held.is_some()
    }

    pub fn stop(&mut self, cx: &mut PanelContext<'_>) {
        if self.held.take().is_some() {
            self.shows.run(cx, Vec::new(), Step::Back);
        }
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
            return self.stop(cx);
        }
        let Some(at) = at else { return };
        let point = screen.point_at(at);
        let Some(held) = &mut self.held else {
            if !response.contains_pointer() {
                return;
            }
            let mut paths = state.selection(cx.stage);
            let mut found = Held::find(cx.stage, &paths, point, screen.zoom);
            if found.is_none() && pressed {
                // (What is not selected is selected first, and pulled at once.)
                paths = pick::leaf(units, cx.stage, point, NEAR / screen.zoom)
                    .into_iter()
                    .collect();
                found = Held::find(cx.stage, &paths, point, screen.zoom);
                state.select(paths);
            }
            let Some((held, _)) = found else { return };
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
            if pressed {
                self.held = Some(Held { at, ..held });
            }
            return;
        };
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        held.moved |= (at - held.at).length() > FAR;
        if held.moved
            && let Some(does) = held.command(cx.stage, point)
        {
            let step = if down { Step::Going } else { Step::Done };
            self.shows.run(cx, vec![does], step);
        }
        if !down {
            self.held = None;
        }
    }

    /// The point that is held.
    pub fn paint(&self, p: &Painter, screen: Screen, pointer: Option<Pos2>) {
        let Some((held, at)) = self.held.as_ref().zip(pointer) else {
            return;
        };
        let color = Color32::from_rgb(79, 128, 255);
        let own = held.was.anchors[held.anchor].at;
        let from = held.to * place::point(own);
        let at = match held.moved {
            true => screen.place_of(from + (screen.point_at(at) - held.from)),
            false => screen.place_of(from),
        };
        let square = egui::Rect::from_center_size(at, vec2(7.0, 7.0));
        p.rect(
            square,
            0.0,
            color,
            Stroke::new(1.0, Color32::WHITE),
            StrokeKind::Middle,
        );
    }
}
