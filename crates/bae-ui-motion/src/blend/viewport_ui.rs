//! Header, tool shelf, navigation and the orange selection wire drawn over
//! the composition viewer. Widgets sit on the edges so the center still orbits.

use super::{scene, text, theme, widgets};
use crate::{Tool, common, tools};
use bae_anim::glam::DVec3;
use bae_model::{LayerKind, PrimPath};
use bae_motion::query;
use bae_ui::PanelContext;
use egui::{Align, Color32, FontId, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};

pub fn overlay(ui: &mut Ui, cx: &mut PanelContext<'_>, rect: Rect) {
    if rect.width() < 80.0 || rect.height() < 80.0 {
        return;
    }
    let header = Rect::from_min_size(rect.min, vec2(rect.width(), theme::HEADER));
    let body = Rect::from_min_max(pos2(rect.left(), header.bottom()), rect.max);
    widgets::fill(ui, header, theme::HEADER_BG);
    header_row(ui, cx, header);
    let shelf = Rect::from_min_size(body.min, vec2(theme::TOOL_W, body.height()));
    widgets::fill(ui, shelf, theme::HEADER_BG);
    tool_shelf(ui, cx, shelf);
    nav(ui, cx, body);
    caption(ui, cx, body);
    add_popup(ui, cx, pos2(rect.left() + 160.0, header.bottom()));
}

fn header_row(ui: &mut Ui, cx: &mut PanelContext<'_>, rect: Rect) {
    let right_w = 440.0_f32.min(rect.width() * 0.48);
    let left = Rect::from_min_max(
        rect.min,
        pos2((rect.right() - right_w).max(rect.left()), rect.bottom()),
    );
    let right = Rect::from_min_max(pos2(left.right(), rect.top()), rect.max);
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(left.shrink2(vec2(4.0, 0.0)))
            .layout(egui::Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = 2.0;
    if widgets::header_button(&mut row, &text("3D Viewport")).clicked() {
        widgets::unfinished(cx);
    }
    if widgets::header_button(&mut row, &text("Object mode")).clicked() {
        widgets::unfinished(cx);
    }
    for name in ["View", "Select"] {
        if widgets::header_button(&mut row, &text(name)).clicked() {
            widgets::unfinished(cx);
        }
    }
    widgets::flat_menu(&mut row, &text("Add Object"), |ui| {
        for (name, shape) in [("Cube", "cube"), ("Sphere", "sphere"), ("Plane", "plane")] {
            if ui.button(text(name)).clicked() {
                add_mesh(cx, shape);
                ui.close();
            }
        }
        if ui.button(text("Light object")).clicked() {
            add_kind(cx, LayerKind::Light);
            ui.close();
        }
        if ui.button(text("Camera")).clicked() {
            add_kind(cx, LayerKind::Camera);
            ui.close();
        }
    });
    if widgets::header_button(&mut row, &text("Object")).clicked() {
        widgets::unfinished(cx);
    }
    let mut end = ui.new_child(
        UiBuilder::new()
            .max_rect(right.shrink2(vec2(4.0, 0.0)))
            .layout(egui::Layout::right_to_left(Align::Center)),
    );
    end.spacing_mut().item_spacing.x = 2.0;
    shading(&mut end, cx);
    if widgets::header_button(&mut end, &text("Perspective")).clicked() {
        widgets::unfinished(cx);
    }
    if widgets::header_button(&mut end, &text("Overlays")).clicked() {
        widgets::unfinished(cx);
    }
    for name in ["Proportional Editing", "Snap", "Median Point", "Global"] {
        if widgets::header_button(&mut end, &text(name)).clicked() {
            widgets::unfinished(cx);
        }
    }
}

fn add_popup(ui: &Ui, cx: &mut PanelContext<'_>, origin: egui::Pos2) {
    let open = ui.ctx().data(|d| {
        d.get_temp::<bool>(egui::Id::new("blend.add"))
            .unwrap_or(false)
    });
    if !open {
        return;
    }
    let mut close = ui.input(|i| i.key_pressed(egui::Key::Escape));
    egui::Area::new(egui::Id::new("blend.add.menu"))
        .order(egui::Order::Foreground)
        .fixed_pos(origin)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                for (name, shape) in [("Cube", "cube"), ("Sphere", "sphere"), ("Plane", "plane")] {
                    if ui.button(text(name)).clicked() {
                        add_mesh(cx, shape);
                        close = true;
                    }
                }
                if ui.button(text("Light object")).clicked() {
                    add_kind(cx, LayerKind::Light);
                    close = true;
                }
                if ui.button(text("Camera")).clicked() {
                    add_kind(cx, LayerKind::Camera);
                    close = true;
                }
            });
        });
    if close {
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("blend.add"), false));
    }
}

