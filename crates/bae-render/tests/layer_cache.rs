//! The layered preview cache: an edit draws again only the layers it
//! changed; an edit that draws nothing new keeps the frame; what depends on
//! a changed layer (a track matte) is drawn again. Every frame is compared
//! with a renderer that caches nothing.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bae_gpu::{GpuContext, wgpu};
use bae_model::{EffectDef, PrimPath, Time, Value};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, LayerContent, OutputAlpha, RenderComp,
    RenderEffect, RenderError, RenderLayer, RenderRequest, Renderer, RendererConfig, TrackMatte,
    TrackMatteMode,
};
use glam::{DAffine2, DVec2};

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

/// Fills its region with the grey of parameter 1, counting its renders.
struct Tint {
    def: EffectDef,
    renders: Arc<AtomicUsize>,
    timed: bool,
    /// It tells its frames apart by itself: another picture every two seconds.
    told: bool,
}

impl Tint {
    fn pair(&self, params: &EffectParams<'_>) -> u64 {
        match self.told {
            true => (params.comp_time.as_seconds() / 2.0) as u64,
            false => 0,
        }
    }
}

impl Effect for Tint {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn varies_with_time(&self, _params: &EffectParams<'_>) -> bool {
        self.timed
    }

    fn kept_by(&self, params: &EffectParams<'_>) -> (bool, u64) {
        (self.timed, self.pair(params))
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.renders.fetch_add(1, Ordering::Relaxed);
        let grey = params.float(1).unwrap_or(1.0) + 0.25 * self.pair(params) as f64;
        let s = input.pixel_scale;
        let px = |v: i32| (f64::from(v) * s).round() as i32;
        let out = ctx.allocate(
            IRect::new(px(roi.x0), px(roi.y0), px(roi.x1), px(roi.y1)),
            s,
        )?;
        ctx.encoder()
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test.tint"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: grey,
                            g: grey,
                            b: grey,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        Ok(out)
    }
}

struct Setup {
    gpu: Arc<GpuContext>,
    renders: Arc<AtomicUsize>,
    /// Comp path: tests running at once share the GPU's cache.
    comp: &'static str,
}

impl Setup {
    fn new(comp: &'static str) -> Option<Self> {
        Some(Self {
            gpu: bae_gpu::testing::shared_context()?,
            renders: Arc::default(),
            comp,
        })
    }

    fn renderer(&self, frames: u64, layers: bool) -> Renderer {
        self.renderer_with(RendererConfig {
            frame_cache_bytes: frames,
            layer_cache: layers,
            ..RendererConfig::default()
        })
    }

    fn renderer_with(&self, config: RendererConfig) -> Renderer {
        let mut r = Renderer::with_config(self.gpu.clone(), config);
        for id in ["test.tint", "test.tint_timed", "test.tint_told"] {
            r.effects_mut().register(Arc::new(Tint {
                def: EffectDef {
                    match_name: id.into(),
                    name: id.into(),
                    category: String::new(),
                    plugin: None,
                    params: Vec::new(),
                    thread_safe: true,
                    gpu: true,
                },
                renders: self.renders.clone(),
                timed: id == "test.tint_timed",
                told: id == "test.tint_told",
            }));
        }
        r
    }

    fn renders(&self) -> usize {
        self.renders.load(Ordering::Relaxed)
    }

    /// A solid at column `i` of the comp, `grey` through the tint effect.
    fn layer(&self, i: usize, grey: f64, effect: &str) -> RenderLayer {
        let path = format!("{}/layers/l{i}", self.comp);
        let mut l = RenderLayer::new(
            p(&path),
            LayerContent::Solid {
                color: [1.0, 0.0, 0.0, 1.0],
                width: 24,
                height: 24,
            },
        );
        l.transform = DAffine2::from_translation(DVec2::new(i as f64 * 16.0, 4.0));
        l.opacity = 0.75;
        l.effects = vec![RenderEffect {
            path: p(&format!("{path}/effects/tint")),
            effect: effect.into(),
            enabled: true,
            params: vec![(1, Value::Float(grey))],
        }];
        l
    }

    fn comp(&self, layers: Vec<RenderLayer>) -> RenderComp {
        let mut comp = RenderComp::new(p(self.comp), 96, 32);
        comp.layers = layers;
        comp
    }
}

