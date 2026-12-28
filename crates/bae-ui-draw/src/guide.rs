//! The Color Guide panel: colors that go with one, by a rule of the color wheel, each darker and
//! lighter, warmer and cooler, or paler and stronger. A click paints with one.
// Covers in part: `ai:panel/Adobe Harmony Palette`, `ai:menu/Adobe Harmony Palette`: rules and steps of our own, four steps each way, not limited to a library, not compared with Illustrator in a window yet

use bae_model::Value;
use bae_ui::color_picker::{hsb_to_rgb, rgb_to_hsb, to_hex};
use bae_ui::theme::color;
use bae_ui::{Accessible as _, Panel, PanelContext, PanelSpawn, TabInfo};
use bae_ui_panels::colors::{Mixed, Tile, paint_tile};
use bae_ui_panels::table::{self, Is, Part, Side, Step, Unit, Value as Shown, Window};
use egui::{Sense, Stroke, StrokeKind, Ui, vec2};
use serde_json::json;

use crate::i18n::tr;
use crate::paint::{self, Paint, Shows, Squares};
use crate::state::{self, SharedDraw};

pub const GUIDE: &str = "ai.color_guide";
/// So many steps to each side of a color.
const STEPS: usize = 4;

/// How a color of a rule is made of the base: degrees round the wheel, and how much of its
/// saturation and of its brightness is left.
type Turn = (f64, f64, f64);

