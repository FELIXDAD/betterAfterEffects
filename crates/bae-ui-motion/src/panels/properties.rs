//! The Properties panel (Window > Properties), as AE 26 lays it out:
//!
//! - Layer Transform for the selected layers ("–" where they differ).
//! - A shape layer's Layer Contents: its groups in a tree with eyes. Picking
//!   groups there (the Timeline's group selection) adds Shape Properties —
//!   what their paths, fills and strokes have in common — and Shape
//!   Transform; a group without a path of its own gets Group Transform.
//! - A text layer's text; a camera's Camera Options; a light's Light Options.
//!
//! Effects stay in Effect Controls (AE).

use std::sync::Arc;

use bae_model::gradient::GradientColors;
use bae_model::{PrimPath, PrimType, Stage, Time, Value};
use bae_motion::query;
use bae_motion::shape_paint::{Paint, paint_of};
use bae_ui::Accessible as _;
use bae_ui::color_picker::{self, ColorEdit};
use bae_ui::icons::{self, Icon};
use bae_ui::theme::{self, color};
use bae_ui::widgets;
use bae_ui::{Invocation, Panel, PanelContext, TabInfo, tr};
use egui::{Color32, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde_json::json;

use super::{
    PROP_LINK, PROP_NAME, PROP_ROW_H, PROP_STOPWATCH, PROP_TITLE, PROP_VALUE, prop_row,
    prop_section, prop_section_sized, selected_layer,
};
use crate::actions::{self, ids};
use crate::common::{self, EvalCache};
use crate::props;
use crate::session::SharedSession;

mod text;

#[derive(Default)]
pub struct PropertiesPanel {
    eval: EvalCache,
    text: text::TextState,
    mixed: MixedCache,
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
        self.panel_ui(ui, cx);
        // Pointers on the property rows (others', agents'), this user's
        // for them.
        crate::presence::row_pointers(ui, cx, None, None);
    }
}

impl PropertiesPanel {
    /// The panel's own drawing ([`Panel::ui`] adds the pointers after it).
    fn panel_ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let session = common::session(cx.resources);
        session.lock().sync(cx.stage);
        let layers: Vec<PrimPath> = session
            .lock()
            .selected_layers
            .iter()
            .filter(|l| cx.stage.has_prim(l))
            .cloned()
            .collect();
        // AE shows nothing below the title without a selection.
        if layers.is_empty() {
            // AE 26 leaves 19 pt below the title (measured).
            ui.add_space(19.0);
            return;
        }
        let now = session.lock().active_time();
        // As tall as its contents: the dock scrolls the panel when they do
        // not fit (a scroll view of its own would hide that from the dock).
        ui.spacing_mut().item_spacing.y = 0.0;
        // Sound alone has no Transform.
        let picture = |l: &PrimPath| query::layer_kind(cx.stage, l).as_deref() != Some("audio");
        let placed: Vec<PrimPath> = layers.iter().filter(|l| picture(l)).cloned().collect();
        if placed.is_empty() {
            ui.add_space(19.0);
            return;
        }
        self.layer_transform(ui, cx, &session, &placed, now);
        let kind = self
            .mixed
            .section(cx.stage, &layers, now)
            .shared_kind(cx.stage);
        let all = |k: &str| kind.as_deref() == Some(k);
        if all("shape") {
            self.shape_sections(ui, cx, &session, &layers, now);
        } else if all("text") {
            rule(ui);
            text::sections(ui, cx, &mut self.text);
        } else if all("camera") {
            rule(ui);
            let attrs = props::CAMERA_OPTIONS.to_vec();
            self.options(ui, cx, &session, &layers, "Camera Options", &attrs, now);
            ui.add_space(6.0);
            camera_settings_button(ui, cx);
        } else if all("light") {
            rule(ui);
            let attrs = light_rows(cx.stage, &layers[0]);
            self.options(ui, cx, &session, &layers, "Light Options", &attrs, now);
        }
        // AE leaves 15 pt under the last row.
        ui.add_space(15.0);
    }
}

impl PropertiesPanel {
    /// Layer Transform: the first 3D layer's properties when any is 3D (AE),
    /// edited on every selected layer.
    fn layer_transform(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        layers: &[PrimPath],
        now: Time,
    ) {
        let stage = cx.stage;
        let section = self.mixed.section(stage, layers, now);
        let lead = section.first_3d(stage).unwrap_or_else(|| layers[0].clone());
        // AE: the first title right under the panel's title, 4 pt higher
        // than a row would put it. Reset is Layer > Transform > Reset.
        if prop_section_sized(
            ui,
            tr("Layer Transform"),
            Some(tr("Reset")),
            PROP_ROW_H - 4.0,
        ) {
            cx.invoke(ids::RESET_TRANSFORM);
        }
        let three_d = common::is_3d(stage, &lead);
        let dims = if three_d { 3 } else { 2 };
        for attr in props::transform_attrs(stage, &lead) {
            let label = common::attr_label(None, attr, three_d);
            let mixed = section.bits(stage, attr);
            prop_row(
                ui,
                cx,
                session,
                &mut self.eval,
                &lead,
                attr,
                &label,
                now,
                dims,
                mixed,
                &[],
            );
        }
    }

    /// A section of plain rows (Camera Options, Light Options) for every
    /// selected layer.
    #[allow(clippy::too_many_arguments)]
    fn options(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        layers: &[PrimPath],
        title: &str,
        attrs: &[&str],
        now: Time,
    ) {
        prop_section(ui, tr(title), None);
        ui.add_space(6.0);
        let stage = cx.stage;
        let section = self.mixed.section(stage, layers, now);
        for attr in attrs {
            let label = common::attr_label(Some(&PrimType::LAYER), attr, true);
            let mixed = section.bits(stage, attr);
            prop_row(
                ui,
                cx,
                session,
                &mut self.eval,
                &layers[0],
                attr,
                &label,
                now,
                3,
                mixed,
                &[],
            );
        }
    }

