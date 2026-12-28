//! The Swatches panel: the colors, gradients and patterns of a drawing, and its dialogs.
// Covers in part: `ai:panel/Adobe Swatches Menu Item`, `ai:menu/Adobe Swatches Menu Item`: no libraries, no ASE files, no search, no merging, options of one at a time, not compared with Illustrator in a window yet

use std::collections::{BTreeMap, HashSet};

use bae_draw::swatches::{self, Entry};
use bae_model::{PrimPath, Stage, Value};
use bae_ui::color_picker::hsb_to_rgb;
use bae_ui::{Invocation, Panel, PanelContext, PanelSpawn, TabInfo};
use bae_ui_panels::colors::{self, Did, Edit, Mark, Mixed, Model, Swatch, Tile, View};
use bae_ui_panels::table::{self, Is, Part, Side, Step, Unit, Value as Shown, Values, Window};
use egui::{Ui, vec2};
use serde_json::{Map, Value as Json, json};

use crate::gradient::Of;
use crate::i18n::tr;
use crate::paint::{self, PRINT, Paint, Shows, Squares};
use crate::state::{self, SharedDraw};

pub const SWATCHES: &str = "ai.swatches";

/// What a tile is about.
#[derive(Clone, Debug, PartialEq)]
enum What {
    None,
    /// On every plate: all inks, or black.
    Registration,
    Swatch(PrimPath),
    Group(PrimPath),
}

impl What {
    fn path(&self) -> Option<&PrimPath> {
        match self {
            What::Swatch(path) | What::Group(path) => Some(path),
            _ => None,
        }
    }
}

const VIEWS: &[(&str, View)] = &[
    ("view_small", View::SMALL),
    ("view_medium", View::MEDIUM),
    ("view_large", View::LARGE),
    ("view_small_list", View::SMALL_LIST),
    ("view_large_list", View::LARGE_LIST),
];

pub struct SwatchSide {
    state: SharedDraw,
    squares: Squares,
    shows: Shows,
    view: View,
    drawing: Option<PrimPath>,
    /// Of the revision the tiles are of.
    at: Option<(u64, Option<PrimPath>)>,
    all: Vec<(What, Swatch<'static>)>,
    /// The last one that was pressed: with Shift all from there on.
    last: Option<usize>,
    /// What the front one was painted with when its swatch was looked for.
    of: Option<Paint>,
}

/// How swatch `path` looks.
fn swatch(stage: &Stage, path: &PrimPath) -> Option<Swatch<'static>> {
    let view = stage.prim(path)?;
    let name = view.value("name").and_then(Value::as_str);
    let kind = view.value("swatch_kind").and_then(Value::as_str);
    let of = |what: &str| match what {
        "kind" => view.value("swatch_kind"),
        what => view.value(what),
    };
    let (tile, mark) = match kind {
        Some("gradient") => {
            let of = Of::from_values(of).unwrap_or_default();
            (Tile::Gradient(of.colors, of.radial), Mark::None)
        }
        Some("pattern") => (Tile::Pattern, Mark::None),
        kind => {
            let (color, ink, tint) = swatches::shown(stage, path)?;
            let rgb = paint::mixed(color.as_ref(), ink.as_ref()).rgb;
            let tile = Tile::Color(rgb.map(|v| 1.0 - (1.0 - v) * tint / 100.0));
            let base = view.value("swatch").is_some();
            let mark = match (kind, swatches::is_global(&view) || base) {
                (Some("spot"), _) => Mark::Spot,
                (_, true) => Mark::Global,
                _ => Mark::None,
            };
            (tile, mark)
        }
    };
    Some(Swatch {
        tile,
        name: name.unwrap_or_default().to_owned().into(),
        mark,
        on: false,
    })
}

fn tiles(stage: &Stage, drawing: &PrimPath) -> Vec<(What, Swatch<'static>)> {
    let own = |tile: Tile, name: &str| Swatch {
        tile,
        name: name.to_owned().into(),
        mark: Mark::None,
        on: false,
    };
    let mut out = vec![
        (What::None, own(Tile::None, tr("[None]"))),
        (
            What::Registration,
            own(Tile::Registration, tr("[Registration]")),
        ),
    ];
    let one = |path: PrimPath| Some((What::Swatch(path.clone()), swatch(stage, &path)?));
    for entry in swatches::entries(stage, drawing) {
        match entry {
            Entry::Swatch(path) => out.extend(one(path)),
            Entry::Group(path, inside) => {
                let view = stage.prim(&path);
                let name = view.as_ref().and_then(|v| v.value("name")?.as_str());
                let tile = own(Tile::Group, name.unwrap_or_default());
                out.push((What::Group(path), tile));
                out.extend(inside.into_iter().filter_map(one));
            }
        }
    }
    out
}

