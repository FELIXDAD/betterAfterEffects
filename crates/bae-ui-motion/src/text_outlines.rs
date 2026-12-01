//! Layer ▸ Create ▸ Create Shapes from Text / Create Masks from Text and
//! Animation ▸ Animate Text ▸ Enable Per-character 3D: the selected text layers
//! at the current time go to `bae-motion`'s `text.create_shapes`,
//! `text.create_masks` and `text.per_character_3d`. Like AE, the new layers
//! are selected afterwards.

use bae_model::{LayerKind, PrimPath, Stage};
use bae_motion::query;
use bae_ui::{ActionHandler, Invocation, PanelContext};
use serde_json::json;

use crate::common;
use crate::menus::WORKSPACE;
use crate::session::Pending;

pub(crate) const CREATE_SHAPES: &str = "motion.layer.create_shapes_from_text";
pub(crate) const CREATE_MASKS: &str = "motion.layer.create_masks_from_text";
pub(crate) const PER_CHAR_3D: &str = "motion.anim.enable_per_character_3d";

/// Chinese of the command titles (undo steps; AE 26 zh_CN).
pub(crate) const ZH: &[(&str, &str)] = &[
    // $$$/AE/BEE/LStr/0727
    ("Create Outlines", "创建轮廓"),
    // $$$/AE/TextCmd/TogglePerChar3D
    ("Toggle Per-character 3D", "切换逐字 3D 化"),
    // $$$/AE/BEE/LStr/0713
    (
        "Unable to create outlines from the selected characters.",
        "无法从选定字符创建轮廓。",
    ),
];

/// The selected layers that are unlocked text layers.
pub(crate) fn selected_texts(stage: &Stage, layers: &[PrimPath]) -> Vec<PrimPath> {
    layers
        .iter()
        .filter(|l| {
            query::layer_kind(stage, l).as_deref() == Some("text") && !query::is_locked(stage, l)
        })
        .cloned()
        .collect()
}

pub(crate) struct Actions;

impl ActionHandler for Actions {
    fn actions(&self) -> Vec<String> {
        [CREATE_SHAPES, CREATE_MASKS, PER_CHAR_3D]
            .map(str::to_owned)
            .to_vec()
    }

    fn workspace(&self) -> Option<&str> {
        Some(WORKSPACE)
    }

    fn handle(&self, inv: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        let id = inv.id.as_str();
        if ![CREATE_SHAPES, CREATE_MASKS, PER_CHAR_3D].contains(&id) {
            return false;
        }
        let session = common::session(cx.resources);
        let Some(info) = common::active_comp(cx.stage, &session) else {
            return true;
        };
        let (now, layers) = {
            let s = session.lock();
            (s.time(&info.path), s.selected_layers.clone())
        };
        let texts = selected_texts(cx.stage, &layers);
        if texts.is_empty() {
            return true;
        }
        if id == PER_CHAR_3D {
            cx.invoke_with("text.per_character_3d", json!({ "layers": texts }));
            return true;
        }
        let (command, kind) = if id == CREATE_SHAPES {
            ("text.create_shapes", LayerKind::Shape)
        } else {
            ("text.create_masks", LayerKind::Solid)
        };
        let label = crate::prefs::layer_label(&crate::prefs::current(cx.resources), kind);
        cx.invoke_with(
            command,
            json!({"layers": texts, "time": now, "label": label}),
        );
        session.lock().expect(Pending::NewLayers {
            comp: info.path.clone(),
            before: query::comp_layers(cx.stage, &info.path),
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_app::Resources;
    use bae_model::{AuthorId, CommandRegistry};
    use bae_ui::{PanelId, PanelRequests};

    use crate::session::SharedSession;

    /// The menu item converts the selected text layer at the current time and
    /// selects the new shape layer (AE deselects the text layer).
    #[test]
    fn create_shapes_from_text_selects_the_new_layer() {
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let mut stage = Stage::new();
        let author = AuthorId::new("user:test").unwrap();
        let run = |stage: &mut Stage, id: &str, params| {
            reg.execute(stage, &author, id, params)
                .map(|o| o.output)
                .map_err(|e| e.to_string())
        };
        let path = |v: &serde_json::Value| PrimPath::new(v["path"].as_str().unwrap()).unwrap();
        let comp = path(
            &run(
                &mut stage,
                "comp.create",
                json!({"width": 640, "height": 360, "fps": 30}),
            )
            .unwrap(),
        );
        let text = path(
            &run(
                &mut stage,
                "text.create",
                json!({"comp": comp, "text": "Hi", "position": [100.0, 200.0], "font": "ArialMT", "font_size": 80.0}),
            )
            .unwrap(),
        );
        let mut resources = Resources::new();
        resources.insert(SharedSession::default());
        let session = resources.get::<SharedSession>().unwrap().clone();
        {
            let mut s = session.lock();
            s.open_comp(&comp);
            s.selected_layers = vec![text.clone()];
        }
        let mut requests = PanelRequests::default();
        let id = PanelId::new("timeline");
        let author = AuthorId::new("user:test").unwrap();
        let mut cx = PanelContext::new(&id, "Timeline", &stage, &author, &resources, &mut requests);
        assert!(Actions.handle(&Invocation::new(CREATE_SHAPES), &mut cx));
        assert_eq!(requests.invocations.len(), 1);
        let inv = &requests.invocations[0];
        assert_eq!(inv.id, "text.create_shapes");
        if run(&mut stage, &inv.id, inv.params.clone()).is_err() {
            return; // no font on this machine: nothing to outline
        }
        session.lock().sync(&stage);
        let layers = query::comp_layers(&stage, &comp);
        assert_eq!(layers.len(), 2);
        assert_eq!(session.lock().selected_layers, vec![layers[0].clone()]);
        assert_eq!(
            query::layer_kind(&stage, &layers[0]).as_deref(),
            Some("shape")
        );
    }
}
