//! The limits of effects' parameters. The project does not know them
//! (`bae_model::limits` has those of everything else): they are in the
//! definitions of the effects, a plug-in's as it gives them, where scripts look
//! them up, too. A script is told as in AE that a number is beyond them; what an
//! agent sets with a command is brought to the nearest that can be, and it is
//! told what that was.

use std::sync::Arc;

use bae_model::effect::{DEFINITION_ATTR, param_id};
use bae_model::{EditNote, EffectDef, PrimPath, Stage, Value};
use serde_json::Value as Json;

type Find = dyn Fn(&str) -> Option<Arc<EffectDef>> + Send + Sync;

/// The definition of the effect with a matchName.
#[derive(Clone)]
pub struct EffectLookup(Arc<Find>);

impl EffectLookup {
    pub fn new(find: impl Fn(&str) -> Option<Arc<EffectDef>> + Send + Sync + 'static) -> Self {
        EffectLookup(Arc::new(find))
    }
}

impl std::fmt::Debug for EffectLookup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EffectLookup")
    }
}

/// Brings the values that `params` of a command give effects' parameters within their
/// limits; what is not as it was given.
pub(crate) fn bring(stage: &Stage, params: &mut Json, effects: &EffectLookup) -> Vec<EditNote> {
    let mut notes = Vec::new();
    look(stage, params, effects, &mut notes);
    notes
}

fn look(stage: &Stage, at: &mut Json, effects: &EffectLookup, notes: &mut Vec<EditNote>) {
    match at {
        Json::Array(all) => {
            for one in all {
                look(stage, one, effects, notes);
            }
        }
        Json::Object(edit) => {
            // `{path, attr, value}`, `{path, attr, time, keyframe: {value}}`,
            // `{path, attr, time, keys: [{offset, keyframe: {value}}]}`,
            // `{key: {path, attr, time}, value}`.
            let key = edit.get("key").and_then(Json::as_object);
            let of = key.unwrap_or(&*edit);
            let word = |key: &str| of.get(key).and_then(Json::as_str);
            let param = word("path").zip(word("attr"));
            let param = param.and_then(|(path, attr)| Some((path, attr, param_id(attr)?)));
            let Some((path, attr, id)) = param else {
                for (_, inner) in edit.iter_mut() {
                    look(stage, inner, effects, notes);
                }
                return;
            };
            let found = PrimPath::new(path)
                .ok()
                .and_then(|path| Some((limits(stage, &path, id, effects)?, path)));
            let (Some((limits, path)), attr) = (found, attr.to_owned()) else {
                return;
            };
            let mut one = |value: Option<&mut Json>| {
                notes.extend(value.and_then(|v| within(v, &limits, &path, &attr)));
            };
            one(edit.get_mut("value"));
            one(edit
                .get_mut("keyframe")
                .and_then(|key| key.get_mut("value")));
            let keys = edit.get_mut("keys").and_then(Json::as_array_mut);
            for key in keys.into_iter().flatten() {
                one(key.pointer_mut("/keyframe/value"));
            }
        }
        _ => {}
    }
}

/// The least and the greatest number of a parameter, what it is called, and
/// whether it is kept whole.
struct Limits {
    range: [f64; 2],
    name: String,
    whole: bool,
}

fn limits(stage: &Stage, effect: &PrimPath, id: u32, effects: &EffectLookup) -> Option<Limits> {
    let effect = stage.prim(effect)?;
    let word = |attr: &str| effect.value(attr).and_then(Value::as_str);
    let def = effects.0(word("match_name")?).or_else(|| {
        // A pseudo effect brings its own.
        serde_json::from_str(word(DEFINITION_ATTR)?)
            .ok()
            .map(Arc::new)
    })?;
    let param = def.param(id)?;
    let range = param.kind.range()?;
    // (A plug-in that says nothing about it leaves both at 0.)
    (range[0] < range[1]).then(|| Limits {
        range,
        name: param.name.clone(),
        whole: param.kind.value_type() == Some(bae_model::ValueType::Int),
    })
}

/// `value` is `{"type": "float", "value": 3}`; switches and colors are left as they are.
fn within(value: &mut Json, limits: &Limits, path: &PrimPath, attr: &str) -> Option<EditNote> {
    let kind = value.get("type")?.as_str()?;
    if !matches!(kind, "float" | "int") {
        return None;
    }
    let is_int = kind == "int";
    let number = value.get_mut("value")?;
    let given = number.as_f64()?;
    let [least, most] = limits.range;
    let inside = given.clamp(least, most);
    let used = if limits.whole { inside.round() } else { inside };
    if used == given {
        return None;
    }
    *number = match is_int {
        true => serde_json::json!(used as i64),
        false => serde_json::json!(used),
    };
    let beyond = inside != given;
    Some(EditNote::Adjusted {
        path: path.clone(),
        what: format!("{attr} ({})", limits.name),
        given,
        used,
        least: beyond.then_some(least).filter(|n| n.is_finite()),
        most: beyond.then_some(most).filter(|n| n.is_finite()),
    })
}

