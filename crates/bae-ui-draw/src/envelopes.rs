//! Object ▸ Envelope Distort: with a warp or the topmost object, taken apart, made of outlines.
// Covers in part: `ai:menu/Make Warp`: pictures are not bent, gradients stay where they are, saved in .ai files as outlines
// Covers in part: `ai:menu/Make Envelope`: how the sides of the topmost object are found is not compared with Illustrator yet; pictures are not bent, saved in .ai files as outlines
// Covers in part: `ai:menu/Release Envelope`, `ai:menu/Expand Envelope`: not compared with Illustrator yet

use bae_draw::commands::new_name;
use bae_draw::envelope::{Envelope, style_name};
use bae_draw::query;
use bae_model::{PrimPath, Stage};
use bae_ui::{Invocation, PanelContext};
use bae_ui_panels::table::{Value as Shown, Values, Window};
use serde_json::{Map, Value as Json, json};

use crate::i18n::tr;
use crate::state::{self, DrawState};

/// The dialog of the menu; that of the Effect menu is another.
pub const WARP: &str = "ai.warp";
const MAKE: &str = "envelope.make";
const SET: &str = "envelope.set";

pub const ZH: &[(&str, &str)] = &[
    ("Select an envelope first", "请先选中一个封套"),
    (
        "Select objects, and above them the path they are to be bent into",
        "请选中几个对象，最上面要有一条路径当封套",
    ),
];

fn envelopes(stage: &Stage, objects: &[PrimPath]) -> Vec<PrimPath> {
    let is = |o: &&PrimPath| stage.prim(o).is_some_and(|v| Envelope::of(&v).is_some());
    objects.iter().filter(is).cloned().collect()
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
    if id == "draw.envelope_top" {
        let first = bae_draw::commands::in_order(stage, selection.to_vec());
        let is_path = first.first().and_then(|o| stage.prim(o));
        let is_path = is_path.is_some_and(|v| v.is_a(&bae_model::PrimType::ART_PATH));
        if selection.len() < 2 || !is_path {
            let text = "Select objects, and above them the path they are to be bent into";
            return say(text, run);
        }
        let name = new_name("envelope");
        state.select_after(stage, vec![name.clone()]);
        let params = json!({"objects": selection, "top": true, "prim": name});
        return run(MAKE, params);
    }
    let all = envelopes(stage, selection);
    if all.is_empty() {
        return say("Select an envelope first", run);
    }
    match id {
        "draw.envelope_release" => {
            let inside = all.iter().flat_map(|e| query::artwork(stage, e));
            let names = inside.map(|o| o.name().to_owned()).collect();
            state.select_after(stage, names);
            run("envelope.release", json!({"objects": all}));
        }
        "draw.envelope_expand" => run("envelope.expand", json!({"objects": all})),
        _ => {}
    }
}

/// It shows the warp of the envelope that is selected.
pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    if window.id != WARP {
        return;
    }
    let selection = state::of(cx.resources).lock().selection(cx.stage);
    let all = envelopes(cx.stage, &selection);
    let first = all.first().and_then(|e| Envelope::of(&cx.stage.prim(e)?));
    let Some(Envelope::Warp(warp)) = first else {
        return;
    };
    let axis = if warp.turned {
        "vertical"
    } else {
        "horizontal"
    };
    values.insert("style", Shown::Text(style_name(warp.style)));
    values.insert("axis", Shown::Text(axis.to_owned()));
    for (id, value) in [
        ("bend", warp.bend),
        ("horizontal", warp.horizontal),
        ("vertical", warp.vertical),
    ] {
        // (0.29 of a hundred is 29.)
        let percent = (value * 1e11).round() / 1e9;
        values.insert(id, Shown::Number(percent));
    }
}

/// Of an envelope it sets the warp; of anything else it makes one.
pub fn runs(
    cx: &PanelContext<'_>,
    values: Map<String, Json>,
    selection: &[PrimPath],
) -> Option<Invocation> {
    if selection.is_empty() {
        return None;
    }
    let all = envelopes(cx.stage, selection);
    let mut params = Json::Object(values);
    let (command, objects) = match all.is_empty() {
        true => (MAKE, selection.to_vec()),
        false => (SET, all),
    };
    params["objects"] = json!(objects);
    Some(Invocation::with_params(command, params))
}

/// OK: what it made is selected.
pub fn ran(cx: &PanelContext<'_>, does: &Invocation) {
    if does.id == MAKE {
        let state = state::of(cx.resources);
        let mut state = state.lock();
        state.select(Vec::new());
        state.select_new_after(cx.stage);
    }
}

#[cfg(test)]
mod tests {
    use bae_model::Value;

    use super::*;
    use crate::testing::{Desk, rectangle};

    /// The dialog makes one, and then sets it; the menu takes the topmost object.
    #[test]
    fn an_envelope_is_made_set_and_taken_apart() {
        let red = [
            ("fill:kind", Value::Enum("color".into())),
            ("fill:color", Value::Color([1.0, 0.0, 0.0, 1.0])),
        ];
        let one = |x: f64| rectangle([x, 100.0, 40.0, 20.0], &red);
        let mut desk = Desk::new(vec![one(100.0), one(200.0)]);
        let art = desk.objects.clone();
        let mut values = Map::new();
        values.insert("style".into(), "flag".into());
        values.insert("bend".into(), 20.into());
        let ok = |desk: &mut Desk, values: &Map<String, Json>| {
            let selection = desk.state.lock().selection(&desk.stage);
            desk.go(|cx| {
                let does = runs(cx, values.clone(), &selection).unwrap();
                ran(cx, &does);
                cx.invoke_with(&does.id, does.params);
            });
            desk.state.lock().selection(&desk.stage)
        };
        desk.state.lock().select(vec![art[0].clone()]);
        let made = ok(&mut desk, &values);
        assert_eq!(made.len(), 1, "{made:?}");
        let bend = |desk: &Desk, art: &PrimPath| match Envelope::of(&desk.stage.prim(art).unwrap())
        {
            Some(Envelope::Warp(warp)) => (warp.style, warp.bend),
            other => panic!("{other:?}"),
        };
        assert_eq!(bend(&desk, &made[0]), (8, 0.2));
        values.insert("bend".into(), (-20).into());
        assert_eq!(ok(&mut desk, &values), made);
        assert_eq!(bend(&desk, &made[0]), (8, -0.2));
        assert!(desk.go(|cx| crate::objects::act("draw.envelope_release", cx)));
        assert_eq!(desk.state.lock().selection(&desk.stage), art[..1]);

        desk.state.lock().select(art);
        assert!(desk.go(|cx| crate::objects::act("draw.envelope_top", cx)));
        let made = desk.state.lock().selection(&desk.stage);
        let is = Envelope::of(&desk.stage.prim(&made[0]).unwrap());
        assert_eq!(is, Some(Envelope::Shape));
    }
}
