//! What new things are called: as Illustrator calls them, in the language of the interface.

use crate::i18n::tr;
use bae_draw::query;
use bae_model::{PrimPath, Stage, Value};
use serde_json::json;

/// `what` with the first number in place of `{n}` that none of `taken` has.
pub fn free(what: &str, taken: &[String]) -> String {
    let mut names = (1..).map(|n: usize| tr(what).replace("{n}", &n.to_string()));
    names.find(|n| !taken.contains(n)).unwrap_or_default()
}

/// The parameters of `drawing.create` for a new document.
pub fn new_drawing(stage: &Stage) -> serde_json::Value {
    let all = query::drawings(stage);
    let all = all.iter().filter_map(|d| query::drawing_info(stage, d));
    let taken: Vec<String> = all.map(|d| d.name).collect();
    json!({
        "name": free("Untitled-{n}", &taken),
        "artboards": [{ "name": free("Artboard {n}", &[]) }],
        "layer": free("Layer {n}", &[]),
        "swatches": crate::swatches::basic(false),
    })
}

/// The name of a new layer in `within`, a drawing or a layer.
pub fn new_layer(stage: &Stage, within: &PrimPath) -> String {
    let all = match query::drawing_info(stage, within) {
        Some(_) => query::layers(stage, within),
        None => query::artwork(stage, within),
    };
    let name = |l: &PrimPath| {
        let view = stage.prim(l)?;
        view.value("name")
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    free(
        "Layer {n}",
        &all.iter().filter_map(name).collect::<Vec<_>>(),
    )
}

pub const ZH: &[(&str, &str)] = &[
    ("Untitled-{n}", "未标题-{n}"),
    ("Artboard {n}", "画板 {n}"),
    ("Layer {n}", "图层 {n}"),
];