/// The frame's pixels, and whether it was drawn with no draw call.
fn pixels(r: &mut Renderer, comp: &RenderComp) -> (Vec<u8>, bool) {
    let frame = r.render_frame(comp, &RenderRequest::default()).unwrap();
    let nothing_drawn = frame.from_cache || frame.stats.draw_calls == 0;
    (
        r.read_rgba8(&frame, OutputAlpha::Straight).unwrap().data,
        nothing_drawn,
    )
}

fn reference(s: &Setup, comp: &RenderComp) -> Vec<u8> {
    let before = s.renders();
    let mut r = s.renderer(0, false);
    let data = pixels(&mut r, comp).0;
    s.renders.fetch_sub(s.renders() - before, Ordering::Relaxed);
    data
}

#[test]
fn an_edit_draws_again_only_the_layer_it_changed() {
    let Some(s) = Setup::new("/comps/edit") else {
        return;
    };
    let mut r = s.renderer(0, true);
    let mut comp = s.comp(
        (0..4)
            .map(|i| s.layer(i, 0.2 * i as f64, "test.tint"))
            .collect(),
    );
    assert_eq!(pixels(&mut r, &comp).0, reference(&s, &comp));
    assert_eq!(s.renders(), 4);
    // Opacity: composited again from the cached layers.
    comp.layers[2].opacity = 0.3;
    assert_eq!(pixels(&mut r, &comp).0, reference(&s, &comp));
    assert_eq!(s.renders(), 4);
    // A layer's effect: only that layer.
    comp.layers[3].effects[0].params[0].1 = Value::Float(0.9);
    assert_eq!(pixels(&mut r, &comp).0, reference(&s, &comp));
    assert_eq!(s.renders(), 5);
    // Another time: effects that do not vary with time are not drawn again,
    // and the unchanged frame is not composited again either.
    comp.time = Time::from_seconds(1.0);
    let (data, nothing_drawn) = pixels(&mut r, &comp);
    assert_eq!(data, reference(&s, &comp));
    assert!(nothing_drawn);
    assert_eq!(s.renders(), 5);
    // Another renderer on the GPU finds them too.
    let mut other = s.renderer(0, true);
    assert_eq!(pixels(&mut other, &comp).0, reference(&s, &comp));
    assert_eq!(s.renders(), 5);
}

#[test]
fn edits_that_draw_nothing_new_keep_the_frame() {
    let Some(s) = Setup::new("/comps/nothing") else {
        return;
    };
    let base: Vec<RenderLayer> = (0..3).map(|i| s.layer(i, 0.5, "test.tint")).collect();
    let solid = |name: &str| {
        let mut l = RenderLayer::new(
            p(&format!("{}/layers/{name}", s.comp)),
            LayerContent::Solid {
                color: [0.0, 1.0, 0.0, 1.0],
                width: 24,
                height: 24,
            },
        );
        l.transform = DAffine2::from_translation(DVec2::new(8.0, 4.0));
        l
    };
    let empty = RenderLayer::new(p(&format!("{}/layers/null", s.comp)), LayerContent::None);
    let mut transparent = solid("transparent");
    transparent.opacity = 0.0;
    let mut hidden = solid("hidden");
    hidden.visible = false;
    let mut away = solid("away");
    away.transform = DAffine2::from_translation(DVec2::new(500.0, 4.0));
    // Keep the shared layer cache alive between the two renderer lifetimes.
    let _cache = bae_render::LayerCache::shared(&s.gpu);
    for frames in [256 << 20, 0] {
        let mut r = s.renderer(frames, true);
        let comp = s.comp(base.clone());
        let original = pixels(&mut r, &comp).0;
        for added in [&empty, &transparent, &hidden, &away] {
            let mut layers = base.clone();
            layers.insert(0, added.clone());
            let comp = s.comp(layers);
            let (data, nothing_drawn) = pixels(&mut r, &comp);
            assert_eq!(data, original, "{}", added.path);
            assert!(nothing_drawn, "{} (frame cache {frames})", added.path);
        }
    }
    assert_eq!(s.renders(), 3);
}

