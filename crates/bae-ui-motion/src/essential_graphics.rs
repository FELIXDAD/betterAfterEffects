//! Window ▸ Essential Graphics (AE 26): the primary comp's published
//! properties ([`bae_model::essential`]) with their controls, groups and
//! comments. Properties come in by dragging them from the Timeline,
//! Animation ▸ Add Property to Essential Graphics or the property's
//! right-click menu; rows rename on double-click, reorder by dragging, and
//! Delete removes them. The controls change the comp's own properties, like
//! Effect Controls (a drag is one undo step); pre-comp layers showing the comp
//! give them their own values in the Timeline (Essential Properties).

use bae_model::essential;
use bae_model::{PrimPath, PrimType, Stage, Value};
use bae_motion::query;
use bae_ui::action::{ActionHandler, Invocation};
use bae_ui::dock::TabInfo;
use bae_ui::theme::color;
use bae_ui::{Panel, PanelContext, tr};
use egui::{Key, Rect, Sense, Ui, pos2, vec2};
use serde_json::json;

use crate::common::{self, EvalCache};
use crate::drag_feedback::{self, Ghost};
use crate::session::{Reveal, SharedSession};
use crate::why;

/// The panel id.
pub(crate) const ID: &str = "essential_graphics";
/// Composition ▸ Open in Essential Graphics.
pub(crate) const OPEN: &str = "motion.comp.open_in_essential_graphics";
/// Animation ▸ Add Property to Essential Graphics.
pub(crate) const ADD: &str = "motion.anim.add_property_to_essential_graphics";

const ROW_H: f32 = 22.0;
const INDENT: f32 = 16.0;
const NAME_W: f32 = 150.0;

/// A Timeline property dragged towards the panel.
#[derive(Clone, Debug)]
pub(crate) struct PropDrag {
    pub path: PrimPath,
    pub attr: String,
    /// Its name in the Timeline.
    pub label: String,
}

/// A list entry being dragged to another place.
#[derive(Clone, Debug)]
struct EntryDrag(PrimPath);

/// The primary comp: the one chosen, else the active comp.
fn primary(stage: &Stage, session: &SharedSession) -> Option<PrimPath> {
    let s = session.lock();
    s.essential_comp
        .clone()
        .filter(|c| stage.has_prim(c))
        .or_else(|| s.active_comp.clone())
        .filter(|c| stage.prim(c).is_some_and(|v| v.is_a(&PrimType::COMP)))
}

fn name_of(stage: &Stage, path: &PrimPath) -> String {
    stage
        .prim(path)
        .and_then(|v| query::static_value(&v, "name"))
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| path.name().to_owned())
}

/// Publishes `attr` of `path` in `comp`'s list (before `at` when given) and
/// shows that comp in the panel.
fn publish(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    comp: &PrimPath,
    path: &PrimPath,
    attr: &str,
    label: &str,
    at: Option<(PrimPath, usize)>,
) {
    let layer = path.layer().map(|l| query::display_name_of(cx.stage, &l));
    let name = match layer {
        Some(l) if attr == essential::MEDIA => l,
        Some(l) if !label.is_empty() => format!("{l} {label}"),
        _ => label.to_owned(),
    };
    let mut params = json!({"comp": comp, "path": path, "attr": attr});
    if !name.is_empty() {
        params["name"] = json!(name);
    }
    if let Some((parent, index)) = at {
        params["parent"] = json!(parent);
        params["index"] = json!(index);
    }
    cx.invoke_with("essential.add", params);
    session.lock().essential_comp = Some(comp.clone());
}

/// Whether `attr` of `path` can go into `comp`'s list now.
pub(crate) fn can_add(stage: &Stage, comp: &PrimPath, path: &PrimPath, attr: &str) -> bool {
    !attr.starts_with(essential::OVERRIDE_PREFIX)
        && path.as_str().starts_with(&format!("{comp}/layers/"))
        && bae_motion::essential::can_publish(stage, path, attr)
        && !essential::properties(stage, comp)
            .iter()
            .any(|p| p.target == *path && p.attr == attr)
}

