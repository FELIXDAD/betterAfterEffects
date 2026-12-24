//! An effect that could not render a frame says so ([`effect_failed`]):
//! the rendered frame lists it, and only that frame.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use bae_gpu::wgpu;
use bae_model::{EffectDef, PrimPath, Value};
use bae_render::effect::{
    LayerDetail, effect_failed, effect_short, pictures_used, without_pipeline,
};
use bae_render::export::{ExportFormat, ExportJob, ExportSettings, export_frames};
use bae_render::fixture::SceneBuilder;
use bae_render::{
    AnimEvaluator, Effect, EffectParams, EncodeContext, GpuImage, IRect, LayerContent, RenderComp,
    RenderEffect, RenderError, RenderLayer, RenderRequest, Renderer, RendererConfig,
};

/// Hands its input on, noting a failure while `fail` is set (as an AE
/// plug-in whose runner failed).
struct Flaky {
    def: EffectDef,
    fail: Arc<AtomicBool>,
}

impl Effect for Flaky {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn varies_with_time(&self, _params: &EffectParams<'_>) -> bool {
        true
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if self.def.match_name == "test.asks" {
            ctx.allocate(roi, 1.0)?;
            return Ok(input.clone());
        }
        // A picture of a few pixels: there is room for many.
        assert!((1000..usize::MAX).contains(&params.pictures));
        let fail = self.fail.load(Ordering::Relaxed);
        if fail && self.def.match_name == "test.no-pipeline" {
            return Err(RenderError::Pipeline("out of memory".into()));
        }
        if fail && self.def.match_name == "test.no-profile" {
            return Err(RenderError::Other("no such profile".into()));
        }
        if fail && self.def.match_name == "test.no-room" {
            return ctx.allocate(IRect::from_size(1 << 20, 8), 1.0);
        }
        if fail {
            effect_failed("Flaky", "SMART_RENDER failed (515)");
        }
        effect_short(params, "Flaky", if fail { 3 } else { 8 }, 8);
        Ok(input.clone())
    }
}

fn flaky(fail: Arc<AtomicBool>) -> Arc<Flaky> {
    let def = EffectDef {
        match_name: "test.flaky".into(),
        name: "Flaky".into(),
        category: String::new(),
        plugin: None,
        params: Vec::new(),
        thread_safe: true,
        gpu: true,
    };
    Arc::new(Flaky { def, fail })
}

#[test]
fn a_frame_lists_the_effects_left_out_of_it() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let fail = Arc::new(AtomicBool::new(true));
    let mut r = Renderer::with_config(
        gpu,
        RendererConfig {
            frame_cache_bytes: 0,
            layer_cache: false,
            ..RendererConfig::default()
        },
    );
    r.effects_mut().register(flaky(fail.clone()));
    let comp = |t: i64| {
        let mut l = RenderLayer::new(
            PrimPath::new("/comps/failures/layers/l").unwrap(),
            LayerContent::Solid {
                color: [1.0, 0.0, 0.0, 1.0],
                width: 16,
                height: 16,
            },
        );
        l.effects = vec![RenderEffect {
            path: PrimPath::new("/comps/failures/layers/l/effects/flaky").unwrap(),
            effect: "test.flaky".into(),
            enabled: true,
            params: Vec::new(),
        }];
        let mut c = RenderComp::new(PrimPath::new("/comps/failures").unwrap(), 16, 16);
        c.layers = vec![l];
        c.time = bae_model::Time::from_flicks(t);
        c
    };
    let frame = r.render_frame(&comp(0), &RenderRequest::default()).unwrap();
    assert_eq!(frame.effect_failures.len(), 1);
    assert_eq!(frame.effect_failures[0].effect, "Flaky");
    assert_eq!(
        frame.effect_failures[0].message,
        "SMART_RENDER failed (515)"
    );
    let short = &frame.effect_shortages[..];
    assert_eq!(short.len(), 1);
    assert_eq!((short[0].used, short[0].asked), (3, 8));
    assert_eq!(pictures_used(&short[0].path), Some(3));
    let path = short[0].path.clone();
    let warning = bae_render::ShortEffect {
        shortage: short[0].clone(),
        frames: vec![0, 1, 4],
    };
    assert_eq!(
        warning.warning(),
        "effect “Flaky” used 3 of the 8 pictures its settings ask for on frames 0–1, 4: GPU \
         memory has no room for more"
    );
    // The next frame renders: nothing carried over.
    fail.store(false, Ordering::Relaxed);
    let frame = r.render_frame(&comp(1), &RenderRequest::default()).unwrap();
    assert!(frame.effect_failures.is_empty());
    assert!(frame.effect_shortages.is_empty());
    assert_eq!(pictures_used(&path), None);
}

