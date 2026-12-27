//! The Shape Builder: the pieces of what is selected that the pointer goes over become one, with Alt
//! they go away.
// Covers in part: `ai:tool/Adobe Shape Builder Tool`: no gaps, no straight line and no frame with Shift, strokes are not split, its options are missing, not compared with Illustrator in a window yet

use bae_draw::commands;
use bae_model::{PrimPath, Stage};
use bae_ui::PanelContext;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::{BezPath, Point, Shape as _};
use egui::{Color32, CursorIcon, Key, Painter, Stroke, Ui, pos2};
use serde_json::json;

use crate::state::DrawState;

/// Of more objects than this the pieces are not looked for.
const MOST: usize = 200;
/// Points of the screen between the places that are looked at on the way.
const STEP: f64 = 3.0;

#[derive(Debug, Default)]
pub struct Builder {
    /// The pieces of what is selected, at which revision.
    faces: Vec<BezPath>,
    of: Option<(u64, Vec<PrimPath>)>,
    /// Where the pointer went since the button is down.
    way: Vec<Point>,
    /// The pieces it went over, each with a point in it.
    chosen: Vec<(usize, Point)>,
}

impl Builder {
    pub fn is_busy(&self) -> bool {
        !self.way.is_empty()
    }

    pub fn stop(&mut self) {
        self.way.clear();
        self.chosen.clear();
    }

    fn look(&mut self, stage: &Stage, state: &mut DrawState) {
        let of = Some((stage.revision(), state.selection(stage)));
        if self.of == of {
            return;
        }
        let selection = of.as_ref().map_or(&[][..], |(_, s)| s);
        self.faces = match selection.len() <= MOST {
            true => commands::faces(stage, selection),
            false => Vec::new(),
        };
        self.of = of;
        self.stop();
    }

    fn at(&self, at: Point) -> Option<usize> {
        self.faces.iter().position(|face| face.winding(at) != 0)
    }

    /// The pointer goes on to `to`.
    fn goes(&mut self, to: Point, zoom: f64) {
        let from = self.way.last().copied().unwrap_or(to);
        let steps = ((from.distance(to) * zoom / STEP).ceil() as usize).clamp(1, 1000);
        for i in 1..=steps {
            let at = from.lerp(to, i as f64 / steps as f64);
            if let Some(face) = self.at(at)
                && !self.chosen.iter().any(|(f, _)| *f == face)
            {
                self.chosen.push((face, at));
            }
        }
        self.way.push(to);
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
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        self.look(cx.stage, state);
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
        if escape {
            return self.stop();
        }
        let Some(at) = at else { return };
        let to = screen.point_at(at);
        let p = ui.painter().with_clip_rect(response.rect);
        if !self.is_busy() {
            if response.contains_pointer() {
                if let Some(face) = self.at(to) {
                    shade(&p, &self.faces[face], screen, keys.alt);
                }
                if pressed {
                    self.goes(to, screen.zoom);
                }
            }
            return;
        }
        self.goes(to, screen.zoom);
        if down {
            for (face, _) in &self.chosen {
                shade(&p, &self.faces[*face], screen, keys.alt);
            }
            let way = self.way.iter().map(|p| screen.place_of(*p)).collect();
            p.add(egui::Shape::line(way, Stroke::new(1.5, RED)));
            return;
        }
        let points: Vec<[f64; 2]> = self.chosen.iter().map(|(_, at)| [at.x, at.y]).collect();
        self.stop();
        let Some((_, objects)) = self.of.clone().filter(|_| !points.is_empty()) else {
            return;
        };
        // The colors that are in the Tools now; the stroke is that of the artwork.
        let fill = state.paint.iter();
        let fill = fill
            .filter(|(attr, _)| ["fill:kind", "fill:color", "fill:ink"].contains(&attr.as_str()));
        let is_color = |v: &bae_model::Value| v.as_str() == Some("color");
        let set: std::collections::BTreeMap<_, _> =
            match state.paint.get("fill:kind").is_some_and(is_color) {
                true => fill.map(|(a, v)| (a.clone(), v.clone())).collect(),
                false => Default::default(),
            };
        let name = commands::new_name("path");
        let mut names = vec![name.clone()];
        names.extend(objects.iter().map(|o| o.name().to_owned()));
        state.select_after(cx.stage, names);
        let params = json!({
            "objects": objects,
            "points": points,
            "remove": keys.alt,
            "set": set,
            "prim": name,
        });
        cx.invoke_with("art.build_shape", params);
    }
}

const RED: Color32 = Color32::from_rgb(230, 60, 60);

/// A piece under the pointer: lines over it and around it.
fn shade(p: &Painter, face: &BezPath, screen: Screen, goes: bool) {
    let color = if goes { RED } else { Color32::from_gray(120) };
    super::select::draw_outline(p, face, screen, Stroke::new(2.0, RED));
    // On the screen, each side of it.
    let mut sides: Vec<[egui::Pos2; 2]> = Vec::new();
    let (mut first, mut last) = (None, None);
    bae_vector::kurbo::flatten(face, 0.5 / screen.zoom, |el| {
        use bae_vector::kurbo::PathEl;
        let next = match el {
            PathEl::MoveTo(at) => {
                first = Some(screen.place_of(at));
                last = first;
                return;
            }
            PathEl::LineTo(at) => Some(screen.place_of(at)),
            PathEl::ClosePath => first,
            _ => return,
        };
        sides.extend(last.zip(next).map(|(a, b)| [a, b]));
        last = next;
    });
    let seen = p.clip_rect();
    let high = sides.iter().flatten().map(|p| p.y);
    let (low, high) = high.fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)));
    let mut y = (low.max(seen.top()) / 4.0).ceil() * 4.0;
    while y < high.min(seen.bottom()) {
        // (Where a line across goes in and out of it.)
        let mut at: Vec<f32> = sides
            .iter()
            .filter(|[a, b]| (a.y <= y) != (b.y <= y))
            .map(|[a, b]| a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x))
            .collect();
        at.sort_by(f32::total_cmp);
        for pair in at.as_chunks::<2>().0 {
            let line = [pos2(pair[0], y), pos2(pair[1], y)];
            p.line_segment(line, Stroke::new(1.0, color));
        }
        y += 4.0;
    }
}
