//! The parameters' JSON Schemas of the commands and the agent tools as a release build has
//! them: `command-schemas.txt` of this crate, deflated by `build.rs`. `cargo xtask schemas`
//! writes the file anew after the parameters of a command changed; `tools/ci/merge_schemas.py`
//! settles a conflict in it, without compiling.
//!
//! A line is an ID, a tab and the schema; the lines are in the order of the IDs. A type that
//! commands have in common is a line of its own, `$defs/<name>`, and in the `$defs` of a
//! command are the names of its types.

use std::io::Read as _;
use std::sync::LazyLock;

use serde_json::{Map, Value};

const DEFLATED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/command-schemas.bin"));

/// The schema of `id`; one that says nothing if the file has none.
pub(super) fn given(id: &str) -> Value {
    static LINES: LazyLock<Lines<'static>> = LazyLock::new(|| {
        let mut text = String::new();
        flate2::read::DeflateDecoder::new(DEFLATED)
            .read_to_string(&mut text)
            .expect("build.rs deflated it");
        Lines::of(text.leak())
    });
    LINES
        .schema(id)
        .unwrap_or_else(|| serde_json::json!({ "type": "object" }))
}

/// The schema of `id` in the text of `command-schemas.txt` (for the test of the file).
#[doc(hidden)]
pub fn schema_in(text: &str, id: &str) -> Option<Value> {
    Lines::of(text).schema(id)
}

/// The IDs, in their order, and what is said of each.
struct Lines<'a>(Vec<(&'a str, &'a str)>);

impl<'a> Lines<'a> {
    fn of(text: &'a str) -> Self {
        Lines(text.lines().filter_map(|l| l.split_once('\t')).collect())
    }

    fn json(&self, id: &str) -> Option<Value> {
        let at = self.0.binary_search_by(|(name, _)| (*name).cmp(id)).ok()?;
        serde_json::from_str(self.0[at].1).ok()
    }

    fn schema(&self, id: &str) -> Option<Value> {
        let mut schema = self.json(id)?;
        if let Some(defs) = schema.get_mut("$defs")
            && let Some(names) = defs.as_array()
        {
            let mut types = Map::new();
            for name in names.iter().filter_map(Value::as_str) {
                types.insert(name.to_owned(), self.json(&format!("$defs/{name}"))?);
            }
            *defs = Value::Object(types);
        }
        Some(schema)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_schema_is_found_by_its_whole_id_with_its_types() {
        let text = "$defs/Path\t{\"type\":\"string\"}\r\nkey.set\t{\"$defs\":[\"Path\"],\"a\":1}\n\
                    key.set_at\t{\"b\":2}\nkey.set_in\t{\"$defs\":[\"None\"]}\n";
        assert_eq!(
            schema_in(text, "key.set"),
            Some(json!({ "$defs": { "Path": { "type": "string" } }, "a": 1 }))
        );
        assert_eq!(schema_in(text, "key.set_at"), Some(json!({ "b": 2 })));
        assert_eq!(schema_in(text, "key"), None);
        assert_eq!(schema_in(text, "key.set_in"), None);
    }

    #[test]
    fn a_release_build_has_the_schemas() {
        assert!(given("prim.create")["properties"].is_object());
        assert_eq!(given("no.such"), json!({ "type": "object" }));
    }
}
