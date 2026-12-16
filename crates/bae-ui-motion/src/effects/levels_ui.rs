//! AE 26.2's Levels histogram control under the Histogram row of Effect
//! Controls: the histogram of what reaches the effect (the viewer takes it,
//! `bae_render::probe`), the input black, gamma and white triangles under it,
//! the output gradient with its black and white triangles. Measured in AE
//! 26.2 at 100 %:
//!
//! - One pixel per 8-bit level from 57 pt in; the panel's edge cuts it.
//! - Bars are count / max × 63 pt above a 2 pt baseline. RGB overlays red,
//!   green and blue additively (white where all three are) against their
//!   largest bin. A single channel draws the other two behind and itself on
//!   top in its colour, against its own largest bin.
//! - Gamma sits at black + (white − black) · 0.5^γ. A press grabs the nearest
//!   triangle of its row, and a pixel is a level.

use bae_model::Value;
use bae_render::probe::{BINS, Histogram};
use bae_ui::theme::color;
use bae_ui::{Accessible as _, tr};
use egui::{Color32, Id, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

use crate::common::Edit;

/// From the panel's left edge to level 0.
const INSET: f32 = 57.0;
/// Height under the Histogram row.
const AREA_H: f32 = 106.0;
/// Bars (the 2 pt baseline under them).
const BARS_TOP: f32 = 5.0;
const BARS_H: f32 = 63.0;
const BASELINE: f32 = 2.0;
/// The input triangles' apex row, the output bar and its triangles.
const INPUT_ROW: f32 = 70.0;
const OUTPUT_BAR: f32 = 83.0;
const OUTPUT_BAR_H: f32 = 11.0;
const OUTPUT_ROW: f32 = 94.0;

/// Baselines of the RGB, Red, Green, Blue and Alpha views.
const BASELINES: [[Color32; 2]; 5] = [
    [
        Color32::from_rgb(225, 211, 184),
        Color32::from_rgb(213, 203, 183),
    ],
    [
        Color32::from_rgb(240, 106, 92),
        Color32::from_rgb(225, 124, 114),
    ],
    [
        Color32::from_rgb(112, 233, 92),
        Color32::from_rgb(129, 219, 114),
    ],
    [
        Color32::from_rgb(112, 106, 220),
        Color32::from_rgb(129, 124, 210),
    ],
    [Color32::from_gray(150), Color32::from_gray(140)],
];

/// Levels' shown values (params 3–7, 0–1): input black, input white, gamma,
/// output black, output white.
pub(super) type Values = [f64; 5];

/// The drag: which value (index in [`Values`]).
#[derive(Clone, Copy)]
struct Drag(usize);

/// Draws the control; returns the edited value (index in [`Values`]).
pub(super) fn area(
    ui: &mut Ui,
    id: Id,
    histogram: Option<&Histogram>,
    channel: usize,
    values: Values,
) -> Option<(usize, Edit)> {
    let panel_left = ui.max_rect().left();
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), AREA_H), Sense::hover());
    let clip = Rect::from_min_max(area.min, pos2(area.right() - 17.0, area.bottom()));
    let painter = ui.painter_at(clip);
    // AE has no rule between the Histogram row and its control.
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
    let x_of = |v: f64| left + 0.5 + (v * 255.0) as f32;

    paint_histogram(&painter, left, top, histogram, channel);
    // Input triangles: black, gamma, white.
    let [black, white, gamma, out_black, out_white] = values;
    let mid = black + (white - black) * 0.5f64.powf(gamma);
    let input_y = top + INPUT_ROW;
    triangle(&painter, x_of(black), input_y, Fill::Light);
    triangle(&painter, x_of(mid), input_y, Fill::Mid);
    triangle(&painter, x_of(white), input_y, Fill::Hollow);
    // The output gradient: a gray per level inside a light frame.
    let bar = Rect::from_min_size(pos2(left, top + OUTPUT_BAR), vec2(256.0, OUTPUT_BAR_H));
    for level in 0..256 {
        painter.rect_filled(
            Rect::from_min_size(
                pos2(left + level as f32, bar.top()),
                vec2(1.0, bar.height()),
            ),
            0.0,
            Color32::from_gray(level as u8),
        );
    }
    painter.rect_stroke(
        bar.shrink(0.5),
        0.0,
        Stroke::new(1.0, Color32::from_gray(179)),
        egui::StrokeKind::Middle,
    );
    let output_y = top + OUTPUT_ROW;
    triangle(&painter, x_of(out_black), output_y, Fill::Light);
    triangle(&painter, x_of(out_white), output_y, Fill::Hollow);

    // Dragging a triangle.
    let rows = Rect::from_min_max(
        pos2(left - 6.0, input_y - 2.0),
        pos2(left + 262.0, output_y + 6.0),
    );
    let response = ui
        .interact(rows, id.with("triangles"), Sense::click_and_drag())
        .labeled(egui::WidgetType::Other, tr("Histogram"));
    let drag_id = id.with("drag");
    let pointer = ui.input(|i| i.pointer.interact_pos())?;
    if ui.input(|i| i.pointer.primary_pressed()) && response.hovered() {
        let nearest = |candidates: &[(usize, f64)]| {
            candidates
                .iter()
                .min_by(|a, b| {
                    (x_of(a.1) - pointer.x)
                        .abs()
                        .total_cmp(&(x_of(b.1) - pointer.x).abs())
                })
                .map(|c| c.0)
        };
        let which = if pointer.y < top + OUTPUT_BAR {
            nearest(&[(0, black), (2, mid), (1, white)])
        } else {
            nearest(&[(3, out_black), (4, out_white)])
        };
        if let Some(which) = which {
            ui.data_mut(|d| d.insert_temp(drag_id, Drag(which)));
        }
    }
    let Drag(which) = ui.data(|d| d.get_temp::<Drag>(drag_id))?;
    let level = (f64::from(pointer.x - left - 0.5).round() / 255.0).clamp(0.0, 1.0);
    let step = 1.0 / 255.0;
    let value = match which {
        0 => level.min(white - step),
        1 => level.max(black + step),
        2 => {
            // The gamma that puts the middle triangle at the pointer.
            let t = ((level - black) / (white - black)).clamp(0.01, 0.99);
            (t.ln() / 0.5f64.ln()).clamp(0.1, 9.99)
        }
        _ => level,
    };
    if ui.input(|i| i.pointer.primary_released()) {
        ui.data_mut(|d| d.remove::<Drag>(drag_id));
        Some((which, Edit::Commit(Value::Float(value))))
    } else {
        (value != values[which]).then_some((which, Edit::Live(Value::Float(value))))
    }
}