/// The Timeline property menu's Add Property to Essential Graphics: the
/// property goes into its own comp's list.
pub(crate) fn add_from_timeline(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    path: &PrimPath,
    attr: &str,
    label: &str,
) {
    if let Some(comp) = bae_motion::essential::comp_of(cx.stage, path)
        && can_add(cx.stage, &comp, path, attr)
    {
        publish(cx, session, &comp, path, attr, label, None);
        cx.open_panel(ID);
    }
}

/// The layers of `layers` whose media can go into their comp's list.
fn addable_media(stage: &Stage, layers: &[PrimPath]) -> Vec<PrimPath> {
    layers
        .iter()
        .filter(|l| {
            bae_motion::essential::comp_of(stage, l)
                .is_some_and(|comp| can_add(stage, &comp, l, essential::MEDIA))
        })
        .cloned()
        .collect()
}

/// The selected layers [`add_media`] publishes.
pub(crate) fn media_to_add(stage: &Stage, session: &SharedSession) -> Vec<PrimPath> {
    let selected = session.lock().selected_layers.clone();
    addable_media(stage, &selected)
}

/// The layer menu's Add to Essential Graphics: the selected layers' media
/// goes into their comp's list, under the layers' names.
pub(crate) fn add_media(cx: &mut PanelContext<'_>, session: &SharedSession) {
    let layers = media_to_add(cx.stage, session);
    publish_media(cx, session, &layers);
}

/// Publishes the media of `layers` and shows the panel.
pub(crate) fn publish_media(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    layers: &[PrimPath],
) {
    cx.one_step(|cx| {
        for layer in addable_media(cx.stage, layers) {
            if let Some(comp) = bae_motion::essential::comp_of(cx.stage, &layer) {
                publish(cx, session, &comp, &layer, essential::MEDIA, "", None);
            }
        }
    });
    cx.open_panel(ID);
}

/// The list as last drawn: its place, its comp and the frame.
fn list_id() -> egui::Id {
    egui::Id::new("bae-ui-motion.essential.list")
}

/// Whether the pointer, dragging Timeline `layers`, is over the list of
/// their comp and it takes some of them (outlines it).
pub(crate) fn takes_layers(ctx: &egui::Context, stage: &Stage, layers: &[PrimPath]) -> bool {
    let Some((area, comp, frame)) = ctx.data(|d| d.get_temp::<(Rect, PrimPath, u64)>(list_id()))
    else {
        return false;
    };
    let over = ctx.cumulative_pass_nr() <= frame + 1
        && ctx.pointer_latest_pos().is_some_and(|p| area.contains(p));
    if !over
        || !addable_media(stage, layers)
            .iter()
            .any(|l| bae_motion::essential::comp_of(stage, l).as_ref() == Some(&comp))
    {
        return false;
    }
    ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, list_id()))
        .rect_stroke(
            area,
            0.0,
            egui::Stroke::new(2.0, color::ACCENT),
            egui::StrokeKind::Inside,
        );
    true
}

#[derive(Default)]
pub(crate) struct EssentialGraphicsPanel {
    eval: EvalCache,
    selected: Option<PrimPath>,
    renaming: Option<(PrimPath, String)>,
}

/// Where a drop lands: the list or a group, and the index in it.
struct Slot {
    parent: PrimPath,
    index: usize,
    /// The line to draw.
    y: f32,
}

