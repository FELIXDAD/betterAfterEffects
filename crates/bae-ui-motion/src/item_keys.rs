//! The Edit commands on Project panel items: what their keys do while the Project panel is in
//! front (AE 26.2, `docs/reference/ae/interaction/project-panel-keys-1224.md`). A layer that is
//! selected in the Timeline is not touched by any of them, nor by the commands of layers.

use bae_model::{PrimPath, Stage};
use bae_motion::items::{copy_items, is_item, items};
use bae_ui::menu::MenuContext;
use bae_ui::{Invocation, PanelContext};
use serde_json::json;

use crate::actions::{self, ids};
use crate::common;
use crate::project::{ItemKind, item_kind};
use crate::session::{Pending, SharedSession};
use crate::why;

/// Panels in front of which AE's commands of layers do nothing.
pub(crate) const WITHOUT_LAYERS: &[&str] = &["project", "render_queue", "flowchart"];

/// The commands that work on items instead while the Project panel is in front.
const ON_ITEMS: &[&str] = &[
    ids::DUPLICATE,
    ids::COPY,
    ids::CUT,
    ids::PASTE,
    ids::DELETE,
    ids::SELECT_ALL,
    ids::DESELECT_ALL,
    ids::LABEL,
    ids::LAYER_SETTINGS,
];

/// Whether `action` works on layers, their keyframes, masks, effects or contents.
pub(crate) fn is_of_layers(action: &str) -> bool {
    const PREFIXES: &[&str] = &["motion.layer.", "motion.anim."];
    // Of a comp, the Project panel or a panel, by what they do.
    const NOT: &[&str] = &[
        ids::REVEAL_COMP_IN_PROJECT,
        ids::REVEAL_SOURCE_IN_PROJECT,
        ids::REVEAL_IN_FLOWCHART,
        ids::OPEN_LAYER,
        ids::OPEN_LAYER_SOURCE,
        ids::OPEN_SOURCE,
        ids::BROWSE_PRESETS,
        ids::NEW_3D_SHAPE,
        ids::SELECT_NEXT_LAYER,
        ids::SELECT_PREV_LAYER,
        // (Ctrl+T: the Type tools, when there is no path.)
        crate::tools::ids::FREE_TRANSFORM,
    ];
    const OTHERS: &[&str] = &[
        ids::DUPLICATE,
        ids::SPLIT,
        ids::DELETE,
        ids::ORDER,
        ids::MOVE_IN,
        ids::MOVE_OUT,
        ids::TRIM_IN,
        ids::TRIM_OUT,
        ids::STRETCH_IN,
        ids::STRETCH_OUT,
        ids::EASE,
        ids::TOGGLE_HOLD,
        ids::REVERSE_KEYS,
        ids::TOGGLE_KEY,
        ids::NUDGE_KEYS,
        ids::SELECT_ALL,
        ids::DESELECT_ALL,
        ids::DESELECT_KEYS,
        ids::COPY,
        ids::CUT,
        ids::PASTE,
        ids::PASTE_REVERSED,
        ids::PASTE_AT_TIME,
        ids::COPY_EXPRESSION_ONLY,
        ids::COPY_WITH_LINKS,
        ids::COPY_WITH_RELATIVE_LINKS,
        ids::LABEL,
        ids::SELECT_LABEL_GROUP,
        ids::SELECT_KEY_LABEL_GROUP,
        ids::LIFT_WORK_AREA,
        ids::EXTRACT_WORK_AREA,
        ids::ADD_MARKER_DIALOG,
        ids::CROP_TO_LAYERS,
        crate::effects::APPLY,
        crate::effects::LAST_EFFECT,
        crate::effects::REMOVE_ALL,
    ];
    // Layer ▸ New.
    let new = action.starts_with("motion.layer.new_") && action != crate::masks::ids::NEW_MASK;
    OTHERS.contains(&action)
        || (!new && !NOT.contains(&action) && PREFIXES.iter().any(|p| action.starts_with(p)))
}

/// Whether the menus grey `action` while the panel `front` is in front.
pub(crate) fn is_out_of_reach(front: Option<&str>, action: &str) -> bool {
    front.is_some_and(|f| WITHOUT_LAYERS.contains(&f))
        && !(front == Some("project") && ON_ITEMS.contains(&action))
        && is_of_layers(action)
}

