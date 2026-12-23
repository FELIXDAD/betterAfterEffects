//! Adapter from workstream 03's evaluator (`bae-anim`) to the renderer's input.
//!
//! `bae_anim::Evaluator` does the animation work (AE easing, spatial paths,
//! parenting, layer time, time remapping, later expressions); this module maps
//! its [`EvaluatedComp`] onto [`RenderComp`]: world matrices become 2D affines
//! (and stay 4×4 for 3D layers), the active camera and enabled lights are
//! collected, motion-blurred layers are sampled at 03's shutter times, sources
//! are resolved (solid assets, footage files; nested comps arrive already
//! evaluated at their mapped time), tokens become enums.

use std::path::PathBuf;
use std::sync::Arc;

use std::hash::{Hash, Hasher};

use bae_anim::{
    CameraState, EvaluatedComp, EvaluatedLayer, EvaluatedPrim, Evaluator, FrameBlending,
    LayerSource, LightState,
};
use bae_model::{LayerKind, PrimPath, Stage, StageEvent, Time};
use glam::{DAffine2, DMat4, DVec2};
use rustc_hash::FxHasher;

use crate::assets::AssetFiles;
use crate::blend::{BlendMode, MaskMode, TrackMatteMode};
use crate::camera::Camera;
use crate::error::RenderError;
use crate::eval::CompEvaluator;
use crate::graph::MAX_DEPTH;
use crate::input::{
    CustomContent, FootageRef, FrameBlend, LayerContent, RenderComp, RenderEffect, RenderLayer,
    RenderMask, TrackMatte, hash_value,
};
use crate::light::{Falloff, Light, LightKind, Material, ShadowMode};
use crate::motion::{CompMotionBlur, LayerSample};
use crate::request::RenderPurpose;

#[cfg(feature = "media")]
mod preview_audio;

/// Prepare the audio spectrum's FFT alongside its GPU pipeline on the effects worker.
pub fn prewarm_audio_analysis() {
    #[cfg(feature = "media")]
    bae_media::visual_audio::SpectrumPlans::prewarm();
}

#[derive(Clone, Copy, Debug, Default)]
struct NestedSwitches {
    quality: bae_anim::LayerQuality,
    effects_off: bool,
    /// Frame blending for a nested comp's footage, set by the comps and
    /// pre-comp layers above; `None`: the comp's own Enable Frame Blending.
    frame_blending: Option<bool>,
}

impl NestedSwitches {
    fn through(self, comp: &EvaluatedComp, layer: &EvaluatedLayer) -> Self {
        Self {
            quality: self.quality.min(layer.switches.quality),
            effects_off: self.effects_off || !layer.switches.effects,
            // Measured in AE 26.2: nested footage blends when the comp above
            // enables frame blending or the pre-comp layer's switch is on
            // (also with that comp's switch off); the nested comp's own
            // switch does not count. A pre-comp's frames are never mixed.
            frame_blending: Some(
                self.frame_blending(comp) || layer.switches.frame_blending != FrameBlending::Off,
            ),
        }
    }

    /// Whether `comp`'s footage layers with the switch on blend.
    fn frame_blending(self, comp: &EvaluatedComp) -> bool {
        self.frame_blending.unwrap_or(comp.frame_blending)
    }
}

/// Which proxies a conversion draws (AE Render Settings ▸ Proxy Use).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProxyUse {
    /// Use No Proxies (renders, unless their settings say otherwise).
    #[default]
    None,
    /// Use Comp Proxies Only: comps' proxies, on or off.
    CompsOnly,
    /// Use All Proxies: every proxy, on or off.
    All,
    /// Current Settings: the proxies that are on (previews).
    Current,
}

/// [`CompEvaluator`] backed by `bae_anim::Evaluator` (keeps compiled comps across
/// frames; forward [`StageEvent`]s to [`CompEvaluator::invalidate`]).
#[derive(Debug)]
pub struct AnimEvaluator {
    #[cfg(feature = "media")]
    audio_windows: bae_media::visual_audio::AudioWindows,
    #[cfg(feature = "media")]
    spectrum_plans: bae_media::visual_audio::SpectrumPlans,
    #[cfg(feature = "media")]
    preview_audio: Option<preview_audio::PreviewAudio>,
    inner: Evaluator,
    frame_reads: Option<bae_anim::FrameReads>,
    scalar_tracks: crate::parameter_track::TrackCache,
    attributes: AttributeCache,
    assets: AssetFiles,
    purpose: RenderPurpose,
    propagate_switches: bool,
    proxies: ProxyUse,
    warnings: Vec<String>,
    /// Shape and text layers' content of the previous conversion, by layer:
    /// reused while what the provider draws is unchanged, so a layer that only
    /// moves costs no deep clone, hash or JSON per frame. Swept after each
    /// top-level conversion.
    customs: rustc_hash::FxHashMap<PrimPath, (CustomContent, bool)>,
    /// [`font_revision`] when `customs` were made.
    fonts: u64,
    /// The layer converted with its content though it is not between its in and out
    /// points ([`CompEvaluator::evaluate_showing`]).
    shown: Option<PrimPath>,
}