fn shading(ui: &mut Ui, cx: &mut PanelContext<'_>) {
    let active = common::session(cx.resources).lock().active_comp.clone();
    let rendered = active.as_ref().is_some_and(|p| {
        bae_render::cycles::enabled(cx.stage, p) && bae_render::cycles::program().is_some()
    });
    let colors = [
        Color32::from_rgb(200, 200, 200),
        Color32::from_rgb(170, 170, 170),
        Color32::from_rgb(190, 120, 90),
        Color32::from_rgb(230, 180, 120),
    ];
    // The header's right cluster is laid out right to left. Keep wire, solid,
    // material, rendered in Blender's left-to-right order.
    ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
        for (i, color) in colors.into_iter().enumerate() {
            let (rect, resp) = ui.allocate_exact_size(vec2(18.0, theme::HEADER), Sense::click());
            let p = ui.painter();
            let mid = rect.center();
            if i == if rendered { 3 } else { 1 } {
                p.rect_filled(
                    rect.shrink2(vec2(0., 2.)),
                    3.,
                    Color32::from_rgb(55, 101, 149),
                );
            }
            if i == 0 {
                p.circle_stroke(mid, 6.0, Stroke::new(1.2, color));
            } else {
                p.circle_filled(mid, 6.0, color);
                p.circle_stroke(mid, 6.0, Stroke::new(1.0, theme::TOP));
            }
            if i == 3 {
                super::note_region(ui.ctx(), "cycles", rect);
                resp.clone().on_hover_text(text("Rendered · Cycles"));
            }
            if resp.clicked() {
                if i == 1 || i == 3 {
                    super::cycles::select(ui, cx, i == 3);
                } else {
                    widgets::unfinished(cx);
                }
            }
        }
    });
}

fn tool_shelf(ui: &mut Ui, cx: &mut PanelContext<'_>, rect: Rect) {
    let mut col = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(vec2(4.0, 6.0)))
            .layout(egui::Layout::top_down(Align::Center)),
    );
    col.spacing_mut().item_spacing.y = 2.0;
    let current = scene::shelf(ui.ctx());
    for (i, draw) in [
        draw_select,
        draw_cursor,
        draw_move,
        draw_rotate,
        draw_scale,
        draw_transform,
        draw_annotate,
        draw_measure,
        draw_cube,
    ]
    .into_iter()
    .enumerate()
    {
        let (r, resp) = col.allocate_exact_size(vec2(28.0, 26.0), Sense::click());
        if current == i as u8 {
            col.painter()
                .rect_filled(r, 4.0, Color32::from_white_alpha(28));
        } else if resp.hovered() {
            col.painter()
                .rect_filled(r, 4.0, Color32::from_white_alpha(14));
        }
        draw(&col, r);
        if resp.clicked() {
            scene::set_shelf(ui.ctx(), i as u8);
            match i {
                0 => set_gizmo(cx, None),
                1 | 6 | 7 => widgets::unfinished(cx),
                2 => set_gizmo(cx, Some(tools::GizmoMode::Position)),
                3 => set_gizmo(cx, Some(tools::GizmoMode::Rotation)),
                4 => set_gizmo(cx, Some(tools::GizmoMode::Scale)),
                5 => set_gizmo(cx, Some(tools::GizmoMode::Universal)),
                _ => add_mesh(cx, "cube"),
            }
        }
    }
}

fn set_gizmo(cx: &PanelContext<'_>, mode: Option<tools::GizmoMode>) {
    let tools = tools::shared(cx.resources);
    let mut tools = tools.lock();
    tools.set(Tool::Selection);
    if let Some(mode) = mode {
        tools.options.gizmo = mode;
    }
}

fn add_mesh(cx: &mut PanelContext<'_>, shape: &str) {
    let session = common::session(cx.resources);
    tools::shared(cx.resources).lock().set(Tool::Selection);
    crate::actions::new_mesh(cx, &session, shape);
}

