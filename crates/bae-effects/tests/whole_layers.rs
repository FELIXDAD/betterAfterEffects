//! Layers are worked on only where something of them can show: behind a track matte, under
//! an adjustment layer's masks, and where the comp in them has anything at all. That is a
//! matter of speed. Random comps are the same as with every layer worked on whole
//! ([`RenderRequest::whole_layers`]): to the last bit where layers lie on whole pixels, at
//! 32 bits by one in a hundred thousand at most; where one is moved or scaled, and so read
//! between its pixels, by half a level of 8 bits at most.

mod common;

use std::sync::Arc;

use bae_anim::Pace;
use bae_gpu::GpuContext;
use bae_model::{BezierPath, PrimPath, Time, Value};
use bae_render::anim::SHAPE_PROVIDER;
use bae_render::input::TrackMatte;
use bae_render::source::{Ink, SourceProvider, SourceRequest};
use bae_render::{
    BitDepth, BlendMode, CompMotionBlur, CustomContent, EncodeContext, GpuImage, IRect,
    LayerContent, LayerSample, LayerSource, MaskMode, RenderComp, RenderError, RenderLayer,
    RenderMask, RenderPurpose, RenderRequest, Renderer, RendererConfig, Resolution, TrackMatteMode,
};
use common::{F32, Pixels, Rng, context, values};
use glam::{DAffine2, DMat4, DVec2, DVec3};

const SIZE: [u32; 2] = [180, 120];

/// A soft ellipse with stripes in it: a picture with clear edges (`shape`: not), or drawn
/// around the layer's origin at any density, as shapes are.
#[derive(Clone)]
struct Blob {
    rect: IRect,
    seed: u64,
    shape: bool,
}

impl Blob {
    fn at(&self, x: f64, y: f64) -> [f32; 4] {
        let r = self.rect.to_rect();
        let (cx, cy) = ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0);
        let (rx, ry) = ((r.x1 - r.x0) / 3.0, (r.y1 - r.y0) / 3.0);
        let d = 1.0 - (((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2)).sqrt();
        let a = (d * rx.min(ry) / 2.0).clamp(0.0, 1.0) as f32;
        let k = (self.seed % 7 + 3) as f64;
        let stripes = |t: f64| (0.5 + 0.5 * (t / k).sin()) as f32;
        [stripes(x) * a, stripes(y + 9.0) * a, stripes(x + y) * a, a]
    }
}

struct Drawn(Blob, Arc<GpuContext>);

impl LayerSource for Drawn {
    fn size(&self) -> [u32; 2] {
        self.0.rect.size()
    }

    fn bounds(&self) -> IRect {
        self.0.rect
    }

    fn content_hash(&self, _: Time) -> u64 {
        self.0.seed
    }

    /// Of a picture, as a decoded one with transparent margins says it.
    fn ink(&self, _: &SourceRequest) -> Ink {
        let r = self.0.rect.to_rect();
        let [x, y] = [(r.x1 - r.x0) / 6.0, (r.y1 - r.y0) / 6.0];
        let ellipse = bae_render::Rect::new(r.x0 + x, r.y0 + y, r.x1 - x, r.y1 - y);
        match self.0.shape {
            true => Ink::Unknown,
            false => Ink::Within(ellipse.round_out()),
        }
    }

    fn render(
        &self,
        _: &mut EncodeContext<'_>,
        request: &SourceRequest,
    ) -> Result<GpuImage, RenderError> {
        // A shape is drawn as densely as it shows, a picture is what it is.
        let scale = if self.0.shape { request.scale } else { 1.0 };
        let roi = request.roi;
        let texels = IRect::from_size(
            (f64::from(roi.width()) * scale).ceil().max(1.0) as u32,
            (f64::from(roi.height()) * scale).ceil().max(1.0) as u32,
        );
        let pixels = Pixels::new(texels, |x, y| {
            let at = |v: i32, from: i32| f64::from(from) + (f64::from(v) + 0.5) / scale;
            self.0.at(at(x, roi.x0), at(y, roi.y0))
        });
        let mut image = pixels.upload(&self.1, F32);
        image.rect = roi;
        image.pixel_scale = 1.0 / scale;
        Ok(image)
    }
}

struct Blobs(&'static str, Arc<GpuContext>);

impl SourceProvider for Blobs {
    fn id(&self) -> &str {
        self.0
    }

    fn source(&self, content: &CustomContent) -> Result<Arc<dyn LayerSource>, RenderError> {
        let blob = content.data.downcast_ref::<Blob>().expect("a blob");
        Ok(Arc::new(Drawn(blob.clone(), self.1.clone())))
    }
}

/// Effects that take long, wait for something or read other times.
const LEFT_OUT: &[&str] = &[
    "Playgnd",
    "Particle",
    "Foam",
    "Shatter",
    "Caustics",
    "Wave",
    "Water",
    "Roto",
    "Samurai",
    "Refine",
    "Timewarp",
    "Time",
    "Echo",
    "Stabil",
    "Camera",
    "Detail",
    "Audio",
    "Snow",
    "Rain",
    "Hair",
    "Bubbles",
    "Ball",
    "Pixel Poly",
    "Mr",
    "Flo",
    "Deflicker",
    "Rolling",
    "Paint",
    "Puppet",
    "Text",
    "Numbers",
    "OCIO",
    "Profile",
];

/// What most layers have.
const USUAL: &[&str] = &[
    "ADBE Gaussian Blur 2",
    "ADBE Tint",
    "ADBE Drop Shadow",
    "ADBE Glo2",
    "ADBE Fill",
    "ADBE CurvesCustom",
    "ADBE Easy Levels2",
    "ADBE HUE SATURATION",
    "ADBE Exposure2",
    "ADBE Geometry2",
    "ADBE Ramp",
    "ADBE Sharpen",
    "ADBE Invert",
];

struct Scenes<'a> {
    rng: Rng,
    effects: &'a [&'static bae_effects::Builtin],
    /// Those a part of which is drawn alone: every other comp has no others.
    cut: &'a [&'static bae_effects::Builtin],
    cut_only: bool,
    /// Every layer lies on whole texels at every resolution tried.
    whole: bool,
    layers: u32,
}

impl Scenes<'_> {
    fn one_in(&mut self, n: u32) -> bool {
        self.rng.next() < 1.0 / f64::from(n)
    }

    fn pick(&mut self, n: usize) -> usize {
        ((self.rng.next() * n as f64) as usize).min(n - 1)
    }

    fn placed(&mut self, [w, h]: [f64; 2]) -> DAffine2 {
        let r = &mut self.rng;
        let at = DVec2::new(
            r.within(-0.1, 1.1) * f64::from(SIZE[0]),
            r.within(-0.1, 1.1) * f64::from(SIZE[1]),
        );
        // Half of them by whole pixels: only those have their effects cut.
        let (turn, scale, whole) = match (r.next() * 6.0) as i32 {
            0..=2 => (0.0, DVec2::ONE, true),
            3 => (
                0.0,
                DVec2::new(r.within(0.3, 2.0), r.within(0.3, 2.0)),
                false,
            ),
            4 => (r.within(-3.0, 3.0), DVec2::splat(r.within(0.3, 1.8)), false),
            _ => (0.0, DVec2::ONE, false),
        };
        if self.whole {
            // (Sizes, too: a third of the resolution, or half.)
            let by = DVec2::new(w, h) / 2.0;
            return DAffine2::from_translation(((at - by) / 6.0).round() * 6.0);
        }
        let at = if whole { at.round() } else { at };
        DAffine2::from_scale_angle_translation(scale, turn, at)
            * DAffine2::from_translation(-(DVec2::new(w, h) / 2.0).round())
    }

    fn mask(&mut self, layer: &PrimPath, n: usize, [w, h]: [f64; 2]) -> RenderMask {
        let modes = [
            MaskMode::Add,
            MaskMode::Subtract,
            MaskMode::Intersect,
            MaskMode::Lighten,
            MaskMode::Darken,
            MaskMode::Difference,
        ];
        let r = &mut self.rng;
        let vertices: Vec<[f64; 2]> = (0..4)
            .map(|_| [r.within(-0.1, 1.1) * w, r.within(-0.1, 1.1) * h])
            .collect();
        let feather = if r.next() < 0.4 {
            r.within(0.0, 25.0) as f32
        } else {
            0.0
        };
        RenderMask {
            path: layer.child(&format!("mask{n}")).unwrap(),
            shape: BezierPath {
                in_tangents: vec![[0.0; 2]; vertices.len()],
                out_tangents: vec![[4.0, -3.0]; vertices.len()],
                vertices,
                closed: true,
                feather: Vec::new(),
            },
            mode: modes[self.pick(modes.len())],
            inverted: self.one_in(5),
            opacity: if self.one_in(3) { 0.6 } else { 1.0 },
            feather: [feather; 2],
            expansion: if self.one_in(5) { 5.0 } else { 0.0 },
            linear_falloff: false,
            motion: Vec::new(),
        }
    }

    fn comp(&mut self, path: &PrimPath, depth: u32) -> RenderComp {
        let mut comp = RenderComp::new(path.clone(), SIZE[0], SIZE[1]);
        let blurs = !self.whole && self.one_in(5);
        if blurs {
            comp.motion_blur = Some(Arc::new(CompMotionBlur {
                times: (0..8).map(Time::from_flicks).collect(),
                cameras: vec![None; 8],
                lights: Vec::new(),
                adaptive_limit: 128,
            }));
        }
        let count = 2 + self.pick(4);
        for i in 0..count {
            self.layers += 1;
            let at = path.child(&format!("l{i}")).unwrap();
            let r = &mut self.rng;
            let size = [r.within(20.0, 200.0).round(), r.within(20.0, 140.0).round()];
            let [w, h] = size.map(|v| v as i32);
            let seed = (r.next() * 1e9) as u64;
            let color = [r.next(), r.next(), r.next(), 1.0].map(|v| v as f32);
            // (Nested comps twice as often as the others.)
            let kind = self.pick(if depth < 2 { 6 } else { 4 });
            let content = match kind {
                0 => LayerContent::Solid {
                    color,
                    width: w as u32,
                    height: h as u32,
                },
                1 | 2 => {
                    let shape = kind == 1;
                    let rect = if shape {
                        IRect::new(-w / 2, -h / 2, w - w / 2, h - h / 2)
                    } else {
                        IRect::new(0, 0, w, h)
                    };
                    let provider = if shape {
                        SHAPE_PROVIDER
                    } else {
                        "test.picture"
                    };
                    LayerContent::Custom(CustomContent {
                        provider: provider.into(),
                        prim: at.clone(),
                        size: None,
                        hash: seed,
                        data: Arc::new(Blob { rect, seed, shape }),
                    })
                }
                3 => LayerContent::Solid {
                    color: [1.0; 4],
                    width: SIZE[0],
                    height: SIZE[1],
                },
                _ => {
                    let nested = at.child("comp").unwrap();
                    LayerContent::Comp(Arc::new(self.comp(&nested, depth + 1)))
                }
            };
            let size = match kind {
                0 | 2 => size,
                1 => [0.0; 2],
                _ => SIZE.map(f64::from),
            };
            let mut layer = RenderLayer::new(at.clone(), content);
            layer.transform = self.placed(size);
            // (What is said of it may be wrong: the picture is the same.)
            let paces = [Pace::Unknown, Pace::Still, Pace::Playing];
            layer.pace = paces[self.pick(paces.len())];
            layer.continuous = kind == 4 && self.one_in(3);
            if self.one_in(3) {
                layer.opacity = 0.7;
            }
            if self.one_in(3) {
                layer.blend_mode = BlendMode::ALL[self.pick(BlendMode::ALL.len())];
            }
            layer.preserve_transparency = self.one_in(12);
            layer.bicubic = self.one_in(6);
            layer.adjustment = kind != 1 && i > 0 && self.one_in(4);
            if self.one_in(3) {
                let area = if kind == 1 { [60.0; 2] } else { size };
                let n = 1 + self.pick(3);
                layer.masks = (0..n).map(|n| self.mask(&at, n, area)).collect();
            }
            let most = if self.one_in(2) { 0 } else { 3 };
            for n in 0..most {
                let from = if self.cut_only {
                    self.cut
                } else {
                    self.effects
                };
                let usual = self.one_in(2);
                let fx = if usual {
                    common::builtin(USUAL[self.pick(USUAL.len())])
                } else {
                    from[self.pick(from.len())]
                };
                let mut params = values(fx, &mut self.rng, SIZE.map(f64::from));
                for (_, value) in &mut params {
                    // (Of a blur or an enlargement by thousands the pictures take
                    // gigabytes.)
                    if let Value::Float(v) = value {
                        *v %= 400.0;
                    }
                }
                layer.effects.push(bae_render::RenderEffect {
                    path: at.child(&format!("fx{n}")).unwrap(),
                    effect: fx.info.match_name.to_owned(),
                    enabled: true,
                    params,
                });
            }
            if !layer.adjustment && !self.whole && self.one_in(7) {
                let r = &mut self.rng;
                let turn = DMat4::from_rotation_y(r.within(-0.9, 0.9));
                let turn = turn * DMat4::from_rotation_x(r.within(-0.9, 0.9));
                let center = DVec3::new(size[0] / 2.0, size[1] / 2.0, 0.0);
                let at = DVec3::new(90.0, 60.0, r.within(-40.0, 40.0));
                layer.matrix_3d =
                    Some(DMat4::from_translation(at) * turn * DMat4::from_translation(-center));
            } else if blurs && self.one_in(2) {
                let by = DVec2::new(self.rng.within(-9.0, 9.0), self.rng.within(-9.0, 9.0));
                let sample = |k: i32| LayerSample {
                    transform: DAffine2::from_translation(by * f64::from(k) / 8.0)
                        * layer.transform,
                    matrix_3d: None,
                };
                layer.motion_samples = (0..8).map(sample).collect();
            }
            comp.layers.push(layer);
        }
        // Mattes: another layer of the comp, shown or not.
        for i in 0..count {
            if !self.one_in(2) {
                continue;
            }
            let modes = [
                TrackMatteMode::Alpha,
                TrackMatteMode::Alpha,
                TrackMatteMode::Luma,
                TrackMatteMode::Luma,
                TrackMatteMode::AlphaInverted,
                TrackMatteMode::LumaInverted,
            ];
            let (layer, mode) = (self.pick(count), modes[self.pick(modes.len())]);
            let used = comp.layers[layer].track_matte.is_some_and(|m| m.layer == i);
            if layer != i && !used && !comp.layers[layer].adjustment {
                comp.layers[i].track_matte = Some(TrackMatte { layer, mode });
                comp.layers[layer].visible = self.one_in(4);
            }
        }
        comp
    }
}

