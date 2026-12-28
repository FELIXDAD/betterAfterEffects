//! How the drawing is looked at, as the View menu has it: outlines alone, without what shows the
//! selection, over a checkerboard, with a grid.
// Covers in part: `ai:menu/preview`: layers have no outline mode of their own yet, not compared with Illustrator in a window yet
// Covers in part: `ai:menu/edge`, `ai:menu/AI Bounding Box Toggle`, `ai:menu/TransparencyGrid Menu Item`, `ai:menu/Gradient Feedback`: not compared with Illustrator in a window yet
// Covers in part: `ai:menu/artboard`: all of the canvas is white then, not compared with Illustrator in a window yet
// Covers in part: `ai:menu/#396`: not compared with Illustrator in a window yet
// Covers in part: `ai:menu/showgrid`, `ai:menu/snapgrid`: not compared with Illustrator in a window yet
// Covers in part: `ai:menu/raster`: smoothed as the canvas is, not compared with Illustrator in a window yet
// Covers in part: `ai:menu/#353`: what is drawn, dragged and scaled, not compared with Illustrator in a window yet

use bae_draw::query;
use bae_model::{PrimPath, Stage};
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::Point;
use egui::{Color32, Painter, Rect, Stroke, TextureHandle, TextureOptions, pos2};

use super::ids;
use crate::prefs::Prefs;
use crate::state::DrawState;

/// Points of the screen lines are apart at least: closer ones are not seen.
const APART: f64 = 4.0;
/// Points of the screen a square of the checkerboard is wide.
const CHECK: f32 = 8.0;

/// What is another than usual.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Viewing {
    pub outline: bool,
    pub no_edges: bool,
    pub no_box: bool,
    pub no_boards: bool,
    pub no_annotator: bool,
    pub no_corners: bool,
    /// Nothing is seen beside the artboards.
    pub trim: bool,
    pub checks: bool,
    pub grid: bool,
    /// Pixels as an exported picture would have them, one a point.
    pub pixels: bool,
    /// Where gaps of live paint groups are closed.
    pub paint_gaps: bool,
}

/// What a menu item turns on and off. `None`: it is another's.
fn switch<'s>(state: &'s mut DrawState, action: &str) -> Option<&'s mut bool> {
    let (viewing, guides) = (&mut state.viewing, &mut state.guides);
    Some(match action {
        ids::OUTLINE => &mut viewing.outline,
        ids::EDGES => &mut viewing.no_edges,
        ids::BOUNDING_BOX => &mut viewing.no_box,
        ids::SHOW_ARTBOARDS => &mut viewing.no_boards,
        ids::GRADIENT_ANNOTATOR => &mut viewing.no_annotator,
        ids::CORNERS => &mut viewing.no_corners,
        ids::TRIM => &mut viewing.trim,
        ids::TRANSPARENCY_GRID => &mut viewing.checks,
        ids::GRID_SHOW => &mut viewing.grid,
        ids::PIXEL_PREVIEW => &mut viewing.pixels,
        ids::PAINT_GAPS => &mut viewing.paint_gaps,
        ids::GRID_SNAP => &mut guides.grid,
        ids::PIXEL_SNAP => &mut guides.pixels,
        _ => return None,
    })
}

/// Whether `action` was one of these.
pub fn act(state: &mut DrawState, action: &str) -> bool {
    let on = switch(state, action);
    let known = on.is_some();
    if let Some(on) = on {
        *on = !*on;
    }
    known
}

/// Where the grid of the drawing begins: at the corner of its first artboard.
pub fn zero(stage: &Stage, drawing: &PrimPath) -> [f64; 2] {
    let first = query::artboards(stage, drawing).into_iter().next();
    let first = first.and_then(|b| query::artboard_info(stage, &b));
    first.map_or([0.0; 2], |b| b.origin)
}

/// The lines of the grid on the canvas.
pub fn paint_grid(p: &Painter, screen: Screen, zero: [f64; 2], prefs: &Prefs) {
    let area = p.clip_rect();
    let (from, to) = (screen.point_at(area.min), screen.point_at(area.max));
    let (whole, parts) = (prefs.grid_every, prefs.grid_parts.round().max(1.0));
    let part = whole / parts;
    let fine = part * screen.zoom >= APART;
    let every = if fine { part } else { whole };
    if every * screen.zoom < APART {
        return;
    }
    let [r, g, b] = prefs.grid_color;
    let [strong, weak] = [150, 70].map(|a| Color32::from_rgba_unmultiplied(r, g, b, a));
    let snap = |v: f32| p.round_to_pixel_center(v);
    for (k, [from, to]) in [[from.x, to.x], [from.y, to.y]].into_iter().enumerate() {
        let first = ((from - zero[k]) / every).ceil() as i64;
        let last = ((to - zero[k]) / every).floor() as i64;
        for i in first..=last {
            let whole = !fine || i.rem_euclid(parts as i64) == 0;
            let line = Stroke::new(1.0, if whole { strong } else { weak });
            let at = zero[k] + i as f64 * every;
            let at = screen.place_of(match k {
                0 => Point::new(at, zero[1]),
                _ => Point::new(zero[0], at),
            });
            match k {
                0 => p.vline(snap(at.x), area.y_range(), line),
                _ => p.hline(area.x_range(), snap(at.y), line),
            };
        }
    }
}

