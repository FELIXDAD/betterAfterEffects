//! The viewer's GPU preview: 04's compositor (`bae_render::Renderer`) renders the
//! evaluated comp, converts it to a display texture on the GPU and publishes it in
//! the shell's `ViewportTextureRegistry`; the viewer draws it with
//! `egui::TextureId::User`. Pixels never leave the GPU.
//!
//! The comp is converted from the viewer's own `EvaluatedComp` (with live drag
//! overrides applied), so dragging previews through the real compositor too.

use std::sync::Arc;

use crate::common::StageChanges;
use crate::comp_effects::{self, CompEffects};
use bae_anim::EvaluatedComp;
use bae_app::{Registry, Resources};
use bae_gpu::GpuContext;
use bae_gpu::viewport::{ViewportTextureId, ViewportTextureRegistry};
use bae_gpu::wgpu;
use bae_model::{Stage, Time};
use bae_render::graph::{Layers, ShownSoon, Upcoming};
use bae_render::{
    AnimEvaluator, IRect, OutputAlpha, OutputTarget, RenderPurpose, RenderRequest, Renderer,
    RendererConfig, Resolution, SourceProvider,
};

/// Layer source providers registered by other modules (05's shape layers, plugin
/// generators), shared with the viewer as an app resource.
#[derive(Clone)]
pub struct PreviewSources(pub Arc<Registry<dyn SourceProvider>>);

impl std::fmt::Debug for PreviewSources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreviewSources").finish_non_exhaustive()
    }
}

/// Effect implementations registered by other modules (07's built-ins, plugin
/// effects), shared with the viewer and the render queue as an app resource.
#[derive(Clone)]
pub struct PreviewEffects(pub Arc<Registry<dyn bae_render::Effect>>);

impl std::fmt::Debug for PreviewEffects {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreviewEffects").finish_non_exhaustive()
    }
}

/// What a frame shows: its content, its time and its resolution.
type FrameId = (u64, Time, [u32; 2]);

/// What the viewer draws: an egui user texture covering `rect` (comp pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PreviewImage {
    pub viewport: ViewportTextureId,
    pub handle: u64,
    pub rect: IRect,
}

/// Picker data belongs to the same composition and time as the displayed preview.
#[derive(Debug)]
pub(crate) struct ChannelFrame {
    pub comp: bae_model::PrimPath,
    pub time: Time,
    pub layers: std::collections::HashMap<bae_model::PrimPath, Arc<bae_gpu::channels::ChannelInfo>>,
}
impl ChannelFrame {
    fn picks_channels(layer: &bae_render::RenderLayer) -> bool {
        layer.effects.iter().any(|e| {
            matches!(
                e.effect.as_str(),
                "Cryptomatte" | "EXtractoR" | "IDentifier"
            )
        })
    }
    fn from_comp(renderer: &Renderer, rc: &bae_render::RenderComp) -> Option<Arc<Self>> {
        let mut layers = std::collections::HashMap::new();
        for layer in &rc.layers {
            if Self::picks_channels(layer)
                && let bae_render::LayerContent::Footage(f) = &layer.content
                && let Some(info) = renderer.footage_channels(f)
            {
                layers.insert(layer.path.clone(), info);
            }
        }
        (!layers.is_empty()).then(|| {
            Arc::new(Self {
                comp: rc.path.clone(),
                time: rc.time,
                layers,
            })
        })
    }
}

/// GPU work the system stopped ([`bae_gpu::stopped_submissions`]), and how
/// often the preview was drawn again for it.
#[derive(Default)]
pub(crate) struct Stopped {
    count: u64,
    drawn_again: u32,
    last: Option<std::time::Instant>,
}

impl Stopped {
    /// Whether the preview is to be drawn again now that `count` submissions
    /// were stopped. Not for ever: a frame the system stops each time would
    /// keep the GPU, and with it the whole screen, hanging.
    pub(crate) fn draw_again(&mut self, count: u64, now: std::time::Instant) -> bool {
        /// Without a stop this long, the next one is a new accident.
        const CALM: std::time::Duration = std::time::Duration::from_secs(30);
        if self.count == count {
            return false;
        }
        self.count = count;
        if self.last.is_none_or(|last| now - last > CALM) {
            self.drawn_again = 0;
        }
        self.last = Some(now);
        self.drawn_again += 1;
        self.drawn_again <= bae_gpu::DRAWN_AGAIN
    }
}

pub(super) struct PlaybackGraph {
    frame: bae_render::PreparedFrame,
    temporal: bool,
    /// The content key of the picture, unless it takes other frames too.
    pub(super) key: Option<u64>,
}

pub(super) struct RenderEngine {
    files: Option<u64>,
    pub(super) channels: Option<Arc<ChannelFrame>>,
    pub(super) renderer: Renderer,
    pub(super) anim: AnimEvaluator,
    /// The comp and per-layer render times of the last frame rendered (not
    /// from the cache) while [`Renderer::set_layer_times`] was on.
    pub(super) layer_times: Option<(
        bae_model::PrimPath,
        Vec<(bae_model::PrimPath, std::time::Duration)>,
    )>,
    /// How long the last frame rendered (not from the cache) took: AE's
    /// Frame Render Time under the Timeline.
    pub(super) render_time: Option<std::time::Duration>,
    /// Float frames in the window's extended space while it is in the
    /// display's extended range (HDR previews), for 32-bpc projects (the
    /// viewer's, the live renderer's, and playback's when its scene is).
    pub(super) extended: bool,
    /// The last frame's content key ([`bae_render::RenderedFrame::content_key`]).
    pub(super) content_key: Option<u64>,
    /// The display transform set on the renderer (its key).
    color: u64,
    /// The comp times rendered after this frame, in order (RAM preview,
    /// idle caching): effects may start on them now.
    pub(super) ahead: Vec<Time>,
    /// Times playback gets to within a second, and what shows then: hidden
    /// layers that will show go on being decoded.
    pub(super) soon: Vec<Time>,
    upcoming: Upcoming,
}

impl RenderEngine {
    pub(super) fn new(gpu: Arc<GpuContext>, cache: u64) -> Self {
        Self {
            files: None,
            channels: None,
            renderer: Renderer::with_config(
                gpu,
                RendererConfig {
                    frame_cache_bytes: cache,
                    pool_idle_bytes: 128 << 20,
                    layer_cache: true,
                    batch: false,
                },
            ),
            anim: AnimEvaluator::new(None).with_purpose(RenderPurpose::Preview),
            layer_times: None,
            render_time: None,
            extended: false,
            content_key: None,
            color: 0,
            ahead: Vec::new(),
            soon: Vec::new(),
            upcoming: Upcoming::default(),
        }
    }

    pub(super) fn sync_files(&mut self, snapshot: &crate::footage_status::Snapshot) -> bool {
        if self.files == Some(snapshot.generation) {
            return false;
        }
        self.renderer.refresh_preview_footage();
        self.files = Some(snapshot.generation);
        self.anim.set_preview_files(snapshot.files.clone());
        true
    }

    /// Prepare on the graph thread. Channel pickers read the
    /// submitting renderer's decoder tables. A non-square sampling grid also
    /// needs the viewer's separate display pass.
    pub(super) fn plan(
        &mut self,
        stage: &Stage,
        rc: &Arc<bae_render::RenderComp>,
        resolution: [u32; 2],
        stride: i64,
    ) -> Result<Option<PlaybackGraph>, bae_render::RenderError> {
        let (request, grid) = Self::request(stage, rc, resolution, None);
        if grid.is_some() || rc.layers.iter().any(ChannelFrame::picks_channels) {
            return Ok(None);
        }
        let step = rc.frame_rate.frame_duration().flicks() * stride;
        let ahead: [Time; 8] =
            std::array::from_fn(|k| Time::from_flicks(rc.time.flicks() + step * (k as i64 + 1)));
        let mut frames = SampledFrames {
            sampled: false,
            inner: bae_render::eval::EvaluatorFrames {
                stage,
                evaluator: &mut self.anim,
            },
            ahead: &ahead,
            soon: Some((&rc.path, &self.soon, &mut self.upcoming)),
        };
        let frame = self
            .renderer
            .prepare_frame(rc.clone(), request, &mut frames)?;
        let temporal = frames.sampled;
        Ok(Some(PlaybackGraph {
            key: (!temporal)
                .then(|| self.renderer.prepared_key(&frame))
                .flatten(),
            frame,
            temporal,
        }))
    }

    /// Draws the layers `samples` asks for (`sampleImage`) and starts reading
    /// them back without waiting ([`Renderer::poll_samples`] stores them).
    /// Samples are read at full resolution, whatever the preview's.
    pub(super) fn read_samples(
        &mut self,
        stage: &Stage,
        rc: &bae_render::RenderComp,
        samples: &bae_anim::ImageSamples,
    ) -> Result<(), bae_render::RenderError> {
        let request = RenderRequest {
            purpose: RenderPurpose::Preview,
            depth: crate::project::render_depth(stage),
            ..RenderRequest::full()
        };
        let mut frames = bae_render::eval::EvaluatorFrames {
            stage,
            evaluator: &mut self.anim,
        };
        self.renderer
            .read_samples(samples, rc, &request, Some(&mut frames))
    }