/// Whether the Edit menu's `action` has something to do on the project's items; None: it is none
/// of theirs, or another panel is in front.
pub(crate) fn enabled(cx: &MenuContext<'_>, action: &str) -> Option<bool> {
    if cx.focused != Some("project") || !ON_ITEMS.contains(&action) {
        return None;
    }
    let session = common::session(cx.resources);
    let s = session.lock();
    Some(match action {
        ids::PASTE => !s.item_clipboard.is_empty() || s.artwork.is_last(),
        ids::SELECT_ALL => true,
        ids::LAYER_SETTINGS => solid(cx.stage, &s.selected_items).is_some(),
        _ => !s.selected_items.is_empty(),
    })
}

/// The one solid of `items`.
fn solid(stage: &Stage, items: &[PrimPath]) -> Option<PrimPath> {
    let [item] = items else { return None };
    let is = bae_motion::solid::solid_info(stage, item).is_some();
    is.then(|| item.clone())
}

/// Says that nothing is done for `action`, a command of layers, in front of this panel. False: it
/// is none.
pub(crate) fn refuse(cx: &PanelContext<'_>, action: &str) -> bool {
    let refused = is_of_layers(action);
    if refused && !why::is_quiet(action) {
        why::say(cx, action, why::OF_LAYERS);
    }
    refused
}

/// Runs `action` on the selected items; `all`: those Select All selects. True for the commands
/// of layers, too: nothing is done for them here.
pub(crate) fn run(
    action: &Invocation,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    all: impl FnOnce() -> Vec<PrimPath>,
) -> bool {
    let stage = cx.stage;
    let id = action.id.as_str();
    let selected: Vec<PrimPath> = {
        let s = session.lock();
        let items = s.selected_items.iter();
        items.filter(|i| is_item(stage, i)).cloned().collect()
    };
    let copies = || {
        let before = items(stage);
        session.lock().expect(Pending::NewItems { before });
    };
    let on_selected = [ids::DUPLICATE, ids::COPY, ids::CUT, ids::LABEL];
    if selected.is_empty() && on_selected.contains(&id) {
        why::say(cx, id, why::NO_ITEM);
        return true;
    }
    match id {
        ids::DUPLICATE => {
            if !selected.is_empty() {
                cx.invoke_with("item.duplicate", json!({ "items": selected }));
                copies();
            }
        }
        ids::COPY | ids::CUT => {
            if !selected.is_empty() {
                session.lock().copied_items(copy_items(stage, &selected));
                if id == ids::CUT {
                    crate::dialogs::delete_items::delete(cx, selected, true);
                }
            }
        }
        // (What Illustrator copied goes into the open comp, whichever panel is in front.)
        ids::PASTE if session.lock().artwork.is_last() => {
            return actions::handle(action, cx, session);
        }
        ids::PASTE => {
            let copied = session.lock().item_clipboard.clone();
            if !copied.is_empty() {
                let folder = match selected.as_slice() {
                    [item] if item_kind(stage, item) == Some(ItemKind::Folder) => Some(item),
                    _ => None,
                };
                cx.invoke_with("item.paste", json!({"items": copied, "folder": folder}));
                copies();
            } else if session.lock().has_copied() {
                why::say(cx, id, why::DOES_NOT_FIT);
            } else {
                crate::artwork::paste_nothing(cx);
            }
        }
        ids::SELECT_ALL => session.lock().selected_items = all(),
        ids::DESELECT_ALL => session.lock().selected_items.clear(),
        ids::LABEL => {
            let label = action.params["label"].as_i64().unwrap_or(0).clamp(0, 16);
            if !selected.is_empty() {
                let value = json!({"type": "int", "value": label});
                cx.invoke_with(
                    "layer.set_attr",
                    json!({"layers": selected, "attr": "label", "value": value}),
                );
            }
        }
        ids::LAYER_SETTINGS => {
            if let Some(item) = solid(stage, &selected) {
                crate::dialogs::layer_settings(cx, session, &item);
            }
        }
        _ => return refuse(cx, id),
    }
    true
}
