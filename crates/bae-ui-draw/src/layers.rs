//! The Layers panel: layers of the open drawing with everything in them, topmost first.
//!
//! As in Illustrator (docs/reference/ai/interaction/layers.md) a row that is blue and an object that
//! is selected are two things: a click on a name makes the row blue, a click on the circle or on the
//! place of the square at its right selects what is there.
// Covers in part: `ai:panel/AdobeLayerPalette1`, `ai:menu/AdobeLayerPalette1`: New Layer asks nothing first, no outlines of other layers, not compared with Illustrator in a window yet

use std::collections::{HashMap, HashSet};

use bae_draw::{pick, query};
use bae_model::{PrimPath, PrimType, Stage, Value};
use bae_ui::theme::color;
use bae_ui::{Accessible as _, Panel, PanelContext, PanelSpawn, TabInfo};
use bae_ui_panels::layer_tree::{LayerSide, LayerTree, Row, Switch, Target};
use bae_ui_panels::table::{self, Is, Part, Side, Step, Value as Shown, Window};
use egui::{Color32, Modifiers, Rect, Sense, Stroke, Ui, Vec2, WidgetType, pos2};
use serde_json::json;

use crate::i18n::tr;
use crate::previews::Previews;
use crate::state::{self, SharedDraw};

/// Of a row, and of the circle and the square at its right end.
const ROW: f32 = 21.0;
const CIRCLE: f32 = 18.0;
const SQUARE: f32 = 16.0;

/// The colors layers are marked with, by their number.
const COLORS: [Color32; 7] = [
    Color32::from_rgb(79, 128, 255),
    Color32::from_rgb(255, 79, 79),
    Color32::from_rgb(79, 255, 79),
    Color32::from_rgb(79, 79, 255),
    Color32::from_rgb(255, 79, 255),
    Color32::from_rgb(79, 255, 255),
    Color32::from_rgb(255, 255, 79),
];

pub struct Layers {
    window: &'static Window,
    tree: LayerTree,
    list: List,
}

/// What the tree shows.
struct List {
    state: SharedDraw,
    drawing: Option<PrimPath>,
    /// The rows that are blue; `None`: the layer new artwork goes into.
    blue: Option<Vec<PrimPath>>,
    /// The row that was clicked last: Shift goes from there on.
    last: Option<PrimPath>,
    /// Of the rows: how many are in each, those that are layers, that others can be put into, that
    /// are open.
    inside: HashMap<PrimPath, usize>,
    layers: HashSet<PrimPath>,
    takers: HashSet<PrimPath>,
    open: HashSet<PrimPath>,
    marks: Marks,
    /// What is worked on alone.
    alone: Option<PrimPath>,
    /// Only what has this in its name is shown, and what that is in.
    search: String,
}

/// Which rows have a circle and a square.
#[derive(Default)]
struct Marks {
    of: Vec<PrimPath>,
    selected: HashSet<PrimPath>,
    /// What something selected is in, and how many are selected right in it.
    above: HashMap<PrimPath, usize>,
}

impl Marks {
    fn look(&mut self, selected: Vec<PrimPath>) {
        if self.of == selected {
            return;
        }
        self.above.clear();
        for path in &selected {
            let mut right_in = true;
            let mut at = path.parent();
            while let Some(within) = at {
                at = within.parent();
                let known = self.above.contains_key(&within);
                *self.above.entry(within).or_default() += usize::from(right_in);
                // (What that is in is there as well.)
                if known {
                    break;
                }
                right_in = false;
            }
        }
        self.selected = selected.iter().cloned().collect();
        self.of = selected;
    }

    fn is_in_selected(&self, path: &PrimPath) -> bool {
        let mut at = path.parent();
        while let Some(within) = at {
            if self.selected.contains(&within) {
                return true;
            }
            at = within.parent();
        }
        false
    }
}

fn is_layer(stage: &Stage, path: &PrimPath) -> bool {
    let view = stage.prim(path);
    view.is_some_and(|v| v.is_a(&PrimType::ART_LAYER))
}

/// Whether others can be put into it by hand.
fn takes(stage: &Stage, path: &PrimPath) -> bool {
    let Some(view) = stage.prim(path) else {
        return false;
    };
    view.is_a(&PrimType::ART_LAYER)
        || view.is_a(&PrimType::ART_GROUP) && !query::is_only_shown(&view)
}

/// Whether it can be seen and changed: neither it nor what it is in is hidden or locked.
fn is_free(stage: &Stage, path: &PrimPath) -> bool {
    let mut at = Some(path.clone());
    while let Some(path) = at {
        let hidden = stage
            .prim(&path)
            .is_some_and(|v| v.value("visible") == Some(&Value::Bool(false)));
        if hidden {
            return false;
        }
        at = path.parent();
    }
    !pick::is_locked(stage, path)
}

/// The objects of a layer and of the layers in it; `all`: hidden and locked ones, too.
fn objects(stage: &Stage, layer: &PrimPath, all: bool, out: &mut Vec<PrimPath>) {
    for art in query::artwork(stage, layer) {
        if !all && !is_free(stage, &art) {
            continue;
        }
        match is_layer(stage, &art) {
            true => objects(stage, &art, all, out),
            false => out.push(art),
        }
    }
}

impl Layers {
    pub fn new(spawn: &PanelSpawn<'_>, window: &'static Window) -> Self {
        Self::with(state::of(spawn.resources), window)
    }

    fn with(state: SharedDraw, window: &'static Window) -> Self {
        Layers {
            window,
            tree: LayerTree::default(),
            list: List {
                state,
                drawing: None,
                blue: None,
                last: None,
                inside: HashMap::new(),
                layers: HashSet::new(),
                takers: HashSet::new(),
                open: HashSet::new(),
                marks: Marks::default(),
                alone: None,
                search: String::new(),
            },
        }
    }