/// Bumped when the fonts text can use change ([`fonts_changed`]).
static FONT_REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The installed fonts or a project's fonts changed: text layers are laid
/// out and drawn again (their content hashes change).
pub fn fonts_changed() {
    FONT_REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

fn assumed_rate(stage: &Stage, item: &PrimPath) -> Option<bae_model::asset::AssumedRate> {
    bae_model::asset::AssumedRate::of(&stage.prim(item)?)
}

/// How long `comp` is in whole frames, as AE's comps are.
fn whole_frames(comp: &EvaluatedComp) -> Time {
    let rate = comp.frame_rate;
    let half = Time(rate.frame_duration().0 / 2);
    rate.snap(comp.duration.saturating_add(half))
}

fn font_revision() -> u64 {
    FONT_REVISION.load(std::sync::atomic::Ordering::Relaxed)
}

impl AnimEvaluator {
    /// An evaluator whose footage paths resolve against `base_dir` (the
    /// project's directory).
    pub fn new(base_dir: Option<PathBuf>) -> Self {
        Self {
            #[cfg(feature = "media")]
            audio_windows: Default::default(),
            #[cfg(feature = "media")]
            spectrum_plans: Default::default(),
            #[cfg(feature = "media")]
            preview_audio: None,
            inner: Evaluator::new(),
            frame_reads: None,
            scalar_tracks: Default::default(),
            attributes: AttributeCache::default(),
            assets: AssetFiles::new(base_dir),
            purpose: RenderPurpose::Final,
            propagate_switches: true,
            proxies: ProxyUse::None,
            warnings: Vec::new(),
            customs: rustc_hash::FxHashMap::default(),
            fonts: font_revision(),
            shown: None,
        }
    }

    /// Uses `assets` to find footage files.
    #[must_use]
    pub fn with_assets(mut self, assets: AssetFiles) -> Self {
        self.assets = assets;
        self
    }

    /// Finds footage files with `assets` from now on.
    pub fn set_assets(&mut self, assets: AssetFiles) {
        self.assets = assets;
    }

    /// Preview conversion, including nested comps, must never probe the filesystem.
    pub fn set_preview_files(&mut self, files: Arc<std::collections::HashMap<PrimPath, PathBuf>>) {
        self.assets.set_preview_files(files);
    }

    /// Preview or final (guide layers render only in a top-level preview).
    #[must_use]
    pub fn with_purpose(mut self, purpose: RenderPurpose) -> Self {
        self.purpose = purpose;
        // AE previews draw every proxy that is on; renders none by default.
        if purpose == RenderPurpose::Preview {
            self.proxies = ProxyUse::Current;
        }
        self
    }

    /// Which proxies to draw (Render Settings ▸ Proxy Use).
    pub fn set_proxy_use(&mut self, proxies: ProxyUse) {
        self.proxies = proxies;
    }

    /// The proxy of `item` to draw and its file, when proxies of its kind are
    /// used, it has one (that is on, for Current Settings) and the file is there (else the original
    /// is drawn, with a warning).
    fn proxy_for(
        &mut self,
        stage: &Stage,
        item: &PrimPath,
        comp: bool,
    ) -> Option<(PrimPath, Option<PathBuf>)> {
        let proxy = match self.proxies {
            ProxyUse::None => return None,
            ProxyUse::CompsOnly if !comp => return None,
            ProxyUse::Current => bae_model::asset::proxy_in_use(stage, item)?,
            ProxyUse::CompsOnly | ProxyUse::All => bae_model::asset::proxy_of(stage, item)?,
        };
        let view = stage.prim(&proxy)?;
        match self.assets.file(&view) {
            Ok(Some(file)) => Some((proxy, Some(file))),
            _ => {
                self.warn(format!(
                    "{item}: the proxy file is missing; the original is used"
                ));
                None
            }
        }
    }

    /// Footage drawing `proxy` (with `file`) for `item` at `size` from
    /// `source_time`.
    fn proxy_footage(
        stage: &Stage,
        item: &PrimPath,
        proxy: PrimPath,
        file: Option<PathBuf>,
        size: [u32; 2],
        item_time: Time,
    ) -> FootageRef {
        let view = stage.prim(&proxy);
        let source_time = match (stage.prim(item), &view) {
            (Some(item), Some(view)) => bae_model::asset::proxy_time(&item, view, item_time),
            _ => item_time,
        };
        let kind = view
            .as_ref()
            .and_then(|v| v.value("kind").and_then(|k| k.as_str().map(str::to_owned)));
        FootageRef {
            name: crate::input::item_name_of(stage, item),
            file_revision: view.as_ref().map_or(0, bae_model::asset::file_revision),
            psd_layer: None,
            file,
            size: (size[0] > 0 && size[1] > 0).then_some(size),
            source_time,
            alphabetical: view.as_ref().is_some_and(|v| {
                v.value("sequence:pattern")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| s.starts_with("*."))
            }),
            range: view.as_ref().and_then(bae_model::asset::sequence_range),
            sequence: (kind.as_deref() == Some("sequence")).then(|| {
                match view.as_ref().and_then(|v| v.value("frame_rate")) {
                    Some(bae_model::Value::FrameRate(rate)) => *rate,
                    _ => bae_model::FrameRate::FPS_30,
                }
            }),
            blend: None,
            pass: view
                .as_ref()
                .and_then(|v| crate::input::InPass::of(v, source_time)),
            proxy_of: Some(item.clone()),
            color: crate::input::FootageColor::of(stage, &proxy),
            asset: proxy,
        }
    }

    /// Apply composition switches recursively when rendering nested comp instances.
    pub fn set_nested_switches(&mut self, enabled: bool) {
        self.propagate_switches = enabled;
    }

    /// Drops compiled animation when the caller observed edits without individual stage events.
    pub fn clear_compiled(&mut self) {
        self.inner.clear();
        self.attributes = AttributeCache::default();
        #[cfg(feature = "media")]
        if let Some(preview) = &mut self.preview_audio {
            preview.composition = None;
        }
    }

    /// Prepare the interactive viewer's audio decoders and FFT plans on one worker.
    pub fn prepare_preview_audio(&mut self, _repaint: impl Fn() + Send + 'static) {
        #[cfg(feature = "media")]
        {
            self.preview_audio = Some(preview_audio::PreviewAudio::new(
                self.assets.clone(),
                _repaint,
            ));
        }
    }

    /// The current frame uses a decoder which is still opening in the background.
    pub fn audio_preparation_pending(&self) -> bool {
        #[cfg(feature = "media")]
        if let Some(preview) = &self.preview_audio {
            return preview.pending;
        }
        false
    }

    /// Evaluates with uncommitted values (a value drag in a panel):
    /// [`bae_anim::Evaluator::set_overrides`]. Motion blur samples and effects
    /// reading other frames see them too.
    pub fn set_overrides(&mut self, overrides: Vec<bae_anim::AttrOverride>) {
        self.inner.set_overrides(overrides);
    }

    fn warn(&mut self, message: String) {
        if !self.warnings.contains(&message) {
            self.warnings.push(message);
        }
    }

    fn eval(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        time: Time,
        depth: usize,
    ) -> Result<RenderComp, RenderError> {
        if depth > MAX_DEPTH {
            return Err(RenderError::Cycle {
                path: comp.clone(),
                max: MAX_DEPTH,
            });
        }
        let ec = self
            .inner
            .evaluate_comp(stage, comp, time)
            .map_err(|e| RenderError::Other(format!("{comp}: {e}")))?;
        self.convert(stage, &ec, depth)
    }

    /// Converts one evaluated comp (nested comps are evaluated on demand).
    pub fn convert(
        &mut self,
        stage: &Stage,
        ec: &EvaluatedComp,
        depth: usize,
    ) -> Result<RenderComp, RenderError> {
        self.convert_nested(stage, ec, depth, NestedSwitches::default(), &[], false)
    }

    /// Convert a playback frame, adding reads from every nested shutter
    /// sample to the trace already collected at the frame's center.
    pub fn convert_traced(
        &mut self,
        stage: &Stage,
        ec: &EvaluatedComp,
        reads: &mut bae_anim::FrameReads,
    ) -> Result<RenderComp, RenderError> {
        self.frame_reads = Some(std::mem::take(reads));
        let result = self.convert(stage, ec, 0);
        *reads = self.frame_reads.take().expect("trace installed");
        result
    }

    /// `instance`: the pre-comp layers whose Essential Properties override
    /// `ec`'s values, with their layer times (they apply to the motion-blur
    /// samples too; [`bae_anim::Evaluator::evaluate_local`]). `joined`: the
    /// layer showing it has Collapse Transformations on.
    fn convert_nested(
        &mut self,
        stage: &Stage,
        ec: &EvaluatedComp,
        depth: usize,
        inherited: NestedSwitches,
        instance: &[(&PrimPath, Time)],
        joined: bool,
    ) -> Result<RenderComp, RenderError> {
        #[cfg(feature = "media")]
        if depth == 0
            && let Some(preview) = &mut self.preview_audio
        {
            preview.begin(stage, ec);
        }
        if depth == 0 && self.fonts != font_revision() {
            self.fonts = font_revision();
            self.customs.clear();
        }
        for e in &ec.errors {
            self.warn(format!("{}.{}: {}", e.prim, e.attr, e.message));
        }
        let mut rc = RenderComp {
            path: ec.path.clone(),
            time: ec.time,
            width: ec.width,
            height: ec.height,
            pixel_aspect: ec.pixel_aspect,
            frame_rate: ec.frame_rate,
            background: ec.bg_color.map(|v| v as f32),
            shutter: [ec.motion_blur.shutter_angle, ec.motion_blur.shutter_phase],
            layers: Vec::with_capacity(ec.layers.len()),
            camera: active_camera(ec),
            lights: comp_lights(ec).to_vec(),
            motion_blur: None,
            working_space: crate::input::project_working_space(stage),
            placed: false,
            merged: Vec::new(),
        };
        // AE's Draft 3D (AE-CMP-409): previews of a comp with the switch on
        // draw its 3D layers unlit, without shadows or depth of field; renders
        // never change.
        if self.purpose == RenderPurpose::Preview && draft_3d(stage, &ec.path) {
            rc.lights.clear();
            if let Some(camera) = rc.camera.as_mut() {
                camera.depth_of_field = false;
            }
        }
        // A nested comp's layers blur by their own switches and its Enable
        // Motion Blur, whatever the pre-comp layer and the comp around it have
        // (AE 26.2.1, in the viewer and the render queue).
        let (blur, mut mask_motion) = self.motion_samples(stage, ec, instance)?;
        let mut samples = match blur {
            Some((mb, samples)) => {
                rc.motion_blur = Some(Arc::new(mb));
                samples
            }
            None => Vec::new(),
        };
        for (i, layer) in ec.layers.iter().enumerate() {
            let mut out = self.layer(stage, ec, layer, depth, inherited)?;
            if let Some(s) = samples.get_mut(i) {
                out.motion_samples = std::mem::take(s).into();
            }
            // Layer > Mask > Motion Blur: the mask paths across the shutter.
            if let Some(masks) = mask_motion.get_mut(i) {
                for (path, shapes) in masks.drain(..) {
                    if let Some(m) = out.masks.iter_mut().find(|m| m.path == path) {
                        m.motion = shapes;
                    }
                }
            }
            rc.layers.push(out);
        }
        rc.photoshop_clipping_visibility(stage);
        // Layers that cannot show in this frame (outside their in/out points,
        // hidden, not a parent or an active layer's matte): the frame does not
        // depend on their content (cache invalidation, `RenderLayer::inert`).
        let parents: Vec<usize> = ec.layers.iter().filter_map(|l| l.parent).collect();
        let mut mattes: Vec<usize> = rc
            .layers
            .iter()
            .filter(|l| l.active)
            .filter_map(|l| l.track_matte.map(|m| m.layer))
            .collect();
        // Environment lights read their source layer even when it is hidden.
        mattes.extend(rc.lights.iter().filter_map(|l| Some(l.environment?.layer)));
        for (i, l) in rc.layers.iter_mut().enumerate() {
            l.inert = !(l.active && l.visible) && !parents.contains(&i) && !mattes.contains(&i);
        }
        // A collapsed pre-comp's own ones are drawn with it.
        if !joined {
            let samples = self.inner.image_samples().cloned();
            let reads = &mut self.frame_reads;
            crate::collapse::collapse_precomps(
                &mut rc,
                &|layer| samples.as_ref().is_some_and(|s| s.reads(layer)),
                &mut |layer, comp| {
                    if let Some(reads) = reads {
                        reads.sample_layer(&layer.path, layer.time);
                        reads.sample_comp(&comp.path, comp.time);
                    }
                },
            );
        }
        if depth == 0 {
            self.customs.retain(|_, (_, used)| std::mem::take(used));
        }
        Ok(rc)
    }

    /// The comp evaluated at its motion-blur sample times (AE-ANI-103): 03 puts
    /// the times on every blurred layer (both switches on); all layers of a comp
    /// share them. Returns the comp's samples and, per layer, its placement at
    /// each time (empty for layers that are not blurred); and, per layer, the
    /// paths of its masks whose own animation is blurred (Layer > Mask >
    /// Motion Blur, AE-CMP-046: Same As Layer with the layer's switch, On with
    /// the comp's alone) at those times, for masks that move in the shutter.
    #[allow(clippy::type_complexity)]
    fn motion_samples(
        &mut self,
        stage: &Stage,
        ec: &EvaluatedComp,
        instance: &[(&PrimPath, Time)],
    ) -> Result<
        (
            Option<(CompMotionBlur, Vec<Vec<LayerSample>>)>,
            Vec<Vec<(PrimPath, Vec<bae_model::BezierPath>)>>,
        ),
        RenderError,
    > {
        let blurred = |l: &EvaluatedLayer| {
            l.active
                && !l.motion_blur_times.is_empty()
                && !matches!(
                    l.kind,
                    LayerKind::Camera | LayerKind::Light | LayerKind::Audio
                )
        };
        let blurs_mask = |l: &EvaluatedLayer, m: &bae_anim::EvaluatedMask| match m.motion_blur {
            bae_anim::MaskMotionBlur::SameAsLayer => blurred(l),
            bae_anim::MaskMotionBlur::On => {
                ec.motion_blur.enabled
                    && l.active
                    && !matches!(
                        l.kind,
                        LayerKind::Camera | LayerKind::Light | LayerKind::Audio
                    )
            }
            bae_anim::MaskMotionBlur::Off => false,
        };
        let layer_times = ec
            .layers
            .iter()
            .find(|l| blurred(l))
            .map(|l| l.motion_blur_times.clone());
        // Blurred layers of a collapsed pre-comp move with it, whatever its
        // own switch says.
        let carries: Vec<bool> = ec
            .layers
            .iter()
            .map(|l| ec.motion_blur.enabled && carries_blur(l))
            .collect();
        let any_layer = layer_times.is_some() || carries.contains(&true);
        let masks_wanted = ec
            .layers
            .iter()
            .any(|l| l.masks.iter().any(|m| blurs_mask(l, m)));
        let Some(times) = layer_times.or_else(|| {
            (any_layer || masks_wanted).then(|| {
                ec.motion_blur
                    .sample_times(ec.time, ec.frame_rate, ec.motion_blur.samples.max(1))
            })
        }) else {
            return Ok((None, Vec::new()));
        };
        let mut mask_paths: Vec<Vec<(PrimPath, Vec<bae_model::BezierPath>)>> = ec
            .layers
            .iter()
            .map(|l| {
                l.masks
                    .iter()
                    .filter(|m| blurs_mask(l, m))
                    .map(|m| (m.path.clone(), Vec::with_capacity(times.len())))
                    .collect()
            })
            .collect();
        let mut layers: Vec<Vec<LayerSample>> = vec![Vec::new(); ec.layers.len()];
        let mut cameras = Vec::with_capacity(times.len());
        let mut lights = Vec::with_capacity(times.len());
        for &t in &times {
            // Each child samples its own shutter when converted.
            let at = match &mut self.frame_reads {
                Some(reads) => self
                    .inner
                    .evaluate_local_traced(stage, &ec.path, t, instance, reads),
                None => self.inner.evaluate_local(stage, &ec.path, t, instance),
            }
            .map_err(|e| RenderError::Other(format!("{}: {e}", ec.path)))?;
            if at.layers.len() != ec.layers.len() {
                self.warn(format!(
                    "{}: layers changed between motion-blur samples",
                    ec.path
                ));
                return Ok((None, Vec::new()));
            }
            if let Some(reads) = &mut self.frame_reads {
                // The sampled placement includes the whole parent chain.
                // Only layers actually used by this shutter participate.
                let mut sampled = vec![false; at.layers.len()];
                for (i, l) in ec.layers.iter().enumerate() {
                    if !blurred(l)
                        && !carries[i]
                        && mask_paths[i].is_empty()
                        && !matches!(l.kind, LayerKind::Camera | LayerKind::Light)
                    {
                        continue;
                    }
                    let mut next = Some(i);
                    while let Some(j) = next {
                        if std::mem::replace(&mut sampled[j], true) {
                            break;
                        }
                        let layer = &at.layers[j];
                        reads.sample_layer(&layer.path, layer.layer_time);
                        next = layer.parent;
                    }
                }
            }
            for (i, wanted) in mask_paths.iter_mut().enumerate() {
                for (path, shapes) in wanted.iter_mut() {
                    if let Some(m) = at.layers[i].masks.iter().find(|m| &m.path == path) {
                        shapes.push(m.shape.clone());
                    }
                }
            }
            cameras.push(active_camera(&at));
            lights.push(comp_lights(&at));
            for (i, l) in ec.layers.iter().enumerate() {
                if blurred(l) || carries[i] {
                    let s = &at.layers[i];
                    layers[i].push(LayerSample {
                        transform: transform_2d(s),
                        matrix_3d: matrix_3d(s),
                    });
                }
            }
        }
        // Masks that do not move within the shutter draw once.
        for wanted in &mut mask_paths {
            wanted.retain(|(_, shapes)| shapes.len() > 1 && shapes.iter().any(|p| p != &shapes[0]));
        }
        let blur = any_layer.then_some((
            CompMotionBlur {
                times,
                cameras,
                lights,
                adaptive_limit: ec.motion_blur.adaptive_limit,
            },
            layers,
        ));
        Ok((blur, mask_paths))
    }

    fn layer(
        &mut self,
        stage: &Stage,
        ec: &EvaluatedComp,
        l: &EvaluatedLayer,
        depth: usize,
        inherited: NestedSwitches,
    ) -> Result<RenderLayer, RenderError> {
        let guide_ok = !l.switches.guide || (depth == 0 && self.purpose == RenderPurpose::Preview);
        let mut out = RenderLayer::new(l.path.clone(), LayerContent::None);
        // The render queue renders at Best Settings (every layer, nested
        // ones too, at Best); the Quality switches only change previews.
        // Advanced 3D extrudes 3D text and shape layers.
        out.extrusion = match (&l.geometry, ec.advanced_3d, l.switches.three_d) {
            (Some(g), true, true) => g.extrusion_depth,
            _ => 0.0,
        };
        out.bevel = l
            .geometry
            .as_ref()
            .filter(|_| out.extrusion > 0.0)
            .and_then(|g| {
                use crate::model::extrude::{Bevel, BevelStyle};
                let style = match g.bevel_style {
                    2 => BevelStyle::Angular,
                    3 => BevelStyle::Concave,
                    4 => BevelStyle::Convex,
                    _ => return None,
                };
                (g.bevel_depth > 0.0).then_some(Bevel {
                    style,
                    depth: g.bevel_depth,
                    hole_scale: g.hole_bevel_depth / 100.0,
                    inward: g.bevel_direction == 2,
                })
            });
        out.quality = match self.purpose {
            RenderPurpose::Final => bae_anim::LayerQuality::Best,
            _ => inherited.quality.min(l.switches.quality),
        };
        out.pixel_aspect = match &l.source {
            bae_anim::LayerSource::Asset { info, .. } => info.pixel_aspect,
            bae_anim::LayerSource::Comp {
                nested: Some(nested),
                ..
            } => nested.pixel_aspect,
            _ => ec.pixel_aspect,
        };
        let remapped = || stage.prim(&l.path)?.value("time_remap_enabled")?.as_bool();
        out.duration = match &l.source {
            bae_anim::LayerSource::Asset {
                info:
                    bae_anim::AssetInfo {
                        duration: Some(duration),
                        ..
                    },
                ..
            } if remapped() != Some(true) => *duration,
            bae_anim::LayerSource::Comp {
                nested: Some(nested),
                ..
            } if remapped() != Some(true) => whole_frames(nested),
            _ => whole_frames(ec),
        };
        out.ends = remapped() != Some(true)
            && match &l.source {
                bae_anim::LayerSource::Asset { info, .. } => info.duration.is_some(),
                bae_anim::LayerSource::Comp { nested, .. } => nested.is_some(),
                _ => false,
            };
        out.bicubic = l.switches.bicubic;
        out.continuous = l.switches.collapse_transformation;
        out.time = l.layer_time;
        out.start_time = l.timing.start_time;
        out.time_scale = l.timing.stretch_percent() / 100.;
        out.in_point = l.timing.in_point.min(l.timing.out_point);
        out.out_point = l.timing.out_point;
        out.active = l.active && guide_ok;
        out.visible = l.visible;
        out.adjustment = l.switches.adjustment || l.kind == LayerKind::Adjustment;
        out.transform = transform_2d(l);
        out.matrix_3d = matrix_3d(l);
        out.world_3d = match (&l.kind, &l.camera) {
            (LayerKind::Camera, Some(c)) => Some(c.world_matrix),
            (LayerKind::Light, _) => Some(l.world_matrix),
            _ => None,
        };
        if out.matrix_3d.is_some()
            && let Some(m) = &l.material
        {
            out.material = material(m, ec.advanced_3d);
        }
        out.opacity = l.opacity.clamp(0.0, 1.0) as f32;
        out.blend_mode = BlendMode::from_token(&l.blend_mode).unwrap_or_else(|| {
            self.warn(format!("{}: unknown blend mode `{}`", l.path, l.blend_mode));
            BlendMode::Normal
        });
        out.preserve_transparency = l.switches.preserve_transparency;
        out.track_matte = matte_mode(l.track_matte)
            .and_then(|mode| l.track_matte_layer.map(|layer| TrackMatte { layer, mode }));
        let shown = depth == 0 && self.shown.as_ref() == Some(&l.path);
        if out.active || shown {
            out.content = self.content(stage, ec, l, depth, inherited)?;
            for read in &l.read_precomps {
                let Some(r) = ec.layers.iter().find(|r| r.path == read.layer) else {
                    continue;
                };
                let switches = if self.propagate_switches {
                    inherited.through(ec, r)
                } else {
                    NestedSwitches::default()
                };
                let rc = self.convert_nested(
                    stage,
                    &read.nested,
                    depth + 1,
                    switches,
                    &[(&r.path, r.layer_time), (&l.path, l.layer_time)],
                    false,
                )?;
                out.read_precomps.push((read.layer.clone(), Arc::new(rc)));
            }
            // A mask a text layer uses as its path does not mask (AE).
            let text_path = l.text_path.as_ref().map(|t| &t.mask);
            // Nor does one an effect is limited to (Compositing Options >
            // Masks), even with the effect switched off (AE 26.2.1).
            let limits = |m: &bae_anim::EvaluatedMask| {
                l.effects.iter().any(|e| e.mask.as_ref() == Some(&m.path))
            };
            let render_mask = |m: &bae_anim::EvaluatedMask| RenderMask {
                path: m.path.clone(),
                shape: m.shape.clone(),
                mode: MaskMode::from_token(&m.mode).unwrap_or_default(),
                inverted: m.inverted,
                opacity: m.opacity.clamp(0.0, 1.0) as f32,
                feather: m.feather.map(|v| v as f32),
                expansion: m.expansion as f32,
                linear_falloff: m.linear_falloff,
                motion: Vec::new(),
            };
            // Effects still draw along them (Stroke's Path): they stay, as
            // masks of mode None.
            out.masks = l
                .masks
                .iter()
                .map(|m| {
                    let mut mask = render_mask(m);
                    if text_path == Some(&m.path) || limits(m) {
                        mask.mode = MaskMode::None;
                    }
                    mask
                })
                .collect();
            out.effect_masks = l
                .effects
                .iter()
                .filter_map(|e| {
                    let mask = l.masks.iter().find(|m| Some(&m.path) == e.mask.as_ref())?;
                    Some((e.path.clone(), render_mask(mask)))
                })
                .collect();
            out.layer_styles =
                l.layer_styles
                    .as_ref()
                    .filter(|e| e.enabled)
                    .map(|e| RenderEffect {
                        path: e.path.clone(),
                        effect: e.match_name.clone(),
                        enabled: true,
                        params: e
                            .params
                            .iter()
                            .filter_map(|(id, v)| Some((id.parse().ok()?, v.clone())))
                            .collect(),
                    });
            // The fx switch turns the whole effect stack off.
            out.effects = l
                .effects
                .iter()
                .filter(|_| l.switches.effects && !inherited.effects_off)
                .map(|e| {
                    let mut params: Vec<(u32, bae_model::Value)> = e
                        .params
                        .iter()
                        .filter_map(|(id, v)| Some((id.parse().ok()?, v.clone())))
                        .collect();
                    // The Paint effect's strokes visible at this frame.
                    if e.match_name == crate::paint::PAINT_EFFECT {
                        let strokes = crate::paint::strokes(&e.children, l.layer_time);
                        params.push((crate::paint::STROKES_PARAM, crate::paint::pack(&strokes)));
                        params.extend(crate::paint::source_params(&strokes));
                    }
                    // The Puppet effect's pins at this frame.
                    if e.match_name == crate::puppet::PUPPET_EFFECT {
                        let pins = crate::puppet::pins(&e.children);
                        params.push((crate::puppet::PINS_PARAM, crate::puppet::pack(&pins)));
                    }
                    RenderEffect {
                        path: e.path.clone(),
                        effect: e.match_name.clone(),
                        enabled: e.enabled,
                        params,
                    }
                })
                .collect();
            #[cfg(feature = "media")]
            for fx in &mut out.effects {
                self.audio_visual(stage, ec, l, fx);
            }
        }
        out.resolve_photoshop_mask(stage);
        out.resolve_photoshop_group(stage, &self.assets);
        Ok(out)
    }

    #[cfg(feature = "media")]
    fn audio_visual(
        &mut self,
        stage: &Stage,
        ec: &EvaluatedComp,
        owner: &EvaluatedLayer,
        fx: &mut RenderEffect,
    ) {
        use bae_media::visual_audio::{self, RATE};
        use bae_model::Value;
        let spectrum = match fx.effect.as_str() {
            "ADBE AudSpect" => true,
            "ADBE AudWave" => false,
            _ => return,
        };
        if !fx.enabled {
            return;
        }
        // Without sound the effect draws a flat line, along its path too.
        if let Some(mask) = fx
            .param(4)
            .and_then(Value::as_prim_ref)
            .and_then(|p| owner.masks.iter().find(|m| m.path == *p))
        {
            fx.params.push((
                crate::effect::AUDIO_VISUAL_PATH,
                Value::Bezier(mask.shape.clone()),
            ));
        }
        let n = |id, default| fx.param(id).and_then(Value::as_f64).unwrap_or(default);
        let duration = n(
            if spectrum { 10 } else { 7 },
            if spectrum { 90.0 } else { 125.0 },
        )
        .clamp(0.0, 30000.0)
            * 0.001;
        // The waveform is centred on the frame; AE's spectrum reads the
        // `duration` that starts half a duration after it.
        let start = ec.time
            + Time::from_seconds(
                n(if spectrum { 11 } else { 8 }, 0.0) * 0.001
                    + if spectrum { 0.5 } else { -0.5 } * duration,
            );
        let points = n(
            if spectrum { 8 } else { 5 },
            if spectrum { 64.0 } else { 120.0 },
        )
        .round()
        .clamp(1.0, if spectrum { 4096.0 } else { 44100.0 }) as usize;
        let channel = if spectrum { 1 } else { n(14, 1.0) as i64 };
        let layer = fx
            .param(1)
            .and_then(Value::as_prim_ref)
            .unwrap_or(&owner.path);
        let Some(view) = stage.prim(layer) else {
            return;
        };
        let Some(asset) = view
            .value("source")
            .and_then(Value::as_prim_ref)
            .and_then(|p| stage.prim(p))
        else {
            return;
        };
        if asset.value("has_audio").and_then(Value::as_bool) != Some(true) {
            return;
        }
        let comp_duration = stage
            .prim(&ec.path)
            .and_then(|v| v.value("duration"))
            .and_then(Value::as_time)
            .unwrap_or(Time::MAX);
        let timing = bae_anim::layer_timing(&view, comp_duration);
        let sound = bae_media::ItemSound::of(&asset);
        // AE's waveform reads the whole samples within the duration.
        let count = if spectrum {
            (duration * f64::from(RATE)).round()
        } else {
            (duration * f64::from(RATE)).floor()
        }
        .max(1.0) as usize;
        let samples = if let Some(preview) = &mut self.preview_audio {
            let at = bae_model::asset::sound_time(&asset, timing.layer_time(ec.time));
            match preview.source(&asset, at, &mut self.spectrum_plans) {
                Ok(Some(source)) => visual_audio::AudioWindows::read_source(
                    source, sound, timing, start, count, channel,
                )
                .map_err(|e| e.to_string()),
                Ok(None) => return,
                Err(e) => Err(e),
            }
        } else {
            match self.assets.file(&asset) {
                Ok(Some(file)) => self
                    .audio_windows
                    .read(&file, sound, timing, start, count, channel)
                    .map_err(|e| e.to_string()),
                Ok(None) => return,
                Err(e) => Err(e),
            }
        };
        let pcm = match samples {
            Ok(pcm) => pcm,
            Err(e) => {
                self.warn(format!("{}: {e}", asset.path()));
                return;
            }
        };
        let envelope = if spectrum {
            self.spectrum_plans
                .spectrum(&pcm, points, n(6, 20.0), n(7, 2000.0))
        } else {
            visual_audio::waveform(&pcm, points)
        };
        fx.params.push((
            crate::effect::AUDIO_VISUAL_VALUES,
            Value::FloatList(envelope),
        ));
    }

    /// The previous conversion's content of shape or text layer `l` while what
    /// its provider draws is unchanged; otherwise `make`'s (remembered).
    fn reuse(
        &mut self,
        l: &EvaluatedLayer,
        make: impl FnOnce(&EvaluatedLayer) -> LayerContent,
    ) -> LayerContent {
        if let Some((content, used)) = self.customs.get_mut(&l.path)
            && let Some(prev) = content.data.downcast_ref::<EvaluatedLayer>()
            && same_drawing(prev, l)
        {
            *used = true;
            return LayerContent::Custom(content.clone());
        }
        let content = make(l);
        if let LayerContent::Custom(c) = &content {
            self.customs.insert(l.path.clone(), (c.clone(), true));
        }
        content
    }

    fn content(
        &mut self,
        stage: &Stage,
        ec: &EvaluatedComp,
        l: &EvaluatedLayer,
        depth: usize,
        inherited: NestedSwitches,
    ) -> Result<LayerContent, RenderError> {
        if matches!(
            l.kind,
            LayerKind::Null | LayerKind::Camera | LayerKind::Light | LayerKind::Audio
        ) {
            return Ok(LayerContent::None);
        }
        if let Some(mesh) = &l.mesh {
            return Ok(LayerContent::Mesh(Box::new(mesh.clone())));
        }
        match &l.source {
            // Shape and text layers are drawn by 05's providers from the
            // evaluated layer (contents, source text, animators).
            LayerSource::None if l.kind == LayerKind::Shape => Ok(self.reuse(l, |l| {
                custom(SHAPE_PROVIDER, l, |h| {
                    hash_prims(&l.contents, h);
                    wiggle_clock(l).hash(h);
                })
            })),
            // A Photoshop text layer retains original footage for its inherited styles.
            _ if l.kind == LayerKind::Text => Ok(self.reuse(l, |l| {
                custom(TEXT_PROVIDER, l, |h| {
                    if let Some(doc) = &l.text {
                        serde_json::to_vec(doc).unwrap().hash(h);
                    }
                    hash_prims(&l.text_animators, h);
                    l.text_fill_and_stroke.hash(h);
                    l.text_character_blend.hash(h);
                    l.text_anchor.grouping.hash(h);
                    l.text_anchor.alignment.map(f64::to_bits).hash(h);
                    font_revision().hash(h);
                    // Per-character 3D draws the characters as planes.
                    l.switches.per_char_3d.hash(h);
                    // Text on a path: its options and the mask's shape.
                    if let Some(tp) = &l.text_path {
                        serde_json::to_vec(tp).unwrap().hash(h);
                        if let Some(m) = l.masks.iter().find(|m| m.path == tp.mask) {
                            serde_json::to_vec(&m.shape).unwrap().hash(h);
                        }
                    }
                })
            })),
            LayerSource::None => Ok(LayerContent::None),
            LayerSource::Comp { comp, time, .. }
                if let Some((proxy, file)) = self.proxy_for(stage, comp, true) =>
            {
                // A comp proxy stands in for the whole nested comp.
                let dim = |a: &str| {
                    stage
                        .prim(comp)
                        .and_then(|v| v.value(a).and_then(|v| v.as_f64()))
                        .map_or(0, |v| v.max(0.0) as u32)
                };
                let size = [dim("width"), dim("height")];
                Ok(LayerContent::Footage(Self::proxy_footage(
                    stage, comp, proxy, file, size, *time,
                )))
            }
            LayerSource::Comp { comp, nested, .. } => match nested {
                // bae-anim evaluates nested comps itself (at the mapped time).
                Some(nested) => {
                    let switches = if self.propagate_switches {
                        inherited.through(ec, l)
                    } else {
                        NestedSwitches::default()
                    };
                    let rc = self.convert_nested(
                        stage,
                        nested,
                        depth + 1,
                        switches,
                        &[(&l.path, l.layer_time)],
                        l.switches.collapse_transformation,
                    )?;
                    Ok(LayerContent::Comp(Arc::new(rc)))
                }
                None => {
                    self.warn(format!("{}: pre-comp {comp} is missing or cyclic", l.path));
                    Ok(LayerContent::None)
                }
            },
            LayerSource::Asset { asset, time, info } => Ok(match info.kind.as_str() {
                "solid" => LayerContent::Solid {
                    color: info
                        .solid_color
                        .unwrap_or([0.5, 0.5, 0.5, 1.0])
                        .map(|v| v as f32),
                    width: info.width,
                    height: info.height,
                },
                "footage" | "sequence" | "placeholder"
                    if let Some((proxy, file)) = self.proxy_for(stage, asset, false) =>
                {
                    LayerContent::Footage(Self::proxy_footage(
                        stage,
                        asset,
                        proxy,
                        file,
                        [info.width, info.height],
                        *time,
                    ))
                }
                // A placeholder (AE File ▸ Import ▸ Placeholder) has no file:
                // AE's colour bars.
                "footage" | "sequence" | "placeholder" => LayerContent::Footage(FootageRef {
                    asset: asset.clone(),
                    name: crate::input::item_name_of(stage, asset),
                    file_revision: stage
                        .prim(asset)
                        .map_or(0, |v| bae_model::asset::file_revision(&v)),
                    psd_layer: stage
                        .prim(asset)
                        .and_then(|v| bae_model::psd::LayerImage::from_asset(&v)),
                    file: match stage.prim(asset).map(|view| self.assets.file(&view)) {
                        Some(Ok(file)) => file,
                        Some(Err(message)) => {
                            self.warn(format!("{}: {message}", l.path));
                            None
                        }
                        None => None,
                    },
                    size: (info.width > 0 && info.height > 0).then_some([info.width, info.height]),
                    source_time: stage
                        .prim(asset)
                        .map_or(*time, |v| bae_model::asset::picture_time(&v, *time)),
                    alphabetical: stage.prim(asset).is_some_and(|view| {
                        view.value("sequence:pattern")
                            .and_then(|v| v.as_str())
                            .is_some_and(|s| s.starts_with("*."))
                    }),
                    range: stage
                        .prim(asset)
                        .and_then(|v| bae_model::asset::sequence_range(&v)),
                    sequence: (info.kind == "sequence")
                        .then(|| info.frame_rate.unwrap_or(bae_model::FrameRate::FPS_30)),
                    blend: l
                        .frame_blend_span
                        .filter(|_| inherited.frame_blending(ec))
                        .map(|span| FrameBlend {
                            span: assumed_rate(stage, asset)
                                .map_or(span, |rate| rate.span_in_file(span)),
                            pixel_motion: l.switches.frame_blending == FrameBlending::PixelMotion,
                        }),
                    pass: stage
                        .prim(asset)
                        .and_then(|v| crate::input::InPass::of(&v, *time)),
                    proxy_of: None,
                    color: crate::input::FootageColor::of(stage, asset),
                }),
                // Illustrator / PDF footage: vectors drawn by its provider.
                "vector" => {
                    let file = match stage.prim(asset).map(|view| self.assets.file(&view)) {
                        Some(Ok(file)) => file,
                        Some(Err(message)) => {
                            self.warn(format!("{}: {message}", l.path));
                            None
                        }
                        None => None,
                    };
                    let mut h = FxHasher::default();
                    crate::input::VECTOR_FOOTAGE_PROVIDER.hash(&mut h);
                    file.hash(&mut h);
                    stage
                        .prim(asset)
                        .map_or(0, |v| bae_model::asset::file_revision(&v))
                        .hash(&mut h);
                    let color = crate::input::FootageColor::of(stage, asset);
                    color.hash(&mut h);
                    LayerContent::Custom(CustomContent {
                        provider: crate::input::VECTOR_FOOTAGE_PROVIDER.to_owned(),
                        prim: l.path.clone(),
                        size: (info.width > 0 && info.height > 0)
                            .then_some([info.width, info.height]),
                        hash: h.finish(),
                        data: Arc::new(crate::input::VectorFootageRef {
                            asset: asset.clone(),
                            file,
                            color,
                        }),
                    })
                }
                "model" => LayerContent::Model(crate::input::ModelRef {
                    asset: asset.clone(),
                    file: match stage.prim(asset).map(|view| self.assets.file(&view)) {
                        Some(Ok(file)) => file,
                        Some(Err(message)) => {
                            self.warn(format!("{}: {message}", l.path));
                            None
                        }
                        None => None,
                    },
                }),
                _ => LayerContent::None,
            }),
        }
    }
}

