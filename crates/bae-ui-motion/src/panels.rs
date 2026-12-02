//! Smaller panels: Properties (AE 2024+ contextual properties of the selected layer),
//! Effect Controls (F3) and Preview (playback controls).

use bae_model::{PrimPath, Stage, Time, Value};
use bae_motion::query;
use bae_ui::Accessible as _;
use bae_ui::icons::{self, Icon};
use bae_ui::theme::{self, color};
use bae_ui::widgets;
use bae_ui::{Invocation, Panel, PanelContext, TabInfo, tr};
use egui::{Align2, Rect, Sense, Ui, pos2, vec2};
use serde_json::json;

pub(crate) mod audio;

use crate::actions::{self, ids};
use crate::common::{self, EvalCache};
use crate::props::{self, Node};
use crate::session::SharedSession;

/// One editable property line: stopwatch, label, value.
#[allow(clippy::too_many_arguments)]
fn prop_line(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    eval: &mut EvalCache,
    path: &PrimPath,
    attr: &str,
    label: &str,
    now: Time,
    dims: usize,
) {
    let stage = cx.stage;
    let spec = query::attr_spec(stage, path, attr)
        .cloned()
        .unwrap_or_default();
    let key_now = query::to_key_time(stage, path, now);
    let row = ui.horizontal(|ui| {
        ui.set_min_height(20.0);
        let mut on = spec.is_animated();
        let animatable = stage
            .prim(path)
            .map(|v| bae_model::schema::is_animatable(v.prim_type(), attr))
            .unwrap_or(false);
        if animatable {
            if widgets::stopwatch_for(ui, &mut on, tr(label)).clicked() {
                cx.invoke_with(
                    "attr.set_animated",
                    json!({"path": path, "attr": attr, "animated": !spec.is_animated(), "time": key_now}),
                );
            }
        } else {
            ui.add_space(16.0);
        }
        let (r, _) = ui.allocate_exact_size(vec2(96.0, 18.0), Sense::hover());
        widgets::clipped_text(ui.painter(), pos2(r.left(), r.center().y), label, theme::body(), color::TEXT, r.width());
        let value = session
            .lock()
            .scrub
            .as_ref()
            .and_then(|s| s.value_for(path, attr))
            .cloned()
            .or_else(|| common::current_value(eval.get(cx.stage), stage, path, attr, now));
        if let Some(v) = value {
            let id = ui.id().with(("prop", path.as_str(), attr));
            let expression = spec.expression.as_ref().is_some_and(|e| e.enabled);
            let edit = common::value_editor(ui, id, attr, &v, dims, tr(label), expression);
            common::apply_edit(cx, session, path, attr, now, edit);
        }
    });
    // An expression pick whip dragged from the Timeline.
    if let Some(whip) = row.response.dnd_release_payload::<crate::expr::Whip>() {
        crate::expr::link(cx, eval.get(cx.stage), &whip, path, Some(attr), now);
    }
}

// AE 26's Properties panel, measured from the panel's left edge.
const PROP_ROW_H: f32 = 20.0;
/// Section titles ("Layer Transform").
const PROP_TITLE: f32 = 12.0;
/// The stopwatch button (its icon centered 29.5 pt in).
const PROP_STOPWATCH: f32 = 21.5;
const PROP_NAME: f32 = 59.0;
/// Scale's constrain-proportions link.
const PROP_LINK: f32 = 129.0;
/// The first value field; "Reset" lines up with its text.
const PROP_VALUE: f32 = 150.0;
/// Field width and the step to the next field.
const PROP_FIELD: (f32, f32) = (39.0, 51.0);

/// A Properties section title ("Layer Transform"), AE's semibold, with an
/// optional blue action at the value column. Returns whether it was clicked.
fn prop_section(ui: &mut Ui, title: &str, action: Option<&str>) -> bool {
    prop_section_sized(ui, title, action, PROP_ROW_H)
}

/// [`prop_section`] in a row `height` tall, its text where a 20 pt row
/// would center it (the first title sits 5 pt higher, AE).
fn prop_section_sized(ui: &mut Ui, title: &str, action: Option<&str>, height: f32) -> bool {
    let left = ui.max_rect().left();
    let size = vec2(ui.available_width(), height);
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Min), |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.set_min_size(size);
        let row_top = ui.cursor().top();
        common::goto(ui, left + PROP_TITLE);
        // AE's semibold runs a little wider.
        let mut job = egui::text::LayoutJob::default();
        job.append(
            title,
            0.0,
            egui::TextFormat {
                font_id: theme::body(),
                color: color::TEXT,
                extra_letter_spacing: 0.25,
                ..Default::default()
            },
        );
        let galley = ui.painter().layout_job(job);
        let lift = PROP_ROW_H - height;
        let text_top = row_top + (PROP_ROW_H - galley.size().y) / 2.0 - lift;
        let (r, resp) = ui.allocate_exact_size(vec2(galley.size().x, height), Sense::hover());
        resp.labeled(egui::WidgetType::Label, title);
        let r = Rect::from_min_size(pos2(r.left(), text_top), galley.size());
        // The UI font has one weight: a faint half-point second strike
        // reads as AE's semibold.
        let p = ui.painter();
        p.galley(r.min, galley.clone(), color::TEXT);
        p.galley_with_override_text_color(
            r.min + vec2(0.5, 0.0),
            galley,
            color::TEXT.gamma_multiply(0.55),
        );
        action.is_some_and(|a| {
            common::goto(ui, left + PROP_VALUE + 2.5);
            let link = ui
                .painter()
                .layout_no_wrap(a.to_owned(), theme::body(), color::ACCENT);
            let at = pos2(ui.cursor().left(), text_top);
            let resp = ui
                .interact(
                    Rect::from_min_size(at, link.size()),
                    ui.id().with(("prop-action", a)),
                    Sense::click(),
                )
                .labeled(egui::WidgetType::Link, a);
            let c = if resp.hovered() {
                color::ACCENT_HOVER
            } else {
                color::ACCENT
            };
            ui.painter().galley_with_override_text_color(at, link, c);
            resp.clicked()
        })
    })
    .inner
}