    fn look(&mut self, cx: &PanelContext<'_>) {
        let mut state = self.list.state.lock();
        let drawing = state.drawing(cx.stage);
        if self.list.drawing != drawing {
            self.list.drawing = drawing;
            self.list.blue = None;
        }
        state.own_layer(cx.stage);
        let isolated = state.isolated(cx.stage).map(|i| i.path);
        if self.list.alone != isolated {
            self.list.alone = isolated;
            self.tree.changed();
        }
        self.list.marks.look(state.marked(cx.stage));
    }

    /// Opens what the first that is selected is in, so that its row is there.
    fn locate(&mut self) {
        let mut at = self.list.marks.of.first().and_then(PrimPath::parent);
        while let Some(within) = at {
            at = within.parent();
            self.tree.open(within);
        }
    }

    fn all_layers(&self, stage: &Stage) -> Vec<PrimPath> {
        let drawing = self.list.drawing.iter();
        drawing.flat_map(|d| query::layers(stage, d)).collect()
    }
}

impl Side for Layers {
    fn is(&self, cx: &PanelContext<'_>, control: &Part) -> Is {
        let can = |can: bool| match can {
            true => Is::Now(Shown::On(false)),
            false => Is::Idle(None),
        };
        let layers = || self.all_layers(cx.stage);
        let active = self.list.state.lock().own_layer(cx.stage).is_some();
        match control.id {
            "count" => {
                let text = match layers().len() {
                    1 => tr("1 Layer").to_owned(),
                    n => tr("{n} Layers").replace("{n}", &n.to_string()),
                };
                Is::Now(Shown::Text(text))
            }
            "new" => can(self.list.drawing.is_some()),
            "new_sub" | "duplicate" | "show_all" | "lock_others" => can(active),
            // (One stays.)
            "delete" => {
                let gone = self.list.blue(cx.stage);
                can(!gone.is_empty() && layers().iter().any(|l| !gone.contains(l)))
            }
            "delete_hidden" => {
                let hidden = layers();
                can(hidden.iter().any(|l| is_hidden(cx.stage, l)))
            }
            "locate" => can(!self.list.marks.of.is_empty()),
            "isolate" => can(self.list.blue(cx.stage).len() == 1),
            "exit_isolation" => can(self.list.alone.is_some()),
            "release_sequence" | "release_build" => {
                let blue = self.list.blue(cx.stage);
                can(matches!(blue.as_slice(), [one] if takes(cx.stage, one)))
            }
            "merge" => {
                let blue = self.list.blue(cx.stage);
                can(blue.len() > 1 && blue.iter().all(|l| is_layer(cx.stage, l)))
            }
            "flatten" => can(layers().len() > 1),
            "collect" => can(!self.list.blue(cx.stage).is_empty()),
            "reverse" => can(self.list.blue(cx.stage).len() > 1),
            "mask" => can(self.list.within(cx.stage).is_some()),
            "template" => can(active),
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Shown, _: Step) {}

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        let Some(drawing) = self.list.drawing.clone() else {
            return;
        };
        let layer = self.list.state.lock().own_layer(cx.stage);
        match control.id {
            "new" => {
                // Above the one that is chosen, as Illustrator does.
                let within = layer.as_ref().and_then(PrimPath::parent);
                let within = within.filter(|w| is_layer(cx.stage, w)).unwrap_or(drawing);
                let name = crate::names::new_layer(cx.stage, &within);
                let new = json!({"within": within, "above": layer, "name": name});
                self.list.blue = None;
                cx.invoke_with("art.create_layer", new);
            }
            "new_sub" => {
                let Some(layer) = layer else { return };
                self.tree.open(layer.clone());
                let name = crate::names::new_layer(cx.stage, &layer);
                cx.invoke_with("art.create_layer", json!({"within": layer, "name": name}));
            }
            "duplicate" => {
                let to = json!({"above": layer});
                let copy = json!({"objects": [layer], "to": to, "copy": true});
                cx.invoke_with("art.reorder", copy);
            }
            "delete" => {
                let gone = self.list.blue(cx.stage);
                self.list.blue = None;
                cx.invoke_with("art.delete", json!({ "objects": gone }));
            }
            "delete_hidden" => {
                let mut hidden = self.all_layers(cx.stage);
                hidden.retain(|l| is_hidden(cx.stage, l));
                cx.invoke_with("art.delete", json!({ "objects": hidden }));
            }
            "show_all" => {
                let all = json!({"objects": self.all_layers(cx.stage), "visible": true});
                cx.invoke_with("art.update", all);
            }
            "lock_others" => {
                let mut others = self.all_layers(cx.stage);
                others.retain(|l| layer.as_ref().is_none_or(|own| !l.is_prefix_of(own)));
                cx.invoke_with("art.update", json!({"objects": others, "locked": true}));
            }
            "locate" => self.locate(),
            "isolate" => {
                let blue = self.list.blue(cx.stage);
                if let [one] = blue.as_slice() {
                    self.list.state.lock().go_into(cx.stage, one);
                }
            }
            "exit_isolation" => self.list.state.lock().leave(cx.stage, true),
            "release_sequence" | "release_build" => {
                let blue = self.list.blue(cx.stage);
                let [within] = blue.as_slice() else {
                    return;
                };
                self.tree.open(within.clone());
                let build = control.id == "release_build";
                let params = json!({"within": within, "build": build, "named": tr("Layer {n}")});
                self.list.blue = None;
                cx.invoke_with("art.release_to_layers", params);
            }
            // Into the one that was chosen last.
            "merge" => {
                let blue = self.list.blue(cx.stage);
                let last = self.list.last.clone().filter(|l| blue.contains(l));
                self.list.blue = None;
                cx.invoke_with("art.merge_layers", json!({"layers": blue, "into": last}));
            }
            // Into the one in use; what is hidden stays, and is hidden itself then.
            "flatten" => {
                let all = self.all_layers(cx.stage);
                let into = all.iter().find(|top| {
                    let own = layer.as_ref();
                    own.is_some_and(|own| top.is_prefix_of(own))
                });
                self.list.blue = None;
                cx.invoke_with("art.merge_layers", json!({"layers": all, "into": into}));
            }
            "collect" => {
                let blue = self.list.blue(cx.stage);
                self.list.blue = None;
                let params = json!({"objects": blue, "named": tr("Layer {n}")});
                cx.invoke_with("art.collect_in_layer", params);
            }
            "reverse" => {
                let blue = self.list.blue(cx.stage);
                cx.invoke_with("art.reverse_order", json!({ "objects": blue }));
            }
            "mask" => {
                let Some((within, clips)) = self.list.within(cx.stage) else {
                    return;
                };
                let params = json!({"within": within, "clip": !clips});
                cx.invoke_with("art.clip_layer", params);
            }
            // Pale, locked and not printed, as Illustrator has them.
            "template" => {
                let on = layer.as_ref().and_then(|l| cx.stage.prim(l));
                let on = on.is_some_and(|v| v.value("template") == Some(&Value::Bool(true)));
                let dim = if on { 100.0 } else { 50.0 };
                let params = json!({"objects": [layer], "template": !on, "locked": !on,
                    "print": on, "dim": dim});
                cx.invoke_with("art.update", params);
            }
            _ => {}
        }
    }

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, control: &Part) -> bool {
        if control.id != "list" {
            return false;
        }
        let was = self.list.search.clone();
        let wide = ui.available_width();
        let field = bae_ui::widgets::search_field(ui, &mut self.list.search, wide);
        if field.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.list.search.clear();
        }
        if self.list.search != was {
            self.tree.changed();
        }
        ui.add_space(4.0);
        let whole = ui.available_rect_before_wrap();
        if let Some(drawing) = self.list.drawing.clone() {
            self.tree.show(ui, cx, &mut self.list, &drawing, whole);
            if let Some(previews) = cx.resources.get::<Previews>() {
                previews.make(ui, cx, &drawing, ROW);
            }
        }
        ui.allocate_rect(whole, Sense::hover());
        true
    }
}

