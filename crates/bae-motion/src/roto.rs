//! A seed stroke and its effect are one undoable document edit.
use crate::{
    effect, query,
    util::{ensure_unlocked, fail, set},
};
use bae_app::Registry;
use bae_model::ColdSort as _;
use bae_model::{
    Command, CommandError, EffectDef, Op, PrimPath, Time, Transaction, Value, effect::param_attr,
};
use bae_vision::{
    EDGE_STROKES, FROZEN, ROTO, SPAN, STROKE_MODES, STROKES, Span, segments, span_value, spans,
};
use schemars::JsonSchema;
use serde::Deserialize;
use std::sync::Arc;

pub struct Stroke(pub Arc<Registry<EffectDef>>);

#[derive(Deserialize, JsonSchema)]
pub struct Params {
    layer: PrimPath,
    time: Time,
    points: Vec<[f64; 2]>,
    radius: f64,
    background: bool,
    #[serde(default)]
    refine: bool,
    #[serde(default)]
    manual: bool,
    #[serde(default)]
    quick: bool,
    #[serde(default)]
    new_base: bool,
}

impl Command for Stroke {
    type Params = Params;
    type Output = PrimPath;
    const ID: &'static str = "roto.stroke";
    const TITLE: &'static str = "Object Matte Stroke Foreground";
    const DESCRIPTION: &'static str = "Mark foreground or background on a source frame.";
    fn run(&self, tx: &mut Transaction<'_>, p: Params) -> Result<PrimPath, CommandError> {
        if !query::is_layer(tx.stage(), &p.layer)
            || p.points.is_empty()
            || !p.radius.is_finite()
            || p.radius <= 0.0
            || p.points.iter().flatten().any(|x| !x.is_finite())
        {
            return Err(fail(
                "A stroke needs a layer, finite points and a positive radius",
            ));
        }
        if (p.quick && p.manual) || (p.refine && (p.quick || p.manual)) {
            return Err(fail("Choose a single brush mode"));
        }
        ensure_unlocked(tx.stage(), std::slice::from_ref(&p.layer))?;
        let existing = effect::effects_of(tx.stage(), &p.layer)
            .into_iter()
            .find(|e| {
                tx.stage().prim(e).is_some_and(|prim| {
                    prim.value("match_name").and_then(Value::as_str) == Some(ROTO)
                })
            });
        let path = match existing {
            Some(path) => path,
            None => {
                if p.background || p.refine {
                    return Err(fail("Mark foreground first"));
                }
                let def = effect::find_def(&self.0, ROTO)
                    .ok_or_else(|| fail("Object Matte is unavailable"))?;
                effect::add_instance(tx, &p.layer, &def, None)?
            }
        };
        let prim = tx.stage().require_prim(&path)?;
        if prim
            .value(&param_attr(FROZEN))
            .and_then(Value::as_prim_ref)
            .is_some()
        {
            return Err(fail("Unfreeze the propagation span before painting"));
        }
        let mut ranges = spans(
            prim.value(&param_attr(SPAN)),
            prim.value(&param_attr(STROKES)),
        );
        let mut modes = match prim.value(&param_attr(STROKE_MODES)) {
            Some(Value::FloatList(v)) => v.clone(),
            _ => Vec::new(),
        };
        let attr = param_attr(if p.refine {
            bae_vision::EDGE_STROKES
        } else {
            STROKES
        });
        let mut data = match prim.value(&attr) {
            Some(Value::FloatList(v)) => v.clone(),
            _ => Vec::new(),
        };
        let bounds = bounds(tx.stage(), &p.layer).ok_or_else(|| fail("Missing composition"))?;
        if !(bounds.lo..=bounds.hi).contains(&p.time) {
            return Err(fail("The stroke is outside the layer"));
        }
        let active = ranges.iter().position(|s| s.contains(p.time));
        if active.is_none() || p.new_base {
            if p.background || p.refine {
                return Err(fail("Mark foreground first"));
            }
            if let Some(i) = active {
                let old = &mut ranges[i];
                match p.time.cmp(&old.base) {
                    std::cmp::Ordering::Less => old.start = bounds.after(p.time),
                    std::cmp::Ordering::Greater => old.end = bounds.before(p.time),
                    std::cmp::Ordering::Equal => return Err(fail("Already a base frame")),
                }
            }
            let mut next = Span {
                start: bounds.lo,
                base: p.time,
                end: bounds.hi,
            };
            for s in &ranges {
                if s.end < p.time {
                    next.start = next.start.max(bounds.after(s.end));
                }
                if s.start > p.time {
                    next.end = next.end.min(bounds.before(s.start));
                }
            }
            ranges.push(next);
            ranges.cold_sort_by_key(|s| s.start);
            set(tx, &path, &param_attr(SPAN), span_value(&ranges))?;
        }
        if !p.refine && (p.manual || p.quick || !modes.is_empty()) {
            let n = data.len() / bae_vision::SEGMENT_LEN;
            modes.resize(n, 0.);
            modes.resize(
                n + p.points.len(),
                if p.manual {
                    1.
                } else if p.quick {
                    2.
                } else {
                    0.
                },
            );
            set(
                tx,
                &path,
                &param_attr(STROKE_MODES),
                Value::FloatList(modes),
            )?;
        }
        bae_vision::append_stroke(
            &mut data,
            p.time,
            if p.background { -p.radius } else { p.radius },
            &p.points,
        );
        set(tx, &path, &attr, Value::FloatList(data))?;
        // AE 26's undo strings (BEE LStr/0795, 0796); a Refine Edge stroke
        // has none of its own there.
        tx.set_undo_label(if p.refine {
            "Refine Edge Stroke"
        } else if p.background {
            "Object Matte Stroke Background"
        } else {
            "Object Matte Stroke Foreground"
        });
        Ok(path)
    }
}