impl SwatchSide {
    fn new(state: SharedDraw) -> Self {
        SwatchSide {
            state,
            squares: Squares::default(),
            shows: Shows::default(),
            view: View::SMALL,
            drawing: None,
            at: None,
            all: Vec::new(),
            last: None,
            of: None,
        }
    }

    fn look(&mut self, cx: &PanelContext<'_>) {
        self.squares.painted.look(&self.state, cx.stage);
        self.drawing = self.state.lock().drawing(cx.stage);
        let at = (cx.stage.revision(), self.drawing.clone());
        if self.at.as_ref() != Some(&at) {
            let drawing = self.drawing.as_ref();
            self.all = drawing.map_or(Vec::new(), |d| tiles(cx.stage, d));
            self.at = Some(at);
        }
        let stroke = self.state.lock().stroke_in_front;
        let front = self.squares.painted.front(stroke).cloned();
        if self.of != front {
            self.find(cx.stage, front.as_ref());
            self.of = front;
        }
        let state = self.state.lock();
        for (what, tile) in &mut self.all {
            tile.on = match what {
                What::None => self.of == Some(Paint::None),
                what => what.path().is_some_and(|p| state.swatches.contains(p)),
            };
        }
    }

    /// The swatch of what is selected is selected here.
    fn find(&self, stage: &Stage, paint: Option<&Paint>) {
        let color = |c: &Mixed| {
            let [r, g, b] = c.rgb;
            Value::Color([r, g, b, 1.0])
        };
        let is = |path: &PrimPath| match paint {
            Some(Paint::Color(_, Some((swatch, _)))) => swatch == path,
            Some(Paint::Color(all, None)) => {
                let ink = all.ink.map(|ink| Value::FloatList(ink.to_vec()));
                let view = stage.prim(path);
                view.is_some_and(|v| {
                    !swatches::is_global(&v) && swatches::is_color(&v, &color(all), ink.as_ref())
                })
            }
            _ => false,
        };
        let mut all = self.all.iter().filter_map(|(what, _)| what.path());
        // (One that is chosen already is it, among several that are the same.)
        let mut state = self.state.lock();
        if !state.swatches.iter().any(is) {
            state.swatches = all.find(|p| is(p)).cloned().into_iter().collect();
        }
    }

    fn chosen(&self) -> Vec<PrimPath> {
        let chosen = self.state.lock().swatches.clone();
        let there = self.all.iter().filter_map(|(what, _)| what.path());
        let there = there.filter(|p| chosen.contains(p));
        there.cloned().collect()
    }

    fn did(&mut self, cx: &mut PanelContext<'_>, did: Did) {
        match did {
            Did::Clicked { at, twice, with } => {
                let Some((what, _)) = self.all.get(at).cloned() else {
                    return;
                };
                if twice {
                    if let What::Swatch(_) = what {
                        cx.invoke("ai.swatch_options");
                    }
                    return;
                }
                if let Some(path) = what.path() {
                    let mut state = self.state.lock();
                    let chosen = &mut state.swatches;
                    if with.shift
                        && let Some(last) = self.last
                    {
                        let range = last.min(at)..=last.max(at);
                        let all = self.all[range].iter().filter_map(|(w, _)| w.path());
                        *chosen = all.cloned().collect();
                        return;
                    }
                    self.last = Some(at);
                    if with.command {
                        match chosen.iter().position(|p| p == path) {
                            Some(i) => _ = chosen.remove(i),
                            None => chosen.push(path.clone()),
                        }
                        return;
                    }
                    *chosen = vec![path.clone()];
                } else {
                    self.state.lock().swatches.clear();
                }
                self.apply(cx, &what);
            }
            Did::Moved { from, to } => self.moved(cx, from, to),
            Did::Menu { .. } | Did::Folded { .. } => {}
        }
    }

    fn apply(&mut self, cx: &mut PanelContext<'_>, what: &What) {
        let stroke = self.state.lock().stroke_in_front;
        let painted = &self.squares.painted;
        let all = match what {
            What::None => return paint::act(cx, "none"),
            What::Registration => {
                let black = Mixed {
                    rgb: [0.0; 3],
                    ink: Some([1.0; 4]),
                };
                let all = paint::values(black, painted.cmyk);
                painted.set(cx.stage, &self.state, stroke, all)
            }
            What::Swatch(path) => painted.use_swatch(cx.stage, &self.state, stroke, path),
            What::Group(_) => return,
        };
        self.shows.run(cx, all, Step::Done);
    }