fn is_hidden(stage: &Stage, path: &PrimPath) -> bool {
    let view = stage.prim(path);
    view.is_some_and(|v| v.value("visible") == Some(&Value::Bool(false)))
}

impl List {
    /// The rows that are blue.
    /// The layer or group that is chosen, or that the chosen object is in, and whether something in
    /// it is its clipping path.
    fn within(&self, stage: &Stage) -> Option<(PrimPath, bool)> {
        let mut at = self.blue(stage).into_iter().next();
        while let Some(path) = at {
            if takes(stage, &path) {
                let clips = crate::objects::clips(stage, &path);
                return Some((path, clips));
            }
            at = path.parent();
        }
        None
    }

    fn blue(&self, stage: &Stage) -> Vec<PrimPath> {
        match &self.blue {
            Some(blue) => {
                let there = blue.iter().filter(|p| stage.has_prim(p));
                there.cloned().collect()
            }
            None => self.state.lock().own_layer(stage).into_iter().collect(),
        }
    }

    fn add(
        &mut self,
        stage: &Stage,
        all: &[PrimPath],
        open: &HashSet<PrimPath>,
        (depth, off, color): (usize, [bool; 2], Color32),
        out: &mut Vec<Row>,
    ) {
        for path in all {
            let Some(view) = stage.prim(path) else {
                continue;
            };
            let is = |attr: &str, usual: bool| {
                view.value(attr).map_or(usual, |v| *v == Value::Bool(true))
            };
            let layer = view.is_a(&PrimType::ART_LAYER);
            let color = match view.value("color") {
                Some(Value::Int(n)) if layer => COLORS[n.rem_euclid(COLORS.len() as i64) as usize],
                _ => color,
            };
            let own = view
                .value("name")
                .and_then(Value::as_str)
                .filter(|n| !n.is_empty());
            let inside = match layer || view.is_a(&PrimType::ART_GROUP) {
                true => query::artwork(stage, path),
                false => Vec::new(),
            };
            let named = own.map_or_else(|| unnamed(&view), str::to_owned);
            // (What is looked for is seen, wherever it is.)
            let mut found = Vec::new();
            let mut is_open = open.contains(path);
            if !self.search.is_empty() {
                let search = self.search.to_lowercase();
                let off = [
                    off[0] || !is("visible", true),
                    off[1] || is("locked", false),
                ];
                self.add(stage, &inside, open, (depth + 1, off, color), &mut found);
                if found.is_empty() && !named.to_lowercase().contains(&search) {
                    continue;
                }
                is_open = !found.is_empty();
            }
            let (visible, locked) = (is("visible", true), is("locked", false));
            self.inside.insert(path.clone(), inside.len());
            if layer {
                self.layers.insert(path.clone());
            }
            if takes(stage, path) {
                self.takers.insert(path.clone());
            }
            out.push(Row {
                path: path.clone(),
                depth,
                name: named,
                named: own.is_some(),
                open: (!inside.is_empty()).then_some(is_open),
                visible,
                locked,
                off,
                color,
                clipped: false,
                lacks: lacks(&view),
                pictures: 1,
            });
            if !self.search.is_empty() {
                out.append(&mut found);
            } else if is_open {
                let off = [off[0] || !visible, off[1] || locked];
                self.add(stage, &inside, open, (depth + 1, off, color), out);
            }
        }
    }

