//! Layer ▸ Mask: New Mask (Cmd/Ctrl+Shift+N), the Mask Shape / Feather /
//! Opacity / Expansion dialogs, Reset Mask, Remove Mask, Remove All Masks,
//! Mode, Inverted (Cmd/Ctrl+Shift+I), Locked, Unlock All Masks and Lock Other
//! Masks. They act on the selected masks (their rows or a property of theirs
//! selected in the Timeline); a selected layer alone is not enough (AE 26.2.1:
//! `docs/reference/ae/interaction/mask-row.md`).

use bae_model::{BezierPath, PrimPath, PrimType, Stage, Time, Value};
use bae_motion::query;
use bae_ui::PanelContext;
use serde_json::json;

use crate::session::SharedSession;
use crate::why;

/// Chooses from the editable label palette, starting at the next mask in the cycle.
pub(crate) fn new_mask_color(
    cx: &PanelContext<'_>,
    layer: &PrimPath,
    info: &query::CompInfo,
    pixel: Option<[u8; 4]>,
) -> egui::Color32 {
    let prefs = crate::prefs::current(cx.resources);
    let label = |n| {
        let [r, g, b] = prefs.label_color(bae_motion::shape::mask_label(n));
        egui::Color32::from_rgb(r, g, b)
    };
    if !prefs.bool("appearance.cycle_mask_colors") {
        return label(0);
    }
    let masks = layer
        .child("masks")
        .map(|p| cx.stage.children(&p))
        .unwrap_or_default();
    let count = masks.len();
    if !prefs.bool("appearance.use_contrasting_color_for_mask_path") {
        return label(count);
    }
    let previous = masks.last().map(|m| crate::viewer::mask_color(cx.stage, m));
    let [r, g, b, alpha] = pixel.unwrap_or([0; 4]);
    let alpha = f64::from(alpha) / 255.0;
    let bg = std::array::from_fn(|i| {
        (f64::from([r, g, b][i]) * alpha + info.bg_color[i].clamp(0.0, 1.0) * 255.0 * (1.0 - alpha))
            .round() as u8
    });
    let background = luminance(bg);
    let mut best = (0.0, label(count));
    for offset in 0..16 {
        let color = label(count + offset);
        if Some(color) == previous {
            continue;
        }
        let value = luminance([color.r(), color.g(), color.b()]);
        let contrast = (value.max(background) + 0.05) / (value.min(background) + 0.05);
        if contrast >= 3.0 {
            return color;
        }
        if contrast > best.0 {
            best = (contrast, color);
        }
    }
    best.1
}