/// An export: what changes every frame is not kept (it would only hold
/// textures); what stays the same is drawn twice, then found.
#[test]
fn a_batch_render_keeps_only_what_stays_the_same() {
    let Some(s) = Setup::new("/comps/batch") else {
        return;
    };
    let mut r = s.renderer_with(RendererConfig {
        frame_cache_bytes: 0,
        batch: true,
        ..RendererConfig::default()
    });
    let mut comp = s.comp(vec![
        s.layer(0, 0.5, "test.tint"),
        s.layer(1, 0.25, "test.tint_timed"),
    ]);
    for t in 0..4 {
        comp.time = Time::from_seconds(f64::from(t));
        assert_eq!(pixels(&mut r, &comp).0, reference(&s, &comp));
    }
    assert_eq!(s.renders(), 2 + 4);
}

/// A preview rendering frames one after another (the viewer, playback) keeps
/// what stays the same like an export; once the frames stop it keeps
/// everything again.
#[test]
fn a_continuous_preview_keeps_only_what_stays_the_same() {
    let Some(s) = Setup::new("/comps/preview") else {
        return;
    };
    let mut r = s.renderer_with(RendererConfig {
        frame_cache_bytes: 0,
        ..RendererConfig::default()
    });
    let mut comp = s.comp(vec![
        s.layer(0, 0.5, "test.tint"),
        s.layer(1, 0.25, "test.tint_timed"),
    ]);
    r.set_continuous_preview(true);
    for t in 0..4 {
        comp.time = Time::from_seconds(f64::from(t));
        assert_eq!(pixels(&mut r, &comp).0, reference(&s, &comp));
    }
    assert_eq!(s.renders(), 2 + 4);
    // Stopped: the timed layer's picture is kept again, and found.
    r.set_continuous_preview(false);
    comp.time = Time::from_seconds(10.0);
    pixels(&mut r, &comp);
    assert_eq!(s.renders(), 2 + 4 + 1);
    pixels(&mut r, &comp);
    assert_eq!(s.renders(), 2 + 4 + 1);
}

#[test]
fn effects_varying_with_time_draw_at_every_time() {
    let Some(s) = Setup::new("/comps/timed") else {
        return;
    };
    let mut r = s.renderer(0, true);
    let mut comp = s.comp(vec![s.layer(0, 0.5, "test.tint_timed")]);
    pixels(&mut r, &comp);
    comp.time = Time::from_seconds(1.0);
    pixels(&mut r, &comp);
    assert_eq!(s.renders(), 2);
}

/// An effect that tells its frames apart itself (`GuidMixInPtr` of an AE plug-in) is drawn
/// again when it says that the picture is another one, and only then.
#[test]
fn effects_that_tell_their_frames_apart_draw_when_they_say_so() {
    let Some(s) = Setup::new("/comps/told") else {
        return;
    };
    let mut r = s.renderer(0, true);
    let mut comp = s.comp(vec![s.layer(0, 0.25, "test.tint_told")]);
    let [a, b, c, d] = [0.0, 1.0, 2.0, 3.0].map(|at| {
        comp.time = Time::from_seconds(at);
        pixels(&mut r, &comp).0
    });
    assert_eq!((&a, &c), (&b, &d));
    assert_ne!(b, c, "what changes between two frames is drawn");
    assert_eq!(s.renders(), 2);
}

#[test]
fn a_changed_matte_reaches_the_layer_it_mattes() {
    let Some(s) = Setup::new("/comps/matte") else {
        return;
    };
    let mut r = s.renderer(0, true);
    let mut matte = s.layer(1, 1.0, "test.tint");
    matte.visible = false;
    let mut filled = s.layer(0, 0.6, "test.tint");
    filled.track_matte = Some(TrackMatte {
        layer: 1,
        mode: TrackMatteMode::Luma,
    });
    let mut comp = s.comp(vec![filled, matte, s.layer(2, 0.3, "test.tint")]);
    assert_eq!(pixels(&mut r, &comp).0, reference(&s, &comp));
    comp.layers[1].effects[0].params[0].1 = Value::Float(0.25);
    assert_eq!(pixels(&mut r, &comp).0, reference(&s, &comp));
    comp.layers[1].transform = DAffine2::from_translation(DVec2::new(4.0, 4.0));
    assert_eq!(pixels(&mut r, &comp).0, reference(&s, &comp));
}

