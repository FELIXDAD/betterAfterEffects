//! What changes along when the user picks a color for one of BAE's own effects.

use bae_model::{Change, PrimPath, Stage, Time, Value, effect};

use crate::picked_sliders;

/// The edits (`attr.set_many`) that follow the user's since revision `before`, as in AE: a
/// color picked for an effect BAE draws sets the sliders it stands for ([`picked_sliders`]).
/// `by_plugin`: whether an AE plug-in draws the effect of that name, which then sees to it
/// itself. `now`: the playhead where the effect is, and that in the time of its keyframes.
pub fn picked_colors(
    stage: &Stage,
    before: u64,
    by_plugin: &dyn Fn(&str) -> bool,
    now: &dyn Fn(&PrimPath) -> Option<(Time, Time)>,
) -> Vec<serde_json::Value> {
    let events = stage.changes_since(before).into_iter().flatten();
    let mut edits = Vec::new();
    for change in events.flat_map(|event| &event.changes) {
        let Change::AttrChanged { path, attr, .. } = change else {
            continue;
        };
        let sliders = || {
            let id = effect::param_id(attr)?;
            let name = stage.prim(path)?.value("match_name")?.as_str()?.to_owned();
            picked_sliders(&name, id, [0.0; 4])?;
            if by_plugin(&name) {
                return None;
            }
            let (time, own) = now(path).unwrap_or_default();
            let Value::Color(picked) = color_at(stage, path, attr, (time, own))? else {
                return None;
            };
            Some((picked_sliders(&name, id, picked)?, own))
        };
        let Some((sliders, time)) = sliders() else {
            continue;
        };
        edits.extend(sliders.map(|(id, v)| {
            let attr = effect::param_attr(id);
            serde_json::json!({"path": path, "attr": attr, "time": time, "value": Value::Float(v)})
        }));
    }
    edits
}

/// What `attr` of `path` is at the playhead.
fn color_at(
    stage: &Stage,
    path: &PrimPath,
    attr: &str,
    (time, own): (Time, Time),
) -> Option<Value> {
    let prim = stage.prim(path)?;
    let spec = prim.attr(attr)?;
    // Just picked: it is there as it was picked.
    if spec.expression.is_none()
        && let Some(key) = spec.keyframes.get(&own)
    {
        return Some(key.value.clone());
    }
    let mut eval = bae_anim::Evaluator::new();
    let value = eval.evaluate_attribute(stage, path, attr, time).ok();
    value.or_else(|| spec.value.clone())
}