/// The rules of the panel, by the names the table has.
const RULES: &[(&str, &[Turn])] = &[
    (
        "complementary",
        &[
            (0.0, 1.0, 1.0),
            (0.0, 0.5, 1.0),
            (0.0, 1.0, 0.6),
            (180.0, 1.0, 1.0),
            (180.0, 0.6, 0.8),
        ],
    ),
    (
        "complementary_2",
        &[
            (0.0, 1.0, 1.0),
            (0.0, 0.7, 0.5),
            (180.0, 0.4, 1.0),
            (180.0, 1.0, 1.0),
            (180.0, 1.0, 0.5),
        ],
    ),
    (
        "split",
        &[
            (0.0, 1.0, 1.0),
            (0.0, 0.5, 0.9),
            (150.0, 1.0, 1.0),
            (210.0, 1.0, 1.0),
            (210.0, 0.5, 0.8),
        ],
    ),
    (
        "left",
        &[
            (0.0, 1.0, 1.0),
            (-15.0, 0.7, 0.9),
            (150.0, 0.8, 1.0),
            (150.0, 1.0, 0.7),
            (165.0, 1.0, 1.0),
        ],
    ),
    (
        "right",
        &[
            (0.0, 1.0, 1.0),
            (15.0, 0.7, 0.9),
            (210.0, 0.8, 1.0),
            (210.0, 1.0, 0.7),
            (195.0, 1.0, 1.0),
        ],
    ),
    (
        "analogous",
        &[
            (0.0, 1.0, 1.0),
            (-15.0, 1.0, 1.0),
            (-30.0, 1.0, 1.0),
            (15.0, 1.0, 1.0),
            (30.0, 1.0, 1.0),
        ],
    ),
    (
        "analogous_2",
        &[
            (0.0, 1.0, 1.0),
            (20.0, 0.8, 1.0),
            (40.0, 0.7, 1.0),
            (60.0, 0.8, 0.8),
            (80.0, 1.0, 0.7),
        ],
    ),
    (
        "monochromatic",
        &[
            (0.0, 1.0, 1.0),
            (0.0, 0.75, 1.0),
            (0.0, 0.5, 1.0),
            (0.0, 1.0, 0.75),
            (0.0, 1.0, 0.5),
        ],
    ),
    (
        "monochromatic_2",
        &[
            (0.0, 1.0, 1.0),
            (0.0, 0.3, 1.0),
            (0.0, 0.3, 0.7),
            (0.0, 0.7, 0.8),
            (0.0, 1.0, 0.4),
        ],
    ),
    (
        "shades",
        &[
            (0.0, 1.0, 1.0),
            (0.0, 1.0, 0.8),
            (0.0, 1.0, 0.6),
            (0.0, 1.0, 0.4),
            (0.0, 1.0, 0.2),
        ],
    ),
    (
        "triad",
        &[(0.0, 1.0, 1.0), (120.0, 1.0, 1.0), (240.0, 1.0, 1.0)],
    ),
    (
        "triad_2",
        &[
            (0.0, 1.0, 1.0),
            (0.0, 0.5, 1.0),
            (120.0, 1.0, 0.8),
            (240.0, 1.0, 0.8),
            (240.0, 0.5, 1.0),
        ],
    ),
    (
        "triad_3",
        &[
            (0.0, 1.0, 1.0),
            (120.0, 0.6, 1.0),
            (120.0, 1.0, 0.6),
            (240.0, 0.6, 1.0),
            (240.0, 1.0, 0.6),
        ],
    ),
    (
        "tetrad",
        &[
            (0.0, 1.0, 1.0),
            (90.0, 1.0, 1.0),
            (180.0, 1.0, 1.0),
            (270.0, 1.0, 1.0),
        ],
    ),
    (
        "tetrad_2",
        &[
            (0.0, 1.0, 1.0),
            (60.0, 1.0, 1.0),
            (180.0, 1.0, 1.0),
            (240.0, 1.0, 1.0),
        ],
    ),
    (
        "tetrad_3",
        &[
            (0.0, 1.0, 1.0),
            (30.0, 0.7, 1.0),
            (180.0, 1.0, 0.8),
            (210.0, 0.7, 1.0),
            (180.0, 0.4, 1.0),
        ],
    ),
    (
        "compound",
        &[
            (0.0, 1.0, 1.0),
            (30.0, 0.8, 0.9),
            (30.0, 0.4, 1.0),
            (165.0, 1.0, 0.9),
            (150.0, 0.5, 0.9),
        ],
    ),
    (
        "compound_2",
        &[
            (0.0, 1.0, 1.0),
            (-30.0, 0.8, 0.9),
            (-30.0, 0.4, 1.0),
            (195.0, 1.0, 0.9),
            (210.0, 0.5, 0.9),
        ],
    ),
    (
        "high",
        &[
            (0.0, 1.0, 1.0),
            (0.0, 0.15, 1.0),
            (0.0, 1.0, 0.25),
            (180.0, 1.0, 1.0),
            (180.0, 0.15, 1.0),
        ],
    ),
    (
        "high_2",
        &[
            (0.0, 1.0, 1.0),
            (120.0, 1.0, 0.3),
            (120.0, 0.2, 1.0),
            (240.0, 1.0, 1.0),
            (0.0, 0.0, 0.1),
        ],
    ),
    (
        "high_3",
        &[
            (0.0, 1.0, 1.0),
            (60.0, 0.2, 1.0),
            (180.0, 1.0, 0.35),
            (0.0, 0.0, 1.0),
            (0.0, 0.0, 0.12),
        ],
    ),
    (
        "high_4",
        &[
            (0.0, 1.0, 1.0),
            (150.0, 1.0, 1.0),
            (150.0, 0.1, 1.0),
            (210.0, 1.0, 0.25),
            (0.0, 0.0, 0.05),
        ],
    ),
    (
        "pentagram",
        &[
            (0.0, 1.0, 1.0),
            (72.0, 1.0, 1.0),
            (144.0, 1.0, 1.0),
            (216.0, 1.0, 1.0),
            (288.0, 1.0, 1.0),
        ],
    ),
];

