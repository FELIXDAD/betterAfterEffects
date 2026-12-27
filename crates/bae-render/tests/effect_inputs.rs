//! Effects reading other layers, their own masks and other frames
//! (`Effect::layer_dependencies` / `mask_dependencies`, `CompFrames`): stages
//! Source / Masks / Effects & Masks, circular references, mask coverage, and
//! another comp time.

use std::sync::Arc;

use bae_gpu::{GpuContext, wgpu};
use bae_model::{EffectDef, PrimPath, Time, Value};
use bae_render::effect::{AtTime, LayerDependency, LayerDetail, LayerStage, MaskSelect};
use bae_render::fixture::rect_path;
use bae_render::graph::CompFrames;
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, ImageAlpha, LayerContent, MaskMode,
    OutputAlpha, RenderComp, RenderEffect, RenderError, RenderLayer, RenderMask, RenderRequest,
    Renderer, TrackMatte, TrackMatteMode,
};

fn gpu() -> Option<Arc<GpuContext>> {
    bae_gpu::testing::shared_context()
}

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

fn def(match_name: &str) -> EffectDef {
    EffectDef {
        match_name: match_name.into(),
        name: match_name.into(),
        category: String::new(),
        plugin: None,
        params: Vec::new(),
        thread_safe: true,
        gpu: true,
    }
}

/// Test effect: outputs the image it asked for. Param 1: layer, 2: stage
/// (0 source, 1 masks, 2 effects & masks), 3: time offset in seconds, 4: read
/// all of its own masks instead.
struct Read(EffectDef);

fn dependency(params: &EffectParams<'_>) -> Option<LayerDependency> {
    let Some(Value::PrimRef(layer)) = params.value(1) else {
        return None;
    };
    let stage = match params.popup(2) {
        Some(1) => LayerStage::Masks,
        Some(2) => LayerStage::EffectsAndMasks,
        _ => LayerStage::Source,
    };
    let offset = params.float(3).unwrap_or(0.0);
    Some(LayerDependency {
        layer: layer.clone(),
        time: params.comp_time + Time::from_seconds(offset),
        stage,
    })
}

impl Effect for Read {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn layer_dependencies(&self, params: &EffectParams<'_>) -> Vec<LayerDependency> {
        dependency(params).into_iter().collect()
    }

    fn mask_dependencies(&self, params: &EffectParams<'_>) -> Vec<MaskSelect> {
        if params.bool(4) == Some(true) {
            vec![MaskSelect::All]
        } else {
            Vec::new()
        }
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        _output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let got = if params.bool(4) == Some(true) {
            ctx.effect_mask(&MaskSelect::All)
        } else {
            dependency(params).and_then(|d| ctx.effect_layer(&d))
        };
        Ok(got.unwrap_or(input).clone())
    }
}

/// Full-surface effect that draws white once its pipeline is ready.
struct White(EffectDef);

