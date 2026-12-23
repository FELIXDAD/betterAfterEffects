//! Compact title bar drawn by the app, like AE on macOS.
//!
//! The window keeps its native frame (rounded corners, shadow, edge resizing)
//! but hides the system title and traffic lights; we draw AE 26's 24pt bar
//! (23pt plus a 1pt line) with its traffic lights and the document title. Window actions go
//! through `ViewportCommand`s. On other platforms the native title bar stays
//! and [`show`] draws nothing.

use egui::{
    Color32, CursorIcon, Id, PointerButton, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2,
    ViewportBuilder, ViewportCommand, pos2, vec2,
};

use crate::a11y::Accessible as _;
use crate::theme::{self, color, metrics};

/// Measured from AE 26.2 on macOS 26 at 1x (points).
mod geom {
    pub const LIGHT_RADIUS: f32 = 5.0;
    pub const LIGHT_Y: f32 = 13.0;
    pub const LIGHT_X0: f32 = 13.0;
    pub const LIGHT_STEP: f32 = 17.0;
    /// Cap height 8pt on the baseline 16pt below the top, like AE's title.
    pub const TITLE_FONT: f32 = 11.4;
    pub const TITLE_BASELINE: f32 = 16.0;
    /// The 1pt line between the title bar and the toolbar.
    pub const LINE: f32 = 1.0;
}

/// Height reserved for the title bar on this platform.
pub fn height() -> f32 {
    if cfg!(target_os = "macos") {
        metrics::TITLE_BAR_H
    } else {
        0.0
    }
}

/// Window settings that hide the system title bar on macOS while keeping a
/// native, resizable window.
pub fn viewport_builder(title: &str) -> ViewportBuilder {
    without_system_bar(ViewportBuilder::default().with_title(title))
}

/// Hides the system title bar of `builder`'s window on macOS.
pub(crate) fn without_system_bar(builder: ViewportBuilder) -> ViewportBuilder {
    if cfg!(target_os = "macos") {
        builder
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false)
            .with_titlebar_buttons_shown(false)
    } else {
        builder
    }
}

