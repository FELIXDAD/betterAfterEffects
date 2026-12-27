//! The colors one paints with: the Color panel, and the window of the color picker that a click on
//! either of them opens.

use bae_app::Resources;
use bae_ui::color_picker::{self, ColorEdit};
use bae_ui::dialog::DialogHost;
use bae_ui::i18n::tr;
use bae_ui::{Accessible as _, PanelContext, PanelSpawn};
use bae_ui_panels::table::{Is, Kind, Part, Side, Step, Value};
use egui::{Id, Sense, Ui, WidgetType, vec2};

use crate::state::{self, SharedPhoto};
use crate::{tools, windows};

pub const COLOR: &str = "ps.color";
/// The windows of the picker.
pub const FOREGROUND: &str = "ps.foreground_color";
pub const BACKGROUND: &str = "ps.background_color";

/// One of the two is being picked in the window.
#[derive(Clone, Copy, Debug)]
pub struct Picking {
    /// [`FOREGROUND`] or [`BACKGROUND`].
    window: &'static str,
    /// What it was: Cancel.
    was: [f64; 3],
}

/// Opens the window `id`, if it is one of the picker's.
pub fn open(state: &SharedPhoto, id: &str) -> bool {
    let window = [FOREGROUND, BACKGROUND].into_iter().find(|w| *w == id);
    let Some(window) = window else { return false };
    let mut state = state.lock();
    let was = *state.color_of(window == BACKGROUND);
    state.picking = Some(Picking { window, was });
    true
}

/// Draws the window.
pub struct Picker(pub SharedPhoto);

impl DialogHost for Picker {
    fn is_open(&self, _: &Resources) -> bool {
        self.0.lock().picking.is_some()
    }

    fn ui(&self, ctx: &egui::Context, _: &mut PanelContext<'_>) {
        let Some(Picking { window, was }) = self.0.lock().picking else {
            return;
        };
        let title = windows::tables().get(window).map_or("", |w| w.title.get());
        let [r, g, b] = was;
        let edit = color_picker::picker(ctx, Id::new(window), title, [r, g, b, 1.0]);
        let mut state = self.0.lock();
        let color = match edit {
            ColorEdit::None => return,
            ColorEdit::Live([r, g, b, _]) => [r, g, b],
            ColorEdit::Commit([r, g, b, _]) => {
                state.picking = None;
                [r, g, b]
            }
            ColorEdit::Cancel => {
                state.picking = None;
                was
            }
        };
        *state.color_of(window == BACKGROUND) = color;
    }
}

/// The panel: both colors, and the field in which the one that was clicked is changed.
pub struct ColorPanel {
    state: SharedPhoto,
    /// It is the background color.
    back: bool,
}

impl ColorPanel {
    pub fn new(spawn: &PanelSpawn<'_>) -> Self {
        ColorPanel {
            state: state::of(spawn.resources),
            back: false,
        }
    }
}

impl Side for ColorPanel {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        match control.kind {
            Kind::Own(_) => Is::Mixed,
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Value, _: Step) {}

    // Covers in part: `ps:panel/static.color`: the hue cube only, no sliders, no spectrum
    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, control: &Part) -> bool {
        let Kind::Own(high) = control.kind else {
            return false;
        };
        let size = vec2(ui.available_width(), high);
        match control.id {
            "paint" => {
                let (at, _) = ui.allocate_exact_size(size, Sense::hover());
                let (foreground, background) = {
                    let state = self.state.lock();
                    (state.foreground, state.background)
                };
                let [front, behind] = tools::colors(ui, at, foreground, background);
                for (at, back, name, window) in [
                    (behind, true, "Set background color", BACKGROUND),
                    (front, false, "Set foreground color", FOREGROUND),
                ] {
                    let button = ui.interact(at, ui.id().with(name), Sense::click());
                    let button =
                        button.labeled_toggle(WidgetType::RadioButton, tr(name), self.back == back);
                    if self.back == back {
                        let edge = egui::Stroke::new(1.5, bae_ui::theme::color::TEXT_STRONG);
                        let outside = egui::StrokeKind::Outside;
                        ui.painter().rect_stroke(at, 1.0, edge, outside);
                    }
                    if button.on_hover_text(tr(name)).clicked() {
                        // (The one that is chosen: its window, as in Photoshop.)
                        if self.back == back {
                            cx.invoke(window);
                        }
                        self.back = back;
                    }
                }
                true
            }
            "picker" => {
                let mut color = *self.state.lock().color_of(self.back);
                if color_picker::cube(ui, ui.id().with("cube"), &mut color, size) {
                    *self.state.lock().color_of(self.back) = color;
                }
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{AuthorId, Stage};
    use bae_ui::testing::ctx_with_fonts;
    use bae_ui::{PanelId, PanelRequests};
    use egui::{Pos2, RawInput, Rect};

    #[test]
    fn the_field_has_the_room_beside_the_two_colors() {
        let window = windows::tables().get(COLOR).unwrap();
        let (stage, author, resources) = (
            Stage::new(),
            AuthorId::new("user:me").unwrap(),
            Resources::new(),
        );
        let ctx = ctx_with_fonts();
        ctx.enable_accesskit();
        let mut panel = ColorPanel {
            state: SharedPhoto::default(),
            back: false,
        };
        // (As wide as beside the canvas in a window of 1920 points, and narrower.)
        for wide in [300.0f32, 200.0] {
            let mut nodes = Vec::new();
            for _ in 0..2 {
                let (id, mut requests) = (PanelId::new(COLOR), PanelRequests::default());
                let mut cx =
                    PanelContext::new(&id, "Color", &stage, &author, &resources, &mut requests);
                let raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(wide, 240.0))),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |ui| {
                    bae_ui_panels::table::show(ui, &mut cx, window, &mut panel);
                });
                out.textures_delta.clear();
                nodes = out.platform_output.accesskit_update.unwrap().nodes;
            }
            let named = |name: &str| {
                let node = nodes.iter().find(|(_, n)| n.label() == Some(name));
                node.unwrap().1.bounds().unwrap()
            };
            let field = named(tr("Color Field"));
            let front = named(tr("Set foreground color"));
            assert!(field.x0 > front.x1, "{field:?} {front:?}");
            assert!(
                field.x1 - field.x0 > f64::from(wide) * 0.4,
                "{wide}: {field:?}"
            );
            assert!(field.y1 - field.y0 > 100.0, "{field:?}");
        }
    }
}