/// The colors that `rule` has for `base`.
fn harmony(rule: &str, base: [f64; 3]) -> Vec<[f64; 3]> {
    let [hue, much, light] = rgb_to_hsb(base);
    let known = RULES.iter().find(|(name, _)| *name == rule);
    let turns = known.map_or(RULES[0].1, |(_, turns)| turns);
    let one = |(by, less, darker): &Turn| {
        let hue = (hue + by / 360.0).rem_euclid(1.0);
        hsb_to_rgb([hue, (much * less).min(1.0), (light * darker).min(1.0)])
    };
    turns.iter().map(one).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Steps {
    /// Darker and lighter.
    Tints,
    /// Warmer and cooler.
    Warm,
    /// Paler and stronger.
    Vivid,
}

/// `of` a part (-1 to 1) of the way to one end or the other.
fn step(of: [f64; 3], steps: Steps, part: f64) -> [f64; 3] {
    let mix = |to: [f64; 3], by: f64| [0, 1, 2].map(|i| of[i] + (to[i] - of[i]) * by);
    let far = part.abs();
    match steps {
        Steps::Tints if part < 0.0 => mix([0.0; 3], far),
        Steps::Tints => mix([1.0; 3], far),
        // (Not all of the way: it stays another color.)
        Steps::Warm if part < 0.0 => mix([1.0, 0.35, 0.0], far * 0.6),
        Steps::Warm => mix([0.0, 0.3, 1.0], far * 0.6),
        Steps::Vivid => {
            let [hue, much, light] = rgb_to_hsb(of);
            let much = match part < 0.0 {
                true => much * (1.0 - far),
                false => much + (1.0 - much) * far * f64::from(much > 1e-6),
            };
            hsb_to_rgb([hue, much, light])
        }
    }
}

struct GuideSide {
    state: SharedDraw,
    squares: Squares,
    shows: Shows,
    base: Option<[f64; 3]>,
    rule: String,
    steps: Steps,
}

impl GuideSide {
    fn front(&self) -> Option<Mixed> {
        let stroke = self.state.lock().stroke_in_front;
        match self.squares.painted.front(stroke) {
            Some(Paint::Color(color, _)) => Some(*color),
            _ => None,
        }
    }

    fn group(&self) -> Vec<[f64; 3]> {
        let base = self.base.or_else(|| self.front().map(|c| c.rgb));
        harmony(&self.rule, base.unwrap_or([1.0, 0.0, 0.0]))
    }

    fn give(&mut self, cx: &mut PanelContext<'_>, rgb: [f64; 3]) {
        // (What it goes by stays, whatever is painted with it.)
        self.base = self.base.or_else(|| self.front().map(|c| c.rgb));
        let color = Mixed { rgb, ink: None };
        let stroke = self.state.lock().stroke_in_front;
        let painted = &self.squares.painted;
        let values = paint::values(color, painted.cmyk);
        let all = painted.set(cx.stage, &self.state, stroke, values);
        self.shows.run(cx, all, Step::Done);
        paint::remember(&mut self.state.lock(), color);
    }

    fn save(&self, cx: &mut PanelContext<'_>) {
        let Some(drawing) = self.state.lock().drawing(cx.stage) else {
            return;
        };
        let cmyk = self.squares.painted.cmyk;
        let one = |rgb: [f64; 3]| {
            let values = paint::values(Mixed { rgb, ink: None }, cmyk).into_iter();
            let set: std::collections::BTreeMap<&str, Value> = values
                .filter(|(what, _)| ["color", "ink"].contains(what))
                .collect();
            json!({ "set": set })
        };
        let swatches: Vec<_> = self.group().into_iter().map(one).collect();
        let params = json!({"drawing": drawing, "swatches": swatches, "group": tr("Color Group")});
        cx.invoke_with("swatch.create", params);
    }

    fn variations(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let group = self.group();
        let many = 2 * STEPS + 1;
        let side = ((ui.available_width() - 4.0) / many as f32).clamp(10.0, 26.0);
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let mut picked = None;
        for (row, of) in group.into_iter().enumerate() {
            ui.horizontal(|ui| {
                for i in 0..many {
                    let part = (i as f64 - STEPS as f64) / (STEPS + 1) as f64;
                    let rgb = step(of, self.steps, part);
                    let (place, response) =
                        ui.allocate_exact_size(vec2(side, side), Sense::click());
                    let says = format!("#{}", to_hex(rgb));
                    let id = format!("{says} {row} {i}");
                    let response = response.labeled(egui::WidgetType::Button, &id);
                    paint_tile(ui, place.shrink(1.0), &Tile::Color(rgb));
                    // (The color of the rule itself is in the middle.)
                    let line = match response.hovered() || i == STEPS {
                        true => color::TEXT_STRONG,
                        false => color::DIVIDER,
                    };
                    let line = Stroke::new(1.0, line);
                    ui.painter()
                        .rect_stroke(place.shrink(1.0), 0.0, line, StrokeKind::Inside);
                    if response.on_hover_text(says).clicked() {
                        picked = Some(rgb);
                    }
                }
            });
        }
        if let Some(rgb) = picked {
            self.give(cx, rgb);
        }
    }
}

impl Side for GuideSide {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        let on = |steps: Steps| Is::Now(Shown::On(self.steps == steps));
        match control.id {
            "rule" => Is::Now(Shown::Text(self.rule.clone())),
            "base" => match self.front() {
                Some(_) => Is::Now(Shown::On(false)),
                None => Is::Idle(None),
            },
            "edit" | "save_colors" => Is::Now(Shown::On(false)),
            "show_tints" => on(Steps::Tints),
            "show_warm" => on(Steps::Warm),
            "show_vivid" => on(Steps::Vivid),
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, control: &Part, value: Shown, _: Step) {
        if let ("rule", Shown::Text(rule)) = (control.id, value) {
            self.rule = rule;
        }
    }

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        match control.id {
            "base" => self.base = self.front().map(|c| c.rgb),
            "edit" => cx.invoke("ai.recolor"),
            "save_colors" => self.save(cx),
            "show_tints" => self.steps = Steps::Tints,
            "show_warm" => self.steps = Steps::Warm,
            "show_vivid" => self.steps = Steps::Vivid,
            _ => {}
        }
    }

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, part: &Part) -> bool {
        if part.id != "variations" {
            return false;
        }
        self.variations(ui, cx);
        true
    }

    fn unit(&self, cx: &PanelContext<'_>, name: &str) -> Unit {
        crate::windows::unit(cx, name)
    }
}