fn renderer(gpu: &Arc<GpuContext>) -> Renderer {
    // Every frame drawn: no frame cache, no layered cache.
    let mut renderer = Renderer::with_config(
        gpu.clone(),
        RendererConfig {
            frame_cache_bytes: 0,
            layer_cache: false,
            ..RendererConfig::default()
        },
    );
    for id in [SHAPE_PROVIDER, "test.picture"] {
        renderer
            .providers_mut()
            .register(Arc::new(Blobs(id, gpu.clone())));
    }
    bae_effects::register(
        &mut bae_model::EffectRegistry::new(),
        renderer.effects_mut(),
    );
    renderer
}

/// What of `comp` differs more than it may, in words. `None`: nothing (or it cannot be
/// drawn: an effect without the file it needs). `exact`: not a bit.
fn differs(
    gpu: &GpuContext,
    renderer: &mut Renderer,
    comp: &RenderComp,
    request: RenderRequest,
    exact: bool,
) -> Option<String> {
    let mut draw = |whole_layers| {
        let request = RenderRequest {
            whole_layers,
            ..request
        };
        // (An export waits for what is still compiled; a preview goes on without.)
        let export = RenderRequest {
            purpose: RenderPurpose::Final,
            ..request
        };
        if request.purpose == RenderPurpose::Preview {
            let _ = renderer.render_frame(comp, &export);
        }
        let mut tries = 0;
        let frame = loop {
            match renderer.render_frame(comp, &request) {
                Ok(frame) if frame.incomplete && tries < 200 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Ok(frame) => break frame,
                Err(e) => {
                    eprintln!("left out: {e}");
                    return None;
                }
            }
        };
        let mut image = frame.image.clone();
        let [w, h] = image.texel_size();
        image.rect = IRect::from_size(w, h);
        // (At 32 bits a blur can end with more than all of the alpha. A layer drawn is cut
        // to that; one as large as the comp may be handed on as it is.)
        let mut pixels = Pixels::download(gpu, &image);
        pixels.data.iter_mut().for_each(|p| p[3] = p[3].min(1.0));
        Some(pixels)
    };
    // What is left in a texture from before shows nowhere: every texture has rubbish in it
    // the one time and nothing the other.
    // (`BAE_LEFT=whole`: whether the old way has the same; `none`: without rubbish.)
    let mode = std::env::var("BAE_LEFT").unwrap_or_default();
    let first = mode == "whole";
    let mut draw =
        |whole, rubbish| bae_render::testing::with_leftovers(gpu, rubbish, || draw(whole));
    let (a, b) = (draw(first, mode != "none")?, draw(true, false)?);
    // (Where the whole one is no number, infinite times the nothing of a layer that is
    // not worked on now, whatever is there instead is as good.)
    let values = || {
        let all = a.data.iter().flatten().zip(b.data.iter().flatten());
        all.filter(|(_, whole)| !whole.is_nan())
    };
    let n = values().filter(|(a, b)| a.to_bits() != b.to_bits()).count();
    let level = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round();
    let levels = values().filter(|(a, b)| level(**a) != level(**b)).count();
    let most_levels = values().map(|(a, b)| (level(*a) - level(*b)).abs());
    let most_levels = most_levels.fold(0.0, f32::max);
    let (_, at, _) = common::max_diff(&a, &b, b.rect);
    let most = values().map(|(a, b)| (a - b).abs());
    // (A difference that is no number is the greatest.)
    let most = most.fold(0.0, |m: f32, d| if d <= m { m } else { d });
    let all = 4 * b.data.len();
    // (At 32 bits a layer drawn in part goes another way through the graphics card, which
    // rounds the last bit otherwise.)
    let same = |(a, b): (&f32, &f32)| {
        a.to_bits() == b.to_bits()
            || request.depth == BitDepth::Float32 && (a - b).abs() <= 1e-5 * b.abs().max(1.0)
    };
    let fine = if exact || std::env::var_os("BAE_EXACT").is_some() {
        values().all(same)
    } else {
        // (Half a level apart shows as one in 8 bits where a value lies between two.)
        most <= 0.5 / 255.0 && most_levels <= 1.0 && levels * 100 <= all
    };
    if std::env::var_os("BAE_TOLD").is_some() && n > 0 {
        eprintln!("DIFF {n} of {all}, {most:e} at most, {levels} by a level");
    }
    (!fine || a.rect != b.rect).then(|| {
        format!("{n} of {all} values, by {most:e} at most, at {at:?}; {levels} of 8 bits, by {most_levels}")
    })
}

/// `comp` with one thing less, every one in turn, also in the comps in it.
fn with_less(comp: &RenderComp) -> Vec<RenderComp> {
    let mut out = Vec::new();
    for (i, l) in comp.layers.iter().enumerate() {
        let mut change = |f: &dyn Fn(&mut RenderLayer)| {
            let mut c = comp.clone();
            f(&mut c.layers[i]);
            out.push(c);
        };
        if !l.active {
            continue;
        }
        change(&|l| (l.active, l.visible) = (false, false));
        for n in 0..l.effects.len() {
            change(&|l| drop(l.effects.remove(n)));
        }
        if !l.masks.is_empty() {
            change(&|l| l.masks.clear());
        }
        if l.track_matte.is_some() {
            change(&|l| l.track_matte = None);
        }
        if l.blend_mode != BlendMode::Normal {
            change(&|l| l.blend_mode = BlendMode::Normal);
        }
        if !l.motion_samples.is_empty() {
            change(&|l| l.motion_samples = Arc::new([]));
        }
        if l.transform != DAffine2::IDENTITY && l.matrix_3d.is_none() {
            change(&|l| l.transform = DAffine2::IDENTITY);
        }
        if l.continuous {
            change(&|l| l.continuous = false);
        }
        if let LayerContent::Comp(nested) = &l.content {
            for less in with_less(nested) {
                change(&|l| l.content = LayerContent::Comp(Arc::new(less.clone())));
            }
        }
    }
    out
}

/// `comp` with as little as still differs.
fn smallest(
    gpu: &GpuContext,
    renderer: &mut Renderer,
    mut comp: RenderComp,
    request: RenderRequest,
    exact: bool,
) -> RenderComp {
    while let Some(less) = with_less(&comp)
        .into_iter()
        .find(|c| differs(gpu, renderer, c, request, exact).is_some())
    {
        comp = less;
    }
    comp
}

fn told(comp: &RenderComp) -> String {
    let layer = |(i, l): (usize, &RenderLayer)| {
        let kind = match &l.content {
            LayerContent::Solid { width, height, .. } => format!("solid {width}x{height}"),
            LayerContent::Comp(c) => format!("comp [{}]", told(c)),
            LayerContent::Custom(c) => format!(
                "{} {:?}",
                c.provider,
                c.data.downcast_ref::<Blob>().map(|b| b.rect)
            ),
            _ => "?".into(),
        };
        let effects: Vec<_> = l
            .effects
            .iter()
            .map(|e| format!("{} {:?}", e.effect, e.params))
            .collect();
        format!(
            "\n  {i}: {kind} at {:?}, {:?}, opacity {}, masks {}, effects {effects:?}, matte {:?}, adjustment {}, 3D {}, samples {}, visible {}, continuous {}",
            l.transform.to_cols_array(),
            l.blend_mode,
            l.opacity,
            l.masks.len(),
            l.track_matte,
            l.adjustment,
            l.matrix_3d.is_some(),
            l.motion_samples.len(),
            l.visible,
            l.continuous
        )
    };
    comp.layers
        .iter()
        .enumerate()
        .filter(|(_, l)| l.active)
        .map(layer)
        .collect()
}

/// Without what is not the same to the last bit. More of what never changes is drawn than
/// shows: what is in a comp between pixels rounds by where that begins, a few in ten
/// million, and so does what is left beside a mask's edge. And the parts of some effects
/// are only as good as the same (of Fill where a mask is feathered).
fn only_exact(comp: &mut RenderComp) {
    for layer in &mut comp.layers {
        let near = |e: &bae_render::RenderEffect| {
            e.effect == "ADBE Fill" || common::builtin(&e.effect).effect().near_in_parts()
        };
        layer.effects.retain(|e| !near(e));
        if !layer.masks.is_empty() {
            layer.pace = Pace::Unknown;
        }
        if let LayerContent::Comp(inner) = &mut layer.content {
            layer.pace = Pace::Unknown;
            only_exact(Arc::make_mut(inner));
        }
    }
}

#[test]
fn random_comps_are_the_same_as_drawn_whole() {
    let Some(gpu) = context() else { return };
    let effects: Vec<_> = bae_effects::builtins()
        .iter()
        .filter(|b| !LEFT_OUT.iter().any(|n| b.info.match_name.contains(n)))
        .collect();
    let cut: Vec<_> = effects
        .iter()
        .copied()
        .filter(|b| b.effect().same_in_parts() || b.effect().near_in_parts())
        .collect();
    let gentle: Vec<_> = (cut.iter().copied())
        .filter(|b| b.effect().is_gentle())
        .collect();
    let first: u64 = std::env::var("BAE_SEED").map_or(1, |s| s.parse().unwrap());
    let count: u64 = std::env::var("BAE_SCENES").map_or(120, |s| s.parse().unwrap());
    let count = if common::software(&gpu) {
        count / 12
    } else {
        count
    };
    let mut renderer = renderer(&gpu);
    let (mut layers, mut wrong) = (0, Vec::new());
    for seed in first..first + count {
        let mut scenes = Scenes {
            rng: Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)),
            effects: &effects,
            // (Between pixels a layer is cut only under gentle ones.)
            cut: if seed % 3 == 1 { &gentle } else { &cut },
            cut_only: seed % 3 == 1 || seed % 2 == 0,
            whole: seed % 3 == 0,
            layers: 0,
        };
        let mut comp = scenes.comp(&PrimPath::new("/comps/main").unwrap(), 0);
        layers += scenes.layers;
        let depths = [BitDepth::Bpc8, BitDepth::Bpc16, BitDepth::Float32];
        let request = RenderRequest {
            resolution: Resolution::Custom(1 + scenes.pick(3) as u32),
            depth: depths[scenes.pick(3)],
            ..RenderRequest::full()
        };
        // What is read between its texels rounds by where its picture starts: never at 32
        // bits, where a layer is only cut on whole texels. (More is cut in previews.)
        let exact = scenes.whole || request.depth == BitDepth::Float32;
        if exact {
            only_exact(&mut comp);
        }
        let request = RenderRequest {
            purpose: match exact {
                true => RenderPurpose::Final,
                false => RenderPurpose::Preview,
            },
            ..request
        };
        if let Some(how) = differs(&gpu, &mut renderer, &comp, request, exact) {
            let less = smallest(&gpu, &mut renderer, comp, request, exact);
            wrong.push(format!("seed {seed}, {request:?}: {how}{}", told(&less)));
            if wrong.len() == 12 {
                break;
            }
        }
    }
    eprintln!("{count} comps, {layers} layers");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A picture under a tint behind a small matte: the tint's picture is as large as the
/// matte; whole where the matte is inverted, and under an effect whose parts are not exact.
/// Where the picture lies between pixels, only up to 16 bits, and not under an adjustment
/// layer that tells hairs apart.
#[test]
fn behind_a_matte_an_effect_draws_what_shows() {
    let mut library = bae_render::EffectLibrary::default();
    bae_effects::register(&mut bae_model::EffectRegistry::new(), &mut library);
    let drawn = |mode, effect: &str, by: f64, depth, above: Option<&str>| {
        let solid = |name: &str, [width, height]: [u32; 2]| {
            let content = LayerContent::Solid {
                color: [0.5; 4],
                width,
                height,
            };
            let path = PrimPath::new("/comps/main/layers").unwrap();
            RenderLayer::new(path.child(name).unwrap(), content)
        };
        let mut picture = solid("picture", SIZE);
        picture.transform = DAffine2::from_translation(DVec2::new(by, 0.0));
        picture.track_matte = Some(TrackMatte { layer: 1, mode });
        picture.effects = vec![common::instance(effect, Vec::new())];
        let mut matte = solid("matte", [30, 20]);
        matte.transform = DAffine2::from_translation(DVec2::new(50.0, 40.0));
        matte.visible = false;
        let mut comp = RenderComp::new(PrimPath::new("/comps/main").unwrap(), SIZE[0], SIZE[1]);
        comp.layers = vec![picture, matte];
        if let Some(above) = above {
            let mut adjusts = solid("above", SIZE);
            adjusts.adjustment = true;
            adjusts.effects = vec![common::instance(above, Vec::new())];
            comp.layers[0].track_matte = Some(TrackMatte { layer: 2, mode });
            comp.layers.insert(0, adjusts);
        }
        let mut none = bae_render::graph::NoSources;
        let request = RenderRequest {
            depth,
            ..RenderRequest::full()
        };
        let graph = bae_render::graph::build(&comp, &request, &mut none, &library).unwrap();
        let mut nodes = graph.nodes.iter();
        let effect = nodes.find(|n| matches!(n.kind, bae_render::graph::NodeKind::Effect(_)));
        effect.expect("it is drawn").rect.size()
    };
    let at = |mode, effect, by| drawn(mode, effect, by, BitDepth::Bpc16, None);
    // (Two pixels around for the matte's edge.)
    let small = [34, 24];
    assert_eq!(at(TrackMatteMode::Alpha, "ADBE Tint", 0.0), small);
    assert_eq!(at(TrackMatteMode::Luma, "ADBE Tint", 7.0), small);
    assert_eq!(at(TrackMatteMode::AlphaInverted, "ADBE Tint", 0.0), SIZE);
    assert_eq!(at(TrackMatteMode::LumaInverted, "ADBE Tint", 0.0), SIZE);
    // (Its parts are as good as the same: up to 16 bits.)
    assert_eq!(at(TrackMatteMode::Alpha, "ADBE Box Blur2", 0.0), small);
    let boxes = |depth| drawn(TrackMatteMode::Alpha, "ADBE Box Blur2", 0.0, depth, None);
    assert_eq!(boxes(BitDepth::Float32), SIZE);
    assert_eq!(at(TrackMatteMode::Alpha, "ADBE Echo", 0.0), SIZE);
    // (And one more on each side for what is read between them.)
    let alpha = TrackMatteMode::Alpha;
    assert_eq!(at(alpha, "ADBE Tint", 0.5), [37, 26]);
    let between = |depth, above| drawn(alpha, "ADBE Tint", 0.5, depth, above);
    assert_eq!(between(BitDepth::Float32, None), SIZE);
    assert_eq!(between(BitDepth::Bpc16, Some("ADBE Invert")), [37, 26]);
    assert_eq!(between(BitDepth::Bpc16, Some("ADBE Threshold2")), SIZE);
}

