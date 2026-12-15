//! An AE effect as a BAE render effect (spec §2.6): each frame is read back,
//! rendered by the plug-in in its runner process, and uploaded again.
//!
//! A plug-in that crashes or hangs takes only its runner down: the frame
//! passes its input through, the user is told, and the runner starts again
//! on the next frame. Three crashes within a minute disable the effect for
//! the session, as AE does.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_aex_host::caps::EffectCaps;
use bae_aex_host::ipc::{
    CompLayer, Depth, Frame, FrameTime, IDENTITY, LayerInfo, LayerKind, LayerRender, LayerTime,
    OtherFrame, PreRendered, Rect, Runner, RunnerError,
};
use bae_aex_host::params::{ParamDescriptor, ParamKind, ParamValue};
use bae_gpu::transfer::{self, MappedReadback, TextureReadback, TextureRegion};
use bae_gpu::wgpu;
use bae_model::{EffectDef, PrimPath, Time, Value};
use bae_plugin::{Notice, NoticeKind, Notices};
use bae_render::effect::{EffectScene, LayerDependency, LayerStage};
use bae_render::source::texels_for;
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, ImageAlpha, RenderError};
use parking_lot::Mutex;

use crate::convert;

/// Crashes within [`CRASH_WINDOW`] that disable the effect.
const MAX_CRASHES: usize = 3;
const CRASH_WINDOW: Duration = Duration::from_secs(60);

/// One effect of a plug-in file and the runner that serves it.
pub struct Plugin {
    /// The plug-in file.
    pub path: PathBuf,
    /// Which of its effects.
    pub effect: u32,
    /// Its display name (notices).
    pub name: String,
    runner_exe: PathBuf,
    notices: Notices,
    state: Mutex<State>,
    ahead: Mutex<Ahead>,
}

#[derive(Default)]
struct State {
    runner: Option<Runner>,
    crashes: Vec<Instant>,
    disabled: bool,
    /// The runner's plug-in asked for idle time (AEGP idle hooks).
    idle: bool,
    /// The active comp and project stamp its idle hooks last saw.
    idled: Option<(Option<u32>, u64)>,
}

/// The plug-ins of the registered effects (for idle time).
static PLUGINS: Mutex<Vec<std::sync::Weak<Plugin>>> = Mutex::new(Vec::new());

/// Idle time for registered plug-ins (AEGP idle hooks): those whose runner
/// asked for it get it when the active comp or the project changed since
/// they last had it. A plug-in busy rendering gets it on a later call, so
/// this never waits for a render. `script` runs the scripts their hooks ask
/// for (AEGP_ExecuteScript): the plug-in's name and the source, giving the
/// result as text or the error, and the project's stamp after it.
pub fn idle(
    active_comp: Option<&PrimPath>,
    stamp: u64,
    script: &mut dyn FnMut(&str, &str) -> bae_aex_host::ipc::ScriptOutcome,
) {
    let comp = active_comp.map(layer_id);
    let plugins: Vec<Arc<Plugin>> = PLUGINS
        .lock()
        .iter()
        .filter_map(std::sync::Weak::upgrade)
        .collect();
    for plugin in plugins {
        let Some(mut state) = plugin.state.try_lock() else {
            continue;
        };
        if !state.idle || state.idled == Some((comp, stamp)) {
            continue;
        }
        let Some(runner) = state.runner.as_mut().filter(|r| r.alive()) else {
            continue;
        };
        match runner.idle(comp, stamp, &mut |source| script(&plugin.name, source)) {
            Ok(after) => state.idled = Some((comp, after)),
            Err(e) => {
                tracing::warn!("{}: idle time: {e}", plugin.name);
                state.idled = Some((comp, stamp));
            }
        }
    }
}

/// Frames of an MFR-safe plug-in rendered ahead of their time (export, RAM
/// preview), each in a runner of its own while BAE goes on.
#[derive(Default)]
struct Ahead {
    /// Runners free to take a frame.
    idle: Vec<Runner>,
    /// Runners started, idle or rendering.
    runners: usize,
    /// Frames being rendered or rendered.
    frames: Vec<AheadFrame>,
    /// Frames rendered ahead that were used, and that were not.
    used: u64,
    discarded: u64,
    /// A frame rendered ahead failed (the plug-in asked for something only
    /// a frame's own time gives): the plug-in renders no more ahead.
    off: bool,
}

/// A frame rendered ahead: which, how, and its rendering.
struct AheadFrame {
    effect: PrimPath,
    /// Comp time.
    time: Time,
    values: Vec<ParamValue>,
    frame: Frame,
    /// What it covers, in layer pixels at the render scale.
    output: IRect,
    job: std::thread::JoinHandle<Rendered>,
}