/// One Properties row (AE 26): stopwatch, name, the values in underlined
/// fields at AE's columns.
#[allow(clippy::too_many_arguments)]
fn prop_row(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    eval: &mut EvalCache,
    path: &PrimPath,
    attr: &str,
    label: &str,
    now: Time,
    dims: usize,
) {
    let stage = cx.stage;
    let spec = query::attr_spec(stage, path, attr)
        .cloned()
        .unwrap_or_default();
    let key_now = query::to_key_time(stage, path, now);
    let left = ui.max_rect().left();
    let size = vec2(ui.available_width(), PROP_ROW_H);
    let row = ui.allocate_ui_with_layout(
        size,
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.spacing_mut().interact_size.y = 17.0;
            ui.set_min_size(size);
            let animatable = stage
                .prim(path)
                .map(|v| bae_model::schema::is_animatable(v.prim_type(), attr))
                .unwrap_or(false);
            if animatable {
                common::goto(ui, left + PROP_STOPWATCH);
                let mut on = spec.is_animated();
                if widgets::stopwatch_for(ui, &mut on, tr(label)).clicked() {
                    cx.invoke_with(
                        "attr.set_animated",
                        json!({"path": path, "attr": attr, "animated": !spec.is_animated(), "time": key_now}),
                    );
                }
            }
            common::goto(ui, left + PROP_NAME);
            let linked = attr.ends_with("scale");
            let name_end = if linked { PROP_LINK } else { PROP_VALUE } - 4.0;
            let (r, _) = ui.allocate_exact_size(
                vec2((left + name_end - ui.cursor().left()).max(0.0), PROP_ROW_H),
                Sense::hover(),
            );
            widgets::clipped_text(
                ui.painter(),
                pos2(r.left(), r.center().y),
                label,
                theme::body(),
                color::TEXT,
                r.width(),
            );
            if linked {
                // AE's Constrain Proportions link (BAE's scale stays linked).
                common::goto(ui, left + PROP_LINK);
                let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                icons::paint(ui.painter(), r, Icon::Link, color::ACCENT);
            }
            common::goto(ui, left + PROP_VALUE);
            let value = session
                .lock()
                .scrub
                .as_ref()
                .and_then(|s| s.value_for(path, attr))
                .cloned()
                .or_else(|| common::current_value(eval.get(cx.stage), stage, path, attr, now));
            if let Some(v) = value {
                let id = ui.id().with(("prop", path.as_str(), attr));
                let expression = spec.expression.as_ref().is_some_and(|e| e.enabled);
                let style = common::NumStyle {
                    field: Some(PROP_FIELD),
                    trim: true,
                };
                let edit = common::value_editor_styled(
                    ui,
                    id,
                    attr,
                    &v,
                    dims,
                    tr(label),
                    expression,
                    style,
                );
                common::apply_edit(cx, session, path, attr, now, edit);
            }
        },
    );
    // An expression pick whip dragged from the Timeline.
    if let Some(whip) = row.response.dnd_release_payload::<crate::expr::Whip>() {
        crate::expr::link(cx, eval.get(cx.stage), &whip, path, Some(attr), now);
    }
}

fn section(ui: &mut Ui, title: &str) {
    ui.add_space(6.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
    ui.painter().text(
        pos2(r.left() + 2.0, r.center().y),
        Align2::LEFT_CENTER,
        title,
        theme::body(),
        color::TEXT_STRONG,
    );
    ui.painter().hline(
        r.x_range(),
        r.bottom() - 0.5,
        egui::Stroke::new(1.0, color::DIVIDER),
    );
}

fn selected_layer(stage: &Stage, session: &SharedSession) -> Option<PrimPath> {
    let s = session.lock();
    s.selected_layers
        .first()
        .cloned()
        .filter(|l| stage.has_prim(l))
}

impl EffectControlsPanel {
    fn layer(&self, stage: &Stage, session: &SharedSession) -> Option<PrimPath> {
        self.locked
            .as_ref()
            .filter(|p| stage.has_prim(p))
            .cloned()
            .or_else(|| selected_layer(stage, session))
    }
    /// AE 26's line under the tab: "<comp> • <layer>" over a dark rule (the
    /// lock is on the tab).
    fn layer_header(ui: &mut Ui, stage: &Stage, layer: &PrimPath) {
        let comp = query::owning_comp(stage, layer)
            .map(|c| query::display_name_of(stage, &c))
            .unwrap_or_default();
        let text = format!("{comp} • {}", query::display_name_of(stage, layer));
        // AE: the line's rule is 43 pt under the panel's top (15 pt here,
        // under BAE's 28 pt tab bar), its text a little above center.
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
        resp.labeled(egui::WidgetType::Label, &text);
        let p = ui.painter();
        widgets::clipped_text(
            p,
            pos2(r.left() + 4.0, r.top() + 5.5),
            &text,
            theme::body(),
            color::TEXT,
            r.width() - 8.0,
        );
        p.rect_filled(
            Rect::from_min_max(pos2(r.left(), r.bottom() - 1.0), r.max),
            0.0,
            color::SEPARATOR,
        );
    }
}

// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct PropertiesPanel {
    eval: EvalCache,
}

