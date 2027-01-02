//! The toolbar, and the option bar of the tool in use.

use bae_ui::i18n::tr;
use bae_ui::theme::color;
use bae_ui::{Accessible as _, Binding, Panel, PanelContext, PanelSpawn, TabInfo};
use bae_ui_panels::table::{self, Is, Part, Side, Step, Value as Shown, Window, tool_keys};
use egui::{Color32, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::state::{self, SharedPhoto};
use crate::windows;

/// The action of the tools' keys: `{"id": …}`.
pub const CHOOSE: &str = "photo.tool";
/// The panels.
pub const TOOLS: &str = "ps.tools";
pub const OPTIONS: &str = "ps.options";
pub const RAIL: &str = "ps.rail";
pub struct PanelRail;

impl Panel for PanelRail {
    fn tab(&self, _: &PanelContext<'_>) -> TabInfo {
        TabInfo {
            min_size: vec2(32., 70.),
            ..TabInfo::new(tr("History"))
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let r = ui.max_rect();
        let ink = color::ICON;
        ui.painter().rect_filled(r, 0., color::PANEL);
        for (i, (label, id)) in [
            ("History", crate::history::HISTORY),
            ("Actions", "ps.actions"),
        ]
        .into_iter()
        .enumerate()
        {
            let c = r.center_top() + vec2(0., 25. + i as f32 * 27.);
            let b = Rect::from_center_size(c, vec2(26., 24.));
            let hit = ui
                .interact(b, ui.id().with(id), Sense::click())
                .on_hover_text(tr(label));
            let p = ui.painter();
            if hit.hovered() {
                p.rect_filled(b, 3., color::HOVER);
            }
            let stroke = Stroke::new(1.35, ink);
            if i == 0 {
                p.circle_stroke(c, 7., stroke);
                p.line_segment([c - vec2(0., 4.), c], stroke);
                p.line_segment([c, c + vec2(3., 2.)], stroke);
            } else {
                p.add(egui::Shape::convex_polygon(
                    vec![c + vec2(-4., -7.), c + vec2(7., 0.), c + vec2(-4., 7.)],
                    ink,
                    Stroke::NONE,
                ));
            }
            if hit.clicked() {
                cx.open_panel(id);
            }
        }
    }
}
pub const DEFAULT_COLORS: &str = "photo.default_colors";
pub const SWAP_COLORS: &str = "photo.swap_colors";

// (The other tools can be chosen, and their options looked at.)
// Covers in part: `ps:tool/handTool`, `ps:tool/zoomTool`, `ps:tool/rotateTool`: not compared with Photoshop in a window yet

pub fn keys(window: &Window) -> Vec<Binding> {
    tool_keys(window, CHOOSE)
}

fn tool(id: &str) -> Option<&'static Part> {
    let mut found = None;
    if let Some(window) = windows::tables().get(TOOLS) {
        window.each(&mut |part| {
            if part.id == id && part.kind == table::Kind::Tool {
                found = Some(part);
            }
        });
    }
    found
}

pub fn choose(cx: &PanelContext<'_>, id: &str) {
    if let Some(tool) = tool(id) {
        state::of(cx.resources).lock().tool = tool.id;
    }
}

/// What the tool is called, in the language of the interface.
pub fn name_of(id: &str) -> &'static str {
    tool(id).map_or("", |tool| tool.name.get())
}

pub struct Tools(SharedPhoto);

impl Tools {
    pub fn new(spawn: &PanelSpawn<'_>) -> Self {
        Tools(state::of(spawn.resources))
    }
}

