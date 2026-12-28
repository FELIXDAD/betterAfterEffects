//! The Gradient panel: of the fill or the stroke, whichever its two squares have in front, of all that
//! is selected; of what is drawn next while nothing is.
// Covers in part: `ai:panel/Adobe Gradient Palette`, `ai:menu/Adobe Gradient Palette`: linear and radial, no freeform, presets and gradients along strokes, not compared with Illustrator in a window yet

use std::collections::BTreeMap;

use bae_draw::look::attr;
use bae_draw::{place, shape};
use bae_model::gradient::GradientColors;
use bae_model::{PrimPath, PrimType, PrimView, Stage, Value};
use bae_ui::color_picker::{self, ColorEdit};
use bae_ui::theme::color;
use bae_ui::{Accessible as _, Panel, PanelContext, PanelSpawn, TabInfo};
use bae_ui_panels::gradient::{Ramp, RampEdit, Sel};
use bae_ui_panels::table::{self, Is, Part, Side, Step, Unit, Value as Shown, Window};
use bae_vector::kurbo::{Affine, Point, Rect as Area, Vec2};
use egui::{Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::{Value as Json, json};

use crate::i18n::tr;
use crate::paint::{self, Shows, Squares};
use crate::state::{self, SharedDraw};

pub const GRADIENT: &str = "ai.gradient";

/// A gradient of an object, without where it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Of {
    pub colors: GradientColors,
    pub radial: bool,
    /// Degrees, as Illustrator has them: up is 90.
    pub angle: f64,
    /// Percent.
    pub aspect: f64,
}

impl Default for Of {
    fn default() -> Self {
        Of {
            colors: GradientColors::default(),
            radial: false,
            angle: 0.0,
            aspect: 100.0,
        }
    }
}

impl Of {
    /// `None`: `item` is painted with something else.
    pub fn read(view: &PrimView<'_>, item: &str) -> Option<Self> {
        Of::from_values(|what| view.value(&attr(item, what)))
    }

    /// The same of what is drawn next.
    pub fn next(paint: &BTreeMap<String, Value>, item: &str) -> Option<Self> {
        Of::from_values(|what| paint.get(&attr(item, what)))
    }

