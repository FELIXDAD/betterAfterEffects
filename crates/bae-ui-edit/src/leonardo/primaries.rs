//! Lumetri's three tonal wheels and an overall RGB offset. The latter is a
//! translation of the three channel curves, keeping the master curve intact.
use super::{GradeEdit, rgb, skin};
use bae_model::Value;
use bae_ui::tr;
use egui::{Align2, Color32 as C, Rect, Sense, Stroke, Ui, pos2, vec2};

pub(super) fn register() {
    bae_ui::i18n::register(&[
        ("Primaries – Color wheels", "一级 - 校色轮"),
        ("Primary wheels", "校色轮"),
        ("Primary bars", "校色条"),
        ("Log wheels", "Log色轮"),
        ("Reset all", "全部重置"),
        ("Lift", "暗部"),
        ("Gamma", "中灰"),
        ("Gain", "亮部"),
        ("Offset", "偏移"),
        ("Temperature", "色温"),
        ("Tint", "色调"),
        ("Pivot", "轴心"),
        ("Midtone detail", "中间调细节"),
        ("Color boost", "色彩增强"),
        ("Hue", "色相"),
        ("Luma mix", "亮度混合"),
        ("Auto balance", "自动平衡"),
        ("White balance", "白平衡"),
        ("Pick black point", "选取黑点"),
        ("Pick white point", "选取白点"),
        ("Curves – Custom", "曲线 - 自定义"),
        ("Curve edit", "编辑"),
        ("Soft Clip", "柔化裁切"),
        ("Low", "低区"),
        ("High", "高区"),
        ("Low soft", "低柔"),
        ("High soft", "高柔"),
        ("Custom", "自定义"),
        ("Hue vs Hue", "色相 对 色相"),
        ("Hue vs Sat", "色相 对 饱和度"),
        ("Hue vs Lum", "色相 对 亮度"),
        ("Lum vs Sat", "亮度 对 饱和度"),
        ("Sat vs Sat", "饱和度 对 饱和度"),
        ("Sat vs Lum", "饱和度 对 亮度"),
    ]);
}
const NEUTRAL: [f64; 4] = [0.5, 0.5, 0.5, 1.];
const COLORS: [C; 4] = [
    skin::TEXT,
    C::from_rgb(233, 114, 106),
    C::from_rgb(133, 208, 122),
    C::from_rgb(113, 169, 231),
];
fn read(e: &GradeEdit<'_, '_>, n: usize) -> [f64; 4] {
    if n < 3 {
        return match e.get(1003 + n as u32) {
            Some(Value::Color(v)) => v,
            _ => NEUTRAL,
        };
    }
    let old = e.get(39);
    let mut result = NEUTRAL;
    for (i, c) in result.iter_mut().take(3).enumerate() {
        let points = bae_effects::lumetri_rgb_points(old.as_ref(), i + 1);
        if !points.is_empty() {
            let mean = points.iter().map(|[x, y]| y - x).sum::<f64>() / points.len() as f64;
            *c = (0.5 + mean).clamp(0., 1.);
        }
    }
    result
}
fn adjust(e: &mut GradeEdit<'_, '_>, n: usize, v: [f64; 4], commit: bool) {
    if n < 3 {
        e.put(1003 + n as u32, Value::Color(v), commit);
        return;
    }
    let prior = read(e, n);
    let mut curves = e.get(39);
    for i in 0..3 {
        let mut pts = bae_effects::lumetri_rgb_points(curves.as_ref(), i + 1);
        if pts.is_empty() {
            pts = vec![[0., 0.], [1., 1.]];
        }
        let delta = v[i] - prior[i];
        for pt in &mut pts {
            pt[1] += delta;
        }
        curves = Some(bae_effects::lumetri_rgb_with(curves.as_ref(), i + 1, &pts));
    }
    if let Some(value) = curves {
        e.put(39, value, commit);
    }
}

