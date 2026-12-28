//! The Color panel: of the fill or the stroke, whichever is in front.
// Covers in part: `ai:panel/Adobe Color Palette`, `ai:menu/Adobe Color Palette`: no warning for colors that inks cannot have, not compared with Illustrator in a window yet

use bae_model::Value;
use bae_ui::color_picker;
use bae_ui::theme::color;
use bae_ui::{Accessible as _, Panel, PanelContext, PanelSpawn, TabInfo};
use bae_ui_panels::colors::{self, Edit, Mixed, Model, Tile};
use bae_ui_panels::table::{self, Is, Part, Side, Step, Unit, Value as Shown, Window};
use egui::{Sense, Stroke, StrokeKind, Ui, Vec2, vec2};

use crate::i18n::tr;
use crate::paint::{self, PRINT, Paint, Shows, Squares};
use crate::state::{self, SharedDraw};

pub const COLOR: &str = "ai.color";

pub struct ColorSide {
    state: SharedDraw,
    squares: Squares,
    shows: Shows,
    /// `None`: as the document has its colors.
    model: Option<Model>,
    /// What is dragged, ahead of the project.
    now: Option<Mixed>,
}

const MODES: &[(&str, Model)] = &[
    ("mode_gray", Model::Gray),
    ("mode_rgb", Model::Rgb),
    ("mode_hsb", Model::Hsb),
    ("mode_cmyk", Model::Cmyk),
    ("mode_web", Model::Web),
];

/// The other colors of the menu.
fn other(id: &str, rgb: [f64; 3]) -> [f64; 3] {
    match id {
        "invert" => rgb.map(|v| 1.0 - v),
        // (Illustrator's: the brightest and the darkest part of it change places.)
        _ => {
            let most = rgb.iter().copied().fold(0.0, f64::max);
            let least = rgb.iter().copied().fold(1.0, f64::min);
            rgb.map(|v| most + least - v)
        }
    }
}

impl ColorSide {
    fn new(state: SharedDraw) -> Self {
        ColorSide {
            state,
            squares: Squares::default(),
            shows: Shows::default(),
            model: None,
            now: None,
        }
    }

    fn look(&mut self, cx: &PanelContext<'_>) {
        self.squares.painted.look(&self.state, cx.stage);
    }

    fn model(&self) -> Model {
        let own = match self.squares.painted.cmyk {
            true => Model::Cmyk,
            false => Model::Rgb,
        };
        self.model.unwrap_or(own)
    }

    fn stroke(&self) -> bool {
        self.state.lock().stroke_in_front
    }

    fn paint(&self) -> Option<Paint> {
        self.squares.painted.front(self.stroke()).cloned()
    }

    fn color(&self) -> Mixed {
        match self.paint() {
            Some(Paint::Color(color, _)) => color,
            _ => Mixed::default(),
        }
    }

    fn give(&mut self, cx: &mut PanelContext<'_>, color: Mixed, edit: Edit) {
        let step = match edit {
            Edit::None => return,
            Edit::Going => Step::Going,
            Edit::Done => Step::Done,
        };
        self.now = (step == Step::Going).then_some(color);
        let painted = &self.squares.painted;
        let all = painted.set(
            cx.stage,
            &self.state,
            self.stroke(),
            paint::values(color, painted.cmyk),
        );
        self.shows.run(cx, all, step);
        if step == Step::Done {
            paint::remember(&mut self.state.lock(), color);
        }
    }

    fn sliders(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let id = ui.id().with("sliders");
        // Of a color that others follow only how much of it there is can be chosen here.
        if let Some(Paint::Color(all, Some((swatch, tint)))) = self.paint() {
            let mut part = tint / 100.0;
            let edit = colors::tint(ui, id, &mut part, all.rgb);
            let step = match edit {
                Edit::None => return,
                Edit::Going => Step::Going,
                Edit::Done => Step::Done,
            };
            let set = vec![
                ("kind", Value::Enum("swatch".into())),
                ("swatch", Value::PrimRef(swatch)),
                ("tint", Value::Float((part * 100.0).round())),
            ];
            let all = self
                .squares
                .painted
                .set(cx.stage, &self.state, self.stroke(), set);
            return self.shows.run(cx, all, step);
        }
        let mut now = self.now.unwrap_or_else(|| self.color());
        let edit = colors::sliders(ui, id, self.model(), &mut now, PRINT);
        self.give(cx, now, edit);
    }