/// Nothing outside a matte is read of a picture that is not drawn there, whatever the
/// texture holds from before: behind a matte in a collapsed comp, and in a matte's own.
#[test]
fn what_is_not_drawn_is_not_read() {
    let Some(gpu) = context() else { return };
    let mut renderer = renderer(&gpu);
    let solid = |name: &str, [width, height]: [u32; 2], at: [f64; 2]| {
        let content = LayerContent::Solid {
            color: [0.9, 0.5, 0.2, 1.0],
            width,
            height,
        };
        let path = PrimPath::new("/comps/main/layers").unwrap();
        let mut layer = RenderLayer::new(path.child(name).unwrap(), content);
        layer.transform = DAffine2::from_translation(at.into());
        layer
    };
    let behind = |layer: usize| {
        let mut picture = solid("picture", SIZE, [0.0; 2]);
        let mut tint = common::instance("ADBE Tint", Vec::new());
        tint.path = picture.path.child("fx").unwrap();
        picture.effects = vec![tint];
        picture.track_matte = Some(TrackMatte {
            layer,
            mode: TrackMatteMode::Alpha,
        });
        let mut matte = solid("matte", [30, 20], [50.0, 40.0]);
        matte.visible = false;
        [picture, matte]
    };
    let comp = |layers: Vec<RenderLayer>| {
        let mut comp = RenderComp::new(PrimPath::new("/comps/main").unwrap(), SIZE[0], SIZE[1]);
        comp.layers = layers;
        comp
    };
    // In a collapsed comp, whose picture is as large as what its layers reach.
    let nested = comp(behind(1).to_vec());
    let path = PrimPath::new("/comps/main/layers/nested").unwrap();
    let mut collapsed = RenderLayer::new(path, LayerContent::Comp(Arc::new(nested)));
    collapsed.continuous = true;
    // As the matte of another layer.
    let mut last = solid("last", SIZE, [0.0; 2]);
    last.track_matte = Some(TrackMatte {
        layer: 1,
        mode: TrackMatteMode::Luma,
    });
    let [mut picture, matte] = behind(2);
    picture.visible = false;
    for (what, comp) in [
        ("collapsed", comp(vec![collapsed])),
        ("a matte's matte", comp(vec![last, picture, matte])),
    ] {
        let shown = shows_no_leftovers(&gpu, &mut renderer, &comp, Resolution::Full, &what);
        assert!(
            shown.data.iter().any(|c| c[3] > 0.0),
            "{what}: nothing drawn"
        );
    }
}

/// A shape's effects get only where it has pixels. One that changes nothing hands that
/// back as it is, smaller than what is read of it: around it there is nothing, not what the
/// texture holds from before.
#[test]
fn around_a_small_picture_handed_back_is_nothing() {
    let Some(gpu) = context() else { return };
    let mut renderer = renderer(&gpu);
    for effects in [
        ["ADBE CurvesCustom", "ADBE Gaussian Blur 2"],
        ["ADBE CurvesCustom", "ADBE ShadowHighlight"],
    ] {
        let mut comp = RenderComp::new(PrimPath::new("/comps/main").unwrap(), SIZE[0], SIZE[1]);
        let at = PrimPath::new("/comps/main/layers/a").unwrap();
        let mut layer = blob(&at, IRect::new(-38, -51, 39, 51), true);
        layer.transform = DAffine2::from_translation(DVec2::new(47.0, 64.0));
        layer.effects = effects
            .iter()
            .enumerate()
            .map(|(i, name)| bae_render::RenderEffect {
                path: at.child(&format!("fx{i}")).unwrap(),
                ..common::instance(name, Vec::new())
            })
            .collect();
        comp.layers = vec![layer];
        let shown = shows_no_leftovers(&gpu, &mut renderer, &comp, Resolution::Full, &effects);
        assert!(shown.get(47, 64)[3] > 0.0, "{effects:?}: nothing drawn");
    }
}

/// A layer of a [`Blob`].
fn blob(at: &PrimPath, rect: IRect, shape: bool) -> RenderLayer {
    let provider = if shape {
        SHAPE_PROVIDER
    } else {
        "test.picture"
    };
    let content = CustomContent {
        provider: provider.into(),
        prim: at.clone(),
        size: None,
        hash: 7,
        data: Arc::new(Blob {
            rect,
            seed: 7,
            shape,
        }),
    };
    RenderLayer::new(at.clone(), LayerContent::Custom(content))
}

/// `comp` drawn into textures with rubbish in them: the same as into empty ones.
fn shows_no_leftovers(
    gpu: &GpuContext,
    renderer: &mut Renderer,
    comp: &RenderComp,
    resolution: Resolution,
    what: &dyn std::fmt::Debug,
) -> Pixels {
    let request = RenderRequest {
        purpose: RenderPurpose::Final,
        resolution,
        ..RenderRequest::full()
    };
    let mut draw = |rubbish| {
        bae_render::testing::with_leftovers(gpu, rubbish, || {
            let mut image = renderer.render_frame(comp, &request).unwrap().image.clone();
            let [w, h] = image.texel_size();
            (image.rect, image.pixel_scale) = (IRect::from_size(w, h), 1.0);
            Pixels::download(gpu, &image)
        })
    };
    let (rubbish, clean) = (draw(true), draw(false));
    let (most, at, _) = common::max_diff(&rubbish, &clean, clean.rect);
    let bits = |p: &Pixels| -> Vec<u32> { p.data.iter().flatten().map(|v| v.to_bits()).collect() };
    assert!(
        bits(&rubbish) == bits(&clean),
        "{what:?}: up to {most:e} at {at:?}"
    );
    clean
}

/// Blurs write all of what is read of them: one too small to change anything, one of a
/// picture at a lower resolution, up to the picture's edges, and one that ends within a
/// pixel of the comp.
#[test]
fn blurs_leave_nothing_unwritten() {
    let Some(gpu) = context() else { return };
    let mut renderer = renderer(&gpu);
    let float = Value::Float;
    let cases = [
        (
            "ADBE Gaussian Blur 2",
            vec![(1, float(12.2)), (3, Value::Bool(false))],
        ),
        // One way only: across, down.
        (
            "ADBE Channel Blur",
            vec![(1, float(86.0)), (2, float(200.0)), (6, Value::Int(2))],
        ),
        (
            "ADBE Channel Blur",
            vec![(1, float(86.0)), (2, float(200.0)), (6, Value::Int(3))],
        ),
        // A key's mask, a hair softer.
        (
            "ADBE Lumetri",
            vec![
                (68, Value::Bool(true)),
                (74, Value::Bool(true)),
                (81, float(50.0)),
                (82, float(0.02)),
            ],
        ),
        // Contours of the blurred alpha.
        (
            "APC Vegas",
            vec![(10, Value::Int(5)), (12, Value::Int(40)), (14, float(20.0))],
        ),
        ("CC Vector Blur", vec![(2, float(20.0)), (7, float(20.0))]),
        ("CC Vector Blur", vec![(2, float(20.0)), (7, float(0.1))]),
    ];
    // A picture is what it is at any resolution, a comp is drawn at that of the outer one.
    let main = PrimPath::new("/comps/main").unwrap();
    let at = main.child("a").unwrap();
    let picture = blob(&at, IRect::new(0, 0, 62, 109), false);
    let mut nested = RenderComp::new(at.child("comp").unwrap(), 62, 109);
    nested.layers = vec![blob(
        &nested.path.child("b").unwrap(),
        IRect::new(0, 0, 62, 109),
        false,
    )];
    let nested = RenderLayer::new(at.clone(), LayerContent::Comp(Arc::new(nested)));
    let solid = LayerContent::Solid {
        color: [0.9, 0.5, 0.2, 1.0],
        width: SIZE[0],
        height: SIZE[1],
    };
    let solid = RenderLayer::new(at.clone(), solid);
    // What a composite draws on is empty around it, what an effect writes is not.
    let tint = ("ADBE Tint", Vec::new());
    for case in cases {
        for effects in [vec![case.clone()], vec![tint.clone(), case.clone()]] {
            for (what, layer) in [
                ("a picture", &picture),
                ("a comp", &nested),
                ("a solid", &solid),
            ] {
                for resolution in [Resolution::Full, Resolution::Half, Resolution::Custom(3)] {
                    let mut comp = RenderComp::new(main.clone(), SIZE[0], SIZE[1]);
                    let mut layer = layer.clone();
                    let effect =
                        |(i, (name, params)): (usize, &(&str, Vec<_>))| bae_render::RenderEffect {
                            path: at.child(&format!("fx{i}")).unwrap(),
                            ..common::instance(name, params.clone())
                        };
                    layer.effects = effects.iter().enumerate().map(effect).collect();
                    comp.layers = vec![layer];
                    let what = (&effects, what, resolution);
                    shows_no_leftovers(&gpu, &mut renderer, &comp, resolution, &what);
                }
            }
        }
    }
}

/// A comp of [`SIZE`] with a small picture `at`, or nothing.
fn nested(path: &PrimPath, at: Option<[f64; 2]>) -> RenderLayer {
    let mut comp = RenderComp::new(path.child("comp").unwrap(), SIZE[0], SIZE[1]);
    comp.layers.extend(at.map(|at| {
        let path = comp.path.child("small").unwrap();
        let mut small = blob(&path, IRect::new(0, 0, 31, 23), false);
        small.transform = DAffine2::from_translation(DVec2::from(at));
        small
    }));
    RenderLayer::new(path.clone(), LayerContent::Comp(Arc::new(comp)))
}

fn with_effects(mut layer: RenderLayer, effects: &[(&str, Vec<(u32, Value)>)]) -> RenderLayer {
    let effect = |(i, (name, params)): (usize, &(&str, Vec<_>))| bae_render::RenderEffect {
        path: layer.path.child(&format!("fx{i}")).unwrap(),
        ..common::instance(name, params.clone())
    };
    layer.effects = effects.iter().enumerate().map(effect).collect();
    layer
}

/// Behind an inverted matte shows what the matte does not cover: all there is of a layer
/// where the matte has nothing.
#[test]
fn an_inverted_matte_cuts_nothing_away() {
    let Some(gpu) = context() else { return };
    let mut renderer = renderer(&gpu);
    let main = PrimPath::new("/comps/main").unwrap();
    let path = |name: &str| main.child(name).unwrap();
    let blur = [("ADBE Gaussian Blur 2", vec![(1, Value::Float(14.0))])];
    let solid = LayerContent::Solid {
        color: [0.9, 0.5, 0.2, 1.0],
        width: SIZE[0],
        height: SIZE[1],
    };
    for mode in [TrackMatteMode::AlphaInverted, TrackMatteMode::LumaInverted] {
        for has in [Some([70.0, 40.0]), None] {
            for behind in [
                RenderLayer::new(path("behind"), solid.clone()),
                nested(&path("behind"), Some([20.0, 30.0])),
            ] {
                let mut behind = with_effects(behind, &blur);
                behind.track_matte = Some(TrackMatte { layer: 1, mode });
                let mut matte = with_effects(nested(&path("matte"), has), &blur);
                matte.visible = false;
                let mut comp = RenderComp::new(main.clone(), SIZE[0], SIZE[1]);
                comp.layers = vec![behind, matte];
                for depth in [BitDepth::Bpc8, BitDepth::Float32] {
                    let request = RenderRequest {
                        depth,
                        purpose: RenderPurpose::Final,
                        ..RenderRequest::full()
                    };
                    let how = differs(&gpu, &mut renderer, &comp, request, true);
                    assert!(
                        how.is_none(),
                        "{mode:?}, {has:?}, {depth:?}: {}",
                        how.unwrap()
                    );
                    let frame = renderer.render_frame(&comp, &request).unwrap();
                    let shown = Pixels::download(&gpu, &frame.image);
                    assert!(shown.get(35, 41)[3] > 0.3, "{mode:?}, {has:?}: cut away");
                }
            }
        }
    }
}

