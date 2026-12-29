//! The Brushes panel: what strokes can be drawn with, and the dialogs of a brush. A click gives it
//! to what is selected, and to the lines the paintbrush draws from then on.
// Covers in part: `ai:panel/Adobe BrushManager Menu Item`, `ai:menu/Adobe BrushManager Menu Item`: only calligraphic and art brushes draw, no libraries, strokes have no options of their own, not compared with Illustrator in a window yet

use bae_draw::brush;
use bae_draw::commands::new_name;
use bae_model::{PrimPath, PrimType, Stage, UNDO_GROUP, UndoGroup, Value};
use bae_ui::{Invocation, Panel, PanelContext, PanelSpawn, TabInfo};
use bae_ui_panels::colors::{self, Did, Mark, Swatch, Tile, View};
use bae_ui_panels::table::{self, Is, Part, Side, Step, Unit, Value as Shown, Values, Window};
use egui::{Color32, Sense, Shape, Stroke, Ui, vec2};
use serde_json::{Map, Value as Json, json};

use crate::i18n::tr;
use crate::previews::Previews;
use crate::state::{self, DrawState, SharedDraw};

pub const BRUSHES: &str = "ai.brushes";
const NEW: &str = "ai.new_brush";
const NIB: &str = "ai.brush.calligraphic";
const ART: &str = "ai.brush.art";
/// What the dialogs run.
pub const RUN: &str = "brush.set";

const KINDS: [(&str, &str); 5] = [
    ("show_calligraphic", "calligraphic"),
    ("show_scatter", "scatter"),
    ("show_pattern", "pattern"),
    ("show_bristle", "bristle"),
    ("show_art", "art"),
];
const VIEWS: [(&str, View); 2] = [
    ("view_thumbnails", View::tiles(32.0)),
    ("view_list", View::SMALL_LIST),
];

fn text(stage: &Stage, brush: &PrimPath, attr: &str) -> Option<String> {
    let view = stage.prim(brush)?;
    Some(view.value(attr)?.as_str()?.to_owned())
}

fn kind_of(stage: &Stage, brush: &PrimPath) -> String {
    text(stage, brush, "brush_kind").unwrap_or_else(|| "calligraphic".into())
}

/// Whether strokes can be drawn with it: an art brush has a box, a pattern brush tiles, else it does
/// what nothing here draws.
fn draws(stage: &Stage, brush: &PrimPath) -> bool {
    let has_box = || {
        let view = stage.prim(brush);
        view.is_some_and(|v| matches!(v.value("size"), Some(Value::Vec2(_))))
    };
    match kind_of(stage, brush).as_str() {
        "calligraphic" => true,
        "art" => has_box(),
        "pattern" => !bae_draw::query::artwork(stage, brush).is_empty(),
        _ => false,
    }
}

/// The brush the paintbrush draws with: the one that was chosen last, or the first.
pub fn current(stage: &Stage, state: &mut DrawState) -> Option<PrimPath> {
    let drawing = state.drawing(stage)?;
    let all = brush::all(stage, &drawing);
    let chosen = state.brush.clone().filter(|b| all.contains(b));
    let chosen = chosen.filter(|b| draws(stage, b));
    chosen.or_else(|| all.into_iter().find(|b| draws(stage, b)))
}

/// The paths in `selection`: what can have a brush.
fn paths(stage: &Stage, selection: &[PrimPath]) -> Vec<PrimPath> {
    let mut out = Vec::new();
    let mut open: Vec<PrimPath> = selection.to_vec();
    while let Some(art) = open.pop() {
        let is = |t: &PrimType| stage.prim(&art).is_some_and(|v| v.is_a(t));
        if is(&PrimType::ART_PATH) {
            out.push(art);
        } else if is(&PrimType::ART_GROUP) || is(&PrimType::ART_LAYER) {
            open.extend(bae_draw::query::artwork(stage, &art));
        }
    }
    out
}

fn typed(value: Value) -> Json {
    serde_json::to_value(value).unwrap_or_default()
}