impl Panel for EssentialGraphicsPanel {
    fn tab(&self, _cx: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(tr("Essential Graphics"))
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let session = common::session(cx.resources);
        let stage = cx.stage;
        let comps = query::comps(stage);
        let comp = primary(stage, &session);
        ui.add_space(4.0);
        // Primary: the comp whose list is shown.
        ui.horizontal(|ui| {
            ui.label(tr("Primary:"));
            let shown = comp
                .as_ref()
                .map(|c| query::display_name_of(stage, c))
                .unwrap_or_else(|| tr("Select a Composition").to_owned());
            egui::ComboBox::from_id_salt("bae-ui-motion.essential.primary")
                .selected_text(shown)
                .width(180.0)
                .show_ui(ui, |ui| {
                    for c in &comps {
                        let on = comp.as_ref() == Some(c);
                        if ui
                            .selectable_label(on, query::display_name_of(stage, c))
                            .clicked()
                        {
                            session.lock().essential_comp = Some(c.clone());
                        }
                    }
                });
        });
        let Some(comp) = comp else {
            common::empty_hint(
                ui,
                tr("Essential Graphics"),
                tr("Drag properties from the Timeline panel here."),
            );
            return;
        };
        // The template's name (the comp's name until one is given).
        ui.horizontal(|ui| {
            ui.label(tr("Name:"));
            let id = ui.id().with(("essential-name", comp.as_str()));
            let stored = stage
                .prim(&comp)
                .and_then(|v| query::static_value(&v, "essential_name"))
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_else(|| query::display_name_of(stage, &comp));
            let mut text = ui
                .data(|d| d.get_temp::<String>(id))
                .unwrap_or_else(|| stored.clone());
            let resp = ui.add(egui::TextEdit::singleline(&mut text).desired_width(180.0));
            bae_ui::dialog::select_on_entry(&resp, &text);
            if resp.changed() {
                ui.data_mut(|d| d.insert_temp(id, text.clone()));
            }
            if resp.lost_focus() {
                ui.data_mut(|d| d.remove::<String>(id));
                if text != stored {
                    cx.invoke_with(
                        "attr.set",
                        json!({"path": comp, "attr": "essential_name", "value": Value::String(text)}),
                    );
                }
            }
        });
        ui.separator();
        let now = session.lock().time(&comp);
        let folder = essential::folder(&comp).expect("valid path");
        let mut slots: Vec<(Rect, Slot)> = Vec::new();
        let list = egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height((ui.available_height() - 34.0).max(40.0))
            .show(ui, |ui| {
                let entries = stage.children(&folder);
                if entries.is_empty() {
                    common::empty_hint(ui, "", tr("Drag properties from the Timeline panel here."));
                }
                self.rows(ui, cx, &session, &folder, &entries, 0, now, &mut slots);
                // Below the last row: the end of the list.
                let rest = ui.available_rect_before_wrap();
                slots.push((
                    rest,
                    Slot {
                        parent: folder.clone(),
                        index: stage.children(&folder).len(),
                        y: rest.top(),
                    },
                ));
                ui.allocate_rect(rest, Sense::hover());
            });
        let shown = (list.inner_rect, comp.clone(), ui.ctx().cumulative_pass_nr());
        ui.data_mut(|d| d.insert_temp(list_id(), shown));
        self.drops(ui, cx, &session, &comp, &slots, list.inner_rect);
        ui.separator();
        // Add Formatting: a group or a comment.
        ui.horizontal(|ui| {
            bae_ui::widgets::menu_button(ui, tr("Add Formatting"), |ui| {
                if ui.button(tr("Add Group")).clicked() {
                    cx.invoke_with(
                        "essential.add_group",
                        json!({"comp": comp, "name": tr("Group")}),
                    );
                    ui.close();
                }
                if ui.button(tr("Add Comment")).clicked() {
                    cx.invoke_with(
                        "essential.add_comment",
                        json!({"comp": comp, "text": tr("Comment")}),
                    );
                    ui.close();
                }
            });
        });
        // Delete removes the selected entry.
        if let Some(sel) = self.selected.clone()
            && self.renaming.is_none()
            && (bae_ui::panel_key_pressed(ui, Key::Delete)
                || bae_ui::panel_key_pressed(ui, Key::Backspace))
            && stage.has_prim(&sel)
        {
            cx.invoke_with("essential.remove", json!({"paths": [sel]}));
            self.selected = None;
        }
    }
}

