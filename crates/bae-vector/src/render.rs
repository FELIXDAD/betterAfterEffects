//! GPU drawing with Vello (feature `render`).
//!
//! * [`encode`] appends a [`VectorScene`] to a `vello::Scene`.
//! * [`VelloRenderer`] owns one `vello::Renderer` per [`GpuContext`] (pipelines
//!   are compiled once and shared by shapes, text and anyone else drawing vectors)
//!   and renders scenes into textures on the shared device.
//! * [`ShapeSource`] / [`ShapeProvider`] plug shape layers into bae-render's
//!   [`LayerSource`] / [`SourceProvider`] interface ([`crate::SHAPE_PROVIDER`]).
//!
//! Vello writes `Rgba8Unorm` with **straight** alpha; images are returned as
//! [`ImageAlpha::Straight`] and the compositor premultiplies when sampling. Colour
//! values pass through unchanged (they are already working-space values).
//!
//! On software adapters (WARP on GPU-less Windows machines, VMs, remote desktop)
//! Vello's compute pipelines crash the process, so [`VelloRenderer`] never creates
//! them there: it rasterizes with `vello_cpu` instead and uploads the result
//! (premultiplied `Rgba8Unorm`). See [`VectorBackend`].

use std::sync::{Arc, Weak};

use bae_anim::EvaluatedLayer;
use bae_gpu::{GpuContext, wgpu};
use bae_model::Time;
use bae_model::cache_memory::{self, Kept, Searched};
use bae_render::{
    CustomContent, EncodeContext, FrameBatches, GpuImage, IRect, ImageAlpha, LayerSource,
    RenderError, SourceProvider, SourceRequest,
};
use kurbo::{Affine, Rect};
use parking_lot::{Condvar, Mutex};
use rustc_hash::FxHashMap;
use vello::peniko::{self, Color, ColorStop, Extend, InterpolationAlphaSpace};

use crate::load::Load;
use crate::paint::{BlendMode, Brush, FillRule, Gradient, GradientKind};
use crate::scene::{DrawItem, ImageDraw, LayerDraw, MaskBy, MaskDraw, VectorScene};

/// Texture format Vello renders to.
pub const VELLO_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Whether one render of `size` texels has room for `scene`: of what has more in it nothing at
/// all would be drawn.
pub fn fits(scene: &vello::Scene, size: [u32; 2]) -> bool {
    let [w, h] = size.map(f64::from);
    Load::of(scene.encoding(), [0.0, 0.0, w, h]).fits(size)
}

/// Appends `vs` to `scene` with `transform` (layer space → target pixels).
/// `viewport` is the target rectangle in target pixels; isolated layers are
/// clipped to it.
pub fn encode(scene: &mut vello::Scene, vs: &VectorScene, transform: Affine, viewport: Rect) {
    for item in &vs.items {
        encode_item(scene, item, transform, viewport);
    }
}

/// [`encode`] without what does not show in `viewport`.
fn encode_part(scene: &mut vello::Scene, items: &[DrawItem], transform: Affine, viewport: Rect) {
    for item in items.iter().filter(|i| i.may_show(transform, viewport)) {
        let DrawItem::Layer(l) = item else {
            encode_item(scene, item, transform, viewport);
            continue;
        };
        begin_layer(scene, l, transform, viewport);
        encode_part(scene, &l.items, transform, viewport);
        end_layer(scene, l, transform, viewport);
    }
}

pub(crate) fn encode_item(
    scene: &mut vello::Scene,
    item: &DrawItem,
    transform: Affine,
    viewport: Rect,
) {
    match item {
        DrawItem::Fill(f) => {
            let style = to_fill(f.rule);
            let brush = to_brush(&f.brush, f.opacity);
            let at = transform * f.transform;
            scene.fill(style, at, &brush, brush_transform(&f.brush), &f.path);
        }
        DrawItem::Stroke(s) => {
            let brush = to_brush(&s.brush, s.opacity);
            let (at, own) = (transform * s.transform, brush_transform(&s.brush));
            match &s.outline {
                Some(outline) => scene.fill(peniko::Fill::NonZero, at, &brush, own, outline),
                None => scene.stroke(&s.style.to_kurbo(), at, &brush, own, &s.path),
            }
        }
        DrawItem::Image(i) => {
            let (image, at) = image_at(i, transform);
            scene.draw_image(&image, at);
        }
        DrawItem::Layer(l) => {
            begin_layer(scene, l, transform, viewport);
            encode_inside(scene, l, transform, viewport);
            end_layer(scene, l, transform, viewport);
        }
    }
}

/// What is in `l`, between its beginning and its end.
pub(crate) fn encode_inside(
    scene: &mut vello::Scene,
    l: &LayerDraw,
    transform: Affine,
    viewport: Rect,
) {
    for i in &l.items {
        if l.side_by_side {
            // (What each covers of a pixel is added up.)
            let (rule, at) = (peniko::Fill::NonZero, Affine::IDENTITY);
            scene.push_layer(rule, peniko::Compose::Plus, 1.0, at, &viewport);
        }
        encode_item(scene, i, transform, viewport);
        if l.side_by_side {
            scene.pop_layer();
        }
    }
}

fn to_fill(rule: FillRule) -> peniko::Fill {
    match rule {
        FillRule::NonZero => peniko::Fill::NonZero,
        FillRule::EvenOdd => peniko::Fill::EvenOdd,
    }
}

/// `i` at the size it is drawn in, and where that goes.
fn image_at(i: &ImageDraw, transform: Affine) -> (peniko::ImageBrush, Affine) {
    let at = transform * i.transform;
    let [a, b, c, d, ..] = at.as_coeffs();
    let scale = a.hypot(b).max(c.hypot(d));
    let level = i.picture.level(scale);
    // Large, its pixels are squares, unless it asks for more.
    let quality = match scale > 1.0 && !i.picture.smooth {
        true => peniko::ImageQuality::Low,
        false => peniko::ImageQuality::Medium,
    };
    let [w, h] = [0, 1].map(|k| f64::from(i.picture.size()[k]) / f64::from(level.size[k]));
    let image = peniko::ImageBrush::new(level.data.clone())
        .with_quality(quality)
        .with_alpha(i.opacity);
    (image, at * Affine::scale_non_uniform(w, h))
}

pub(crate) fn begin_layer(
    scene: &mut vello::Scene,
    l: &LayerDraw,
    transform: Affine,
    viewport: Rect,
) {
    let blend = to_blend(l.blend);
    match &l.clip {
        Some(clip) => {
            let at = transform * clip.transform;
            scene.push_layer(to_fill(clip.rule), blend, l.opacity, at, &clip.path);
        }
        None => {
            let (rule, at) = (peniko::Fill::NonZero, Affine::IDENTITY);
            scene.push_layer(rule, blend, l.opacity, at, &viewport);
        }
    }
}

pub(crate) fn end_layer(
    scene: &mut vello::Scene,
    l: &LayerDraw,
    transform: Affine,
    viewport: Rect,
) {
    if let Some(mask) = &l.mask {
        let (rule, at) = (peniko::Fill::NonZero, Affine::IDENTITY);
        let all = |scene: &mut vello::Scene, color: Color| {
            scene.fill(rule, at, color, None, &viewport);
        };
        let layer = |scene: &mut vello::Scene, blend: peniko::BlendMode| {
            scene.push_layer(rule, blend, 1.0, at, &viewport);
        };
        scene.push_luminance_mask_layer(rule, 1.0, at, &viewport);
        // (Where nothing at all is drawn, nothing would be masked.)
        let below = match mask.inverted {
            true => Color::WHITE,
            false => Color::BLACK,
        };
        all(scene, below);
        match (mask.by, mask.inverted) {
            (MaskBy::Light, false) => {}
            (MaskBy::Light, true) => layer(scene, peniko::Mix::Difference.into()),
            (MaskBy::Alpha, _) => layer(scene, peniko::Mix::Normal.into()),
        }
        for i in &mask.items {
            encode_item(scene, i, transform, viewport);
        }
        if mask.by == MaskBy::Alpha {
            // Whatever is there, in one color.
            layer(scene, peniko::Compose::SrcIn.into());
            all(
                scene,
                if mask.inverted {
                    Color::BLACK
                } else {
                    Color::WHITE
                },
            );
            scene.pop_layer();
        }
        if mask.by == MaskBy::Alpha || mask.inverted {
            scene.pop_layer();
        }
        scene.pop_layer();
    }
    scene.pop_layer();
}

/// A gradient's own Scale and Rotation; a linear one has them in its ends
/// ([`Gradient::linear_ends`]).
pub fn brush_transform(brush: &Brush) -> Option<Affine> {
    match brush {
        Brush::Gradient(g) if g.kind != GradientKind::Linear => {
            (g.transform != Affine::IDENTITY).then_some(g.transform)
        }
        _ => None,
    }
}