fn luminance(rgb: [u8; 3]) -> f64 {
    let [r, g, b] = rgb.map(|c| {
        let v = f64::from(c) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub(crate) mod ids {
    pub const NEW_MASK: &str = "motion.layer.new_mask";
    pub const MASK_SHAPE: &str = "motion.layer.mask_shape";
    pub const MASK_FEATHER: &str = "motion.layer.mask_feather";
    pub const MASK_OPACITY: &str = "motion.layer.mask_opacity";
    pub const MASK_EXPANSION: &str = "motion.layer.mask_expansion";
    pub const RESET_MASK: &str = "motion.layer.reset_mask";
    pub const REMOVE_MASK: &str = "motion.layer.remove_mask";
    pub const REMOVE_ALL_MASKS: &str = "motion.layer.remove_all_masks";
    /// Params `{"mode": "add" | "subtract" | …}`.
    pub const MASK_MODE: &str = "motion.layer.mask_mode";
    pub const MASK_INVERTED: &str = "motion.layer.mask_inverted";
    pub const MASK_LOCKED: &str = "motion.layer.mask_locked";
    pub const UNLOCK_ALL_MASKS: &str = "motion.layer.unlock_all_masks";
    pub const LOCK_OTHER_MASKS: &str = "motion.layer.lock_other_masks";
    pub const HIDE_LOCKED_MASKS: &str = "motion.layer.hide_locked_masks";
    /// Params `{"falloff": "smooth" | "linear"}`.
    pub const MASK_FEATHER_FALLOFF: &str = "motion.layer.mask_feather_falloff";
    /// Params `{"mode": "same_as_layer" | "on" | "off"}`.
    pub const MASK_MOTION_BLUR: &str = "motion.layer.mask_motion_blur";
}

/// Whether `id` is one of this module's actions.
pub(crate) fn is_mask_action(id: &str) -> bool {
    [
        ids::NEW_MASK,
        ids::MASK_SHAPE,
        ids::MASK_FEATHER,
        ids::MASK_OPACITY,
        ids::MASK_EXPANSION,
        ids::RESET_MASK,
        ids::REMOVE_MASK,
        ids::REMOVE_ALL_MASKS,
        ids::MASK_MODE,
        ids::MASK_INVERTED,
        ids::MASK_LOCKED,
        ids::UNLOCK_ALL_MASKS,
        ids::LOCK_OTHER_MASKS,
        ids::HIDE_LOCKED_MASKS,
        ids::MASK_FEATHER_FALLOFF,
        ids::MASK_MOTION_BLUR,
    ]
    .contains(&id)
}

/// The masks of `layer`, in order.
pub(crate) fn masks_of(stage: &Stage, layer: &PrimPath) -> Vec<PrimPath> {
    let Ok(folder) = layer.child("masks") else {
        return Vec::new();
    };
    stage
        .children(&folder)
        .into_iter()
        .filter(|m| stage.prim(m).is_some_and(|v| v.is_a(&PrimType::MASK)))
        .collect()
}

fn is_mask(stage: &Stage, path: &PrimPath) -> bool {
    stage.prim(path).is_some_and(|v| v.is_a(&PrimType::MASK))
}

fn flag(stage: &Stage, mask: &PrimPath, attr: &str) -> bool {
    stage
        .prim(mask)
        .and_then(|v| query::static_value(&v, attr))
        .and_then(|v| v.as_bool())
        == Some(true)
}

/// The masks selected in the Timeline (their rows or properties of theirs), in order.
fn selected_masks(stage: &Stage, session: &SharedSession) -> Vec<PrimPath> {
    let s = session.lock();
    let rows = s.selected_groups.iter();
    let rows = rows.filter_map(|id| crate::session::group_prim(id));
    let props = s.selected_props.iter().map(|(path, _)| path.clone());
    let mut out: Vec<PrimPath> = Vec::new();
    for path in rows.chain(props) {
        if is_mask(stage, &path) && !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

/// Whether the command `id` has a selected mask to act on: a mask is selected without its layer,
/// too. (Some are for all masks of the selected layers.)
pub(crate) fn has_selected(stage: &Stage, session: &SharedSession, id: &str) -> bool {
    is_mask_action(id) && !OF_LAYERS.contains(&id) && !targets(stage, session).is_empty()
}

/// The commands for all masks of the selected layers.
const OF_LAYERS: [&str; 5] = [
    ids::NEW_MASK,
    ids::REMOVE_ALL_MASKS,
    ids::HIDE_LOCKED_MASKS,
    ids::UNLOCK_ALL_MASKS,
    ids::LOCK_OTHER_MASKS,
];

/// The masks a Layer ▸ Mask command acts on: the selected ones, not those of locked
/// layers.
pub(crate) fn targets(stage: &Stage, session: &SharedSession) -> Vec<PrimPath> {
    let mut out = selected_masks(stage, session);
    out.retain(|m| query::locked_layer_of(stage, m).is_none());
    out
}

/// The first target of the selection (menu check marks).
pub(crate) fn first_target(stage: &Stage, session: &SharedSession) -> Option<PrimPath> {
    targets(stage, session).into_iter().next()
}

/// The Motion Blur of `mask` (`same_as_layer` by default).
pub(crate) fn motion_blur(stage: &Stage, mask: &PrimPath) -> String {
    stage
        .prim(mask)
        .and_then(|v| query::static_value(&v, "motion_blur"))
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| "same_as_layer".to_owned())
}

/// The Feather Falloff of `mask` (`smooth` by default).
pub(crate) fn feather_falloff(stage: &Stage, mask: &PrimPath) -> String {
    stage
        .prim(mask)
        .and_then(|v| query::static_value(&v, "feather_falloff"))
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| "smooth".to_owned())
}

/// The mode of `mask` (`add` by default).
pub(crate) fn mode(stage: &Stage, mask: &PrimPath) -> String {
    stage
        .prim(mask)
        .and_then(|v| query::static_value(&v, "mode"))
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| "add".to_owned())
}

pub(crate) fn inverted(stage: &Stage, mask: &PrimPath) -> bool {
    flag(stage, mask, "inverted")
}

pub(crate) fn locked(stage: &Stage, mask: &PrimPath) -> bool {
    flag(stage, mask, "locked")
}

/// Whether the viewer shows `mask`'s outline: not when it is locked and its
/// layer hides locked masks (Layer ▸ Mask ▸ Hide Locked Masks).
pub(crate) fn shown(stage: &Stage, layer: &PrimPath, mask: &PrimPath) -> bool {
    !(flag(stage, layer, "hide_locked_masks") && locked(stage, mask))
}

/// Whether every selected layer hides its locked masks.
pub(crate) fn hiding_locked(stage: &Stage, layers: &[PrimPath]) -> bool {
    !layers.is_empty() && layers.iter().all(|l| flag(stage, l, "hide_locked_masks"))
}

/// Selects the mask that a command is about to add to `layer` (AE).
pub(crate) fn select_new(stage: &Stage, session: &SharedSession, layer: &PrimPath) {
    if let Ok(folder) = layer.child("masks") {
        let before = stage.children(&folder);
        let parents = vec![folder];
        session
            .lock()
            .expect(crate::session::Pending::NewContent { parents, before });
    }
}

/// A closed rectangle path through the box `[left, top, right, bottom]`,
/// clockwise from the top-left corner (AE's New Mask).
pub(crate) fn rect_path(b: [f64; 4]) -> BezierPath {
    let [l, t, r, bt] = b;
    BezierPath {
        vertices: vec![[l, t], [r, t], [r, bt], [l, bt]],
        in_tangents: vec![[0.0, 0.0]; 4],
        out_tangents: vec![[0.0, 0.0]; 4],
        closed: true,
        feather: Vec::new(),
    }
}

/// A closed ellipse path filling the box `[left, top, right, bottom]`.
pub(crate) fn ellipse_path(b: [f64; 4]) -> BezierPath {
    let [l, t, r, bt] = b;
    let (cx, cy) = ((l + r) / 2.0, (t + bt) / 2.0);
    let (rx, ry) = ((r - l) / 2.0, (bt - t) / 2.0);
    // The circle's Bezier handle length.
    const K: f64 = 0.552_284_75;
    let (kx, ky) = (rx * K, ry * K);
    BezierPath {
        vertices: vec![[cx, t], [r, cy], [cx, bt], [l, cy]],
        in_tangents: vec![[-kx, 0.0], [0.0, -ky], [kx, 0.0], [0.0, ky]],
        out_tangents: vec![[kx, 0.0], [0.0, ky], [-kx, 0.0], [0.0, -ky]],
        closed: true,
        feather: Vec::new(),
    }
}

/// The bounding box `[left, top, right, bottom]` of a path's vertices.
pub(crate) fn bounds(p: &BezierPath) -> Option<[f64; 4]> {
    let mut it = p.vertices.iter();
    let first = it.next()?;
    let mut b = [first[0], first[1], first[0], first[1]];
    for v in it {
        b = [
            b[0].min(v[0]),
            b[1].min(v[1]),
            b[2].max(v[0]),
            b[3].max(v[1]),
        ];
    }
    Some(b)
}

/// The content box of `layer` in layer space at comp time `now` (its source
/// size; the comp's size for layers without content).
pub(crate) fn layer_box(stage: &Stage, comp: &PrimPath, layer: &PrimPath, now: Time) -> [f64; 4] {
    let info = query::comp_info(stage, comp);
    let fallback = info.map_or([0.0, 0.0, 100.0, 100.0], |i| {
        [0.0, 0.0, f64::from(i.width), f64::from(i.height)]
    });
    let Ok(eval) = bae_anim::Evaluator::new().evaluate_comp(stage, comp, now) else {
        return fallback;
    };
    eval.layers
        .iter()
        .find(|l| l.path == *layer)
        .and_then(crate::render::layer_bounds)
        .map_or(fallback, |(a, b)| [a.x, a.y, b.x, b.y])
}

/// `attr.set_many` edits setting `attr` of each mask to `value(mask)` now.
fn edits(
    stage: &Stage,
    masks: &[PrimPath],
    now: Time,
    attr: &str,
    value: impl Fn(&PrimPath) -> Value,
) -> Vec<serde_json::Value> {
    masks
        .iter()
        .map(|m| {
            let time = query::to_key_time(stage, m, now);
            json!({"path": m, "attr": attr, "time": time, "value": value(m)})
        })
        .collect()
}

/// Sets `attr` of `masks`, as one step.
pub(crate) fn set(
    cx: &mut PanelContext<'_>,
    masks: &[PrimPath],
    now: Time,
    attr: &str,
    value: impl Into<Value>,
) {
    let value = value.into();
    let edits = edits(cx.stage, masks, now, attr, |_| value.clone());
    if !edits.is_empty() {
        cx.invoke_with("attr.set_many", json!({ "edits": edits }));
    }
}

/// The mode or Inverted (`id`) of `mask` changed in its Timeline row: of all the
/// selected masks where it is one of them. A locked mask says why it does not change
/// (the masks of a locked layer: the model does).
pub(crate) fn set_from_row(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    mask: &PrimPath,
    now: Time,
    id: &str,
    value: Value,
) {
    let stage = cx.stage;
    if locked(stage, mask) && query::locked_layer_of(stage, mask).is_none() {
        why::say(cx, id, why::MASK_IS_LOCKED);
        return;
    }
    let mut masks = selected_masks(stage, session);
    masks.retain(|m| !locked(stage, m));
    if !masks.contains(mask) {
        masks = vec![mask.clone()];
    }
    let attr = match id {
        ids::MASK_MODE => "mode",
        _ => "inverted",
    };
    set(cx, &masks, now, attr, value);
}

/// Handle a Layer ▸ Mask action in the active comp; `false` for other ids.
pub(crate) fn handle(
    id: &str,
    params: &serde_json::Value,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    comp: &PrimPath,
    layers: &[PrimPath],
    now: Time,
) -> bool {
    let stage = cx.stage;
    let masks = || targets(stage, session);
    if is_mask_action(id) && ![ids::NEW_MASK, ids::HIDE_LOCKED_MASKS].contains(&id) {
        let none = layers.iter().all(|l| masks_of(stage, l).is_empty());
        let needs_one = !OF_LAYERS.contains(&id) || id == ids::LOCK_OTHER_MASKS;
        let why = match (needs_one && masks().is_empty(), none) {
            (true, true) => Some(why::NO_MASK),
            (true, false) => Some(why::SELECT_MASK),
            (false, true) if !needs_one => Some(why::NO_MASK),
            _ => None,
        };
        if let Some(why) = why {
            why::say(cx, id, why);
            return true;
        }
    }
    let set_many = |cx: &mut PanelContext<'_>, edits: Vec<serde_json::Value>| {
        if !edits.is_empty() {
            cx.invoke_with("attr.set_many", json!({ "edits": edits }));
        }
    };
    match id {
        ids::NEW_MASK => {
            // Layers that take masks (not cameras, lights, nulls or audio).
            let takes = |l: &PrimPath| {
                query::layer_kind(stage, l).is_some_and(|k| bae_motion::shape::takes_masks(&k))
            };
            if !layers.iter().any(takes) {
                why::say(cx, id, why::TAKES_NO_MASK);
            }
            for layer in layers
                .iter()
                .filter(|l| !query::is_locked(stage, l) && takes(l))
            {
                let [l, t, r, b] = layer_box(stage, comp, layer, now);
                let Some(info) = query::comp_info(stage, comp) else {
                    continue;
                };
                let color = new_mask_color(cx, layer, &info, None);
                select_new(stage, session, layer);
                cx.invoke_with(
                    "mask.create",
                    json!({
                        "layer": layer,
                        "kind": "path",
                        "path": rect_path([l, t, r, b]),
                        "color": color.to_array().map(|v| f64::from(v) / 255.0),
                    }),
                );
            }
        }
        ids::MASK_SHAPE | ids::MASK_FEATHER | ids::MASK_OPACITY | ids::MASK_EXPANSION => {
            let kind = match id {
                ids::MASK_SHAPE => crate::dialogs::MaskKind::Shape,
                ids::MASK_FEATHER => crate::dialogs::MaskKind::Feather,
                ids::MASK_OPACITY => crate::dialogs::MaskKind::Opacity,
                _ => crate::dialogs::MaskKind::Expansion,
            };
            let masks = masks();
            if !masks.is_empty() {
                crate::dialogs::mask_value(cx, comp, &masks, now, kind);
            }
        }
        ids::RESET_MASK => {
            let masks = masks();
            let e = edits(stage, &masks, now, "path", |m| {
                let layer = query::owning_layer(stage, m).unwrap_or_else(|| m.clone());
                Value::Bezier(rect_path(layer_box(stage, comp, &layer, now)).into())
            });
            set_many(cx, e);
        }
        ids::REMOVE_MASK | ids::REMOVE_ALL_MASKS => {
            let masks: Vec<PrimPath> = if id == ids::REMOVE_MASK {
                masks()
            } else {
                layers
                    .iter()
                    .filter(|l| !query::is_locked(stage, l))
                    .flat_map(|l| masks_of(stage, l))
                    .collect()
            };
            if !masks.is_empty() {
                cx.invoke_with("item.delete", json!({ "paths": masks }));
            }
        }
        ids::MASK_MODE => {
            let Some(mode) = params.get("mode").and_then(|v| v.as_str()) else {
                return true;
            };
            set(cx, &masks(), now, "mode", Value::Enum(mode.into()));
        }
        // Layer ▸ Mask ▸ Motion Blur ▸ Same As Layer / On / Off.
        ids::MASK_MOTION_BLUR => {
            let Some(mode) = params.get("mode").and_then(|v| v.as_str()) else {
                return true;
            };
            let e = edits(stage, &masks(), now, "motion_blur", |_| {
                Value::Enum(mode.into())
            });
            set_many(cx, e);
        }
        // Layer ▸ Mask ▸ Feather Falloff ▸ Smooth / Linear.
        ids::MASK_FEATHER_FALLOFF => {
            let Some(falloff) = params.get("falloff").and_then(|v| v.as_str()) else {
                return true;
            };
            let e = edits(stage, &masks(), now, "feather_falloff", |_| {
                Value::Enum(falloff.into())
            });
            set_many(cx, e);
        }
        ids::MASK_INVERTED | ids::MASK_LOCKED => {
            let attr = if id == ids::MASK_INVERTED {
                "inverted"
            } else {
                "locked"
            };
            let masks = masks();
            // AE: on unless every target already has it.
            let on = !masks.iter().all(|m| flag(stage, m, attr));
            let e = edits(stage, &masks, now, attr, |_| Value::Bool(on));
            set_many(cx, e);
        }
        ids::HIDE_LOCKED_MASKS => {
            // A switch of the selected layers: on unless all have it.
            let on = !hiding_locked(stage, layers);
            let e = edits(stage, layers, now, "hide_locked_masks", |_| Value::Bool(on));
            set_many(cx, e);
        }
        ids::UNLOCK_ALL_MASKS | ids::LOCK_OTHER_MASKS => {
            let all: Vec<PrimPath> = layers.iter().flat_map(|l| masks_of(stage, l)).collect();
            let selected = selected_masks(stage, session);
            let (on, which): (bool, Vec<PrimPath>) = if id == ids::UNLOCK_ALL_MASKS {
                (
                    false,
                    all.into_iter().filter(|m| locked(stage, m)).collect(),
                )
            } else {
                (
                    true,
                    all.into_iter()
                        .filter(|m| !selected.contains(m) && !locked(stage, m))
                        .collect(),
                )
            };
            let e = edits(stage, &which, now, "locked", |_| Value::Bool(on));
            set_many(cx, e);
        }
        _ => return false,
    }
    true
}
