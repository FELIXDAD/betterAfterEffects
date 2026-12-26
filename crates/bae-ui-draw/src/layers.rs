//! The Layers panel: layers of the open drawing with everything in them, topmost first.
//!
//! Only the rows that are seen are drawn; what they are is looked up when the project changes.

use std::collections::HashSet;

use crate::i18n::tr;
use bae_draw::query;
use bae_model::{PrimPath, PrimType, Stage, Value};
use bae_ui::icons::{self, Icon};
use bae_ui::theme::color;
use bae_ui::{Accessible as _, Panel, PanelContext, PanelSpawn};
use egui::{Align2, Color32, FontId, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2, pos2, vec2};
use serde_json::json;

use crate::state::{self, SharedDraw};

const ROW: f32 = 22.0;
/// Of a column with a switch.
const SWITCH: f32 = 20.0;
const INDENT: f32 = 12.0;
const FOOT: f32 = 26.0;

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

#[derive(Clone, Debug, PartialEq)]
struct Row {
    path: PrimPath,
    depth: usize,
    name: String,
    /// It has a name of its own; else that says what it is.
    named: bool,
    layer: bool,
    /// Whether it has something in it, and that is shown.
    open: Option<bool>,
    visible: bool,
    locked: bool,
    /// What it is in is hidden, or locked.
    off: [bool; 2],
    color: Color32,
    /// What of it is not as it is in Illustrator, or cannot be edited.
    lacks: Option<String>,
}

pub struct Layers {
    state: SharedDraw,
    open: HashSet<PrimPath>,
    rows: Vec<Row>,
    /// Of which drawing and at which revision `rows` are.
    of: Option<(PrimPath, u64)>,
    /// The one whose name is being written, and that.
    naming: Option<(PrimPath, String)>,
    /// A switch the pointer goes over with the button down does as the first one did.
    sweeping: Option<(&'static str, bool)>,
    /// The click still to come was one already when the button went down.
    pressed: bool,
}

impl Layers {
    pub fn new(spawn: &PanelSpawn<'_>) -> Self {
        Layers {
            state: state::of(spawn.resources),
            open: HashSet::new(),
            rows: Vec::new(),
            of: None,
            naming: None,
            sweeping: None,
            pressed: false,
        }
    }

    fn read(&mut self, stage: &Stage, drawing: &PrimPath) {
        let of = (drawing.clone(), stage.revision());
        if self.of.as_ref() == Some(&of) {
            return;
        }
        self.of = Some(of);
        self.rows.clear();
        let layers = query::layers(stage, drawing);
        add(
            stage,
            &layers,
            &self.open,
            0,
            [false; 2],
            COLORS[0],
            &mut self.rows,
        );
    }

    /// One of the switches at the left; `on`: that it is.
    fn switch(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        row: &Row,
        attr: &'static str,
        at: Rect,
    ) {
        let (on, off, icon, says) = match attr {
            "visible" => (row.visible, row.off[0], Icon::Eye, "Visibility"),
            _ => (row.locked, row.off[1], Icon::Lock, "Lock"),
        };
        let response = ui.interact(
            at,
            ui.id().with((attr, row.path.as_str())),
            Sense::click_and_drag(),
        );
        let name = format!("{} · {}", row.name, tr(says));
        let response = response.labeled_toggle(egui::WidgetType::Checkbox, &name, on);
        if on {
            let color = if off {
                color::TEXT_DISABLED
            } else {
                color::ICON
            };
            icons::paint(
                ui.painter(),
                Rect::from_center_size(at.center(), Vec2::splat(14.0)),
                icon,
                color,
            );
        }
        let pressed = ui.input(|i| i.pointer.primary_pressed()) && response.contains_pointer();
        if pressed {
            self.sweeping = Some((attr, !on));
            self.pressed = true;
        } else if response.clicked() && !std::mem::take(&mut self.pressed) {
            // (Not with the pointer: a screen reader, a key.)
            cx.invoke_with("art.update", json!({"objects": [row.path], attr: !on}));
        }
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let over = pointer.is_some_and(|p| at.contains(p));
        let sweeping = self
            .sweeping
            .filter(|(of, to)| *of == attr && *to != on && over);
        if let Some((attr, to)) = sweeping {
            cx.invoke_with("art.update", json!({"objects": [row.path], attr: to}));
        }
    }