/// A paint brush as a peniko brush with `opacity` folded in.
pub fn to_brush(brush: &Brush, opacity: f32) -> peniko::Brush {
    match brush {
        Brush::Solid(c) => peniko::Brush::Solid(Color::new([c[0], c[1], c[2], c[3] * opacity])),
        Brush::Gradient(g) => peniko::Brush::Gradient(to_gradient(g, opacity)),
    }
}

fn to_gradient(g: &Gradient, opacity: f32) -> peniko::Gradient {
    let mut out = match g.kind {
        GradientKind::Linear => {
            let (start, end) = g.linear_ends();
            peniko::Gradient::new_linear(start, end)
        }
        GradientKind::Radial {
            highlight_length,
            highlight_angle,
        } => {
            // AE-SHP-028: focal point on the start → end direction, rotated by
            // the highlight angle, at `h · r` from the start (|h| < 1).
            let d = g.end - g.start;
            let r = d.hypot();
            let h = (highlight_length / 100.0).clamp(-0.99, 0.99);
            let a = d.y.atan2(d.x) + highlight_angle.to_radians();
            let focal = g.start + kurbo::Vec2::new(a.cos(), a.sin()) * (h * r);
            peniko::Gradient::new_two_point_radial(focal, 0.0, g.start, r as f32)
        }
    };
    out.extend = Extend::Pad;
    out.interpolation_alpha_space = InterpolationAlphaSpace::Unpremultiplied;
    let stops: Vec<ColorStop> = g
        .stops
        .iter()
        .map(|s| ColorStop {
            offset: s.offset,
            color: Color::new([s.color[0], s.color[1], s.color[2], s.color[3] * opacity]).into(),
        })
        .collect();
    out.with_stops(stops.as_slice())
}

pub(crate) fn to_blend(b: BlendMode) -> peniko::BlendMode {
    use peniko::Mix;
    let mix = match b {
        BlendMode::Normal => Mix::Normal,
        BlendMode::Multiply => Mix::Multiply,
        BlendMode::Screen => Mix::Screen,
        BlendMode::Overlay => Mix::Overlay,
        BlendMode::Darken => Mix::Darken,
        BlendMode::Lighten => Mix::Lighten,
        BlendMode::ColorDodge => Mix::ColorDodge,
        BlendMode::ColorBurn => Mix::ColorBurn,
        BlendMode::HardLight => Mix::HardLight,
        BlendMode::SoftLight => Mix::SoftLight,
        BlendMode::Difference => Mix::Difference,
        BlendMode::Exclusion => Mix::Exclusion,
        BlendMode::Hue => Mix::Hue,
        BlendMode::Saturation => Mix::Saturation,
        BlendMode::Color => Mix::Color,
        BlendMode::Luminosity => Mix::Luminosity,
        // Drawn in passes of their own on the GPU ([`crate::passes`]); one
        // pass (the CPU fallback) draws them Normal.
        BlendMode::LinearBurn
        | BlendMode::DarkerColor
        | BlendMode::Add
        | BlendMode::LighterColor
        | BlendMode::LinearLight
        | BlendMode::VividLight
        | BlendMode::PinLight
        | BlendMode::HardMix => Mix::Normal,
    };
    mix.into()
}

/// Which rasterizer a [`VelloRenderer`] uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VectorBackend {
    /// Vello's GPU compute pipelines (hardware adapters).
    Gpu,
    /// `vello_cpu` on the CPU, uploaded as a texture. Used on software adapters
    /// (WARP on GPU-less Windows: Vello's compute pipelines crash the process there).
    Cpu,
}

impl VectorBackend {
    /// The backend for `gpu`: CPU on software adapters, GPU otherwise.
    pub fn for_adapter(gpu: &GpuContext) -> Self {
        if gpu.adapter_info().device_type == wgpu::DeviceType::Cpu {
            VectorBackend::Cpu
        } else {
            VectorBackend::Gpu
        }
    }
}

/// Something the vector renderer can draw in layer space, on either backend.
pub trait VectorDraw {
    /// Appends the content to a Vello scene; `transform` maps layer space to
    /// target texels, `viewport` is the target rectangle in texels.
    fn encode(&self, scene: &mut vello::Scene, transform: Affine, viewport: Rect);

    /// [`VectorDraw::encode`] for a `viewport` that is a part of the picture: what does not show
    /// there may be left out.
    fn encode_part(&self, scene: &mut vello::Scene, transform: Affine, viewport: Rect) {
        self.encode(scene, transform, viewport);
    }

    /// Draws the content with `vello_cpu`; `transform` as for [`VectorDraw::encode`].
    fn draw_cpu(&self, ctx: &mut vello_cpu::RenderContext, transform: Affine);

    /// The display list, its transform before `transform` and its clip (in
    /// its own space), when a mode in it is drawn in passes ([`crate::passes`]).
    fn passes(&self) -> Option<(&VectorScene, Affine, Option<Rect>)> {
        None
    }
}

impl VectorDraw for VectorScene {
    fn encode(&self, scene: &mut vello::Scene, transform: Affine, viewport: Rect) {
        encode(scene, self, transform, viewport);
    }

    fn encode_part(&self, scene: &mut vello::Scene, transform: Affine, viewport: Rect) {
        encode_part(scene, &self.items, transform, viewport);
    }

    fn draw_cpu(&self, ctx: &mut vello_cpu::RenderContext, transform: Affine) {
        draw_cpu(ctx, self, transform);
    }

    fn passes(&self) -> Option<(&VectorScene, Affine, Option<Rect>)> {
        self.needs_passes()
            .then_some((self, Affine::IDENTITY, None))
    }
}

/// Draws `vs` with `vello_cpu` (the software fallback of [`encode`]).
pub fn draw_cpu(ctx: &mut vello_cpu::RenderContext, vs: &VectorScene, transform: Affine) {
    for item in &vs.items {
        draw_item_cpu(ctx, item, transform);
    }
}

fn draw_item_cpu(ctx: &mut vello_cpu::RenderContext, item: &DrawItem, transform: Affine) {
    match item {
        DrawItem::Fill(f) => {
            ctx.set_transform(transform * f.transform);
            ctx.set_paint(cpu_paint(to_brush(&f.brush, f.opacity)));
            ctx.set_paint_transform(brush_transform(&f.brush).unwrap_or(Affine::IDENTITY));
            ctx.set_fill_rule(to_fill(f.rule));
            ctx.fill_path(&f.path);
        }
        DrawItem::Stroke(s) => {
            ctx.set_transform(transform * s.transform);
            ctx.set_paint(cpu_paint(to_brush(&s.brush, s.opacity)));
            ctx.set_paint_transform(brush_transform(&s.brush).unwrap_or(Affine::IDENTITY));
            if let Some(outline) = &s.outline {
                ctx.set_fill_rule(peniko::Fill::NonZero);
                ctx.fill_path(outline);
            } else {
                ctx.set_stroke(s.style.to_kurbo());
                ctx.stroke_path(&s.path);
            }
        }
        DrawItem::Image(i) => {
            let (image, at) = image_at(i, transform);
            let (w, h) = (image.image.width, image.image.height);
            // (No side is longer than that: `Picture::level`.)
            let mut pixels = vello_cpu::Pixmap::new(w as u16, h as u16);
            let straight = image.image.data.data().as_chunks::<4>().0;
            for (to, from) in pixels.data_mut().iter_mut().zip(straight) {
                let [r, g, b, a] = *from;
                *to = peniko::color::AlphaColor::from_rgba8(r, g, b, a)
                    .premultiply()
                    .to_rgba8();
            }
            ctx.set_transform(at);
            ctx.set_paint_transform(Affine::IDENTITY);
            // (An image takes no opacity here.)
            let sampler = image.sampler.with_alpha(1.0);
            let image = vello_cpu::ImageSource::Pixmap(Arc::new(pixels));
            ctx.push_opacity_layer(i.opacity);
            ctx.set_paint(vello_cpu::Image { image, sampler });
            ctx.fill_rect(&Rect::new(0.0, 0.0, f64::from(w), f64::from(h)));
            ctx.pop_layer();
        }
        DrawItem::Layer(l) => {
            let mask = l.mask.as_ref().map(|m| mask_cpu(ctx, m, transform));
            let clip = l.clip.as_ref().map(|c| (transform * c.transform, c));
            ctx.set_transform(clip.map_or(Affine::IDENTITY, |(at, _)| at));
            ctx.set_fill_rule(clip.map_or(peniko::Fill::NonZero, |(_, c)| to_fill(c.rule)));
            let clip = clip.map(|(_, c)| &c.path);
            ctx.push_layer(clip, Some(to_blend(l.blend)), Some(l.opacity), mask, None);
            for i in &l.items {
                if l.side_by_side {
                    ctx.set_transform(Affine::IDENTITY);
                    ctx.push_blend_layer(peniko::Compose::Plus.into());
                }
                draw_item_cpu(ctx, i, transform);
                if l.side_by_side {
                    ctx.pop_layer();
                }
            }
            ctx.pop_layer();
        }
    }
}