impl EssentialGraphicsPanel {
    #[allow(clippy::too_many_arguments)]
    fn rows(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        parent: &PrimPath,
        entries: &[PrimPath],
        depth: usize,
        now: bae_model::Time,
        slots: &mut Vec<(Rect, Slot)>,
    ) {
        for (index, entry) in entries.iter().enumerate() {
            let stage = cx.stage;
            let Some(view) = stage.prim(entry) else {
                continue;
            };
            let (rect, resp) =
                ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click_and_drag());
            slots.push((
                rect,
                Slot {
                    parent: parent.clone(),
                    index,
                    y: rect.top(),
                },
            ));
            let selected = self.selected.as_ref() == Some(entry);
            if selected {
                ui.painter().rect_filled(rect, 0.0, color::ROW_SELECTED);
            }
            let x = rect.left() + 6.0 + INDENT * depth as f32;
            let name = name_of(stage, entry);
            let group = view.is_a(&PrimType::ESSENTIAL_GROUP);
            let comment = view.is_a(&PrimType::ESSENTIAL_COMMENT);
            let name_rect = Rect::from_min_max(
                pos2(x, rect.top()),
                pos2((x + NAME_W).min(rect.right()), rect.bottom()),
            );
            // Name (a rename field while renaming).
            let renaming = self.renaming.as_ref().is_some_and(|(p, _)| p == entry);
            if renaming {
                let (_, buf) = self.renaming.as_mut().expect("renaming");
                let field = if comment {
                    Rect::from_min_max(name_rect.min, pos2(rect.right() - 4.0, rect.bottom()))
                } else {
                    name_rect
                };
                if let Some(done) = common::rename_field(
                    ui,
                    field.shrink(1.0),
                    buf,
                    ui.id().with(("rename", entry.as_str())),
                ) {
                    if let Some(new) = done.filter(|n| !n.is_empty() && *n != name) {
                        cx.invoke_with("essential.rename", json!({"path": entry, "name": new}));
                    }
                    self.renaming = None;
                }
            } else {
                let text = if group {
                    egui::RichText::new(&name)
                        .strong()
                        .color(color::TEXT_STRONG)
                } else if comment {
                    egui::RichText::new(&name).italics().color(color::TEXT_DIM)
                } else {
                    egui::RichText::new(&name).color(color::TEXT)
                };
                ui.put(
                    name_rect,
                    egui::Label::new(text).truncate().selectable(false),
                );
            }
            // A property's control: the comp's own property, edited live.
            if let (true, Some(Value::PrimRef(target)), Some(Value::String(attr))) = (
                view.is_a(&PrimType::ESSENTIAL_PROPERTY),
                view.value("target"),
                view.value("target_attr"),
            ) {
                let value = session
                    .lock()
                    .scrub
                    .as_ref()
                    .and_then(|s| s.value_for(target, attr))
                    .cloned()
                    .or_else(|| {
                        common::current_value(self.eval.get(stage), stage, target, attr, now)
                    });
                let control = Rect::from_min_max(
                    pos2(name_rect.right() + 8.0, rect.top()),
                    pos2(rect.right() - 4.0, rect.bottom()),
                );
                match value {
                    // A layer's media: its name.
                    Some(Value::PrimRef(item)) => {
                        let text = egui::Label::new(query::display_name_of(stage, &item));
                        let mut child = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(control)
                                .layout(egui::Layout::left_to_right(egui::Align::Center)),
                        );
                        child.add(text.truncate().selectable(false));
                    }
                    Some(v) if control.width() > 20.0 => {
                        let dims = match &v {
                            Value::Vec2(_) => 2,
                            Value::Vec3(_) => {
                                let layer = target.layer();
                                let flat = layer.is_some_and(|l| !common::is_3d(stage, &l))
                                    && matches!(
                                        attr.as_str(),
                                        "transform:position" | "transform:anchor_point"
                                    );
                                if flat { 2 } else { 3 }
                            }
                            _ => 1,
                        };
                        let under = common::under_expression(stage, target, attr, now, &v);
                        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(control));
                        let id = child.id().with(("essential-value", entry.as_str()));
                        let range = common::value_range(stage, target, attr);
                        let edit = common::value_editor(
                            &mut child,
                            id,
                            attr,
                            &v,
                            dims,
                            &name,
                            under.as_ref(),
                            range,
                        );
                        common::apply_edit(cx, session, target, attr, now, edit);
                    }
                    Some(_) => {}
                    None => {
                        // The property is gone (its layer was deleted).
                        ui.painter().text(
                            control.left_center(),
                            egui::Align2::LEFT_CENTER,
                            tr("Missing Property"),
                            bae_ui::theme::body(),
                            color::TEXT_DIM,
                        );
                    }
                }
            }
            if resp.clicked() {
                self.selected = Some(entry.clone());
            }
            if bae_ui::clicks::double_clicked(&resp) {
                self.renaming = Some((entry.clone(), name.clone()));
            }
            drag_feedback::source(&resp, || Ghost::of(&resp, 1), || EntryDrag(entry.clone()));
            common::context_menu(&resp, &mut |ui| {
                if ui.button(tr("Rename")).clicked() {
                    self.renaming = Some((entry.clone(), name.clone()));
                    ui.close();
                }
                if let (Some(Value::PrimRef(target)), Some(Value::String(attr))) =
                    (view.value("target"), view.value("target_attr"))
                    && ui.button(tr("Reveal in Timeline")).clicked()
                {
                    reveal(cx, session, target, attr);
                    ui.close();
                }
                if ui.button(tr("Delete")).clicked() {
                    cx.invoke_with("essential.remove", json!({"paths": [entry]}));
                    ui.close();
                }
            });
            if group {
                let children = stage.children(entry);
                self.rows(ui, cx, session, entry, &children, depth + 1, now, slots);
                // The end of the group.
                let end = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 4.0));
                slots.push((
                    end,
                    Slot {
                        parent: entry.clone(),
                        index: children.len(),
                        y: end.top(),
                    },
                ));
                ui.allocate_rect(end, Sense::hover());
            }
        }
    }

    /// Drops on the list: a Timeline property is added there, an entry moves
    /// there.
    fn drops(
        &self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        comp: &PrimPath,
        slots: &[(Rect, Slot)],
        area: Rect,
    ) {
        let ctx = ui.ctx().clone();
        let prop = egui::DragAndDrop::payload::<PropDrag>(&ctx);
        let entry = egui::DragAndDrop::payload::<EntryDrag>(&ctx);
        if prop.is_none() && entry.is_none() {
            return;
        }
        let Some(pointer) = ctx.pointer_latest_pos().filter(|p| area.contains(*p)) else {
            return;
        };
        let Some((_, slot)) = slots.iter().find(|(r, _)| r.contains(pointer)) else {
            return;
        };
        if let Some(p) = &prop
            && !can_add(cx.stage, comp, &p.path, &p.attr)
        {
            return;
        }
        drag_feedback::accept(&ctx);
        ui.painter().hline(
            area.left()..=area.right(),
            slot.y,
            egui::Stroke::new(2.0, color::ACCENT),
        );
        if !ctx.input(|i| i.pointer.primary_released()) {
            return;
        }
        if let Some(p) = prop {
            publish(
                cx,
                session,
                comp,
                &p.path,
                &p.attr,
                &p.label,
                Some((slot.parent.clone(), slot.index)),
            );
            egui::DragAndDrop::clear_payload(&ctx);
        } else if let Some(EntryDrag(path)) = entry.as_deref() {
            // Moving down within the same parent: the index counts it.
            let mut index = slot.index;
            if path.parent().as_ref() == Some(&slot.parent)
                && let Some(from) = cx
                    .stage
                    .children(&slot.parent)
                    .iter()
                    .position(|c| c == path)
                && from < index
            {
                index -= 1;
            }
            if !slot.parent.as_str().starts_with(path.as_str()) {
                cx.invoke_with(
                    "essential.move",
                    json!({"path": path, "parent": slot.parent, "index": index}),
                );
            }
            egui::DragAndDrop::clear_payload(&ctx);
        }
    }
}