impl Effect for White {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn full_surface(&self) -> bool {
        true
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        _params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if bae_render::is_interactive_thread() {
            return Err(bae_render::warming_up("test.white"));
        }
        let s = input.pixel_scale;
        let px = |v: i32| (f64::from(v) * s).round() as i32;
        let out = ctx.allocate(
            IRect::new(px(roi.x0), px(roi.y0), px(roi.x1), px(roi.y1)),
            s,
        )?;
        ctx.encoder()
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test.white"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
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

/// Notes whether what it reads is still to change.
struct Careful(EffectDef, Arc<std::sync::Mutex<Vec<bool>>>);

impl Effect for Careful {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn layer_dependencies(&self, params: &EffectParams<'_>) -> Vec<LayerDependency> {
        dependency(params).into_iter().collect()
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        _params: &EffectParams<'_>,
        input: &GpuImage,
        _output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.1.lock().unwrap().push(ctx.late());
        Ok(input.clone())
    }
}

fn renderer(gpu: Arc<GpuContext>) -> Renderer {
    let mut r = Renderer::new(gpu);
    r.effects_mut().register(Arc::new(Read(def("test.read"))));
    r.effects_mut().register(Arc::new(White(def("test.white"))));
    r
}

fn solid(name: &str, color: [f32; 4]) -> RenderLayer {
    RenderLayer::new(
        p(&format!("/comps/main/layers/{name}")),
        LayerContent::Solid {
            color,
            width: 64,
            height: 32,
        },
    )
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

/// A mask over the left half of a layer.
fn left_half(layer: &str) -> RenderMask {
    RenderMask {
        path: p(&format!("/comps/main/layers/{layer}/masks/m")),
        shape: rect_path(0.0, 0.0, 32.0, 32.0),
        mode: MaskMode::Add,
        inverted: false,
        opacity: 1.0,
        feather: [0.0, 0.0],
        expansion: 0.0,
        linear_falloff: false,
        motion: Vec::new(),
    }
}

fn read(layer: &str, stage: i64, offset: f64, masks: bool) -> RenderEffect {
    RenderEffect {
        path: p("/comps/main/layers/b/effects/read"),
        effect: "test.read".into(),
        enabled: true,
        params: vec![
            (1, Value::PrimRef(p(&format!("/comps/main/layers/{layer}")))),
            (2, Value::Int(stage)),
            (3, Value::Float(offset)),
            (4, Value::Bool(masks)),
        ],
    }
}

/// `a`: a hidden red solid with a mask over its left half; `b`: a visible
/// solid whose effect shows what it read.
fn scene(a_color: [f32; 4], b_effect: RenderEffect) -> RenderComp {
    let mut comp = RenderComp::new(p("/comps/main"), 64, 32);
    let mut a = solid("a", a_color);
    a.visible = false;
    a.masks = vec![left_half("a")];
    let mut b = solid("b", [0.0, 0.0, 1.0, 1.0]);
    b.effects = vec![b_effect];
    comp.layers = vec![b, a];
    comp
}

fn pixel(r: &mut Renderer, comp: &RenderComp, frames: Option<&mut dyn CompFrames>) -> [[u8; 4]; 2] {
    let frame = r
        .render_frame_with(comp, &RenderRequest::default(), frames)
        .unwrap();
    let img = r.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
    let at = |x: u32| {
        let i = ((16 * img.width + x) * 4) as usize;
        [
            img.data[i],
            img.data[i + 1],
            img.data[i + 2],
            img.data[i + 3],
        ]
    };
    // Left half (inside a's mask) and right half (outside).
    [at(16), at(48)]
}

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];

#[test]
fn tiles_retry_a_full_surface_effect_after_warm_up() {
    let Some(gpu) = gpu() else { return };
    let mut renderer = renderer(gpu);
    let comp = scene(
        RED,
        RenderEffect {
            path: p("/comps/main/layers/b/effects/white"),
            effect: "test.white".into(),
            enabled: true,
            params: Vec::new(),
        },
    );
    let tile = RenderRequest {
        roi: Some(IRect::new(0, 0, 32, 32)),
        ..RenderRequest::default()
    };
    bae_render::set_interactive_thread(true);
    let first = renderer.render_frame(&comp, &tile);
    bae_render::set_interactive_thread(false);
    assert!(first.unwrap().incomplete);
    assert_eq!(renderer.frame_cache().stats().entries, 0);
    let ready = renderer.render_frame(&comp, &tile).unwrap();
    assert!(!ready.incomplete);
    let image = renderer.read_rgba8(&ready, OutputAlpha::Straight).unwrap();
    assert_eq!(&image.data[..4], &[255; 4]);
}

/// [`White`] counting its renders.
struct Counted(White, Arc<std::sync::atomic::AtomicUsize>);

impl Effect for Counted {
    fn def(&self) -> &EffectDef {
        self.0.def()
    }