    /// The frame converted to an 8-bit target (`reuse` when it has the
    /// frame's size) and its floating-point image, `None` when the frame is incomplete
    /// (something still warming up: not shown, and `reuse` comes back
    /// untouched).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render(
        &mut self,
        stage: &Stage,
        rc: &bae_render::RenderComp,
        resolution: [u32; 2],
        display: bae_render::Display,
        roi: Option<IRect>,
        reuse: Option<OutputTarget>,
        shown: Option<u64>,
        prepared: Option<PlaybackGraph>,
    ) -> Result<(OutputTarget, Option<bae_render::GpuImage>, bool), bae_render::RenderError> {
        let started = std::time::Instant::now();
        // Display colour management (View ▸ Use Display Color Management,
        // Simulate Output): the viewers' current transform, into the
        // window's extended space for a viewer's float frames (HDR).
        // Only 32-bpc projects have super-whites: 8 and 16 bpc stay 8-bit.
        let extended = (self.extended
            && crate::project::render_depth(stage) == bae_render::BitDepth::Float32)
            .then(crate::display_color::current_extended)
            .flatten();
        self.renderer.set_extended_output(extended.is_some());
        let (color, transform) = extended.unwrap_or_else(crate::display_color::current);
        if color != self.color {
            self.renderer.set_display_transform(transform.as_deref());
            self.color = color;
        }
        let (request, sampled) = Self::request(stage, rc, resolution, roi);
        let mut frames = SampledFrames {
            sampled: false,
            inner: bae_render::eval::EvaluatorFrames {
                stage,
                evaluator: &mut self.anim,
            },
            ahead: &self.ahead,
            soon: Some((&rc.path, &self.soon, &mut self.upcoming)),
        };
        let (frame, target) = if let Some(prepared) = prepared {
            frames.sampled = prepared.temporal;
            self.renderer
                .render_prepared_output(prepared.frame, reuse)?
        } else if display == bae_render::Display::default() && sampled.is_none() {
            // The frame and its 8-bit conversion in one GPU submission.
            self.renderer.render_frame_output_over(
                rc,
                &request,
                Some(&mut frames),
                OutputAlpha::Premultiplied,
                reuse,
                shown,
            )?
        } else {
            // Show Channel / Exposure: the conversion applies them.
            let frame = self
                .renderer
                .render_frame_with(rc, &request, Some(&mut frames))?;
            let target = self.renderer.output_texture_on_grid(
                &frame,
                OutputAlpha::Premultiplied,
                display,
                sampled,
                reuse,
            );
            (frame, target)
        };
        if !frame.from_cache {
            self.render_time = Some(started.elapsed());
        }
        self.content_key = frame.content_key;
        self.layer_times = (!frame.from_cache).then(|| (frame.comp.clone(), frame.layer_times));
        self.channels = ChannelFrame::from_comp(&self.renderer, rc);
        let source = (!frame.incomplete).then_some(frame.image);
        Ok((target, source, frames.sampled))
    }

    /// What [`Self::render`] draws `rc` with at `resolution` (sampled on a
    /// display grid when the two factors differ).
    fn request(
        stage: &Stage,
        rc: &bae_render::RenderComp,
        resolution: [u32; 2],
        roi: Option<IRect>,
    ) -> (RenderRequest, Option<bae_render::DisplayGrid>) {
        let [x, y] = resolution.map(|n| n.max(1));
        let region = IRect::from_size(rc.width, rc.height);
        let region = roi.map_or(region, |r| r.intersect(&region));
        let sampled = (x != y).then(|| bae_render::DisplayGrid::new(region, [x, y]));
        let request = RenderRequest {
            resolution: match x.min(y) {
                0 | 1 => Resolution::Full,
                2 => Resolution::Half,
                3 => Resolution::Third,
                4 => Resolution::Quarter,
                n => Resolution::Custom(n),
            },
            purpose: RenderPurpose::Preview,
            roi: sampled.map(|s| s.rect()).or(roi),
            depth: crate::project::render_depth(stage),
            ..RenderRequest::full()
        };
        (request, sampled)
    }

    /// The content key [`Self::render`] would draw `rc` with at
    /// `resolution`, found without drawing (`None`: it cannot tell).
    pub(super) fn content_key(
        &mut self,
        stage: &Stage,
        rc: &bae_render::RenderComp,
        resolution: [u32; 2],
    ) -> Option<u64> {
        let (request, _) = Self::request(stage, rc, resolution, None);
        let mut frames = SampledFrames {
            sampled: false,
            inner: bae_render::eval::EvaluatorFrames {
                stage,
                evaluator: &mut self.anim,
            },
            ahead: &self.ahead,
            soon: None,
        };
        self.renderer
            .content_key(rc, &request, Some(&mut frames))
            .ok()
            .flatten()
    }
}

/// Other frames the render sampled (time effects): such frames depend on
/// more than their own time.
struct SampledFrames<'a> {
    inner: bae_render::eval::EvaluatorFrames<'a>,
    sampled: bool,
    /// Times rendered next: frames read there ahead of time do not make
    /// this frame depend on them.
    ahead: &'a [Time],
    /// The rendered comp, [`RenderEngine::soon`] and what is known of it.
    soon: Option<(&'a bae_model::PrimPath, &'a [Time], &'a mut Upcoming)>,
}

impl bae_render::graph::CompFrames for SampledFrames<'_> {
    // Control samples and integrals for effects that ask for them
    // (`Effect::parameter_times`, `integrated_parameters`), as in export.
    fn animated_controls(&self, effect: &bae_model::PrimPath, ids: &[u32]) -> bool {
        self.inner.animated_controls(effect, ids)
    }
    fn parameter_keys(
        &self,
        effect: &bae_model::PrimPath,
        ids: &[u32],
    ) -> Vec<bae_render::effect::ParameterKeys> {
        self.inner.parameter_keys(effect, ids)
    }
    fn document(&self) -> u64 {
        self.inner.document()
    }
    fn comp_facts(&self, comp: &bae_model::PrimPath) -> Option<bae_render::effect::CompFacts> {
        self.inner.comp_facts(comp)
    }
    fn layer_properties(
        &self,
        layer: &bae_model::PrimPath,
        time: Time,
    ) -> Vec<bae_render::effect::LayerProperty> {
        self.inner.layer_properties(layer, time)
    }
    fn ae_id(&self, layer: &bae_model::PrimPath) -> Option<u32> {
        self.inner.ae_id(layer)
    }
    fn layer_facts(&self, layer: &bae_model::PrimPath) -> Option<bae_render::effect::LayerFacts> {
        self.inner.layer_facts(layer)
    }
    fn layer_curves(&self, layer: &bae_model::PrimPath) -> Option<bae_render::effect::LayerCurves> {
        self.inner.layer_curves(layer)
    }
    fn comp_sound(
        &self,
        layer: &bae_model::PrimPath,
        known: Option<&Arc<bae_render::effect::CompSound>>,
    ) -> Option<Arc<bae_render::effect::CompSound>> {
        self.inner.comp_sound(layer, known)
    }
    fn expressed(
        &mut self,
        layer: &bae_model::PrimPath,
        attr: &str,
        time: Time,
    ) -> Option<bae_model::Value> {
        self.inner.expressed(layer, attr, time)
    }
    fn layer_tree(
        &self,
        layer: &bae_model::PrimPath,
        time: Time,
    ) -> Option<bae_render::effect::TreeNode> {
        self.inner.layer_tree(layer, time)
    }
    fn parameters_at(
        &mut self,
        effect: &bae_render::RenderEffect,
        ids: &[u32],
        frame: &bae_render::graph::EffectFrame,
        times: &[Time],
    ) -> Vec<bae_render::effect::ParameterSample> {
        self.inner.parameters_at(effect, ids, frame, times)
    }
    fn scalar_track(
        &mut self,
        effect: &bae_model::PrimPath,
        id: u32,
        frame: &bae_render::graph::EffectFrame,
    ) -> Option<Arc<bae_render::effect::ScalarTrack>> {
        self.inner.scalar_track(effect, id, frame)
    }
    fn comp_at(
        &mut self,
        path: &bae_model::PrimPath,
        t: Time,
    ) -> Result<Option<bae_render::RenderComp>, bae_render::RenderError> {
        self.sampled |= !self.ahead.contains(&t);
        self.inner.comp_at(path, t)
    }
    fn comp_beyond(
        &mut self,
        path: &bae_model::PrimPath,
        t: Time,
        layer: &bae_model::PrimPath,
    ) -> Result<Option<bae_render::RenderComp>, bae_render::RenderError> {
        self.sampled |= !self.ahead.contains(&t);
        self.inner.comp_beyond(path, t, layer)
    }
    fn next_times(&self) -> &[Time] {
        self.ahead
    }
    fn shown_soon(
        &mut self,
        look: &mut dyn FnMut(&bae_render::RenderComp) -> Layers,
    ) -> Option<ShownSoon> {
        let (comp, times, upcoming) = self.soon.as_mut().filter(|s| !s.1.is_empty())?;
        let document = self.inner.document();
        Some(upcoming.at(document, comp, times, |time| {
            // (A comp that cannot be evaluated then shows nothing.)
            let then = self.inner.comp_at(comp, time).ok().flatten();
            Some(then.map(|comp| look(&comp)).unwrap_or_default())
        }))
    }
}

/// Keeps a background renderer's frame (and its texture) alive.
type Hold = Arc<dyn Send + Sync>;

/// No frame drawn for this long: the frames stopped following one another
/// (as playback's worker decides it).
const RENDERS_STOPPED: std::time::Duration = std::time::Duration::from_millis(250);

