//! Declarative WGSL effects on the GPU (spec §11): [`DeclarativeEffect`]
//! implements `bae_render::Effect`, the same trait as the built-in effects of
//! 07, so the render graph runs plugin effects and built-ins the same way.
//!
//! Per frame the effect evaluates its parameters (no allocation beyond the
//! uniform buffers), decides identity and ROI from the manifest expressions,
//! and records one compute dispatch per pass into the frame's encoder.
//! Pipelines are compiled once per working format and cached in the effect;
//! they are freed when the last `Arc` of the effect is dropped (plugin unload).

use std::borrow::Cow;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock};

use bae_gpu::{GpuContext, draws, wgpu};
use bae_model::{EffectDef, Value, effect::PointDefaultSpace};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, ImageAlpha, RenderEffect, RenderError,
};
use parking_lot::Mutex;

use crate::diag::Diagnostic;
use crate::expr::{Expr, ExprEnv};
use crate::manifest::{EffectDecl, EffectFlag, ParamType, ShaderStyle, TextureFormat, TextureRect};
use crate::package::{EffectPackage, Package, PackageSource};
use crate::wgsl::{self, Source, SourceFile, UniformLayout, WorkingFormat};

mod chain;
pub use chain::{PixelFunction, render as render_chain};

/// One numeric parameter as the effect packs it.
#[derive(Clone, Debug)]
struct Slot {
    id: u32,
    ty: ParamType,
    default: [f64; 4],
    point_space: PointDefaultSpace,
    range: Option<[f64; 2]>,
    choices: usize,
}

/// A declarative WGSL effect (manifest + shaders), ready to render.
pub struct DeclarativeEffect {
    def: EffectDef,
    shader: Arc<Shader>,
    slots: Vec<Slot>,
    /// Index into `slots` for every scalar key, in [`Expr::parse`] key order.
    scalar_slots: Vec<usize>,
    identity: Option<Expr>,
    /// Nanoseconds a pixel, for effects that can take long.
    cost: Option<Expr>,
    /// Of each pass.
    when: Vec<Option<Expr>>,
    /// Read margins `[left, top, right, bottom]`.
    margins: [Option<Expr>; 4],
    canvas_size: Option<[Expr; 2]>,
    whole_input: bool,
    grows: bool,
    /// Its shaders read the frame's time (`frame.time`, `frame.frame_index`).
    timed: bool,
    /// Can be drawn in one pass with others ([`chain`]).
    joins: bool,
    programs: Mutex<Vec<Arc<ProgramSlot>>>,
}

// Only the immutable shader inputs have to travel to a compiler thread.
struct Shader {
    decl: EffectDecl,
    files: Vec<SourceFile>,
    sources: Vec<Source>,
}

struct ProgramSlot {
    device: wgpu::Device,
    format: wgpu::TextureFormat,
    /// [`draws::pays`].
    draws: bool,
    result: OnceLock<Result<Arc<GpuProgram>, String>>,
    redraw: Mutex<bool>,
}

impl ProgramSlot {
    fn compile(&self, shader: &Shader, name: &str) -> Result<Arc<GpuProgram>, RenderError> {
        let result = self.result.get_or_init(|| {
            GpuProgram::build(shader, name, &self.device, self.format, self.draws).map(Arc::new)
        });
        let redraw = std::mem::take(&mut *self.redraw.lock());
        if redraw {
            bae_gpu::warm_up::request_redraw();
        }
        result.clone().map_err(RenderError::Pipeline)
    }
}

impl std::fmt::Debug for DeclarativeEffect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeclarativeEffect")
            .field("match_name", &self.def.match_name)
            .finish_non_exhaustive()
    }
}

/// Makes an image over a rectangle at a pixel scale in a format, one that is
/// only drawn into if the last argument says so.
pub type Allocate<'a> =
    dyn FnMut(IRect, f64, wgpu::TextureFormat, bool) -> Result<GpuImage, RenderError> + 'a;

impl DeclarativeEffect {
    /// Builds the effect from a validated WGSL package entry. Shaders and
    /// expressions were checked by [`Package::load`]; GPU pipelines are
    /// created on first use (or [`DeclarativeEffect::prewarm`]).
    fn new(effect: &EffectPackage) -> Self {
        let decl = effect.decl.clone();
        let slots: Vec<Slot> = decl
            .params
            .iter()
            .filter(|p| p.ty.wgsl_type().is_some())
            .map(|p| {
                let n = p.default_numbers();
                let mut default = [0.0; 4];
                default[..n.len().min(4)].copy_from_slice(&n[..n.len().min(4)]);
                Slot {
                    id: p.id,
                    ty: p.ty,
                    default,
                    point_space: if p.is_relative_point() {
                        PointDefaultSpace::LayerFraction
                    } else {
                        PointDefaultSpace::Pixels
                    },
                    range: matches!(p.ty, ParamType::Float | ParamType::Int)
                        .then(|| p.valid_range()),
                    choices: p.choices.as_ref().map_or(0, Vec::len),
                }
            })
            .collect();
        let scalar_keys: Vec<&str> = decl
            .params
            .iter()
            .filter(|p| p.ty.is_scalar())
            .map(|p| p.key.as_str())
            .collect();
        let scalar_slots = decl
            .params
            .iter()
            .filter(|p| p.ty.is_scalar())
            .map(|p| {
                slots
                    .iter()
                    .position(|s| s.id == p.id)
                    .expect("scalar parameters have slots")
            })
            .collect();
        let parse = |src: &str| Expr::parse(src, &scalar_keys).expect("validated at load");
        let identity = decl.identity_when.as_deref().map(parse);
        let cost = decl.cost.as_deref().map(parse);
        let when = decl.passes.iter().map(|p| p.when.as_deref().map(parse));
        let when = when.collect();
        let (margins, grows) = match &decl.roi {
            Some(roi) => (roi.margin_sources().map(|m| m.map(parse)), roi.grows),
            None => ([None, None, None, None], false),
        };
        let whole_input = decl.roi.as_ref().is_some_and(|r| r.whole_input);
        let canvas_size = decl
            .roi
            .as_ref()
            .and_then(|r| r.size.as_ref())
            .map(|[w, h]| [parse(w), parse(h)]);
        let shader = Shader {
            sources: wgsl::sources(&decl),
            decl,
            files: effect.shader_files.clone(),
        };
        Self {
            def: effect.def.clone(),
            timed: effect.shader_files.iter().any(|f| reads_time(&f.text)),
            joins: Self::joins(&shader),
            shader: Arc::new(shader),
            slots,
            scalar_slots,
            canvas_size,
            whole_input,
            identity,
            cost,
            when,
            margins,
            grows,
            programs: Mutex::new(Vec::new()),
        }
    }