impl CompEvaluator for AnimEvaluator {
    fn worker(&self) -> Option<Box<dyn CompEvaluator + Send>> {
        #[cfg(feature = "media")]
        if self.preview_audio.is_some() {
            return None;
        }
        let mut worker = Self::new(None)
            .with_assets(self.assets.clone())
            .with_purpose(self.purpose);
        worker.set_proxy_use(self.proxies);
        worker.set_nested_switches(self.propagate_switches);
        Some(Box::new(worker))
    }

    fn footage_file(&self, asset: &bae_model::PrimView<'_>) -> Option<std::path::PathBuf> {
        self.assets.file(asset).unwrap_or_else(|error| {
            tracing::warn!("{error}");
            None
        })
    }

    fn evaluate(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        time: Time,
    ) -> Result<RenderComp, RenderError> {
        self.eval(stage, comp, time, 0)
    }

    fn evaluate_showing(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        time: Time,
        layer: &PrimPath,
    ) -> Result<RenderComp, RenderError> {
        self.shown = Some(layer.clone());
        let result = self.eval(stage, comp, time, 0);
        self.shown = None;
        result
    }

    fn attribute(
        &mut self,
        stage: &Stage,
        path: &PrimPath,
        name: &str,
        time: Time,
    ) -> Option<bae_model::Value> {
        let cache = &mut self.attributes;
        if cache.revision != stage.revision() || cache.len > ATTRIBUTE_CACHE_LIMIT {
            *cache = AttributeCache {
                revision: stage.revision(),
                ..AttributeCache::default()
            };
        }
        if let Some(value) = cache
            .values
            .get(path)
            .and_then(|attrs| attrs.get(name))
            .and_then(|times| times.get(&time))
        {
            return value.clone();
        }
        let value = self.inner.evaluate_attribute(stage, path, name, time).ok();
        cache
            .values
            .entry(path.clone())
            .or_default()
            .entry(name.to_owned())
            .or_default()
            .insert(time, value.clone());
        cache.len += 1;
        value
    }