/// A driver that makes no pipeline of an effect's shader takes the effect away, not
/// the picture.
#[test]
fn an_effect_without_a_pipeline_leaves_the_layer() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut r = Renderer::new(gpu.clone());
    let fail = Arc::new(AtomicBool::new(true));
    let mut effect = flaky(fail.clone());
    Arc::get_mut(&mut effect).unwrap().def.match_name = "test.no-pipeline".into();
    r.effects_mut().register(effect);
    let mut layer = RenderLayer::new(
        PrimPath::new("/comps/no-pipeline/layers/l").unwrap(),
        LayerContent::Solid {
            color: [1.0, 0.0, 0.0, 1.0],
            width: 16,
            height: 16,
        },
    );
    layer.effects = vec![RenderEffect {
        path: PrimPath::new("/comps/no-pipeline/layers/l/effects/x").unwrap(),
        effect: "test.no-pipeline".into(),
        enabled: true,
        params: Vec::new(),
    }];
    let mut comp = RenderComp::new(PrimPath::new("/comps/no-pipeline").unwrap(), 16, 16);
    comp.layers = vec![layer];
    let frame = r.render_frame(&comp, &RenderRequest::default()).unwrap();
    assert_eq!(frame.effect_failures.len(), 1);
    assert_eq!(frame.effect_failures[0].effect, "Flaky");
    assert_eq!(frame.effect_failures[0].message, "out of memory");
    assert!(without_pipeline(&comp.layers[0].effects[0].path));
    let raw = bae_gpu::transfer::read_texture(&gpu, &frame.image.texture).unwrap();
    let red = half::f16::from_le_bytes(raw.pixel(8, 8)[..2].try_into().unwrap());
    assert_eq!(red.to_f32(), 1.0);
    // With other settings the driver takes it: the note is gone.
    fail.store(false, Ordering::Relaxed);
    comp.time = bae_model::Time::from_flicks(1);
    let frame = r.render_frame(&comp, &RenderRequest::default()).unwrap();
    assert!(frame.effect_failures.is_empty());
    assert!(!without_pipeline(&comp.layers[0].effects[0].path));
}

/// An effect whose settings it cannot draw is left out, and said: the export goes on.
#[test]
fn an_effect_that_cannot_be_drawn_does_not_end_the_export() {
    left_out("no-profile", "no such profile");
}

/// So is one that needs a picture larger than there is room for.
#[test]
fn an_effect_without_room_does_not_end_the_export() {
    left_out("no-room", "image of 1048576×8 exceeds");
}

/// What there is room for limits only what effects ask for: comps, their layers and the
/// comps in them are drawn as large as they are.
#[test]
fn only_an_effect_is_left_out_for_want_of_room() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut r = Renderer::new(gpu.clone());
    let mut effect = flaky(Arc::new(AtomicBool::new(false)));
    Arc::get_mut(&mut effect).unwrap().def.match_name = "test.asks".into();
    r.effects_mut().register(effect);
    let path = |p: &str| PrimPath::new(p).unwrap();
    let solid = |p: &str| {
        let content = LayerContent::Solid {
            color: [1.0, 0.0, 0.0, 1.0],
            width: 640,
            height: 640,
        };
        RenderLayer::new(path(p), content)
    };
    let mut inner = RenderComp::new(path("/comps/inner"), 640, 640);
    inner.layers = vec![solid("/comps/inner/layers/l")];
    let content = LayerContent::Comp(Arc::new(inner));
    let mut layer = RenderLayer::new(path("/comps/outer/layers/l"), content);
    layer.effects = vec![RenderEffect {
        path: path("/comps/outer/layers/l/effects/x"),
        effect: "test.asks".into(),
        enabled: true,
        params: Vec::new(),
    }];
    let mut comp = RenderComp::new(path("/comps/outer"), 640, 640);
    comp.layers = vec![layer];
    for (room, left_out) in [(8 * 640 * 640, 0), (8 * 640 * 640 - 1, 1), (1, 1)] {
        r.set_effect_room(room);
        comp.time = bae_model::Time::from_flicks(room as i64);
        let frame = r.render_frame(&comp, &RenderRequest::default()).unwrap();
        assert_eq!(frame.effect_failures.len(), left_out, "room for {room}");
        let raw = bae_gpu::transfer::read_texture(&gpu, &frame.image.texture).unwrap();
        for at in [8, 632] {
            let red = half::f16::from_le_bytes(raw.pixel(at, at)[..2].try_into().unwrap());
            assert_eq!(red.to_f32(), 1.0, "room for {room}");
        }
    }
}