    /// Those that are chosen, or the one at `from`, go before `to`.
    fn moved(&self, cx: &mut PanelContext<'_>, from: usize, to: usize) {
        let Some(path) = self.all.get(from).and_then(|(w, _)| w.path()).cloned() else {
            return;
        };
        let chosen = self.chosen();
        let mut all = if chosen.contains(&path) {
            chosen
        } else {
            vec![path]
        };
        let is_group = |p: &PrimPath| {
            let what = What::Group(p.clone());
            self.all.iter().any(|(w, _)| *w == what)
        };
        // Which group it comes into: that of the one before it.
        let mut before = self.all[..to].iter().rev();
        let group = before.find_map(|(what, _)| match what {
            What::Group(group) => Some(Some(group.clone())),
            What::Swatch(p) if !p.parent().is_some_and(|p| is_group(&p)) => Some(None),
            _ => None,
        });
        let mut group = group.flatten();
        if all.iter().any(&is_group) {
            all.retain(&is_group);
            group = None;
        }
        let within = |p: &PrimPath| match &group {
            Some(group) => p.parent().as_ref() == Some(group),
            None => !p.parent().is_some_and(|p| is_group(&p)),
        };
        let next = self.all.get(to..).unwrap_or_default().iter();
        let mut next = next.filter_map(|(what, _)| what.path());
        let next = match (&group, all.iter().any(is_group)) {
            // (Behind the last of a group is its end, not the next one.)
            (Some(_), _) => next.next().filter(|p| within(p)),
            // (A group goes before a group.)
            (_, true) => next.find(|p| is_group(p)),
            _ => next.find(|p| within(p)),
        };
        let params = json!({"swatches": all, "into": group, "before": next});
        cx.invoke_with("swatch.move", params);
    }

    /// The single ones and those of each group, by `key`.
    fn sort<K: Ord>(&self, cx: &mut PanelContext<'_>, key: impl Fn(&Swatch<'_>) -> K) {
        type Keyed<K> = Vec<(K, PrimPath)>;
        let mut groups: Vec<(Option<PrimPath>, Keyed<K>)> = vec![(None, Vec::new())];
        for (what, tile) in &self.all {
            match what {
                What::Group(path) => groups.push((Some(path.clone()), Vec::new())),
                What::Swatch(path) => {
                    if let Some((_, all)) = groups.last_mut() {
                        all.push((key(tile), path.clone()));
                    }
                }
                _ => {}
            }
        }
        // (Before the groups the single ones.)
        let first = groups.get(1).and_then(|(group, _)| group.clone());
        let undo = bae_model::UndoGroup::new();
        for (group, mut all) in groups {
            if all.is_sorted_by(|a, b| a.0 <= b.0) {
                continue;
            }
            all.sort_by(|a, b| a.0.cmp(&b.0));
            let all: Vec<PrimPath> = all.into_iter().map(|(_, path)| path).collect();
            let before = first.as_ref().filter(|_| group.is_none());
            let mut params = json!({"swatches": all, "into": group, "before": before});
            params[bae_model::UNDO_GROUP] = json!(undo);
            cx.invoke_with("swatch.move", params);
        }
    }
}

/// `prim`'s own attributes, for one that is the same.
fn values(stage: &Stage, path: &PrimPath) -> BTreeMap<String, Value> {
    let Some(view) = stage.prim(path) else {
        return BTreeMap::new();
    };
    let names = view.attr_names().into_iter().filter(|n| *n != "name");
    let all = names.filter_map(|n| Some((n.to_owned(), view.value(n)?.clone())));
    all.collect()
}

fn name_of(stage: &Stage, path: &PrimPath) -> String {
    let view = stage.prim(path);
    let name = view.as_ref().and_then(|v| v.value("name")?.as_str());
    name.unwrap_or_default().to_owned()
}