fn field(
    ui: &mut Ui,
    e: &mut GradeEdit<'_, '_>,
    r: Rect,
    name: &str,
    id: u32,
    neutral: f64,
    scale: f64,
    decimals: usize,
) {
    let split = r.right() - (r.width() * 0.38).clamp(29., 49.);
    let label = r.with_max_x(split - 4.);
    let cell = r.with_min_x(split);
    let val = e
        .get(id)
        .and_then(|v| v.as_f64())
        .unwrap_or(if id == 20 { 100. } else { 0. });
    let value = neutral + val * scale;
    ui.painter().rect_filled(cell, 2., skin::BAR);
    if !name.is_empty() {
        skin::label(
            ui,
            label.right_center(),
            Align2::RIGHT_CENTER,
            tr(name),
            11.,
            skin::TEXT,
        );
    }
    if id == 0 {
        skin::center(ui, cell, format!("{neutral:.decimals$}"), 10.5, skin::MUTED);
        if ui
            .interact(cell, ui.id().with(("missing", name)), Sense::click())
            .clicked()
        {
            e.cx.notice(tr("Not implemented yet."));
        }
        return;
    }
    let (lo, hi) = match id {
        7 | 8 => (-300., 300.),
        20 => (0., 200.),
        30 => (-100., 100.),
        _ => (-150., 150.),
    };
    let label_hit = ui.interact(label, ui.id().with(("reset_name", id)), Sense::click());
    if label_hit.double_clicked()
        && bae_ui::suite::input::profile(4).gesture("reset_label", "double_click")
    {
        e.put(id, Value::Float(if id == 20 { 100. } else { 0. }), true);
    }
    if let Some((next, commit)) = number(
        ui,
        cell,
        ui.id().with((&e.path, "grade.value", id)),
        value,
        decimals,
        skin::TEXT,
    ) {
        e.put(
            id,
            Value::Float(((next - neutral) / scale).clamp(lo, hi)),
            commit,
        );
    }
}

// A field and its drag share a single scrub in the editing session. A
// released drag or an accepted text edit commits one model command.
pub(crate) fn number(
    ui: &mut Ui,
    cell: Rect,
    id: egui::Id,
    value: f64,
    precision: usize,
    ink: C,
) -> Option<(f64, bool)> {
    let profile = bae_ui::suite::input::profile(4);
    // Normalize only the displayed zero. Keep the unrounded value for scrubs.
    let visible = if value.abs() < 0.5 * 10f64.powi(-(precision as i32)) {
        0.
    } else {
        value
    };
    let shown = format!("{visible:.precision$}");
    if let Some((mut text, fresh)) = ui.data(|d| d.get_temp::<(String, bool)>(id)) {
        let mut input = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(cell));
        let widget = egui::TextEdit::singleline(&mut text)
            .id(id.with("entry"))
            .desired_width(cell.width())
            .margin(egui::Margin::ZERO)
            .font(egui::FontId::proportional(11.))
            .horizontal_align(egui::Align::Center);
        let edit = input.put(cell, widget);
        if fresh {
            edit.request_focus();
        }
        if !fresh && (edit.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Enter))) {
            ui.data_mut(|d| d.remove::<(String, bool)>(id));
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                return None;
            }
            return text
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map(|v| (v, true));
        }
        ui.data_mut(|d| d.insert_temp(id, (text, false)));
        return None;
    }
    let hit = ui
        .interact(cell, id, Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    skin::center(ui, cell, &shown, 10.5, ink);
    if hit.double_clicked() && profile.gesture("number_input", "double_click") {
        ui.data_mut(|d| d.insert_temp(id, (shown, true)));
        ui.ctx().request_repaint();
    } else if (hit.dragged() || hit.drag_stopped()) && profile.gesture("number", "horizontal") {
        // No measured gain yet. Reuse the current field precision for the normal step.
        let step = profile
            .measured("number_gain")
            .unwrap_or_else(|| 10f64.powi(-(precision as i32)));
        return Some((value + step * hit.drag_delta().x as f64, hit.drag_stopped()));
    }
    None
}