/// Gives `brush` to the strokes of `paths`, and a black stroke to what has none, in one step.
fn give(cx: &mut PanelContext<'_>, paths: &[PrimPath], brush: &PrimPath) {
    let has_stroke = |art: &&PrimPath| {
        let kind = text(cx.stage, art, "stroke:kind");
        kind.is_some_and(|k| k != "none")
    };
    let (with, without): (Vec<&PrimPath>, Vec<&PrimPath>) = paths.iter().partition(has_stroke);
    let group = UndoGroup::new();
    let both = !with.is_empty() && !without.is_empty();
    for (objects, is_new) in [(with, false), (without, true)] {
        if objects.is_empty() {
            continue;
        }
        let mut set = json!({"stroke:brush": typed(Value::PrimRef(brush.clone()))});
        if is_new {
            set["stroke:kind"] = typed(Value::Enum("color".into()));
            set["stroke:color"] = typed(Value::Color([0.0, 0.0, 0.0, 1.0]));
            set["stroke:width"] = typed(Value::Float(1.0));
        }
        let mut params = json!({"objects": objects, "set": set});
        if both {
            params[UNDO_GROUP] = json!(group);
        }
        cx.invoke_with("art.set_look", params);
    }
}

pub struct BrushSide {
    state: SharedDraw,
    view: View,
    /// Kinds that are not shown.
    hidden: Vec<&'static str>,
    drawing: Option<PrimPath>,
    /// Of the revision the tiles are of, and which kinds.
    at: Option<(u64, Option<PrimPath>, usize)>,
    all: Vec<(PrimPath, Swatch<'static>)>,
    last: Option<usize>,
    /// The paths that are selected, and those of them with a brush.
    paths: Vec<PrimPath>,
    drawn: Vec<PrimPath>,
    /// The brushes these have.
    selected: Vec<PrimPath>,
}

impl BrushSide {
    fn new(state: SharedDraw) -> Self {
        BrushSide {
            state,
            view: VIEWS[0].1,
            hidden: Vec::new(),
            drawing: None,
            at: None,
            all: Vec::new(),
            last: None,
            paths: Vec::new(),
            drawn: Vec::new(),
            selected: Vec::new(),
        }
    }

    fn look(&mut self, cx: &PanelContext<'_>) {
        let mut state = self.state.lock();
        self.drawing = state.drawing(cx.stage);
        let selection = state.selection(cx.stage);
        let at = (cx.stage.revision(), self.drawing.clone(), self.hidden.len());
        if self.at.as_ref() != Some(&at) {
            let all = self.drawing.as_ref();
            let mut all = all.map_or(Vec::new(), |d| brush::all(cx.stage, d));
            state.brushes.retain(|b| all.contains(b));
            all.retain(|b| !self.hidden.contains(&kind_of(cx.stage, b).as_str()));
            let tile = |path: PrimPath| {
                let name = text(cx.stage, &path, "name").unwrap_or_default().into();
                let tile = Swatch {
                    tile: Tile::Picture(None),
                    name,
                    mark: Mark::None,
                    on: false,
                };
                (path, tile)
            };
            self.all = all.into_iter().map(tile).collect();
            self.at = Some(at);
        }
        self.paths = paths(cx.stage, &selection);
        let with = |art: &PrimPath| {
            let view = cx.stage.prim(art)?;
            view.value("stroke:brush")?.as_prim_ref().cloned()
        };
        self.drawn = self.paths.clone();
        self.drawn.retain(|art| with(art).is_some());
        let mut shown: Vec<PrimPath> = self.drawn.iter().filter_map(with).collect();
        shown.sort_unstable();
        shown.dedup();
        // (What is selected on the canvas is chosen here.)
        if self.selected != shown {
            if !shown.is_empty() {
                state.brushes.clone_from(&shown);
            }
            self.selected = shown;
        }
        for (path, tile) in &mut self.all {
            tile.on = state.brushes.contains(path);
        }
    }

    fn chosen(&self) -> Vec<PrimPath> {
        let all = self.all.iter().filter(|(_, tile)| tile.on);
        all.map(|(path, _)| path.clone()).collect()
    }