    /// What a click on the circle of a row selects, or (`all`) one on its square.
    fn select(&self, stage: &Stage, row: &PrimPath, all: bool, more: bool) {
        let mut new = Vec::new();
        match is_layer(stage, row) {
            true => objects(stage, row, all, &mut new),
            // (What is hidden or locked is not selected; what was, is no longer.)
            false if is_free(stage, row) => new.push(row.clone()),
            false => {}
        }
        let mut state = self.state.lock();
        if more {
            let mut now = state.marked(stage);
            // (A second click with Shift takes them out again.)
            match !new.is_empty() && new.iter().all(|n| now.contains(n)) {
                true => now.retain(|n| !new.contains(n)),
                false => {
                    new.retain(|n| !now.contains(n));
                    now.append(&mut new);
                }
            }
            new = now;
        }
        state.select_with_held(new, |path| is_free(stage, path));
    }
}

impl LayerSide for List {
    fn rows(&mut self, stage: &Stage, open: &HashSet<PrimPath>) -> Vec<Row> {
        self.inside.clear();
        self.layers.clear();
        self.takers.clear();
        self.open.clone_from(open);
        let mut out = Vec::new();
        if let Some(drawing) = self.drawing.clone() {
            // (What is worked on alone is all that is seen.)
            let layers = match self.alone.clone().filter(|a| stage.has_prim(a)) {
                Some(alone) if query::is_apart(stage, &alone) => query::artwork(stage, &alone),
                Some(alone) => vec![alone],
                None => query::layers(stage, &drawing),
            };
            self.add(stage, &layers, open, (0, [false; 2], COLORS[0]), &mut out);
        }
        out
    }

    fn picture(&mut self, ui: &Ui, cx: &mut PanelContext<'_>, row: &Row, _: usize, at: Rect) {
        let p = ui.painter();
        p.rect_filled(at, 1.0, Color32::WHITE);
        let picture = cx.resources.get::<Previews>();
        if let Some(picture) = picture.and_then(|all| all.get(cx, &row.path)) {
            let room = at.shrink(1.0);
            let size = picture.size_vec2();
            let size = size * (room.width() / size.max_elem().max(1.0));
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let there = Rect::from_center_size(room.center(), size);
            p.image(picture.id(), there, whole, Color32::WHITE);
        }
        let edge = egui::Stroke::new(1.0, color::FIELD_BORDER);
        p.rect_stroke(at, 1.0, edge, egui::StrokeKind::Inside);
    }

    fn is_chosen(&self, row: &Row) -> bool {
        match &self.blue {
            Some(blue) => blue.contains(&row.path),
            None => self.state.lock().chosen_layer() == Some(&row.path),
        }
    }

    fn choose(&mut self, cx: &mut PanelContext<'_>, rows: &[Row], at: usize, keys: Modifiers) {
        let path = rows[at].path.clone();
        let mut blue = self.blue(cx.stage);
        if keys.command {
            match blue.iter().position(|p| *p == path) {
                Some(i) => _ = blue.remove(i),
                None => blue.push(path.clone()),
            }
        } else if keys.shift {
            let last = self.last.as_ref().or(blue.last());
            let last = last.and_then(|l| rows.iter().position(|r| r.path == *l));
            let last = last.unwrap_or(at);
            for row in &rows[last.min(at)..=last.max(at)] {
                if !blue.contains(&row.path) {
                    blue.push(row.path.clone());
                }
            }
        } else {
            blue = vec![path.clone()];
        }
        self.blue = Some(blue);
        // New artwork goes into the layer of the row.
        let mut layer = Some(path.clone());
        while let Some(l) = layer.take_if(|l| !is_layer(cx.stage, l)) {
            layer = l.parent();
        }
        if let Some(layer) = layer {
            self.state.lock().choose_layer(layer);
        }
        if keys.alt {
            self.select(cx.stage, &path, true, false);
        }
        self.last = Some(path);
    }

    fn switch(&mut self, cx: &mut PanelContext<'_>, row: &Row, which: Switch, on: bool) {
        let attr = match which {
            Switch::Visible => "visible",
            Switch::Locked => "locked",
        };
        // What is hidden or locked is not selected any more, and not again when it comes back.
        if on == (which == Switch::Locked) {
            self.state.lock().deselect_in(cx.stage, &row.path);
        }
        cx.invoke_with("art.update", json!({"objects": [row.path], attr: on}));
    }

    /// (A layer has a name; an object says what it is without one.)
    fn can_be_called(&self, row: &Row, name: &str) -> bool {
        !name.is_empty() || row.named && !self.is_layer(row)
    }

    fn rename(&mut self, cx: &mut PanelContext<'_>, row: &Row, name: String) {
        cx.invoke_with("art.update", json!({"objects": [row.path], "name": name}));
    }

    fn drags(&self, row: &Row) -> Vec<PrimPath> {
        let blue = self.blue.as_ref().filter(|blue| blue.contains(&row.path));
        blue.cloned().unwrap_or_else(|| vec![row.path.clone()])
    }

    fn takes(&self, row: &Row) -> bool {
        self.takers.contains(&row.path)
    }

    fn drop_with(
        &mut self,
        cx: &mut PanelContext<'_>,
        dragged: Vec<PrimPath>,
        to: Target,
        keys: Modifiers,
    ) {
        let stage = cx.stage;
        let Some(to) = self.place(stage, &dragged, to) else {
            return;
        };
        let (to, by, within) = match to {
            Target::Above(by) => ("above", by.clone(), by.parent()),
            Target::Below(by) => ("below", by.clone(), by.parent()),
            Target::Into(by) => ("into", by.clone(), Some(by)),
        };
        let mut params = json!({"objects": dragged, "to": {to: by}});
        if keys.alt {
            params["copy"] = true.into();
            self.blue = Some(Vec::new());
        } else if let Some(within) = within {
            // (Those that go into something else have another path then.)
            let moved = dragged.iter().filter_map(|p| within.child(p.name()).ok());
            self.blue = Some(moved.collect());
        }
        cx.invoke_with("art.reorder", params);
    }

