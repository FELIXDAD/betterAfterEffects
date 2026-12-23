//! Old projects whose AE plug-ins' parameters have another id today
//! ([`bae_motion::renumber`]): what they keep under the former one moves over
//! by itself, once the plug-in's definition is there. No step of the user's.

use std::sync::{Arc, Mutex};

use bae_app::Registry;
use bae_model::{Change, EffectDef, Stage};
use bae_motion::renumber::{FormerIds, needed};
use bae_ui::PanelContext;

pub(crate) struct Renumber {
    defs: Arc<Registry<EffectDef>>,
    seen: Mutex<Seen>,
}

/// What was looked at last.
#[derive(Default)]
struct Seen {
    /// The registry's generation `ids` are of.
    defs: Option<u64>,
    ids: FormerIds,
    revision: Option<u64>,
}

impl Renumber {
    pub(crate) fn new(defs: Arc<Registry<EffectDef>>) -> Self {
        Self {
            defs,
            seen: Mutex::default(),
        }
    }

    /// Whether the project has something to move. Looks through it when it is
    /// another one, when an effect with former ids came to be known, and when
    /// a change brought prims or a former id.
    fn needed(&self, stage: &Stage) -> bool {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let generation = self.defs.generation();
        if seen.defs != Some(generation) {
            seen.defs = Some(generation);
            let ids = FormerIds::of(&self.defs);
            if ids != seen.ids {
                (seen.ids, seen.revision) = (ids, None);
            }
        }
        // Without such a plug-in no project is ever looked at.
        let now = stage.revision();
        if seen.ids.is_empty() || seen.revision == Some(now) {
            return false;
        }
        let brings = |change: &Change| match change {
            Change::AttrChanged { attr, .. } => {
                seen.ids.has(attr) || matches!(attr.as_str(), "match_name" | "target_attr")
            }
            Change::PrimRemoved { .. } => false,
            _ => true,
        };
        let same = (seen.revision).is_some_and(|from| stage.holds_since(from, brings));
        if seen.revision.is_none() {
            // Starts the stage's change journal for the next looks.
            let _ = stage.changes_since(now);
        }
        seen.revision = Some(now);
        !same && needed(stage, &seen.ids)
    }
}

impl bae_ui::DialogHost for Renumber {
    fn is_open(&self, _: &bae_app::Resources) -> bool {
        false
    }

    fn ui(&self, _: &egui::Context, cx: &mut PanelContext<'_>) {
        if self.needed(cx.stage) {
            let params = serde_json::json!({ bae_model::BY_ITSELF: true });
            cx.invoke_with("effect.renumber_params", params);
        }
    }
}

#[cfg(test)]
mod tests {
    use bae_model::effect::{EffectParamDef, ParamFlags, ParamKind, param_attr};
    use bae_model::{AuthorId, BY_ITSELF, CommandRegistry, Value};
    use bae_ui::DialogHost;
    use serde_json::json;

    use super::*;

    /// Asked for once the plug-in's definition is there, and again for a
    /// preset that brings a former id; not on other edits, nor for a project
    /// without one.
    #[test]
    fn an_old_project_is_brought_up_to_date_once_the_plug_in_is_known() {
        let defs = Arc::new(Registry::<EffectDef>::new());
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::effect::register_effect_commands(&mut reg, defs.clone());
        let author = AuthorId::new("user:test").unwrap();
        let mut stage = Stage::new();
        let run = |stage: &mut Stage, id: &str, params| {
            reg.execute(stage, &author, id, params).unwrap();
        };
        let set = |stage: &mut Stage, attr: &str, value: Value| {
            run(
                stage,
                "attr.set",
                json!({"path": "/fx", "attr": attr, "value": value}),
            );
        };
        run(
            &mut stage,
            "prim.create",
            json!({"path": "/fx", "prim_type": "Effect"}),
        );
        set(
            &mut stage,
            "match_name",
            Value::String("VENDOR Twice".into()),
        );
        set(&mut stage, &param_attr(160), Value::Bool(true));

        let host = Renumber::new(defs.clone());
        let (resources, id) = (bae_app::Resources::new(), bae_ui::PanelId::new("test"));
        let ask = |stage: &Stage| {
            let mut requests = bae_ui::PanelRequests::default();
            let mut cx = PanelContext::new(&id, "test", stage, &author, &resources, &mut requests);
            host.ui(&egui::Context::default(), &mut cx);
            requests.invocations.pop()
        };
        assert!(ask(&stage).is_none(), "the plug-in is not known yet");
        let def = EffectDef {
            match_name: "VENDOR Twice".into(),
            name: "Twice".into(),
            category: String::new(),
            plugin: None,
            params: vec![EffectParamDef {
                id: 1036,
                name: "Enable".into(),
                match_name: None,
                kind: ParamKind::Checkbox,
                default: Some(Value::Bool(false)),
                flags: ParamFlags {
                    former_id: Some(160),
                    ..ParamFlags::default()
                },
            }],
            thread_safe: true,
            gpu: false,
        };
        defs.register(bae_app::Owner::plugin("test"), "twice".to_owned(), def)
            .unwrap();
        for again in [false, true] {
            if again {
                set(&mut stage, &param_attr(160), Value::Bool(false));
            }
            let mut asked = ask(&stage).expect("asked for");
            assert_eq!(asked.params[BY_ITSELF], true);
            assert!(bae_model::take_by_itself(&mut asked.params));
            run(&mut stage, &asked.id, asked.params);
            let value = stage
                .prim(&bae_model::PrimPath::new("/fx").unwrap())
                .unwrap();
            assert_eq!(value.value(&param_attr(1036)), Some(&Value::Bool(!again)));
            assert!(ask(&stage).is_none());
            set(&mut stage, &param_attr(1036), Value::Bool(true));
            assert!(ask(&stage).is_none());
        }
    }
}