/// `mask` as `ctx` takes it.
fn mask_cpu(ctx: &vello_cpu::RenderContext, mask: &MaskDraw, transform: Affine) -> vello_cpu::Mask {
    let (w, h) = (ctx.width(), ctx.height());
    let mut own = vello_cpu::RenderContext::new(w, h);
    for i in &mask.items {
        draw_item_cpu(&mut own, i, transform);
    }
    own.flush();
    let mut pixels = vello_cpu::Pixmap::new(w, h);
    own.render(&mut pixels, &mut vello_cpu::Resources::new());
    let shows = |p: &peniko::color::PremulRgba8| {
        let shows = match mask.by {
            // (It is grey.)
            MaskBy::Light => p.g,
            MaskBy::Alpha => p.a,
        };
        if mask.inverted { 255 - shows } else { shows }
    };
    vello_cpu::Mask::from_parts(pixels.data().iter().map(shows).collect(), w, h)
}

/// A peniko brush as a `vello_cpu` paint (solid colours and gradients).
pub fn cpu_paint(brush: peniko::Brush) -> vello_cpu::PaintType {
    match brush {
        peniko::Brush::Solid(c) => vello_cpu::PaintType::Solid(c),
        peniko::Brush::Gradient(g) => vello_cpu::PaintType::Gradient(g),
        peniko::Brush::Image(_) => vello_cpu::PaintType::Solid(Color::TRANSPARENT),
    }
}

/// The shared vector rasterizer for one GPU context: Vello on the GPU, or
/// `vello_cpu` on software adapters ([`VectorBackend`]).
pub struct VelloRenderer {
    backend: VectorBackend,
    /// `None` on the CPU backend (Vello's pipelines are never created there).
    renderer: Option<Mutex<vello::Renderer>>,
}

impl std::fmt::Debug for VelloRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VelloRenderer")
            .field("backend", &self.backend)
            .finish_non_exhaustive()
    }
}

/// Renderers by GPU context, kept for the context's lifetime: Vello compiles
/// its pipelines when a renderer is created, so letting it go between draws
/// recompiled every shader for every shape layer of every frame.
type SharedRenderers = Mutex<Vec<(Weak<GpuContext>, Slot)>>;
static SHARED: SharedRenderers = Mutex::new(Vec::new());
/// Signalled when a shared renderer finished building (or failed).
static BUILT: Condvar = Condvar::new();

/// A shared renderer, or one being built (by the warm-up, usually).
enum Slot {
    Building,
    Ready(Arc<VelloRenderer>),
}

/// Threads Vello compiles its shaders on when the user is not waiting (the
/// warm-up): few, so the UI keeps the CPU.
const BACKGROUND_COMPILE_THREADS: usize = 2;

fn vello_error(e: vello::Error) -> RenderError {
    RenderError::Other(format!("vello: {e}"))
}

impl VelloRenderer {
    /// A new renderer on `gpu` with the backend chosen by
    /// [`VectorBackend::for_adapter`]. Prefer [`VelloRenderer::shared`].
    pub fn new(gpu: &GpuContext) -> Result<Self, RenderError> {
        Self::with_backend(gpu, VectorBackend::for_adapter(gpu))
    }

    /// A new renderer with an explicit backend. The GPU backend compiles Vello's
    /// pipelines (tens to hundreds of milliseconds).
    pub fn with_backend(gpu: &GpuContext, backend: VectorBackend) -> Result<Self, RenderError> {
        Self::build(gpu, backend, None)
    }

    /// Compiles Vello's shaders, which `cargo xtask dist` ships for Windows: also
    /// where nothing is drawn with them, on a software adapter.
    #[cfg(windows)]
    pub fn prepare_distribution(gpu: &GpuContext) -> Result<(), RenderError> {
        Self::with_backend(gpu, VectorBackend::Gpu).map(drop)
    }

    /// A renderer compiling Vello's shaders on `threads` threads (all cores when
    /// `None`).
    fn build(
        gpu: &GpuContext,
        backend: VectorBackend,
        threads: Option<std::num::NonZeroUsize>,
    ) -> Result<Self, RenderError> {
        let renderer = match backend {
            VectorBackend::Cpu => None,
            VectorBackend::Gpu => Some(Mutex::new(
                vello::Renderer::new(
                    gpu.device(),
                    vello::RendererOptions {
                        use_cpu: false,
                        antialiasing_support: vello::AaSupport::area_only(),
                        num_init_threads: threads,
                        pipeline_cache: None,
                    },
                )
                .map_err(vello_error)?,
            )),
        };
        Ok(Self { backend, renderer })
    }

    /// The renderer shared by everyone drawing on `gpu`; created on first use and
    /// kept until the context is dropped. While another thread (the warm-up)
    /// builds it, an interactive thread (`bae_render::is_interactive_thread`)
    /// gets a "warming up" error instead of waiting; others wait.
    pub fn shared(gpu: &Arc<GpuContext>) -> Result<Arc<Self>, RenderError> {
        Self::get(gpu, None)
    }

    /// Vello's renderer (`None` on the CPU backend).
    pub(crate) fn vello(&self) -> Option<&Mutex<vello::Renderer>> {
        self.renderer.as_ref()
    }

    /// Builds the shared renderer ahead of its first use, compiling on a few
    /// threads (the app's warm-up).
    pub fn warm(gpu: &Arc<GpuContext>) -> Result<(), RenderError> {
        Self::get(gpu, std::num::NonZeroUsize::new(BACKGROUND_COMPILE_THREADS)).map(drop)
    }

    fn get(
        gpu: &Arc<GpuContext>,
        threads: Option<std::num::NonZeroUsize>,
    ) -> Result<Arc<Self>, RenderError> {
        let interactive = bae_render::is_interactive_thread();
        let mut shared = SHARED.lock();
        loop {
            shared.retain(|(g, _)| g.strong_count() > 0);
            match shared
                .iter()
                .find(|(g, _)| std::ptr::eq(g.as_ptr(), Arc::as_ptr(gpu)))
            {
                Some((_, Slot::Ready(r))) => return Ok(r.clone()),
                Some((_, Slot::Building)) if interactive => {
                    return Err(bae_render::warming_up("the vector renderer"));
                }
                Some((_, Slot::Building)) => BUILT.wait(&mut shared),
                None => break,
            }
        }
        shared.push((Arc::downgrade(gpu), Slot::Building));
        drop(shared);
        if interactive {
            // Not even started: build it in the background, never on the UI thread.
            let background = gpu.clone();
            let spawned = std::thread::Builder::new()
                .name("bae-vector-build".into())
                .spawn(move || {
                    bae_gpu::warm_up::lower_priority();
                    let threads = std::num::NonZeroUsize::new(BACKGROUND_COMPILE_THREADS);
                    Self::finish(&background, Self::build_shared(&background, threads)).ok();
                });
            if spawned.is_err() {
                return Self::finish(gpu, Self::build_shared(gpu, None));
            }
            return Err(bae_render::warming_up("the vector renderer"));
        }
        Self::finish(gpu, Self::build_shared(gpu, threads))
    }

    fn build_shared(
        gpu: &GpuContext,
        threads: Option<std::num::NonZeroUsize>,
    ) -> Result<Arc<Self>, RenderError> {
        let r = Arc::new(Self::build(gpu, VectorBackend::for_adapter(gpu), threads)?);
        if r.backend == VectorBackend::Cpu {
            tracing::warn!(
                "vector shapes and text are rasterized on the CPU (adapter {:?} is {:?})",
                gpu.adapter_info().name,
                gpu.adapter_info().device_type
            );
        }
        Ok(r)
    }

    /// Publishes the outcome of a build and wakes the threads waiting for it.
    fn finish(
        gpu: &Arc<GpuContext>,
        built: Result<Arc<Self>, RenderError>,
    ) -> Result<Arc<Self>, RenderError> {
        let mut shared = SHARED.lock();
        let at = shared
            .iter()
            .position(|(g, _)| std::ptr::eq(g.as_ptr(), Arc::as_ptr(gpu)));
        match (&built, at) {
            (Ok(r), Some(i)) => shared[i].1 = Slot::Ready(r.clone()),
            (Err(_), Some(i)) => {
                shared.remove(i);
            }
            (_, None) => {}
        }
        BUILT.notify_all();
        drop(shared);
        // Frames drawn while it was building are incomplete: draw them again.
        bae_gpu::warm_up::request_redraw();
        built
    }

    /// The backend in use.
    pub fn backend(&self) -> VectorBackend {
        self.backend
    }

    fn check_size(gpu: &GpuContext, width: u32, height: u32) -> Result<(), RenderError> {
        let limit = gpu.limits().max_texture_dimension_2d;
        if width > limit || height > limit {
            return Err(RenderError::TooLarge {
                width,
                height,
                limit,
            });
        }
        Ok(())
    }