/// The effect `test.<name>` fails with `message` and leaves the layer as it was.
fn left_out(name: &str, message: &str) {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut r = Renderer::new(gpu.clone());
    let mut effect = flaky(Arc::new(AtomicBool::new(true)));
    Arc::get_mut(&mut effect).unwrap().def.match_name = format!("test.{name}");
    r.effects_mut().register(effect);
    let mut layer = RenderLayer::new(
        PrimPath::new(&format!("/comps/{name}/layers/l")).unwrap(),
        LayerContent::Solid {
            color: [1.0, 0.0, 0.0, 1.0],
            width: 16,
            height: 16,
        },
    );
    layer.effects = vec![RenderEffect {
        path: PrimPath::new(&format!("/comps/{name}/layers/l/effects/x")).unwrap(),
        effect: format!("test.{name}"),
        enabled: true,
        params: Vec::new(),
    }];
    let mut comp = RenderComp::new(PrimPath::new(&format!("/comps/{name}")).unwrap(), 16, 16);
    comp.layers = vec![layer];
    let frame = r.render_frame(&comp, &RenderRequest::default()).unwrap();
    assert_eq!(frame.effect_failures.len(), 1);
    let why = &frame.effect_failures[0].message;
    assert!(why.starts_with(message), "{why}");
    let raw = bae_gpu::transfer::read_texture(&gpu, &frame.image.texture).unwrap();
    let red = half::f16::from_le_bytes(raw.pixel(8, 8)[..2].try_into().unwrap());
    assert_eq!(red.to_f32(), 1.0);
}

/// An export lists an effect that made do with fewer pictures once, with the
/// frames it did so on.
#[test]
fn an_export_lists_the_effects_short_of_pictures() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let rate = bae_model::FrameRate::FPS_30;
    let mut scene = SceneBuilder::new();
    let end = rate.frame_to_time(3);
    let comp = scene.comp("short", 16, 16, rate, end).unwrap();
    let layer = scene
        .solid_layer(&comp, "l", [1.0, 0.0, 0.0, 1.0], [16, 16], [0.0, 0.0])
        .unwrap();
    let effects = format!("{layer}/effects");
    scene.prim(&effects, "Folder").unwrap();
    let fx = scene.prim(&format!("{effects}/flaky"), "Effect").unwrap();
    let name = Value::String("test.flaky".into());
    scene.set(&fx, "match_name", name).unwrap();
    scene.set(&fx, "enabled", Value::Bool(true)).unwrap();

    let mut r = Renderer::new(gpu);
    r.effects_mut()
        .register(flaky(Arc::new(AtomicBool::new(true))));
    let dir = tempfile::tempdir().unwrap();
    let times: Vec<_> = (0..3).map(|f| (Some(f), rate.frame_to_time(f))).collect();
    let report = export_frames(
        &mut r,
        &mut AnimEvaluator::new(None),
        &ExportJob {
            stage: scene.stage(),
            comp: &comp,
            times: &times,
            rate,
            request: &RenderRequest::default(),
            settings: &ExportSettings::new(ExportFormat::Png, dir.path().join("f_####.png")),
            encoders: None,
            preview: None,
        },
        None,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.short_effects.len(), 1);
    let short = &report.short_effects[0];
    assert_eq!((&short.shortage.path, &short.frames), (&fx, &vec![0, 1, 2]));
    assert!(report.warnings.contains(&short.warning()));
}

/// Works on a frame for as long as somebody waits for it.
struct Endless {
    def: EffectDef,
    works: Arc<AtomicBool>,
}

impl Effect for Endless {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn varies_with_time(&self, _params: &EffectParams<'_>) -> bool {
        true
    }