    fn full_surface(&self) -> bool {
        true
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.0.render(ctx, params, input, roi)
    }
}

/// An effect that draws all of its surface is rendered once for all tiles.
#[test]
fn a_whole_surface_is_shared_by_the_tiles() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(gpu);
    let renders = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    r.effects_mut().register(Arc::new(Counted(
        White(def("test.counted")),
        renders.clone(),
    )));
    let effect = |layer: &str, id: &str| RenderEffect {
        path: p(&format!("/comps/main/layers/{layer}/effects/fx")),
        effect: id.into(),
        enabled: true,
        params: Vec::new(),
    };
    let mut comp = RenderComp::new(p("/comps/main"), 64, 32);
    let mut a = solid("a", RED);
    a.effects = vec![effect("a", "test.counted")];
    comp.layers = vec![a];
    for tile in [IRect::new(0, 0, 32, 32), IRect::new(32, 0, 64, 32)] {
        let request = RenderRequest {
            roi: Some(tile),
            ..RenderRequest::default()
        };
        r.render_frame(&comp, &request).unwrap();
    }
    assert_eq!(renders.load(std::sync::atomic::Ordering::Relaxed), 1);
}

/// Text and shapes are read where they are in the comp, at every stage, before their
/// time and hidden or not (AE 26.2.1); a solid is read as it is.
#[test]
fn a_shape_is_read_where_it_is_in_the_comp() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(gpu);
    r.providers_mut().register(Arc::new(Cards));
    let mut comp = scene(RED, read("a", 0, 0.0, false));
    // 24 by 24 pixels, from 36 on: over the right point only.
    let a = &mut comp.layers[1];
    a.content = LayerContent::Custom(bae_render::CustomContent {
        provider: bae_render::anim::SHAPE_PROVIDER.into(),
        prim: a.path.clone(),
        size: Some([24, 24]),
        hash: 7,
        data: Arc::new(()),
    });
    a.transform = glam::DAffine2::from_translation(glam::DVec2::new(36.0, 4.0));
    a.active = false;
    let alpha = |r: &mut Renderer, comp: &RenderComp| pixel(r, comp, None).map(|p| p[3]);
    // Its source: the mask (over its left 32 pixels, inverted: over all of it) is not on.
    comp.layers[1].masks[0].inverted = true;
    assert_eq!(alpha(&mut r, &comp), [0, 255]);
    comp.layers[0].effects = vec![read("a", 1, 0.0, false)];
    assert_eq!(alpha(&mut r, &comp), [0, 0]);
    comp.layers[1].masks[0].inverted = false;
    assert_eq!(alpha(&mut r, &comp), [0, 255]);
    comp.layers[0].effects = vec![read("a", 2, 0.0, false)];
    assert_eq!(alpha(&mut r, &comp), [0, 255]);
}

#[test]
fn stages_follow_ae_layer_popup() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(gpu);
    // Source: the whole red solid, its mask ignored; its own visibility too.
    let [l, rt] = pixel(&mut r, &scene(RED, read("a", 0, 0.0, false)), None);
    assert_eq!((l, rt), ([255, 0, 0, 255], [255, 0, 0, 255]));
    // Masks: only the left half.
    let [l, rt] = pixel(&mut r, &scene(RED, read("a", 1, 0.0, false)), None);
    assert_eq!(l, [255, 0, 0, 255]);
    assert_eq!(rt[3], 0, "{rt:?}");
    // Effects & Masks: a's effect runs after its mask, so a generator that
    // ignores its input fills the whole layer (as in AE).
    let mut comp = scene(RED, read("a", 2, 0.0, false));
    comp.layers[1].effects = vec![RenderEffect {
        path: p("/comps/main/layers/a/effects/white"),
        effect: "test.white".into(),
        enabled: true,
        params: Vec::new(),
    }];
    let [l, rt] = pixel(&mut r, &comp, None);
    assert_eq!((l, rt), ([255; 4], [255; 4]));
}

#[test]
fn circular_references_fall_back_to_masks() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(gpu);
    // b reads a (effects & masks), a reads b (effects & masks).
    let mut comp = scene(RED, read("a", 2, 0.0, false));
    let mut back = read("b", 2, 0.0, false);
    back.path = p("/comps/main/layers/a/effects/read");
    comp.layers[1].effects = vec![back];
    let frame = r.render_frame(&comp, &RenderRequest::default()).unwrap();
    assert!(
        frame.warnings.iter().any(|w| w.contains("circular")),
        "{:?}",
        frame.warnings
    );
    // A layer reading itself with its effects also stops at its masks.
    let mut comp = scene(RED, read("b", 2, 0.0, false));
    comp.layers[0].masks = vec![left_half("b")];
    let frame = r.render_frame(&comp, &RenderRequest::default()).unwrap();
    assert!(frame.warnings.iter().any(|w| w.contains("circular")));
}

#[test]
fn mask_coverage_reaches_the_effect() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(gpu);
    let mut comp = scene(RED, read("a", 0, 0.0, true));
    // b's own mask: the effect reads its coverage (white where covered).
    comp.layers[0].masks = vec![RenderMask {
        inverted: true,
        ..left_half("b")
    }];
    let [l, rt] = pixel(&mut r, &comp, None);
    assert_eq!(l[3], 0, "{l:?}");
    assert_eq!(rt, [255, 255, 255, 255]);
}

