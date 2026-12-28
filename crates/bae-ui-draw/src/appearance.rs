//! The Appearance panel: all fills and strokes of what is selected, the topmost first, and how
//! it is seen as a whole.
// Covers in part: `ai:panel/Style Palette`, `ai:menu/Style Palette`: effects of one object only, no thumbnail, no styles, opacity of an item without its blending, not compared with Illustrator in a window yet

use std::collections::{BTreeMap, HashSet};

use bae_draw::look::{self, CONTENTS};
use bae_model::{PREVIEW, PrimPath, PrimType, Stage, Value};
use bae_ui::action::ids::REVERT_PREVIEW;
use bae_ui::color_picker::{self, ColorEdit};
use bae_ui::icons::Icon;
use bae_ui::theme::color;
use bae_ui::widgets::{self, HotNumber, NumberKeys};
use bae_ui::{Accessible as _, Panel, PanelContext, PanelSpawn, TabInfo};
use bae_ui_panels::table::{self, Is, Part, Side, Step, Value as Shown, Window};
use egui::{Rect, Sense, Stroke, Ui, pos2, vec2};
use serde_json::{Map, Value as Json, json};

use crate::effects;
use crate::i18n::tr;
use crate::state::{self, SharedDraw};

pub const APPEARANCE: &str = "ai.appearance";

/// As measured: rows of 25 points, the eye in the middle of 18, the arrow of 40, names from 57,
/// colors at 107.
const ROW: f32 = 25.0;
const EYE: f32 = 12.0;
const ARROW: f32 = 34.0;
const NAME: f32 = 50.0;
const COLOR: f32 = 93.0;

struct Appearance {
    state: SharedDraw,
    /// What the list is of, and at which revision it was read.
    of: Vec<PrimPath>,
    at: Option<u64>,
    /// `None`: they do not all have the same items.
    items: Option<Vec<Item>>,
    /// The item that is chosen in it.
    chosen: Option<String>,
    /// Items that show their opacity.
    open: HashSet<String>,
    /// The command that is being shown.
    shown: Option<Json>,
    /// An item or an effect that is dragged.
    dragged: Option<String>,
}

/// A row that an effect can be let go of below.
enum Spot {
    /// The object itself, a fill, a stroke: its effects follow.
    Of(Option<String>),
    Effect(PrimPath, Option<String>),
}

/// Where an effect goes that is let go of below the row `at` of `rows`: what it is done to, and
/// before which one.
fn spot(rows: &[Spot], at: usize) -> (Option<String>, Option<PrimPath>) {
    let of = match rows.get(at) {
        Some(Spot::Of(item) | Spot::Effect(_, item)) => item.clone(),
        None => None,
    };
    let next = rows.iter().skip(at + 1).find_map(|row| match row {
        Spot::Effect(path, item) if *item == of => Some(path.clone()),
        _ => None,
    });
    (of, next)
}

/// An item of the list.
#[derive(Clone, Debug, PartialEq)]
struct Item {
    name: String,
    /// Kind, color, width; nothing of the contents of a group.
    kind: String,
    color: [f64; 4],
    width: f64,
    opacity: f64,
    visible: bool,
}

impl Item {
    fn is_stroke(&self) -> bool {
        self.name.starts_with("stroke")
    }

    fn is_contents(&self) -> bool {
        self.name == CONTENTS
    }
}

/// `None`: they do not all have the same items.
fn items(stage: &Stage, objects: &[PrimPath]) -> Option<Vec<Item>> {
    let mut all = objects.iter().filter_map(|o| stage.prim(o));
    let first = all.next()?;
    let names = look::items(&first);
    if !all.all(|other| look::items(&other) == names) {
        return None;
    }
    let of = |name: String| {
        let value = |what: &str| first.static_value(&look::attr(&name, what));
        let float = |what: &str, or: f64| value(what).and_then(|v| v.as_f64()).unwrap_or(or);
        Item {
            kind: match value("kind") {
                Some(Value::Enum(kind)) => kind,
                _ => "none".into(),
            },
            color: match value("color") {
                Some(Value::Color(c)) => c,
                _ => [0.0, 0.0, 0.0, 1.0],
            },
            width: float("width", 1.0),
            opacity: float("opacity", 100.0),
            visible: value("visible") != Some(Value::Bool(false)),
            name,
        }
    };
    Some(names.into_iter().map(of).collect())
}

/// An attribute's value as the commands take it.
fn typed(value: Value) -> Json {
    serde_json::to_value(value).unwrap_or_default()
}

