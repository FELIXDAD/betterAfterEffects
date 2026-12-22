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
pub struct Changes {
    pub edits: Vec<serde_json::Value>,
    pub message: String,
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
        effect: &PrimPath,
        time: Time,
        mut controls: ParamControls,
        result: DialogResult,
    ) -> Result<Changes, String> {
        let id = |index: u32| {
            self.params
                .get(index.wrapping_sub(1) as usize)
                .filter(|p| p.index == index)
                .map(|p| p.disk_id.0)
                .ok_or("invalid effect parameter index")
        };
        let edit =
            |attr: &str, value: Value| json!({"path":effect,"attr":attr,"time":time,"value":value});
        let mut edits = Vec::new();
        for (index, value) in result.values {
            edits.push(edit(&param_attr(id(index)?), value));
        }
        if !result.controls.is_empty() {
            for (index, u) in result.controls {
                controls.insert(id(index)?, u);
            }
            let text = serde_json::to_string(&controls).map_err(|e| e.to_string())?;
            edits.push(edit(UI, Value::String(text)));
        }
        Ok(Changes {
            edits,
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
    let [w, h] = l
        .content
        .known_size()
        .unwrap_or([scene.width, scene.height]);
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
    params.mask_paths = &l.masks;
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
    let result = runner
        .dialog(
            fx.plugin.path.clone(),
            fx.plugin.effect,
            dialog,
            |at, scale| {
                if at.scale == 0 {
                    return None;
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
                let Some(frame) = renderer
                    .render_layer(&scene, &request, &mut frames, &dep, region)
                    .inspect_err(|err| tracing::warn!("plug-in dialog input: {err}"))
                    .ok()?
                else {
                    // Outside the layer's active span there are no input pixels.
                    return Some(([width, height], pixels));
                };
                let image = renderer
                    .read_rgba8(&frame, bae_render::OutputAlpha::Premultiplied)
                    .inspect_err(|err| tracing::warn!("plug-in dialog readback: {err}"))
                    .ok()?;
                // The graph clips to available pixels. AE expects the complete layer.
                for (y, row) in image
                    .data
                    .chunks_exact(image.bytes_per_row as usize)
                    .enumerate()
                {
                    let offset = ((frame.image.rect.y0 as usize + y) * width as usize
                        + frame.image.rect.x0 as usize)
                        * 4;
                    pixels
                        .get_mut(offset..offset + row.len())?
                        .copy_from_slice(row);
                }
                for p in pixels.as_chunks_mut::<4>().0 {
                    p.rotate_right(1);
                }
                Some(([width, height], pixels))
            },
        )
        .map_err(|e| e.to_string())?;
    fx.changes(&effect, l.time, previous, result)
}