/// A frame rendered ahead, done: the runner back (`None`: it died) and the
/// output's pixels in the working format.
type Rendered = (Option<Runner>, Result<Vec<u8>, String>);

/// Runners an MFR-safe plug-in renders frames in at once: half the cores,
/// one per 8 GiB of memory, at most four, with the frames in flight (input
/// and output, `frame_bytes` each) in 1/16 of memory. Without a known
/// memory size, one.
fn pool_size(frame_bytes: usize) -> usize {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) / 2;
    let memory = bae_platform::memory::total_bytes().unwrap_or(0);
    let by_memory = (memory >> 33) as usize;
    let by_frames = (memory / 16 / frame_bytes.max(1) as u64) as usize;
    cores.min(by_memory).min(by_frames).clamp(1, 4)
}

impl Plugin {
    /// `effect` of the plug-in at `path`, run by `runner_exe`.
    pub fn new(
        path: PathBuf,
        effect: u32,
        name: String,
        runner_exe: PathBuf,
        notices: Notices,
    ) -> Self {
        Plugin {
            path,
            effect,
            name,
            runner_exe,
            notices,
            state: Mutex::default(),
            ahead: Mutex::default(),
        }
    }

    /// Gives `plugin` idle time when its runner asks for it ([`idle`]).
    pub fn track(plugin: &Arc<Plugin>) {
        let mut plugins = PLUGINS.lock();
        plugins.retain(|p| p.strong_count() > 0);
        plugins.push(Arc::downgrade(plugin));
    }

    fn notice(&self, kind: NoticeKind, detail: String) {
        self.notices.post(Notice {
            kind,
            plugin: self.name.clone(),
            detail,
        });
    }

    /// Runs `call` with the effect's runner, started and loaded when there
    /// is none: a crash is noted (three in a minute disable the effect).
    fn with_runner<T>(
        &self,
        call: impl FnOnce(&mut Runner) -> Result<T, RunnerError>,
    ) -> Result<T, String> {
        let mut state = self.state.lock();
        if state.disabled {
            return Err("disabled".into());
        }
        if state.runner.as_ref().is_none_or(|r| !r.alive()) {
            let mut runner = Runner::start(&self.runner_exe).map_err(|e| e.to_string())?;
            match runner.load(&self.path, self.effect) {
                Ok(info) => (state.idle, state.idled) = (info.idle, None),
                Err(e) => {
                    state.disabled = true;
                    self.notice(NoticeKind::LoadFailed, e.to_string());
                    return Err(e.to_string());
                }
            }
            state.runner = Some(runner);
        }
        match call(state.runner.as_mut().unwrap()) {
            Ok(v) => Ok(v),
            Err(RunnerError::Crashed(why)) => {
                state.runner = None;
                let now = Instant::now();
                state
                    .crashes
                    .retain(|t| now.duration_since(*t) < CRASH_WINDOW);
                state.crashes.push(now);
                if state.crashes.len() >= MAX_CRASHES {
                    state.disabled = true;
                    self.notice(NoticeKind::Disabled, why.clone());
                } else {
                    self.notice(NoticeKind::Crashed, why.clone());
                }
                Err(why)
            }
            Err(e) => {
                self.notice(NoticeKind::RenderFailed, e.to_string());
                Err(e.to_string())
            }
        }
    }
    /// A runner for a frame rendered ahead: an idle one, or a new one while
    /// there are fewer than `pool`.
    fn ahead_runner(&self, pool: usize) -> Option<Runner> {
        let mut ahead = self.ahead.lock();
        if let Some(runner) = ahead.idle.pop() {
            return Some(runner);
        }
        if ahead.runners >= pool {
            return None;
        }
        let started = Runner::start(&self.runner_exe).and_then(|mut r| {
            r.load(&self.path, self.effect)?;
            Ok(r)
        });
        match started {
            Ok(runner) => {
                ahead.runners += 1;
                Some(runner)
            }
            Err(e) => {
                tracing::debug!("{}: no runner to render ahead: {e}", self.name);
                None
            }
        }
    }

    /// Gives a frame rendered ahead's runner back.
    fn give_back(ahead: &mut Ahead, runner: Option<Runner>) {
        match runner {
            Some(r) => ahead.idle.push(r),
            None => ahead.runners -= 1,
        }
    }

    /// Discards the frames of `effect` rendered ahead that are not among
    /// `wanted` (comp times), counting them.
    fn drop_unwanted(&self, effect: &PrimPath, wanted: &[Time]) {
        let mut ahead = self.ahead.lock();
        let (stale, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut ahead.frames)
            .into_iter()
            .partition(|f| f.effect == *effect && !wanted.contains(&f.time));
        ahead.frames = keep;
        for f in stale {
            let runner = f.job.join().map_or(None, |(r, _)| r);
            Self::give_back(&mut ahead, runner);
            ahead.discarded += 1;
            tracing::debug!(
                "{}: frame at {} s rendered ahead was not asked for ({} used, {} discarded)",
                self.name,
                f.time.as_seconds(),
                ahead.used,
                ahead.discarded
            );
        }
    }
}

