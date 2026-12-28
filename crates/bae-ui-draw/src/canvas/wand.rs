//! The magic wand: a click selects all that looks like what was pressed on, wherever it is. Shift
//! adds these, Alt takes them out.
// Covers in part: `ai:tool/Adobe Magic Wand Tool`: colors are compared by their light only, not compared with Illustrator in a window yet
// Covers in part: `ai:panel/AI Magic Wand`, `ai:menu/AI Magic Wand`: its groups of options are always seen, all layers are used, not compared with Illustrator in a window yet

use bae_draw::units::Units;
use bae_draw::{look, pick, query};
use bae_model::{PrimPath, PrimType, PrimView, Stage, Value};
use bae_ui::{PanelContext, PanelSpawn};
use bae_ui_panels::table::{Is, Part, Side, Step, Value as Shown};
use bae_ui_panels::view::Screen;
use egui::{CursorIcon, Ui};

use super::select::REACH;
use crate::state::{self, DrawState, SharedDraw};

/// What has to be alike, and how far it may be off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Likeness {
    /// Of 255.
    pub fill: Option<f64>,
    pub stroke: Option<f64>,
    /// Points.
    pub weight: Option<f64>,
    /// Percent.
    pub opacity: Option<f64>,
    pub blend: bool,
}

impl Default for Likeness {
    fn default() -> Self {
        Likeness {
            fill: Some(32.0),
            stroke: None,
            weight: None,
            opacity: None,
            blend: false,
        }
    }
}

/// The topmost fill or stroke that is seen.
fn paint(view: &PrimView<'_>, kind: &str) -> Option<Paint> {
    let item = look::items(view).into_iter().find(|item| {
        let of = |what: &str| view.value(&look::attr(item, what));
        let none = matches!(of("kind").and_then(Value::as_str), None | Some("none"));
        item.starts_with(kind) && !none && of("visible") != Some(&Value::Bool(false))
    })?;
    let of = |what: &str| view.static_value(&look::attr(&item, what));
    let word = of("kind").and_then(|v| v.as_str().map(str::to_owned));
    let what = match word.as_deref() {
        Some("color" | "swatch") => match of("color") {
            Some(Value::Color([r, g, b, _])) => What::Color([r, g, b]),
            _ => What::Color([0.0; 3]),
        },
        Some("gradient") => What::Other(format!("{:?} {:?}", of("gradient_type"), of("colors"))),
        _ => What::Other(format!("{:?}", of("pattern"))),
    };
    Some(Paint {
        what,
        width: of("width").and_then(|v| v.as_f64()).unwrap_or(1.0),
    })
}

#[derive(Debug, PartialEq)]
enum What {
    Color([f64; 3]),
    /// Alike only where it is the same.
    Other(String),
}

struct Paint {
    what: What,
    width: f64,
}

/// (Illustrator 30.1 took 5 85 170 for 25 95 210 at 32: not by the largest of the three.)
fn alike(a: Option<&Paint>, b: Option<&Paint>, off: f64) -> bool {
    match (a.map(|p| &p.what), b.map(|p| &p.what)) {
        (None, None) => true,
        (Some(What::Color(a)), Some(What::Color(b))) => {
            let far = a.iter().zip(b).map(|(a, b)| ((a - b) * 255.0).powi(2));
            (far.sum::<f64>() / 3.0).sqrt() <= off
        }
        (a, b) => a == b,
    }
}

impl Likeness {
    fn holds(&self, a: &PrimView<'_>, b: &PrimView<'_>) -> bool {
        let [fill, stroke] = ["fill", "stroke"].map(|kind| [paint(a, kind), paint(b, kind)]);
        let of =
            |paints: &[Option<Paint>; 2], off| alike(paints[0].as_ref(), paints[1].as_ref(), off);
        let width = |p: &Option<Paint>| p.as_ref().map_or(0.0, |p| p.width);
        let opacity = |v: &PrimView<'_>| {
            let value = v.value("transform:opacity").and_then(Value::as_f64);
            value.unwrap_or(100.0)
        };
        self.fill.is_none_or(|off| of(&fill, off))
            && self.stroke.is_none_or(|off| of(&stroke, off))
            && (self.weight).is_none_or(|off| (width(&stroke[0]) - width(&stroke[1])).abs() <= off)
            && (self.opacity).is_none_or(|off| (opacity(a) - opacity(b)).abs() <= off)
            && (!self.blend || a.static_value("blend_mode") == b.static_value("blend_mode"))
    }

    /// Every path and text of `drawing` that is like `one`: none that is hidden or locked.
    fn all(&self, stage: &Stage, drawing: &PrimPath, one: &PrimPath) -> Vec<PrimPath> {
        let Some(wanted) = stage.prim(one) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut open = query::roots(stage, drawing);
        open.reverse();
        while let Some(path) = open.pop() {
            let Some(view) = stage.prim(&path) else {
                continue;
            };
            let is = |attr: &str, value: bool| view.value(attr) == Some(&Value::Bool(value));
            if is("visible", false) || is("locked", true) || is("guide", true) {
                continue;
            }
            let leaf = view.is_a(&PrimType::ART_PATH) || view.is_a(&PrimType::ART_TEXT);
            if leaf && self.holds(&wanted, &view) {
                out.push(path);
            } else if view.is_a(&PrimType::ART_GROUP) || view.is_a(&PrimType::ART_LAYER) {
                open.extend(query::artwork(stage, &path).into_iter().rev());
            }
        }
        out
    }
}

