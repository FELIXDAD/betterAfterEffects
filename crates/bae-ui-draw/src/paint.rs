//! What is selected is painted with, or what is drawn next: the two squares of fill and stroke that
//! the Tools, Color, Swatches and Gradient have in common, which of them is in front, and what gives
//! what is selected another color, swatch or gradient.

use std::collections::BTreeMap;

use bae_draw::look::attr;
use bae_draw::{place, swatches};
use bae_model::{PREVIEW, PrimPath, PrimType, PrimView, Stage, UNDO_GROUP, UndoGroup, Value};
use bae_ui::action::ids::REVERT_PREVIEW;
use bae_ui::color_picker::{self, ColorEdit};
use bae_ui::theme::color;
use bae_ui::{Accessible as _, Binding, PanelContext};
use bae_ui_panels::colors::{self, Mixed, Print, Tile};
use bae_ui_panels::table::Step;
use egui::{Color32, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use serde_json::{Value as Json, json};

use crate::gradient::Of;
use crate::i18n::tr;
use crate::state::{DrawState, SharedDraw};

/// The action of the keys: `{"id": …}`.
pub const PAINT: &str = "draw.paint";

/// How inks look where nobody says anything else.
pub const PRINT: Print<'static> = Print {
    rgb: &bae_interop_ai::ink_to_rgb,
    inks: &bae_interop_ai::rgb_to_ink,
};

/// A fill or a stroke.
#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    None,
    /// The global or spot color it is, and how much of it.
    Color(Mixed, Option<(PrimPath, f64)>),
    Gradient(Of),
    Pattern,
}

impl Paint {
    /// `of`: the values of an item, by their names without `fill:`.
    fn read<'v>(stage: &'v Stage, of: impl Fn(&str) -> Option<&'v Value>) -> Self {
        match of("kind").and_then(Value::as_str) {
            None | Some("none") => Paint::None,
            Some("pattern") => Paint::Pattern,
            Some("gradient") => Paint::Gradient(Of::from_values(&of).unwrap_or_default()),
            Some(kind) => {
                let swatch = of("swatch").filter(|_| kind == "swatch");
                let swatch = swatch.and_then(Value::as_prim_ref).cloned();
                let view = swatch.as_ref().and_then(|s| stage.prim(s));
                let (color, ink) = match &view {
                    Some(view) => (view.value("color"), view.value("ink")),
                    None => (of("color"), of("ink")),
                };
                let tint = of("tint").and_then(Value::as_f64).unwrap_or(100.0);
                Paint::Color(
                    mixed(color, ink),
                    swatch.filter(|_| view.is_some()).map(|s| (s, tint)),
                )
            }
        }
    }

    pub fn tile(&self) -> Tile {
        match self {
            Paint::None => Tile::None,
            Paint::Color(all, swatch) => {
                let part = swatch.as_ref().map_or(1.0, |(_, tint)| tint / 100.0);
                Tile::Color(all.rgb.map(|v| 1.0 - (1.0 - v) * part))
            }
            Paint::Gradient(of) => Tile::Gradient(of.colors.clone(), of.radial),
            Paint::Pattern => Tile::Pattern,
        }
    }
}

pub fn mixed(color: Option<&Value>, ink: Option<&Value>) -> Mixed {
    Mixed {
        rgb: match color {
            Some(Value::Color([r, g, b, _])) => [*r, *g, *b],
            _ => [0.0; 3],
        },
        ink: match ink {
            Some(Value::FloatList(ink)) => <[f64; 4]>::try_from(ink.as_slice()).ok(),
            _ => None,
        },
    }
}

/// What a color is as attributes, without `fill:`. `cmyk`: of a document of inks.
pub fn values(color: Mixed, cmyk: bool) -> Vec<(&'static str, Value)> {
    let mut color = color;
    let mut out = vec![("kind", Value::Enum("color".into()))];
    if cmyk {
        // (There a color is what its inks look like.)
        let ink = color.ink.unwrap_or_else(|| {
            let ink = (PRINT.inks)(color.rgb);
            color.rgb = (PRINT.rgb)(ink);
            ink
        });
        out.push(("ink", Value::FloatList(ink.to_vec())));
    }
    let [r, g, b] = color.rgb;
    out.push(("color", Value::Color([r, g, b, 1.0])));
    out
}