/// An AE effect in BAE's render graph.
pub struct AexEffect {
    def: EffectDef,
    plugin: std::sync::Arc<Plugin>,
    params: Vec<ParamDescriptor>,
    caps: EffectCaps,
}

impl AexEffect {
    /// The effect `def` (parameters `params`) rendered by `plugin`.
    pub fn new(
        def: EffectDef,
        plugin: std::sync::Arc<Plugin>,
        params: Vec<ParamDescriptor>,
        caps: EffectCaps,
    ) -> Self {
        AexEffect {
            def,
            plugin,
            params,
            caps,
        }
    }

    /// The parameter values at this frame, in the plug-in's order; points in
    /// AE's downsampled layer pixels (`s` layer pixels each, 2 at half
    /// resolution). A value BAE does not have keeps the plug-in's own.
    fn values(&self, params: &EffectParams<'_>, s: f64) -> Vec<ParamValue> {
        self.params
            .iter()
            .map(|p| match (&p.kind, params.value(p.disk_id.0)) {
                (ParamKind::IntSlider { .. }, Some(Value::Int(i))) => ParamValue::Int(*i as i32),
                (
                    ParamKind::FloatSlider { .. }
                    | ParamKind::FixedSlider { .. }
                    | ParamKind::Angle { .. },
                    Some(Value::Float(f)),
                ) => ParamValue::Float(*f),
                (ParamKind::Checkbox { .. }, Some(Value::Bool(b))) => ParamValue::Bool(*b),
                (ParamKind::Color { .. }, Some(Value::Color(c))) => ParamValue::Color(*c),
                (ParamKind::Point { .. }, Some(Value::Vec2([x, y]))) => {
                    ParamValue::Point([x / s, y / s])
                }
                (ParamKind::Point3D { .. }, Some(Value::Vec3([x, y, z]))) => {
                    ParamValue::Point3([x / s, y / s, *z])
                }
                (ParamKind::Popup { .. }, Some(Value::Int(i))) => ParamValue::Choice(*i as u32),
                (ParamKind::Layer { .. }, Some(Value::PrimRef(layer))) => {
                    ParamValue::Layer(layer_id(layer))
                }
                // Empty: the plug-in's own default (it was not flattened).
                (ParamKind::ArbitraryData { .. }, Some(Value::Bytes(flat))) if !flat.is_empty() => {
                    ParamValue::Arbitrary(flat.clone())
                }
                _ => ParamValue::None,
            })
            .collect()
    }

    /// The project's depth, or the deepest below it the plug-in renders
    /// (float needs SmartFX).
    fn depth(&self, params: &EffectParams<'_>) -> Depth {
        if params.float && self.caps.float_color && self.caps.smart_render {
            Depth::Float
        } else if (params.float || params.sixteen_bpc) && self.caps.deep_color {
            Depth::Sixteen
        } else {
            Depth::Eight
        }
    }

    /// Where the effect's layer is in its comp.
    fn layer(params: &EffectParams<'_>) -> LayerInfo {
        let stretch = params.layer_time_scale;
        LayerInfo {
            start: params.comp_time.as_seconds() - params.time.as_seconds() * stretch,
            in_point: params.layer_in.as_seconds(),
            out_point: params.layer_out.as_seconds(),
            stretch,
            adjustment: params.layer_adjustment,
            three_d: params.layer_3d,
            bounds: [
                f64::from(params.layer_bounds.x0),
                f64::from(params.layer_bounds.y0),
                f64::from(params.layer_bounds.x1),
                f64::from(params.layer_bounds.y1),
            ],
            comp_background: [0, 1, 2].map(|i| f64::from(params.comp_background[i])),
            // Without a comp (an effect rendered on its own) the layer is
            // the comp.
            to_world: Some(
                params
                    .scene
                    .map_or(IDENTITY, |s| s.world.to_cols_array_2d()),
            ),
            kind: kind_of(params.layer_kind),
            id: params
                .effect
                .path
                .parent()
                .and_then(|p| p.parent())
                .as_ref()
                .map_or(0, layer_id),
        }
    }