    fn integral(
        &mut self,
        stage: &Stage,
        path: &PrimPath,
        name: &str,
        frame: &crate::graph::EffectFrame,
        attr: &bae_model::AttrSpec,
    ) -> Option<Arc<crate::effect::ScalarTrack>> {
        let slot = self.scalar_tracks.get(stage, path, name, attr, frame);
        let curve = || bae_anim::curve_of(&stage.prim(path)?, name, attr);
        crate::parameter_track::prepare(slot, attr, curve, frame, |t| {
            let (value, reads) = self
                .inner
                .evaluate_attribute_traced(stage, path, name, t)
                .ok()?;
            Some((value.as_f64()?, reads))
        })
    }

    fn invalidate(&mut self, event: &StageEvent) {
        self.attributes = AttributeCache::default();
        self.inner.invalidate(event);
        #[cfg(feature = "media")]
        {
            // Decoders are keyed by file: only asset or structural edits can strand them.
            let files = event.changes.iter().any(|c| match c {
                bae_model::Change::AttrChanged { attr, .. } => attr.starts_with("file:"),
                _ => true,
            });
            if files {
                self.audio_windows = Default::default();
            }
            if let Some(preview) = &mut self.preview_audio {
                preview.composition = None;
            }
        }
    }

    fn set_image_samples(&mut self, samples: Option<Arc<bae_anim::ImageSamples>>) {
        self.inner.set_image_samples(samples);
    }

    fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }
}

/// Effect controls evaluated at other times (expressions of generate-mode
/// effects sampled at every birth, the same births each frame), for one stage
/// revision: an expression runs once per (control, time).
#[derive(Debug, Default)]
struct AttributeCache {
    revision: u64,
    len: usize,
    values: rustc_hash::FxHashMap<
        PrimPath,
        rustc_hash::FxHashMap<String, rustc_hash::FxHashMap<Time, Option<bae_model::Value>>>,
    >,
}

/// Entries before the cache starts over (a long scrub).
const ATTRIBUTE_CACHE_LIMIT: usize = 16_384;

/// Provider ID of shape layers (05's `bae_vector::SHAPE_PROVIDER`).
pub const SHAPE_PROVIDER: &str = "bae.shape";
/// Provider ID of text layers (05's text provider).
pub const TEXT_PROVIDER: &str = "bae.text";

fn custom(provider: &str, l: &EvaluatedLayer, hash: impl FnOnce(&mut FxHasher)) -> LayerContent {
    let mut h = FxHasher::default();
    provider.hash(&mut h);
    hash(&mut h);
    LayerContent::Custom(CustomContent {
        provider: provider.to_owned(),
        prim: l.path.clone(),
        size: None,
        hash: h.finish(),
        data: Arc::new(l.clone()),
    })
}

