//! Timeline context menus.

use crate::catalog::{self, Node};
use bae_model::ColdSort as _;

use super::*;

/// Keyframe Assistant ▸, as in Animation ▸ Keyframe Assistant (the command catalog).
pub(crate) fn keyframe_assistant_menu(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    _session: &SharedSession,
) {
    if let Some(n) = catalog_entry("Animation", "Keyframe Assistant") {
        catalog_node(ui, cx, n);
    }
}

/// Where a property's right-click menu opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuPlace {
    Timeline,
    EffectControls,
}

/// A property name's right-click menu (AE 26: Anchor Point and Position show
/// the same 15 entries): title (`None`: a separator) and whether it is enabled
/// for `attr` of `path` at keyframe time `key_now`. In Effect Controls (AE
/// 26.2, measured) the third entry reads Edit Properties…, Reveal in Timeline
/// takes Reveal in Effect Controls' place, and the expression entries need an
/// expression.
pub(crate) fn property_menu_entries(
    stage: &Stage,
    path: &PrimPath,
    attr: &str,
    key_now: Time,
    place: MenuPlace,
) -> Vec<(Option<&'static str>, bool)> {
    let spec = query::attr_spec(stage, path, attr);
    let keys: Vec<Time> = spec
        .map(|s| s.keyframes.keys().copied().collect())
        .unwrap_or_default();
    let on_layer = query::is_layer(stage, path);
    let animatable = bae_model::essential::media_property(stage, path, attr).is_none()
        && stage
            .prim(path)
            .is_some_and(|v| bae_model::schema::is_animatable(v.prim_type(), attr));
    let slider = crate::effects::param_of(stage, path, attr)
        .is_some_and(|(_, p)| matches!(p.kind, bae_model::effect::ParamKind::Slider { .. }));
    let edit_value = on_layer && crate::dialogs::TransformKind::of_attr(attr).is_some() || slider;
    let separable = on_layer
        && matches!(
            attr,
            "transform:position"
                | "transform:position_x"
                | "transform:position_y"
                | "transform:position_z"
                | "transform:anchor_point"
        );
    let effect = crate::effects::layer_of(path).is_some();
    let publishable = bae_motion::essential::comp_of(stage, path)
        .is_some_and(|comp| crate::essential_graphics::can_add(stage, &comp, path, attr));
    let in_controls = place == MenuPlace::EffectControls;
    let expression = spec.is_some_and(|s| s.expression.is_some());
    vec![
        (Some("Edit Value..."), edit_value),
        // Essential Graphics properties (not built): greyed, as AE greys it here.
        (
            Some(if in_controls {
                "Edit Properties..."
            } else {
                "Edit Property..."
            }),
            false,
        ),
        (Some("Separate Dimensions"), separable),
        (None, true),
        (Some("Add Keyframe"), animatable),
        (Some("Remove All Keyframes"), !keys.is_empty()),
        (Some("Previous Keyframe"), keys.iter().any(|t| *t < key_now)),
        (Some("Next Keyframe"), keys.iter().any(|t| *t > key_now)),
        (None, true),
        (Some("Reset"), animatable),
        (
            Some("Edit Expression"),
            animatable && (expression || !in_controls),
        ),
        (Some("Copy Expression Only"), expression || !in_controls),
        if in_controls {
            (Some("Reveal in Timeline"), true)
        } else {
            (Some("Reveal in Effect Controls"), effect)
        },
        (Some("Keyframe Assistant"), !in_controls),
        (Some("Add Property to Essential Graphics"), publishable),
    ]
}

/// The Parent & Link column's right-click menu (AE 26): the parent list itself,
/// `items[0]` None and then the comp's layers, the current parent (`current`)
/// checked and the layer itself (`own`) greyed. Returns the picked index.
pub(crate) fn parent_menu(
    ui: &mut Ui,
    items: &[&str],
    current: usize,
    own: usize,
) -> Option<usize> {
    use bae_ui::native_menu::{Outcome, instead_of_popup};
    // A small floating panel window it does not fit in: a system menu.
    let at = menu_at(ui);
    let lines = || parent_menu_lines(items, current, own);
    match instead_of_popup(ui, ui.id(), at, lines) {
        Outcome::Draw => {}
        outcome => return widgets::list_choice(ui, outcome),
    }
    let mut picked = None;
    for (i, item) in items.iter().enumerate() {
        if i == 1 {
            ui.separator();
        }
        let mut on = i == current;
        let resp = ui
            .add_enabled_ui(i != own, |ui| widgets::checkbox(ui, &mut on, item))
            .inner;
        if resp.clicked() {
            picked = Some(i);
            ui.close();
        }
    }
    picked
}

