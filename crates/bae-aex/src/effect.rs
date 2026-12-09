//! An AE effect as a BAE render effect (spec §2.6): each frame is read back,
//! rendered by the plug-in in its runner process, and uploaded again.
//!
//! A plug-in that crashes or hangs takes only its runner down: the frame
//! passes its input through, the user is told, and the runner starts again
//! on the next frame. Three crashes within a minute disable the effect for
//! the session, as AE does.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use bae_aex_host::caps::EffectCaps;
use bae_aex_host::ipc::{
    Depth, Frame, FrameTime, IDENTITY, LayerInfo, LayerKind, LayerTime, OtherFrame, PreRendered,
    Rect, Runner, RunnerError,
};
use bae_aex_host::params::{ParamDescriptor, ParamKind, ParamValue};
use bae_gpu::transfer::{self, MappedReadback, TextureReadback, TextureRegion};
use bae_gpu::wgpu;
use bae_model::{EffectDef, Time, Value};
use bae_plugin::{Notice, NoticeKind, Notices};
use bae_render::effect::LayerDependency;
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
            if let Err(e) = runner.load(&self.path, self.effect) {
                state.disabled = true;
                self.notice(NoticeKind::LoadFailed, e.to_string());
                return Err(e.to_string());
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
            to_world: params
                .scene
                .map_or(IDENTITY, |s| s.world.to_cols_array_2d()),
            kind: match params.layer_kind {
                bae_render::effect::LayerKind::Av => LayerKind::Av,
                bae_render::effect::LayerKind::Text => LayerKind::Text,
                bae_render::effect::LayerKind::Shape => LayerKind::Shape,
                bae_render::effect::LayerKind::Model => LayerKind::Model,
            },
            id: Self::layer_id(params),
        }
    }

    /// An id of the effect's layer (its path's hash; 0 is no layer in AE).
    fn layer_id(params: &EffectParams<'_>) -> u32 {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        params
            .effect
            .path
            .parent()
            .and_then(|p| p.parent())
            .hash(&mut h);
        (h.finish() as u32).max(1)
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
    fn pre_render(&self, params: &EffectParams<'_>, input: IRect) -> Result<PreRendered, String> {
        let frame = Frame {
            width: input.width(),
            height: input.height(),
            origin: [input.x0, input.y0],
            depth: self.depth(params),
            scale: params.scale,
            output: Rect::default(),
            layer: Self::layer(params),
            linear: params.linear,
        };
        let values = self.values(params, 1.0 / params.scale);
        self.plugin
            .with_runner(|r| r.bounds(params.seed, Self::at(params), &values, frame))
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

    /// `image`'s pixels as an AE frame at `depth`: its texel size and where
    /// it starts in AE's layer pixels. Submits what the frame recorded so
    /// far.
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
        let mapped = Self::map_back(ctx, input)?;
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
        // The layer at the other times the plug-in asks for, which BAE
        // rendered for it (`layer_dependencies`).
        let mut others = Vec::new();
        if self.caps.smart_render {
            for t in self.pre_render(params, input_rect)?.times {
                let image = Self::layer_at(params, t)
                    .and_then(|d| ctx.effect_layer(&d).cloned())
                    .ok_or_else(|| format!("the layer at {} s was not rendered", t.seconds()))?;
                let back = Self::read_back(ctx, &image, depth)?;
                others.push((
                    OtherFrame {
                        at: t,
                        width: back.size[0],
                        height: back.size[1],
                        origin: back.origin,
                    },
                    back.pixels,
                ));
            }
        }
        let mut image = ctx
            .allocate(
                IRect::new(
                    (f64::from(out.x0) * s).round() as i32,
                    (f64::from(out.y0) * s).round() as i32,
                    (f64::from(out.x1) * s).round() as i32,
                    (f64::from(out.y1) * s).round() as i32,
                ),
                s,
            )
            .map_err(|e| e.to_string())?;
        let [ow, oh] = image.texel_size();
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
        let others: Vec<(OtherFrame, &[u8])> =
            others.iter().map(|(o, p)| (*o, p.as_slice())).collect();
        let (alpha, out_format) = (input.alpha, image.texture.format());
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
        match self.pre_render(params, input) {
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

    /// The effect's layer at the other times a SmartFX plug-in checks it
    /// out at (an echo, a motion analysis): BAE renders them first.
    fn layer_dependencies(&self, params: &EffectParams<'_>) -> Vec<LayerDependency> {
        if !self.caps.smart_render {
            return Vec::new();
        }
        let s = params.scale;
        let b = params.layer_bounds;
        let input = IRect::new(
            (f64::from(b.x0) * s).floor() as i32,
            (f64::from(b.y0) * s).floor() as i32,
            (f64::from(b.x1) * s).ceil() as i32,
            (f64::from(b.y1) * s).ceil() as i32,
        );
        match self.pre_render(params, input) {
            Ok(p) => p
                .times
                .into_iter()
                .filter_map(|t| Self::layer_at(params, t))
                .collect(),
            Err(e) => {
                tracing::warn!("{}: {e}", self.def.name);
                Vec::new()
            }
        }
    }

    /// Plug-ins get their whole input, as in AE.
    fn required_input(
        &self,
        _params: &EffectParams<'_>,
        _output: IRect,
        available: IRect,
    ) -> IRect {
        available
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
