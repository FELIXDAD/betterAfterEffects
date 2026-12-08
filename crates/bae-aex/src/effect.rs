//! An AE effect as a BAE render effect (spec §2.6): each frame is read back,
//! rendered by the plug-in in its runner process, and uploaded again.
//!
//! A plug-in that crashes or hangs takes only its runner down: the frame
//! passes its input through, the user is told, and the runner starts again
//! on the next frame. Three crashes within a minute disable the effect for
//! the session, as AE does.

use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use bae_aex_host::caps::EffectCaps;
use bae_aex_host::ipc::{Depth, Frame, FrameTime, Runner, RunnerError};
use bae_aex_host::params::{ParamDescriptor, ParamKind, ParamValue};
use bae_gpu::transfer::{self, TextureReadback, TextureRegion};
use bae_gpu::wgpu;
use bae_model::{EffectDef, Value};
use bae_plugin::{Notice, NoticeKind, Notices};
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
}

#[derive(Default)]
struct State {
    runner: Option<Runner>,
    crashes: Vec<Instant>,
    disabled: bool,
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
        }
    }

    fn notice(&self, kind: NoticeKind, detail: String) {
        self.notices.post(Notice {
            kind,
            plugin: self.name.clone(),
            detail,
        });
    }

    /// Renders `input` in the runner; the output frame, or why not.
    fn render(
        &self,
        instance: u64,
        at: FrameTime,
        values: &[ParamValue],
        frame: Frame,
        input: &[u8],
    ) -> Result<Vec<u8>, String> {
        let mut state = self.state.lock();
        if state.disabled {
            return Err("disabled".into());
        }
        if state.runner.as_ref().is_none_or(|r| !r.alive()) {
            let mut runner = Runner::start(&self.runner_exe).map_err(|e| e.to_string())?;
            if let Err(e) = runner.load(&self.path, self.effect) {
                state.disabled = true;
                self.notice(NoticeKind::LoadFailed, e.to_string());
                return Err(e.to_string());
            }
            state.runner = Some(runner);
        }
        let runner = state.runner.as_mut().unwrap();
        match runner.render(instance, at, values, frame, input) {
            Ok(out) => Ok(out.to_vec()),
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
                _ => ParamValue::None,
            })
            .collect()
    }

    fn render_cpu(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
    ) -> Result<GpuImage, String> {
        let [w, h] = input.texel_size();
        if w == 0 || h == 0 {
            return Ok(input.clone());
        }
        let working = input.texture.format();
        if !convert::supported(working) {
            return Err(format!("working format {working:?} is not supported"));
        }
        // Read the input back: submit what the frame recorded so far.
        let gpu = ctx.gpu.clone();
        let region = TextureRegion {
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        };
        let readback =
            TextureReadback::record_reusing(&gpu, ctx.encoder, &input.texture, region, None)
                .map_err(|e| format!("input readback: {e}"))?;
        let fresh = gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("bae.aex-effect"),
            });
        let recorded = std::mem::replace(&mut *ctx.encoder, fresh);
        gpu.queue().submit([recorded.finish()]);
        let data = readback
            .map()
            .wait_mapped(&gpu)
            .map_err(|e| format!("input readback: {e}"))?;
        let deep = self.caps.deep_color && (params.sixteen_bpc || params.float);
        let depth = if deep { Depth::Sixteen } else { Depth::Eight };
        let mut frame_in = Vec::new();
        data.with_rows(|rows, stride| {
            convert::to_frame(
                rows,
                stride,
                working,
                input.alpha,
                [w, h],
                depth,
                &mut frame_in,
            );
        })
        .map_err(|e| format!("input readback: {e}"))?;
        let s = input.pixel_scale;
        let rate = params.frame_rate;
        let at = FrameTime {
            time: (params.time.as_seconds() * f64::from(rate.num)).round() as i32,
            step: rate.den as i32,
            scale: rate.num,
        };
        let frame = Frame {
            width: w,
            height: h,
            depth,
            scale: 1.0 / s,
        };
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        params.effect.path.as_str().hash(&mut hasher);
        let out = self.plugin.render(
            hasher.finish(),
            at,
            &self.values(params, s),
            frame,
            &frame_in,
        )?;
        let mut image = ctx.allocate(input.rect, s).map_err(|e| e.to_string())?;
        let mut upload = Vec::new();
        convert::from_frame(&out, depth, [w, h], image.texture.format(), &mut upload);
        transfer::upload_texture(&gpu, &image.texture, region, &upload)
            .map_err(|e| format!("output upload: {e}"))?;
        image.alpha = ImageAlpha::Premultiplied;
        Ok(image)
    }
}

impl Effect for AexEffect {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        _output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        match self.render_cpu(ctx, params, input) {
            Ok(image) => Ok(image),
            Err(e) => {
                tracing::warn!("{}: {e}", self.def.name);
                Ok(input.clone())
            }
        }
    }
}