impl Side for SwatchSide {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        let can = |can: bool| match can {
            true => Is::Now(Shown::On(false)),
            false => Is::Idle(None),
        };
        if let Some((_, view)) = VIEWS.iter().find(|(id, _)| *id == control.id) {
            return Is::Now(Shown::On(self.view == *view));
        }
        if self.drawing.is_none() {
            return Is::Idle(None);
        }
        let chosen = self.chosen();
        let group = |p: &PrimPath| {
            let what = What::Group(p.clone());
            self.all.iter().any(|(w, _)| *w == what)
        };
        match control.id {
            "view" => Is::Now(Shown::Text(
                if self.view.list { "list" } else { "thumbnails" }.into(),
            )),
            "new_swatch" | "new_group" | "select_unused" | "add_used" | "sort_name"
            | "sort_kind" => can(true),
            "delete" => can(!chosen.is_empty()),
            "duplicate" => can(chosen.iter().any(|p| !group(p))),
            "options" => can(chosen.len() == 1 && !group(&chosen[0])),
            "ungroup" => can(chosen.iter().any(group)),
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, control: &Part, value: Shown, _: Step) {
        if let ("view", Shown::Text(view)) = (control.id, value) {
            self.view = match view.as_str() {
                "list" => View::SMALL_LIST,
                _ => View::SMALL,
            };
        }
    }

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        if let Some((_, view)) = VIEWS.iter().find(|(id, _)| *id == control.id) {
            self.view = *view;
            return;
        }
        let Some(drawing) = self.drawing.clone() else {
            return;
        };
        let chosen = self.chosen();
        match control.id {
            "new_swatch" => cx.invoke("ai.new_swatch"),
            "new_group" => cx.invoke("ai.new_swatch_group"),
            "options" => cx.invoke("ai.swatch_options"),
            "delete" => {
                self.state.lock().swatches.clear();
                cx.invoke_with("swatch.delete", json!({"swatches": chosen}));
            }
            "duplicate" => {
                let all = chosen.iter().filter(|p| {
                    cx.stage
                        .prim(p)
                        .is_some_and(|v| v.is_a(&bae_model::PrimType::SWATCH))
                });
                let copy = |p: &PrimPath| {
                    let name = tr("{name} copy").replace("{name}", &name_of(cx.stage, p));
                    json!({"name": name, "set": values(cx.stage, p)})
                };
                let all: Vec<Json> = all.map(copy).collect();
                let params = json!({"drawing": drawing, "swatches": all});
                cx.invoke_with("swatch.create", params);
            }
            "ungroup" => {
                let groups = chosen.into_iter().filter(|p| {
                    let what = What::Group(p.clone());
                    self.all.iter().any(|(w, _)| *w == what)
                });
                let undo = bae_model::UndoGroup::new();
                for group in groups {
                    let mut params = json!({"group": group});
                    params[bae_model::UNDO_GROUP] = json!(undo);
                    cx.invoke_with("swatch.ungroup", params);
                }
            }
            "select_unused" => {
                let (colors, used) = swatches::used(cx.stage, &drawing);
                let key =
                    |(color, ink): &(Value, Option<Value>)| swatches::key(color, ink.as_ref());
                let colors: HashSet<_> = colors.iter().map(key).collect();
                let is_used = |path: &PrimPath| {
                    let Some(view) = cx.stage.prim(path) else {
                        return true;
                    };
                    let kind = view.value("swatch_kind").and_then(Value::as_str);
                    let other = matches!(kind, Some("gradient" | "pattern"));
                    other
                        || used.contains(path)
                        || swatches::plain_key(&view).is_some_and(|key| colors.contains(&key))
                };
                let all = swatches::all(cx.stage, &drawing).into_iter();
                self.state.lock().swatches = all.filter(|p| !is_used(p)).collect();
            }
            "add_used" => {
                let (colors, _) = swatches::used(cx.stage, &drawing);
                let known = swatches::all(cx.stage, &drawing);
                let known = known.iter().filter_map(|p| cx.stage.prim(p));
                let known: HashSet<_> = known.filter_map(|v| swatches::plain_key(&v)).collect();
                let is_new = |(color, ink): &&(Value, Option<Value>)| {
                    !known.contains(&swatches::key(color, ink.as_ref()))
                };
                let new = colors.iter().filter(is_new).map(|(color, ink)| {
                    let mut set = json!({"color": color});
                    if let Some(ink) = ink {
                        set["ink"] = json!(ink);
                    }
                    json!({"set": set})
                });
                let new: Vec<Json> = new.collect();
                if !new.is_empty() {
                    let params = json!({"drawing": drawing, "swatches": new});
                    cx.invoke_with("swatch.create", params);
                }
            }
            "sort_name" => self.sort(cx, |s| s.name.to_lowercase()),
            "sort_kind" => self.sort(cx, |s| match (&s.tile, s.mark) {
                (Tile::Color(_), Mark::None) => 0,
                (Tile::Color(_), Mark::Global) => 1,
                (Tile::Color(_), Mark::Spot) => 2,
                (Tile::Gradient(..), _) => 3,
                _ => 4,
            }),
            _ => {}
        }
    }

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, part: &Part) -> bool {
        match part.id {
            "paint" => {
                let state = self.state.clone();
                self.squares.ui(ui, cx, &state, vec2(40.0, 30.0));
            }
            "recent_colors" => {
                if let Some(color) = crate::colors::recent(ui, &self.state) {
                    let stroke = self.state.lock().stroke_in_front;
                    let painted = &self.squares.painted;
                    let all = paint::values(color, painted.cmyk);
                    let all = painted.set(cx.stage, &self.state, stroke, all);
                    self.shows.run(cx, all, Step::Done);
                }
            }
            "list" => {
                let id = ui.id().with("swatches");
                let all: Vec<Swatch<'_>> = self.all.iter().map(|(_, s)| s.clone()).collect();
                if let Some(did) = colors::swatches(ui, id, self.view, &all) {
                    self.did(cx, did);
                }
            }
            _ => return false,
        }
        true
    }

    fn unit(&self, cx: &PanelContext<'_>, name: &str) -> Unit {
        crate::windows::unit(cx, name)
    }
}

pub struct SwatchPanel {
    window: &'static Window,
    side: SwatchSide,
}

impl SwatchPanel {
    /// The same beside the panel, where a square opens it.
    pub fn of(state: SharedDraw) -> Self {
        SwatchPanel {
            window: crate::windows::tables()
                .get(SWATCHES)
                .expect("it is a table"),
            side: SwatchSide::new(state),
        }
    }

