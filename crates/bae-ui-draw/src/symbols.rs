//! The Symbols panel: what a drawing keeps once and shows wherever an instance of it is, and the
//! dialog of its options.
// Covers in part: `ai:panel/Adobe Symbol Palette`, `ai:menu/Adobe Symbol Palette`: no libraries, nothing is dragged onto the canvas, not compared with Illustrator in a window yet

use bae_draw::commands::new_name;
use bae_draw::query;
use bae_draw::scene::Painter;
use bae_model::{PrimPath, PrimType, Stage, Value};
use bae_ui::files::ProjectFile;
use bae_ui::{Invocation, Panel, PanelContext, PanelSpawn, TabInfo};
use bae_ui_panels::colors::{self, Did, Mark, Swatch, Tile, View};
use bae_ui_panels::table::{self, Is, Part, Side, Step, Unit, Value as Shown, Values, Window};
use bae_vector::kurbo::Rect;
use egui::Ui;
use serde_json::{Map, Value as Json, json};

use crate::canvas::sources::CanvasSources;
use crate::i18n::tr;
use crate::previews::Previews;
use crate::state::{self, SharedDraw};

pub const SYMBOLS: &str = "ai.symbols";
const OPTIONS: &str = "ai.symbol_options";
/// What the dialog runs.
pub const RUN: &str = "symbol.set";

const VIEWS: [(&str, View); 3] = [
    ("view_thumbnails", View::LARGE),
    ("view_small_list", View::SMALL_LIST),
    ("view_large_list", View::LARGE_LIST),
];

pub struct SymbolSide {
    state: SharedDraw,
    view: View,
    drawing: Option<PrimPath>,
    /// Of the revision the tiles are of.
    at: Option<(u64, Option<PrimPath>)>,
    all: Vec<(PrimPath, Swatch<'static>)>,
    /// The last one that was pressed: with Shift all from there on.
    last: Option<usize>,
    /// The symbols whose instances are selected, and all these.
    selected: Vec<PrimPath>,
    instances: Vec<PrimPath>,
}

fn name_of(stage: &Stage, symbol: &PrimPath) -> String {
    let view = stage.prim(symbol);
    let name = view.as_ref().and_then(|v| v.value("name")?.as_str());
    name.unwrap_or_default().to_owned()
}

fn source(stage: &Stage, art: &PrimPath) -> Option<PrimPath> {
    let view = stage
        .prim(art)
        .filter(|v| v.is_a(&PrimType::ART_INSTANCE))?;
    view.value("source")?.as_prim_ref().cloned()
}

/// All instances of `symbols` in the artwork of `drawing`.
fn instances(stage: &Stage, drawing: &PrimPath, symbols: &[PrimPath]) -> Vec<PrimPath> {
    let layers = query::layers(stage, drawing);
    let all = stage.prims_of(&PrimType::ART_INSTANCE);
    let all = all.iter();
    let all = all.filter(|i| layers.iter().any(|l| l.is_prefix_of(i)));
    all.filter(|i| source(stage, i).is_some_and(|s| symbols.contains(&s)))
        .cloned()
        .collect()
}

impl SymbolSide {
    fn new(state: SharedDraw) -> Self {
        SymbolSide {
            state,
            view: View::LARGE,
            drawing: None,
            at: None,
            all: Vec::new(),
            last: None,
            selected: Vec::new(),
            instances: Vec::new(),
        }
    }