    /// `of`: its values, by their names without `fill:`.
    pub fn from_values<'v>(of: impl Fn(&str) -> Option<&'v Value>) -> Option<Self> {
        if of("kind").and_then(Value::as_str) != Some("gradient") {
            return None;
        }
        let count = |what: &str, or: f64| {
            let count = of(what).and_then(Value::as_f64).unwrap_or(or);
            count.max(0.0) as usize
        };
        let colors = match of("colors") {
            Some(Value::FloatList(list)) => {
                GradientColors::parse(list, count("color_stops", 2.0), count("opacity_stops", 0.0))
            }
            _ => GradientColors::default(),
        };
        let two = |what: &str, or: [f64; 2]| match of(what) {
            Some(Value::Vec2(v)) => *v,
            _ => or,
        };
        let (from, to) = (two("start_point", [0.0; 2]), two("end_point", [100.0, 0.0]));
        let turned = of("gradient_rotation")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let angle = (to[1] - from[1]).atan2(to[0] - from[0]).to_degrees() + turned;
        let scale = two("gradient_scale", [100.0; 2]);
        Some(Of {
            colors,
            radial: of("gradient_type").and_then(Value::as_str) == Some("radial"),
            // (There angles go the other way round.)
            angle: (180.0 - angle).rem_euclid(360.0) - 180.0,
            aspect: scale[1] / scale[0].abs().max(1e-6) * 100.0,
        })
        .map(|of| Of {
            angle: if of.angle == -180.0 { 180.0 } else { of.angle },
            ..of
        })
    }

    /// All of it for `item`, over something that covers `area` in its own coordinates.
    pub fn all(&self, item: &str, area: Option<Area>) -> BTreeMap<String, Value> {
        let area = area.unwrap_or_else(|| Area::ZERO.inset(1.0));
        let all = self.paint(item).into_iter().chain(self.place(item, area));
        all.collect()
    }

    /// The attributes of its colors for `item`.
    pub fn paint(&self, item: &str) -> Vec<(String, Value)> {
        let (list, opacity) = self.colors.to_list();
        let kind = if self.radial { "radial" } else { "linear" };
        let all = [
            ("kind", Value::Enum("gradient".into())),
            ("colors", Value::FloatList(list)),
            ("color_stops", Value::Int(self.colors.colors.len() as i64)),
            ("opacity_stops", Value::Int(opacity as i64)),
            // (Inks that were there are of other colors.)
            ("color_inks", Value::FloatList(Vec::new())),
            ("gradient_type", Value::Enum(kind.into())),
        ];
        let all = all.into_iter();
        all.map(|(what, value)| (attr(item, what), value)).collect()
    }

    /// Where it is on something that covers `area`, as Illustrator lays a new one: across all of it,
    /// a round one from its middle on.
    fn place(&self, item: &str, area: Area) -> Vec<(String, Value)> {
        let middle = area.center();
        let angle = -self.angle.to_radians();
        let way = [angle.cos(), angle.sin()];
        let half = match self.radial {
            true => (area.width().hypot(area.height()) / 8.0_f64.sqrt()).max(0.5),
            false => ((area.width() * way[0]).abs() + (area.height() * way[1]).abs()) / 2.0,
        };
        let at = |by: f64| middle + Vec2::new(way[0], way[1]) * by;
        match self.radial {
            true => self.between(item, middle, at(half)),
            false => self.between(item, at(-half), at(half)),
        }
    }

    /// Where it is if it goes from `from` to `to`, in the object's own coordinates.
    pub fn between(&self, item: &str, from: Point, to: Point) -> Vec<(String, Value)> {
        // (Narrower than it is long: about its own origin, so it lies level first.)
        let (from, to, scale, rotation) = match self.radial && self.aspect != 100.0 {
            true => {
                let angle = (to - from).atan2();
                let flat = Affine::scale_non_uniform(1.0, self.aspect / 100.0);
                let own = (Affine::rotate(angle) * flat).inverse() * from;
                let end = own + Vec2::new((to - from).hypot(), 0.0);
                (own, end, [100.0, self.aspect], angle.to_degrees())
            }
            false => (from, to, [100.0; 2], 0.0),
        };
        let all = [
            ("start_point", Value::Vec2([from.x, from.y])),
            ("end_point", Value::Vec2([to.x, to.y])),
            ("gradient_scale", Value::Vec2(scale)),
            ("gradient_rotation", Value::Float(rotation)),
        ];
        let all = all.into_iter();
        all.map(|(what, value)| (attr(item, what), value)).collect()
    }

    /// Where the gradient of `item` begins and ends, in the object's own coordinates.
    pub fn ends(view: &PrimView<'_>, item: &str) -> Option<[Point; 2]> {
        let of = |what: &str| view.value(&attr(item, what));
        if of("kind").and_then(Value::as_str) != Some("gradient") {
            return None;
        }
        let two = |what: &str, or: [f64; 2]| match of(what) {
            Some(Value::Vec2(v)) => *v,
            _ => or,
        };
        let turned = of("gradient_rotation")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let [w, h] = two("gradient_scale", [100.0; 2]).map(|v| v / 100.0);
        let turn = Affine::rotate(turned.to_radians()) * Affine::scale_non_uniform(w, h);
        let ends = [two("start_point", [0.0; 2]), two("end_point", [100.0, 0.0])];
        Some(ends.map(|[x, y]| turn * Point::new(x, y)))
    }
}