    /// Layer Contents and, for the groups picked there, Shape Properties and
    /// Shape Transform (or Group Transform).
    fn shape_sections(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        layers: &[PrimPath],
        now: Time,
    ) {
        rule(ui);
        prop_section(ui, tr("Layer Contents"), None);
        ui.add_space(5.0);
        contents_tree(ui, cx, session, layers);
        let stage = cx.stage;
        let groups: Vec<Group> = selected_groups(stage, session, layers)
            .into_iter()
            .map(|g| Group::of(stage, g))
            .collect();
        if groups.is_empty() {
            return;
        }
        ui.add_space(TREE_GAP);
        rule(ui);
        let paths: Vec<PrimPath> = groups.iter().map(|g| g.path.clone()).collect();
        if !groups.iter().any(Group::has_path) {
            // A group of groups (or an empty one): its transform only.
            if prop_section(ui, tr("Group Transform"), Some(tr("Reset"))) {
                reset(cx, &paths, SHAPE_TRANSFORM, now);
            }
            ui.add_space(6.0);
            note(ui, tr("Multiple path types"), PROP_NOTE);
            self.shape_transform(ui, cx, session, &paths, now);
            return;
        }
        // Groups of the same kinds of items: their rows, in the first one's
        // order. Otherwise only a note (AE 26, even when they share a fill).
        let first = &groups[0];
        let differ = groups.iter().any(|g| !g.same_kinds(first));
        let shared: Vec<Item> = if differ {
            Vec::new()
        } else {
            first.items.iter().map(|(k, _)| *k).collect()
        };
        if prop_section(ui, tr("Shape Properties"), Some(tr("Reset"))) {
            for kind in &shared {
                let targets: Vec<PrimPath> = groups
                    .iter()
                    .filter_map(|g| g.item(*kind).cloned())
                    .collect();
                reset(cx, &targets, kind.attrs(), now);
            }
        }
        ui.add_space(6.0);
        if differ {
            note(ui, tr("Multiple path types"), PROP_NOTE);
        }
        for kind in shared {
            let targets: Vec<PrimPath> = groups
                .iter()
                .filter_map(|g| g.item(kind).cloned())
                .collect();
            let many = groups.iter().any(|g| g.count(kind) > 1);
            self.item_rows(ui, cx, session, kind, &targets, many, now);
        }
        rule(ui);
        if prop_section(ui, tr("Shape Transform"), Some(tr("Reset"))) {
            reset(cx, &paths, SHAPE_TRANSFORM, now);
        }
        ui.add_space(6.0);
        self.shape_transform(ui, cx, session, &paths, now);
    }

    fn shape_transform(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        groups: &[PrimPath],
        now: Time,
    ) {
        let stage = cx.stage;
        let section = self.mixed.section(stage, groups, now);
        for attr in SHAPE_TRANSFORM {
            let label = common::attr_label(Some(&PrimType::SHAPE_GROUP), attr, false);
            let mixed = section.bits(stage, attr);
            prop_row(
                ui,
                cx,
                session,
                &mut self.eval,
                &groups[0],
                attr,
                &label,
                now,
                2,
                mixed,
                &groups[1..],
            );
        }
    }

    /// The rows of one kind of shape item, editing `targets` (one per picked
    /// group).
    #[allow(clippy::too_many_arguments)]
    fn item_rows(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        kind: Item,
        targets: &[PrimPath],
        many: bool,
        now: Time,
    ) {
        match kind {
            Item::Fill => {
                return self.color_row(ui, cx, session, targets, "Fill Color", many, now);
            }
            Item::Stroke => self.color_row(ui, cx, session, targets, "Stroke Color", many, now),
            _ => {}
        }
        let stage = cx.stage;
        let section = self.mixed.section(stage, targets, now);
        let mut row = |ui: &mut Ui, cx: &mut PanelContext<'_>, attr: &str, label: &str| {
            let mixed = section.bits(stage, attr);
            prop_row(
                ui,
                cx,
                session,
                &mut self.eval,
                &targets[0],
                attr,
                tr(label),
                now,
                2,
                mixed,
                &targets[1..],
            );
        };
        match kind {
            Item::Rect => {
                row(ui, cx, "size", "Size");
                row(ui, cx, "roundness", "Roundness");
            }
            Item::Ellipse => row(ui, cx, "size", "Size"),
            Item::Star => {
                row(ui, cx, "star_type", "Type");
                row(ui, cx, "points", "Points");
                row(ui, cx, "rotation", "Rotation");
                // A polygon has no inner radius (AE hides it).
                let star = stage
                    .prim(&targets[0])
                    .and_then(|v| query::static_value(&v, "star_type"))
                    .and_then(|v| v.as_str().map(|s| s != "polygon"))
                    .unwrap_or(true);
                if star {
                    row(ui, cx, "inner_radius", "Inner Radius");
                }
                row(ui, cx, "outer_radius", "Outer Radius");
            }
            Item::Path => path_row(ui, cx, targets, now),
            Item::Fill => {}
            Item::Stroke => {
                row(ui, cx, "width", "Stroke Width");
                buttons_row(ui, cx, session, targets, "line_cap", "Line Cap", &CAPS, now);
                buttons_row(
                    ui,
                    cx,
                    session,
                    targets,
                    "line_join",
                    "Line Join",
                    &JOINS,
                    now,
                );
            }
        }
    }

    /// Fill Color / Stroke Color: the swatch (a gradient's colors, or None's
    /// slash), the eyedropper and the paint menu (None, Solid Color, Linear
    /// Gradient, Radial Gradient).
    #[allow(clippy::too_many_arguments)]
    fn color_row(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        targets: &[PrimPath],
        label: &str,
        many: bool,
        now: Time,
    ) {
        let stage = cx.stage;
        let first = &targets[0];
        let paint = paint_of(stage, first).unwrap_or(Paint::Solid);
        let same_paint = targets.iter().all(|t| paint_of(stage, t) == Some(paint));
        let gradient = matches!(paint, Paint::LinearGradient | Paint::RadialGradient);
        let attr = if gradient { "colors" } else { "color" };
        let label = tr(label);
        let left = ui.max_rect().left();
        let size = vec2(ui.available_width(), PROP_ROW_H);
        let id = ui.id().with(("paint", first.as_str()));
        ui.allocate_ui_with_layout(
            size,
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.set_min_size(size);
                let spec = query::attr_spec(stage, first, attr)
                    .cloned()
                    .unwrap_or_default();
                common::goto(ui, left + PROP_STOPWATCH);
                let mut on = spec.is_animated();
                if widgets::stopwatch_for(ui, &mut on, label).clicked() {
                    for p in targets {
                        cx.invoke_with(
                            "attr.set_animated",
                            json!({"path": p, "attr": attr, "animated": !spec.is_animated(),
                                "time": query::to_key_time(stage, p, now)}),
                        );
                    }
                }
                common::goto(ui, left + PROP_NAME);
                name(ui, label, left + PROP_LINK - 4.0, cx, first, attr);
                if many {
                    // AE: a group with more than one fill (stroke) shows the
                    // first; the Timeline has the others.
                    common::goto(ui, left + PROP_LINK);
                    let (r, resp) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                    icons::paint(ui.painter(), r, Icon::Info, color::ICON);
                    resp.on_hover_text(
                        tr("Selected Shape(s) have multiple '@0' properties,\nuse the Timeline to edit any additional '@0' properties.")
                            .replace("@0", label),
                    );
                }
                common::goto(ui, left + PROP_VALUE);
                let current = common::current_value(self.eval.get(stage), stage, first, attr, now);
                let same_value = targets.iter().all(|t| {
                    query::sample_attr(stage, t, attr, query::to_key_time(stage, t, now))
                        == query::sample_attr(stage, first, attr, query::to_key_time(stage, first, now))
                });
                let edit = match (paint, current) {
                    (Paint::None, _) => {
                        let (r, resp) = ui.allocate_exact_size(SWATCH, Sense::click());
                        paint_none(ui.painter(), r);
                        if resp.labeled(egui::WidgetType::ColorButton, label).clicked() {
                            set_paint(cx, targets, Paint::Solid);
                        }
                        common::Edit::None
                    }
                    (Paint::Solid, Some(Value::Color(c))) => {
                        let mut rgba = c;
                        let edit = color_picker::color_button(ui, id, &mut rgba, SWATCH, label, label);
                        if !same_value {
                            let swatch = Rect::from_center_size(
                                pos2(left + PROP_VALUE + SWATCH.x / 2.0, ui.max_rect().center().y),
                                SWATCH,
                            );
                            paint_mixed(ui.painter(), swatch);
                        }
                        match edit {
                            ColorEdit::Live(c) => common::Edit::Live(Value::Color(c)),
                            ColorEdit::Commit(c) => common::Edit::Commit(Value::Color(c)),
                            ColorEdit::Cancel => common::Edit::Cancel,
                            ColorEdit::None => common::Edit::None,
                        }
                    }
                    (Paint::LinearGradient | Paint::RadialGradient, stops) => {
                        let (r, resp) = ui.allocate_exact_size(SWATCH, Sense::click());
                        // The swatch opens the Gradient Editor (AE).
                        if resp.labeled(egui::WidgetType::ColorButton, label).clicked() {
                            crate::dialogs::gradient_editor(cx, targets, now);
                        }
                        // A new gradient: white to black (AE).
                        let stops = match stops {
                            Some(Value::FloatList(s)) => s,
                            _ => Vec::new(),
                        };
                        let g = GradientColors::parse(
                            &stops,
                            count(stage, first, "color_stops", 2),
                            count(stage, first, "opacity_stops", 0),
                        );
                        paint_gradient(ui.painter(), r, &g);
                        common::Edit::None
                    }
                    _ => {
                        ui.add_space(SWATCH.x);
                        common::Edit::None
                    }
                };
                common::apply_edit_with(cx, session, first, attr, now, edit, &targets[1..]);
                // The eyedropper sets a solid color.
                common::goto(ui, left + PROP_VALUE + 22.0);
                if paint == Paint::Solid {
                    if let Some(rgb) = color_picker::eyedropper_button(ui, id.with("dropper")) {
                        let c = Value::Color([rgb[0], rgb[1], rgb[2], 1.0]);
                        common::apply_edit_with(
                            cx,
                            session,
                            first,
                            "color",
                            now,
                            common::Edit::Commit(c),
                            &targets[1..],
                        );
                    }
                } else {
                    let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    icons::paint(ui.painter(), r.shrink(2.0), Icon::Eyedropper, color::TEXT_DISABLED);
                }
                common::goto(ui, left + PROP_VALUE + PAINT_MENU_X);
                let names: Vec<&str> = PAINTS.iter().map(|(_, n)| tr(n)).collect();
                let mut sel = PAINTS.iter().position(|(p, _)| *p == paint).unwrap_or(1);
                let before = sel;
                let shown = if same_paint { names[sel] } else { "" };
                widgets::dropdown(ui, id.with("menu"), &mut sel, &names, PAINT_MENU_W)
                    .labeled_value(egui::WidgetType::ComboBox, label, shown);
                if sel != before {
                    set_paint(cx, targets, PAINTS[sel].0);
                }
            },
        );
    }
}