/// `order` with `item` before the one that is now at `to`; at the end if that is all of them.
fn moved(order: &[String], item: &str, to: usize) -> Vec<String> {
    let mut out = order.to_vec();
    let Some(from) = out.iter().position(|o| o == item) else {
        return out;
    };
    let item = out.remove(from);
    let to = if to > from { to - 1 } else { to };
    out.insert(to.min(out.len()), item);
    out
}

impl Appearance {
    fn new(state: SharedDraw) -> Self {
        Appearance {
            state,
            of: Vec::new(),
            at: None,
            items: None,
            chosen: None,
            open: HashSet::new(),
            shown: None,
            dragged: None,
        }
    }

    /// The style that is chosen in its panel, and the object whose look it gets.
    fn redefined(&self) -> Option<(PrimPath, PrimPath)> {
        let state = self.state.lock();
        match (state.styles.as_slice(), self.of.as_slice()) {
            ([style], [from]) => Some((style.clone(), from.clone())),
            _ => None,
        }
    }

    fn look(&mut self, cx: &PanelContext<'_>) {
        let selection = self.state.lock().selection(cx.stage);
        let same = self.of == selection;
        if same && self.at == Some(cx.stage.revision()) {
            return;
        }
        if !same {
            self.of = selection;
            self.chosen = None;
        }
        self.at = Some(cx.stage.revision());
        self.items = items(cx.stage, &self.of);
    }

    /// `art.set_look` with this.
    fn run(&mut self, cx: &mut PanelContext<'_>, mut change: Json, step: Step) {
        change["objects"] = json!(self.of);
        if step == Step::Going && self.shown.as_ref() == Some(&change) {
            return;
        }
        if self.shown.take().is_some() {
            cx.invoke(REVERT_PREVIEW);
        }
        match step {
            Step::Going => {
                let mut shown = change.clone();
                shown[PREVIEW] = true.into();
                cx.invoke_with("art.set_look", shown);
                self.shown = Some(change);
            }
            Step::Done => cx.invoke_with("art.set_look", change),
            Step::Back => {}
        }
    }

    fn set(&mut self, cx: &mut PanelContext<'_>, item: &str, values: &[(&str, Value)], step: Step) {
        let values = values.iter();
        let set: Map<String, Json> = values
            .map(|(what, v)| (look::attr(item, what), typed(v.clone())))
            .collect();
        self.run(cx, json!({ "set": set }), step);
    }

    /// The buttons and the lines of the menu.
    fn does(&self, id: &str, items: &[Item]) -> Option<Json> {
        let chosen = self.chosen.as_deref();
        let above = chosen.or_else(|| Some(items.first()?.name.as_str()));
        let new = |kind: &str, set: Map<String, Json>| json!({"add": [{"item": kind, "set": set, "above": above}]});
        let of_paint = |kind: &str| {
            let paint: BTreeMap<String, Value> = self.state.lock().paint.clone();
            let own = paint.into_iter().filter_map(|(attr, v)| {
                let what = attr.strip_prefix(kind)?.strip_prefix(':')?.to_owned();
                Some((what, typed(v)))
            });
            let mut set: Map<String, Json> = own.collect();
            if set.get("kind").is_none_or(|k| k["value"] == "none") {
                set.insert("kind".into(), typed(Value::Enum("color".into())));
                let v = if kind == "fill" { 1.0 } else { 0.0 };
                set.insert("color".into(), typed(Value::Color([v, v, v, 1.0])));
            }
            set
        };
        // (The first fill and the first stroke are every object's.)
        let more = |name: &str| !["fill", "stroke", CONTENTS].contains(&name);
        let is_item = chosen.filter(|c| *c != CONTENTS);
        Some(match id {
            "new_fill" => new("fill", of_paint("fill")),
            "new_stroke" => new("stroke", of_paint("stroke")),
            "remove" => json!({"remove": [is_item?]}),
            "clear" => {
                let gone = items.iter().filter(|i| more(&i.name)).map(|i| &i.name);
                let none = typed(Value::Enum("none".into()));
                json!({
                    "remove": gone.collect::<Vec<_>>(),
                    "set": {"fill:kind": none, "stroke:kind": none},
                    "clear": ["transform:opacity", "blend_mode"],
                })
            }
            "reduce" => {
                let is_drawn = |i: &&Item| !i.is_contents() && i.kind != "none";
                let top = |stroke: bool| {
                    let mut all = items.iter().filter(is_drawn);
                    all.find(|i| i.is_stroke() == stroke).map(|i| &i.name)
                };
                let keeps = [top(false), top(true)];
                let gone = items.iter().filter(is_drawn).map(|i| &i.name);
                let gone: Vec<_> = gone.filter(|n| !keeps.contains(&Some(*n))).collect();
                if gone.is_empty() {
                    return None;
                }
                json!({ "remove": gone })
            }
            _ => return None,
        })
    }

