//! Make Offline (Premiere): items without the files they had. What shows them stays; where the
//! files were is kept, so that they are found again.

use bae_model::{AssetFile, Command, CommandError, PrimPath, PrimType, Stage, Transaction, Value};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::cleanup::CleanUpOutput;
use crate::util::set;

/// Where the file of an item was that has none any more.
pub const WAS: &str = "offline:original";

/// The name of the file an item has, or had.
pub fn file_name(stage: &Stage, item: &PrimPath) -> Option<String> {
    let view = stage.prim(item)?;
    let own = AssetFile::from_prim(&view).map(|f| f.original);
    let was = || Some(view.value(WAS)?.as_str()?.to_owned());
    let path = own.or_else(was)?;
    let name = path.rsplit(['/', '\\']).next().unwrap_or(&path);
    (!name.is_empty()).then(|| name.to_owned())
}

pub struct MakeOffline;

#[derive(Deserialize, JsonSchema)]
pub struct MakeOfflineParams {
    pub items: Vec<PrimPath>,
}

impl Command for MakeOffline {
    type Params = MakeOfflineParams;
    type Output = CleanUpOutput;
    const ID: &'static str = "item.make_offline";
    const TITLE: &'static str = "Make Offline";
    const DESCRIPTION: &'static str = "Take the files from footage items. The files themselves stay where they are, and so do the clips and layers that show the items: until another file is linked they show color bars.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: MakeOfflineParams,
    ) -> Result<CleanUpOutput, CommandError> {
        use bae_model::asset::attrs;
        let mut removed = 0;
        for item in &p.items {
            let view = tx.stage().require_prim(item)?;
            let file = view
                .is_a(&PrimType::ASSET)
                .then(|| AssetFile::from_prim(&view))
                .flatten();
            let Some(file) = file else { continue };
            for attr in [
                attrs::RELATIVE,
                attrs::ORIGINAL,
                attrs::SIZE,
                attrs::MTIME,
                attrs::HASH,
                attrs::TRIM_START,
            ] {
                tx.clear_attr(item, attr)?;
            }
            set(tx, item, WAS, Value::String(file.original))?;
            removed += 1;
        }
        Ok(CleanUpOutput { removed })
    }
}