    /// Renders `scene` into a new `width × height` [`VELLO_FORMAT`] texture
    /// (straight alpha, transparent background) with Vello on the GPU. The work
    /// is submitted to the queue immediately, so later submissions see the
    /// result. Fails on the CPU backend (use [`VelloRenderer::render_region`]).
    pub fn render(
        &self,
        gpu: &GpuContext,
        scene: &vello::Scene,
        width: u32,
        height: u32,
    ) -> Result<wgpu::Texture, RenderError> {
        if self.renderer.is_none() {
            return Err(RenderError::Other(
                "vello GPU rendering is disabled on this adapter (CPU backend)".into(),
            ));
        }
        let fits = has_room(scene, [width, height]);
        self.render_marked(gpu, scene, [width, height], !fits)
    }

    /// [`Self::render`]; `marked`: perhaps it is more than Vello has room for. It says nothing
    /// then, and leaves the texture as it is, so a mark in it that no drawing leaves tells.
    fn render_marked(
        &self,
        gpu: &GpuContext,
        scene: &vello::Scene,
        [width, height]: [u32; 2],
        marked: bool,
    ) -> Result<wgpu::Texture, RenderError> {
        Self::check_size(gpu, width, height)?;
        let texture = new_texture(gpu, [width, height], marked);
        if width == 0 || height == 0 {
            return Ok(texture);
        }
        if marked {
            mark(gpu, &texture);
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.render_into(gpu, scene, &view, width, height)?;
        if marked && first_texel(gpu, &texture)? == MARK {
            return Err(RenderError::TooManyShapes);
        }
        Ok(texture)
    }

    /// `draw` in a new texture as [`Self::render`] makes one. Where Vello has no room for all of
    /// it at once it is drawn part by part, each with what shows there.
    fn render_drawing(
        &self,
        gpu: &GpuContext,
        draw: &dyn VectorDraw,
        transform: Affine,
        size: [u32; 2],
    ) -> Result<wgpu::Texture, RenderError> {
        let mut scene = vello::Scene::new();
        if size.contains(&0) {
            return self.render_marked(gpu, &scene, size, false);
        }
        let viewport = |[w, h]: [u32; 2]| Rect::new(0.0, 0.0, f64::from(w), f64::from(h));
        draw.encode(&mut scene, transform, viewport(size));
        if has_room(&scene, size) {
            return self.render_marked(gpu, &scene, size, false);
        }
        Self::check_size(gpu, size[0], size[1])?;
        let whole = new_texture(gpu, size, true);
        let mut left = vec![([0, 0], size)];
        while let Some((at, size)) = left.pop() {
            scene.reset();
            let to = Affine::translate((-f64::from(at[0]), -f64::from(at[1])));
            draw.encode_part(&mut scene, to * transform, viewport(size));
            let fits = has_room(&scene, size);
            let along = usize::from(size[1] > size[0]);
            if !fits && size[along] > LEAST_PART {
                // Halves that begin on Vello's tiles: every pixel comes out as in the whole.
                let half = (size[along] / 2).next_multiple_of(16);
                let (mut first, mut second, mut there) = (size, size, at);
                first[along] = half;
                second[along] -= half;
                there[along] += half;
                left.extend([(there, second), (at, first)]);
                continue;
            }
            #[cfg(test)]
            tests::PARTS.with(|n| n.set(n.get() + 1));
            let part = self.render_marked(gpu, &scene, size, !fits)?;
            let mut encoder = gpu.device().create_command_encoder(&Default::default());
            let mut to = whole.as_image_copy();
            to.origin = wgpu::Origin3d {
                x: at[0],
                y: at[1],
                z: 0,
            };
            encoder.copy_texture_to_texture(part.as_image_copy(), to, part.size());
            gpu.queue().submit([encoder.finish()]);
        }
        Ok(whole)
    }

    /// [`VelloRenderer::render`] into the top left `width × height` texels of
    /// `target`, a [`VELLO_FORMAT`] texture with storage access (texels
    /// beyond them are left as they are).
    pub fn render_into(
        &self,
        gpu: &GpuContext,
        scene: &vello::Scene,
        target: &wgpu::TextureView,
        width: u32,
        height: u32,
    ) -> Result<(), RenderError> {
        let Some(renderer) = &self.renderer else {
            return Err(RenderError::Other(
                "vello GPU rendering is disabled on this adapter (CPU backend)".into(),
            ));
        };
        renderer
            .lock()
            .render_to_texture(
                gpu.device(),
                gpu.queue(),
                scene,
                target,
                &vello::RenderParams {
                    base_color: Color::TRANSPARENT,
                    width,
                    height,
                    antialiasing_method: vello::AaConfig::Area,
                },
            )
            .map_err(vello_error)
    }

    /// `texture` ([`VELLO_FORMAT`], which can be copied from) for scenes that this renderer
    /// draws. `None`: on the CPU.
    pub fn shows(self: &Arc<Self>, texture: wgpu::Texture) -> Option<ShownTexture> {
        let image = self.vello()?.lock().register_texture(texture);
        Some(ShownTexture {
            renderer: self.clone(),
            image,
        })
    }

    /// Rasterizes `width × height` texels with `vello_cpu` and uploads them as a
    /// premultiplied [`VELLO_FORMAT`] texture.
    fn render_cpu(
        gpu: &GpuContext,
        width: u32,
        height: u32,
        draw: impl FnOnce(&mut vello_cpu::RenderContext),
    ) -> Result<wgpu::Texture, RenderError> {
        Self::check_size(gpu, width, height)?;
        let (w, h) = (width.max(1), height.max(1));
        let (Ok(w16), Ok(h16)) = (u16::try_from(w), u16::try_from(h)) else {
            return Err(RenderError::TooLarge {
                width,
                height,
                limit: u32::from(u16::MAX),
            });
        };
        let mut ctx = vello_cpu::RenderContext::new(w16, h16);
        if width > 0 && height > 0 {
            draw(&mut ctx);
        }
        ctx.flush();
        let mut pixmap = vello_cpu::Pixmap::new(w16, h16);
        ctx.render(&mut pixmap, &mut vello_cpu::Resources::new());
        let texture = bae_gpu::transfer::create_texture_with_data(
            gpu,
            &wgpu::TextureDescriptor {
                label: Some("bae-vector.cpu"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: VELLO_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            },
            pixmap.data_as_u8_slice(),
        )?;
        Ok(texture)
    }

    /// Renders the part `roi` (layer pixels) of `draw` at `scale` texels per pixel
    /// as a [`GpuImage`] covering `roi`: straight alpha from Vello on the GPU,
    /// premultiplied from `vello_cpu` on the CPU backend.
    pub fn render_region(
        &self,
        gpu: &GpuContext,
        roi: IRect,
        scale: f64,
        draw: &dyn VectorDraw,
    ) -> Result<GpuImage, RenderError> {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let width = (f64::from(roi.width()) * scale).ceil() as u32;
        let height = (f64::from(roi.height()) * scale).ceil() as u32;
        let transform =
            Affine::scale(scale) * Affine::translate((-f64::from(roi.x0), -f64::from(roi.y0)));
        #[cfg(test)]
        crate::batch::tests::ALONE.with(|n| n.set(n.get() + 1));
        let (texture, alpha) = match self.backend {
            VectorBackend::Gpu if let Some((vs, own, clip)) = draw.passes() => (
                crate::passes::render(self, gpu, vs, transform * own, clip, width, height)?,
                ImageAlpha::Straight,
            ),
            VectorBackend::Gpu => (
                self.render_drawing(gpu, draw, transform, [width, height])?,
                ImageAlpha::Straight,
            ),
            VectorBackend::Cpu => (
                Self::render_cpu(gpu, width, height, |ctx| draw.draw_cpu(ctx, transform))?,
                ImageAlpha::Premultiplied,
            ),
        };
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Ok(GpuImage::new(texture, view, roi, alpha, 1.0 / scale))
    }
}

/// A texture that is drawn in scenes ([`VelloRenderer::shows`]): what was drawn before, under
/// what comes now.
pub struct ShownTexture {
    renderer: Arc<VelloRenderer>,
    image: peniko::ImageData,
}

impl ShownTexture {
    /// Draws it as it is when `scene` is, texel by texel from the scene's origin on.
    pub fn draw(&self, scene: &mut vello::Scene) {
        if let Some(vello) = self.renderer.vello() {
            vello.lock().mark_override_image_dirty(&self.image);
        }
        let image = peniko::ImageBrush::new(self.image.clone());
        let exact = image.with_quality(peniko::ImageQuality::Low);
        scene.draw_image(&exact, Affine::IDENTITY);
    }
}

impl Drop for ShownTexture {
    fn drop(&mut self) {
        if let Some(vello) = self.renderer.vello() {
            vello.lock().unregister_texture(self.image.clone());
        }
    }
}

/// The side of a part of a picture below which it is not divided further.
const LEAST_PART: u32 = 64;

/// Whether Vello surely has room for `scene` in one render of `size`.
fn has_room(scene: &vello::Scene, size: [u32; 2]) -> bool {
    let [w, h] = size.map(f64::from);
    crate::load::Load::of(scene.encoding(), [0.0, 0.0, w, h]).fits(size)
}

/// A texture for Vello to draw in; `written`: that something is copied to as well.
fn new_texture(gpu: &GpuContext, [width, height]: [u32; 2], written: bool) -> wgpu::Texture {
    let mut usage = wgpu::TextureUsages::STORAGE_BINDING
        | wgpu::TextureUsages::TEXTURE_BINDING
        | wgpu::TextureUsages::COPY_SRC;
    if written {
        usage |= wgpu::TextureUsages::COPY_DST;
    }
    gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("bae-vector"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: VELLO_FORMAT,
        usage,
        view_formats: &[],
    })
}

/// A texel no drawing leaves: colour where nothing is.
const MARK: [u8; 4] = [1, 2, 3, 0];

const TEXEL: wgpu::Extent3d = wgpu::Extent3d {
    width: 1,
    height: 1,
    depth_or_array_layers: 1,
};

/// Puts [`MARK`] in the first texel of `texture`, before what is drawn next.
fn mark(gpu: &GpuContext, texture: &wgpu::Texture) {
    let row = wgpu::TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(4),
        rows_per_image: None,
    };
    let to = texture.as_image_copy();
    gpu.queue().write_texture(to, &MARK, row, TEXEL);
}