/// The bars of `histogram` in `channel`'s view (see the module docs).
fn paint_histogram(
    painter: &egui::Painter,
    left: f32,
    top: f32,
    histogram: Option<&Histogram>,
    channel: usize,
) {
    let base = top + BARS_TOP + BARS_H;
    let [b0, b1] = BASELINES[channel.min(4)];
    painter.rect_filled(
        Rect::from_min_size(pos2(left, base), vec2(256.0, 1.0)),
        0.0,
        b0,
    );
    painter.rect_filled(
        Rect::from_min_size(pos2(left, base + 1.0), vec2(256.0, BASELINE - 1.0)),
        0.0,
        b1,
    );
    let Some(h) = histogram else {
        return;
    };
    let rgb = [0, 1, 2];
    let max = |chs: &[usize]| {
        chs.iter()
            .flat_map(|&c| h.bins[c].iter().copied())
            .max()
            .unwrap_or(0)
            .max(1) as f32
    };
    let (behind, front): (Vec<usize>, Option<usize>) = match channel {
        0 => (rgb.to_vec(), None),
        4 => (Vec::new(), Some(3)),
        c => (
            rgb.into_iter().filter(|&k| k != c - 1).collect(),
            Some(c - 1),
        ),
    };
    let scale = BARS_H / front.map_or_else(|| max(&rgb), |c| max(&[c]));
    let height = |c: usize, level: usize| (h.bins[c][level] as f32 * scale).min(BARS_H);
    let pure = |c: usize| match c {
        0 => [255, 0, 0],
        1 => [0, 255, 0],
        2 => [0, 0, 255],
        _ => [255, 255, 255],
    };
    let mut shapes = Vec::new();
    for level in 0..BINS {
        let x = left + level as f32;
        // The channels behind, additively: each segment in the sum of the
        // colours of the channels that reach it.
        let mut heights: Vec<(f32, usize)> =
            behind.iter().map(|&c| (height(c, level), c)).collect();
        heights.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut below = 0.0;
        for i in 0..heights.len() {
            let up_to = heights[i].0;
            if up_to > below {
                let mut sum = [0u8; 3];
                for &(_, c) in &heights[i..] {
                    let p = pure(c);
                    for k in 0..3 {
                        sum[k] = sum[k].saturating_add(p[k]);
                    }
                }
                shapes.push(Shape::rect_filled(
                    Rect::from_min_max(pos2(x, base - up_to), pos2(x + 1.0, base - below)),
                    0.0,
                    Color32::from_rgb(sum[0], sum[1], sum[2]),
                ));
                below = up_to;
            }
        }
        if let Some(c) = front {
            let up_to = height(c, level);
            if up_to > 0.0 {
                let [r, g, b] = pure(c);
                shapes.push(Shape::rect_filled(
                    Rect::from_min_max(pos2(x, base - up_to), pos2(x + 1.0, base)),
                    0.0,
                    Color32::from_rgb(r, g, b),
                ));
            }
        }
    }
    painter.extend(shapes);
}

