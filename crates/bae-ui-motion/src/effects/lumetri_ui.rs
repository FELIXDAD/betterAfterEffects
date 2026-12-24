//! Lumetri Color's own controls, drawn under their rows in Effect Controls as
//! in AE 26: the Split Toning and correction color wheels, the three Wheels
//! with their luminance sliders, the RGB Curve editor and the HSL Sliders.
//! The hue and saturation curves are in `lumetri_curve`.

use crate::common::Edit;
use bae_model::ColdSort as _;
use bae_model::Value;
use bae_ui::a11y::Accessible as _;
use bae_ui::theme::{self, color};
use bae_ui::tr;
use egui::epaint::{Vertex, WHITE_UV};
use egui::{Color32, Id, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

/// Parameters with a control area under their row.
pub(super) fn has_area(param: u32) -> bool {
    matches!(param, 32 | 39 | 42 | 47 | 73 | 85 | 106 | 108 | 110 | 112)
}

/// Caption of a Lumetri button (AE's script names are blank).
pub(super) fn button_caption(param: u32) -> Option<&'static str> {
    match param {
        17 | 77 => Some("Reset"),
        18 => Some("Auto"),
        _ => None,
    }
}

/// Parameters a Reset button returns to their defaults: Basic Correction's
/// white balance and tone, and the HSL key.
pub(super) fn reset_targets(button: u32) -> &'static [u32] {
    match button {
        17 => &[94, 7, 8, 20, 11, 12, 13, 14, 15, 16, 64],
        77 => &[70, 71, 72, 1006, 1007, 1008, 1009, 1017, 74, 75, 76],
        _ => &[],
    }
}

/// The control area of `param`; `read` gives a parameter's value or default.
/// Each edit names the parameter it changes.
pub(super) fn area(
    ui: &mut Ui,
    id: Id,
    param: u32,
    read: &dyn Fn(u32) -> Option<Value>,
) -> Vec<(u32, Edit)> {
    match param {
        32 => wheel_pair(
            ui,
            id,
            read,
            [(1001, "Shadow Tint"), (1002, "Highlight Tint")],
        ),
        85 => {
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 110.), Sense::hover());
            let edit = wheel(
                ui,
                id.with(1016),
                rect.center(),
                48.,
                read(1016).as_ref(),
                "Color Wheels",
            );
            vec![(1016, edit)]
        }
        47 => three_wheels(ui, id, read),
        39 => vec![(39, rgb_curve(ui, id, read(39).as_ref()))],
        73 => hsl_sliders(ui, id, read),
        _ => match bae_effects::LumetriCurve::from_param(param) {
            Some(curve) => {
                let label = tr(match param {
                    42 => "Hue vs Sat",
                    106 => "Hue vs Hue",
                    108 => "Hue vs Luma",
                    110 => "Luma vs Sat",
                    _ => "Sat vs Sat",
                });
                vec![(
                    param,
                    super::lumetri_curve::graph(ui, id, curve, read(param).as_ref(), label),
                )]
            }
            None => Vec::new(),
        },
    }
}

/// How far AE's custom areas start from the panel row's left edge (under
/// the value column).
pub(super) const AREA_INSET: f32 = 76.;

fn rgb_of(value: Option<&Value>) -> [f64; 3] {
    match value {
        Some(Value::Color([r, g, b, _])) => [*r, *g, *b],
        _ => [0.5; 3],
    }
}

/// Hue in turns (0 red, 1/3 green, 2/3 blue) and chroma (max − min) of a color.
fn hue_chroma([r, g, b]: [f64; 3]) -> (f64, f64) {
    let hi = r.max(g).max(b);
    let chroma = hi - r.min(g).min(b);
    if chroma <= 1e-9 {
        return (0., 0.);
    }
    let sector = if hi == r {
        ((g - b) / chroma).rem_euclid(6.)
    } else if hi == g {
        2. + (b - r) / chroma
    } else {
        4. + (r - g) / chroma
    };
    (sector / 6., chroma)
}