/// The first texel of `texture`, once the GPU has drawn it.
fn first_texel(gpu: &GpuContext, texture: &wgpu::Texture) -> Result<[u8; 4], RenderError> {
    let one = gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("bae-vector.mark"),
        size: TEXEL,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: VELLO_FORMAT,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut encoder = gpu.device().create_command_encoder(&Default::default());
    encoder.copy_texture_to_texture(texture.as_image_copy(), one.as_image_copy(), TEXEL);
    gpu.queue().submit([encoder.finish()]);
    let read = bae_gpu::transfer::read_texture(gpu, &one)?;
    Ok(std::array::from_fn(|i| {
        read.data.get(i).copied().unwrap_or(0)
    }))
}

/// Integer layer-pixel bounds of a scene (stroke extents and one pixel of
/// anti-aliasing included); empty when nothing is drawn.
pub fn pixel_bounds(scene: &VectorScene) -> IRect {
    match scene.bounds(true) {
        Some(r) if r.is_finite() => {
            let clamp = |v: f64| v.clamp(-(1 << 24) as f64, (1 << 24) as f64);
            IRect {
                x0: clamp(r.x0.floor()) as i32 - 1,
                y0: clamp(r.y0.floor()) as i32 - 1,
                x1: clamp(r.x1.ceil()) as i32 + 1,
                y1: clamp(r.y1.ceil()) as i32 + 1,
            }
        }
        _ => IRect::EMPTY,
    }
}

/// A shape layer (or any [`VectorScene`]) as a bae-render layer source.
#[derive(Debug)]
pub struct ShapeSource {
    scene: Arc<VectorScene>,
    bounds: IRect,
    hash: u64,
    memo: Arc<RenderMemo>,
    #[cfg(any(windows, target_os = "macos"))]
    shared: Option<Arc<SharedDrawing>>,
    /// Rasters of [`LayerSource::placed`] copies by their transform to the
    /// texel grid (and clip): layers with this content at the same sub-texel
    /// position, turn and scale share one, wherever they are moved by whole
    /// texels.
    placed: Mutex<FxHashMap<PlacedKey, Arc<RenderMemo>>>,
}

/// A placed raster's transform to the texel grid and clip, as bits.
type PlacedKey = ([u64; 6], Option<[u64; 4]>);

/// Placed rasters a [`ShapeSource`] keeps (an animated layer makes a new one
/// every frame); past it they start over.
const PLACED_RASTERS: usize = 64;

/// A shape layer's outlines drawn in composition coordinates. After Effects
/// rasterizes 2D shape layers after their transform, so edges stay sharp at
/// fractional positions, turns and scales instead of being resampled from a
/// layer-space raster (which spread a sub-pixel edge over two pixels).
#[derive(Clone, Debug)]
struct PlacedShape {
    scene: Arc<VectorScene>,
    /// Layer pixels to the texels of `bounds` (its corner at the origin).
    transform: Affine,
    /// Only this part is drawn (layer pixels), e.g. vector footage's artboard.
    clip: Option<Rect>,
    bounds: IRect,
    hash: u64,
    memo: Arc<RenderMemo>,
}

impl VectorDraw for PlacedShape {
    fn encode(&self, scene: &mut vello::Scene, to_texels: Affine, viewport: Rect) {
        let transform = to_texels * self.transform;
        self.clipped(scene, transform, |scene| {
            encode(scene, &self.scene, transform, viewport);
        });
    }

    fn encode_part(&self, scene: &mut vello::Scene, to_texels: Affine, viewport: Rect) {
        let transform = to_texels * self.transform;
        self.clipped(scene, transform, |scene| {
            encode_part(scene, &self.scene.items, transform, viewport);
        });
    }

    fn draw_cpu(&self, ctx: &mut vello_cpu::RenderContext, to_texels: Affine) {
        let transform = to_texels * self.transform;
        if let Some(clip) = &self.clip {
            use kurbo::Shape as _;
            ctx.set_transform(transform);
            ctx.push_clip_layer(&clip.to_path(0.1));
        }
        draw_cpu(ctx, &self.scene, transform);
        if self.clip.is_some() {
            ctx.pop_layer();
        }
    }

    fn passes(&self) -> Option<(&VectorScene, Affine, Option<Rect>)> {
        self.scene
            .needs_passes()
            .then_some((&*self.scene, self.transform, self.clip))
    }
}

impl PlacedShape {
    /// `draw`, cut to its clip.
    fn clipped(
        &self,
        scene: &mut vello::Scene,
        transform: Affine,
        draw: impl FnOnce(&mut vello::Scene),
    ) {
        if let Some(clip) = &self.clip {
            scene.push_clip_layer(peniko::Fill::NonZero, transform, clip);
        }
        draw(scene);
        if self.clip.is_some() {
            scene.pop_layer();
        }
    }

    /// The part of `roi` (composition pixels) it covers, from its bounds' corner.
    fn local_roi(&self, roi: IRect) -> IRect {
        let roi = roi.intersect(&self.bounds);
        IRect::new(
            roi.x0 - self.bounds.x0,
            roi.y0 - self.bounds.y0,
            roi.x1 - self.bounds.x0,
            roi.y1 - self.bounds.y0,
        )
    }
}

impl LayerSource for PlacedShape {
    fn size(&self) -> [u32; 2] {
        self.bounds.size()
    }

    fn bounds(&self) -> IRect {
        self.bounds
    }

    fn content_hash(&self, _: Time) -> u64 {
        self.hash
    }

    /// A shape layer that moved by less than a texel, turned or scaled is
    /// drawn again: with the frame's other vector rasters, in one pass.
    fn batch(&self, batches: &mut FrameBatches, request: &SourceRequest) {
        // Drawn in passes of its own, not in the frame's single Vello pass.
        if self.scene.needs_passes() {
            return;
        }
        let gpu = batches.gpu().clone();
        batches.get::<crate::batch::VectorBatch>().add(
            &gpu,
            Arc::new(self.clone()),
            &self.memo,
            self.local_roi(request.roi),
            request.scale,
        );
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        request: &SourceRequest,
    ) -> Result<GpuImage, RenderError> {
        let roi = request.roi.intersect(&self.bounds);
        let local = self.local_roi(request.roi);
        let mut image = self.memo.get_or_render(ctx.gpu, local, request.scale, || {
            VelloRenderer::shared(ctx.gpu)?.render_region(ctx.gpu, local, request.scale, self)
        })?;
        image.rect = roi;
        Ok(image)
    }
}

/// Layer sources by content hash. When it fills up it drops only the entries
/// not used since the last sweep (second chance) and lets the limit follow the
/// working set, so every layer still on screen keeps its source and the image
/// it remembered, however many layers there are. What they take is counted with
/// that of all caches ([`cache_memory`]): with more, the oldest go first.
#[derive(Debug)]
pub struct SourceCache<T> {
    map: FxHashMap<u64, Entry<T>>,
    limit: usize,
    searched: Searched,
}

#[derive(Debug)]
struct Entry<T> {
    source: Arc<T>,
    /// Since the last sweep.
    used: bool,
    kept: Kept,
}

/// Entries a [`SourceCache`] holds before its first sweep.
const CACHE_ENTRIES: usize = 512;