/// Another frame: `a` is green one second later.
struct Later;

impl CompFrames for Later {
    fn comp_at(&mut self, _comp: &PrimPath, time: Time) -> Result<Option<RenderComp>, RenderError> {
        let mut comp = scene([0.0, 1.0, 0.0, 1.0], read("a", 0, 0.0, false));
        comp.time = time;
        Ok(Some(comp))
    }
}

/// Frames in which a layer goes on before its in point and after its out point.
struct GoesOn(RenderComp);

impl CompFrames for GoesOn {
    fn comp_at(&mut self, _: &PrimPath, _: Time) -> Result<Option<RenderComp>, RenderError> {
        Ok(None)
    }

    fn comp_beyond(
        &mut self,
        _: &PrimPath,
        _: Time,
        layer: &PrimPath,
    ) -> Result<Option<RenderComp>, RenderError> {
        assert_eq!(layer.name(), "a");
        Ok(Some(self.0.clone()))
    }
}

/// A layer that is over, or has not begun, is read all the same (AE 26.2.1).
#[test]
fn a_layer_is_read_outside_its_time() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(gpu);
    let all = scene(RED, read("a", 0, 0.0, false));
    let mut over = all.clone();
    over.layers[1].active = false;
    over.layers[1].content = LayerContent::None;
    let read = pixel(&mut r, &over, Some(&mut GoesOn(all)));
    assert_eq!(read, [[255, 0, 0, 255]; 2]);
}

#[test]
fn other_frames_come_from_the_frame_source() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(gpu);
    let comp = scene(RED, read("a", 0, 1.0, false));
    let [l, _] = pixel(&mut r, &comp, Some(&mut Later));
    assert_eq!(l, [0, 255, 0, 255]);
    // Such frames are not cached (the other frame may change on its own).
    let again = r
        .render_frame_with(&comp, &RenderRequest::default(), Some(&mut Later))
        .unwrap();
    assert!(!again.from_cache);
    // Without a frame source the effect gets nothing and says so.
    let frame = r.render_frame(&comp, &RenderRequest::default()).unwrap();
    assert!(
        frame.warnings.iter().any(|w| w.contains("other frames")),
        "{:?}",
        frame.warnings
    );
}

/// An effect that keeps what it makes hears that the layer it reads is still
/// drawn without an effect whose pipeline compiles.
#[test]
fn an_effect_is_told_what_it_reads_is_still_to_change() {
    let Some(gpu) = gpu() else { return };
    let mut renderer = renderer(gpu);
    let heard = Arc::default();
    renderer
        .effects_mut()
        .register(Arc::new(Careful(def("test.careful"), Arc::clone(&heard))));
    let careful = |layer| RenderEffect {
        effect: "test.careful".into(),
        ..read(layer, 2, 0., false)
    };
    // A colour of its own: renderers of one GPU share their layer cache, and with
    // another test's `a` in it there would be nothing left to change.
    let own = [0.0, 1.0, 1.0, 1.0];
    let shown = |reads| {
        let mut comp = scene(own, careful(reads));
        comp.layers[1].effects = vec![RenderEffect {
            path: p("/comps/main/layers/a/effects/white"),
            effect: "test.white".into(),
            enabled: true,
            params: Vec::new(),
        }];
        // Late as well, but nothing the effect reads.
        comp.layers[1].visible = true;
        comp
    };
    // Compiled before: what every frame draws with. An interactive one waits for
    // it with nothing in it, and here only the effect above is to be late.
    let common = scene(own, read("a", 2, 0., false));
    renderer
        .render_frame(&common, &RenderRequest::default())
        .unwrap();
    bae_render::set_interactive_thread(true);
    for layer in ["a", "none"] {
        let frame = renderer.render_frame(&shown(layer), &RenderRequest::default());
        assert!(frame.unwrap().incomplete);
    }
    bae_render::set_interactive_thread(false);
    let frame = renderer.render_frame(&shown("a"), &RenderRequest::default());
    assert!(!frame.unwrap().incomplete);
    assert_eq!(*heard.lock().unwrap(), [true, false, false]);
}