    fn did(&mut self, cx: &mut PanelContext<'_>, did: Did) {
        match did {
            Did::Clicked { at, twice, with } => {
                let Some((path, _)) = self.all.get(at).cloned() else {
                    return;
                };
                if twice {
                    self.options(cx, Some(path));
                    return;
                }
                let mut state = self.state.lock();
                let chosen = &mut state.brushes;
                if let (true, Some(last)) = (with.shift, self.last) {
                    let range = last.min(at)..=last.max(at);
                    let all = self.all.get(range).unwrap_or_default();
                    *chosen = all.iter().map(|(p, _)| p.clone()).collect();
                    return;
                }
                self.last = Some(at);
                if with.command {
                    match chosen.iter().position(|p| *p == path) {
                        Some(i) => _ = chosen.remove(i),
                        None => chosen.push(path),
                    }
                    return;
                }
                *chosen = vec![path.clone()];
                if !draws(cx.stage, &path) {
                    return cx.notice(tr("Nothing can be drawn with this brush yet"));
                }
                state.brush = Some(path.clone());
                drop(state);
                give(cx, &self.paths, &path);
            }
            Did::Moved { from, to } => {
                let Some((path, tile)) = self.all.get(from) else {
                    return;
                };
                let all = match tile.on {
                    true => self.chosen(),
                    false => vec![path.clone()],
                };
                let mut next = self.all.get(to..).unwrap_or_default().iter();
                let next = next.find(|(p, _)| !all.contains(p)).map(|(p, _)| p);
                cx.invoke_with("brush.move", json!({"brushes": all, "before": next}));
            }
            Did::Menu { .. } | Did::Folded { .. } => {}
        }
    }

    /// The dialog of `brush`, or for a new one.
    fn options(&self, cx: &mut PanelContext<'_>, brush: Option<PrimPath>) {
        let window = match &brush {
            None => NEW,
            Some(brush) if !draws(cx.stage, brush) => {
                return cx.notice(tr("Nothing can be drawn with this brush yet"));
            }
            Some(brush) => match kind_of(cx.stage, brush).as_str() {
                "art" => ART,
                _ => NIB,
            },
        };
        self.state.lock().asked_brush = brush;
        cx.invoke(window);
    }
}

impl Side for BrushSide {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        let can = |can: bool| match can {
            true => Is::Now(Shown::On(false)),
            false => Is::Idle(None),
        };
        if let Some((_, view)) = VIEWS.iter().find(|(id, _)| *id == control.id) {
            return Is::Now(Shown::On(self.view == *view));
        }
        if let Some((_, kind)) = KINDS.iter().find(|(id, _)| *id == control.id) {
            return Is::Now(Shown::On(!self.hidden.contains(kind)));
        }
        let chosen = || self.all.iter().filter(|(_, t)| t.on).count();
        match control.id {
            "new" => can(self.drawing.is_some()),
            "duplicate" | "delete" => can(chosen() > 0),
            "options" => can(chosen() == 1),
            "remove_stroke" => can(!self.drawn.is_empty()),
            "select_unused" => can(!self.all.is_empty()),
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Shown, _: Step) {}

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        if let Some((_, view)) = VIEWS.iter().find(|(id, _)| *id == control.id) {
            self.view = *view;
            return;
        }
        if let Some((_, kind)) = KINDS.iter().find(|(id, _)| *id == control.id) {
            match self.hidden.iter().position(|h| h == kind) {
                Some(at) => _ = self.hidden.remove(at),
                None => self.hidden.push(kind),
            }
            return;
        }
        let Some(drawing) = self.drawing.clone() else {
            return;
        };
        let chosen = self.chosen();
        match control.id {
            "new" => self.options(cx, None),
            "options" => self.options(cx, chosen.into_iter().next()),
            "duplicate" => cx.invoke_with("brush.duplicate", json!({"brushes": chosen})),
            "delete" => cx.invoke_with("brush.delete", json!({"brushes": chosen})),
            "remove_stroke" => {
                let params = json!({"objects": self.drawn, "clear": ["stroke:brush"]});
                cx.invoke_with("art.set_look", params);
            }
            "select_unused" => {
                let is_used = |b: &PrimPath| !brush::users(cx.stage, &drawing, b).is_empty();
                let all = self.all.iter().map(|(p, _)| p.clone());
                self.state.lock().brushes = all.filter(|b| !is_used(b)).collect();
            }
            _ => {}
        }
    }

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, part: &Part) -> bool {
        if part.id != "list" {
            return false;
        }
        if let (Some(previews), Some(drawing)) = (cx.resources.get::<Previews>(), &self.drawing) {
            let previews = previews.clone();
            for (path, tile) in &mut self.all {
                let picture = previews.get(cx, path);
                tile.tile = Tile::Picture(picture.map(|p| (p.id(), p.size_vec2())));
            }
            previews.make(ui, cx, drawing, View::LARGE.size);
        }
        let id = ui.id().with("brushes");
        let all: Vec<Swatch<'_>> = self.all.iter().map(|(_, s)| s.clone()).collect();
        if let Some(did) = colors::swatches(ui, id, self.view, &all) {
            self.did(cx, did);
        }
        true
    }

    fn unit(&self, cx: &PanelContext<'_>, name: &str) -> Unit {
        crate::windows::unit(cx, name)
    }
}