impl<T> Default for SourceCache<T> {
    fn default() -> Self {
        Self {
            map: FxHashMap::default(),
            limit: CACHE_ENTRIES,
            searched: Searched::default(),
        }
    }
}

impl<T> SourceCache<T> {
    /// The source for `hash`, marked as used.
    pub fn get(&mut self, hash: u64) -> Option<Arc<T>> {
        let entry = self.map.get_mut(&hash)?;
        entry.used = true;
        entry.kept.touch();
        Some(entry.source.clone())
    }

    /// Adds `source` of about `bytes` for `hash`, sweeping first when full.
    pub fn insert(&mut self, hash: u64, source: Arc<T>, bytes: u64) {
        if self.map.len() >= self.limit {
            self.map.retain(|_, entry| std::mem::take(&mut entry.used));
            self.limit = (2 * self.map.len()).max(CACHE_ENTRIES);
        }
        cache_memory::make_room(&mut self.map, &mut self.searched, bytes, |entry| {
            &entry.kept
        });
        let entry = Entry {
            source,
            used: true,
            kept: Kept::new(bytes),
        };
        self.map.insert(hash, entry);
    }
}

/// What a raster is of: layer pixels, and texels per pixel (bits).
type RasterKey = (IRect, u64);

/// The images a vector source rendered, reused while the request is the
/// same: layers that only move, turn or fade are rasterized once, not every
/// frame (the images are only ever read).
#[derive(Debug, Default)]
pub struct RenderMemo {
    entries: Mutex<Entries>,
    /// Rasters handed out to this frame's sources without being kept: parts of the
    /// frame's vector atlas ([`crate::batch::VectorBatch`]), and how many more sources
    /// take each. Layers that show the same shape in space, each at its own distance,
    /// need it at as many scales in one frame.
    once: Mutex<Once>,
    /// Those it was drawn at before: a layer drawn again at the same
    /// transform is likely to stay there, so that raster is kept.
    drawn: Mutex<rustc_hash::FxHashSet<RasterKey>>,
}

/// The remembered rasters of one [`RenderMemo`].
#[derive(Debug, Default)]
struct Entries {
    of: FxHashMap<RasterKey, Weak<MemoEntry>>,
    /// As many until those are looked for that are gone.
    sweep: usize,
}

#[derive(Debug, Default)]
struct Once {
    /// The frame that gave them ([`RenderMemo::give_once`]).
    turn: u64,
    images: FxHashMap<RasterKey, (GpuImage, u32)>,
}

/// As many different rasters of one drawing are known to have been drawn.
const DRAWN_KEYS: usize = 4096;

// Hundreds of content versions can survive a source-cache sweep. Keep the
// rasters separately so an animated shape or text layer cannot pin a full
// texture for every version. A lookup needs only its source's weak handle.
#[derive(Default)]
struct Rasters {
    entries: std::collections::VecDeque<Arc<MemoEntry>>,
    bytes: u64,
}

static RASTERS: std::sync::LazyLock<Mutex<Rasters>> =
    std::sync::LazyLock::new(|| Mutex::new(Rasters::default()));

impl Rasters {
    fn remove(&mut self, i: usize) {
        if let Some(entry) = self.entries.remove(i) {
            self.bytes -= entry.image.byte_size();
        }
    }
    fn forget(&mut self, weak: &Weak<MemoEntry>) {
        if weak.strong_count() > 0
            && let Some(i) = self
                .entries
                .iter()
                .position(|e| std::ptr::eq(Arc::as_ptr(e), weak.as_ptr()))
        {
            self.remove(i);
        }
    }
}

impl Drop for RenderMemo {
    fn drop(&mut self) {
        let entries = std::mem::take(&mut self.entries.get_mut().of);
        if entries.values().any(|entry| entry.strong_count() > 0) {
            let mut rasters = RASTERS.lock();
            entries.values().for_each(|entry| rasters.forget(entry));
        }
    }
}

#[derive(Debug)]
struct MemoEntry {
    gpu: Weak<GpuContext>,
    /// [`bae_gpu::stopped_submissions`] when it was drawn: part of the
    /// image may be missing after another.
    stopped: u64,
    _charge: bae_render::cache::RetainedGpuBytes,
    image: GpuImage,
}

impl RenderMemo {
    /// The image for `roi` at `scale` on `gpu`: the remembered one, or `render`'s.
    pub fn get_or_render(
        &self,
        gpu: &Arc<GpuContext>,
        roi: IRect,
        scale: f64,
        render: impl FnOnce() -> Result<GpuImage, RenderError>,
    ) -> Result<GpuImage, RenderError> {
        if let Some(image) = self.get(gpu, roi, scale) {
            return Ok(image);
        }
        let image = render()?;
        // Rendered by itself, maybe at another size each frame: the one before is not
        // needed any more.
        let before = std::mem::take(&mut self.entries.lock().of);
        if !before.is_empty() {
            let mut rasters = RASTERS.lock();
            before.values().for_each(|entry| rasters.forget(entry));
        }
        self.remember(gpu, roi, scale, &image);
        Ok(image)
    }

    /// The remembered image for `roi` at `scale` on `gpu` (or one handed
    /// out once, which it gives up).
    pub fn get(&self, gpu: &Arc<GpuContext>, roi: IRect, scale: f64) -> Option<GpuImage> {
        use std::collections::hash_map::Entry;
        if let Entry::Occupied(mut once) = self.once.lock().images.entry((roi, scale.to_bits())) {
            let (image, uses) = once.get_mut();
            if *uses > 1 {
                *uses -= 1;
                return Some(image.clone());
            }
            return Some(once.remove().0);
        }
        self.kept(gpu, roi, scale)
    }

    /// Hands `image` out for `roi` at `scale` to the next `uses`
    /// [`RenderMemo::get`]s, without keeping it. Those of another `turn` that nobody
    /// took are given up.
    pub fn give_once(&self, turn: u64, roi: IRect, scale: f64, image: GpuImage, uses: u32) {
        let mut once = self.once.lock();
        if std::mem::replace(&mut once.turn, turn) != turn {
            once.images.clear();
        }
        let key = (roi, scale.to_bits());
        once.images.insert(key, (image, uses.max(1)));
    }

    /// Marks it drawn for `roi` at `scale`; whether it was drawn so before.
    pub fn drawn_again(&self, roi: IRect, scale: f64) -> bool {
        let mut drawn = self.drawn.lock();
        if drawn.len() >= DRAWN_KEYS {
            drawn.clear();
        }
        !drawn.insert((roi, scale.to_bits()))
    }

    /// The remembered image for `roi` at `scale` on `gpu`.
    pub(crate) fn kept(&self, gpu: &Arc<GpuContext>, roi: IRect, scale: f64) -> Option<GpuImage> {
        use bae_render::cache::RetainedGpuBytes;
        let gpu = Arc::downgrade(gpu);
        let e = (self.entries.lock().of.get(&(roi, scale.to_bits())))?.upgrade()?;
        (e.gpu.ptr_eq(&gpu)
            && e.stopped == bae_gpu::stopped_submissions()
            && RetainedGpuBytes::within_budget())
        .then(|| e.image.clone())
    }

    /// Remembers `image` as the one for `roi` at `scale` on `gpu`.
    pub fn remember(&self, gpu: &Arc<GpuContext>, roi: IRect, scale: f64, image: &GpuImage) {
        use bae_render::cache::RetainedGpuBytes;
        let gpu = Arc::downgrade(gpu);
        let bytes = image.byte_size();
        // Small in tests: a frame of small rasters is more than it holds.
        const RASTER_LIMIT: u64 = if cfg!(test) { 256 << 10 } else { 128 << 20 };
        if bytes <= RASTER_LIMIT {
            let key = (roi, scale.to_bits());
            let mut rasters = RASTERS.lock();
            let mut remembered = self.entries.lock();
            if let Some(entry) = remembered.of.remove(&key) {
                rasters.forget(&entry);
            }
            while rasters.bytes + bytes > RASTER_LIMIT {
                rasters.remove(0);
            }
            loop {
                if let Some(charge) = RetainedGpuBytes::claim(bytes) {
                    let entry = Arc::new(MemoEntry {
                        gpu,
                        stopped: bae_gpu::stopped_submissions(),
                        image: image.clone(),
                        _charge: charge,
                    });
                    if remembered.of.len() >= remembered.sweep {
                        remembered.of.retain(|_, entry| entry.strong_count() > 0);
                        remembered.sweep = (2 * remembered.of.len()).max(16);
                    }
                    remembered.of.insert(key, Arc::downgrade(&entry));
                    rasters.bytes += bytes;
                    rasters.entries.push_back(entry);
                    break;
                }
                if rasters.entries.is_empty() {
                    break;
                }
                rasters.remove(0);
            }
        }
    }
}