    /// The layers this effect's layer parameters are set to, other than its
    /// own: the parameter's index and the layer with its masks and effects
    /// at this time (what AE checks out for a plug-in's layer parameter).
    fn param_layers(&self, params: &EffectParams<'_>) -> Vec<(u32, LayerDependency)> {
        let own = params.effect.path.parent().and_then(|p| p.parent());
        self.params
            .iter()
            .filter(|p| matches!(p.kind, ParamKind::Layer { .. }))
            .filter_map(|p| match params.value(p.disk_id.0) {
                Some(Value::PrimRef(layer)) if Some(layer) != own.as_ref() => Some((
                    p.index,
                    LayerDependency {
                        layer: layer.clone(),
                        time: params.comp_time,
                        stage: LayerStage::EffectsAndMasks,
                    },
                )),
                _ => None,
            })
            .collect()
    }

    fn at(params: &EffectParams<'_>) -> FrameTime {
        let rate = params.frame_rate;
        FrameTime {
            time: (params.time.as_seconds() * f64::from(rate.num)).round() as i32,
            step: rate.den as i32,
            scale: rate.num,
        }
    }

    /// SMART_PRE_RENDER for all of `input` (layer pixels at the render
    /// scale): what the output covers and the other times of its own layer
    /// the plug-in asks for.
    fn pre_render(
        &self,
        params: &EffectParams<'_>,
        input: IRect,
        asked: Option<IRect>,
    ) -> Result<PreRendered, String> {
        let frame = Frame {
            width: input.width(),
            height: input.height(),
            origin: [input.x0, input.y0],
            depth: self.depth(params),
            scale: params.scale,
            output: asked.map_or(Rect::default(), |r| Rect {
                left: r.x0,
                top: r.y0,
                right: r.x1,
                bottom: r.y1,
            }),
            layer: Self::layer(params),
            linear: params.linear,
        };
        let values = self.values(params, 1.0 / params.scale);
        self.plugin.with_runner(|r| {
            r.bounds(
                params.seed,
                Self::at(params),
                &values,
                frame,
                &Self::comp(params, true),
            )
        })
    }

    /// The layers of the effect's comp, as AEGP's layer queries see them;
    /// `placed`: with where they are (not for frames rendered ahead).
    fn comp(params: &EffectParams<'_>, placed: bool) -> Vec<CompLayer> {
        params
            .comp_layers
            .iter()
            .map(|l| CompLayer {
                id: layer_id(&l.path),
                start: l.start_time.as_seconds(),
                in_point: l.in_point.as_seconds(),
                out_point: l.out_point.as_seconds(),
                stretch: l.time_scale,
                adjustment: l.adjustment,
                three_d: l.three_d,
                kind: kind_of(l.kind),
                to_world: placed.then(|| l.world.to_cols_array_2d()),
                effects: l.effects.iter().map(|(_, e)| e.clone()).collect(),
            })
            .collect()
    }

    /// What BAE renders for a layer render the plug-in asks for: the
    /// layer with its masks and first effects at that comp time.
    fn render_dependency(params: &EffectParams<'_>, r: LayerRender) -> Option<LayerDependency> {
        let layer = params
            .comp_layers
            .iter()
            .find(|l| layer_id(&l.path) == r.layer)?;
        let stage = match layer.effects.get(r.effects as usize) {
            Some((effect, _)) => LayerStage::BeforeEffect {
                effect: effect.clone(),
                native_motion_blur: true,
            },
            None => LayerStage::EffectsAndMasks,
        };
        Some(LayerDependency {
            layer: layer.path.clone(),
            time: Time::from_seconds(r.time.seconds()),
            stage,
        })
    }

    /// The effect's own layer before it, at layer time `t`.
    fn layer_at(params: &EffectParams<'_>, t: LayerTime) -> Option<LayerDependency> {
        let layer = params.effect.path.parent()?.parent()?;
        let comp = params.comp_time.as_seconds()
            + (t.seconds() - params.time.as_seconds()) * params.layer_time_scale;
        Some(LayerDependency::before_effect(
            layer,
            Time::from_seconds(comp),
            params.effect.path.clone(),
        ))
    }

    /// Bytes of one frame's input and output (the layer at the render
    /// scale).
    fn frame_bytes(&self, params: &EffectParams<'_>) -> usize {
        let b = params.layer_bounds;
        let side = |v: u32| (f64::from(v) * params.scale).ceil() as usize;
        2 * side(b.width()) * side(b.height()) * self.depth(params).pixel_bytes()
    }

