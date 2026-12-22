//! Effect Controls and the runner share the render evaluator's layer clock,
//! values and parameter order. The project stores only stable disk ids.

use super::*;
use bae_aex_host::ipc::{Dialog, DialogResult};
pub use bae_aex_host::ipc::{DialogAction, ParamControls};
use bae_model::{PrimType, Stage, effect::param_attr};
use bae_render::{AnimEvaluator, CompEvaluator, graph::CompFrames};
use serde_json::json;

pub const ACTION: &str = "motion.effect.aex_dialog";
use bae_model::effect::AEX_CONTROLS_ATTR as UI;

/// UI actions carry a button's disk id, not its transient parameter index.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
pub struct Request {
    pub effect: PrimPath,
    pub time: Time,
    pub action: DialogAction,
}

#[derive(Debug)]
struct Parameter {
    attr: String,
    name: String,
    before: Option<bae_model::AttrSpec>,
    value: Value,
}

/// Only values the plug-in edited carry a snapshot for conflict detection.
#[derive(Debug)]
pub struct Changes {
    effect: PrimPath,
    layer: PrimPath,
    time: Time,
    parameters: Vec<Parameter>,
    controls: ParamControls,
    message: String,
}

pub struct Writeback {
    pub edits: Vec<serde_json::Value>,
    pub conflict: Option<String>,
    pub message: String,
}

impl Changes {
    /// Merge onto the live instance, preserving other parameters and UI edits.
    /// None means the effect or its layer disappeared while the editor was open.
    pub fn prepare(self, stage: &Stage) -> Option<Writeback> {
        let mut write = Writeback {
            edits: Vec::new(),
            conflict: None,
            message: self.message,
        };
        if self.parameters.is_empty() && self.controls.is_empty() {
            return Some(write);
        }
        let current = stage.prim(&self.effect)?;
        if !current.is_a(&PrimType::EFFECT) || !stage.prim(&self.layer)?.is_a(&PrimType::LAYER) {
            return None;
        }
        let edit = |attr: &str, value: Value| json!({"path":self.effect,"attr":attr,"time":self.time,"value":value});
        for p in self.parameters {
            if write.conflict.is_none() && current.attr(&p.attr) != p.before.as_ref() {
                write.conflict = Some(p.name);
            }
            write.edits.push(edit(&p.attr, p.value));
        }
        if !self.controls.is_empty() {
            let mut merged = controls(stage, &self.effect);
            merged.extend(self.controls);
            let text = serde_json::to_string(&merged).expect("control ids are integers");
            write.edits.push(edit(UI, Value::String(text)));
        }
        Some(write)
    }
}

/// A registered AE plug-in, excluding built-in effects with the same name.
pub fn registered(def: &EffectDef) -> Option<Arc<AexEffect>> {
    if def.plugin.as_ref()?.id != crate::catalog::OWNER {
        return None;
    }
    find(&def.match_name)
}

fn find(name: &str) -> Option<Arc<AexEffect>> {
    PLUGINS
        .lock()
        .iter()
        .rev()
        .filter_map(std::sync::Weak::upgrade)
        .find(|e| e.def.match_name == name)
}

pub fn controls(stage: &Stage, effect: &PrimPath) -> ParamControls {
    stage
        .prim(effect)
        .and_then(|p| {
            p.value(UI)
                .and_then(|v| serde_json::from_str(v.as_str()?).ok())
        })
        .unwrap_or_default()
}

impl AexEffect {
    /// None if the effect has no options dialog, empty for the host's label.
    pub fn options(&self) -> Option<&str> {
        self.caps
            .has_dialog
            .then(|| self.options_button.as_deref().unwrap_or_default())
    }

    /// NO_DATA also occupies a row but has no button selector.
    pub fn button(&self, id: u32) -> Option<&str> {
        match &self.params.iter().find(|p| p.disk_id.0 == id)?.kind {
            ParamKind::Button { label } => Some(label),
            _ => None,
        }
    }

