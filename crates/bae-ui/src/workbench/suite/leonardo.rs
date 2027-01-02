//! Dedicated chrome for the editing and grading pages. All geometry is in
//! logical points, based on the 1728 × 1003 window in the reference notes.
use super::Workbench;
use crate::{Invocation, action::ids, tr};
use egui::{Align2, Color32 as C, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
pub const TOP: C = C::from_rgb(58, 59, 61);
pub const PANEL: C = C::from_rgb(40, 40, 46);
pub const DARK: C = C::from_rgb(33, 33, 38);
pub const EDGE: C = C::from_gray(9);
pub const BAR: C = C::from_rgb(23, 24, 26);
pub const TEXT: C = C::from_gray(240);
pub const MUTED: C = C::from_rgb(177, 178, 183);
pub const RED: C = C::from_rgb(240, 78, 62);
pub const TOOL: C = C::from_rgb(48, 49, 54);
pub const TOP_H: f32 = 36.;
pub const BOTTOM_H: f32 = 42.;

pub fn label(ui: &Ui, at: Pos2, align: Align2, text: impl ToString, sz: f32, color: C) {
    ui.painter()
        .text(at, align, text, FontId::proportional(sz), color);
}
pub fn center(ui: &Ui, r: Rect, text: impl ToString, sz: f32, color: C) {
    label(ui, r.center(), Align2::CENTER_CENTER, text, sz, color);
}

pub fn title(ui: &Ui, r: Rect, text: &str) -> Rect {
    let (bar, content) = r.split_top_bottom_at_y((r.top() + 24.).min(r.bottom()));
    ui.painter().rect_filled(bar, 0., TOOL);
    label(
        ui,
        bar.left_center() + vec2(10., 0.),
        Align2::LEFT_CENTER,
        tr(text),
        12.,
        TEXT,
    );
    ui.painter()
        .hline(r.x_range(), bar.bottom() - 0.5, Stroke::new(1., EDGE));
    content
}

pub fn child(ui: &mut Ui, r: Rect, id: &str) -> Ui {
    let mut inside = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id)
            .max_rect(r)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    inside.set_clip_rect(r.intersect(ui.clip_rect()));
    inside
}

pub fn button(ui: &Ui, r: Rect, key: &str, name: &str, on: bool) -> egui::Response {
    let hit = ui
        .interact(r, ui.id().with((key, name)), Sense::click())
        .on_hover_text(tr(name));
    if on || hit.hovered() {
        ui.painter().rect_filled(
            r.shrink(1.),
            3.,
            if on {
                C::from_gray(25)
            } else {
                C::from_gray(73)
            },
        );
    }
    let ink = if on || hit.hovered() { TEXT } else { MUTED };
    glyph(ui, r.center(), key, ink, 1.);
    hit
}

