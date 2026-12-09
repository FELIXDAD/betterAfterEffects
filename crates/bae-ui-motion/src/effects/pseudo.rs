//! Pseudo effects (AE's controls defined in XML, `Pseudo/…`, Dropdown Menu
//! Controls among them): a project or preset brings each one's definition on
//! its instances ([`DEFINITION_ATTR`]). They are registered with the app's
//! effect definitions as they appear, so the Effect Controls, the Timeline
//! and expressions (`effect("Dropdown Menu Control")("Menu")`) know them like
//! any effect. They draw nothing, as in AE.

use std::sync::{Arc, Mutex};

use bae_app::{Owner, Registry};
use bae_model::effect::{DEFINITION_ATTR, is_pseudo};
use bae_model::{Change, EffectDef, PrimPath, PrimType, Stage, Value};
use bae_render::effect::registry_id;
use bae_ui::PanelContext;

/// The owner of the definitions registered here.
const OWNER: &str = "project-pseudo-effects";

/// Registers the definitions pseudo effects carry (see the module docs).
pub(crate) struct PseudoDefs {
    defs: Arc<Registry<EffectDef>>,
    /// The stage revision looked at last.
    seen: Mutex<Option<u64>>,
}

impl PseudoDefs {
    pub(crate) fn new(defs: Arc<Registry<EffectDef>>) -> Self {
        Self {
            defs,
            seen: Mutex::new(None),
        }
    }

    /// Registers the definitions of the pseudo effects that appeared since
    /// the last look: the changed prims only, the whole project when the
    /// stage cannot say what changed (a project opened).
    pub(crate) fn sync(&self, stage: &Stage) {
        let revision = stage.revision();
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if *seen == Some(revision) {
            return;
        }
        let changed = seen.and_then(|from| {
            let mut paths = Vec::new();
            for event in stage.changes_since(from)? {
                for change in &event.changes {
                    match change {
                        Change::PrimCreated { path } | Change::PrimChanged { path } => {
                            paths.push(path.clone());
                        }
                        Change::AttrChanged { path, attr, .. }
                            if attr == DEFINITION_ATTR || attr == "match_name" =>
                        {
                            paths.push(path.clone());
                        }
                        Change::Resynced { path } | Change::PrimMoved { to: path, .. } => {
                            subtree(stage, path, &mut paths);
                        }
                        Change::PrimRemoved { .. } | Change::AttrChanged { .. } => {}
                    }
                }
            }
            Some(paths)
        });
        let paths = changed.unwrap_or_else(|| {
            // Starts the stage's change journal for the next looks.
            let _ = stage.changes_since(revision);
            stage.traverse()
        });
        *seen = Some(revision);
        drop(seen);
        for path in &paths {
            self.register(stage, path);
        }
    }

    /// Registers the definition the effect at `path` carries, unless its
    /// effect is known already.
    fn register(&self, stage: &Stage, path: &PrimPath) {
        let Some(prim) = stage.prim(path) else {
            return;
        };
        if !prim.is_a(&PrimType::EFFECT) {
            return;
        }
        let Some(match_name) = prim.value("match_name").and_then(Value::as_str) else {
            return;
        };
        if !is_pseudo(match_name) {
            return;
        }
        let id = registry_id(match_name);
        if self.defs.contains(&id) {
            return;
        }
        let Some(def) = prim
            .value(DEFINITION_ATTR)
            .and_then(Value::as_str)
            .and_then(|json| serde_json::from_str::<EffectDef>(json).ok())
            .filter(|def| def.match_name == match_name)
        else {
            return;
        };
        let _ = self
            .defs
            .register(Owner::module(OWNER), id.into_owned(), def);
    }
}

/// `path` and every prim under it.
fn subtree(stage: &Stage, path: &PrimPath, out: &mut Vec<PrimPath>) {
    let mut stack = vec![path.clone()];
    while let Some(p) = stack.pop() {
        stack.extend(stage.children(&p));
        out.push(p);
    }
}

impl bae_ui::DialogHost for PseudoDefs {
    fn is_open(&self, _: &bae_app::Resources) -> bool {
        false
    }

    fn ui(&self, _: &egui::Context, cx: &mut PanelContext<'_>) {
        self.sync(cx.stage);
    }
}

#[cfg(test)]
mod tests {
    use bae_model::effect::{EffectParamDef, ParamKind};
    use bae_model::{AuthorId, CommandRegistry};
    use serde_json::json;

    use super::*;

    fn dropdown(match_name: &str) -> EffectDef {
        EffectDef {
            match_name: match_name.into(),
            name: "Dropdown Menu Control".into(),
            category: String::new(),
            plugin: None,
            params: vec![EffectParamDef {
                id: 1,
                name: "Menu".into(),
                match_name: None,
                kind: ParamKind::Popup {
                    options: vec!["Item 1".into(), "Item 2".into()],
                },
                default: Some(Value::Int(1)),
                flags: Default::default(),
            }],
            thread_safe: true,
            gpu: false,
        }
    }

    /// An effect prim carrying `def` (as a project or preset brings it).
    fn add(stage: &mut Stage, reg: &CommandRegistry, name: &str, def: &EffectDef) {
        let author = AuthorId::new("user:test").unwrap();
        let path = format!("/{name}");
        reg.execute(
            stage,
            &author,
            "prim.create",
            json!({"path": path, "prim_type": "Effect"}),
        )
        .unwrap();
        for (attr, value) in [
            ("match_name", def.match_name.clone()),
            (DEFINITION_ATTR, serde_json::to_string(def).unwrap()),
        ] {
            reg.execute(
                stage,
                &author,
                "attr.set",
                json!({"path": path, "attr": attr, "value": Value::String(value)}),
            )
            .unwrap();
        }
    }

    #[test]
    fn carried_definitions_register_as_they_appear() {
        let reg = CommandRegistry::with_builtins();
        let mut stage = Stage::new();
        let defs = Arc::new(Registry::<EffectDef>::new());
        let pseudo = PseudoDefs::new(defs.clone());
        // A project opened with one: found by the first look.
        add(&mut stage, &reg, "a", &dropdown("Pseudo/a"));
        pseudo.sync(&stage);
        assert_eq!(defs.get("Pseudo/a").unwrap().params.len(), 1);
        // One added later: found among the changes.
        add(&mut stage, &reg, "b", &dropdown("Pseudo/b"));
        pseudo.sync(&stage);
        assert!(defs.contains("Pseudo/b"));
        // AE's own effects are never defined by a project.
        add(&mut stage, &reg, "c", &dropdown("ADBE Gaussian Blur 2"));
        pseudo.sync(&stage);
        assert!(!defs.contains("ADBE Gaussian Blur 2"));
    }
}
