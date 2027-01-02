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
mod properties;
pub(crate) use properties::paint_gradient;

pub use properties::PropertiesPanel;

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
        let value = common::shown_value(eval.get(cx.stage), stage, session, path, attr, now);
        if let Some(v) = value {
            let id = ui.id().with(("prop", path.as_str(), attr));
            let under = common::under_expression(stage, path, attr, now, &v);
            let range = common::value_range(stage, path, attr);
            let edit = common::value_editor(ui, id, attr, &v, dims, tr(label), under.as_ref(), range);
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
/// Room right of a dropdown that runs to the panel's edge.
const PROP_MARGIN: f32 = 6.0;

/// A choice (Light Type, Falloff, Iris Shape, a star's Type) as a dropdown
/// from the value column to the panel's edge; `None` for other values.
#[allow(clippy::too_many_arguments)]
fn choice(
    ui: &mut Ui,
    id: egui::Id,
    stage: &Stage,
    path: &PrimPath,
    attr: &str,
    value: &Value,
    label: &str,
    right: f32,
) -> Option<common::Edit> {
    let width = (right - ui.cursor().left()).max(60.0);
    if let Some(choices) = common::int_choices(attr) {
        let cur = match value {
            Value::Bool(on) => i64::from(*on),
            v => v.as_f64().map_or(0, |n| n.round() as i64),
        };
        let names: Vec<&str> = choices.iter().map(|(_, n)| tr(n)).collect();
        let mut sel = choices.iter().position(|(v, _)| *v == cur).unwrap_or(0);
        let before = sel;
        widgets::dropdown(ui, id.with("int_choice"), &mut sel, &names, width).labeled_value(
            egui::WidgetType::ComboBox,
            tr(label),
            names[sel],
        );
        return Some(if sel != before {
            common::Edit::Commit(Value::Int(choices[sel].0))
        } else {
            common::Edit::None
        });
    }
    let Value::Enum(cur) = value else {
        return None;
    };
    let options = stage
        .prim(path)
        .and_then(|v| v.prim_type().cloned())
        .and_then(|t| bae_model::schema::attr_def(&t, attr))
        .map(|d| d.options)
        .filter(|o| !o.is_empty())?;
    let names: Vec<&str> = options.iter().map(|o| tr(choice_label(o))).collect();
    let mut sel = options.iter().position(|o| o == cur).unwrap_or(0);
    let before = sel;
    widgets::dropdown(ui, id.with("choice"), &mut sel, &names, width).labeled_value(
        egui::WidgetType::ComboBox,
        tr(label),
        names[sel],
    );
    Some(if sel != before {
        common::Edit::Commit(Value::Enum(options[sel].into()))
    } else {
        common::Edit::None
    })
}

/// AE's name for a choice token.
fn choice_label(token: &str) -> &str {
    const NAMES: [(&str, &str); 10] = [
        ("parallel", "Parallel"),
        ("spot", "Spot"),
        ("point", "Point"),
        ("ambient", "Ambient"),
        ("environment", "Environment"),
        ("none", "None"),
        ("smooth", "Smooth"),
        ("inverse_square_clamped", "Inverse Square Clamped"),
        ("star", "Star"),
        ("polygon", "Polygon"),
    ];
    NAMES
        .iter()
        .find(|(t, _)| *t == token)
        .map_or(token, |(_, n)| n)
}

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
        // A taller UI font can use up the first row's entire top inset.
        // Keep both the title and the Reset hit target inside the panel.
        let text_top = row_top + ((PROP_ROW_H - galley.size().y) / 2.0 - lift).max(0.0);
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
            // Reset changes the project: shown, not run, while it may only
            // be read (`bae_ui::read_only`).
            let locked = bae_ui::read_only::locked(ui);
            let resp = ui
                .interact(
                    Rect::from_min_size(at, link.size()),
                    ui.id().with(("prop-action", title, a)),
                    if locked {
                        Sense::hover()
                    } else {
                        Sense::click()
                    },
                )
                .labeled(egui::WidgetType::Link, a);
            let c = if locked {
                color::TEXT_DISABLED
            } else if resp.hovered() {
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

/// The Properties panel also reveals the rows whose animation it enables.
fn property_stopwatches<'a>(
    cx: &mut PanelContext<'_>,
    props: impl Iterator<Item = (&'a PrimPath, &'a str)> + Clone,
    on: bool,
    now: Time,
) {
    if on {
        let session = common::session(cx.resources);
        let mut s = session.lock();
        for (path, attr) in props.clone() {
            if query::locked_layer_of(cx.stage, path).is_none() {
                crate::reveal::stopwatch(cx.stage, &mut s, path, attr);
            }
        }
    }
    common::set_stopwatches(cx, props, on, now);
}

/// One Properties row (AE 26): stopwatch, name, the values in underlined
/// fields at AE's columns, a choice in a dropdown. `mixed` marks the
/// components that differ across the selection ("–"); `also` are the same
/// property of the other shapes selected, which an edit changes too.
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
    mixed: u8,
    also: &[PrimPath],
) {
    let stage = cx.stage;
    let spec = query::attr_spec(stage, path, attr)
        .cloned()
        .unwrap_or_default();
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
                    let props = std::iter::once(path).chain(also).map(|p| (p, attr));
                    property_stopwatches(cx, props, !spec.is_animated(), now);
                }
            }
            common::goto(ui, left + PROP_NAME);
            // Scale's and a rectangle's or ellipse's Size's link (AE).
            let linked = query::chain_attr(stage, path, attr).is_some();
            let mut name_end = if linked { PROP_LINK } else { PROP_VALUE } - 4.0;
            let error = spec
                .expression
                .as_ref()
                .filter(|e| e.enabled)
                .and_then(|_| session.lock().expression_error(stage, path, attr).cloned());
            if let Some(error) = error {
                name_end -= 16.0;
                let rect = egui::Rect::from_center_size(
                    egui::pos2(left + name_end + 8.0, ui.max_rect().center().y),
                    vec2(14., 14.),
                );
                crate::viewer::errors::warning(ui, cx, session, rect, tr(label), &error);
            }
            let (r, _) = ui.allocate_exact_size(
                vec2((left + name_end - ui.cursor().left()).max(0.0), PROP_ROW_H),
                Sense::hover(),
            );
            crate::origin::name_with_marker(ui, r, label, color::TEXT, cx, path, attr);
            if linked {
                // AE's Constrain Proportions chain.
                common::goto(ui, left + PROP_LINK);
                let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                let paths: Vec<PrimPath> = std::iter::once(path).chain(also).cloned().collect();
                common::chain_switch(ui, cx, r, &paths, attr, now, tr(label));
            }
            common::goto(ui, left + PROP_VALUE);
            let value = common::shown_value(eval.get(cx.stage), stage, session, path, attr, now);
            if let Some(v) = value {
                let id = ui.id().with(("prop", path.as_str(), attr));
                let under = common::under_expression(stage, path, attr, now, &v);
                let style = common::NumStyle {
                    field: Some(PROP_FIELD),
                    trim: true,
                    mixed,
                    unlinked: !query::constrained(stage, path, attr),
                    range: common::value_range(stage, path, attr),
                    places: common::axis_places(attr, common::value_range(stage, path, attr)),
                    ..Default::default()
                };
                let right = left + size.x - PROP_MARGIN;
                let edit = match choice(ui, id, stage, path, attr, &v, label, right) {
                    Some(edit) => edit,
                    None => common::value_editor_styled(
                        ui,
                        id,
                        attr,
                        &v,
                        dims,
                        tr(label),
                        under.as_ref(),
                        style,
                    ),
                };
                common::apply_edit_with(cx, session, path, attr, now, edit, also);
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
    fn language_switch(ui: &Ui, header: Rect) {
        use crate::effects::dictionary;
        let rect = Rect::from_min_size(pos2(header.right() - 51.0, header.top()), vec2(48.0, 15.0));
        let response = ui.interact(rect, ui.id().with("effect-language"), Sense::click());
        if response.clicked() {
            dictionary::toggle_translations();
            ui.ctx().request_repaint();
        }
        let on = dictionary::showing_translations();
        let response = response
            .labeled_toggle(
                egui::WidgetType::Checkbox,
                tr("Use effect translations"),
                on,
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(if on {
                tr("Show original effect text")
            } else {
                tr("Restore effect translations")
            });
        let p = ui.painter();
        let accent = if response.hovered() {
            p.rect_filled(rect, 2.0, color::HOVER);
            color::ACCENT_HOVER
        } else {
            color::ACCENT
        };
        let draw = |x, text: &str, ink| {
            p.text(
                pos2(rect.left() + x, rect.center().y - 0.5),
                Align2::CENTER_CENTER,
                text,
                theme::body(),
                ink,
            );
        };
        draw(10.0, "中", if on { accent } else { color::TEXT });
        draw(22.0, "/", color::TEXT_DIM);
        draw(36.0, "En", if on { color::TEXT } else { accent });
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
        let switch = if r.width() >= 56.0 && crate::effects::dictionary::can_switch() {
            Self::language_switch(ui, r);
            50.0
        } else {
            0.0
        };
        let p = ui.painter();
        widgets::clipped_text(
            p,
            pos2(r.left() + 4.0, r.top() + 5.5),
            &text,
            theme::body(),
            color::TEXT,
            (r.width() - 8.0 - switch).max(0.0),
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
pub struct EffectControlsPanel {
    eval: EvalCache,
    pub(crate) controls: crate::effects::controls::ControlsState,
    /// The layer the panel is locked to (the tab's lock, AE): it stays on it
    /// whatever is selected.
    locked: Option<PrimPath>,
    /// The layer shown last (what the tab's lock locks to).
    shown: Option<PrimPath>,
    /// Where it is listed among the open Effect Controls (`controls_views`),
    /// until it closes.
    listed: Option<(SharedSession, String)>,
}

impl Drop for EffectControlsPanel {
    fn drop(&mut self) {
        if let Some((session, id)) = &self.listed {
            session.lock().controls_views.remove(id);
        }
    }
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
        if let Some((session, id)) = &self.listed {
            session
                .lock()
                .controls_views
                .insert(id.clone(), self.locked.clone());
        }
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
        // Cmd+`: the selected effects open with all their groups and
        // twirled rows, or all close (AE 26.2).
        if action.id == ids::TWIRL
            && let Some(layer) = self.layer(cx.stage, &session)
            && let Some(registries) = crate::effects::registries(cx.resources)
        {
            let selected = session.lock().selected_effects.clone();
            let defs: Vec<_> = bae_motion::effect::effects_of(cx.stage, &layer)
                .into_iter()
                .filter(|e| selected.contains(e))
                .filter_map(|e| {
                    let prim = cx.stage.prim(&e)?;
                    let name = bae_motion::query::static_value(&prim, "match_name")?;
                    let def = registries.def(name.as_str()?)?;
                    Some((e, def))
                })
                .collect();
            // The top selected effect decides: open, everything closes.
            if let Some((top, _)) = defs.first() {
                let open = !self.controls.is_open(top);
                for (e, def) in &defs {
                    self.controls.twirl_all(e, def, open);
                }
                return true;
            }
        }
        // Select All here: all of the layer's effects (AE 26.2).
        if action.id == ids::SELECT_ALL
            && let Some(layer) = self.layer(cx.stage, &session)
        {
            let effects = bae_motion::effect::effects_of(cx.stage, &layer);
            if !effects.is_empty() {
                session.lock().select_effects(effects);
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
        self.panel_ui(ui, cx);
        // Pointers on the property rows (others', agents'), this user's
        // for them.
        crate::presence::row_pointers(ui, cx, None, None);
        crate::effects::plugin_color_picker(ui);
    }
}

impl EffectControlsPanel {
    /// The panel's own drawing ([`Panel::ui`] adds the pointers after it).
    fn panel_ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let session = common::session(cx.resources);
        session.lock().sync(cx.stage);
        let stage = cx.stage;
        if self.locked.as_ref().is_some_and(|l| !stage.has_prim(l)) {
            self.locked = None;
        }
        let id = cx.panel.as_str().to_owned();
        if session.lock().controls_views.get(&id) != Some(&self.locked) {
            session
                .lock()
                .controls_views
                .insert(id.clone(), self.locked.clone());
        }
        self.listed = Some((session.clone(), id));
        self.shown = self.layer(stage, &session);
        let Some(layer) = self.shown.clone() else {
            common::empty_hint(
                ui,
                tr("No layer selected"),
                tr("Select a layer to see its effects."),
            );
            return;
        };
        // An effect or preset dragged in from Effects & Presets: the copy
        // pointer (AE 26 marks nothing else); a drop applies it to the layer
        // shown.
        let area = ui.max_rect();
        crate::import::drop_presets(ui);
        // Effects of this layer dragged here reorder (their headers and the
        // space below take them); others are applied or copied to it.
        if let Some(fx) = egui::DragAndDrop::payload::<crate::effects::EffectDrag>(ui.ctx())
            && fx.moved_within(&layer).is_none()
            && ui.rect_contains_pointer(area)
        {
            crate::drag_feedback::accept(ui.ctx());
            if crate::drag_feedback::released(ui.ctx()) {
                fx.apply(cx, std::slice::from_ref(&layer));
            }
        }
        // AE's rows touch: 17 pt each, a dark rule between them.
        ui.spacing_mut().item_spacing.y = 0.0;
        Self::layer_header(ui, stage, &layer);
        let now = session.lock().active_time();
        // The empty list also has a context menu for adding the first effect.
        if crate::effects::registries(cx.resources).is_some() {
            let mut scroll = egui::ScrollArea::vertical().auto_shrink([false, false]);
            if let Some(y) = self.controls.take_drag_scroll() {
                scroll = scroll.vertical_scroll_offset(y);
            }
            let out = scroll.show(ui, |ui| {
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
            #[cfg(test)]
            {
                self.controls.last_scroll_y = out.state.offset.y;
            }
            // Auto-scroll when dragging an effect near the top or bottom edge
            // of the Effect Controls scroll area (#2838).
            if egui::DragAndDrop::payload::<crate::effects::EffectDrag>(ui.ctx()).is_some()
                && let Some(pos) = ui.ctx().pointer_latest_pos()
            {
                const EDGE: f32 = 28.0;
                const SPEED: f32 = 320.0;
                let rect = out.inner_rect;
                let max_y = (out.content_size.y - rect.height()).max(0.0);
                if max_y > 0.0 && pos.x >= rect.left() && pos.x <= rect.right() {
                    let dt = ui.input(|i| i.predicted_dt).clamp(1.0 / 120.0, 1.0 / 20.0);
                    let delta = if pos.y >= rect.top() && pos.y < rect.top() + EDGE {
                        let depth = ((rect.top() + EDGE - pos.y) / EDGE).clamp(0.2, 1.0);
                        -depth * SPEED * dt
                    } else if pos.y <= rect.bottom() && pos.y > rect.bottom() - EDGE {
                        let depth = ((pos.y - (rect.bottom() - EDGE)) / EDGE).clamp(0.2, 1.0);
                        depth * SPEED * dt
                    } else {
                        0.0
                    };
                    if delta != 0.0 {
                        let next = (out.state.offset.y + delta).clamp(0.0, max_y);
                        if (next - out.state.offset.y).abs() > 0.01 {
                            self.controls.set_drag_scroll(next);
                            ui.ctx().request_repaint();
                        }
                    }
                }
            }
            return;
        }
        let effects = props::effect_nodes(stage, &layer);
        if effects.is_empty() {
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
                // AE: Shift-click the frame buttons steps 10 frames.
                let mut inv = inv;
                if inv.id == ids::STEP && ui.input(|i| i.modifiers.shift) {
                    let step = inv.params["frames"].as_i64().unwrap_or(1);
                    inv = Invocation::with_params(ids::STEP, json!({"frames": step * 10}));
                }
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
            let options = egui::ScrollArea::vertical()
                .id_salt("preview-options")
                .show(ui, |ui| {
                    preview_options(ui, &session, info.as_ref());
                    ui.unique_id()
                });
            // egui exposes the bar but not the scrollable options.
            ui.ctx().accesskit_node_builder(options.inner, |node| {
                node.set_role(egui::accesskit::Role::ScrollView);
                node.set_scroll_y(options.state.offset.y.into());
                node.set_scroll_y_min(0.0);
                node.set_scroll_y_max(
                    (options.content_size.y - options.inner_rect.height())
                        .max(0.0)
                        .into(),
                );
            });
        }
    }
}

/// The Preview panel's frame rate presets after Auto.
const PREVIEW_RATES: [f64; 12] = [
    8.0, 10.0, 12.0, 15.0, 23.976, 24.0, 25.0, 29.97, 30.0, 50.0, 59.94, 60.0,
];

/// The Preview panel's frame rate: typed, from 1 to 999 fps like a
/// composition's own rate (no question above 240 fps: Composition Settings
/// asks that), or picked from the presets. The first preset is Auto, the
/// composition's rate in brackets. The new rate when it changed (`None` is Auto).
fn preview_fps(ui: &mut Ui, fps: Option<f64>, auto: f64) -> Option<Option<f64>> {
    use crate::dialogs::fps_text;
    let id = ui.id().with("preview-fps");
    let auto_text = format!("({auto:.2})");
    let mut text = ui
        .data(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| fps.map_or_else(|| auto_text.clone(), fps_text));
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let r = ui
            .add(
                egui::TextEdit::singleline(&mut text)
                    .desired_width(52.0)
                    .text_color(color::TEXT_STRONG),
            )
            .labeled(egui::WidgetType::TextEdit, tr("Frame Rate"));
        bae_ui::dialog::select_on_entry(&r, &text);
        if r.changed() {
            ui.data_mut(|d| d.insert_temp(id, text.clone()));
        }
        if r.lost_focus() {
            ui.data_mut(|d| d.remove::<String>(id));
            picked = typed_preview_fps(&text).map(Some);
        }
        let items: Vec<Option<String>> = std::iter::once(auto_text)
            .chain(PREVIEW_RATES.iter().map(|r| fps_text(*r)))
            .map(Some)
            .collect();
        let menu =
            crate::dialogs::menu_button(ui, id.with("menu"), &items, tr("Frame Rate Presets"));
        if let Some(i) = menu {
            ui.data_mut(|d| d.remove::<String>(id));
            picked = Some((i > 0).then(|| PREVIEW_RATES[i - 1]));
        }
    });
    picked.filter(|p| *p != fps)
}

/// A typed preview frame rate: a number from 1 to 999 fps
/// ([`bae_motion::comp::FRAME_RATE_RANGE`]). Anything else keeps the rate.
fn typed_preview_fps(text: &str) -> Option<f64> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|f| bae_motion::comp::FRAME_RATE_RANGE.contains(f))
}

/// The width of AE 26's preview options, 7 pt from the panel's left edge.
const PREVIEW_FORM_W: f32 = 195.0;
/// Where the icon buttons at its right are, and one's size.
const PREVIEW_ICON: egui::Vec2 = egui::vec2(22.0, 20.0);

/// The preview options, laid out as AE 26's: each label above its control,
/// every control across the form, the icon buttons lined up at its right edge.
/// Each shortcut has its own playback settings.
fn preview_options(ui: &mut Ui, session: &SharedSession, info: Option<&query::CompInfo>) {
    let width = PREVIEW_FORM_W.min(ui.available_width() - 14.0).max(120.0);
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 7,
            right: 7,
            top: 6,
            bottom: 6,
        })
        .show(ui, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing = egui::vec2(3.0, 4.0);
            ui.spacing_mut().interact_size.y = 19.0;
            preview_form(ui, session, info, width);
        });
}

