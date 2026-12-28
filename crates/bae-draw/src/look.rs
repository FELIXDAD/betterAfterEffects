//! The appearance of artwork: its fills and strokes, and their order.

use bae_model::schema::draw::item;
use bae_model::{PrimType, PrimView, Value};

/// Where what is in a group or layer goes, or the letters of a text, among its own fills and strokes.
pub const CONTENTS: &str = "contents";

/// The items of `art`'s appearance from the top down: `stroke`, `fill`, `fill_k3`, and
/// [`CONTENTS`] of a group, a layer or a text. What it has and `look` does not list is on top: two people
/// added one each at the same time.
pub fn items(art: &PrimView<'_>) -> Vec<String> {
    let is_text = art.is_a(&PrimType::ART_TEXT);
    let within = [PrimType::ART_GROUP, PrimType::ART_LAYER];
    let within = is_text || art.prim_type().is_some_and(|t| within.contains(t));
    let look = match art.value("look") {
        Some(Value::String(look)) => look.as_str(),
        _ if within => CONTENTS,
        _ => "stroke fill",
    };
    let mut listed: Vec<&str> = Vec::new();
    for name in look.split_whitespace() {
        let is = item(name).is_some() || within && name == CONTENTS;
        if is && !listed.contains(&name) {
            listed.push(name);
        }
    }
    if within && !listed.contains(&CONTENTS) {
        listed.push(CONTENTS);
    }
    let attrs = art.attr_names();
    let named = attrs
        .iter()
        .filter_map(|attr| Some(attr.split_once(':')?.0));
    // (The colors of a text are those of its letters: what is said of its first fill counts only
    // where that is listed.)
    let of_letters = |name: &&str| is_text && ["fill", "stroke"].contains(name);
    let mut more: Vec<&str> = named
        .filter(|name| item(name).is_some() && !listed.contains(name) && !of_letters(name))
        .collect();
    more.sort_unstable();
    more.dedup();
    let all = more.into_iter().chain(listed);
    all.map(str::to_owned).collect()
}

/// The attribute `what` of an item: `fill_k3:color`.
pub fn attr(item: &str, what: &str) -> String {
    format!("{item}:{what}")
}