/// The fully saturated color of a hue (in turns).
fn hue_rgb(hue: f64) -> [f64; 3] {
    let h = hue.rem_euclid(1.) * 6.;
    let x = 1. - (h % 2. - 1.).abs();
    match h as u32 {
        0 => [1., x, 0.],
        1 => [x, 1., 0.],
        2 => [0., 1., x],
        3 => [0., x, 1.],
        4 => [x, 0., 1.],
        _ => [1., 0., x],
    }
}

/// A wheel's color for a puck at `hue` and `amount` (0 center, 1 rim): a
/// gray offset towards the hue, so chroma equals `amount` (what the grade
/// reads as the wheel's push).
fn wheel_color(hue: f64, amount: f64) -> [f64; 4] {
    let [r, g, b] = hue_rgb(hue).map(|c| 0.5 + amount * (c - 0.5));
    [r, g, b, 1.]
}

fn color32([r, g, b]: [f64; 3]) -> Color32 {
    Color32::from_rgb(
        (r.clamp(0., 1.) * 255.).round() as u8,
        (g.clamp(0., 1.) * 255.).round() as u8,
        (b.clamp(0., 1.) * 255.).round() as u8,
    )
}

/// Screen direction of a hue: red at the top, the hues counter-clockwise
/// (AE's wheels).
fn hue_dir(hue: f64) -> egui::Vec2 {
    let a = std::f64::consts::FRAC_PI_2 + hue * std::f64::consts::TAU;
    vec2(a.cos() as f32, -(a.sin() as f32))
}

/// One color wheel: a hue ring around a dark well, the puck at the color's
/// hue and chroma. Drag to move the puck; double-click centers it.
fn wheel(ui: &Ui, id: Id, center: Pos2, radius: f32, value: Option<&Value>, label: &str) -> Edit {
    let rect = Rect::from_center_size(center, egui::Vec2::splat(radius * 2.));
    let response = ui
        .interact(rect, id, Sense::click_and_drag())
        .labeled(egui::WidgetType::Other, tr(label));
    let inner = radius * 0.62;
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let mut mesh = theme::true_color_mesh(painter.ctx());
        let steps = 96;
        for i in 0..=steps {
            let hue = i as f64 / steps as f64;
            let dir = hue_dir(hue);
            let c = color32(hue_rgb(hue));
            mesh.vertices.push(Vertex {
                pos: center + dir * radius,
                uv: WHITE_UV,
                color: c,
            });
            mesh.vertices.push(Vertex {
                pos: center + dir * inner,
                uv: WHITE_UV,
                color: c,
            });
        }
        for i in 0..steps as u32 {
            let k = i * 2;
            mesh.add_triangle(k, k + 1, k + 2);
            mesh.add_triangle(k + 1, k + 3, k + 2);
        }
        painter.add(Shape::mesh(mesh));
        painter.circle_filled(center, inner, color::PANEL);
        // AE shows the puck once the wheel is pushed.
        let (hue, chroma) = hue_chroma(rgb_of(value));
        if chroma > 1e-6 {
            let puck = center + hue_dir(hue) * (chroma.min(1.) as f32 * inner);
            painter.circle_stroke(puck, 4., Stroke::new(1.5, Color32::WHITE));
        }
    }
    if bae_ui::clicks::double_clicked(&response) {
        return Edit::Commit(Value::Color([0.5, 0.5, 0.5, 1.]));
    }
    if (response.dragged() || response.drag_stopped())
        && let Some(at) = response.interact_pointer_pos()
    {
        let offset = at - center;
        let amount = f64::from((offset.length() / inner).min(1.));
        let hue = (f64::from(-offset.y).atan2(f64::from(offset.x)) - std::f64::consts::FRAC_PI_2)
            .rem_euclid(std::f64::consts::TAU)
            / std::f64::consts::TAU;
        let value = Value::Color(wheel_color(hue, amount));
        return if response.drag_stopped() {
            Edit::Commit(value)
        } else {
            Edit::Live(value)
        };
    }
    Edit::None
}

