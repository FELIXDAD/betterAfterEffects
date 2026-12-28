//! Object ▸ Live Paint, and Gap Options.
// Covers in part: `ai:menu/Make Planet X`, `ai:menu/Marge Planet X`, `ai:menu/Release Planet X`, `ai:menu/Expand Planet X`: areas have paints and lines have those of their paths; saved in .ai files as groups of paths; not compared with Illustrator yet
// Covers in part: `ai:menu/Planet X Options`: how many gaps there are is not said, no paths are made of them, no color of one's own
// Covers in part: `ai:menu/Show Gaps Planet X`: always red

use bae_draw::commands::new_name;
use bae_draw::live_paint::LivePaint;
use bae_model::{PrimPath, Stage};
use bae_ui::{Invocation, PanelContext};
use bae_ui_panels::table::{Value as Shown, Values, Window};
use serde_json::{Map, Value as Json, json};

use crate::i18n::tr;
use crate::state::{self, DrawState};

pub const GAPS: &str = "ai.gap_options";
/// Small, medium and large gaps, in points.
const SIZES: [(&str, f64); 3] = [("small", 3.0), ("medium", 6.0), ("large", 12.0)];

const FIRST: &str = "Select a Live Paint group first";
const PATHS: &str = "Select paths to make a Live Paint group of them";
const BOTH: &str = "Select a Live Paint group and the paths that go into it";
pub const ZH: &[(&str, &str)] = &[
    (FIRST, "请先选中一个实时上色组"),
    (PATHS, "请选中几条路径，再建立实时上色"),
    (BOTH, "请选中一个实时上色组，和要并进去的路径"),
];

fn live(stage: &Stage, art: &PrimPath) -> Option<LivePaint> {
    LivePaint::of(&stage.prim(art)?)
}

fn groups(stage: &Stage, objects: &[PrimPath]) -> Vec<PrimPath> {
    let is = |o: &&PrimPath| live(stage, o).is_some();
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
    let all = groups(stage, selection);
    match id {
        "draw.live_paint_make" => {
            if selection.is_empty() || !all.is_empty() {
                return say(PATHS, run);
            }
            let name = new_name("live_paint");
            state.select_after(stage, vec![name.clone()]);
            run(
                "live_paint.make",
                json!({"objects": selection, "prim": name}),
            );
        }
        "draw.live_paint_merge" => {
            let Some(group) = all.first().filter(|_| selection.len() > 1) else {
                return say(BOTH, run);
            };
            let others: Vec<&PrimPath> = selection.iter().filter(|o| *o != group).collect();
            state.select(vec![group.clone()]);
            run(
                "live_paint.merge",
                json!({"group": group, "objects": others}),
            );
        }
        _ if all.is_empty() => say(FIRST, run),
        "draw.live_paint_release" => run("live_paint.release", json!({"objects": all})),
        "draw.live_paint_expand" => run("live_paint.expand", json!({"objects": all})),
        _ => {}
    }
}

pub fn is_missing(window: &str, control: &str) -> bool {
    window == GAPS && ["preview_color", "close_gaps", "defaults"].contains(&control)
}

/// It shows how wide the gaps of the group that is selected can be.
pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    if window.id != GAPS {
        return;
    }
    let selection = state::of(cx.resources).lock().selection(cx.stage);
    let own = selection.iter().find_map(|o| live(cx.stage, o));
    let gap = own.map_or(0.0, |own| own.gap);
    let known = SIZES.iter().find(|(_, size)| *size == gap);
    values.insert("detect", Shown::On(gap > 0.0));
    let stops = known.map_or("small", |(name, _)| name);
    values.insert("stops", Shown::Text(stops.to_owned()));
    values.insert("custom", Shown::On(gap > 0.0 && known.is_none()));
    values.insert(
        "custom_gap",
        Shown::Number(if gap > 0.0 { gap } else { 3.0 }),
    );
}

/// What OK of the dialog runs.
pub fn runs(
    cx: &PanelContext<'_>,
    values: &Map<String, Json>,
    selection: &[PrimPath],
) -> Option<Invocation> {
    let all = groups(cx.stage, selection);
    let on = |id: &str| values.get(id).and_then(Json::as_bool) == Some(true);
    let stops = values.get("stops").and_then(Json::as_str);
    let size = SIZES.iter().find(|(name, _)| Some(*name) == stops);
    let gap = match (on("detect"), on("custom")) {
        (false, _) => 0.0,
        (_, true) => values.get("custom_gap")?.as_f64()?,
        _ => size?.1,
    };
    let params = json!({"objects": all, "gap": gap});
    (!all.is_empty()).then(|| Invocation::with_params("live_paint.gaps", params))
}
