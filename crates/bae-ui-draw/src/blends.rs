//! Object ▸ Blend, its options and the blend tool: a click on one object, then on another, makes a
//! blend of them; one more click puts one more into it.
// Covers in part: `ai:menu/Path Blend Make`, `ai:menu/Path Blend Release`, `ai:menu/Path Blend Options`, `ai:menu/Path Blend Expand`: how unlike outlines go over into each other and how many steps a smooth one has is not compared with Illustrator yet; saved in .ai files as a group of its steps
// Covers in part: `ai:menu/Path Blend Replace Spine`, `ai:menu/Path Blend Reverse Spine`, `ai:menu/Path Blend Reverse Stack`: not compared with Illustrator yet
// Covers in part: `ai:tool/Adobe Blend Tool`: always from the anchors that fit best, not from the one that is clicked; not compared with Illustrator yet

use bae_draw::blend::{Blend, Spacing};
use bae_draw::commands::new_name;
use bae_draw::units::Units;
use bae_draw::{pick, query};
use bae_model::{PrimPath, Stage};
use bae_ui::{Invocation, PanelContext};
use bae_ui_panels::table::{Value as Shown, Values, Window};
use bae_ui_panels::view::Screen;
use egui::{CursorIcon, Ui};
use serde_json::{Map, Value as Json, json};

use crate::canvas::select::REACH;
use crate::i18n::tr;
use crate::state::{self, DrawState};

pub const OPTIONS: &str = "ai.blend_options";
const SET: &str = "blend.set";
const MAKE: &str = "blend.make";

pub const ZH: &[(&str, &str)] = &[
    (
        "Select two or more objects to blend them",
        "请选中两个以上的对象来混合",
    ),
    ("Select a blend first", "请先选中一个混合"),
    (
        "Select one blend and one path for it to lie on",
        "请选中一个混合和一条路径，混合会沿着它排",
    ),
];

fn is_blend(stage: &Stage, art: &PrimPath) -> bool {
    stage.prim(art).is_some_and(|v| Blend::of(&v).is_some())
}

/// Which of `objects` are blends that can be changed.
fn blends(stage: &Stage, objects: &[PrimPath]) -> Vec<PrimPath> {
    let all = objects.iter().filter(|o| is_blend(stage, o));
    all.cloned().collect()
}

/// What the commands take of the values of the dialog.
fn params(of: &dyn Fn(&str) -> Option<Json>) -> Json {
    let word = |id: &str, usual: &str| {
        let known = of(id).and_then(|v| v.as_str().map(str::to_owned));
        known.unwrap_or_else(|| usual.to_owned())
    };
    let number = |id: &str, usual: f64| of(id).and_then(|v| v.as_f64()).unwrap_or(usual);
    json!({
        "spacing": word("spacing", "smooth"),
        "steps": number("steps", 8.0).round() as i64,
        "distance": number("distance", 4.0),
        "orientation": word("orientation", "page"),
    })
}

/// A line of the menu was chosen.
pub fn act(
    id: &str,
    stage: &Stage,
    state: &mut DrawState,
    selection: &[PrimPath],
    run: &mut dyn FnMut(&str, Json),
) {
    let say = |text: &str, run: &mut dyn FnMut(&str, Json)| {
        run(bae_ui::action::ids::NOTICE, json!({"text": tr(text)}));
    };
    if id == "draw.blend_make" {
        match selection.len() < 2 {
            true => say("Select two or more objects to blend them", run),
            false => make(stage, state, selection, run),
        }
        return;
    }
    let all = blends(stage, selection);
    if all.is_empty() {
        return say("Select a blend first", run);
    }
    match id {
        "draw.blend_release" => {
            let inside = all.iter().flat_map(|b| query::artwork(stage, b));
            let names = inside.map(|o| o.name().to_owned()).collect();
            state.select_after(stage, names);
            run("blend.release", json!({"objects": all}));
        }
        "draw.blend_expand" => run("blend.expand", json!({"objects": all})),
        "draw.blend_spine" => {
            let is_path = |o: &&PrimPath| {
                let view = stage.prim(o);
                view.is_some_and(|v| v.is_a(&bae_model::PrimType::ART_PATH))
            };
            let paths: Vec<&PrimPath> = selection.iter().filter(is_path).collect();
            let ([blend], [path], 2) = (all.as_slice(), paths.as_slice(), selection.len()) else {
                let text = "Select one blend and one path for it to lie on";
                return say(text, run);
            };
            state.select(vec![blend.clone()]);
            run("blend.replace_spine", json!({"objects": [blend, path]}));
        }
        "draw.blend_reverse_spine" => run("blend.reverse", json!({"objects": all})),
        "draw.blend_reverse_order" => {
            run("blend.reverse", json!({"objects": all, "order": true}));
        }
        _ => {}
    }
}