/// A vertical luminance slider (−100…100, 0 in the middle) beside a wheel.
fn luminance_slider(ui: &Ui, id: Id, rect: Rect, value: f64, label: &str) -> Edit {
    let response = ui
        .interact(rect.expand2(vec2(4., 0.)), id, Sense::click_and_drag())
        .labeled_value(egui::WidgetType::Slider, tr(label), &format!("{value:.1}"));
    let painter = ui.painter();
    painter.rect_filled(rect, 0., Color32::BLACK);
    let y = rect.center().y - (value / 100.) as f32 * rect.height() * 0.5;
    let handle = Rect::from_center_size(pos2(rect.center().x + 1., y), vec2(9., 7.));
    painter.rect_filled(handle, 1., color::TEXT_STRONG);
    if bae_ui::clicks::double_clicked(&response) {
        return Edit::Commit(Value::Float(0.));
    }
    if (response.dragged() || response.drag_stopped())
        && let Some(at) = response.interact_pointer_pos()
    {
        let v = f64::from((rect.center().y - at.y) / (rect.height() * 0.5)).clamp(-1., 1.) * 100.;
        let value = Value::Float(v);
        return if response.drag_stopped() {
            Edit::Commit(value)
        } else {
            Edit::Live(value)
        };
    }
    Edit::None
}

fn caption(ui: &Ui, at: Pos2, text: &str) {
    ui.painter().text(
        at,
        egui::Align2::CENTER_TOP,
        tr(text),
        theme::body(),
        color::TEXT,
    );
}

/// Split Toning: Shadow Tint and Highlight Tint side by side.
fn wheel_pair(
    ui: &mut Ui,
    id: Id,
    read: &dyn Fn(u32) -> Option<Value>,
    wheels: [(u32, &str); 2],
) -> Vec<(u32, Edit)> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 120.), Sense::hover());
    let left = rect.left() + AREA_INSET;
    let radius = 44.;
    let mut edits = Vec::new();
    for (k, (param, label)) in wheels.into_iter().enumerate() {
        let center = pos2(
            left + radius + k as f32 * (radius * 2. + 8.),
            rect.top() + radius + 4.,
        );
        edits.push((
            param,
            wheel(
                ui,
                id.with(param),
                center,
                radius,
                read(param).as_ref(),
                label,
            ),
        ));
        caption(ui, pos2(center.x, center.y + radius + 6.), label);
    }
    edits
}

/// Wheels: Midtones above, Shadows and Highlights below, each with its
/// luminance slider on the left.
fn three_wheels(ui: &mut Ui, id: Id, read: &dyn Fn(u32) -> Option<Value>) -> Vec<(u32, Edit)> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 250.), Sense::hover());
    let left = rect.left() + AREA_INSET;
    let radius = 45.;
    let mut edits = Vec::new();
    let mut place = |ui: &mut Ui, center: Pos2, color_id: u32, light_id: u32, label: &str| {
        edits.push((
            color_id,
            wheel(
                ui,
                id.with(color_id),
                center,
                radius,
                read(color_id).as_ref(),
                label,
            ),
        ));
        let track = Rect::from_min_max(
            pos2(center.x - radius - 14., center.y - radius),
            pos2(center.x - radius - 9., center.y + radius),
        );
        let light = read(light_id).and_then(|v| v.as_f64()).unwrap_or(0.);
        let name = match light_id {
            1013 => "Shadow Luminance",
            1014 => "Midtone Luminance",
            _ => "Highlight Luminance",
        };
        edits.push((
            light_id,
            luminance_slider(ui, id.with(light_id), track, light, name),
        ));
        caption(ui, pos2(center.x, center.y + radius + 6.), label);
    };
    // AE 26's placement: Midtones above, between Shadows and Highlights.
    let top = rect.top() + radius + 4.;
    place(ui, pos2(left + 107., top), 1004, 1014, "Midtones");
    let y1 = rect.top() + radius * 3. + 30.;
    place(ui, pos2(left + 35., y1), 1003, 1013, "Shadows");
    place(ui, pos2(left + 172., y1), 1005, 1015, "Highlights");
    edits
}