    /// The comp times to render ahead from this frame (export, RAM
    /// preview): for an MFR-safe plug-in in the rendered comp, the next
    /// ones its other runners can take that are not rendering yet.
    fn ahead_times(&self, params: &EffectParams<'_>) -> Vec<Time> {
        // Frames rendered ahead carry no other layers.
        // A plug-in on the GPU renders in one runner: each runner would hold
        // a device context of its own (600 MiB under CUDA) for a GPU that is
        // busy anyway.
        let on_gpu = self.caps.gpu_render_f32
            && self.depth(params) == Depth::Float
            && bae_aex_host::gpu_enabled();
        if !self.caps.threaded_rendering
            || on_gpu
            || params.ahead.is_empty()
            || params.translated_values.is_some()
            || !self.param_layers(params).is_empty()
        {
            return Vec::new();
        }
        let beyond = pool_size(self.frame_bytes(params)) - 1;
        let ahead = self.plugin.ahead.lock();
        if ahead.off {
            return Vec::new();
        }
        params
            .ahead
            .iter()
            .take(beyond)
            .filter(|t| {
                !ahead
                    .frames
                    .iter()
                    .any(|f| f.effect == params.effect.path && f.time == **t)
            })
            .copied()
            .collect()
    }

    /// The layer before this effect at comp time `t`.
    fn before_at(params: &EffectParams<'_>, t: Time) -> Option<LayerDependency> {
        let layer = params.effect.path.parent()?.parent()?;
        Some(LayerDependency::before_effect(
            layer,
            t,
            params.effect.path.clone(),
        ))
    }

    /// Starts the frames to render ahead ([`Self::ahead_times`]) in runners
    /// of their own: the layer before this effect at each time (BAE
    /// rendered it first) with the parameters there.
    fn render_ahead(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        depth: Depth,
    ) -> Result<(), String> {
        let mut window = params.ahead.to_vec();
        window.push(params.comp_time);
        self.plugin.drop_unwanted(&params.effect.path, &window);
        let times = self.ahead_times(params);
        let pool = pool_size(self.frame_bytes(params));
        for t in times {
            let image = Self::before_at(params, t).and_then(|d| ctx.effect_layer(&d).cloned());
            let Some(i) = params.history.iter().position(|(h, _)| *h == t) else {
                continue;
            };
            let Some(image) = image else {
                continue;
            };
            let sample = &params.history[i].1;
            // Where the layer is then (AEGP_GetLayerToWorldXform).
            let scene = match (params.scene, params.history_worlds.get(i)) {
                (Some(s), Some(world)) => Some(EffectScene {
                    world: *world,
                    ..s.clone()
                }),
                (Some(_), None) => continue,
                (None, _) => None,
            };
            let [w, h] = image.texel_size();
            if w == 0 || h == 0 {
                continue;
            }
            let step = (t.flicks() - params.comp_time.flicks()) as f64 / params.layer_time_scale;
            let p = EffectParams {
                effect: sample,
                time: Time::from_flicks(params.time.flicks() + step.round() as i64),
                comp_time: t,
                scene: scene.as_ref(),
                ..*params
            };
            let s = image.pixel_scale;
            let origin = Self::origin(&image);
            let input = IRect::new(
                origin[0],
                origin[1],
                origin[0] + w as i32,
                origin[1] + h as i32,
            );
            let out = if self.caps.smart_render {
                match self.pre_render(&p, input, None) {
                    Ok(pre) if pre.times.is_empty() && pre.renders.is_empty() => IRect::new(
                        pre.bounds.left,
                        pre.bounds.top,
                        pre.bounds.right,
                        pre.bounds.bottom,
                    ),
                    _ => continue,
                }
            } else {
                input
            };
            let [ow, oh] = texels_for(space_rect(out, s), s);
            let frame = Frame {
                width: w,
                height: h,
                origin,
                depth,
                scale: 1.0 / s,
                output: Rect {
                    left: out.x0,
                    top: out.y0,
                    right: out.x0 + ow as i32,
                    bottom: out.y0 + oh as i32,
                },
                layer: Self::layer(&p),
                linear: p.linear,
            };
            let values = self.values(&p, s);
            let Some(mut runner) = self.plugin.ahead_runner(pool) else {
                break;
            };
            let pixels = match Self::read_back(ctx, &image, depth) {
                Ok(back) => back.pixels,
                Err(e) => {
                    Plugin::give_back(&mut self.plugin.ahead.lock(), Some(runner));
                    return Err(e);
                }
            };
            // take_ahead uploads into a working-format allocation. The input
            // can be a different format, e.g. an 8-bit text texture.
            let (seed, at, format) = (p.seed, Self::at(&p), ctx.format);
            let job_values = values.clone();
            let comp = Self::comp(&p, false);
            let job = std::thread::spawn(move || {
                let result = runner
                    .render_with(
                        seed,
                        at,
                        &job_values,
                        frame,
                        |m| m.copy_from_slice(&pixels),
                        &[],
                        &comp,
                    )
                    .map(|px| {
                        let mut upload = Vec::new();
                        convert::from_frame(px, depth, [ow, oh], format, &mut upload);
                        upload
                    })
                    .map_err(|e| e.to_string());
                let runner = if runner.alive() { Some(runner) } else { None };
                (runner, result)
            });
            self.plugin.ahead.lock().frames.push(AheadFrame {
                effect: params.effect.path.clone(),
                time: t,
                values,
                frame,
                output: out,
                job,
            });
        }
        Ok(())
    }