    fn look(&mut self, cx: &PanelContext<'_>) {
        let mut state = self.state.lock();
        self.drawing = state.drawing(cx.stage);
        let selection = state.selection(cx.stage);
        let at = (cx.stage.revision(), self.drawing.clone());
        if self.at.as_ref() != Some(&at) {
            let all = self.drawing.as_ref();
            let all = all.map_or(Vec::new(), |d| query::symbols(cx.stage, d));
            state.symbols.retain(|s| all.contains(s));
            let tile = |path: PrimPath| {
                let name = name_of(cx.stage, &path).into();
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
        self.instances = selection;
        self.instances.retain(|i| source(cx.stage, i).is_some());
        let shown = self.instances.iter().filter_map(|i| source(cx.stage, i));
        let mut shown: Vec<PrimPath> = shown.collect();
        shown.sort_unstable();
        shown.dedup();
        // (What is selected on the canvas is chosen here.)
        if self.selected != shown {
            if !shown.is_empty() {
                state.symbols.clone_from(&shown);
            }
            self.selected = shown;
        }
        for (path, tile) in &mut self.all {
            tile.on = state.symbols.contains(path);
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
                    self.edit(cx, path);
                    return;
                }
                let mut state = self.state.lock();
                let chosen = &mut state.symbols;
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
                *chosen = vec![path];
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
                cx.invoke_with("symbol.move", json!({"symbols": all, "before": next}));
            }
            Did::Menu { .. } | Did::Folded { .. } => {}
        }
    }

    /// Works on `symbol` alone, in the middle of what is seen.
    fn edit(&self, cx: &PanelContext<'_>, symbol: PrimPath) {
        let mut state = self.state.lock();
        let look = self.drawing.as_ref().and_then(|d| state.looks.get(d));
        let at = look.map_or([0.0; 2], |look| look.middle);
        state.isolate(cx.stage, symbol, Some(at));
    }