/// The RGB Curve editor: the master (white), red, green and blue channel
/// buttons above a gridded box; click adds a point on the curve, drag moves
/// it, Ctrl/Cmd-click removes it.
fn rgb_curve(ui: &mut Ui, id: Id, value: Option<&Value>) -> Edit {
    let channel_id = id.with("channel");
    let mut channel = ui.data(|d| d.get_temp::<usize>(channel_id)).unwrap_or(0);
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 290.), Sense::hover());
    let left = area.left() + AREA_INSET;
    let colors = [
        Color32::WHITE,
        Color32::from_rgb(140, 0, 0),
        Color32::from_rgb(0, 130, 0),
        Color32::from_rgb(0, 0, 160),
    ];
    let names = ["Luma", "Red", "Green", "Blue"];
    let box_rect = Rect::from_min_size(pos2(left, area.top() + 34.), vec2(180., 245.));
    for (k, c) in colors.into_iter().enumerate() {
        let center = pos2(box_rect.left() + 22. + k as f32 * 45., area.top() + 14.);
        let r = Rect::from_center_size(center, egui::Vec2::splat(18.));
        let response = ui
            .interact(r, id.with(("ch", k)), Sense::click())
            .labeled(egui::WidgetType::RadioButton, tr(names[k]));
        if response.clicked() {
            channel = k;
            ui.data_mut(|d| d.insert_temp(channel_id, k));
        }
        ui.painter().circle_filled(center, 8., c);
        if k == channel {
            ui.painter()
                .circle_stroke(center, 10., Stroke::new(2., Color32::WHITE));
        }
    }
    let painter = ui.painter_at(box_rect);
    painter.rect_filled(box_rect, 0., Color32::BLACK);
    for i in 1..4 {
        let t = i as f32 / 4.;
        let grid = Stroke::new(1., Color32::from_gray(48));
        painter.vline(
            box_rect.left() + t * box_rect.width(),
            box_rect.y_range(),
            grid,
        );
        painter.hline(
            box_rect.x_range(),
            box_rect.top() + t * box_rect.height(),
            grid,
        );
    }
    let mut points = bae_effects::lumetri_rgb_points(value, channel);
    if points.is_empty() {
        points = vec![[0., 0.], [1., 1.]];
    }
    let samples = bae_effects::lumetri_rgb_samples(&points);
    let screen = |[x, y]: [f64; 2]| {
        pos2(
            box_rect.left() + x as f32 * box_rect.width(),
            box_rect.bottom() - y as f32 * box_rect.height(),
        )
    };
    let line: Vec<Pos2> = (0..=255)
        .step_by(3)
        .chain([255])
        .map(|k| screen([k as f64 / 255., samples[k]]))
        .collect();
    painter.add(Shape::line(line, Stroke::new(2., colors[channel])));
    for &p in &points {
        painter.rect_filled(
            Rect::from_center_size(screen(p), egui::Vec2::splat(6.)),
            0.,
            Color32::WHITE,
        );
    }
    let response = ui
        .interact(box_rect, id.with("box"), Sense::click_and_drag())
        .labeled(egui::WidgetType::Other, tr("RGB Curve"));
    let Some(cursor) = response.interact_pointer_pos() else {
        return Edit::None;
    };
    let x = f64::from(((cursor.x - box_rect.left()) / box_rect.width()).clamp(0., 1.));
    let y = f64::from(((box_rect.bottom() - cursor.y) / box_rect.height()).clamp(0., 1.));
    let nearest = |at: Pos2| {
        points
            .iter()
            .enumerate()
            .map(|(i, &p)| (i, screen(p).distance_sq(at)))
            .filter(|(_, d)| *d <= 8. * 8.)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    };
    let drag_id = id.with("drag");
    if response.drag_started() {
        let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(cursor);
        ui.data_mut(|d| d.insert_temp(drag_id, nearest(start)));
    }
    if response.clicked() {
        if ui.input(|i| i.modifiers.command || i.modifiers.ctrl) {
            let Some(i) = nearest(cursor) else {
                return Edit::None;
            };
            points.remove(i);
        } else {
            if nearest(cursor).is_some() {
                return Edit::None;
            }
            let k = (x * 255.).round() as usize;
            points.push([x, samples[k]]);
            points.cold_sort_by(|a, b| a[0].total_cmp(&b[0]));
        }
        return Edit::Commit(bae_effects::lumetri_rgb_with(value, channel, &points));
    }
    if response.dragged() || response.drag_stopped() {
        let Some(i) = ui
            .data(|d| d.get_temp::<Option<usize>>(drag_id))
            .flatten()
            .filter(|&i| i < points.len())
        else {
            return Edit::None;
        };
        let lo = i.checked_sub(1).map_or(0., |j| points[j][0] + 1e-4);
        let hi = points.get(i + 1).map_or(1., |p| p[0] - 1e-4);
        points[i] = [x.clamp(lo, hi.max(lo)), y];
        let value = bae_effects::lumetri_rgb_with(value, channel, &points);
        return if response.drag_stopped() {
            Edit::Commit(value)
        } else {
            Edit::Live(value)
        };
    }
    Edit::None
}

