//! `shape.add_dash`, `shape.remove_dash`: the + and − of a stroke's Dashes
//! group in AE's Timeline. A stroke has up to three dashes and three gaps,
//! each a property of its own once added.

use bae_model::{Command, CommandError, PrimPath, PrimType, Stage, Value};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::query;
use crate::util::{ensure_unlocked, fail, set, write_attr};

/// The dashes and gaps of a stroke in the order + adds them.
pub const DASHES: [&str; 6] = ["dash_1", "gap_1", "dash_2", "gap_2", "dash_3", "gap_3"];

/// A dash or gap as + adds it, in pixels (AE 26.2.1).
const ADDED: f64 = 10.0;

/// The dashes and gaps `stroke` has.
pub fn dashes(stage: &Stage, stroke: &PrimPath) -> Vec<&'static str> {
    DASHES
        .into_iter()
        .filter(|a| {
            query::attr_spec(stage, stroke, a)
                .is_some_and(|s| s.value.is_some() || s.is_animated() || s.expression.is_some())
        })
        .collect()
}

#[derive(Deserialize, JsonSchema)]
pub struct DashParams {
    /// Stroke or Gradient Stroke items.
    pub strokes: Vec<PrimPath>,
}

/// The strokes to change, checked.
fn strokes(tx: &bae_model::Transaction<'_>, p: DashParams) -> Result<Vec<PrimPath>, CommandError> {
    for s in &p.strokes {
        let stroke = tx
            .stage()
            .prim(s)
            .is_some_and(|v| v.is_a(&PrimType::STROKE) || v.is_a(&PrimType::GRADIENT_STROKE));
        if !stroke {
            return Err(fail(format!("{s} is not a stroke")));
        }
        let layer = query::owning_layer(tx.stage(), s)
            .ok_or_else(|| fail(format!("{s} is not in a shape layer")))?;
        ensure_unlocked(tx.stage(), [&layer])?;
    }
    Ok(p.strokes)
}

/// A pattern stored as one list becomes dashes and gaps of its own.
fn split_list(tx: &mut bae_model::Transaction<'_>, stroke: &PrimPath) -> Result<(), CommandError> {
    let list = match tx
        .stage()
        .prim(stroke)
        .and_then(|v| v.value("dashes").cloned())
    {
        Some(Value::FloatList(l)) if dashes(tx.stage(), stroke).is_empty() => l,
        _ => return Ok(()),
    };
    for (attr, v) in DASHES.into_iter().zip(list) {
        set(tx, stroke, attr, Value::Float(v))?;
    }
    write_attr(tx, stroke, "dashes", bae_model::AttrSpec::default())
}

pub struct AddDash;

impl Command for AddDash {
    type Params = DashParams;
    type Output = ();
    const ID: &'static str = "shape.add_dash";
    const TITLE: &'static str = "Add a Dash or Gap";
    const DESCRIPTION: &'static str = "Give strokes their next dash or gap (AE: + of a stroke's Dashes: Dash, Gap, Dash 2 … Gap 3), 10 px long.";

    fn run(
        &self,
        tx: &mut bae_model::Transaction<'_>,
        p: Self::Params,
    ) -> Result<(), CommandError> {
        for s in strokes(tx, p)? {
            split_list(tx, &s)?;
            let has = dashes(tx.stage(), &s);
            if let Some(next) = DASHES.into_iter().find(|d| !has.contains(d)) {
                set(tx, &s, next, Value::Float(ADDED))?;
            }
        }
        Ok(())
    }
}

pub struct RemoveDash;

impl Command for RemoveDash {
    type Params = DashParams;
    type Output = ();
    const ID: &'static str = "shape.remove_dash";
    const TITLE: &'static str = "Remove a Dash or Gap";
    const DESCRIPTION: &'static str = "Take the last dash or gap off strokes, with its keyframes and expression (AE: − of a stroke's Dashes). Without any, the stroke is solid again.";

    fn run(
        &self,
        tx: &mut bae_model::Transaction<'_>,
        p: Self::Params,
    ) -> Result<(), CommandError> {
        for s in strokes(tx, p)? {
            split_list(tx, &s)?;
            if let Some(last) = dashes(tx.stage(), &s).last() {
                write_attr(tx, &s, last, bae_model::AttrSpec::default())?;
            }
        }
        Ok(())
    }
}
