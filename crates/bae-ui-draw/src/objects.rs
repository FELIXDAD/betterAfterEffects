//! What the Edit, Object and Select menus do with the selected objects.

use bae_app::Resources;
use bae_draw::commands::new_name;
use bae_draw::{pick, query};
use bae_model::{PrimPath, PrimType, Stage, Value};
use bae_ui::PanelContext;
use serde_json::json;

use crate::state;
use crate::tools::Tool;

pub struct Item {
    /// A line of the menus (`windows/menus.txt`), which has its name and key.
    pub id: &'static str,
    /// Without a selection it is grey.
    pub needs: bool,
}

const fn item(id: &'static str, needs: bool) -> Item {
    Item { id, needs }
}

pub const ITEMS: &[Item] = &[
    // Covers in part: `ai:menu/clear`: not compared in a window yet
    item("draw.clear", true),
    // Covers in part: `ai:menu/sendToFront`: undo has another name
    item("draw.to_front", true),
    // Covers in part: `ai:menu/sendForward`: undo has another name
    item("draw.forward", true),
    // Covers in part: `ai:menu/sendBackward`: undo has another name
    item("draw.backward", true),
    // Covers in part: `ai:menu/sendToBack`: undo has another name
    item("draw.to_back", true),
    // Covers in part: `ai:menu/group`: undo has another name
    item("draw.group", true),
    // Covers in part: `ai:menu/ungroup`: undo has another name
    item("draw.ungroup", true),
    // Covers in part: `ai:menu/lock`: not compared in a window yet
    item("draw.lock", true),
    // Covers in part: `ai:menu/unlockAll`: not compared in a window yet
    item("draw.unlock_all", false),
    // Covers in part: `ai:menu/hide`: not compared in a window yet
    item("draw.hide", true),
    // Covers in part: `ai:menu/showAll`: not compared in a window yet
    item("draw.show_all", false),
    // Covers in part: `ai:menu/makeMask`: undo has another name
    item("draw.make_mask", true),
    // Covers in part: `ai:menu/releaseMask`: undo has another name
    item("draw.release_mask", true),
    // Covers in part: `ai:menu/selectall`: not compared in a window yet
    item("draw.select_all", false),
    // Covers in part: `ai:menu/deselectall`: not compared in a window yet
    item("draw.deselect", true),
    // Covers in part: `ai:menu/Inverse menu item`: not compared in a window yet
    item("draw.inverse", false),
];

pub fn has_selection(stage: &Stage, resources: &Resources) -> bool {
    !state::of(resources).lock().selection(stage).is_empty()
}