    fn tail(&self) -> f32 {
        CIRCLE + SQUARE
    }

    fn draw_tail(&mut self, ui: &Ui, cx: &mut PanelContext<'_>, row: &Row, at: Rect) {
        let p = ui.painter();
        let circle = at.with_max_x(at.min.x + CIRCLE);
        let square = at.with_min_x(circle.max.x);
        let marks = &self.marks;
        let target = marks.selected.contains(&row.path);
        let some = marks.above.get(&row.path).copied();
        let inside = self.inside.get(&row.path).copied().unwrap_or(0);
        let whole = target
            || self.is_layer(row) && some.is_some_and(|n| n > 0 && n == inside)
            || marks.is_in_selected(&row.path);
        for (all, place, says, on) in [
            (false, circle, "Target", target),
            (true, square, "Select", whole || some.is_some()),
        ] {
            let id = ui.id().with((says, row.path.as_str()));
            let response = ui.interact(place, id, Sense::click());
            let name = format!("{} · {}", row.name, tr(says));
            let response = response.labeled_toggle(WidgetType::Checkbox, &name, on);
            if response.clicked() {
                let more = ui.input(|i| i.modifiers.shift);
                self.select(cx.stage, &row.path, all, more);
            }
        }
        let ink = bae_ui::theme::color::ICON;
        p.circle_stroke(circle.center(), 3.5, Stroke::new(1.0, ink));
        if target {
            p.circle_stroke(circle.center(), 5.5, Stroke::new(1.0, ink));
        }
        let size = match (whole, some) {
            (true, _) => 8.0,
            (_, Some(_)) => 5.0,
            _ => return,
        };
        let middle = pos2(square.center().x - 2.0, square.center().y);
        let mark = Rect::from_center_size(middle, Vec2::splat(size));
        p.rect_filled(mark, 0.0, row.color);
        p.rect_stroke(
            mark,
            0.0,
            Stroke::new(0.5, Color32::BLACK),
            egui::StrokeKind::Outside,
        );
    }

    fn row_height(&self) -> f32 {
        ROW
    }
}

impl List {
    fn is_layer(&self, row: &Row) -> bool {
        self.layers.contains(&row.path)
    }

    /// Where `dragged` can go for `to`; `None`: it stays.
    fn place(&self, stage: &Stage, dragged: &[PrimPath], to: Target) -> Option<Target> {
        let layers = dragged.iter().any(|p| is_layer(stage, p));
        let to = match to {
            // Under the row of what is open is on top of what is in it.
            Target::Below(by) if self.open.contains(&by) => Target::Into(by),
            // Between two layers objects go to the end of the upper one.
            Target::Above(by) if !layers && is_top(stage, &by) => {
                let all = query::layers(stage, self.drawing.as_ref()?);
                let at = all.iter().position(|l| *l == by)?;
                match at.checked_sub(1).map(|at| &all[at]) {
                    Some(upper) => match query::artwork(stage, upper).pop() {
                        Some(last) => Target::Below(last),
                        None => Target::Into(upper.clone()),
                    },
                    None => Target::Into(by),
                }
            }
            Target::Below(by) if !layers && is_top(stage, &by) => Target::Into(by),
            to => to,
        };
        let (by, within) = match &to {
            Target::Into(by) => (by, Some(by.clone())),
            Target::Above(by) | Target::Below(by) => (by, by.parent()),
        };
        // (Nothing goes into itself, no layer into a group.)
        let own = dragged.iter().any(|d| d.is_prefix_of(by));
        let group = layers
            && within.is_some_and(|w| stage.prim(&w).is_some_and(|v| v.is_a(&PrimType::ART_GROUP)));
        (!own && !group && dragged.iter().all(|d| !pick::is_locked(stage, d))).then_some(to)
    }
}

/// Whether it is a layer that is in no other.
fn is_top(stage: &Stage, path: &PrimPath) -> bool {
    is_layer(stage, path) && path.parent().is_none_or(|p| !is_layer(stage, &p))
}

/// The name of an object, or what it is.
pub fn name_of(stage: &Stage, art: &PrimPath) -> String {
    let Some(view) = stage.prim(art) else {
        return String::new();
    };
    let own = view
        .value("name")
        .and_then(Value::as_str)
        .filter(|n| !n.is_empty());
    own.map_or_else(|| unnamed(&view), str::to_owned)
}

/// What stands for the name an object has not: a text says how it begins, all others what they are.
fn unnamed(view: &bae_model::PrimView<'_>) -> String {
    if let Some(Value::TextDocument(text)) = view.value("text:source") {
        let mut lines = text.text.split(['\r', '\n', '\u{3}']);
        if let Some(line) = lines.find(|line| !line.trim().is_empty()) {
            return line.trim().chars().take(60).collect();
        }
    }
    what(view).to_owned()
}

/// What these are, together: the first line of the Properties panel, as in Illustrator
/// (AI-PROPERTIES-007 to 019).
pub fn kind_of(stage: &Stage, objects: &[PrimPath]) -> &'static str {
    let kind = |path: &PrimPath| {
        stage
            .prim(path)
            .map(|view| (what(&view), view.is_a(&PrimType::ART_PATH)))
    };
    let mut kinds = objects.iter().take(1000).filter_map(kind);
    let Some((mut all, mut paths)) = kinds.next() else {
        return "";
    };
    for (one, path) in kinds {
        match (one == all, paths && path) {
            (true, _) => {}
            // (A rectangle and an ellipse.)
            (_, true) => all = tr("<Path>"),
            _ => return tr("Mixed Objects"),
        }
        paths &= path;
    }
    all.trim_start_matches('<').trim_end_matches('>')
}

