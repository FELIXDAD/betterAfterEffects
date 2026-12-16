//! Agents write only attributes that exist: in the prim type's schema, already
//! on the prim, or an effect's `param:NNNN`. The model accepts any name (plugin
//! and imported data), so a misspelt name would otherwise be written silently.

use bae_model::{PrimPath, PrimType, Stage, effect, schema};
use serde_json::Value as Json;

/// Commands that write an attribute's value, keyframes or expression.
const WRITERS: [&str; 6] = [
    "attr.set",
    "attr.set_at",
    "attr.set_animated",
    "attr.set_expression",
    "attr.set_many",
    "key.set",
];

/// Why `command` with `params` would write an attribute its prim does not have.
pub(crate) fn check(stage: &Stage, command: &str, params: &Json) -> Result<(), String> {
    if !WRITERS.contains(&command) {
        return Ok(());
    }
    let edits: Vec<&Json> = match params.get("edits").and_then(Json::as_array) {
        Some(edits) if command == "attr.set_many" => edits.iter().collect(),
        _ => vec![params],
    };
    for edit in edits {
        let (Some(path), Some(attr)) = (
            edit.get("path").and_then(Json::as_str),
            edit.get("attr").and_then(Json::as_str),
        ) else {
            continue;
        };
        // A missing prim is the command's own error.
        let Some(prim) = PrimPath::new(path).ok().and_then(|p| stage.prim(&p)) else {
            continue;
        };
        let is_effect = prim.is_a(&PrimType::EFFECT);
        let known = prim.attr(attr).is_some()
            || prim
                .prim_type()
                .is_some_and(|t| schema::attr_def(t, attr).is_some())
            || (is_effect
                && effect::param_id(attr).is_some_and(|id| effect::param_attr(id) == attr));
        if known {
            continue;
        }
        let hint = if is_effect {
            "effect parameters are `param:` and AE's parameter index in four digits, e.g. param:0001 \
             (prim_get lists them)"
                .to_owned()
        } else {
            let names = prim.attr_names();
            let shown: Vec<&str> = names.iter().take(12).copied().collect();
            format!(
                "it has {}{} (schema_get lists its type's attributes)",
                shown.join(", "),
                if names.len() > shown.len() {
                    ", …"
                } else {
                    ""
                }
            )
        };
        return Err(format!("{path} has no attribute `{attr}`; {hint}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use bae_model::{AuthorId, CommandRegistry};
    use serde_json::json;

    use super::*;

    fn stage() -> Stage {
        let mut stage = Stage::new();
        let reg = CommandRegistry::with_builtins();
        let user = AuthorId::new("user:test").unwrap();
        let mut run = |id: &str, params: Json| {
            reg.execute(&mut stage, &user, id, params).unwrap();
        };
        run("prim.create", json!({"path": "/fx", "prim_type": "Effect"}));
        run(
            "attr.set",
            json!({"path": "/fx", "attr": "match_name", "value": {"type": "string", "value": "ADBE Grid"}}),
        );
        run("prim.create", json!({"path": "/c", "prim_type": "Comp"}));
        stage
    }

    /// Schema attributes, attributes the prim has and effect parameters pass;
    /// misspellings and short parameter numbers are refused with a hint.
    #[test]
    fn writes_need_an_existing_attribute() {
        let stage = stage();
        let set = |path: &str, attr: &str| {
            check(
                &stage,
                "attr.set",
                &json!({"path": path, "attr": attr, "value": {"type": "int", "value": 1}}),
            )
        };
        assert!(set("/fx", "param:0002").is_ok());
        assert!(set("/fx", "match_name").is_ok());
        assert!(set("/c", "width").is_ok());
        let short = set("/fx", "param:2").unwrap_err();
        assert!(short.contains("param:0001"), "{short}");
        assert!(
            set("/c", "widht")
                .unwrap_err()
                .contains("no attribute `widht`")
        );
        assert!(
            set("/missing", "x").is_ok(),
            "the command reports missing prims"
        );
        assert!(
            check(
                &stage,
                "attr.clear",
                &json!({"path": "/c", "attr": "widht"})
            )
            .is_ok()
        );
        let many = json!({"edits": [{"path": "/c", "attr": "height", "time": 0, "value": {"type": "int", "value": 2}},
                                    {"path": "/c", "attr": "hieght", "time": 0, "value": {"type": "int", "value": 2}}]});
        assert!(
            check(&stage, "attr.set_many", &many)
                .unwrap_err()
                .contains("hieght")
        );
    }
}