impl ShapeSource {
    /// A source drawing `scene` (layer space).
    pub fn new(scene: Arc<VectorScene>) -> Self {
        Self {
            bounds: pixel_bounds(&scene),
            hash: scene.content_hash(),
            scene,
            memo: Arc::default(),
            #[cfg(any(windows, target_os = "macos"))]
            shared: None,
            placed: Mutex::default(),
        }
    }

    /// The display list.
    pub fn scene(&self) -> &Arc<VectorScene> {
        &self.scene
    }

    /// Where the frame's batch puts its rasters: equal drawings share them.
    fn batched(&self) -> &Arc<RenderMemo> {
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(shared) = &self.shared {
            return &shared.memo;
        }
        &self.memo
    }

    /// Renders `roi` at `scale` on `gpu` with the shared Vello renderer.
    pub fn render_on(
        &self,
        gpu: &Arc<GpuContext>,
        roi: IRect,
        scale: f64,
    ) -> Result<GpuImage, RenderError> {
        let roi = roi.intersect(&self.bounds);
        // Drawn with the frame's other rasters.
        if let Some(image) = self.batched().get(gpu, roi, scale) {
            return Ok(image);
        }
        self.memo.get_or_render(gpu, roi, scale, || {
            let draw = || VelloRenderer::shared(gpu)?.render_region(gpu, roi, scale, &*self.scene);
            // The per-layer memo above still holds this layer's own scale and
            // ROI when another instance of the drawing asks for a different one.
            #[cfg(any(windows, target_os = "macos"))]
            if let Some(shared) = &self.shared {
                return shared.memo.get_or_render(gpu, roi, scale, draw);
            }
            draw()
        })
    }

    /// Renders `roi` at `scale` with a specific renderer (e.g. a forced backend).
    pub fn render_with(
        &self,
        renderer: &VelloRenderer,
        gpu: &GpuContext,
        roi: IRect,
        scale: f64,
    ) -> Result<GpuImage, RenderError> {
        renderer.render_region(gpu, roi.intersect(&self.bounds), scale, self.scene.as_ref())
    }
}

impl LayerSource for ShapeSource {
    fn effect_box(&self, matrix: [f64; 6]) -> bae_render::Rect {
        let own = self.scene.source_rect(true).map_or_else(
            || self.bounds.to_rect(),
            |r| bae_render::Rect::new(r.x0, r.y0, r.x1, r.y1),
        );
        let r = kurbo::Affine::new(matrix)
            .transform_rect_bbox(kurbo::Rect::new(own.x0, own.y0, own.x1, own.y1));
        bae_render::Rect::new(r.x0, r.y0, r.x1, r.y1)
    }

    fn size(&self) -> [u32; 2] {
        // `[0, w) × [0, h)` covers the positive quadrant of the content; see
        // `bounds` for the full extent.
        [self.bounds.x1.max(0) as u32, self.bounds.y1.max(0) as u32]
    }

    /// Layer-pixel bounds of the content; may start at negative coordinates
    /// (shapes are drawn around the layer origin).
    fn bounds(&self) -> IRect {
        self.bounds
    }

    fn content_hash(&self, _time: Time) -> u64 {
        self.hash
    }

    fn placed(&self, matrix: [f64; 6], bounds: IRect) -> Option<Arc<dyn LayerSource>> {
        Some(self.placed_within(matrix, bounds, None))
    }

    /// A layer in space is drawn at the size it has from the camera, and one with motion
    /// blur at its largest, so both are drawn again as they move: with the frame's other
    /// vector rasters, in one pass. (A thousand moving shapes in space, one by one, took
    /// 220 ms a frame, twenty times what they take together.)
    fn batch(&self, batches: &mut FrameBatches, request: &SourceRequest) {
        if self.scene.needs_passes() {
            return;
        }
        let gpu = batches.gpu().clone();
        batches.get::<crate::batch::VectorBatch>().add(
            &gpu,
            self.scene.clone(),
            self.batched(),
            request.roi.intersect(&self.bounds),
            request.scale,
        );
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        request: &SourceRequest,
    ) -> Result<GpuImage, RenderError> {
        self.render_on(ctx.gpu, request.roi, request.scale)
    }
}

impl ShapeSource {
    /// [`LayerSource::placed`], drawing only the part inside `clip` (layer
    /// pixels) when given: vector footage shows its artboard.
    pub fn placed_within(
        &self,
        matrix: [f64; 6],
        bounds: IRect,
        clip: Option<Rect>,
    ) -> Arc<dyn LayerSource> {
        use std::hash::{Hash, Hasher};
        let transform =
            Affine::translate((-f64::from(bounds.x0), -f64::from(bounds.y0))) * Affine::new(matrix);
        let clip_bits = clip.map(|c| [c.x0, c.y0, c.x1, c.y1].map(f64::to_bits));
        let mut h = rustc_hash::FxHasher::default();
        (
            "placed shape",
            self.hash,
            matrix.map(f64::to_bits),
            bounds,
            clip_bits,
        )
            .hash(&mut h);
        // A move by whole render texels only changes where the image is used.
        let memo = {
            #[cfg(any(windows, target_os = "macos"))]
            let mut rasters = match &self.shared {
                Some(shared) => shared.placed.lock(),
                None => self.placed.lock(),
            };
            #[cfg(not(any(windows, target_os = "macos")))]
            let mut rasters = self.placed.lock();
            let key = (transform.as_coeffs().map(f64::to_bits), clip_bits);
            if rasters.len() >= PLACED_RASTERS && !rasters.contains_key(&key) {
                rasters.clear();
            }
            rasters.entry(key).or_default().clone()
        };
        Arc::new(PlacedShape {
            scene: self.scene.clone(),
            transform,
            clip,
            bounds,
            hash: h.finish(),
            memo,
        })
    }
}

/// Equal display lists can share a raster even when the project paths differ.
/// The provider's index has only weak references, so it cannot pin textures.
#[cfg(any(windows, target_os = "macos"))]
#[derive(Debug)]
struct SharedDrawing {
    scene: Arc<VectorScene>,
    memo: Arc<RenderMemo>,
    /// Placed rasters, as [`ShapeSource`]'s own: equal drawings at the same
    /// sub-texel transform share one (one texture, one composite draw).
    placed: Mutex<FxHashMap<PlacedKey, Arc<RenderMemo>>>,
}

#[cfg(any(windows, target_os = "macos"))]
#[derive(Debug, Default)]
struct SharedDrawings {
    by_hash: FxHashMap<u64, Weak<SharedDrawing>>,
    next_sweep: usize,
}

#[cfg(any(windows, target_os = "macos"))]
impl SharedDrawings {
    fn share(&mut self, mut source: ShapeSource) -> ShapeSource {
        let shared = self
            .by_hash
            .get(&source.hash)
            .and_then(Weak::upgrade)
            .filter(|drawing| drawing.scene == source.scene);
        let shared = shared.unwrap_or_else(|| {
            if self.by_hash.len() >= self.next_sweep {
                self.by_hash
                    .retain(|_, drawing| drawing.strong_count() != 0);
                self.next_sweep = (2 * self.by_hash.len()).max(CACHE_ENTRIES);
            }
            let drawing = Arc::new(SharedDrawing {
                scene: source.scene.clone(),
                memo: Arc::default(),
                placed: Mutex::default(),
            });
            self.by_hash.insert(source.hash, Arc::downgrade(&drawing));
            drawing
        });
        source.scene = shared.scene.clone();
        source.shared = Some(shared);
        source
    }
}

/// Creates [`ShapeSource`]s for [`crate::SHAPE_PROVIDER`] content. Sources are
/// cached by `CustomContent::hash` (a small cache: one entry per visible shape
/// layer and frame is typical).
#[derive(Debug, Default)]
pub struct ShapeProvider {
    cache: Mutex<SourceCache<ShapeSource>>,
    #[cfg(any(windows, target_os = "macos"))]
    drawings: Mutex<SharedDrawings>,
    warnings: Mutex<Vec<String>>,
}

impl ShapeProvider {
    /// An empty provider.
    pub fn new() -> Self {
        Self::default()
    }

    /// The display list for custom content: an `EvaluatedLayer` from 03 or a
    /// ready `VectorScene`.
    pub fn scene_of(&self, content: &CustomContent) -> Result<Arc<VectorScene>, RenderError> {
        if let Some(scene) = content.data.downcast_ref::<VectorScene>() {
            return Ok(Arc::new(scene.clone()));
        }
        if let Some(layer) = content.data.downcast_ref::<EvaluatedLayer>() {
            let mut warnings = Vec::new();
            let scene = crate::shape_layer_scene(layer, &mut warnings);
            if !warnings.is_empty() {
                let mut all = self.warnings.lock();
                for w in warnings {
                    if !all.contains(&w) {
                        all.push(w);
                    }
                }
            }
            return Ok(Arc::new(scene));
        }
        Err(RenderError::Other(format!(
            "{}: `{}` content must be an EvaluatedLayer or a VectorScene",
            content.prim, content.provider
        )))
    }
}