/// Lays the gradients in `paint` over something that covers `area` in its own coordinates: they
/// were on something else.
pub fn lay(paint: &mut BTreeMap<String, Value>, area: Area) {
    for item in ["fill", "stroke"] {
        if let Some(of) = Of::next(paint, item) {
            paint.extend(of.place(item, area));
        }
    }
}

/// The same for the object at `path`, which `more` belongs to now.
pub fn lay_again(stage: &Stage, path: &PrimPath, more: Point) -> Option<Json> {
    let view = stage.prim(path)?;
    // (One anchor covers nothing.)
    let first = shape::outline(&view)?.contours.first()?.anchors.first()?.at;
    let first = Area::from_points(Point::new(first[0], first[1]), more);
    let there = place::bounds_with(stage, path, Affine::IDENTITY);
    let area = there.map_or(first, |there| there.union(first));
    let all = ["fill", "stroke"].into_iter();
    let all = all.filter_map(|item| Some(Of::read(&view, item)?.place(item, area)));
    let set: BTreeMap<String, Value> = all.flatten().collect();
    (!set.is_empty()).then(|| json!({"objects": [path], "set": set}))
}

/// What is shown: read again when the project, the selection or the square in front is another.
#[derive(Default)]
struct Seen {
    at: Option<(u64, Vec<PrimPath>, bool)>,
    /// (A text has no gradient but by its appearance.)
    paths: Vec<PrimPath>,
    /// Something is selected.
    any: bool,
    /// Of the first that has one.
    of: Option<Of>,
}

pub struct GradientSide {
    state: SharedDraw,
    seen: Seen,
    /// The stroke is in front, not the fill.
    stroke: bool,
    squares: Squares,
    /// Those that had a gradient before the one that is shown now.
    had: Vec<PrimPath>,
    /// What is on the ramp, while the project shows it as it was dragged.
    ramp: Ramp,
    shows: Shows,
}

impl GradientSide {
    fn new(state: SharedDraw) -> Self {
        GradientSide {
            state,
            seen: Seen::default(),
            stroke: false,
            squares: Squares::default(),
            had: Vec::new(),
            ramp: Ramp::joined(&GradientColors::default()),
            shows: Shows::default(),
        }
    }

    fn look(&mut self, stage: &Stage) {
        let seen = self.state.lock().seen(stage);
        self.stroke = self.state.lock().stroke_in_front;
        let is_path = |p: &&PrimPath| stage.prim(p).is_some_and(|v| v.is_a(&PrimType::ART_PATH));
        let at = (stage.revision(), seen.painted().to_vec(), self.stroke);
        let next = at.1.is_empty();
        if !next && self.seen.at.as_ref() == Some(&at) {
            return;
        }
        let item = paint::item(self.stroke);
        let paths: Vec<PrimPath> = at.1.iter().filter(is_path).cloned().collect();
        let of = match next {
            true => Of::next(&self.state.lock().paint, item),
            false => paths.iter().find_map(|p| Of::read(&stage.prim(p)?, item)),
        };
        // (While something of it is dragged the ramp is ahead of the project.)
        if !self.shows.is_on() && self.seen.of != of {
            let ramp = Ramp::joined(&of.clone().unwrap_or_default().colors);
            if ramp.g != self.ramp.g {
                self.ramp = ramp;
            }
        }
        self.seen = Seen {
            any: !next,
            at: Some(at),
            paths,
            of,
        };
    }

    fn now(&self) -> Of {
        self.seen.of.clone().unwrap_or_default()
    }