/// Whether a shape or text provider draws `a` and `b` the same (what the
/// custom content hashes; the transform does not matter).
fn same_drawing(a: &EvaluatedLayer, b: &EvaluatedLayer) -> bool {
    a.kind == b.kind
        && match b.kind {
            LayerKind::Shape => a.contents == b.contents && wiggle_clock(a) == wiggle_clock(b),
            LayerKind::Text => {
                a.text == b.text
                    && a.text_fill_and_stroke == b.text_fill_and_stroke
                    && a.text_character_blend == b.text_character_blend
                    && a.text_anchor == b.text_anchor
                    && a.switches.per_char_3d == b.switches.per_char_3d
                    && a.text_animators == b.text_animators
                    && a.text_path == b.text_path
                    && (b.text_path.is_none() || a.masks == b.masks)
            }
            _ => false,
        }
}

/// What a shape layer's Wiggle Paths read beside its contents: the layer time
/// (`None`: they stand still) and the layer's place in the comp. `None`: it
/// has none.
fn wiggle_clock(l: &EvaluatedLayer) -> Option<(Option<Time>, usize)> {
    /// Whether they move.
    fn wiggles(prims: &[EvaluatedPrim]) -> Option<bool> {
        prims
            .iter()
            .filter_map(|p| {
                let name = p.get("match_name").or_else(|| p.get("operator"));
                let [kept, own] = match name.and_then(bae_model::Value::as_str) {
                    Some("ADBE Vector Filter - Roughen" | "wiggle_paths" | "roughen") => {
                        ["ae:ADBE_Vector_Temporal_Freq", "wiggle_paths:frequency"]
                    }
                    Some("ADBE Vector Filter - Wiggler" | "wiggle_transform") => [
                        "ae:ADBE_Vector_Xform_Temporal_Freq",
                        "wiggle_transform:frequency",
                    ],
                    _ => return wiggles(&p.children),
                };
                let own = Some(p.f64(kept).or_else(|| p.f64(own)) != Some(0.0));
                own.max(wiggles(&p.children))
            })
            .max()
    }
    let moves = wiggles(&l.contents)?;
    Some((moves.then_some(l.layer_time), l.index))
}