// ---------------------------------------------------------------------------
// Layout (AE 26, measured from the panel's left edge).

/// The tree's well: 11 pt in from the left, 12 from the right, 150 tall.
const TREE_LEFT: f32 = 11.0;
const TREE_RIGHT: f32 = 12.0;
const TREE_H: f32 = 150.0;
/// Rows 20 pt apart, 19 tall.
const TREE_ROW: f32 = 20.0;
/// From the well's left edge: the eye's middle, where the row highlight
/// starts, the first level's icon middle and name; each level 24 pt in.
const TREE_EYE: f32 = 11.5;
const TREE_HIGHLIGHT: f32 = 24.0;
const TREE_ICON: f32 = 35.5;
const TREE_NAME: f32 = 48.0;
const TREE_INDENT: f32 = 24.0;
/// The light row of a layer whose groups are not picked; its text is dark.
/// AE 26's light field behind a selected item's name (skins recolor it).
const TREE_ROOT_SELECTED: Color32 = color::NAME_FIELD;
const TREE_ROOT_ICON: Color32 = Color32::from_rgb(0x6a, 0x6a, 0x6a);
/// From the tree's well to the next section's rule (with the rule's 4).
const TREE_GAP: f32 = 7.0;
/// An "ⓘ Multiple path types" line: the icon's middle and the text.
const PROP_NOTE: f32 = 66.0;
const SWATCH: egui::Vec2 = egui::Vec2::new(16.0, 16.0);
/// The paint menu, from the value column.
const PAINT_MENU_X: f32 = 44.0;
const PAINT_MENU_W: f32 = 92.0;

/// The 2 pt dark rule between sections, 4 under the last row and 6 above
/// the next title.
fn rule(ui: &mut Ui) {
    ui.add_space(4.0);
    let left = ui.max_rect().left();
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 2.0), Sense::hover());
    let r = Rect::from_min_max(
        pos2(left + TREE_LEFT, r.top()),
        pos2(r.right() - TREE_RIGHT, r.bottom()),
    );
    ui.painter().rect_filled(r, 0.0, color::SEPARATOR);
    ui.add_space(6.0);
}

/// The name of `attr` of `path` in body text, clipped before `end`, with the
/// marker of a sublayer above the edit target that decides it.
fn name(ui: &mut Ui, text: &str, end: f32, cx: &PanelContext<'_>, path: &PrimPath, attr: &str) {
    let (r, _) = ui.allocate_exact_size(
        vec2((end - ui.cursor().left()).max(0.0), PROP_ROW_H),
        Sense::hover(),
    );
    crate::origin::name_with_marker(ui, r, text, color::TEXT, cx, path, attr);
}

/// "ⓘ Multiple path types": an info icon centered at `x` and italic text.
fn note(ui: &mut Ui, text: &str, x: f32) {
    let left = ui.max_rect().left();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), PROP_ROW_H), Sense::hover());
    resp.labeled(egui::WidgetType::Label, text);
    let icon = Rect::from_center_size(pos2(left + x, r.center().y), vec2(12.0, 12.0));
    icons::paint(ui.painter(), icon, Icon::Info, color::ICON);
    let mut job = egui::text::LayoutJob::default();
    job.append(
        text,
        0.0,
        egui::TextFormat {
            font_id: theme::body(),
            color: color::TEXT,
            italics: true,
            ..Default::default()
        },
    );
    let galley = ui.painter().layout_job(job);
    let at = pos2(left + x + 13.0, r.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, color::TEXT);
}