/// Wide blurs work on copies half as large, a quarter as large and so on, whose cells lie
/// where they would for the whole picture, wherever the part drawn begins.
#[test]
fn smaller_copies_of_a_part_have_the_cells_of_the_whole() {
    let Some(gpu) = context() else { return };
    let mut renderer = renderer(&gpu);
    let main = PrimPath::new("/comps/main").unwrap();
    let float = Value::Float;
    for blur in [20.0, 45.0, 90.0, 250.0] {
        let gaussian = vec![(1, float(blur)), (3, Value::Bool(false))];
        let boxes = vec![(1, float(blur))];
        for (name, params) in [
            ("ADBE Gaussian Blur 2", gaussian),
            ("ADBE Box Blur2", boxes),
        ] {
            for at in [[3.0, 5.0], [71.0, 37.0], [149.0, 97.0]] {
                let effects = [(name, params.clone())];
                let layer = with_effects(nested(&main.child("a").unwrap(), Some(at)), &effects);
                let mut comp = RenderComp::new(main.clone(), SIZE[0], SIZE[1]);
                let mut check = |layer: RenderLayer, depth, exact, what: &str| {
                    comp.layers = vec![layer];
                    let request = RenderRequest {
                        depth,
                        purpose: RenderPurpose::Final,
                        ..RenderRequest::full()
                    };
                    let how = differs(&gpu, &mut renderer, &comp, request, exact);
                    let how = how.unwrap_or_default();
                    assert!(how.is_empty(), "{name} {blur} at {at:?}, {what}: {how}");
                };
                for depth in [BitDepth::Bpc8, BitDepth::Bpc16, BitDepth::Float32] {
                    check(layer.clone(), depth, true, &format!("as it is, {depth:?}"));
                }
                // Scaled down, down to where a texel shown is made of 25 by 25.
                for scale in [0.71, 0.09, 0.04] {
                    let mut layer = layer.clone();
                    layer.transform = DAffine2::from_scale_angle_translation(
                        DVec2::splat(scale),
                        0.0,
                        DVec2::new(40.3, 30.6),
                    );
                    check(layer, BitDepth::Bpc16, false, &format!("at {scale}"));
                }
            }
        }
    }
}

/// An effect that goes by where its input ends (it wraps around, repeats the edges, moves
/// what is there) gets all of it, also after one that draws only where a comp has anything.
#[test]
fn what_goes_by_the_edges_of_its_input_gets_all_of_it() {
    let Some(gpu) = context() else { return };
    let mut renderer = renderer(&gpu);
    let main = PrimPath::new("/comps/main").unwrap();
    let float = Value::Float;
    let after = [
        ("ADBE Offset", vec![(1, Value::Vec2([33.0, 90.0]))]),
        ("ADBE Offset", vec![(2, float(0.3))]),
        (
            "ADBE Gaussian Blur 2",
            vec![(1, float(30.0)), (3, Value::Bool(true))],
        ),
        // (A wide one runs on a smaller image, whose pixels are not the same ones when its
        // input is cropped: `ink.rs` has how near they are.)
        (
            "ADBE Box Blur2",
            vec![(1, float(3.0)), (4, Value::Bool(true))],
        ),
        ("ADBE Mirror", vec![(1, Value::Vec2([90.0, 60.0]))]),
        ("ADBE Mosaic", Vec::new()),
        ("ADBE Polar Coordinates", vec![(1, float(0.6))]),
        ("ADBE Twirl", vec![(1, float(80.0)), (2, float(60.0))]),
        ("ADBE Turbulent Displace", vec![(2, float(30.0))]),
        ("ADBE Bulge", vec![(4, float(1.5))]),
        ("ADBE Spherize", vec![(1, float(70.0))]),
        ("CC RepeTile", vec![(1, float(40.0)), (2, float(30.0))]),
        ("CC Kaleida", Vec::new()),
        ("ADBE Ramp", Vec::new()),
        ("ADBE Radial Blur", vec![(1, float(30.0))]),
        (
            "ADBE Radial Blur",
            vec![(1, float(60.0)), (3, Value::Int(2))],
        ),
        ("ADBE Camera Lens Blur", vec![(1, float(9.0))]),
        (
            "ADBE Camera Lens Blur",
            vec![(1, float(20.0)), (21, Value::Bool(false))],
        ),
        (
            "ADBE Channel Blur",
            vec![(1, float(9.0)), (3, float(30.0)), (5, Value::Bool(true))],
        ),
        ("CC Radial Fast Blur", vec![(2, float(60.0))]),
    ];
    for (name, params) in after {
        let effects = [("ADBE Tint", Vec::new()), (name, params)];
        let layer = nested(&main.child("a").unwrap(), Some([60.0, 40.0]));
        let mut comp = RenderComp::new(main.clone(), SIZE[0], SIZE[1]);
        comp.layers = vec![with_effects(layer, &effects)];
        for resolution in [Resolution::Full, Resolution::Half] {
            let request = RenderRequest {
                depth: BitDepth::Bpc16,
                resolution,
                purpose: RenderPurpose::Final,
                ..RenderRequest::full()
            };
            // (Boxes on a smaller image: what they add up in half floats depends on where
            // they begin.)
            let exact = name != "ADBE Box Blur2";
            let how = differs(&gpu, &mut renderer, &comp, request, exact);
            assert!(
                how.is_none(),
                "{effects:?}, {resolution:?}: {}",
                how.unwrap()
            );
        }
    }
}

/// The blurs as they come, "Repeat Edge Pixels" on: of a comp with little in it they draw
/// only where that gets to, and what they draw is the same. Fast Box Blur, whose every
/// iteration repeats the edges of the one before, draws all where it gets to an edge. (At
/// 32 bits they draw all.)
#[test]
fn a_blur_that_repeats_edges_draws_where_it_gets_to() {
    let Some(gpu) = context() else { return };
    let mut renderer = renderer(&gpu);
    let mut library = bae_render::EffectLibrary::default();
    bae_effects::register(&mut bae_model::EffectRegistry::new(), &mut library);
    let main = PrimPath::new("/comps/main").unwrap();
    let small = |at: [f64; 2]| {
        let path = main.child("a").unwrap();
        let mut comp = RenderComp::new(path.child("comp").unwrap(), SIZE[0], SIZE[1]);
        let content = LayerContent::Solid {
            color: [0.9, 0.5, 0.2, 1.0],
            width: 31,
            height: 23,
        };
        let mut dot = RenderLayer::new(comp.path.child("dot").unwrap(), content);
        dot.transform = DAffine2::from_translation(DVec2::from(at));
        comp.layers = vec![dot];
        RenderLayer::new(path, LayerContent::Comp(Arc::new(comp)))
    };
    let gaussian = ("ADBE Gaussian Blur 2", vec![(1, Value::Float(6.0))]);
    let boxes = ("ADBE Box Blur2", vec![(1, Value::Float(3.0))]);
    let tint = ("ADBE Tint", Vec::new());
    for (blur, near, widths) in [(gaussian, false, [128, 64]), (boxes, true, [128, SIZE[0]])] {
        for (at, width) in [[70.0, 44.0], [-9.0, 101.0]].into_iter().zip(widths) {
            for effects in [
                vec![blur.clone()],
                vec![tint.clone(), blur.clone()],
                vec![blur.clone(), blur.clone(), tint.clone()],
            ] {
                let mut comp = RenderComp::new(main.clone(), SIZE[0], SIZE[1]);
                comp.layers = vec![with_effects(small(at), &effects)];
                for (depth, resolution, purpose) in [
                    (BitDepth::Bpc16, Resolution::Full, RenderPurpose::Preview),
                    (BitDepth::Bpc8, Resolution::Half, RenderPurpose::Preview),
                    (BitDepth::Float32, Resolution::Full, RenderPurpose::Final),
                ] {
                    let request = RenderRequest {
                        depth,
                        resolution,
                        purpose,
                        ..RenderRequest::full()
                    };
                    let how = differs(&gpu, &mut renderer, &comp, request, !near);
                    let how = how.unwrap_or_default();
                    assert!(how.is_empty(), "{effects:?} at {at:?}, {depth:?}: {how}");
                }
                if effects.len() > 1 {
                    continue;
                }
                let request = RenderRequest {
                    depth: BitDepth::Bpc16,
                    ..RenderRequest::full()
                };
                let mut none = bae_render::graph::NoSources;
                let graph = bae_render::graph::build(&comp, &request, &mut none, &library).unwrap();
                let mut nodes = graph.nodes.iter();
                let node = nodes.find(|n| matches!(n.kind, bae_render::graph::NodeKind::Effect(_)));
                let size = node.expect("it is drawn").rect.size();
                assert_eq!(size[0], width, "{effects:?} at {at:?}");
            }
        }
    }
}

/// Hands on what it gets, which is all of the comp: the effects after it get that too.
struct AllOfIt(bae_model::EffectDef);

impl bae_render::Effect for AllOfIt {
    fn def(&self) -> &bae_model::EffectDef {
        &self.0
    }

    fn render(
        &self,
        _: &mut EncodeContext<'_>,
        _: &bae_render::EffectParams<'_>,
        input: &GpuImage,
        _: IRect,
    ) -> Result<GpuImage, RenderError> {
        Ok(input.clone())
    }
}

/// The blurs as they come draw a shape from where it has pixels as from all of the comp, in
/// its middle and across its edge, also among effects that need the comp around it.
#[test]
fn a_blur_that_repeats_edges_needs_only_where_a_shape_is() {
    let Some(gpu) = context() else { return };
    let mut renderer = renderer(&gpu);
    let all = bae_model::EffectDef {
        match_name: "test.all".into(),
        name: "All of it".into(),
        category: String::new(),
        plugin: None,
        params: Vec::new(),
        thread_safe: true,
        gpu: true,
    };
    renderer.effects_mut().register(Arc::new(AllOfIt(all)));
    let main = PrimPath::new("/comps/main").unwrap();
    let curves = ("ADBE CurvesCustom", Vec::new());
    for (name, size, most) in [
        ("ADBE Gaussian Blur 2", 11.0, 0.0),
        ("ADBE Box Blur2", 4.0, 0.125 / 255.0),
    ] {
        let blur = (name, vec![(1, Value::Float(size))]);
        for at in [[90.0, 60.0], [4.0, 112.0]] {
            for effects in [
                vec![curves.clone(), blur.clone()],
                vec![blur.clone(), curves.clone(), blur.clone()],
            ] {
                let mut draw = |first: &[(&str, Vec<(u32, Value)>)], resolution| {
                    let rect = IRect::new(-28, -21, 29, 21);
                    let mut shape = blob(&main.child("a").unwrap(), rect, true);
                    shape.transform = DAffine2::from_translation(DVec2::from(at));
                    let mut comp = RenderComp::new(main.clone(), SIZE[0], SIZE[1]);
                    comp.layers = vec![with_effects(shape, &[first, &effects].concat())];
                    let request = RenderRequest {
                        depth: BitDepth::Bpc16,
                        resolution,
                        purpose: RenderPurpose::Final,
                        ..RenderRequest::full()
                    };
                    let mut image = renderer
                        .render_frame(&comp, &request)
                        .unwrap()
                        .image
                        .clone();
                    let [w, h] = image.texel_size();
                    image.rect = IRect::from_size(w, h);
                    Pixels::download(&gpu, &image)
                };
                for resolution in [Resolution::Full, Resolution::Half] {
                    let part = draw(&[], resolution);
                    let whole = draw(&[("test.all", Vec::new())], resolution);
                    let (off, x, _) = common::max_diff(&part, &whole, whole.rect);
                    let most = most * common::tolerance_scale(&gpu);
                    assert!(off <= most, "{effects:?} at {at:?}: {off} at {x:?}");
                }
            }
        }
    }
}

/// Comps in comps, each scaled and blurred, one behind a matte that is one too: only one
/// of them is cut between its texels, so that what they differ by does not add up.
#[test]
fn comps_in_comps_differ_by_no_more_than_one() {
    let Some(gpu) = context() else { return };
    let mut renderer = renderer(&gpu);
    let float = Value::Float;
    let place = |mut layer: RenderLayer, scale: f64, by: [f64; 2], blur: f64| {
        layer.transform =
            DAffine2::from_scale_angle_translation(DVec2::splat(scale), 0.0, DVec2::from(by));
        let blurred = vec![(1, float(blur)), (3, Value::Bool(false))];
        with_effects(layer, &[("ADBE Gaussian Blur 2", blurred)])
    };
    let outer = |path: PrimPath, layers: &dyn Fn(&PrimPath) -> Vec<RenderLayer>| {
        let mut comp = RenderComp::new(path.child("comp").unwrap(), SIZE[0], SIZE[1]);
        comp.layers = layers(&comp.path);
        RenderLayer::new(path, LayerContent::Comp(Arc::new(comp)))
    };
    let main = PrimPath::new("/comps/main").unwrap();
    let middle = |path: &PrimPath| {
        let small = |name: &str, at| nested(&path.child(name).unwrap(), Some(at));
        let mut matte = place(small("m", [60.0, 40.0]), 1.31, [-20.3, 1.7], 1.5);
        matte.visible = false;
        let mut behind = place(small("b", [70.0, 45.0]), 0.93, [4.4, 6.1], 3.0);
        let mode = TrackMatteMode::Alpha;
        behind.track_matte = Some(TrackMatte { layer: 2, mode });
        let other = place(small("c", [20.0, 60.0]), 0.617, [31.3, 12.8], 2.0);
        vec![behind, other, matte]
    };
    let whole = outer(main.child("a").unwrap(), &|path| {
        let inner = outer(path.child("in").unwrap(), &middle);
        vec![place(inner, 0.883, [9.7, 5.2], 1.0)]
    });
    for depth in [BitDepth::Bpc8, BitDepth::Bpc16] {
        for resolution in [Resolution::Full, Resolution::Half] {
            for purpose in [RenderPurpose::Preview, RenderPurpose::Final] {
                let mut comp = RenderComp::new(main.clone(), SIZE[0], SIZE[1]);
                comp.layers = vec![place(whole.clone(), 1.07, [-3.3, 2.9], 2.0)];
                let request = RenderRequest {
                    depth,
                    resolution,
                    purpose,
                    ..RenderRequest::full()
                };
                let how = differs(&gpu, &mut renderer, &comp, request, false);
                assert!(how.is_none(), "{request:?}: {}", how.unwrap());
            }
        }
    }
}