    fn row(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        row: &Row,
        at: Rect,
        [chosen, selected]: [bool; 2],
    ) {
        let p = ui.painter().clone();
        if chosen {
            p.rect_filled(at, 0.0, color::ACCENT_DIM);
        }
        let mut x = at.min.x;
        let mut cell = |width: f32| {
            let cell = Rect::from_min_size(pos2(x, at.min.y), vec2(width, ROW));
            x += width;
            cell
        };
        let (eye, lock) = (cell(SWITCH), cell(SWITCH));
        self.switch(ui, cx, row, "visible", eye);
        self.switch(ui, cx, row, "locked", lock);
        let mark = cell(3.0);
        p.rect_filled(mark.shrink2(vec2(0.0, 1.0)), 0.0, row.color);
        cell(row.depth as f32 * INDENT + 3.0);
        let triangle = cell(14.0);
        if let Some(open) = row.open {
            let id = ui.id().with(("open", row.path.as_str()));
            let name = format!(
                "{} · {}",
                row.name,
                tr(if open { "Collapse" } else { "Expand" })
            );
            let response = ui.interact(triangle, id, Sense::click());
            let response = response.labeled_toggle(egui::WidgetType::CollapsingHeader, &name, open);
            let icon = if open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            };
            let on = Rect::from_center_size(triangle.center(), Vec2::splat(12.0));
            icons::paint(&p, on, icon, color::ICON);
            if response.clicked() {
                self.of = None;
                if !self.open.remove(&row.path) {
                    self.open.insert(row.path.clone());
                }
            }
        }
        let mut rest = Rect::from_min_max(pos2(x + 2.0, at.min.y), at.max);
        // As in Illustrator: a square in the layer's color at the right end of what is selected.
        let mark = Rect::from_min_max(pos2(at.max.x - 14.0, at.min.y), at.max);
        rest.max.x = mark.min.x;
        if selected {
            let square = Rect::from_center_size(mark.center(), Vec2::splat(8.0));
            p.rect_filled(square, 0.0, row.color);
        }
        if let Some(lacks) = &row.lacks {
            let mark = Rect::from_min_max(pos2(rest.max.x - 18.0, at.min.y), rest.max);
            rest.max.x = mark.min.x;
            let id = ui.id().with(("lacks", row.path.as_str()));
            let response = ui.interact(mark, id, Sense::hover()).on_hover_text(lacks);
            let color = if response.hovered() {
                color::TEXT_STRONG
            } else {
                color::ICON_DIM
            };
            icons::paint(
                &p,
                Rect::from_center_size(mark.center(), Vec2::splat(13.0)),
                Icon::Info,
                color,
            );
            response.labeled(egui::WidgetType::Label, &format!("{} · {lacks}", row.name));
        }
        if self
            .naming
            .as_ref()
            .is_some_and(|(path, _)| *path == row.path)
        {
            return self.name(ui, cx, row, rest);
        }
        let response = ui.interact(rest, ui.id().with(row.path.as_str()), Sense::click());
        let kind = egui::WidgetType::SelectableLabel;
        let response = response.labeled_toggle(kind, &row.name, chosen);
        let color = match (chosen, row.named, row.visible && !row.off[0]) {
            (true, ..) => color::TEXT_STRONG,
            (_, _, false) => color::TEXT_DISABLED,
            (_, true, _) => color::TEXT,
            _ => color::TEXT_DIM,
        };
        let from = Pos2::new(rest.min.x, rest.center().y);
        let clipped = p.with_clip_rect(rest.intersect(ui.clip_rect()));
        clipped.text(
            from,
            Align2::LEFT_CENTER,
            &row.name,
            FontId::proportional(12.0),
            color,
        );
        if bae_ui::clicks::double_clicked(&response) {
            let name = if row.named {
                row.name.clone()
            } else {
                String::new()
            };
            self.naming = Some((row.path.clone(), name));
        } else if response.clicked() {
            let mut state = self.state.lock();
            if row.layer {
                state.choose_layer(row.path.clone());
            } else {
                let more = ui.input(|i| i.modifiers.shift);
                let mut now = if more {
                    state.selection(cx.stage)
                } else {
                    Vec::new()
                };
                match now.iter().position(|s| *s == row.path) {
                    Some(at) => drop(now.remove(at)),
                    None => now.push(row.path.clone()),
                }
                state.select(now);
            }
        }
    }