/// Bits of the components of `attr` that differ across `paths` (bit 0 =
/// X …; a value that is not a number or vector: bit 0).
/// What [`mixed`] found, kept for one project version and time: a frame
/// without an edit or a time change does not look every selected layer up
/// again (every layer of a 1000-layer comp selected: tens of thousands of
/// lookups a frame).
#[derive(Default)]
struct MixedCache {
    at: Option<(u64, Time)>,
    sections: Vec<MixedSection>,
}

/// Row sections a [`MixedCache`] keeps (the selection can change without
/// an edit).
const MIXED_SECTIONS: usize = 8;

/// The paths one row section edits, their keyframe times ([`key_times`]),
/// their first 3D layer and, per attribute, the components that differ.
struct MixedSection {
    paths: Vec<PrimPath>,
    now: Time,
    times: Option<Vec<Time>>,
    first_3d: Option<Option<PrimPath>>,
    shared_kind: Option<Option<String>>,
    bits: std::collections::HashMap<String, u8>,
}

impl MixedCache {
    /// The section of `paths` at comp time `now`.
    fn section(&mut self, stage: &Stage, paths: &[PrimPath], now: Time) -> &mut MixedSection {
        let at = Some((stage.revision(), now));
        if self.at != at {
            self.at = at;
            self.sections.clear();
        }
        let i = match self.sections.iter().position(|s| s.paths == paths) {
            Some(i) => i,
            None => {
                if self.sections.len() == MIXED_SECTIONS {
                    self.sections.remove(0);
                }
                self.sections.push(MixedSection {
                    paths: paths.to_vec(),
                    now,
                    times: None,
                    first_3d: None,
                    shared_kind: None,
                    bits: Default::default(),
                });
                self.sections.len() - 1
            }
        };
        &mut self.sections[i]
    }
}

impl MixedSection {
    /// [`mixed`] for `attr`.
    fn bits(&mut self, stage: &Stage, attr: &str) -> u8 {
        if let Some(&bits) = self.bits.get(attr) {
            return bits;
        }
        let times = self
            .times
            .get_or_insert_with(|| key_times(stage, &self.paths, self.now));
        let bits = mixed(stage, &self.paths, times, attr);
        self.bits.insert(attr.to_owned(), bits);
        bits
    }

    /// The layer kind every one of the paths has, if they agree (a path
    /// that is not a layer has the kind "").
    fn shared_kind(&mut self, stage: &Stage) -> Option<String> {
        self.shared_kind
            .get_or_insert_with(|| {
                let mut kinds = self
                    .paths
                    .iter()
                    .map(|l| query::layer_kind(stage, l).unwrap_or_default());
                let first = kinds.next()?;
                kinds.all(|k| k == first).then_some(first)
            })
            .clone()
    }

    /// The first of the paths that is a 3D layer.
    fn first_3d(&mut self, stage: &Stage) -> Option<PrimPath> {
        self.first_3d
            .get_or_insert_with(|| self.paths.iter().find(|l| common::is_3d(stage, l)).cloned())
            .clone()
    }
}

/// The keyframe time of comp time `now` for each of `paths` ([`mixed`]'s
/// `times`): looked up once per row section, not once per row and path.
fn key_times(stage: &Stage, paths: &[PrimPath], now: Time) -> Vec<Time> {
    paths
        .iter()
        .map(|p| query::to_key_time(stage, p, now))
        .collect()
}

/// Which components of `attr` differ between `paths` (bit per component),
/// each sampled at its keyframe time in `times` ([`key_times`]).
fn mixed(stage: &Stage, paths: &[PrimPath], times: &[Time], attr: &str) -> u8 {
    let mut values = paths
        .iter()
        .zip(times)
        .map(|(p, &t)| query::sample_attr(stage, p, attr, t));
    let Some(first) = values.next().flatten() else {
        return 0;
    };
    let parts = |v: &Value| -> Option<Vec<f64>> {
        Some(match v {
            Value::Float(x) => vec![*x],
            Value::Int(x) => vec![*x as f64],
            Value::Vec2(a) => a.to_vec(),
            Value::Vec3(a) => a.to_vec(),
            _ => return None,
        })
    };
    let mut bits = 0u8;
    for v in values.flatten() {
        match (parts(&first), parts(&v)) {
            (Some(a), Some(b)) => {
                for (i, x) in a.iter().enumerate().take(8) {
                    if b.get(i).is_some_and(|y| (x - y).abs() > 1e-9) {
                        bits |= 1 << i;
                    }
                }
            }
            _ if v != first => bits |= 1,
            _ => {}
        }
    }
    bits
}

/// Set the attributes `attrs` of `paths` back to their defaults (one undo
/// step; on animated ones a keyframe at the current time, as AE's Reset).
fn reset(cx: &mut PanelContext<'_>, paths: &[PrimPath], attrs: &[&str], now: Time) {
    let stage = cx.stage;
    let edits: Vec<serde_json::Value> = paths
        .iter()
        .flat_map(|p| {
            let ty = stage.prim(p).and_then(|v| v.prim_type().cloned());
            attrs.iter().filter_map(move |a| {
                let value = bae_model::schema::attr_def(ty.as_ref()?, a)?
                    .default
                    .to_value()?;
                matches!(
                    value,
                    Value::Float(_) | Value::Int(_) | Value::Vec2(_) | Value::Vec3(_) | Value::Color(_)
                )
                .then(|| json!({"path": p, "attr": a, "time": query::to_key_time(stage, p, now), "value": value}))
            })
        })
        .collect();
    if !edits.is_empty() {
        cx.invoke_with("attr.set_many", json!({ "edits": edits }));
    }
}

fn set_paint(cx: &mut PanelContext<'_>, items: &[PrimPath], paint: Paint) {
    cx.invoke_with("shape.set_paint", json!({"items": items, "paint": paint}));
}

/// The paint menu's entries (AE 26: `Properties_Palette/Color_Menu`).
const PAINTS: [(Paint, &str); 4] = [
    (Paint::None, "None"),
    (Paint::Solid, "Solid Color"),
    (Paint::LinearGradient, "Linear Gradient"),
    (Paint::RadialGradient, "Radial Gradient"),
];

/// None's swatch: white with a red slash (AE).
fn paint_none(p: &egui::Painter, r: Rect) {
    p.rect_filled(r, 0.0, Color32::WHITE);
    p.line_segment(
        [
            r.left_bottom() + vec2(1.0, -1.0),
            r.right_top() + vec2(-1.0, 1.0),
        ],
        Stroke::new(1.5, Color32::from_rgb(0xe0, 0x30, 0x30)),
    );
    p.rect_stroke(
        r,
        0.0,
        Stroke::new(1.0, color::DIVIDER),
        egui::StrokeKind::Inside,
    );
}

