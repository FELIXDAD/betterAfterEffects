//! Parameters a tool does not have. The commands ignore what they do not know,
//! so a mistyped `nam` made a comp called "Comp 1" and the agent was told it
//! had worked. Here it is told what the parameter is called.

use serde_json::{Map, Value as Json};

/// What `$ref` and the alternatives lead to, at most: schemas refer to themselves.
const MAX_NODES: usize = 512;

/// `Err` says which key of `args`, at any depth, the schema has no place for.
pub fn check(schema: &Json, args: &Json) -> Result<(), String> {
    let empty = Map::new();
    let defs = schema.get("$defs").and_then(Json::as_object);
    look(&[schema], defs.unwrap_or(&empty), args, "")
}

/// Every schema `nodes` stand for together: themselves, what they refer to, and all
/// alternatives. (Whether one fits is for whoever reads the value to say.)
fn all<'s>(nodes: &[&'s Json], defs: &'s Map<String, Json>) -> Vec<&'s Json> {
    let mut found: Vec<&Json> = Vec::new();
    let mut stack = nodes.to_vec();
    while let Some(node) = stack.pop() {
        if found.len() == MAX_NODES || found.iter().any(|n| std::ptr::eq(*n, node)) {
            continue;
        }
        found.push(node);
        let named = node.get("$ref").and_then(Json::as_str);
        stack.extend(named.and_then(|r| defs.get(r.strip_prefix("#/$defs/")?)));
        for key in ["allOf", "anyOf", "oneOf"] {
            stack.extend(node.get(key).and_then(Json::as_array).into_iter().flatten());
        }
    }
    found
}