/// What it saves: 4K pictures under a blur and a tint, each behind a matte.
///
/// `cargo test --release -p bae-effects --test whole_layers -- --ignored --nocapture`
#[test]
#[ignore = "timing"]
fn what_it_saves() {
    let Some(gpu) = context() else { return };
    let mut renderer = renderer(&gpu);
    let comp = |layers: usize, matte: [u32; 2], effects: bool, frame: usize| {
        let mut comp = RenderComp::new(PrimPath::new("/comps/main").unwrap(), 3840, 2160);
        for i in 0..layers {
            let path = |n: &str| PrimPath::new(&format!("/comps/main/layers/{n}{i}")).unwrap();
            let solid = |color, [width, height]: [u32; 2]| LayerContent::Solid {
                color,
                width,
                height,
            };
            let mut photo =
                RenderLayer::new(path("photo"), solid([0.8, 0.4, 0.2, 1.0], [3840, 2160]));
            if effects {
                let blur = 12.0 + frame as f64 / 10.0;
                photo.effects = [("ADBE Gaussian Blur 2", 1, blur), ("ADBE Tint", 3, 40.0)]
                    .map(|(name, id, value)| bae_render::RenderEffect {
                        path: photo.path.child(&name.replace(' ', "_")).unwrap(),
                        effect: name.into(),
                        enabled: true,
                        params: vec![(id, Value::Float(value))],
                    })
                    .to_vec();
            }
            let mode = TrackMatteMode::Alpha;
            photo.track_matte = Some(TrackMatte {
                layer: 2 * i + 1,
                mode,
            });
            let mut over = RenderLayer::new(path("matte"), solid([1.0; 4], matte));
            let across = 3840 - matte[0] as usize + 1;
            let at = [
                (i * 331 + frame) % across,
                (i * 173) % (2160 - matte[1] as usize + 1),
            ];
            over.transform = DAffine2::from_translation(DVec2::new(at[0] as f64, at[1] as f64));
            over.visible = false;
            comp.layers.extend([photo, over]);
        }
        comp
    };
    for (what, layers, matte, effects) in [
        (
            "6 pictures with effects, small mattes",
            6,
            [1120, 440],
            true,
        ),
        (
            "6 pictures with effects, mattes as large",
            6,
            [3840, 2160],
            true,
        ),
        ("6 pictures, small mattes", 6, [1120, 440], false),
        ("500 pictures, small mattes", 500, [200, 100], false),
        (
            "500 pictures with effects, tiny mattes",
            500,
            [60, 40],
            true,
        ),
    ] {
        let frames = if layers > 6 { 12 } else { 40 };
        let mut ms = [Vec::new(), Vec::new()];
        for frame in 0..frames {
            // By turns, so that whatever else the computer does meets both.
            for whole_layers in [frame % 2 == 0, frame % 2 == 1] {
                if whole_layers && layers > 6 && effects {
                    continue;
                }
                let request = RenderRequest {
                    whole_layers,
                    ..RenderRequest::full()
                };
                let comp = comp(layers, matte, effects, frame);
                let from = std::time::Instant::now();
                let shown = renderer.render_frame(&comp, &request).unwrap();
                gpu.device()
                    .poll(bae_gpu::wgpu::PollType::wait_indefinitely())
                    .unwrap();
                let all = from.elapsed().as_secs_f64() * 1000.0;
                let build = shown.stats.build.as_secs_f64() * 1000.0;
                ms[usize::from(!whole_layers)].push((all, build));
            }
        }
        let middle = |v: &mut Vec<(f64, f64)>, of: fn(&(f64, f64)) -> f64| {
            v.sort_by(|a, b| of(a).total_cmp(&of(b)));
            v.get(v.len() / 2).map_or(f64::NAN, of)
        };
        let [whole, cut] = &mut ms;
        eprintln!(
            "{what}: frame {:.2} -> {:.2} ms, of it planning {:.2} -> {:.2} ms",
            middle(whole, |v| v.0),
            middle(cut, |v| v.0),
            middle(whole, |v| v.1),
            middle(cut, |v| v.1)
        );
    }
}

/// A picture that stays the same behind a moving matte is drawn whole, once, and so is
/// what an adjustment layer with a moving mask makes of still layers; one that changes only
/// where it shows. The frames are the same to the last bit, and have the same key,
/// whichever were drawn before.
#[test]
fn a_still_picture_is_kept_while_its_matte_moves() {
    let Some(gpu) = context() else { return };
    let main = PrimPath::new("/comps/main").unwrap();
    let solid = |name: &str, color, [width, height]: [u32; 2], by: f64| {
        let content = LayerContent::Solid {
            color,
            width,
            height,
        };
        let mut layer = RenderLayer::new(main.child(name).unwrap(), content);
        layer.transform = DAffine2::from_translation(DVec2::new(by, 20.0));
        layer
    };
    let blurred = |layer, blur: f64| {
        let blur = vec![(1, Value::Float(blur)), (3, Value::Bool(false))];
        let effects = [("ADBE Gaussian Blur 2", blur), ("ADBE Tint", Vec::new())];
        with_effects(layer, &effects)
    };
    let picture = |t: f64, blur| {
        let mut picture = blurred(solid("a", [0.8, 0.4, 0.2, 1.0], [90, 60], 40.0), blur);
        let mut matte = solid("matte", [1.0; 4], [50, 30], 30.0 + 7.0 * t);
        matte.visible = false;
        let mode = TrackMatteMode::Alpha;
        picture.track_matte = Some(TrackMatte { layer: 1, mode });
        vec![picture, matte]
    };
    let adjusted = |t: f64, blur| {
        let mut above = blurred(solid("above", [1.0; 4], [50, 30], 30.0 + 7.0 * t), blur);
        above.adjustment = true;
        vec![above, solid("below", [0.8, 0.4, 0.2, 1.0], [90, 60], 40.0)]
    };
    let renderer = || {
        let mut renderer = renderer(&gpu);
        let cache = bae_render::layer_cache::LayerCache::private(1 << 30);
        renderer.set_layer_cache(Some(cache));
        renderer
    };
    let scaled = |t: f64, blur| {
        let mut layers = picture(t, blur);
        let by = DVec2::new(37.3, 21.6);
        layers[0].transform = DAffine2::from_scale_angle_translation(DVec2::splat(0.83), 0.0, by);
        layers
    };
    type Layers<'a> = &'a dyn Fn(f64, f64) -> Vec<RenderLayer>;
    let kinds: [(&str, Layers<'_>); 3] = [
        ("matte", &picture),
        ("adjustment layer", &adjusted),
        ("matte over a picture between texels", &scaled),
    ];
    for (what, layers) in kinds {
        let mut at_last = Vec::new();
        for changes in [0.0, 1.0] {
            let mut one = renderer();
            let mut drawn = Vec::new();
            for t in 0..6 {
                let t = f64::from(t);
                let mut comp = RenderComp::new(main.clone(), SIZE[0], SIZE[1]);
                comp.layers = layers(t, 12.0 + changes * t);
                let request = RenderRequest {
                    purpose: RenderPurpose::Final,
                    ..RenderRequest::full()
                };
                let before = one.layer_cache().unwrap().stats().misses;
                let frame = one.render_frame(&comp, &request).unwrap();
                drawn.push(one.layer_cache().unwrap().stats().misses - before);
                let alone = renderer().render_frame(&comp, &request).unwrap();
                assert_eq!(frame.content_key, alone.content_key, "{what}, {t}");
                let whole = RenderRequest {
                    whole_layers: true,
                    ..request
                };
                let whole = renderer().render_frame(&comp, &whole).unwrap();
                let bits = |f: &bae_render::RenderedFrame| {
                    let p = Pixels::download(&gpu, &f.image);
                    p.data
                        .iter()
                        .map(|c| c.map(f32::to_bits))
                        .collect::<Vec<_>>()
                };
                assert!(bits(&frame) == bits(&alone), "{what}, {t}");
                assert!(bits(&frame) == bits(&whole), "{what}, {t}");
            }
            at_last.push(drawn[5]);
        }
        // The two effects are found, or drawn again every time.
        assert_eq!(at_last[1] - at_last[0], 2, "{what}: {at_last:?}");
    }
}

/// What never changes ([`Pace::Still`]) is found again while it moves across the edge of
/// the frame, in exports too, by whole pixels and between them.
#[test]
fn what_never_changes_is_kept_while_it_leaves_the_frame() {
    let Some(gpu) = context() else { return };
    let main = PrimPath::new("/comps/main").unwrap();
    let blur = vec![(1, Value::Float(12.0)), (3, Value::Bool(false))];
    let effects = [("ADBE Gaussian Blur 2", blur), ("ADBE Tint", Vec::new())];
    for (scale, by) in [(1.0, 2.0), (0.83, 1.7)] {
        for purpose in [RenderPurpose::Final, RenderPurpose::Preview] {
            for pace in [Pace::Still, Pace::Unknown] {
                let mut one = renderer(&gpu);
                let cache = bae_render::layer_cache::LayerCache::private(1 << 30);
                one.set_layer_cache(Some(cache));
                let mut drawn = Vec::new();
                for t in 0..12 {
                    let small = nested(&main.child("a").unwrap(), Some([40.0, 30.0]));
                    let mut layer = with_effects(small, &effects);
                    layer.pace = pace;
                    let at = DVec2::new(100.0 + by * f64::from(t), 11.0);
                    layer.transform =
                        DAffine2::from_scale_angle_translation(DVec2::splat(scale), 0.0, at);
                    let mut comp = RenderComp::new(main.clone(), SIZE[0], SIZE[1]);
                    comp.layers = vec![layer];
                    let request = RenderRequest {
                        purpose,
                        ..RenderRequest::full()
                    };
                    let before = one.layer_cache().unwrap().stats().misses;
                    let frame = one.render_frame(&comp, &request).unwrap();
                    drawn.push(one.layer_cache().unwrap().stats().misses - before);
                    let alone = renderer(&gpu).render_frame(&comp, &request).unwrap();
                    let pixels = |f: &bae_render::RenderedFrame| Pixels::download(&gpu, &f.image);
                    assert_eq!(pixels(&frame).data, pixels(&alone).data, "{scale}, {t}");
                }
                // The frame itself is always another one.
                let found = drawn.iter().filter(|n| **n == 1).count();
                let what = format!("{scale}, {purpose:?}, {pace:?}: {drawn:?}");
                match pace {
                    Pace::Still => assert!(found >= 9, "{what}"),
                    _ => assert_eq!(found, 0, "{what}"),
                }
            }
        }
    }
}

/// From the project on: a comp with nothing moving in it leaves the frame, and is found
/// again in nearly every frame of an export; with a blur that changes in none.
#[test]
fn a_still_comp_of_a_project_is_kept_while_it_leaves_the_frame() {
    use bae_render::fixture::SceneBuilder;
    use bae_render::{AnimEvaluator, CompEvaluator};
    let Some(gpu) = context() else { return };
    let second = bae_model::Time::ONE_SECOND;
    let rate = bae_model::FrameRate::FPS_25;
    for changes in [false, true] {
        let mut b = SceneBuilder::new();
        let main = b.comp("main", 480, 270, rate, second).unwrap();
        let inner = b.comp("inner", 480, 270, rate, second).unwrap();
        b.solid_layer(
            &inner,
            "dot",
            [0.9, 0.5, 0.2, 1.0],
            [120, 80],
            [200.0, 90.0],
        )
        .unwrap();
        let shows = b.layer(&main, "shows", "pre_comp", Some(&inner)).unwrap();
        let place = |x: f64| Value::Vec3([x, 31.0, 0.0]);
        for (at, x) in [(Time::ZERO, 80.0), (second, 130.0)] {
            b.key(&shows, "transform:position", at, place(x)).unwrap();
        }
        b.prim(&format!("{shows}/effects"), "Folder").unwrap();
        let blur = b.prim(&format!("{shows}/effects/blur"), "Effect").unwrap();
        b.set(
            &blur,
            "match_name",
            Value::String("ADBE Gaussian Blur 2".into()),
        )
        .unwrap();
        b.set(&blur, "param:0003", Value::Bool(false)).unwrap();
        b.set(&blur, "param:0001", Value::Float(9.0)).unwrap();
        if changes {
            for (at, v) in [(Time::ZERO, 9.0), (second, 19.0)] {
                b.key(&blur, "param:0001", at, Value::Float(v)).unwrap();
            }
        }
        let stage = b.into_stage();
        let mut evaluator = AnimEvaluator::new(None);
        let mut renderer = renderer(&gpu);
        let cache = bae_render::layer_cache::LayerCache::private(1 << 30);
        renderer.set_layer_cache(Some(cache));
        let mut found = 0;
        for frame in 0..20 {
            let at = rate.frame_to_time(frame);
            let comp = evaluator.evaluate(&stage, &main, at).unwrap();
            let request = RenderRequest {
                purpose: RenderPurpose::Final,
                ..RenderRequest::full()
            };
            let before = renderer.layer_cache().unwrap().stats().misses;
            renderer.render_frame(&comp, &request).unwrap();
            // (The frame itself is always another one.)
            found += i32::from(renderer.layer_cache().unwrap().stats().misses - before == 1);
        }
        match changes {
            false => assert!(
                (15..20).contains(&found),
                "found again in {found} of 20 frames"
            ),
            true => assert_eq!(found, 0),
        }
    }
}

/// What it saves: a still picture behind a moving matte, a still comp that moves itself, an
/// adjustment layer's moving mask, and pictures that change.
///
/// `cargo test --release -p bae-effects --test whole_layers -- --ignored --nocapture still`
#[test]
#[ignore = "timing"]
fn what_is_still_is_not_drawn_again() {
    let Some(gpu) = context() else { return };
    let size = [3840, 2160];
    let main = PrimPath::new("/comps/main").unwrap();
    let path = |name: &str| main.child(name).unwrap();
    let solid = |name: &str, color, [width, height]: [u32; 2]| {
        let content = LayerContent::Solid {
            color,
            width,
            height,
        };
        RenderLayer::new(path(name), content)
    };
    let effects = |blur: f64| {
        let blurred = vec![(1, Value::Float(blur)), (3, Value::Bool(false))];
        let radial = vec![(1, Value::Float(12.0))];
        [
            ("ADBE Gaussian Blur 2", blurred),
            ("ADBE Radial Blur", radial),
            ("ADBE Unsharp Mask2", vec![(2, Value::Float(9.0))]),
            ("ADBE Camera Lens Blur", vec![(1, Value::Float(25.0))]),
        ]
    };
    let photo = |blur| with_effects(solid("photo", [0.8, 0.4, 0.2, 1.0], size), &effects(blur));
    let small = |blur, part: f64| {
        let mut comp = RenderComp::new(path("nested").child("comp").unwrap(), size[0], size[1]);
        let part = size.map(|n| (f64::from(n) * part) as u32);
        let mut dot = solid("dot", [0.2, 0.6, 0.9, 1.0], part);
        dot.path = comp.path.child("dot").unwrap();
        dot.transform = DAffine2::from_translation(DVec2::new(100.0, 60.0));
        comp.layers = vec![dot];
        let nested = RenderLayer::new(path("nested"), LayerContent::Comp(Arc::new(comp)));
        with_effects(nested, &effects(blur))
    };
    let matted = |mut layer: RenderLayer, frame: f64| {
        let mut matte = solid("matte", [1.0; 4], [2000, 1200]);
        matte.transform = DAffine2::from_translation(DVec2::new(300.0 + 7.0 * frame, 500.0));
        matte.visible = false;
        layer.track_matte = Some(TrackMatte {
            layer: 1,
            mode: TrackMatteMode::Alpha,
        });
        vec![layer, matte]
    };
    let still = |mut layer: RenderLayer| {
        layer.pace = Pace::Still;
        layer
    };
    let placed = |mut layer: RenderLayer, scale: f64, by: f64| {
        let by = DVec2::new(by, 0.4 * by);
        layer.transform = DAffine2::from_scale_angle_translation(DVec2::splat(scale), 0.0, by);
        layer
    };
    type Scene<'a> = (&'a str, Box<dyn Fn(f64) -> Vec<RenderLayer> + 'a>);
    let scenes: Vec<Scene<'_>> = vec![
        (
            "still picture, matte moves",
            Box::new(|t| matted(photo(30.0), t)),
        ),
        (
            "still picture at 62 %, matte moves",
            Box::new(|t| matted(placed(photo(30.0), 0.62, 11.3), t)),
        ),
        (
            "blur changes, matte moves",
            Box::new(|t| matted(photo(30.0 + 0.1 * t), t)),
        ),
        (
            "blur changes at 62 %, matte moves",
            Box::new(|t| matted(placed(photo(30.0 + 0.1 * t), 0.62, 11.3), t)),
        ),
        (
            "still comp moves",
            Box::new(|t| vec![still(placed(small(30.0, 0.15), 1.0, 3.0 * t))]),
        ),
        (
            "still comp at 62 % moves",
            Box::new(|t| vec![still(placed(small(30.0, 0.15), 0.62, 3.3 * t))]),
        ),
        (
            "still picture at 80 % moves out",
            Box::new(|t| vec![placed(photo(30.0), 0.8, 1500.0 + 3.3 * t)]),
        ),
        (
            "comp's blur changes, it moves out",
            Box::new(|t| vec![placed(small(30.0 + 0.1 * t, 0.95), 1.0, 900.0 + 3.0 * t)]),
        ),
        (
            "comp's blur changes",
            Box::new(|t| vec![small(30.0 + 0.1 * t, 0.15)]),
        ),
        (
            "comp's blur changes at 62 %",
            Box::new(|t| vec![placed(small(30.0 + 0.1 * t, 0.15), 0.62, 11.3)]),
        ),
        (
            "a full comp's blur changes",
            Box::new(|t| vec![small(30.0 + 0.1 * t, 0.95)]),
        ),
        (
            "adjustment's mask moves over a still picture",
            Box::new(|t| {
                let mut above =
                    with_effects(solid("above", [1.0; 4], [2000, 1200]), &effects(30.0));
                above.adjustment = true;
                let above = placed(above, 1.0, 7.0 * t);
                vec![above, solid("below", [0.8, 0.4, 0.2, 1.0], size)]
            }),
        ),
    ];
    for (what, layers) in &scenes {
        timed(&gpu, &main, size, what, &**layers);
    }
}