/// Colors that differ across the picked shapes: a dash in a dark swatch
/// (AE).
fn paint_mixed(p: &egui::Painter, r: Rect) {
    p.rect_filled(r, 0.0, color::PANEL);
    p.rect_stroke(
        r,
        0.0,
        Stroke::new(1.0, color::TEXT),
        egui::StrokeKind::Inside,
    );
    p.hline(
        r.left() + 4.0..=r.right() - 4.0,
        r.center().y,
        Stroke::new(1.5, color::TEXT),
    );
}

/// A gradient item's number of color or opacity stops (`attr`).
fn count(stage: &Stage, item: &PrimPath, attr: &str, default: usize) -> usize {
    stage
        .prim(item)
        .and_then(|v| query::static_value(&v, attr))
        .and_then(|v| v.as_f64())
        .map_or(default, |n| n.max(0.0) as usize)
}

/// A gradient's colors left to right, along its midpoints' curves.
fn paint_gradient(p: &egui::Painter, r: Rect, g: &GradientColors) {
    // The gradient's own colors, whatever the skin.
    let mut mesh = theme::true_color_mesh(p.ctx());
    let mut ts = g.ramp_positions(15);
    ts.insert(0, 0.0);
    ts.push(1.0);
    ts.dedup();
    for t in ts {
        let [cr, cg, cb] = color_picker::to_8bit(g.color_at(t));
        let c = Color32::from_rgb(cr, cg, cb);
        let x = r.left() + r.width() * t as f32;
        let i = mesh.vertices.len() as u32;
        for y in [r.top(), r.bottom()] {
            mesh.vertices.push(theme::true_color_vertex(pos2(x, y), c));
        }
        if i >= 2 {
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i, i + 1);
        }
    }
    p.add(mesh);
    p.rect_stroke(
        r,
        0.0,
        Stroke::new(1.0, color::DIVIDER),
        egui::StrokeKind::Inside,
    );
}

/// A free path's row: its stopwatch and name; the path itself is edited in
/// the Timeline or the Composition panel (AE).
fn path_row(ui: &mut Ui, cx: &mut PanelContext<'_>, targets: &[PrimPath], now: Time) {
    let stage = cx.stage;
    let left = ui.max_rect().left();
    let size = vec2(ui.available_width(), PROP_ROW_H);
    let label = tr("Path");
    let row = ui.allocate_ui_with_layout(
        size,
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.set_min_size(size);
            let animated =
                query::attr_spec(stage, &targets[0], "path").is_some_and(|s| s.is_animated());
            common::goto(ui, left + PROP_STOPWATCH);
            let mut on = animated;
            if widgets::stopwatch_for(ui, &mut on, label).clicked() {
                for p in targets {
                    cx.invoke_with(
                        "attr.set_animated",
                        json!({"path": p, "attr": "path", "animated": !animated,
                            "time": query::to_key_time(stage, p, now)}),
                    );
                }
            }
            common::goto(ui, left + PROP_NAME);
            name(ui, label, left + PROP_VALUE - 4.0, cx, &targets[0], "path");
        },
    );
    row.response
        .on_hover_text(tr("Use the Timeline to edit individual paths"));
}

const CAPS: [(&str, Icon, &str); 3] = [
    ("butt", Icon::LineCapButt, "Butt Cap"),
    ("round", Icon::LineCapRound, "Round Cap"),
    ("projecting", Icon::LineCapProjecting, "Projecting Cap"),
];
const JOINS: [(&str, Icon, &str); 3] = [
    ("miter", Icon::LineJoinMiter, "Miter Join"),
    ("round", Icon::LineJoinRound, "Round Join"),
    ("bevel", Icon::LineJoinBevel, "Bevel Join"),
];

/// Line Cap / Line Join: three 24 pt buttons 25 apart, the current one lit
/// (AE 26).
#[allow(clippy::too_many_arguments)]
fn buttons_row(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    targets: &[PrimPath],
    attr: &str,
    label: &str,
    choices: &[(&str, Icon, &str); 3],
    now: Time,
) {
    let stage = cx.stage;
    let token = |p: &PrimPath| {
        stage
            .prim(p)
            .and_then(|v| query::static_value(&v, attr))
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| choices[0].0.to_owned())
    };
    let current = token(&targets[0]);
    let same = targets.iter().all(|t| token(t) == current);
    let left = ui.max_rect().left();
    let size = vec2(ui.available_width(), 25.0);
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Min), |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.set_min_size(size);
        common::goto(ui, left + PROP_NAME);
        let (r, _) =
            ui.allocate_exact_size(vec2(PROP_VALUE - PROP_NAME - 4.0, 24.0), Sense::hover());
        crate::origin::name_with_marker(ui, r, tr(label), color::TEXT, cx, &targets[0], attr);
        for (i, (value, icon, tip)) in choices.iter().enumerate() {
            common::goto(ui, left + PROP_VALUE + 25.0 * i as f32);
            let on = same && current == *value;
            let resp = icons::button(ui, *icon, 24.0, on)
                .labeled_toggle(egui::WidgetType::Button, tr(tip), on)
                .on_hover_text(tr(tip));
            if resp.clicked() && !on {
                common::apply_edit_with(
                    cx,
                    session,
                    &targets[0],
                    attr,
                    now,
                    common::Edit::Commit(Value::Enum((*value).into())),
                    &targets[1..],
                );
            }
        }
    });
}

/// Camera Settings (AE 26's gear button under Camera Options).
fn camera_settings_button(ui: &mut Ui, cx: &mut PanelContext<'_>) {
    let left = ui.max_rect().left();
    ui.horizontal(|ui| {
        common::goto(ui, left + PROP_TITLE + 6.0);
        let text = tr("Camera Settings");
        let galley = ui
            .painter()
            .layout_no_wrap(text.to_owned(), theme::body(), color::TEXT);
        let size = vec2(galley.size().x + 44.0, 26.0);
        let (r, resp) = ui.allocate_exact_size(size, Sense::click());
        let resp = resp.labeled(egui::WidgetType::Button, text);
        let p = ui.painter();
        let fill = if resp.hovered() {
            color::HOVER
        } else {
            color::PANEL
        };
        p.rect_filled(r, 4.0, fill);
        p.rect_stroke(
            r,
            4.0,
            Stroke::new(1.0, color::FIELD_BORDER),
            egui::StrokeKind::Inside,
        );
        let icon = Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), vec2(14.0, 14.0));
        icons::paint(p, icon, Icon::Settings, color::ICON);
        p.galley(
            pos2(r.left() + 30.0, r.center().y - galley.size().y / 2.0),
            galley,
            color::TEXT,
        );
        if resp.clicked() {
            cx.invoke(ids::CAMERA_SETTINGS);
        }
    });
}