fn add_kind(cx: &mut PanelContext<'_>, kind: LayerKind) {
    let session = common::session(cx.resources);
    common::new_layer(cx, &session, kind, serde_json::json!({}));
}

fn icon_color() -> Color32 {
    theme::TEXT
}

fn draw_select(ui: &Ui, r: Rect) {
    ui.painter().rect_stroke(
        r.shrink(7.0),
        1.0,
        Stroke::new(1.2, icon_color()),
        egui::StrokeKind::Inside,
    );
}
fn draw_cursor(ui: &Ui, r: Rect) {
    let p = ui.painter();
    let c = r.center();
    p.circle_stroke(c, 5.0, Stroke::new(1.2, icon_color()));
    p.line_segment(
        [c + vec2(0.0, -8.0), c + vec2(0.0, 8.0)],
        Stroke::new(1.0, icon_color()),
    );
    p.line_segment(
        [c + vec2(-8.0, 0.0), c + vec2(8.0, 0.0)],
        Stroke::new(1.0, icon_color()),
    );
}
fn draw_move(ui: &Ui, r: Rect) {
    axis_cross(ui, r, false);
}
fn draw_rotate(ui: &Ui, r: Rect) {
    ui.painter()
        .circle_stroke(r.center(), 7.0, Stroke::new(1.3, theme::AXIS_Z));
}
fn draw_scale(ui: &Ui, r: Rect) {
    let p = ui.painter();
    let c = icon_color();
    let box_r = r.shrink(8.0);
    p.rect_stroke(box_r, 0.0, Stroke::new(1.2, c), egui::StrokeKind::Inside);
}
fn draw_transform(ui: &Ui, r: Rect) {
    axis_cross(ui, r, true);
}
fn draw_annotate(ui: &Ui, r: Rect) {
    ui.painter().line_segment(
        [
            r.left_bottom() + vec2(8.0, -8.0),
            r.right_top() + vec2(-8.0, 8.0),
        ],
        Stroke::new(1.4, theme::ORANGE),
    );
}
fn draw_measure(ui: &Ui, r: Rect) {
    let p = ui.painter();
    let y = r.center().y;
    p.line_segment(
        [pos2(r.left() + 6.0, y), pos2(r.right() - 6.0, y)],
        Stroke::new(1.2, icon_color()),
    );
}
fn draw_cube(ui: &Ui, r: Rect) {
    ui.painter().rect_stroke(
        Rect::from_center_size(r.center(), vec2(12.0, 12.0)),
        1.0,
        Stroke::new(1.3, theme::TEXT),
        egui::StrokeKind::Inside,
    );
}

fn axis_cross(ui: &Ui, r: Rect, with_z: bool) {
    let p = ui.painter();
    let c = r.center();
    p.line_segment([c, c + vec2(9.0, 0.0)], Stroke::new(1.6, theme::AXIS_X));
    p.line_segment([c, c + vec2(0.0, -9.0)], Stroke::new(1.6, theme::AXIS_Y));
    if with_z {
        p.line_segment([c, c + vec2(-6.0, 6.0)], Stroke::new(1.6, theme::AXIS_Z));
    }
}

fn nav(ui: &Ui, cx: &mut PanelContext<'_>, body: Rect) {
    let origin = pos2(body.right() - 78.0, body.top() + 8.0);
    let ball = Rect::from_min_size(origin, vec2(64.0, 64.0));
    let p = ui.painter();
    p.circle_filled(
        ball.center(),
        22.0,
        Color32::from_rgba_unmultiplied(20, 20, 20, 160),
    );
    p.circle_stroke(
        ball.center(),
        22.0,
        Stroke::new(1.0, Color32::from_white_alpha(40)),
    );
    let c = ball.center();
    p.line_segment([c, c + vec2(14.0, 6.0)], Stroke::new(2.0, theme::AXIS_X));
    p.line_segment([c, c + vec2(-4.0, -16.0)], Stroke::new(2.0, theme::AXIS_Z));
    p.line_segment([c, c + vec2(-12.0, 8.0)], Stroke::new(2.0, theme::AXIS_Y));
    let ball_resp = ui.interact(ball, ui.id().with("nav-ball"), Sense::click());
    if ball_resp.clicked() {
        widgets::unfinished(cx);
    }
    let mut y = ball.bottom() + 8.0;
    for i in 0..4 {
        let r = Rect::from_min_size(pos2(body.right() - 36.0, y), vec2(22.0, 22.0));
        let resp = ui.interact(r, ui.id().with(("nav", i)), Sense::click());
        p.circle_filled(
            r.center(),
            10.0,
            if resp.hovered() {
                Color32::from_rgb(70, 70, 70)
            } else {
                Color32::from_rgb(48, 48, 48)
            },
        );
        p.circle_stroke(
            r.center(),
            10.0,
            Stroke::new(1.0, Color32::from_white_alpha(30)),
        );
        nav_glyph(ui, r.center(), i);
        if resp.clicked() {
            widgets::unfinished(cx);
        }
        y += 26.0;
    }
}