/// What a text has for an attribute of fill and stroke: its letters have them. (Those of the first
/// letter.)
pub fn of_text(view: &PrimView<'_>, attr: &str) -> Option<Value> {
    let Some(Value::TextDocument(text)) = view.value("text:source") else {
        return None;
    };
    let style = text.style_at(0);
    let kind = |there: bool| Value::Enum(if there { "color" } else { "none" }.into());
    Some(match attr {
        "fill:kind" => kind(style.fill_color[3] > 0.0),
        "fill:color" => Value::Color(style.fill_color),
        "stroke:kind" => kind(style.stroke_color.is_some()),
        "stroke:color" => Value::Color(style.stroke_color?),
        "stroke:width" => Value::Float(style.stroke_width),
        _ => return None,
    })
}

pub fn is_text(stage: &Stage, path: &PrimPath) -> bool {
    stage
        .prim(path)
        .is_some_and(|v| v.is_a(&PrimType::ART_TEXT))
}

/// A command and its parameters.
pub type Does = (&'static str, Json);

/// What gives `objects`, paths and texts, `set`: attributes of fills and strokes. Of a text its
/// letters get what they can have, a color and how wide the stroke is.
pub fn commands(stage: &Stage, objects: &[PrimPath], set: &BTreeMap<String, Value>) -> Vec<Does> {
    let (texts, paths): (Vec<_>, Vec<_>) = objects.iter().partition(|p| is_text(stage, p));
    let mut out = Vec::new();
    if !paths.is_empty() {
        out.push(("art.set_look", json!({"objects": paths, "set": set})));
    }
    if let Some(style) = style(set).filter(|_| !texts.is_empty()) {
        let params = json!({"objects": texts, "style": style});
        out.push(("art.set_text_style", params));
    }
    out
}

/// `set` as a change of letters. `None`: they can have nothing of it.
fn style(set: &BTreeMap<String, Value>) -> Option<Json> {
    let mut style = json!({});
    for item in ["fill", "stroke"] {
        let of = |what: &str| set.get(&attr(item, what));
        match of("kind").and_then(Value::as_str) {
            Some("none") => style[item] = false.into(),
            Some("color" | "swatch") => style[item] = true.into(),
            Some(_) => continue,
            None => {}
        }
        if let Some(Value::Color([r, g, b, a])) = of("color") {
            let part = of("tint").and_then(Value::as_f64).unwrap_or(100.0) / 100.0;
            let [r, g, b] = [r, g, b].map(|v| 1.0 - (1.0 - v) * part);
            style[format!("{item}_color")] = json!([r, g, b, a]);
        }
    }
    if let Some(wide) = set.get("stroke:width").and_then(Value::as_f64) {
        style["stroke_width"] = wide.into();
    }
    let any = style.as_object().is_some_and(|s| !s.is_empty());
    any.then_some(style)
}

/// What is selected and how it is painted: read again when the project or the selection is another.
#[derive(Debug, Default)]
pub struct Painted {
    at: Option<(u64, Vec<PrimPath>)>,
    /// The paths and texts.
    pub objects: Vec<PrimPath>,
    /// Fill and stroke. `None`: not all have the same.
    pub items: [Option<Paint>; 2],
    pub cmyk: bool,
}

/// Of more objects than this only so many are asked.
const MOST: usize = 2000;

pub fn item(stroke: bool) -> &'static str {
    if stroke { "stroke" } else { "fill" }
}

impl Painted {
    pub fn look(&mut self, state: &SharedDraw, stage: &Stage) {
        let mut state = state.lock();
        let seen = state.seen(stage);
        let at = (stage.revision(), seen.painted().to_vec());
        if !at.1.is_empty() && self.at.as_ref() == Some(&at) {
            return;
        }
        let drawing = state.drawing(stage);
        let info = drawing.and_then(|d| bae_draw::query::drawing_info(stage, &d));
        self.cmyk = info.is_some_and(|i| i.cmyk);
        self.items = [false, true].map(|stroke| {
            let item = item(stroke);
            if at.1.is_empty() {
                let of = |what: &str| state.paint.get(&attr(item, what));
                return Some(Paint::read(stage, of));
            }
            let mut all = at.1.iter().take(MOST).filter_map(|p| {
                let view = stage.prim(p)?;
                Some(of_view(stage, &view, item))
            });
            let first = all.next()?;
            all.all(|p| p == first).then_some(first)
        });
        self.objects = at.1.clone();
        self.at = Some(at);
    }