/// The visible frame interval in layer time. Converting neighbours through
/// comp time avoids accumulating rounding error on stretched footage.
pub struct Bounds {
    pub lo: Time,
    pub hi: Time,
    timing: bae_anim::LayerTiming,
    step: Time,
}
impl Bounds {
    /// Layer-time rounding at nonintegral stretch must not drop an end
    /// frame when the bake converts its inclusive endpoints to frame numbers.
    pub fn comp_frame(&self, t: Time) -> Time {
        Time(self.frame(t) * self.step.0.abs())
    }
    /// The number of that comp frame.
    pub fn frame(&self, t: Time) -> i64 {
        let d = self.step.0.abs();
        (self.timing.comp_time(t).0 + d / 2).div_euclid(d)
    }
    pub fn before(&self, t: Time) -> Time {
        self.timing.layer_time(self.comp_frame(t) - self.step)
    }
    pub fn after(&self, t: Time) -> Time {
        self.timing.layer_time(self.comp_frame(t) + self.step)
    }
}

pub fn bounds(stage: &bae_model::Stage, layer: &PrimPath) -> Option<Bounds> {
    let timing = query::layer_timing(stage, layer);
    let info = query::comp_info(stage, &query::owning_comp(stage, layer)?)?;
    let d = info.frame_duration().0;
    if d <= 0 {
        return None;
    }
    let a = timing.in_point.min(timing.out_point).max(Time::ZERO);
    let b = timing.in_point.max(timing.out_point).min(info.duration);
    if b <= a {
        return None;
    }
    let first = Time(((a.0 as u64).div_ceil(d as u64) as i64) * d);
    let last = Time((b.0 - 1) / d * d);
    if last < first {
        return None;
    }
    let (x, y) = (timing.layer_time(first), timing.layer_time(last));
    Some(Bounds {
        lo: x.min(y),
        hi: x.max(y),
        timing,
        step: Time(if timing.stretch_percent() < 0. { -d } else { d }),
    })
}

