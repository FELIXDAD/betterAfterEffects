//! The Layers panel: how the layers that are selected blend, and all layers of the document.

use std::collections::{HashMap, HashSet};

use bae_model::{PrimPath, Stage};
use bae_photo::query::{self, Layer, LayerKind, PhotoInfo};
use bae_ui::i18n::tr;
use bae_ui::icons::{self, Icon};
use bae_ui::theme::color;
use bae_ui::{PanelContext, PanelSpawn};
use bae_ui_panels::layer_tree::{Foot, LayerSide, LayerTree, Row, Switch, Target};
use bae_ui_panels::table::{Is, Part, Side, Step, Value};
use egui::{Color32, Modifiers, Rect, Sense, Stroke, StrokeKind, Ui, pos2};
use serde_json::json;

use crate::state::{self, SharedPhoto};
use crate::thumbs::Thumbs;

pub const LAYERS: &str = "ps.layers";
const FOOT: f32 = 26.0;

/// The colors of labels, by their number; the first is none.
const COLORS: [Color32; 8] = [
    Color32::TRANSPARENT,
    Color32::from_rgb(0xb5, 0x38, 0x38),
    Color32::from_rgb(0xc7, 0x7a, 0x2c),
    Color32::from_rgb(0xb5, 0x9f, 0x2e),
    Color32::from_rgb(0x5a, 0x8f, 0x3c),
    Color32::from_rgb(0x3c, 0x78, 0xb4),
    Color32::from_rgb(0x7a, 0x58, 0xa8),
    Color32::from_rgb(0x80, 0x80, 0x80),
];

pub struct Layers {
    tree: LayerTree,
    list: List,
}

/// What the tree shows.
struct List {
    state: SharedPhoto,
    layers: HashMap<PrimPath, Layer>,
    photo: Option<PrimPath>,
    selected: Vec<PrimPath>,
    info: Option<PhotoInfo>,
    thumbs: Thumbs,
}

impl Layers {
    pub fn new(spawn: &PanelSpawn<'_>) -> Self {
        Layers {
            tree: LayerTree::default(),
            list: List {
                state: state::of(spawn.resources),
                layers: HashMap::new(),
                photo: None,
                selected: Vec::new(),
                info: None,
                thumbs: Thumbs::default(),
            },
        }
    }

    /// The active layer, whose values the controls show.
    fn active(&self, stage: &Stage) -> Option<Layer> {
        let mut state = self.list.state.lock();
        let active = state.active(stage)?;
        query::layer(stage, &active)
    }

    fn foot(&self, ui: &Ui, cx: &mut PanelContext<'_>, photo: &PrimPath, at: Rect) {
        let selected = self.list.selected.clone();
        let active = selected.last().and_then(|l| query::layer(cx.stage, l));
        let some = active.is_some();
        let within = active
            .as_ref()
            .and_then(|l| l.path.parent())
            .filter(|p| query::layer(cx.stage, p).is_some())
            .unwrap_or_else(|| photo.clone());
        let mut foot = Foot::new(ui, at, "");
        if foot.button(Icon::Trash, "Delete layer", some).clicked() {
            cx.invoke_with("photo.delete_layers", json!({"layers": selected}));
        }
        if foot.button(Icon::Add, "Create a new layer", true).clicked() {
            let above = active.as_ref().map(|l| &l.path);
            let name = crate::names::new_layer(cx.stage, photo);
            let new = json!({"within": within, "above": above, "name": name});
            cx.invoke_with("photo.create_layer", new);
        }
        if foot
            .button(Icon::Folder, "Create a new group", true)
            .clicked()
        {
            let above = active.as_ref().map(|l| &l.path);
            let name = crate::names::new_group(cx.stage, photo);
            let new = json!({"within": within, "above": above, "name": name, "kind": "group"});
            cx.invoke_with("photo.create_layer", new);
        }
        let not_yet = tr("Not done yet");
        foot.button(
            Icon::Adjustment,
            "Create new fill or adjustment layer",
            false,
        )
        .on_hover_text(not_yet);
        let masks = active.as_ref().is_some_and(|l| l.mask.is_none());
        let mask = foot.painted("Add layer mask", masks, &|p, at, color| {
            p.rect_stroke(at, 0.0, Stroke::new(1.2, color), StrokeKind::Inside);
            p.circle_filled(at.center(), at.height() * 0.24, color);
        });
        if mask.clicked()
            && let Some(layer) = &active
        {
            let hide = ui.input(|i| i.modifiers.alt);
            cx.invoke_with(
                "photo.create_mask",
                json!({"layer": layer.path, "hide": hide}),
            );
        }
        foot.button(Icon::Fx, "Add a layer style", false)
            .on_hover_text(not_yet);
        foot.button(Icon::Link, "Link layers", false)
            .on_hover_text(not_yet);
    }
}