    fn name(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, row: &Row, at: Rect) {
        let Some((path, name)) = &mut self.naming else {
            return;
        };
        let id = ui.id().with("name");
        let edit = egui::TextEdit::singleline(name)
            .id(id)
            .desired_width(at.width());
        let response = ui.put(at.shrink2(vec2(0.0, 1.0)), edit);
        let response = response.labeled(egui::WidgetType::TextEdit, tr("Name"));
        let left = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if response.lost_focus() {
            let (path, name) = (path.clone(), name.trim().to_owned());
            // (A layer has a name; an object says what it is without one.)
            let same = name == row.name || name.is_empty() && (row.layer || !row.named);
            if !left && !same {
                cx.invoke_with("art.update", json!({"objects": [path], "name": name}));
            }
            self.naming = None;
        } else if !response.has_focus() {
            response.request_focus();
        }
    }

    fn foot(&mut self, ui: &Ui, cx: &mut PanelContext<'_>, drawing: &PrimPath, at: Rect) {
        let p = ui.painter().clone();
        p.hline(at.x_range(), at.min.y, Stroke::new(1.0, color::SEPARATOR));
        let count = query::layers(cx.stage, drawing).len();
        let text = match count {
            1 => tr("1 Layer").to_owned(),
            n => tr("{n} Layers").replace("{n}", &n.to_string()),
        };
        let from = pos2(at.min.x + 6.0, at.center().y);
        p.text(
            from,
            Align2::LEFT_CENTER,
            text,
            FontId::proportional(11.0),
            color::TEXT_DIM,
        );
        let layer = self.state.lock().layer(cx.stage);
        let mut x = at.max.x - 6.0;
        let mut button = |icon: Icon, says: &str, enabled: bool| -> Response {
            x -= 22.0;
            let at = Rect::from_min_size(pos2(x, at.center().y - 10.0), Vec2::splat(20.0));
            let sense = if enabled {
                Sense::click()
            } else {
                Sense::hover()
            };
            let response = ui.interact(at, ui.id().with(says), sense);
            let color = match (enabled, response.hovered()) {
                (false, _) => color::TEXT_DISABLED,
                (_, true) => color::TEXT_STRONG,
                _ => color::ICON,
            };
            icons::paint(&p, at.shrink(3.0), icon, color);
            let response = response.on_hover_text(tr(says));
            response.labeled(egui::WidgetType::Button, tr(says))
        };
        if button(
            Icon::Trash,
            "Delete Selection",
            layer.is_some() && count > 0,
        )
        .clicked()
            && let Some(layer) = &layer
        {
            cx.invoke_with("art.delete", json!({ "objects": [layer] }));
        }
        if button(Icon::Add, "Create New Layer", true).clicked() {
            // Above the one that is chosen, as Illustrator does.
            let within = layer.as_ref().and_then(PrimPath::parent);
            let within = within.filter(|w| {
                let view = cx.stage.prim(w);
                view.is_some_and(|v| v.is_a(&PrimType::ART_LAYER))
            });
            let within = within.unwrap_or_else(|| drawing.clone());
            let name = crate::names::new_layer(cx.stage, &within);
            let new = json!({"within": within, "above": layer, "name": name});
            cx.invoke_with("art.create_layer", new);
        }
        if button(Icon::Folder, "Create New Sublayer", layer.is_some()).clicked()
            && let Some(layer) = layer
        {
            self.open.insert(layer.clone());
            self.of = None;
            let name = crate::names::new_layer(cx.stage, &layer);
            cx.invoke_with("art.create_layer", json!({"within": layer, "name": name}));
        }
    }
}

