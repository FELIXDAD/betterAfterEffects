//! Which times of each footage item a project uses (video trimming,
//! ARCHITECTURE §16).
//!
//! Every comp of a package can be opened on its own, so a comp is looked at over
//! its whole duration, and further where a pre-comp layer samples it beyond that
//! (time remapping), recursively. A layer uses its source between its in and out
//! points inside that window: through the stretch (`layerTime`), or through the
//! Time Remap values sampled every comp frame (keyframes and expressions,
//! evaluated as the renderer does). Two comp frames either side cover motion
//! blur and frame blending. One footage item gets one range: the hull of all its
//! uses.
//!
//! Whatever this cannot see through keeps the whole file: users that are not
//! layer sources (storyboard panels, edit clips, plugin attributes), looping
//! footage, layers that never show (moving them later would need frames that
//! would be gone) and Time Remap values that do not evaluate.

use std::collections::HashMap;

use bae_anim::{Evaluator, LayerTiming, layer_timing};
use bae_model::{FrameRate, PrimPath, PrimType, PrimView, Stage, Time, Value};

use crate::collect::AssetEntry;

/// How much of a footage item the project uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Usage {
    /// Item times `[start, end)`.
    Range(Time, Time),
    /// Keep the whole file.
    Whole,
}

/// Comp frames kept either side of what a layer shows (motion blur shutter up to
/// 720°, frame blending's neighbour frames).
const MARGIN_FRAMES: i64 = 2;
/// Time Remap samples per layer; longer layers are sampled more sparsely.
const MAX_SAMPLES: i64 = 20_000;

struct Comp {
    duration: Time,
    rate: FrameRate,
    layers: Vec<PrimPath>,
}

/// The source of a layer, when it is a static reference.
fn source_of(view: &PrimView<'_>) -> Option<PrimPath> {
    match view.value("source")? {
        Value::AssetRef(p) | Value::PrimRef(p) => Some(p.clone()),
        _ => None,
    }
}

fn as_time(v: &Value) -> Option<Time> {
    match v {
        Value::Time(t) => Some(*t),
        Value::Float(s) if s.is_finite() => Some(Time::from_seconds(*s)),
        Value::Int(s) => Some(Time::from_seconds(*s as f64)),
        _ => None,
    }
}