pub struct BrushPanel {
    window: &'static Window,
    side: BrushSide,
}

impl BrushPanel {
    pub fn new(spawn: &PanelSpawn<'_>, window: &'static Window) -> Self {
        BrushPanel {
            window,
            side: BrushSide::new(state::of(spawn.resources)),
        }
    }
}

impl Panel for BrushPanel {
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

/// The brushes a new document begins with: round ones, and a flat one.
pub fn basic() -> Json {
    let nib = |name: &str, diameter: f64, roundness: f64, angle: f64| {
        json!({"name": name, "set": {
            "diameter": typed(Value::Float(diameter)),
            "roundness": typed(Value::Float(roundness)),
            "angle": typed(Value::Float(angle)),
        }})
    };
    json!([
        nib(tr("Round, 3 pt"), 3.0, 100.0, 0.0),
        nib(tr("Round, 8 pt"), 8.0, 100.0, 0.0),
        nib(tr("Oval, 6 pt"), 6.0, 40.0, 45.0),
        nib(tr("Flat, 6 pt"), 6.0, 0.0, 90.0),
    ])
}

// ---------------------------------------------------------------- the dialogs

pub fn is_missing(window: &str, control: &str) -> bool {
    match window {
        ART => matches!(control, "guide_start" | "guide_end" | "pick"),
        _ => false,
    }
}

/// Which choices do something.
pub fn has_choice(window: &str, control: &str, choice: &str) -> bool {
    match (window, control) {
        (NEW, "type") => matches!(choice, "calligraphic" | "art"),
        (NIB, "angle_by" | "roundness_by" | "size_by") => choice == "fixed",
        (ART, "width_by") => choice == "fixed",
        (ART, "scale") => matches!(choice, "stretch" | "proportional"),
        (ART, "overlap") => choice == "adjust",
        _ => true,
    }
}

/// The names of the dialog and of the attributes.
const NUMBERS: [(&str, &str, &str, f64); 3] = [
    ("angle", "angle_variation", "angle", 0.0),
    ("roundness", "roundness_variation", "roundness", 100.0),
    ("size", "size_variation", "diameter", 9.0),
];
const TINTS: [(&str, &str); 4] = [
    ("none", "none"),
    ("tints", "tints"),
    ("shades", "tints_shades"),
    ("hue", "hue_shift"),
];

/// A name with a number that no brush of the drawing has.
fn free(cx: &PanelContext<'_>, state: &mut DrawState, name: &str) -> String {
    let all = state.drawing(cx.stage);
    let all = all.map_or(Vec::new(), |d| brush::all(cx.stage, &d));
    let taken: Vec<String> = all
        .iter()
        .filter_map(|b| text(cx.stage, b, "name"))
        .collect();
    let mut names = (1..).map(|i| format!("{name} {i}"));
    names.find(|n| !taken.contains(n)).unwrap_or_default()
}

pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    if ![NIB, ART].contains(&window.id) {
        return;
    }
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    let brush = state.asked_brush.clone();
    let brush = brush.filter(|b| cx.stage.has_prim(b));
    let view = brush.as_ref().and_then(|b| cx.stage.prim(b));
    let number = |attr: &str, usual: f64| {
        let value = view.as_ref().and_then(|v| v.value(attr)?.as_f64());
        value.unwrap_or(usual)
    };
    let word = |attr: &str| view.as_ref().and_then(|v| v.value(attr)?.as_str());
    let is_nib = window.id == NIB;
    let name = match &brush {
        Some(brush) => text(cx.stage, brush, "name").unwrap_or_default(),
        None if is_nib => free(cx, &mut state, tr("Calligraphic Brush")),
        None => free(cx, &mut state, tr("Art Brush")),
    };
    values.insert("name", Shown::Text(name));
    if is_nib {
        for ((id, vary, attr, usual), by) in
            NUMBERS
                .into_iter()
                .zip(["angle_by", "roundness_by", "size_by"])
        {
            values.insert(id, Shown::Number(number(attr, usual)));
            values.insert(vary, Shown::Number(number(&format!("{attr}_vary"), 0.0)));
            let goes = word(&format!("{attr}_by")).unwrap_or("fixed");
            values.insert(by, Shown::Text(goes.to_owned()));
        }
        return;
    }
    values.insert("width", Shown::Number(number("scale", 100.0)));
    let whole = view.as_ref().and_then(|v| v.value("proportional"));
    let whole = whole == Some(&Value::Bool(true));
    let scale = if whole { "proportional" } else { "stretch" };
    values.insert("scale", Shown::Text(scale.into()));
    let tint = word("tint").unwrap_or("none");
    let tint = TINTS.iter().find(|(_, attr)| *attr == tint);
    let tint = tint.map_or("none", |(id, _)| id);
    values.insert("colorize", Shown::Text(tint.to_owned()));
    let key = match view.as_ref().and_then(|v| v.value("key_color")) {
        Some(Value::Color(key)) => *key,
        _ => [0.0, 0.0, 0.0, 1.0],
    };
    values.insert("key", Shown::Color(key));
    for flip in ["flip_along", "flip_across"] {
        let on = view.as_ref().and_then(|v| v.value(flip));
        values.insert(flip, Shown::On(on == Some(&Value::Bool(true))));
    }
    // (It goes to the right, however it was made.)
    values.insert("direction", Shown::Text("right".into()));
}