/// How long the frames of `layers` take, worked on whole and only where they show.
fn timed(
    gpu: &Arc<GpuContext>,
    main: &PrimPath,
    size: [u32; 2],
    what: &str,
    layers: &dyn Fn(f64) -> Vec<RenderLayer>,
) {
    let mut told = Vec::new();
    for whole_layers in [true, false] {
        let config = RendererConfig {
            frame_cache_bytes: 0,
            ..RendererConfig::default()
        };
        let mut renderer = Renderer::with_config(gpu.clone(), config);
        let effects = renderer.effects_mut();
        bae_effects::register(&mut bae_model::EffectRegistry::new(), effects);
        renderer.set_layer_cache(Some(bae_render::layer_cache::LayerCache::private(3 << 30)));
        renderer.set_continuous_preview(true);
        let mut ms = Vec::new();
        for frame in 0..50 {
            let mut comp = RenderComp::new(main.clone(), size[0], size[1]);
            comp.layers = layers(f64::from(frame));
            let request = RenderRequest {
                whole_layers,
                ..RenderRequest::full()
            };
            let from = std::time::Instant::now();
            renderer.render_frame(&comp, &request).unwrap();
            let wait = bae_gpu::wgpu::PollType::wait_indefinitely();
            gpu.device().poll(wait).unwrap();
            ms.push(from.elapsed().as_secs_f64() * 1000.0);
        }
        ms.drain(..8);
        let mean = ms.iter().sum::<f64>() / ms.len() as f64;
        ms.sort_by(f64::total_cmp);
        told.push((ms[ms.len() / 2], mean));
    }
    let [(whole, whole_mean), (cut, mean)] = told[..] else {
        unreachable!("two ways")
    };
    eprintln!("{what}: {whole:.2} -> {cut:.2} ms, mean {whole_mean:.2} -> {mean:.2}");
}

/// What it saves of a 4K comp with something in it, whose blur changes: as the effects come
/// ("Repeat Edge Pixels" on) and without that.
///
/// `cargo test --release -p bae-effects --test whole_layers -- --ignored --nocapture usual`
#[test]
#[ignore = "timing"]
fn what_the_usual_blurs_save() {
    let Some(gpu) = context() else { return };
    let size = [3840, 2160];
    let main = PrimPath::new("/comps/main").unwrap();
    let nested = |part: f64, at: [f64; 2]| {
        let path = main.child("nested").unwrap();
        let mut comp = RenderComp::new(path.child("comp").unwrap(), size[0], size[1]);
        let content = LayerContent::Solid {
            color: [0.2, 0.6, 0.9, 1.0],
            width: (f64::from(size[0]) * part) as u32,
            height: (f64::from(size[1]) * part) as u32,
        };
        let mut dot = RenderLayer::new(comp.path.child("dot").unwrap(), content);
        dot.transform = DAffine2::from_translation(DVec2::from(at));
        comp.layers = vec![dot];
        RenderLayer::new(path, LayerContent::Comp(Arc::new(comp)))
    };
    let blurs = [
        ("Gaussian Blur", "ADBE Gaussian Blur 2", 3, 30.0),
        ("Fast Box Blur", "ADBE Box Blur2", 4, 10.0),
    ];
    let scenes = [
        ("small, in the middle", 0.15, [1400.0, 900.0]),
        ("small, at the corner", 0.15, [0.0, 0.0]),
        ("half the size", 0.5, [900.0, 500.0]),
        ("all of it", 1.0, [0.0, 0.0]),
    ];
    for repeat in [true, false] {
        for (name, blur, edges, amount) in blurs {
            for after in ["ADBE Tint", "ADBE Drop Shadow"] {
                for (what, part, at) in scenes {
                    let what = format!("{name}, edges repeated: {repeat}, {after}, {what}");
                    timed(&gpu, &main, size, &what, &|t| {
                        let amount = Value::Float(amount + 0.1 * t);
                        let blurred = vec![(1, amount), (edges, Value::Bool(repeat))];
                        let effects = [(blur, blurred), (after, Vec::new())];
                        vec![with_effects(nested(part, at), &effects)]
                    });
                }
            }
        }
    }
}

/// An effect on a masked layer draws what it draws on a comp with that layer in it: all of
/// the layer, not only within the masks (AE 26.2.1). Those that move nothing out of there
/// are still worked on only there.
#[test]
fn an_effect_on_a_masked_layer_draws_beyond_the_mask() {
    let Some(gpu) = context() else { return };
    let mut renderer = renderer(&gpu);
    let main = PrimPath::new("/comps/main").unwrap();
    let masked = |path: &PrimPath| {
        let mut layer = blob(path, IRect::from_size(SIZE[0], SIZE[1]), false);
        layer.masks = vec![RenderMask {
            path: path.child("mask").unwrap(),
            shape: BezierPath {
                vertices: vec![[60.0, 35.0], [120.0, 35.0], [120.0, 80.0], [60.0, 80.0]],
                in_tangents: vec![[0.0; 2]; 4],
                out_tangents: vec![[0.0; 2]; 4],
                closed: true,
                feather: Vec::new(),
            },
            mode: MaskMode::Add,
            inverted: false,
            opacity: 1.0,
            feather: [0.0; 2],
            expansion: 0.0,
            linear_falloff: false,
            motion: Vec::new(),
        }];
        layer
    };
    // (Particles, two that others draw for, those that show another layer, and those that
    // read the colours under what the masks took away, which a comp does not keep here.)
    for name in [
        "ADBE Blend",
        "ADBE Color Link",
        "ADBE Set Channels",
        "APC Caustics",
        "APC CardWipeCam",
        "CC Glass Wipe",
        "CC Mr. Smoothie",
        "CC WarpoMatic",
        "CC Rain",
        "CC Snow",
        "CC Particle World",
        "CC Glass",
        "CC Blobbylize",
        "CC Hair",
        "CC Plastic",
        "ADBE Compound Blur",
    ] {
        let effect = common::builtin(name).effect();
        let target = effect.resolve_alias(&common::instance(name, Vec::new()));
        let effect = target.map_or(effect, |(target, _)| target);
        assert!(effect.draws_beyond_masks(), "{name}");
    }
    let float = Value::Float;
    let of = |name: &'static str| (name, Vec::new());
    // (Whether it draws outside the mask.)
    for (effects, beyond) in [
        (vec![of("ADBE Turbulent Displace")], true),
        (vec![of("ADBE Radial Blur")], true),
        (vec![of("ADBE Grid")], true),
        (vec![of("ADBE Tint"), of("ADBE Checkerboard")], true),
        (vec![of("ADBE Mosaic")], true),
        (vec![of("ADBE Camera Lens Blur")], true),
        (
            vec![of("ADBE Gaussian Blur 2"), of("ADBE Drop Shadow")],
            true,
        ),
        (
            vec![("ADBE Twirl", vec![(1, float(120.0)), (2, float(60.0))])],
            true,
        ),
        (
            vec![("ADBE Bulge", vec![(1, float(60.0)), (2, float(50.0))])],
            true,
        ),
        (
            vec![(
                "ADBE Polar Coordinates",
                vec![(1, float(0.6)), (2, Value::Int(2))],
            )],
            true,
        ),
        (
            vec![("ADBE Mirror", vec![(1, Value::Vec2([100.0, 60.0]))])],
            true,
        ),
        (
            vec![("ADBE Offset", vec![(1, Value::Vec2([120.0, 80.0]))])],
            true,
        ),
        (vec![("ADBE Wave Warp", vec![(2, float(20.0))])], true),
        (
            vec![(
                "ADBE Optics Compensation",
                vec![(1, float(90.0)), (2, Value::Bool(true))],
            )],
            true,
        ),
        (vec![("CC Radial ScaleWipe", vec![(1, float(0.4))])], true),
        (vec![of("ADBE Tint"), of("ADBE Easy Levels2")], false),
    ] {
        for resolution in [Resolution::Full, Resolution::Half] {
            let mut draw = |nested: bool| {
                let path = main.child("a").unwrap();
                let layer = match nested {
                    false => masked(&path),
                    true => {
                        let inner = path.child("comp").unwrap();
                        let mut comp = RenderComp::new(inner.clone(), SIZE[0], SIZE[1]);
                        comp.layers = vec![masked(&inner.child("b").unwrap())];
                        RenderLayer::new(path, LayerContent::Comp(Arc::new(comp)))
                    }
                };
                let mut comp = RenderComp::new(main.clone(), SIZE[0], SIZE[1]);
                comp.layers = vec![with_effects(layer, &effects)];
                let request = RenderRequest {
                    depth: BitDepth::Bpc16,
                    resolution,
                    purpose: RenderPurpose::Final,
                    ..RenderRequest::full()
                };
                let mut image = renderer
                    .render_frame(&comp, &request)
                    .unwrap()
                    .image
                    .clone();
                let [w, h] = image.texel_size();
                image.rect = IRect::from_size(w, h);
                Pixels::download(&gpu, &image)
            };
            let (got, want) = (draw(false), draw(true));
            let (off, at, _) = common::max_diff(&got, &want, want.rect);
            let most = 0.5 / 255.0 * common::tolerance_scale(&gpu);
            assert!(
                off <= most,
                "{effects:?} at {resolution:?}: {off} at {at:?}"
            );
            let n = if resolution == Resolution::Full { 1 } else { 2 };
            let outside = |x: i32, y: i32| {
                !(59..121).contains(&(x * n + n / 2)) || !(34..81).contains(&(y * n + n / 2))
            };
            let mut at = (0..got.rect.y1).flat_map(|y| (0..got.rect.x1).map(move |x| (x, y)));
            let drawn = at.any(|(x, y)| outside(x, y) && got.get(x, y)[3] > 0.01);
            assert_eq!(drawn, beyond, "{effects:?} at {resolution:?}");
        }
    }
}