/// Hands its input on, asked for a tenth of the comp more than is seen, as AE
/// asks plug-ins; notes what it is asked for.
struct Asked(
    EffectDef,
    Arc<std::sync::Mutex<Vec<IRect>>>,
    Arc<std::sync::Mutex<Option<IRect>>>,
);

impl Effect for Asked {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn beyond_seen(&self) -> f64 {
        0.1
    }

    fn required_input(&self, params: &EffectParams<'_>, output: IRect, _: IRect) -> IRect {
        self.1.lock().unwrap().push(output);
        *self.2.lock().unwrap() = params.asked;
        output
    }

    fn render(
        &self,
        _ctx: &mut EncodeContext<'_>,
        _params: &EffectParams<'_>,
        input: &GpuImage,
        _output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        Ok(input.clone())
    }
}

/// What a [`Plugin`] got, what it was told the layer covers, and whether hidden colours are
/// in it.
type Got = ([IRect; 2], bool);

/// Like an AE plug-in; `1`: it asks for the colours under transparent pixels. Its picture is
/// its input, and with those colours all of them, opaque.
struct Plugin(EffectDef, bool, Arc<std::sync::Mutex<Vec<Got>>>);

impl Effect for Plugin {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn gets_only_ink(&self) -> bool {
        true
    }

    fn draws_beyond_masks(&self) -> bool {
        self.1
    }

    fn takes_hidden_colors(&self) -> bool {
        self.1
    }

    fn render(
        &self,
        _ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        _output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let all = params.input_all.unwrap();
        let got = ([input.rect, all], params.hidden_colors);
        self.2.lock().unwrap().push(got);
        let mut out = input.clone();
        if params.hidden_colors {
            out.alpha = ImageAlpha::Opaque;
        }
        Ok(out)
    }
}

/// A plug-in gets what the masks leave of a layer, with a pixel around it; one that asks
/// for the colours under transparent pixels all of the layer, with those the masks hide
/// (AE 26.2.1). Without masks it is the same to both.
#[test]
fn a_plug_in_that_asks_for_hidden_colors_gets_all_of_a_masked_layer() {
    let Some(gpu) = gpu() else { return };
    let got: Arc<std::sync::Mutex<Vec<Got>>> = Arc::default();
    let mut renderer = renderer(gpu);
    for (name, whole) in [("test.plain", false), ("test.whole", true)] {
        let plugin = Plugin(def(name), whole, Arc::clone(&got));
        renderer.effects_mut().register(Arc::new(plugin));
    }
    let mut draw = |effect: &str, masked: bool| {
        let mut layer = solid("a", [1.0, 0.5, 0.0, 1.0]);
        if masked {
            layer.masks = vec![RenderMask {
                shape: rect_path(10.0, 8.0, 30.0, 20.0),
                ..left_half("a")
            }];
        }
        layer.effects = vec![RenderEffect {
            path: p("/comps/main/layers/a/effects/plugin"),
            effect: effect.into(),
            enabled: true,
            params: Vec::new(),
        }];
        let mut comp = RenderComp::new(p("/comps/main"), 64, 32);
        comp.layers = vec![layer];
        let request = RenderRequest::default();
        let frame = renderer.render_frame(&comp, &request).unwrap();
        let image = renderer.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
        let at = |x: u32, y: u32| {
            let i = ((y * image.width + x) * 4) as usize;
            <[u8; 4]>::try_from(&image.data[i..i + 4]).unwrap()
        };
        let (rects, hidden) = got.lock().unwrap().pop().unwrap();
        (rects, hidden, [at(20, 14), at(50, 14)])
    };
    let layer = IRect::from_size(64, 32);
    let (orange, nothing) = ([255, 128, 0, 255], [0; 4]);
    let shown = ([layer; 2], false, [orange; 2]);
    assert_eq!(draw("test.plain", false), shown);
    assert_eq!(draw("test.whole", false), shown);
    let part = [IRect::new(9, 7, 31, 21), layer];
    assert_eq!(draw("test.plain", true), (part, false, [orange, nothing]));
    assert_eq!(draw("test.whole", true), ([layer; 2], true, [orange; 2]));
}

