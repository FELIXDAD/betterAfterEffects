//! AE 26.2's Channel Range control of Hue/Saturation in Effect Controls:
//! the input hue bar, the output bar under it (each hue as the effect turns
//! it), and in a colour range (Reds … Magentas) its four points between the
//! bars: the outer feather ends (triangles) and the inner range (bars).
//! Measured in AE 26.2 at 100 %:
//!
//! - Both bars are 256 pt wide from 47 pt in, hue 180° at both ends (red in
//!   the middle), 1.41° a pixel; they are not re-centred on the range.
//! - A handle follows the pointer a pixel at a time; an inner one stops at
//!   the other inner one, the points keep their order around the circle.

use bae_effects::HueSaturationRange;
use bae_model::Value;
use bae_ui::theme::color;
use bae_ui::{Accessible as _, tr};
use egui::{Color32, Id, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

use crate::common::Edit;

/// From the panel's left edge to the bars.
const INSET: f32 = 47.0;
/// Height under the Channel Range row.
const AREA_H: f32 = 46.0;
const TOP_BAR: f32 = 7.0;
const BAR_H: f32 = 11.0;
const HANDLES: f32 = 19.0;
const BOTTOM_BAR: f32 = 31.0;
/// Degrees per pixel (a full turn over 255 pt).
const DEG_PER_PX: f64 = 360.0 / 255.0;

/// The hue at bar column `x` (0–255): 180° at both ends.
fn hue_at(x: f64) -> f64 {
    (180.0 + x * DEG_PER_PX).rem_euclid(360.0)
}

/// The bar column of hue `deg`.
fn column(deg: f64) -> f64 {
    (deg - 180.0).rem_euclid(360.0) / DEG_PER_PX
}

/// Fully saturated `hue` (degrees) with saturation `s` and value `v` (0–1).
fn hsv(hue: f64, s: f64, v: f64) -> Color32 {
    let h = hue.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let to = |u: f64| ((u + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgb(to(r), to(g), to(b))
}

/// The drag: which point of the range.
#[derive(Clone, Copy)]
struct Drag(usize);

/// Draws the control for Channel Control `channel` (0 Master, 1 Reds …
/// 6 Magentas) and the Channel Range data `ranges` (with the shown values
/// already in it); returns the new data.
pub(super) fn area(
    ui: &mut Ui,
    id: Id,
    channel: usize,
    ranges: &HueSaturationRange,
    colorize: Option<[f64; 3]>,
) -> Option<Edit> {
    let panel_left = ui.max_rect().left();
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), AREA_H), Sense::hover());
    let clip = Rect::from_min_max(area.min, pos2(area.right() - 17.0, area.bottom()));
    let painter = ui.painter_at(clip);
    // AE has no rule between the Channel Range row and its control.
    ui.painter().rect_filled(
        Rect::from_min_max(
            pos2(area.left(), area.top() - 1.0),
            pos2(area.right(), area.top()),
        ),
        0.0,
        color::PANEL,
    );
    let left = panel_left + INSET;
    let top = area.top();
    for (y, output) in [(TOP_BAR, false), (BOTTOM_BAR, true)] {
        let bar = Rect::from_min_size(pos2(left, top + y), vec2(256.0, BAR_H));
        painter.rect_filled(bar, 0.0, Color32::BLACK);
        let mut shapes = Vec::with_capacity(512);
        for x in 0..256 {
            let hue = hue_at(f64::from(x));
            let c = if output {
                // Colorize: every hue becomes its one colour (saturation 0–100,
                // lightness −100–100).
                let [h, s, l] = colorize
                    .map(|[h, s, l]| [h, s / 100.0, l / 100.0])
                    .unwrap_or_else(|| ranges.output(hue));
                // Lightness toward black or white, as the effect does.
                let base = hsv(h, s, 1.0);
                if l >= 0.0 {
                    base.lerp_to_gamma(Color32::WHITE, l as f32)
                } else {
                    base.lerp_to_gamma(Color32::BLACK, -l as f32)
                }
            } else {
                hsv(hue, 1.0, 1.0)
            };
            let col = Rect::from_min_size(pos2(left + x as f32, bar.top() + 1.0), vec2(1.0, 8.0));
            shapes.push(Shape::rect_filled(col, 0.0, c));
            // AE's darker last row.
            shapes.push(Shape::rect_filled(
                Rect::from_min_size(pos2(col.left(), col.bottom()), vec2(1.0, 1.0)),
                0.0,
                c.gamma_multiply(0.56),
            ));
        }
        painter.extend(shapes);
    }
    if channel == 0 {
        return None;
    }
    let range = channel - 1;
    let points = ranges.points(range);
    let y = top + HANDLES;
    let x_of = |deg: i32| left + column(f64::from(deg)) as f32 + 0.5;
    let light = Stroke::new(1.0, Color32::from_gray(179));
    for (k, &deg) in points.iter().enumerate() {
        let x = x_of(deg);
        let shape = match k {
            // Feather ends: right-angled triangles, the upright side at the point.
            0 => Shape::closed_line(
                vec![pos2(x, y + 1.0), pos2(x, y + 10.0), pos2(x - 8.0, y + 10.0)],
                light,
            ),
            3 => Shape::closed_line(
                vec![pos2(x, y + 1.0), pos2(x, y + 10.0), pos2(x + 8.0, y + 10.0)],
                light,
            ),
            // The range: upright bars.
            _ => Shape::rect_stroke(
                Rect::from_min_max(pos2(x - 2.0, y + 1.0), pos2(x + 2.0, y + 10.0)),
                0.0,
                light,
                egui::StrokeKind::Middle,
            ),
        };
        painter.add(shape);
    }
    let row = Rect::from_min_size(pos2(left - 9.0, y - 1.0), vec2(274.0, 13.0));
    let response = ui
        .interact(row, id.with("points"), Sense::click_and_drag())
        .labeled(egui::WidgetType::Other, tr("Channel Range"));
    let drag_id = id.with("drag");
    let pointer = ui.input(|i| i.pointer.interact_pos())?;
    if ui.input(|i| i.pointer.primary_pressed()) && response.hovered() {
        let nearest = (0..4).min_by(|&a, &b| {
            (x_of(points[a]) - pointer.x)
                .abs()
                .total_cmp(&(x_of(points[b]) - pointer.x).abs())
        });
        if let Some(k) = nearest {
            ui.data_mut(|d| d.insert_temp(drag_id, Drag(k)));
        }
    }
    let Drag(k) = ui.data(|d| d.get_temp::<Drag>(drag_id))?;
    let deg = hue_at(f64::from(pointer.x - left - 0.5).clamp(0.0, 255.0)).round() as i32;
    let mut next = ranges.clone();
    next.move_point(range, k, deg);
    if ui.input(|i| i.pointer.primary_released()) {
        ui.data_mut(|d| d.remove::<Drag>(drag_id));
        Some(Edit::Commit(Value::Bytes(next.to_bytes())))
    } else {
        (next != *ranges).then(|| Edit::Live(Value::Bytes(next.to_bytes())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bars_start_at_cyan_with_red_in_the_middle() {
        assert_eq!(hue_at(0.0), 180.0);
        assert!((hue_at(127.5) - 0.0).abs() < 1e-9);
        // AE's Reds points 315, 345, 15, 45 at columns 95.6 … 159.4.
        assert!((column(315.0) - 95.625).abs() < 1e-9);
        assert!((column(45.0) - 159.375).abs() < 1e-9);
    }
}