pub(crate) struct GpuPreview {
    gpu: Arc<GpuContext>,
    registry: Arc<ViewportTextureRegistry>,
    id: ViewportTextureId,
    engine: RenderEngine,
    pub(super) playback: super::playback::PlaybackPreview,
    changes: StageChanges,
    sources_gen: Option<u64>,
    /// The version of the effects this renderer has ([`Self::effects_version`]).
    effects_synced: Option<u64>,
    solid_reload: u64,
    /// Edit ▸ Purge generation last applied (`Session::purge`).
    purged: u64,
    /// GPU work the system stopped, as of the last purge.
    stopped: Stopped,
    /// The Edit ▸ Purge ▸ Snapshot generation last applied.
    snapshots_purged: u64,
    /// `(content hash, time, resolution)` of the published frame.
    last: Option<FrameId>,
    rect: Option<IRect>,
    /// The published frame (the Info panel reads pixels from it) and the last
    /// pixel read: (texel, value).
    target: Option<OutputTarget>,
    direct_source: Option<bae_render::GpuImage>,
    sampled: Option<(PixelKey, [u8; 4])>,
    pending_pixel: Option<(PixelKey, bae_gpu::transfer::PendingReadback)>,
    /// A paint eyedropper reading: its first texel and size, the frame.
    pending_sample: Option<((u32, u32, u32, u64), bae_gpu::transfer::PendingReadback)>,
    /// This thread never waits for a decoder: a frame whose footage is not
    /// decoded comes from the live renderer's thread. Until it is there the
    /// picture is an earlier one ([`Self::shown_time`]).
    pub never_waits: bool,
    /// What is drawn over the picture is of its frame: the next one is made
    /// beside it, not in its place ([`crate::live_preview::LiveJob::keep_shown`]).
    pub keep_shown: bool,
    /// The time plays on: the footage after it is decoded ahead.
    pub plays: bool,
    /// The time of the picture [`Self::frame`] returned last.
    pub shown_time: Option<Time>,
    /// The frame asked of the live renderer's thread because this one would
    /// have waited, and whether it came.
    awaited: Option<(FrameId, bool)>,
    /// How the viewer shows the frame (Show Channel, Exposure).
    pub display: bae_render::Display,
    /// Region of interest (comp pixels): only it is rendered.
    pub roi: Option<IRect>,
    /// The display and region of the published frame.
    last_view: Option<(bae_render::Display, Option<IRect>)>,
    /// The display transform of the published frame (its key).
    color: u64,
    /// Content key of the frame `target` holds as converted for `last_view`
    /// and `color`: an edit that leaves it the same picture keeps it.
    shown: Option<u64>,
    /// Snapshots 1–4 (AE's Take Snapshot): a published frame.
    snapshots: [Option<(wgpu::Texture, IRect, Option<Hold>)>; 4],
    /// The snapshot looked at: its viewport and the texture published there.
    snapshot_shown: Option<(ViewportTextureId, wgpu::Texture)>,
    /// The registry shows `target`'s view.
    target_shown: bool,
    /// A frame of the background renderer or its cache the viewer shows
    /// instead (the Info panel and snapshots read it), until the next one made
    /// here is there: what was shown here before is older.
    cached: Option<(wgpu::Texture, IRect, Hold)>,
    /// The render queue's picture of the frame it renders (Preview Output
    /// During Render Queue Output): its viewport and the texture published
    /// there.
    render_preview: Option<(ViewportTextureId, wgpu::Texture)>,
    /// The newest frame was incomplete (something still warming up): the
    /// viewer keeps showing the last complete frame with a "Preparing…" hint
    /// until it is redrawn complete.
    pub preparing: bool,
    /// Renders the newest dragged value in the background (#593).
    live: crate::live_preview::LivePreview,
    /// The project version live frames render with.
    live_scene: Option<Arc<crate::live_preview::LiveScene>>,
    /// The project version the live renderer was last asked to restore
    /// ahead of a drag.
    live_warmed: Option<Arc<crate::live_preview::LiveScene>>,
    /// The comp and resolution it last rendered a frame of ahead of a drag.
    live_warm_frame: Option<(bae_model::PrimPath, [u32; 2])>,
    /// The histogram last asked of the live renderer, while it is not there.
    histogram_asked: Option<crate::live_preview::HistogramOf>,
    /// When the effects of the comp shown were last asked to get ready
    /// ([`GpuPreview::prepare_effects`]).
    effects_prepared: PrepareKey,
    /// The effects of the comp shown, layer by layer.
    comp_effects: CompEffects,
    /// Whether the comp shown has effects that may wait on another process
    /// ([`comp_effects::may_wait`]), for which comp, project version and
    /// effect table.
    may_wait: Option<(CompKey, bool)>,
    /// The comp whose frames take longer than [`HEAVY`] of this thread's work:
    /// they come from the live thread.
    heavy: Option<bae_model::PrimPath>,
    /// Tests: how much longer it takes on this thread.
    #[cfg(test)]
    pub(crate) slower: std::time::Duration,
    /// Whether the user came back after being away.
    presence: Presence,
    /// What the last live request was made from.
    live_sent: Option<LiveRequest>,
    /// The layers the last [`GpuPreview::frame_alone`] was of.
    alone: Option<Vec<bae_anim::EvaluatedLayer>>,
    /// The viewer is editing (a drag, a nudge, text being typed): frames
    /// render on the live thread like value drags. `Some(true)`: this frame
    /// had input, so the edit may have changed. Set before each
    /// [`Self::frame`].
    pub live_edit: Option<bool>,
    /// The values a drag in the viewer has reached, when the comp shown was
    /// evaluated with them ([`crate::viewer`]): samples of other times are,
    /// too. Set before each [`Self::frame`].
    pub edit_overrides: Vec<bae_anim::AttrOverride>,
    /// The live target the registry shows.
    live_texture: Option<wgpu::Texture>,
    live_generation: u64,
    /// Layer pixels for `sampleImage`, shared with the evaluator that evaluates
    /// the comps this preview shows.
    samples: Arc<bae_anim::ImageSamples>,
    /// The last frame held the previous image back for missing samples.
    waiting: bool,
    /// The render times of the frames rendered here.
    cost: crate::frame_cost::FrameCost,
    /// When the viewer renderer last drew a frame, and whether it keeps the
    /// frame's working textures for the next one
    /// ([`bae_render::Renderer::set_continuous_preview`]): frames drawn one after
    /// another (playback through this renderer: Render Time column, region
    /// of interest, Show Channel) reuse them instead of making new ones.
    last_render: Option<std::time::Instant>,
    continuous: bool,
    /// Asks for a repaint, so the continuous mode ends once frames stop.
    repaint: Option<egui::Context>,
    files: Arc<crate::footage_status::Snapshot>,
}

type PixelKey = (u32, u32, u64);

/// A frame that takes longer to put together is not made on the UI's thread,
/// where everything stands still meanwhile.
const HEAVY: std::time::Duration = std::time::Duration::from_millis(50);

/// A live frame request; a new one goes when it changes (or on input while
/// the viewer edits).
#[derive(PartialEq)]
struct LiveRequest {
    revision: u64,
    time: Time,
    resolution: [u32; 2],
    camera: Option<bae_render::Camera>,
    view: (bae_render::Display, Option<IRect>),
    overrides: Vec<bae_anim::AttrOverride>,
}

impl GpuPreview {
    /// A preview on the app's GPU context, if the app has one (the headless test
    /// harness and agents do not).
    pub fn new(resources: &Resources, ui: &egui::Context) -> Option<Self> {
        let gpu = resources.get::<Arc<GpuContext>>()?.clone();
        let registry = resources.get::<Arc<ViewportTextureRegistry>>()?.clone();
        let mut preview = Self::with(gpu, registry);
        preview.repaint = Some(ui.clone());
        let ui = ui.clone();
        preview
            .engine
            .anim
            .prepare_preview_audio(move || ui.request_repaint());
        Some(preview)
    }

    pub fn with(gpu: Arc<GpuContext>, registry: Arc<ViewportTextureRegistry>) -> Self {
        let id = registry.create("motion composition viewer");
        let mut engine = RenderEngine::new(gpu.clone(), 256 << 20);
        engine.extended = true;
        let samples = Arc::new(bae_anim::ImageSamples::new());
        bae_render::CompEvaluator::set_image_samples(&mut engine.anim, Some(samples.clone()));
        let playback = super::playback::PlaybackPreview::new(gpu.clone(), registry.clone());
        let live = crate::live_preview::LivePreview::new(gpu.clone());
        GpuPreview {
            gpu,
            registry,
            id,
            engine,
            playback,
            changes: StageChanges::default(),
            sources_gen: None,
            effects_synced: None,
            solid_reload: 0,
            purged: 0,
            stopped: Stopped {
                count: bae_gpu::stopped_submissions(),
                ..Default::default()
            },
            snapshots_purged: 0,
            last: None,
            rect: None,
            target: None,
            direct_source: None,
            sampled: None,
            pending_pixel: None,
            pending_sample: None,
            display: bae_render::Display::default(),
            roi: None,
            last_view: None,
            shown: None,
            color: 0,
            snapshots: Default::default(),
            snapshot_shown: None,
            target_shown: false,
            cached: None,
            render_preview: None,
            preparing: false,
            live,
            live_scene: None,
            live_warmed: None,
            live_warm_frame: None,
            effects_prepared: PrepareKey::default(),
            histogram_asked: None,
            never_waits: false,
            keep_shown: false,
            plays: false,
            shown_time: None,
            awaited: None,
            comp_effects: CompEffects::default(),
            may_wait: None,
            heavy: None,
            #[cfg(test)]
            slower: std::time::Duration::ZERO,
            presence: Presence::default(),
            live_sent: None,
            alone: None,
            live_edit: None,
            edit_overrides: Vec::new(),
            live_texture: None,
            live_generation: 0,
            samples,
            waiting: false,
            cost: Default::default(),
            last_render: None,
            continuous: false,
            repaint: None,
            files: Arc::default(),
        }
    }

    /// Whether a frame was rendered on this thread.
    #[cfg(test)]
    pub(crate) fn rendered_here(&self) -> bool {
        self.last_render.is_some()
    }

    /// Ends the continuous mode once no frame was drawn for
    /// [`RENDERS_STOPPED`]: the textures kept for the next frame go back to
    /// the memory budgets (the viewer calls it every UI frame).
    pub fn end_continuous_if_idle(&mut self) {
        if self.continuous
            && self
                .last_render
                .is_none_or(|t| t.elapsed() >= RENDERS_STOPPED)
        {
            self.continuous = false;
            self.engine.renderer.set_continuous_preview(false);
        }
    }

    /// A frame is about to be drawn: within [`RENDERS_STOPPED`] of the last
    /// one, it follows it, and the renderer keeps the working textures from
    /// one frame to the next (as playback's worker does).
    fn starting_render(&mut self) {
        let now = std::time::Instant::now();
        let following = self
            .last_render
            .is_some_and(|t| now.duration_since(t) < RENDERS_STOPPED);
        self.last_render = Some(now);
        if following != self.continuous {
            self.continuous = following;
            self.engine.renderer.set_continuous_preview(following);
        }
        if following && let Some(ui) = &self.repaint {
            // A later UI frame ends it if no frame follows.
            ui.request_repaint_after(RENDERS_STOPPED);
        }
    }

    /// The viewer renderer's texture pool (benchmarks count new textures).
    #[cfg(test)]
    pub(crate) fn pool_stats(&self) -> bae_render::PoolStats {
        self.engine.renderer.pool_stats()
    }

    /// Frames in the viewer renderer's frame cache (benchmarks).
    #[cfg(test)]
    pub(crate) fn cached_frames(&self) -> usize {
        self.engine.renderer.frame_cache().stats().entries
    }

    /// Whether the renderer keeps frames' working textures for the next one.
    #[cfg(test)]
    pub(crate) fn continuous(&self) -> bool {
        self.continuous
    }

    /// The `sampleImage` cache: give it to the evaluator of the comps passed to
    /// [`GpuPreview::frame`] ([`bae_anim::Evaluator::set_image_samples`]).
    pub fn samples(&self) -> &Arc<bae_anim::ImageSamples> {
        &self.samples
    }

    /// The last [`GpuPreview::frame`] kept the previous image while `sampleImage`
    /// values were read back: repaint (evaluate again) soon.
    pub fn waiting_for_samples(&self) -> bool {
        self.waiting
    }

    /// Whether this preview still uses the app's current GPU context (the shell
    /// recreates it after a device loss).
    pub fn is_current(&self, resources: &Resources) -> bool {
        resources
            .get::<Arc<GpuContext>>()
            .is_some_and(|g| Arc::ptr_eq(g, &self.gpu))
            && !self.gpu.is_lost()
    }

    fn sync_files(&mut self, resources: &Resources, stage: &Stage) -> Option<()> {
        if let Some(ctx) = &self.repaint {
            let snapshot = crate::footage_status::FootageStatus::shared(ctx)
                .snapshot(stage, resources, ctx)?;
            if self.engine.sync_files(&snapshot) {
                self.files = snapshot;
                self.live_scene = None;
                self.live_sent = None;
                self.last = None;
                self.shown = None;
            }
        }
        Some(())
    }

    fn sync_sources(&mut self, resources: &Resources) {
        let Some(PreviewSources(registry)) = resources.get::<PreviewSources>() else {
            return;
        };
        let generation = registry.generation();
        if self.sources_gen == Some(generation) {
            return;
        }
        self.sources_gen = Some(generation);
        let providers = self.engine.renderer.providers_mut();
        for entry in registry.snapshot().iter() {
            providers.register(entry.item().clone());
        }
        self.last = None;
    }