/// The controls over the list, by the names of `photo.update_layers`' parameters.
const BLENDING: &[&str] = &[
    "blend_mode",
    "opacity",
    "fill_opacity",
    "lock_transparency",
    "lock_pixels",
    "lock_position",
    "lock_artboard",
    "locked",
];

fn is_on(stage: &Stage, path: &PrimPath, attr: &str) -> bool {
    let view = stage.prim(path);
    view.is_some_and(|v| v.value(attr) == Some(&bae_model::Value::Bool(true)))
}

impl Side for Layers {
    fn is(&self, cx: &PanelContext<'_>, control: &Part) -> Is {
        if !BLENDING.contains(&control.id) {
            return Is::NotDone;
        }
        let Some(layer) = self.active(cx.stage) else {
            return Is::Idle(None);
        };
        let value = match control.id {
            "blend_mode" => Value::Text(layer.blend.clone()),
            "opacity" => Value::Number(layer.opacity * 100.0),
            "fill_opacity" => Value::Number(layer.fill_opacity * 100.0),
            lock => {
                let attr = lock.replacen('_', ":", 1);
                Value::On(is_on(cx.stage, &layer.path, &attr))
            }
        };
        match layer.background {
            true => Is::Idle(Some(value)),
            false => Is::Now(value),
        }
    }

    fn set(&mut self, cx: &mut PanelContext<'_>, control: &Part, value: Value, step: Step) {
        if step == Step::Back {
            return cx.invoke(bae_ui::action::ids::REVERT_PREVIEW);
        }
        let layers = self.list.state.lock().layers(cx.stage);
        let mut params = json!({"layers": layers, control.id: value.json()});
        if step == Step::Going {
            params[bae_model::PREVIEW] = true.into();
        }
        cx.invoke_with("photo.update_layers", params);
    }

    // Covers in part: `ps:panel/static.layers`: no filters, no styles, no linking, the menu does nothing yet
    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, control: &Part) -> bool {
        if control.id != "list" {
            return false;
        }
        let whole = ui.available_rect_before_wrap();
        let (photo, selected) = {
            let mut state = self.list.state.lock();
            (state.photo(cx.stage), state.layers(cx.stage))
        };
        self.list.selected = selected;
        self.list.photo.clone_from(&photo);
        let Some(photo) = photo else { return true };
        self.list.info = query::photo_info(cx.stage, &photo);
        let foot = Rect::from_min_max(pos2(whole.min.x, whole.max.y - FOOT), whole.max);
        let list = Rect::from_min_max(whole.min, pos2(whole.max.x, foot.min.y));
        ui.painter().hline(
            list.x_range(),
            list.min.y,
            Stroke::new(1.0, color::SEPARATOR),
        );
        self.tree.show(ui, cx, &mut self.list, &photo, list);
        self.foot(ui, cx, &photo, foot);
        ui.allocate_rect(whole, Sense::hover());
        true
    }
}

impl List {
    fn add(
        &mut self,
        stage: &Stage,
        within: &PrimPath,
        open: &HashSet<PrimPath>,
        depth: usize,
        off: [bool; 2],
        out: &mut Vec<Row>,
    ) {
        for layer in query::layers(stage, within) {
            let path = layer.path.clone();
            let group = layer.kind.is_group();
            let is_open = open.contains(&path);
            let locked = is_on(stage, &path, "locked");
            let label = match stage.prim(&path).and_then(|v| v.value("label").cloned()) {
                Some(bae_model::Value::Int(n)) => COLORS.get(n as usize).copied(),
                _ => None,
            };
            out.push(Row {
                depth,
                name: match layer.name.is_empty() {
                    true => tr(kind_name(layer.kind)).to_owned(),
                    false => crate::names::of_layer(&layer).to_owned(),
                },
                named: !layer.name.is_empty(),
                open: group.then_some(is_open),
                visible: layer.visible,
                locked: locked || layer.background,
                off,
                color: label.unwrap_or(COLORS[0]),
                clipped: layer.clipped.is_some(),
                lacks: lacks(layer.kind, query::has_pixels(stage, &path)),
                pictures: 1 + usize::from(layer.mask.is_some()),
                path: path.clone(),
            });
            let off = [off[0] || !layer.visible, off[1] || locked];
            self.layers.insert(path.clone(), layer);
            if group && is_open {
                self.add(stage, &path, open, depth + 1, off, out);
            }
        }
    }
}