/// `false`: it is none of [`ITEMS`].
pub fn act(id: &str, cx: &mut PanelContext<'_>) -> bool {
    if !ITEMS.iter().any(|i| i.id == id) {
        return false;
    }
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    let Some(drawing) = state.drawing(cx.stage) else {
        return true;
    };
    let selection = state.selection(cx.stage);
    let stage = cx.stage;
    let mut run = |command: &str, params| cx.invoke_with(command, params);
    let to = |to: &str| json!({"objects": selection, "to": to});
    match id {
        "draw.select_all" => state.select(all(stage, &drawing)),
        "draw.deselect" => state.select(Vec::new()),
        "draw.inverse" => {
            let mut rest = all(stage, &drawing);
            rest.retain(|o| !selection.contains(o));
            state.select(rest);
        }
        // (Those that come back are selected.)
        "draw.unlock_all" | "draw.show_all" => {
            let (attr, value) = match id {
                "draw.unlock_all" => ("locked", true),
                _ => ("visible", false),
            };
            let mut found = Vec::new();
            for layer in query::layers(stage, &drawing) {
                with(stage, &layer, attr, value, &mut found);
            }
            if !found.is_empty() {
                state.select(found.clone());
                run("art.update", json!({"objects": found, attr: !value}));
            }
        }
        "draw.clear" if state.tool == Tool::Artboard => {
            let board = state.board(stage);
            if board.is_some() && query::artboards(stage, &drawing).len() > 1 {
                run("artboard.delete", json!({"artboards": [board]}));
            }
        }
        _ if selection.is_empty() => {}
        "draw.clear" => {
            state.select(Vec::new());
            run("art.delete", json!({ "objects": selection }));
        }
        "draw.to_front" => run("art.reorder", to("front")),
        "draw.forward" => run("art.reorder", to("forward")),
        "draw.backward" => run("art.reorder", to("backward")),
        "draw.to_back" => run("art.reorder", to("back")),
        "draw.lock" => {
            state.select(Vec::new());
            run("art.update", json!({"objects": selection, "locked": true}));
        }
        "draw.hide" => {
            state.select(Vec::new());
            run(
                "art.update",
                json!({"objects": selection, "visible": false}),
            );
        }
        "draw.group" | "draw.make_mask" => {
            let prim = new_name("group");
            let clip = id == "draw.make_mask";
            state.select_after(stage, vec![prim.clone()]);
            run(
                "art.group",
                json!({"objects": selection, "prim": prim, "clip": clip}),
            );
        }
        _ => {
            let masks = id == "draw.release_mask";
            let groups: Vec<PrimPath> = selection
                .into_iter()
                .filter(|o| is_group(stage, o) && clips(stage, o) == masks)
                .collect();
            let inside = groups.iter().flat_map(|g| query::artwork(stage, g));
            let names: Vec<String> = inside.map(|o| o.name().to_owned()).collect();
            if !groups.is_empty() {
                state.select_after(stage, names);
                run("art.ungroup", json!({ "groups": groups }));
            }
        }
    }
    true
}

/// Everything that a click could select.
fn all(stage: &Stage, drawing: &PrimPath) -> Vec<PrimPath> {
    fn add(stage: &Stage, layer: &PrimPath, out: &mut Vec<PrimPath>) {
        for art in query::artwork(stage, layer) {
            let Some(view) = stage.prim(&art) else {
                continue;
            };
            let off = view.value("locked") == Some(&Value::Bool(true))
                || view.value("visible") == Some(&Value::Bool(false));
            match view.is_a(&PrimType::ART_LAYER) {
                _ if off => {}
                true => add(stage, &art, out),
                false => out.push(pick::whole(stage, &art)),
            }
        }
    }
    let mut out = Vec::new();
    for layer in query::layers(stage, drawing) {
        let is = |attr: &str, value: bool| {
            let view = stage.prim(&layer);
            view.is_some_and(|v| v.value(attr) == Some(&Value::Bool(value)))
        };
        if !is("locked", true) && !is("visible", false) {
            add(stage, &layer, &mut out);
        }
    }
    out
}

/// The objects (not layers) in `within` whose `attr` is `value`.
fn with(stage: &Stage, within: &PrimPath, attr: &str, value: bool, out: &mut Vec<PrimPath>) {
    for art in query::artwork(stage, within) {
        let Some(view) = stage.prim(&art) else {
            continue;
        };
        if view.value(attr) == Some(&Value::Bool(value)) && !view.is_a(&PrimType::ART_LAYER) {
            out.push(art.clone());
        }
        with(stage, &art, attr, value, out);
    }
}

fn is_group(stage: &Stage, art: &PrimPath) -> bool {
    let view = stage.prim(art);
    view.is_some_and(|v| {
        let live = v.value("live:kind").and_then(Value::as_str);
        v.is_a(&PrimType::ART_GROUP) && live.is_none_or(|kind| kind == "none")
    })
}

/// Whether something in the group is its clipping path.
fn clips(stage: &Stage, group: &PrimPath) -> bool {
    query::artwork(stage, group).iter().any(|inside| {
        let view = stage.prim(inside);
        view.is_some_and(|v| v.value("clips") == Some(&Value::Bool(true)))
    })
}
