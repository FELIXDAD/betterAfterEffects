//! AE 26.2's Output Cycle control of Colorama in Effect Controls: the colour
//! wheel of the palette (clockwise from the top, phase 0 at 12 o'clock), a
//! triangle per palette colour around it, and the selected triangle's
//! opacity on the strip under the wheel, joined to it by an elbow line.
//! Measured in AE 26.2 at 100 %: the wheel's centre 176 pt in, outer radius
//! 60 pt, hole 18 pt; the triangles 68 pt out; the strip 145 × 15 pt.
//! Clicking a triangle selects it, dragging it around the wheel moves its
//! colour (Shift: in 45° steps; Cmd: a copy), letting it go far off the
//! wheel removes it; the strip sets the selected colour's opacity. As AE's
//! manual says, clicking in or near the wheel adds a colour there (chosen
//! in the colour picker), double-clicking a triangle changes its colour, and
//! a wheel holds 1–64 colours.

use bae_ui::theme::{self, color};
use bae_ui::{Accessible as _, tr};
use egui::epaint::{Vertex, WHITE_UV};
use egui::{Color32, Id, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

use crate::common::Edit;

/// Height under the Output Cycle row.
const AREA_H: f32 = 209.0;
/// The wheel's centre from the panel's left edge and the area's top.
const CENTER: [f32; 2] = [176.0, 83.0];
const OUTER: f32 = 60.0;
const HOLE: f32 = 18.0;
/// The triangles' distance from the centre.
const MARKER: f32 = 68.0;
/// Let go farther than this from the centre, a triangle is removed.
const REMOVE: f32 = 110.0;
/// The opacity strip.
const STRIP: [f32; 4] = [104.0, 185.0, 145.0, 15.0];

/// A stop's colour (straight RGBA 0–1).
fn rgba(stop: &[f32; 5]) -> Color32 {
    let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(c(stop[1]), c(stop[2]), c(stop[3]), c(stop[4]))
}

/// The wheel's colour at `phase`: the stops around the circle, blended
/// (Interpolate Palette) or each held until the next.
fn at(stops: &[[f32; 5]], phase: f32, blend: bool) -> [f32; 4] {
    let mut sorted: Vec<&[f32; 5]> = stops.iter().collect();
    sorted.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let n = sorted.len();
    let next = sorted.iter().position(|s| s[0] > phase).unwrap_or(0);
    let prev = (next + n - 1) % n;
    let (a, b) = (sorted[prev], sorted[next]);
    if !blend || n == 1 {
        return [a[1], a[2], a[3], a[4]];
    }
    let span = (b[0] - a[0]).rem_euclid(1.0);
    let t = if span > 0.0 {
        (phase - a[0]).rem_euclid(1.0) / span
    } else {
        0.0
    };
    std::array::from_fn(|k| a[k + 1] + (b[k + 1] - a[k + 1]) * t)
}

/// A point `r` out from `c` at `phase` (clockwise from the top).
fn polar(c: Pos2, r: f32, phase: f32) -> Pos2 {
    let a = phase * std::f32::consts::TAU;
    pos2(c.x + r * a.sin(), c.y - r * a.cos())
}

/// The colour picker is open to add a colour at a phase or to change one.
#[derive(Clone, Copy)]
enum Picking {
    Add(f32),
    Recolor(usize),
}

/// AE's limit of colours on a wheel.
const MAX_STOPS: usize = 64;

#[derive(Clone, Copy)]
enum Drag {
    Stop(usize),
    /// Cmd-drag: a copy of this colour.
    Copy(usize),
    Opacity,
}

/// Draws the control for the Output Cycle `stops`; `blend` is Interpolate
/// Palette. Returns the new stops.
pub(super) fn area(ui: &mut Ui, id: Id, stops: &[[f32; 5]], blend: bool) -> Option<Edit> {
    let panel_left = ui.max_rect().left();
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), AREA_H), Sense::hover());
    let painter = ui.painter_at(Rect::from_min_max(
        area.min,
        pos2(area.right() - 17.0, area.bottom()),
    ));
    ui.painter().rect_filled(
        Rect::from_min_max(
            pos2(area.left(), area.top() - 1.0),
            pos2(area.right(), area.top()),
        ),
        0.0,
        color::PANEL,
    );
    let center = pos2(panel_left + CENTER[0], area.top() + CENTER[1]);
    // The wheel: a ring of quads coloured around the circle.
    let mut mesh = theme::true_color_mesh(painter.ctx());
    let steps = 180;
    for k in 0..=steps {
        let phase = k as f32 / steps as f32;
        let [r, g, b, _] = at(stops, phase % 1.0, blend);
        let c = Color32::from_rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8);
        for radius in [HOLE, OUTER] {
            mesh.vertices.push(Vertex {
                pos: polar(center, radius, phase),
                uv: WHITE_UV,
                color: c,
            });
        }
        if k > 0 {
            let i = (2 * k) as u32;
            mesh.indices.extend([i - 2, i - 1, i, i - 1, i + 1, i]);
        }
    }
    painter.add(Shape::mesh(mesh));
    let rim = Stroke::new(1.5, Color32::from_gray(179));
    painter.circle_stroke(center, OUTER, rim);
    painter.circle_stroke(center, HOLE, rim);

    let view = id.with("selected");
    let selected = ui
        .data(|d| d.get_temp::<usize>(view))
        .unwrap_or(stops.len().saturating_sub(1))
        .min(stops.len().saturating_sub(1));
    // A triangle per colour, its point toward the wheel.
    let triangle = |tip: Pos2, toward: egui::Vec2, c: Color32| {
        let side = vec2(-toward.y, toward.x) * 4.5;
        let base = tip - toward * 7.0;
        Shape::convex_polygon(
            vec![tip, base + side, base - side],
            c,
            Stroke::new(1.0, Color32::from_gray(40)),
        )
    };
    let tips: Vec<Pos2> = stops
        .iter()
        .map(|s| polar(center, MARKER - 4.0, s[0]))
        .collect();
    for (k, s) in stops.iter().enumerate() {
        let toward = (center - tips[k]).normalized();
        painter.add(triangle(
            tips[k],
            toward,
            rgba(&[s[0], s[1], s[2], s[3], 1.0]),
        ));
    }
    // The opacity strip: transparent to the selected colour over checks.
    let strip = Rect::from_min_size(
        pos2(panel_left + STRIP[0], area.top() + STRIP[1]),
        vec2(STRIP[2], STRIP[3]),
    );
    let check = 5.0;
    for i in 0..(STRIP[2] / check).ceil() as usize {
        for j in 0..3 {
            let light = (i + j) % 2 == 0;
            let r = Rect::from_min_size(
                strip.min + vec2(i as f32 * check, j as f32 * check),
                vec2(check, check),
            )
            .intersect(strip);
            theme::paint_true_color(
                &painter,
                r,
                Color32::from_gray(if light { 255 } else { 204 }),
            );
        }
    }
    if let Some(s) = stops.get(selected) {
        let mut ramp = theme::true_color_mesh(painter.ctx());
        for (x, a) in [(strip.left(), 0.0), (strip.right(), 1.0)] {
            let c = rgba(&[s[0], s[1], s[2], s[3], a]);
            for y in [strip.top(), strip.bottom()] {
                ramp.vertices.push(theme::true_color_vertex(pos2(x, y), c));
            }
        }
        ramp.add_triangle(0, 1, 2);
        ramp.add_triangle(1, 3, 2);
        painter.add(Shape::mesh(ramp));
        painter.rect_stroke(
            strip,
            0.0,
            Stroke::new(1.0, Color32::from_gray(179)),
            egui::StrokeKind::Outside,
        );
        // The strip's triangle, and the elbow line to the selected colour.
        let x = strip.left() + s[4].clamp(0.0, 1.0) * strip.width();
        let tip = pos2(x, strip.top() - 1.0);
        painter.add(triangle(
            tip,
            vec2(0.0, 1.0),
            rgba(&[s[0], s[1], s[2], s[3], 1.0]),
        ));
        let line = Stroke::new(1.0, Color32::from_gray(179));
        let from = polar(center, MARKER + 4.0, s[0]);
        let right = center.x + OUTER + 28.0;
        let low = strip.top() - 12.0;
        painter.add(Shape::line(
            vec![
                from,
                pos2(right, from.y),
                pos2(right, low),
                pos2(x, low),
                pos2(x, tip.y - 7.0),
            ],
            line,
        ));
    }

    // Dragging a triangle around the wheel, or the strip's.
    let hit = Rect::from_center_size(center, vec2(2.0 * (MARKER + 12.0), 2.0 * (MARKER + 12.0)))
        .union(strip.expand(10.0));
    let response = ui
        .interact(hit, id.with("wheel"), Sense::click_and_drag())
        .labeled(egui::WidgetType::Other, tr("Output Cycle"));
    let drag_id = id.with("drag");
    let picking_id = id.with("picking");
    if let Some(picking) = ui.data(|d| d.get_temp::<Picking>(picking_id)) {
        let start = match picking {
            Picking::Add(phase) => at(stops, phase, blend),
            Picking::Recolor(k) => stops.get(k).map_or([1.0; 4], |s| [s[1], s[2], s[3], s[4]]),
        };
        let title = tr("Color");
        let rgb = [
            f64::from(start[0]),
            f64::from(start[1]),
            f64::from(start[2]),
            1.0,
        ];
        match bae_ui::color_picker::picker(ui.ctx(), id.with("picker"), title, rgb) {
            bae_ui::color_picker::ColorEdit::Commit(c) => {
                ui.data_mut(|d| d.remove::<Picking>(picking_id));
                let [r, g, b] = [c[0] as f32, c[1] as f32, c[2] as f32];
                let mut next = stops.to_vec();
                match picking {
                    Picking::Add(phase) => {
                        next.push([phase, r, g, b, 1.0]);
                        ui.data_mut(|d| d.insert_temp(view, next.len() - 1));
                    }
                    Picking::Recolor(k) => {
                        if let Some(s) = next.get_mut(k) {
                            [s[1], s[2], s[3]] = [r, g, b];
                        }
                    }
                }
                return Some(Edit::Commit(bae_effects::colorama_output_cycle_value(
                    &next,
                )));
            }
            bae_ui::color_picker::ColorEdit::Cancel => {
                ui.data_mut(|d| d.remove::<Picking>(picking_id));
            }
            _ => {}
        }
        return None;
    }
    let pointer = ui.input(|i| i.pointer.interact_pos())?;
    let phase_at = |p: Pos2| {
        let v = p - center;
        (v.x.atan2(-v.y) / std::f32::consts::TAU).rem_euclid(1.0)
    };
    let on_triangle = tips
        .iter()
        .enumerate()
        .map(|(k, t)| (k, t.distance(pointer)))
        .filter(|(_, d)| *d <= 9.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(k, _)| k);
    if bae_ui::clicks::double_clicked(&response)
        && let Some(k) = on_triangle
    {
        ui.data_mut(|d| d.insert_temp(picking_id, Picking::Recolor(k)));
        return None;
    }
    if response.clicked()
        && on_triangle.is_none()
        && pointer.distance(center) <= MARKER + 12.0
        && stops.len() < MAX_STOPS
    {
        ui.data_mut(|d| d.insert_temp(picking_id, Picking::Add(phase_at(pointer))));
        return None;
    }
    if ui.input(|i| i.pointer.primary_pressed()) && response.hovered() {
        let near = tips
            .iter()
            .enumerate()
            .map(|(k, t)| (k, t.distance(pointer)))
            .filter(|(_, d)| *d <= 9.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(k, _)| k);
        let copy = ui.input(|i| i.modifiers.command) && stops.len() < MAX_STOPS;
        let drag = match near {
            Some(k) if copy => {
                ui.data_mut(|d| d.insert_temp(view, stops.len()));
                Some(Drag::Copy(k))
            }
            Some(k) => {
                ui.data_mut(|d| d.insert_temp(view, k));
                Some(Drag::Stop(k))
            }
            None if strip.expand2(vec2(4.0, 12.0)).contains(pointer) => Some(Drag::Opacity),
            None => None,
        };
        if let Some(drag) = drag {
            ui.data_mut(|d| d.insert_temp(drag_id, drag));
        }
    }
    let drag = ui.data(|d| d.get_temp::<Drag>(drag_id))?;
    let mut next = stops.to_vec();
    // Shift: 45° steps.
    let snap = |phase: f32| {
        if ui.input(|i| i.modifiers.shift) {
            (phase * 8.0).round().rem_euclid(8.0) / 8.0
        } else {
            phase
        }
    };
    match drag {
        Drag::Stop(k) if k < next.len() => {
            next[k][0] = snap(phase_at(pointer));
        }
        Drag::Copy(k) if k < next.len() => {
            let mut copy = next[k];
            copy[0] = snap(phase_at(pointer));
            next.push(copy);
        }
        Drag::Opacity => {
            if let Some(s) = next.get_mut(selected) {
                s[4] = ((pointer.x - strip.left()) / strip.width()).clamp(0.0, 1.0);
            }
        }
        _ => {}
    }
    let released = ui.input(|i| i.pointer.primary_released());
    // AE: a triangle let go far off the wheel is removed (one stays).
    let dragged = match drag {
        Drag::Stop(k) => Some(k),
        Drag::Copy(_) => Some(next.len() - 1),
        Drag::Opacity => None,
    };
    if released
        && let Some(k) = dragged
        && pointer.distance(center) > REMOVE
        && next.len() > 1
        && k < next.len()
    {
        next.remove(k);
        ui.data_mut(|d| d.insert_temp(view, k.saturating_sub(1)));
    }
    let value = bae_effects::colorama_output_cycle_value(&next);
    if released {
        ui.data_mut(|d| d.remove::<Drag>(drag_id));
        Some(Edit::Commit(value))
    } else {
        (next != stops).then_some(Edit::Live(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The default wheel: red at the top, yellow a sixth of a turn on.
    #[test]
    fn the_wheel_runs_clockwise_from_the_top() {
        let stops = bae_effects::colorama_output_cycle(1, None);
        let [r, g, b, _] = at(&stops, 1.0 / 6.0, true);
        assert!(r > 0.99 && g > 0.99 && b < 0.01, "{r} {g} {b}");
        let p = polar(pos2(0.0, 0.0), 10.0, 0.25);
        assert!((p.x - 10.0).abs() < 1e-4 && p.y.abs() < 1e-4);
    }
}