    /// The dialog for `symbol`, or for a new one.
    fn options(&self, cx: &mut PanelContext<'_>, symbol: Option<PrimPath>) {
        self.state.lock().symbol = symbol;
        cx.invoke(OPTIONS);
    }
}

impl Side for SymbolSide {
    fn is(&self, cx: &PanelContext<'_>, control: &Part) -> Is {
        let can = |can: bool| match can {
            true => Is::Now(Shown::On(false)),
            false => Is::Idle(None),
        };
        if let Some((_, view)) = VIEWS.iter().find(|(id, _)| *id == control.id) {
            return Is::Now(Shown::On(self.view == *view));
        }
        let chosen = || self.all.iter().filter(|(_, t)| t.on).count();
        let art = || {
            let mut state = self.state.lock();
            !state.selection(cx.stage).is_empty()
        };
        match control.id {
            "new" => can(self.drawing.is_some() && art()),
            "redefine" => can(chosen() == 1 && art()),
            "duplicate" | "delete" => can(chosen() > 0),
            "options" | "place" | "edit" => can(chosen() == 1),
            "replace" => can(chosen() == 1 && !self.instances.is_empty()),
            "break" | "reset" => can(!self.instances.is_empty()),
            "select_unused" | "sort_name" => can(!self.all.is_empty()),
            "select_instances" => can(chosen() > 0),
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Shown, _: Step) {}

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        if let Some((_, view)) = VIEWS.iter().find(|(id, _)| *id == control.id) {
            self.view = *view;
            return;
        }
        let Some(drawing) = self.drawing.clone() else {
            return;
        };
        let chosen = self.chosen();
        let mut state = self.state.lock();
        match control.id {
            "new" => {
                drop(state);
                self.options(cx, None);
            }
            "options" => {
                drop(state);
                self.options(cx, chosen.into_iter().next());
            }
            "edit" => {
                drop(state);
                if let Some(symbol) = chosen.into_iter().next() {
                    self.edit(cx, symbol);
                }
            }
            "redefine" => {
                let objects = state.selection(cx.stage);
                let instance = new_name("instance");
                let mut params = json!({
                    "symbol": chosen.first(),
                    "objects": objects,
                    "instance": instance,
                });
                if let Some(area) = seen(cx, &drawing, &objects) {
                    let middle = area.center();
                    params["about"] = json!([middle.x, middle.y]);
                }
                state.select_after(cx.stage, vec![instance]);
                cx.invoke_with("symbol.redefine", params);
            }
            "duplicate" => cx.invoke_with("symbol.duplicate", json!({"symbols": chosen})),
            "delete" => cx.invoke_with("symbol.delete", json!({"symbols": chosen})),
            "place" => {
                let (Some(symbol), Some(layer)) = (chosen.first(), state.layer(cx.stage)) else {
                    return;
                };
                // In the middle of what is seen.
                let middle = state.looks.get(&drawing).map(|l| l.middle);
                let at = middle.or_else(|| {
                    let board = query::artboards(cx.stage, &drawing).into_iter().next()?;
                    let board = query::artboard_info(cx.stage, &board)?;
                    let half = |i: usize| board.origin[i] + board.size[i] / 2.0;
                    Some([half(0), half(1)])
                });
                let prim = new_name("instance");
                let params = json!({
                    "within": layer,
                    "in_drawing": true,
                    "objects": [{"kind": "instance", "source": symbol, "at": at.unwrap_or_default()}],
                    "prims": [prim],
                });
                state.select_after(cx.stage, vec![prim]);
                cx.invoke_with("art.create", params);
            }
            "replace" => {
                let params = json!({"instances": self.instances, "symbol": chosen.first()});
                cx.invoke_with("art.replace_symbol", params);
            }
            "break" => {
                state.select_new_after(cx.stage);
                cx.invoke_with("art.break_symbol", json!({"instances": self.instances}));
            }
            "reset" => {
                cx.invoke_with("art.reset_symbol", json!({"instances": self.instances}));
            }
            "select_instances" => {
                state.select(instances(cx.stage, &drawing, &chosen));
            }
            "select_unused" => {
                // (One that only another symbol shows is used.)
                let all = cx.stage.prims_of(&PrimType::ART_INSTANCE);
                let used = all.iter().filter_map(|i| source(cx.stage, i));
                let used: Vec<PrimPath> = used.collect();
                let all = self.all.iter().map(|(p, _)| p.clone());
                state.symbols = all.filter(|p| !used.contains(p)).collect();
            }
            "sort_name" => {
                let mut all: Vec<_> = self.all.iter().collect();
                all.sort_by_key(|(_, tile)| tile.name.to_lowercase());
                let all: Vec<&PrimPath> = all.into_iter().map(|(p, _)| p).collect();
                if !all.iter().copied().eq(self.all.iter().map(|(p, _)| p)) {
                    cx.invoke_with("symbol.move", json!({"symbols": all}));
                }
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
        let id = ui.id().with("symbols");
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

pub struct SymbolPanel {
    window: &'static Window,
    side: SymbolSide,
}

impl SymbolPanel {
    pub fn new(spawn: &PanelSpawn<'_>, window: &'static Window) -> Self {
        SymbolPanel {
            window,
            side: SymbolSide::new(state::of(spawn.resources)),
        }
    }
}

impl Panel for SymbolPanel {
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

// ---------------------------------------------------------------- the dialog

/// What `objects` cover in the drawing, with their strokes and letters.
fn seen(cx: &PanelContext<'_>, drawing: &PrimPath, objects: &[PrimPath]) -> Option<Rect> {
    let project = cx.resources.get::<ProjectFile>().cloned();
    let sources = CanvasSources::new(project.unwrap_or_default());
    let painter = Painter::new(cx.stage, drawing, &sources);
    let all = objects
        .iter()
        .filter_map(|o| crate::edits::extent(&painter, cx.stage, o));
    all.reduce(|a, b| a.union(b))
}

pub fn is_missing(window: &str, control: &str) -> bool {
    window == OPTIONS && matches!(control, "export" | "slicing")
}

/// Its registration point: of what is made a symbol of, 0 to 1 across and down.
const ACROSS: &str = "symbol across";
const DOWN: &str = "symbol down";
/// One that is there keeps its own.
const THERE: &str = "symbol there";

pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    if window.id != OPTIONS {
        return;
    }
    let symbol = state::of(cx.resources).lock().symbol.clone();
    let view = symbol.as_ref().and_then(|s| cx.stage.prim(s));
    let dynamic = view.as_ref().is_none_or(|v| {
        let dynamic = v.value("dynamic");
        dynamic == Some(&Value::Bool(true))
    });
    let name = match symbol.as_ref().filter(|_| view.is_some()) {
        Some(symbol) => name_of(cx.stage, symbol),
        None => tr("New Symbol").to_owned(),
    };
    values.insert("name", Shown::Text(name));
    let kind = if dynamic { "dynamic" } else { "static" };
    values.insert("type", Shown::Text(kind.into()));
    values.insert(ACROSS, Shown::Number(0.5));
    values.insert(DOWN, Shown::Number(0.5));
    values.insert(THERE, Shown::On(view.is_some()));
}

/// The nine points of a new one.
pub fn own(ui: &mut Ui, part: &Part, values: &mut Values) -> bool {
    if part.id != "origin" || !values.contains_key(THERE) {
        return false;
    }
    let is_there = values.get(THERE) == Some(&Shown::On(true));
    let number = |id: &str| values.get(id).and_then(Shown::number).unwrap_or(0.5);
    let now = [number(ACROSS), number(DOWN)];
    ui.add_enabled_ui(!is_there, |ui| {
        if let Some([across, down]) = crate::selected::nine_points(ui, now) {
            values.insert(ACROSS, Shown::Number(across));
            values.insert(DOWN, Shown::Number(down));
        }
    });
    true
}

pub fn runs(cx: &PanelContext<'_>, values: &Map<String, Json>) -> Option<Invocation> {
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    let name = values.get("name").and_then(Json::as_str).unwrap_or("");
    let dynamic = values.get("type").and_then(Json::as_str) != Some("static");
    if let Some(symbol) = state.symbol.clone().filter(|s| cx.stage.has_prim(s)) {
        let params = json!({"symbol": symbol, "name": name, "dynamic": dynamic});
        return Some(Invocation::with_params("symbol.update", params));
    }
    let drawing = state.drawing(cx.stage)?;
    let objects = state.selection(cx.stage);
    if objects.is_empty() {
        return None;
    }
    let (prim, instance) = (new_name("symbol"), new_name("instance"));
    let mut params = json!({
        "objects": objects,
        "name": name,
        "dynamic": dynamic,
        "prim": prim,
        "instance": instance,
    });
    if let Some(area) = seen(cx, &drawing, &objects) {
        let part = |id: &str| values.get(id).and_then(Json::as_f64).unwrap_or(0.5);
        let at = [
            area.x0 + area.width() * part(ACROSS),
            area.y0 + area.height() * part(DOWN),
        ];
        params["about"] = json!(at);
    }
    state.select_after(cx.stage, vec![instance]);
    Some(Invocation::with_params("symbol.create", params))
}

pub const ZH: &[(&str, &str)] = &[
    ("New Symbol", "新建符号"),
    // What a step to undo is called.
    ("Redefine Symbol", "重新定义符号"),
    ("Symbol Options", "符号选项"),
    ("Duplicate Symbol", "复制符号"),
    ("Move Symbols", "移动符号"),
    ("Delete Symbol", "删除符号"),
    ("Break Link to Symbol", "断开符号链接"),
    ("Replace Symbol", "替换符号"),
    ("Reset Transformation", "重置变换"),
    // Above what is worked on alone.
    ("Back One Level", "返回上一级"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};
    use egui::Modifiers;

    fn names(side: &SymbolSide) -> Vec<String> {
        side.all.iter().map(|(_, s)| s.name.to_string()).collect()
    }

    /// The dialog's answer, with other values than it opened with.
    fn ask(desk: &mut Desk, symbol: Option<PrimPath>, other: &[(&'static str, Shown)]) {
        desk.state.lock().symbol = symbol;
        let window = crate::windows::tables().get(OPTIONS).unwrap();
        let mut values = Values::new();
        desk.go(|cx| opens(cx, window, &mut values));
        values.extend(other.iter().cloned());
        let asked = values.iter().map(|(id, v)| ((*id).to_owned(), v.json()));
        let asked: Map<String, Json> = asked.collect();
        desk.go(|cx| {
            let does = runs(cx, &asked).unwrap();
            cx.invoke_with(&does.id, does.params);
        });
    }

    fn press(desk: &mut Desk, side: &mut SymbolSide, id: &str) {
        let window = crate::windows::tables().get(SYMBOLS).unwrap();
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

    #[test]
    fn symbols_are_made_placed_and_taken_apart() {
        let wide = [
            ("stroke:kind", Value::Enum("color".into())),
            ("stroke:width", Value::Float(20.0)),
        ];
        let mut desk = Desk::new(vec![
            rectangle([0.0, 0.0, 40.0, 20.0], &wide),
            rectangle([100.0, 0.0, 10.0, 10.0], &[]),
        ]);
        let objects = desk.objects.clone();
        let mut side = SymbolSide::new(desk.state.clone());
        // Its registration point is of what is seen: with the stroke.
        desk.state.lock().select(objects[..1].to_vec());
        let corner = [(ACROSS, Shown::Number(0.0)), (DOWN, Shown::Number(0.0))];
        ask(&mut desk, None, &corner);
        desk.go(|cx| side.look(cx));
        assert_eq!(names(&side), [tr("New Symbol")]);
        let selection = desk.state.lock().selection(&desk.stage);
        let [instance] = selection.as_slice() else {
            panic!("{selection:?}")
        };
        let at =
            bae_draw::place::in_drawing(&desk.stage, instance) * bae_vector::kurbo::Point::ZERO;
        assert_eq!((at.x, at.y), (-10.0, -10.0));
        assert!(side.all[0].1.on, "it is what is selected");
        // Another one, of the other object, with a name of its own.
        desk.state.lock().select(objects[1..].to_vec());
        ask(&mut desk, None, &[("name", Shown::Text("Dot".into()))]);
        desk.go(|cx| side.look(cx));
        assert_eq!(names(&side), [tr("New Symbol"), "Dot"]);
        press(&mut desk, &mut side, "place");
        let placed = desk.state.lock().selection(&desk.stage);
        assert_eq!(
            source(&desk.stage, &placed[0]).as_ref(),
            Some(&side.all[1].0)
        );
        press(&mut desk, &mut side, "select_instances");
        assert_eq!(desk.state.lock().selection(&desk.stage).len(), 2);
        // As the other one is.
        desk.state.lock().select(placed.clone());
        desk.go(|cx| side.look(cx));
        let click = Did::Clicked {
            at: 0,
            twice: false,
            with: Modifiers::NONE,
        };
        desk.go(|cx| side.did(cx, click));
        press(&mut desk, &mut side, "replace");
        assert_eq!(
            source(&desk.stage, &placed[0]).as_ref(),
            Some(&side.all[0].0)
        );
        press(&mut desk, &mut side, "break");
        let broken = desk.state.lock().selection(&desk.stage);
        assert_eq!(source(&desk.stage, &broken[0]), None);
        // Another name, another order, and one goes.
        let first = side.all[0].0.clone();
        ask(
            &mut desk,
            Some(first),
            &[("name", Shown::Text("Zone".into()))],
        );
        press(&mut desk, &mut side, "sort_name");
        assert_eq!(names(&side), ["Dot", "Zone"]);
        desk.go(|cx| side.did(cx, click));
        press(&mut desk, &mut side, "duplicate");
        assert_eq!(names(&side), ["Dot", "Zone", "Dot 1"]);
        press(&mut desk, &mut side, "select_unused");
        assert_eq!(side.chosen().len(), 1);
        press(&mut desk, &mut side, "delete");
        assert_eq!(names(&side), ["Dot", "Zone"]);
    }
}
