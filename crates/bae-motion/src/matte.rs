//! `layer.set_track_matte`: AE 2023+ track mattes — any layer of the comp as the
//! matte, Alpha or Luma, inverted or not.

use bae_model::{Command, CommandError, PrimPath, Transaction, Value};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::query;
use crate::util::{ensure_unlocked, fail, set};

/// Track matte types, as stored in `track_matte`.
pub const MATTES: [&str; 5] = ["none", "alpha", "alpha_inverted", "luma", "luma_inverted"];

pub struct SetTrackMatte;

#[derive(Deserialize, JsonSchema)]
pub struct SetTrackMatteParams {
    pub layers: Vec<PrimPath>,
    /// none, alpha, alpha_inverted, luma or luma_inverted.
    pub matte: String,
    /// The matte layer (another layer of the same comp). Omitted: unchanged; a
    /// layer without one gets the layer above (AE 2023+: without a matte layer
    /// the type does nothing). Its Video switch is turned off, as AE does when a
    /// layer becomes a matte.
    #[serde(default)]
    pub source: Option<PrimPath>,
}

impl Command for SetTrackMatte {
    type Params = SetTrackMatteParams;
    type Output = ();
    const ID: &'static str = "layer.set_track_matte";
    const TITLE: &'static str = "Set Track Matte";
    const DESCRIPTION: &'static str = "Set layers' track matte: the type (none, alpha, alpha_inverted, luma, luma_inverted) and optionally the matte layer (Timeline Track Matte column, Layer > Track Matte).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        if !MATTES.contains(&p.matte.as_str()) {
            return Err(fail(format!("unknown track matte `{}`", p.matte)));
        }
        ensure_unlocked(tx.stage(), &p.layers)?;
        if let Some(s) = &p.source {
            if p.layers.contains(s) {
                return Err(fail("a layer cannot be its own track matte"));
            }
            let comp = |l: &PrimPath| query::owning_comp(tx.stage(), l);
            if p.layers.iter().any(|l| comp(l) != comp(s)) || !query::is_layer(tx.stage(), s) {
                return Err(fail(format!("{s} is not a layer of the same comp")));
            }
        }
        let mut sources = Vec::new();
        for l in &p.layers {
            set(tx, l, "track_matte", Value::Enum(p.matte.clone()))?;
            let current = tx.stage().prim(l).and_then(|v| {
                v.value("track_matte_layer")
                    .and_then(|v| v.as_prim_ref().cloned())
            });
            let source = match (&p.source, current) {
                (Some(s), _) => Some(s.clone()),
                (None, Some(_)) => None,
                // A type without a matte layer would do nothing: the layer above.
                (None, None) if p.matte != "none" => query::owning_comp(tx.stage(), l)
                    .map(|comp| query::comp_layers(tx.stage(), &comp))
                    .and_then(|all| {
                        let i = all.iter().position(|x| x == l)?;
                        all.get(i.checked_sub(1)?).cloned()
                    }),
                (None, None) => None,
            };
            if let Some(s) = source {
                set(tx, l, "track_matte_layer", Value::PrimRef(s.clone()))?;
                if !sources.contains(&s) {
                    sources.push(s);
                }
            }
        }
        for s in &sources {
            set(tx, s, "enabled", Value::Bool(false))?;
        }
        Ok(())
    }
}