    /// This frame if it was rendered ahead with the same parameters, input
    /// and layer, covering `out`: what it covers and its pixels.
    fn take_ahead(
        &self,
        params: &EffectParams<'_>,
        values: &[ParamValue],
        frame: &Frame,
        out: IRect,
    ) -> Option<(IRect, Vec<u8>)> {
        let mut ahead = self.plugin.ahead.lock();
        let i = ahead
            .frames
            .iter()
            .position(|f| f.effect == params.effect.path && f.time == params.comp_time)?;
        let f = ahead.frames.swap_remove(i);
        let (runner, result) = f
            .job
            .join()
            .unwrap_or_else(|_| (None, Err("its thread panicked".into())));
        Plugin::give_back(&mut ahead, runner);
        let expected = Frame {
            output: f.frame.output,
            ..*frame
        };
        let why = match &result {
            Err(e) => format!("the plug-in failed: {e}"),
            Ok(_) if f.values != values => "its parameters changed".into(),
            Ok(_) if f.frame != expected => "its input or layer changed".into(),
            Ok(_) if !f.output.contains(&out) => "it covers less than asked".into(),
            Ok(_) => String::new(),
        };
        let at = f.time.as_seconds();
        match result {
            Ok(pixels) if why.is_empty() => {
                ahead.used += 1;
                tracing::debug!(
                    "{}: frame at {at} s rendered ahead used ({} used, {} discarded)",
                    self.def.name,
                    ahead.used,
                    ahead.discarded
                );
                Some((f.output, pixels))
            }
            result => {
                ahead.discarded += 1;
                ahead.off |= result.is_err();
                tracing::debug!(
                    "{}: frame at {at} s rendered ahead discarded, {why} ({} used, {} discarded)",
                    self.def.name,
                    ahead.used,
                    ahead.discarded
                );
                None
            }
        }
    }