    /// The chosen item once more, right above itself.
    fn duplicate(&self, stage: &Stage) -> Option<Json> {
        let chosen = self.chosen.as_deref().filter(|c| *c != CONTENTS)?;
        let view = stage.prim(self.of.first()?)?;
        let own = view.attr_names().into_iter().filter_map(|attr| {
            let what = attr.strip_prefix(chosen)?.strip_prefix(':')?;
            Some((what.to_owned(), typed(view.value(attr)?.clone())))
        });
        let kind = if chosen.starts_with("stroke") {
            "stroke"
        } else {
            "fill"
        };
        let set: Map<String, Json> = own.collect();
        let mut effects = effects::rows(stage, self.of.first()?);
        effects.retain(|e| e.item.as_deref() == Some(chosen));
        let effects = effects.iter().filter_map(|e| {
            let mut again = self.again(stage, &e.path)?;
            again.as_object_mut()?.remove("objects");
            again["off"] = json!(!e.on);
            Some(again)
        });
        let effects: Vec<Json> = effects.collect();
        Some(json!({"add": [{"item": kind, "set": set, "above": chosen, "effects": effects}]}))
    }

    fn row(&self, ui: &mut Ui, chosen: bool) -> (Rect, egui::Response) {
        let size = vec2(ui.available_width(), ROW);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        if chosen {
            ui.painter().rect_filled(rect, 0.0, color::ROW_SELECTED);
        }
        let line = Stroke::new(1.0, color::FIELD_BORDER);
        ui.painter().hline(rect.x_range(), rect.bottom(), line);
        (rect, response)
    }

    fn eye(&self, ui: &Ui, rect: Rect, visible: bool, id: &str) -> bool {
        let at = Rect::from_center_size(pos2(rect.left() + EYE, rect.center().y), vec2(16.0, 16.0));
        let response = ui.interact(at, ui.id().with((id, "eye")), Sense::click());
        let response =
            response.labeled_toggle(egui::WidgetType::Checkbox, tr("Visibility"), visible);
        if visible {
            bae_ui::icons::paint(ui.painter(), at.shrink(2.0), Icon::Eye, color::TEXT);
        }
        response.clicked()
    }

    /// A fill or a stroke: eye, arrow, name, color, width.
    fn item(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, item: &Item) -> Rect {
        let chosen = self.chosen.as_deref() == Some(&item.name);
        let (rect, response) = self.row(ui, chosen);
        let is_text = || {
            let view = self.of.first().and_then(|o| cx.stage.prim(o));
            view.is_some_and(|v| v.is_a(&PrimType::ART_TEXT))
        };
        let name = match () {
            () if item.is_contents() && is_text() => tr("Characters"),
            () if item.is_contents() => tr("Contents"),
            () if item.is_stroke() => tr("Stroke:"),
            () => tr("Fill:"),
        };
        let response = response.labeled_toggle(egui::WidgetType::SelectableLabel, name, chosen);
        if response.clicked() {
            self.chosen = Some(item.name.clone());
        }
        if response.drag_started() {
            self.dragged = Some(item.name.clone());
        }
        let font = bae_ui::theme::body();
        let at = pos2(rect.left() + NAME, rect.center().y);
        let text = if item.visible {
            color::TEXT
        } else {
            color::TEXT_DIM
        };
        ui.painter()
            .text(at, egui::Align2::LEFT_CENTER, name, font, text);
        if item.is_contents() {
            return rect;
        }
        if self.eye(ui, rect, item.visible, &item.name) {
            let visible = Value::Bool(!item.visible);
            self.set(cx, &item.name, &[("visible", visible)], Step::Done);
        }
        let mut open = self.open.contains(&item.name);
        let arrow = Rect::from_center_size(pos2(rect.left() + ARROW, at.y), vec2(12.0, 16.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(arrow), |ui| {
            ui.push_id((&item.name, "open"), |ui| {
                widgets::disclosure(ui, &mut open)
            });
        });
        match open {
            true => self.open.insert(item.name.clone()),
            false => self.open.remove(&item.name),
        };
        let rest = Rect::from_min_max(pos2(rect.left() + COLOR, rect.top() + 3.0), rect.max);
        let mut width = None;
        let mut paint = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(rest), |ui| {
            ui.horizontal(|ui| {
                let mut rgba = item.color;
                let says = match item.kind.as_str() {
                    "none" => tr("None"),
                    "gradient" => tr("Gradient"),
                    "pattern" => tr("Pattern"),
                    "swatch" => tr("Swatch"),
                    _ => "",
                };
                let size = vec2(26.0, 18.0);
                let edit = color_picker::color_button(ui, &item.name, &mut rgba, size, name, says);
                paint = match edit {
                    ColorEdit::None => None,
                    ColorEdit::Live(c) => Some((c, Step::Going)),
                    ColorEdit::Commit(c) => Some((c, Step::Done)),
                    ColorEdit::Cancel => Some((item.color, Step::Back)),
                };
                if item.is_stroke() && item.kind != "none" {
                    let unit = crate::windows::unit(cx, "length");
                    width = number(
                        ui,
                        item.width,
                        unit.times,
                        unit.sign,
                        0.0..=1000.0,
                        "Stroke Weight",
                    );
                } else if !says.is_empty() {
                    ui.colored_label(color::TEXT_DIM, says);
                }
            });
        });
        if let Some((rgba, step)) = paint {
            let values = [
                ("kind", Value::Enum("color".into())),
                ("color", Value::Color(rgba)),
            ];
            self.set(cx, &item.name, &values, step);
        }
        if let Some((v, step)) = width {
            self.set(cx, &item.name, &[("width", Value::Float(v))], step);
        }
        if open {
            self.opacity(ui, cx, Some(item));
        }
        rect
    }

