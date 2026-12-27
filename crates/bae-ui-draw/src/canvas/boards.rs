//! The artboard tool: a click chooses an artboard, a drag moves it with what is on it, its handles
//! change its size, and beside all of them a drag makes a new one.
// Covers in part: `ai:tool/Adobe Crop Tool`: one at a time, no copy with Alt, nothing snaps, artwork always goes along, not compared with Illustrator in a window yet

use bae_draw::query::{self, ArtboardInfo};
use bae_model::{PREVIEW, PrimPath, Stage};
use bae_ui::PanelContext;
use bae_ui::action::ids::REVERT_PREVIEW;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::{Point, Rect, Vec2};
use egui::{Color32, CursorIcon, Key, Pos2, Stroke, StrokeKind, Ui, vec2};
use serde_json::{Value as Json, json};

use super::select::{HANDLE, HANDLES, NEAR, along};
use crate::state::DrawState;

const FAR: f32 = 3.0;

#[derive(Clone, Debug, PartialEq)]
enum Doing {
    Move(ArtboardInfo),
    Size(ArtboardInfo, [f64; 2]),
    New(PrimPath),
}

#[derive(Debug, Default)]
pub struct Boards {
    doing: Option<(Point, bool, Doing)>,
    shown: Option<Json>,
}

fn area(board: &ArtboardInfo) -> Rect {
    let ([x, y], [w, h]) = (board.origin, board.size);
    Rect::new(x, y, x + w, y + h)
}

fn corner(area: Rect, [x, y]: [f64; 2]) -> Point {
    Point::new(area.x0 + area.width() * x, area.y0 + area.height() * y)
}

impl Boards {
    pub fn is_busy(&self) -> bool {
        self.doing.is_some()
    }

    /// Nothing comes of what is being done.
    pub fn stop(&mut self, cx: &mut PanelContext<'_>) {
        if self.shown.take().is_some() {
            cx.invoke(REVERT_PREVIEW);
        }
        self.doing = None;
    }

    /// One frame of the pointer over the canvas.
    pub fn pointer(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        response: &egui::Response,
        screen: Screen,
        state: &mut DrawState,
    ) {
        let (pressed, down, at, keys, escape) = ui.input(|i| {
            let p = &i.pointer;
            let escape = i.key_pressed(Key::Escape);
            (
                p.primary_pressed(),
                p.primary_down(),
                p.interact_pos(),
                i.modifiers,
                escape,
            )
        });
        let Some(at) = at else { return };
        let to = screen.point_at(at);
        let Some((from, moved, doing)) = self.doing.clone() else {
            let Some(drawing) = state.drawing(cx.stage) else {
                return;
            };
            let next = self.press(cx.stage, state, &drawing, screen, at);
            if response.hovered() {
                ui.ctx().set_cursor_icon(match next {
                    Doing::Move(_) => CursorIcon::Move,
                    Doing::Size(_, [x, y]) if x == 0.5 || y == 0.5 => match x == 0.5 {
                        true => CursorIcon::ResizeVertical,
                        false => CursorIcon::ResizeHorizontal,
                    },
                    Doing::Size(_, [x, y]) if x == y => CursorIcon::ResizeNwSe,
                    Doing::Size(..) => CursorIcon::ResizeNeSw,
                    Doing::New(_) => CursorIcon::Crosshair,
                });
            }
            if pressed && response.contains_pointer() {
                if let Doing::Move(board) | Doing::Size(board, _) = &next {
                    state.choose_board(board.path.clone());
                }
                self.doing = Some((to, false, next));
            }
            return;
        };
        if escape {
            return self.stop(cx);
        }
        let moved = moved || (screen.place_of(from) - at).length() > FAR;
        self.doing = down.then_some((from, moved, doing.clone()));
        if !moved {
            return;
        }
        let (command, params) = asked(&doing, from, to, keys.shift, keys.alt);
        // (A new one is only a frame until it is let go of.)
        let shows = !matches!(doing, Doing::New(_));
        if down && (!shows || self.shown.as_ref() == Some(&params)) {
            return;
        }
        if self.shown.take().is_some() {
            cx.invoke(REVERT_PREVIEW);
        }
        let mut does = params.clone();
        if down {
            does[PREVIEW] = true.into();
            self.shown = Some(params);
        }
        cx.invoke_with(command, does);
    }

    fn press(
        &self,
        stage: &Stage,
        state: &mut DrawState,
        drawing: &PrimPath,
        screen: Screen,
        at: Pos2,
    ) -> Doing {
        let info = |path: &PrimPath| query::artboard_info(stage, path);
        if let Some(board) = state.board(stage).as_ref().and_then(info) {
            let near = |h: &[f64; 2]| {
                let handle = screen.place_of(corner(area(&board), *h));
                (handle - at).length() <= NEAR + HANDLE / 2.0
            };
            if let Some(handle) = HANDLES.into_iter().find(near) {
                return Doing::Size(board, handle);
            }
        }
        let boards = query::artboards(stage, drawing);
        let mut boards = boards.iter().rev().filter_map(info);
        let to = screen.point_at(at);
        match boards.find(|b| area(b).contains(to)) {
            Some(board) => Doing::Move(board),
            None => Doing::New(drawing.clone()),
        }
    }

