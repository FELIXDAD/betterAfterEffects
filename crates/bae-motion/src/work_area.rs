//! `comp.lift_work_area`: Edit ▸ Lift Work Area and Extract Work Area. The part
//! of the layers inside the work area goes; Lift leaves the gap, Extract closes
//! it (ripple delete). Measured in AE 26: a layer inside the work area is
//! deleted, one across it is split (the later piece is a duplicate above it,
//! with the markers from the work area end on), one overlapping an end is
//! trimmed there; Extract then moves every later piece, and every target layer
//! after the work area, earlier by the work area's length. Comp markers, the
//! work area and the comp duration stay.

use bae_model::{Command, CommandError, PrimPath, Time, Transaction, Value};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::layer::LayersOutput;
use crate::query;
use crate::util::{ensure_unlocked, fail, set};

pub struct LiftWorkArea;

#[derive(Deserialize, JsonSchema)]
pub struct LiftWorkAreaParams {
    pub comp: PrimPath,
    /// The layers to cut (AE: the selected layers); empty = every unlocked
    /// layer of the comp.
    #[serde(default)]
    pub layers: Vec<PrimPath>,
    /// Extract Work Area: close the gap.
    #[serde(default)]
    pub extract: bool,
    /// Where the later piece of a split layer goes: above the original (AE's
    /// default, Preferences ▸ General ▸ Create Split Layers Above Original).
    #[serde(default = "yes")]
    pub above: bool,
}

fn yes() -> bool {
    true
}

impl Command for LiftWorkArea {
    type Params = LiftWorkAreaParams;
    type Output = LayersOutput;
    const ID: &'static str = "comp.lift_work_area";
    const TITLE: &'static str = "Lift Work Area";
    const DESCRIPTION: &'static str = "Remove the work area's part of layers (the given ones, or every unlocked layer): layers inside it are deleted, layers across it are split, layers overlapping it trimmed. `extract`: also move what follows earlier to close the gap (Extract Work Area). Returns the new pieces.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayersOutput, CommandError> {
        let info = query::comp_info(tx.stage(), &p.comp)
            .ok_or_else(|| fail(format!("{} is not a comp", p.comp)))?;
        let (a, b) = (info.work_area.start, info.work_area.end);
        let layers = if p.layers.is_empty() {
            query::comp_layers(tx.stage(), &p.comp)
                .into_iter()
                .filter(|l| !query::is_locked(tx.stage(), l))
                .collect()
        } else {
            for l in &p.layers {
                if query::owning_comp(tx.stage(), l).as_ref() != Some(&p.comp) {
                    return Err(fail(format!("{l} is not a layer of {}", p.comp)));
                }
            }
            p.layers.clone()
        };
        ensure_unlocked(tx.stage(), &layers)?;
        let gap = b - a;
        let mut deleted = Vec::new();
        let mut moved = Vec::new();
        let mut pieces = Vec::new();
        let mut names = None;
        for l in &layers {
            let t = query::layer_timing(tx.stage(), l);
            let (lo, hi) = (t.in_point.min(t.out_point), t.in_point.max(t.out_point));
            if hi <= a {
                continue;
            }
            if lo >= b {
                moved.push(l.clone());
            } else if lo >= a && hi <= b {
                deleted.push(l.clone());
            } else if lo < a && hi > b {
                let new = crate::layer::duplicate_layer_at(tx, &mut names, l, !p.above)?;
                set(tx, l, "out_point", Value::Time(a))?;
                set(tx, &new, "in_point", Value::Time(b))?;
                // Split at the work area end: its markers from there on go
                // with the later piece.
                drop_markers(tx, l, |t| t >= b)?;
                drop_markers(tx, &new, |t| t < b)?;
                moved.push(new.clone());
                pieces.push(new);
            } else if lo < a {
                set(tx, l, "out_point", Value::Time(a))?;
            } else {
                set(tx, l, "in_point", Value::Time(b))?;
                moved.push(l.clone());
            }
        }
        if p.extract && gap > Time::ZERO {
            for l in &moved {
                shift(tx, l, -gap)?;
            }
        }
        if !deleted.is_empty() {
            let comps = crate::essential::comps_around(tx.stage(), &deleted);
            crate::layer::delete_prims(tx, &deleted, a)?;
            crate::essential::forget_deleted(tx, &comps)?;
        }
        Ok(LayersOutput { paths: pieces })
    }
}

/// Deletes the markers of `layer` whose comp time `drop` picks.
fn drop_markers(
    tx: &mut Transaction<'_>,
    layer: &PrimPath,
    drop: impl Fn(Time) -> bool,
) -> Result<(), CommandError> {
    let gone: Vec<PrimPath> = crate::markers::markers_of(tx.stage(), layer)
        .into_iter()
        .filter(|(m, t)| drop(query::to_comp_time(tx.stage(), m, *t)))
        .map(|(m, _)| m)
        .collect();
    if gone.is_empty() {
        return Ok(());
    }
    crate::layer::delete_prims(tx, &gone, Time::ZERO)
}