    pub fn new(spawn: &PanelSpawn<'_>, window: &'static Window) -> Self {
        SwatchPanel {
            window,
            side: SwatchSide::new(state::of(spawn.resources)),
        }
    }
}

impl Panel for SwatchPanel {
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

// ---------------------------------------------------------------- dialogs

/// What the dialogs run.
pub const COMMANDS: &[&str] = &["swatch.create", "swatch.set", "swatch.create_group"];

const NEW: &str = "ai.new_swatch";
const OPTIONS: &str = "ai.swatch_options";
const GROUP: &str = "ai.new_swatch_group";

/// The color of the sliders goes with the other values of a dialog.
const RGB: &str = "swatch rgb";
const INK: [&str; 4] = ["swatch c", "swatch m", "swatch y", "swatch k"];

pub fn is_missing(window: &str, control: &str) -> bool {
    match window {
        NEW | OPTIONS => control == "to_library",
        GROUP => control != "name" && control != "from",
        _ => false,
    }
}

fn keep(values: &mut Values, color: Mixed) {
    let [r, g, b] = color.rgb;
    values.insert(RGB, Shown::Color([r, g, b, 1.0]));
    for (i, id) in INK.into_iter().enumerate() {
        match color.ink {
            Some(ink) => _ = values.insert(id, Shown::Number(ink[i])),
            None => _ = values.remove(id),
        }
    }
}

fn kept(get: impl Fn(&str) -> Option<Shown>) -> Mixed {
    let ink = INK.map(|id| get(id).and_then(|v| v.number()));
    Mixed {
        rgb: match get(RGB) {
            Some(Shown::Color([r, g, b, _])) => [r, g, b],
            _ => [0.0; 3],
        },
        ink: match ink {
            [Some(c), Some(m), Some(y), Some(k)] => Some([c, m, y, k]),
            _ => None,
        },
    }
}

pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    let state = state::of(cx.resources);
    let mut painted = paint::Painted::default();
    painted.look(&state, cx.stage);
    let mut put = |id: &'static str, v: Shown| _ = values.insert(id, v);
    let mode = if painted.cmyk { "cmyk" } else { "rgb" };
    match window.id {
        NEW => {
            let stroke = state.lock().stroke_in_front;
            let color = match painted.front(stroke) {
                Some(Paint::Color(color, _)) => *color,
                _ => Mixed::default(),
            };
            put("mode", Shown::Text(mode.into()));
            put("name", Shown::Text(called(color, painted.cmyk)));
            keep(values, color);
        }
        OPTIONS => {
            let chosen = state.lock().swatches.first().cloned();
            let Some(view) = chosen.as_ref().and_then(|p| cx.stage.prim(p)) else {
                return;
            };
            let kind = view.value("swatch_kind").and_then(Value::as_str);
            let global = view.value("global") == Some(&Value::Bool(true));
            put("mode", Shown::Text(mode.into()));
            put("kind", Shown::Text(kind.unwrap_or("process").into()));
            put("global", Shown::On(global));
            if let Some(path) = &chosen {
                put("name", Shown::Text(name_of(cx.stage, path)));
            }
            keep(values, paint::mixed(view.value("color"), view.value("ink")));
        }
        GROUP => {
            let any = !state.lock().swatches.is_empty();
            let from = if any { "swatches" } else { "artwork" };
            put("from", Shown::Text(from.into()));
            put("name", Shown::Text(tr("Color Group 1").into()));
        }
        _ => {}
    }
}

/// As Illustrator names a color.
fn called(color: Mixed, cmyk: bool) -> String {
    let all = paint::values(color, cmyk);
    let of = |what: &str| all.iter().find(|(k, _)| *k == what).map(|(_, v)| v);
    bae_draw::commands::swatch_name(of("color"), of("ink"))
}

/// The sliders of the two dialogs of a color.
pub fn own(ui: &mut Ui, part: &Part, values: &mut Values) -> bool {
    if part.id != "sliders" {
        return false;
    }
    let mode = values.get("mode").and_then(Shown::text).and_then(Model::of);
    let model = mode.unwrap_or(Model::Rgb);
    let before = kept(|id| values.get(id).cloned());
    let mut now = before;
    let id = ui.id().with("sliders");
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(40.0, 40.0), egui::Sense::hover());
        colors::paint_tile(ui, rect, &Tile::Color(now.rgb));
        ui.vertical(|ui| {
            if colors::sliders(ui, id, model, &mut now, PRINT) == Edit::None {
                return;
            }
            // Its name says what it is, until somebody gives it another.
            let is = values.get("name").and_then(Shown::text);
            let own = [false, true].map(|cmyk| called(before, cmyk));
            if is.is_some_and(|name| own.iter().any(|own| own == name)) {
                let name = called(now, now.ink.is_some());
                values.insert("name", Shown::Text(name));
            }
            keep(values, now);
        });
    });
    true
}