pub struct EditSpan;
#[derive(Deserialize, JsonSchema)]
pub struct SpanParams {
    effect: PrimPath,
    base: Time,
    /// Inclusive endpoints. Omit to remove this span and its strokes.
    range: Option<[Time; 2]>,
}

impl Command for EditSpan {
    type Params = SpanParams;
    type Output = ();
    const ID: &'static str = "roto.span";
    const TITLE: &'static str = "Edit Propagation Span";
    const DESCRIPTION: &'static str = "Resize or remove an Object Matte span by its base frame.";
    fn run(&self, tx: &mut Transaction<'_>, p: SpanParams) -> Result<(), CommandError> {
        let layer =
            effect::layer_of_effect(&p.effect).ok_or_else(|| fail("Missing source layer"))?;
        ensure_unlocked(tx.stage(), [&layer])?;
        let prim = tx.stage().require_prim(&p.effect)?;
        if prim.value("match_name").and_then(Value::as_str) != Some(ROTO)
            || prim
                .value(&param_attr(FROZEN))
                .and_then(Value::as_prim_ref)
                .is_some()
        {
            return Err(fail("Select an unfrozen Object Matte effect"));
        }
        let get = |id| prim.value(&param_attr(id));
        let mut ranges = spans(get(SPAN), get(STROKES));
        let i = ranges
            .iter()
            .position(|s| s.base == p.base)
            .ok_or_else(|| fail("Missing span"))?;
        if let Some([start, end]) = p.range {
            let bounds = bounds(tx.stage(), &layer).ok_or_else(|| fail("Missing composition"))?;
            let next = Span {
                start,
                base: p.base,
                end,
            };
            if !next.contains(p.base)
                || start < bounds.lo
                || end > bounds.hi
                || (i > 0 && ranges[i - 1].end >= start)
                || ranges.get(i + 1).is_some_and(|s| s.start <= end)
            {
                return Err(fail("Invalid propagation span"));
            }
            ranges[i] = next;
        } else {
            ranges.remove(i);
        }
        // Don't resurrect discarded strokes when a later stroke starts a
        // new span in the gap. Undo restores all three arrays together.
        let mut edits = Vec::new();
        for id in [STROKES, EDGE_STROKES] {
            let old = segments(get(id));
            let keep = |s: &[f64; bae_vision::SEGMENT_LEN]| {
                ranges.iter().any(|r| r.contains(Time(s[0] as i64)))
            };
            if old.iter().all(keep) {
                continue;
            }
            edits.push((
                id,
                old.iter().filter(|s| keep(s)).flatten().copied().collect(),
            ));
            if id == STROKES
                && let Some(Value::FloatList(flags)) = get(STROKE_MODES)
            {
                edits.push((
                    STROKE_MODES,
                    old.iter()
                        .zip(flags)
                        .filter_map(|(s, f)| keep(s).then_some(*f))
                        .collect(),
                ));
            }
        }
        for (id, data) in edits {
            set(tx, &p.effect, &param_attr(id), Value::FloatList(data))?;
        }
        set(tx, &p.effect, &param_attr(SPAN), span_value(&ranges))?;
        Ok(())
    }
}