    fn sync_effects(&mut self, resources: &Resources, stage: &Stage) {
        let version = self.effects_version(resources, stage);
        if self.effects_synced == version {
            return;
        }
        self.effects_synced = version;
        if let Some(PreviewEffects(registry)) = resources.get::<PreviewEffects>()
            && self.engine.renderer.sync_effects(registry)
        {
            self.last = None;
        }
    }

    /// The version of the effect table that counts for `stage`
    /// ([`super::playback::PlaybackPreview::effects_version`]).
    fn effects_version(&mut self, resources: &Resources, stage: &Stage) -> Option<u64> {
        let effects = resources.get::<PreviewEffects>()?;
        Some(self.playback.effects_version(stage, effects))
    }

    /// Edit ▸ Purge ▸ Snapshot: every snapshot goes when `generation` changes.
    pub(super) fn purge_snapshots(&mut self, generation: u64) {
        if self.snapshots_purged != generation {
            self.snapshots = Default::default();
            self.release_snapshot();
            self.snapshots_purged = generation;
        }
    }

    /// Edit ▸ Purge ▸ Image Cache Memory / All Memory: drop the rendered frames
    /// (and reopen the footage) once per purge `generation`. Also when the
    /// system stopped some of the GPU's work: any picture may miss a part.
    pub(super) fn purge(&mut self, generation: u64) {
        let stopped = self
            .stopped
            .draw_again(bae_gpu::stopped_submissions(), std::time::Instant::now());
        if self.purged == generation && !stopped {
            return;
        }
        if stopped {
            tracing::warn!("the system stopped GPU work: drawing the preview again");
            self.shown = None;
            self.live_sent = None;
        }
        self.playback.purge();
        self.engine.renderer.reload_footage();
        self.engine.anim.clear_compiled();
        self.last = None;
        self.purged = generation;
    }

    pub(super) fn reload_solid(&mut self, generation: u64, item: &bae_model::PrimPath) {
        if self.solid_reload == generation {
            return;
        }
        let event = bae_model::StageEvent {
            origin: bae_model::EventOrigin::Local,
            author: None,
            sublayers: vec![],
            changes: vec![bae_model::Change::Resynced { path: item.clone() }],
            notes: Vec::new(),
        };
        self.engine.renderer.invalidate(&event);
        self.engine.anim.clear_compiled();
        self.last = None;
        self.playback.invalidate_source(&event);
        self.solid_reload = generation;
    }

    /// Render `comp` (if it changed) and return the texture to draw. `None` until
    /// the shell has registered the texture with egui (the frame after the first
    /// publish) or when rendering failed.
    pub fn frame(
        &mut self,
        resources: &Resources,
        stage: &Stage,
        comp: &EvaluatedComp,
        resolution: [u32; 2],
        camera: Option<bae_render::Camera>,
        measure_layer_times: bool,
    ) -> Option<PreviewImage> {
        self.frame_of(
            resources,
            stage,
            CompRef::Borrowed(comp),
            resolution,
            camera,
            measure_layer_times,
        )
    }

    /// [`GpuPreview::frame`] of a layer on its own, made of a comp of `stage`: which
    /// layer, with which effects, the project does not say.
    pub(crate) fn frame_alone(
        &mut self,
        resources: &Resources,
        stage: &Stage,
        one: &EvaluatedComp,
        resolution: [u32; 2],
    ) -> Option<PreviewImage> {
        if self.alone.as_ref() != Some(&one.layers) {
            self.alone = Some(one.layers.clone());
            self.live_sent = None;
        }
        self.frame(resources, stage, one, resolution, None, false)
    }

    /// [`GpuPreview::frame`] of a shared evaluation: a frame rendered on the
    /// live renderer's thread takes it along without a copy.
    pub(crate) fn frame_shared(
        &mut self,
        resources: &Resources,
        stage: &Stage,
        comp: &Arc<EvaluatedComp>,
        resolution: [u32; 2],
        camera: Option<bae_render::Camera>,
        measure_layer_times: bool,
    ) -> Option<PreviewImage> {
        self.frame_of(
            resources,
            stage,
            CompRef::Shared(comp),
            resolution,
            camera,
            measure_layer_times,
        )
    }

    fn frame_of(
        &mut self,
        resources: &Resources,
        stage: &Stage,
        comp: CompRef<'_>,
        resolution: [u32; 2],
        camera: Option<bae_render::Camera>,
        measure_layer_times: bool,
    ) -> Option<PreviewImage> {
        self.end_continuous_if_idle();
        self.sync_files(resources, stage)?;
        self.sync_sources(resources);
        self.sync_effects(resources, stage);
        // A value or keyframe drag in a panel: motion blur samples and effects
        // reading other frames evaluate the uncommitted values too (#593).
        let overrides = resources
            .get::<crate::session::SharedSession>()
            .map(|s| s.lock().live_overrides(stage))
            .unwrap_or_default();
        let overrides =
            crate::viewer::merged(&overrides, &std::mem::take(&mut self.edit_overrides));
        let live_edit = self.live_edit.take();
        // An AE plug-in's frame waits on its runner for as long as the
        // plug-in works on it: never on this (the UI's) thread. Nor do the
        // layers `sampleImage` reads wait for their decoders here.
        let path = &comp.get().path;
        let wait = self.is_heavy(path)
            || self.comp_may_wait(resources, stage, path)
            || (self.never_waits && self.samples.has_requests());
        let live =
            (!overrides.is_empty() || live_edit.is_some() || wait).then(|| overrides.clone());
        self.engine.anim.set_nested_switches(
            crate::prefs::current(resources).bool("composition.switches_affect_nested_comps"),
        );
        self.engine.anim.set_overrides(overrides);
        if self.changes.sync(stage, |event| match event {
            Some(event) => bae_render::CompEvaluator::invalidate(&mut self.engine.anim, event),
            None => self.engine.anim.clear_compiled(),
        }) {
            self.last = None;
        }
        // A value drag or a viewer edit: the newest state renders in the
        // background (converted there too).
        if let Some(overrides) = live {
            self.awaited = None;
            let arrived = self.engine.renderer.poll_samples(&self.samples);
            self.waiting = arrived || self.samples.is_waiting();
            let request = LiveRequest {
                revision: stage.revision(),
                time: comp.get().time,
                resolution,
                camera,
                view: (self.display, self.roi),
                overrides: overrides.clone(),
            };
            let input = live_edit == Some(true);
            return self.live_frame(
                resources,
                stage,
                comp,
                (request, input),
                resolution,
                measure_layer_times,
                overrides,
            );
        }
        let began = std::time::Instant::now();
        #[cfg(test)]
        std::thread::sleep(self.slower);
        let rc = match self.engine.anim.convert(stage, comp.get(), 0) {
            Ok(rc) => rc,
            Err(e) => {
                tracing_warn(&format!("preview: {e}"));
                return None;
            }
        };
        if self.engine.anim.audio_preparation_pending() {
            return self.earlier();
        }
        let rc = crate::live_preview::with_camera(rc, camera);
        // sampleImage: the layers expressions sampled are drawn and read back
        // without waiting (during a value drag on the live renderer's thread).
        // A frame evaluated before its samples arrived is not shown: the
        // previous image stays up and the viewer evaluates again.
        if self.samples.has_requests()
            && let Err(e) = self.engine.read_samples(stage, &rc, &self.samples)
        {
            tracing_warn(&format!("preview: sampleImage: {e}"));
        }
        let arrived = self.engine.renderer.poll_samples(&self.samples);
        self.waiting = arrived || self.samples.is_waiting();
        if self.waiting && (self.rect.is_some() || self.cached.is_some()) {
            return self.earlier();
        }
        // Another display transform (or the window entering or leaving the
        // display's extended range) redraws the frame.
        let color = crate::display_color::current_extended()
            .unwrap_or_else(crate::display_color::current)
            .0;
        if color != self.color {
            self.color = color;
            self.last = None;
            self.shown = None;
        }
        let key = (self.engine.renderer.content_hash(&rc), rc.time, resolution);
        let view = (self.display, self.roi);
        let sent = self.live_sent.take();
        if self.last != Some(key) || self.last_view != Some(view) {
            if self.last_view != Some(view) {
                self.shown = None;
                self.last_view = Some(view);
            }
            let ask = (key, view, camera, measure_layer_times);
            // The other thread has it: it is not drawn a second time here.
            if self.awaited.is_some_and(|(id, _)| id == key) && self.live.is_there() {
                return self.await_frame(resources, stage, comp, ask, sent);
            }
            let shown = self.shown;
            self.engine.renderer.set_layer_times(measure_layer_times);
            let old_texture = self.target.as_ref().map(|t| t.view().texture().clone());
            self.starting_render();
            let started = std::time::Instant::now();
            let render = || {
                self.engine.render(
                    stage,
                    &rc,
                    resolution,
                    self.display,
                    self.roi,
                    self.target.take(),
                    shown,
                    None,
                )
            };
            let reading = bae_render::footage::Reading {
                decoded_only: self.never_waits,
                plays: self.plays,
            };
            let rendered = match bae_render::footage::with_reading(reading, render) {
                Ok(rendered) => rendered,
                Err(e) => {
                    tracing_warn(&format!("preview: {e}"));
                    return None;
                }
            };
            if self.holds_up(began.elapsed()) {
                self.heavy = Some(comp.get().path.clone());
            }
            if let Some(elapsed) = self.engine.render_time.take() {
                self.cost.record_when_done(&self.gpu, resolution, started);
                if let Some(session) = resources.get::<crate::session::SharedSession>() {
                    session.lock().frame_render_time = Some(elapsed);
                }
            }
            if let Some((comp, times)) = self.engine.layer_times.take()
                && measure_layer_times
                && let Some(session) = resources.get::<crate::session::SharedSession>()
            {
                let mut s = session.lock();
                s.layer_times.retain(|layer, _| !comp.is_prefix_of(layer));
                s.layer_times.extend(times);
            }
            // Like AE, an incomplete frame (an effect pipeline or the text
            // renderer still warming up) is never shown: the last complete
            // frame stays, and the frame is rendered again on the redraw the
            // warm-up requests when it is ready.
            let (target, source, _) = rendered;
            let Some(source) = source else {
                let image = self.incomplete_frame(old_texture.as_ref(), target);
                if self.never_waits {
                    return self.await_frame(resources, stage, comp, ask, sent);
                }
                self.preparing = true;
                return image;
            };
            self.preparing = false;
            // What the live renderer was asked for before is older than this.
            self.live.forget();
            // Switching between SDR and HDR can replace the target at the same size.
            if (old_texture.as_ref() != Some(target.view().texture()) || !self.target_shown)
                && let Err(e) = self.registry.publish_view(
                    self.id,
                    target.view().clone(),
                    target.size(),
                    target.view().texture().format(),
                    wgpu::FilterMode::Linear,
                )
            {
                tracing_warn(&format!("preview: {e}"));
                return None;
            }
            if let Some(session) = resources.get::<crate::session::SharedSession>() {
                session.lock().channel_frame = self.engine.channels.clone();
            }
            self.last = Some(key);
            self.awaited = None;
            self.shown_time = Some(key.1);
            self.shown = self.engine.content_key;
            self.rect = Some(target.rect());
            self.direct_source = Some(source);
            self.target = Some(target);
            self.target_shown = true;
            self.live_texture = None;
            self.sampled = None;
            self.pending_pixel = None;
        }
        self.shows_own();
        self.image()
    }