fn hash_prims(prims: &[EvaluatedPrim], h: &mut FxHasher) {
    prims.len().hash(h);
    for p in prims {
        p.path.hash(h);
        p.prim_type.hash(h);
        p.attrs.len().hash(h);
        for (name, value) in p.attrs.iter() {
            name.hash(h);
            hash_value(value, h);
        }
        hash_prims(&p.children, h);
    }
}

fn matte_mode(m: bae_anim::TrackMatte) -> Option<TrackMatteMode> {
    match m {
        bae_anim::TrackMatte::None => None,
        bae_anim::TrackMatte::Alpha => Some(TrackMatteMode::Alpha),
        bae_anim::TrackMatte::AlphaInverted => Some(TrackMatteMode::AlphaInverted),
        bae_anim::TrackMatte::Luma => Some(TrackMatteMode::Luma),
        bae_anim::TrackMatte::LumaInverted => Some(TrackMatteMode::LumaInverted),
    }
}

/// The layer's 4×4 world matrix when it is a 3D layer that draws (cameras and
/// lights are 3D but have no pixels).
fn matrix_3d(l: &EvaluatedLayer) -> Option<DMat4> {
    (l.switches.three_d && !matches!(l.kind, LayerKind::Camera | LayerKind::Light))
        .then_some(l.world_matrix)
}