impl SourceProvider for ShapeProvider {
    fn id(&self) -> &str {
        crate::SHAPE_PROVIDER
    }

    /// The fills' outlines in layer pixels, for Advanced 3D extrusion (04).
    fn outlines(&self, content: &CustomContent) -> Option<Arc<bae_render::source::Outlines>> {
        let scene = self.scene_of(content).ok()?;
        let mut out = bae_render::source::Outlines::default();
        collect_outlines(&scene.items, &mut out);
        Some(Arc::new(out))
    }

    fn source(&self, content: &CustomContent) -> Result<Arc<dyn LayerSource>, RenderError> {
        if let Some(hit) = self.cache.lock().get(content.hash) {
            return Ok(hit);
        }
        let source = ShapeSource::new(self.scene_of(content)?);
        #[cfg(any(windows, target_os = "macos"))]
        let source = self.drawings.lock().share(source);
        let source = Arc::new(source);
        let bytes = source.scene.bytes();
        self.cache
            .lock()
            .insert(content.hash, source.clone(), bytes);
        Ok(source)
    }
}

/// Builds the shared vector renderer during the app's warm-up
/// (`bae_gpu::warm_up`), before the first shape or text layer is drawn.
#[derive(Debug, Default)]
pub struct VectorWarmUp;

impl bae_gpu::WarmUp for VectorWarmUp {
    fn name(&self) -> &str {
        "vector renderer"
    }

    /// Right after the fonts (text and shapes need it).
    fn priority(&self) -> u8 {
        1
    }

    fn run(&self, gpu: &Arc<GpuContext>) -> Result<(), String> {
        VelloRenderer::warm(gpu).map_err(|e| e.to_string())
    }
}

/// Flattened fill outlines of `items` (layer pixels): a gradient fill takes
/// its average stop colour.
fn collect_outlines(items: &[DrawItem], out: &mut bae_render::source::Outlines) {
    for item in items {
        match item {
            DrawItem::Fill(f) => {
                let mut color = match &f.brush {
                    Brush::Solid(c) => *c,
                    Brush::Gradient(g) if !g.stops.is_empty() => {
                        let n = g.stops.len() as f32;
                        g.stops.iter().fold([0.0; 4], |a, s| {
                            std::array::from_fn(|k| a[k] + s.color[k] / n)
                        })
                    }
                    Brush::Gradient(_) => [0.0; 4],
                };
                color[3] *= f.opacity;
                let mut contours: Vec<Vec<[f64; 2]>> = Vec::new();
                bae_render::mask::flatten(f.transform * &f.path, 0.25, |el| match el {
                    kurbo::PathEl::MoveTo(p) => contours.push(vec![[p.x, p.y]]),
                    kurbo::PathEl::LineTo(p) => {
                        if let Some(c) = contours.last_mut() {
                            c.push([p.x, p.y]);
                        }
                    }
                    _ => {}
                });
                out.fills
                    .push(bae_render::source::OutlineFill { color, contours });
            }
            DrawItem::Layer(l) => collect_outlines(&l.items, out),
            DrawItem::Stroke(_) | DrawItem::Image(_) => {}
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Whether Vello draws `scene` into a picture of `size`, or finds no room for it.
    pub(crate) fn is_drawn(
        renderer: &VelloRenderer,
        gpu: &GpuContext,
        scene: &vello::Scene,
        [width, height]: [u32; 2],
    ) -> bool {
        let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: VELLO_FORMAT,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        mark(gpu, &texture);
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        renderer
            .render_into(gpu, scene, &view, width, height)
            .unwrap();
        first_texel(gpu, &texture).unwrap() != MARK
    }

    thread_local! {
        /// Parts of pictures drawn, of drawings Vello has no room for at once.
        pub(crate) static PARTS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    /// A drawing Vello has no room for at once is drawn in parts: as it would be in one, groups,
    /// blend modes, clips and all.
    #[test]
    fn a_drawing_that_is_too_much_is_drawn_in_parts() {
        use crate::{BlendMode, Brush, ClipDraw, FillDraw, FillRule, LayerDraw, StrokeDraw};
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let renderer = VelloRenderer::shared(&gpu).unwrap();
        if renderer.vello().is_none() {
            return;
        }
        let stars = |n: usize| -> Vec<DrawItem> {
            let star = |k: usize| {
                let (x, y) = ((k * 97 % 1900) as f64, (k * 61 % 1060) as f64);
                let path = crate::load::tests::star(x, y, 20.0, k as f64);
                let brush = |r| Brush::Solid([r, 0.4, 0.2, 1.0]);
                let fill = FillDraw {
                    path: path.clone(),
                    transform: Affine::IDENTITY,
                    rule: FillRule::NonZero,
                    brush: brush(k as f32 % 7.0 / 7.0),
                    opacity: 0.8,
                };
                let stroke = StrokeDraw {
                    path,
                    transform: Affine::IDENTITY,
                    style: crate::StrokeStyle {
                        width: 2.0,
                        ..Default::default()
                    },
                    brush: brush(1.0),
                    opacity: 0.6,
                    outline: None,
                };
                [DrawItem::Fill(fill), DrawItem::Stroke(stroke)]
            };
            (0..n).flat_map(star).collect()
        };
        let groups = |n: usize| {
            let mut items = stars(n);
            let mut group = LayerDraw::new(0.5, BlendMode::Multiply, stars(n / 4));
            group.clip = Some(Box::new(ClipDraw {
                path: kurbo::Shape::to_path(&kurbo::Circle::new((900.0, 500.0), 420.0), 0.1),
                transform: Affine::rotate_about(0.2, (900.0, 500.0)),
                rule: FillRule::NonZero,
            }));
            items.push(DrawItem::Layer(group));
            VectorScene { items }
        };
        let roi = IRect::from_size(1920, 1080);
        let draw = |scene: &VectorScene| {
            PARTS.with(|n| n.set(0));
            let image = renderer.render_region(&gpu, roi, 1.0, scene).unwrap();
            let read = bae_gpu::transfer::read_texture(&gpu, &image.texture).unwrap();
            (read.data, PARTS.with(std::cell::Cell::get))
        };
        let few = groups(600);
        let (whole, one) = draw(&few);
        let full = crate::load::tests::FILLED.with(|f| f.replace(0.02));
        let (parts, several) = draw(&few);
        crate::load::tests::FILLED.with(|f| f.set(full));
        assert_eq!(one, 0);
        assert!(several > 4, "{several} parts");
        // (Of what hardly shows the colour is anything.)
        let shown = |data: &[u8]| -> Vec<[u32; 4]> {
            let pixel = |p: &[u8; 4]| {
                let [r, g, b, a] = p.map(u32::from);
                [r, g, b, 255].map(|v| v * a / 255)
            };
            data.as_chunks::<4>().0.iter().map(pixel).collect()
        };
        let (whole, parts) = (shown(&whole), shown(&parts));
        let off = |(a, b): (&[u32; 4], &[u32; 4])| (0..4).map(|i| a[i].abs_diff(b[i])).max();
        let off: Vec<_> = whole.iter().zip(&parts).filter_map(off).collect();
        let other: Vec<_> = (off.iter().enumerate().filter(|(_, d)| **d > 2))
            .map(|(i, d)| (i % 1920, i / 1920, *d))
            .collect();
        println!(
            "{several} parts: {} differ: {:?}",
            other.len(),
            &other[..other.len().min(40)]
        );
        assert!(other.is_empty());
        // What there is no room for in one render.
        let (many, several) = draw(&groups(12_000));
        assert!(several > 1);
        let lit = |data: &[u8]| data.as_chunks::<4>().0.iter().filter(|p| p[3] > 0).count();
        assert!(lit(&many) > 1_500_000, "{}", lit(&many));
    }

    /// A drawing Vello has no room for is an error, one that nearly fills it is not.
    #[test]
    fn a_drawing_that_is_too_much_says_so() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let renderer = VelloRenderer::shared(&gpu).unwrap();
        if renderer.vello().is_none() {
            return;
        }
        let stars = |n: usize| {
            let mut scene = vello::Scene::new();
            for k in 0..n {
                let (x, y) = ((k * 97 % 1900) as f64, (k * 61 % 1060) as f64);
                let star = crate::load::tests::star(x, y, 20.0, k as f64);
                let color = Color::from_rgb8(200, 60, 20);
                let pen = kurbo::Stroke::new(2.0);
                scene.fill(peniko::Fill::NonZero, Affine::IDENTITY, color, None, &star);
                scene.stroke(&pen, Affine::IDENTITY, color, None, &star);
            }
            renderer.render(&gpu, &scene, 1920, 1080)
        };
        // (More than counts as safe, and yet it is drawn.)
        assert!(stars(3000).is_ok());
        assert!(matches!(stars(8000), Err(RenderError::TooManyShapes)));
    }
}