/// The used item-time range of every asset in `assets` that layers use.
pub(crate) fn asset_usage(
    stage: &Stage,
    assets: &[AssetEntry],
    expression_uses: &std::collections::HashSet<PrimPath>,
) -> HashMap<PrimPath, Usage> {
    let mut eval = Evaluator::new();
    let mut comps: HashMap<PrimPath, Comp> = HashMap::new();
    for path in stage.traverse() {
        let Some(view) = stage.prim(&path) else {
            continue;
        };
        if !view.is_a(&PrimType::COMP) {
            continue;
        }
        let duration = eval
            .evaluate_attribute(stage, &path, "duration", Time::ZERO)
            .ok()
            .and_then(|v| as_time(&v))
            .filter(|d| *d > Time::ZERO)
            .unwrap_or(Time::from_seconds(10.0));
        let rate = eval
            .evaluate_attribute(stage, &path, "frame_rate", Time::ZERO)
            .ok()
            .and_then(|v| match v {
                Value::FrameRate(r) if r.num > 0 && r.den > 0 => Some(r),
                other => bae_anim::time::frame_rate_from_value(&other),
            })
            .unwrap_or(FrameRate::FPS_30);
        let layers = path
            .child("layers")
            .map(|folder| stage.children(&folder))
            .unwrap_or_default();
        comps.insert(
            path,
            Comp {
                duration,
                rate,
                layers,
            },
        );
    }

    // Comp windows: own duration, widened by what pre-comp layers sample.
    let mut windows: HashMap<PrimPath, (Time, Time)> = comps
        .iter()
        .map(|(p, c)| (p.clone(), (Time::ZERO, c.duration)))
        .collect();
    for _ in 0..=comps.len() {
        let mut changed = false;
        for (path, comp) in &comps {
            let window = windows[path];
            for layer in &comp.layers {
                let Some(view) = stage.prim(layer) else {
                    continue;
                };
                let Some(inner) = source_of(&view).filter(|s| comps.contains_key(s)) else {
                    continue;
                };
                let Ok(Some((a, b))) = span(&mut eval, stage, layer, &view, comp, window) else {
                    continue;
                };
                let w = windows.get_mut(&inner).expect("inner comp has a window");
                // Preserve Frame Rate snaps inner times down to its frames.
                let a = a - comps[&inner].rate.frame_duration();
                if a < w.0 || b > w.1 {
                    *w = (w.0.min(a), w.1.max(b));
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }

    // Who uses each asset, from any comp.
    let mut layer_uses: HashMap<PrimPath, Vec<(PrimPath, PrimPath)>> = HashMap::new();
    for (path, comp) in &comps {
        for layer in &comp.layers {
            if let Some(source) = stage.prim(layer).and_then(|v| source_of(&v)) {
                layer_uses
                    .entry(source)
                    .or_default()
                    .push((path.clone(), layer.clone()));
            }
        }
    }

    let mut out = HashMap::new();
    for asset in assets.iter().filter(|a| a.is_used()) {
        let uses = layer_uses.get(&asset.path).map_or(&[][..], Vec::as_slice);
        let usage = (|| {
            let looping = stage
                .prim(&asset.path)
                .and_then(|v| match v.value("loop") {
                    Some(Value::Int(n)) => Some(*n),
                    _ => None,
                })
                .is_some_and(|n| n > 1);
            // Every user must be a layer source we can follow.
            if looping
                || expression_uses.contains(&asset.path)
                || asset
                    .users
                    .iter()
                    .any(|u| !uses.iter().any(|(_, layer)| layer == u))
            {
                return Usage::Whole;
            }
            let mut hull: Option<(Time, Time)> = None;
            for (comp_path, layer) in uses {
                let Some(view) = stage.prim(layer) else {
                    return Usage::Whole;
                };
                let comp = &comps[comp_path];
                match span(&mut eval, stage, layer, &view, comp, windows[comp_path]) {
                    Ok(Some((a, b))) => {
                        hull = Some(hull.map_or((a, b), |(x, y)| (x.min(a), y.max(b))));
                    }
                    Ok(None) | Err(()) => return Usage::Whole,
                }
            }
            match hull {
                Some((a, b)) if a < b => Usage::Range(a, b),
                _ => Usage::Whole,
            }
        })();
        out.insert(asset.path.clone(), usage);
    }
    out
}

/// The source times `layer` of `comp` shows within the comp-time `window`:
/// `Ok(None)` when it never shows there, `Err` when Time Remap cannot be
/// evaluated.
fn span(
    eval: &mut Evaluator,
    stage: &Stage,
    layer: &PrimPath,
    view: &PrimView<'_>,
    comp: &Comp,
    window: (Time, Time),
) -> Result<Option<(Time, Time)>, ()> {
    let timing: LayerTiming = layer_timing(view, comp.duration);
    let (in_point, out_point) = if timing.in_point <= timing.out_point {
        (timing.in_point, timing.out_point)
    } else {
        (timing.out_point, timing.in_point)
    };
    let lo = window.0.max(in_point);
    let hi = window.1.min(out_point);
    if lo >= hi {
        return Ok(None);
    }
    let frame = comp.rate.frame_duration().max(Time(1));
    let margin = Time(frame.0.saturating_mul(MARGIN_FRAMES));
    let (lo, hi) = (lo - margin, hi + margin);
    let remapped = view.value("time_remap_enabled").and_then(Value::as_bool) == Some(true);
    if !remapped {
        let (a, b) = (timing.layer_time(lo), timing.layer_time(hi));
        return Ok(Some((a.min(b), a.max(b))));
    }
    let frames = ((hi - lo).0 / frame.0).max(1);
    let step = Time(frame.0.saturating_mul(frames / MAX_SAMPLES + 1));
    let mut range: Option<(Time, Time)> = None;
    let mut t = lo;
    loop {
        let value = eval
            .evaluate_attribute(stage, layer, "time_remap", t)
            .map_err(|_| ())?;
        let v = as_time(&value).ok_or(())?;
        range = Some(range.map_or((v, v), |(a, b)| (a.min(v), b.max(v))));
        if t >= hi {
            break;
        }
        t = (t + step).min(hi);
    }
    // The last sampled source frame shows until the next one.
    Ok(range.map(|(a, b)| (a - margin, b + margin + frame)))
}