pub fn runs(cx: &PanelContext<'_>, window: &str, v: &Map<String, Json>) -> Option<Invocation> {
    let state = state::of(cx.resources);
    let drawing = state.lock().drawing(cx.stage)?;
    let info = bae_draw::query::drawing_info(cx.stage, &drawing)?;
    let name = v.get("name").and_then(Json::as_str).unwrap_or_default();
    if window == GROUP {
        let mut params = json!({"drawing": drawing, "group": name});
        let chosen = state.lock().swatches.clone();
        match v.get("from").and_then(Json::as_str) {
            Some("swatches") => {
                let is = |p: &&PrimPath| {
                    let view = cx.stage.prim(p);
                    view.is_some_and(|v| v.is_a(&bae_model::PrimType::SWATCH))
                };
                params["with"] = json!(chosen.iter().filter(is).collect::<Vec<_>>());
            }
            _ => {
                let selection = state.lock().selection(cx.stage);
                params["swatches"] = json!(of_artwork(cx.stage, &drawing, &selection));
            }
        }
        return Some(Invocation::with_params("swatch.create", params));
    }
    let shown = |id: &str| match v.get(id)? {
        Json::Array(all) => {
            let all: Vec<f64> = all.iter().filter_map(Json::as_f64).collect();
            Some(Shown::Color(<[f64; 4]>::try_from(all.as_slice()).ok()?))
        }
        v => v.as_f64().map(Shown::Number),
    };
    let color = kept(shown);
    let mut set: Map<String, Json> = paint::values(color, info.cmyk)
        .into_iter()
        .filter(|(what, _)| *what != "kind")
        .map(|(what, v)| (what.to_owned(), json!(v)))
        .collect();
    let kind = v.get("kind").and_then(Json::as_str).unwrap_or("process");
    set.insert("swatch_kind".into(), json!(Value::Enum(kind.into())));
    let global = kind == "spot" || v.get("global") == Some(&Json::Bool(true));
    set.insert("global".into(), json!(Value::Bool(global)));
    Some(match window {
        OPTIONS => {
            let chosen = state.lock().swatches.first().cloned()?;
            // (A gradient or a pattern has a name only.)
            let view = cx.stage.prim(&chosen)?;
            let of = view.value("swatch_kind").and_then(Value::as_str);
            let mut params = json!({"swatch": chosen, "name": name});
            if !matches!(of, Some("gradient" | "pattern")) {
                params["set"] = Json::Object(set);
            }
            Invocation::with_params("swatch.update", params)
        }
        _ => {
            let new = json!([{"name": name, "set": set}]);
            let params = json!({"drawing": drawing, "swatches": new});
            Invocation::with_params("swatch.create", params)
        }
    })
}

/// The colors of what is selected, as swatches that things follow, as Illustrator makes them.
fn of_artwork(stage: &Stage, drawing: &PrimPath, selection: &[PrimPath]) -> Vec<Json> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    let mut open: Vec<PrimPath> = selection.to_vec();
    if open.is_empty() {
        open = bae_draw::query::layers(stage, drawing);
    }
    while let Some(art) = open.pop() {
        open.extend(bae_draw::query::artwork(stage, &art));
        let Some(view) = stage.prim(&art) else {
            continue;
        };
        for item in ["fill", "stroke"] {
            let of = |what: &str| view.value(&bae_draw::look::attr(item, what));
            let Some(color) = of("color") else { continue };
            let is = of("kind").and_then(Value::as_str) == Some("color");
            let ink = of("ink");
            if is && seen.insert(format!("{color:?} {ink:?}")) {
                let mut set = json!({"color": color, "global": Value::Bool(true)});
                if let Some(ink) = ink {
                    set["ink"] = json!(ink);
                }
                out.push(json!({"set": set}));
            }
        }
    }
    out
}