/// The nib of a calligraphic brush, as it is with the numbers of the dialog.
pub fn own(ui: &mut Ui, part: &Part, values: &Values) -> bool {
    if !["shape", "preview"].contains(&part.id) || !values.contains_key("roundness_by") {
        return false;
    }
    let number = |id: &str| values.get(id).and_then(Shown::number).unwrap_or(0.0);
    let size = vec2(part.wide.max(72.0), 72.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 0.0, Color32::WHITE);
    // The left one is always as large; the other one is as large as it draws, if there is room.
    let half = match part.id {
        "shape" => 28.0,
        _ => (number("size") / 2.0).clamp(0.5, 34.0) as f32,
    };
    let high = half * (number("roundness") / 100.0).clamp(0.01, 1.0) as f32;
    let turn = egui::emath::Rot2::from_angle(-(number("angle").to_radians() as f32));
    let middle = rect.center();
    let around: Vec<egui::Pos2> = (0..48)
        .map(|i| {
            let (sin, cos) = (i as f32 / 48.0 * std::f32::consts::TAU).sin_cos();
            middle + turn * vec2(half * cos, high * sin)
        })
        .collect();
    match part.id {
        "shape" => {
            let line = Stroke::new(1.0, Color32::BLACK);
            p.add(Shape::closed_line(around, line));
            // Which way it lies.
            let to = turn * vec2(half + 6.0, 0.0);
            p.line_segment([middle - to, middle + to], Stroke::new(1.0, Color32::GRAY));
        }
        _ => _ = p.add(Shape::convex_polygon(around, Color32::BLACK, Stroke::NONE)),
    }
    true
}