    /// Has all that is selected painted with `of`; `placed`: it is laid anew, too, as for what had
    /// none.
    fn give(&mut self, cx: &mut PanelContext<'_>, of: &Of, placed: bool, step: Step) {
        if step == Step::Back {
            self.seen.at = None;
            return self.shows.run(cx, Vec::new(), step);
        }
        let item = paint::item(self.stroke);
        if !self.seen.any {
            // What is drawn next: where it is laid is known then.
            self.state.lock().paint.extend(of.all(item, None));
            return;
        }
        // (While something is shown those that had none have one.)
        if !self.shows.is_on() {
            let has = |p: &&PrimPath| {
                let view = cx.stage.prim(p);
                view.is_some_and(|v| Of::read(&v, item).is_some())
            };
            self.had = self.seen.paths.iter().filter(has).cloned().collect();
        }
        let mut commands = Vec::new();
        let mut same: Vec<&PrimPath> = Vec::new();
        for path in &self.seen.paths {
            if !placed && self.had.contains(path) {
                same.push(path);
                continue;
            }
            // In its own coordinates.
            let area = place::bounds_with(cx.stage, path, Affine::IDENTITY);
            let set = of.all(item, area);
            commands.push(("art.set_look", json!({"objects": [path], "set": set})));
        }
        if !same.is_empty() {
            let set: BTreeMap<String, Value> = of.paint(item).into_iter().collect();
            commands.push(("art.set_look", json!({"objects": same, "set": set})));
        }
        self.shows.run(cx, commands, step);
    }

    /// The ramp says something else.
    fn give_colors(&mut self, cx: &mut PanelContext<'_>, step: Step) {
        let of = Of {
            colors: self.ramp.g.clone(),
            ..self.now()
        };
        self.give(cx, &of, false, step);
    }

    /// A small ramp: pressed, what is selected gets this gradient.
    fn preview(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let (rect, response) = ui.allocate_exact_size(vec2(33.0, 32.0), Sense::click());
        let response = response.labeled(egui::WidgetType::Button, tr("Gradient"));
        let of = self.now();
        bae_ui_panels::gradient::paint(ui, rect, &self.ramp.g, of.radial);
        let line = if response.hovered() {
            color::TEXT_STRONG
        } else {
            color::DIVIDER
        };
        let line = Stroke::new(1.0, line);
        ui.painter()
            .rect_stroke(rect, 0.0, line, StrokeKind::Outside);
        if response.clicked() && self.seen.of.is_none() {
            let of = Of {
                colors: self.ramp.g.clone(),
                ..of
            };
            self.give(cx, &of, true, Step::Done);
        }
    }

    fn slider(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let size = vec2(ui.available_width().max(60.0), 44.0);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let ramp = Rect::from_min_max(
            pos2(rect.left() + 8.0, rect.top() + 11.0),
            pos2(rect.right() - 8.0, rect.top() + 25.0),
        );
        let id = ui.id().with("ramp");
        let step = match self.ramp.stops(ui, id, ramp) {
            RampEdit::None => None,
            RampEdit::Going => Some(Step::Going),
            RampEdit::Done => Some(Step::Done),
        };
        if let Some(step) = step {
            // (Nothing that has one: it is only looked at.)
            let changed = self.ramp.g != self.now().colors || self.shows.is_on();
            if changed && self.seen.of.is_some() {
                self.give_colors(cx, step);
            }
        }
        // Two clicks on a stop: its color.
        let on = ui.input(|i| i.pointer.interact_pos().is_some_and(|p| rect.contains(p)));
        let button = egui::PointerButton::Primary;
        let twice = on && bae_ui::clicks::button_double_clicked(ui.ctx(), button);
        let Sel::Color(at) = self.ramp.sel else {
            return;
        };
        let [r, g, b] = self.ramp.g.colors[at].1;
        let mut rgba = [r, g, b, 1.0];
        let title = tr("Color of the Stop");
        let edit = color_picker::swatch_picker(ui.ctx(), id.with("color"), twice, title, &mut rgba);
        let (now, step) = match edit {
            ColorEdit::None => return,
            ColorEdit::Live(c) => (c, Step::Going),
            ColorEdit::Commit(c) => (c, Step::Done),
            ColorEdit::Cancel => return self.give_colors(cx, Step::Back),
        };
        self.ramp.g.colors[at].1 = [now[0], now[1], now[2]];
        self.give_colors(cx, step);
    }
}