    /// `image`'s texels copied back from the GPU.
    fn map_back(ctx: &mut EncodeContext<'_>, image: &GpuImage) -> Result<MappedReadback, String> {
        let [w, h] = image.texel_size();
        let gpu = ctx.gpu.clone();
        let readback =
            TextureReadback::record_reusing(&gpu, ctx.encoder, &image.texture, region(w, h), None)
                .map_err(|e| format!("readback: {e}"))?;
        let fresh = gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("bae.aex-effect"),
            });
        let recorded = std::mem::replace(&mut *ctx.encoder, fresh);
        gpu.queue().submit([recorded.finish()]);
        readback
            .map()
            .wait_mapped(&gpu)
            .map_err(|e| format!("readback: {e}"))
    }

    /// Where `image` starts in AE's layer pixels.
    fn origin(image: &GpuImage) -> [i32; 2] {
        let s = image.pixel_scale;
        [image.rect.x0, image.rect.y0].map(|v| (f64::from(v) / s).floor() as i32)
    }

    /// `image` as an AE frame.
    fn read_back(
        ctx: &mut EncodeContext<'_>,
        image: &GpuImage,
        depth: Depth,
    ) -> Result<ReadBack, String> {
        let [w, h] = image.texel_size();
        let mut frame = vec![0; w as usize * h as usize * depth.pixel_bytes()];
        let format = image.texture.format();
        Self::map_back(ctx, image)?
            .with_rows(|rows, stride| {
                convert::to_frame(rows, stride, format, image.alpha, [w, h], depth, &mut frame);
            })
            .map_err(|e| format!("readback: {e}"))?;
        Ok(ReadBack {
            pixels: frame,
            size: [w, h],
            origin: Self::origin(image),
        })
    }

    fn render_cpu(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, String> {
        let [w, h] = input.texel_size();
        if w == 0 || h == 0 || output_roi.is_empty() {
            return Ok(input.clone());
        }
        let working = input.texture.format();
        if !convert::supported(working) {
            return Err(format!("working format {working:?} is not supported"));
        }
        let depth = self.depth(params);
        if let Err(e) = self.render_ahead(ctx, params, depth) {
            tracing::debug!("{}: rendering ahead: {e}", self.def.name);
        }
        let origin = Self::origin(input);
        // A SmartFX effect renders the requested output, others draw over
        // their input; `s` layer pixels to a texel.
        let s = input.pixel_scale;
        let input_rect = IRect::new(
            origin[0],
            origin[1],
            origin[0] + w as i32,
            origin[1] + h as i32,
        );
        let out = if self.caps.smart_render {
            output_roi
        } else {
            input_rect
        };
        let space = space_rect(out, s);
        let [ow, oh] = texels_for(space, s);
        let frame = Frame {
            width: w,
            height: h,
            origin,
            depth,
            scale: 1.0 / s,
            output: Rect {
                left: out.x0,
                top: out.y0,
                right: out.x0 + ow as i32,
                bottom: out.y0 + oh as i32,
            },
            layer: Self::layer(params),
            linear: params.linear,
        };
        let values = self.values(params, s);
        if let Some((covered, upload)) = self.take_ahead(params, &values, &frame, out) {
            let mut image = ctx
                .allocate(space_rect(covered, s), s)
                .map_err(|e| e.to_string())?;
            let [cw, ch] = image.texel_size();
            transfer::upload_texture(&ctx.gpu.clone(), &image.texture, region(cw, ch), &upload)
                .map_err(|e| format!("output upload: {e}"))?;
            image.alpha = ImageAlpha::Premultiplied;
            return Ok(image);
        }
        let mapped = Self::map_back(ctx, input)?;
        // The layer at the other times the plug-in asks for, which BAE
        // rendered for it (`layer_dependencies`).
        let mut others = Vec::new();
        // The layers its layer parameters are set to, at this time.
        let now = Self::at(params);
        for (param, dep) in self.param_layers(params) {
            let Some(image) = ctx.effect_layer(&dep).cloned() else {
                continue;
            };
            let back = Self::read_back(ctx, &image, depth)?;
            others.push((
                OtherFrame {
                    at: LayerTime {
                        time: now.time,
                        scale: now.scale,
                    },
                    param,
                    render: None,
                    width: back.size[0],
                    height: back.size[1],
                    origin: back.origin,
                },
                back.pixels,
            ));
        }
        if self.caps.smart_render {
            let pre = self.pre_render(params, input_rect, None)?;
            for r in pre.renders {
                let image = Self::render_dependency(params, r)
                    .and_then(|d| ctx.effect_layer(&d).cloned())
                    .ok_or_else(|| format!("layer {} was not rendered", r.layer))?;
                let back = Self::read_back(ctx, &image, depth)?;
                others.push((
                    OtherFrame {
                        at: r.time,
                        param: 0,
                        render: Some(r),
                        width: back.size[0],
                        height: back.size[1],
                        origin: back.origin,
                    },
                    back.pixels,
                ));
            }
            for t in pre.times {
                let image = Self::layer_at(params, t)
                    .and_then(|d| ctx.effect_layer(&d).cloned())
                    .ok_or_else(|| format!("the layer at {} s was not rendered", t.seconds()))?;
                let back = Self::read_back(ctx, &image, depth)?;
                others.push((
                    OtherFrame {
                        at: t,
                        param: 0,
                        render: None,
                        width: back.size[0],
                        height: back.size[1],
                        origin: back.origin,
                    },
                    back.pixels,
                ));
            }
        }
        let mut image = ctx.allocate(space, s).map_err(|e| e.to_string())?;
        let others: Vec<(OtherFrame, &[u8])> =
            others.iter().map(|(o, p)| (*o, p.as_slice())).collect();
        let (alpha, out_format) = (input.alpha, image.texture.format());
        let comp = Self::comp(params, true);
        // The input is converted straight into the frame memory, the output
        // straight out of it.
        let upload = mapped
            .with_rows(|rows, stride| {
                self.plugin.with_runner(|r| {
                    r.render_with(
                        params.seed,
                        Self::at(params),
                        &values,
                        frame,
                        |m| convert::to_frame(rows, stride, working, alpha, [w, h], depth, m),
                        &others,
                        &comp,
                    )
                    .map(|pixels| {
                        let mut upload = Vec::new();
                        convert::from_frame(pixels, depth, [ow, oh], out_format, &mut upload);
                        upload
                    })
                })
            })
            .map_err(|e| format!("readback: {e}"))??;
        transfer::upload_texture(&ctx.gpu.clone(), &image.texture, region(ow, oh), &upload)
            .map_err(|e| format!("output upload: {e}"))?;
        image.alpha = ImageAlpha::Premultiplied;
        Ok(image)
    }
}

/// An image read back as an AE frame.
struct ReadBack {
    pixels: Vec<u8>,
    /// Texels across and down.
    size: [u32; 2],
    /// Where it starts in AE's layer pixels.
    origin: [i32; 2],
}

fn kind_of(kind: bae_render::effect::LayerKind) -> LayerKind {
    match kind {
        bae_render::effect::LayerKind::Av => LayerKind::Av,
        bae_render::effect::LayerKind::Text => LayerKind::Text,
        bae_render::effect::LayerKind::Shape => LayerKind::Shape,
        bae_render::effect::LayerKind::Model => LayerKind::Model,
    }
}