    fn render(
        &self,
        _ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        _roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if params.time < bae_model::FrameRate::FPS_30.frame_to_time(2) {
            return Ok(input.clone());
        }
        self.works.store(true, Ordering::Relaxed);
        let wanted = bae_render::effect::frame_wanted().expect("an export that can be stopped");
        let started = std::time::Instant::now();
        while wanted() {
            assert!(started.elapsed().as_secs() < 60, "nobody stopped it");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        Err(bae_render::warming_up("it was given up"))
    }
}

/// Stopping an export stops the effect that works on a frame, too. That frame is not written;
/// those before it are.
#[test]
fn a_stopped_export_does_not_wait_for_its_frame() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let rate = bae_model::FrameRate::FPS_30;
    let mut scene = SceneBuilder::new();
    let end = rate.frame_to_time(5);
    let comp = scene.comp("long", 16, 16, rate, end).unwrap();
    let layer = scene
        .solid_layer(&comp, "l", [1.0, 0.0, 0.0, 1.0], [16, 16], [0.0, 0.0])
        .unwrap();
    let effects = format!("{layer}/effects");
    scene.prim(&effects, "Folder").unwrap();
    let fx = scene.prim(&format!("{effects}/endless"), "Effect").unwrap();
    let name = Value::String("test.endless".into());
    scene.set(&fx, "match_name", name).unwrap();
    scene.set(&fx, "enabled", Value::Bool(true)).unwrap();