impl Panel for PropertiesPanel {
    /// "Properties: <layer>" for the layer selected now, even while the panel
    /// is not drawn (a collapsed or background tab, #465).
    /// AE 26: "Properties: No Selection", "Properties: 2 layers selected".
    fn tab(&self, cx: &PanelContext<'_>) -> TabInfo {
        let session = common::session(cx.resources);
        let count = session.lock().selected_layers.len();
        let what = match selected_layer(cx.stage, &session) {
            Some(_) if count > 1 => tr("{n} layers selected").replace("{n}", &count.to_string()),
            Some(layer) => query::display_name_of(cx.stage, &layer),
            None => tr("No Selection").to_owned(),
        };
        TabInfo::new(format!("{}: {what}", tr("Properties"))).fit_height()
    }

    fn on_action(&mut self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        let session = common::session(cx.resources);
        actions::handle(action, cx, &session)
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let session = common::session(cx.resources);
        session.lock().sync(cx.stage);
        let stage = cx.stage;
        // AE shows nothing below the title without a selection.
        let Some(layer) = selected_layer(stage, &session) else {
            // AE 26 leaves 19 pt below the title (measured).
            ui.add_space(19.0);
            return;
        };
        let now = session.lock().active_time();
        let dims = if common::is_3d(stage, &layer) { 3 } else { 2 };
        // As tall as its contents in the stack (the dock scrolls it when the
        // column is too short).
        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            // AE: the first title right under the panel's title, 4 pt
            // higher than a row would put it.
            if prop_section_sized(ui, tr("Layer Transform"), Some(tr("Reset")), PROP_ROW_H - 4.0) {
                for attr in props::transform_attrs(stage, &layer) {
                    cx.invoke_with("attr.clear", json!({"path": layer, "attr": attr}));
                }
            }
            let three_d = common::is_3d(stage, &layer);
            for attr in props::transform_attrs(stage, &layer) {
                let label = common::attr_label(None, attr, three_d);
                prop_row(ui, cx, &session, &mut self.eval, &layer, attr, &label, now, dims);
            }
            // Text.
            if query::layer_kind(stage, &layer).as_deref() == Some("text") {
                prop_section(ui, tr("Text"), None);
                ui.spacing_mut().item_spacing.y = 4.0;
                let doc = common::current_value(self.eval.get(cx.stage), stage, &layer, "text:source", now);
                if let Some(Value::TextDocument(doc)) = doc {
                    let key = ui.id().with(("text_src", layer.as_str()));
                    let mut text = ui.data(|d| d.get_temp::<String>(key)).unwrap_or_else(|| doc.text.clone());
                    let value = text.clone();
                    let r = ui
                        .add(egui::TextEdit::multiline(&mut text).desired_rows(2).desired_width(f32::INFINITY))
                        .labeled_value(egui::WidgetType::TextEdit, tr("Source Text"), &value);
                    if r.changed() {
                        ui.data_mut(|d| d.insert_temp(key, text.clone()));
                    }
                    let range=session.lock().text_range(Some(&layer));
                    let selected=common::SelectedStyles{doc:&doc,range:range.clone().unwrap_or(0..usize::MAX)};
                    let mut change=json!({});
                    if r.lost_focus() {
                        ui.data_mut(|d| d.remove::<String>(key));
                        if text != doc.text {
                            cx.invoke_with("text.set_text",json!({"layer":layer,"text":text,"time":query::to_key_time(stage,&layer,now)}));
                        }
                    }
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(tr("Font Size")).color(color::TEXT));
                        let edit_range = range.clone().unwrap_or(0..usize::MAX);
                        let size = selected.character(|s| s.font_size);
                        let live = session.lock().scrub.as_ref().and_then(|scrub| {
                            match scrub.value_for(&layer, "text:source")? {
                                Value::TextDocument(doc) => Some(doc.style_at(edit_range.start).font_size),
                                _ => None,
                            }
                        });
                        let mut value = live.or(size).unwrap_or_default();
                        // As the Character panel (AE): “72 px”, “86.4 px”.
                        let display = |x: f64| crate::ae_panels::character::trimmed(x, 1);
                        let parse = |t: &str| widgets::eval(t);
                        let unit = format!(" {}", tr("px"));
                        let response = ui.add(
                            widgets::HotNumber::new(&mut value)
                                .mixed(live.is_none() && size.is_none())
                                .range(0.1..=1296.)
                                .decimals(1)
                                .text(&display, &parse)
                                .suffix(&unit)
                                .label(tr("Font Size")),
                        );
                        if response.changed() || response.drag_stopped() {
                            // Only the size changes, on every selected text layer,
                            // each keeping its own text and styles (one undo step).
                            let mut layers = vec![layer.clone()];
                            layers.extend(
                                session
                                    .lock()
                                    .selected_layers
                                    .iter()
                                    .filter(|l| {
                                        **l != layer
                                            && query::layer_kind(stage, l).as_deref() == Some("text")
                                    })
                                    .cloned(),
                            );
                            let style = bae_motion::text::TextStyleChange {
                                font_size: Some(value),
                                ..Default::default()
                            };
                            let committed = (!response.dragged())
                                .then(|| (stage.revision(), std::time::Instant::now()));
                            let mut targets = layers.iter().filter_map(|l| {
                                let t = query::to_key_time(stage, l, now);
                                let Some(Value::TextDocument(mut d)) =
                                    query::sample_attr(stage, l, "text:source", t)
                                else {
                                    return None;
                                };
                                let chars = if *l == layer {
                                    edit_range.clone()
                                } else {
                                    0..usize::MAX
                                };
                                style.apply(&mut d, chars);
                                Some((l.clone(), Value::TextDocument(d)))
                            });
                            if let Some((path, value)) = targets.next() {
                                let mut s = session.lock();
                                let auto_key = s.auto_key;
                                s.scrub = Some(crate::session::Scrub {
                                    auto_key,
                                    path,
                                    attr: "text:source".into(),
                                    value,
                                    peers: targets.collect(),
                                    time: now,
                                    committed,
                                });
                            }
                            if committed.is_some() {
                                cx.invoke_with(
                                    "text.set_style",
                                    json!({"layers": layers, "time": now, "range": range,
                                        "style": {"font_size": value}}),
                                );
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(tr("Fill Color")).color(color::TEXT));
                        let fill=selected.character(|s|s.fill_color);
                        let mut c=fill.unwrap_or([0.;4]);
                        let edit=ui.scope(|ui|bae_ui::color_picker::color_button(ui,key.with("fill"),&mut c,egui::vec2(30.,16.),tr("Fill Color"),tr("Fill Color")));
                        if fill.is_none() {
                            ui.painter().rect_filled(edit.response.rect.shrink(1.),0.,color::PANEL);
                        }
                        if let bae_ui::color_picker::ColorEdit::Commit(c)=edit.inner { change["fill_color"]=json!(c); }
                    });
                    // Paragraph alignment.
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(tr("Paragraph")).color(color::TEXT));
                        for (icon, value, name) in [
                            (Icon::TextAlignLeft, "left", "Left Align Text"),
                            (Icon::TextAlignCenter, "center", "Center Text"),
                            (Icon::TextAlignRight, "right", "Right Align Text"),
                        ] {
                            let on = selected.paragraph(|p|p.justification.clone()).as_deref()==Some(value);
                            let r = icons::button(ui, icon, 20.0, on)
                                .labeled_toggle(egui::WidgetType::Button, tr(name), on)
                                .on_hover_text(tr(name));
                            if r.clicked() && !on {
                                change["justification"]=json!(value);
                            }
                        }
                    });
                    if change.as_object().is_some_and(|o|!o.is_empty()) {
                        cx.invoke_with("text.set_style",json!({"layers":[layer],"time":now,"range":range,"style":change}));
                    }
                }
            }
            if query::layer_kind(stage, &layer).as_deref() == Some("shape") {
                ui.horizontal(|ui| {
                    section_title(ui, tr("Quick Actions"));
                    let options = crate::tools::shared(cx.resources).lock().options.clone();
                    crate::tools::toolbar::add_menu(ui, cx, &options);
                });
            }
            // Show each shape's geometry, fill and stroke alongside the layer transform.
            let tree = props::layer_tree(stage, &layer);
            if let Some(Node::Group { children, .. }) = tree.iter().find(|n| matches!(n, Node::Group { id, .. } if id.ends_with("#contents"))) {
                prop_section(ui, tr("Layer Contents"), None);
                let mut flat = Vec::new();
                collect_props(children, &mut flat);
                for (path, attr, label) in flat.into_iter().filter(|(_, a, _)| !a.starts_with("transform:")) {
                    let owner = query::display_name_of(stage, &path);
                    if attr == "path" {
                        ui.horizontal(|ui| {
                            ui.label(&owner);
                            if widgets::link(ui, tr("Path...")).clicked()
                                && let Some(comp) = query::owning_comp(stage, &layer) {
                                crate::dialogs::mask_value(cx, &comp, &[path], now, crate::dialogs::MaskKind::ShapePath);
                            }
                        });
                    } else {
                        prop_row(ui, cx, &session, &mut self.eval, &path, &attr, &format!("{owner} · {label}"), now, 2);
                    }
                }
            }
            // AE 26 lists no effects here: they are in Effect Controls.
            // AE leaves 15 pt under the last row.
            ui.add_space(15.0);
        });
    }
}