/// What is said of an object that BAI shows in another way than Illustrator, or only shows.
fn lacks(view: &bae_model::PrimView<'_>) -> Option<String> {
    let mut not_drawn = Vec::new();
    let is = |attr: &str, value: &str| view.value(attr).and_then(Value::as_str) == Some(value);
    let items = bae_draw::look::items(view);
    let of = |item: &String, what: &str| bae_draw::look::attr(item, what);
    let mut patterns = items.iter().filter(|item| is(&of(item, "kind"), "pattern"));
    if patterns.any(|item| view.value(&of(item, "pattern")).is_none()) {
        not_drawn.push("patterns");
    }
    let only_shown = match view.value("live:kind").and_then(Value::as_str) {
        _ if !query::is_only_shown(view) => None,
        Some("blend") => Some("blends"),
        Some("envelope") => Some("envelopes"),
        Some("live_paint") => Some("live paint groups"),
        _ => Some("effects, brushes, styles"),
    };
    let list = |all: Vec<&'static str>| all.into_iter().map(tr).collect::<Vec<_>>().join(tr(", "));
    match (not_drawn.is_empty(), only_shown) {
        (false, _) => Some(tr("Not supported yet: {list}").replace("{list}", &list(not_drawn))),
        (true, Some(what)) => {
            Some(tr("Shown, not editable yet: {list}").replace("{list}", tr(what)))
        }
        (true, None) => None,
    }
}