    /// An effect of all of it or of the item above: eye and name; two clicks open its dialog.
    fn effect(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, effect: &effects::Row) -> Rect {
        let id = effect.path.as_str();
        let chosen = self.chosen.as_deref() == Some(id);
        let (rect, response) = self.row(ui, chosen);
        let kind = egui::WidgetType::SelectableLabel;
        let response = response.labeled_toggle(kind, &effect.title, chosen);
        if response.clicked() {
            self.chosen = Some(id.to_owned());
        }
        if response.drag_started() {
            self.dragged = Some(id.to_owned());
        }
        if bae_ui::clicks::double_clicked(&response) && effect.opens {
            effects::edit(cx, &effect.path);
        }
        let ink = match effect.on {
            true => color::TEXT,
            false => color::TEXT_DIM,
        };
        let left = if effect.item.is_some() { 14.0 } else { 0.0 };
        let at = pos2(rect.left() + NAME + left, rect.center().y);
        let font = bae_ui::theme::body();
        let p = ui.painter();
        p.text(at, egui::Align2::LEFT_CENTER, &effect.title, font, ink);
        let right = pos2(rect.right() - 12.0, rect.center().y);
        let mark = Rect::from_center_size(right, vec2(14.0, 14.0));
        bae_ui::icons::paint(p, mark, Icon::Fx, color::TEXT_DIM);
        if self.eye(ui, rect, effect.on, id) {
            let params = json!({"effects": [effect.path], "enabled": !effect.on});
            cx.invoke_with("art.set_effect", params);
        }
        rect
    }

    /// `effect` once more.
    fn again(&self, stage: &Stage, effect: &PrimPath) -> Option<Json> {
        let set = bae_draw::effects::Set::read_any(stage, effect)?;
        let params: Map<String, Json> = set
            .params()
            .map(|(k, v)| (k.to_owned(), json!(v)))
            .collect();
        let on = bae_draw::effects::item(stage, effect);
        Some(json!({"objects": self.of, "effect": set.name, "params": params, "on": on}))
    }

    /// What the Effect menu does its effects to: the chosen fill or stroke, if one is.
    fn tell(&self) {
        let is = |chosen: &&String| {
            let items = self.items.as_deref().unwrap_or_default();
            let mut items = items.iter().filter(|i| !i.is_contents());
            items.any(|i| i.name == **chosen)
        };
        let chosen = self.chosen.as_ref().filter(is);
        self.state.lock().item = chosen.map(|item| (self.of.clone(), item.clone()));
    }

    /// The effect that is chosen in the list.
    fn chosen_effect(&self, stage: &Stage) -> Option<PrimPath> {
        let chosen = self.chosen.as_deref()?;
        let all = effects::rows(stage, self.of.first()?);
        all.into_iter()
            .map(|e| e.path)
            .find(|p| p.as_str() == chosen)
    }