/// As the options were set last.
fn make(
    stage: &Stage,
    state: &mut DrawState,
    objects: &[PrimPath],
    run: &mut dyn FnMut(&str, Json),
) {
    let mut params = params(&|id| state.tool_options.get(OPTIONS, id));
    let name = new_name("blend");
    params["objects"] = json!(objects);
    params["prim"] = json!(name);
    state.select_after(stage, vec![name]);
    run(MAKE, params);
}

// ---------------------------------------------------------------- the dialog

/// It shows what the blend that is selected has; without one, what the next one will have.
pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    if window.id != OPTIONS {
        return;
    }
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    let selected = blends(cx.stage, &state.selection(cx.stage));
    let blend = selected.first().and_then(|b| Blend::of(&cx.stage.prim(b)?));
    let now = match blend {
        Some(blend) => {
            let known = selected.first().and_then(|b| cx.stage.prim(b));
            let number = |attr: &str, usual: f64| {
                let value = known.as_ref().and_then(|v| v.value(attr)?.as_f64());
                value.unwrap_or(usual)
            };
            let (steps, distance) = (number("blend:steps", 8.0), number("blend:distance", 4.0));
            let spacing = match blend.spacing {
                Spacing::Smooth => "smooth",
                Spacing::Steps(_) => "steps",
                Spacing::Distance(_) => "distance",
            };
            let orientation = if blend.along { "path" } else { "page" };
            json!({
                "spacing": spacing, "steps": steps, "distance": distance, "orientation": orientation,
            })
        }
        None => params(&|id| state.tool_options.get(OPTIONS, id)),
    };
    window.each(&mut |part| match now.get(part.id) {
        Some(Json::Number(n)) => {
            values.extend(n.as_f64().map(|n| (part.id, Shown::Number(n))));
        }
        Some(Json::String(word)) => _ = values.insert(part.id, Shown::Text(word.clone())),
        _ => {}
    });
}

/// `None`: OK was of another dialog.
pub fn runs(
    cx: &PanelContext<'_>,
    window: &str,
    values: &Map<String, Json>,
    selection: &[PrimPath],
) -> Option<Invocation> {
    if window != OPTIONS {
        return None;
    }
    let mut params = params(&|id| values.get(id).cloned());
    let all = blends(cx.stage, selection);
    if all.is_empty() {
        // (For the next one.)
        let all = params.as_object().cloned().unwrap_or_default();
        return crate::tool_options::runs(OPTIONS, all);
    }
    params["objects"] = json!(all);
    Some(Invocation::with_params(SET, params))
}

/// The next one is as the last one was set.
pub fn ran(cx: &PanelContext<'_>, does: &Invocation) {
    if does.id != SET {
        return;
    }
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    let all = does.params.as_object().into_iter().flatten();
    for (id, value) in all.filter(|(id, _)| *id != "objects") {
        state.tool_options.set(OPTIONS, id, value.clone());
    }
}

// ---------------------------------------------------------------- the tool

/// One frame of the pointer over the canvas.
pub fn pointer(
    ui: &Ui,
    cx: &mut PanelContext<'_>,
    response: &egui::Response,
    screen: Screen,
    units: &Units,
    state: &mut DrawState,
) {
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
    }
    let Some(at) = response
        .interact_pointer_pos()
        .filter(|_| response.clicked())
    else {
        return;
    };
    let stage = cx.stage;
    let Some(hit) = pick::at(units, stage, screen.point_at(at), REACH / screen.zoom) else {
        return;
    };
    let selection = state.selection(stage);
    // What the next click goes with: the object of the last one, or the blend that it made.
    let last = match selection.as_slice() {
        [last] if state.blending && *last != hit => last.clone(),
        _ => {
            state.blending = true;
            return state.select(vec![hit]);
        }
    };
    let mut run = |command: &str, params| cx.invoke_with(command, params);
    let into =
        |object: &PrimPath, blend: &PrimPath| json!({"objects": [object], "to": {"into": blend}});
    match (is_blend(stage, &last), is_blend(stage, &hit)) {
        (true, _) => run("art.reorder", into(&hit, &last)),
        (false, true) => {
            state.select(vec![hit.clone()]);
            run("art.reorder", into(&last, &hit));
        }
        (false, false) => make(stage, state, &[last, hit], &mut run),
    }
}

