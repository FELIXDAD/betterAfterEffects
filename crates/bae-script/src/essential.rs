//! What scripts read of Essential Graphics (`essential.js`); the commands
//! `essential.*` change it.

use bae_model::essential;
use bae_model::{PrimPath, Stage, Value};
use bae_motion::query;
use serde_json::{Value as Json, json};

/// A comp's template name (empty: it was never named) and the properties it
/// publishes, in the order of the list.
pub(crate) fn list(stage: &Stage, comp: &PrimPath) -> Json {
    let name = stage
        .prim(comp)
        .and_then(|v| query::static_value(&v, "essential_name"));
    let entries: Vec<Json> = essential::properties(stage, comp)
        .into_iter()
        .map(|p| {
            json!({"path": p.path, "id": p.path.name(), "name": p.name, "target": p.target,
                "attr": p.attr})
        })
        .collect();
    json!({"name": name.as_ref().and_then(Value::as_str).unwrap_or(""), "entries": entries})
}

/// Whether `comp` can publish the property, and does not yet.
pub(crate) fn can_publish(stage: &Stage, comp: &PrimPath, path: &PrimPath, attr: &str) -> bool {
    path.as_str().starts_with(&format!("{comp}/layers/"))
        && bae_motion::essential::can_publish(stage, path, attr)
        && !essential::properties(stage, comp)
            .iter()
            .any(|p| p.target == *path && p.attr == attr)
}

/// The item a pre-comp layer shows for published media instead of the
/// comp's own; null: the comp's.
pub(crate) fn alternate(stage: &Stage, layer: &PrimPath, attr: &str) -> Json {
    let shown = essential::replaced_media(stage, layer);
    let shown = shown.iter().find(|(a, _)| a == attr);
    json!(shown.map(|(_, item)| bae_motion::essential_media::shown_item(stage, item)))
}