    /// Small tiles in a row: which was pressed.
    fn tiles(ui: &mut Ui, all: &[(Tile, String)]) -> Option<usize> {
        let mut out = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            for (i, (tile, name)) in all.iter().enumerate() {
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::click());
                let response = response.labeled(egui::WidgetType::Button, name);
                let response = response.on_hover_text(name);
                colors::paint_tile(ui, rect, tile);
                let line = match response.hovered() {
                    true => color::TEXT_STRONG,
                    false => color::DIVIDER,
                };
                let line = Stroke::new(1.0, line);
                let p = ui.painter();
                p.rect_stroke(rect, 0.0, line, StrokeKind::Inside);
                if response.clicked() {
                    out = Some(i);
                }
            }
        });
        out
    }
}

/// What was chosen last, for this panel and the Swatches.
pub fn recent(ui: &mut Ui, state: &SharedDraw) -> Option<Mixed> {
    let recent = state.lock().recent.clone();
    let name = |c: &Mixed| format!("#{}", color_picker::to_hex(c.rgb));
    let tiles = recent.iter().map(|c| (Tile::Color(c.rgb), name(c)));
    let tiles: Vec<_> = tiles.collect();
    ColorSide::tiles(ui, &tiles).map(|i| recent[i])
}

impl Side for ColorSide {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        if let Some((_, model)) = MODES.iter().find(|(id, _)| *id == control.id) {
            return Is::Now(Shown::On(*model == self.model()));
        }
        let paint = self.paint();
        match control.id {
            "hex" => match paint {
                Some(Paint::Color(color, _)) => {
                    Is::Now(Shown::Text(color_picker::to_hex(color.rgb)))
                }
                None => Is::Mixed,
                _ => Is::Now(Shown::Text(String::new())),
            },
            "invert" | "complement" => match paint {
                Some(Paint::Color(_, None)) => Is::Now(Shown::On(false)),
                _ => Is::Idle(None),
            },
            "new_swatch" => Is::Now(Shown::On(false)),
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, cx: &mut PanelContext<'_>, control: &Part, value: Shown, step: Step) {
        if let ("hex", Shown::Text(text), Step::Done) = (control.id, value, step)
            && let Some(rgb) = color_picker::parse_hex(&text)
        {
            self.give(cx, Mixed { rgb, ink: None }, Edit::Done);
        }
    }

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        if let Some((_, model)) = MODES.iter().find(|(id, _)| *id == control.id) {
            self.model = Some(*model);
            return;
        }
        match control.id {
            "new_swatch" => cx.invoke("ai.new_swatch"),
            id @ ("invert" | "complement") => {
                let rgb = other(id, self.color().rgb);
                self.give(cx, Mixed { rgb, ink: None }, Edit::Done);
            }
            _ => {}
        }
    }

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, part: &Part) -> bool {
        match part.id {
            "paint" => {
                let state = self.state.clone();
                self.squares.ui(ui, cx, &state, vec2(44.0, 40.0));
            }
            "sliders" => self.sliders(ui, cx),
            "none" => {
                let tiles = [
                    (Tile::None, tr("None").to_owned()),
                    (Tile::Color([0.0; 3]), tr("Black").to_owned()),
                    (Tile::Color([1.0; 3]), tr("White").to_owned()),
                ];
                match Self::tiles(ui, &tiles) {
                    Some(0) => paint::act(cx, "none"),
                    Some(n) => {
                        let light = (n - 1) as f64;
                        let color = Mixed {
                            rgb: [light; 3],
                            ink: Some([0.0, 0.0, 0.0, 1.0 - light]),
                        };
                        self.give(cx, color, Edit::Done);
                    }
                    None => {}
                }
            }
            "recent_colors" => {
                if let Some(color) = recent(ui, &self.state) {
                    self.give(cx, color, Edit::Done);
                }
            }
            "spectrum" => {
                let size = vec2(
                    ui.available_width(),
                    ui.available_height().clamp(20.0, 60.0),
                );
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let id = ui.id().with("spectrum");
                let mut now = self.now.unwrap_or_else(|| self.color());
                let edit = colors::spectrum(ui, id, rect, self.model(), &mut now, PRINT);
                self.give(cx, now, edit);
            }
            _ => return false,
        }
        true
    }

    fn unit(&self, cx: &PanelContext<'_>, name: &str) -> Unit {
        crate::windows::unit(cx, name)
    }
}

pub struct ColorPanel {
    window: &'static Window,
    side: ColorSide,
}

impl ColorPanel {
    /// The same beside the panel, where a square opens it.
    pub fn of(state: SharedDraw) -> Self {
        ColorPanel {
            window: crate::windows::tables().get(COLOR).expect("it is a table"),
            side: ColorSide::new(state),
        }
    }

    pub fn new(spawn: &PanelSpawn<'_>, window: &'static Window) -> Self {
        ColorPanel {
            window,
            side: ColorSide::new(state::of(spawn.resources)),
        }
    }
}

impl Panel for ColorPanel {
    fn tab(&self, _: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(self.window.title.get())
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.side.look(cx);
        table::show(ui, cx, self.window, &mut self.side);
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.side.look(cx);
        table::menu(ui, cx, self.window, &mut self.side);
    }
}

