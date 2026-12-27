//! Real frames for agents (`render_frame`, `render_contact_sheet`): the
//! compositor (`bae-render`) behind `bae-agent`'s [`FrameRenderer`].
//!
//! The MCP server takes a snapshot of the stage in its host job (on the app's
//! UI thread that is all it does) and renders here on the agent's connection
//! thread, with a renderer of its own on the shared GPU context like the
//! Render Queue's worker. The compositor's pipelines are shared per GPU and
//! compiled by the startup warm-up; [`GpuFrames`] is a warm-up task too, so the
//! read-back conversion is compiled in the background before an agent asks.

use std::sync::{Arc, Mutex, MutexGuard};

use bae_agent::{FrameRenderer, FrameRequest, RenderError, RgbaImage};
use bae_app::Registry;
use bae_gpu::{GpuContext, GpuContextDescriptor};
use bae_model::{FrameRate, Stage, Time};
use bae_render::eval::EvaluatorFrames;
use bae_render::{
    AnimEvaluator, CompEvaluator as _, Effect, OutputAlpha, RenderPurpose, RenderRequest, Renderer,
    RendererConfig, Resolution, SourceProvider,
};

/// Where the GPU comes from.
enum Gpu {
    /// The app's: set by the warm-up once the window has a device.
    App(Option<Arc<GpuContext>>),
    /// `bae mcp`: a headless device made at the first render.
    Headless(GpuContextDescriptor),
}

/// Renders comp frames for agents on the GPU.
pub struct GpuFrames {
    gpu: Mutex<Gpu>,
    sources: Arc<Registry<dyn SourceProvider>>,
    effects: Arc<Registry<dyn Effect>>,
    media: Option<Arc<bae_media::MediaLibrary>>,
    assets: Mutex<Option<bae_render::AssetFiles>>,
    prefs: Option<Arc<bae_prefs::PrefsStore>>,
    /// Kept between calls (texture pools, frame-independent caches); one render
    /// at a time.
    cached: Mutex<Option<Cached>>,
}

struct Cached {
    gpu: Arc<GpuContext>,
    sources: u64,
    renderer: Renderer,
    evaluator: AnimEvaluator,
    revision: u64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap()
}

impl GpuFrames {
    /// For the desktop app: the GPU arrives with the window ([`bae_gpu::WarmUp`]).
    pub fn for_app(app: &bae_app::App, prefs: Arc<bae_prefs::PrefsStore>) -> Self {
        Self::new(app, Gpu::App(None), Some(prefs))
    }

    /// For `bae mcp`: a headless GPU made when the first frame is asked for;
    /// footage of `project` is found next to it (or in its `.baez`).
    pub fn headless(app: &bae_app::App, project: &bae_model::Project) -> Self {
        let desc = app
            .resource::<GpuContextDescriptor>()
            .cloned()
            .unwrap_or_default();
        let frames = Self::new(app, Gpu::Headless(desc), None);
        frames.set_project(project);
        frames
    }

    /// On `gpu`, for tests.
    #[cfg(test)]
    pub fn on(app: &bae_app::App, gpu: Arc<GpuContext>) -> Self {
        Self::new(app, Gpu::App(Some(gpu)), None)
    }

    /// `project` is the open one, or in another place.
    pub fn set_project(&self, project: &bae_model::Project) {
        let assets = bae_render::AssetFiles::for_project(project)
            .inspect_err(|e| tracing::warn!("footage of the project not found: {e}"))
            .ok();
        *lock(&self.assets) = assets;
        // (Its revisions are counted anew.)
        *lock(&self.cached) = None;
    }

    fn new(app: &bae_app::App, gpu: Gpu, prefs: Option<Arc<bae_prefs::PrefsStore>>) -> Self {
        GpuFrames {
            gpu: Mutex::new(gpu),
            sources: app
                .get_registry::<dyn SourceProvider>()
                .unwrap_or_else(|| Arc::new(Registry::default())),
            effects: app
                .get_registry::<dyn Effect>()
                .unwrap_or_else(|| Arc::new(Registry::default())),
            media: app.resource::<Arc<bae_media::MediaLibrary>>().cloned(),
            assets: Mutex::default(),
            prefs,
            cached: Mutex::new(None),
        }
    }

    /// The app's GPU (the window's device, again after a device loss).
    pub fn set_gpu(&self, gpu: Arc<GpuContext>) {
        let mut slot = lock(&self.gpu);
        if matches!(*slot, Gpu::App(_)) {
            *slot = Gpu::App(Some(gpu));
        }
    }