    /// All declarative effects of a loaded package.
    pub fn from_package(package: &Package) -> Vec<Arc<Self>> {
        package
            .effects
            .iter()
            .filter(|e| e.decl.implementation == crate::manifest::EffectImplementation::Wgsl)
            .map(|e| Arc::new(Self::new(e)))
            .collect()
    }

    /// Built-in effects authored as declarative packages embedded in the
    /// binary (spec §19), e.g. `MemorySource::new("builtin:bae.effects")
    /// .with_file("bae-plugin.toml", include_str!(...))`.
    ///
    /// The package id must be first-party (`bae.*`). The definitions are those
    /// of built-ins: `plugin` is `None` (so `EffectRegistry::unregister_plugin`
    /// never removes them and projects never show them as missing), and the
    /// `match_name` is the effect's first `ae_match_names` entry when it has one
    /// (AE projects map 1:1), else `<plugin-id>/<effect-id>`.
    pub fn load_builtin(source: &dyn PackageSource) -> Result<Vec<Arc<Self>>, Vec<Diagnostic>> {
        let package = Package::load(source)?;
        if !crate::id::is_first_party(package.id()) {
            return Err(vec![Diagnostic::error(
                crate::manifest::MANIFEST_FILE,
                format!(
                    "built-in packages must use a first-party id (bae.*), not `{}`",
                    package.id()
                ),
            )]);
        }
        Ok(package
            .effects
            .iter()
            .filter(|e| e.decl.implementation == crate::manifest::EffectImplementation::Wgsl)
            .map(|e| {
                let mut fx = Self::new(e);
                fx.def.plugin = None;
                if let Some(ae) = e.decl.ae_match_names.first() {
                    fx.def.match_name = ae.clone();
                    for param in &mut fx.def.params {
                        param.match_name = Some(format!("{ae}-{:04}", param.id));
                    }
                }
                Arc::new(fx)
            })
            .collect())
    }

    /// The manifest declaration.
    pub fn decl(&self) -> &EffectDecl {
        &self.shader.decl
    }

    /// Compiles the pipelines for `format` ahead of the first frame.
    pub fn prewarm(
        &self,
        gpu: &GpuContext,
        format: wgpu::TextureFormat,
    ) -> Result<(), RenderError> {
        self.program(gpu, format).map(|_| ())
    }

    /// Number of compiled pipeline sets (one per working format used).
    pub fn compiled_formats(&self) -> usize {
        self.programs
            .lock()
            .iter()
            .filter(|slot| matches!(slot.result.get(), Some(Ok(_))))
            .count()
    }

    fn program(
        &self,
        gpu: &GpuContext,
        format: wgpu::TextureFormat,
    ) -> Result<Arc<GpuProgram>, RenderError> {
        let mut programs = self.programs.lock();
        let interactive = bae_render::is_interactive_thread();
        // Preview must see a completed error on redraw. Only a worker may
        // replace that attempt, and a new device needs its own pipelines.
        programs.retain(|slot| {
            let retry =
                !interactive && slot.format == format && matches!(slot.result.get(), Some(Err(_)));
            &slot.device == gpu.device() && !retry
        });
        let slot = if let Some(slot) = programs.iter().find(|s| s.format == format) {
            if let Some(result) = slot.result.get() {
                return result.clone().map_err(RenderError::Pipeline);
            }
            if interactive {
                // An export or a project warm-up can own the build. Subscribe
                // before checking again so completion cannot race the redraw.
                let mut redraw = slot.redraw.lock();
                if let Some(result) = slot.result.get() {
                    return result.clone().map_err(RenderError::Pipeline);
                }
                *redraw = true;
                return Err(bae_render::warming_up("a declarative effect pipeline"));
            }
            slot.clone()
        } else {
            let slot = Arc::new(ProgramSlot {
                device: gpu.device().clone(),
                format,
                draws: draws::pays(gpu),
                result: OnceLock::new(),
                redraw: Mutex::new(interactive),
            });
            programs.push(slot.clone());
            slot
        };

        // Only workers and exports may wait for a build already in progress.
        if !interactive {
            drop(programs);
            return slot.compile(&self.shader, &self.def.match_name);
        }
        let shader = self.shader.clone();
        let name = self.def.match_name.clone();
        let worker = slot.clone();
        if let Err(error) = std::thread::Builder::new()
            .name("bae-wgsl-compile".into())
            .spawn(move || {
                bae_gpu::warm_up::lower_priority();
                if let Err(error) = worker.compile(&shader, &name) {
                    tracing::warn!("effect {name}: {error}");
                }
            })
        {
            // The new slot is still private under the programs lock.
            return slot
                .result
                .get_or_init(|| Err(error.to_string()))
                .clone()
                .map_err(RenderError::Pipeline);
        }
        Err(bae_render::warming_up("a declarative effect pipeline"))
    }

    /// Evaluates every numeric parameter at the frame (render-pixel units).
    fn evaluate(&self, params: &EffectParams<'_>, layer: IRect) -> Values {
        let scale = params.scale;
        let layer_size = [
            f64::from(layer.width()) / scale,
            f64::from(layer.height()) / scale,
        ];
        let mut slots = Vec::with_capacity(self.slots.len());
        for s in &self.slots {
            let v = params.value(s.id);
            let num = |v: Option<&Value>| match v {
                Some(Value::Float(x)) => Some(*x),
                Some(Value::Int(i)) => Some(*i as f64),
                Some(Value::Bool(b)) => Some(f64::from(u8::from(*b))),
                _ => None,
            };
            let clamp = |x: f64| match s.range {
                Some([lo, hi]) => x.clamp(lo, hi),
                None => x,
            };
            let x = match s.ty {
                ParamType::Float | ParamType::Angle => {
                    [clamp(num(v).unwrap_or(s.default[0])), 0.0, 0.0, 0.0]
                }
                ParamType::Int => [clamp(num(v).unwrap_or(s.default[0]).round()), 0.0, 0.0, 0.0],
                // An obsolete effect that is drawn by this one may ask for a
                // third state, 2 (`bae-effects`, `obsolete`): no checkbox has it.
                ParamType::Checkbox if matches!(v, Some(Value::Int(2))) => [2.0, 0.0, 0.0, 0.0],
                ParamType::Checkbox => [
                    f64::from(u8::from(num(v).unwrap_or(s.default[0]) != 0.0)),
                    0.0,
                    0.0,
                    0.0,
                ],
                ParamType::Popup => {
                    let i = num(v).unwrap_or(s.default[0]).round();
                    [i.clamp(1.0, s.choices.max(1) as f64), 0.0, 0.0, 0.0]
                }
                ParamType::Color => match v {
                    Some(Value::Color(c)) => *c,
                    _ => s.default,
                },
                ParamType::Point | ParamType::Point3d => {
                    let p = match v {
                        Some(Value::Vec2([x, y])) => [*x, *y, 0.0],
                        Some(Value::Vec3([x, y, z])) => [*x, *y, *z],
                        _ => {
                            let [x, y] = s
                                .point_space
                                .layer_pixels([s.default[0], s.default[1]], layer_size);
                            [x, y, s.default[2]]
                        }
                    };
                    // Layer pixels → render pixels.
                    [p[0] * scale, p[1] * scale, p[2] * scale, 0.0]
                }
                _ => [0.0; 4],
            };
            slots.push(x);
        }
        Values {
            slots,
            own: Vec::new(),
            scale,
            aspect: f64::from(layer.width()) / f64::from(layer.height().max(1)),
        }
    }