pub const ZH: &[(&str, &str)] = &[("Black", "黑色"), ("White", "白色")];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};

    /// The letters of a text have the color; a gradient they cannot have.
    #[test]
    fn letters_get_their_color() {
        use bae_draw::{NewArt, NewKind};
        let source = Box::new(bae_model::TextDocument::new("abc", "Arial", 12.0));
        let text = NewArt {
            kind: NewKind::Text {
                at: [0.0; 2],
                source,
                along: None,
            },
            name: None,
            set: Default::default(),
            mask: None,
            effects: Vec::new(),
        };
        let mut desk = Desk::new(vec![text, rectangle([0.0, 0.0, 9.0, 9.0], &[])]);
        let objects = desk.objects.clone();
        desk.state.lock().select(objects.clone());
        let mut side = ColorSide::new(desk.state.clone());
        let blue = Mixed {
            rgb: [0.0, 0.0, 1.0],
            ink: None,
        };
        let fill = |desk: &Desk| {
            let view = desk.stage.prim(&objects[0]).unwrap();
            ["fill:kind", "fill:color"].map(|attr| paint::of_text(&view, attr).unwrap())
        };
        for edit in [Edit::Going, Edit::Done] {
            desk.go(|cx| {
                side.look(cx);
                side.give(cx, blue, edit);
            });
            let wanted = [
                Value::Enum("color".into()),
                Value::Color([0.0, 0.0, 1.0, 1.0]),
            ];
            assert_eq!(fill(&desk), wanted);
        }
        let view = desk.stage.prim(&objects[1]).unwrap();
        assert_eq!(
            view.value("fill:color"),
            Some(&Value::Color([0.0, 0.0, 1.0, 1.0]))
        );
        desk.go(|cx| paint::act(cx, "none"));
        assert_eq!(fill(&desk)[0], Value::Enum("none".into()));
        // One step for both.
        desk.undo();
        assert_eq!(fill(&desk)[0], Value::Enum("color".into()));
    }

    #[test]
    fn a_color_goes_to_what_is_in_front() {
        assert_eq!(other("complement", [1.0, 0.5, 0.0]), [0.0, 0.5, 1.0]);
        let red = Value::Color([1.0, 0.0, 0.0, 1.0]);
        let set = [
            ("fill:kind", Value::Enum("color".into())),
            ("fill:color", red),
        ];
        let mut desk = Desk::new(vec![rectangle([0.0, 0.0, 9.0, 9.0], &set)]);
        let object = desk.objects[0].clone();
        desk.state.lock().select(vec![object.clone()]);
        let mut side = ColorSide::new(desk.state.clone());
        let green = Mixed {
            rgb: [0.0, 1.0, 0.0],
            ink: None,
        };
        let of = |desk: &Desk, attr: &str| desk.stage.prim(&object).unwrap().value(attr).cloned();
        desk.go(|cx| {
            side.look(cx);
            assert_eq!(side.color().rgb, [1.0, 0.0, 0.0]);
            side.give(cx, green, Edit::Going);
        });
        assert_eq!(
            of(&desk, "fill:color"),
            Some(Value::Color([0.0, 1.0, 0.0, 1.0]))
        );
        desk.go(|cx| {
            side.look(cx);
            side.give(cx, green, Edit::Done);
        });
        assert_eq!(desk.state.lock().recent, [green]);
        desk.go(|cx| paint::act(cx, "swap"));
        assert_eq!(of(&desk, "fill:kind"), Some(Value::Enum("none".into())));
        assert_eq!(
            of(&desk, "stroke:color"),
            Some(Value::Color([0.0, 1.0, 0.0, 1.0]))
        );
        desk.go(|cx| paint::act(cx, "front"));
        assert!(desk.state.lock().stroke_in_front);
        desk.go(|cx| paint::act(cx, "none"));
        assert_eq!(of(&desk, "stroke:kind"), Some(Value::Enum("none".into())));
        desk.undo();
        desk.undo();
        // (Swapped back: as it was, and nothing was changed for only looking.)
        assert_eq!(
            of(&desk, "fill:color"),
            Some(Value::Color([0.0, 1.0, 0.0, 1.0]))
        );
        desk.undo();
        assert_eq!(
            of(&desk, "fill:color"),
            Some(Value::Color([1.0, 0.0, 0.0, 1.0]))
        );
        desk.go(|cx| paint::act(cx, "default"));
        assert_eq!(of(&desk, "fill:color"), Some(Value::Color([1.0; 4])));
        assert_eq!(
            of(&desk, "stroke:color"),
            Some(Value::Color([0.0, 0.0, 0.0, 1.0]))
        );
    }
}
