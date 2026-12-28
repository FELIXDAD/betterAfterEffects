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
use glam::{DAffine2, DMat4, DVec2, DVec3};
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

/// Enable Motion Blur and Enable Frame Blending as they are for the layers of
/// one comp.
///
/// Measured in AE 26.2.1, each case in comps of its own: a nested comp goes by
/// its own switches (and its own shutter), whatever the comps around it, the
/// pre-comp layers and the preference Switches Affect Nested Comps say. With
/// that preference AE writes a comp's switch to the comps in it when somebody
/// sets it (`comp.set_switch`), which looks as if it were handed down. A
/// pre-comp with Collapse Transformations goes by the switches and the shutter
/// of the comp it is in.
#[derive(Clone, Debug, Default)]
struct CompSwitches {
    frame_blending: bool,
    /// The times the shutter is open at; `None`: no motion blur.
    shutter: Option<Arc<[Time]>>,
}

/// Render Settings ▸ Motion Blur and Frame Blending: whether the comps' own
/// switches count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SwitchUse {
    /// Current Settings: as each comp has it.
    #[default]
    Current,
    /// On for Checked Layers: as if it were on in every comp.
    Checked,
    /// Off for All Layers.
    Off,
}

/// Render Settings ▸ Quality, Effects, Solo Switches and Guide Layers: whether
/// the layers' own switches count, nested ones' too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerSwitchUse {
    /// Every layer's quality; `None`, Current Settings: its own.
    pub quality: Option<bae_anim::LayerQuality>,
    /// `Checked`, All On: the effects that are switched off as well.
    pub effects: SwitchUse,
    /// `false`, All Off: as if no layer were soloed.
    pub solo: bool,
    /// `false`, All Off: guide layers are not drawn. Those of nested comps
    /// never are.
    pub guides: bool,
}

impl LayerSwitchUse {
    /// The template Current Settings, and what the viewer goes by.
    pub const CURRENT: Self = Self {
        quality: None,
        effects: SwitchUse::Current,
        solo: true,
        guides: true,
    };
    /// Best Settings, which exports have unless told otherwise.
    pub const BEST: Self = Self {
        quality: Some(bae_anim::LayerQuality::Best),
        guides: false,
        ..Self::CURRENT
    };
    /// Draft Settings.
    pub const DRAFT: Self = Self {
        quality: Some(bae_anim::LayerQuality::Draft),
        ..Self::BEST
    };

    fn shows(self, l: &EvaluatedLayer) -> bool {
        l.visible || (!self.solo && l.switches.enabled && l.active)
    }
}

impl SwitchUse {
    fn of(self, comp: bool) -> bool {
        match self {
            Self::Current => comp,
            Self::Checked => true,
            Self::Off => false,
        }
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
    drawings: crate::documents::Drawings,
    assets: AssetFiles,
    purpose: RenderPurpose,
    proxies: ProxyUse,
    motion_blur: SwitchUse,
    frame_blending: SwitchUse,
    /// Set by an export; else what the purpose has.
    layers: Option<LayerSwitchUse>,
    warnings: Vec<String>,
    /// Shape and text layers' content of the previous conversion, by layer:
    /// reused while what the provider draws is unchanged, so a layer that only
    /// moves costs no deep clone, hash or JSON per frame. Swept after each
    /// top-level conversion.
    customs: rustc_hash::FxHashMap<PrimPath, (CustomContent, bool)>,
    /// [`font_revision`] when `customs` were made.
    fonts: u64,
    /// The layer that goes on outside its in and out points
    /// ([`CompEvaluator::evaluate_beyond`]).
    beyond: Option<PrimPath>,
    /// [`AnimEvaluator::only_seen`].
    only_seen: bool,
    /// Then only the layers of the comp that are marked are converted, the others keep their
    /// places without anything in them.
    needed: Option<Vec<bool>>,
    /// With everything but their pictures ([`AnimEvaluator::evaluate_around`]).
    told: bool,
    /// The layer that is converted gets no picture: that costs.
    bare: bool,
}

/// Which layers of `comp` an effect needs that reads its layer `path`: that one, its matte, those
/// its own effects read, and so on; of an adjustment layer all that are below it.
fn needed_for(comp: &EvaluatedComp, path: &PrimPath) -> Vec<bool> {
    let place = |path: &PrimPath| comp.layers.iter().position(|l| l.path == *path);
    let mut needed = vec![false; comp.layers.len()];
    let mut next: Vec<usize> = place(path).into_iter().collect();
    while let Some(i) = next.pop() {
        if std::mem::replace(&mut needed[i], true) {
            continue;
        }
        let layer = &comp.layers[i];
        if layer.switches.adjustment || layer.kind == LayerKind::Adjustment {
            next.extend(i + 1..comp.layers.len());
        }
        next.extend(layer.track_matte_layer);
        let values = layer.effects.iter().flat_map(|e| e.params.values());
        let read = values.filter_map(bae_model::Value::as_prim_ref);
        next.extend(read.filter_map(place));
    }
    needed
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

pub(crate) fn font_revision() -> u64 {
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
            drawings: Default::default(),
            assets: AssetFiles::new(base_dir),
            purpose: RenderPurpose::Final,
            proxies: ProxyUse::None,
            motion_blur: SwitchUse::Current,
            frame_blending: SwitchUse::Current,
            layers: None,
            warnings: Vec::new(),
            customs: rustc_hash::FxHashMap::default(),
            fonts: font_revision(),
            beyond: None,
            only_seen: false,
            needed: None,
            told: false,
            bare: false,
        }
    }