    fn env<'a>(&'a self, values: &'a Values) -> Env<'a> {
        Env {
            effect: self,
            values,
        }
    }

    fn is_identity(&self, values: &Values) -> bool {
        self.identity
            .as_ref()
            .is_some_and(|e| e.is_true(&self.env(values)))
    }

    /// Read margins `[left, top, right, bottom]` in render pixels.
    fn margins(&self, values: &Values) -> [i32; 4] {
        let env = self.env(values);
        self.margins.each_ref().map(|m| match m {
            Some(e) => (e.eval(&env).max(0.0) * values.scale).ceil().min(1e6) as i32,
            None => 0,
        })
    }

    fn canvas(&self, values: &Values, input: IRect) -> Option<IRect> {
        let size = self.canvas_size.as_ref()?;
        let [w, h] = size.each_ref().map(|dim| {
            (dim.eval(&self.env(values)) * values.scale)
                .round()
                .clamp(1., i32::MAX as f64) as i32
        });
        Some(IRect::new(
            input.x0,
            input.y0,
            input.x0.saturating_add(w),
            input.y0.saturating_add(h),
        ))
    }

    /// The rects of a frame: output and intermediates.
    fn plan(&self, values: &Values, output_roi: IRect) -> Plan {
        let [l, t, r, b] = self.margins(values);
        let input_rect = IRect::new(
            output_roi.x0 - l,
            output_roi.y0 - t,
            output_roi.x1 + r,
            output_roi.y1 + b,
        );
        let textures = if self.shader.decl.shader_style() == ShaderStyle::Compute {
            self.shader
                .decl
                .textures
                .iter()
                .map(|t| match t.rect {
                    TextureRect::Output => output_roi,
                    TextureRect::Input => input_rect,
                })
                .collect()
        } else {
            Vec::new()
        };
        Plan {
            output: output_roi,
            textures,
        }
    }

    /// Records the passes in `ctx`; the output.
    fn encode_in(
        &self,
        ctx: &mut EncodeContext<'_>,
        program: &Arc<GpuProgram>,
        values: &Values,
        frame: &FrameInfo,
        input: &GpuImage,
        plan: &Plan,
    ) -> Result<GpuImage, RenderError> {
        let (gpu, format, grid) = (ctx.gpu.clone(), ctx.format, frame.pixel_scale);
        let running = self.running(program, values);
        let mut allocate = |rect, grid, f, drawn| {
            if drawn {
                ctx.allocate_drawn(rect, grid, f)
            } else if f == format {
                ctx.allocate(rect, grid)
            } else {
                create_image(&gpu, rect, grid, f)
            }
        };
        let (output, textures) =
            self.targets(program, &running, plan, grid, format, &mut allocate)?;
        self.encode(
            &gpu, ctx, program, &running, values, frame, input, &output, &textures,
        )?;
        Ok(output)
    }

    /// The images the passes write: the output and the intermediate ones.
    fn targets(
        &self,
        program: &Arc<GpuProgram>,
        running: &[bool],
        plan: &Plan,
        grid: f64,
        format: wgpu::TextureFormat,
        allocate: &mut Allocate<'_>,
    ) -> Result<(GpuImage, Vec<GpuImage>), RenderError> {
        let mut image = |target, rect: IRect, f| {
            let drawn = f == format && self.draws(program, running, target, rect);
            allocate(pixel_rect(rect, grid), grid, f, drawn)
        };
        let output = image(PassTarget::Output, plan.output, format)?;
        let textures = self.shader.decl.textures.iter().zip(&plan.textures);
        let textures = textures.enumerate().map(|(k, (t, rect))| {
            let f = texture_format(t.format, format);
            image(PassTarget::Texture(k), *rect, f)
        });
        Ok((output, textures.collect::<Result<_, _>>()?))
    }

    /// Which passes run with these parameters.
    fn running(&self, program: &GpuProgram, values: &Values) -> Vec<bool> {
        (0..program.passes.len())
            .map(|i| {
                let when = self.when.get(i).and_then(Option::as_ref);
                when.is_none_or(|e| e.is_true(&self.env(values)))
            })
            .collect()
    }

    /// Whether `target`, over `rect` in render pixels, is drawn by the one
    /// pass that writes it, instead of computed.
    fn draws(
        &self,
        program: &Arc<GpuProgram>,
        running: &[bool],
        target: PassTarget,
        rect: IRect,
    ) -> bool {
        let passes = program.passes.iter().zip(running).enumerate();
        let mut writers = passes.filter(|(_, (pass, runs))| **runs && pass.target == target);
        let (Some((i, _)), None) = (writers.next(), writers.next()) else {
            return false;
        };
        let [w, h] = rect.size();
        // (What has a cost can be computed in parts.)
        self.cost.is_none()
            && draws::wanted(
                program,
                u64::from(w) * u64::from(h),
                move |program| Some(&program.passes[i].drawn.as_ref()?.made),
                move |program| program.passes[i].drawn.as_ref()?.compile(&program.device),
            )
    }