/// A light's rows: Light Type, then its options (a falloff's radius and
/// distance only with a falloff, AE).
fn light_rows(stage: &Stage, light: &PrimPath) -> Vec<&'static str> {
    // Falloff can have keys: with one that is not None.
    let falls_off = stage.prim(light).is_some_and(|v| {
        let some = |v: &Value| v.as_str().is_some_and(|t| t != "none");
        v.attr("light:falloff").is_some_and(|a| {
            a.value.as_ref().is_some_and(some) || a.keyframes.values().any(|k| some(&k.value))
        })
    });
    std::iter::once("light:type")
        .chain(
            props::light_options(stage, light)
                .into_iter()
                .filter(|a| falls_off || !matches!(*a, "light:radius" | "light:falloff_distance")),
        )
        .collect()
}

// ---------------------------------------------------------------------------
// Layer Contents.

/// A group's transform (AE's order).
const SHAPE_TRANSFORM: &[&str] = &[
    "transform:anchor_point",
    "transform:position",
    "transform:scale",
    "transform:skew",
    "transform:skew_axis",
    "transform:rotation",
    "transform:opacity",
];

/// The kinds of shape items Shape Properties shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    Rect,
    Ellipse,
    Star,
    Path,
    Fill,
    Stroke,
}

impl Item {
    fn of(ty: &PrimType) -> Option<Item> {
        Some(if *ty == PrimType::RECT {
            Item::Rect
        } else if *ty == PrimType::ELLIPSE {
            Item::Ellipse
        } else if *ty == PrimType::STAR {
            Item::Star
        } else if *ty == PrimType::PATH {
            Item::Path
        } else if *ty == PrimType::FILL || *ty == PrimType::GRADIENT_FILL {
            Item::Fill
        } else if *ty == PrimType::STROKE || *ty == PrimType::GRADIENT_STROKE {
            Item::Stroke
        } else {
            return None;
        })
    }

    fn is_path(self) -> bool {
        matches!(self, Item::Rect | Item::Ellipse | Item::Star | Item::Path)
    }

    /// What Reset sets back.
    fn attrs(self) -> &'static [&'static str] {
        match self {
            Item::Rect => &["size", "roundness"],
            Item::Ellipse => &["size"],
            Item::Star => &["points", "rotation", "inner_radius", "outer_radius"],
            Item::Path => &[],
            Item::Fill => &["color"],
            Item::Stroke => &["color", "width"],
        }
    }
}

/// A picked group: the first item of each kind it holds directly, in order,
/// and how many of each.
struct Group {
    path: PrimPath,
    items: Vec<(Item, PrimPath)>,
    counts: Vec<(Item, usize)>,
}

impl Group {
    fn of(stage: &Stage, path: PrimPath) -> Group {
        let mut items: Vec<(Item, PrimPath)> = Vec::new();
        let mut counts: Vec<(Item, usize)> = Vec::new();
        for (ty, item) in direct_items(stage, &path) {
            let Some(kind) = Item::of(&ty) else {
                continue;
            };
            match counts.iter_mut().find(|(k, _)| *k == kind) {
                Some((_, n)) => *n += 1,
                None => {
                    counts.push((kind, 1));
                    items.push((kind, item));
                }
            }
        }
        Group {
            path,
            items,
            counts,
        }
    }

    fn has_path(&self) -> bool {
        self.items.iter().any(|(k, _)| k.is_path())
    }

    fn item(&self, kind: Item) -> Option<&PrimPath> {
        self.items.iter().find(|(k, _)| *k == kind).map(|(_, p)| p)
    }

    fn count(&self, kind: Item) -> usize {
        self.counts
            .iter()
            .find(|(k, _)| *k == kind)
            .map_or(0, |(_, n)| *n)
    }

    fn same_kinds(&self, other: &Group) -> bool {
        self.items.len() == other.items.len()
            && self.items.iter().all(|(k, _)| other.item(*k).is_some())
    }
}

/// The items directly in `group`'s contents (not in its sub-groups), with
/// their types.
fn direct_items(stage: &Stage, group: &PrimPath) -> Vec<(PrimType, PrimPath)> {
    fn walk(stage: &Stage, folder: &PrimPath, out: &mut Vec<(PrimType, PrimPath)>) {
        for c in stage.children(folder) {
            let Some(ty) = stage.prim(&c).and_then(|v| v.prim_type().cloned()) else {
                continue;
            };
            if ty == PrimType::FOLDER {
                walk(stage, &c, out);
            } else if ty != PrimType::SHAPE_GROUP {
                out.push((ty, c));
            }
        }
    }
    let mut out = Vec::new();
    if let Ok(contents) = group.child(query::CONTENTS) {
        walk(stage, &contents, &mut out);
    }
    out
}

/// The Timeline's row id of a shape group (see [`crate::session::group_prim`]).
fn group_id(layer: &PrimPath, group: &PrimPath) -> String {
    format!("{layer}#{group}")
}

/// The shape groups of `layers` picked in the Timeline or here.
fn selected_groups(stage: &Stage, session: &SharedSession, layers: &[PrimPath]) -> Vec<PrimPath> {
    let s = session.lock();
    let mut out = Vec::new();
    for id in &s.selected_groups {
        let Some(group) = crate::session::group_prim(id) else {
            continue;
        };
        let in_layers = layers.iter().any(|l| id.starts_with(&format!("{l}#")));
        if in_layers
            && stage
                .prim(&group)
                .is_some_and(|v| v.is_a(&PrimType::SHAPE_GROUP))
            && !out.contains(&group)
        {
            out.push(group);
        }
    }
    out
}

/// One row of the Layer Contents tree.
struct TreeRow {
    layer: PrimPath,
    /// None: the layer itself.
    group: Option<PrimPath>,
    depth: usize,
    /// A group with no path of its own (AE draws a folder).
    folder: bool,
    name: String,
    enabled: bool,
}

/// The rows of `layers`, kept until the project changes: looking through a layer of a thousand
/// groups takes longer than a frame has.
fn shown_rows(ui: &Ui, stage: &Stage, layers: &[PrimPath]) -> Arc<[TreeRow]> {
    type Kept = ((u64, usize, Vec<PrimPath>), Arc<[TreeRow]>);
    // (An older version that is looked at is another stage.)
    let key = (
        stage.revision(),
        std::ptr::from_ref(stage).addr(),
        layers.to_vec(),
    );
    let id = egui::Id::new("properties-contents-rows");
    if let Some((of, rows)) = ui.data(|d| d.get_temp::<Kept>(id))
        && of == key
    {
        return rows;
    }
    let mut rows = Vec::new();
    for layer in layers {
        tree_rows(stage, layer, &mut rows);
    }
    let rows: Arc<[TreeRow]> = rows.into();
    ui.data_mut(|d| d.insert_temp::<Kept>(id, (key, rows.clone())));
    rows
}