    /// The GPU frames are drawn on, made now when there is none yet.
    pub fn gpu(&self) -> Result<Arc<GpuContext>, RenderError> {
        let mut gpu = lock(&self.gpu);
        match &mut *gpu {
            Gpu::App(Some(gpu)) => Ok(gpu.clone()),
            Gpu::App(None) => Err(RenderError::Unsupported(
                "BAE has no GPU yet (its window is not open); try again".into(),
            )),
            Gpu::Headless(desc) => {
                let made = GpuContext::new_headless(desc.clone())
                    .map_err(|e| RenderError::Unsupported(format!("no GPU: {e}")))?;
                *gpu = Gpu::App(Some(made.clone()));
                Ok(made)
            }
        }
    }

    fn evaluator(&self) -> AnimEvaluator {
        let evaluator = AnimEvaluator::new(None);
        match &*lock(&self.assets) {
            Some(assets) => evaluator.with_assets(assets.clone()),
            None => evaluator,
        }
    }

    /// The renderer for `gpu`, made again after a device change or when layer
    /// sources were added.
    fn cached<'a>(
        &self,
        slot: &'a mut Option<Cached>,
        gpu: Arc<GpuContext>,
        revision: u64,
    ) -> &'a mut Cached {
        let sources = self.sources.generation();
        if slot
            .as_ref()
            .is_none_or(|c| !Arc::ptr_eq(&c.gpu, &gpu) || c.sources != sources)
        {
            let mut renderer = Renderer::with_config(
                gpu.clone(),
                RendererConfig {
                    // Agents ask for scattered frames: nothing to reuse.
                    frame_cache_bytes: 0,
                    ..RendererConfig::default()
                },
            );
            // In the app the UI keeps getting the GPU first.
            renderer.yield_to_ui(true);
            for e in self.sources.snapshot().iter() {
                renderer.providers_mut().register(e.item().clone());
            }
            if let Some(media) = &self.media {
                renderer.set_media_library(media.clone());
            }
            *slot = Some(Cached {
                gpu,
                sources,
                renderer,
                evaluator: self.evaluator(),
                revision,
            });
        }
        let cached = slot.as_mut().expect("made above");
        // MCP snapshots have no shared event stream. Compiled comps are
        // reusable only within one snapshot (e.g. a contact sheet).
        if cached.revision != revision {
            cached.evaluator = self.evaluator();
            cached.revision = revision;
        }
        cached
    }

    fn draw(
        &self,
        stage: &Stage,
        req: &FrameRequest,
    ) -> Result<RgbaImage, bae_render::RenderError> {
        let gpu = self
            .gpu()
            .map_err(|e| bae_render::RenderError::Other(e.to_string()))?;
        let info = bae_motion::query::comp_info(stage, &req.comp)
            .ok_or_else(|| bae_render::RenderError::Other(format!("{} is not a Comp", req.comp)))?;
        let mut slot = lock(&self.cached);
        let Cached {
            renderer,
            evaluator,
            ..
        } = self.cached(&mut slot, gpu, stage.revision());
        renderer.sync_effects(&self.effects);
        // The smallest AE resolution at least as large as the asked size; the
        // rest is scaled on the CPU.
        let factor = (info.width / req.width.max(1))
            .min(info.height / req.height.max(1))
            .max(1);
        let request = RenderRequest {
            resolution: Resolution::Custom(factor),
            purpose: RenderPurpose::Final,
            depth: bae_render::BitDepth::of_bits(bae_motion::project_settings::bit_depth(stage)),
            ..RenderRequest::default()
        };
        let samples = Arc::new(bae_anim::ImageSamples::new());
        evaluator.set_image_samples(Some(samples.clone()));
        let rendered = bae_gpu::drawn_whole(|| {
            samples.clear();
            let mut rc = evaluator.evaluate(stage, &req.comp, req.time)?;
            for _ in 0..bae_anim::SAMPLE_ROUNDS {
                if !samples.has_requests() {
                    break;
                }
                let mut frames = EvaluatorFrames {
                    stage,
                    evaluator: &mut *evaluator,
                };
                renderer.read_samples(&samples, &rc, &request, Some(&mut frames))?;
                renderer.wait_samples(&samples)?;
                rc = evaluator.evaluate(stage, &req.comp, req.time)?;
            }
            let mut frames = EvaluatorFrames {
                stage,
                evaluator: &mut *evaluator,
            };
            let frame = renderer.render_frame_with(&rc, &request, Some(&mut frames))?;
            // Over the comp's background colour, as the Composition panel shows
            // it, in the working space's own curve (a linearized project's
            // linear buffers encoded, as AE's render queue writes them).
            let [r, g, b, _] = rc.background;
            // With OCIO, whose working space is mostly light: through the display and view of the
            // project, as the panel.
            let view = bae_motion::project_settings::display_color_space(stage);
            let shown = bae_render::export::output_color_in(stage, false, &view);
            renderer.set_display_transform(shown.as_ref());
            renderer.read_rgba8(&frame, OutputAlpha::Over([r, g, b]))
        });
        evaluator.set_image_samples(None);
        let _ = evaluator.take_warnings();
        let image = rendered?;
        let row = image.width as usize * 4;
        if image.bytes_per_row as usize != row || image.data.len() < row * image.height as usize {
            return Err(bae_render::RenderError::Other(format!(
                "unexpected read-back layout ({:?})",
                image.format
            )));
        }
        let pixels = image.data[..row * image.height as usize].to_vec();
        let rgba = RgbaImage {
            width: image.width,
            height: image.height,
            pixels,
        };
        Ok(rgba.resized(req.width, req.height))
    }
}