    /// The frame `key` has footage that is not decoded: the live renderer's
    /// thread makes it. Until it is there the picture is an earlier one.
    fn await_frame(
        &mut self,
        resources: &Resources,
        stage: &Stage,
        comp: CompRef<'_>,
        (key, view, camera, measure_layer_times): (
            FrameId,
            (bae_render::Display, Option<IRect>),
            Option<bae_render::Camera>,
            bool,
        ),
        sent: Option<LiveRequest>,
    ) -> Option<PreviewImage> {
        self.live_sent = sent;
        let request = LiveRequest {
            revision: stage.revision(),
            time: key.1,
            resolution: key.2,
            camera,
            view,
            overrides: Vec::new(),
        };
        // (The same request can be of another picture: the Layer panel's own
        // view of an effect is no edit.)
        let another = self.awaited.is_none_or(|(id, _)| id != key);
        if another {
            self.awaited = Some((key, false));
        }
        let image = self.live_frame(
            resources,
            stage,
            comp,
            (request, another),
            key.2,
            measure_layer_times,
            Vec::new(),
        );
        if self.awaited == Some((key, true)) {
            // It is there: nothing to draw until something changes.
            self.last = Some(key);
            self.awaited = None;
        }
        image
    }

    /// The picture is one made here from now on, no more the background
    /// renderer's.
    fn shows_own(&mut self) {
        if self.cached.take().is_some() {
            self.sampled = None;
            self.pending_pixel = None;
        }
    }

    /// The last picture made here, while the next one is not there. `None`: the
    /// background renderer has shown a newer one, which stays.
    fn earlier(&self) -> Option<PreviewImage> {
        if self.cached.is_some() {
            return None;
        }
        Some(PreviewImage {
            viewport: self.id,
            handle: self.registry.display_handle(self.id)?,
            rect: self.rect?,
        })
    }

    /// The texture of the picture shown, and the part of the comp it is of.
    fn shown_texture(&self) -> Option<(wgpu::Texture, IRect)> {
        if let Some((texture, rect, _)) = &self.cached {
            return Some((texture.clone(), *rect));
        }
        let own = || Some(self.target.as_ref()?.view().texture());
        let texture = self.live_texture.as_ref().or_else(own)?;
        Some((texture.clone(), self.rect?))
    }

    /// Keep displaying the last complete picture. Only its original texture
    /// can be reused without publishing a new one on the next complete frame.
    fn incomplete_frame(
        &mut self,
        previous: Option<&wgpu::Texture>,
        target: OutputTarget,
    ) -> Option<PreviewImage> {
        self.target = (previous == Some(target.view().texture())).then_some(target);
        self.earlier()
    }

    /// Asks for the histogram of what reaches an effect in the frame `comp`,
    /// taken on the live renderer's thread: this one draws nothing for it.
    pub(crate) fn ask_histogram(
        &mut self,
        resources: &Resources,
        stage: &Stage,
        comp: &Arc<EvaluatedComp>,
        of: crate::live_preview::HistogramOf,
        resolution: [u32; 2],
        camera: Option<bae_render::Camera>,
    ) {
        if self.histogram_asked.as_ref() == Some(&of) {
            return;
        }
        // One of a comp that is slow to draw once the user pauses.
        if self.is_heavy(&comp.path) && bae_gpu::warm_up::user_is_busy() {
            if let Some(repaint) = &self.repaint {
                repaint.request_repaint_after(std::time::Duration::from_secs(1));
            }
            return;
        }
        if self.sync_files(resources, stage).is_none() {
            return;
        }
        let scene = self.live_scene(resources, stage);
        self.live.probe(crate::live_preview::LiveJob {
            scene,
            comp: comp.clone(),
            camera,
            overrides: Vec::new(),
            resolution,
            display: bae_render::Display::default(),
            roi: self.roi,
            keep_shown: true,
            plays: false,
            measure: false,
            samples: Some(self.samples.clone()),
            render: true,
            histogram: Some(of.clone()),
            unseen: Some(0),
        });
        self.histogram_asked = Some(of);
    }

    /// The newest histogram that came since the last call, and what of.
    pub(crate) fn take_histogram(
        &mut self,
    ) -> Option<(
        crate::live_preview::HistogramOf,
        Option<Arc<bae_render::probe::Histogram>>,
    )> {
        let found = self.live.take_histogram()?;
        self.histogram_asked.take_if(|of| *of == found.0);
        Some(found)
    }

    /// Something else is shown from now on: no picture until its first one.
    pub fn blank(&mut self) {
        self.rect = None;
        self.shown_time = None;
        self.last = None;
        self.live_sent = None;
        self.live_texture = None;
        self.target_shown = false;
        self.awaited = None;
        self.histogram_asked = None;
        self.live.forget_all();
        self.shows_own();
    }

    /// Whether the picture of [`Self::never_waits`] is still to come.
    pub fn awaits_picture(&self) -> bool {
        self.awaited.is_some()
    }

    /// Whether `image` is this preview's own picture (rendered here, live or
    /// a snapshot), not a frame of the background renderer.
    pub(crate) fn owns(&self, image: &PreviewImage) -> bool {
        image.viewport == self.id
    }

    /// The frame to draw; back from a snapshot, the frame is shown again.
    fn image(&mut self) -> Option<PreviewImage> {
        if !self.target_shown
            && self.live_texture.is_none()
            && let Some(t) = &self.target
            && self
                .registry
                .publish_view(
                    self.id,
                    t.view().clone(),
                    t.size(),
                    t.view().texture().format(),
                    wgpu::FilterMode::Linear,
                )
                .is_ok()
        {
            self.target_shown = true;
            self.live_texture = None;
        }
        Some(PreviewImage {
            viewport: self.id,
            handle: self.registry.display_handle(self.id)?,
            rect: self.rect?,
        })
    }

    /// The frame the viewer shows and a key that changes with it (Lumetri
    /// Scopes): a cached frame of the background renderer, else the rendered
    /// one.
    pub fn output(&self) -> Option<(wgpu::Texture, u64)> {
        use std::hash::{Hash, Hasher};
        if let Some((t, _, hold)) = &self.cached {
            // The frame, not the texture: a recycled texture shows new frames.
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (Arc::as_ptr(hold) as *const () as usize).hash(&mut h);
            return Some((t.clone(), h.finish()));
        }
        if let Some(texture) = &self.live_texture {
            return Some((texture.clone(), self.live_generation));
        }
        let (hash, time, resolution) = self.last?;
        let key = hash
            ^ (time.flicks() as u64).rotate_left(17)
            ^ u64::from(resolution[0])
            ^ (u64::from(resolution[1]) << 32);
        Some((self.target.as_ref()?.view().texture().clone(), key))
    }