/// The title's color and the top edge's highlight in appearance `a`. In
/// Light the title is strong text (AE's dim title gray would be under 3.5:1
/// on the light bar).
fn ink(a: theme::Appearance) -> (Color32, Color32) {
    match a {
        theme::Appearance::Light => (
            color::TEXT_STRONG,
            theme::title_gray(color::TITLE_HIGHLIGHT, a),
        ),
        theme::Appearance::Darkest | theme::Appearance::Dark => {
            (color::TITLE_TEXT, color::TITLE_HIGHLIGHT)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Light {
    Close,
    Minimize,
    Zoom,
}

/// Draw the title bar at the top of `ui` and handle window actions.
/// `dirty` shows the unsaved-changes dot in the close button.
pub fn show(ui: &mut Ui, title: &str, dirty: bool) -> Response {
    let h = height();
    let full = ui.max_rect();
    let rect = Rect::from_min_size(full.min, vec2(full.width(), h));
    if h <= 0.0 {
        return ui.allocate_rect(rect, Sense::hover());
    }
    let bar = ui
        .allocate_rect(rect, Sense::click_and_drag())
        .labeled(egui::WidgetType::Other, title);
    let p = ui.painter();
    let (text, highlight) = ink(theme::appearance());
    crate::theme::bar_fill(p, rect, color::TITLE_BAR);
    p.hline(
        rect.x_range(),
        rect.top() + 0.25,
        Stroke::new(0.5, highlight),
    );
    p.rect_filled(
        Rect::from_min_max(pos2(rect.left(), rect.bottom() - geom::LINE), rect.max),
        0.0,
        color::TITLE_LINE,
    );

    let galley = p.layout_no_wrap(title.to_owned(), theme::font(geom::TITLE_FONT), text);
    let tx = rect.center().x - galley.size().x / 2.0;
    let ty = rect.top() + geom::TITLE_BASELINE - theme::baseline_offset(&galley);
    p.galley(pos2(tx, ty), galley, text);

    window_actions(ui, &bar, dirty);
    bar
}

/// The title bar of a floating panel window with [`without_system_bar`], at
/// the top of `rect`: AE's shows only the three buttons, on a plain strip.
/// `title` is what screen readers say. Returns what is left of `rect`.
pub(crate) fn show_floating(ui: &Ui, rect: Rect, title: &str) -> Rect {
    let (strip, rest) = rect.split_top_bottom_at_y(rect.top() + height());
    if strip.is_positive() {
        let id = Id::new("bae-floating-titlebar");
        let bar = ui
            .interact(strip, id, Sense::click_and_drag())
            .labeled(egui::WidgetType::Other, title);
        crate::theme::bar_fill(ui.painter(), strip, color::FLOATING_BAR);
        window_actions(ui, &bar, false);
    }
    rest
}

/// The traffic lights in title bar `bar`, and what they and the bar do.
fn window_actions(ui: &Ui, bar: &Response, dirty: bool) {
    let rect = bar.rect;
    let (focused, fullscreen, maximized) = ui.input(|i| {
        let v = i.viewport();
        (
            v.focused.unwrap_or(true),
            v.fullscreen.unwrap_or(false),
            v.maximized.unwrap_or(false),
        )
    });

    // Hovering any light reveals the glyphs on all three, as on macOS.
    let group = Rect::from_min_max(
        pos2(rect.left() + 2.0, rect.top()),
        pos2(
            rect.left() + geom::LIGHT_X0 + 2.0 * geom::LIGHT_STEP + 7.0,
            rect.bottom(),
        ),
    );
    let group_hovered = ui.rect_contains_pointer(group);
    let mut clicked = None;
    for (i, light) in [Light::Close, Light::Minimize, Light::Zoom]
        .into_iter()
        .enumerate()
    {
        let c = pos2(
            rect.left() + geom::LIGHT_X0 + i as f32 * geom::LIGHT_STEP,
            rect.top() + geom::LIGHT_Y,
        );
        let hit = Rect::from_center_size(c, Vec2::splat(geom::LIGHT_RADIUS * 2.0 + 3.0));
        let name = match light {
            Light::Close => "Close",
            Light::Minimize => "Minimize",
            Light::Zoom => "Zoom",
        };
        let resp = ui
            .interact(hit, Id::new(("bae-titlebar-light", i)), Sense::click())
            .labeled(egui::WidgetType::Button, crate::i18n::tr(name));
        if resp.clicked() {
            clicked = Some(light);
        }
        paint_light(
            ui,
            c,
            light,
            focused || group_hovered,
            group_hovered,
            resp.is_pointer_button_down_on(),
            dirty,
        );
    }

    match clicked {
        Some(Light::Close) => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
        Some(Light::Minimize) => ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true)),
        Some(Light::Zoom) => {
            if ui.input(|i| i.modifiers.alt) {
                ui.ctx()
                    .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
            } else {
                ui.ctx()
                    .send_viewport_cmd(ViewportCommand::Fullscreen(!fullscreen));
            }
        }
        None => {}
    }

    if crate::clicks::double_clicked(bar) {
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if bar.drag_started_by(PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if bar.hovered() && !group_hovered {
        ui.ctx().set_cursor_icon(CursorIcon::Default);
    }
}

/// The close button of a floating panel window drawn by the app (macOS).
pub(crate) fn paint_close_light(ui: &Ui, center: Pos2, hovered: bool, pressed: bool) {
    paint_light(ui, center, Light::Close, true, hovered, pressed, false);
}

fn paint_light(
    ui: &Ui,
    c: Pos2,
    light: Light,
    active: bool,
    glyphs: bool,
    pressed: bool,
    dirty: bool,
) {
    let p = ui.painter();
    let (fill, rim, glyph) = match light {
        Light::Close => (
            color::TRAFFIC_CLOSE,
            Color32::from_rgb(0xf7, 0x1f, 0x23),
            Color32::from_rgb(0x80, 0x2e, 0x30),
        ),
        Light::Minimize => (
            color::TRAFFIC_MIN,
            Color32::from_rgb(0xf0, 0xae, 0x00),
            Color32::from_rgb(0x98, 0x57, 0x12),
        ),
        Light::Zoom => (
            color::TRAFFIC_ZOOM,
            Color32::from_rgb(0x00, 0xad, 0x1b),
            Color32::from_rgb(0x0b, 0x65, 0x0d),
        ),
    };
    let (fill, rim) = if active {
        (fill, rim)
    } else {
        (color::TRAFFIC_IDLE, color::TRAFFIC_IDLE)
    };
    let fill = if pressed {
        theme::lerp(fill, Color32::BLACK, 0.2)
    } else {
        fill
    };
    let r = geom::LIGHT_RADIUS;
    p.circle_filled(c, r, rim);
    p.circle_filled(c, r - 1.0, fill);
    let s = Stroke::new(1.0, glyph);
    if glyphs {
        let d = 2.0;
        match light {
            Light::Close => {
                p.line_segment([c + vec2(-d, -d), c + vec2(d, d)], s);
                p.line_segment([c + vec2(d, -d), c + vec2(-d, d)], s);
            }
            Light::Minimize => {
                p.line_segment([c + vec2(-2.5, 0.0), c + vec2(2.5, 0.0)], s);
            }
            Light::Zoom => {
                // Two small triangles pointing to opposite corners (full screen).
                let a = [
                    c + vec2(-2.4, 1.0),
                    c + vec2(-2.4, -2.4),
                    c + vec2(1.0, -2.4),
                ];
                let b = [c + vec2(2.4, -1.0), c + vec2(2.4, 2.4), c + vec2(-1.0, 2.4)];
                for t in [a, b] {
                    p.add(egui::Shape::convex_polygon(t.to_vec(), glyph, Stroke::NONE));
                }
            }
        }
    } else if dirty && light == Light::Close && active {
        p.circle_filled(c, 2.0, glyph);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{Appearance, adjust, title_gray};

    /// WCAG contrast of two opaque colors.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let luminance = |c: Color32| {
            let [r, g, b] = [c.r(), c.g(), c.b()].map(|v| {
                let v = f32::from(v) / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn the_title_reads_on_the_title_bar_in_every_appearance() {
        for a in [Appearance::Darkest, Appearance::Dark, Appearance::Light] {
            // As drawn: the frame's grays are remapped for the appearance.
            let bar = adjust(title_gray(color::TITLE_BAR, a), a);
            let text = adjust(ink(a).0, a);
            let ratio = contrast(text, bar);
            assert!(ratio >= 4.5, "{a:?}: {text:?} on {bar:?} is {ratio:.2}:1");
        }
    }
}