/// On a masked layer an effect works on where what the masks leave gets to, if it draws the
/// same from that: in the middle of the layer and at its corner, alone and among others, as
/// it draws on a comp with that layer in it.
#[test]
fn a_masked_layer_is_worked_on_where_the_masks_leave_it() {
    let Some(gpu) = context() else { return };
    let mut renderer = renderer(&gpu);
    let mut library = bae_render::EffectLibrary::default();
    bae_effects::register(&mut bae_model::EffectRegistry::new(), &mut library);
    let main = PrimPath::new("/comps/main").unwrap();
    let masked = |path: &PrimPath, [x0, y0, x1, y1]: [f64; 4]| {
        let content = LayerContent::Solid {
            color: [0.9, 0.5, 0.2, 1.0],
            width: SIZE[0],
            height: SIZE[1],
        };
        let mut layer = RenderLayer::new(path.clone(), content);
        layer.masks = vec![RenderMask {
            path: path.child("mask").unwrap(),
            shape: BezierPath {
                vertices: vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
                in_tangents: vec![[0.0; 2]; 4],
                out_tangents: vec![[0.0; 2]; 4],
                closed: true,
                feather: Vec::new(),
            },
            mode: MaskMode::Add,
            inverted: false,
            opacity: 1.0,
            feather: [0.0; 2],
            expansion: 0.0,
            linear_falloff: false,
            motion: Vec::new(),
        }];
        layer
    };
    let float = Value::Float;
    let tint = || ("ADBE Tint", Vec::new());
    let displace = || {
        let amounts = vec![(2, float(20.0)), (3, float(20.0))];
        ("ADBE Turbulent Displace", amounts)
    };
    let radial = || ("ADBE Radial Blur", vec![(1, float(6.0))]);
    let gaussian = || ("ADBE Gaussian Blur 2", vec![(1, float(8.0))]);
    let boxes = || ("ADBE Box Blur2", vec![(1, float(3.0))]);
    let lens = || ("ADBE Camera Lens Blur", vec![(1, float(5.0))]);
    let of = |name: &'static str| (name, Vec::new());
    // (Whether one of them alone is worked on in part, in the middle.)
    for (effects, less) in [
        (vec![displace()], true),
        (vec![radial()], true),
        (vec![gaussian()], true),
        (vec![boxes()], true),
        (vec![lens()], true),
        (vec![of("ADBE Grid")], false),
        (vec![tint(), radial()], false),
        (vec![tint(), boxes()], false),
        (vec![boxes(), displace()], false),
        (vec![gaussian(), of("ADBE Mosaic")], false),
        (vec![of("CC Kaleida"), gaussian()], false),
        (vec![displace(), gaussian(), boxes(), radial()], false),
        (
            vec![of("ADBE Drop Shadow"), of("ADBE Grid"), boxes()],
            false,
        ),
    ] {
        for mask in [[70.0, 40.0, 100.0, 70.0], [-9.0, 90.0, 40.0, 140.0]] {
            for (depth, resolution) in [
                (BitDepth::Bpc8, Resolution::Full),
                (BitDepth::Bpc16, Resolution::Half),
                (BitDepth::Float32, Resolution::Full),
            ] {
                let request = RenderRequest {
                    depth,
                    resolution,
                    purpose: RenderPurpose::Final,
                    ..RenderRequest::full()
                };
                let mut draw = |nested: bool| {
                    let path = main.child("a").unwrap();
                    let layer = match nested {
                        false => masked(&path, mask),
                        true => {
                            let inner = path.child("comp").unwrap();
                            let mut comp = RenderComp::new(inner.clone(), SIZE[0], SIZE[1]);
                            comp.layers = vec![masked(&inner.child("b").unwrap(), mask)];
                            RenderLayer::new(path, LayerContent::Comp(Arc::new(comp)))
                        }
                    };
                    let mut comp = RenderComp::new(main.clone(), SIZE[0], SIZE[1]);
                    comp.layers = vec![with_effects(layer, &effects)];
                    let request = RenderRequest {
                        whole_layers: nested,
                        ..request
                    };
                    let frame = renderer.render_frame(&comp, &request).unwrap();
                    let mut image = frame.image.clone();
                    let [w, h] = image.texel_size();
                    image.rect = IRect::from_size(w, h);
                    Pixels::download(&gpu, &image)
                };
                let (got, want) = (draw(false), draw(true));
                let (off, at, _) = common::max_diff(&got, &want, want.rect);
                let most = 0.5 / 255.0 * common::tolerance_scale(&gpu);
                assert!(
                    off <= most,
                    "{effects:?}, {mask:?}, {depth:?}: {off} at {at:?}"
                );
            }
        }
        let mut comp = RenderComp::new(main.clone(), SIZE[0], SIZE[1]);
        let layer = masked(&main.child("a").unwrap(), [70.0, 40.0, 100.0, 70.0]);
        comp.layers = vec![with_effects(layer, &effects)];
        let request = RenderRequest {
            depth: BitDepth::Bpc16,
            purpose: RenderPurpose::Final,
            ..RenderRequest::full()
        };
        let mut none = bae_render::graph::NoSources;
        let graph = bae_render::graph::build(&comp, &request, &mut none, &library).unwrap();
        let effect =
            |n: &&bae_render::graph::Node| matches!(n.kind, bae_render::graph::NodeKind::Effect(_));
        let last = graph.nodes.iter().rfind(effect).expect("it is drawn");
        let area = f64::from(last.rect.width()) * f64::from(last.rect.height());
        let part = area / f64::from(SIZE[0] * SIZE[1]);
        assert!(
            !less || part < 0.4,
            "{effects:?} works on {part:.2} of the layer"
        );
    }
}

/// A picture file with transparent margins, `size` as a whole, `ink` of it opaque stripes.
fn picture_file(dir: &std::path::Path, size: [u32; 2], ink: [u32; 4]) -> LayerContent {
    let mut data = vec![0; (size[0] * size[1]) as usize * 4];
    for y in ink[1]..ink[3] {
        for x in ink[0]..ink[2] {
            let at = ((y * size[0] + x) * 4) as usize;
            let stripe = |by: u32| {
                if ((x + by * y) / 5).is_multiple_of(2) {
                    230
                } else {
                    40
                }
            };
            data[at..at + 4].copy_from_slice(&[stripe(0), stripe(1), stripe(3), 255]);
        }
    }
    let file = dir.join(format!("{}x{} {ink:?}.png", size[0], size[1]));
    let image = bae_gpu::transfer::ImageData {
        width: size[0],
        height: size[1],
        format: bae_gpu::wgpu::TextureFormat::Rgba8Unorm,
        bytes_per_row: size[0] * 4,
        data,
    };
    bae_render::png_out::write_rgba8(&file, &image).unwrap();
    LayerContent::Footage(bae_render::FootageRef {
        asset: PrimPath::new("/assets/picture").unwrap(),
        name: "picture".into(),
        file: Some(file),
        size: Some(size),
        source_time: Time::ZERO,
        sequence: None,
        alphabetical: false,
        range: None,
        file_revision: 0,
        psd_layer: None,
        blend: None,
        pass: None,
        proxy_of: None,
        color: Arc::default(),
    })
}

/// Once a picture file is decoded its effects work only where it has anything, in a preview.
/// The first frame, which does not know yet, is the same.
#[test]
fn a_picture_with_margins_is_worked_on_where_it_has_anything() {
    let Some(gpu) = context() else { return };
    let dir = tempfile::tempdir().unwrap();
    let main = PrimPath::new("/comps/main").unwrap();
    let size = [960, 540];
    let picture = picture_file(dir.path(), size, [410, 280, 470, 330]);
    for resolution in [Resolution::Full, Resolution::Half, Resolution::Quarter] {
        for (scale, at) in [(1.0, [0.0, 0.0]), (0.6, [120.5, 70.25])] {
            let mut renderer = renderer(&gpu);
            renderer.set_layer_cache(Some(bae_render::layer_cache::LayerCache::private(1 << 28)));
            let mut draw = |blur: f64, whole_layers| {
                let mut layer = RenderLayer::new(main.child("a").unwrap(), picture.clone());
                layer.transform = DAffine2::from_scale_angle_translation(
                    DVec2::splat(scale),
                    0.0,
                    DVec2::from(at),
                );
                let blur = ("ADBE Gaussian Blur 2", vec![(1, Value::Float(blur))]);
                let mut comp = RenderComp::new(main.clone(), size[0], size[1]);
                comp.layers = vec![with_effects(layer, &[blur, ("ADBE Tint", Vec::new())])];
                let request = RenderRequest {
                    whole_layers,
                    resolution,
                    purpose: RenderPurpose::Preview,
                    depth: BitDepth::Bpc16,
                    ..RenderRequest::full()
                };
                let frame = loop {
                    let frame = renderer.render_frame(&comp, &request).unwrap();
                    if !frame.incomplete {
                        break frame;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                };
                let mut image = frame.image.clone();
                let [w, h] = image.texel_size();
                image.rect = IRect::from_size(w, h);
                let texels = frame.stats.effect_texels;
                (Pixels::download(&gpu, &image), texels, frame.content_key)
            };
            let what = format!("{resolution:?} at {scale}");
            let (first, _, before) = draw(9.0, false);
            let (part, worked, _) = draw(9.5, false);
            let (whole, all, _) = draw(9.5, true);
            let (again, _, after) = draw(9.0, false);
            // (By it a frame drawn earlier is found again.)
            assert!(before.is_some() && before == after, "{what}: another key");
            let most = 0.5 / 255.0 * common::tolerance_scale(&gpu);
            for (a, b) in [(&part, &whole), (&again, &first)] {
                let (off, at, _) = common::max_diff(a, b, b.rect);
                assert!(off <= most, "{what}: {off} at {at:?}");
            }
            assert!(
                part.data.iter().any(|p| p[3] > 0.5),
                "{what}: nothing there"
            );
            assert!(worked * 4 < all, "{what}: {worked} of {all}");
        }
    }
}

/// What a mask, a matte or the opacity takes away in a comp keeps its colour, and an effect on
/// the comp's layer that makes it visible sees it: that of the lowest layer, where it lies as
/// it is (AE 26.2.1, each of these).
#[test]
fn a_comp_keeps_the_colours_under_its_transparent_pixels() {
    let Some(gpu) = context() else { return };
    let mut renderer = renderer(&gpu);
    let main = PrimPath::new("/comps/main").unwrap();
    const ORANGE: [f32; 4] = [0.9, 0.5, 0.2, 1.0];
    const GREEN: [f32; 4] = [0.1, 0.8, 0.3, 1.0];
    const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
    // A solid as large as the comp, of which a mask leaves a part.
    let solid = |at: &PrimPath, name: &str, color, [x0, y0, x1, y1]: [f64; 4]| {
        let path = at.child(name).unwrap();
        let content = LayerContent::Solid {
            color,
            width: SIZE[0],
            height: SIZE[1],
        };
        let mask = RenderMask {
            path: path.child("mask").unwrap(),
            shape: BezierPath {
                vertices: vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
                in_tangents: vec![[0.0; 2]; 4],
                out_tangents: vec![[0.0; 2]; 4],
                closed: true,
                feather: Vec::new(),
            },
            mode: MaskMode::Add,
            inverted: false,
            opacity: 1.0,
            feather: [0.0; 2],
            expansion: 0.0,
            linear_falloff: false,
            motion: Vec::new(),
        };
        RenderLayer {
            masks: vec![mask],
            ..RenderLayer::new(path, content)
        }
    };
    let comp = |path: PrimPath, layers| RenderComp {
        layers,
        ..RenderComp::new(path, SIZE[0], SIZE[1])
    };
    let inner = main.child("in").unwrap().child("comp").unwrap();
    let (part, left) = ([110.0, 40.0, 170.0, 90.0], [10.0, 10.0, 40.0, 110.0]);
    let orange = || solid(&inner, "orange", ORANGE, part);
    let green = || solid(&inner, "green", GREEN, left);
    let with = |change: &dyn Fn(&mut RenderLayer)| {
        let mut layer = orange();
        change(&mut layer);
        layer
    };
    let matte = |mode| {
        let mut behind = with(&|l| l.masks.clear());
        behind.track_matte = Some(TrackMatte { layer: 1, mode });
        let mut matte = solid(&inner, "matte", GREEN, part);
        matte.visible = false;
        vec![behind, matte]
    };
    let blurred = vec![("ADBE Gaussian Blur 2", vec![(1, Value::Float(4.0))])];
    // The tint of the usual settings: how light it is.
    let light = 0.299 * ORANGE[0] + 0.587 * ORANGE[1] + 0.114 * ORANGE[2];
    let twice = |layers| {
        let deeper = inner.child("deeper").unwrap();
        let nested = comp(deeper.child("comp").unwrap(), layers);
        vec![RenderLayer::new(
            deeper,
            LayerContent::Comp(Arc::new(nested)),
        )]
    };
    let cases: Vec<(&str, Vec<RenderLayer>, [f32; 4])> = vec![
        ("one", vec![orange()], ORANGE),
        ("green above", vec![green(), orange()], ORANGE),
        ("green below", vec![orange(), green()], GREEN),
        ("half there", vec![with(&|l| l.opacity = 0.5)], ORANGE),
        ("not there", vec![with(&|l| l.opacity = 0.0)], BLACK),
        ("behind a matte", matte(TrackMatteMode::Alpha), ORANGE),
        (
            "scaled",
            vec![with(&|l| {
                l.transform = DAffine2::from_scale(DVec2::splat(0.9))
            })],
            BLACK,
        ),
        (
            "multiplied",
            vec![with(&|l| l.blend_mode = BlendMode::Multiply)],
            ORANGE,
        ),
        (
            "multiplied above green",
            vec![with(&|l| l.blend_mode = BlendMode::Multiply), green()],
            BLACK,
        ),
        (
            "tinted",
            vec![with_effects(orange(), &[("ADBE Tint", Vec::new())])],
            [light, light, light, 1.0],
        ),
        ("blurred", vec![with_effects(orange(), &blurred)], BLACK),
        ("in a comp in it", twice(vec![orange()]), ORANGE),
    ];
    // Opaque where the alpha is below a half, and nothing elsewhere.
    let inverted = vec![(2, Value::Int(4)), (3, Value::Bool(true))];
    let threshold = [("CC Threshold", inverted)];
    let mut draw = |layers: Vec<RenderLayer>| {
        let request = RenderRequest {
            depth: BitDepth::Bpc16,
            purpose: RenderPurpose::Final,
            ..RenderRequest::full()
        };
        let comp = comp(main.clone(), layers);
        let frame = renderer.render_frame(&comp, &request).unwrap();
        Pixels::download(&gpu, &frame.image)
    };
    let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.02);
    for (what, layers, want) in cases {
        let nested = LayerContent::Comp(Arc::new(comp(inner.clone(), layers.clone())));
        let layer = RenderLayer::new(main.child("in").unwrap(), nested);
        let shown = draw(vec![with_effects(layer.clone(), &threshold)]);
        assert!(
            near(shown.get(75, 60), want),
            "{what}: {:?}",
            shown.get(75, 60)
        );
        // With a mask on the comp's layer too.
        let masked = RenderLayer {
            masks: solid(&inner, "of", GREEN, [100.0, 0.0, 180.0, 120.0]).masks,
            ..layer
        };
        let shown = draw(vec![with_effects(masked, &threshold)]);
        assert!(
            near(shown.get(75, 60), want),
            "{what}, masked: {:?}",
            shown.get(75, 60)
        );
    }
    // An adjustment layer's effect sees those of the layers below it.
    let mut above = solid(&main, "above", GREEN, [0.0, 0.0, 180.0, 120.0]);
    above.adjustment = true;
    let shown = draw(vec![with_effects(above, &threshold), orange()]);
    assert!(near(shown.get(75, 60), ORANGE), "{:?}", shown.get(75, 60));
    // Where a layer fills the comp nothing is drawn for it.
    let mut nodes = |layers: Vec<RenderLayer>, effect| {
        let nested = LayerContent::Comp(Arc::new(comp(inner.clone(), layers)));
        let layer = RenderLayer::new(main.child("in").unwrap(), nested);
        let comp = comp(main.clone(), vec![with_effects(layer, &[effect])]);
        let request = RenderRequest {
            depth: BitDepth::Bpc16,
            ..RenderRequest::full()
        };
        renderer.render_frame(&comp, &request).unwrap().stats.nodes
    };
    let full = || with(&|l| l.masks.clear());
    let tint = ("ADBE Tint", Vec::new());
    for layers in [vec![full()], vec![green(), full()], vec![full(), green()]] {
        let [plain, seeing] =
            [&tint, &threshold[0]].map(|effect| nodes(layers.clone(), effect.clone()));
        assert_eq!(plain, seeing);
    }
}