/// An AE layer id for `layer`: its path's hash, the same in every frame (0
/// is no layer in AE).
fn layer_id(layer: &PrimPath) -> u32 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    layer.hash(&mut h);
    (h.finish() as u32).max(1)
}

/// The space pixels of an image covering `out` (layer pixels at the render
/// scale, `s` space pixels each).
fn space_rect(out: IRect, s: f64) -> IRect {
    IRect::new(
        (f64::from(out.x0) * s).round() as i32,
        (f64::from(out.y0) * s).round() as i32,
        (f64::from(out.x1) * s).round() as i32,
        (f64::from(out.y1) * s).round() as i32,
    )
}

/// `width × height` texels at the corner of a texture.
fn region(width: u32, height: u32) -> TextureRegion {
    TextureRegion {
        mip_level: 0,
        origin: wgpu::Origin3d::ZERO,
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    }
}

impl Effect for AexEffect {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    /// SmartFX effects say what they cover (SMART_PRE_RENDER), in the same
    /// layer pixels at the render scale as BAE's bounds.
    fn output_bounds(&self, params: &EffectParams<'_>, input: IRect) -> IRect {
        if !self.caps.smart_render || input.is_empty() {
            return input;
        }
        match self.pre_render(params, input, None) {
            Ok(p) => IRect::new(p.bounds.left, p.bounds.top, p.bounds.right, p.bounds.bottom),
            // The render fails the same way and passes its input through.
            Err(e) => {
                tracing::warn!("{}: {e}", self.def.name);
                input
            }
        }
    }

    /// Plug-ins may ask where their layer is (AEGP_GetLayerToWorldXform):
    /// the scene carries its matrix.
    fn uses_scene(&self, _params: &EffectParams<'_>) -> bool {
        true
    }

    /// Plug-ins may look other layers up and render them through AEGP.
    fn uses_comp_layers(&self) -> bool {
        true
    }

    /// The effect's layer at the other times a SmartFX plug-in checks it
    /// out at (an echo, a motion analysis), and before it at the times
    /// rendered ahead: BAE renders them first.
    fn layer_dependencies(&self, params: &EffectParams<'_>) -> Vec<LayerDependency> {
        let param_layers = self.param_layers(params).into_iter().map(|(_, d)| d);
        if !self.caps.smart_render {
            return param_layers
                .chain(
                    self.ahead_times(params)
                        .into_iter()
                        .filter_map(|t| Self::before_at(params, t)),
                )
                .collect();
        }
        let s = params.scale;
        let b = params.layer_bounds;
        let input = IRect::new(
            (f64::from(b.x0) * s).floor() as i32,
            (f64::from(b.y0) * s).floor() as i32,
            (f64::from(b.x1) * s).ceil() as i32,
            (f64::from(b.y1) * s).ceil() as i32,
        );
        let mut layers: Vec<LayerDependency> = match self.pre_render(params, input, None) {
            Ok(p) => p
                .times
                .into_iter()
                .filter_map(|t| Self::layer_at(params, t))
                .chain(
                    p.renders
                        .into_iter()
                        .filter_map(|r| Self::render_dependency(params, r)),
                )
                .collect(),
            Err(e) => {
                tracing::warn!("{}: {e}", self.def.name);
                Vec::new()
            }
        };
        layers.extend(param_layers);
        layers.extend(
            self.ahead_times(params)
                .into_iter()
                .filter_map(|t| Self::before_at(params, t)),
        );
        layers
    }

    /// The parameters at the times rendered ahead.
    fn parameter_sample_times(&self, params: &EffectParams<'_>) -> Vec<Time> {
        self.ahead_times(params)
    }

    /// What of its input a SmartFX plug-in checks out for `output`
    /// (SMART_PRE_RENDER): only that is rendered for it. Others get their
    /// whole input, as in AE.
    fn required_input(&self, params: &EffectParams<'_>, output: IRect, available: IRect) -> IRect {
        // An output over all the input needs all of it: no need to ask.
        if !self.caps.smart_render || output.is_empty() || output.contains(&available) {
            return available;
        }
        match self.pre_render(params, available, Some(output)) {
            Ok(PreRendered { input: Some(r), .. }) => {
                IRect::new(r.left, r.top, r.right, r.bottom).intersect(&available)
            }
            Ok(_) => available,
            Err(e) => {
                tracing::warn!("{}: {e}", self.def.name);
                available
            }
        }
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        match self.render_cpu(ctx, params, input, output_roi) {
            Ok(image) => Ok(image),
            Err(e) => {
                tracing::warn!("{}: {e}", self.def.name);
                Ok(input.clone())
            }
        }
    }
}