/// Reveal in Timeline: the property's comp, its layer selected and the
/// property shown under it.
pub(crate) fn reveal(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    target: &PrimPath,
    attr: &str,
) {
    let Some(layer) = target.layer() else {
        return;
    };
    let Some(comp) = layer.parent().and_then(|l| l.parent()) else {
        return;
    };
    let mut s = session.lock();
    s.open_comp(&comp);
    s.selected_layers = vec![layer.clone()];
    s.selected_props = vec![(target.clone(), attr.to_owned())];
    s.reveal.insert(
        layer,
        Reveal::Props(vec![(target.clone(), attr.to_owned())]),
    );
    drop(s);
    cx.open_panel("timeline");
}

/// Composition ▸ Open in Essential Graphics and Animation ▸ Add Property to
/// Essential Graphics.
pub(crate) struct Actions;

impl ActionHandler for Actions {
    fn actions(&self) -> Vec<String> {
        vec![OPEN.into(), ADD.into()]
    }

    fn workspace(&self) -> Option<&str> {
        Some(crate::menus::WORKSPACE)
    }

    fn handle(&self, inv: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        let session = common::session(cx.resources);
        let Some(comp) = session.lock().active_comp.clone() else {
            why::say(cx, &inv.id, why::NO_COMP);
            return true;
        };
        match inv.id.as_str() {
            OPEN => {
                session.lock().essential_comp = Some(comp);
                cx.open_panel(ID);
            }
            ADD => {
                let props = session.lock().selected_props.clone();
                let none = props.is_empty();
                let stage = cx.stage;
                let addable: Vec<(PrimPath, String)> = props
                    .into_iter()
                    .filter(|(p, a)| can_add(stage, &comp, p, a))
                    .collect();
                if addable.is_empty() {
                    let why = if none {
                        why::NO_PROPERTY
                    } else {
                        why::NOT_ESSENTIAL
                    };
                    why::say(cx, ADD, why);
                }
                for (path, attr) in &addable {
                    let ty = stage.prim(path).and_then(|v| v.prim_type().cloned());
                    let label = common::attr_label(ty.as_ref(), attr, false);
                    publish(cx, &session, &comp, path, attr, &label, None);
                }
                cx.open_panel(ID);
            }
            _ => return false,
        }
        true
    }
}

pub(crate) fn register(app: &mut bae_app::AppBuilder) {
    bae_ui::i18n::register_table!(ZH);
    crate::register_panel(
        app,
        ID,
        bae_ui::PanelKind::new("Essential Graphics", |_| {
            Box::new(EssentialGraphicsPanel::default())
        })
        .edits_project(),
    );
    let _ = app.register_arc::<dyn ActionHandler>(
        "bae-ui-motion.essential-graphics",
        std::sync::Arc::new(Actions),
    );
}

/// Chinese strings (AE 26's terms).
pub(crate) const ZH: &[(&str, &str)] = &[
    ("Essential Graphics", "基本图形"),
    ("Essential Properties", "基本属性"),
    ("Primary:", "主要内容："),
    ("Select a Composition", "选择合成"),
    ("Name:", "名称:"),
    (
        "Drag properties from the Timeline panel here.",
        "将属性从时间轴面板拖到此处。",
    ),
    ("Add Formatting", "添加格式设置"),
    ("Group", "组"),
    ("Comment", "注释"),
    ("Reveal in Timeline", "在时间轴中显示"),
    ("Missing Property", "缺少属性"),
    ("The composition's own media", "合成自己的素材"),
];