    /// Records the passes `running`. `targets` are the output image and one per
    /// intermediate texture (in manifest order), already allocated with the
    /// rects of [`Plan`].
    #[allow(clippy::too_many_arguments)]
    fn encode(
        &self,
        gpu: &GpuContext,
        work: &mut dyn Work,
        program: &GpuProgram,
        running: &[bool],
        values: &Values,
        frame: &FrameInfo,
        input: &GpuImage,
        output: &GpuImage,
        textures: &[GpuImage],
    ) -> Result<(), RenderError> {
        let device = gpu.device();
        let passes = || {
            let passes = program.passes.iter().enumerate();
            passes.filter(|(i, _)| running[*i])
        };
        for (_, pass) in passes() {
            if let Err(why) = &pass.pipeline {
                return Err(RenderError::Pipeline(why.clone()));
            }
        }
        if !passes().any(|(_, pass)| pass.target == PassTarget::Output) {
            return Err(RenderError::Other(
                "no pass that writes `output` has a true `when`".into(),
            ));
        }
        // Written with the frame's other parameters, right before the part they
        // are in is submitted.
        let uniforms = gpu.uniforms();
        let mut params_at = None;
        if let Some(layout) = &program.params {
            let mut bytes = vec![0u8; layout.buffer_size() as usize];
            for ((slot, v), &offset) in self
                .slots
                .iter()
                .zip(&values.slots)
                .zip(&program.param_offsets)
            {
                pack_param(&mut bytes, offset as usize, slot.ty, v);
            }
            for (own, &offset) in values.own.iter().zip(&program.own_offsets) {
                let field = &mut bytes[offset as usize..];
                let size = own.len().min(field.len());
                field[..size].copy_from_slice(&own[..size]);
            }
            params_at = Some((uniforms.push(&bytes), layout.buffer_size()));
        }
        let mut src_bytes = vec![0u8; program.sources.buffer_size() as usize];
        for (i, src) in self.shader.sources.iter().enumerate() {
            let image = match src {
                Source::Input => Some(input),
                Source::Texture(name) => self
                    .shader
                    .decl
                    .textures
                    .iter()
                    .position(|t| &t.name == name)
                    .map(|k| &textures[k]),
                Source::To | Source::LayerParam(_) => None,
            };
            if let Some(image) = image {
                let o = program.source_offsets[i] as usize;
                let rect = render_rect(image.rect, frame.pixel_scale);
                put_i32s(&mut src_bytes, o, &[rect.x0, rect.y0, rect.x1, rect.y1]);
                let map = [
                    f64::from(image.rect.x0) / frame.pixel_scale,
                    f64::from(image.rect.y0) / frame.pixel_scale,
                    frame.pixel_scale / image.pixel_scale,
                ];
                for (k, x) in map.into_iter().enumerate() {
                    src_bytes[o + 16 + 4 * k..o + 20 + 4 * k]
                        .copy_from_slice(&(x as f32).to_le_bytes());
                }
                let [width, height] = image.texel_size();
                put_i32s(&mut src_bytes, o + 32, &[width as i32, height as i32]);
            }
        }
        let sources_at = uniforms.push(&src_bytes);
        let cost = self.cost.as_ref().filter(|_| work.has_parts());
        let cost = cost.map(|e| e.eval(&self.env(values)));
        let pace = bae_gpu::Pace::default();
        let mut cpass = None;
        for (index, pass) in passes() {
            let target = match pass.target {
                PassTarget::Output => output,
                PassTarget::Texture(k) => &textures[k],
            };
            let target_rect = render_rect(target.rect, frame.pixel_scale);
            let Ok(pipeline) = &pass.pipeline else {
                continue;
            };
            if target_rect.is_empty() {
                continue;
            }
            let usage = target.texture.usage();
            let drawn = (pass.drawn.as_ref())
                .filter(|_| !usage.contains(wgpu::TextureUsages::STORAGE_BINDING))
                .and_then(|drawn| drawn.made.get());
            // Only the result is rounded, not a step on the way.
            let mut frame = *frame;
            if pass.target != PassTarget::Output {
                frame.flags &= !wgsl::FRAME_WHOLE;
            }
            let mut entries = vec![wgpu::BindGroupEntry {
                binding: wgsl::BINDING_SOURCES,
                resource: uniforms.binding(sources_at, program.sources.buffer_size()),
            }];
            if drawn.is_none() {
                entries.push(wgpu::BindGroupEntry {
                    binding: wgsl::BINDING_OUT,
                    resource: wgpu::BindingResource::TextureView(&target.view),
                });
            }
            if let Some((at, size)) = params_at {
                entries.push(wgpu::BindGroupEntry {
                    binding: wgsl::BINDING_PARAMS,
                    resource: uniforms.binding(at, size),
                });
            }
            for (i, src) in self.shader.sources.iter().enumerate() {
                let view = match src {
                    Source::Input => &input.view,
                    Source::Texture(name) => {
                        let k = self
                            .shader
                            .decl
                            .textures
                            .iter()
                            .position(|t| &t.name == name);
                        match k {
                            Some(k) if pass.target != PassTarget::Texture(k) => &textures[k].view,
                            _ => &program.placeholder,
                        }
                    }
                    Source::To | Source::LayerParam(_) => &program.placeholder,
                };
                entries.push(wgpu::BindGroupEntry {
                    binding: wgsl::BINDING_FIRST_SOURCE + i as u32,
                    resource: wgpu::BindingResource::TextureView(view),
                });
            }
            // Per band: the last one.
            let frame_entry = entries.len();
            let rows = cost.map_or(i32::MAX, |ns| {
                let row = ns * f64::from(target_rect.width());
                let rows = (PART_NANOSECONDS / row.max(1.0)) as u32;
                rows.max(1).next_multiple_of(pass.workgroup[1]) as i32
            });
            let mut y = target_rect.y0;
            while y < target_rect.y1 {
                let mut band = target_rect;
                band.y0 = y;
                band.y1 = y.saturating_add(rows).min(target_rect.y1);
                y = band.y1;
                let first_row = band.y0 - target_rect.y0;
                let bytes = frame.pack(&program.frame, band, first_row, values.scale, index as u32);
                entries.truncate(frame_entry);
                entries.push(wgpu::BindGroupEntry {
                    binding: wgsl::BINDING_FRAME,
                    resource: uniforms.binding(uniforms.push(&bytes), bytes.len() as u64),
                });
                let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("bae-plugin pass"),
                    layout: drawn.map_or(&pass.layout, |drawn| &drawn.layout),
                    entries: &entries,
                });
                let [w, h] = band.size();
                if let Some(drawn) = drawn {
                    cpass = None;
                    let (label, view) = (&self.def.match_name, &target.view);
                    let encoder = work.encoder();
                    draws::draw(
                        encoder,
                        label,
                        &drawn.pipeline,
                        &bind_group,
                        &[],
                        view,
                        [w, h],
                    );
                    continue;
                }
                let open = cpass.get_or_insert_with(|| {
                    work.encoder()
                        .begin_compute_pass(&wgpu::ComputePassDescriptor {
                            label: Some(self.def.match_name.as_str()),
                            timestamp_writes: None,
                        })
                        .forget_lifetime()
                });
                open.set_pipeline(pipeline);
                open.set_bind_group(0, &bind_group, &[]);
                open.dispatch_workgroups(
                    w.div_ceil(pass.workgroup[0]),
                    h.div_ceil(pass.workgroup[1]),
                    1,
                );
                if band != target_rect {
                    cpass = None;
                    work.flush_part(&pace)?;
                }
            }
        }
        Ok(())
    }

    /// Renders with explicit GPU objects instead of an `EncodeContext`
    /// (tests, benchmarks and hosts without the render graph). The calling
    /// thread submits `encoder`, after [`GpuContext::flush_writes`]. `allocate`
    /// creates an image covering a full-resolution rectangle at a pixel scale
    /// in a format, one that is only drawn into if the last argument says so.
    /// `output_roi` is in render pixels.
    #[allow(clippy::too_many_arguments)]
    pub fn render_with(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        format: wgpu::TextureFormat,
        allocate: &mut Allocate<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let grid = pixel_scale(params, input);
        let layer = if self.whole_input {
            render_rect(input.rect, grid)
        } else {
            layer_rect(params, input, grid)
        };
        let values = self.evaluate(params, layer);
        if self.is_identity(&values) {
            return Ok(input.clone());
        }
        let program = self.program(gpu, format)?;
        let plan = self.plan(&values, output_roi);
        let running = self.running(&program, &values);
        let (output, textures) = self.targets(&program, &running, &plan, grid, format, allocate)?;
        let mut frame = FrameInfo::new(params, layer, grid, input.alpha);
        if let Some(canvas) = self.canvas(&values, layer) {
            frame.output_rect = canvas;
        }
        self.encode(
            gpu, encoder, &program, &running, &values, &frame, input, &output, &textures,
        )?;
        Ok(output)
    }
}