pub struct Freeze;
#[derive(Deserialize, JsonSchema)]
pub struct FreezeParams {
    effect: PrimPath,
    /// A completed sequence, or None to resume propagation.
    file: Option<crate::import::ImportFile>,
    #[serde(default)]
    start: Time,
    #[serde(default)]
    duration: Time,
}
impl Command for Freeze {
    type Params = FreezeParams;
    type Output = ();
    const ID: &'static str = "roto.freeze";
    // AE 26 names freezing and unfreezing alike (BEE LStr/0927).
    const TITLE: &'static str = "Object Matte Freeze Change";
    const FILESYSTEM: bool = true;
    const DESCRIPTION: &'static str = "Use a baked matte sequence for the propagation span.";
    fn run(&self, tx: &mut Transaction<'_>, p: FreezeParams) -> Result<(), CommandError> {
        let prim = tx.stage().require_prim(&p.effect)?;
        if prim.value("match_name").and_then(Value::as_str) != Some(ROTO) {
            return Err(fail("Select an Object Matte effect"));
        }
        let layer =
            effect::layer_of_effect(&p.effect).ok_or_else(|| fail("Missing source layer"))?;
        ensure_unlocked(tx.stage(), [&layer])?;
        let comp =
            query::owning_comp(tx.stage(), &layer).ok_or_else(|| fail("Missing composition"))?;
        let attr = param_attr(FROZEN);
        let old = prim.value(&attr).and_then(Value::as_prim_ref).cloned();
        if let Some(file) = p.file {
            if old.is_some() || p.duration <= Time::ZERO {
                return Err(fail("Invalid freeze request"));
            }
            let result = crate::import::ImportItems.run(
                tx,
                crate::import::ImportParams {
                    files: vec![file],
                    folder_label: None,
                    parent: None,
                    comp: Some(comp.clone()),
                    create_comp: false,
                    footage_markers: None,
                    precompose: false,
                },
            )?;
            let footage = result
                .layers
                .first()
                .ok_or_else(|| fail("Missing matte footage"))?;
            // Last in the stack, not on top: a new top layer renumbers every
            // layer, and expressions such as `thisComp.layer(1)` or
            // `index - 1` would point at another one (AE adds no layer). It
            // is switched off and shy, so where it sits does not render.
            let folder = query::layers_folder(&comp);
            let last = tx
                .stage()
                .sublayer(tx.target())
                .map_or(0, |s| s.children(&folder).len())
                .checked_sub(1);
            if last.is_some() {
                tx.apply(Op::MovePrim {
                    from: footage.clone(),
                    to: footage.clone(),
                    index: last,
                })?;
            }
            for (attr, val) in [
                ("enabled", Value::Bool(false)),
                ("shy", Value::Bool(true)),
                ("start_time", Value::Time(p.start)),
                ("in_point", Value::Time(p.start)),
                ("out_point", Value::Time(p.start + p.duration)),
                ("roto:owner", Value::PrimRef(p.effect.clone())),
            ] {
                set(tx, footage, attr, val)?;
            }
            let timing = query::layer_timing(tx.stage(), &layer);
            set(
                tx,
                &p.effect,
                &param_attr(bae_vision::FROZEN_TIMING),
                Value::Vec3([
                    p.start.0 as f64,
                    timing.layer_time(p.start).0 as f64,
                    timing.stretch_percent(),
                ]),
            )?;
            set(
                tx,
                &p.effect,
                &param_attr(bae_vision::FROZEN_FORMAT),
                Value::Int(bae_vision::FROZEN_DISTANCE),
            )?;
            set(tx, &p.effect, &attr, Value::PrimRef(footage.clone()))?;
        } else if let Some(old) = old {
            if tx.stage().prim(&old).is_some_and(|p2| {
                p2.value("roto:owner").and_then(Value::as_prim_ref) == Some(&p.effect)
            }) {
                effect::delete_all(tx, &[old])?;
            }
            set(tx, &p.effect, &attr, Value::Bool(false))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reversed_stretched_span_moves_by_whole_comp_frames() {
        let timing = bae_anim::LayerTiming {
            stretch: -271.,
            start_time: Time(12345),
            ..Default::default()
        };
        let bounds = Bounds {
            lo: Time::MIN,
            hi: Time::MAX,
            timing,
            step: Time(-100),
        };
        for frame in 1..=40 {
            let t = timing.layer_time(Time(100 * frame));
            assert_eq!(bounds.comp_frame(t), Time(100 * frame));
            assert_eq!(bounds.before(t), timing.layer_time(Time(100 * (frame + 1))));
            assert_eq!(bounds.after(t), timing.layer_time(Time(100 * (frame - 1))));
        }
    }
}