/// An adjustment layer over a comp with little in it: its effects work where that is and
/// where they carry it, whether the layer covers all or a part, and the picture is the same.
#[test]
fn an_adjustment_layer_is_worked_on_where_something_is_below() {
    let Some(gpu) = context() else { return };
    let mut renderer = renderer(&gpu);
    let library = {
        let mut library = bae_render::EffectLibrary::new();
        bae_effects::register(&mut bae_model::EffectRegistry::new(), &mut library);
        library
    };
    let main = PrimPath::new("/comps/main").unwrap();
    let float = Value::Float;
    // The effects, and whether one of them draws where nothing is.
    let stacks = [
        (vec![("ADBE Gaussian Blur 2", vec![(1, float(4.0))])], false),
        (vec![("ADBE Box Blur2", vec![(1, float(2.0))])], false),
        (
            vec![
                ("ADBE Tint", Vec::new()),
                ("ADBE Gaussian Blur 2", vec![(1, float(3.0))]),
                ("ADBE Pro Levels2", vec![(5, float(0.6))]),
            ],
            false,
        ),
        (vec![("ADBE Drop Shadow", vec![(5, float(6.0))])], false),
        (vec![("ADBE Grid", Vec::new())], true),
        (
            vec![(
                "CC Threshold",
                vec![(2, Value::Int(4)), (3, Value::Bool(true))],
            )],
            true,
        ),
        (
            vec![("ADBE Offset", vec![(1, Value::Vec2([33.0, 90.0]))])],
            true,
        ),
    ];
    let small = |name: &str, at: [f64; 2]| {
        let content = LayerContent::Solid {
            color: [0.9, 0.5, 0.2, 0.8],
            width: 31,
            height: 23,
        };
        let mut small = RenderLayer::new(main.child(name).unwrap(), content);
        small.transform = DAffine2::from_translation(DVec2::from(at));
        small
    };
    // What is below, and which part of the comp the adjustment layer covers.
    let below: [(&str, Vec<RenderLayer>); 4] = [
        ("one", vec![small("a", [20.0, 15.0])]),
        (
            "two",
            vec![small("a", [18.0, 12.0]), small("b", [25.0, 30.0])],
        ),
        ("at the edge", vec![small("a", [-12.0, 40.0])]),
        ("nothing", Vec::new()),
    ];
    let mut turn = 0;
    for (effects, everywhere) in &stacks {
        for (what, below) in &below {
            for covers in [SIZE, [60, 120], [40, 20]] {
                let path = main.child("over").unwrap();
                let content = LayerContent::Solid {
                    color: [1.0; 4],
                    width: covers[0],
                    height: covers[1],
                };
                let mut over = with_effects(RenderLayer::new(path, content), effects);
                over.adjustment = true;
                let mut comp = RenderComp::new(main.clone(), SIZE[0], SIZE[1]);
                comp.layers = [vec![over], below.clone()].concat();
                let how = format!("{effects:?} over {what}, {covers:?}");
                // (One of them in turn.)
                let (depth, purpose) = [
                    (BitDepth::Bpc8, RenderPurpose::Final),
                    (BitDepth::Bpc16, RenderPurpose::Preview),
                    (BitDepth::Float32, RenderPurpose::Final),
                    (BitDepth::Bpc8, RenderPurpose::Preview),
                ][turn % 4];
                turn += 1;
                let request = RenderRequest {
                    depth,
                    purpose,
                    ..RenderRequest::full()
                };
                let differs = differs(&gpu, &mut renderer, &comp, request, false);
                assert!(differs.is_none(), "{how}, {depth:?}: {}", differs.unwrap());
                // (Fast Box Blur draws all where it gets to an edge.)
                let edge = effects[0].0 == "ADBE Box Blur2" && *what == "at the edge";
                if *everywhere || below.is_empty() || edge {
                    continue;
                }
                let request = RenderRequest {
                    depth: BitDepth::Bpc16,
                    purpose: RenderPurpose::Preview,
                    ..RenderRequest::full()
                };
                let mut none = bae_render::graph::NoSources;
                let graph = bae_render::graph::build(&comp, &request, &mut none, &library).unwrap();
                let effects = (graph.nodes.iter())
                    .filter(|n| matches!(n.kind, bae_render::graph::NodeKind::Effect(_)));
                let most = effects.map(|n| n.rect.area()).max().unwrap_or(0);
                assert!(most * 2 < u64::from(SIZE[0] * SIZE[1]), "{how}: {most}");
            }
        }
    }
}

/// Median, Dust & Scratches, Auto Levels, Auto Contrast, Auto Color and Shadow/Highlight count
/// the colours a mask has hidden: of a masked picture they make what they make of the whole
/// one, with the mask on that (AE 26.2.1). They draw only where the mask leaves something.
#[test]
fn what_counts_the_colours_a_mask_hides() {
    let Some(gpu) = context() else { return };
    let mut renderer = renderer(&gpu);
    let library = {
        let mut library = bae_render::EffectLibrary::new();
        bae_effects::register(&mut bae_model::EffectRegistry::new(), &mut library);
        library
    };
    let dir = tempfile::tempdir().unwrap();
    let picture = picture_file(dir.path(), SIZE, [0, 0, SIZE[0], SIZE[1]]);
    let main = PrimPath::new("/comps/main").unwrap();
    let [x0, y0, x1, y1] = [70.0, 40.0, 100.0, 70.0];
    let mask = |path: &PrimPath| RenderMask {
        path: path.child("mask").unwrap(),
        shape: BezierPath {
            vertices: vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
            in_tangents: vec![[0.0; 2]; 4],
            out_tangents: vec![[0.0; 2]; 4],
            closed: true,
            feather: Vec::new(),
        },
        mode: MaskMode::Add,
        inverted: false,
        opacity: 1.0,
        feather: [0.0; 2],
        expansion: 0.0,
        linear_falloff: false,
        motion: Vec::new(),
    };
    let nested = |path: &PrimPath, layer: RenderLayer| {
        let mut comp = RenderComp::new(path.child("comp").unwrap(), SIZE[0], SIZE[1]);
        comp.layers = vec![layer];
        RenderLayer::new(path.clone(), LayerContent::Comp(Arc::new(comp)))
    };
    let a = main.child("a").unwrap();
    let inner = a.child("comp").unwrap().child("b").unwrap();
    let mut cases = Vec::new();
    for (name, alpha) in [
        ("ADBE Median", 2),
        ("ADBE PS Median", 2),
        ("ADBE Dust & Scratches", 3),
    ] {
        for radius in [1, 4, 9] {
            let radius = (1, Value::Int(radius));
            cases.push((vec![(name, vec![radius.clone()])], false));
            cases.push((vec![(name, vec![radius, (alpha, Value::Bool(true))])], true));
        }
    }
    for name in [
        "ADBE AutoLevels",
        "ADBE AutoContrast",
        "ADBE AutoColor",
        "ADBE ShadowHighlight",
    ] {
        cases.push((vec![(name, Vec::new())], false));
        // A colour correction before it changes those colours too.
        cases.push((vec![("ADBE Tint", Vec::new()), (name, Vec::new())], false));
    }
    for (effects, of_alpha) in cases {
        let masked = |path: &PrimPath| RenderLayer {
            masks: vec![mask(path)],
            ..RenderLayer::new(path.clone(), picture.clone())
        };
        // The mask on what the effect makes of all of it.
        let whole = with_effects(RenderLayer::new(inner.clone(), picture.clone()), &effects);
        let want = RenderLayer {
            masks: vec![mask(&a)],
            ..nested(&a, whole)
        };
        let scene = |layer: RenderLayer| {
            let mut comp = RenderComp::new(main.clone(), SIZE[0], SIZE[1]);
            comp.layers = vec![layer];
            comp
        };
        for depth in [BitDepth::Bpc8, BitDepth::Bpc16] {
            let request = RenderRequest {
                depth,
                purpose: RenderPurpose::Final,
                ..RenderRequest::full()
            };
            let mut draw = |layer: RenderLayer| {
                let frame = renderer.render_frame(&scene(layer), &request).unwrap();
                let mut image = frame.image.clone();
                let [w, h] = image.texel_size();
                image.rect = IRect::from_size(w, h);
                Pixels::download(&gpu, &image)
            };
            let want = draw(want.clone());
            for (what, layer) in [
                ("masked", with_effects(masked(&a), &effects)),
                (
                    "in a comp",
                    with_effects(nested(&a, masked(&inner)), &effects),
                ),
            ] {
                let got = draw(layer);
                let how = format!("{effects:?}, {depth:?}, {what}");
                for (i, (g, w)) in got.data.iter().zip(&want.data).enumerate() {
                    let at = (i as u32 % SIZE[0], i as u32 / SIZE[0]);
                    // (Of the alpha the corners go too.)
                    if of_alpha && g[3] == 0.0 {
                        continue;
                    }
                    let off = g.iter().zip(w).map(|(g, w)| (g - w).abs());
                    let off = off.fold(0.0, f32::max);
                    assert!(off < 0.004, "{how}: {g:?} for {w:?} at {at:?}");
                }
                let there = got.data.iter().filter(|p| p[3] > 0.5).count();
                assert!(there > 600 && there <= 900, "{how}: {there}");
                // A median of the alpha rounds the corners of the mask, no other does.
                let corner = got.data[(y0 as u32 * SIZE[0] + x0 as u32) as usize][3];
                assert_eq!(corner, if of_alpha { 0.0 } else { 1.0 }, "{how}: a corner");
            }
        }
        let request = RenderRequest {
            depth: BitDepth::Bpc16,
            ..RenderRequest::full()
        };
        let layer = with_effects(masked(&a), &effects);
        let layer = RenderLayer {
            content: LayerContent::Solid {
                color: [0.9, 0.5, 0.2, 1.0],
                width: SIZE[0],
                height: SIZE[1],
            },
            ..layer
        };
        let mut none = bae_render::graph::NoSources;
        let graph = bae_render::graph::build(&scene(layer), &request, &mut none, &library);
        let nodes = graph.unwrap().nodes;
        let effect = nodes
            .iter()
            .rfind(|n| matches!(n.kind, bae_render::graph::NodeKind::Effect(_)));
        let area = effect.unwrap().rect.area();
        assert!(area < 60 * 60, "{effects:?}: {area}");
    }
}