/// What a new document begins with: white, black, the hues light and dark, browns, three gradients
/// and grays.
pub fn basic(cmyk: bool) -> Json {
    let color = |rgb: [f64; 3]| {
        let color = match cmyk {
            // (Inks as people choose them: in steps of five percent.)
            true => {
                let ink = (PRINT.inks)(rgb).map(|v| (v * 20.0).round() / 20.0);
                Mixed {
                    rgb: (PRINT.rgb)(ink),
                    ink: Some(ink),
                }
            }
            false => Mixed { rgb, ink: None },
        };
        let all = paint::values(color, cmyk).into_iter();
        let set = all.filter(|(what, _)| *what != "kind");
        set.map(|(what, v)| (what.to_owned(), json!(v)))
            .collect::<Map<_, _>>()
    };
    let named = |name: &str, rgb: [f64; 3]| json!({"name": name, "set": color(rgb)});
    let plain = |rgb: [f64; 3]| json!({"set": color(rgb)});
    let mut single = vec![named(tr("White"), [1.0; 3]), named(tr("Black"), [0.0; 3])];
    let hues = [
        0.0, 20.0, 38.0, 52.0, 80.0, 130.0, 165.0, 190.0, 212.0, 240.0, 275.0, 325.0,
    ];
    for (full, light) in [(0.85, 0.95), (0.9, 0.55), (0.35, 0.95)] {
        let all = hues.iter().map(|hue| hsb_to_rgb([*hue, full, light]));
        single.extend(all.map(plain));
    }
    let browns = [0.75, 0.6, 0.45, 0.32, 0.2].map(|light| hsb_to_rgb([28.0, 0.55, light]));
    single.extend(browns.map(plain));
    let ramps = [
        ("White to Black", false, [[1.0; 3], [0.0; 3]]),
        ("Evening", false, [[0.98, 0.62, 0.25], [0.35, 0.16, 0.45]]),
        ("Glow", true, [[1.0, 0.95, 0.7], [0.93, 0.45, 0.1]]),
    ];
    single.extend(ramps.map(|(name, radial, [a, b])| {
        let ramp = bae_model::gradient::GradientColors {
            colors: vec![(0.0, a), (1.0, b)],
            ..Default::default()
        };
        let of = Of {
            colors: ramp,
            radial,
            ..Default::default()
        };
        let all = of.all("fill", None).into_iter();
        let set = all.filter_map(|(what, v)| {
            let what = what.strip_prefix("fill:")?;
            let is = what.starts_with("color") || what.starts_with("opacity");
            (is || what == "gradient_type").then(|| (what.to_owned(), json!(v)))
        });
        let mut set: Map<String, Json> = set.collect();
        set.insert("swatch_kind".into(), json!(Value::Enum("gradient".into())));
        json!({"name": tr(name), "set": set})
    }));
    let grays = (0..10).map(|i| plain([f64::from(i) / 10.0; 3]));
    let grays: Vec<Json> = grays.collect();
    json!([
        {"swatches": single},
        {"group": tr("Grays"), "swatches": grays},
    ])
}