fn section_title(ui: &mut Ui, title: &str) {
    ui.label(
        egui::RichText::new(title)
            .color(color::TEXT_STRONG)
            .font(theme::body()),
    );
}

fn collect_props(nodes: &[Node], out: &mut Vec<(PrimPath, String, String)>) {
    for n in nodes {
        match n {
            Node::Group { children, .. } => collect_props(children, out),
            Node::Prop { path, attr, label } => {
                out.push((path.clone(), attr.clone(), label.clone()))
            }
        }
    }
}

// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct EffectControlsPanel {
    eval: EvalCache,
    pub(crate) controls: crate::effects::controls::ControlsState,
    /// The layer the panel is locked to (the tab's lock, AE): it stays on it
    /// whatever is selected.
    locked: Option<PrimPath>,
    /// The layer shown last (what the tab's lock locks to).
    shown: Option<PrimPath>,
}

impl Panel for EffectControlsPanel {
    fn tab(&self, cx: &PanelContext<'_>) -> TabInfo {
        match self.layer(cx.stage, &common::session(cx.resources)) {
            Some(layer) => common::related_tab(
                cx,
                "Effect Controls",
                &layer,
                &query::display_name_of(cx.stage, &layer),
            ),
            // AE: "Effect Controls (none)".
            None => {
                return TabInfo::new(format!("{} {}", tr("Effect Controls"), tr("(none)")));
            }
        }
        // AE: the lock sits on the tab.
        .locked(self.locked.is_some())
    }

    fn set_locked(&mut self, locked: bool) {
        self.locked = if locked { self.shown.clone() } else { None };
    }