/// What AE 26.2.1 asks a plug-in for of a 960×540 layer in a 320×180 comp
/// (`output_request` of SMART_PRE_RENDER, within the layer).
#[test]
fn a_plug_in_is_asked_for_a_tenth_of_the_comp_more_than_is_seen() {
    let Some(gpu) = gpu() else { return };
    let mut renderer = renderer(gpu);
    let asked = Arc::default();
    let told: Arc<std::sync::Mutex<Option<IRect>>> = Arc::default();
    renderer.effects_mut().register(Arc::new(Asked(
        def("test.asked"),
        Arc::clone(&asked),
        Arc::clone(&told),
    )));
    let mut ask = |size: [u32; 2], scale: [f64; 2], turned: f64, at: [f64; 2]| {
        let mut layer = RenderLayer::new(
            p("/comps/main/layers/a"),
            LayerContent::Solid {
                color: RED,
                width: size[0],
                height: size[1],
            },
        );
        layer.transform = glam::DAffine2::from_scale_angle_translation(
            scale.into(),
            turned.to_radians(),
            at.into(),
        ) * glam::DAffine2::from_translation(glam::DVec2::new(
            -f64::from(size[0]) / 2.0,
            -f64::from(size[1]) / 2.0,
        ));
        layer.effects = vec![RenderEffect {
            path: p("/comps/main/layers/a/effects/asked"),
            effect: "test.asked".into(),
            enabled: true,
            params: Vec::new(),
        }];
        let mut comp = RenderComp::new(p("/comps/main"), 320, 180);
        comp.layers = vec![layer];
        renderer
            .render_frame(&comp, &RenderRequest::default())
            .unwrap();
        let r: IRect = asked.lock().unwrap().pop().unwrap();
        [r.x0, r.y0, r.x1, r.y1]
    };
    let (big, middle) = ([960, 540], [160.0, 90.0]);
    assert_eq!(ask(big, [1.0; 2], 0.0, middle), [287, 161, 673, 379]);
    assert_eq!(ask(big, [0.5; 2], 0.0, middle), [95, 53, 865, 487]);
    assert_eq!(ask(big, [2.0; 2], 0.0, middle), [383, 215, 577, 325]);
    assert_eq!(ask(big, [0.4, 0.8], 0.0, middle), [0, 134, 960, 406]);
    assert_eq!(
        ask(big, [1.0; 2], 0.0, [100.5, 200.25]),
        [346, 50, 733, 269]
    );
    // Where the comp's corner is the layer's.
    assert_eq!(ask(big, [1.0; 2], 0.0, [480.0, 270.0]), [0, 0, 352, 198]);
    // Turned, AE asks for a row less at the top and the bottom.
    assert_eq!(ask(big, [1.0; 2], 30.0, middle), [258, 79, 702, 461]);
    assert_eq!(ask([320, 180], [1.0; 2], 0.0, middle), [0, 0, 320, 180]);
}

/// What AE 26.2.1 asks a plug-in for (`output_request` of SMART_PRE_RENDER and
/// SMART_RENDER): the comp and a tenth of it around, in the layer's pixels, wherever the
/// layer ends. A 320×180 comp; the layer's size, its scale, turn and place, then the
/// resolution.
#[test]
fn a_plug_in_is_told_where_the_comp_is_on_its_layer() {
    let Some(gpu) = gpu() else { return };
    let mut renderer = renderer(gpu);
    let told: Arc<std::sync::Mutex<Option<IRect>>> = Arc::default();
    renderer.effects_mut().register(Arc::new(Asked(
        def("test.asked"),
        Arc::default(),
        Arc::clone(&told),
    )));
    let mut ask_in = |size: [u32; 2],
                      [w, h]: [u32; 2],
                      scale: [f64; 2],
                      turned: f64,
                      at: [f64; 2],
                      every: u32| {
        let mut layer = solid("a", RED);
        layer.content = LayerContent::Solid {
            color: RED,
            width: w,
            height: h,
        };
        layer.transform = glam::DAffine2::from_scale_angle_translation(
            glam::DVec2::ONE,
            turned.to_radians(),
            at.into(),
        ) * glam::DAffine2::from_scale(scale.into())
            * glam::DAffine2::from_translation(glam::DVec2::new(
                -f64::from(w) / 2.0,
                -f64::from(h) / 2.0,
            ));
        layer.effects = vec![RenderEffect {
            path: p("/comps/main/layers/a/effects/asked"),
            effect: "test.asked".into(),
            enabled: true,
            params: Vec::new(),
        }];
        let mut comp = RenderComp::new(p("/comps/main"), size[0], size[1]);
        comp.layers = vec![layer];
        let request = RenderRequest {
            resolution: bae_render::Resolution::Custom(every),
            ..RenderRequest::default()
        };
        renderer.render_frame(&comp, &request).unwrap();
        let r = told.lock().unwrap().take().unwrap();
        [r.x0, r.y0, r.x1, r.y1]
    };
    let (one, middle) = ([1.0; 2], [160.0, 90.0]);
    let small = ask_in([64, 40], [64, 40], one, 0.0, [32.0, 20.0], 1);
    assert_eq!(small, [-6, -5, 70, 45], "5 pixels at least");
    let mut ask =
        |size, scale, turned, at, every| ask_in([320, 180], size, scale, turned, at, every);
    assert_eq!(ask([320, 180], one, 0.0, middle, 1), [-32, -18, 352, 198]);
    assert_eq!(ask([320, 180], one, 0.0, middle, 2), [-16, -9, 176, 99]);
    assert_eq!(ask([320, 180], one, 0.0, middle, 3), [-10, -6, 117, 66]);
    // Smaller than the comp, half beside it, larger and turned.
    assert_eq!(ask([200, 100], one, 0.0, middle, 1), [-93, -59, 293, 159]);
    assert_eq!(
        ask([200, 120], one, 0.0, [10.0, 170.0], 1),
        [57, -129, 443, 89]
    );
    // (AE rounds a turned one its own way, a row further.)
    let turned = ask([500, 300], [0.5, 0.8], 20.0, middle, 1);
    for (is, ae) in turned.iter().zip([-186, -61, 686, 361]) {
        assert!((is - ae).abs() <= 1, "{turned:?}");
    }
}