/// Where a right-click menu shown as a system menu opens: at the pointer.
pub(crate) fn menu_at(ui: &Ui) -> egui::Pos2 {
    ui.ctx()
        .input(|i| i.pointer.interact_pos())
        .unwrap_or(ui.min_rect().min)
}

/// [`parent_menu`] as system menu lines (tagged with their index).
pub(crate) fn parent_menu_lines(
    items: &[&str],
    current: usize,
    own: usize,
) -> Vec<bae_ui::native_menu::Item> {
    use bae_ui::native_menu::Item;
    let mut lines = Vec::new();
    for (i, item) in items.iter().enumerate() {
        if i == 1 {
            lines.push(Item::Separator);
        }
        lines.push(Item::tagged(*item, i != own, i.to_string()).checked(i == current));
    }
    lines
}

/// A property name's right-click menu ([`property_menu_entries`]) for `attr` of
/// `path` at comp time `now`; a right-click on its value shows it too.
pub(crate) fn property_menu(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    path: &PrimPath,
    attr: &str,
    now: Time,
    place: MenuPlace,
) {
    use bae_ui::native_menu::{Item, Outcome, instead_of_popup};
    let stage = cx.stage;
    let key_now = query::to_key_time(stage, path, now);
    let entries = property_menu_entries(stage, path, attr, key_now, place);
    // A small floating panel window it does not fit in: a system menu.
    let at = ui
        .ctx()
        .input(|i| i.pointer.interact_pos())
        .unwrap_or(ui.min_rect().min);
    let lines = || {
        entries
            .iter()
            .map(|(title, enabled)| match *title {
                None => Item::Separator,
                Some("Keyframe Assistant") => Item::Submenu {
                    label: tr("Keyframe Assistant").to_owned(),
                    enabled: *enabled,
                    items: crate::context_menu::native_submenu(cx, "Animation/Keyframe Assistant"),
                },
                Some(title) => Item::tagged(tr(title), *enabled, title),
            })
            .collect()
    };
    let mut chosen = None;
    match instead_of_popup(ui, ui.id(), at, lines) {
        Outcome::Waiting => return,
        Outcome::Dismissed => {
            ui.close();
            return;
        }
        Outcome::Chosen(c) => {
            ui.close();
            if let Some(inv) = c.invocation {
                cx.invoke_with(&inv.id, inv.params);
                return;
            }
            chosen = entries
                .iter()
                .filter_map(|(t, _)| *t)
                .find(|t| c.tag.as_deref() == Some(*t));
        }
        Outcome::Draw => {
            for (title, enabled) in &entries {
                let Some(title) = *title else {
                    ui.separator();
                    continue;
                };
                if title == "Keyframe Assistant" {
                    ui.add_enabled_ui(*enabled, |ui| {
                        common::submenu(ui, tr(title), &mut |ui| {
                            keyframe_assistant_menu(ui, cx, session);
                        });
                    });
                    continue;
                }
                if ui
                    .add_enabled(*enabled, egui::Button::new(tr(title)))
                    .clicked()
                {
                    ui.close();
                    chosen = Some(title);
                }
            }
        }
    }
    if let Some(title) = chosen {
        run_property_entry(cx, session, path, attr, now, key_now, title);
    }
}