    /// The one in front.
    pub fn front(&self, stroke: bool) -> Option<&Paint> {
        self.items[usize::from(stroke)].as_ref()
    }

    /// What gives all of them `set`, or what is drawn next; the letters that are typed.
    pub fn set(
        &self,
        stage: &Stage,
        state: &SharedDraw,
        stroke: bool,
        set: Vec<(&'static str, Value)>,
    ) -> Vec<Does> {
        let set = set.into_iter();
        let mut set: BTreeMap<String, Value> =
            set.map(|(what, v)| (attr(item(stroke), what), v)).collect();
        if state.lock().typed.is_some() {
            if let Some(style) = style(&set) {
                state.lock().restyle.push((style, false));
            }
            return Vec::new();
        }
        if self.objects.is_empty() {
            let mut state = state.lock();
            let ink = attr(item(stroke), "ink");
            if !set.contains_key(&ink) {
                state.paint.remove(&ink);
            }
            state.paint.append(&mut set);
            return Vec::new();
        }
        commands(stage, &self.objects, &set)
    }

    /// The same for a swatch of the drawing.
    pub fn use_swatch(
        &self,
        stage: &Stage,
        state: &SharedDraw,
        stroke: bool,
        swatch: &PrimPath,
    ) -> Vec<Does> {
        let values = swatches::paint(stage, swatch);
        let of = |what: &str| values.iter().find(|(k, _)| *k == what).map(|(_, v)| v);
        let is = |view: &PrimView<'_>| view.is_a(&PrimType::ART_PATH);
        let paths = self.objects.iter();
        let mut paths = paths.filter(|p| stage.prim(p).is_some_and(|v| is(&v)));
        match of("kind").and_then(Value::as_str) {
            Some("gradient") => {
                let of = Of::from_values(of).unwrap_or_default();
                if self.objects.is_empty() {
                    let mut state = state.lock();
                    state.paint.extend(of.all(item(stroke), None));
                    return Vec::new();
                }
                let one = |p: &PrimPath| {
                    let area = place::bounds_with(stage, p, Default::default());
                    let set = of.all(item(stroke), area);
                    ("art.set_look", json!({"objects": [p], "set": set}))
                };
                paths.map(one).collect()
            }
            Some("pattern") if !self.objects.is_empty() => {
                // (Its first piece is where the rulers begin, whatever it is on.)
                let one = |p: &PrimPath| {
                    let at = place::in_drawing(stage, p).inverse().as_coeffs();
                    let at = Value::FloatList(at.to_vec());
                    let all = values.iter().cloned().chain([("pattern_at", at)]);
                    let set = all.map(|(what, v)| (attr(item(stroke), what), v));
                    let set: BTreeMap<_, _> = set.collect();
                    ("art.set_look", json!({"objects": [p], "set": set}))
                };
                paths.by_ref().map(one).collect()
            }
            _ => self.set(stage, state, stroke, values),
        }
    }
}

fn of_view<'s>(stage: &'s Stage, view: &PrimView<'s>, item: &str) -> Paint {
    if view.is_a(&PrimType::ART_TEXT) {
        let [kind, color] = ["kind", "color"].map(|what| of_text(view, &attr(item, what)));
        return Paint::read(stage, |what| match what {
            "kind" => kind.as_ref(),
            "color" => color.as_ref(),
            _ => None,
        });
    }
    let names: BTreeMap<&str, &Value> = view
        .attr_names()
        .into_iter()
        .filter_map(|n| Some((n.strip_prefix(item)?.strip_prefix(':')?, view.value(n)?)))
        .collect();
    Paint::read(stage, |what| names.get(what).copied())
}

/// Has the project show what is not let go of yet, and does it as one step after that.
#[derive(Debug, Default)]
pub struct Shows(Vec<Does>);

impl Shows {
    pub fn is_on(&self) -> bool {
        !self.0.is_empty()
    }

    pub fn run(&mut self, cx: &mut PanelContext<'_>, all: Vec<Does>, step: Step) {
        if step == Step::Going && self.0 == all {
            return;
        }
        if self.is_on() {
            cx.invoke(REVERT_PREVIEW);
        }
        self.0.clear();
        if step == Step::Back {
            return;
        }
        let group = UndoGroup::new();
        let several = all.len() > 1;
        for (command, params) in &all {
            let mut params = params.clone();
            match step {
                Step::Going => params[PREVIEW] = true.into(),
                _ if several => params[UNDO_GROUP] = json!(group),
                _ => {}
            }
            cx.invoke_with(command, params);
        }
        if step == Step::Going {
            self.0 = all;
        }
    }
}