// Shared vector primitives keep the icons legible at fractional DPI.
pub fn glyph(ui: &Ui, c: Pos2, key: &str, ink: C, k: f32) {
    let p = ui.painter();
    let q = |x: f32, y: f32| c + vec2(x, y) * k;
    let pen = Stroke::new(1.35 * k, ink);
    let path = |pts: &[(f32, f32)]| {
        p.add(egui::Shape::line(
            pts.iter().map(|(x, y)| q(*x, *y)).collect(),
            pen,
        ));
    };
    let line = |x, y, u, v| {
        p.line_segment([q(x, y), q(u, v)], pen);
    };
    let ring = |x, y, r: f32| {
        p.circle_stroke(q(x, y), r * k, pen);
    };
    let dot = |x, y, r: f32| {
        p.circle_filled(q(x, y), r * k, ink);
    };
    let block = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_min_size(q(x, y), vec2(w, h) * k),
            1.,
            pen,
            StrokeKind::Middle,
        );
    };
    let play = |a: f32| {
        p.add(egui::Shape::convex_polygon(
            vec![q(-4. * a, -6.), q(6. * a, 0.), q(-4. * a, 6.)],
            ink,
            Stroke::NONE,
        ));
    };
    match key {
        "open" => path(&[
            (-9., 6.),
            (-9., -6.),
            (-3., -6.),
            (-1., -4.),
            (8., -4.),
            (8., -1.),
            (-5., -1.),
            (-9., 6.),
            (6., 6.),
            (9., -1.),
        ]),
        "save" => {
            block(-7., -7., 14., 14.);
            block(-4., 1., 8., 6.);
            line(-3., -4., 3., -4.);
        }
        "gallery" | "photo" => {
            block(-9., -6., 18., 12.);
            dot(4., -2., 1.5);
            path(&[(-8., 4.), (-3., -1.), (1., 3.), (4., 1.), (8., 4.)]);
        }
        "media" | "clips" => {
            block(-9., -6., 18., 12.);
            for x in [-6., 0., 6.] {
                dot(x, -4., 0.9);
                dot(x, 4., 0.9);
            }
            line(-4., -2., -4., 2.);
            line(4., -2., 4., 2.);
        }
        "cut" => {
            ring(-5., 4., 2.7);
            ring(5., 4., 2.7);
            line(-4., 2., 8., -6.);
            line(4., 2., -8., -6.);
        }
        "timeline" | "edit" => {
            for (x, y, w) in [
                (-9., -7., 12.),
                (-9., -1., 6.),
                (0., -1., 9.),
                (-5., 5., 14.),
            ] {
                block(x, y, w, 2.);
            }
        }
        "fusion" | "nodes" => {
            for (x, y) in [(-9., -6.), (-2., 3.), (4., -6.)] {
                block(x, y, 5., 4.);
            }
            path(&[(-6., -2.), (-6., 5.), (-2., 5.)]);
            path(&[(3., 5.), (7., 5.), (7., -2.)]);
        }
        "color" | "wheels" => {
            ring(0., 0., 8.);
            for i in 0..8 {
                let a = std::f32::consts::TAU * i as f32 / 8.;
                line(a.cos() * 3., a.sin() * 3., a.cos() * 7., a.sin() * 7.);
            }
            ring(0., 0., 2.);
        }
        "audio" => {
            for (x, h) in [(-8., 2.), (-4., 5.), (0., 8.), (4., 3.), (8., 6.)] {
                line(x, -h, x, h);
            }
        }
        "deliver" => {
            path(&[(-8., 1.), (-8., 6.), (8., 6.), (8., 1.)]);
            line(0., 2., 0., -8.);
            path(&[(-5., -3.), (0., -8.), (5., -3.)]);
        }
        "home" => {
            path(&[
                (-9., 0.),
                (0., -8.),
                (9., 0.),
                (6., 0.),
                (6., 7.),
                (-6., 7.),
                (-6., 0.),
                (-9., 0.),
            ]);
            block(-1.5, 2., 3., 5.);
        }
        "settings" | "fx" => {
            ring(0., 0., 5.5);
            ring(0., 0., 2.);
            for i in 0..8 {
                let a = std::f32::consts::TAU * i as f32 / 8.;
                line(a.cos() * 6., a.sin() * 6., a.cos() * 8., a.sin() * 8.);
            }
        }
        "pointer" => path(&[
            (-6., -8.),
            (7., 0.),
            (1., 1.),
            (4., 7.),
            (1., 8.),
            (-2., 2.),
            (-6., 6.),
            (-6., -8.),
        ]),
        "chain" => {
            ring(-4., 0., 5.);
            ring(4., 0., 5.);
            line(-3., 0., 3., 0.);
        }
        "magnet" => {
            path(&[
                (-7., -7.),
                (-7., 2.),
                (-4., 6.),
                (4., 6.),
                (7., 2.),
                (7., -7.),
                (3., -7.),
                (3., 2.),
                (-3., 2.),
                (-3., -7.),
                (-7., -7.),
            ]);
            line(-7., -3., -3., -3.);
            line(7., -3., 3., -3.);
        }
        "play" => play(1.),
        "reverse" => play(-1.),
        "next" => {
            play(1.);
            line(8., -6., 8., 6.);
        }
        "prev" => {
            play(-1.);
            line(-8., -6., -8., 6.);
        }
        "stop" => {
            p.rect_filled(Rect::from_center_size(c, vec2(10., 10.) * k), 1., ink);
        }
        "reset" | "loop" => {
            let v = (0..23)
                .map(|i| {
                    let a = 0.25 * i as f32 - 1.6;
                    q(6. * a.cos(), 6. * a.sin())
                })
                .collect();
            p.add(egui::Shape::line(v, pen));
            path(&[(-3., -9.), (1., -6.), (-3., -3.)]);
        }
        "picker" => {
            path(&[
                (-7., 7.),
                (-5., 2.),
                (4., -7.),
                (7., -4.),
                (-2., 5.),
                (-7., 7.),
            ]);
            line(0., -6., 6., 0.);
        }
        "curve" => {
            path(&[(-8., -7.), (-8., 7.), (8., 7.)]);
            path(&[(-8., 5.), (-3., 4.), (3., -4.), (8., -6.)]);
            dot(3., -4., 1.8);
        }
        "scope" => {
            block(-9., -7., 18., 14.);
            path(&[
                (-8., 3.),
                (-5., 0.),
                (-3., 3.),
                (0., -4.),
                (4., 2.),
                (7., -2.),
            ]);
        }
        "key" => {
            ring(-5., 0., 4.);
            path(&[(-1., 0.), (8., 0.), (8., 4.)]);
            line(4., 0., 4., 3.);
        }
        "track" => {
            ring(0., 0., 6.);
            line(-9., 0., 9., 0.);
            line(0., -9., 0., 9.);
        }
        "blur" => {
            path(&[
                (0., -8.),
                (-5., 0.),
                (-5., 4.),
                (-2., 7.),
                (2., 7.),
                (5., 4.),
                (5., 0.),
                (0., -8.),
            ]);
            line(-2., 2., 0., 4.);
        }
        "mixer" | "bars" => {
            for (x, y) in [(-6., 3.), (0., -3.), (6., 1.)] {
                line(x, -7., x, 7.);
                block(x - 2., y - 1., 4., 2.);
            }
        }
        "rgb" | "log" => {
            ring(-4., 3., 4.6);
            ring(4., 3., 4.6);
            ring(0., -3.5, 4.6);
        }
        "stereo" => {
            ring(-4., 0., 5.2);
            ring(4., 0., 5.2);
        }
        "mask" => {
            ring(0., -4., 3.);
            path(&[(-7., 7.), (-5., 2.), (0., 0.), (5., 2.), (7., 7.)]);
        }
        "fullscreen" => {
            for x in [-1., 1.] {
                for y in [-1., 1.] {
                    line(3. * x, 7. * y, 7. * x, 7. * y);
                    line(7. * x, 7. * y, 7. * x, 3. * y);
                }
            }
        }
        "window" => {
            ring(0., 0., 6.);
            for (x, y) in [(0., -6.), (0., 6.), (-6., 0.), (6., 0.)] {
                dot(x, y, 2.);
            }
        }
        "motion" => {
            line(-9., -4., 0., -4.);
            line(-7., 0., -3., 0.);
            line(-9., 4., 0., 4.);
            ring(4., 0., 5.);
        }
        "resize" => {
            block(-7., -6., 14., 12.);
            block(-7., 0., 7., 6.);
            path(&[(1., -4.), (5., -4.), (5., 0.)]);
            line(5., -4., 0., 1.);
        }
        "slice" => {
            for x in [-7., -2., 3.] {
                path(&[(x, -7.), (x + 3., -2.), (x, 7.)]);
            }
        }
        "warp" => {
            for x in [-7., 0., 7.] {
                path(&[(x, -7.), (x * 0.55, 0.), (x, 7.)]);
                path(&[(-7., x), (0., x * 0.55), (7., x)]);
            }
        }
        "raw" => {
            block(-9., -5., 18., 11.);
            ring(0., 0., 3.3);
            line(-3., -7., 3., -7.);
        }
        "diamond" => path(&[(-7., 0.), (0., -7.), (7., 0.), (0., 7.), (-7., 0.)]),
        "info" => {
            ring(0., 0., 8.);
            dot(0., -3., 1.);
            line(0., 0., 0., 4.);
        }
        "plus" => {
            line(0., -6., 0., 6.);
            line(-6., 0., 6., 0.);
        }
        "dots" => {
            for x in [-5., 0., 5.] {
                dot(x, 0., 1.3);
            }
        }
        "split" => {
            block(-8., -6., 16., 12.);
            line(0., -6., 0., 6.);
        }
        "hdr" => {
            label(ui, c, Align2::CENTER_CENTER, "HDR", 10., ink);
        }
        _ => {
            for x in [-8., 1.] {
                for y in [-7., 1.] {
                    block(x, y, 7., 6.);
                }
            }
        }
    }
}
pub fn translations() {
    crate::i18n::register(&[
        ("Selection mode", "选择模式"),
        ("Dynamic trim", "动态修剪模式"),
        ("Trim edit mode", "修剪编辑模式"),
        ("Blade edit mode", "刀片编辑模式"),
        ("Snapping", "吸附"),
        ("Gallery", "画廊"),
        ("LUT library", "LUT 库"),
        ("Media pool", "媒体池"),
        ("Quick export", "快捷导出"),
        ("Edit timeline", "时间线"),
        ("Nodes", "节点"),
        ("Effects library", "特效库"),
        ("Lightbox", "光箱"),
        ("Inspector", "检查器"),
        ("Metadata", "元数据"),
        ("Mixer", "调音台"),
        ("Sound library", "音响素材库"),
        ("Index", "索引"),
        ("Project manager", "项目管理器"),
        ("Project settings", "项目设置"),
        ("Scopes", "示波器"),
        ("Parade", "分量图"),
        ("Keyframes", "关键帧"),
    ]);
}