    /// Of an item, or of all of it.
    fn opacity(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, item: Option<&Item>) {
        let (rect, _) = self.row(ui, false);
        let now = match item {
            Some(item) => item.opacity,
            None => {
                let view = self.of.first().and_then(|o| cx.stage.prim(o));
                let now = view.and_then(|v| v.static_value("transform:opacity"));
                now.and_then(|v| v.as_f64()).unwrap_or(100.0)
            }
        };
        let left = if item.is_some() { NAME + 14.0 } else { NAME };
        let rest = Rect::from_min_max(pos2(rect.left() + left, rect.top() + 3.0), rect.max);
        let mut set = None;
        ui.push_id((item.map(|i| &i.name), "opacity"), |ui| {
            ui.scope_builder(egui::UiBuilder::new().max_rect(rest), |ui| {
                ui.horizontal(|ui| {
                    ui.label(tr("Opacity:"));
                    set = number(ui, now, 1.0, "%", 0.0..=100.0, "Opacity");
                });
            });
        });
        if let Some((v, step)) = set {
            match item {
                Some(item) => self.set(cx, &item.name, &[("opacity", Value::Float(v))], step),
                None => {
                    let set = json!({"transform:opacity": typed(Value::Float(v))});
                    self.run(cx, json!({ "set": set }), step);
                }
            }
        }
    }

    fn list(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let (rect, _) = self.row(ui, false);
        let name = match self.of.as_slice() {
            [] => tr("No Selection").to_owned(),
            [one] => crate::layers::name_of(cx.stage, one),
            all => tr("{n} objects").replace("{n}", &all.len().to_string()),
        };
        let at = pos2(rect.left() + NAME, rect.center().y);
        let font = bae_ui::theme::body();
        ui.painter()
            .text(at, egui::Align2::LEFT_CENTER, name, font, color::TEXT);
        if self.of.is_empty() {
            return;
        }
        let Some(items) = self.items.clone() else {
            ui.label(tr("Mixed Appearances"));
            return;
        };
        let effects = match self.of.as_slice() {
            [one] => effects::rows(cx.stage, one),
            _ => Vec::new(),
        };
        // Each row with what an effect that is let go of below it is done to.
        let mut spots = vec![(rect, Spot::Of(None))];
        let mut rows = Vec::with_capacity(items.len());
        for item in &items {
            let row = self.item(ui, cx, item);
            rows.push(row);
            // (Nothing is done to what is in a group from here.)
            let own = (!item.is_contents()).then(|| item.name.clone());
            spots.push((row, Spot::Of(own)));
            for effect in effects
                .iter()
                .filter(|e| e.item.as_ref() == Some(&item.name))
            {
                let row = self.effect(ui, cx, effect);
                spots.push((row, Spot::Effect(effect.path.clone(), effect.item.clone())));
            }
        }
        for effect in effects.iter().filter(|e| e.item.is_none()) {
            let row = self.effect(ui, cx, effect);
            spots.push((row, Spot::Effect(effect.path.clone(), None)));
        }
        self.opacity(ui, cx, None);
        let is_effect = |id: &String| effects.iter().any(|e| e.path.as_str() == id);
        match self.dragged.as_ref().is_some_and(is_effect) {
            true => self.drop_effect(ui, cx, spots),
            false => self.drop(ui, cx, &items, &rows),
        }
    }

    /// Where an effect that is dragged goes: below the row it is let go of.
    fn drop_effect(&mut self, ui: &Ui, cx: &mut PanelContext<'_>, spots: Vec<(Rect, Spot)>) {
        let (at, down) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
        let Some(at) = at else { return };
        let over = spots.iter().filter(|(row, _)| row.top() < at.y).count();
        let over = over.saturating_sub(1);
        if down {
            let row = spots[over].0;
            let line = Stroke::new(2.0, color::ACCENT);
            ui.painter().hline(row.x_range(), row.bottom(), line);
            return;
        }
        let dragged = self.dragged.take().and_then(|id| PrimPath::new(&id).ok());
        let rows: Vec<Spot> = spots.into_iter().map(|(_, spot)| spot).collect();
        let (on, before) = spot(&rows, over);
        let is_itself =
            matches!(&rows[over], Spot::Effect(path, _) if Some(path) == dragged.as_ref());
        if let Some(dragged) = dragged.filter(|d| !is_itself && before.as_ref() != Some(d)) {
            let mut params = json!({"effects": [dragged], "on": on});
            if let Some(before) = before {
                params["before"] = json!(before);
            }
            cx.invoke_with("art.place_effects", params);
        }
    }