    /// [`CompEvaluator::evaluate_beyond`], where the layers `layer` does not need have no
    /// picture and are not active, but are as they are otherwise: an effect of `layer` may
    /// ask about them.
    pub fn evaluate_around(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        time: Time,
        layer: &PrimPath,
    ) -> Result<RenderComp, RenderError> {
        self.told = true;
        let out = self.evaluate_beyond(stage, comp, time, layer);
        self.told = false;
        out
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
    /// `stamps`: how those files were then.
    pub fn set_preview_files(
        &mut self,
        files: Arc<std::collections::HashMap<PrimPath, PathBuf>>,
        stamps: Arc<crate::FileStamps>,
    ) {
        self.assets.set_preview_files(files, stamps);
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

    /// Render Settings ▸ Motion Blur; previews go by the comps' switches.
    pub fn set_motion_blur(&mut self, motion_blur: SwitchUse) {
        self.motion_blur = motion_blur;
    }

    /// Render Settings ▸ Frame Blending; previews go by the comps' switches.
    pub fn set_frame_blending(&mut self, frame_blending: SwitchUse) {
        self.frame_blending = frame_blending;
    }

    /// Render Settings ▸ Quality, Effects, Solo Switches and Guide Layers.
    pub fn set_layer_switches(&mut self, layers: LayerSwitchUse) {
        self.layers = Some(layers);
        if self.only_seen {
            self.leave_out();
        }
    }

    /// For frames that are looked at: pre-comps nobody sees in them, and nothing uses, are left
    /// out ([`bae_anim::OnlySeen`]).
    #[must_use]
    pub fn only_seen(mut self) -> Self {
        self.only_seen = true;
        self.leave_out();
        self
    }

    fn leave_out(&mut self) {
        let solo = self.layer_switches().solo;
        self.inner
            .set_only_seen(Some(crate::effect::only_seen(solo)));
    }

    fn layer_switches(&self) -> LayerSwitchUse {
        self.layers.unwrap_or(match self.purpose {
            RenderPurpose::Preview => LayerSwitchUse::CURRENT,
            RenderPurpose::Final => LayerSwitchUse::BEST,
        })
    }

    /// The switches of a comp that is drawn as a picture of its own.
    fn switches_of(&self, ec: &EvaluatedComp) -> CompSwitches {
        let blur = &ec.motion_blur;
        CompSwitches {
            frame_blending: self.frame_blending.of(ec.frame_blending),
            shutter: self.motion_blur.of(blur.enabled).then(|| {
                blur.sample_times(ec.time, ec.frame_rate, blur.samples.max(1))
                    .into()
            }),
        }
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
        // (Kept for [`CompEvaluator::evaluate_beyond`], which asks for the same frame again.)
        let ec = match depth {
            0 => self.inner.evaluate_comp_shared(stage, comp, time),
            _ => self.inner.evaluate_comp(stage, comp, time).map(Arc::new),
        };
        let ec = ec.map_err(|e| RenderError::Other(format!("{comp}: {e}")))?;
        self.convert(stage, &ec, depth)
    }

    /// Converts one evaluated comp (nested comps are evaluated on demand).
    pub fn convert(
        &mut self,
        stage: &Stage,
        ec: &EvaluatedComp,
        depth: usize,
    ) -> Result<RenderComp, RenderError> {
        self.convert_nested(stage, ec, depth, &[], None)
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
    /// samples too; [`bae_anim::Evaluator::evaluate_local`]). `joined`: what
    /// the comp around it has, where the layer showing it has Collapse
    /// Transformations on.
    fn convert_nested(
        &mut self,
        stage: &Stage,
        ec: &EvaluatedComp,
        depth: usize,
        instance: &[(&PrimPath, Time)],
        joined: Option<CompSwitches>,
    ) -> Result<RenderComp, RenderError> {
        let needed = self.needed.take().filter(|_| depth == 0);
        #[cfg(feature = "media")]
        if depth == 0
            && needed.is_none()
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
            camera: active_camera(ec, self.layer_switches()),
            default_camera: ec.default_camera.map(|c| camera_of(ec, &c)),
            lights: comp_lights(ec, self.layer_switches()).to_vec(),
            motion_blur: None,
            working_space: crate::input::project_working_space(stage),
            software: crate::input::project_software(stage),
            placed: false,
            merged: Vec::new(),
        };
        let is_joined = joined.is_some();
        let switches = joined.unwrap_or_else(|| self.switches_of(ec));
        // One layer that keeps still needs no shutter.
        let still = needed.as_ref().is_some_and(|needed| {
            let moves = |l: &EvaluatedLayer| {
                blurred(l) || carries_blur(l) || collapsed(l).is_some_and(blurs_masks)
            };
            let masks = |l: &EvaluatedLayer| l.masks.iter().any(|m| blurs_mask(l, m));
            let mut read = ec.layers.iter().zip(needed);
            !read.any(|(l, needed)| *needed && (moves(l) || masks(l)))
        });
        let shutter = switches.shutter.as_deref().filter(|_| !still);
        let moving = self.motion_samples(stage, ec, instance, shutter)?;
        let (blur, mut mask_motion, mut inside) = (moving.blur, moving.masks, moving.inside);
        let mut contents = moving.contents;
        let mut samples = match blur {
            Some((mb, samples)) => {
                rc.motion_blur = Some(Arc::new(mb));
                samples
            }
            None => Vec::new(),
        };
        // AE's Draft 3D (AE-CMP-409) is about the comp in the viewer: comps
        // nested in it are drawn in full, and renders never change.
        if depth == 0 && self.purpose == RenderPurpose::Preview && draft_3d(stage, &ec.path) {
            draw_as_draft(&mut rc);
        }
        for (i, layer) in ec.layers.iter().enumerate() {
            // What a collapsed pre-comp has of this one's switches.
            let passed = CompSwitches {
                frame_blending: switches.frame_blending,
                shutter: (inside.get_mut(i).map(std::mem::take))
                    .filter(|times| !times.is_empty())
                    .map(Into::into),
            };
            if needed.as_ref().is_some_and(|needed| !needed[i]) {
                let mut out = RenderLayer::new(layer.path.clone(), LayerContent::None);
                if self.told {
                    self.bare = true;
                    let told = self.layer(stage, ec, layer, depth, passed);
                    self.bare = false;
                    out = told?;
                }
                out.active = false;
                rc.layers.push(out);
                continue;
            }
            let mut out = self.layer(stage, ec, layer, depth, passed)?;
            if let Some(s) = samples.get_mut(i) {
                out.motion_samples = std::mem::take(s).into();
            }
            if let Some(drawn) = contents.get_mut(i) {
                out.content_samples = std::mem::take(drawn).into();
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
        crate::sequence::assemble(&mut rc, ec);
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
        for (i, l) in rc.layers.iter_mut().enumerate() {
            if l.active && l.quality == bae_anim::LayerQuality::Wireframe {
                match mattes.contains(&i) {
                    // It mattes as ever.
                    true => l.quality = bae_anim::LayerQuality::Best,
                    false => wireframe(l),
                }
            }
        }
        // A collapsed pre-comp's own ones are drawn with it.
        if !is_joined {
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
        // (One layer's conversion is part of its frame's.)
        if depth == 0 && needed.is_none() {
            self.customs.retain(|_, (_, used)| std::mem::take(used));
        }
        Ok(rc)
    }

    /// The comp evaluated at the `times` its shutter is open at (AE-ANI-103),
    /// `None` where it has no motion blur.
    fn motion_samples(
        &mut self,
        stage: &Stage,
        ec: &EvaluatedComp,
        instance: &[(&PrimPath, Time)],
        times: Option<&[Time]>,
    ) -> Result<Moving, RenderError> {
        let Some(times) = times else {
            return Ok(Moving::default());
        };
        // Blurred layers of a collapsed pre-comp move with it, whatever its
        // own switch says.
        let carries: Vec<bool> = ec.layers.iter().map(carries_blur).collect();
        let any_layer = ec.layers.iter().any(blurred) || carries.contains(&true);
        // The collapsed pre-comps that need this shutter for what is in them.
        let opens: Vec<bool> = (ec.layers.iter().zip(&carries))
            .map(|(l, carries)| *carries || collapsed(l).is_some_and(blurs_masks))
            .collect();
        if !any_layer && !blurs_masks(ec) {
            return Ok(Moving::default());
        }
        let mut inside: Vec<Vec<Time>> = vec![Vec::new(); ec.layers.len()];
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
        // (`None`: as in the frame.)
        let mut contents: Vec<Vec<Option<LayerContent>>> = vec![Vec::new(); ec.layers.len()];
        let mut cameras = Vec::with_capacity(times.len());
        let mut lights = Vec::with_capacity(times.len());
        for &t in times {
            // Each child samples its own shutter when converted.
            let reads = self.frame_reads.as_mut();
            let at = (self.inner)
                .evaluate_shutter(stage, &ec.path, (t, ec.time), instance, &ec.outer, reads)
                .map_err(|e| RenderError::Other(format!("{}: {e}", ec.path)))?;
            if at.layers.len() != ec.layers.len() {
                self.warn(format!(
                    "{}: layers changed between motion-blur samples",
                    ec.path
                ));
                return Ok(Moving::default());
            }
            if let Some(reads) = &mut self.frame_reads {
                // The sampled placement includes the whole parent chain.
                // Only layers actually used by this shutter participate.
                let mut sampled = vec![false; at.layers.len()];
                for (i, l) in ec.layers.iter().enumerate() {
                    if !blurred(l)
                        && !opens[i]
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
            cameras.push(active_camera(&at, self.layer_switches()));
            lights.push(comp_lights(&at, self.layer_switches()));
            for (i, l) in ec.layers.iter().enumerate() {
                if opens[i]
                    && let LayerSource::Comp { time, .. } = &at.layers[i].source
                {
                    inside[i].push(*time);
                }
                if blurred(l) || carries[i] {
                    let s = &at.layers[i];
                    layers[i].push(LayerSample {
                        transform: transform_2d(s),
                        matrix_3d: matrix_3d(s),
                    });
                }
                // AE 26.2.1 blurs what moves in a shape or text layer, too.
                if blurred(l)
                    && l.mesh.is_none()
                    && matches!(l.kind, LayerKind::Shape | LayerKind::Text)
                {
                    let s = &at.layers[i];
                    contents[i].push((!same_drawing(l, s)).then(|| drawn(s)));
                }
            }
        }
        // Masks that do not move within the shutter draw once.
        for wanted in &mut mask_paths {
            wanted.retain(|(_, shapes)| shapes.len() > 1 && shapes.iter().any(|p| p != &shapes[0]));
        }
        let blur = any_layer.then_some((
            CompMotionBlur {
                times: times.to_vec(),
                cameras,
                lights,
                adaptive_limit: ec.motion_blur.adaptive_limit,
            },
            layers,
        ));
        let contents = (contents.into_iter().zip(&ec.layers))
            .map(|(at, l)| {
                if at.iter().all(Option::is_none) {
                    return Vec::new();
                }
                let frame = std::cell::OnceCell::new();
                let of_frame = || frame.get_or_init(|| drawn(l)).clone();
                (at.into_iter())
                    .map(|c: Option<LayerContent>| c.unwrap_or_else(of_frame))
                    .collect()
            })
            .collect();
        Ok(Moving {
            blur,
            masks: mask_paths,
            inside,
            contents,
        })
    }

    fn layer(
        &mut self,
        stage: &Stage,
        ec: &EvaluatedComp,
        l: &EvaluatedLayer,
        depth: usize,
        passed: CompSwitches,
    ) -> Result<RenderLayer, RenderError> {
        let switches = self.layer_switches();
        let guide_ok = !l.switches.guide || (depth == 0 && switches.guides);
        let mut out = RenderLayer::new(l.path.clone(), LayerContent::None);
        out.pace = l.pace;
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
        let collapsed = collapsed(l).is_some();
        // (A pre-comp layer's is of its own picture, not of the layers in it, and
        // so its effects switch: AE 26.2.1. Collapsed it has no picture.)
        out.quality = match (switches.quality, collapsed) {
            (_, true) => bae_anim::LayerQuality::Best,
            (quality, false) => quality.unwrap_or(l.switches.quality),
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
        out.bicubic = l.switches.bicubic;
        out.continuous = l.switches.collapse_transformation;
        out.time = l.layer_time;
        out.start_time = l.timing.start_time;
        out.time_scale = l.timing.stretch_percent() / 100.;
        out.in_point = l.timing.in_point.min(l.timing.out_point);
        out.out_point = l.timing.out_point;
        let goes_on = self.beyond.as_ref() == Some(&l.path);
        out.active = (l.active || goes_on) && guide_ok && !self.bare;
        out.visible = switches.shows(l);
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
        if out.active {
            out.content = self.content(stage, l, depth, passed)?;
            out.unseen = matches!(&out.content, LayerContent::Comp(_))
                && matches!(&l.source, LayerSource::Comp { nested: Some(n), .. } if n.unseen);
            if let (LayerKind::Null, LayerSource::Asset { info, .. }) = (&l.kind, &l.source) {
                out.read_as = (info.kind == "solid").then(|| Box::new(solid(info)));
            }
            for read in &l.read_precomps {
                let Some(r) = ec.layers.iter().find(|r| r.path == read.layer) else {
                    continue;
                };
                let rc = self.convert_nested(
                    stage,
                    &read.nested,
                    depth + 1,
                    &[(&r.path, r.layer_time), (&l.path, l.layer_time)],
                    None,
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
            // The fx switch turns the whole effect stack off; All On turns even
            // the effects on that are off themselves (AE 26.2.1).
            let all_on = switches.effects == SwitchUse::Checked;
            out.effects_off = !l.effects.is_empty() && !switches.effects.of(l.switches.effects);
            out.effects = l
                .effects
                .iter()
                .filter(|_| switches.effects.of(l.switches.effects))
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
                        enabled: e.enabled || all_on,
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
                Value::Bezier(mask.shape.clone().into()),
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
        l: &EvaluatedLayer,
        depth: usize,
        passed: CompSwitches,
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
            LayerSource::None if l.kind == LayerKind::Shape => Ok(self.reuse(l, drawn)),
            // A Photoshop text layer retains original footage for its inherited styles.
            _ if l.kind == LayerKind::Text => Ok(self.reuse(l, drawn)),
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
                    let rc = self.convert_nested(
                        stage,
                        nested,
                        depth + 1,
                        &[(&l.path, l.layer_time)],
                        l.switches.collapse_transformation.then_some(passed),
                    )?;
                    Ok(LayerContent::Comp(Arc::new(rc)))
                }
                None => {
                    let why = match depth + 1 >= bae_anim::MAX_NESTING {
                        true => format!("inside {} others, more than can be drawn", depth + 1),
                        false => "missing or cyclic".to_owned(),
                    };
                    self.warn(format!("{}: pre-comp {comp} is {why}", l.path));
                    Ok(LayerContent::None)
                }
            },
            LayerSource::Asset { asset, time, info } => Ok(match info.kind.as_str() {
                // (Its effects apply to what is below all of it.)
                "adjustment" => LayerContent::Solid {
                    color: [1.0; 4],
                    width: info.width,
                    height: info.height,
                },
                "solid" => solid(info),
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
                        .filter(|_| passed.frame_blending)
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
                // A drawing of the project, or a part of one: drawn as that footage is.
                "vector" if let Some(drawing) = &info.drawing => {
                    let board = stage
                        .prim(&l.path)
                        .and_then(|v| v.value(bae_model::document::BOARD)?.as_prim_ref().cloned());
                    let drawing = (self.drawings).get(stage, drawing, asset, board, &self.assets);
                    let color = crate::input::FootageColor::of(stage, asset);
                    let mut h = FxHasher::default();
                    (crate::input::VECTOR_FOOTAGE_PROVIDER, &drawing, &color).hash(&mut h);
                    LayerContent::Custom(CustomContent {
                        provider: crate::input::VECTOR_FOOTAGE_PROVIDER.to_owned(),
                        prim: l.path.clone(),
                        size: Some([info.width, info.height]),
                        hash: h.finish(),
                        data: Arc::new(crate::input::VectorFootageRef {
                            asset: asset.clone(),
                            file: None,
                            color,
                            drawing: Some(drawing),
                        }),
                    })
                }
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
                    let stamp = file.as_deref().and_then(|f| self.assets.stamp(f));
                    stamp.hash(&mut h);
                    stage
                        .prim(asset)
                        .map_or(0, |v| bae_model::asset::file_revision(&v))
                        .hash(&mut h);
                    let layer = stage
                        .prim(asset)
                        .and_then(|v| bae_model::art_layer::ArtLayer::from_asset(&v));
                    layer.hash(&mut h);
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
                            layer,
                            color,
                            drawing: None,
                        }),
                    })
                }
                "model" => LayerContent::Model(crate::input::ModelRef {
                    asset: asset.clone(),
                    file: stage
                        .prim(asset)
                        .and_then(|view| match self.assets.file(&view) {
                            Ok(file) => file.map(|f| crate::model::ModelFile::of(&view, f)),
                            Err(message) => {
                                self.warn(format!("{}: {message}", l.path));
                                None
                            }
                        }),
                    playing: playing(stage, l, *time),
                }),
                _ => LayerContent::None,
            }),
        }
    }
}

/// A solid's colour and size.
fn solid(info: &bae_anim::AssetInfo) -> LayerContent {
    LayerContent::Solid {
        color: info
            .solid_color
            .unwrap_or([0.5, 0.5, 0.5, 1.0])
            .map(|v| v as f32),
        width: info.width,
        height: info.height,
    }
}

/// The clip a model layer plays, `time` into its source.
fn playing(stage: &Stage, l: &EvaluatedLayer, time: Time) -> Option<crate::input::Playing> {
    let layer = stage.prim(&l.path)?;
    let clip = layer.value("model:clip")?.as_str()?.to_owned();
    let after = layer.value("model:after_end");
    (!clip.is_empty()).then(|| crate::input::Playing {
        clip,
        seconds: time.as_seconds(),
        repeats: after.as_ref().and_then(|v| v.as_str()) == Some("loop"),
    })
}

impl CompEvaluator for AnimEvaluator {
    fn project_file(&self) -> Option<std::path::PathBuf> {
        self.assets.location().map(std::path::Path::to_owned)
    }

    fn worker(&self) -> Option<Box<dyn CompEvaluator + Send>> {
        #[cfg(feature = "media")]
        if self.preview_audio.is_some() {
            return None;
        }
        let mut worker = Self::new(None)
            .with_assets(self.assets.clone())
            .with_purpose(self.purpose);
        worker.set_proxy_use(self.proxies);
        worker.set_motion_blur(self.motion_blur);
        worker.set_frame_blending(self.frame_blending);
        worker.layers = self.layers;
        if self.only_seen {
            worker = worker.only_seen();
        }
        Some(Box::new(worker))
    }

    fn solo_counts(&self) -> bool {
        self.layer_switches().solo
    }

    fn guides_count(&self) -> bool {
        self.layer_switches().guides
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

    fn evaluate_beyond(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        time: Time,
        layer: &PrimPath,
    ) -> Result<RenderComp, RenderError> {
        let error = |e| RenderError::Other(format!("{comp}: {e}"));
        let mut ec = (self.inner.evaluate_comp_shared(stage, comp, time)).map_err(error)?;
        let needed = needed_for(&ec, layer);
        // Left out, as nobody sees it, and here is somebody who does.
        let unseen = |l: &EvaluatedLayer| matches!(&l.source, LayerSource::Comp { nested: Some(nested), .. } if nested.unseen);
        if ec.layers.iter().zip(&needed).any(|(l, n)| *n && unseen(l)) {
            let whole = (self.inner).evaluate_comp_seeing(stage, comp, time, layer);
            ec = Arc::new(whole.map_err(error)?);
        }
        self.beyond = Some(layer.clone());
        self.needed = Some(needed);
        let out = self.convert(stage, &ec, 0);
        (self.beyond, self.needed) = (None, None);
        out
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

/// What shape or text layer `l` draws.
fn drawn(l: &EvaluatedLayer) -> LayerContent {
    if l.kind == LayerKind::Shape {
        return custom(SHAPE_PROVIDER, l, |h| {
            hash_prims(&l.contents, h);
            wiggle_clock(l).hash(h);
        });
    }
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

/// What moves in a comp while the shutter is open.
#[derive(Default)]
struct Moving {
    /// The comp's samples and, per layer, its placement at each time (empty
    /// for layers that are not blurred).
    blur: Option<(CompMotionBlur, Vec<Vec<LayerSample>>)>,
    /// Per layer, the paths of its masks whose own animation is blurred at
    /// those times, for masks that move in the shutter.
    masks: Vec<Vec<(PrimPath, Vec<bae_model::BezierPath>)>>,
    /// Per collapsed pre-comp layer with something blurred in it, its comp's
    /// times.
    inside: Vec<Vec<Time>>,
    /// Per blurred shape and text layer whose contents or animators change
    /// what it draws, what it draws at each time.
    contents: Vec<Vec<LayerContent>>,
}

/// Whether a layer can be blurred: it is there, and draws.
fn can_blur(l: &EvaluatedLayer) -> bool {
    l.active
        && !matches!(
            l.kind,
            LayerKind::Camera | LayerKind::Light | LayerKind::Audio
        )
}

/// Whether the layer is blurred in a comp with motion blur.
fn blurred(l: &EvaluatedLayer) -> bool {
    l.switches.motion_blur && can_blur(l)
}

/// Whether a mask's own animation is blurred in a comp with motion blur (its
/// Motion Blur, AE-CMP-046): Same As Layer with the layer's switch, On with the
/// comp's alone.
fn blurs_mask(l: &EvaluatedLayer, m: &bae_anim::EvaluatedMask) -> bool {
    match m.motion_blur {
        bae_anim::MaskMotionBlur::SameAsLayer => blurred(l),
        bae_anim::MaskMotionBlur::On => can_blur(l),
        bae_anim::MaskMotionBlur::Off => false,
    }
}

/// Whether a comp with motion blur, or a collapsed pre-comp in it, has masks
/// that are blurred.
fn blurs_masks(comp: &EvaluatedComp) -> bool {
    comp.layers.iter().any(|l| {
        l.masks.iter().any(|m| blurs_mask(l, m))
            || (l.active && collapsed(l).is_some_and(blurs_masks))
    })
}

/// A collapsed pre-comp layer has blurred layers: they move with it
/// ([`crate::collapse`]).
fn carries_blur(l: &EvaluatedLayer) -> bool {
    l.active
        && collapsed(l)
            .is_some_and(|comp| comp.layers.iter().any(|l| blurred(l) || carries_blur(l)))
}

/// Without shadows and depth of field; the lights stay (AE 26.2.1, Classic 3D).
fn draw_as_draft(comp: &mut RenderComp) {
    let dark = |lights: &mut [Light]| lights.iter_mut().for_each(|l| l.casts_shadows = false);
    let sharp = |camera: &mut Option<Camera>| {
        if let Some(camera) = camera {
            camera.depth_of_field = false;
        }
    };
    dark(&mut comp.lights);
    sharp(&mut comp.camera);
    sharp(&mut comp.default_camera);
    if let Some(blur) = &mut comp.motion_blur {
        let blur = Arc::make_mut(blur);
        blur.cameras.iter_mut().for_each(sharp);
        for lights in &mut blur.lights {
            dark(Arc::make_mut(lights));
        }
    }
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
fn active_camera(ec: &EvaluatedComp, switches: LayerSwitchUse) -> Option<Camera> {
    let layer = match switches.solo {
        true => ec.layers.get(ec.camera?)?,
        false => {
            let mut cameras = ec.layers.iter().filter(|l| l.kind == LayerKind::Camera);
            cameras.find(|l| switches.shows(l))?
        }
    };
    Some(camera_of(ec, layer.camera.as_ref()?))
}

/// The camera `c` of `ec`, as it is drawn through.
fn camera_of(ec: &EvaluatedComp, c: &CameraState) -> Camera {
    Camera {
        world: c.world_matrix,
        zoom: c.zoom,
        // Advanced 3D draws none (AE 26.2.1).
        depth_of_field: c.depth_of_field && !ec.advanced_3d,
        focus_distance: c.focus_distance,
        aperture: c.aperture,
        blur_level: c.blur_level,
        iris: c.iris,
        projection: crate::camera::Projection::Perspective,
    }
}

/// Leaves of a layer at Wireframe quality what AE 26.2.1 draws of it: a white
/// box around its content or, masked, around its masks. It is opaque and in Normal
/// mode, has no effects, styles or matte, and adjusts nothing.
fn wireframe(l: &mut RenderLayer) {
    use crate::geom::Rect;
    use crate::mask::{intersect, path_bounds, union};
    let size = match &l.content {
        LayerContent::Solid { width, height, .. } => Some([*width, *height]),
        LayerContent::Comp(comp) => Some([comp.width, comp.height]),
        _ => None,
    };
    let masks = std::mem::take(&mut l.masks);
    let masks = masks.iter().filter(|m| m.mode != MaskMode::None);
    // (One that takes away from the whole layer leaves its box.)
    let whole = masks
        .clone()
        .any(|m| m.inverted || matches!(m.mode, MaskMode::Subtract | MaskMode::Difference));
    let masked = masks
        .filter_map(|m| path_bounds(&m.shape))
        .reduce(|a, b| union(&a, &b))
        .filter(|_| !whole);
    let within = |b: Rect| match size {
        Some([w, h]) => intersect(&b, &Rect::new(0.0, 0.0, f64::from(w), f64::from(h))),
        None => b,
    };
    let solid = |[width, height]: [u32; 2]| LayerContent::Solid {
        color: [1.0; 4],
        width,
        height,
    };
    match (masked.map(within), size) {
        (Some(b), _) => {
            let [w, h] = [b.x1 - b.x0, b.y1 - b.y0].map(|n| n.round().max(1.0) as u32);
            l.content = solid([w, h]);
            l.transform *= DAffine2::from_translation(DVec2::new(b.x0, b.y0));
            if let Some(m) = &mut l.matrix_3d {
                *m *= DMat4::from_translation(DVec3::new(b.x0, b.y0, 0.0));
            }
        }
        (None, Some(size)) => l.content = solid(size),
        (None, None) => {}
    }
    l.effects.clear();
    l.effect_masks.clear();
    l.layer_styles = None;
    l.track_matte = None;
    l.adjustment = false;
    l.preserve_transparency = false;
    l.opacity = 1.0;
    l.blend_mode = BlendMode::Normal;
    l.material.accepts_lights = false;
    l.motion_samples = Vec::new().into();
    l.content_samples = Vec::new().into();
}

/// The lights of `ec` that light its layers.
fn comp_lights(ec: &EvaluatedComp, switches: LayerSwitchUse) -> Arc<[Light]> {
    ec.layers
        .iter()
        .enumerate()
        .filter(|(_, l)| switches.shows(l))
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
        // (A point light casts none in Advanced 3D, AE 26.2.1.)
        casts_shadows: s.casts_shadows && !(ec.advanced_3d && s.light_type == LightType::Point),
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
        advanced: advanced_3d,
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
