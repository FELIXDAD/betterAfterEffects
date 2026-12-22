//! What follows when the size a layer's points are kept relative to changes
//! (all measured in AE 26.2.1). AE keeps effect points as fractions of the size
//! of the image the effects work on: the layer's source, or the comp where they
//! work in its pixels ([`crate::effect::effects_in_comp_space`]).

use bae_model::{CommandError, PrimPath, PrimType, Stage, Transaction, Value};

use crate::query;
use crate::util::write_attr;

/// The size of `source` (a comp or footage item, `None` without pictures).
pub(crate) fn size_of(stage: &Stage, source: &PrimPath) -> Option<[f64; 2]> {
    crate::layer::source_size_and_duration(stage, source)
        .map(|(size, _)| size)
        .filter(|size| size.iter().all(|v| *v > 0.0))
}

/// `layer`'s Collapse Transformations switch was set; `in_comp`: its effects
/// worked in the comp's pixels before. AE keeps the fractions, so the points'
/// numbers change: [300, 120] of a 500 × 300 pre-comp in a 1920 × 1080 comp
/// becomes [1152, 432].
pub(crate) fn collapsed(
    tx: &mut Transaction<'_>,
    layer: &PrimPath,
    in_comp: bool,
) -> Result<(), CommandError> {
    let stage = tx.stage();
    let now = crate::effect::effects_in_comp_space(stage, layer);
    if now == in_comp {
        return Ok(());
    }
    let source = stage
        .prim(layer)
        .and_then(|v| v.value("source").and_then(Value::as_prim_ref).cloned())
        .and_then(|s| size_of(stage, &s));
    let comp = query::owning_comp(stage, layer).and_then(|c| size_of(stage, &c));
    let by = if now {
        factors(source, comp)
    } else {
        factors(comp, source)
    };
    match by {
        Some(by) => tx.allow_locked(|tx| effect_points(tx, layer, by)),
        None => Ok(()),
    }
}

fn factors(old: Option<[f64; 2]>, new: Option<[f64; 2]>) -> Option<[f64; 2]> {
    let ([ow, oh], [nw, nh]) = (old?, new?);
    let by = [nw / ow, nh / oh];
    (by != [1.0, 1.0]).then_some(by)
}

/// Scales the point parameters of `layer`'s effects.
fn effect_points(
    tx: &mut Transaction<'_>,
    layer: &PrimPath,
    by: [f64; 2],
) -> Result<(), CommandError> {
    let effects = layer.child("effects").map(|f| tx.stage().children(&f));
    for effect in effects.into_iter().flatten() {
        let Some(view) = tx
            .stage()
            .prim(&effect)
            .filter(|v| v.is_a(&PrimType::EFFECT))
        else {
            continue;
        };
        // Only points are vectors (`ParamKind::value_type`).
        let points: Vec<String> = view
            .attr_names()
            .into_iter()
            .filter(|a| {
                bae_model::effect::param_id(a).is_some()
                    && view.attr(a).is_some_and(|spec| {
                        spec.value
                            .iter()
                            .chain(spec.keyframes.values().map(|k| &k.value))
                            .any(|v| matches!(v, Value::Vec2(_) | Value::Vec3(_)))
                    })
            })
            .map(|a| a.to_string())
            .collect();
        for attr in points {
            scale(tx, &effect, &attr, by)?;
        }
    }
    Ok(())
}

fn scale(
    tx: &mut Transaction<'_>,
    prim: &PrimPath,
    attr: &str,
    by: [f64; 2],
) -> Result<(), CommandError> {
    let Some(mut spec) = query::attr_spec(tx.stage(), prim, attr).cloned() else {
        return Ok(());
    };
    spec.scale_points(by);
    write_attr(tx, prim, attr, spec)
}