/// A collapsed pre-comp layer has blurred layers: they move with it
/// ([`crate::collapse`]).
fn carries_blur(l: &EvaluatedLayer) -> bool {
    l.active
        && collapsed(l).is_some_and(|comp| {
            comp.layers
                .iter()
                .any(|l| l.active && (!l.motion_blur_times.is_empty() || carries_blur(l)))
        })
}

/// The comp of a pre-comp layer with Collapse Transformations on.
fn collapsed(l: &EvaluatedLayer) -> Option<&EvaluatedComp> {
    match &l.source {
        LayerSource::Comp {
            nested: Some(nested),
            ..
        } if l.switches.collapse_transformation => Some(nested),
        _ => None,
    }
}

/// The layer's 2D transform. For a 3D layer that is a view from the front,
/// but for a collapsed pre-comp where its 2D layers lie.
fn transform_2d(l: &EvaluatedLayer) -> DAffine2 {
    let collapsed = l.switches.collapse_transformation
        && l.switches.three_d
        && matches!(l.source, LayerSource::Comp { .. });
    affine_2d(if collapsed {
        &l.flat_matrix
    } else {
        &l.world_matrix
    })
}

/// The comp's Draft 3D switch.
fn draft_3d(stage: &Stage, comp: &PrimPath) -> bool {
    stage
        .prim(comp)
        .and_then(|v| v.value("draft_3d").and_then(|v| v.as_bool()))
        .unwrap_or(false)
}

/// The comp's active camera (03 picks it, AE-CMP-423).
fn active_camera(ec: &EvaluatedComp) -> Option<Camera> {
    let c: &CameraState = ec.layers.get(ec.camera?)?.camera.as_ref()?;
    Some(Camera {
        world: c.world_matrix,
        zoom: c.zoom,
        // Advanced 3D draws none (AE 26.2.1).
        depth_of_field: c.depth_of_field && !ec.advanced_3d,
        focus_distance: c.focus_distance,
        aperture: c.aperture,
        blur_level: c.blur_level,
        iris: c.iris,
        projection: crate::camera::Projection::Perspective,
    })
}

/// The lights of `ec` that light its layers.
fn comp_lights(ec: &EvaluatedComp) -> Arc<[Light]> {
    ec.layers
        .iter()
        .enumerate()
        .filter(|(_, l)| l.switches.enabled && l.active)
        .filter_map(|(i, l)| Some(light(ec, i, l, l.light.as_ref()?)))
        .collect()
}

fn light(ec: &EvaluatedComp, index: usize, l: &EvaluatedLayer, s: &LightState) -> Light {
    use bae_anim::{LightFalloff, LightType};
    Light {
        kind: match s.light_type {
            LightType::Parallel => LightKind::Parallel,
            LightType::Spot => LightKind::Spot,
            LightType::Point => LightKind::Point,
            LightType::Ambient => LightKind::Ambient,
            LightType::Environment => LightKind::Environment,
        },
        world: s.world_matrix,
        point_of_interest: s.point_of_interest,
        color: [s.color[0] as f32, s.color[1] as f32, s.color[2] as f32],
        intensity: s.intensity as f32,
        cone_angle: s.cone_angle as f32,
        cone_feather: s.cone_feather as f32,
        falloff: match s.falloff {
            LightFalloff::None => Falloff::None,
            LightFalloff::Smooth => Falloff::Smooth,
            LightFalloff::InverseSquareClamped => Falloff::InverseSquareClamped,
        },
        radius: s.radius as f32,
        falloff_distance: s.falloff_distance as f32,
        casts_shadows: s.casts_shadows,
        shadow_darkness: s.shadow_darkness as f32,
        shadow_diffusion: s.shadow_diffusion as f32,
        scope_below: l.switches.adjustment.then_some(index),
        // The source is a 2D layer of the same comp (AE refuses 3D layers).
        environment: (s.light_type == LightType::Environment)
            .then_some(s.source)
            .flatten()
            .filter(|&src| ec.layers.get(src).is_some_and(|l| !l.switches.three_d))
            .map(|layer| crate::light::EnvironmentSource {
                layer,
                background: s.background_visible.then(|| {
                    [
                        (s.background_opacity / 100.0).clamp(0.0, 1.0) as f32,
                        (s.background_blur / 100.0).clamp(0.0, 1.0) as f32,
                    ]
                }),
            }),
    }
}

/// Material Options of a 3D layer, as 03 evaluated them: what its comp's
/// renderer shows (AE 26: Advanced 3D has Shadow Color and no Light
/// Transmission; the legacy transparency and reflections no renderer draws).
fn material(m: &bae_anim::MaterialState, advanced_3d: bool) -> Material {
    let mode = |v: u8| match v {
        1 => ShadowMode::On,
        2 => ShadowMode::Only,
        _ => ShadowMode::Off,
    };
    let percent = |v: f64| v.clamp(0.0, 100.0) as f32;
    Material {
        casts_shadows: mode(m.casts_shadows),
        light_transmission: if advanced_3d {
            0.0
        } else {
            percent(m.light_transmission)
        },
        accepts_shadows: mode(m.accepts_shadows),
        accepts_lights: m.accepts_lights,
        ambient: percent(m.ambient),
        diffuse: percent(m.diffuse),
        specular_intensity: percent(m.specular_intensity),
        specular_shininess: percent(m.specular_shininess),
        metal: percent(m.metal),
        shadow_color: if advanced_3d {
            let [r, g, b, _] = m.shadow_color;
            [r as f32, g as f32, b as f32]
        } else {
            [0.0; 3]
        },
    }
}

/// The 2D part of a layer → comp matrix (orthographic; z is dropped).
pub fn affine_2d(m: &DMat4) -> DAffine2 {
    DAffine2::from_cols(
        DVec2::new(m.x_axis.x, m.x_axis.y),
        DVec2::new(m.y_axis.x, m.y_axis.y),
        DVec2::new(m.w_axis.x, m.w_axis.y),
    )
}