/// An icon that is on or off in the preview options.
fn preview_toggle(ui: &mut Ui, icon: Icon, name: &str, on: &mut bool) {
    let (rect, _) = ui.allocate_exact_size(PREVIEW_ICON, Sense::hover());
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    if icons::button(&mut child, icon, 20.0, *on)
        .labeled_toggle(egui::WidgetType::Checkbox, tr(name), *on)
        .on_hover_text(tr(name))
        .clicked()
    {
        *on = !*on;
    }
}

fn preview_form(ui: &mut Ui, session: &SharedSession, info: Option<&query::CompInfo>, width: f32) {
    use crate::session::{PreviewRange, PreviewShortcut};
    use bae_ui::dialog;
    let heading = |ui: &mut Ui, text: &str| {
        ui.label(tr(text));
        ui.add_space(-2.0);
    };
    let mut shortcut = session.lock().preview.selected;
    let mut reset = false;
    heading(ui, "Shortcut");
    dialog::line(ui, PREVIEW_ICON.y, |ui| {
        let mut i = shortcut as usize;
        let names = PreviewShortcut::ALL.map(|s| tr(s.name()));
        let combo = width - PREVIEW_ICON.x - 4.0;
        if widgets::dropdown(ui, "preview-shortcut", &mut i, &names, combo).changed() {
            shortcut = PreviewShortcut::ALL[i];
            session.lock().preview.selected = shortcut;
        }
        dialog::at_x(ui, width - PREVIEW_ICON.x);
        let tip = tr("Reset this shortcut's preview options");
        reset = icons::button(ui, Icon::ResetValue, 20.0, false)
            .labeled(egui::WidgetType::Button, tip)
            .on_hover_text(tip)
            .clicked();
    });
    let mut o = session.lock().preview.profiles[shortcut as usize].clone();
    let before = o.clone();
    ui.add_space(2.0);
    dialog::line(ui, PREVIEW_ICON.y, |ui| {
        ui.label(tr("Include:"));
        // Left of the column of Reset and Loop, as AE's.
        dialog::at_x(ui, width - 3.0 * PREVIEW_ICON.x - 12.0);
        preview_toggle(ui, Icon::Eye, "Include Video", &mut o.video);
        ui.add_space(2.0);
        preview_toggle(ui, Icon::Speaker, "Include Audio", &mut o.audio);
        dialog::at_x(ui, width - PREVIEW_ICON.x);
        preview_toggle(ui, Icon::Loop, "Loop", &mut o.repeat);
    });
    widgets::checkbox(ui, &mut o.cache_before, tr("Cache Before Playback"));
    ui.add_space(2.0);
    heading(ui, "Range");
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
    if widgets::dropdown(ui, "preview-range", &mut i, &names, width).changed() {
        o.range = ranges[i];
    }
    ui.add_space(2.0);
    heading(ui, "Play From");
    let names = [tr("Start of Range"), tr("Current Time")];
    let mut i = usize::from(o.from_current);
    if widgets::dropdown(ui, "preview-from", &mut i, &names, width).changed() {
        o.from_current = i == 1;
    }
    ui.add_space(2.0);
    // Frame rate, skip and resolution under their labels.
    let (skip_x, res_x) = (78.0, 128.0_f32.min(width - 60.0));
    dialog::line(ui, 14.0, |ui| {
        for (x, text) in [(0.0, "Frame Rate"), (skip_x, "Skip"), (res_x, "Resolution")] {
            dialog::at_x(ui, x);
            ui.label(tr(text));
        }
    });
    ui.add_space(-2.0);
    dialog::line(ui, 19.0, |ui| {
        let auto = info.map_or(30.0, |i| i.frame_rate.as_f64());
        if let Some(fps) = preview_fps(ui, o.fps, auto) {
            o.fps = fps;
        }
        dialog::at_x(ui, skip_x);
        let mut skip = f64::from(o.skip);
        let number = widgets::HotNumber::new(&mut skip)
            .label(tr("Skip"))
            .range(0.0..=99.0)
            .decimals(0);
        if ui.add(number).changed() {
            o.skip = skip as u32;
        }
        dialog::at_x(ui, res_x);
        let names = [
            tr("Auto"),
            tr("Full"),
            tr("Half"),
            tr("Third"),
            tr("Quarter"),
        ];
        let mut i = o.resolution.map_or(0, |r| r as usize);
        if widgets::dropdown(ui, "preview-res", &mut i, &names, width - res_x).changed() {
            o.resolution = (i > 0).then_some(i as u32);
        }
    });
    ui.add_space(4.0);
    widgets::checkbox(ui, &mut o.fullscreen, tr("Full Screen"));
    ui.add_space(6.0);
    ui.label(tr("On ({shortcut}) Stop:").replace("{shortcut}", tr(shortcut.name())));
    widgets::checkbox(ui, &mut o.play_cached, tr("If caching, play cached frames"));
    widgets::checkbox(ui, &mut o.move_time, tr("Move time to preview time"));
    if reset {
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
    (
        "Reset this shortcut's preview options",
        "将这个快捷键的预览选项重置为默认值",
    ),
    ("If caching, play cached frames", "如果缓存，则播放缓存的帧"),
    ("Move time to preview time", "将时间移到预览时间"),
    // Properties
    ("Transform", "变换"),
    ("Layer Transform", "图层变换"),
    ("Layer Contents", "图层内容"),
    ("Path...", "路径..."),
    ("Contents", "内容"),
    ("Masks", "蒙版"),
    ("Effects & Masks", "效果和蒙版"),
    ("Effects", "效果"),
    ("Anchor Point", "锚点"),
    ("Anchor Point Path", "锚点路径"),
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
    ("More Options", "更多选项"),
    ("Fill & Stroke", "填充和描边"),
    ("Inter-Character Blending", "字符间混合"),
    ("Anchor Point Grouping", "锚点分组"),
    ("Grouping Alignment", "分组对齐"),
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
    ("Compositing Options", "合成选项"),
    ("Effect Opacity", "效果不透明度"),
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
    ("Left and Right", "左和右"),
    // After a mask's feather and expansion.
    (" pixels", " 像素"),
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
    bae_ui::i18n::register_table!(ZH);
    bae_ui::i18n::register_table!(properties::ZH);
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
        bae_ui::PanelKind::new("Properties", |_| Box::new(PropertiesPanel::default()))
            .edits_project(),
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
        })
        .multi_instance()
        .edits_project(),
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