    /// Where an item that is dragged goes.
    fn drop(&mut self, ui: &Ui, cx: &mut PanelContext<'_>, items: &[Item], rows: &[Rect]) {
        let Some(dragged) = self.dragged.clone() else {
            return;
        };
        let (at, down) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
        let Some(at) = at else { return };
        let to = rows.iter().filter(|r| r.center().y < at.y).count();
        if down {
            let y = match rows.get(to) {
                Some(row) => row.top(),
                None => rows.last().map_or(at.y, Rect::bottom),
            };
            let line = Stroke::new(2.0, color::ACCENT);
            ui.painter().hline(rows[0].x_range(), y, line);
            return;
        }
        self.dragged = None;
        let order: Vec<String> = items.iter().map(|i| i.name.clone()).collect();
        let new = moved(&order, &dragged, to);
        if new != order {
            self.run(cx, json!({ "order": new }), Step::Done);
        }
    }
}

/// A number that can be dragged. What it is now, if that is another.
fn number(
    ui: &mut Ui,
    was: f64,
    times: f64,
    sign: &str,
    range: std::ops::RangeInclusive<f64>,
    label: &str,
) -> Option<(f64, Step)> {
    let key = ui.id().with(label);
    let dragged: Option<f64> = ui.data(|d| d.get_temp(key));
    let mut shown = dragged.unwrap_or(was * times);
    let before = shown;
    let hot = HotNumber::new(&mut shown)
        .decimals(3)
        .suffix(sign)
        .range(*range.start() * times..=*range.end() * times)
        .field_width(60.0)
        .keys(NumberKeys::Illustrator)
        .label(tr(label));
    let field = ui.add(hot);
    if field.drag_stopped() {
        ui.data_mut(|d| d.remove::<f64>(key));
        return Some((shown / times, Step::Done));
    }
    if shown == before {
        return None;
    }
    if field.dragged() {
        ui.data_mut(|d| d.insert_temp(key, shown));
        return Some((shown / times, Step::Going));
    }
    Some((shown / times, Step::Done))
}

impl Side for Appearance {
    fn is(&self, cx: &PanelContext<'_>, control: &Part) -> Is {
        if control.id == "redefine" {
            return match self.redefined().is_some() {
                true => Is::Now(Shown::On(false)),
                false => Is::Idle(None),
            };
        }
        let known = [
            "new_fill",
            "new_stroke",
            "remove",
            "clear",
            "reduce",
            "duplicate",
        ];
        if !known.contains(&control.id) {
            return Is::NotDone;
        }
        if let Some(effect) = self.chosen_effect(cx.stage) {
            match control.id {
                "remove" => return Is::Now(Shown::On(false)),
                "duplicate" if self.again(cx.stage, &effect).is_none() => return Is::Idle(None),
                "duplicate" => return Is::Now(Shown::On(false)),
                _ => {}
            }
        }
        let does = match control.id {
            "duplicate" => self.duplicate(cx.stage),
            id => self.items.as_ref().and_then(|items| self.does(id, items)),
        };
        let effects = || {
            self.of
                .iter()
                .any(|o| !effects::rows(cx.stage, o).is_empty())
        };
        match does {
            None if control.id == "reduce" && effects() => Is::Now(Shown::On(false)),
            Some(_) => Is::Now(Shown::On(false)),
            None => Is::Idle(None),
        }
    }

