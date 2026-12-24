//! Layers are worked on only where something of them can show: behind a track matte,
//! under an adjustment layer's masks. That is a matter of speed. Random comps are the
//! same to the last bit as with every layer worked on whole
//! ([`RenderRequest::whole_layers`]).

mod common;

use std::sync::Arc;

use bae_gpu::GpuContext;
use bae_model::{BezierPath, PrimPath, Time, Value};
use bae_render::anim::SHAPE_PROVIDER;
use bae_render::input::TrackMatte;
use bae_render::source::{SourceProvider, SourceRequest};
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

struct Scenes<'a> {
    rng: Rng,
    effects: &'a [&'static bae_effects::Builtin],
    /// Those a part of which is drawn alone: every other comp has no others.
    cut: &'a [&'static bae_effects::Builtin],
    cut_only: bool,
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
        let blurs = self.one_in(5);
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
            let kind = self.pick(if depth < 2 { 5 } else { 4 });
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
                let fx = from[self.pick(from.len())];
                let mut params = values(fx, &mut self.rng, SIZE.map(f64::from));
                for (_, value) in &mut params {
                    // (A Channel Blur of 32000 pixels takes a texture of 10 GB.)
                    if let Value::Float(v) = value {
                        *v %= 3000.0;
                    }
                }
                layer.effects.push(bae_render::RenderEffect {
                    path: at.child(&format!("fx{n}")).unwrap(),
                    effect: fx.info.match_name.to_owned(),
                    enabled: true,
                    params,
                });
            }
            if !layer.adjustment && self.one_in(7) {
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

/// What of `comp` differs, in words, `None`: nothing (or it cannot be drawn: an effect
/// without the file it needs).
fn differs(
    gpu: &GpuContext,
    renderer: &mut Renderer,
    comp: &RenderComp,
    request: RenderRequest,
) -> Option<String> {
    let mut draw = |whole_layers| {
        let request = RenderRequest {
            whole_layers,
            ..request
        };
        let frame = match renderer.render_frame(comp, &request) {
            Ok(frame) => frame,
            Err(e) => {
                eprintln!("left out: {e}");
                return None;
            }
        };
        let mut image = frame.image.clone();
        let [w, h] = image.texel_size();
        image.rect = IRect::from_size(w, h);
        Some(Pixels::download(gpu, &image))
    };
    // What is left in a texture from before shows nowhere: every texture has rubbish in it
    // the one time and nothing the other.
    let mut draw =
        |whole, rubbish| bae_render::testing::with_leftovers(gpu, rubbish, || draw(whole));
    // (`BAE_LEFT=whole`: whether the old way has the same.)
    let cut = std::env::var("BAE_LEFT").is_ok_and(|v| v == "whole");
    let (a, b) = (draw(cut, true)?, draw(true, false)?);
    // (One that is no number is as good as another.)
    let bits = |p: &Pixels| {
        let numbers = p.data.iter().flatten();
        let numbers = numbers.map(|v| if v.is_nan() { f32::NAN } else { *v });
        numbers.map(f32::to_bits).collect::<Vec<_>>()
    };
    let n = bits(&a)
        .iter()
        .zip(bits(&b))
        .filter(|(a, b)| *a != b)
        .count();
    let (most, at, _) = common::max_diff(&a, &b, b.rect);
    (n > 0 || a.rect != b.rect).then(|| {
        format!(
            "{n} of {} values, by {most:e} at most, at {at:?}",
            4 * b.data.len()
        )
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
) -> RenderComp {
    while let Some(less) = with_less(&comp)
        .into_iter()
        .find(|c| differs(gpu, renderer, c, request).is_some())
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

#[test]
fn random_comps_are_the_same_to_the_last_bit() {
    let Some(gpu) = context() else { return };
    let effects: Vec<_> = bae_effects::builtins()
        .iter()
        .filter(|b| !LEFT_OUT.iter().any(|n| b.info.match_name.contains(n)))
        .collect();
    let cut: Vec<_> = effects
        .iter()
        .copied()
        .filter(|b| b.effect().same_in_parts())
        .collect();
    let first: u64 = std::env::var("BAE_SEED").map_or(1, |s| s.parse().unwrap());
    let count: u64 = std::env::var("BAE_SCENES").map_or(240, |s| s.parse().unwrap());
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
            cut: &cut,
            cut_only: seed % 2 == 0,
            layers: 0,
        };
        let comp = scenes.comp(&PrimPath::new("/comps/main").unwrap(), 0);
        layers += scenes.layers;
        let depths = [BitDepth::Bpc8, BitDepth::Bpc16, BitDepth::Float32];
        let request = RenderRequest {
            resolution: Resolution::Custom(1 + scenes.pick(3) as u32),
            depth: depths[scenes.pick(3)],
            // (It waits for shaders that are still compiled.)
            purpose: RenderPurpose::Final,
            ..RenderRequest::full()
        };
        if let Some(how) = differs(&gpu, &mut renderer, &comp, request) {
            let less = smallest(&gpu, &mut renderer, comp, request);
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
/// matte; whole where the matte is inverted, where the picture lies between pixels, and
/// under an effect whose parts are not exact.
#[test]
fn behind_a_matte_an_effect_draws_what_shows() {
    let mut library = bae_render::EffectLibrary::default();
    bae_effects::register(&mut bae_model::EffectRegistry::new(), &mut library);
    let drawn = |mode, effect: &str, by: f64| {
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
        let mut none = bae_render::graph::NoSources;
        let request = RenderRequest::full();
        let graph = bae_render::graph::build(&comp, &request, &mut none, &library).unwrap();
        let mut nodes = graph.nodes.iter();
        let effect = nodes.find(|n| matches!(n.kind, bae_render::graph::NodeKind::Effect(_)));
        effect.expect("it is drawn").rect.size()
    };
    // (Two pixels around for the matte's edge.)
    let small = [34, 24];
    assert_eq!(drawn(TrackMatteMode::Alpha, "ADBE Tint", 0.0), small);
    assert_eq!(drawn(TrackMatteMode::Luma, "ADBE Tint", 7.0), small);
    assert_eq!(drawn(TrackMatteMode::AlphaInverted, "ADBE Tint", 0.0), SIZE);
    assert_eq!(drawn(TrackMatteMode::LumaInverted, "ADBE Tint", 0.0), SIZE);
    assert_eq!(drawn(TrackMatteMode::Alpha, "ADBE Tint", 0.5), SIZE);
    assert_eq!(drawn(TrackMatteMode::Alpha, "ADBE Box Blur2", 0.0), SIZE);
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
    // What a composite draws on is empty around it, what an effect writes is not.
    let tint = ("ADBE Tint", Vec::new());
    for case in cases {
        for effects in [vec![case.clone()], vec![tint.clone(), case.clone()]] {
            for (what, layer) in [("a picture", &picture), ("a comp", &nested)] {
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

fn with_effects(mut layer: RenderLayer, effects: &[(&str, Vec<(u32, Value)>)]) -> RenderLayer {
    let effect = |(i, (name, params)): (usize, &(&str, Vec<_>))| bae_render::RenderEffect {
        path: layer.path.child(&format!("fx{i}")).unwrap(),
        ..common::instance(name, params.clone())
    };
    layer.effects = effects.iter().enumerate().map(effect).collect();
    layer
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
    type Layers<'a> = &'a dyn Fn(f64, f64) -> Vec<RenderLayer>;
    let kinds: [(&str, Layers<'_>); 2] = [("matte", &picture), ("adjustment layer", &adjusted)];
    for (what, layers) in kinds {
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
            // The two effects are found, or drawn again every time.
            let effects = drawn[1] - drawn[5];
            let kept = if changes == 0.0 { 2 } else { 0 };
            assert_eq!(effects, kept, "{what}, changes {changes}: {drawn:?}");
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
            Box::new(|t| vec![placed(small(30.0, 0.15), 1.0, 3.0 * t)]),
        ),
        (
            "still comp at 62 % moves",
            Box::new(|t| vec![placed(small(30.0, 0.15), 0.62, 3.3 * t)]),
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
            for frame in 0..30 {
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
            ms.sort_by(f64::total_cmp);
            told.push(ms[ms.len() / 2]);
        }
        eprintln!("{what}: {:.2} -> {:.2} ms", told[0], told[1]);
    }
}