pub struct GuidePanel {
    window: &'static Window,
    side: GuideSide,
}

impl GuidePanel {
    pub fn new(spawn: &PanelSpawn<'_>, window: &'static Window) -> Self {
        GuidePanel {
            window,
            side: GuideSide {
                state: state::of(spawn.resources),
                squares: Squares::default(),
                shows: Shows::default(),
                base: None,
                rule: RULES[0].0.to_owned(),
                steps: Steps::Tints,
            },
        }
    }
}

impl Panel for GuidePanel {
    fn tab(&self, _: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(self.window.title.get())
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let state = self.side.state.clone();
        self.side.squares.painted.look(&state, cx.stage);
        table::show(ui, cx, self.window, &mut self.side);
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        table::menu(ui, cx, self.window, &mut self.side);
    }
}

pub const ZH: &[(&str, &str)] = &[("Color Group", "颜色组")];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_rule_of_the_table_has_its_colors() {
        let table = crate::windows::tables().get(GUIDE).unwrap();
        let rules = &table.part("rule").unwrap().parts;
        let named: Vec<&str> = rules
            .iter()
            .map(|r| r.id)
            .filter(|id| !id.is_empty())
            .collect();
        let known: Vec<&str> = RULES.iter().map(|(name, _)| *name).collect();
        assert_eq!(named, known);
        let near = |a: [f64; 3], b: [f64; 3]| {
            assert!((0..3).all(|i| (a[i] - b[i]).abs() < 1e-6), "{a:?} {b:?}");
        };
        let red = [1.0, 0.0, 0.0];
        for (rule, _) in RULES {
            near(harmony(rule, red)[0], red);
        }
        near(harmony("complementary", red)[3], [0.0, 1.0, 1.0]);
        near(harmony("triad", red)[1], [0.0, 1.0, 0.0]);
        near(step(red, Steps::Tints, 0.5), [1.0, 0.5, 0.5]);
        near(step(red, Steps::Tints, -0.5), [0.5, 0.0, 0.0]);
        near(step(red, Steps::Vivid, -1.0), [1.0; 3]);
        // (Grey has no color that could be stronger.)
        near(step([0.5; 3], Steps::Vivid, 0.8), [0.5; 3]);
    }
}