/// Starts on the frames that come next, as an AE plug-in in several processes;
/// counts the frames it renders and the ones it started, and notes what those will be
/// asked for, see of the comp and get.
struct Starts(
    EffectDef,
    Arc<std::sync::Mutex<(u32, Vec<Time>)>>,
    std::sync::Mutex<Vec<ToCome>>,
);

/// A frame to come: its time, what of the comp it will see then, and which part of its
/// layer in which scale it will get.
type ToCome = (Time, AtTime, IRect, f64);

impl Effect for Starts {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn beyond_seen(&self) -> f64 {
        0.1
    }

    fn uses_scene(&self, _params: &EffectParams<'_>) -> bool {
        true
    }

    fn uses_comp_layers(&self) -> bool {
        true
    }

    fn layer_detail(&self) -> LayerDetail {
        LayerDetail::Facts
    }

    fn path_dependencies(&self, _params: &EffectParams<'_>) -> Option<MaskSelect> {
        Some(MaskSelect::All)
    }

    fn starts_ahead(&self, params: &EffectParams<'_>) -> Vec<(Time, LayerDependency)> {
        let (layer, effect) = (p("/comps/main/layers/b"), &params.effect.path);
        let next = params.ahead.iter();
        next.map(|t| {
            let before = LayerDependency::before_effect(layer.clone(), *t, effect.clone());
            (*t, before)
        })
        .collect()
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        _output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let mut seen = self.1.lock().unwrap();
        seen.0 += 1;
        // At half seconds only an effect after it reads it.
        assert_eq!(params.aside, params.comp_time.as_seconds().fract() != 0.0);
        let mut coming = self.2.lock().unwrap();
        for (_, then, rect, scale) in coming.iter().filter(|c| c.0 == params.comp_time) {
            assert!(then.asked.is_some(), "nobody knows");
            assert_eq!(then.asked, params.asked);
            assert_eq!((*rect, *scale), (input.rect, input.pixel_scale));
            // Where the others are, a camera too, is what a plug-in may ask.
            assert_eq!(then.layers.as_deref(), Some(params.comp_layers));
            assert_eq!(then.world, params.scene.unwrap().world);
            let masks = |all: &[RenderMask]| format!("{all:?}");
            assert_eq!(masks(&then.masks), masks(params.mask_paths));
        }
        for (time, before) in self.starts_ahead(params) {
            let i = params.history.iter().position(|(t, _)| *t == time);
            let then = params.history_at[i.unwrap()].clone();
            if let Some(image) = ctx.effect_layer(&before) {
                seen.1.push(time);
                coming.push((time, then, image.rect, image.pixel_scale));
            }
        }
        Ok(input.clone())
    }
}

/// Reads the layer before it half a second earlier, as an Echo does.
struct Reads(EffectDef);