pub(super) fn show(ui: &mut Ui, e: &mut GradeEdit<'_, '_>) {
    let r = ui.max_rect();
    let body = skin::title(ui, r, "Primaries – Color wheels");
    if body.width() < 200. || body.height() < 85. {
        return;
    }
    for (i, (key, text)) in [
        ("wheels", "Primary wheels"),
        ("bars", "Primary bars"),
        ("log", "Log wheels"),
        ("reset", "Reset all"),
    ]
    .into_iter()
    .enumerate()
    {
        let b = Rect::from_center_size(
            r.right_top() + vec2(-107. + i as f32 * 29., 12.),
            vec2(23., 21.),
        );
        if skin::button(ui, b, key, text, i == 0).clicked() {
            if i == 3 {
                let edits=[7,8,11,12,13,14,20,30,1003,1004,1005,1013,1014,1015].map(|id|{
            let value=match id{1003..=1005=>Value::Color(NEUTRAL),20=>Value::Float(100.),_=>Value::Float(0.)};
            serde_json::json!({"path":e.path,"time":e.time,"attr":bae_model::effect::param_attr(id),"value":value})
         });
                e.cx.invoke_with("attr.set_many", serde_json::json!({"edits":edits}));
            } else if i != 0 {
                e.cx.notice(tr("Not implemented yet."));
            }
        }
    }
    let top = body.top() + 5.;
    let left = body.left() + 8.;
    let width = body.width() - 16.;
    let auto = if width > 560. { 52. } else { 0. };
    if auto > 0. {
        for (i, (key, text)) in [("track", "Auto balance"), ("picker", "White balance")]
            .into_iter()
            .enumerate()
        {
            let b = Rect::from_min_size(pos2(left + i as f32 * 25., top), vec2(23., 20.));
            if skin::button(ui, b, key, text, false).clicked() {
                e.cx.notice(tr("Not implemented yet."));
            }
        }
    }
    for (n, (name, id, base, scale, prec)) in [
        ("Temperature", 7, 0., 1., 1),
        ("Tint", 8, 0., 1., 2),
        ("Contrast", 12, 1., 0.01, 3),
        ("Pivot", 0, 0.435, 1., 3),
        ("Midtone detail", 0, 0., 1., 2),
    ]
    .into_iter()
    .enumerate()
    {
        let w = (width - auto) / 5.;
        let cell = Rect::from_min_size(pos2(left + auto + n as f32 * w, top), vec2(w - 5., 19.));
        field(ui, e, cell, name, id, base, scale, prec);
    }
    for (n, (name, id, base, scale)) in [
        ("Color boost", 30, 0., 1.),
        ("Shadows", 14, 0., 1.),
        ("Highlights", 13, 0., 1.),
        ("Saturation", 20, 0., 0.5),
        ("Hue", 0, 50., 1.),
        ("Luma mix", 0, 100., 1.),
    ]
    .into_iter()
    .enumerate()
    {
        let w = width / 6.;
        field(
            ui,
            e,
            Rect::from_min_size(
                pos2(left + n as f32 * w, body.bottom() - 27.),
                vec2(w - 4., 19.),
            ),
            name,
            id,
            base,
            scale,
            2,
        );
    }
    let panel = body.shrink2(vec2(23., 32.));
    if panel.height() <= 59. {
        return;
    }
    let profile = bae_ui::suite::input::profile(4);
    let w = panel.width() / 4.;
    let diameter = (panel.height() - 65.).min(w - 18.).clamp(20., 96.);
    let y = panel.center().y - 21.;
    for (n, name) in ["Lift", "Gamma", "Gain", "Offset"].into_iter().enumerate() {
        let x = panel.left() + w * (n as f32 + 0.5);
        let center = pos2(x, y);
        let radius = diameter * 0.5;
        let v = read(e, n);
        let caption = pos2(x, (y - diameter * 0.5 - 17.).max(panel.top() + 7.));
        skin::label(
            ui,
            caption,
            Align2::CENTER_CENTER,
            tr(name),
            12.,
            skin::TEXT,
        );
        let id = ui.id().with(("grade.wheel", n));
        let reset = Rect::from_center_size(caption + vec2(w * 0.35, 0.), vec2(20., 18.));
        let clear = ui
            .interact(reset, id.with("reset"), Sense::click())
            .on_hover_text(tr("Reset"));
        skin::glyph(
            ui,
            reset.center(),
            "reset",
            if clear.hovered() {
                skin::TEXT
            } else {
                skin::MUTED
            },
            0.81,
        );
        if n == 0 || n == 2 {
            let pick = Rect::from_center_size(caption - vec2(w * 0.35, 0.), vec2(20., 18.));
            if skin::button(
                ui,
                pick,
                "picker",
                if n == 0 {
                    "Pick black point"
                } else {
                    "Pick white point"
                },
                false,
            )
            .clicked()
            {
                e.cx.notice(tr("Not implemented yet."));
            }
        }
        let disk = Rect::from_center_size(center, vec2(diameter, diameter));
        let hit = ui.interact(disk, id, Sense::click_and_drag());
        let p = ui.painter().clone();
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(center, C::from_gray(68));
        for k in 0..=96 {
            let a = k as f32 * std::f32::consts::TAU / 96.;
            let [red, green, blue] = rgb(a).map(|v| (v * 201. + 28.) as u8);
            mesh.colored_vertex(
                center + vec2(a.cos(), a.sin()) * radius,
                C::from_rgb(red, green, blue),
            );
            if k > 0 {
                mesh.add_triangle(0, k, k + 1);
            }
        }
        p.add(egui::Shape::mesh(mesh));
        p.circle_stroke(center, radius, Stroke::new(1.3, skin::BAR));
        let inner = radius * 0.909;
        p.circle_filled(center, inner, C::from_rgb(50, 51, 55));
        p.circle_stroke(center, inner, Stroke::new(1., skin::BAR));
        let pen = Stroke::new(0.75, C::from_gray(104));
        p.hline(center.x - inner..=center.x + inner, center.y, pen);
        p.vline(center.x, center.y - inner..=center.y + inner, pen);
        let offset = vec2(
            ((2. * v[0] - v[1] - v[2]) / 1.5) as f32,
            ((v[1] - v[2]) / 0.8660254) as f32,
        );
        let cursor = center + offset * inner;
        p.circle_filled(cursor, 3.2, skin::TEXT);
        p.circle_stroke(cursor, 3.3, Stroke::new(0.8, skin::BAR));
        let caption_hit = ui.interact(
            Rect::from_center_size(caption, vec2(w * 0.4, 19.)),
            id.with("caption"),
            Sense::click(),
        );
        if clear.clicked()
            || hit.double_clicked()
            || (caption_hit.double_clicked() && profile.gesture("reset_label", "double_click"))
        {
            adjust(e, n, NEUTRAL, true);
        } else if (hit.dragged() || hit.drag_stopped()) && profile.gesture("wheel", "drag_point") {
            let gain = profile
                .measured("wheel_gain")
                .map_or(1. / inner, |v| v as f32);
            let d = offset + hit.drag_delta() * gain;
            let [a, b, c] =
                rgb(d.y.atan2(d.x)).map(|v| f64::from(0.5 + (v - 0.5) * d.length().min(1.)));
            adjust(e, n, [a, b, c, 1.], !hit.dragged());
        }
        let light = [1013, 1014, 1015, 11][n];
        let lum = e.get(light).and_then(|v| v.as_f64()).unwrap_or(0.);
        let count = if n == 3 { 3 } else { 4 };
        let size = ((w - 11.) / count as f32).min(46.);
        for i in 0..count {
            let col = i + usize::from(n == 3);
            let val = if col == 0 {
                lum * 0.01
            } else {
                v[col - 1] - 0.5
            };
            let display = if n == 3 {
                25. + val * 50.
            } else {
                val + if n == 2 { 1. } else { 0. }
            };
            let at = pos2(
                x + size * (i as f32 - (count - 1) as f32 * 0.5),
                panel.bottom() - 34.,
            );
            let box_r = Rect::from_center_size(at, vec2(size - 2., 17.));
            p.rect_filled(box_r, 2., skin::BAR);
            if let Some((next, commit)) = number(
                ui,
                box_r,
                id.with((&e.path, "rgb", i)),
                display,
                2,
                COLORS[col],
            ) {
                let delta = if n == 3 {
                    (next - 25.) / 50.
                } else {
                    next - if n == 2 { 1. } else { 0. }
                };
                if col == 0 {
                    e.put(
                        light,
                        Value::Float((delta * 100.).clamp(-100., 100.)),
                        commit,
                    );
                } else {
                    let mut rgb = v;
                    rgb[col - 1] = (delta + 0.5).clamp(0., 1.);
                    adjust(e, n, rgb, commit);
                }
            }
        }
        let band = Rect::from_center_size(
            pos2(x, panel.bottom() - 16.),
            vec2((w - 20.).min(142.), 17.),
        );
        p.rect_filled(band, 4., skin::BAR);
        let response = ui
            .interact(band, id.with("brightness"), Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        let range = if n == 3 { 7. } else { 100. };
        let offset = lum as f32 / range as f32;
        for tick in -15..=15 {
            let xx = x + (tick as f32 + offset.fract()) * band.width() / 32.;
            let dy = if tick % 5 == 0 { 6. } else { 4. };
            p.vline(
                xx,
                band.center().y - dy..=band.center().y + dy,
                Stroke::new(1., C::from_gray(83)),
            );
        }
        p.vline(x, band.y_range(), Stroke::new(1.3, skin::TEXT));
        if response.double_clicked() {
            e.put(light, Value::Float(0.), true);
        } else if (response.dragged() || response.drag_stopped())
            && profile.gesture("roller", "horizontal")
        {
            let gain = profile
                .measured("roller_gain")
                .unwrap_or(2. * range / band.width() as f64);
            let delta = gain * response.drag_delta().x as f64;
            e.put(
                light,
                Value::Float((lum + delta).clamp(-range, range)),
                response.drag_stopped(),
            );
        }
    }
}