    /// Read the frame the viewer shows back whole (Copy Frame to Clipboard):
    /// premultiplied RGBA8 at the resolution shown. Finish it with
    /// [`Self::poll`] and `try_finish`.
    pub fn read_frame(&self) -> Option<bae_gpu::transfer::PendingReadback> {
        let (texture, _) = self.output()?;
        let region = bae_gpu::transfer::TextureRegion {
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            size: wgpu::Extent3d {
                width: texture.width(),
                height: texture.height(),
                depth_or_array_layers: 1,
            },
        };
        let mut encoder =
            self.gpu
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("bae-ui-motion.copy-frame"),
                });
        let readback =
            bae_gpu::transfer::TextureReadback::record(&self.gpu, &mut encoder, &texture, region)
                .ok()?;
        self.gpu.queue().submit([encoder.finish()]);
        Some(readback.map())
    }

    /// Let read-backs started earlier complete.
    pub fn poll(&self) {
        self.gpu.poll();
    }

    /// Keep the pool lease alive while Lumetri samples the working buffer.
    pub(super) fn scope_source(&self) -> Option<bae_render::GpuImage> {
        if self.cached.is_some() {
            self.playback.scope_source()
        } else {
            self.direct_source.clone()
        }
    }

    pub(super) fn snapshot_texture(&self, slot: usize) -> Option<wgpu::Texture> {
        self.snapshots.get(slot)?.as_ref().map(|s| s.0.clone())
    }

    /// The viewer shows `texture` (a frame of the background renderer or
    /// its cache): the Info panel and snapshots read it until the next
    /// [`Self::frame`].
    /// What the Info pixel reads, for a test that times out waiting for it.
    #[cfg(test)]
    pub(crate) fn debug_state(&self) -> String {
        format!(
            "cached={:?} target={:?} rect={:?} sampled={:?} pending={} playback: {}",
            self.cached
                .as_ref()
                .map(|(t, r, _)| (r, [t.width(), t.height()])),
            self.target.as_ref().map(OutputTarget::size),
            self.rect,
            self.sampled,
            self.pending_pixel.is_some(),
            self.playback.debug_state(),
        )
    }

    /// Shows the render queue's picture of the frame it renders now.
    pub(crate) fn show_render_preview(
        &mut self,
        preview: &crate::render_queue::RenderPreview,
    ) -> Option<PreviewImage> {
        let texture = preview.view.texture();
        let id = match &self.render_preview {
            Some((id, published)) if published == texture => *id,
            other => {
                let id = other.as_ref().map_or_else(
                    || self.registry.create("render queue preview"),
                    |(id, _)| *id,
                );
                self.registry
                    .publish_view(
                        id,
                        preview.view.clone(),
                        preview.size,
                        texture.format(),
                        wgpu::FilterMode::Linear,
                    )
                    .ok()?;
                self.render_preview = Some((id, texture.clone()));
                id
            }
        };
        Some(PreviewImage {
            viewport: id,
            handle: self.registry.display_handle(id)?,
            rect: preview.rect,
        })
    }

    /// The render queue stopped rendering this comp: its picture goes.
    pub(crate) fn end_render_preview(&mut self) {
        if let Some((id, _)) = self.render_preview.take() {
            self.registry.remove(id);
        }
    }

    pub(crate) fn show_cached(&mut self, frame: crate::playback::ShownFrame) {
        // Told apart by frame, not by texture: playback recycles textures.
        if self
            .cached
            .as_ref()
            .is_none_or(|c| !Arc::ptr_eq(&c.2, &frame.hold))
        {
            self.direct_source = None;
            self.cached = Some((frame.texture, frame.rect, frame.hold));
            self.sampled = None;
            self.pending_pixel = None;
            // What the live renderer was asked for before is older than this.
            self.live.forget();
            self.live_sent = None;
            self.awaited = None;
        }
    }

    /// Take Snapshot: keep the frame shown now in `slot` (0–3).
    pub fn take_snapshot(&mut self, slot: usize) -> bool {
        let Some(s) = self.snapshots.get_mut(slot) else {
            return false;
        };
        // A cached frame's texture is not rendered into again while the
        // snapshot holds the frame.
        if let Some((t, rect, hold)) = &self.cached {
            *s = Some((t.clone(), *rect, Some(hold.clone())));
            return true;
        }
        let Some(r) = self.rect else {
            return false;
        };
        // The live renderer draws its next frame into the same texture.
        if let Some(live) = &self.live_texture {
            *s = Some((copy_of(&self.gpu, live), r, None));
            return true;
        }
        // The snapshot keeps the frame's texture: the next frame renders into
        // a new one instead of reusing it.
        let Some(target) = self.target.take() else {
            return false;
        };
        *s = Some((target.view().texture().clone(), r, None));
        self.last = None;
        true
    }

    pub fn purge_snapshot(&mut self, slot: usize) {
        if let Some(s) = self.snapshots.get_mut(slot) {
            *s = None;
            self.release_snapshot();
        }
    }

    /// The viewport of the snapshot looked at last holds no texture any more.
    fn release_snapshot(&mut self) {
        if let Some((id, _)) = self.snapshot_shown.take() {
            self.registry.remove(id);
        }
    }

    /// The project version live frames render with (kept for the drag).
    fn live_scene(
        &mut self,
        resources: &Resources,
        stage: &Stage,
    ) -> Arc<crate::live_preview::LiveScene> {
        let sources = resources.get::<PreviewSources>();
        let effects = resources.get::<PreviewEffects>();
        let scene_key = (
            stage.revision(),
            sources.map(|s| s.0.generation()),
            self.effects_version(resources, stage),
        );
        let nested_switches =
            crate::prefs::current(resources).bool("composition.switches_affect_nested_comps");
        match &self.live_scene {
            Some(scene) if scene.key == scene_key && scene.nested_switches == nested_switches => {
                scene.clone()
            }
            _ => {
                let scene = Arc::new(crate::live_preview::LiveScene {
                    key: scene_key,
                    files: self.files.clone(),
                    nested_switches,
                    snapshot: crate::preview_snapshot::PreviewSnapshot::take(stage),
                    sources: sources.cloned(),
                    effects: effects.cloned(),
                });
                self.live_scene = Some(scene.clone());
                scene
            }
        }
    }

    /// The newest render time reported since the last call, from the live
    /// renderer, the background renderer or this one.
    pub(crate) fn take_cost(&self) -> Option<crate::frame_cost::Cost> {
        [
            self.cost.take(),
            self.playback.cost().take(),
            self.live.cost().take(),
        ]
        .into_iter()
        .flatten()
        .max_by_key(|c| c.at)
    }

    /// Once the background renderer has restored the project, the live
    /// renderer restores it too (on its thread) and follows later edits,
    /// and renders a frame of each comp unseen: the first drag renders at
    /// once instead of waiting for the project, shaders, video decoders and
    /// the target.
    pub(crate) fn warm_live(
        &mut self,
        resources: &Resources,
        stage: &Stage,
        comp: &Arc<EvaluatedComp>,
        resolution: [u32; 2],
    ) {
        if self.playback.projects_restored() == 0
            || self.playback.preparing()
            || self.sync_files(resources, stage).is_none()
        {
            return;
        }
        let scene = self.live_scene(resources, stage);
        if self
            .live_warmed
            .as_ref()
            .is_some_and(|s| Arc::ptr_eq(s, &scene))
        {
            return;
        }
        let frame = Some((comp.path.clone(), resolution));
        let render = self.live_warm_frame != frame;
        self.live.warm(crate::live_preview::LiveJob {
            scene: scene.clone(),
            comp: comp.clone(),
            camera: None,
            overrides: Vec::new(),
            resolution,
            display: self.display,
            roi: self.roi,
            keep_shown: false,
            plays: false,
            measure: false,
            samples: None,
            render,
            histogram: None,
            unseen: Some(0),
        });
        self.live_warmed = Some(scene);
        self.live_warm_frame = frame;
    }

    /// Asks the effects that render in `comp` ([`CompEffects::of`]) to get
    /// ready in the background ([`bae_render::Effect::prepare`]: an AE
    /// plug-in starts and warms up its runner, one plug-in after another)
    /// when the comp, the project or the effect table changed (plug-ins
    /// found after the comp was shown), and when the user comes back
    /// (`input`, `focused`: [`Presence`]) after runners were stopped for
    /// going unused, so a frame that shows them does not wait for that.
    /// Not while `busy` (an edit, a drag, playback): the comp is looked at
    /// once that ends.
    pub(crate) fn prepare_effects(
        &mut self,
        resources: &Resources,
        stage: &Stage,
        comp: &bae_model::PrimPath,
        busy: bool,
        input: bool,
        focused: bool,
    ) {
        // Back after being away, with runners stopped meanwhile: again.
        if self
            .presence
            .returned(std::time::Instant::now(), input, focused)
        {
            let readiness = bae_render::effect::readiness_generation();
            tracing::debug!(
                target: "bae_ui_motion::viewer",
                "the user came back (effects let go of what they had ready {readiness} times)"
            );
            self.effects_prepared.user_returned(readiness);
        }
        let effects = resources.get::<PreviewEffects>();
        let key = (
            comp.clone(),
            stage.revision(),
            self.effects_version(resources, stage),
        );
        // Edits since the comp was looked at that change nothing the look
        // reads (a layer moved, a value changed): no walk over every layer.
        let _ = stage.changes_since(stage.revision());
        self.effects_prepared
            .carry_over(&key, |since| !comp_effects::may_differ(stage, since));
        if !self.effects_prepared.due(key, busy) {
            return;
        }
        let Some(effects) = effects else {
            return;
        };
        let names = self.comp_effects.of(stage, comp);
        tracing::debug!(
            target: "bae_ui_motion::viewer",
            "the effects of {comp} get ready ({} kinds)",
            names.len()
        );
        for effect in names {
            if let Some(e) = effects.0.get(&bae_render::effect::registry_id(&effect)) {
                e.prepare();
            }
        }
    }

    /// Whether a frame of `comp` holds this thread up: from the last one it
    /// made, or the background renderer did.
    fn is_heavy(&self, comp: &bae_model::PrimPath) -> bool {
        self.heavy.as_ref() == Some(comp)
            || (self.playback.frame_work(comp)).is_some_and(|work| self.holds_up(work))
    }

    /// Whether `work` is too long for this thread.
    fn holds_up(&self, work: std::time::Duration) -> bool {
        // (Tests: not because the machine is slow or busy.)
        #[cfg(test)]
        let work = work.min(self.slower);
        work > HEAVY
    }

    /// [`comp_effects::may_wait`] for `comp`, again only when it, the
    /// project or the effect table changed.
    fn comp_may_wait(
        &mut self,
        resources: &Resources,
        stage: &Stage,
        comp: &bae_model::PrimPath,
    ) -> bool {
        let Some(effects) = resources.get::<PreviewEffects>() else {
            return false;
        };
        let version = self.effects_version(resources, stage);
        let key = (comp.clone(), stage.revision(), version);
        if let Some((k, wait)) = &mut self.may_wait
            && (&k.0, k.2) == (&key.0, key.2)
            && !comp_effects::may_differ(stage, k.1)
        {
            *k = key;
            return *wait;
        }
        let wait = comp_effects::may_wait(&self.comp_effects.of(stage, comp), &effects.0);
        self.may_wait = Some((key, wait));
        wait
    }

    /// Live frames shown so far.
    #[cfg(test)]
    pub(crate) fn live_frames(&self) -> u64 {
        self.live_generation
    }

    /// [`GpuPreview::frame`] during a value drag: submits the newest value to
    /// the background renderer (replacing a request that has not started)
    /// and shows the newest finished frame, never waiting for one.
    #[allow(clippy::too_many_arguments)]
    fn live_frame(
        &mut self,
        resources: &Resources,
        stage: &Stage,
        comp: CompRef<'_>,
        (request, input): (LiveRequest, bool),
        resolution: [u32; 2],
        measure_layer_times: bool,
        overrides: Vec<bae_anim::AttrOverride>,
    ) -> Option<PreviewImage> {
        #[cfg(test)]
        use crate::live_preview::LiveFrame;
        use crate::live_preview::LiveJob;
        // The frame is rendered again here once the drag ends.
        self.last = None;
        // Samples this value needs are read on the live thread first; the
        // frame itself goes once they are all in (the viewer evaluates again).
        let reading = self.samples.has_requests();
        if reading || self.waiting {
            if reading {
                let scene = self.live_scene(resources, stage);
                self.live.submit(LiveJob {
                    scene,
                    comp: comp.shared(),
                    camera: request.camera,
                    overrides,
                    resolution,
                    display: self.display,
                    roi: self.roi,
                    keep_shown: self.keep_shown,
                    plays: self.plays,
                    measure: false,
                    samples: Some(self.samples.clone()),
                    render: false,
                    histogram: None,
                    unseen: None,
                });
            }
            return self.earlier();
        }
        if input || self.live_sent.as_ref() != Some(&request) {
            let scene = self.live_scene(resources, stage);
            self.live.submit(LiveJob {
                scene,
                comp: comp.shared(),
                camera: request.camera,
                overrides,
                resolution,
                display: self.display,
                roi: self.roi,
                keep_shown: self.keep_shown,
                plays: self.plays,
                measure: measure_layer_times,
                samples: Some(self.samples.clone()),
                render: true,
                histogram: None,
                unseen: None,
            });
            self.live_sent = Some(request);
        }
        if let Some(frame) = self.live.take() {
            #[cfg(test)]
            let frame = LiveFrame {
                work: frame.work + self.slower,
                ..frame
            };
            if frame.work < HEAVY / 2 {
                self.heavy = None;
            }
            self.preparing = frame.source.is_none();
            if self.preparing {
                // The pointer can stop while the decoder opens. Resubmit the same value.
                self.live_sent = None;
            }
            if let Some(source) = frame.source {
                self.shown_time = Some(frame.time);
                if let Some((_, came)) = &mut self.awaited {
                    *came = frame.newest;
                }
                if self.live_texture.as_ref() != Some(frame.view.texture()) {
                    if let Err(e) = self.registry.publish_view(
                        self.id,
                        frame.view.clone(),
                        frame.size,
                        frame.view.texture().format(),
                        wgpu::FilterMode::Linear,
                    ) {
                        tracing_warn(&format!("preview: {e}"));
                        return None;
                    }
                    self.live_texture = Some(frame.view.texture().clone());
                    self.target_shown = false;
                }
                self.rect = Some(frame.rect);
                self.direct_source = Some(source);
                self.live_generation = self.live_generation.wrapping_add(1);
                // Viewer timing (`--log bae_ui_motion::viewer=debug`).
                tracing::debug!(
                    target: "bae_ui_motion::viewer",
                    "shows a live frame ({}x{})",
                    frame.size[0],
                    frame.size[1]
                );
                self.sampled = None;
                self.pending_pixel = None;
                self.shows_own();
                if let Some(session) = resources.get::<crate::session::SharedSession>() {
                    let mut s = session.lock();
                    s.channel_frame = frame.channels;
                    if let Some(elapsed) = frame.render_time {
                        s.frame_render_time = Some(elapsed);
                    }
                }
            }
            if measure_layer_times
                && let Some((comp, times)) = frame.layer_times
                && let Some(session) = resources.get::<crate::session::SharedSession>()
            {
                let mut s = session.lock();
                s.layer_times.retain(|layer, _| !comp.is_prefix_of(layer));
                s.layer_times.extend(times);
            }
        }
        self.earlier()
    }

    /// Show Snapshot: the picture of snapshot `slot`, to show instead of the
    /// frame.
    pub fn show_snapshot(&mut self, slot: usize) -> Option<PreviewImage> {
        let (texture, rect, _) = self.snapshots.get(slot)?.as_ref()?;
        // In a viewport of its own: the frame stays in this one's.
        let id = match &self.snapshot_shown {
            Some((id, published)) if published == texture => *id,
            other => {
                let new = || self.registry.create("snapshot");
                let id = other.as_ref().map_or_else(new, |(id, _)| *id);
                (self.registry)
                    .publish(id, texture, wgpu::FilterMode::Linear)
                    .ok()?;
                self.snapshot_shown = Some((id, texture.clone()));
                id
            }
        };
        Some(PreviewImage {
            viewport: id,
            handle: self.registry.display_handle(id)?,
            rect: *rect,
        })
    }

    /// The straight 8-bit RGBA average of the `n` × `n` texels of the
    /// published frame around comp point `p` (AE's paint eyedropper: 1, or 4
    /// with Ctrl/Cmd); `None` until that reading has arrived (a redraw is
    /// requested meanwhile).
    pub fn sample(&mut self, p: [f64; 2], n: u32, repaint: &egui::Context) -> Option<[u8; 4]> {
        let (texture, rect) = self.shown_texture()?;
        let (w, h) = (texture.width(), texture.height());
        let n = n.clamp(1, w.min(h).max(1));
        let (rw, rh) = (f64::from(rect.x1 - rect.x0), f64::from(rect.y1 - rect.y0));
        if rw <= 0.0 || rh <= 0.0 {
            return None;
        }
        let at = |v: f64, size: u32| (v * f64::from(size)).max(0.0) as u32;
        let x = at((p[0] - f64::from(rect.x0)) / rw, w);
        let y = at((p[1] - f64::from(rect.y0)) / rh, h);
        let key = (
            x.saturating_sub(n / 2).min(w - n),
            y.saturating_sub(n / 2).min(h - n),
            n,
            self.last
                .map_or(0, |k| k.0 ^ u64::from(k.2[0]) ^ (u64::from(k.2[1]) << 32)),
        );
        if let Some((k, pending)) = &self.pending_sample {
            self.gpu.poll();
            let k = *k;
            if let Some(result) = pending.try_finish() {
                self.pending_sample = None;
                if k == key
                    && let Ok(image) = result
                {
                    let mut sum = [0u32; 4];
                    for j in 0..n {
                        for i in 0..n {
                            for (s, c) in sum.iter_mut().zip(image.pixel(i, j)) {
                                *s += u32::from(*c);
                            }
                        }
                    }
                    let count = n * n;
                    let a = (sum[3] + count / 2) / count;
                    // Premultiplied in the frame: straight colour of the average.
                    let straight = |s: u32| {
                        ((s + count / 2) / count * 255 + a / 2)
                            .checked_div(a)
                            .unwrap_or(0)
                            .min(255) as u8
                    };
                    return Some([
                        straight(sum[0]),
                        straight(sum[1]),
                        straight(sum[2]),
                        a as u8,
                    ]);
                }
            } else {
                repaint.request_repaint_after(std::time::Duration::from_millis(8));
                return None;
            }
        }
        let region = bae_gpu::transfer::TextureRegion {
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: key.0,
                y: key.1,
                z: 0,
            },
            size: wgpu::Extent3d {
                width: n,
                height: n,
                depth_or_array_layers: 1,
            },
        };
        let mut encoder =
            self.gpu
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("bae-ui-motion.paint-sample"),
                });
        let readback =
            bae_gpu::transfer::TextureReadback::record(&self.gpu, &mut encoder, &texture, region)
                .ok()?;
        self.gpu.queue().submit([encoder.finish()]);
        self.pending_sample = Some((key, readback.map()));
        repaint.request_repaint_after(std::time::Duration::from_millis(8));
        None
    }

    /// Straight (unpremultiplied) 8-bit RGBA of the published frame at comp
    /// point `p`, transparent outside the image. Starts at most one readback
    /// at a time and requests a redraw when the requested texel is pending;
    /// until it arrives, the previous reading.
    pub fn pixel(&mut self, p: [f64; 2], repaint: &egui::Context) -> Option<[u8; 4]> {
        let (texture, rect) = self.shown_texture()?;
        let (w, h) = (texture.width(), texture.height());
        let (rw, rh) = (f64::from(rect.x1 - rect.x0), f64::from(rect.y1 - rect.y0));
        if rw <= 0.0 || rh <= 0.0 {
            return None;
        }
        let u = (p[0] - f64::from(rect.x0)) / rw;
        let v = (p[1] - f64::from(rect.y0)) / rh;
        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
            return Some([0; 4]);
        }
        let texel = (
            ((u * f64::from(w)) as u32).min(w - 1),
            ((v * f64::from(h)) as u32).min(h - 1),
            self.last
                .map_or(0, |k| k.0 ^ u64::from(k.2[0]) ^ (u64::from(k.2[1]) << 32)),
        );
        if let Some((key, pending)) = &self.pending_pixel {
            self.gpu.poll();
            if let Some(result) = pending.try_finish() {
                if let Ok(image) = result {
                    let linear = crate::display_color::extended_display()
                        == Some(crate::display_color::ExtendedDisplay::LinearSrgb);
                    let px = display_rgba8(&image, linear);
                    let a = px[3];
                    let straight = |c: u8| {
                        (u32::from(c) * 255 + u32::from(a) / 2)
                            .checked_div(u32::from(a))
                            .unwrap_or(0)
                            .min(255) as u8
                    };
                    self.sampled =
                        Some((*key, [straight(px[0]), straight(px[1]), straight(px[2]), a]));
                }
                self.pending_pixel = None;
            }
        }
        if let Some((t, c)) = self.sampled
            && t == texel
        {
            return Some(c);
        }
        repaint.request_repaint_after(std::time::Duration::from_millis(8));
        // While the new texel is read back, the last reading stands in (the
        // Info panel and the pen's mask colour follow the moving pointer).
        let last = self.sampled.map(|(_, c)| c);
        if self.pending_pixel.is_some() {
            return last;
        }
        let region = bae_gpu::transfer::TextureRegion {
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: texel.0,
                y: texel.1,
                z: 0,
            },
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        };
        let mut encoder =
            self.gpu
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("bae-ui-motion.info-pixel"),
                });
        let readback =
            bae_gpu::transfer::TextureReadback::record(&self.gpu, &mut encoder, &texture, region)
                .ok()?;
        self.gpu.queue().submit([encoder.finish()]);
        self.pending_pixel = Some((texel, readback.map()));
        last
    }

    #[cfg(test)]
    pub fn renderer(&mut self) -> &mut Renderer {
        &mut self.engine.renderer
    }

    #[cfg(test)]
    pub fn viewport(&self) -> ViewportTextureId {
        self.id
    }
}