/// What of `area` none of `pages` covers.
pub fn beside(area: Rect, pages: &[Rect]) -> Vec<Rect> {
    let pages: Vec<Rect> = pages
        .iter()
        .map(|page| page.intersect(area))
        .filter(|page| page.is_positive())
        .collect();
    let mut across: Vec<f32> = pages.iter().flat_map(|p| [p.min.y, p.max.y]).collect();
    across.extend([area.min.y, area.max.y]);
    across.sort_by(f32::total_cmp);
    across.dedup();
    let mut out = Vec::new();
    // From one edge down to the next the pages are the same.
    for ends in across.windows(2) {
        let middle = (ends[0] + ends[1]) / 2.0;
        let mut here: Vec<Rect> = pages
            .iter()
            .filter(|p| p.min.y < middle && middle < p.max.y)
            .copied()
            .collect();
        here.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
        let mut left = area.min.x;
        let mut put = |from: f32, to: f32| {
            if to > from {
                out.push(Rect::from_min_max(pos2(from, ends[0]), pos2(to, ends[1])));
            }
        };
        for page in here {
            put(left, page.min.x);
            left = left.max(page.max.x);
        }
        put(left, area.max.x);
    }
    out
}

/// The nearest line of the grid to `v`, along `x` (0) or `y` (1); `part`: from one to the next.
pub fn nearest(v: f64, zero: f64, part: f64) -> f64 {
    zero + ((v - zero) / part).round() * part
}

/// The checkerboard behind what can be seen through.
#[derive(Default)]
pub struct Checks(Option<TextureHandle>);

impl Checks {
    pub fn paint(&mut self, p: &Painter, area: Rect) {
        let texture = self.0.get_or_insert_with(|| {
            let (a, b) = (Color32::WHITE, Color32::from_gray(204));
            let squares = egui::ColorImage::new([2, 2], vec![a, b, b, a]);
            let how = TextureOptions::NEAREST_REPEAT;
            p.ctx().load_texture("bae.draw.checks", squares, how)
        });
        let seen = area.intersect(p.clip_rect());
        if !seen.is_positive() {
            return;
        }
        let uv = |at: egui::Pos2| (at - area.min) / (2.0 * CHECK);
        let (from, to) = (uv(seen.min), uv(seen.max));
        let uv = Rect::from_min_max(pos2(from.x, from.y), pos2(to.x, to.y));
        p.image(texture.id(), seen, uv, Color32::WHITE);
    }
}

/// A canvas without artboards, or of outlines, is white all over.
pub fn is_white(viewing: Viewing) -> bool {
    viewing.outline || viewing.no_boards
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_goes_back_and_forth() {
        let mut state = DrawState::default();
        for id in super::super::ids::VIEWING {
            assert!(act(&mut state, id), "{id}");
        }
        let all = state.viewing;
        assert!(all.outline && all.no_edges && all.no_box && all.no_boards && all.grid);
        assert!(all.checks && all.no_annotator && state.guides.grid && state.guides.pixels);
        for id in super::super::ids::VIEWING {
            act(&mut state, id);
        }
        assert_eq!(state.viewing, Viewing::default());
        assert!(!act(&mut state, ids::ZOOM_IN));
        assert_eq!(nearest(13.0, 0.0, 9.0), 9.0);
        assert_eq!(nearest(14.0, 1.0, 9.0), 10.0);
    }

    #[test]
    fn what_is_beside_the_pages() {
        let area = Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 50.0));
        assert_eq!(beside(area, &[]), [area]);
        let one = Rect::from_min_max(pos2(10.0, 10.0), pos2(40.0, 40.0));
        let other = Rect::from_min_max(pos2(60.0, -10.0), pos2(90.0, 20.0));
        let all = beside(area, &[one, other]);
        let size = |r: &Rect| r.width() * r.height();
        let sum: f32 = all.iter().map(size).sum();
        assert_eq!(sum, 5000.0 - 900.0 - 600.0);
        assert!(all.iter().all(|r| !r.intersects(one.shrink(1.0))));
        assert!(all.iter().all(|r| !r.intersects(other.shrink(1.0))));
    }
}