impl Effect for Reads {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn layer_dependencies(&self, params: &EffectParams<'_>) -> Vec<LayerDependency> {
        let earlier = params.comp_time - Time::from_seconds(0.5);
        let (layer, effect) = (p("/comps/main/layers/b"), &params.effect.path);
        vec![LayerDependency::before_effect(
            layer,
            earlier,
            effect.clone(),
        )]
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        _output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let earlier = &self.layer_dependencies(params)[0];
        assert!(ctx.effect_layer(earlier).is_some());
        Ok(input.clone())
    }
}

/// A layer that stands still, or changes its colour and moves in every frame.
struct Coming {
    changes: bool,
    /// It is the matte of another one that moves.
    matte: bool,
    /// [`Reads`] follows.
    read: bool,
    next: Vec<Time>,
}

impl Coming {
    fn at(&self, time: Time) -> RenderComp {
        let blue = match self.changes {
            true => time.as_seconds() as f32 / 10.0,
            false => 1.0,
        };
        let effect = RenderEffect {
            path: p("/comps/main/layers/b/effects/starts"),
            effect: "test.starts".into(),
            enabled: true,
            params: Vec::new(),
        };
        let mut comp = scene(RED, effect);
        // (Another colour: a picture that took long is kept for every renderer.)
        let green = if self.read { 0.5 } else { 0.0 };
        comp.layers[0].content = solid("b", [0.0, green, blue, 1.0]).content;
        if self.changes {
            let moves = glam::DVec2::new(3.0 * time.as_seconds(), 1.0);
            comp.layers[0].transform = glam::DAffine2::from_translation(moves);
            comp.layers[0].masks = vec![RenderMask {
                shape: rect_path(0.0, 0.0, 40.0 + time.as_seconds(), 32.0),
                ..left_half("b")
            }];
        }
        if self.read {
            comp.layers[0].effects.push(RenderEffect {
                path: p("/comps/main/layers/b/effects/reads"),
                effect: "test.reads".into(),
                enabled: true,
                params: Vec::new(),
            });
        }
        if self.matte {
            comp.layers[0].visible = false;
            let user = &mut comp.layers[1];
            (user.visible, user.masks) = (true, Vec::new());
            user.content = LayerContent::Solid {
                color: RED,
                width: 24,
                height: 16,
            };
            let moves = glam::DVec2::new(3.0 * time.as_seconds(), 1.0);
            user.transform = glam::DAffine2::from_translation(moves);
            user.track_matte = Some(TrackMatte {
                layer: 0,
                mode: TrackMatteMode::Alpha,
            });
        }
        comp.time = time;
        comp
    }
}

impl CompFrames for Coming {
    fn comp_at(&mut self, _comp: &PrimPath, time: Time) -> Result<Option<RenderComp>, RenderError> {
        Ok(Some(self.at(time)))
    }

    fn next_times(&self) -> &[Time] {
        &self.next
    }
}

/// What an effect starts for the frames that come next is not part of this
/// frame's picture: on a layer that stands still the effect renders once, and
/// starts nothing for the frames that show the same. Of a layer that moves they ask what
/// they are asked for at their own time. A frame an effect after it reads is none of them.
#[test]
fn frames_started_ahead_are_not_part_of_the_picture() {
    let Some(gpu) = gpu() else { return };
    let second = |n: u32| Time::from_seconds(f64::from(n));
    for (changes, matte, read, rendered) in [
        (false, false, false, 1),
        (true, false, false, 3),
        (true, true, false, 3),
        (true, false, true, 6),
    ] {
        let mut r = renderer(Arc::clone(&gpu));
        let seen = Arc::default();
        let starts = Starts(def("test.starts"), Arc::clone(&seen), Default::default());
        r.effects_mut().register(Arc::new(starts));
        r.effects_mut().register(Arc::new(Reads(def("test.reads"))));
        for n in 1..=3 {
            let mut coming = Coming {
                changes,
                matte,
                read,
                next: vec![second(n + 1), second(n + 2)],
            };
            let comp = coming.at(second(n));
            pixel(&mut r, &comp, Some(&mut coming));
        }
        let seen = seen.lock().unwrap();
        assert_eq!(seen.0, rendered, "changes: {changes}");
        assert_eq!(seen.1[..2], [second(2), second(3)]);
    }
}