/// What an object without a name is called.
fn what(view: &bae_model::PrimView<'_>) -> &'static str {
    let is = |t: &PrimType| view.is_a(t);
    let live = view.value("live:kind").and_then(Value::as_str);
    tr(match live {
        Some("blend") => "<Blend>",
        Some("envelope") => "<Envelope>",
        Some("repeat") => "<Repeat>",
        Some("live_paint") => "<Live Paint>",
        _ if is(&PrimType::ART_MASK) => "<Opacity Mask>",
        _ if is(&PrimType::ART_LAYER) => "<Layer>",
        _ if is(&PrimType::ART_GROUP) => "<Group>",
        _ if is(&PrimType::ART_TEXT) => "<Type>",
        _ if is(&PrimType::ART_IMAGE) => "<Image>",
        _ if is(&PrimType::ART_INSTANCE) => "<Symbol>",
        _ if is(&PrimType::ART_MESH) => "<Mesh>",
        _ => match view.value("shape:kind").and_then(Value::as_str) {
            Some("rectangle") => "<Rectangle>",
            Some("ellipse") => "<Ellipse>",
            Some("polygon") => "<Polygon>",
            Some("star") => "<Star>",
            Some("line") => "<Line>",
            _ if view.value("guide") == Some(&Value::Bool(true)) => "<Guide>",
            _ if view.value("clips") == Some(&Value::Bool(true)) => "<Clipping Path>",
            _ => "<Path>",
        },
    })
}

impl Panel for Layers {
    fn tab(&self, _: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(self.window.title.get())
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.look(cx);
        table::show(ui, cx, self.window, self);
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.look(cx);
        table::menu(ui, cx, self.window, self);
    }
}

pub const ZH: &[(&str, &str)] = &[
    ("Visibility", "可视性"),
    ("Target", "目标"),
    ("Mixed Objects", "混合对象"),
    ("Select", "选择"),
    ("Lock", "锁定"),
    ("Name", "名称"),
    ("1 Layer", "1 个图层"),
    ("{n} Layers", "{n} 个图层"),
    ("Create New Layer", "创建新图层"),
    ("Create New Sublayer", "创建新子图层"),
    ("Delete Selection", "删除所选图层"),
    ("<Layer>", "<图层>"),
    ("<Opacity Mask>", "<不透明蒙版>"),
    ("<Group>", "<编组>"),
    ("<Type>", "<文字>"),
    ("<Image>", "<图像>"),
    ("<Symbol>", "<符号>"),
    ("<Mesh>", "<网格>"),
    ("<Blend>", "<混合>"),
    ("<Envelope>", "<封套>"),
    ("<Repeat>", "<重复>"),
    ("<Live Paint>", "<实时上色>"),
    ("<Rectangle>", "<矩形>"),
    ("<Ellipse>", "<椭圆>"),
    ("<Polygon>", "<多边形>"),
    ("<Star>", "<星形>"),
    ("<Line>", "<直线>"),
    ("<Guide>", "<参考线>"),
    ("<Clipping Path>", "<剪切路径>"),
    ("<Path>", "<路径>"),
    (", ", "、"),
    ("Not supported yet: {list}", "还不支持：{list}"),
    ("Shown, not editable yet: {list}", "能看，还不能改：{list}"),
    ("patterns", "图案"),
    ("blends", "混合"),
    ("envelopes", "封套"),
    ("live paint groups", "实时上色"),
    ("effects, brushes, styles", "效果、画笔、图形样式"),
];

/// As measured in Illustrator 30.1 (docs/reference/ai/interaction/layers.md, by their numbers).
#[cfg(test)]
mod tests {
    use bae_draw::{NewArt, NewKind};
    use egui::{Event, Key, PointerButton, Pos2, vec2};

    use super::*;
    use crate::testing::{Desk, rectangle};

    const NONE: Modifiers = Modifiers::NONE;
    const SHIFT: Modifiers = Modifiers::SHIFT;
    const ALT: Modifiers = Modifiers::ALT;

    struct Hand {
        desk: Desk,
        panel: Layers,
        ctx: egui::Context,
        time: f64,
        keys: Modifiers,
        seen: HashMap<String, Rect>,
    }

    fn art(name: &str, set: &[(&str, Value)]) -> NewArt {
        NewArt {
            name: Some(name.into()),
            ..rectangle([10.0, 10.0, 50.0, 50.0], set)
        }
    }

    fn group(name: &str, objects: Vec<NewArt>) -> NewArt {
        NewArt {
            kind: NewKind::Group { objects },
            name: Some(name.into()),
            set: Default::default(),
            mask: None,
            effects: Vec::new(),
        }
    }

    /// From the top: H is hidden, L locked, Outer has G and Inner, which has F and E; D, C, B, A.
    fn hand() -> Hand {
        let inner = group("Inner", vec![art("F", &[]), art("E", &[])]);
        let desk = Desk::new(vec![
            art("H", &[("visible", Value::Bool(false))]),
            art("L", &[("locked", Value::Bool(true))]),
            group("Outer", vec![art("G", &[]), inner]),
            art("D", &[]),
            art("C", &[]),
            art("B", &[]),
            art("A", &[]),
        ]);
        let window = crate::windows::tables().get(crate::LAYERS).unwrap();
        let mut hand = Hand {
            panel: Layers::with(desk.state.clone(), window),
            desk,
            ctx: bae_ui::testing::ctx_with_fonts(),
            time: 0.0,
            keys: NONE,
            seen: HashMap::new(),
        };
        hand.ctx.enable_accesskit();
        for _ in 0..3 {
            hand.frame(Vec::new());
        }
        hand.click("Layer 1 · Expand", NONE);
        hand
    }

    impl Hand {
        fn frame(&mut self, mut events: Vec<Event>) {
            self.time += 0.05;
            events.insert(0, Event::ModifiersChanged(self.keys));
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320.0, 520.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let (ctx, panel) = (&self.ctx, &mut self.panel);
            let mut out = self.desk.go(|cx| ctx.run_ui(raw, |ui| panel.ui(ui, cx)));
            out.textures_delta.clear();
            assert_eq!(bae_ui::testing::clashes(&out), Vec::<String>::new());
            let nodes = out.platform_output.accesskit_update.unwrap().nodes;
            let named = nodes.iter().filter_map(|(_, n)| {
                let b = n.bounds()?;
                let [min, max] = [(b.x0, b.y0), (b.x1, b.y1)];
                let [min, max] = [min, max].map(|(x, y)| pos2(x as f32, y as f32));
                Some((n.label()?.to_owned(), Rect::from_min_max(min, max)))
            });
            self.seen = named.collect();
        }

        fn at(&self, name: &str) -> Pos2 {
            let found = self.seen.get(name);
            found
                .unwrap_or_else(|| panic!("no {name} in {:?}", self.seen.keys()))
                .center()
        }

        fn button(&mut self, pos: Pos2, pressed: bool) {
            let event = Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: self.keys,
            };
            self.frame(vec![event]);
        }

        fn click(&mut self, name: &str, keys: Modifiers) {
            // (Not a double click with the one before.)
            self.time += 1.0;
            self.keys = keys;
            let at = self.at(name);
            self.frame(vec![Event::PointerMoved(at)]);
            self.button(at, true);
            self.button(at, false);
            self.keys = NONE;
            self.frame(Vec::new());
        }

        /// The row `name` to the upper edge of `to`, with `on` pressed on the way; `last`: until the
        /// button is let go of.
        fn drag(&mut self, name: &str, to: &str, on: Modifiers, last: bool) {
            self.time += 1.0;
            let from = self.at(name);
            let to = self.at(to) - vec2(0.0, 7.0);
            self.frame(vec![Event::PointerMoved(from)]);
            self.button(from, true);
            for part in [0.3, 0.6] {
                self.frame(vec![Event::PointerMoved(from + (to - from) * part)]);
            }
            self.keys = on;
            self.frame(vec![Event::PointerMoved(to)]);
            if !last {
                self.keys = NONE;
                self.frame(Vec::new());
            }
            self.button(to, false);
            self.keys = NONE;
            self.frame(Vec::new());
        }

        fn names(&self, paths: &[PrimPath]) -> String {
            let name = |p: &PrimPath| self.desk.stage.prim(p).unwrap().display_name();
            let mut names: Vec<String> = paths.iter().map(name).collect();
            names.sort();
            names.join(" ")
        }

        fn selected(&self) -> String {
            let selected = self.desk.state.lock().selection(&self.desk.stage);
            self.names(&selected)
        }

        fn marked(&self) -> String {
            let marked = self.desk.state.lock().marked(&self.desk.stage);
            self.names(&marked)
        }

        fn blue(&self) -> String {
            self.names(&self.panel.list.blue(&self.desk.stage))
        }

        /// The objects right on the layer, topmost first.
        fn order(&self) -> String {
            let stage = &self.desk.stage;
            let layer = query::layers(stage, &self.desk.drawing).remove(0);
            let all = query::artwork(stage, &layer);
            let name = |p: &PrimPath| stage.prim(p).unwrap().display_name();
            all.iter().map(name).collect::<Vec<_>>().join(" ")
        }
    }

    #[test]
    fn a_blue_row_is_not_a_selected_object() {
        let mut hand = hand();
        assert_eq!(hand.blue(), "Layer 1");
        // 018 to 020: names.
        hand.click("A", NONE);
        assert_eq!((hand.blue(), hand.selected()), ("A".into(), "".into()));
        hand.click("C", Modifiers::COMMAND);
        assert_eq!(hand.blue(), "A C");
        hand.click("D", SHIFT);
        assert_eq!((hand.blue(), hand.selected()), ("A C D".into(), "".into()));
        // 022 to 029: circles and squares.
        hand.click("A · Target", NONE);
        assert_eq!((hand.selected(), hand.blue()), ("A".into(), "A C D".into()));
        hand.click("B · Target", SHIFT);
        assert_eq!(hand.selected(), "A B");
        hand.click("C · Select", NONE);
        assert_eq!(hand.selected(), "C");
        hand.click("D · Select", SHIFT);
        assert_eq!(hand.selected(), "C D");
        for name in ["L · Target", "L · Select", "H · Target", "H · Select"] {
            hand.click(name, NONE);
            assert_eq!(hand.marked(), "", "{name}");
        }
        // 030: one row is left.
        hand.click("B", NONE);
        assert_eq!(hand.blue(), "B");
        // 037 to 039: all of a layer; the square takes hidden and locked ones, too.
        hand.click("Layer 1 · Target", NONE);
        assert_eq!(hand.marked(), "A B C D Outer");
        hand.click("Layer 1 · Select", NONE);
        assert_eq!(hand.marked(), "A B C D H L Outer");
        // (What is changed is what can be.)
        assert_eq!(hand.selected(), "A B C D Outer");
        hand.click("Outer · Target", NONE);
        assert_eq!(hand.marked(), "Outer");
        // 048, 049: Alt and a name.
        hand.click("Layer 1", ALT);
        assert_eq!(hand.blue(), "Layer 1");
        assert_eq!(hand.marked(), "A B C D H L Outer");
        hand.click("Outer", ALT);
        assert_eq!(hand.marked(), "Outer");
    }

    #[test]
    fn what_is_hidden_or_locked_is_not_selected_again() {
        let mut hand = hand();
        for switch in ["A · Visibility", "A · Lock"] {
            hand.click("A · Target", NONE);
            hand.click("B · Target", SHIFT);
            // 032, 033, 035, 036.
            hand.click(switch, NONE);
            assert_eq!(hand.marked(), "B", "{switch}");
            hand.click(switch, NONE);
            assert_eq!(hand.marked(), "B", "{switch}");
            let a = hand.desk.objects[6].clone();
            assert!(is_free(&hand.desk.stage, &a));
        }
    }

    #[test]
    fn rows_are_dragged_to_another_place() {
        let mut hand = hand();
        let was = "H L Outer D C B A";
        hand.click("A", NONE);
        // 057, 058.
        hand.drag("A", "C", NONE, true);
        assert_eq!(hand.order(), "H L Outer D A C B");
        assert_eq!((hand.blue(), hand.selected()), ("A".into(), "".into()));
        hand.desk.undo();
        hand.frame(Vec::new());
        assert_eq!(hand.order(), was);
        // 060 to 071: with Alt until the button is let go of it is a copy, all else moves it.
        for (keys, last) in [
            (SHIFT, true),
            (Modifiers::COMMAND, true),
            (ALT, false),
            (SHIFT, false),
        ] {
            hand.drag("A", "C", keys, last);
            assert_eq!(hand.order(), "H L Outer D A C B", "{keys:?} {last}");
            hand.desk.undo();
            hand.frame(Vec::new());
        }
        hand.drag("A", "C", ALT, true);
        assert_eq!(hand.order(), "H L Outer D A C B A");
        assert_eq!(hand.blue(), "");
        hand.desk.undo();
        hand.frame(Vec::new());
        assert_eq!(hand.order(), was);
        // 059: Esc, and only then let go of.
        let (from, to) = (hand.at("A"), hand.at("C") - vec2(0.0, 7.0));
        hand.frame(vec![Event::PointerMoved(from)]);
        hand.button(from, true);
        for part in [0.5, 1.0] {
            hand.frame(vec![Event::PointerMoved(from + (to - from) * part)]);
        }
        hand.frame(vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: NONE,
        }]);
        hand.button(to, false);
        hand.frame(Vec::new());
        assert_eq!(hand.order(), was);
        // Under a group that is open is on top of what is in it.
        hand.click("Outer · Expand", NONE);
        hand.drag("B", "G", NONE, true);
        assert_eq!(hand.order(), "H L Outer D C A");
        assert_eq!(hand.blue(), "B");
    }

    /// What is looked for is seen with what it is in, whatever of that is open.
    #[test]
    fn a_name_is_looked_for() {
        let mut hand = hand();
        let shown = |hand: &mut Hand, search: &str| {
            hand.panel.list.search = search.into();
            hand.panel.tree.changed();
            hand.frame(Vec::new());
            let rows = hand.panel.tree.rows().iter();
            let rows = rows.map(|r| format!("{}{}", "-".repeat(r.depth), r.name));
            rows.collect::<Vec<_>>().join(" ")
        };
        let all = shown(&mut hand, "");
        assert_eq!(shown(&mut hand, "a"), "Layer 1 -A");
        assert_eq!(shown(&mut hand, "no such thing"), "");
        assert_eq!(shown(&mut hand, ""), all);
    }

    #[test]
    fn layers_are_made_copied_and_deleted() {
        let mut hand = hand();
        let window = hand.panel.window;
        let press = |hand: &mut Hand, id: &str| {
            let mut part = None;
            window.each(&mut |p| part = part.or((p.id == id).then_some(p)));
            let panel = &mut hand.panel;
            hand.desk.go(|cx| {
                panel.look(cx);
                assert_eq!(
                    panel.is(cx, part.unwrap()),
                    Is::Now(Shown::On(false)),
                    "{id}"
                );
                panel.press(cx, part.unwrap());
            });
            hand.frame(Vec::new());
        };
        let count = |hand: &Hand| query::layers(&hand.desk.stage, &hand.desk.drawing).len();
        press(&mut hand, "new");
        assert_eq!(count(&hand), 2);
        hand.click("Layer 1", NONE);
        press(&mut hand, "duplicate");
        assert_eq!(count(&hand), 3);
        press(&mut hand, "lock_others");
        let layers = query::layers(&hand.desk.stage, &hand.desk.drawing);
        let locked = layers
            .iter()
            .filter(|l| pick::is_locked(&hand.desk.stage, l));
        assert_eq!(locked.count(), 2);
        hand.desk.undo();
        press(&mut hand, "delete");
        assert_eq!(count(&hand), 2);
        hand.desk.undo();
        assert_eq!(count(&hand), 3);
    }
}
