//! `shape.set_paint`: the paint menu next to a shape's Fill Color / Stroke
//! Color in AE 26's Properties panel (None, Solid Color, Linear Gradient,
//! Radial Gradient).
//!
//! As AE: None turns the item off (its eye in the Timeline); a solid fill or
//! stroke becomes a Gradient Fill / Gradient Stroke in its place and back,
//! keeping what both kinds have (opacity, width, caps, joins, blending …, with
//! their keyframes); a gradient switches between linear and radial in place.

use bae_model::{Command, CommandError, PrimPath, PrimType, Time, Value, schema};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::query;
use crate::util::{child, create, ensure_unlocked, fail, set, write_attr};

/// What paints a shape's fill or stroke.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Paint {
    /// The item turned off.
    None,
    Solid,
    LinearGradient,
    RadialGradient,
}

pub struct SetShapePaint;

#[derive(Deserialize, JsonSchema)]
pub struct SetShapePaintParams {
    /// Fill, Stroke, Gradient Fill or Gradient Stroke items.
    pub items: Vec<PrimPath>,
    pub paint: Paint,
}

/// The items afterwards, in the order given (a replaced item has a new path).
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct SetShapePaintOutput {
    pub items: Vec<PrimPath>,
}

/// The item type that paints `paint`, for a stroke or a fill.
fn paint_type(stroke: bool, paint: Paint) -> PrimType {
    match (stroke, paint) {
        (false, Paint::Solid) => PrimType::FILL,
        (true, Paint::Solid) => PrimType::STROKE,
        (false, _) => PrimType::GRADIENT_FILL,
        (true, _) => PrimType::GRADIENT_STROKE,
    }
}

/// The current paint of a fill or stroke item.
pub fn paint_of(stage: &bae_model::Stage, item: &PrimPath) -> Option<Paint> {
    let view = stage.prim(item)?;
    let ty = view.prim_type()?.clone();
    if query::static_value(&view, "enabled").and_then(|v| v.as_bool()) == Some(false) {
        return Some(Paint::None);
    }
    if ty == PrimType::FILL || ty == PrimType::STROKE {
        return Some(Paint::Solid);
    }
    if ty == PrimType::GRADIENT_FILL || ty == PrimType::GRADIENT_STROKE {
        let radial = query::static_value(&view, "gradient_type")
            .and_then(|v| v.as_str().map(|s| s == "radial"))
            .unwrap_or(false);
        return Some(if radial {
            Paint::RadialGradient
        } else {
            Paint::LinearGradient
        });
    }
    None
}

impl Command for SetShapePaint {
    type Params = SetShapePaintParams;
    type Output = SetShapePaintOutput;
    const ID: &'static str = "shape.set_paint";
    const TITLE: &'static str = "Change Color Type";
    const DESCRIPTION: &'static str = "Make shape fills or strokes None (off), a solid color, or a linear or radial gradient (AE Properties panel's color menu).";

    fn run(
        &self,
        tx: &mut bae_model::Transaction<'_>,
        p: Self::Params,
    ) -> Result<SetShapePaintOutput, CommandError> {
        let mut items = Vec::new();
        for item in p.items {
            let ty = tx
                .stage()
                .prim(&item)
                .and_then(|v| v.prim_type().cloned())
                .ok_or_else(|| fail(format!("{item} does not exist")))?;
            let stroke = ty == PrimType::STROKE || ty == PrimType::GRADIENT_STROKE;
            if !(stroke || ty == PrimType::FILL || ty == PrimType::GRADIENT_FILL) {
                return Err(fail(format!("{item} is not a fill or stroke")));
            }
            let layer = query::owning_layer(tx.stage(), &item)
                .ok_or_else(|| fail(format!("{item} is not in a shape layer")))?;
            ensure_unlocked(tx.stage(), [&layer])?;
            let target = match p.paint {
                Paint::None => {
                    set(tx, &item, "enabled", Value::Bool(false))?;
                    items.push(item);
                    continue;
                }
                paint => paint_type(stroke, paint),
            };
            let item = if target == ty {
                item
            } else {
                replace(tx, &item, &ty, &target)?
            };
            set(tx, &item, "enabled", Value::Bool(true))?;
            if let Paint::LinearGradient | Paint::RadialGradient = p.paint {
                let kind = if p.paint == Paint::RadialGradient {
                    "radial"
                } else {
                    "linear"
                };
                set(tx, &item, "gradient_type", Value::Enum(kind.into()))?;
            }
            items.push(item);
        }
        Ok(SetShapePaintOutput { items })
    }
}

/// Put an item of type `to` where `item` (of type `from`) is, with the
/// attributes both types have; returns its path.
fn replace(
    tx: &mut bae_model::Transaction<'_>,
    item: &PrimPath,
    from: &PrimType,
    to: &PrimType,
) -> Result<PrimPath, CommandError> {
    let folder = item
        .parent()
        .ok_or_else(|| fail(format!("{item} has no parent")))?;
    let index = tx.stage().children(&folder).iter().position(|c| c == item);
    let kept: Vec<_> = schema::attr_defs(to)
        .iter()
        .filter(|d| d.name != "gradient_type" && schema::attr_def(from, d.name).is_some())
        .filter_map(|d| query::attr_spec(tx.stage(), item, d.name).map(|s| (d.name, s.clone())))
        .collect();
    crate::layer::delete_prims(tx, std::slice::from_ref(item), Time::ZERO)?;
    let base = if *to == PrimType::FILL {
        "Fill"
    } else if *to == PrimType::STROKE {
        "Stroke"
    } else if *to == PrimType::GRADIENT_FILL {
        "Gradient Fill"
    } else {
        "Gradient Stroke"
    };
    let name = query::next_numbered_name(tx.stage(), &folder, crate::names::localized(base));
    let path = child(
        &folder,
        &query::unique_child_name(tx.stage(), &folder, &name),
    )?;
    create(tx, &path, to.clone(), index)?;
    set(tx, &path, "name", Value::String(name))?;
    for (attr, spec) in kept {
        write_attr(tx, &path, attr, spec)?;
    }
    Ok(path)
}
