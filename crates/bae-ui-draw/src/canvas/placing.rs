//! What the pointer has after File ▸ Place, pictures and artwork: a click puts the first one down as
//! large as its file says, a drag as large as the frame that is drawn; Escape lets it go. Those that
//! are let go of over the window are put there.

use std::path::PathBuf;

use bae_interop_ai::place::Found;
use bae_ui::PanelContext;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::{Point, Rect};
use egui::{Align2, Color32, CursorIcon, FontId, Key, Stroke, StrokeKind, Ui, vec2};
use serde_json::json;

use crate::state::DrawState;

const COLOR: Color32 = Color32::from_rgb(79, 128, 255);
/// Points the pointer goes before it draws a frame.
const FAR: f32 = 3.0;

/// A file that is to be placed.
#[derive(Clone, Debug)]
pub struct Loaded {
    pub file: PathBuf,
    /// Width and height in points.
    size: [f64; 2],
    what: What,
}

#[derive(Clone, Debug)]
enum What {
    /// Its pixels.
    Picture([u32; 2]),
    /// The number of what was read ahead, and the files of the pictures in it.
    Art(u64, Vec<Option<PathBuf>>),
}

impl Loaded {
    pub fn picture(file: PathBuf, found: Found) -> Self {
        Self {
            file,
            size: found.points(),
            what: What::Picture(found.size),
        }
    }

    pub fn art(file: PathBuf, size: [f64; 2], read: u64, pictures: Vec<Option<PathBuf>>) -> Self {
        Self {
            file,
            size,
            what: What::Art(read, pictures),
        }
    }

    /// Nobody places it.
    fn forget(self) {
        if let What::Art(read, _) = self.what {
            bae_interop_ai::forget_ahead(read);
        }
    }
}

#[derive(Debug, Default)]
pub struct Placing {
    from: Option<Point>,
}

/// The frame a drag from `from` to `to` draws, with the sides of the picture as `size` has them:
/// as large as the longer way of the pointer makes it.
fn framed(from: Point, to: Point, [wide, high]: [f64; 2]) -> Rect {
    let by = to - from;
    let larger = (by.x.abs() / wide).max(by.y.abs() / high);
    let side = |way: f64, long: f64| if way < 0.0 { -long } else { long } * larger;
    let to = Point::new(from.x + side(by.x, wide), from.y + side(by.y, high));
    Rect::from_points(from, to)
}

/// Puts `files` down, each in its frame, the last on top; they are selected then.
fn put(cx: &mut PanelContext<'_>, state: &mut DrawState, files: Vec<(Loaded, Rect)>) {
    let Some(layer) = state.layer(cx.stage) else {
        return;
    };
    let mut pictures = Vec::new();
    let mut all = Vec::new();
    for (loaded, area) in files.into_iter().rev() {
        let mut one = json!({
            "file": loaded.file,
            "at": [area.x0, area.y0],
            "size": [area.width(), area.height()],
        });
        match loaded.what {
            What::Picture(pixels) => {
                one["pixels"] = json!(pixels);
                pictures.push(one);
            }
            What::Art(read, files) => {
                one["within"] = json!(layer);
                one["read"] = json!(read);
                one["pictures"] = json!(files);
                all.push(("art.place_artwork", one));
            }
        }
    }
    if !pictures.is_empty() {
        let pictures = json!({"within": layer, "pictures": pictures});
        all.push(("art.place", pictures));
    }
    state.select(Vec::new());
    state.select_new_after(cx.stage);
    crate::edits::as_one(cx, all);
}

/// Those that were let go of at `at`: their middles are there, each a little further.
pub fn drop_at(cx: &mut PanelContext<'_>, state: &mut DrawState, at: Point, pictures: Vec<Loaded>) {
    let all = pictures.into_iter().enumerate().map(|(i, loaded)| {
        let size = loaded.size;
        let at = at + bae_vector::kurbo::Vec2::new(12.0, 12.0) * i as f64;
        (loaded, Rect::from_center_size(at, (size[0], size[1])))
    });
    let all = all.collect();
    put(cx, state, all);
}

impl Placing {
    /// One frame of the pointer. `false`: it has no picture.
    pub fn pointer(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        response: &egui::Response,
        screen: Screen,
        state: &mut DrawState,
        free: bool,
    ) -> bool {
        let Some(first) = state.placing.first() else {
            self.from = None;
            return false;
        };
        let (pressed, down, at, escape) = ui.input(|i| {
            let p = &i.pointer;
            (
                p.primary_pressed(),
                p.primary_down(),
                p.latest_pos(),
                i.key_pressed(Key::Escape),
            )
        });
        if escape {
            // (While a frame is drawn only that is given up.)
            if self.from.take().is_none() {
                state.placing.remove(0).forget();
            }
            return true;
        }
        let Some(at) = at else { return true };
        let size = first.size;
        let to = screen.point_at(at);
        if pressed && free && response.contains_pointer() {
            self.from = Some(to);
        }
        let frame = self.from.map(|from| {
            let far = (screen.place_of(from) - at).length() > FAR;
            match far {
                true => framed(from, to, size),
                false => Rect::from_origin_size(from, (size[0], size[1])),
            }
        });
        let p = ui.painter().with_clip_rect(response.rect);
        if let Some(frame) = frame {
            let [a, b] = [frame.origin(), Point::new(frame.x1, frame.y1)];
            let on_screen = egui::Rect::from_two_pos(screen.place_of(a), screen.place_of(b));
            let line = Stroke::new(1.0, COLOR);
            p.rect_stroke(on_screen, 0.0, line, StrokeKind::Middle);
        } else if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            let name = first.file.file_name().unwrap_or_default().to_string_lossy();
            let text = match state.placing.len() {
                1 => name.into_owned(),
                n => format!("{name}  1/{n}"),
            };
            let font = FontId::proportional(11.0);
            let text = p.layout_no_wrap(text, font, Color32::WHITE);
            let area = Align2::LEFT_TOP.anchor_size(at + vec2(14.0, 14.0), text.size());
            p.rect_filled(
                area.expand2(vec2(5.0, 3.0)),
                3.0,
                Color32::from_black_alpha(200),
            );
            p.galley(area.min, text, Color32::WHITE);
        }
        if !down && let Some(frame) = frame {
            self.from = None;
            let first = state.placing.remove(0);
            put(cx, state, vec![(first, frame)]);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_keeps_the_sides_of_the_picture() {
        let from = Point::new(10.0, 10.0);
        let is = framed(from, Point::new(50.0, 15.0), [200.0, 100.0]);
        assert_eq!(is, Rect::new(10.0, 10.0, 50.0, 30.0));
        // The other way, by the longer one.
        let is = framed(from, Point::new(0.0, -40.0), [200.0, 100.0]);
        assert_eq!(is, Rect::new(-90.0, -40.0, 10.0, 10.0));
    }
}