/// What OK runs.
pub fn runs(cx: &PanelContext<'_>, window: &str, v: &Map<String, Json>) -> Option<Invocation> {
    let word = |id: &str| v.get(id).and_then(Json::as_str).unwrap_or_default();
    let number = |id: &str| v.get(id).and_then(Json::as_f64).unwrap_or(0.0);
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    let drawing = state.drawing(cx.stage)?;
    let selection = state.selection(cx.stage);
    if window == NEW {
        // (Its own dialog comes next.)
        return match word("type") {
            "art" => (!selection.is_empty()).then(|| Invocation::new(ART)),
            _ => Some(Invocation::new(NIB)),
        };
    }
    let mut set = Map::new();
    let mut put = |attr: String, value: Value| set.insert(attr, typed(value));
    if window == NIB {
        for ((id, vary, attr, _), by) in
            NUMBERS
                .into_iter()
                .zip(["angle_by", "roundness_by", "size_by"])
        {
            put(attr.to_owned(), Value::Float(number(id)));
            let goes = word(by);
            let vary = if goes == "fixed" { 0.0 } else { number(vary) };
            put(format!("{attr}_vary"), Value::Float(vary));
            put(format!("{attr}_by"), Value::Enum(goes.to_owned()));
        }
    } else {
        put("scale".into(), Value::Float(number("width")));
        put(
            "proportional".into(),
            Value::Bool(word("scale") == "proportional"),
        );
        let tint = TINTS.iter().find(|(id, _)| *id == word("colorize"));
        let tint = tint.map_or("none", |(_, attr)| attr);
        put("tint".into(), Value::Enum(tint.into()));
        for flip in ["flip_along", "flip_across"] {
            put(
                flip.into(),
                Value::Bool(v.get(flip) == Some(&Json::Bool(true))),
            );
        }
        let key: Option<[f64; 4]> = v
            .get("key")
            .and_then(|k| serde_json::from_value(k.clone()).ok());
        if let Some(key) = key {
            put("key_color".into(), Value::Color(key));
        }
    }
    let mut params = json!({"name": word("name"), "set": set});
    if window == ART {
        params["heading"] = word("direction").into();
    }
    let brush = state.asked_brush.clone().filter(|b| cx.stage.has_prim(b));
    if let Some(brush) = brush {
        params["brush"] = json!(brush);
        return Some(Invocation::with_params("brush.update", params));
    }
    if window == ART {
        if selection.is_empty() {
            return None;
        }
        params["set"]["brush_kind"] = typed(Value::Enum("art".into()));
        params["objects"] = json!(selection);
    }
    params["drawing"] = json!(drawing);
    params["prim"] = new_name("brush").into();
    Some(Invocation::with_params("brush.create", params))
}