/// The squares themselves.
#[derive(Default)]
pub struct Squares {
    pub painted: Painted,
    shows: Shows,
}

impl Squares {
    /// Pressed, one comes to the front; pressed twice, it asks for a color.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, state: &SharedDraw, size: Vec2) {
        self.painted.look(state, cx.stage);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let side = (size.y * 0.64).min(size.x * 0.6);
        let front = state.lock().stroke_in_front;
        let of_fill = Rect::from_min_size(rect.min, Vec2::splat(side));
        let of_stroke =
            Rect::from_min_size(rect.min + Vec2::splat(size.y - side), Vec2::splat(side));
        let mut all = [(false, of_fill, "Fill"), (true, of_stroke, "Stroke")];
        // (The one in front is drawn last, and hit first.)
        if !front {
            all.reverse();
        }
        for (stroke, rect, name) in all {
            let id = ui.id().with(("paint", stroke));
            let response = ui.interact(rect, id, Sense::click());
            let on = front == stroke;
            let response = response.labeled_toggle(egui::WidgetType::RadioButton, tr(name), on);
            let response = response.on_hover_text(tr(name));
            if response.clicked() {
                state.lock().stroke_in_front = stroke;
            }
            let paint = self.painted.front(stroke).cloned();
            ui.painter()
                .rect_filled(rect.expand(1.0), 0.0, color::PANEL);
            square(ui, rect, stroke, paint.as_ref());
            let p = ui.painter();
            let line = if on {
                color::TEXT_STRONG
            } else {
                color::DIVIDER
            };
            p.rect_stroke(rect, 0.0, Stroke::new(1.0, line), StrokeKind::Outside);
            self.pick(
                ui,
                cx,
                state,
                (id, name),
                (stroke, paint),
                bae_ui::clicks::double_clicked(&response),
            );
        }
    }

    fn pick(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        state: &SharedDraw,
        (id, name): (egui::Id, &str),
        (stroke, paint): (bool, Option<Paint>),
        opens: bool,
    ) {
        let [r, g, b] = match paint {
            Some(Paint::Color(color, _)) => color.rgb,
            _ => [0.0; 3],
        };
        let mut rgba = [r, g, b, 1.0];
        let id = id.with("picker");
        let edit = color_picker::swatch_picker(ui.ctx(), id, opens, tr(name), &mut rgba);
        let (rgba, step) = match edit {
            ColorEdit::None => return,
            ColorEdit::Live(c) => (c, Step::Going),
            ColorEdit::Commit(c) => (c, Step::Done),
            ColorEdit::Cancel => return self.shows.run(cx, Vec::new(), Step::Back),
        };
        // (Of what is drawn next nothing is seen before it is chosen.)
        if self.painted.objects.is_empty() && step == Step::Going {
            return;
        }
        let new = Mixed {
            rgb: [rgba[0], rgba[1], rgba[2]],
            ink: None,
        };
        let all = values(new, self.painted.cmyk);
        let all = self.painted.set(cx.stage, state, stroke, all);
        self.shows.run(cx, all, step);
    }
}

/// What a fill or a stroke looks like in `rect`. `None`: several.
pub fn square(ui: &Ui, rect: Rect, stroke: bool, paint: Option<&Paint>) {
    let p = ui.painter();
    match paint {
        Some(paint) => colors::paint_tile(ui, rect, &paint.tile()),
        None => {
            p.rect_filled(rect, 0.0, color::FIELD);
            let font = egui::TextStyle::Body.resolve(ui.style());
            let at = rect.center();
            p.text(at, egui::Align2::CENTER_CENTER, "?", font, color::TEXT);
        }
    }
    if stroke {
        let inside = rect.shrink(rect.height() * 0.3);
        p.rect_filled(inside, 0.0, color::PANEL);
        let line = Stroke::new(1.0, Color32::BLACK);
        p.rect_stroke(inside, 0.0, line, StrokeKind::Outside);
    }
}