    /// Frames around the artboards with their names, and handles at the chosen one.
    pub fn paint(
        &self,
        p: &egui::Painter,
        stage: &Stage,
        screen: Screen,
        state: &mut DrawState,
        pointer: Option<Pos2>,
    ) {
        let Some(drawing) = state.drawing(stage) else {
            return;
        };
        let chosen = state.board(stage);
        let color = Color32::from_rgb(79, 128, 255);
        for (i, path) in query::artboards(stage, &drawing).iter().enumerate() {
            let Some(board) = query::artboard_info(stage, path) else {
                continue;
            };
            let area = area(&board);
            let place = |h: [f64; 2]| screen.place_of(corner(area, h));
            let is_chosen = chosen.as_ref() == Some(path);
            let line = match is_chosen {
                true => Stroke::new(1.0, color),
                false => Stroke::new(1.0, Color32::BLACK),
            };
            let frame = egui::Rect::from_min_max(place([0.0; 2]), place([1.0; 2]));
            p.rect_stroke(frame, 0.0, line, StrokeKind::Middle);
            let name = format!("{:02} - {}", i + 1, board.name);
            let font = egui::FontId::proportional(11.0);
            let above = frame.left_top() - vec2(0.0, 3.0);
            p.text(above, egui::Align2::LEFT_BOTTOM, name, font, Color32::WHITE);
            for handle in HANDLES.into_iter().filter(|_| is_chosen) {
                let square = egui::Rect::from_center_size(place(handle), vec2(HANDLE, HANDLE));
                p.rect(square, 0.0, Color32::WHITE, line, StrokeKind::Middle);
            }
        }
        if let (Some((from, true, Doing::New(_))), Some(to)) = (&self.doing, pointer) {
            let frame = egui::Rect::from_two_pos(screen.place_of(*from), to);
            p.rect_stroke(frame, 0.0, Stroke::new(1.0, color), StrokeKind::Middle);
        }
    }
}

/// The command for a drag from `from` to `to`.
fn asked(doing: &Doing, from: Point, to: Point, shift: bool, alt: bool) -> (&'static str, Json) {
    match doing {
        Doing::Move(board) => {
            let mut by = to - from;
            if shift {
                by = along(by, 45.0);
            }
            let [x, y] = board.origin;
            let at = Point::new(x, y) + by;
            let params = json!({"artboard": board.path, "origin": [at.x, at.y]});
            ("artboard.update", params)
        }
        Doing::Size(board, handle) => {
            let area = resized(area(board), *handle, to, shift, alt);
            let params = json!({
                "artboard": board.path,
                "origin": [area.x0, area.y0],
                "size": [area.width(), area.height()],
                "with_artwork": false,
            });
            ("artboard.update", params)
        }
        Doing::New(drawing) => {
            let mut by = to - from;
            if shift {
                let side = by.x.abs().max(by.y.abs());
                by = Vec2::new(side.copysign(by.x), side.copysign(by.y));
            }
            let area = match alt {
                true => Rect::from_points(from - by, from + by),
                false => Rect::from_points(from, from + by),
            };
            let size = [area.width(), area.height()].map(|v| v.max(1.0));
            let origin = [area.x0, area.y0];
            (
                "artboard.create",
                json!({"drawing": drawing, "origin": origin, "size": size}),
            )
        }
    }
}

/// `was` with its `handle` at `to`; with Shift as wide to its height as before, with Alt about its
/// middle.
fn resized(was: Rect, handle: [f64; 2], to: Point, shift: bool, alt: bool) -> Rect {
    let fixed = match alt {
        true => was.center(),
        false => corner(was, handle.map(|v| 1.0 - v)),
    };
    let half = if alt { 2.0 } else { 1.0 };
    let mut size = [was.width(), was.height()];
    let far = [(to.x - fixed.x).abs(), (to.y - fixed.y).abs()];
    for k in 0..2 {
        if handle[k] != 0.5 {
            size[k] = (far[k] * half).max(1.0);
        }
    }
    if shift {
        let ratios = [size[0] / was.width(), size[1] / was.height()];
        let ratio = match handle.map(|v| v != 0.5) {
            [true, false] => ratios[0],
            [false, true] => ratios[1],
            _ => ratios[0].max(ratios[1]),
        };
        size = [was.width() * ratio, was.height() * ratio];
    }
    // From the side that stays, or about the middle.
    let start = |k: usize, fixed: f64, to: f64| match handle[k] {
        _ if alt => fixed - size[k] / 2.0,
        0.5 => fixed - size[k] / 2.0,
        _ if to < fixed => fixed - size[k],
        _ => fixed,
    };
    let at = Point::new(start(0, fixed.x, to.x), start(1, fixed.y, to.y));
    Rect::from_origin_size(at, (size[0], size[1]))
}