    /// (The lines of the menu have no check marks.)
    fn set(&mut self, cx: &mut PanelContext<'_>, control: &Part, _: Shown, _: Step) {
        self.press(cx, control);
    }

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        if control.id == "redefine" {
            if let Some((style, from)) = self.redefined() {
                cx.invoke_with("style.update", json!({"style": style, "from": from}));
            }
            return;
        }
        if let Some(effect) = self.chosen_effect(cx.stage) {
            match control.id {
                "remove" => {
                    self.chosen = None;
                    return cx.invoke_with("art.remove_effects", json!({"effects": [effect]}));
                }
                "duplicate" => {
                    if let Some(again) = self.again(cx.stage, &effect) {
                        cx.invoke_with(effects::COMMAND, again);
                    }
                    return;
                }
                // (New items are on top.)
                _ => self.chosen = None,
            }
        }
        let does = match control.id {
            "duplicate" => self.duplicate(cx.stage),
            id => self.items.as_ref().and_then(|items| self.does(id, items)),
        };
        // Nothing but a fill and a stroke is left: the effects go, too.
        let gone: Vec<PrimPath> = match control.id {
            "clear" | "reduce" => {
                let all = self.of.iter().flat_map(|o| effects::rows(cx.stage, o));
                // (Those of an item go with it.)
                let items = does.as_ref().and_then(|d| d["remove"].as_array().cloned());
                let items = items.unwrap_or_default();
                let left = all.filter(|effect| !items.contains(&json!(effect.item)));
                left.map(|effect| effect.path).collect()
            }
            _ => Vec::new(),
        };
        if gone.is_empty() {
            if let Some(does) = does {
                self.run(cx, does, Step::Done);
            }
            return;
        }
        let group = json!(bae_model::UndoGroup::new());
        if let Some(mut does) = does {
            does[bae_model::UNDO_GROUP] = group.clone();
            self.run(cx, does, Step::Done);
        }
        let mut gone = json!({ "effects": gone });
        gone[bae_model::UNDO_GROUP] = group;
        cx.invoke_with("art.remove_effects", gone);
    }

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, control: &Part) -> bool {
        if control.id == "list" {
            self.list(ui, cx);
        }
        control.id == "list"
    }
}

pub struct AppearancePanel {
    window: &'static Window,
    side: Appearance,
}

impl AppearancePanel {
    pub fn new(spawn: &PanelSpawn<'_>, window: &'static Window) -> Self {
        AppearancePanel {
            window,
            side: Appearance::new(state::of(spawn.resources)),
        }
    }
}

impl Panel for AppearancePanel {
    fn tab(&self, _: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(self.window.title.get())
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.side.look(cx);
        table::show(ui, cx, self.window, &mut self.side);
        self.side.tell();
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.side.look(cx);
        table::menu(ui, cx, self.window, &mut self.side);
    }
}