/// HSL Sliders: AE's preset key colors (red, yellow, green, cyan, blue,
/// magenta, gray) over the H, S and L bars with the selected range (the key
/// color's hue, saturation and lightness, ± the range widths; centered until
/// a key color is set). Dragging a bar's lower handle widens or narrows the
/// range.
fn hsl_sliders(ui: &mut Ui, id: Id, read: &dyn Fn(u32) -> Option<Value>) -> Vec<(u32, Edit)> {
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 170.), Sense::hover());
    let left = area.left() + AREA_INSET + 25.;
    let mut edits = Vec::new();
    let presets: [(&str, [f64; 3]); 7] = [
        ("Red", [0.55, 0., 0.]),
        ("Yellow", [0.55, 0.55, 0.]),
        ("Green", [0., 0.5, 0.]),
        ("Cyan", [0., 0.5, 0.5]),
        ("Blue", [0., 0., 0.6]),
        ("Magenta", [0.5, 0., 0.5]),
        ("Gray", [0.7, 0.7, 0.7]),
    ];
    for (k, (name, rgb)) in presets.into_iter().enumerate() {
        let center = pos2(left + 27. + k as f32 * 19., area.top() + 10.);
        let response = ui
            .interact(
                Rect::from_center_size(center, egui::Vec2::splat(14.)),
                id.with(("preset", k)),
                Sense::click(),
            )
            .labeled(egui::WidgetType::Button, tr(name));
        ui.painter().circle_filled(center, 6., color32(rgb));
        if response.clicked() {
            let [r, g, b] = rgb;
            edits.extend(
                bae_effects::lumetri_key_edits(70, [r, g, b, 1.], read)
                    .into_iter()
                    .map(|(id, v)| (id, Edit::Commit(v))),
            );
        }
    }
    let key = rgb_of(read(70).as_ref());
    let unset = key == [0.; 3];
    let (hue, _) = hue_chroma(key);
    let hi = key[0].max(key[1]).max(key[2]);
    let lo = key[0].min(key[1]).min(key[2]);
    let lightness = (hi + lo) / 2.;
    let saturation = if hi - lo <= 1e-9 {
        0.
    } else {
        (hi - lo) / (1. - (hi + lo - 1.).abs()).max(1e-9)
    };
    let rows: [(&str, u32, f64, f64); 3] = [
        ("H", 1006, hue, 180.),
        ("S", 1007, saturation, 100.),
        ("L", 1008, lightness, 100.),
    ];
    for (k, (name, param, center, max)) in rows.into_iter().enumerate() {
        let y = area.top() + 34. + k as f32 * 46.;
        let bar = Rect::from_min_size(pos2(left + 41., y + 12.), vec2(90., 4.));
        let painter = ui.painter();
        painter.text(
            pos2(left, y + 14.),
            egui::Align2::LEFT_CENTER,
            name,
            theme::body(),
            color::TEXT,
        );
        let mut mesh = theme::true_color_mesh(painter.ctx());
        let steps = 30;
        for i in 0..=steps {
            let t = i as f64 / steps as f64;
            let c = match k {
                0 => color32(hue_rgb(t)),
                1 => color32([0.5 - 0.5 * t, 0.5 + 0.4 * t, 0.5 + 0.4 * t]),
                _ => color32([t; 3]),
            };
            let x = bar.left() + t as f32 * bar.width();
            mesh.vertices.push(Vertex {
                pos: pos2(x, bar.top()),
                uv: WHITE_UV,
                color: c,
            });
            mesh.vertices.push(Vertex {
                pos: pos2(x, bar.bottom()),
                uv: WHITE_UV,
                color: c,
            });
        }
        for i in 0..steps as u32 {
            mesh.add_triangle(i * 2, i * 2 + 1, i * 2 + 2);
            mesh.add_triangle(i * 2 + 1, i * 2 + 3, i * 2 + 2);
        }
        painter.add(Shape::mesh(mesh));
        let width = read(param).and_then(|v| v.as_f64()).unwrap_or(0.) / max;
        let center = if unset { 0.5 } else { center };
        let cx = bar.left() + center as f32 * bar.width();
        let top = [
            pos2(cx - 5., bar.top() - 9.),
            pos2(cx + 5., bar.top() - 9.),
            pos2(cx, bar.top() - 1.),
        ];
        painter.add(Shape::convex_polygon(
            top.to_vec(),
            color::ICON,
            Stroke::NONE,
        ));
        let half = width as f32 * bar.width() * 0.5;
        for x in [cx - half, cx + half] {
            let tri = [
                pos2(x, bar.bottom() + 1.),
                pos2(x - 5., bar.bottom() + 9.),
                pos2(x + 5., bar.bottom() + 9.),
            ];
            painter.add(Shape::convex_polygon(
                tri.to_vec(),
                color::ICON,
                Stroke::NONE,
            ));
        }
        let handle_area = Rect::from_min_max(
            pos2(bar.left() - 6., bar.bottom()),
            pos2(bar.right() + 6., bar.bottom() + 12.),
        );
        let response = ui
            .interact(handle_area, id.with(param), Sense::click_and_drag())
            .labeled(egui::WidgetType::Slider, name);
        if (response.dragged() || response.drag_stopped())
            && let Some(at) = response.interact_pointer_pos()
        {
            let w = (f64::from((at.x - cx).abs() / (bar.width() * 0.5))).clamp(0., 1.) * max;
            let value = Value::Float(w);
            edits.push((
                param,
                if response.drag_stopped() {
                    Edit::Commit(value)
                } else {
                    Edit::Live(value)
                },
            ));
        }
    }
    edits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_colors_round_trip_hue_and_amount() {
        for hue in [0., 0.1, 1. / 3., 0.55, 2. / 3., 0.9] {
            for amount in [0.25, 0.6, 1.] {
                let [r, g, b, _] = wheel_color(hue, amount);
                let (h, c) = hue_chroma([r, g, b]);
                assert!(
                    (h - hue).abs() < 1e-9 && (c - amount).abs() < 1e-9,
                    "{hue} {amount}: {h} {c}"
                );
            }
        }
        // The center is neutral gray; red is at the top.
        assert_eq!(wheel_color(0.3, 0.), [0.5, 0.5, 0.5, 1.]);
        let up = hue_dir(0.);
        assert!(up.x.abs() < 1e-6 && (up.y + 1.).abs() < 1e-6);
    }
}
