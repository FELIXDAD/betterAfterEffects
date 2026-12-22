//! What follows when a layer's source changes its size, or the layer shows a
//! source of another size (all measured in AE 26.2.1). AE keeps a layer's
//! anchor point, mask paths and effect points as fractions of the source's
//! size, so they stay at the same place in the picture. Where effects work in
//! the comp's pixels ([`crate::effect::effects_in_comp_space`]) their points are
//! fractions of the comp's size instead; text and shape layers have no source,
//! so their anchor points and masks are plain pixels.

use bae_model::{CommandError, PrimPath, PrimType, Stage, Transaction, Value};

use crate::query;
use crate::util::write_attr;

const ANCHOR: &str = "transform:anchor_point";

/// The size of `source` (a comp or footage item, `None` without pictures).
pub(crate) fn size_of(stage: &Stage, source: &PrimPath) -> Option<[f64; 2]> {
    crate::layer::source_size_and_duration(stage, source)
        .map(|(size, _)| size)
        .filter(|size| size.iter().all(|v| *v > 0.0))
}

/// The layers of every comp that show `source`.
pub(crate) fn users(stage: &Stage, source: &PrimPath) -> Vec<PrimPath> {
    query::comps(stage)
        .iter()
        .flat_map(|c| query::comp_layers(stage, c))
        .filter(|l| {
            stage
                .prim(l)
                .and_then(|v| v.value("source").and_then(Value::as_prim_ref).cloned())
                .as_ref()
                == Some(source)
        })
        .collect()
}

/// `source`, `old` pixels large before, has another size now: the layers that
/// show it follow, and for a comp the effect points its own layers keep in its
/// pixels.
pub(crate) fn resized(
    tx: &mut Transaction<'_>,
    source: &PrimPath,
    old: Option<[f64; 2]>,
) -> Result<(), CommandError> {
    let Some(by) = factors(old, size_of(tx.stage(), source)) else {
        return Ok(());
    };
    let showing = users(tx.stage(), source);
    follow(tx, &showing, by)?;
    if query::comp_info(tx.stage(), source).is_none() {
        return Ok(());
    }
    let own: Vec<PrimPath> = query::comp_layers(tx.stage(), source)
        .into_iter()
        .filter(|l| crate::effect::effects_in_comp_space(tx.stage(), l))
        .collect();
    tx.allow_locked(|tx| own.iter().try_for_each(|l| effect_points(tx, l, by)))
}

/// `layer` shows another source, `old` pixels large before.
pub(crate) fn replaced(
    tx: &mut Transaction<'_>,
    layer: &PrimPath,
    old: Option<[f64; 2]>,
) -> Result<(), CommandError> {
    let source = tx
        .stage()
        .prim(layer)
        .and_then(|v| v.value("source").and_then(Value::as_prim_ref).cloned());
    let new = source.and_then(|s| size_of(tx.stage(), &s));
    match factors(old, new) {
        Some(by) => follow(tx, std::slice::from_ref(layer), by),
        None => Ok(()),
    }
}

/// Text and shape layers have none (an imported one can still name one).
fn has_source(stage: &Stage, layer: &PrimPath) -> bool {
    !matches!(
        query::layer_kind(stage, layer).as_deref(),
        Some("text" | "shape")
    )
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

/// Scales what `layers` keep as fractions of their source's size, on locked
/// layers too.
fn follow(tx: &mut Transaction<'_>, layers: &[PrimPath], by: [f64; 2]) -> Result<(), CommandError> {
    tx.allow_locked(|tx| {
        for layer in layers {
            if !has_source(tx.stage(), layer) {
                continue;
            }
            scale(tx, layer, ANCHOR, by)?;
            let masks = layer.child("masks").map(|f| tx.stage().children(&f));
            for mask in masks.into_iter().flatten() {
                scale(tx, &mask, "path", by)?;
            }
            if !crate::effect::effects_in_comp_space(tx.stage(), layer) {
                effect_points(tx, layer, by)?;
            }
        }
        Ok(())
    })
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