impl List {
    /// The canvas with what is in a layer or a mask, as large as fits.
    fn thumb(
        &mut self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        of: Option<&PrimPath>,
        is_mask: bool,
        at: Rect,
    ) {
        let (Some(info), Some(of)) = (&self.info, of) else {
            return;
        };
        let [wide, high] = info.size.map(|v| v as f32);
        let scale = (at.width() / wide).min(at.height() / high);
        let at = Rect::from_center_size(at.center(), egui::vec2(wide, high) * scale);
        let p = ui.painter();
        if !is_mask {
            squares(p, at);
        }
        if let Some(texture) = self.thumbs.of(ui, cx, info, of, is_mask) {
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.image(texture.id(), at, whole, Color32::WHITE);
        }
        let edge = Stroke::new(1.0, color::SEPARATOR);
        p.rect_stroke(at, 0.0, edge, StrokeKind::Outside);
    }
}

/// What is not there is seen as squares.
fn squares(p: &egui::Painter, at: Rect) {
    const SIDE: f32 = 4.0;
    p.rect_filled(at, 0.0, Color32::WHITE);
    let mut mesh = egui::Mesh::default();
    let count = (at.size() / SIDE).ceil();
    for y in 0..count.y as usize {
        for x in (y % 2..count.x as usize).step_by(2) {
            let from = at.min + egui::vec2(x as f32, y as f32) * SIDE;
            let square = Rect::from_min_size(from, egui::Vec2::splat(SIDE)).intersect(at);
            mesh.add_colored_rect(square, Color32::from_rgb(0xcc, 0xcc, 0xcc));
        }
    }
    p.add(mesh);
}

/// What is said of a layer that is not drawn yet, or only as the file had it.
fn lacks(kind: LayerKind, has_pixels: bool) -> Option<String> {
    let what = match kind {
        LayerKind::Pixels | LayerKind::Group | LayerKind::Artboard | LayerKind::Frame => {
            return None;
        }
        LayerKind::Text => "type",
        LayerKind::Shape => "shapes",
        LayerKind::Smart => "smart objects",
        LayerKind::Fill => "fill layers",
        LayerKind::Adjustment => "adjustments",
    };
    let says = match has_pixels {
        true => "As it was in the file, not editable yet: {list}",
        false => "Not shown yet: {list}",
    };
    Some(tr(says).replace("{list}", tr(what)))
}

pub fn kind_name(kind: LayerKind) -> &'static str {
    match kind {
        LayerKind::Pixels => "Layer",
        LayerKind::Group => "Group",
        LayerKind::Artboard => "Artboard",
        LayerKind::Adjustment => "Adjustment",
        LayerKind::Fill => "Fill Layer",
        LayerKind::Shape => "Shape",
        LayerKind::Text => "Text",
        LayerKind::Smart => "Smart Object",
        LayerKind::Frame => "Frame",
    }
}

impl LayerSide for List {
    fn rows(&mut self, stage: &Stage, open: &HashSet<PrimPath>) -> Vec<Row> {
        self.layers.clear();
        let mut out = Vec::new();
        if let Some(photo) = self.photo.clone() {
            self.add(stage, &photo, open, 0, [false; 2], &mut out);
        }
        self.thumbs.keep(|path| stage.prim(path).is_some());
        out
    }

    fn is_chosen(&self, row: &Row) -> bool {
        self.selected.contains(&row.path)
    }

    fn choose(&mut self, _: &mut PanelContext<'_>, rows: &[Row], at: usize, keys: Modifiers) {
        let path = rows[at].path.clone();
        let mut selected = self.selected.clone();
        if keys.command {
            match selected.iter().position(|l| *l == path) {
                Some(i) if selected.len() > 1 => _ = selected.remove(i),
                Some(_) => {}
                None => selected.push(path),
            }
        } else if keys.shift {
            let last = selected.last().cloned();
            let last = last.and_then(|l| rows.iter().position(|r| r.path == l));
            let last = last.unwrap_or(at);
            let range = last.min(at)..=last.max(at);
            selected = rows[range].iter().map(|r| r.path.clone()).collect();
            // (The one that was clicked is the active one.)
            selected.retain(|l| *l != path);
            selected.push(path);
        } else {
            selected = vec![path];
        }
        self.state.lock().select(selected);
    }

