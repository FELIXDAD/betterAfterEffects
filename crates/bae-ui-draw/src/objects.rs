//! What the Edit, Object and Select menus do with the selected objects.

use bae_app::Resources;
use bae_draw::commands::new_name;
use bae_draw::{pick, query};
use bae_model::{PrimPath, PrimType, Stage, Value};
use bae_ui::PanelContext;
use serde_json::json;

use crate::state;

pub struct Item {
    pub id: &'static str,
    /// The menu and a submenu.
    pub menu: &'static [&'static str],
    pub title: &'static str,
    pub title_zh: &'static str,
    /// Of Illustrator; empty: none.
    pub key: &'static str,
    /// Without a selection it is grey.
    pub needs: bool,
}

const fn item(
    id: &'static str,
    menu: &'static [&'static str],
    title: &'static str,
    title_zh: &'static str,
    key: &'static str,
    needs: bool,
) -> Item {
    Item {
        id,
        menu,
        title,
        title_zh,
        key,
        needs,
    }
}

const ARRANGE: &[&str] = &["Object", "Arrange"];
const MASK: &[&str] = &["Object", "Clipping Mask"];
const LOCK: &[&str] = &["Object", "Lock"];
const HIDE: &[&str] = &["Object", "Hide"];

/// In the order of the menus.
pub const ITEMS: &[Item] = &[
    item("draw.clear", &["Edit"], "Clear", "清除", "Delete", true),
    item(
        "draw.to_front",
        ARRANGE,
        "Bring to Front",
        "置于顶层",
        "Cmd+Shift+]",
        true,
    ),
    item(
        "draw.forward",
        ARRANGE,
        "Bring Forward",
        "前移一层",
        "Cmd+]",
        true,
    ),
    item(
        "draw.backward",
        ARRANGE,
        "Send Backward",
        "后移一层",
        "Cmd+[",
        true,
    ),
    item(
        "draw.to_back",
        ARRANGE,
        "Send to Back",
        "置于底层",
        "Cmd+Shift+[",
        true,
    ),
    item("draw.group", &["Object"], "Group", "编组", "Cmd+G", true),
    item(
        "draw.ungroup",
        &["Object"],
        "Ungroup",
        "取消编组",
        "Cmd+Shift+G",
        true,
    ),
    item("draw.lock", LOCK, "Selection", "所选对象", "Cmd+2", true),
    item(
        "draw.unlock_all",
        &["Object"],
        "Unlock All",
        "全部解锁",
        "Cmd+Alt+2",
        false,
    ),
    item("draw.hide", HIDE, "Selection", "所选对象", "Cmd+3", true),
    item(
        "draw.show_all",
        &["Object"],
        "Show All",
        "显示全部",
        "Cmd+Alt+3",
        false,
    ),
    item("draw.make_mask", MASK, "Make", "建立", "Cmd+7", true),
    item(
        "draw.release_mask",
        MASK,
        "Release",
        "释放",
        "Cmd+Alt+7",
        true,
    ),
    item(
        "draw.select_all",
        &["Select"],
        "All",
        "全部",
        "Cmd+A",
        false,
    ),
    item(
        "draw.deselect",
        &["Select"],
        "Deselect",
        "取消选择",
        "Cmd+Shift+A",
        true,
    ),
    item("draw.inverse", &["Select"], "Inverse", "反向", "", false),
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

pub const ZH: &[(&str, &str)] = &[
    ("Object", "对象"),
    ("Select", "选择"),
    ("Arrange", "排列"),
    ("Clipping Mask", "剪切蒙版"),
    ("Lock", "锁定"),
    ("Hide", "隐藏"),
];