impl Effect for DeclarativeEffect {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn varies_with_time(&self, _params: &EffectParams<'_>) -> bool {
        self.timed
    }

    fn keeps_opaque(&self, _instance: &RenderEffect) -> bool {
        self.shader.decl.has_flag(EffectFlag::KeepsAlpha)
    }

    fn per_pixel(&self, _params: &EffectParams<'_>) -> Option<&dyn std::any::Any> {
        self.joins.then_some(self)
    }

    fn render_chain(
        &self,
        ctx: &mut EncodeContext<'_>,
        chain: &[(&dyn std::any::Any, EffectParams<'_>)],
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<Option<GpuImage>, RenderError> {
        chain::render(ctx, chain, input, output_roi)
    }

    fn output_bounds(&self, params: &EffectParams<'_>, input: IRect) -> IRect {
        let values = self.evaluate(params, input);
        if self.is_identity(&values) {
            return input;
        }
        if let Some(canvas) = self.canvas(&values, input) {
            return canvas;
        }
        // Layer bounds are not in EffectParams yet (R04-11): the input
        // extent is the layer's own extent for the first effect, whatever the
        // manifest's `extent`.
        if self.grows {
            let [l, t, r, b] = self.margins(&values);
            // Content read from the left spreads to the right, and so on.
            IRect::new(input.x0 - r, input.y0 - b, input.x1 + l, input.y1 + t)
        } else {
            input
        }
    }

    fn required_input(&self, params: &EffectParams<'_>, output: IRect, available: IRect) -> IRect {
        if self.whole_input
            && !output.is_empty()
            && !self.is_identity(&self.evaluate(params, available))
        {
            available
        } else {
            self.input_roi(params, output).intersect(&available)
        }
    }

    fn input_roi(&self, params: &EffectParams<'_>, output_roi: IRect) -> IRect {
        let values = self.evaluate(params, output_roi);
        if self.is_identity(&values) {
            return output_roi;
        }
        if self.whole_input && !params.layer_bounds.is_empty() && !output_roi.is_empty() {
            return render_rect(params.layer_bounds, 1. / params.scale);
        }
        let [l, t, r, b] = self.margins(&values);
        IRect::new(
            output_roi.x0 - l,
            output_roi.y0 - t,
            output_roi.x1 + r,
            output_roi.y1 + b,
        )
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let grid = pixel_scale(params, input);
        let layer = if self.whole_input {
            render_rect(input.rect, grid)
        } else {
            layer_rect(params, input, grid)
        };
        let values = self.evaluate(params, layer);
        if self.is_identity(&values) {
            return Ok(input.clone());
        }
        let format = ctx.format;
        let gpu = ctx.gpu.clone();
        let program = self.program(&gpu, format)?;
        let plan = self.plan(&values, output_roi);
        let mut frame = FrameInfo::new(params, layer, grid, input.alpha);
        if let Some(canvas) = self.canvas(&values, layer) {
            frame.output_rect = canvas;
        }
        self.encode_in(ctx, &program, &values, &frame, input, &plan)
    }
}

/// What a submission of an effect with a `cost` takes an Apple M4; slower GPUs
/// take several times as long, and Windows resets one after two seconds.
const PART_NANOSECONDS: f64 = 40e6;

/// Where the passes go: a frame of the renderer, or a plain encoder.
trait Work {
    fn encoder(&mut self) -> &mut wgpu::CommandEncoder;
    /// Whether it can submit work in parts; a plain encoder keeps it whole.
    fn has_parts(&self) -> bool {
        false
    }
    fn flush_part(&mut self, _pace: &bae_gpu::Pace) -> Result<(), RenderError> {
        Ok(())
    }
}

impl Work for EncodeContext<'_> {
    fn encoder(&mut self) -> &mut wgpu::CommandEncoder {
        EncodeContext::encoder(self)
    }
    fn has_parts(&self) -> bool {
        true
    }
    fn flush_part(&mut self, pace: &bae_gpu::Pace) -> Result<(), RenderError> {
        EncodeContext::flush_part(self, pace)
    }
}

impl Work for wgpu::CommandEncoder {
    fn encoder(&mut self) -> &mut wgpu::CommandEncoder {
        self
    }
}

/// Evaluated numeric params (render-pixel units for points).
struct Values {
    aspect: f64,
    slots: Vec<[f64; 4]>,
    /// The bytes of [`EffectDecl::own_params`].
    own: Vec<Vec<u8>>,
    scale: f64,
}

struct Env<'a> {
    effect: &'a DeclarativeEffect,
    values: &'a Values,
}

impl ExprEnv for Env<'_> {
    fn input_aspect(&self) -> f64 {
        self.values.aspect
    }
    /// `index` counts the scalar parameters, as the expressions were parsed.
    fn param(&self, index: usize) -> f64 {
        self.values.slots[self.effect.scalar_slots[index]][0]
    }