fn look(nodes: &[&Json], defs: &Map<String, Json>, value: &Json, at: &str) -> Result<(), String> {
    match value {
        Json::Object(object) => {
            let nodes = all(nodes, defs);
            let takes_any = |node: &&Json| says_nothing(node) || is_open_map(node);
            if nodes.iter().any(takes_any) {
                return Ok(());
            }
            let known = nodes
                .iter()
                .filter_map(|n| n.get("properties")?.as_object());
            let known: Vec<&Map<String, Json>> = known.collect();
            // A map's values, whatever their keys.
            let more = nodes.iter().filter_map(|n| n.get("additionalProperties"));
            let more: Vec<&Json> = more.filter(|m| m.is_object()).collect();
            if known.is_empty() && more.is_empty() {
                // No object at all: that is said when it is read.
                return Ok(());
            }
            for (key, value) in object {
                let mut under: Vec<&Json> = known.iter().filter_map(|k| k.get(key)).collect();
                if under.is_empty() {
                    under.clone_from(&more);
                }
                if under.is_empty() {
                    return Err(unknown(key, at, &known));
                }
                look(&under, defs, value, &format!("{at}{key}."))?;
            }
            Ok(())
        }
        Json::Array(items) => {
            let nodes = all(nodes, defs);
            let every: Vec<&Json> = nodes.iter().filter_map(|n| n.get("items")).collect();
            let firsts = nodes
                .iter()
                .filter_map(|n| n.get("prefixItems")?.as_array());
            let firsts: Vec<&Vec<Json>> = firsts.collect();
            for (i, item) in items.iter().enumerate() {
                let mut under = every.clone();
                under.extend(firsts.iter().filter_map(|f| f.get(i)));
                if !under.is_empty() {
                    let at = at.strip_suffix('.').unwrap_or(at);
                    look(&under, defs, item, &format!("{at}[{i}]."))?;
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// A schema for any value: `true`, or no more than a description.
fn says_nothing(node: &Json) -> bool {
    const SAYS_NOTHING: [&str; 5] = ["description", "default", "title", "$schema", "examples"];
    match node {
        Json::Bool(any) => *any,
        Json::Object(node) => node.keys().all(|k| SAYS_NOTHING.contains(&&**k)),
        _ => false,
    }
}

/// An object with any keys.
fn is_open_map(node: &Json) -> bool {
    let object = match node.get("type") {
        Some(Json::String(t)) => t == "object",
        Some(Json::Array(types)) => types.iter().any(|t| t == "object"),
        _ => false,
    };
    let more = node.get("additionalProperties");
    more == Some(&Json::Bool(true)) || object && more.is_none() && node.get("properties").is_none()
}

fn unknown(key: &str, at: &str, known: &[&Map<String, Json>]) -> String {
    let mut names: Vec<&str> = known.iter().flat_map(|k| k.keys().map(|k| &**k)).collect();
    names.sort_unstable();
    names.dedup();
    let like = names.iter().map(|name| (distance(key, name), *name));
    // Not anything: `x` is no `y`.
    let like = like.filter(|(d, name)| *d <= name.len().max(key.len()) / 2);
    let meant = match like.min() {
        Some((_, name)) => format!(" Did you mean `{name}`?"),
        None => String::new(),
    };
    let names = names.join(", ");
    format!("there is no parameter `{at}{key}`.{meant} It takes: {names}")
}

/// How many letters to change, add, leave out or swap to get from `a` to `b`; none for
/// what differs only in case and `_`.
fn distance(a: &str, b: &str) -> usize {
    let plain = |s: &str| -> Vec<char> {
        let letters = s.chars().filter(|c| c.is_alphanumeric());
        letters.flat_map(char::to_lowercase).collect()
    };
    let (a, b) = (plain(a), plain(b));
    let mut rows = vec![(0..=b.len()).collect::<Vec<usize>>()];
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let other = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (rows[i - 1][j - 1] + other).min(rows[i - 1][j].min(row[j - 1]) + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            row.push(best);
        }
        rows.push(row);
    }
    rows[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn schema() -> Json {
        json!({
            "type": "object",
            "properties": {
                "name": {"type": ["string", "null"]},
                "font_size": {"type": "number"},
                "anything": true,
                "style": {"anyOf": [{"$ref": "#/$defs/Style"}, {"type": "null"}]},
                "keys": {"type": "array", "items": {"$ref": "#/$defs/Key"}},
                "names": {"type": "object", "additionalProperties": {"$ref": "#/$defs/Key"}},
                "value": {"oneOf": [
                    {"type": "object", "properties": {"type": {"const": "float"}, "value": {"type": "number"}}},
                    {"type": "object", "properties": {"type": {"const": "text"}, "text": {"type": "string"}}}
                ]}
            },
            "$defs": {
                "Style": {"type": "object", "properties": {"font": {"type": "string"}, "inner": {"$ref": "#/$defs/Style"}}},
                "Key": {"type": "object", "properties": {"path": {"type": "string"}, "time": {"type": "integer"}}}
            }
        })
    }

    #[test]
    fn what_there_is_passes() {
        for args in [
            json!({}),
            json!({"name": "a", "font_size": 3, "style": null}),
            json!({"anything": {"at": ["all", {"in": "it"}]}}),
            json!({"style": {"font": "Arial", "inner": {"inner": {"font": "b"}}}}),
            json!({"keys": [{"path": "/a", "time": 3}, {"time": {"frame": 12}}]}),
            json!({"names": {"whatever": {"path": "/a"}}}),
            json!({"value": {"type": "float", "value": 1}}),
            json!({"value": {"type": "text", "text": "a"}}),
        ] {
            assert_eq!(check(&schema(), &args), Ok(()), "{args}");
        }
    }

    #[test]
    fn what_there_is_not_is_named_with_the_one_like_it() {
        for (args, key, meant) in [
            (json!({"nam": "a"}), "nam", Some("name")),
            (json!({"fontSize": 3}), "fontSize", Some("font_size")),
            (json!({"nmae": 3}), "nmae", Some("name")),
            (json!({"duration": 3}), "duration", None),
            (json!({"style": {"fnt": "a"}}), "style.fnt", Some("font")),
            (
                json!({"style": {"inner": {"fonts": "a"}}}),
                "style.inner.fonts",
                Some("font"),
            ),
            (
                json!({"keys": [{}, {"tme": 1}]}),
                "keys[1].tme",
                Some("time"),
            ),
            (
                json!({"names": {"x": {"pth": "/a"}}}),
                "names.x.pth",
                Some("path"),
            ),
            (
                json!({"value": {"type": "float", "val": 1}}),
                "value.val",
                Some("value"),
            ),
        ] {
            let said = check(&schema(), &args).unwrap_err();
            assert!(said.contains(&format!("`{key}`.")), "{said}");
            match meant {
                Some(name) => assert!(said.contains(&format!("mean `{name}`?")), "{said}"),
                None => assert!(!said.contains("Did you mean"), "{said}"),
            }
        }
    }
}