    fn changes(
        &self,
        stage: &Stage,
        effect: PrimPath,
        layer: PrimPath,
        time: Time,
        previous: &ParamControls,
        result: DialogResult,
    ) -> Result<Changes, String> {
        let descriptor = |index: u32| {
            self.params
                .get(index.wrapping_sub(1) as usize)
                .filter(|p| p.index == index)
                .ok_or("invalid effect parameter index")
        };
        let source = stage.prim(&effect).ok_or("missing effect")?;
        let mut parameters = Vec::new();
        for (index, value) in result.values {
            let p = descriptor(index)?;
            let attr = param_attr(p.disk_id.0);
            let name = previous
                .get(&p.disk_id.0)
                .map_or(p.name.as_str(), |u| u.name.as_str());
            parameters.push(Parameter {
                before: source.attr(&attr).cloned(),
                name: if name.is_empty() {
                    attr.clone()
                } else {
                    name.to_owned()
                },
                attr,
                value,
            });
        }
        let mut controls = ParamControls::new();
        for (index, u) in result.controls {
            controls.insert(descriptor(index)?.disk_id.0, u);
        }
        Ok(Changes {
            effect,
            layer,
            time,
            parameters,
            controls,
            message: result.message,
        })
    }
}

/// Called off the event loop on the document snapshot taken at the click.
/// A dialog never borrows a render runner, its lock, or its watchdog.
pub fn run(
    stage: &Stage,
    request: Request,
    owner: usize,
    foreground: impl FnOnce(u32),
    make_renderer: impl FnOnce() -> bae_render::Renderer,
    base: Option<std::path::PathBuf>,
) -> Result<Changes, String> {
    let Request {
        effect,
        time,
        mut action,
    } = request;
    let ancestor = |kind: &PrimType| {
        effect
            .ancestors()
            .find(|p| stage.prim(p).is_some_and(|v| v.is_a(kind)))
    };
    let comp = ancestor(&PrimType::COMP).ok_or("missing composition")?;
    let layer = ancestor(&PrimType::LAYER).ok_or("missing effect layer")?;
    let mut eval = AnimEvaluator::new(base);
    let scene = eval
        .evaluate(stage, &comp, time)
        .map_err(|e| e.to_string())?;
    let index = scene
        .layers
        .iter()
        .position(|l| l.path == layer)
        .ok_or("missing layer")?;
    let l = &scene.layers[index];
    let instance = l
        .effects
        .iter()
        .find(|e| e.path == effect)
        .ok_or("missing effect")?;
    let fx = find(&instance.effect).ok_or("missing plug-in")?;
    if let DialogAction::Button(id) = action {
        let p = fx
            .params
            .iter()
            .find(|p| {
                p.disk_id.0 == id && p.flags.supervise && matches!(p.kind, ParamKind::Button { .. })
            })
            .ok_or("unavailable button")?;
        action = DialogAction::Button(p.index);
    }
    let mut frames = bae_render::eval::EvaluatorFrames {
        stage,
        evaluator: &mut eval,
    };
    let layers = bae_render::graph::scene_layers(&scene, Some(&frames), true);
    let facts = frames.comp_facts(&comp);
    let keys = frames.parameter_keys(&effect, &[]);
    // BeforeEffect already places text and shapes in the composition. Use
    // that same space for the host bounds, point defaults and every checkout.
    let comp_size = [scene.width, scene.height];
    let [w, h] = if bae_render::graph::comp_space_effects(l) {
        comp_size
    } else {
        l.content.known_size().unwrap_or(comp_size)
    };
    let mut masks = l.masks.clone();
    bae_render::graph::place_effect_masks(&scene, l, &mut masks);
    let mut params = EffectParams::new(instance);
    params.time = l.time;
    params.comp_time = time;
    params.layer_in = l.in_point;
    params.layer_out = l.out_point;
    params.layer_time_scale = l.time_scale;
    params.layer_kind = layers[index].kind;
    params.layer_adjustment = l.adjustment;
    params.layer_3d = layers[index].three_d;
    params.layer_bounds = IRect::from_size(w, h);
    params.frame_rate = scene.frame_rate;
    params.comp_background = scene.background;
    params.comp_layers = &layers;
    params.comp = facts.as_ref();
    params.mask_paths = &masks;
    params.parameter_keys = &keys;
    params.document = stage.revision();
    let mut layer = AexEffect::layer(&params);
    layer.to_world = Some(layers[index].world.to_cols_array_2d());
    let previous = controls(stage, &effect);
    let dialog = Dialog {
        action,
        owner,
        layer,
        at: AexEffect::at(&params),
        comp: AexEffect::comp(&params, true),
        context: fx.context(&params),
        values: fx.values(&params, 1.0),
        controls: fx
            .params
            .iter()
            .filter_map(|p| Some((p.index, previous.get(&p.disk_id.0)?.clone())))
            .collect(),
    };
    let mut runner = Runner::start(&fx.plugin.runner_exe).map_err(|e| e.to_string())?;
    foreground(runner.pid());
    let mut renderer = std::cell::LazyCell::new(make_renderer);
    let mut preview_error = None;
    let mut unavailable = |reason: String| {
        tracing::warn!("plug-in dialog input: {reason}");
        preview_error.get_or_insert(reason);
        None
    };
    let result = runner
        .dialog(
            fx.plugin.path.clone(),
            fx.plugin.effect,
            dialog,
            |at, scale| {
                if at.scale == 0 {
                    return unavailable("invalid preview time scale".into());
                }
                let renderer = std::cell::LazyCell::force_mut(&mut renderer);
                let dep = bae_render::effect::LayerDependency::before_effect(
                    l.path.clone(),
                    Time::from_seconds(at.seconds()),
                    effect.clone(),
                );
                let scale = scale.max(1);
                let width = w.div_ceil(scale);
                let height = h.div_ceil(scale);
                let region = IRect::from_size(width, height);
                let request = bae_render::RenderRequest {
                    resolution: bae_render::Resolution::Custom(scale),
                    ..Default::default()
                };
                let mut pixels = vec![0; width as usize * height as usize * 4];
                let frame = match renderer.render_layer(&scene, &request, &mut frames, &dep, region)
                {
                    Ok(frame) => frame,
                    Err(err) => return unavailable(err.to_string()),
                };
                let Some(frame) = frame else {
                    // Outside the layer's active span there are no input pixels.
                    return Some(([width, height], pixels));
                };
                let image =
                    match renderer.read_rgba8(&frame, bae_render::OutputAlpha::Premultiplied) {
                        Ok(image) => image,
                        Err(err) => return unavailable(err.to_string()),
                    };
                // The graph clips to available pixels. Return the full input canvas.
                for (y, row) in image
                    .data
                    .chunks_exact(image.bytes_per_row as usize)
                    .enumerate()
                {
                    let offset = ((frame.image.rect.y0 as usize + y) * width as usize
                        + frame.image.rect.x0 as usize)
                        * 4;
                    let Some(dest) = pixels.get_mut(offset..offset + row.len()) else {
                        return unavailable("preview pixels outside the layer".into());
                    };
                    dest.copy_from_slice(row);
                }
                for p in pixels.as_chunks_mut::<4>().0 {
                    p.rotate_right(1);
                }
                Some(([width, height], pixels))
            },
        )
        .map_err(|e| e.to_string())?;
    let result = check_preview(result, preview_error)?;
    fx.changes(stage, effect, l.path.clone(), l.time, &previous, result)
}