impl Side for GradientSide {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        let of = self.now();
        let there = |value: Shown| match self.seen.of.is_some() {
            true => Is::Now(value),
            false => Is::Idle(Some(value)),
        };
        let number = |v: f64| there(Shown::Number(v));
        match control.id {
            // (The kind can be chosen for what has no gradient: it gets one.)
            "type" if self.seen.any && self.seen.paths.is_empty() => Is::Idle(None),
            "type" => Is::Now(Shown::Text(match (&self.seen.of, of.radial) {
                (None, _) => String::new(),
                (_, true) => "radial".into(),
                (_, false) => "linear".into(),
            })),
            "angle" => number(of.angle),
            "aspect" => match of.radial {
                true => number(of.aspect),
                false => Is::Idle(None),
            },
            "reverse" => there(Shown::On(false)),
            "delete_stop" => match self.ramp.can_delete() {
                true => there(Shown::On(false)),
                false => Is::Idle(None),
            },
            "stop_opacity" => match self.ramp.opacity() {
                Some(opacity) => number(opacity * 100.0),
                None => Is::Idle(None),
            },
            "location" => number(self.ramp.location() * 100.0),
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, cx: &mut PanelContext<'_>, control: &Part, value: Shown, step: Step) {
        let mut of = Of {
            colors: self.ramp.g.clone(),
            ..self.now()
        };
        match (control.id, value) {
            ("type", Shown::Text(kind)) if kind != "freeform" => {
                of.radial = kind == "radial";
                self.give(cx, &of, true, step);
            }
            ("angle", Shown::Number(angle)) => {
                of.angle = angle;
                self.give(cx, &of, true, step);
            }
            ("aspect", Shown::Number(aspect)) => {
                of.aspect = aspect;
                self.give(cx, &of, true, step);
            }
            ("stop_opacity", Shown::Number(opacity)) => {
                self.ramp.set_opacity(opacity / 100.0);
                self.give_colors(cx, step);
            }
            ("location", Shown::Number(at)) => {
                self.ramp.set_location(at / 100.0);
                self.give_colors(cx, step);
            }
            _ => {}
        }
    }

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        match control.id {
            "reverse" => self.ramp.reverse(),
            "delete_stop" => self.ramp.delete(),
            _ => return,
        }
        self.give_colors(cx, Step::Done);
    }

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, part: &Part) -> bool {
        match part.id {
            "preview" => self.preview(ui, cx),
            "paint" => {
                let state = self.state.clone();
                self.squares.ui(ui, cx, &state, vec2(34.0, 30.0));
            }
            "ramp" => self.slider(ui, cx),
            _ => return false,
        }
        true
    }

    fn unit(&self, cx: &PanelContext<'_>, name: &str) -> Unit {
        crate::windows::unit(cx, name)
    }
}

pub struct GradientPanel {
    window: &'static Window,
    side: GradientSide,
}

impl GradientPanel {
    pub fn new(spawn: &PanelSpawn<'_>, window: &'static Window) -> Self {
        GradientPanel {
            window,
            side: GradientSide::new(state::of(spawn.resources)),
        }
    }
}

impl Panel for GradientPanel {
    fn tab(&self, _: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(self.window.title.get())
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.side.look(cx.stage);
        table::show(ui, cx, self.window, &mut self.side);
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        table::menu(ui, cx, self.window, &mut self.side);
    }
}