pub const ZH: &[(&str, &str)] = &[
    ("Contents", "内容"),
    ("Characters", "字符"),
    ("Fill:", "填色："),
    ("Stroke:", "描边："),
    ("Opacity:", "不透明度："),
    ("Stroke Weight", "描边粗细"),
    ("Mixed Appearances", "外观不一样"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};

    #[test]
    fn effects_are_listed_and_go_with_the_rest() {
        let mut desk = Desk::new(vec![rectangle([0.0, 0.0, 9.0, 9.0], &[])]);
        let objects = desk.objects.clone();
        desk.state.lock().select(objects.clone());
        let effect = json!({"objects": objects, "effect": "Adobe Round Corners",
            "params": {"radius": 2.0}});
        desk.go(|cx| cx.invoke_with(effects::COMMAND, effect));
        let mut panel = Appearance::new(desk.state.clone());
        let rows = |desk: &Desk| effects::rows(&desk.stage, &objects[0]);
        assert_eq!(rows(&desk).len(), 1);
        desk.go(|cx| panel.look(cx));
        panel.chosen = Some(rows(&desk)[0].path.to_string());
        press(&mut desk, &mut panel, "duplicate");
        let all = bae_draw::effects::sets(&desk.stage, &objects[0]);
        assert_eq!((all.len(), &all[0]), (2, &all[1]));
        press(&mut desk, &mut panel, "remove");
        assert_eq!(rows(&desk).len(), 1);
        press(&mut desk, &mut panel, "clear");
        assert!(rows(&desk).is_empty());
        desk.undo();
        assert_eq!(rows(&desk).len(), 1);
    }

    /// An effect of the chosen stroke alone, once more with it, moved to all of it, gone with it.
    #[test]
    fn effects_are_done_to_the_chosen_item() {
        let mut desk = Desk::new(vec![rectangle([0.0, 0.0, 9.0, 9.0], &[])]);
        let objects = desk.objects.clone();
        desk.state.lock().select(objects.clone());
        let mut panel = Appearance::new(desk.state.clone());
        desk.go(|cx| panel.look(cx));
        panel.chosen = Some("stroke".into());
        panel.tell();
        desk.go(|cx| effects::act("draw.fx_outline_stroke", cx));
        let of = |desk: &Desk| -> Vec<Option<String>> {
            let rows = effects::rows(&desk.stage, &objects[0]);
            rows.into_iter().map(|e| e.item).collect()
        };
        assert_eq!(of(&desk), [Some("stroke".to_owned())]);
        press(&mut desk, &mut panel, "duplicate");
        let both = of(&desk);
        assert_eq!(both.len(), 2);
        assert!(both[1].as_ref().is_some_and(|i| i.starts_with("stroke_")));
        panel.chosen = both[1].clone();
        press(&mut desk, &mut panel, "remove");
        assert_eq!(of(&desk), [Some("stroke".to_owned())]);
        let path = effects::rows(&desk.stage, &objects[0])[0].path.clone();
        desk.go(|cx| cx.invoke_with("art.place_effects", json!({"effects": [path]})));
        assert_eq!(of(&desk), [None]);
        // Something else is selected: nothing of it is chosen.
        desk.state.lock().item = Some((Vec::new(), "stroke".into()));
        desk.go(|cx| effects::act("draw.fx_outline_stroke", cx));
        assert_eq!(of(&desk), [None, None]);
    }

    #[test]
    fn an_effect_goes_below_the_row_it_is_let_go_of() {
        let p = |name: &str| PrimPath::new(&format!("/{name}")).unwrap();
        let stroke = || Some("stroke".to_owned());
        let rows = [
            Spot::Of(None),
            Spot::Of(stroke()),
            Spot::Effect(p("a"), stroke()),
            Spot::Effect(p("b"), stroke()),
            Spot::Of(Some("fill".into())),
            Spot::Effect(p("c"), None),
        ];
        assert_eq!(spot(&rows, 0), (None, Some(p("c"))));
        assert_eq!(spot(&rows, 1), (stroke(), Some(p("a"))));
        assert_eq!(spot(&rows, 2), (stroke(), Some(p("b"))));
        assert_eq!(spot(&rows, 3), (stroke(), None));
        assert_eq!(spot(&rows, 4), (Some("fill".into()), None));
        assert_eq!(spot(&rows, 5), (None, None));
    }

    fn names(desk: &Desk) -> Vec<String> {
        let all = items(&desk.stage, &desk.objects).unwrap();
        all.into_iter().map(|i| i.name).collect()
    }

    fn press(desk: &mut Desk, panel: &mut Appearance, id: &str) {
        let mut part = None;
        let window = crate::windows::tables().get(APPEARANCE).unwrap();
        // (Its menu, too.)
        window.each(&mut |p| part = part.or((p.id == id).then_some(p)));
        desk.go(|cx| {
            panel.look(cx);
            assert_ne!(panel.is(cx, part.unwrap()), Is::NotDone, "{id}");
            panel.press(cx, part.unwrap());
        });
    }

    #[test]
    fn items_are_added_copied_and_gone() {
        let red = [
            ("fill:kind", Value::Enum("color".into())),
            ("fill:color", Value::Color([1.0, 0.0, 0.0, 1.0])),
        ];
        let mut desk = Desk::new(vec![rectangle([0.0, 0.0, 10.0, 10.0], &red)]);
        let mut panel = Appearance::new(desk.state.clone());
        desk.state.lock().select(desk.objects.clone());
        assert_eq!(names(&desk), ["stroke", "fill"]);
        // One more fill above the one that is chosen, as that.
        desk.go(|cx| panel.look(cx));
        panel.chosen = Some("fill".into());
        press(&mut desk, &mut panel, "duplicate");
        let all = items(&desk.stage, &desk.objects).unwrap();
        assert_eq!((all.len(), &all[0].name[..]), (3, "stroke"));
        assert_eq!(
            (all[1].color, all[2].color),
            (all[2].color, [1.0, 0.0, 0.0, 1.0])
        );
        // Without the lowest: only the topmost fill stays.
        press(&mut desk, &mut panel, "reduce");
        assert_eq!(names(&desk).len(), 2);
        desk.undo();
        press(&mut desk, &mut panel, "new_stroke");
        assert_eq!(names(&desk).len(), 4);
        press(&mut desk, &mut panel, "clear");
        let all = items(&desk.stage, &desk.objects).unwrap();
        assert!(all.iter().all(|i| i.kind == "none"), "{all:?}");
        desk.undo();
        desk.undo();
        desk.undo();
        assert_eq!(names(&desk), ["stroke", "fill"]);
    }

    #[test]
    fn an_item_goes_where_it_is_let_go_of() {
        let all = ["a", "b", "c"].map(str::to_owned);
        assert_eq!(moved(&all, "a", 0), ["a", "b", "c"]);
        assert_eq!(moved(&all, "a", 1), ["a", "b", "c"]);
        assert_eq!(moved(&all, "a", 2), ["b", "a", "c"]);
        assert_eq!(moved(&all, "a", 3), ["b", "c", "a"]);
        assert_eq!(moved(&all, "c", 0), ["c", "a", "b"]);
    }
}