impl Side for Tools {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        match control.kind {
            // (Each can be chosen: its options are to be seen, too.)
            table::Kind::Tool => Is::Now(Shown::On(self.0.lock().tool == control.id)),
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Shown, _: Step) {}

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        choose(cx, control.id);
    }

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, control: &Part) -> bool {
        if control.id != "colors" {
            return false;
        }
        let table::Kind::Own(high) = control.kind else {
            return false;
        };
        let wide = ui.available_width();
        let (whole, _) = ui.allocate_exact_size(vec2(wide, high), Sense::hover());
        let (small, large) = whole.split_top_bottom_at_y(whole.top() + SMALL);
        let middle = small.center();
        for (by, name, action) in [
            (
                -9.0,
                "Default Foreground and Background Colors",
                DEFAULT_COLORS,
            ),
            (9.0, "Switch Foreground and Background Colors", SWAP_COLORS),
        ] {
            let at = Rect::from_center_size(middle + vec2(by, 0.0), vec2(16.0, SMALL));
            let button = ui.interact(at, ui.id().with(action), Sense::click());
            let ink = if button.hovered() {
                color::TEXT
            } else {
                color::ICON
            };
            match action {
                DEFAULT_COLORS => {
                    let square = |by: f32| {
                        Rect::from_center_size(at.center() + vec2(by, by), vec2(7.0, 7.0))
                    };
                    ui.painter().rect_stroke(
                        square(1.5),
                        0.0,
                        Stroke::new(1.0, ink),
                        StrokeKind::Inside,
                    );
                    ui.painter().rect_filled(square(-1.5), 0.0, ink);
                }
                _ => {
                    // From left and up to right and down, an arrow at both ends.
                    let c = at.center();
                    let line = |a: [f32; 2], b: [f32; 2]| {
                        let to = |[x, y]: [f32; 2]| c + vec2(x, y);
                        ui.painter()
                            .line_segment([to(a), to(b)], Stroke::new(1.0, ink));
                    };
                    line([-4.0, -3.0], [3.0, -3.0]);
                    line([3.0, -3.0], [3.0, 4.0]);
                    line([-4.0, -3.0], [-2.0, -5.0]);
                    line([-4.0, -3.0], [-2.0, -1.0]);
                    line([3.0, 4.0], [1.0, 2.0]);
                    line([3.0, 4.0], [5.0, 2.0]);
                }
            }
            let button = button.labeled(egui::WidgetType::Button, tr(name));
            if button.on_hover_text(tr(name)).clicked() {
                cx.invoke(action);
            }
        }
        let (foreground, background) = {
            let state = self.0.lock();
            (state.foreground, state.background)
        };
        let [front, back] = colors(ui, large, foreground, background);
        // (The one in front is asked last: where both are it is it that is clicked.)
        for (at, name, window) in [
            (back, "Set background color", "ps.background_color"),
            (front, "Set foreground color", "ps.foreground_color"),
        ] {
            let button = ui.interact(at, ui.id().with(window), Sense::click());
            let button = button.labeled(egui::WidgetType::Button, tr(name));
            if button.on_hover_text(tr(name)).clicked() {
                cx.invoke(window);
            }
        }
        true
    }
}

fn rgb(c: [f64; 3]) -> Color32 {
    let [r, g, b] = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    Color32::from_rgb(r, g, b)
}

/// The foreground color before the background color: where each is.
pub fn colors(ui: &Ui, at: Rect, foreground: [f64; 3], background: [f64; 3]) -> [Rect; 2] {
    let side = (at.width().min(at.height()) * 0.64).min(26.0);
    let both = side * 1.55;
    let corner = pos2(at.center().x - both / 2.0, at.center().y - both / 2.0);
    let square = |by: f32| Rect::from_min_size(corner + vec2(by, by), vec2(side, side));
    let edge = Stroke::new(1.0, color::TEXT_DIM);
    let p = ui.painter();
    for (at, c) in [(square(both - side), background), (square(0.0), foreground)] {
        p.rect(at, 1.0, rgb(c), edge, StrokeKind::Inside);
        p.rect_stroke(
            at.shrink(1.0),
            0.0,
            Stroke::new(1.0, color::PANEL),
            StrokeKind::Inside,
        );
    }
    [square(0.0), square(both - side)]
}

/// Of the two small buttons over the colors.
const SMALL: f32 = 14.0;

/// Whose option bar a tool has.
fn bar_of(tool: &str) -> &str {
    match tool {
        "marquee_ellipse" | "marquee_row" | "marquee_column" => "marquee",
        "lasso_polygon" => "lasso",
        "burn" => "dodge",
        "pen_curvature" => "pen",
        "pen_add" | "pen_delete" | "pen_convert" | "direct_selection"
            if tool != "direct_selection" =>
        {
            "none"
        }
        "direct_selection" => "path_selection",
        "type_vertical" | "type_mask" | "type_vertical_mask" => "type",
        other => other,
    }
}

/// One line over the canvas.
pub struct Options(SharedPhoto);

impl Options {
    pub fn new(spawn: &PanelSpawn<'_>) -> Self {
        Options(state::of(spawn.resources))
    }
}

impl Panel for Options {
    fn tab(&self, _: &PanelContext<'_>) -> TabInfo {
        TabInfo {
            min_size: vec2(200.0, 30.0),
            ..TabInfo::new(tr("Options"))
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let tool = self.0.lock().tool;
        let id = format!("ps.options.{}", bar_of(tool));
        let tables = windows::tables();
        let bar = tables.get(&id).or_else(|| tables.get("ps.options.none"));
        let Some(bar) = bar else { return };
        ui.add_space(3.0);
        let area = egui::ScrollArea::horizontal().auto_shrink(false);
        area.id_salt(bar.id).show(ui, |ui| {
            let frame = egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 0));
            let mut brush = crate::brushes::Settings(self.0.clone());
            let mut select = crate::selecting::Options(self.0.clone());
            let side: &mut dyn Side = match crate::selecting::selects(tool) {
                Some(_) => &mut select,
                None => &mut brush,
            };
            frame.show(ui, |ui| table::show(ui, cx, bar, side))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_an_option_bar() {
        let tables = windows::tables();
        let mut tools = 0;
        tables.get(TOOLS).unwrap().each(&mut |part| {
            if part.kind == table::Kind::Tool {
                tools += 1;
                let bar = format!("ps.options.{}", bar_of(part.id));
                assert!(tables.get(&bar).is_some(), "{bar}");
            }
        });
        // (Of docs/reference/ps/tools.json those in the toolbar.)
        assert_eq!(tools, 71);
    }
}