    fn on_action(&mut self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        let session = common::session(cx.resources);
        use crate::render_queue::keys;
        // Down / Up (Shift adds): the next / previous effect; Right / Left:
        // twirl the selected effects open / closed (AE).
        if matches!(
            action.id.as_str(),
            keys::SELECT_NEXT | keys::SELECT_PREVIOUS | keys::TWIRL_OPEN | keys::TWIRL_CLOSED
        ) {
            let Some(layer) = self.layer(cx.stage, &session) else {
                return true;
            };
            let effects = bae_motion::effect::effects_of(cx.stage, &layer);
            let selected = session.lock().selected_effects.clone();
            match action.id.as_str() {
                keys::TWIRL_OPEN | keys::TWIRL_CLOSED => {
                    for e in effects.iter().filter(|e| selected.contains(e)) {
                        self.controls.set_open(e, action.id == keys::TWIRL_OPEN);
                    }
                }
                _ => {
                    let at = effects.iter().rposition(|e| selected.contains(e));
                    let next = match (at, action.id == keys::SELECT_NEXT) {
                        (Some(i), true) => (i + 1).min(effects.len().saturating_sub(1)),
                        (Some(i), false) => i.saturating_sub(1),
                        (None, true) => 0,
                        (None, false) => effects.len().saturating_sub(1),
                    };
                    if let Some(target) = effects.get(next).cloned() {
                        let mut picked = if action.params["add"].as_bool() == Some(true) {
                            selected
                        } else {
                            Vec::new()
                        };
                        if !picked.contains(&target) {
                            picked.push(target);
                        }
                        session.lock().select_effects(picked);
                    }
                }
            }
            return true;
        }
        if action.id == ids::DUPLICATE
            && let Some(layer) = self.layer(cx.stage, &session)
        {
            let before = bae_motion::effect::effects_of(cx.stage, &layer);
            let mut s = session.lock();
            let selected: Vec<_> = before
                .iter()
                .filter(|p| s.selected_effects.contains(p))
                .collect();
            if !selected.is_empty() {
                cx.invoke_with("effect.duplicate", json!({"effects":selected}));
                s.expect(crate::session::Pending::NewEffects {
                    layers: vec![layer],
                    before,
                });
                return true;
            }
        }
        actions::handle(action, cx, &session)
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        ui.checkbox(
            &mut self.controls.show_presets,
            tr("Show Animation Presets"),
        );
        ui.separator();
        if ui.button(tr("Manage Effects...")).clicked() {
            crate::effects::manager::open(cx);
            ui.close();
        }
    }

    fn save_state(&self) -> Option<serde_json::Value> {
        Some(serde_json::json!({"show_presets":self.controls.show_presets}))
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let session = common::session(cx.resources);
        session.lock().sync(cx.stage);
        let stage = cx.stage;
        if self.locked.as_ref().is_some_and(|l| !stage.has_prim(l)) {
            self.locked = None;
        }
        self.shown = self.layer(stage, &session);
        let Some(layer) = self.shown.clone() else {
            common::empty_hint(
                ui,
                tr("No layer selected"),
                tr("Select a layer to see its effects."),
            );
            return;
        };
        // An effect or preset dragged in from Effects & Presets: the panel
        // lights up; a drop applies it to the layer shown (AE).
        let area = ui.max_rect();
        if let Some(fx) = egui::DragAndDrop::payload::<crate::effects::EffectDrag>(ui.ctx())
            && ui.rect_contains_pointer(area)
        {
            crate::drag_feedback::accept(ui.ctx());
            ui.painter().rect_stroke(
                area.shrink(1.0),
                2.0,
                egui::Stroke::new(2.0, color::ACCENT),
                egui::StrokeKind::Inside,
            );
            if ui.input(|i| i.pointer.primary_released()) {
                fx.apply(cx, std::slice::from_ref(&layer));
            }
        }
        // AE's rows touch: 17 pt each, a dark rule between them.
        ui.spacing_mut().item_spacing.y = 0.0;
        Self::layer_header(ui, stage, &layer);
        let now = session.lock().active_time();
        let effects = props::effect_nodes(stage, &layer);
        if effects.is_empty() {
            return;
        }
        // Controls from the effect definitions (07's built-ins, plugins).
        if crate::effects::registries(cx.resources).is_some() {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    crate::effects::controls::show(
                        ui,
                        cx,
                        &session,
                        &mut self.eval,
                        &mut self.controls,
                        &layer,
                        now,
                    );
                });
            return;
        }
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for e in effects {
                    if let Node::Group {
                        label, children, ..
                    } = e
                    {
                        section(ui, &label);
                        for c in children {
                            if let Node::Prop { path, attr, label } = c {
                                prop_line(
                                    ui,
                                    cx,
                                    &session,
                                    &mut self.eval,
                                    &path,
                                    &attr,
                                    &label,
                                    now,
                                    2,
                                );
                            }
                        }
                    }
                }
            });
    }
}

// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct PreviewPanel {
    session: SharedSession,
}

/// Content size the Preview panel needs: AE's Default workspace gives it
/// 52 pt with the tab row, the transport row only.
const PREVIEW_MIN_W: f32 = 200.0;
const PREVIEW_MIN_H: f32 = 24.0;
/// Leave the transport-only layout intact until one option row fits below it.
const PREVIEW_OPTIONS_H: f32 = 36.0;

impl Panel for PreviewPanel {
    fn save_state(&self) -> Option<serde_json::Value> {
        serde_json::to_value(&self.session.lock().preview).ok()
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let session = common::session(cx.resources);
        if ui
            .checkbox(
                &mut session.lock().preview.favor_active_camera,
                tr("Previews Favor Active Camera"),
            )
            .clicked()
        {
            ui.close();
        }
    }

    fn tab(&self, _cx: &PanelContext<'_>) -> TabInfo {
        // The transport row and the timecode line below it, never cut off.
        TabInfo::new(tr("Preview")).min_size(egui::vec2(PREVIEW_MIN_W, PREVIEW_MIN_H))
    }