#[cfg(test)]
mod tests {
    use bae_model::effect::{EffectParamDef, ParamKind};
    use bae_model::{AuthorId, CommandRegistry};
    use serde_json::json;

    use super::*;

    const EFFECT: &str = "/comp/layer/effects/blur";

    fn stage() -> Stage {
        let mut stage = Stage::new();
        let who = AuthorId::system();
        let reg = CommandRegistry::with_builtins();
        let mut run = |id: &str, params: Json| {
            reg.execute(&mut stage, &who, id, params).unwrap();
        };
        for (path, kind) in [
            ("/comp", "Comp"),
            ("/comp/layer", "Layer"),
            ("/comp/layer/effects", "Folder"),
            (EFFECT, "Effect"),
        ] {
            run("prim.create", json!({"path": path, "prim_type": kind}));
        }
        let name = json!({"type": "string", "value": "Blur"});
        run(
            "attr.set",
            json!({"path": EFFECT, "attr": "match_name", "value": name}),
        );
        stage
    }

    /// Blurriness 0 to 100, a whole number of 1 to 9, one a plug-in says nothing about,
    /// an angle.
    fn effects() -> EffectLookup {
        let slider = |valid_min: f64, valid_max: f64, integer: bool| ParamKind::Slider {
            valid_min,
            valid_max,
            slider_min: 0.0,
            slider_max: 50.0,
            precision: 1,
            integer,
            display: "none".into(),
        };
        let kinds = [
            ("Blurriness", slider(0.0, 100.0, false)),
            ("Times", slider(1.0, 9.0, true)),
            ("Unsaid", slider(0.0, 0.0, false)),
            ("Turn", ParamKind::Angle),
        ];
        let params = kinds
            .into_iter()
            .zip(1..)
            .map(|((name, kind), id)| EffectParamDef {
                id,
                name: name.into(),
                match_name: None,
                kind,
                default: None,
                flags: Default::default(),
            });
        let def = Arc::new(EffectDef {
            match_name: "Blur".into(),
            name: "Blur".into(),
            category: String::new(),
            plugin: None,
            params: params.collect(),
            thread_safe: true,
            gpu: true,
        });
        EffectLookup::new(move |name| (name == "Blur").then(|| def.clone()))
    }

    fn brought(mut params: Json) -> (Json, Vec<String>) {
        let notes = bring(&stage(), &mut params, &effects());
        let said = notes.iter().map(|n| n.adjusted().unwrap());
        let said = said.map(|s| s.rsplit_once(" (").unwrap().0.to_owned());
        (params, said.collect())
    }

    #[test]
    fn the_nearest_is_used_however_it_is_set() {
        let number = |value: f64| json!({"type": "float", "value": value});
        let said = ["param:0001 (Blurriness) -5 is below the limit of 0: 0 was used"];
        let set =
            |value: f64| json!({"path": EFFECT, "attr": "param:0001", "value": number(value)});
        assert_eq!(
            brought(set(-5.0)),
            (set(0.0), said.map(str::to_owned).to_vec())
        );
        for given in [
            json!({"path": EFFECT, "attr": "param:0001", "time": 0, "keyframe": {"value": number(-5.0)}}),
            json!({"path": EFFECT, "attr": "param:0001", "time": 0,
                   "keys": [{"offset": 0, "keyframe": {"value": number(-5.0)}}]}),
            json!({"edits": [set(-5.0)]}),
            json!({"edits": [{"key": {"path": EFFECT, "attr": "param:0001", "time": 0},
                              "value": number(-5.0)}]}),
        ] {
            let (params, notes) = brought(given.clone());
            assert_eq!(notes, said, "{given}");
            assert_eq!(params.to_string(), given.to_string().replace("-5.0", "0.0"));
        }
    }

    #[test]
    fn whole_numbers_and_what_has_no_limit() {
        let set = |attr: &str, value: f64| {
            let value = json!({"type": "float", "value": value});
            brought(json!({"path": EFFECT, "attr": attr, "value": value})).1
        };
        assert_eq!(
            set("param:0002", 3.6),
            ["param:0002 (Times) 3.6 is not a whole number: 4 was used"]
        );
        assert_eq!(
            set("param:0002", 12.0),
            ["param:0002 (Times) 12 is above the limit of 9: 9 was used"]
        );
        for attr in [
            "param:0003",
            "param:0004",
            "param:0099",
            "transform:opacity",
        ] {
            assert_eq!(set(attr, 9999.0), Vec::<String>::new(), "{attr}");
        }
    }
}