fn tree_rows(stage: &Stage, layer: &PrimPath, out: &mut Vec<TreeRow>) {
    fn walk(
        stage: &Stage,
        layer: &PrimPath,
        parent: &PrimPath,
        depth: usize,
        out: &mut Vec<TreeRow>,
    ) {
        for c in stage.children(parent) {
            let Some(view) = stage.prim(&c) else {
                continue;
            };
            if view.is_a(&PrimType::FOLDER) {
                walk(stage, layer, &c, depth, out);
            } else if view.is_a(&PrimType::SHAPE_GROUP) {
                let folder = !direct_items(stage, &c)
                    .iter()
                    .any(|(ty, _)| Item::of(ty).is_some_and(Item::is_path));
                out.push(TreeRow {
                    layer: layer.clone(),
                    group: Some(c.clone()),
                    depth,
                    folder,
                    name: query::display_name_of(stage, &c),
                    enabled: query::static_value(&view, "enabled").and_then(|v| v.as_bool())
                        != Some(false),
                });
                walk(stage, layer, &c, depth + 1, out);
            }
        }
    }
    let enabled = stage
        .prim(layer)
        .and_then(|v| query::static_value(&v, "enabled"))
        .and_then(|v| v.as_bool())
        != Some(false);
    out.push(TreeRow {
        layer: layer.clone(),
        group: None,
        depth: 0,
        folder: false,
        name: query::display_name_of(stage, layer),
        enabled,
    });
    if let Ok(contents) = layer.child(query::CONTENTS) {
        walk(stage, layer, &contents, 1, out);
    }
}

/// AE 26's Layer Contents: each selected shape layer and its groups (not
/// their paths, fills or strokes) in a dark well, with eyes. Picking a group
/// selects it in the Timeline too; Cmd/Ctrl-click adds or removes one,
/// Shift-click a run; the layer's row picks no group.
fn contents_tree(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    layers: &[PrimPath],
) {
    let rows = shown_rows(ui, cx.stage, layers);
    let left = ui.max_rect().left();
    let (well, _) = ui.allocate_exact_size(vec2(ui.available_width(), TREE_H), Sense::hover());
    let well = Rect::from_min_max(
        pos2(left + TREE_LEFT, well.top()),
        pos2(well.right() - TREE_RIGHT, well.bottom()),
    );
    ui.painter().rect_filled(well, 4.0, color::FIELD);
    let picked: Vec<String> = session.lock().selected_groups.clone();
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(well.shrink2(vec2(0.0, 1.0)))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical()
        .id_salt("properties-contents")
        .auto_shrink([false, false])
        .show_rows(&mut child, TREE_ROW, rows.len(), |ui, shown| {
            for i in shown {
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), TREE_ROW), Sense::hover());
                let r = Rect::from_min_size(r.min, vec2(r.width(), TREE_ROW - 1.0));
                tree_row(ui, cx, session, &rows, i, &picked, r, well.left());
            }
        });
}

#[allow(clippy::too_many_arguments)]
fn tree_row(
    ui: &Ui,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    rows: &[TreeRow],
    i: usize,
    picked: &[String],
    r: Rect,
    left: f32,
) {
    let row = &rows[i];
    let id = row.group.as_ref().map(|g| group_id(&row.layer, g));
    let layer_has_pick = picked.iter().any(|p| {
        p.starts_with(&format!("{}#", row.layer)) && crate::session::group_prim(p).is_some()
    });
    let selected = match &id {
        Some(id) => picked.contains(id),
        None => !layer_has_pick,
    };
    let highlight = Rect::from_min_max(
        pos2(left + TREE_HIGHLIGHT, r.top()),
        pos2(r.right() - 2.0, r.bottom()),
    );
    let resp = ui
        .interact(highlight, ui.id().with(("tree-row", i)), Sense::click())
        .labeled_toggle(egui::WidgetType::SelectableLabel, &row.name, selected);
    let p = ui.painter();
    let mut text = color::TEXT;
    let mut icon_color = color::ICON;
    if row.group.is_none() && selected {
        p.rect_filled(highlight, 3.0, TREE_ROOT_SELECTED);
        text = color::NAME_TEXT;
        // AE's dim icon on its light field; a skin's field may be dark.
        icon_color = if bae_ui::theme::active_skin().is_some() {
            color::NAME_TEXT
        } else {
            TREE_ROOT_ICON
        };
    } else if selected {
        p.rect_filled(highlight, 3.0, color::ROW_SELECTED);
    } else if row.group.is_none() {
        // The layer stays outlined while its groups are picked (AE).
        p.rect_filled(highlight, 3.0, color::ROW_SELECTED);
        p.rect_stroke(
            highlight,
            3.0,
            Stroke::new(2.0, TREE_ROOT_SELECTED),
            egui::StrokeKind::Inside,
        );
    }
    if row.group.is_none() && !selected {
        icon_color = TREE_ROOT_ICON;
    }
    let indent = TREE_INDENT * row.depth as f32;
    let icon = Rect::from_center_size(
        pos2(left + TREE_ICON + indent, r.center().y),
        vec2(12.0, 12.0),
    );
    let kind = if row.folder { Icon::Folder } else { Icon::Star };
    icons::paint(p, icon, kind, icon_color);
    ui.interact(icon, ui.id().with(("tree-icon", i)), Sense::hover())
        .on_hover_text(tr("Shape or Container Type"));
    widgets::clipped_text(
        p,
        pos2(left + TREE_NAME + indent, r.center().y),
        &row.name,
        theme::body(),
        text,
        (r.right() - left - TREE_NAME - indent - 4.0).max(0.0),
    );
    // The eye.
    let eye = Rect::from_center_size(pos2(left + TREE_EYE, r.center().y), vec2(14.0, 14.0));
    let eye_resp = ui
        .interact(eye, ui.id().with(("tree-eye", i)), Sense::click())
        .labeled_toggle(
            egui::WidgetType::Checkbox,
            tr("Turn a shape on or off"),
            row.enabled,
        )
        .on_hover_text(tr("Turn a shape on or off"));
    if row.enabled {
        icons::paint(ui.painter(), eye.shrink(1.0), Icon::Eye, color::ICON);
    }
    if eye_resp.clicked() {
        match &row.group {
            Some(g) => cx.invoke_with(
                "attr.set",
                json!({"path": g, "attr": "enabled", "value": Value::Bool(!row.enabled)}),
            ),
            None => cx.invoke_with(
                "layer.set_attr",
                json!({"layers": [row.layer], "attr": "enabled", "value": Value::Bool(!row.enabled)}),
            ),
        }
    }
    if !resp.clicked() {
        return;
    }
    let mods = ui.input(|inp| inp.modifiers);
    let mut s = session.lock();
    let Some(id) = id else {
        // The layer's row: none of its groups.
        let prefix = format!("{}#", row.layer);
        s.selected_groups.retain(|g| !g.starts_with(&prefix));
        return;
    };
    if mods.command {
        if let Some(at) = s.selected_groups.iter().position(|g| *g == id) {
            s.selected_groups.remove(at);
        } else {
            s.selected_groups.push(id);
        }
    } else if mods.shift
        && let Some(anchor) = rows.iter().position(|r| {
            r.group
                .as_ref()
                .is_some_and(|g| s.selected_groups.last() == Some(&group_id(&r.layer, g)))
        })
    {
        let (a, b) = if anchor <= i {
            (anchor, i)
        } else {
            (i, anchor)
        };
        for r in &rows[a..=b] {
            if let Some(g) = &r.group {
                let gid = group_id(&r.layer, g);
                if !s.selected_groups.contains(&gid) {
                    s.selected_groups.push(gid);
                }
            }
        }
    } else {
        s.selected_groups = vec![id];
        s.selected_props.clear();
    }
}