    fn on_action(&mut self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        let session = common::session(cx.resources);
        actions::handle(action, cx, &session)
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let session = common::session(cx.resources);
        session.lock().sync(cx.stage);
        let info = common::active_comp(cx.stage, &session);
        // The shell ticks the clock; this keeps the audio mix current.
        if let Some(info) = &info {
            session.lock().update_preview(cx, info);
        }
        let playing = session.lock().is_playing();
        // AE 26: the five buttons 24 pt apart, centered 100 pt from the
        // panel's left edge, their centers 9 pt below the tab row.
        let top = ui.max_rect().top();
        let left = ui.max_rect().left();
        let buttons: [(Icon, &str, Invocation); 5] = [
            (
                Icon::FirstFrame,
                "First Frame",
                Invocation::new(ids::GO_START),
            ),
            (
                Icon::PrevFrame,
                "Previous Frame",
                Invocation::with_params(ids::STEP, json!({"frames": -1})),
            ),
            (
                if playing { Icon::Pause } else { Icon::Play },
                "Play/Stop",
                Invocation::with_params(ids::PLAY, json!({"preview":"panel"})),
            ),
            (
                Icon::NextFrame,
                "Next Frame",
                Invocation::with_params(ids::STEP, json!({"frames": 1})),
            ),
            (Icon::LastFrame, "Last Frame", Invocation::new(ids::GO_END)),
        ];
        for (k, (icon, tip, inv)) in buttons.into_iter().enumerate() {
            let center = egui::pos2(left + 52.0 + 24.0 * k as f32, top + 9.0);
            let rect = Rect::from_center_size(center, egui::vec2(22.0, 18.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            if icons::button(&mut child, icon, 18.0, false)
                .labeled(egui::WidgetType::Button, tr(tip))
                .on_hover_text(tr(tip))
                .clicked()
            {
                actions::handle(&inv, cx, &session);
            }
        }
        ui.advance_cursor_after_rect(Rect::from_min_size(
            egui::pos2(left, top),
            egui::vec2(PREVIEW_MIN_W, PREVIEW_MIN_H),
        ));
        // The options below the transport row show when the panel has room for
        // them (AE's Default workspace shows the transport row only).
        if ui.available_height() >= PREVIEW_OPTIONS_H {
            egui::ScrollArea::vertical()
                .id_salt("preview-options")
                .show(ui, |ui| preview_options(ui, &session, info.as_ref()));
        }
    }
}

/// Each shortcut has its own playback settings.
fn preview_options(ui: &mut Ui, session: &SharedSession, info: Option<&query::CompInfo>) {
    use crate::session::{PreviewRange, PreviewShortcut};
    const RATES: [f64; 12] = [
        8.0, 10.0, 12.0, 15.0, 23.976, 24.0, 25.0, 29.97, 30.0, 50.0, 59.94, 60.0,
    ];
    let lw = 82.0;
    let mut shortcut = session.lock().preview.selected;
    ui.add_space(4.0);
    bae_ui::dialog::row(ui, lw, tr("Shortcut"), |ui| {
        let mut i = shortcut as usize;
        let names = PreviewShortcut::ALL.map(|s| tr(s.name()));
        if widgets::dropdown(ui, "preview-shortcut", &mut i, &names, 145.0).changed() {
            shortcut = PreviewShortcut::ALL[i];
            session.lock().preview.selected = shortcut;
        }
    });
    let mut o = session.lock().preview.profiles[shortcut as usize].clone();
    let before = o.clone();
    widgets::checkbox(ui, &mut o.repeat, tr("Loop"));
    bae_ui::dialog::row(ui, lw, tr("Include:"), |ui| {
        for (icon, name, on) in [
            (Icon::Eye, "Include Video", &mut o.video),
            (Icon::Speaker, "Include Audio", &mut o.audio),
        ] {
            if icons::button(ui, icon, 18.0, *on)
                .labeled_toggle(egui::WidgetType::Checkbox, tr(name), *on)
                .on_hover_text(tr(name))
                .clicked()
            {
                *on = !*on;
            }
        }
    });
    widgets::checkbox(ui, &mut o.cache_before, tr("Cache Before Playback"));
    widgets::checkbox(ui, &mut o.cache_from_current, tr("Cache From Current Time"));
    bae_ui::dialog::row(ui, lw, tr("Range"), |ui| {
        let names = [
            tr("Work Area"),
            tr("Work Area Extended By Current Time"),
            tr("Entire Duration"),
        ];
        let ranges = [
            PreviewRange::WorkArea,
            PreviewRange::WorkAreaExtended,
            PreviewRange::EntireDuration,
        ];
        let mut i = ranges.iter().position(|r| *r == o.range).unwrap_or(1);
        if widgets::dropdown(ui, "preview-range", &mut i, &names, 180.0).changed() {
            o.range = ranges[i];
        }
    });
    bae_ui::dialog::row(ui, lw, tr("Play From"), |ui| {
        let names = [tr("Start of Range"), tr("Current Time")];
        let mut i = usize::from(o.from_current);
        if widgets::dropdown(ui, "preview-from", &mut i, &names, 180.0).changed() {
            o.from_current = i == 1;
        }
    });
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        ui.vertical(|ui| {
            ui.label(tr("Frame Rate"));
            let auto = info.map_or(30.0, |i| i.frame_rate.as_f64());
            let mut names = vec![format!("({auto:.2})")];
            names.extend(RATES.iter().map(|r| format!("{r}")));
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            let mut i = o
                .fps
                .and_then(|f| RATES.iter().position(|r| (r - f).abs() < 1e-3))
                .map_or(0, |p| p + 1);
            if widgets::dropdown(ui, "preview-fps", &mut i, &refs, 70.0).changed() {
                o.fps = (i > 0).then(|| RATES[i - 1]);
            }
        });
        ui.vertical(|ui| {
            ui.label(tr("Skip"));
            let mut skip = f64::from(o.skip);
            if ui
                .add(
                    widgets::HotNumber::new(&mut skip)
                        .label(tr("Skip"))
                        .range(0.0..=99.0)
                        .decimals(0),
                )
                .changed()
            {
                o.skip = skip as u32;
            }
        });
        ui.vertical(|ui| {
            ui.label(tr("Resolution"));
            let names = [
                tr("Auto"),
                tr("Full"),
                tr("Half"),
                tr("Third"),
                tr("Quarter"),
            ];
            let mut i = o.resolution.map_or(0, |r| r as usize);
            if widgets::dropdown(ui, "preview-res", &mut i, &names, 90.0).changed() {
                o.resolution = (i > 0).then_some(i as u32);
            }
        });
    });
    widgets::checkbox(ui, &mut o.fullscreen, tr("Full Screen"));
    ui.add_space(2.0);
    ui.label(tr("On ({shortcut}) Stop:").replace("{shortcut}", tr(shortcut.name())));
    ui.indent("preview-stop", |ui| {
        widgets::checkbox(ui, &mut o.play_cached, tr("If caching, play cached frames"));
        widgets::checkbox(ui, &mut o.move_time, tr("Move time to preview time"));
    });
    if ui.button(tr("Reset")).clicked() {
        o = shortcut.defaults();
    }
    if o != before {
        session.lock().apply_preview_options(shortcut, o, info);
    }
}