/// Runs the entry `title` of a property's right-click menu.
fn run_property_entry(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    path: &PrimPath,
    attr: &str,
    now: Time,
    key_now: Time,
    title: &str,
) {
    let stage = cx.stage;
    let spec = query::attr_spec(stage, path, attr)
        .cloned()
        .unwrap_or_default();
    match title {
        "Edit Value..." if crate::effects::param_of(stage, path, attr).is_some() => {
            if let Some((match_name, param)) = crate::effects::param_of(stage, path, attr) {
                let title = crate::effects::param_label(&match_name, &param);
                crate::dialogs::slider_value(cx, path, &param, title, now);
            }
        }
        "Edit Value..." => {
            if let (Some(kind), Some(info)) = (
                crate::dialogs::TransformKind::of_attr(attr),
                common::active_comp(stage, session),
            ) {
                let layers = [path.clone()];
                crate::dialogs::transform_value(cx, &info.path, &layers, now, kind, Some(attr));
            }
        }
        "Separate Dimensions" => {
            let separated = bae_motion::dimensions::is_separated(stage, path);
            cx.invoke_with(
                "transform.separate_dimensions",
                json!({"layers": [path], "separated": !separated}),
            );
        }
        "Add Keyframe" => {
            if spec.is_animated() {
                let value =
                    common::current_value(&mut bae_anim::Evaluator::new(), stage, path, attr, now);
                if let Some(value) = value {
                    cx.invoke_with(
                        "attr.set_at",
                        json!({"path": path, "attr": attr, "time": key_now, "value": value}),
                    );
                }
            } else {
                cx.invoke_with(
                    "attr.set_animated",
                    json!({"path": path, "attr": attr, "animated": true, "time": key_now}),
                );
            }
        }
        "Remove All Keyframes" => {
            cx.invoke_with(
                "attr.set_animated",
                json!({"path": path, "attr": attr, "animated": false, "time": key_now}),
            );
        }
        "Previous Keyframe" | "Next Keyframe" => {
            let target = if title == "Previous Keyframe" {
                spec.keyframes
                    .keys()
                    .copied()
                    .filter(|t| *t < key_now)
                    .max()
            } else {
                spec.keyframes.keys().copied().find(|t| *t > key_now)
            };
            if let (Some(t), Some(info)) = (target, common::active_comp(stage, session)) {
                session
                    .lock()
                    .set_time(&info, query::to_comp_time(stage, path, t));
            }
        }
        // An Essential Property: back to the pre-comp's own value.
        "Reset" if attr.starts_with(bae_model::essential::OVERRIDE_PREFIX) => {
            cx.invoke_with("attr.clear", json!({"path": path, "attr": attr}));
        }
        "Add Property to Essential Graphics" => {
            let ty = stage.prim(path).and_then(|v| v.prim_type().cloned());
            let label = common::attr_label(ty.as_ref(), attr, false);
            crate::essential_graphics::add_from_timeline(cx, session, path, attr, &label);
        }
        "Reset" => {
            let default = stage
                .prim(path)
                .and_then(|v| v.prim_type().cloned())
                .and_then(|t| bae_model::schema::attr_def(&t, attr))
                .and_then(|d| d.default.to_value());
            if let Some(value) = default {
                cx.invoke_with(
                    "attr.set_at",
                    json!({"path": path, "attr": attr, "time": key_now, "value": value}),
                );
            }
        }
        "Edit Expression" => {
            session.lock().edit_expression(path, attr);
            if spec.expression.is_none() {
                cx.invoke_with(
                    "attr.set_expression",
                    json!({"path": path, "attr": attr,
                               "source": crate::expr::default_expression(stage, path, attr)}),
                );
            }
        }
        "Copy Expression Only" => {
            let clip =
                crate::expr::copy_expressions(stage, &[(path.clone(), attr.to_owned())], &[]);
            if !clip.is_empty() {
                let mut s = session.lock();
                s.info.note = Some((
                    s.selected_layers.clone(),
                    crate::ae_panels::info::expressions_note(false, clip.len()),
                ));
                s.set_expression_clipboard(clip);
            }
        }
        "Reveal in Timeline" => {
            crate::essential_graphics::reveal(cx, session, path, attr);
        }
        "Reveal in Effect Controls" => {
            if let Some(layer) = crate::effects::layer_of(path) {
                {
                    let mut s = session.lock();
                    s.selected_layers = vec![layer.clone()];
                    s.select_effects(vec![path.clone()]);
                }
                crate::effects::open_controls(cx, &layer);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Menus from the command catalog (`crate::catalog`): the same entries, action ids
// and greying as the menu bar.

/// The entry titled `title` directly in the top-level menu `top`.
pub(crate) fn catalog_entry(top: &str, title: &str) -> Option<&'static Node> {
    let (_, nodes) = catalog::menus().iter().find(|(t, _)| *t == top)?;
    nodes.iter().find(|n| match n {
        Node::Item(it) => it.title == title,
        Node::Submenu(s) => s.title == title,
        _ => false,
    })
}

/// The entries of a menu of modes: title and token.
pub(super) fn modes_in(nodes: &[Node]) -> Vec<(&'static str, String)> {
    let mode = |n: &Node| {
        let Node::Item(it) = n else { return None };
        let params: serde_json::Value = serde_json::from_str(it.params).ok()?;
        Some((it.title, params["mode"].as_str()?.to_owned()))
    };
    nodes.iter().filter_map(mode).collect()
}

/// AE's title of a catalog item on this platform.
pub(crate) fn menu_title(title: &'static str) -> &'static str {
    match title {
        "Reveal in Explorer" if cfg!(target_os = "macos") => "Reveal in Finder",
        t => t,
    }
}

/// Catalog entries as menu entries. AE sorts the marked items of a group by their
/// localized title.
pub(crate) fn catalog_nodes(ui: &mut Ui, cx: &mut PanelContext<'_>, nodes: &'static [Node]) {
    let mut i = 0;
    while i < nodes.len() {
        if matches!(&nodes[i], Node::Item(it) if it.sorted) {
            let mut run: Vec<&'static catalog::Item> = Vec::new();
            while let Some(Node::Item(it)) = nodes
                .get(i)
                .filter(|n| matches!(n, Node::Item(it) if it.sorted))
            {
                run.push(it);
                i += 1;
            }
            run.cold_sort_by(|a, b| tr(a.title).cmp(tr(b.title)));
            for it in run {
                catalog_item(ui, cx, it);
            }
            continue;
        }
        catalog_node(ui, cx, &nodes[i]);
        i += 1;
    }
}

/// One catalog entry: an item runs its action (greyed until its command works), a
/// submenu opens.
pub(crate) fn catalog_node(ui: &mut Ui, cx: &mut PanelContext<'_>, node: &'static Node) {
    match node {
        Node::Item(it) => catalog_item(ui, cx, it),
        Node::Separator => {
            ui.separator();
        }
        Node::Submenu(s) if s.platform.current() => {
            if s.title == "Layer Styles" {
                common::submenu(ui, tr(s.title), &mut |ui| {
                    crate::layer_styles::context_menu(ui, cx)
                });
            } else if s.children.is_empty() {
                ui.add_enabled(false, egui::Button::new(tr(s.title)));
            } else {
                common::submenu(ui, tr(s.title), &mut |ui| catalog_nodes(ui, cx, s.children));
            }
        }
        Node::Submenu(_) => {}
        Node::Effects => crate::effects::layer_menu(ui, cx),
    }
}

fn catalog_item(ui: &mut Ui, cx: &mut PanelContext<'_>, it: &'static catalog::Item) {
    // Run-time lists (recent files …) are filled elsewhere.
    if !it.platform.current() || it.status == catalog::Status::Dynamic {
        return;
    }
    let enabled = crate::context_menu::runs(cx, it);
    let title = tr(menu_title(it.title));
    let mut line = ui.add_enabled(enabled, egui::Button::new(title));
    // A switch that is on has a mark, as in the menu bar (AE). There is room for it before
    // every line.
    if let Some(on) = crate::menus::is_checked(cx.stage, cx.resources, it) {
        line = line.labeled_toggle(egui::WidgetType::Button, title, on);
        if on {
            let center = line.rect.left_center() + egui::vec2(1.0, 0.0);
            let mark = egui::Rect::from_center_size(center, egui::vec2(12.0, 12.0));
            let color = ui.visuals().text_color();
            bae_ui::widgets::paint_check(ui.painter(), mark, color);
        }
    }
    if line.clicked() {
        let params = if it.params.is_empty() {
            json!({})
        } else {
            serde_json::from_str(it.params).unwrap_or_else(|_| json!({}))
        };
        cx.invoke_with(it.action, params);
        ui.close();
    }
}

/// What the layer menu asks the Timeline to do itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LayerMenuOut {
    Rename,
}

/// Right-click on a layer (its name or bar): AE's layer context menu, the same
/// table as the Composition panel's (`context_menu::VIEWER_LAYER`).
pub(crate) fn layer_menu(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    layer: &PrimPath,
) -> Option<LayerMenuOut> {
    let mut off = Vec::new();
    if query::is_locked(cx.stage, layer) {
        off.push("Rename");
    }
    if crate::essential_graphics::media_to_add(cx.stage, session).is_empty() {
        off.push(crate::context_menu::ADD_MEDIA);
    }
    use crate::artwork::follow;
    let entries = match follow::is_selected(cx, session) {
        true => crate::context_menu::VIEWER_LAYER_LINKED,
        false => crate::context_menu::VIEWER_LAYER,
    };
    off.extend(follow::off(cx, session));
    match crate::context_menu::show_with(ui, cx, entries, &off) {
        Some("Rename") => return Some(LayerMenuOut::Rename),
        Some(crate::context_menu::ADD_MEDIA) => crate::essential_graphics::add_media(cx, session),
        Some("Invert Selection") => invert_layer_selection(cx.stage, session, layer),
        Some("Select Children") => select_children(cx.stage, session),
        Some(title) => _ = follow::chosen(cx, session, title),
        None => {}
    }
    None
}

/// Invert Selection: the comp's other unlocked layers become the selection.
pub(crate) fn invert_layer_selection(stage: &Stage, session: &SharedSession, layer: &PrimPath) {
    let Some(comp) = query::owning_comp(stage, layer) else {
        return;
    };
    let mut s = session.lock();
    let selected = s.selected_layers.clone();
    s.selected_layers = query::comp_layers(stage, &comp)
        .into_iter()
        .filter(|l| !selected.contains(l) && !query::is_locked(stage, l))
        .collect();
    s.selected_keys.clear();
}

/// Select Children: adds every layer parented (directly or further down) to a
/// selected layer.
pub(crate) fn select_children(stage: &Stage, session: &SharedSession) {
    let mut s = session.lock();
    let Some(comp) = s
        .selected_layers
        .first()
        .and_then(|l| query::owning_comp(stage, l))
    else {
        return;
    };
    let layers = query::comp_layers(stage, &comp);
    let parent_of = |l: &PrimPath| {
        stage
            .prim(l)
            .and_then(|v| v.value("parent").and_then(|v| v.as_prim_ref()).cloned())
    };
    loop {
        let more: Vec<PrimPath> = layers
            .iter()
            .filter(|l| {
                !s.selected_layers.contains(l)
                    && !query::is_locked(stage, l)
                    && parent_of(l).is_some_and(|p| s.selected_layers.contains(&p))
            })
            .cloned()
            .collect();
        if more.is_empty() {
            break;
        }
        s.selected_layers.extend(more);
    }
}

/// Which keyframes "Select … Keyframes" picks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Related {
    /// Same value.
    Equal,
    /// Before the clicked keyframe.
    Previous,
    /// After the clicked keyframe.
    Following,
}

/// Select Equal / Previous / Following Keyframes (AE-ANI-029): keyframes of the
/// clicked keyframe's property, the clicked one included.
pub(crate) fn select_related(
    stage: &Stage,
    session: &SharedSession,
    clicked: &KeyRef,
    related: Related,
) {
    let Some(spec) = query::attr_spec(stage, &clicked.path, &clicked.attr) else {
        return;
    };
    let Some(value) = spec.keyframes.get(&clicked.time).map(|k| &k.value) else {
        return;
    };
    session.lock().selected_keys = spec
        .keyframes
        .iter()
        .filter(|(t, k)| match related {
            Related::Equal => k.value == *value,
            Related::Previous => **t <= clicked.time,
            Related::Following => **t >= clicked.time,
        })
        .map(|(t, _)| KeyRef::new(clicked.path.clone(), clicked.attr.as_str(), *t))
        .collect();
}

/// Whether Rove Across Time applies to `keys` (spatial keyframes that are not the
/// first or last of their property, dimensions not separated), and whether they
/// all rove now.
pub(crate) fn rove_state(stage: &Stage, keys: &[KeyRef]) -> (bool, bool) {
    if keys.is_empty() {
        return (false, false);
    }
    let mut all = true;
    for k in keys {
        let Some(spec) = query::attr_spec(stage, &k.path, &k.attr) else {
            return (false, false);
        };
        let first = spec.keyframes.keys().next() == Some(&k.time);
        let last = spec.keyframes.keys().next_back() == Some(&k.time);
        let Some(kf) = spec.keyframes.get(&k.time) else {
            return (false, false);
        };
        let spatial = bae_anim::schema::curve_kind(&k.attr, spec) == bae_anim::CurveKind::Spatial;
        if first || last || !spatial {
            return (false, false);
        }
        all &= kf.flags.roving;
    }
    (true, all)
}

/// Right-click on a keyframe: AE 26's keyframe context menu (the layer-bar
/// keyframes, the Graph Editor's keyframes and its Edit Selected Keyframes button).
/// `clicked` is the keyframe the value, Go To and Select … items start from.
pub(crate) fn key_menu(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    clicked: &KeyRef,
) {
    use bae_ui::native_menu::{Outcome, instead_of_popup};
    let state = KeyMenu::of(cx.stage, session, clicked);
    // A small floating panel window it does not fit in: a system menu.
    let lines = || key_menu_lines(cx, &state);
    match instead_of_popup(ui, ui.id(), menu_at(ui), lines) {
        Outcome::Draw => {}
        Outcome::Waiting => return,
        Outcome::Dismissed => {
            ui.close();
            return;
        }
        Outcome::Chosen(c) => {
            ui.close();
            if let Some(inv) = c.invocation {
                cx.invoke_with(&inv.id, inv.params);
            } else if let Some(tag) = c.tag {
                run_key_entry(cx, session, clicked, &tag);
            }
            return;
        }
    }
    let KeyMenu {
        value,
        editable,
        current,
        related,
        can_rove,
        roving,
    } = state;
    let mut chosen: Option<String> = None;
    ui.add_enabled(false, egui::Button::new(value));
    if ui
        .add_enabled(editable, egui::Button::new(tr("Edit Value...")))
        .clicked()
    {
        chosen = Some("edit_value".into());
    }
    if ui.button(tr("Go To Keyframe Time")).clicked() {
        chosen = Some("go_to".into());
    }
    ui.separator();
    common::submenu(ui, tr("Label"), &mut |ui| {
        label_menu(ui, current, &mut chosen)
    });
    if let Some(n) = catalog_entry("Edit", "Select Keyframe Label Group") {
        catalog_node(ui, cx, n);
    }
    ui.separator();
    for (title, tag, enabled) in related {
        if ui
            .add_enabled(enabled, egui::Button::new(tr(title)))
            .clicked()
        {
            chosen = Some(tag.into());
        }
    }
    ui.separator();
    if ui.button(tr("Toggle Hold Keyframe")).clicked() {
        chosen = Some("hold".into());
    }
    if ui.button(tr("Keyframe Interpolation...")).clicked() {
        chosen = Some("interpolation".into());
    }
    let mut on = roving;
    let resp = ui
        .add_enabled_ui(can_rove, |ui| {
            widgets::checkbox(ui, &mut on, tr("Rove Across Time"))
        })
        .inner;
    if resp.clicked() && can_rove {
        chosen = Some("rove".into());
    }
    if ui.button(tr("Keyframe Velocity...")).clicked() {
        chosen = Some("velocity".into());
    }
    ui.separator();
    keyframe_assistant_menu(ui, cx, session);
    if let Some(tag) = chosen {
        ui.close();
        run_key_entry(cx, session, clicked, &tag);
    }
}

/// What a keyframe's right-click menu ([`key_menu`]) shows for `clicked`.
#[derive(Clone)]
pub(crate) struct KeyMenu {
    /// The keyframe's value (greyed, as in AE).
    value: String,
    /// Edit Value… (AE-ANI-073): the property's value dialog, for this
    /// keyframe (transform properties; the others' dialog is not built yet).
    editable: bool,
    /// The keyframe's label.
    current: usize,
    /// Select Equal / Previous / Following Keyframes: title, tag, enabled.
    related: [(&'static str, &'static str, bool); 3],
    can_rove: bool,
    roving: bool,
}

impl KeyMenu {
    pub(crate) fn of(stage: &Stage, session: &SharedSession, clicked: &KeyRef) -> Self {
        let spec = query::attr_spec(stage, &clicked.path, &clicked.attr);
        let kf = spec.and_then(|s| s.keyframes.get(&clicked.time));
        let value = kf
            .and_then(|k| crate::graph::comps(&k.value))
            .map(|c| {
                c.iter()
                    .map(|v| crate::graph::fmt_num(*v))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        // AE: Previous / Following need a single selected keyframe.
        let single = session.lock().selected_keys.len() <= 1;
        let keys = session.lock().selected_keys.clone();
        let (can_rove, roving) = rove_state(stage, &keys);
        KeyMenu {
            value,
            editable: edit_value_kind(stage, clicked).is_some(),
            current: kf.map_or(0, |k| usize::from(k.label)),
            related: [
                ("Select Equal Keyframes", "equal", true),
                ("Select Previous Keyframes", "previous", single),
                ("Select Following Keyframes", "following", single),
            ],
            can_rove,
            roving,
        }
    }
}

/// [`key_menu`] as system menu lines (tagged for [`run_key_entry`]; the
/// catalog's lines run their command).
pub(crate) fn key_menu_lines(cx: &PanelContext<'_>, m: &KeyMenu) -> Vec<bae_ui::native_menu::Item> {
    use bae_ui::native_menu::Item;
    let mut lines = vec![
        Item::info(m.value.clone()),
        Item::tagged(tr("Edit Value..."), m.editable, "edit_value"),
        Item::tagged(tr("Go To Keyframe Time"), true, "go_to"),
        Item::Separator,
        Item::Submenu {
            label: tr("Label").to_owned(),
            enabled: true,
            items: label_lines(m.current),
        },
    ];
    lines.extend(crate::context_menu::native_catalog(
        cx,
        "Edit/Select Keyframe Label Group",
    ));
    lines.push(Item::Separator);
    for (title, tag, enabled) in m.related {
        lines.push(Item::tagged(tr(title), enabled, tag));
    }
    lines.extend([
        Item::Separator,
        Item::tagged(tr("Toggle Hold Keyframe"), true, "hold"),
        Item::tagged(tr("Keyframe Interpolation..."), true, "interpolation"),
        Item::tagged(tr("Rove Across Time"), m.can_rove, "rove").checked(m.roving),
        Item::tagged(tr("Keyframe Velocity..."), true, "velocity"),
        Item::Separator,
    ]);
    lines.extend(crate::context_menu::native_catalog(
        cx,
        "Animation/Keyframe Assistant",
    ));
    lines
}

/// The Label submenu of a keyframe's menu as system menu lines.
pub(crate) fn label_lines(current: usize) -> Vec<bae_ui::native_menu::Item> {
    use bae_ui::native_menu::Item;
    let mut label = vec![
        Item::tagged(tr("Select Label Group"), true, "label_group"),
        Item::Separator,
    ];
    for (i, (name, _)) in theme::LABELS.iter().enumerate() {
        label.push(Item::tagged(tr(name), true, format!("label:{i}")).checked(i == current));
    }
    label.push(Item::Separator);
    label.push(Item::tagged(
        tr("Edit Label Colors..."),
        true,
        "label_colors",
    ));
    label
}

/// The Label submenu of a keyframe's menu, drawn: the tag of the line
/// clicked goes to `chosen`.
pub(crate) fn label_menu(ui: &mut Ui, current: usize, chosen: &mut Option<String>) {
    if ui.button(tr("Select Label Group")).clicked() {
        *chosen = Some("label_group".into());
    }
    ui.separator();
    for (i, (name, _)) in theme::LABELS.iter().enumerate() {
        let mut on = i == current;
        if widgets::checkbox(ui, &mut on, tr(name)).clicked() {
            *chosen = Some(format!("label:{i}"));
        }
    }
    ui.separator();
    if ui.button(tr("Edit Label Colors...")).clicked() {
        *chosen = Some("label_colors".into());
    }
    if chosen.is_some() {
        ui.close();
    }
}

/// The property value dialog Edit Value… opens for a keyframe of `clicked`'s
/// property (transform properties of layers).
fn edit_value_kind(stage: &Stage, clicked: &KeyRef) -> Option<crate::dialogs::TransformKind> {
    crate::dialogs::TransformKind::of_attr(&clicked.attr)
        .filter(|_| query::is_layer(stage, &clicked.path))
}

/// Runs the line tagged `tag` of a keyframe's right-click menu ([`key_menu`]).
fn run_key_entry(cx: &mut PanelContext<'_>, session: &SharedSession, clicked: &KeyRef, tag: &str) {
    let stage = cx.stage;
    let key_edits = |edit: &dyn Fn(&mut bae_motion::KeyEdit)| {
        let keys = session.lock().selected_keys.clone();
        let edits: Vec<bae_motion::KeyEdit> = keys
            .iter()
            .map(|k| {
                let mut e = bae_motion::KeyEdit::new(k.clone());
                edit(&mut e);
                e
            })
            .collect();
        json!({ "edits": edits })
    };
    match tag {
        "edit_value" => {
            if let (Some(kind), Some(info)) = (
                edit_value_kind(stage, clicked),
                common::active_comp(stage, session),
            ) {
                let t = query::to_comp_time(stage, &clicked.path, clicked.time);
                let layers = [clicked.path.clone()];
                crate::dialogs::transform_value(
                    cx,
                    &info.path,
                    &layers,
                    t,
                    kind,
                    Some(&clicked.attr),
                );
            }
        }
        "go_to" => {
            if let Some(info) = common::active_comp(stage, session) {
                let t = query::to_comp_time(stage, &clicked.path, clicked.time);
                session.lock().set_time(&info, t);
            }
        }
        "label_group" => select_label_group(stage, session, clicked),
        "label_colors" => cx.invoke_with("app.settings", json!({"page": "labels"})),
        "equal" => select_related(stage, session, clicked, Related::Equal),
        "previous" => select_related(stage, session, clicked, Related::Previous),
        "following" => select_related(stage, session, clicked, Related::Following),
        "hold" => {
            actions::handle(&Invocation::new(ids::TOGGLE_HOLD), cx, session);
        }
        "interpolation" => {
            actions::handle(&Invocation::new(ids::KEY_INTERPOLATION), cx, session);
        }
        "velocity" => {
            actions::handle(&Invocation::new(ids::KEY_VELOCITY), cx, session);
        }
        "rove" => {
            let keys = session.lock().selected_keys.clone();
            let (can_rove, roving) = rove_state(stage, &keys);
            if can_rove {
                let edits = key_edits(&|e| e.roving = Some(!roving));
                cx.invoke_with("key.edit", edits);
            }
        }
        label => {
            if let Some(i) = label
                .strip_prefix("label:")
                .and_then(|i| i.parse::<u8>().ok())
            {
                let edits = key_edits(&|e| e.label = Some(i));
                cx.invoke_with("key.edit", edits);
            }
        }
    }
}

/// Label ▸ Select Label Group: the keyframes of the clicked keyframe's layer with
/// its label.
pub(crate) fn select_label_group(stage: &Stage, session: &SharedSession, clicked: &KeyRef) {
    let Some(label) = query::attr_spec(stage, &clicked.path, &clicked.attr)
        .and_then(|s| s.keyframes.get(&clicked.time))
        .map(|k| k.label)
    else {
        return;
    };
    let Some(layer) = query::owning_layer(stage, &clicked.path) else {
        return;
    };
    session.lock().selected_keys = keys_with_labels(stage, &[layer], &[label]);
}

/// Every keyframe of `layers` (and the prims below them) whose label is in `labels`.
pub(crate) fn keys_with_labels(stage: &Stage, layers: &[PrimPath], labels: &[u8]) -> Vec<KeyRef> {
    let mut out = Vec::new();
    let mut stack: Vec<PrimPath> = layers.to_vec();
    while let Some(p) = stack.pop() {
        if let Some(v) = stage.prim(&p) {
            for name in v.attr_names() {
                if let Some(spec) = v.attr(name) {
                    for (t, k) in &spec.keyframes {
                        if labels.contains(&k.label) {
                            out.push(KeyRef::new(p.clone(), name, *t));
                        }
                    }
                }
            }
        }
        stack.extend(stage.children(&p));
    }
    out
}

/// An animator's Add menu (AE): Property ▸ (the Animate Text properties; those
/// not rendered yet are greyed), Selector ▸ Range, Wiggly, Expression.
pub(crate) fn animator_add_menu(ui: &mut Ui, cx: &mut PanelContext<'_>, animator: &PrimPath) {
    let add = |ui: &mut Ui, cx: &mut PanelContext<'_>, title: &str, property: &str, on: bool| {
        if ui.add_enabled(on, egui::Button::new(tr(title))).clicked() {
            cx.invoke_with(
                "text.animate",
                json!({"animator": animator, "property": property}),
            );
            ui.close();
        }
    };
    // AE's Animate Text list; what does not render yet is greyed.
    common::submenu(ui, tr("Property"), &mut |ui| {
        for (title, property, on) in [
            ("Anchor Point", "anchor_point", true),
            ("Position", "position", true),
            ("Scale", "scale", true),
            ("Skew", "skew", true),
            ("Rotation", "rotation", true),
            ("Opacity", "opacity", true),
            ("All Transform Properties", "all_transform", true),
        ] {
            add(ui, cx, title, property, on);
        }
        ui.separator();
        for (title, prefix) in [("Fill Color", "fill"), ("Stroke Color", "stroke")] {
            common::submenu(ui, tr(title), &mut |ui| {
                for (item, part) in [
                    ("RGB", "rgb"),
                    ("Hue", "hue"),
                    ("Saturation", "saturation"),
                    ("Brightness", "brightness"),
                    ("Opacity", "opacity"),
                ] {
                    add(ui, cx, item, &format!("{prefix}_{part}"), true);
                }
            });
        }
        add(ui, cx, "Stroke Width", "stroke_width", true);
        ui.separator();
        add(ui, cx, "Tracking", "tracking", true);
        add(ui, cx, "Line Anchor", "line_anchor", true);
        add(ui, cx, "Line Spacing", "line_spacing", true);
        ui.separator();
        add(ui, cx, "Character Offset", "character_offset", true);
        add(ui, cx, "Character Value", "character_value", true);
        ui.separator();
        add(ui, cx, "Blur", "blur", false);
    });
    common::submenu(ui, tr("Selector"), &mut |ui| {
        for (title, kind) in [
            ("Range", "range"),
            ("Wiggly", "wiggly"),
            ("Expression", "expression"),
        ] {
            if ui.button(tr(title)).clicked() {
                cx.invoke_with(
                    "text.add_selector",
                    json!({ "animator": animator, "selector": kind }),
                );
                ui.close();
            }
        }
    });
}

/// Right-click on a shape layer's content row (AE 26.2: a path, a group, a
/// fill …): Layer ▸ Mask and Shape Path for the selected items, each item
/// greyed where it does not apply.
pub(crate) fn shape_content_menu(ui: &mut Ui, cx: &mut PanelContext<'_>) {
    use crate::path_menu as p;
    let m = bae_ui::menu::MenuContext::new(cx.stage, cx.resources, crate::menus::WORKSPACE);
    let items = [
        Some(("RotoBezier", p::ROTOBEZIER, p::any_target(&m))),
        Some(("Closed", p::CLOSED, p::any_open(&m))),
        None,
        Some(("Convert To Bezier Path", p::CONVERT, p::can_convert(&m))),
        None,
        Some(("Group Shapes", p::GROUP, p::can_group(&m))),
        Some(("Ungroup Shapes", p::UNGROUP, p::can_ungroup(&m))),
        None,
        Some(("Set First Vertex", p::SET_FIRST_VERTEX, p::one_vertex(&m))),
        None,
        Some((
            "Free Transform Points",
            crate::tools::ids::FREE_TRANSFORM,
            p::can_free_transform(cx.stage, cx.resources),
        )),
    ];
    for item in items {
        match item {
            None => {
                ui.separator();
            }
            Some((title, action, enabled)) => {
                if ui
                    .add_enabled(enabled, egui::Button::new(tr(title)))
                    .clicked()
                {
                    cx.invoke_with(action, json!({}));
                    ui.close();
                }
            }
        }
    }
}