    fn downsample(&self) -> [f64; 2] {
        [self.values.scale; 2]
    }
}

struct Plan {
    output: IRect,
    textures: Vec<IRect>,
}

fn pixel_scale(params: &EffectParams<'_>, input: &GpuImage) -> f64 {
    if params.layer_bounds.is_empty() {
        input.pixel_scale
    } else {
        1.0 / params.scale
    }
}

fn layer_rect(params: &EffectParams<'_>, input: &GpuImage, grid: f64) -> IRect {
    let rect = if params.layer_bounds.is_empty() {
        input.rect
    } else {
        params.layer_bounds
    };
    render_rect(rect, grid)
}

fn render_rect(r: IRect, scale: f64) -> IRect {
    let min = |value| (f64::from(value) / scale).floor() as i32;
    let max = |value| (f64::from(value) / scale).ceil() as i32;
    IRect::new(min(r.x0), min(r.y0), max(r.x1), max(r.y1))
}

fn pixel_rect(r: IRect, scale: f64) -> IRect {
    let px = |value| (f64::from(value) * scale).round() as i32;
    IRect::new(px(r.x0), px(r.y0), px(r.x1), px(r.y1))
}

/// Whether WGSL `source` names the time a shader can read (`BaeFrame`'s
/// `time` and `frame_index`): any such word counts, comments included.
fn reads_time(source: &str) -> bool {
    source
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|word| word == "time" || word == "frame_index")
}

/// Per-frame values of `BaeFrame` that do not depend on the pass.
#[derive(Clone, Copy)]
struct FrameInfo {
    output_rect: IRect,
    layer_bounds: IRect,
    pixel_scale: f64,
    time: f32,
    frame_index: i32,
    frame_rate: f32,
    time_step: f32,
    seed: u32,
    flags: u32,
}

impl FrameInfo {
    fn new(params: &EffectParams<'_>, layer: IRect, pixel_scale: f64, alpha: ImageAlpha) -> Self {
        let mut h = rustc_hash::FxHasher::default();
        params.effect.path.hash(&mut h);
        Self {
            output_rect: IRect::EMPTY,
            layer_bounds: layer,
            pixel_scale,
            time: params.time.as_seconds() as f32,
            frame_index: params.frame_rate.time_to_frame(params.time) as i32,
            frame_rate: params.frame_rate.as_f64() as f32,
            time_step: params.time_step.as_seconds() as f32,
            seed: h.finish() as u32,
            flags: frame_flags(params)
                | match alpha {
                    ImageAlpha::Premultiplied => 0,
                    ImageAlpha::Straight => wgsl::FRAME_INPUT_STRAIGHT,
                    ImageAlpha::Opaque => wgsl::FRAME_INPUT_OPAQUE,
                },
        }
    }

    fn pack(
        &self,
        layout: &UniformLayout,
        target: IRect,
        first_row: i32,
        scale: f64,
        pass: u32,
    ) -> Vec<u8> {
        let mut b = vec![0u8; layout.buffer_size() as usize];
        let output = if self.output_rect == IRect::EMPTY {
            target
        } else {
            self.output_rect
        };
        let mut rect = |name: &str, r: IRect| {
            if let Some(o) = layout.offset(name) {
                put_i32s(&mut b, o as usize, &[r.x0, r.y0, r.x1, r.y1]);
            }
        };
        rect("target_rect", target);
        rect("output_rect", output);
        rect("layer_bounds", self.layer_bounds);
        let mut f32s = |name: &str, v: &[f32]| {
            if let Some(o) = layout.offset(name) {
                for (k, x) in v.iter().enumerate() {
                    let o = o as usize + 4 * k;
                    b[o..o + 4].copy_from_slice(&x.to_le_bytes());
                }
            }
        };
        f32s("downsample", &[scale as f32, scale as f32]);
        f32s("time", &[self.time]);
        f32s("frame_rate", &[self.frame_rate]);
        f32s("time_step", &[self.time_step]);
        f32s("pixel_aspect", &[1.0]);
        let mut u32s = |name: &str, v: u32| {
            if let Some(o) = layout.offset(name) {
                b[o as usize..o as usize + 4].copy_from_slice(&v.to_le_bytes());
            }
        };
        u32s("flags", self.flags);
        u32s("seed", self.seed);
        u32s("pass_index", pass);
        u32s("frame_index", self.frame_index as u32);
        u32s("first_row", first_row as u32);
        b
    }
}

/// `BaeFrame.flags` for `params`.
fn frame_flags(params: &EffectParams<'_>) -> u32 {
    let mut flags = wgsl::FRAME_HIGH_QUALITY;
    if params.linear {
        flags |= wgsl::FRAME_LINEAR;
    }
    if params.purpose == bae_render::RenderPurpose::Final {
        flags |= wgsl::FRAME_FINAL;
    }
    if params.float {
        flags |= wgsl::FRAME_FLOAT;
    } else if params.sixteen_bpc {
        flags |= wgsl::FRAME_16_BPC;
    }
    if params.whole && !params.float {
        flags |= wgsl::FRAME_WHOLE;
    }
    flags
}

fn put_i32s(b: &mut [u8], offset: usize, v: &[i32]) {
    for (k, x) in v.iter().enumerate() {
        let o = offset + 4 * k;
        b[o..o + 4].copy_from_slice(&x.to_le_bytes());
    }
}