/// Moves `layer` (with its keyframes and markers) by `delta` in comp time.
fn shift(tx: &mut Transaction<'_>, layer: &PrimPath, delta: Time) -> Result<(), CommandError> {
    let t = query::layer_timing(tx.stage(), layer);
    set(tx, layer, "start_time", Value::Time(t.start_time + delta))?;
    set(tx, layer, "in_point", Value::Time(t.in_point + delta))?;
    let has_out = tx
        .stage()
        .prim(layer)
        .is_some_and(|v| v.value("out_point").is_some());
    if has_out {
        set(tx, layer, "out_point", Value::Time(t.out_point + delta))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use bae_model::{AuthorId, CommandRegistry, Stage};
    use serde_json::{Value as Json, json};

    use super::*;

    fn run(stage: &mut Stage, reg: &CommandRegistry, id: &str, params: Json) -> Json {
        let author = AuthorId::new("user:test").unwrap();
        reg.execute(stage, &author, id, params)
            .unwrap_or_else(|e| panic!("{id}: {e}"))
            .output
    }

    fn secs(s: f64) -> Time {
        Time::from_seconds(s)
    }

    /// The layout measured in AE 26 (10 s comp, work area 2–6 s): A across it
    /// (marker at 7 s), B inside, C over its start, D over its end, E after it,
    /// F before it.
    fn layout() -> (Stage, CommandRegistry, PrimPath, Vec<PrimPath>) {
        let mut reg = CommandRegistry::with_builtins();
        crate::register_commands(&mut reg);
        let mut stage = Stage::new();
        let comp = run(
            &mut stage,
            &reg,
            "comp.create",
            json!({"width": 100, "height": 100, "fps": 30}),
        )["path"]
            .clone();
        let comp: PrimPath = serde_json::from_value(comp).unwrap();
        let mut layers = Vec::new();
        for (name, a, b) in [
            ("A", 0.0, 10.0),
            ("B", 3.0, 5.0),
            ("C", 1.0, 4.0),
            ("D", 5.0, 8.0),
            ("E", 8.0, 9.5),
            ("F", 0.0, 1.5),
        ] {
            let l = run(
                &mut stage,
                &reg,
                "layer.create",
                json!({"comp": comp, "kind": "null", "name": name}),
            )["path"]
                .clone();
            let l: PrimPath = serde_json::from_value(l).unwrap();
            run(
                &mut stage,
                &reg,
                "layer.trim",
                json!({"layers": [l], "in_point": secs(a), "out_point": secs(b)}),
            );
            layers.push(l);
        }
        run(
            &mut stage,
            &reg,
            "marker.add",
            json!({"owner": layers[0], "time": secs(7.0)}),
        );
        run(
            &mut stage,
            &reg,
            "comp.set_work_area",
            json!({"comp": comp, "start": secs(2.0), "end": secs(6.0)}),
        );
        (stage, reg, comp, layers)
    }

    fn span(stage: &Stage, l: &PrimPath) -> (f64, f64, f64) {
        let t = query::layer_timing(stage, l);
        (
            t.in_point.as_seconds(),
            t.out_point.as_seconds(),
            t.start_time.as_seconds(),
        )
    }

    #[test]
    fn extract_and_lift_follow_ae() {
        let (mut stage, reg, comp, l) = layout();
        let out = run(
            &mut stage,
            &reg,
            "comp.lift_work_area",
            json!({"comp": comp, "extract": true}),
        );
        let new: Vec<PrimPath> = serde_json::from_value(out["paths"].clone()).unwrap();
        assert_eq!(new.len(), 1);
        assert_eq!(span(&stage, &l[0]), (0.0, 2.0, 0.0));
        assert_eq!(span(&stage, &new[0]), (2.0, 6.0, -4.0));
        assert!(!stage.has_prim(&l[1]), "inside: deleted");
        assert_eq!(span(&stage, &l[2]), (1.0, 2.0, 0.0));
        assert_eq!(span(&stage, &l[3]), (2.0, 4.0, -4.0));
        assert_eq!(span(&stage, &l[4]), (4.0, 5.5, -4.0));
        assert_eq!(span(&stage, &l[5]), (0.0, 1.5, 0.0));
        // The marker went with the later piece (and moved with it).
        assert!(crate::markers::markers_of(&stage, &l[0]).is_empty());
        let m = crate::markers::markers_of(&stage, &new[0]);
        assert_eq!(m.len(), 1);
        assert_eq!(query::to_comp_time(&stage, &m[0].0, m[0].1), secs(3.0));
        // The later piece is directly above the original.
        let order = query::comp_layers(&stage, &comp);
        let at = |p: &PrimPath| order.iter().position(|o| o == p).unwrap();
        assert_eq!(at(&new[0]) + 1, at(&l[0]));
        // One undo step.
        stage.undo(&AuthorId::new("user:test").unwrap()).unwrap();
        assert!(stage.has_prim(&l[1]));
        assert_eq!(span(&stage, &l[0]), (0.0, 10.0, 0.0));

        // Lift: the same cuts, nothing moves.
        let (mut stage, reg, comp, l) = layout();
        run(
            &mut stage,
            &reg,
            "comp.lift_work_area",
            json!({"comp": comp}),
        );
        assert_eq!(span(&stage, &l[3]), (6.0, 8.0, 0.0));
        assert_eq!(span(&stage, &l[4]), (8.0, 9.5, 0.0));

        // Only the given layers.
        let (mut stage, reg, comp, l) = layout();
        run(
            &mut stage,
            &reg,
            "comp.lift_work_area",
            json!({"comp": comp, "layers": [l[0], l[4]], "extract": true}),
        );
        assert!(stage.has_prim(&l[1]));
        assert_eq!(span(&stage, &l[3]), (5.0, 8.0, 0.0));
        assert_eq!(span(&stage, &l[4]), (4.0, 5.5, -4.0));
    }
}
