//! What new things are called: as Photoshop calls them, in the language of the interface.

use bae_model::{PrimPath, Stage};
use bae_photo::query;
use bae_ui::i18n::tr;
use serde_json::json;

/// `what` with the first number in place of `{n}` that none of `taken` has.
fn free(what: &str, taken: &[String]) -> String {
    let mut names = (1..).map(|n: usize| tr(what).replace("{n}", &n.to_string()));
    names.find(|n| !taken.contains(n)).unwrap_or_default()
}

fn in_photo(stage: &Stage, photo: &PrimPath) -> Vec<String> {
    let all = query::all_layers(stage, photo).into_iter();
    all.map(|l| l.name).collect()
}

/// The parameters of `photo.create` for a new document.
pub fn new_photo(stage: &Stage) -> serde_json::Value {
    let all = query::photos(stage);
    let all = all.iter().filter_map(|p| query::photo_info(stage, p));
    let taken: Vec<String> = all.map(|p| p.name).collect();
    json!({ "name": free("Untitled-{n}", &taken) })
}

pub fn new_layer(stage: &Stage, photo: &PrimPath) -> String {
    free("Layer {n}", &in_photo(stage, photo))
}

pub fn new_group(stage: &Stage, photo: &PrimPath) -> String {
    free("Group {n}", &in_photo(stage, photo))
}

/// What the Background is called once it is a layer.
pub fn zero() -> String {
    tr("Layer {n}").replace("{n}", "0")
}

/// What `photo.create` calls the lowest layer.
const BACKGROUND: &str = "Background";

/// What a layer is called; a Background that nobody named, in the language of the interface.
pub fn of_layer(layer: &query::Layer) -> &str {
    match layer.background && layer.name == BACKGROUND {
        true => tr(BACKGROUND),
        false => &layer.name,
    }
}

pub const ZH: &[(&str, &str)] = &[
    ("Untitled-{n}", "未标题-{n}"),
    ("Layer {n}", "图层 {n}"),
    ("Group {n}", "组 {n}"),
    (BACKGROUND, "背景"),
];