/// What the square of a fill or a stroke opens: the swatches, or sliders for a color.
pub struct Popover {
    swatches: crate::swatches::SwatchPanel,
    colors: crate::colors::ColorPanel,
    sliders: bool,
}

impl Popover {
    pub fn new(state: &SharedDraw) -> Self {
        Popover {
            swatches: crate::swatches::SwatchPanel::of(state.clone()),
            colors: crate::colors::ColorPanel::of(state.clone()),
            sliders: false,
        }
    }

    /// Below `button`, which was pressed. With Shift it begins with the sliders.
    pub fn show(&mut self, button: &egui::Response, cx: &mut PanelContext<'_>) {
        if button.clicked() {
            self.sliders = button.ctx.input(|i| i.modifiers.shift);
        }
        egui::Popup::from_toggle_button_response(button)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .width(240.0)
            .show(|ui| {
                ui.horizontal(|ui| {
                    for (sliders, name) in [(false, "Swatches"), (true, "Color")] {
                        let on = self.sliders == sliders;
                        if ui.selectable_label(on, tr(name)).clicked() {
                            self.sliders = sliders;
                        }
                    }
                });
                ui.set_width(240.0);
                ui.set_max_height(212.0);
                match self.sliders {
                    true => bae_ui::Panel::ui(&mut self.colors, ui, cx),
                    false => bae_ui::Panel::ui(&mut self.swatches, ui, cx),
                }
            });
    }
}

pub fn keys() -> Vec<Binding> {
    let key = |key: &str, id: &str| Binding::new(key, PAINT).params(json!({"id": id}));
    vec![
        key("X", "front"),
        key("Shift+X", "swap"),
        key("D", "default"),
        key("/", "none"),
    ]
}

/// One of the keys, or a button beside the squares.
pub fn act(cx: &mut PanelContext<'_>, id: &str) {
    let state = crate::state::of(cx.resources);
    let stroke = state.lock().stroke_in_front;
    let mut painted = Painted::default();
    painted.look(&state, cx.stage);
    let mut shows = Shows::default();
    match id {
        "front" => state.lock().stroke_in_front = !stroke,
        "none" => {
            let none = vec![("kind", Value::Enum("none".into()))];
            let all = painted.set(cx.stage, &state, stroke, none);
            shows.run(cx, all, Step::Done);
        }
        "default" => {
            let mut set = BTreeMap::new();
            for (item, light) in [("fill", 1.0), ("stroke", 0.0)] {
                let color = Mixed {
                    rgb: [light; 3],
                    ink: Some([0.0, 0.0, 0.0, 1.0 - light]),
                };
                let all = values(color, painted.cmyk).into_iter();
                set.extend(all.map(|(what, v)| (attr(item, what), v)));
            }
            set.insert("stroke:width".into(), Value::Float(1.0));
            give(&mut shows, cx, &state, &painted, set);
        }
        "swap" => swap(&mut shows, cx, &state, &painted),
        _ => {}
    }
}

/// `set` for all of them, or for what is drawn next.
fn give(
    shows: &mut Shows,
    cx: &mut PanelContext<'_>,
    state: &SharedDraw,
    painted: &Painted,
    mut set: BTreeMap<String, Value>,
) {
    if painted.objects.is_empty() {
        return state.lock().paint.append(&mut set);
    }
    let all = commands(cx.stage, &painted.objects, &set);
    shows.run(cx, all, Step::Done);
}

/// What a fill and a stroke both can have: colors, gradients, patterns.
fn is_common(what: &str) -> bool {
    !what.starts_with("line_")
        && ![
            "width",
            "miter_limit",
            "dashes",
            "dash_offset",
            "align",
            "dash_align",
            "profile",
            "arrow_start",
            "arrow_end",
            "brush",
            "gradient_along",
            "fill_rule",
        ]
        .contains(&what)
}