pub const ZH: &[(&str, &str)] = &[
    ("[None]", "[无]"),
    ("White to Black", "白到黑"),
    ("Evening", "傍晚"),
    ("Glow", "暖光"),
    ("Grays", "灰色"),
    ("[Registration]", "[套版色]"),
    ("{name} copy", "{name} 副本"),
    ("Color Group 1", "颜色组 1"),
    // What a step to undo is called.
    ("New Swatch", "新建色板"),
    ("Swatch Options", "色板选项"),
    ("Delete Swatch", "删除色板"),
    ("Move Swatches", "移动色板"),
    ("Ungroup Color Group", "取消编组色板组"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};
    use egui::Modifiers;

    fn names(side: &SwatchSide) -> Vec<String> {
        side.all.iter().map(|(_, s)| s.name.to_string()).collect()
    }

    fn click(at: usize) -> Did {
        Did::Clicked {
            at,
            twice: false,
            with: Modifiers::NONE,
        }
    }

    #[test]
    fn a_swatch_paints_what_is_selected() {
        let fill = [("fill:kind", Value::Enum("color".into()))];
        let mut desk = Desk::new(vec![
            rectangle([0.0, 0.0, 40.0, 20.0], &fill),
            rectangle([90.0, 0.0, 10.0, 10.0], &fill),
        ]);
        let color = |c: [f64; 3]| json!(Value::Color([c[0], c[1], c[2], 1.0]));
        let kind = |k: &str| json!(Value::Enum(k.into()));
        let new = json!({"drawing": desk.drawing, "swatches": [
            {"name": "b", "set": {"color": color([0.2, 0.4, 0.6])}},
            {"name": "a", "set": {"color": color([1.0, 0.0, 0.0]), "global": Value::Bool(true)}},
            {"name": "c", "set": {"swatch_kind": kind("gradient")}},
        ]});
        desk.go(|cx| cx.invoke_with("swatch.create", new));
        let objects = desk.objects.clone();
        desk.state.lock().select(objects.clone());
        let mut side = SwatchSide::new(desk.state.clone());
        let does = |desk: &mut Desk, side: &mut SwatchSide, did: Did| {
            desk.go(|cx| {
                side.look(cx);
                side.did(cx, did);
            });
            desk.go(|cx| side.look(cx));
        };
        let of = |desk: &Desk, n: usize, attr: &str| {
            desk.stage.prim(&objects[n]).unwrap().value(attr).cloned()
        };
        let is = |v: &str| Some(Value::Enum(v.into()));
        does(&mut desk, &mut side, click(3));
        assert_eq!(names(&side)[2..], ["b", "a", "c"]);
        assert_eq!(of(&desk, 1, "fill:kind"), is("swatch"));
        assert!(side.all[3].1.on && !side.all[2].1.on);
        // The gradient is over each of them.
        does(&mut desk, &mut side, click(4));
        assert_eq!(
            of(&desk, 0, "fill:start_point"),
            Some(Value::Vec2([-20.0, 0.0]))
        );
        assert_eq!(
            of(&desk, 1, "fill:start_point"),
            Some(Value::Vec2([-5.0, 0.0]))
        );
        desk.undo();
        assert_eq!(of(&desk, 0, "fill:kind"), is("swatch"));
        assert_eq!(of(&desk, 1, "fill:kind"), is("swatch"));
        // To the stroke, which is in front now.
        desk.go(|cx| paint::act(cx, "front"));
        does(&mut desk, &mut side, click(2));
        assert_eq!(
            of(&desk, 0, "stroke:color"),
            Some(Value::Color([0.2, 0.4, 0.6, 1.0]))
        );
        does(&mut desk, &mut side, click(0));
        assert_eq!(of(&desk, 0, "stroke:kind"), is("none"));
        assert!(side.all[0].1.on);
        // By name, and one to the front of them.
        desk.go(|cx| side.sort(cx, |s| s.name.to_lowercase()));
        desk.go(|cx| side.look(cx));
        assert_eq!(names(&side)[2..], ["a", "b", "c"]);
        does(&mut desk, &mut side, Did::Moved { from: 4, to: 2 });
        assert_eq!(names(&side)[2..], ["c", "a", "b"]);
        // A group of the two that are chosen.
        let chosen = [3, 4].map(|i| side.all[i].0.path().unwrap().clone());
        desk.state.lock().swatches = chosen.to_vec();
        let asked = json!({"name": "Both", "from": "swatches"});
        let asked = asked.as_object().unwrap().clone();
        desk.go(|cx| {
            let does = runs(cx, GROUP, &asked).unwrap();
            cx.invoke_with(&does.id, does.params);
        });
        desk.go(|cx| side.look(cx));
        assert_eq!(names(&side)[2..], ["c", "Both", "a", "b"]);
        // A gradient is in no group; a color goes out of it, and into it again.
        does(&mut desk, &mut side, Did::Moved { from: 2, to: 5 });
        assert_eq!(names(&side)[2..], ["c", "Both", "a", "b"]);
        does(&mut desk, &mut side, Did::Moved { from: 4, to: 2 });
        assert_eq!(names(&side)[2..], ["a", "c", "Both", "b"]);
        does(&mut desk, &mut side, Did::Moved { from: 2, to: 6 });
        assert_eq!(names(&side)[2..], ["c", "Both", "b", "a"]);
    }

    /// Those of a new document are what the command takes, and in one of inks they have some.
    #[test]
    fn a_new_document_has_colors() {
        for cmyk in [false, true] {
            let mut desk = Desk::new(Vec::new());
            let mode = if cmyk { "cmyk" } else { "rgb" };
            let new = json!({"color_mode": mode, "swatches": basic(cmyk)});
            desk.go(|cx| cx.invoke_with("drawing.create", new));
            let drawings = bae_draw::query::drawings(&desk.stage);
            let new = drawings.iter().find(|d| **d != desk.drawing).unwrap();
            let all = tiles(&desk.stage, new);
            assert_eq!(all.len(), 2 + 2 + 36 + 5 + 3 + 1 + 10);
            assert_eq!(all[3].1.tile, Tile::Color([0.0; 3]));
            let first = all[4].0.path().unwrap();
            let view = desk.stage.prim(first).unwrap();
            assert_eq!(view.value("ink").is_some(), cmyk);
            let gradients = all
                .iter()
                .filter(|(_, s)| matches!(s.tile, Tile::Gradient(..)));
            assert_eq!(gradients.count(), 3);
        }
    }

    /// The dialog begins with the color in front, and its name says what it is.
    #[test]
    fn a_new_swatch_is_of_the_color_in_front() {
        let red = Value::Color([1.0, 0.0, 0.0, 1.0]);
        let set = [
            ("fill:kind", Value::Enum("color".into())),
            ("fill:color", red),
        ];
        let mut desk = Desk::new(vec![rectangle([0.0, 0.0, 9.0, 9.0], &set)]);
        desk.state.lock().select(desk.objects.clone());
        let window = crate::windows::tables().get(NEW).unwrap();
        let mut values = Values::new();
        desk.go(|cx| opens(cx, window, &mut values));
        assert_eq!(values["name"], Shown::Text("R=255 G=0 B=0".into()));
        let mut asked: Map<String, Json> = Map::new();
        asked.extend(values.iter().map(|(id, v)| ((*id).to_owned(), v.json())));
        asked.insert("kind".into(), "spot".into());
        desk.go(|cx| {
            let does = runs(cx, NEW, &asked).unwrap();
            cx.invoke_with(&does.id, does.params);
        });
        let all = swatches::all(&desk.stage, &desk.drawing);
        let view = desk.stage.prim(&all[0]).unwrap();
        assert!(swatches::is_global(&view));
        assert_eq!(
            view.value("color"),
            Some(&Value::Color([1.0, 0.0, 0.0, 1.0]))
        );
    }
}