fn nav_glyph(ui: &Ui, c: egui::Pos2, kind: usize) {
    let p = ui.painter();
    let color = theme::TEXT;
    match kind {
        0 => {
            p.circle_stroke(c + vec2(-1.0, -1.0), 3.2, Stroke::new(1.2, color));
            p.line_segment(
                [c + vec2(1.4, 1.4), c + vec2(4.2, 4.2)],
                Stroke::new(1.3, color),
            );
        }
        1 => {
            p.line_segment(
                [c + vec2(-4.5, 0.0), c + vec2(4.5, 0.0)],
                Stroke::new(1.2, color),
            );
            p.line_segment(
                [c + vec2(0.0, -4.5), c + vec2(0.0, 4.5)],
                Stroke::new(1.2, color),
            );
        }
        2 => {
            p.line_segment(
                [c + vec2(-4.0, 2.0), c + vec2(4.0, 2.0)],
                Stroke::new(1.1, color),
            );
            p.line_segment(
                [c + vec2(-3.0, 2.0), c + vec2(-1.5, -2.5)],
                Stroke::new(1.1, color),
            );
            p.line_segment(
                [c + vec2(3.0, 2.0), c + vec2(1.5, -2.5)],
                Stroke::new(1.1, color),
            );
            p.line_segment(
                [c + vec2(-1.5, -2.5), c + vec2(1.5, -2.5)],
                Stroke::new(1.1, color),
            );
        }
        _ => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(8.0, 8.0)),
                1.0,
                Stroke::new(1.1, color),
                egui::StrokeKind::Inside,
            );
        }
    }
}

fn caption(ui: &Ui, cx: &PanelContext<'_>, body: Rect) {
    let session = common::session(cx.resources);
    let name = session
        .lock()
        .selected_layers
        .first()
        .map(|l| scene::object_label(&query::display_name_of(cx.stage, l)))
        .unwrap_or_default();
    let text = if name.is_empty() {
        format!(
            "{}    {}",
            text("User Perspective"),
            text("Scene Collection")
        )
    } else {
        format!(
            "{}    {} | {name}",
            text("User Perspective"),
            text("Scene Collection")
        )
    };
    ui.painter().text(
        pos2(body.left() + theme::TOOL_W + 10.0, body.top() + 8.0),
        egui::Align2::LEFT_TOP,
        text,
        FontId::proportional(11.0),
        theme::TEXT,
    );
}

const EDGES: [(usize, usize); 12] = [
    (0, 1),
    (2, 3),
    (4, 5),
    (6, 7),
    (0, 2),
    (1, 3),
    (4, 6),
    (5, 7),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
];

pub fn outline(
    painter: &egui::Painter,
    view: &crate::render::View,
    layers: &[bae_anim::EvaluatedLayer],
    selected: &[PrimPath],
) {
    for layer in layers {
        if !selected.iter().any(|p| p == &layer.path) {
            continue;
        }
        let half = match layer.kind {
            LayerKind::Mesh => 100.0,
            LayerKind::Camera => 50.0,
            LayerKind::Light => 36.0,
            _ => 40.0,
        };
        let mut pts = [None; 8];
        for (i, slot) in pts.iter_mut().enumerate() {
            let local = DVec3::new(
                if i & 1 == 0 { -half } else { half },
                if i & 2 == 0 { -half } else { half },
                if i & 4 == 0 { -half } else { half },
            );
            let world = layer.world_matrix.transform_point3(local);
            *slot = view.project(world, true).filter(|p| p.is_finite());
        }
        let stroke = Stroke::new(1.6, theme::ORANGE);
        for (a, b) in EDGES {
            if let (Some(a), Some(b)) = (pts[a], pts[b]) {
                painter.line_segment([a, b], stroke);
            }
        }
    }
}
