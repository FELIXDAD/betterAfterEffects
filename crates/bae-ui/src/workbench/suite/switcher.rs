//! The launch control shares chrome with the current workspace. The six
//! paths use a 16-point grid, and the same paths identify the larger choices.
use super::{FACES, Workbench, leonardo as leo};
use crate::{theme::color as ae, tr};
use egui::{
    Align2, Color32 as C, Context, FontId, Id, Key, Modifiers, Order, Painter, Pos2, Rect, Sense,
    Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};

pub(super) struct Chooser {
    since: f64,
    cursor: usize,
    keyboard: bool,
}

struct Style {
    ink: C,
    surface: C,
    hover: C,
    press: C,
    accent: C,
    radius: u8,
    font: f32,
    shadow: u8,
}
impl Style {
    fn of(index: usize, blender: bool) -> Self {
        if index == 4 {
            return Self {
                ink: C::from_gray(207),
                surface: leo::PANEL,
                hover: leo::TOOL,
                press: leo::DARK,
                accent: leo::RED,
                radius: 4,
                font: 11.5,
                shadow: 13,
            };
        }
        if blender {
            return Self {
                ink: C::from_gray(221),
                surface: C::from_gray(51),
                hover: C::from_gray(73),
                press: C::from_gray(36),
                accent: C::from_rgb(83, 144, 211),
                radius: 5,
                font: 11.,
                shadow: 9,
            };
        }
        Self {
            ink: ae::ICON,
            surface: ae::PANEL,
            hover: ae::HOVER,
            press: ae::BUTTON_ON,
            accent: ae::ACCENT,
            radius: if matches!(index, 1 | 3) { 4 } else { 3 },
            font: if index == 2 { 11. } else { 11.5 },
            shadow: 12,
        }
    }
}

fn icon(p: &Painter, n: usize, c: Pos2, s: f32, ink: C) {
    let pt = |x: f32, y: f32| c + vec2(x, y) * s;
    let pen = Stroke::new(1.25 * s, ink);
    let path = |pts: &[(f32, f32)]| {
        p.add(Shape::line(
            pts.iter().map(|(x, y)| pt(*x, *y)).collect(),
            pen,
        ));
    };
    let ring = |x, y, r: f32| {
        p.circle_stroke(pt(x, y), r * s, pen);
    };
    match n {
        0 => {
            path(&[(-7., -2.5), (0., -6.5), (7., -2.5), (0., 1.5), (-7., -2.5)]);
            path(&[(-5., 1.), (-7., 2.5), (0., 6.5), (7., 2.5), (5., 1.)]);
        }
        1 => {
            let a = pt(-6., 5.);
            let b = pt(-3., -6.);
            let d = pt(6., -5.);
            let h = pt(3., 6.);
            p.line_segment([a, b], Stroke::new(0.82 * s, ink));
            p.line_segment([d, h], Stroke::new(0.82 * s, ink));
            p.add(Shape::line(
                (0..=24)
                    .map(|k| {
                        let t = k as f32 / 24.;
                        let u = 1. - t;
                        a + (b - a) * (3. * u * u * t)
                            + (h - a) * (3. * u * t * t)
                            + (d - a) * (t * t * t)
                    })
                    .collect(),
                Stroke::new(1.55 * s, ink),
            ));
            for e in [a, d] {
                p.rect_filled(Rect::from_center_size(e, vec2(3., 3.) * s), 0., ink);
            }
            for e in [b, h] {
                p.circle_filled(e, 1.35 * s, ink);
            }
        }
        2 => {
            path(&[(0., -5.), (-7., -5.), (-7., 5.), (-3., 5.), (0., -5.)]);
            path(&[(3., -5.), (7., -5.), (7., 5.), (0., 5.), (3., -5.)]);
        }
        3 => {
            p.rect_stroke(
                Rect::from_min_max(pt(-6.5, -6.), pt(6.5, 6.)),
                3.,
                pen,
                StrokeKind::Middle,
            );
            path(&[(-4., 2.), (-1., -2.), (-0.2, 1.8), (3.8, -2.5)]);
        }
        4 => {
            ring(0., -2.8, 4.);
            ring(-3.1, 2.4, 4.);
            ring(3.1, 2.4, 4.);
        }
        _ => {
            path(&[
                (0., -7.),
                (6.4, -3.5),
                (6.4, 3.5),
                (0., 7.),
                (-6.4, 3.5),
                (-6.4, -3.5),
                (0., -7.),
            ]);
            path(&[(-6.4, -3.5), (0., 0.), (6.4, -3.5)]);
            path(&[(0., 0.), (0., 7.)]);
        }
    }
}

