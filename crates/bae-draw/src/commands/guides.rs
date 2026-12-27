//! View ▸ Guides.

use serde::Deserialize;

use super::*;
use crate::query;

pub struct ClearGuides;

#[derive(Deserialize, JsonSchema)]
pub struct ClearGuidesParams {
    pub drawing: PrimPath,
}

impl Command for ClearGuides {
    type Params = ClearGuidesParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.clear_guides";
    const TITLE: &'static str = "Clear Guides";
    const DESCRIPTION: &'static str = "Delete all guides of a drawing but those on a layer that is locked or hidden. Returns those that are gone.";

    /// As measured in Illustrator 30.4: what is locked or hidden further in (a sublayer, a group,
    /// the guide itself) does not keep one.
    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let stage = tx.stage();
        if query::drawing_info(stage, &p.drawing).is_none() {
            return Err(fail(format!("{} is not a drawing", p.drawing)));
        }
        let is = |path: &PrimPath, attr: &str, value: bool| {
            let view = stage.prim(path);
            view.is_some_and(|v| v.value(attr) == Some(&Value::Bool(value)))
        };
        let mut open = query::layers(stage, &p.drawing);
        open.retain(|layer| !is(layer, "locked", true) && !is(layer, "visible", false));
        let mut paths = Vec::new();
        while let Some(path) = open.pop() {
            match is(&path, "guide", true) {
                true => paths.push(path),
                false => open.extend(query::artwork(stage, &path)),
            }
        }
        paths.iter().try_for_each(|path| art::delete(tx, path))?;
        Ok(ArtOutput { paths })
    }
}