impl Drop for GpuPreview {
    fn drop(&mut self) {
        self.registry.remove(self.id);
        self.release_snapshot();
    }
}

/// A copy of a picture, as it is once the GPU has done what was submitted.
fn copy_of(gpu: &GpuContext, texture: &wgpu::Texture) -> wgpu::Texture {
    let size = wgpu::Extent3d {
        width: texture.width(),
        height: texture.height(),
        depth_or_array_layers: 1,
    };
    let copy = gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("bae-ui-motion.snapshot"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: texture.format(),
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut encoder = (gpu.device()).create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("bae-ui-motion.snapshot"),
    });
    encoder.copy_texture_to_texture(texture.as_image_copy(), copy.as_image_copy(), size);
    gpu.queue().submit([encoder.finish()]);
    copy
}

fn tracing_warn(message: &str) {
    // Once per distinct message: the viewer calls this every frame.
    thread_local! {
        static LAST: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    }
    LAST.with(|l| {
        if *l.borrow() != message {
            tracing::warn!("{message}");
            *l.borrow_mut() = message.to_owned();
        }
    });
}

/// The first texel of a read-back viewer target as display RGBA8: as it is
/// for 8-bit targets; float targets (HDR previews) hold the window's
/// extended values (`linear`: linear sRGB, else sRGB-encoded), encoded back
/// (super-whites read as white).
fn display_rgba8(image: &bae_gpu::transfer::ImageData, linear: bool) -> [u8; 4] {
    let px = image.pixel(0, 0);
    if image.format != wgpu::TextureFormat::Rgba16Float {
        return [px[0], px[1], px[2], px[3]];
    }
    let half = |i: usize| half::f16::from_le_bytes([px[2 * i], px[2 * i + 1]]).to_f32();
    let a = half(3).clamp(0.0, 1.0);
    let encode = |c: f32| {
        // Premultiplied: encoded straight, then premultiplied again.
        let straight = if a > 0.0 { c / a } else { 0.0 };
        let v = if linear && straight > 0.003_130_8 {
            1.055 * straight.powf(1.0 / 2.4) - 0.055
        } else if linear {
            straight * 12.92
        } else {
            straight
        };
        (v.clamp(0.0, 1.0) * a * 255.0).round() as u8
    };
    [
        encode(half(0)),
        encode(half(1)),
        encode(half(2)),
        (a * 255.0).round() as u8,
    ]
}