impl FrameRenderer for GpuFrames {
    fn render(&self, stage: &Stage, req: &FrameRequest) -> Result<RgbaImage, RenderError> {
        // An agent gets no text in another font because the fonts are still looked for.
        bae_text::read_font_names();
        self.draw(stage, req)
            .map_err(|e| RenderError::Failed(e.to_string()))
    }

    fn off_thread(&self) -> bool {
        true
    }
}

impl bae_gpu::WarmUp for GpuFrames {
    fn name(&self) -> &str {
        "agent frames"
    }

    /// After everything the user touches first.
    fn priority(&self) -> u8 {
        90
    }

    fn waits(&self) -> bool {
        true
    }

    fn run(&self, gpu: &Arc<GpuContext>) -> Result<(), String> {
        self.set_gpu(gpu.clone());
        let enabled = self
            .prefs
            .as_ref()
            .is_some_and(|p| p.current().bool(bae_prefs::keys::AGENT_MCP_ENDPOINT));
        if !enabled {
            return Ok(());
        }
        // One tiny frame: compiles the 8-bit read-back conversion.
        let (stage, comp) = warm_scene().map_err(|e| e.to_string())?;
        let req = FrameRequest {
            comp,
            frame: 0,
            time: Time::ZERO,
            width: 16,
            height: 16,
            frame_count: 1,
        };
        self.draw(&stage, &req)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// A 16×16 comp with one solid.
fn warm_scene() -> Result<(Stage, bae_model::PrimPath), bae_render::RenderError> {
    let mut scene = bae_render::fixture::SceneBuilder::new();
    let comp = scene.comp(
        "warm",
        16,
        16,
        FrameRate::new(30, 1),
        Time::from_seconds(1.0),
    )?;
    scene.solid_layer(&comp, "solid", [1.0, 0.5, 0.0, 1.0], [8, 8], [4.0, 4.0])?;
    Ok((scene.into_stage(), comp))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A solid in a comp comes back where it is, in its colour, over the comp
    /// background, at the asked size (skipped without a GPU).
    #[test]
    fn frames_show_the_comp() {
        // Enabling the D3D12 debug layer on a second instance would remove
        // the device the acceptance tests are rendering on.
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let app = bae_app::AppBuilder::new().build();
        let frames = GpuFrames::new(&app, Gpu::App(Some(gpu)), None);
        let (stage, comp) = warm_scene().unwrap();
        let req = FrameRequest {
            comp,
            frame: 0,
            time: Time::ZERO,
            width: 8,
            height: 8,
            frame_count: 30,
        };
        let image = frames.render(&stage, &req).unwrap();
        assert_eq!((image.width, image.height), (8, 8));
        // The solid covers the middle (4..12 of 16 → 2..6 of 8), orange.
        let [r, g, b, a] = image.pixel(4, 4);
        assert!(
            r > 240 && (100..200).contains(&g) && b < 20 && a == 255,
            "{r} {g} {b} {a}"
        );
        // Outside it the comp background shows, opaque.
        assert_eq!(image.pixel(0, 0)[3], 255);
        assert!(image.pixel(0, 0)[0] < 100);

        // The next MCP snapshot may reuse all paths with different content.
        let mut scene = bae_render::fixture::SceneBuilder::new();
        let comp = scene
            .comp(
                "warm",
                16,
                16,
                FrameRate::new(30, 1),
                Time::from_seconds(1.0),
            )
            .unwrap();
        assert_eq!(comp, req.comp);
        scene
            .solid_layer(&comp, "solid", [0.0, 0.0, 1.0, 1.0], [8, 8], [4.0, 4.0])
            .unwrap();
        let updated = frames.render(&scene.into_stage(), &req).unwrap();
        assert_eq!(updated.pixel(4, 4), [0, 0, 255, 255]);
    }
}