fn add(
    stage: &Stage,
    all: &[PrimPath],
    open: &HashSet<PrimPath>,
    depth: usize,
    off: [bool; 2],
    color: Color32,
    out: &mut Vec<Row>,
) {
    for path in all {
        let Some(view) = stage.prim(path) else {
            continue;
        };
        let is =
            |attr: &str, usual: bool| view.value(attr).map_or(usual, |v| *v == Value::Bool(true));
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
        let is_open = open.contains(path);
        let (visible, locked) = (is("visible", true), is("locked", false));
        out.push(Row {
            path: path.clone(),
            depth,
            name: own.map_or_else(|| what(&view).to_owned(), str::to_owned),
            named: own.is_some(),
            layer,
            open: (!inside.is_empty()).then_some(is_open),
            visible,
            locked,
            off,
            color,
            lacks: lacks(&view),
        });
        if is_open {
            let off = [off[0] || !visible, off[1] || locked];
            add(stage, &inside, open, depth + 1, off, color, out);
        }
    }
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
    own.unwrap_or_else(|| what(&view)).to_owned()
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
    if is("text:kind", "path") {
        not_drawn.push("type on a path");
    }
    let only_shown = match view.value("live:kind").and_then(Value::as_str) {
        Some("blend") => Some("blends"),
        Some("envelope") => Some("envelopes"),
        Some("live_paint") => Some("live paint groups"),
        Some("none") | None => None,
        Some(_) => Some("effects, brushes, styles"),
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
        Some("live_paint") => "<Live Paint>",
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
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let whole = ui.available_rect_before_wrap();
        let Some(drawing) = self.state.lock().drawing(cx.stage) else {
            return;
        };
        self.read(cx.stage, &drawing);
        let (down, released) =
            ui.input(|i| (i.pointer.primary_down(), i.pointer.primary_released()));
        if !down {
            self.sweeping = None;
            self.pressed &= released;
        }
        let chosen = self.state.lock().layer(cx.stage);
        let selected: HashSet<PrimPath> =
            self.state.lock().selection(cx.stage).into_iter().collect();
        let foot = Rect::from_min_max(pos2(whole.min.x, whole.max.y - FOOT), whole.max);
        let list = Rect::from_min_max(whole.min, pos2(whole.max.x, foot.min.y));
        ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let rows = std::mem::take(&mut self.rows);
            let area = egui::ScrollArea::vertical().auto_shrink(false);
            area.show_rows(ui, ROW, rows.len(), |ui, seen| {
                for row in &rows[seen] {
                    let size = vec2(ui.available_width(), ROW);
                    let (at, _) = ui.allocate_exact_size(size, Sense::hover());
                    let is = [
                        chosen.as_ref() == Some(&row.path),
                        selected.contains(&row.path),
                    ];
                    self.row(ui, cx, row, at, is);
                    let line = Stroke::new(1.0, color::SEPARATOR);
                    ui.painter().hline(at.x_range(), at.max.y - 0.5, line);
                }
            });
            self.rows = rows;
        });
        self.foot(ui, cx, &drawing, foot);
    }
}

pub const ZH: &[(&str, &str)] = &[
    ("Visibility", "可视性"),
    ("Lock", "锁定"),
    ("Name", "名称"),
    ("1 Layer", "1 个图层"),
    ("{n} Layers", "{n} 个图层"),
    ("Create New Layer", "创建新图层"),
    ("Create New Sublayer", "创建新子图层"),
    ("Delete Selection", "删除所选图层"),
    ("<Layer>", "<图层>"),
    ("<Group>", "<编组>"),
    ("<Type>", "<文字>"),
    ("<Image>", "<图像>"),
    ("<Symbol>", "<符号>"),
    ("<Mesh>", "<网格>"),
    ("<Blend>", "<混合>"),
    ("<Envelope>", "<封套>"),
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
    ("type on a path", "路径文字"),
    ("blends", "混合"),
    ("envelopes", "封套"),
    ("live paint groups", "实时上色"),
    ("effects, brushes, styles", "效果、画笔、图形样式"),
];
