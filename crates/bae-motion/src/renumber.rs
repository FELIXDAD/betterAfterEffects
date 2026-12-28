//! Old projects' effects whose parameters have another id today
//! ([`ParamFlags::former_id`](bae_model::ParamFlags::former_id)): BAE up to
//! 0.2.2 gave the parameters of an AE plug-in that repeats an id numbers of
//! its own, not AE's. The app moves their values, keys and expressions to
//! today's ids once it knows the plug-in's definition.

use bae_model::ColdSort as _;
use std::collections::HashMap;
use std::sync::Arc;

use bae_app::Registry;
use bae_model::effect::{layer_stage_id, param_attr};
use bae_model::{
    AuthorId, CommandError, EffectDef, Op, PrimPath, PrimType, Stage, SublayerId, Transaction,
    Value,
};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::effect::{EffectsOutput, slider_range_attr};

/// The effects with parameters that had another id: by match name, the
/// attributes' old and new names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormerIds(HashMap<String, Vec<[String; 2]>>);

impl FormerIds {
    /// Of the effects in `defs`. An id that a parameter has today is nobody's
    /// former one.
    pub fn of(defs: &Registry<EffectDef>) -> Self {
        let mut all = HashMap::new();
        for entry in defs.snapshot().iter() {
            let def = entry.item();
            let moved = def
                .params
                .iter()
                .filter_map(|p| Some((p.flags.former_id?, p.id)));
            let names: Vec<_> = moved
                .filter(|(old, _)| def.param(*old).is_none())
                .flat_map(|(old, new)| {
                    let stage = |id| param_attr(layer_stage_id(id));
                    [
                        [param_attr(old), param_attr(new)],
                        [slider_range_attr(old), slider_range_attr(new)],
                        [stage(old), stage(new)],
                    ]
                })
                .collect();
            if !names.is_empty() {
                all.insert(def.match_name.clone(), names);
            }
        }
        Self(all)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether some effect had `attr` for one of its parameters.
    pub fn has(&self, attr: &str) -> bool {
        self.0.values().flatten().any(|[old, _]| old == attr)
    }

    fn at(&self, stage: &Stage, effect: &PrimPath) -> &[[String; 2]] {
        let view = stage.prim(effect);
        view.as_ref()
            .filter(|v| v.is_a(&PrimType::EFFECT))
            .and_then(|v| v.value("match_name")?.as_str())
            .and_then(|name| self.0.get(bae_model::effect::registered_name(name)))
            .map_or(&[], Vec::as_slice)
    }
}

/// One attribute to move or, of an Essential Graphics entry, to point
/// elsewhere.
struct Move {
    sublayer: SublayerId,
    path: PrimPath,
    names: Option<[String; 2]>,
    target: Option<String>,
}

fn moves(stage: &Stage, ids: &FormerIds) -> Vec<Move> {
    let mut out = Vec::new();
    if ids.is_empty() {
        return out;
    }
    for id in stage.layer_stack() {
        let Some(sublayer) = stage.sublayer(id) else {
            continue;
        };
        for path in sublayer.paths() {
            let Some(spec) = sublayer.spec(path) else {
                continue;
            };
            let to = |names, target| Move {
                sublayer: id.clone(),
                path: path.clone(),
                names,
                target,
            };
            if spec.attrs.keys().any(|a| ids.has(a)) {
                let names = ids.at(stage, path).iter();
                let here = names.filter(|[old, _]| spec.attrs.contains_key(old));
                out.extend(here.map(|n| to(Some(n.clone()), None)));
            }
            // A published property names the parameter.
            if spec.attrs.contains_key("target_attr")
                && let Some(entry) = stage.prim(path)
                && let Some(attr) = entry.value("target_attr").and_then(Value::as_str)
                && let Some(effect) = entry.value("target").and_then(Value::as_prim_ref)
                && let Some([_, new]) = ids.at(stage, effect).iter().find(|[old, _]| old == attr)
            {
                out.push(to(None, Some(new.clone())));
            }
        }
    }
    out
}

/// Whether [`RenumberParams`] has something to do.
pub fn needed(stage: &Stage, ids: &FormerIds) -> bool {
    !moves(stage, ids).is_empty()
}

fn run(tx: &mut Transaction<'_>, ids: &FormerIds) -> Result<Vec<PrimPath>, CommandError> {
    let mut effects = Vec::new();
    for m in moves(tx.stage(), ids) {
        if !tx.may_write(&m.sublayer) {
            continue;
        }
        let Move { sublayer, path, .. } = m;
        if let Some(attr) = m.target {
            let value = Some(Value::String(attr));
            let attr = "target_attr".to_owned();
            let path = path.clone();
            tx.apply_to(&sublayer, Op::SetValue { path, attr, value })?;
        }
        let Some([old, new]) = m.names else { continue };
        let spec = tx
            .stage()
            .sublayer(&sublayer)
            .and_then(|l| l.attr(&path, &old))
            .cloned();
        for (attr, spec) in [(new, spec), (old, None)] {
            let path = path.clone();
            tx.apply_to(&sublayer, Op::SetAttr { path, attr, spec })?;
        }
        if !effects.contains(&path) {
            effects.push(path);
        }
    }
    effects.cold_sort();
    Ok(effects)
}

/// Moves what an old project has of its effects' parameters to the ids they
/// have today, for a project read without the app's window (`bae render`).
pub fn renumber(stage: &mut Stage, defs: &Registry<EffectDef>) -> Result<(), CommandError> {
    let ids = FormerIds::of(defs);
    if !needed(stage, &ids) {
        return Ok(());
    }
    stage.transact(&AuthorId::system(), "", |tx| {
        tx.allow_locked(|tx| run(tx, &ids)).map(|_| ())
    })?;
    Ok(())
}

pub struct RenumberParams(pub(crate) Arc<Registry<EffectDef>>);

#[derive(Deserialize, JsonSchema)]
pub struct RenumberParamsParams {}

impl bae_model::Command for RenumberParams {
    type Params = RenumberParamsParams;
    type Output = EffectsOutput;
    const ID: &'static str = "effect.renumber_params";
    const TITLE: &'static str = "Renumber Effect Parameters";
    const DESCRIPTION: &'static str = "Move the values, keys and expressions an old project has of AE plug-ins' parameters to the ids those parameters have today (BAE up to 0.2.1 numbered a parameter that repeats another one's id differently from AE). BAE runs it by itself; it does nothing when no effect of the project needs it.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        _: Self::Params,
    ) -> Result<EffectsOutput, CommandError> {
        let ids = FormerIds::of(&self.0);
        let effects = tx.allow_locked(|tx| run(tx, &ids))?;
        Ok(EffectsOutput { effects })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::effect::{EffectParamDef, ParamFlags, ParamKind};
    use bae_model::{CommandRegistry, Keyframe, Time};
    use serde_json::{Value as Json, json};

    const PLUGIN: &str = "VENDOR Twice";

    /// A plug-in whose third parameter repeats the first one's id: AE's 1036,
    /// BAE's own 161 before (160 was another repeated one's).
    fn defs() -> Arc<Registry<EffectDef>> {
        let param = |id, former_id| EffectParamDef {
            id,
            name: format!("Parameter {id}"),
            match_name: None,
            kind: ParamKind::Checkbox,
            default: Some(Value::Bool(false)),
            flags: ParamFlags {
                former_id,
                ..ParamFlags::default()
            },
        };
        let def = |name: &str, params| EffectDef {
            match_name: name.into(),
            name: name.into(),
            category: String::new(),
            plugin: None,
            params,
            thread_safe: true,
            gpu: false,
        };
        let defs = Arc::new(Registry::new());
        for (id, def) in [
            // An id in use is nobody's former one.
            ("twice", {
                let params = [
                    (36, None),
                    (1036, Some(160)),
                    (107, None),
                    (1107, Some(107)),
                ];
                def(PLUGIN, params.map(|(id, old)| param(id, old)).to_vec())
            }),
            ("other", def("VENDOR Once", vec![param(1, None)])),
        ] {
            let owner = bae_app::Owner::plugin("test");
            defs.register(owner, id.to_owned(), def).unwrap();
        }
        defs
    }

    /// What an old project has under a former id is found under today's: a
    /// value, keys with their expression, the slider range and what Essential
    /// Graphics publishes; the rest and other effects stay as they are. The
    /// second time there is nothing to do.
    #[test]
    fn an_old_projects_values_move_to_todays_ids() {
        let defs = defs();
        let ids = FormerIds::of(&defs);
        assert!(ids.has("param:0160") && !ids.has("param:0107") && !ids.has("param:0036"));
        let mut reg = CommandRegistry::with_builtins();
        crate::register_commands(&mut reg);
        crate::effect::register_effect_commands(&mut reg, defs.clone());
        let author = AuthorId::new("user:test").unwrap();
        let mut stage = Stage::new();
        let run = |stage: &mut Stage, id: &str, params: Json| {
            let done = reg.execute(stage, &author, id, params);
            done.unwrap_or_else(|e| panic!("{id}: {e}")).output
        };
        let prim = |stage: &mut Stage, path: &str, kind: &str, attrs: Json| {
            let params = json!({"path": path, "prim_type": kind});
            run(stage, "prim.create", params);
            for (attr, value) in attrs.as_object().unwrap() {
                let params = json!({"path": path, "attr": attr, "value": value});
                run(stage, "attr.set", params);
            }
            PrimPath::new(path).unwrap()
        };
        let name = |n: &str| json!(Value::String(n.into()));
        let on = json!(Value::Bool(true));
        let attrs = json!({"match_name": name(PLUGIN), "param:0036": on, "param:0160": on,
            "param:0107": on, "slider_range:0160": Value::Vec2([0.0, 5.0])});
        let still = prim(&mut stage, "/still", "Effect", attrs);
        // As the last edit was in the old BAE, over what an .aep brought.
        let attrs = json!({"match_name": name(PLUGIN), "param:1036": Value::Bool(false)});
        let keyed = prim(&mut stage, "/keyed", "Effect", attrs);
        let key = Keyframe::hold(Value::Bool(true));
        let expression = bae_model::Expression::new("value");
        stage
            .transact(&author, "keys", |tx| {
                let (path, attr) = (keyed.clone(), "param:0160".to_owned());
                let time = Time::from_seconds(1.0);
                tx.apply(Op::SetKeyframe {
                    path: path.clone(),
                    attr: attr.clone(),
                    time,
                    keyframe: key.clone(),
                })?;
                let expression = Some(expression.clone());
                tx.apply(Op::SetExpression {
                    path,
                    attr,
                    expression,
                })
            })
            .unwrap();
        let attrs = json!({"match_name": name("VENDOR Once"), "param:0160": on});
        let other = prim(&mut stage, "/other", "Effect", attrs);
        let entry = |target: &PrimPath| json!({"target": Value::PrimRef(target.clone()), "target_attr": name("param:0160")});
        let mine = prim(&mut stage, "/mine", "EssentialProperty", entry(&still));
        let theirs = prim(&mut stage, "/theirs", "EssentialProperty", entry(&other));

        assert!(needed(&stage, &ids));
        let out = run(&mut stage, "effect.renumber_params", json!({}));
        assert_eq!(out["effects"], json!([keyed, still]));
        let names = |path: &PrimPath| {
            let mut names = stage.prim(path).unwrap().attr_names();
            names.sort();
            names.retain(|n| *n != "match_name" && *n != "name");
            names.join(" ")
        };
        assert_eq!(
            names(&still),
            "param:0036 param:0107 param:1036 slider_range:1036"
        );
        assert_eq!(names(&keyed), "param:1036");
        let view = stage.prim(&keyed).unwrap();
        let moved = view.attr("param:1036").unwrap();
        assert_eq!(moved.keyframes.values().collect::<Vec<_>>(), [&key]);
        assert_eq!(moved.expression.as_ref(), Some(&expression));
        let value = |path, attr| stage.prim(path).unwrap().value(attr).cloned();
        assert_eq!(value(&still, "param:1036"), Some(Value::Bool(true)));
        assert_eq!(value(&other, "param:0160"), Some(Value::Bool(true)));
        for (entry, attr) in [(&mine, "param:1036"), (&theirs, "param:0160")] {
            assert_eq!(
                value(entry, "target_attr"),
                Some(Value::String(attr.into()))
            );
        }
        assert!(!needed(&stage, &ids));
        // Without the window: the same, and no step of the user's.
        assert!(stage.undo(&author).is_some());
        assert!(needed(&stage, &ids));
        let steps = stage.undo_label(&author).map(str::to_owned);
        renumber(&mut stage, &defs).unwrap();
        assert!(!needed(&stage, &ids));
        assert_eq!(stage.undo_label(&author).map(str::to_owned), steps);
    }
}