#[cfg(test)]
mod tests {
    use bae_model::Value;

    use super::*;
    use crate::testing::{Desk, rectangle};

    fn desk(count: usize) -> Desk {
        let red = [
            ("fill:kind", Value::Enum("color".into())),
            ("fill:color", Value::Color([1.0, 0.0, 0.0, 1.0])),
        ];
        let one = |i: usize| rectangle([100.0 * i as f64, 0.0, 20.0, 20.0], &red);
        Desk::new((0..count).map(one).collect())
    }

    fn act(desk: &mut Desk, id: &str) {
        assert!(desk.go(|cx| crate::objects::act(id, cx)));
    }

    fn selected(desk: &Desk) -> Vec<PrimPath> {
        desk.state.lock().selection(&desk.stage)
    }

    fn the_one(desk: &Desk) -> PrimPath {
        let all = selected(desk);
        assert_eq!(all.len(), 1);
        all[0].clone()
    }

    #[test]
    fn the_menu_makes_a_blend_and_takes_it_apart() {
        let mut desk = desk(2);
        let art = desk.objects.clone();
        desk.state.lock().select(art.clone());
        act(&mut desk, "draw.blend_make");
        let blend = the_one(&desk);
        assert!(is_blend(&desk.stage, &blend));
        assert_eq!(query::artwork(&desk.stage, &blend).len(), 2);
        act(&mut desk, "draw.blend_release");
        assert!(desk.stage.prim(&art[0]).is_some());
        assert_eq!(selected(&desk).len(), 2);
        desk.undo();
        // (Undo takes back one step, not what is selected.)
        desk.state.lock().select(vec![blend.clone()]);
        act(&mut desk, "draw.blend_expand");
        assert!(!is_blend(&desk.stage, &blend));
        assert!(query::artwork(&desk.stage, &blend).len() > 2);
    }

    /// Without a blend it is for the next one.
    #[test]
    fn the_dialog_sets_the_blend_or_the_next_one() {
        let mut desk = desk(3);
        let art = desk.objects.clone();
        let mut values = Map::new();
        values.insert("spacing".into(), "steps".into());
        values.insert("steps".into(), 3.0.into());
        let ok = |desk: &mut Desk, values: &Map<String, Json>| {
            let selection = selected(desk);
            desk.go(|cx| {
                let does = runs(cx, OPTIONS, values, &selection).unwrap();
                if !crate::tool_options::act(&does.id, &does.params, cx) {
                    ran(cx, &does);
                    cx.invoke_with(&does.id, does.params);
                }
            });
        };
        ok(&mut desk, &values);
        desk.state.lock().select(art[..2].to_vec());
        act(&mut desk, "draw.blend_make");
        let blend = the_one(&desk);
        let steps = |desk: &Desk| {
            Blend::of(&desk.stage.prim(&blend).unwrap())
                .unwrap()
                .spacing
        };
        assert_eq!(steps(&desk), Spacing::Steps(3));
        values.insert("steps".into(), 5.0.into());
        ok(&mut desk, &values);
        assert_eq!(steps(&desk), Spacing::Steps(5));
    }

    #[test]
    fn a_path_becomes_the_line_of_a_blend() {
        let mut desk = desk(3);
        let art = desk.objects.clone();
        desk.state.lock().select(art[..2].to_vec());
        act(&mut desk, "draw.blend_make");
        let blend = the_one(&desk);
        desk.state
            .lock()
            .select(vec![blend.clone(), art[2].clone()]);
        act(&mut desk, "draw.blend_spine");
        assert_eq!(selected(&desk), [blend.clone()]);
        let (line, objects) = bae_draw::blend::parts(&desk.stage, &blend);
        assert!(line.is_some());
        assert_eq!(objects.len(), 2);
    }
}