/// Chinese strings of this module (keys are the English text, see
/// `bae_ui::i18n`).
pub(crate) const ZH: &[(&str, &str)] = &[
    ("Previews Favor Active Camera", "预览支持活动摄像机"),
    ("Audio Options", "音频选项"),
    ("Decibels (dB)", "分贝 (dB)"),
    ("Slider Minimum", "滑块最小值"),
    ("Percentage", "百分比"),
    // Preview panel (AE 26's Time_Palette strings).
    ("Spacebar", "空格键"),
    ("Include:", "包含:"),
    ("Include Video", "在预览中播放视频"),
    ("Include Audio", "在预览中播放音频"),
    ("Cache Before Playback", "在回放前缓存"),
    (
        "Work Area Extended By Current Time",
        "工作区域按当前时间延伸",
    ),
    ("Entire Duration", "整个持续时间"),
    ("Play From", "播放自"),
    ("Start of Range", "范围开头"),
    ("Skip", "跳过"),
    ("Full Screen", "全屏"),
    ("On ({shortcut}) Stop:", "点击 ({shortcut}) 停止："),
    ("Numpad 0", "数字小键盘 0"),
    ("Shift + Numpad 0", "Shift + 数字小键盘 0"),
    ("Cache From Current Time", "从当前时间缓存"),
    ("If caching, play cached frames", "如果缓存，则播放缓存的帧"),
    ("Move time to preview time", "将时间移到预览时间"),
    // Properties
    ("Transform", "变换"),
    ("Layer Transform", "图层变换"),
    ("Layer Contents", "图层内容"),
    ("Quick Actions", "快速操作"),
    ("Path...", "路径..."),
    ("Contents", "内容"),
    ("Masks", "蒙版"),
    ("Effects", "效果"),
    ("Anchor Point", "锚点"),
    ("Position", "位置"),
    ("Scale", "缩放"),
    ("Rotation", "旋转"),
    ("X Rotation", "X 轴旋转"),
    ("Y Rotation", "Y 轴旋转"),
    ("Z Rotation", "Z 轴旋转"),
    ("Orientation", "方向"),
    ("Opacity", "不透明度"),
    ("Point of Interest", "目标点"),
    ("Source Text", "源文本"),
    ("Path Options", "路径选项"),
    ("Reverse Path", "反转路径"),
    ("Perpendicular To Path", "垂直于路径"),
    ("Force Alignment", "强制对齐"),
    ("First Margin", "首字边距"),
    ("Last Margin", "末字边距"),
    ("Roundness", "圆度"),
    ("Points", "点"),
    ("Inner Radius", "内径"),
    ("Outer Radius", "外径"),
    ("Inner Roundness", "内圆度"),
    ("Outer Roundness", "外圆度"),
    ("Fill", "填充"),
    ("Stroke", "描边"),
    ("Color", "颜色"),
    ("Stroke Width", "描边宽度"),
    ("Skew", "倾斜"),
    ("Skew Axis", "倾斜轴"),
    ("Path", "路径"),
    ("Mask Path", "蒙版路径"),
    ("Mask Feather", "蒙版羽化"),
    ("Mask Opacity", "蒙版不透明度"),
    ("Mask Expansion", "蒙版扩展"),
    ("Reset", "重置"),
    ("Param", "参数"),
    ("Expression", "表达式"),
    ("Font Size", "字体大小"),
    ("Fill Color", "填充颜色"),
    ("Left Align Text", "左对齐文本"),
    ("Center Text", "居中对齐文本"),
    ("Right Align Text", "右对齐文本"),
    ("Zoom", "缩放"),
    ("Intensity", "强度"),
    ("Camera Options", "摄像机选项"),
    ("Light Options", "灯光选项"),
    // AE 26 zh_CN: BEE/LStr/0968 and BEE/ParametricLayer/Parameter/*.
    ("Mesh Options", "网格选项"),
    ("Length", "长度"),
    ("Sides", "边"),
    ("Ring Radius", "圆环半径"),
    ("Pipe Radius", "管道半径"),
    ("Ring Sides", "环形边"),
    ("Pipe Sides", "管道边"),
    ("Top Radius", "顶部半径"),
    ("Bottom Radius", "底部半径"),
    ("Slice Start", "切片开始"),
    ("Slice End", "切片结束"),
    ("Invert Slice", "反转切片"),
    ("Smoothing Angle", "平滑角度"),
    ("Corner Radius", "角半径"),
    ("Corner Sides", "角边"),
    // BEE/LStr/0969, ParametricLayer/Parameter/ConeBevelTopSides …
    ("Bevel Options", "斜面选项"),
    ("Top Sides", "顶边"),
    ("Bottom Sides", "底边"),
    // AE 26's zh_CN dictionary has no names for the caps: literal
    // translations of AE's English.
    ("Top Cap", "顶部端盖"),
    ("Bottom Cap", "底部端盖"),
    ("Slice Caps", "切片端盖"),
    ("Caps", "端盖"),
    // AE 26 zh_CN BEE/LStr/0971, 0952, 0953, 0988, 0989, 0975, 0976.
    ("Material Assignment", "素材分配"),
    ("Material", "素材"),
    ("Base Color", "基准颜色"),
    ("Roughness", "粗糙度"),
    ("Metallic", "金属质感"),
    ("Emission Color", "散发颜色"),
    ("Emission Intensity", "散发强度"),
    ("Material Options", "材质选项"),
    ("Depth of Field", "景深"),
    ("Iris Shape", "光圈形状"),
    ("Iris Rotation", "光圈旋转"),
    ("Iris Roundness", "光圈圆度"),
    ("Iris Aspect Ratio", "光圈长宽比"),
    ("Iris Diffraction Fringe", "光圈衍射条纹"),
    ("Highlight Gain", "高亮增益"),
    ("Highlight Threshold", "高光阈值"),
    ("Highlight Saturation", "高光饱和度"),
    ("Light Transmission", "透光率"),
    ("Accepts Shadows", "接受阴影"),
    ("Accepts Lights", "接受灯光"),
    // Advanced 3D Material Options (AE 26's zh terms).
    ("Shadow Color", "阴影颜色"),
    ("Appears in Reflections", "在反射中显示"),
    ("Reflection Intensity", "反射强度"),
    ("Reflection Sharpness", "反射锐度"),
    ("Reflection Rolloff", "反射衰减"),
    ("Transparency", "透明度"),
    ("Transparency Rolloff", "透明度衰减"),
    ("Index of Refraction", "折射率"),
    // Advanced 3D Geometry Options.
    ("Geometry Options", "几何选项"),
    ("Bevel Style", "斜面样式"),
    ("Bevel Direction", "斜面方向"),
    ("Bevel Depth", "斜面深度"),
    ("Hole Bevel Depth", "洞斜面深度"),
    ("Extrusion Depth", "凸出深度"),
    ("Angular", "尖角"),
    ("Concave", "凹面"),
    ("Convex", "凸面"),
    ("Outward", "向外"),
    ("Inward", "向内"),
    // Environment light (AE 26's zh terms).
    ("Source", "源"),
    ("Background Visible", "背景可见"),
    ("Background Opacity", "背景不透明度"),
    ("Background Blur", "背景模糊"),
    ("Diffuse", "漫射"),
    ("Specular Intensity", "镜面强度"),
    ("Specular Shininess", "镜面反光度"),
    ("Metal", "金属质感"),
    ("Only", "仅限"),
    ("Fast Rectangle", "快矩形"),
    ("Triangle", "三角形"),
    ("Square", "正方形"),
    ("Pentagon", "五边形"),
    ("Hexagon", "六边形"),
    ("Heptagon", "七边形"),
    ("Octagon", "八边形"),
    ("Nonagon", "九边形"),
    ("Decagon", "十边形"),
    ("No layer selected", "未选择图层"),
    // AE 26 zh_CN: $$$/AE/Selectron/no_selection, $$$/AE/EGG/LStr/1116.
    ("No Selection", "无选择项"),
    ("{n} layers selected", "已选择 {n} 个图层"),
    ("No effects applied", "未应用效果"),
    (
        "Select a layer to see its effects.",
        "选择一个图层以查看其效果。",
    ),
    (
        "Select a layer to see its properties.",
        "选择一个图层以查看其属性。",
    ),
    ("Master Volume", "主音量"),
    ("Left output level", "左输出电平"),
    ("Right output level", "右输出电平"),
    // Preview panel
    ("First Frame", "第一帧"),
    ("Previous Frame", "上一帧"),
    ("Play/Stop", "播放/停止"),
    ("Next Frame", "下一帧"),
    ("Last Frame", "最后一帧"),
    ("Loop", "循环"),
    ("Frame Rate (Auto)", "帧速率（自动）"),
    ("Playing", "正在播放"),
    ("Go to Start", "转到开头"),
    ("Go to End", "转到结尾"),
    ("Go to Layer In Point", "转到图层入点"),
    ("Go to Layer Out Point", "转到图层出点"),
];