    let mut r = Renderer::new(gpu);
    let works = Arc::new(AtomicBool::new(false));
    r.effects_mut().register(Arc::new(Endless {
        def: EffectDef {
            match_name: "test.endless".into(),
            name: "Endless".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: true,
            gpu: true,
        },
        works: works.clone(),
    }));
    let cancel = Arc::new(AtomicBool::new(false));
    let stops = std::thread::spawn({
        let cancel = cancel.clone();
        move || {
            while !works.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            cancel.store(true, Ordering::Relaxed);
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let times: Vec<_> = (0..5).map(|f| (Some(f), rate.frame_to_time(f))).collect();
    let report = export_frames(
        &mut r,
        &mut AnimEvaluator::new(None),
        &ExportJob {
            stage: scene.stage(),
            comp: &comp,
            times: &times,
            rate,
            request: &RenderRequest::default(),
            settings: &ExportSettings::new(ExportFormat::Png, dir.path().join("f_####.png")),
            encoders: None,
            preview: None,
        },
        Some(&cancel),
        &mut |_| {},
    )
    .unwrap();
    stops.join().unwrap();
    assert!(report.stopped);
    assert_eq!(report.frames.len(), 2);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
}

/// The export's warning for an effect left out of frames names it, the
/// frames (runs as ranges) and why.
#[test]
fn a_failed_effect_warning_names_the_frames() {
    let f = |frames: Vec<i64>| bae_render::FailedEffect {
        effect: "Swarm Builder".into(),
        message: "SMART_RENDER failed (515)".into(),
        frames,
    };
    assert_eq!(
        f(vec![0, 1, 2, 15]).warning(),
        "effect “Swarm Builder” could not render frames 0–2, 15 and was left out of them: \
         SMART_RENDER failed (515)"
    );
    assert_eq!(
        f(vec![7]).warning(),
        "effect “Swarm Builder” could not render frame 7 and was left out of them: \
         SMART_RENDER failed (515)"
    );
}

/// Needs several turns for a frame ([`RenderError::Unfinished`]).
struct Slow {
    def: EffectDef,
    left: Arc<AtomicUsize>,
}

impl Effect for Slow {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn varies_with_time(&self, _params: &EffectParams<'_>) -> bool {
        true
    }

    fn render(
        &self,
        _ctx: &mut EncodeContext<'_>,
        _params: &EffectParams<'_>,
        input: &GpuImage,
        _roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let more = |n: usize| n.checked_sub(1);
        match self
            .left
            .try_update(Ordering::Relaxed, Ordering::Relaxed, more)
        {
            Ok(_) => Err(RenderError::Unfinished("more to do".into())),
            Err(_) => Ok(input.clone()),
        }
    }
}

struct Same(RenderComp);
impl bae_render::graph::CompFrames for Same {
    fn comp_at(
        &mut self,
        _comp: &PrimPath,
        time: bae_model::Time,
    ) -> Result<Option<RenderComp>, RenderError> {
        let mut comp = self.0.clone();
        comp.time = time;
        Ok(Some(comp))
    }
}

/// An effect that goes on in the next turn: a worker's frame waits for all of
/// it, the user interface gets its thread back after each turn.
#[test]
fn an_unfinished_effect_holds_up_workers_only() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let left = Arc::new(AtomicUsize::new(3));
    let mut r = Renderer::with_config(gpu, RendererConfig::default());
    r.effects_mut().register(Arc::new(Slow {
        def: EffectDef {
            match_name: "test.slow".into(),
            name: "Slow".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: true,
            gpu: true,
        },
        left: left.clone(),
    }));
    let layer = PrimPath::new("/comps/slow/layers/l").unwrap();
    let mut l = RenderLayer::new(
        layer.clone(),
        LayerContent::Solid {
            color: [1.0, 0.0, 0.0, 1.0],
            width: 16,
            height: 16,
        },
    );
    l.effects = vec![RenderEffect {
        path: PrimPath::new("/comps/slow/layers/l/effects/slow").unwrap(),
        effect: "test.slow".into(),
        enabled: true,
        params: Vec::new(),
    }];
    let mut comp = RenderComp::new(PrimPath::new("/comps/slow").unwrap(), 16, 16);
    comp.layers = vec![l];
    let mut render = |t: i64| {
        comp.time = bae_model::Time::from_flicks(t);
        r.render_frame_with(
            &comp,
            &RenderRequest::default(),
            Some(&mut Same(comp.clone())),
        )
        .unwrap()
    };
    assert!(!render(0).incomplete);
    assert_eq!(left.load(Ordering::Relaxed), 0);
    left.store(3, Ordering::Relaxed);
    bae_render::set_interactive_thread(true);
    for turn in 1..=3 {
        assert!(render(1).incomplete, "turn {turn}");
        assert_eq!(left.load(Ordering::Relaxed), 3 - turn);
    }
    assert!(!render(1).incomplete);
    bae_render::set_interactive_thread(false);
}

/// Finds out while it renders its first frame that it needs to know more of the
/// layers, as an AE plug-in that asks AEGP about them; blue once it does.
struct Curious {
    def: EffectDef,
    knows: AtomicBool,
}

impl Effect for Curious {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn uses_comp_layers(&self) -> bool {
        true
    }

    fn layer_detail(&self) -> LayerDetail {
        match self.knows.load(Ordering::Relaxed) {
            true => LayerDetail::Facts,
            false => LayerDetail::Placement,
        }
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        _roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if params.comp_layers.iter().any(|l| l.facts.is_none()) {
            self.knows.store(true, Ordering::Relaxed);
            return Err(RenderError::Unfinished("asks about the layers".into()));
        }
        let out = ctx.allocate(input.rect, input.pixel_scale)?;
        ctx.encoder()
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test.curious"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLUE),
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

/// The frame of an export in which an effect asks for more is written with the
/// effect, like the ones after it: rendered again, not left without.
#[test]
fn an_export_renders_a_frame_again_for_what_an_effect_asks() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let rate = bae_model::FrameRate::FPS_30;
    let mut scene = SceneBuilder::new();
    let end = rate.frame_to_time(3);
    let comp = scene.comp("curious", 16, 16, rate, end).unwrap();
    let layer = scene
        .solid_layer(&comp, "l", [1.0, 0.0, 0.0, 1.0], [16, 16], [0.0, 0.0])
        .unwrap();
    let effects = format!("{layer}/effects");
    scene.prim(&effects, "Folder").unwrap();
    let fx = scene.prim(&format!("{effects}/curious"), "Effect").unwrap();
    let name = Value::String("test.curious".into());
    scene.set(&fx, "match_name", name).unwrap();
    scene.set(&fx, "enabled", Value::Bool(true)).unwrap();

    let mut r = Renderer::new(gpu);
    r.effects_mut().register(Arc::new(Curious {
        def: EffectDef {
            match_name: "test.curious".into(),
            name: "Curious".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: true,
            gpu: true,
        },
        knows: AtomicBool::new(false),
    }));
    let dir = tempfile::tempdir().unwrap();
    let times: Vec<_> = (0..3).map(|f| (Some(f), rate.frame_to_time(f))).collect();
    let report = export_frames(
        &mut r,
        &mut AnimEvaluator::new(None),
        &ExportJob {
            stage: scene.stage(),
            comp: &comp,
            times: &times,
            rate,
            request: &RenderRequest::default(),
            settings: &ExportSettings::new(ExportFormat::Png, dir.path().join("f_####.png")),
            encoders: None,
            preview: None,
        },
        None,
        &mut |_| {},
    )
    .unwrap();
    assert!(report.failed_effects.is_empty());
    for frame in 0..3 {
        let file = std::fs::File::open(dir.path().join(format!("f_{frame:04}.png"))).unwrap();
        let mut png = png::Decoder::new(std::io::BufReader::new(file))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; png.output_buffer_size().unwrap()];
        png.next_frame(&mut pixels).unwrap();
        assert_eq!(pixels[..3], [0, 0, 255], "frame {frame}");
    }
}