fn pack_param(b: &mut [u8], offset: usize, ty: ParamType, v: &[f64; 4]) {
    let mut put =
        |k: usize, bytes: [u8; 4]| b[offset + 4 * k..offset + 4 * k + 4].copy_from_slice(&bytes);
    match ty {
        ParamType::Float | ParamType::Angle => put(0, (v[0] as f32).to_le_bytes()),
        ParamType::Int => put(0, (v[0] as i32).to_le_bytes()),
        ParamType::Checkbox | ParamType::Popup => put(0, (v[0] as u32).to_le_bytes()),
        ParamType::Point => (0..2).for_each(|k| put(k, (v[k] as f32).to_le_bytes())),
        ParamType::Point3d => (0..3).for_each(|k| put(k, (v[k] as f32).to_le_bytes())),
        ParamType::Color => (0..4).for_each(|k| put(k, (v[k] as f32).to_le_bytes())),
        _ => {}
    }
}

fn texture_format(t: TextureFormat, working: wgpu::TextureFormat) -> wgpu::TextureFormat {
    match t {
        TextureFormat::Working => working,
        TextureFormat::Rgba16f => wgpu::TextureFormat::Rgba16Float,
        TextureFormat::Rgba32f => wgpu::TextureFormat::Rgba32Float,
        TextureFormat::R32f => wgpu::TextureFormat::R32Float,
        TextureFormat::Rg32f => wgpu::TextureFormat::Rg32Float,
        TextureFormat::Rgba8unorm => wgpu::TextureFormat::Rgba8Unorm,
    }
}

/// A transparent image with storage + sampling usage (intermediates in a
/// non-working format; the renderer's pool only hands out working images).
pub fn create_image(
    gpu: &GpuContext,
    rect: IRect,
    pixel_scale: f64,
    format: wgpu::TextureFormat,
) -> Result<GpuImage, RenderError> {
    let [w, h] = bae_render::source::texels_for(rect, pixel_scale);
    let limit = gpu.limits().max_texture_dimension_2d;
    if w > limit || h > limit {
        return Err(RenderError::TooLarge {
            width: w,
            height: h,
            limit,
        });
    }
    let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("bae-plugin image"),
        size: wgpu::Extent3d {
            width: w.max(1),
            height: h.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    // Through the constructor, not a struct literal: GpuImage gains private
    // fields (pool leases) in bae-render.
    let mut image = GpuImage::from_texture(texture, bae_render::source::ImageAlpha::Premultiplied);
    image.rect = rect;
    image.pixel_scale = pixel_scale;
    Ok(image)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PassTarget {
    Output,
    Texture(usize),
}

struct PassProgram {
    /// Or why the driver made none.
    pipeline: Result<wgpu::ComputePipeline, String>,
    layout: wgpu::BindGroupLayout,
    workgroup: [u32; 2],
    target: PassTarget,
    drawn: Option<Drawn>,
}

/// A pass as a draw, where that is faster ([`draws`]).
struct Drawn {
    label: String,
    wgsl: String,
    layout: Vec<wgpu::BindGroupLayoutEntry>,
    format: wgpu::TextureFormat,
    made: draws::Later<DrawnPipeline>,
}

struct DrawnPipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
}

impl Drawn {
    fn compile(&self, device: &wgpu::Device) -> Option<DrawnPipeline> {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bae-plugin drawn pass"),
            entries: &self.layout,
        });
        draws::pipeline(device, &self.label, &self.wgsl, &layout, &[], self.format)
            .inspect_err(|e| tracing::error!("{}, drawn: {e}", self.label))
            .ok()
            .map(|pipeline| DrawnPipeline { pipeline, layout })
    }
}

/// Pipelines and layouts of one effect for one working format.
struct GpuProgram {
    device: wgpu::Device,
    passes: Vec<PassProgram>,
    frame: UniformLayout,
    params: Option<UniformLayout>,
    param_offsets: Vec<u32>,
    own_offsets: Vec<u32>,
    sources: UniformLayout,
    source_offsets: Vec<u32>,
    placeholder: wgpu::TextureView,
}