// Editors can keep working after a failed checkout. Preserve their answers,
// but explain a silent return when we know the input could not be supplied.
fn check_preview(result: DialogResult, error: Option<String>) -> Result<DialogResult, String> {
    if let Some(error) = error
        && result.values.is_empty()
        && result.controls.is_empty()
        && result.message.is_empty()
    {
        return Err(error);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{AuthorId, CommandRegistry};

    #[test]
    fn empty_reply_reports_failed_input_but_cancel_is_not_an_error() {
        let error = check_preview(DialogResult::default(), Some("readback failed".into()));
        assert_eq!(error.unwrap_err(), "readback failed");
        assert!(check_preview(DialogResult::default(), None).is_ok());
    }

    #[test]
    fn failed_checkout_does_not_discard_edits_or_a_plugin_message() {
        for reply in [
            DialogResult {
                values: vec![(1, Value::Float(5.))],
                ..Default::default()
            },
            DialogResult {
                message: "Editor unavailable".into(),
                ..Default::default()
            },
        ] {
            let kept = check_preview(reply, Some("readback failed".into())).unwrap();
            assert!(!kept.values.is_empty() || !kept.message.is_empty());
        }
    }

    fn opened() -> (Stage, CommandRegistry, AuthorId, Changes) {
        let mut stage = Stage::new();
        let mut commands = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut commands);
        let user = AuthorId::new("user:editor").unwrap();
        for (path, ty) in [
            ("/a", "Layer"),
            ("/b", "Layer"),
            ("/a/effects", "Folder"),
            ("/a/effects/glow", "Effect"),
        ] {
            commands
                .execute(
                    &mut stage,
                    &user,
                    "prim.create",
                    json!({"path":path,"prim_type":ty}),
                )
                .unwrap();
        }
        let effect = PrimPath::new("/a/effects/glow").unwrap();
        let attr = param_attr(12);
        commands
            .execute(
                &mut stage,
                &user,
                "attr.set",
                json!({"path":effect,"attr":attr,"value":Value::Float(1.)}),
            )
            .unwrap();
        let before = stage.prim(&effect).unwrap().attr(&attr).cloned();
        let changes = Changes {
            effect,
            layer: PrimPath::new("/a").unwrap(),
            time: Time::ZERO,
            parameters: vec![Parameter {
                attr,
                name: "Radius".into(),
                before,
                value: Value::Float(5.),
            }],
            controls: ParamControls::new(),
            message: String::new(),
        };
        (stage, commands, user, changes)
    }

    #[test]
    fn other_layer_and_other_parameters_survive_dialog_and_undo() {
        let (mut stage, commands, user, changes) = opened();
        let other = AuthorId::new("user:other").unwrap();
        let b = PrimPath::new("/b").unwrap();
        let effect = changes.effect.clone();
        commands
            .execute(
                &mut stage,
                &other,
                "attr.set",
                json!({"path":b,"attr":"name","value":Value::String("New".into())}),
            )
            .unwrap();
        commands
            .execute(
                &mut stage,
                &other,
                "attr.set",
                json!({"path":effect,"attr":param_attr(13),"value":Value::Float(7.)}),
            )
            .unwrap();
        let write = changes.prepare(&stage).unwrap();
        assert!(write.conflict.is_none());
        commands
            .execute(
                &mut stage,
                &user,
                "attr.set_many",
                json!({"edits":write.edits}),
            )
            .unwrap();
        assert_eq!(
            stage.prim(&effect).unwrap().value(&param_attr(12)),
            Some(&Value::Float(5.))
        );
        stage.undo(&user).unwrap();
        let current = stage.prim(&effect).unwrap();
        assert_eq!(current.value(&param_attr(12)), Some(&Value::Float(1.)));
        assert_eq!(current.value(&param_attr(13)), Some(&Value::Float(7.)));
        assert_eq!(
            stage.prim(&b).unwrap().value("name").unwrap().as_str(),
            Some("New")
        );
    }

    #[test]
    fn same_parameter_warns_and_undo_restores_the_concurrent_value() {
        let (mut stage, commands, user, changes) = opened();
        let other = AuthorId::new("user:other").unwrap();
        let effect = changes.effect.clone();
        let attr = param_attr(12);
        commands
            .execute(
                &mut stage,
                &other,
                "attr.set",
                json!({"path":effect,"attr":attr,"value":Value::Float(2.)}),
            )
            .unwrap();
        let write = changes.prepare(&stage).unwrap();
        assert_eq!(write.conflict.as_deref(), Some("Radius"));
        commands
            .execute(
                &mut stage,
                &user,
                "attr.set_many",
                json!({"edits":write.edits}),
            )
            .unwrap();
        assert_eq!(
            stage.prim(&effect).unwrap().value(&attr),
            Some(&Value::Float(5.))
        );
        stage.undo(&user).unwrap();
        assert_eq!(
            stage.prim(&effect).unwrap().value(&attr),
            Some(&Value::Float(2.))
        );
    }

    #[test]
    fn deleted_effect_or_layer_signals_missing_target() {
        for deleted in ["/a/effects/glow", "/a"] {
            let (mut stage, commands, user, changes) = opened();
            commands
                .execute(&mut stage, &user, "prim.delete", json!({"path":deleted}))
                .unwrap();
            assert!(changes.prepare(&stage).is_none());
        }
    }

    #[test]
    fn layer_locked_while_open_uses_the_command_error() {
        let (mut stage, commands, user, changes) = opened();
        let effect = changes.effect.clone();
        commands
            .execute(
                &mut stage,
                &user,
                "attr.set",
                json!({"path":"/a","attr":"locked","value":Value::Bool(true)}),
            )
            .unwrap();
        let write = changes.prepare(&stage).unwrap();
        let rev = stage.revision();
        assert!(
            commands
                .execute(
                    &mut stage,
                    &user,
                    "attr.set_many",
                    json!({"edits":write.edits})
                )
                .is_err()
        );
        assert_eq!(stage.revision(), rev);
        assert_eq!(
            stage.prim(&effect).unwrap().value(&param_attr(12)),
            Some(&Value::Float(1.))
        );
    }
}