impl Workbench {
    pub(in crate::workbench) fn leo_bar(
        &mut self,
        ui: &Ui,
        r: Rect,
        name: &str,
        dirty: bool,
        caption: bool,
        color: bool,
    ) {
        ui.painter().rect_filled(r, 0., TOP);
        if !caption {
            crate::titlebar::page_controls(ui, r, dirty);
        }
        let k = (r.width() / 1728.).min(1.0);
        let items: &[(f32, f32, &str, &str, &str)] = if color {
            &[
                (95., 65., "gallery", "Gallery", "grade.stills"),
                (175., 75., "tiles", "LUT library", ""),
                (265., 77., "media", "Media pool", "grade.pool"),
                (357., 59., "clips", "Clips", "grade.clips"),
                (1284., 89., "deliver", "Quick export", "export"),
                (1388., 77., "timeline", "Edit timeline", "leonardo"),
                (1480., 65., "nodes", "Nodes", "grade.nodes"),
                (1560., 77., "fx", "Effects library", "edit_effects"),
                (1652., 65., "tiles", "Lightbox", ""),
            ]
        } else {
            &[
                (144., 77., "media", "Media pool", "grade.pool"),
                (236., 77., "fx", "Effects library", "edit_effects"),
                (328., 65., "timeline", "Index", ""),
                (408., 101., "audio", "Sound library", ""),
                (524., 77., "diamond", "Keyframes", ""),
                (1303., 89., "deliver", "Quick export", "export"),
                (1407., 77., "mixer", "Mixer", "edit_meters"),
                (1499., 77., "info", "Metadata", ""),
                (1591., 77., "bars", "Inspector", "edit_effect_controls"),
            ]
        };
        // Reserve the project title and its two controls. Pack buttons from
        // the outside in, keeping the measured positions where text fits.
        let mid = r.center();
        let extra = if color { 300. } else { 218. };
        let limit = (132. * k).max(56.);
        let size = 11.5 * k.max(0.9);
        let mut left = (items[0].0 * k).max(62.) + r.left();
        let last = items.last().unwrap();
        let mut right =
            r.right() - ((1728. - last.0 - last.1) * k + if color { 34. } else { 0. }).max(42.);
        let split = items.partition_point(|item| item.0 < 1100.);
        let gap = (15. * k).clamp(4., 15.);
        let slots = items
            .iter()
            .map(|&(_, w, _, text, _)| {
                let galley = ui.painter().layout_no_wrap(
                    tr(text).to_owned(),
                    FontId::proportional(size),
                    TEXT,
                );
                (w * k).max(galley.size().x.ceil() + 34.)
            })
            .collect::<Vec<_>>();
        let mut gaps = [gap; 2];
        let room = [mid.x - extra * k - 20. - left, right - mid.x - limit - 8.];
        let mut words = [false; 2];
        for (i, widths) in [&slots[..split], &slots[split..]].into_iter().enumerate() {
            let available = (room[i] - widths.iter().sum::<f32>()) / (widths.len() - 1) as f32;
            words[i] = k >= 0.76 && available >= 3.;
            gaps[i] = if words[i] { gap.min(available) } else { 4. };
        }
        for i in (0..split).chain((split..items.len()).rev()) {
            let (_, _, icon, text, dest) = items[i];
            if r.width() < 1000. && matches!(icon, "audio" | "diamond" | "info" | "deliver") {
                continue;
            }
            let group = usize::from(i >= split);
            let width = if words[group] { slots[i] } else { 30. };
            let x = if i < split {
                let x = left;
                left += width + gaps[group];
                x
            } else {
                right -= width + gaps[group];
                right + gaps[group]
            };
            let cell = Rect::from_min_size(pos2(x, r.top() + 3.), vec2(width, 30.));
            let hit = ui
                .interact(cell, ui.id().with(("page", text)), Sense::click())
                .on_hover_text(tr(text));
            let on = matches!(
                dest,
                "grade.stills" | "grade.clips" | "grade.nodes" | "edit_effect_controls"
            ) || (!color && dest == "grade.pool");
            if on || hit.hovered() {
                ui.painter()
                    .rect_filled(cell, 4., if hit.hovered() { TOOL } else { PANEL });
            }
            let ink = if on || hit.hovered() {
                TEXT
            } else {
                C::from_gray(207)
            };
            if words[group] {
                glyph(ui, cell.left_center() + vec2(13., 0.), icon, ink, 0.87);
                label(
                    ui,
                    cell.center() + vec2(10., 0.),
                    Align2::CENTER_CENTER,
                    tr(text),
                    size,
                    ink,
                );
            } else {
                glyph(ui, cell.center(), icon, ink, 0.85);
            }
            if hit.clicked() {
                match dest {
                    "" => self.unfinished(),
                    "export" => {
                        self.switch_workspace("leonardo_deliver");
                    }
                    "leonardo" => {
                        self.switch_workspace("leonardo");
                    }
                    id => {
                        let key = crate::PanelId::new(id);
                        if self.dock.contains(&key) {
                            self.dock.focus_panel(&key);
                        } else {
                            self.unfinished();
                        }
                    }
                }
            }
        }
        if r.width() > 790. {
            for (n, (key, text, id)) in [
                ("open", "Open Project", ids::OPEN_PROJECT),
                ("save", "Save As", ids::SAVE_AS),
            ]
            .into_iter()
            .enumerate()
            {
                let cell = Rect::from_center_size(
                    mid + vec2((-extra + n as f32 * 36.) * k, 0.),
                    vec2(32. * k, 28.),
                );
                if button(ui, cell, key, text, false).clicked() {
                    self.requests.invocations.push(Invocation::new(id));
                }
            }
        }
        let clip = Rect::from_center_size(mid, vec2(limit * 2., r.height()));
        ui.painter_at(clip).text(
            mid,
            Align2::CENTER_CENTER,
            name,
            FontId::proportional(12.5),
            TEXT,
        );
    }
    pub(in crate::workbench) fn leo_pages(&mut self, ui: &Ui, r: Rect) {
        ui.painter().rect_filled(r, 0., BAR);
        label(
            ui,
            r.left_center() + vec2(20., 0.),
            Align2::LEFT_CENTER,
            "rimfx",
            17.,
            C::from_gray(203),
        );
        let w = ((r.width() - 192.) / 8.).clamp(38., 102.);
        for (n, (icon, text, id)) in [
            ("media", "Media page", ""),
            ("photo", "Photo page", ""),
            ("cut", "Cut page", ""),
            ("edit", "Edit page", "leonardo"),
            ("fusion", "Fusion", ""),
            ("color", "Color page", "leonardo_color"),
            ("audio", "Fairlight", ""),
            ("deliver", "Deliver", "leonardo_deliver"),
        ]
        .into_iter()
        .enumerate()
        {
            let cell = Rect::from_center_size(
                r.center() + vec2((n as f32 - 3.5) * w, 0.),
                vec2(w, r.height()),
            );
            let hit = ui.interact(cell, ui.id().with(("leo-page", n)), Sense::click());
            let active = self.active == id;
            if active || hit.hovered() {
                ui.painter()
                    .rect_filled(cell, 0., if active { C::BLACK } else { PANEL });
            }
            if active {
                ui.painter()
                    .hline(cell.x_range(), cell.top() + 1., Stroke::new(2., RED));
            }
            let ink = if active || hit.hovered() { TEXT } else { MUTED };
            glyph(ui, cell.center() - vec2(0., 7.), icon, ink, 1.);
            label(
                ui,
                cell.center() + vec2(0., 11.),
                Align2::CENTER_CENTER,
                tr(text),
                11.,
                ink,
            );
            if hit.clicked() && !self.switch_workspace(id) {
                self.unfinished();
            }
        }
        for (x, key, text) in [
            (84., "home", "Project manager"),
            (35., "settings", "Project settings"),
        ] {
            if button(
                ui,
                Rect::from_center_size(r.right_center() - vec2(x, 0.), vec2(29., 29.)),
                key,
                text,
                false,
            )
            .clicked()
            {
                if key == "home" {
                    self.requests
                        .invocations
                        .push(Invocation::new(ids::OPEN_PROJECT));
                } else {
                    self.requests
                        .invocations
                        .push(Invocation::new(crate::settings::ACTION));
                }
            }
        }
    }
}

