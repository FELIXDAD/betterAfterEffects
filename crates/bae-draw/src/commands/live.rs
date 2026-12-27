//! The numbers of live shapes: corners, sides, the piece of a pie.

use std::collections::BTreeMap;

use super::*;
use crate::query;
use serde::Deserialize;

pub struct SetShape;

#[derive(Deserialize, JsonSchema)]
pub struct SetShapeParams {
    /// Live shapes; of groups and layers those in them.
    pub objects: Vec<PrimPath>,
    /// Numbers of the shape without `shape:`: `corner_1` to `corner_4` (from the top left one on,
    /// clockwise, in points), `corner_kind_1` … (round, inverted_round, chamfer), `sides` (of a
    /// polygon, or points of a star), `inner` (percent), `pie_start`, `pie_end` (degrees).
    pub set: BTreeMap<String, Value>,
}

/// Which numbers a kind has.
fn has(kind: &str, name: &str) -> bool {
    match kind {
        "rectangle" => name.starts_with("corner_"),
        "ellipse" => name.starts_with("pie_"),
        "polygon" => name == "sides",
        "star" => name == "sides" || name == "inner",
        _ => false,
    }
}

impl Command for SetShape {
    type Params = SetShapeParams;
    type Output = ();
    const ID: &'static str = "art.set_shape";
    const TITLE: &'static str = "Shape Properties";
    const DESCRIPTION: &'static str = "Change the numbers of live shapes of a drawing: round or cut the corners of rectangles, the sides of polygons, points and inner radius of stars, the angles of a pie. Each gets what its kind has; other objects stay as they are.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let known = ["rectangle", "ellipse", "polygon", "star"];
        if let Some(name) = p.set.keys().find(|n| !known.iter().any(|k| has(k, n))) {
            return Err(fail(format!("a live shape has no {name}")));
        }
        let mut open = p.objects;
        let mut any = false;
        while let Some(art) = open.pop() {
            require_art(tx.stage(), &art)?;
            let view = tx.stage().require_prim(&art)?;
            if !view.is_a(&PrimType::ART_PATH) {
                open.extend(query::artwork(tx.stage(), &art));
                continue;
            }
            let kind = view.value("shape:kind").and_then(Value::as_str);
            let kind = kind.unwrap_or("none").to_owned();
            for (name, value) in p.set.iter().filter(|(name, _)| has(&kind, name)) {
                set(tx, &art, &format!("shape:{name}"), value.clone())?;
                any = true;
            }
        }
        match any {
            true => Ok(()),
            false => Err(fail("none of them is a live shape that has these numbers")),
        }
    }
}