pub const ZH: &[(&str, &str)] = &[
    (
        "Nothing can be drawn with this brush yet",
        "这种画笔还不能用来画",
    ),
    ("Calligraphic Brush", "书法画笔"),
    ("Art Brush", "艺术画笔"),
    ("Round, 3 pt", "3 点圆头"),
    ("Round, 8 pt", "8 点圆头"),
    ("Oval, 6 pt", "6 点椭圆头"),
    ("Flat, 6 pt", "6 点平头"),
    // What a step to undo is called.
    ("New Brush", "新建画笔"),
    ("Brush Options", "画笔选项"),
    ("Duplicate Brush", "复制画笔"),
    ("Move Brushes", "移动画笔"),
    ("Delete Brush", "删除画笔"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};
    use egui::Modifiers;

    fn names(side: &BrushSide) -> Vec<String> {
        side.all.iter().map(|(_, s)| s.name.to_string()).collect()
    }

    /// The answer of a dialog, with other values than it opened with.
    fn ask(
        desk: &mut Desk,
        id: &str,
        brush: Option<PrimPath>,
        other: &[(&'static str, Shown)],
    ) -> Option<Invocation> {
        desk.state.lock().asked_brush = brush;
        let window = crate::windows::tables().get(id).unwrap();
        let mut values = Values::new();
        desk.go(|cx| opens(cx, window, &mut values));
        values.extend(other.iter().cloned());
        let asked = values.iter().map(|(id, v)| ((*id).to_owned(), v.json()));
        let asked: Map<String, Json> = asked.collect();
        desk.go(|cx| runs(cx, id, &asked))
    }

    fn does(desk: &mut Desk, does: Option<Invocation>) {
        let does = does.unwrap();
        desk.go(|cx| cx.invoke_with(&does.id, does.params));
    }

    fn press(desk: &mut Desk, side: &mut BrushSide, id: &str) {
        let window = crate::windows::tables().get(BRUSHES).unwrap();
        let mut there = false;
        window.each(&mut |part| {
            if part.id != id || there {
                return;
            }
            there = true;
            desk.go(|cx| {
                side.look(cx);
                assert!(matches!(side.is(cx, part), Is::Now(_)), "{id}");
                side.press(cx, part);
            });
        });
        assert!(there, "{id}");
        desk.go(|cx| side.look(cx));
    }

    fn click(desk: &mut Desk, side: &mut BrushSide, at: usize) {
        let with = Modifiers::NONE;
        desk.go(|cx| {
            side.look(cx);
            side.did(
                cx,
                Did::Clicked {
                    at,
                    twice: false,
                    with,
                },
            );
        });
        desk.go(|cx| side.look(cx));
    }

    #[test]
    fn brushes_are_made_given_and_taken_away() {
        let blue = [
            ("stroke:kind", Value::Enum("color".into())),
            ("stroke:color", Value::Color([0.0, 0.0, 1.0, 1.0])),
        ];
        let mut desk = Desk::new(vec![
            rectangle([0.0, 0.0, 40.0, 20.0], &blue),
            rectangle([100.0, 0.0, 10.0, 10.0], &[]),
        ]);
        let objects = desk.objects.clone();
        let mut side = BrushSide::new(desk.state.clone());
        // A new one: first its kind is asked for, then what it is.
        let kind = |k: &str| [("type", Shown::Text(k.into()))];
        let next = ask(&mut desk, NEW, None, &kind("calligraphic"));
        assert_eq!(next, Some(Invocation::new(NIB)));
        assert_eq!(ask(&mut desk, NEW, None, &kind("art")), None, "of nothing");
        let made = ask(&mut desk, NIB, None, &[("size", Shown::Number(4.0))]);
        does(&mut desk, made);
        desk.state.lock().select(objects[..1].to_vec());
        let next = ask(&mut desk, NEW, None, &kind("art"));
        assert_eq!(next, Some(Invocation::new(ART)));
        let colors = [("colorize", Shown::Text("tints".into()))];
        let made = ask(&mut desk, ART, None, &colors);
        does(&mut desk, made);
        desk.go(|cx| side.look(cx));
        let nib = format!("{} 1", tr("Calligraphic Brush"));
        let art = format!("{} 1", tr("Art Brush"));
        assert_eq!(names(&side), [nib, art]);
        let value = |desk: &Desk, path: &PrimPath, attr: &str| {
            desk.stage.prim(path).unwrap().value(attr).cloned()
        };
        let brushes: Vec<PrimPath> = side.all.iter().map(|(p, _)| p.clone()).collect();
        assert_eq!(
            value(&desk, &brushes[0], "diameter"),
            Some(Value::Float(4.0))
        );
        let tint = Some(Value::Enum("tints".into()));
        assert_eq!(value(&desk, &brushes[1], "tint"), tint);

        // Given to both: what has no stroke gets a black one, all in one step.
        desk.state.lock().select(objects.clone());
        click(&mut desk, &mut side, 0);
        let of = |desk: &Desk, attr: &str| [0, 1].map(|i| value(desk, &objects[i], attr));
        let brush = Some(Value::PrimRef(brushes[0].clone()));
        assert_eq!(of(&desk, "stroke:brush"), [brush.clone(), brush]);
        let [blue, black] = [[0.0, 0.0, 1.0, 1.0], [0.0, 0.0, 0.0, 1.0]];
        let colors = [blue, black].map(|c| Some(Value::Color(c)));
        assert_eq!(of(&desk, "stroke:color"), colors);
        assert_eq!(side.chosen(), brushes[..1]);
        desk.undo();
        assert_eq!(of(&desk, "stroke:brush"), [None, None]);
        click(&mut desk, &mut side, 1);
        press(&mut desk, &mut side, "remove_stroke");
        assert_eq!(of(&desk, "stroke:brush"), [None, None]);
        // The paintbrush draws with the one that was clicked last.
        let now = {
            let mut state = desk.state.lock();
            current(&desk.stage, &mut state)
        };
        assert_eq!(now.as_ref(), Some(&brushes[1]));

        // Another size, another name; a copy, and one that goes.
        let other = [
            ("size", Shown::Number(12.0)),
            ("name", Shown::Text("Round".into())),
        ];
        let changed = ask(&mut desk, NIB, Some(brushes[0].clone()), &other);
        does(&mut desk, changed);
        desk.state.lock().select(objects[1..].to_vec());
        click(&mut desk, &mut side, 0);
        press(&mut desk, &mut side, "duplicate");
        assert_eq!(names(&side)[0], "Round");
        assert_eq!(names(&side)[2], "Round 1");
        press(&mut desk, &mut side, "select_unused");
        assert_eq!(
            side.chosen(),
            [&side.all[1].0, &side.all[2].0].map(Clone::clone)
        );
        press(&mut desk, &mut side, "delete");
        assert_eq!(names(&side), ["Round"]);
        // Kinds can be hidden.
        press(&mut desk, &mut side, "show_calligraphic");
        assert_eq!(names(&side), [""; 0]);
    }
}