/// The viewer's target already showing the same picture comes back as it
/// is: no conversion, no GPU work. (Proved by handing in a target that
/// holds another picture: it is not drawn over.)
#[test]
fn a_target_showing_the_same_picture_is_kept() {
    let Some(s) = Setup::new("/comps/shown") else {
        return;
    };
    let mut r = s.renderer(256 << 20, true);
    let request = RenderRequest::default();
    let output = |r: &mut Renderer, layers: Vec<RenderLayer>| {
        r.render_frame_output(
            &s.comp(layers),
            &request,
            None,
            OutputAlpha::Premultiplied,
            None,
        )
        .unwrap()
    };
    let other = output(&mut r, vec![s.layer(0, 0.9, "test.tint")]).1;
    let other_pixels = bae_gpu::transfer::read_texture(&s.gpu, other.view().texture())
        .unwrap()
        .data;
    let base: Vec<RenderLayer> = (0..2).map(|i| s.layer(i, 0.5, "test.tint")).collect();
    let (frame, _) = output(&mut r, base.clone());
    let mut layers = base.clone();
    layers.insert(
        0,
        RenderLayer::new(p(&format!("{}/layers/null", s.comp)), LayerContent::None),
    );
    let (again, kept) = r
        .render_frame_output_over(
            &s.comp(layers.clone()),
            &request,
            None,
            OutputAlpha::Premultiplied,
            Some(other),
            frame.content_key,
        )
        .unwrap();
    assert!(again.from_cache);
    assert_eq!(again.content_key, frame.content_key);
    let kept_pixels = bae_gpu::transfer::read_texture(&s.gpu, kept.view().texture())
        .unwrap()
        .data;
    assert_eq!(kept_pixels, other_pixels);
    // Not claimed to show it: converted.
    let (_, drawn) = r
        .render_frame_output_over(
            &s.comp(layers),
            &request,
            None,
            OutputAlpha::Premultiplied,
            Some(kept),
            None,
        )
        .unwrap();
    let drawn_pixels = bae_gpu::transfer::read_texture(&s.gpu, drawn.view().texture())
        .unwrap()
        .data;
    assert_ne!(drawn_pixels, other_pixels);
}

/// A parameter whose expression reads the time has another value at every
/// frame: the effect is drawn again there, although it does not vary with
/// time itself. A constant expression keeps one picture for every time.
#[test]
fn an_expression_reading_the_time_draws_every_frame() {
    use bae_render::fixture::SceneBuilder;
    use bae_render::{AnimEvaluator, CompEvaluator};
    let Some(s) = Setup::new("/comps/expr") else {
        return;
    };
    let rate = bae_model::FrameRate::FPS_30;
    let mut b = SceneBuilder::new();
    let comp = b
        .comp("expr", 64, 32, rate, Time::from_seconds(2.0))
        .unwrap();
    let layer = b
        .solid_layer(&comp, "l", [1.0, 0.0, 0.0, 1.0], [24, 24], [4.0, 4.0])
        .unwrap();
    b.prim(&format!("{}/effects", layer.as_str()), "Folder")
        .unwrap();
    let fx = b
        .prim(&format!("{}/effects/tint", layer.as_str()), "Effect")
        .unwrap();
    b.set(&fx, "match_name", Value::String("test.tint".into()))
        .unwrap();
    b.set(&fx, "enabled", Value::Bool(true)).unwrap();
    b.set(&fx, "param:0001", Value::Float(0.5)).unwrap();
    b.expression(&fx, "param:0001", "time * 10").unwrap();
    let mut stage = b.into_stage();
    let mut eval = AnimEvaluator::new(None);
    let mut r = s.renderer(0, true);
    let mut frame = |stage: &bae_model::Stage, eval: &mut AnimEvaluator, f: i64| {
        let rc = eval.evaluate(stage, &comp, rate.frame_to_time(f)).unwrap();
        let data = pixels(&mut r, &rc).0;
        assert_eq!(data, reference(&s, &rc), "frame {f}");
    };
    for f in 0..3 {
        frame(&stage, &mut eval, f);
    }
    assert_eq!(s.renders(), 3);
    let b = bae_model::CommandRegistry::with_builtins();
    b.execute(
        &mut stage,
        &bae_model::AuthorId::system(),
        "attr.set_expression",
        serde_json::json!({"path": fx.as_str(), "attr": "param:0001", "source": "0.25"}),
    )
    .unwrap();
    let mut eval = AnimEvaluator::new(None);
    for f in 0..3 {
        frame(&stage, &mut eval, f);
    }
    assert_eq!(s.renders(), 4);
}