enum Fill {
    /// Black points (light gray).
    Light,
    /// Gamma (mid gray).
    Mid,
    /// White points (a light outline).
    Hollow,
}

/// AE's 11 × 5 pt triangle with its apex at (`x`, `y`).
fn triangle(painter: &egui::Painter, x: f32, y: f32, fill: Fill) {
    let points = vec![
        pos2(x, y - 0.5),
        pos2(x + 5.5, y + 4.5),
        pos2(x - 5.5, y + 4.5),
    ];
    let light = Color32::from_gray(179);
    let shape = match fill {
        Fill::Light => Shape::convex_polygon(points, light, Stroke::NONE),
        Fill::Mid => Shape::convex_polygon(points, Color32::from_gray(104), Stroke::NONE),
        Fill::Hollow => {
            Shape::convex_polygon(points, Color32::from_gray(40), Stroke::new(1.0, light))
        }
    };
    painter.add(shape);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, RawInput};

    fn button(pos: egui::Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }
    }

    /// AE 26.2: a pixel is a level; a press grabs the nearest triangle.
    #[test]
    fn dragging_triangles_sets_levels_values() {
        let ctx = bae_ui::testing::ctx_with_fonts();
        let values = [0.0, 1.0, 1.0, 0.0, 1.0];
        let mut edits = Vec::new();
        // Level 0's apex is 57.5 pt in, the input row 70 pt down.
        let y = 72.0;
        for events in [
            vec![Event::PointerMoved(pos2(60.0, y))],
            vec![button(pos2(60.0, y), true)],
            vec![Event::PointerMoved(pos2(97.5, y))],
            vec![button(pos2(97.5, y), false)],
        ] {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 300.0))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                edits.extend(area(ui, Id::new("levels"), None, 0, values));
            });
            out.textures_delta.clear();
        }
        let Some((0, Edit::Commit(Value::Float(v)))) = edits.last() else {
            panic!("{}", edits.len())
        };
        assert!((v * 255.0 - 40.0).abs() < 1e-6, "{v}");
        // The gamma that puts the middle triangle at level 64 of 0–255.
        let t: f64 = 64.0 / 255.0;
        assert!((t.ln() / 0.5f64.ln() - 1.994).abs() < 0.01);
    }
}