pub const ZH: &[(&str, &str)] = &[("Color of the Stop", "色标颜色")];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    /// A new one reaches across all of what it is on, whatever its angle; read again it is the same.
    #[test]
    fn a_gradient_is_laid_over_all_of_it() {
        let color = [("fill:kind", Value::Enum("color".into()))];
        let mut desk = Desk::new(vec![
            rectangle([100.0, 100.0, 80.0, 40.0], &color),
            rectangle([300.0, 100.0, 20.0, 20.0], &color),
        ]);
        let objects = desk.objects.clone();
        desk.state.lock().select(objects.clone());
        let mut side = GradientSide::new(desk.state.clone());
        side.look(&desk.stage);
        assert_eq!(side.seen.paths.len(), 2);
        assert!(side.seen.of.is_none());
        let of = |desk: &Desk, n: usize| Of::read(&desk.stage.prim(&objects[n]).unwrap(), "fill");
        let ends = |desk: &Desk, n: usize| {
            let view = desk.stage.prim(&objects[n]).unwrap();
            ["fill:start_point", "fill:end_point"].map(|a| match view.value(a) {
                Some(Value::Vec2(v)) => *v,
                other => panic!("{other:?}"),
            })
        };
        let give = |desk: &mut Desk, side: &mut GradientSide, of: &Of, step: Step| {
            desk.go(|cx| side.give(cx, of, true, step));
            side.look(&desk.stage);
        };
        give(&mut desk, &mut side, &Of::default(), Step::Done);
        assert_eq!(ends(&desk, 0), [[-40.0, 0.0], [40.0, 0.0]]);
        assert_eq!(ends(&desk, 1), [[-10.0, 0.0], [10.0, 0.0]]);
        // Up: from below to the top.
        let up = Of {
            angle: 90.0,
            ..Of::default()
        };
        give(&mut desk, &mut side, &up, Step::Done);
        let [from, to] = ends(&desk, 0);
        assert!(near(from[1], 20.0) && near(to[1], -20.0), "{from:?} {to:?}");
        let read = side.seen.of.clone().unwrap();
        assert!(near(read.angle, 90.0) && !read.radial, "{read:?}");
        // Round, narrower than it is long, turned.
        let round = Of {
            radial: true,
            angle: 30.0,
            aspect: 50.0,
            ..Of::default()
        };
        give(&mut desk, &mut side, &round, Step::Done);
        let read = side.seen.of.clone().unwrap();
        assert!(
            read.radial && near(read.angle, 30.0) && near(read.aspect, 50.0),
            "{read:?}"
        );
        // One step for both, and what is only shown is gone again.
        desk.undo();
        assert!(!of(&desk, 0).unwrap().radial && !of(&desk, 1).unwrap().radial);
        side.look(&desk.stage);
        give(&mut desk, &mut side, &round, Step::Going);
        assert!(of(&desk, 0).unwrap().radial && of(&desk, 1).unwrap().radial);
        give(&mut desk, &mut side, &round, Step::Back);
        assert!(!of(&desk, 1).unwrap().radial);
        // One that is drawn after it has it over all of itself.
        let mut paint = [("fill:kind".to_owned(), Value::Enum("gradient".into()))].into();
        lay(&mut paint, Area::new(-5.0, -50.0, 5.0, 50.0));
        assert_eq!(paint["fill:start_point"], Value::Vec2([-5.0, 0.0]));
        assert_eq!(paint["fill:end_point"], Value::Vec2([5.0, 0.0]));
        // Colors alone leave it where it is.
        side.look(&desk.stage);
        let before = ends(&desk, 0);
        side.ramp.add(true, 0.25);
        side.ramp.set_opacity(0.5);
        desk.go(|cx| side.give_colors(cx, Step::Done));
        assert_eq!(ends(&desk, 0), before);
        let now = of(&desk, 1).unwrap().colors;
        assert_eq!((now.colors.len(), now.alphas[1]), (3, (0.25, 0.5)));
        // With nothing selected it is of what is drawn next.
        desk.state.lock().select(Vec::new());
        side.look(&desk.stage);
        assert!(side.seen.of.is_none());
        give(&mut desk, &mut side, &up, Step::Done);
        let read = side.seen.of.clone().unwrap();
        assert!(near(read.angle, 90.0) && !read.radial, "{read:?}");
    }
}
