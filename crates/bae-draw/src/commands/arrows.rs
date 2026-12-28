//! Arrowheads of strokes.

use serde::Deserialize;

use super::*;
use crate::{arrow, query};

/// One end of a stroke.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ArrowAt {
    None,
    /// By its name: one the drawing has, or one that is always there (`BAI Triangle`, `BAI Open`,
    /// `BAI Dot` …).
    Named(String),
}

pub struct SetArrows;

#[derive(Deserialize, JsonSchema)]
pub struct SetArrowsParams {
    /// Paths; of groups and layers all in them.
    pub objects: Vec<PrimPath>,
    /// What is left out stays.
    #[serde(default)]
    pub start: Option<ArrowAt>,
    #[serde(default)]
    pub end: Option<ArrowAt>,
    /// Percent; at 100 it goes by the width of the stroke alone.
    #[serde(default)]
    pub start_scale: Option<f64>,
    #[serde(default)]
    pub end_scale: Option<f64>,
    /// The tips are beyond the ends of the path, and not at them.
    #[serde(default)]
    pub beyond: Option<bool>,
}

impl Command for SetArrows {
    type Params = SetArrowsParams;
    type Output = ();
    const ID: &'static str = "art.set_arrows";
    const TITLE: &'static str = "Arrowheads";
    const DESCRIPTION: &'static str = "Give the strokes of paths of a drawing arrowheads at their ends, or take them away. Closed paths show none.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for scale in [p.start_scale, p.end_scale].into_iter().flatten() {
            if !(1.0..=1000.0).contains(&scale) {
                return Err(fail("an arrowhead is from 1 to 1000 percent as large"));
            }
        }
        let mut open = p.objects;
        while let Some(art) = open.pop() {
            require_art(tx.stage(), &art)?;
            if !tx.stage().require_prim(&art)?.is_a(&PrimType::ART_PATH) {
                open.extend(query::artwork(tx.stage(), &art));
                continue;
            }
            let drawing = query::drawing_of(tx.stage(), &art);
            let drawing = drawing.ok_or_else(|| fail(format!("{art} is of no drawing")))?;
            super::style::leave(tx, &art)?;
            for (attr, new) in [
                ("stroke:arrow_start", &p.start),
                ("stroke:arrow_end", &p.end),
            ] {
                match new {
                    None => {}
                    Some(ArrowAt::None) => tx.clear_attr(&art, attr)?,
                    Some(ArrowAt::Named(name)) => {
                        ensure(tx, &drawing, name)?;
                        set(tx, &art, attr, Value::String(name.clone()))?;
                    }
                }
            }
            for (attr, scale) in [
                ("stroke:arrow_start_scale", p.start_scale),
                ("stroke:arrow_end_scale", p.end_scale),
            ] {
                if let Some(scale) = scale {
                    set(tx, &art, attr, Value::Float(scale))?;
                }
            }
            if let Some(beyond) = p.beyond {
                set(tx, &art, "stroke:arrow_beyond", Value::Bool(beyond))?;
            }
        }
        Ok(())
    }
}

/// Has `drawing` have the arrowhead `name`.
fn ensure(tx: &mut Transaction<'_>, drawing: &PrimPath, name: &str) -> Result<(), CommandError> {
    if arrow::find(tx.stage(), drawing, name).is_some() {
        return Ok(());
    }
    let artwork = arrow::artwork(name);
    let artwork = artwork.ok_or_else(|| fail(format!("there is no arrowhead {name}")))?;
    build::arrow(tx, drawing, name.to_owned(), artwork)?;
    Ok(())
}
