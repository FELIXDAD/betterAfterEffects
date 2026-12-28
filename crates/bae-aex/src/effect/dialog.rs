//! Effect Controls and the runner share the render evaluator's layer clock,
//! values and parameter order. The project stores only stable disk ids.

use super::*;
use bae_aex_host::ipc::{Dialog, DialogResult, KeptData};
pub use bae_aex_host::ipc::{DialogAction, ParamControls, ParamUi};
use bae_aex_host::ui::UiAnswer;
use bae_model::{PrimType, Stage, effect::param_attr};
use bae_render::{AnimEvaluator, graph::CompFrames};
use serde_json::json;
use std::sync::atomic::Ordering;

pub const ACTION: &str = "motion.effect.aex_dialog";
use bae_model::effect::{AEX_CONTROLS_ATTR as UI, STATE_ATTR};

/// What an effect is on.
const HOLDERS: [&PrimType; 2] = [&PrimType::LAYER, &PrimType::CLIP];

/// UI actions carry a button's disk id, not its transient parameter index.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
pub struct Request {
    pub effect: PrimPath,
    pub time: Time,
    pub action: DialogAction,
    /// The undo step of what the plug-in changes ([`DialogAction::Event`]: one
    /// from the click until the button is up).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<bae_model::UndoGroup>,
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
    /// The plug-in answered a change of the user's ([`DialogAction::is_quiet`]):
    /// what the user changed since stays.
    quiet: bool,
    /// The control `DialogAction::Event` was about: its parameter's disk id and
    /// its panel.
    ui: Option<((u32, u64), UiAnswer)>,
}

pub struct Writeback {
    pub edits: Vec<serde_json::Value>,
    pub conflict: Option<String>,
    pub message: String,
}