/// Registers this module's Chinese strings and panels (`MotionUiModule::build`).
pub(crate) fn register(app: &mut bae_app::AppBuilder) {
    bae_ui::i18n::register(ZH);
    crate::register_panel(
        app,
        "audio",
        bae_ui::PanelKind::new("Audio", |spawn| {
            Box::new(audio::AudioPanel::from_state(spawn.state))
        }),
    );
    crate::register_panel(
        app,
        "properties",
        bae_ui::PanelKind::new("Properties", |_| Box::new(PropertiesPanel::default())),
    );
    crate::register_panel(
        app,
        "effect_controls",
        bae_ui::PanelKind::new("Effect Controls", |spawn| {
            let mut panel = EffectControlsPanel::default();
            panel.controls.show_presets = spawn
                .state
                .and_then(|v| v["show_presets"].as_bool())
                .unwrap_or(false);
            Box::new(panel)
        }),
    );
    crate::register_panel(
        app,
        "preview",
        bae_ui::PanelKind::new("Preview", |spawn| {
            let session = common::session(spawn.resources);
            if let Some(saved) = spawn
                .state
                .and_then(|v| serde_json::from_value(v.clone()).ok())
            {
                session.lock().preview = saved;
            }
            Box::new(PreviewPanel { session })
        }),
    );
}