impl GpuProgram {
    fn build(
        effect: &Shader,
        name: &str,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        draws: bool,
    ) -> Result<Self, String> {
        let working = match format {
            wgpu::TextureFormat::Rgba16Float => WorkingFormat::Rgba16Float,
            wgpu::TextureFormat::Rgba32Float => WorkingFormat::Rgba32Float,
            other => {
                return Err(format!("{name}: unsupported working format {other:?}"));
            }
        };
        let modules = wgsl::compile_effect(&effect.decl, &effect.files, working).map_err(|d| {
            let text: Vec<String> = d.iter().map(ToString::to_string).collect();
            format!("{name}: {}", text.join("; "))
        })?;
        // The prelude declares these.
        let first = &modules[0].module;
        let frame = wgsl::uniform_layout(first, "BaeFrame").expect("prelude");
        let params = wgsl::uniform_layout(first, "BaeParams");
        let sources = wgsl::uniform_layout(first, "BaeSources").expect("prelude");
        let param_offsets = effect
            .decl
            .params
            .iter()
            .filter(|p| p.ty.wgsl_type().is_some())
            .map(|p| {
                params
                    .as_ref()
                    .and_then(|l| l.offset(&p.key))
                    .expect("prelude")
            })
            .collect();
        let own_offsets = (effect.decl.own_params.iter())
            .map(|(key, _)| {
                params
                    .as_ref()
                    .and_then(|l| l.offset(key))
                    .expect("prelude")
            })
            .collect();
        let most = device.limits().max_uniform_buffer_binding_size;
        if params.as_ref().is_some_and(|p| p.buffer_size() > most) {
            return Err(format!("{name}: too many parameters"));
        }
        let source_offsets = effect
            .sources
            .iter()
            .map(|s| sources.offset(s.name()).expect("prelude"))
            .collect();

        let pixel = effect.decl.shader_style() == ShaderStyle::Pixel;
        let pass_specs: Vec<(String, PassTarget)> = if pixel {
            vec![(wgsl::PIXEL_KERNEL_ENTRY.to_owned(), PassTarget::Output)]
        } else {
            effect
                .decl
                .passes
                .iter()
                .map(|p| {
                    let target = match effect.decl.textures.iter().position(|t| t.name == p.writes)
                    {
                        Some(k) => PassTarget::Texture(k),
                        None => PassTarget::Output,
                    };
                    (p.entry.clone(), target)
                })
                .collect()
        };
        let mut passes = Vec::with_capacity(pass_specs.len());
        for (i, (entry, target)) in pass_specs.into_iter().enumerate() {
            let compiled = &modules[i];
            let target_format = match target {
                PassTarget::Output => format,
                PassTarget::Texture(k) => texture_format(effect.decl.textures[k].format, format),
            };
            // Entry points were checked at load; naga validated the sizes.
            let size = compiled
                .module
                .entry_points
                .iter()
                .find(|e| e.name == entry)
                .expect("checked at load")
                .workgroup_size;
            let workgroup = [size[0], size[1]];
            // A pipeline the driver does not take would make every frame it is used in
            // empty: the effect then fails, and the layer is shown without it.
            let invalid = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let failed = device.push_error_scope(wgpu::ErrorFilter::Internal);
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(name),
                source: wgpu::ShaderSource::Wgsl(Cow::Owned(compiled.assembled.source.clone())),
            });
            let uniform = |binding: u32, size: u64| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(size),
                },
                count: None,
            };
            let mut entries = vec![
                uniform(wgsl::BINDING_FRAME, u64::from(frame.size)),
                uniform(wgsl::BINDING_SOURCES, u64::from(sources.size)),
                wgpu::BindGroupLayoutEntry {
                    binding: wgsl::BINDING_OUT,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: target_format,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ];
            if let Some(p) = &params {
                entries.push(uniform(wgsl::BINDING_PARAMS, u64::from(p.size)));
            }
            for k in 0..effect.sources.len() {
                entries.push(wgpu::BindGroupLayoutEntry {
                    binding: wgsl::BINDING_FIRST_SOURCE + k as u32,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                });
            }
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("bae-plugin pass"),
                entries: &entries,
            });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("bae-plugin pass"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                module: &shader,
                entry_point: Some(entry.as_str()),
                compilation_options: wgpu::PipelineCompilationOptions {
                    zero_initialize_workgroup_memory: (effect.decl.passes.get(i))
                        .is_none_or(|pass| pass.zero_workgroup_memory),
                    ..Default::default()
                },
                cache: None,
            });
            let failed = pollster::block_on(failed.pop());
            let error = pollster::block_on(invalid.pop()).or(failed);
            let error = error.map(|e| format!("{name}: {entry}: {e}"));
            // (Only some settings may need this pass.)
            let always = (effect.decl.passes.get(i)).is_none_or(|pass| pass.when.is_none());
            if let (Some(error), true) = (&error, always) {
                return Err(error.clone());
            }
            let source = &compiled.assembled.source;
            let drawable = (effect.decl.passes.get(i)).is_none_or(|pass| pass.drawable);
            let drawn = (draws && drawable)
                .then(|| wgsl::fragment_shader(source, &effect.files, &entry))
                .flatten();
            let drawn = drawn.map(|source| {
                entries.retain(|e| e.binding != wgsl::BINDING_OUT);
                for e in &mut entries {
                    e.visibility = wgpu::ShaderStages::FRAGMENT;
                }
                Drawn {
                    label: format!("{name}: {entry}"),
                    wgsl: source,
                    layout: entries,
                    format: target_format,
                    made: draws::Later::default(),
                }
            });
            passes.push(PassProgram {
                drawn,
                pipeline: error.map_or(Ok(pipeline), Err),
                layout,
                workgroup,
                target,
            });
        }
        let placeholder = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("bae-plugin placeholder"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default());
        Ok(Self {
            device: device.clone(),
            passes,
            frame,
            params,
            param_offsets,
            own_offsets,
            sources,
            source_offsets,
            placeholder,
        })
    }
}

#[cfg(test)]
fn vignette() -> DeclarativeEffect {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/examples/vignette");
    let package = Package::load(&crate::DirSource::new(path)).unwrap();
    DeclarativeEffect::new(&package.effects[0])
}

#[test]
fn failed_preview_build_redraws_then_reports_the_error_on_every_frame() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut effect = vignette();
    Arc::get_mut(&mut effect.shader).unwrap().files[0]
        .text
        .clear();
    let format = wgpu::TextureFormat::Rgba16Float;
    let (tx, rx) = std::sync::mpsc::channel();
    bae_gpu::warm_up::set_redraw(move || tx.send(()).unwrap());

    bae_render::set_interactive_thread(true);
    let first = effect.prewarm(&gpu, format).unwrap_err();
    let redraw = rx.recv_timeout(std::time::Duration::from_secs(10));
    bae_gpu::warm_up::set_redraw(|| {});
    assert!(first.is_warming_up());
    redraw.expect("a failed build must wake the viewer");
    for _ in 0..3 {
        let error = effect.prewarm(&gpu, format).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("pixel function `vignette` not found")
        );
    }
    bae_render::set_interactive_thread(false);
    assert_eq!(effect.compiled_formats(), 0);
}

#[test]
fn failed_build_can_retry_the_same_format() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut effect = vignette();
    let format = wgpu::TextureFormat::Rgba16Float;

    // Make just the first compile fail, without replacing the effect or device.
    let source = std::mem::take(&mut Arc::get_mut(&mut effect.shader).unwrap().files[0].text);
    let failed = effect.prewarm(&gpu, format).unwrap_err();
    assert_eq!(effect.compiled_formats(), 0);
    Arc::get_mut(&mut effect.shader).unwrap().files[0].text = source;

    // Even with valid source, preview must not start a new build.
    bae_render::set_interactive_thread(true);
    let preview = effect.prewarm(&gpu, format).unwrap_err();
    bae_render::set_interactive_thread(false);
    assert_eq!(preview.to_string(), failed.to_string());

    let program = effect.program(&gpu, format).unwrap();
    bae_render::set_interactive_thread(true);
    let cached = effect.program(&gpu, format).unwrap();
    bae_render::set_interactive_thread(false);
    assert!(Arc::ptr_eq(&program, &cached));
    assert_eq!(effect.compiled_formats(), 1);
}

/// A constant without a value: that is only found out when the pipeline is made, as a
/// shader the driver runs out of memory over.
#[test]
fn a_shader_the_driver_does_not_take_fails_its_effect() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut effect = vignette();
    let shader = Arc::get_mut(&mut effect.shader).unwrap();
    let text = &mut shader.files[0].text;
    let begins = ") -> vec4<f32> {";
    *text = text.replacen(
        begins,
        &format!("{begins}\n    if missing > 1.0 {{ return c; }}"),
        1,
    );
    text.push_str("\noverride missing: f32;\n");
    let format = wgpu::TextureFormat::Rgba16Float;
    for _ in 0..2 {
        let error = effect.prewarm(&gpu, format).unwrap_err();
        assert!(matches!(error, RenderError::Pipeline(_)), "{error}");
    }
}