pub type Viewer = bae_actions::viewer::Viewer<egui::TextureId>;

pub fn viewer(ctx: &egui::Context) -> Viewer {
    ctx.data(|d| d.get_temp(egui::Id::new("program.viewer")))
        .unwrap_or_default()
}

pub fn set_viewer(ctx: &egui::Context, state: Viewer) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("program.viewer"), state));
    ctx.request_repaint();
}

/// The dock stays mounted. Leaving the presentation restores the previous window mode.
pub fn present(ctx: &egui::Context) {
    let mut state = viewer(ctx);
    state.present(ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)));
    set_viewer(ctx, state);
    // An unattended tour must not switch the user's desktop or take focus.
    if std::env::var_os("BETTER_TOUR").is_none() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
    }
}

pub(crate) fn presenting(ctx: &egui::Context, modal: bool) -> bool {
    let mut state = viewer(ctx);
    let toggle = active(ctx) && !modal && super::input::profile(4).pressed(ctx, "viewer.cinema");
    if !state.presenting() {
        if toggle {
            present(ctx);
        }
        return toggle;
    }
    let leave = !active(ctx) || toggle;
    if leave && let Some(previous) = state.leave() {
        set_viewer(ctx, state);
        if std::env::var_os("BETTER_TOUR").is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(previous));
        }
    }
    state.presenting()
}

pub fn active(ctx: &egui::Context) -> bool {
    super::workspace(ctx).is_some_and(|s| s.starts_with("leonardo"))
}
pub(crate) fn pane(ui: &Ui, r: Rect, id: &str) -> Rect {
    ui.painter().rect_filled(r, 0., PANEL);
    match id {
        "grade.pool" => title(ui, r, "Media pool"),
        "edit_effect_controls" => title(ui, r, "Inspector"),
        "edit_effects" => title(ui, r, "Effects library"),
        "edit_meters" => title(ui, r, "Mixer"),
        "pr.export" => title(ui, r, "Deliver"),
        _ => r,
    }
}