    fn switch(&mut self, cx: &mut PanelContext<'_>, row: &Row, which: Switch, on: bool) {
        let attr = match which {
            Switch::Visible => "visible",
            Switch::Locked => "locked",
        };
        // A click on the lock of the Background makes it a layer.
        let background = self.layers.get(&row.path).is_some_and(|l| l.background);
        match background && which == Switch::Locked {
            true => cx.invoke_with(
                "photo.layer_from_background",
                json!({"layer": row.path, "name": crate::names::zero()}),
            ),
            false => cx.invoke_with(
                "photo.update_layers",
                json!({"layers": [row.path], attr: on}),
            ),
        }
    }

    fn has_name(&self, row: &Row) -> bool {
        self.layers.get(&row.path).is_some_and(|l| !l.background)
    }

    fn rename(&mut self, cx: &mut PanelContext<'_>, row: &Row, name: String) {
        cx.invoke_with(
            "photo.update_layers",
            json!({"layers": [row.path], "name": name}),
        );
    }

    fn drags(&self, row: &Row) -> Vec<PrimPath> {
        let background = |path: &PrimPath| self.layers.get(path).is_some_and(|l| l.background);
        let all = match self.selected.contains(&row.path) {
            true => self.selected.clone(),
            false => vec![row.path.clone()],
        };
        all.into_iter().filter(|p| !background(p)).collect()
    }

    fn takes(&self, row: &Row) -> bool {
        self.layers
            .get(&row.path)
            .is_some_and(|l| l.kind.is_group())
    }

    fn drop_at(&mut self, cx: &mut PanelContext<'_>, dragged: Vec<PrimPath>, to: Target) {
        let (to, by) = match to {
            Target::Above(by) => ("above", by),
            Target::Below(by) => ("below", by),
            Target::Into(by) => ("into", by),
        };
        if !dragged.contains(&by) {
            cx.invoke_with("photo.reorder", json!({"layers": dragged, "to": {to: by}}));
        }
    }

    fn picture(&mut self, ui: &Ui, cx: &mut PanelContext<'_>, row: &Row, n: usize, at: Rect) {
        let p = ui.painter();
        let layer = self.layers.get(&row.path);
        let kind = layer.map(|l| l.kind);
        if n == 1 {
            let mask = layer.and_then(|l| l.mask.clone());
            if bae_ui::suite::enabled(ui.ctx())
                && let Some(path) = mask.as_ref()
                && cx
                    .stage
                    .prim(path)
                    .and_then(|v| v.value("linked"))
                    .and_then(bae_model::Value::as_bool)
                    .unwrap_or(true)
            {
                let r = Rect::from_center_size(
                    at.left_center() - egui::vec2(6., 0.),
                    egui::vec2(11., 14.),
                );
                icons::paint(p, r, Icon::Link, color::ICON);
            }
            self.thumb(ui, cx, mask.as_ref(), true, at);
            return;
        }
        let icon = match kind {
            Some(LayerKind::Group | LayerKind::Frame) => Some(Icon::Folder),
            Some(LayerKind::Artboard) => Some(Icon::Composition),
            Some(LayerKind::Text) => Some(Icon::Type),
            Some(LayerKind::Adjustment) => Some(Icon::Adjustment),
            Some(LayerKind::Shape) => Some(Icon::Rectangle),
            _ => None,
        };
        match icon {
            Some(icon) => icons::paint(p, at.shrink(at.width() * 0.2), icon, color::ICON),
            None => self.thumb(ui, cx, Some(&row.path), false, at),
        }
    }

    fn row_height(&self) -> f32 {
        34.0
    }
}

pub const ZH: &[(&str, &str)] = &[
    ("Delete layer", "删除图层"),
    ("Create a new layer", "创建新图层"),
    ("Create a new group", "创建新组"),
    (
        "Create new fill or adjustment layer",
        "创建新的填充或调整图层",
    ),
    ("Add layer mask", "添加图层蒙版"),
    ("Add a layer style", "添加图层样式"),
    ("Link layers", "链接图层"),
    ("Not done yet", "还没做"),
    ("Collapse", "收起"),
    ("Expand", "展开"),
    ("Group", "组"),
    ("Artboard", "画板"),
    ("Adjustment", "调整"),
    ("Fill Layer", "填充图层"),
    ("Shape", "形状"),
    ("Smart Object", "智能对象"),
    ("Frame", "图框"),
    ("Not shown yet: {list}", "还不显示：{list}"),
    (
        "As it was in the file, not editable yet: {list}",
        "照文件里的样子显示，还不能改：{list}",
    ),
    ("type", "文字"),
    ("shapes", "形状"),
    ("smart objects", "智能对象"),
    ("fill layers", "填充图层"),
    ("adjustments", "调整"),
];
