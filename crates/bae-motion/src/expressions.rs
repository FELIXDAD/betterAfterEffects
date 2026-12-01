//! `attr.set_expressions`: add, change, enable / disable or remove the expressions
//! of several properties in one step (Animation > Add Expression on a selection,
//! Alt+Shift+=).

use bae_model::commands::{SetExpression, SetExpressionParams};
use bae_model::{Command, CommandError, PrimPath, Transaction};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::util::ensure_unlocked;

pub struct SetExpressions;

#[derive(Deserialize, JsonSchema)]
pub struct ExpressionEdit {
    pub path: PrimPath,
    pub attr: String,
    /// Expression source; null removes the expression.
    pub source: Option<String>,
    /// Whether the expression is enabled (default true).
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize, JsonSchema)]
pub struct SetExpressionsParams {
    pub items: Vec<ExpressionEdit>,
}

impl Command for SetExpressions {
    type Params = SetExpressionsParams;
    type Output = ();
    const ID: &'static str = "attr.set_expressions";
    const TITLE: &'static str = "Set Expressions";
    const DESCRIPTION: &'static str = "Set, disable or remove the expressions of several properties in one step (`items`: path, attr, source or null, enabled).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        ensure_unlocked(tx.stage(), p.items.iter().map(|e| &e.path))?;
        for e in p.items {
            SetExpression.run(
                tx,
                SetExpressionParams {
                    path: e.path,
                    attr: e.attr,
                    source: e.source,
                    enabled: e.enabled,
                },
            )?;
        }
        Ok(())
    }
}

/// `attr.bake_expression`: Animation > Keyframe Assistant > Convert Expression to
/// Keyframes. The expressions' values become keyframes (they replace the
/// properties' keyframes) and the expressions are turned off, all in one step.
pub struct BakeExpression;

#[derive(Deserialize, JsonSchema)]
pub struct BakedKey {
    /// Keyframe time in flicks (layer time for layer attributes).
    pub time: bae_model::Time,
    pub value: bae_model::Value,
}

/// One property of [`BakeExpression`].
#[derive(Deserialize, JsonSchema)]
pub struct BakeItem {
    pub path: PrimPath,
    pub attr: String,
    /// One per frame, as the evaluator gave them.
    pub keys: Vec<BakedKey>,
}

#[derive(Deserialize, JsonSchema)]
pub struct BakeExpressionParams {
    pub items: Vec<BakeItem>,
}

impl Command for BakeExpression {
    type Params = BakeExpressionParams;
    type Output = ();
    const ID: &'static str = "attr.bake_expression";
    const TITLE: &'static str = "Convert Expression to Keyframes";
    const DESCRIPTION: &'static str = "Replace properties' keyframes with given per-frame values and turn their expressions off, in one step (Convert Expression to Keyframes; `items`: path, attr, keys).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        ensure_unlocked(tx.stage(), p.items.iter().map(|i| &i.path))?;
        for item in p.items {
            crate::util::check_animatable(tx.stage(), &item.path, &item.attr)?;
            let mut spec = crate::query::attr_spec(tx.stage(), &item.path, &item.attr)
                .cloned()
                .unwrap_or_default();
            let source = spec.expression.as_ref().map(|e| e.source.clone());
            spec.keyframes = item
                .keys
                .into_iter()
                .map(|k| (k.time, bae_model::Keyframe::linear(k.value)))
                .collect();
            crate::util::write_attr(tx, &item.path, &item.attr, spec)?;
            if let Some(source) = source {
                SetExpression.run(
                    tx,
                    SetExpressionParams {
                        path: item.path,
                        attr: item.attr,
                        source: Some(source),
                        enabled: false,
                    },
                )?;
            }
        }
        Ok(())
    }
}