impl Changes {
    /// The effect, and what became of its own control ([`super::drawn`]).
    pub fn take_ui(&mut self) -> Option<(PrimPath, u32, u64, UiAnswer)> {
        let ((param, panel), answer) = self.ui.take()?;
        Some((self.effect.clone(), param, panel, answer))
    }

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
        let layer = stage.prim(&self.layer)?;
        if !current.is_a(&PrimType::EFFECT) || !HOLDERS.iter().any(|kind| layer.is_a(kind)) {
            return None;
        }
        let edit = |attr: &str, value: Value| json!({"path":self.effect,"attr":attr,"time":self.time,"value":value});
        for p in self.parameters {
            if self.quiet && current.attr(&p.attr) != p.before.as_ref() {
                continue;
            }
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

/// The plug-ins' effects as they are registered now.
pub(crate) fn all() -> Vec<Arc<AexEffect>> {
    let plugins = PLUGINS.lock();
    let mut all: Vec<Arc<AexEffect>> = Vec::new();
    for effect in plugins.iter().rev().filter_map(std::sync::Weak::upgrade) {
        if all
            .iter()
            .all(|e| e.def.match_name != effect.def.match_name)
        {
            all.push(effect);
        }
    }
    all
}

pub(crate) fn find(name: &str) -> Option<Arc<AexEffect>> {
    let name = bae_model::effect::registered_name(name);
    PLUGINS
        .lock()
        .iter()
        .rev()
        .filter_map(std::sync::Weak::upgrade)
        .find(|e| e.def.match_name == name && !e.gave_up.load(Ordering::Relaxed))
}

fn plugin_of(stage: &Stage, effect: &PrimPath) -> Option<Arc<AexEffect>> {
    let prim = stage.prim(effect)?;
    if !prim.is_a(&PrimType::EFFECT) {
        return None;
    }
    find(prim.value("match_name")?.as_str()?)
}

/// Whether an AE plug-in renders effect `name` now, not BAE.
pub fn renders(name: &str) -> bool {
    find(name).is_some()
}

/// Whether there are AE plug-ins at all.
pub fn any() -> bool {
    PLUGINS.lock().iter().any(|p| p.strong_count() > 0)
}

/// What the plug-in of `effect` is asked after the user changed its `attr`, if
/// it wants to know: it may change other parameters (a preset menu), or show
/// others. With the parameter's disk id, as [`Request`] has it.
fn asked_after(stage: &Stage, effect: &PrimPath, attr: &str) -> Option<DialogAction> {
    let id = bae_model::effect::param_id(attr)?;
    let fx = plugin_of(stage, effect)?;
    let param = fx.params.iter().find(|p| p.disk_id.0 == id)?;
    if param.flags.supervise && !matches!(param.kind, ParamKind::Button { .. }) {
        Some(DialogAction::Changed(id))
    } else {
        fx.caps
            .send_update_params_ui
            .then_some(DialogAction::Update)
    }
}

/// What the plug-in of `effect` changes besides after a script gave its parameter
/// `attr` a value at `time`, as edits of `attr.set_many`: nothing when it does not
/// watch that parameter. Waits for the plug-in. (Which controls it shows it is asked
/// once the script is over.)
pub fn answer_script(
    stage: &Stage,
    effect: &PrimPath,
    attr: &str,
    time: Time,
    base: impl FnOnce() -> Option<std::path::PathBuf>,
) -> Result<Vec<serde_json::Value>, String> {
    let Some(action @ DialogAction::Changed(_)) = asked_after(stage, effect, attr) else {
        return Ok(Vec::new());
    };
    let request = Request {
        effect: effect.clone(),
        time,
        action,
        step: None,
    };
    let no_window = || unreachable!("a quiet question draws nothing");
    let changes = run(stage, request, 0, |_| {}, no_window, base())?;
    Ok(changes.prepare(stage).map_or_else(Vec::new, |w| w.edits))
}

/// Whether the plug-in of `effect` says which of its controls to show.
fn shows_controls(stage: &Stage, effect: &PrimPath) -> bool {
    plugin_of(stage, effect).is_some_and(|fx| fx.caps.send_update_params_ui)
}

/// [`shows_controls`], and it was not asked yet.
pub fn controls_unasked(stage: &Stage, effect: &PrimPath) -> bool {
    stage.prim(effect).is_some_and(|p| p.attr(UI).is_none()) && shows_controls(stage, effect)
}

/// The revision before a command [`questions`] looks at.
pub fn before(stage: &Stage) -> u64 {
    // A stage keeps its changes from the first time somebody asks for them.
    let revision = stage.revision();
    let _ = stage.changes_since(revision);
    revision
}

/// What AE plug-ins are asked about the changes since revision `before`; `edit`:
/// the user changed values, so a plug-in that wants to know a parameter
/// changed may change others.
pub fn questions(stage: &Stage, before: u64, edit: bool) -> Vec<(PrimPath, DialogAction)> {
    let changes = || {
        let events = stage.changes_since(before).into_iter().flatten();
        events.flat_map(|event| &event.changes)
    };
    let mut ask: Vec<(PrimPath, DialogAction)> = Vec::new();
    for change in changes() {
        // (An edit of somebody else's effect makes it once more, in the
        // sublayer of the user: it is not new.)
        if let bae_model::Change::PrimCreated { path } = change
            && !edit
            && controls_unasked(stage, path)
        {
            ask.push((path.clone(), DialogAction::Update));
        }
    }
    let created = ask.len();
    for change in changes() {
        let bae_model::Change::AttrChanged { path, attr, .. } = change else {
            continue;
        };
        if ask[..created].iter().any(|(new, _)| new == path) {
            continue;
        }
        let Some(mut action) = asked_after(stage, path, attr) else {
            continue;
        };
        if !edit {
            if !shows_controls(stage, path) {
                continue;
            }
            action = DialogAction::Update;
        }
        if ask.contains(&(path.clone(), action)) {
            continue;
        }
        // The answer to a changed parameter says which controls to show too.
        let update = (path.clone(), DialogAction::Update);
        if action == DialogAction::Update {
            if ask[created..].iter().any(|(effect, _)| effect == path) {
                continue;
            }
        } else if let Some(i) = ask.iter().position(|a| *a == update) {
            ask.remove(i);
        }
        ask.push((path.clone(), action));
    }
    ask
}

/// How long a runner for quiet questions stays after the last one.
const QUIET_FOR: std::time::Duration = std::time::Duration::from_secs(120);

/// A runner that answers quiet questions, its plug-in loaded.
struct QuietRunner {
    plugin: std::path::PathBuf,
    runner: Arc<Mutex<Option<Runner>>>,
    asked: Instant,
}

static QUIET: Mutex<Vec<QuietRunner>> = Mutex::new(Vec::new());

/// Asks `plugin` a quiet question in a runner of its own: not the one that
/// renders, which may be busy with a frame.
fn ask_quietly(
    plugin: &Plugin,
    dialog: Dialog,
    foreground: impl FnOnce(u32),
) -> Result<DialogResult, RunnerError> {
    use std::sync::atomic::Ordering;
    if plugin.excess.controls.load(Ordering::Relaxed) {
        let why = "it took too much memory when it was asked about its controls";
        return Err(RunnerError::Failed(why.into()));
    }
    let runner = {
        let mut all = QUIET.lock();
        let first = all.is_empty();
        let i = all
            .iter()
            .position(|q| q.plugin == plugin.path)
            .unwrap_or_else(|| {
                all.push(QuietRunner {
                    plugin: plugin.path.clone(),
                    runner: Arc::default(),
                    asked: Instant::now(),
                });
                all.len() - 1
            });
        all[i].asked = Instant::now();
        if first {
            // Ends with the last of them.
            let _ = std::thread::Builder::new()
                .name("bae-aex-quiet".into())
                .spawn(|| {
                    loop {
                        std::thread::sleep(QUIET_FOR / 4);
                        let mut all = QUIET.lock();
                        let (stay, over) = std::mem::take(&mut *all)
                            .into_iter()
                            .partition(|q| q.asked.elapsed() < QUIET_FOR);
                        *all = stay;
                        let last = all.is_empty();
                        drop(all);
                        // Its plug-in is set down without the lock.
                        drop::<Vec<QuietRunner>>(over);
                        if last {
                            break;
                        }
                    }
                });
        }
        all[i].runner.clone()
    };
    let mut runner = runner.lock();
    let ask = |runner: &mut Runner, mut dialog: Dialog| {
        if runner.is_unseen() {
            dialog.owner = bae_aex_host::windows::unseen_owner();
        }
        let (path, pick) = (plugin.path.clone(), &mut super::drawn::pick);
        let script = &mut |source: &str| super::scripts::run(&plugin.name, source);
        runner.dialog(path, plugin.effect, dialog, |_, _| None, pick, script)
    };
    let clicked = dialog.action.may_take_long();
    // One that was started for a click is no place for what the plug-in is asked without one.
    let elsewhere = |r: &Runner| dialog.action == DialogAction::Update && r.is_for_user();
    let runner = match &mut *runner {
        Some(runner) if runner.alive() && !elsewhere(runner) => runner,
        gone => {
            let runner = gone.insert(plugin.start_runner()?);
            if clicked && runner.is_unseen() {
                // What it opens when it starts is not for the click.
                let first = Dialog {
                    action: DialogAction::Update,
                    ..dialog.clone()
                };
                let _ = ask(runner, first);
            }
            runner
        }
    };
    let mut foreground = Some(foreground);
    if clicked && !runner.is_unseen() {
        foreground.take().into_iter().for_each(|f| f(runner.pid()));
    }
    let again = runner.is_unseen().then(|| dialog.clone());
    runner.set_clicked(clicked);
    let mut answer = ask(runner, dialog);
    if matches!(answer, Err(RunnerError::Unseen))
        && let Some(dialog) = again
    {
        // It opened a window (a number to type, its presets), or asks something and the user
        // wants to see that: once more where they do.
        *runner = match clicked {
            true => plugin.start_runner_for_user()?,
            false => plugin.start_runner()?,
        };
        foreground.take().into_iter().for_each(|f| f(runner.pid()));
        answer = ask(runner, dialog);
    }
    if let Err(RunnerError::TooMuchMemory(bytes)) = &answer {
        plugin.excess.controls.store(true, Ordering::Relaxed);
        plugin.say_excess(&bae_aex_host::memory::gigabytes(*bytes));
    }
    answer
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

    /// The text beside the box of checkbox `id`; its name is in the name column. `None`
    /// for other parameters.
    pub fn beside_box(&self, id: u32) -> Option<&str> {
        match &self.params.iter().find(|p| p.disk_id.0 == id)?.kind {
            ParamKind::Checkbox { label, .. } => Some(label),
            _ => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn changes(
        &self,
        stage: &Stage,
        effect: PrimPath,
        layer: PrimPath,
        time: Time,
        previous: &ParamControls,
        result: DialogResult,
        quiet: bool,
    ) -> Result<Changes, String> {
        let descriptor = |index: u32| {
            self.params
                .get(index.wrapping_sub(1) as usize)
                .filter(|p| p.index == index)
                .ok_or("invalid effect parameter index")
        };
        let source = stage.prim(&effect).ok_or("missing effect")?;
        if result.again && result.values.is_empty() && result.kept.is_none() {
            // (What changed of it draws its frames again by itself.)
            self.again(self.ours.clone());
        }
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
        if let Some(KeptData(data)) = result.kept {
            parameters.push(Parameter {
                attr: STATE_ATTR.to_owned(),
                name: self.def.name.clone(),
                before: source.attr(STATE_ATTR).cloned(),
                value: Value::Bytes(data.into()),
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
            quiet,
            ui: None,
        })
    }
}

/// What the AE plug-in of effect `name` keeps of a new one besides its
/// parameters, packed up: an AE project has it from the start, and some plug-ins
/// count on it when it is opened. `None` when it keeps nothing. Waits for the
/// plug-in, the first time.
pub fn new_state(name: &str) -> Option<Vec<u8>> {
    let fx = find(name)?;
    if let Some(state) = fx.new_state.get() {
        return state.clone();
    }
    let instance = bae_render::RenderEffect {
        path: PrimPath::root(),
        effect: name.to_owned(),
        enabled: true,
        params: Vec::new(),
    };
    let mut params = EffectParams::new(&instance);
    params.layer_bounds = IRect::from_size(1920, 1080);
    let dialog = Dialog {
        action: DialogAction::New,
        instance: 0,
        owner: 0,
        at: AexEffect::at(&params),
        layer: AexEffect::layer(&params),
        values: fx.values(&params, 1.0),
        controls: ParamControls::new(),
        comp: Vec::new(),
        context: fx.context(&params),
    };
    // Asked once: no runner stays for it.
    let (path, pick) = (fx.plugin.path.clone(), &mut super::drawn::pick);
    let script = &mut |source: &str| super::scripts::run(&fx.plugin.name, source);
    let effect = fx.plugin.effect;
    let mut ask = || {
        let mut runner = fx.plugin.start_runner()?;
        let (path, dialog) = (path.clone(), dialog.clone());
        runner.dialog(path, effect, dialog, |_, _| None, pick, script)
    };
    let mut asked = ask();
    if matches!(asked, Err(RunnerError::Unseen)) {
        asked = ask();
    }
    match asked {
        Ok(result) => {
            let state = result.kept.map(|KeptData(data)| data);
            fx.new_state.get_or_init(|| state).clone()
        }
        Err(e) => {
            tracing::warn!("what plug-in {name} keeps of a new effect is not known: {e}");
            None
        }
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
        step: _,
    } = request;
    let ancestor = |kinds: [&PrimType; 2]| {
        let is = |p: &PrimPath| {
            stage
                .prim(p)
                .is_some_and(|v| kinds.iter().any(|k| v.is_a(k)))
        };
        effect.ancestors().find(is)
    };
    // (A clip is a layer to a plug-in, its sequence the comp.)
    let comp = ancestor([&PrimType::COMP, &PrimType::SEQUENCE]).ok_or("missing composition")?;
    let layer = ancestor(HOLDERS).ok_or("missing effect layer")?;
    let mut eval = AnimEvaluator::new(base);
    // (The time may be before or after the layer: AE asks the plug-in then too.)
    let scene = eval
        .evaluate_around(stage, &comp, time, &layer)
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
    let index_of = |id: u32| {
        let p = fx.params.iter().find(|p| p.disk_id.0 == id);
        p.map(|p| p.index).ok_or("unknown parameter")
    };
    let mut own_control = None;
    match &mut action {
        DialogAction::Changed(id) => *id = index_of(*id)?,
        DialogAction::Event(event) => {
            own_control = Some((event.param, event.panel));
            if event.over.is_none() {
                event.param = index_of(event.param)?;
            }
        }
        _ => {}
    }
    let mut frames = bae_render::eval::EvaluatorFrames {
        stage,
        evaluator: &mut eval,
    };
    let mut layers = bae_render::graph::scene_layers(
        &scene,
        Some(&frames),
        bae_render::effect::LayerDetail::Trees,
    );
    // (Those the effect does not read are not drawn, and so are none of them active there.)
    for l in &mut layers {
        l.active = (l.in_point..l.out_point).contains(&time);
    }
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
    params.layer_draft = l.draft();
    params.layer_pixel_aspect = l.pixel_aspect;
    params.layer_duration = l.duration;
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
    let instance = {
        use std::hash::{BuildHasher as _, BuildHasherDefault, DefaultHasher};
        // AE has a context for each panel the effect is shown in.
        let panel = own_control.map(|(_, panel)| panel);
        BuildHasherDefault::<DefaultHasher>::default().hash_one((effect.as_str(), panel))
    };
    let mut context = fx.context(&params);
    if let Some(Value::Bytes(kept)) = stage.prim(&effect).and_then(|p| p.value(STATE_ATTR)) {
        context.kept = Kept::new(kept.to_vec());
    }
    let dialog = Dialog {
        action,
        instance,
        owner,
        layer,
        at: AexEffect::at(&params),
        comp: fx.comp(&params, true).to_vec(),
        context,
        values: fx.values(&params, 1.0),
        controls: fx
            .params
            .iter()
            .filter_map(|p| Some((p.index, previous.get(&p.disk_id.0)?.clone())))
            .collect(),
    };
    let (own, at) = (l.path.clone(), l.time);
    if action.is_quiet() {
        let asked = ask_quietly(&fx.plugin, dialog, foreground);
        let mut result = asked.map_err(|e| e.to_string())?;
        let ui = own_control.zip(result.ui.take());
        let changes = fx.changes(stage, effect, own, at, &previous, result, true)?;
        return Ok(Changes { ui, ..changes });
    }
    let mut runner = (fx.plugin.start_runner_for_user()).map_err(|e| e.to_string())?;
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
            &mut super::drawn::pick,
            &mut |source| super::scripts::run(&fx.plugin.name, source),
        )
        .map_err(|e| e.to_string())?;
    let result = check_preview(result, preview_error)?;
    fx.changes(stage, effect, own, at, &previous, result, false)
}

// Editors can keep working after a failed checkout. Preserve their answers,
// but explain a silent return when we know the input could not be supplied.
fn check_preview(result: DialogResult, error: Option<String>) -> Result<DialogResult, String> {
    if let Some(error) = error
        && result.values.is_empty()
        && result.controls.is_empty()
        && result.kept.is_none()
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
        opened_on("Layer")
    }

    /// An effect of `/a`, which is a `holder`, changed in its plug-in's window.
    fn opened_on(holder: &str) -> (Stage, CommandRegistry, AuthorId, Changes) {
        let mut stage = Stage::new();
        let mut commands = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut commands);
        let user = AuthorId::new("user:editor").unwrap();
        for (path, ty) in [
            ("/a", holder),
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
            quiet: false,
            ui: None,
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

    /// The plug-in's answer to a change does not undo what the user did since,
    /// and is one step with the change.
    #[test]
    fn an_answer_joins_the_users_change_and_yields_to_later_ones() {
        let (mut stage, commands, user, mut changes) = opened();
        let effect = changes.effect.clone();
        let step = bae_model::UndoGroup::new();
        let set = |stage: &mut Stage, id: u32, value: f64, step| {
            let value = Value::Float(value);
            let mut params = json!({"path":effect,"attr":param_attr(id),"value":value});
            params[bae_model::UNDO_GROUP] = json!(step);
            commands.execute(stage, &user, "attr.set", params).unwrap();
        };
        let value = |stage: &Stage, id: u32| {
            let prim = stage.prim(&effect).unwrap();
            prim.value(&param_attr(id)).cloned()
        };
        let edited = |id: u32, value: f64| Parameter {
            attr: param_attr(id),
            name: format!("P{id}"),
            before: None,
            value: Value::Float(value),
        };
        changes.quiet = true;
        changes.parameters.extend([edited(14, 8.), edited(15, 9.)]);
        set(&mut stage, 13, 1., step);
        let prepared = |changes: Changes, stage: &Stage| {
            let write = changes.prepare(stage).unwrap();
            assert_eq!(write.conflict, None);
            json!({"edits":write.edits, bae_model::UNDO_GROUP:step})
        };
        let answer = prepared(changes, &stage);
        commands
            .execute(&mut stage, &user, "attr.set_many", answer)
            .unwrap();
        assert_eq!(value(&stage, 12), Some(Value::Float(5.)));
        assert_eq!(value(&stage, 15), Some(Value::Float(9.)));
        stage.undo(&user).unwrap();
        let undone = [12, 13, 14, 15].map(|id| value(&stage, id));
        assert_eq!(undone, [Some(Value::Float(1.)), None, None, None]);

        let (mut stage, commands, user, mut changes) = opened();
        changes.quiet = true;
        changes.parameters.push(edited(14, 8.));
        let later = json!({"path":effect,"attr":param_attr(12),"value":Value::Float(3.)});
        commands
            .execute(&mut stage, &user, "attr.set", later)
            .unwrap();
        let write = changes.prepare(&stage).unwrap();
        assert_eq!(write.edits.len(), 1);
        assert_eq!(write.edits[0]["attr"], param_attr(14));
    }

    /// Which questions a change leads to: one per changed parameter the plug-in
    /// watches, only the controls for others, and for an effect just applied;
    /// none for effects that are no AE plug-ins.
    #[test]
    fn a_change_asks_the_plugin_what_it_wants_to_know() {
        let param = |index: u32, id: u32, supervise: bool| ParamDescriptor {
            index,
            disk_id: bae_aex_host::params::DiskId(id),
            former_id: None,
            name: bae_aex_host::params::ParamName::new(format!("p{index}")).unwrap(),
            kind: ParamKind::NoData,
            flags: bae_aex_host::params::ParamFlags {
                supervise,
                ..Default::default()
            },
            ui: Default::default(),
            custom_ui_size: None,
        };
        let plugin = |name: &str, send_update_params_ui: bool| {
            let def = EffectDef {
                match_name: name.into(),
                name: name.into(),
                category: String::new(),
                plugin: None,
                params: Vec::new(),
                thread_safe: false,
                gpu: false,
            };
            let caps = EffectCaps {
                send_update_params_ui,
                ..EffectCaps::default()
            };
            let params = vec![param(1, 11, true), param(2, 12, false)];
            let runner = Arc::new(Plugin::new(
                "none.plugin".into(),
                0,
                name.to_owned(),
                "no-runner".into(),
                bae_plugin::Notices::default(),
                name.to_owned(),
                Arc::new(crate::learned::Learned::load("none.json".into())),
            ));
            let effect = Arc::new(AexEffect::new(def, runner, params, caps));
            AexEffect::track(&effect);
            effect
        };
        let _shows = plugin("TEST Asked Shows", true);
        let _still = plugin("TEST Asked Still", false);
        let mut stage = Stage::new();
        let registry = CommandRegistry::with_builtins();
        let user = AuthorId::new("user:editor").unwrap();
        let path = |name: &str| PrimPath::new(&format!("/{name}")).unwrap();
        for (name, match_name) in [
            ("shows", "TEST Asked Shows"),
            ("still", "TEST Asked Still"),
            ("other", "TEST Asked Nobody"),
        ] {
            let before = before(&stage);
            let named = Value::String(match_name.into());
            let commands = [
                (
                    "prim.create",
                    json!({"path":path(name),"prim_type":"Effect"}),
                ),
                (
                    "attr.set",
                    json!({"path":path(name),"attr":"match_name","value":named}),
                ),
                (
                    "attr.set",
                    json!({"path":path(name),"attr":param_attr(11),"value":Value::Float(1.)}),
                ),
            ]
            .map(|(id, params)| (registry.get(id).unwrap(), params));
            let applied = stage.transact(&user, "Apply", |tx| {
                for (command, params) in commands {
                    command.run_json(tx, params)?;
                }
                Ok::<_, bae_model::CommandError>(())
            });
            applied.unwrap();
            let expected = (name == "shows").then(|| (path(name), DialogAction::Update));
            let asked = questions(&stage, before, false);
            assert_eq!(asked, Vec::from_iter(expected), "{name}");
        }
        // Somebody else's effect: the user's first edit makes it in their own
        // sublayer.
        stage
            .create_sublayer(bae_model::SublayerId::new("user").unwrap(), 0)
            .unwrap();
        stage
            .set_edit_target(&bae_model::SublayerId::new("user").unwrap())
            .unwrap();
        let mut value = 1.;
        let mut set = |name: &str, ids: &[u32], edit: bool| {
            let mut asked = Vec::new();
            for id in ids {
                let before = before(&stage);
                value += 1.;
                let value = Value::Float(value);
                let params = json!({"path":path(name),"attr":param_attr(*id),"value":value});
                registry
                    .execute(&mut stage, &user, "attr.set", params)
                    .unwrap();
                asked.extend(questions(&stage, before, edit));
            }
            Vec::from_iter(asked.into_iter().map(|(_, action)| action))
        };
        use DialogAction::{Changed, Update};
        assert_eq!(set("shows", &[11, 12, 13], true), [Changed(11), Update]);
        assert_eq!(set("shows", &[11], false), [Update]);
        assert_eq!(set("still", &[11, 12], true), [Changed(11)]);
        assert_eq!(set("still", &[11, 12], false), []);
        assert_eq!(set("other", &[11, 12], true), []);
    }

    /// The effect of a clip in a sequence is written like a layer's; of anything else
    /// it is not one any more.
    #[test]
    fn a_clips_effect_takes_what_its_window_changed() {
        let (stage, .., changes) = opened_on("Clip");
        assert_eq!(changes.prepare(&stage).unwrap().edits.len(), 1);
        let (stage, .., changes) = opened_on("Folder");
        assert!(changes.prepare(&stage).is_none());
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