impl Workbench {
    pub(in crate::workbench) fn layout_controls(&mut self, ui: &Ui, toolbar: Rect) {
        let style = Style::of(5, self.active == "blender");
        for (page, tip, dx) in [
            ("blend", "AE layout", 86.),
            ("blender", "Blender layout", 54.),
        ] {
            let at = toolbar.right_center() - vec2(dx, 0.);
            let r = Rect::from_center_size(at, vec2(28., 28.));
            let hit = ui
                .interact(r, ui.id().with(("scene.layout", page)), Sense::click())
                .on_hover_text(tr(tip));
            let on = self.active == page;
            let p = ui.painter();
            if on || hit.hovered() {
                p.rect_filled(
                    r,
                    style.radius,
                    if on || hit.is_pointer_button_down_on() {
                        style.press
                    } else {
                        style.hover
                    },
                );
            }
            let ink = if on || hit.hovered() {
                C::WHITE
            } else {
                style.ink
            };
            let pen = Stroke::new(1.25, ink);
            if page == "blend" {
                for (i, (x, w)) in [(-6., 11.), (-3., 10.), (-6., 7.)].into_iter().enumerate() {
                    let y = -5. + i as f32 * 5.;
                    p.rect_stroke(
                        Rect::from_center_size(at + vec2(x + w * 0.5, y), vec2(w, 2.4)),
                        0.5,
                        pen,
                        StrokeKind::Middle,
                    );
                }
            } else {
                let x = vec2(7.6, 4.7);
                let y = vec2(-7.6, 4.7);
                let start = at - (x + y) * 0.5;
                for u in [0., 1. / 3., 2. / 3., 1.] {
                    for (a, b) in [(x, y), (y, x)] {
                        let origin = start + a * u;
                        p.line_segment([origin, origin + b], Stroke::new(1.05, ink));
                    }
                }
            }
            if hit.clicked() {
                self.switch_workspace(page);
            }
        }
    }