/// The Chinese strings of this panel (AE 26's zh_CN terms:
/// `$$$/AE/Selectron/...`, `Properties_Palette/Color_Menu`).
pub(super) const ZH: &[(&str, &str)] = &[
    ("Shape Properties", "形状属性"),
    ("Shape Transform", "形状变换"),
    ("Group Transform", "组变换"),
    ("Multiple path types", "多种路径类型"),
    ("Turn a shape on or off", "打开或关闭形状"),
    ("Shape or Container Type", "形状或容器类型"),
    (
        "Use the Timeline to edit individual paths",
        "使用时间轴编辑单个路径",
    ),
    (
        "Selected Shape(s) have multiple '@0' properties,\nuse the Timeline to edit any additional '@0' properties.",
        "所选形状具有多个“@0”属性，\n请使用时间轴编辑任何其他“@0”属性。",
    ),
    ("Line Cap", "线段端点"),
    ("Butt Cap", "平头"),
    ("Round Cap", "圆角"),
    ("Projecting Cap", "投影"),
    ("Polygon", "多边形"),
    ("Change Color Type", "更改颜色类型"),
    // Text sections ($$$/AE/Selectron/Layer/...).
    ("Text Animation", "文本动画"),
    ("Add Animator", "添加 Animator"),
    ("More", "更多"),
    ("Less", "更少"),
    ("Show more properties", "显示更多属性"),
    ("Show fewer properties", "显示更少的属性"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{AttrSpec, AuthorId, Keyframe, Op};

    fn set(stage: &mut Stage, path: &PrimPath, attr: &str, spec: AttrSpec) {
        stage
            .transact(&AuthorId::new("user:test").unwrap(), "set", |tx| {
                tx.apply(Op::SetAttr {
                    path: path.clone(),
                    attr: attr.into(),
                    spec: Some(spec),
                })
            })
            .unwrap();
    }

    /// What the Properties panel keeps for a selection is what working it
    /// out again gives: at other times, after edits, with a 3D layer.
    #[test]
    fn kept_mixed_values_are_the_ones_worked_out_again() {
        let mut stage = Stage::new();
        let p = |s: &str| PrimPath::new(s).unwrap();
        let layers: Vec<PrimPath> = ["a", "b", "c"]
            .iter()
            .map(|n| p(&format!("/comps/main/layers/{n}")))
            .collect();
        stage
            .transact(&AuthorId::new("user:test").unwrap(), "build", |tx| {
                for (path, ty) in [
                    ("/comps", PrimType::FOLDER),
                    ("/comps/main", PrimType::COMP),
                    ("/comps/main/layers", PrimType::FOLDER),
                ] {
                    tx.apply(Op::CreatePrim {
                        path: p(path),
                        specifier: Default::default(),
                        prim_type: Some(ty),
                        index: None,
                    })?;
                }
                for l in &layers {
                    tx.apply(Op::CreatePrim {
                        path: l.clone(),
                        specifier: Default::default(),
                        prim_type: Some(PrimType::LAYER),
                        index: None,
                    })?;
                    tx.apply(Op::SetAttr {
                        path: l.clone(),
                        attr: "kind".into(),
                        spec: Some(AttrSpec::with_value(Value::Enum("solid".into()))),
                    })?;
                }
                Ok::<_, bae_model::ModelError>(())
            })
            .unwrap();
        let at = |x: f64, y: f64| AttrSpec::with_value(Value::Vec3([x, y, 0.0]));
        set(&mut stage, &layers[0], "transform:position", at(0.0, 0.0));
        set(&mut stage, &layers[1], "transform:position", at(0.0, 5.0));
        let mut keyed = AttrSpec::default();
        keyed
            .keyframes
            .insert(Time::ZERO, Keyframe::linear(Value::Vec3([0.0; 3])));
        keyed.keyframes.insert(
            Time::from_seconds(1.0),
            Keyframe::linear(Value::Vec3([10.0, 0.0, 0.0])),
        );
        set(&mut stage, &layers[2], "transform:position", keyed);

        let mut cache = MixedCache::default();
        let mut check = |stage: &Stage, now: Time| -> u8 {
            for attr in [
                "transform:position",
                "transform:rotation",
                "transform:opacity",
            ] {
                let fresh = mixed(stage, &layers, &key_times(stage, &layers, now), attr);
                // Twice: worked out, then kept.
                for _ in 0..2 {
                    let kept = cache.section(stage, &layers, now).bits(stage, attr);
                    assert_eq!(kept, fresh, "{attr} at {now:?}");
                }
            }
            cache
                .section(stage, &layers, now)
                .bits(stage, "transform:position")
        };
        assert_eq!(check(&stage, Time::ZERO), 0b10, "y differs");
        assert_eq!(check(&stage, Time::from_seconds(0.5)), 0b11, "x too");
        set(&mut stage, &layers[1], "transform:position", at(0.0, 0.0));
        assert_eq!(check(&stage, Time::ZERO), 0, "the same after the edit");
        assert_eq!(check(&stage, Time::from_seconds(0.5)), 0b01);

        let now = Time::ZERO;
        assert_eq!(
            cache.section(&stage, &layers, now).shared_kind(&stage),
            Some("solid".to_owned())
        );
        assert_eq!(cache.section(&stage, &layers, now).first_3d(&stage), None);
        set(
            &mut stage,
            &layers[2],
            "three_d",
            AttrSpec::with_value(Value::Bool(true)),
        );
        assert_eq!(
            cache.section(&stage, &layers, now).first_3d(&stage),
            Some(layers[2].clone())
        );
    }
}