fn swap(shows: &mut Shows, cx: &mut PanelContext<'_>, state: &SharedDraw, painted: &Painted) {
    let turned = |all: &BTreeMap<String, Value>| {
        let mut set = BTreeMap::new();
        let mut gone = Vec::new();
        for (from, to) in [("fill", "stroke"), ("stroke", "fill")] {
            let own = all.iter().filter_map(|(name, v)| {
                let what = name.strip_prefix(from)?.strip_prefix(':')?;
                is_common(what).then_some((what, v))
            });
            let own: BTreeMap<&str, &Value> = own.collect();
            let there = all
                .keys()
                .filter_map(|n| n.strip_prefix(to)?.strip_prefix(':'));
            gone.extend(
                there
                    .filter(|what| is_common(what) && !own.contains_key(what))
                    .map(|what| attr(to, what)),
            );
            set.extend(own.into_iter().map(|(what, v)| (attr(to, what), v.clone())));
            let kind = attr(to, "kind");
            set.entry(kind).or_insert(Value::Enum("none".into()));
        }
        (set, gone)
    };
    if painted.objects.is_empty() {
        let mut state = state.lock();
        let (set, gone) = turned(&state.paint);
        gone.iter().for_each(|name| _ = state.paint.remove(name));
        state.paint.extend(set);
        return;
    }
    let (texts, paths): (Vec<_>, Vec<_>) =
        (painted.objects.iter()).partition(|p| is_text(cx.stage, p));
    // (Objects that are painted the same go together.)
    let mut all: Vec<(BTreeMap<String, Value>, Vec<&PrimPath>)> = Vec::new();
    for path in paths {
        let Some(view) = cx.stage.prim(path) else {
            continue;
        };
        let names = view.attr_names().into_iter();
        let names = names.filter(|n| n.starts_with("fill:") || n.starts_with("stroke:"));
        let now = names.filter_map(|n| Some((n.to_owned(), view.value(n)?.clone())));
        let now: BTreeMap<String, Value> = now.collect();
        match all.iter_mut().find(|(known, _)| *known == now) {
            Some((_, paths)) => paths.push(path),
            None => all.push((now, vec![path])),
        }
    }
    let all = all.iter().map(|(now, paths)| {
        let (set, gone) = turned(now);
        let params = json!({"objects": paths, "set": set, "clear": gone});
        ("art.set_look", params)
    });
    let mut all: Vec<Does> = all.collect();
    if !texts.is_empty() {
        let style = json!({"swap_fill_and_stroke": true});
        let params = json!({"objects": texts, "style": style});
        all.push(("art.set_text_style", params));
    }
    shows.run(cx, all, Step::Done);
}

/// The two small buttons beside the squares.
pub fn buttons(ui: &Ui, cx: &mut PanelContext<'_>, squares: Rect) {
    for (id, name, at) in [
        ("swap", "Swap Fill and Stroke", squares.right_top()),
        ("default", "Default Fill and Stroke", squares.left_bottom()),
    ] {
        let rect = Rect::from_center_size(at, Vec2::splat(12.0));
        let response = ui.interact(rect, ui.id().with(id), Sense::click());
        let response = response.labeled(egui::WidgetType::Button, tr(name));
        let response = response.on_hover_text(tr(name));
        let line = if response.hovered() {
            color::TEXT_STRONG
        } else {
            color::ICON
        };
        let p = ui.painter();
        let line = Stroke::new(1.0, line);
        match id {
            "swap" => {
                let (from, to) = (
                    rect.left_top() + vec2(1.0, 3.0),
                    rect.right_bottom() - vec2(3.0, 1.0),
                );
                let corner = pos2(to.x, from.y);
                p.line_segment([from, corner], line);
                p.line_segment([corner, to], line);
                for (tip, by) in [
                    (from, [vec2(3.0, -2.5), vec2(3.0, 2.5)]),
                    (to, [vec2(-2.5, -3.0), vec2(2.5, -3.0)]),
                ] {
                    by.iter()
                        .for_each(|by| _ = p.line_segment([tip, tip + *by], line));
                }
            }
            _ => {
                let small = Rect::from_min_size(rect.min + vec2(3.5, 3.5), Vec2::splat(6.5));
                p.rect_filled(small, 0.0, Color32::BLACK);
                let small = Rect::from_min_size(rect.min + vec2(0.5, 0.5), Vec2::splat(6.5));
                p.rect_filled(small, 0.0, Color32::WHITE);
                p.rect_stroke(small, 0.0, line, StrokeKind::Outside);
            }
        }
        if response.clicked() {
            act(cx, id);
        }
    }
}

pub fn remember(state: &mut DrawState, color: Mixed) {
    state.recent.retain(|c| *c != color);
    state.recent.insert(0, color);
    state.recent.truncate(10);
}

pub const ZH: &[(&str, &str)] = &[
    ("Swap Fill and Stroke", "互换填色和描边"),
    ("Default Fill and Stroke", "默认填色和描边"),
];