    pub(in crate::workbench) fn chooser_open(&self) -> bool {
        self.suite.as_ref().is_some_and(|s| s.chooser.is_some())
    }
    pub(super) fn chooser_key(&mut self, ctx: &Context) -> bool {
        let Some(nav) = self.suite.as_mut() else {
            return false;
        };
        let Some(open) = &mut nav.chooser else {
            return false;
        };
        let key = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        if key(Key::Escape) {
            nav.chooser = None;
            return true;
        }
        if key(Key::ArrowLeft) {
            open.cursor = (open.cursor + 5) % 6;
            open.keyboard = true;
        }
        if key(Key::ArrowRight) {
            open.cursor = (open.cursor + 1) % 6;
            open.keyboard = true;
        }
        let direct = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
        ]
        .into_iter()
        .position(key);
        if let Some(i) = direct.or_else(|| key(Key::Enter).then_some(open.cursor)) {
            nav.chooser = None;
            self.choose(i);
        }
        true
    }

    pub(in crate::workbench) fn face_control(&mut self, ui: &mut Ui, toolbar: Rect, reduce: bool) {
        let now = ui.input(|i| i.time);
        let index = self.suite_index();
        let style = Style::of(index, self.active == "blender");
        let anchor = toolbar.right_center() - vec2(22., 0.);
        let button = Rect::from_center_size(anchor, vec2(28., toolbar.height().min(28.)));
        let id = Id::new("suite.switcher");
        let hit = ui.interact(button, id, Sense::click());
        let open = self.chooser_open();
        if hit.hovered() || open {
            let fill = if open || hit.is_pointer_button_down_on() {
                style.press
            } else {
                style.hover
            };
            ui.painter().rect_filled(button, style.radius, fill);
        }
        icon(
            ui.painter(),
            index,
            anchor,
            1.,
            if open || hit.hovered() {
                C::WHITE
            } else {
                style.ink
            },
        );
        if !open {
            let tip = if cfg!(target_os = "macos") {
                "Switch application ⌘⌥1–6"
            } else {
                "Switch application Ctrl+Alt+1–6"
            };
            hit.clone().on_hover_text(tr(tip));
        }
        let nav = self.suite.as_mut().unwrap();
        let dragging = egui::DragAndDrop::has_payload_of_type::<crate::drag::ItemDrag>(ui.ctx())
            && ui.input(|i| i.pointer.primary_down());
        let pointer = ui.ctx().pointer_interact_pos().filter(|_| dragging);
        let mut hover = |slot: usize, rect: Rect| {
            if !pointer.is_some_and(|p| rect.contains(p)) {
                if nav.hover.is_some_and(|(i, _)| i == slot) {
                    nav.hover = None;
                }
                return false;
            }
            crate::drag::accept(ui.ctx());
            let start = nav
                .hover
                .filter(|(i, _)| *i == slot)
                .map_or(now, |(_, t)| t);
            nav.hover = Some((slot, start));
            let left = 0.4 - (now - start);
            if left > 0. {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs_f64(left));
                return false;
            }
            nav.hover = None;
            true
        };
        if hit.clicked() || (!open && hover(FACES.len(), button)) {
            nav.chooser = (!open).then_some(Chooser {
                since: now,
                cursor: index,
                keyboard: false,
            });
        }
        let Some(menu) = &mut nav.chooser else {
            return;
        };
        let width = (toolbar.width() - 16.).min(728.);
        let bounds = Rect::from_min_size(
            pos2(toolbar.right() - width - 8., toolbar.bottom() + 3.),
            vec2(width, 75.),
        );
        let outside = ui.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| !button.contains(p) && !bounds.contains(p))
        });
        if outside {
            nav.chooser = None;
            return;
        }
        let t = if reduce {
            1.
        } else {
            ((now - menu.since) / 0.18).clamp(0., 1.) as f32
        };
        let a = 7. * t;
        let progress = (1. - (1. + a) * (-a).exp()) / (1. - 8. * (-7f32).exp());
        if t < 1. {
            ui.ctx().request_repaint();
        }
        let mut selected = None;
        egui::Area::new(id.with("choices"))
            .fixed_pos(bounds.min)
            .order(Order::Foreground)
            .movable(false)
            .fade_in(false)
            .constrain(false)
            .default_size(bounds.size())
            .show(ui.ctx(), |ui| {
                ui.set_min_size(bounds.size());
                let p = ui.painter();
                let k = 0.15 + 0.85 * progress;
                let origin = anchor + (bounds.min - anchor) * k;
                let panel = Rect::from_min_size(origin, bounds.size() * k);
                let mut paint = p.clone();
                paint.set_clip_rect(ui.ctx().content_rect());
                paint.set_opacity(progress);
                let shadow = egui::Shadow {
                    offset: [0, 4],
                    blur: style.shadow,
                    spread: 0,
                    color: C::from_black_alpha(140),
                };
                paint.add(shadow.as_shape(panel, style.radius));
                paint.rect_filled(panel, style.radius, style.surface);
                paint.rect_stroke(
                    panel,
                    style.radius,
                    Stroke::new(1., C::from_white_alpha(34)),
                    StrokeKind::Inside,
                );
                let cell = (width - 12.) / 6.;
                let font = style.font.min(cell / 9.3);
                for (i, (_, name, _)) in FACES.iter().enumerate() {
                    let start = vec2(6. + i as f32 * cell, 6.);
                    let size = vec2(cell - 1., 63.);
                    let target = Rect::from_min_size(bounds.min + start, size);
                    let r = Rect::from_min_size(origin + start * k, size * k);
                    let res = ui
                        .interact(target, id.with(i), Sense::click())
                        .on_hover_text(super::input::profile(i).destination_label());
                    if res.hovered() && ui.input(|i| i.pointer.delta().length_sq() > 0.) {
                        menu.cursor = i;
                        menu.keyboard = false;
                    }
                    if res.clicked() || hover(i, target) {
                        selected = Some(i);
                    }
                    let cursor = if menu.keyboard {
                        menu.cursor == i
                    } else {
                        res.hovered() || pointer.is_some_and(|p| target.contains(p))
                    };
                    if i == index || cursor {
                        paint.rect_filled(
                            r,
                            style.radius,
                            if cursor { style.hover } else { style.press },
                        );
                    }
                    let ink = if i == index {
                        style.accent
                    } else if cursor {
                        C::WHITE
                    } else {
                        style.ink
                    };
                    icon(&paint, i, r.center() - vec2(0., 9.) * k, 1.33 * k, ink);
                    paint.text(
                        r.center() + vec2(0., 15.) * k,
                        Align2::CENTER_CENTER,
                        name,
                        FontId::proportional(font * k),
                        ink,
                    );
                    if cursor && menu.keyboard {
                        paint.rect_stroke(
                            r,
                            style.radius,
                            Stroke::new(1., style.accent),
                            StrokeKind::Inside,
                        );
                    }
                }
            });
        if let Some(i) = selected {
            nav.chooser = None;
            nav.hover = None;
            self.choose(i);
        }
    }
}