/// One frame of the pointer over the canvas.
pub fn pointer(
    ui: &Ui,
    cx: &PanelContext<'_>,
    response: &egui::Response,
    screen: Screen,
    units: &Units,
    state: &mut DrawState,
) {
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
    }
    // (By where it was pressed, wherever it is let go of.)
    let (from, released, keys) = ui.input(|i| {
        let released = i.pointer.primary_released();
        (i.pointer.press_origin(), released, i.modifiers)
    });
    let pressed = ui.input(|i| i.pointer.primary_pressed()) && response.contains_pointer();
    if pressed {
        state.wand_from = from;
    }
    let Some(from) = state.wand_from.filter(|_| released) else {
        return;
    };
    state.wand_from = None;
    let at = screen.point_at(from);
    let hit = pick::leaf(units, cx.stage, at, REACH / screen.zoom);
    let found = match (hit, state.within(cx.stage)) {
        (Some(hit), Some(within)) => state.wand.all(cx.stage, &within, &hit),
        _ => Vec::new(),
    };
    let mut selection = match keys.shift || keys.alt {
        true => state.selection(cx.stage),
        false => Vec::new(),
    };
    selection.retain(|s| !found.contains(s));
    if !keys.alt {
        selection.splice(0..0, found);
    }
    state.select(selection);
}

/// Its panel: what has to be alike.
pub struct WandPanel {
    state: SharedDraw,
    /// The numbers of those that are off now.
    numbers: [f64; 4],
}

/// Its checks, the numbers beside them, and what these are at first.
const LIKE: [(&str, &str, f64); 4] = [
    ("fill_color", "fill_tolerance", 32.0),
    ("stroke_color", "stroke_tolerance", 32.0),
    ("stroke_weight", "weight_tolerance", 5.0),
    ("opacity", "opacity_tolerance", 5.0),
];

pub const PANEL: &str = "ai.magic_wand";

impl WandPanel {
    pub fn new(spawn: &PanelSpawn<'_>) -> Self {
        WandPanel {
            state: state::of(spawn.resources),
            numbers: LIKE.map(|(.., usual)| usual),
        }
    }

    fn of(wand: &mut Likeness) -> [&mut Option<f64>; 4] {
        [
            &mut wand.fill,
            &mut wand.stroke,
            &mut wand.weight,
            &mut wand.opacity,
        ]
    }
}

impl Side for WandPanel {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        let mut wand = self.state.lock().wand;
        if control.id == "blend" {
            return Is::Now(Shown::On(wand.blend));
        }
        if control.id == "reset" {
            return Is::Now(Shown::On(false));
        }
        let all = Self::of(&mut wand);
        for (i, ((check, number, _), of)) in LIKE.iter().zip(all).enumerate() {
            if control.id == *check {
                return Is::Now(Shown::On(of.is_some()));
            }
            if control.id == *number {
                return Is::Now(Shown::Number(of.unwrap_or(self.numbers[i])));
            }
        }
        Is::NotDone
    }

    fn set(&mut self, _: &mut PanelContext<'_>, control: &Part, value: Shown, _: Step) {
        let mut state = self.state.lock();
        let wand = &mut state.wand;
        if let ("blend", Shown::On(on)) = (control.id, &value) {
            wand.blend = *on;
            return;
        }
        for (i, ((check, number, _), of)) in LIKE.iter().zip(Self::of(wand)).enumerate() {
            match &value {
                Shown::On(true) if control.id == *check => *of = Some(self.numbers[i]),
                Shown::On(_) if control.id == *check => *of = None,
                Shown::Number(v) if control.id == *number => {
                    self.numbers[i] = *v;
                    *of = Some(*v);
                }
                _ => {}
            }
        }
    }

    fn press(&mut self, _: &mut PanelContext<'_>, control: &Part) {
        if control.id == "reset" {
            self.numbers = LIKE.map(|(.., usual)| usual);
            self.state.lock().wand = Likeness::default();
        }
    }
}