/// Effect Controls' histogram probe: the counts of the effect's input (the
/// layer's 24 × 24 red solid), taken once the binning pass is made.
#[test]
fn a_probe_reads_the_histogram_of_an_effects_input() {
    let Some(s) = Setup::new("/comps/probe") else {
        return;
    };
    let mut r = s.renderer(256 << 20, true);
    let comp = s.comp(vec![s.layer(0, 0.5, "test.tint")]);
    r.set_histogram_probe(Some(p("/comps/probe/layers/l0/effects/tint")));
    let start = std::time::Instant::now();
    let histogram = loop {
        pixels(&mut r, &comp);
        s.gpu.poll();
        if let Some(h) = r.histogram() {
            break h;
        }
        assert!(start.elapsed().as_secs() < 20, "no histogram");
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    let n = 24 * 24;
    assert_eq!(histogram.bins[0][255], n);
    assert_eq!(histogram.bins[1][0], n);
    assert_eq!(histogram.bins[2][0], n);
    assert_eq!(histogram.bins[3][255], n);
    // Taken: the frame comes from the cache again.
    assert!(!r.histogram_pending());
    assert!(pixels(&mut r, &comp).1);
}

/// The histogram waited for is the one of the frame drawn last, though another thread
/// (the window's, which polls every frame) took the finished read and is slow to store it.
#[test]
fn a_histogram_is_of_the_frame_drawn_last() {
    use std::time::Duration;
    let Some(s) = Setup::new("/comps/probed") else {
        return;
    };
    let mut r = s.renderer(256 << 20, true);
    r.set_histogram_probe(Some(p("/comps/probed/layers/l0/effects/tint")));
    let comp = |n: i64| {
        let mut layer = s.layer(0, 0.5, "test.tint");
        if let LayerContent::Solid { color, .. } = &mut layer.content {
            color[0] = n as f32 / 16.0;
        }
        let mut comp = s.comp(vec![layer]);
        comp.time = Time(n);
        comp
    };
    let start = std::time::Instant::now();
    // (The binning pass is made in the background the first time.)
    while !r.histogram_taken() {
        r.render_frame(&comp(1), &RenderRequest::default()).unwrap();
        assert!(start.elapsed().as_secs() < 20, "no histogram");
        std::thread::sleep(Duration::from_millis(10));
    }
    let first = r.wait_histogram().unwrap().unwrap();
    assert_eq!(first.time, Time(1));
    let here = std::thread::current().id();
    for n in 2..6 {
        r.render_frame(&comp(n), &RenderRequest::default()).unwrap();
        // A read that nothing has to finish for comes before the histogram's: whoever
        // takes both is busy with it before the histogram is stored.
        let slow = s.gpu.device().create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 4,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let (busy, is_busy) = std::sync::mpsc::channel();
        slow.slice(..).map_async(wgpu::MapMode::Read, move |_| {
            if std::thread::current().id() != here {
                let _ = busy.send(());
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        // The GPU is done with the frame.
        std::thread::sleep(Duration::from_millis(30));
        let found = std::thread::scope(|threads| {
            threads.spawn(|| s.gpu.poll());
            let _ = is_busy.recv_timeout(Duration::from_millis(500));
            r.wait_histogram()
        });
        assert_eq!(found.unwrap().unwrap().time, Time(n));
    }
}

/// Shape layers: an opaque card.
struct Cards;

impl bae_render::source::SourceProvider for Cards {
    fn id(&self) -> &str {
        bae_render::anim::SHAPE_PROVIDER
    }

    fn source(
        &self,
        content: &bae_render::CustomContent,
    ) -> Result<Arc<dyn bae_render::LayerSource>, RenderError> {
        let size = content.size.unwrap();
        Ok(Arc::new(bae_render::bars::ColorBars::new(size, None)))
    }
}

impl Setup {
    /// [`Self::layer`] as a shape, whose effects run on its picture in the comp.
    fn shape(&self, i: usize, grey: f64) -> RenderLayer {
        let mut l = self.layer(i, grey, "test.tint");
        l.content = LayerContent::Custom(bae_render::CustomContent {
            provider: bae_render::anim::SHAPE_PROVIDER.into(),
            prim: l.path.clone(),
            size: Some([24, 24]),
            hash: 7,
            data: Arc::new(()),
        });
        l
    }
}

/// The effects of a shape or text layer start from its picture in the comp.
/// Its opacity, a later effect, or another layer does not change that one:
/// the effects are not drawn again.
#[test]
fn a_shapes_effects_are_kept_while_their_input_is_the_same() {
    use bae_render::light::{Light, LightKind};
    let Some(s) = Setup::new("/comps/shape") else {
        return;
    };
    let mut r = s.renderer(0, true);
    // Its own: a new source clears the cache the other tests share.
    r.set_layer_cache(Some(bae_render::LayerCache::private(64 << 20)));
    r.providers_mut().register(Arc::new(Cards));
    let reference = |comp: &RenderComp| {
        let before = s.renders();
        let mut r = s.renderer(0, false);
        r.providers_mut().register(Arc::new(Cards));
        let data = pixels(&mut r, comp).0;
        s.renders.fetch_sub(s.renders() - before, Ordering::Relaxed);
        data
    };
    let mut comp = s.comp(vec![s.shape(0, 0.2), s.layer(3, 0.6, "test.tint")]);
    let mut second = comp.layers[0].effects[0].clone();
    second.path = p(&format!("{}/layers/l0/effects/second", s.comp));
    comp.layers[0].effects.push(second);
    let mut light = Light {
        kind: LightKind::Point,
        world: glam::DMat4::from_translation(glam::DVec3::new(20.0, 10.0, -80.0)),
        point_of_interest: glam::DVec3::ZERO,
        color: [1.0; 3],
        intensity: 100.0,
        cone_angle: 90.0,
        cone_feather: 50.0,
        falloff: bae_render::light::Falloff::None,
        radius: 500.0,
        falloff_distance: 500.0,
        casts_shadows: false,
        shadow_darkness: 100.0,
        shadow_diffusion: 0.0,
        scope_below: None,
        environment: None,
    };
    for three_d in [false, true] {
        if three_d {
            comp.layers[0].matrix_3d = Some(
                glam::DMat4::from_translation(glam::DVec3::new(10.0, 4.0, 3.0))
                    * glam::DMat4::from_rotation_y(0.3),
            );
            comp.lights = vec![light];
        }
        assert_eq!(pixels(&mut r, &comp).0, reference(&comp));
        let drawn = s.renders();
        comp.layers[0].opacity -= 0.2;
        assert_eq!(pixels(&mut r, &comp).0, reference(&comp));
        assert_eq!(s.renders(), drawn, "its opacity (3D: {three_d})");
        comp.layers[1].transform.translation.y += 1.0;
        assert_eq!(pixels(&mut r, &comp).0, reference(&comp));
        assert_eq!(s.renders(), drawn, "another layer (3D: {three_d})");
        let last = &mut comp.layers[0].effects[1].params[0].1;
        *last = Value::Float(if three_d { 0.7 } else { 0.8 });
        assert_eq!(pixels(&mut r, &comp).0, reference(&comp));
        assert_eq!(s.renders(), drawn + 1, "its last effect (3D: {three_d})");
        comp.layers[0].transform.translation.x += 1.0;
        if let Some(m) = &mut comp.layers[0].matrix_3d {
            m.w_axis.x += 1.0;
        }
        assert_eq!(pixels(&mut r, &comp).0, reference(&comp));
        assert_eq!(s.renders(), drawn + 3, "the shape (3D: {three_d})");
    }
    // The light: it lights the picture the effects start from.
    let drawn = s.renders();
    light.intensity = 40.0;
    comp.lights = vec![light];
    assert_eq!(pixels(&mut r, &comp).0, reference(&comp));
    assert_eq!(s.renders(), drawn + 2, "the light");
}

/// Layer styles on a still layer are drawn once, not at every time.
#[test]
fn still_layer_styles_are_drawn_once() {
    let Some(s) = Setup::new("/comps/styles") else {
        return;
    };
    let mut r = s.renderer(0, true);
    let mut styled = s.layer(1, 0.4, "test.tint");
    styled.layer_styles = styled.effects.pop();
    let mut comp = s.comp(vec![styled, s.layer(0, 0.6, "test.tint")]);
    assert_eq!(pixels(&mut r, &comp).0, reference(&s, &comp));
    assert_eq!(s.renders(), 2);
    comp.time = Time::from_seconds(1.0);
    comp.layers[1].opacity = 0.75;
    assert_eq!(pixels(&mut r, &comp).0, reference(&s, &comp));
    assert_eq!(s.renders(), 2);
    // What is under them is part of their picture.
    comp.layers[1].transform.translation.y += 2.0;
    assert_eq!(pixels(&mut r, &comp).0, reference(&s, &comp));
    assert_eq!(s.renders(), 3);
}