/// The evaluated comp [`GpuPreview::frame`] renders: a frame that renders
/// on the live renderer's thread takes a shared one along as it is.
#[derive(Clone, Copy)]
enum CompRef<'a> {
    Borrowed(&'a EvaluatedComp),
    Shared(&'a Arc<EvaluatedComp>),
}

impl CompRef<'_> {
    fn get(&self) -> &EvaluatedComp {
        match self {
            Self::Borrowed(c) => c,
            Self::Shared(c) => c,
        }
    }

    /// For another thread: a copy only of a borrowed one.
    fn shared(&self) -> Arc<EvaluatedComp> {
        match self {
            Self::Borrowed(c) => Arc::new((*c).clone()),
            Self::Shared(c) => Arc::clone(c),
        }
    }
}

/// A comp, the project version and the effect table's generation: what
/// a look at the comp's effects holds for.
pub(crate) type CompKey = (bae_model::PrimPath, u64, Option<u64>);

/// The last comps (each with its project version and effect table) whose
/// effects were asked to get ready ([`GpuPreview::prepare_effects`]), and how
/// many times effects had let go of that then
/// ([`bae_render::effect::readiness_lost`]).
#[derive(Debug, Default)]
pub(crate) struct PrepareKey {
    keys: std::collections::VecDeque<CompKey>,
    readiness: u64,
}

/// Comps a [`PrepareKey`] remembers: switching between a few comps does not
/// look at each of them again.
const PREPARED_COMPS: usize = 8;

impl PrepareKey {
    /// Whether to look at the comp of `key` now: never while `busy`, then
    /// once for each comp, project version and effect table.
    pub(crate) fn due(&mut self, key: CompKey, busy: bool) -> bool {
        if busy || self.keys.contains(&key) {
            return false;
        }
        // An older version of this comp is not looked at again.
        self.keys.retain(|(comp, ..)| comp != &key.0);
        if self.keys.len() == PREPARED_COMPS {
            self.keys.pop_front();
        }
        self.keys.push_back(key);
        self.readiness = bae_render::effect::readiness_generation();
        true
    }

    /// The comp of `key` counts as looked at in `key`'s project version when
    /// it was in an older one of which `unchanged` says that the edits since
    /// cannot change what the look found.
    pub(crate) fn carry_over(&mut self, key: &CompKey, unchanged: impl FnOnce(u64) -> bool) {
        if let Some(k) = self
            .keys
            .iter_mut()
            .find(|k| k.0 == key.0 && k.2 == key.2 && k.1 != key.1)
            && unchanged(k.1)
        {
            k.1 = key.1;
        }
    }

    /// The user came back ([`Presence`]): the comps are looked at again if
    /// effects let go of what they had ready since (`readiness`).
    pub(crate) fn user_returned(&mut self, readiness: u64) {
        if readiness != self.readiness {
            self.keys.clear();
            self.readiness = readiness;
        }
    }
}

/// The user is away after this long without pointer or keyboard input.
pub(crate) const AWAY: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// Whether the user came back to the window: the first pointer or keyboard
/// input after [`AWAY`] without, the window focused again, or the first
/// frame after [`AWAY`] without any (an app idle behind others draws
/// none, not even when it loses the focus).
#[derive(Debug, Default)]
pub(crate) struct Presence {
    last_input: Option<std::time::Instant>,
    last_frame: Option<std::time::Instant>,
    focused: bool,
}

impl Presence {
    /// This frame's input (`input`: pointer or keys) and focus at `now`:
    /// whether the user just came back.
    pub(crate) fn returned(&mut self, now: std::time::Instant, input: bool, focused: bool) -> bool {
        let away = |t: Option<std::time::Instant>| {
            t.is_some_and(|t| now.saturating_duration_since(t) >= AWAY)
        };
        let back =
            (input && away(self.last_input)) || (focused && !self.focused) || away(self.last_frame);
        if focused != self.focused || back {
            tracing::debug!(
                target: "bae_ui_motion::viewer",
                "presence: focused {} -> {focused}, input {input}, since input {:?}, since frame {:?}, back {back}",
                self.focused,
                self.last_input.map(|t| now.saturating_duration_since(t)),
                self.last_frame.map(|t| now.saturating_duration_since(t)),
            );
        }
        if input {
            self.last_input = Some(now);
        }
        self.last_frame = Some(now);
        self.focused = focused;
        back
    }
}

#[cfg(test)]
mod hdr_tests {
    use super::*;

    /// Leaving HDR keeps the comp size, but the renderer replaces the float target.
    #[test]
    fn viewer_republishes_after_leaving_hdr_at_the_same_size() {
        check_hdr_transition(false);
    }

    #[test]
    fn viewer_republishes_after_an_incomplete_first_frame() {
        check_hdr_transition(true);
    }

    fn check_hdr_transition(incomplete_first: bool) {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let registry = Arc::new(ViewportTextureRegistry::new());
        let mut preview = GpuPreview::with(gpu.clone(), registry.clone());
        let id = preview.viewport();
        registry.set_display_handle(id, Some(1));

        // Start with a float frame without changing the process-wide display mode.
        preview.target = Some(OutputTarget::with_format(
            gpu.device(),
            [40, 24],
            wgpu::TextureFormat::Rgba16Float,
        ));
        preview.rect = Some(IRect::from_size(40, 24));
        preview.image().unwrap();
        let original = registry.get(id).unwrap();
        assert_eq!(original.format, wgpu::TextureFormat::Rgba16Float);

        if incomplete_first {
            let previous = original.view.texture();
            let reused = preview.target.take().unwrap();
            preview.incomplete_frame(Some(previous), reused).unwrap();
            assert_eq!(preview.target.take().unwrap().view().texture(), previous);

            let replacement = OutputTarget::new(gpu.device(), [40, 24]);
            preview
                .incomplete_frame(Some(previous), replacement)
                .unwrap();
            assert!(preview.target.is_none());
            assert_eq!(registry.get(id).unwrap().view.texture(), previous);
        }

        let mut builder = bae_render::fixture::SceneBuilder::new();
        let comp = builder
            .comp(
                "main",
                40,
                24,
                bae_model::FrameRate::FPS_30,
                Time::ONE_SECOND,
            )
            .unwrap();
        let stage = builder.into_stage();
        let frame = bae_anim::evaluate_comp(&stage, &comp, Time::ZERO).unwrap();
        preview
            .frame(&Resources::new(), &stage, &frame, [1; 2], None, false)
            .unwrap();
        let published = registry.get(id).unwrap();
        assert_eq!(published.format, wgpu::TextureFormat::Rgba8Unorm);
        assert_eq!(published.view.texture(), &preview.output().unwrap().0);
    }

    /// Frames drawn one after another keep the renderer's working textures
    /// for the next frame (as playback's worker does); once they stop for
    /// [`RENDERS_STOPPED`], the textures go back to the budgets.
    #[test]
    fn successive_frames_render_continuously_until_they_stop() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let registry = Arc::new(ViewportTextureRegistry::new());
        let mut preview = GpuPreview::with(gpu.clone(), registry.clone());
        let pause = || std::thread::sleep(RENDERS_STOPPED + std::time::Duration::from_millis(20));
        preview.starting_render();
        assert!(!preview.continuous(), "a single frame");
        preview.starting_render();
        preview.starting_render();
        assert!(preview.continuous(), "frames following one another");
        pause();
        preview.end_continuous_if_idle();
        assert!(!preview.continuous(), "frames stopped");
        preview.starting_render();
        assert!(!preview.continuous(), "the first frame of the next run");
        preview.starting_render();
        assert!(preview.continuous());

        // Drawing a frame goes through it, and a frame later than the pause
        // ends it first (the viewer also asks every UI frame).
        registry.set_display_handle(preview.viewport(), Some(1));
        let mut builder = bae_render::fixture::SceneBuilder::new();
        let comp = builder
            .comp(
                "main",
                40,
                24,
                bae_model::FrameRate::FPS_30,
                Time::ONE_SECOND,
            )
            .unwrap();
        let stage = builder.into_stage();
        let evaluated = bae_anim::evaluate_comp(&stage, &comp, Time::ZERO).unwrap();
        pause();
        let before = preview.last_render;
        preview.frame(&Resources::new(), &stage, &evaluated, [1; 2], None, false);
        assert_ne!(preview.last_render, before, "the frame was not drawn");
        assert!(!preview.continuous(), "a frame after a pause");
    }

    /// The Info panel reads a float (HDR) frame as the 8-bit display values
    /// it shows in SDR: linear mid grey reads 188 (sRGB-encoded), a
    /// super-white reads white.
    #[test]
    fn float_frames_read_as_display_values() {
        let image = |rgba: [f32; 4]| bae_gpu::transfer::ImageData {
            width: 1,
            height: 1,
            format: wgpu::TextureFormat::Rgba16Float,
            bytes_per_row: 8,
            data: rgba
                .iter()
                .flat_map(|v| half::f16::from_f32(*v).to_le_bytes())
                .collect(),
        };
        let grey = display_rgba8(&image([0.5, 0.5, 0.5, 1.0]), true);
        let white = display_rgba8(&image([2.0, 2.0, 2.0, 1.0]), true);
        assert!(grey[0].abs_diff(188) <= 1, "{grey:?}");
        assert_eq!(white, [255; 4]);
    }
}

#[cfg(test)]
mod frames_tests {
    use super::*;

    /// An effect that looks at the comp's layers (an AE plug-in) is told the
    /// same of them in the viewer as in a frame on its own.
    #[test]
    fn the_viewer_says_all_of_the_layers() {
        let mut scene = bae_render::fixture::SceneBuilder::new();
        let rate = bae_model::FrameRate::FPS_30;
        let comp = scene.comp("main", 40, 24, rate, Time::ONE_SECOND).unwrap();
        let red = [1.0, 0.0, 0.0, 1.0];
        scene
            .solid_layer(&comp, "red", red, [40, 24], [0.0; 2])
            .unwrap();
        let stage = scene.into_stage();
        let mut evaluator = bae_render::AnimEvaluator::new(None);
        let rc = bae_render::CompEvaluator::evaluate(&mut evaluator, &stage, &comp, Time::ZERO);
        let rc = rc.unwrap();
        let frames = SampledFrames {
            inner: bae_render::eval::EvaluatorFrames {
                stage: &stage,
                evaluator: &mut evaluator,
            },
            sampled: false,
            ahead: &[],
            soon: None,
        };
        let told = bae_render::graph::scene_layers(
            &rc,
            Some(&frames),
            bae_render::effect::LayerDetail::Trees,
        );
        assert!(told[0].facts.as_ref().unwrap().source.is_some());
        assert!(told[0].tree.is_some());
        let own = bae_render::graph::scene_layers(
            &rc,
            Some(&frames.inner),
            bae_render::effect::LayerDetail::Trees,
        );
        assert_eq!(told, own);
    }
}
