//! What the renderer consumes: one composition evaluated at one time.
//!
//! [`RenderComp`] is the renderer's input contract. It is plain data (no GPU types)
//! so that the animation evaluator (workstream 03, `bae-anim`) can produce it, or
//! an adapter from 03's `EvaluatedComp` can fill it, without depending on wgpu.
//! Until 03 lands, [`crate::eval::MockEvaluator`] builds it directly from a
//! [`bae_model::Stage`] (static values + linear keyframes).
//!
//! Everything here is already *evaluated*: transforms are final matrices
//! (anchor, position, scale, rotation and parenting combined), opacity is a
//! number, nested comps are evaluated at their mapped time. The renderer never
//! looks at keyframes or expressions.

use std::any::Any;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;

use bae_model::{BezierPath, FrameRate, PrimPath, Time, Value};
use glam::{DAffine2, DMat4};
use rustc_hash::FxHasher;

use crate::blend::{BlendMode, MaskMode, TrackMatteMode};
use crate::camera::Camera;
use crate::geom::Rect;
use crate::light::{Light, Material};
use crate::motion::{CompMotionBlur, LayerSample};

/// One composition at one time, ready to render.
#[derive(Clone, Debug)]
pub struct RenderComp {
    /// The `Comp` prim.
    pub path: PrimPath,
    /// Comp time this frame was evaluated at.
    pub time: Time,
    /// Comp width in pixels.
    pub width: u32,
    /// Comp height in pixels.
    pub height: u32,
    /// Pixel aspect ratio (1.0 = square pixels).
    pub pixel_aspect: f64,
    /// Comp frame rate.
    pub frame_rate: FrameRate,
    /// Background colour, straight RGBA in the working space. Not part of the
    /// composite (AE-CMP-010): used by viewers and by outputs without alpha.
    pub background: [f32; 4],
    /// Shutter angle and phase in degrees (motion blur; passed to effects).
    pub shutter: [f64; 2],
    /// Layers, **top first** (AE layer index 1 is `layers[0]`). Includes layers
    /// that are not drawn themselves but are referenced as track mattes.
    pub layers: Vec<RenderLayer>,
    /// The active camera (AE-CMP-423): 3D layers are seen through it. `None` =
    /// AE's default comp camera ([`Camera::default_for`], AE-CMP-403).
    pub camera: Option<Camera>,
    /// Enabled lights (data only for now: 3D layers render unlit, see
    /// [`crate::light`]).
    pub lights: Vec<Light>,
    /// Motion blur samples of this frame (AE-CMP-064); `None` when the comp's
    /// Enable Motion Blur switch is off (or no layer is blurred). Blurred layers
    /// carry their placements in [`RenderLayer::motion_samples`].
    pub motion_blur: Option<Arc<CompMotionBlur>>,
    /// The project's colour settings ([`project_working_space`]): with
    /// Linearize Working Space the buffers hold linear light (footage is
    /// decoded into them, effects get [`crate::EffectParams::linear`]); with
    /// Blend Colors Using 1.0 Gamma only layer blending is linear.
    pub working_space: bae_color::WorkingSpace,
    /// The project uses Mercury Software Only (Project Settings ▸ Video
    /// Rendering and Effects): effects hand whole numbers from black to white
    /// on in 8 and 16 bpc, whatever they are ([`crate::effect::Range`]).
    pub software: bool,
    /// Its layers are placed in the comp around it: a collapsed pre-comp drawn
    /// on its own (`collapse`). `path` is still the pre-comp's.
    pub placed: bool,
    /// The collapsed pre-comp layers whose layers are among `layers` instead of
    /// them, and their comps.
    pub merged: Vec<Dependency>,
}

/// Whether the project was set to do without GPU acceleration in After
/// Effects ([`RenderComp::software`]).
pub fn project_software(stage: &bae_model::Stage) -> bool {
    let project = PrimPath::new("/project").ok().and_then(|p| stage.prim(&p));
    let value = project.as_ref().and_then(|v| v.value("ae:gpuAccelType"));
    matches!(value, Some(Value::String(s) | Value::Enum(s)) if s == "software")
}

/// The project's colour settings (AE Project Settings ▸ Color: Working Space,
/// Linearize Working Space, Blend Colors Using 1.0 Gamma) from `/project`.
pub fn project_working_space(stage: &bae_model::Stage) -> bae_color::WorkingSpace {
    let project = PrimPath::new("/project").ok().and_then(|p| stage.prim(&p));
    let value = |attr: &str| project.as_ref().and_then(|v| v.value(attr).cloned());
    let flag = |attr: &str| matches!(value(attr), Some(Value::Bool(true)));
    let name = match value("working_space") {
        Some(Value::String(s) | Value::Enum(s)) => s,
        _ => String::new(),
    };
    if let Some(Value::String(json)) = value("ae:colorManagement")
        && let Some(space) = bae_color::WorkingSpace::of_management(&json, &name)
    {
        return space;
    }
    let mut space = bae_color::WorkingSpace::from_ae_project(
        &name,
        flag("linearize"),
        flag("blend_colors_using_gamma_1"),
    );
    space.uncompensated = matches!(
        value("ae:compensateForSceneReferredProfiles"),
        Some(Value::Bool(false))
    );
    // AE has 2.2 and 2.4 (a new project's) for a project with no working space.
    if value("ae:workingGamma").and_then(|v| v.as_f64()) == Some(2.2) {
        space.unmanaged_gamma = bae_color::UnmanagedGamma::G22;
    }
    space
}

impl RenderComp {
    /// An empty comp (no layers, black background, 30 fps).
    pub fn new(path: PrimPath, width: u32, height: u32) -> Self {
        Self {
            path,
            time: Time::ZERO,
            width,
            height,
            pixel_aspect: 1.0,
            frame_rate: FrameRate::FPS_30,
            background: [0.0, 0.0, 0.0, 1.0],
            shutter: [180.0, -90.0],
            layers: Vec::new(),
            camera: None,
            lights: Vec::new(),
            motion_blur: None,
            working_space: bae_color::WorkingSpace::unmanaged(),
            software: false,
            placed: false,
            merged: Vec::new(),
        }
    }

    /// In Photoshop a hidden clipping base hides its clipped layers as well.
    pub(crate) fn photoshop_clipping_visibility(&mut self, stage: &bae_model::Stage) {
        for index in 0..self.layers.len() {
            let layer = &self.layers[index];
            let Some(matte) = layer.track_matte.and_then(|m| self.layers.get(m.layer)) else {
                continue;
            };
            if !matte.visible
                && stage.prim(&layer.path).is_some_and(|p| {
                    p.value("psd:clip_base").and_then(Value::as_prim_ref) == Some(&matte.path)
                })
            {
                self.layers[index].visible = false;
            }
        }
    }

    /// The camera 3D layers are seen through: the active camera or AE's default
    /// camera for this comp size.
    pub fn view_camera(&self) -> Camera {
        self.camera
            .unwrap_or_else(|| Camera::default_for(self.width, self.height, self.pixel_aspect))
    }

    /// The camera at motion-blur sample `k` (the frame's camera when the comp
    /// has no samples).
    pub fn sample_camera(&self, k: usize) -> Camera {
        match &self.motion_blur {
            Some(mb) => {
                mb.cameras.get(k).copied().flatten().unwrap_or_else(|| {
                    Camera::default_for(self.width, self.height, self.pixel_aspect)
                })
            }
            None => self.view_camera(),
        }
    }

    /// Comp rectangle in comp pixels.
    pub fn rect(&self) -> Rect {
        Rect::from_size(f64::from(self.width), f64::from(self.height))
    }

    /// Hash of everything that affects the rendered pixels (not the background,
    /// which is not part of the composite). Equal hashes mean equal output, so a
    /// comp that does not change over time hashes the same at every frame (time
    /// itself is not hashed; time-dependent content such as footage frames carries
    /// its own source time or content hash).
    pub fn content_hash(&self) -> u64 {
        let mut h = FxHasher::default();
        self.hash_content(&mut h, None);
        h.finish()
    }

    pub(crate) fn hash_content(&self, h: &mut impl Hasher, effects: Option<&crate::EffectLibrary>) {
        self.path.hash(h);
        self.width.hash(h);
        self.height.hash(h);
        self.pixel_aspect.to_bits().hash(h);
        self.working_space.hash(h);
        self.software.hash(h);
        self.layers.len().hash(h);
        let mut scene_used = false;
        let has_scene = self.camera.is_some() || !self.lights.is_empty();
        let mut any_blur = false;
        for layer in &self.layers {
            layer.hash_composite(h, effects);
            if layer.blend_mode == BlendMode::DancingDissolve {
                self.frame_rate.time_to_frame(self.time).hash(h);
            }
            scene_used |= layer.matrix_3d.is_some()
                || (has_scene
                    && !scene_used
                    && effects.is_some_and(|lib| {
                        layer.effects.iter().filter(|fx| fx.enabled).any(|fx| {
                            lib.get(&fx.effect)
                                .is_some_and(|e| e.uses_scene(&crate::EffectParams::new(fx)))
                        })
                    }));
            any_blur |= !layer.motion_samples.is_empty();
        }
        // An environment light's image can show behind every layer.
        scene_used |= self
            .lights
            .iter()
            .any(|l| l.environment.is_some_and(|e| e.background.is_some()));
        if scene_used {
            hash_camera(&self.camera, h);
            self.lights.len().hash(h);
            for l in &self.lights {
                hash_light(l, h);
            }
            if any_blur && let Some(mb) = &self.motion_blur {
                for c in &mb.cameras {
                    hash_camera(c, h);
                }
                for lights in &mb.lights {
                    lights.len().hash(h);
                    for l in lights.iter() {
                        hash_light(l, h);
                    }
                }
            }
        }
        if any_blur && let Some(mb) = &self.motion_blur {
            mb.adaptive_limit.hash(h);
        }
    }

    /// Every prim this frame was built from, with the time at which it was
    /// sampled in that prim's own time base: the comp at comp time, each layer at
    /// layer time, nested comps at their mapped time, footage at source time. The
    /// frame cache uses this for precise invalidation from
    /// [`bae_model::StageEvent`]s (see [`crate::cache`]).
    pub fn dependencies(&self) -> Vec<Dependency> {
        let mut out = Vec::new();
        self.collect_dependencies(&mut out);
        out
    }

    fn collect_dependencies(&self, out: &mut Vec<Dependency>) {
        out.push(Dependency {
            path: self.path.clone(),
            time: self.time,
        });
        out.extend_from_slice(&self.merged);
        for layer in &self.layers {
            if layer.inert {
                out.push(Dependency {
                    path: layer.path.clone(),
                    time: Dependency::INACTIVE,
                });
                continue;
            }
            out.push(Dependency {
                path: layer.path.clone(),
                time: layer.time,
            });
            match &layer.content {
                LayerContent::Comp(nested) => nested.collect_dependencies(out),
                // A proxy depends on the item it stands in for (its Use Proxy
                // switch; the proxy is a child of the item, so it is covered).
                LayerContent::Footage(f) => out.push(Dependency {
                    path: f.proxy_of.as_ref().unwrap_or(&f.asset).clone(),
                    time: f.source_time,
                }),
                LayerContent::Model(m) => out.push(Dependency {
                    path: m.asset.clone(),
                    time: Time::ZERO,
                }),
                LayerContent::Custom(c) if c.prim != layer.path => out.push(Dependency {
                    path: c.prim.clone(),
                    time: layer.time,
                }),
                LayerContent::Custom(c)
                    if matches!(&*c.provider, VECTOR_FOOTAGE_PROVIDER | PHOTO_PROVIDER) =>
                {
                    let footage = c.data.downcast_ref::<VectorFootageRef>();
                    let drawing = footage.and_then(|f| f.drawing.as_ref());
                    let photo = c.data.downcast_ref::<PhotoRef>().map(|p| &p.of);
                    let drawing = drawing.or(photo);
                    let all = drawing.map(|d| std::iter::once(&d.drawing).chain(&*d.shows));
                    out.extend(all.into_iter().flatten().map(|path| Dependency {
                        path: path.clone(),
                        time: layer.time,
                    }));
                }
                _ => {}
            }
            for (_, nested) in &layer.read_precomps {
                nested.collect_dependencies(out);
            }
            if let Some(comes) = layer.transition.as_ref().and_then(|t| t.comes.as_ref()) {
                comes.collect_dependencies(out);
            }
        }
    }
}

/// A prim a rendered frame depends on, and the time it was sampled at.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Dependency {
    /// The prim (its whole subtree counts unless a deeper dependency covers it).
    pub path: PrimPath,
    /// The time the prim was evaluated at, in the prim's own time base, or
    /// [`Dependency::INACTIVE`].
    pub time: Time,
}

impl Dependency {
    /// The time of a layer that does not show in the frame
    /// ([`RenderLayer::inert`]): only changes to its timing and visibility
    /// switches ([`Dependency::SWITCHES`]) can affect the frame.
    pub const INACTIVE: Time = Time::MIN;

    /// The layer attributes that can make an inert layer show.
    pub const SWITCHES: &[&str] = &[
        "in_point",
        "out_point",
        "start_time",
        "stretch",
        "time_remap_enabled",
        "time_remap",
        "enabled",
        "solo",
        "guide",
    ];
}

/// One evaluated layer.
#[derive(Clone, Debug)]
pub struct RenderLayer {
    /// The `Layer` prim.
    pub path: PrimPath,
    /// How what it draws goes along with time. Whatever it says, the picture is the same:
    /// it is for deciding what to draw more of than shows, to keep it.
    pub pace: bae_anim::Pace,
    /// Layer time of this frame: `(comp time − start_time) × 100 / stretch`. The
    /// layer's own keyframes (and those of its masks, effects and contents) are in
    /// layer time (data-model.md §10), so cache invalidation uses it.
    pub time: Time,
    /// Composition time corresponding to zero on the layer clock.
    pub start_time: Time,
    /// Earliest comp time at which this layer is active.
    pub in_point: Time,
    /// Comp time after the last at which it is active (its out point).
    pub out_point: Time,
    /// Comp-time seconds per layer-time second (AE time stretch).
    pub time_scale: f64,
    /// What the layer draws.
    pub content: LayerContent,
    /// Layer space → comp space (pixels). Combines anchor point, position, scale,
    /// rotation and the parent chain: `T(position) · R · S · T(-anchor)`.
    pub transform: DAffine2,
    /// Opacity in `[0, 1]`.
    pub opacity: f32,
    /// Blending mode with the layers below.
    pub blend_mode: BlendMode,
    /// Layer sampling quality after any nested quality limit.
    pub quality: bae_anim::LayerQuality,
    /// How wide its source's pixels are to their height; the comp's without a
    /// source.
    pub pixel_aspect: f64,
    /// How long its source is; its comp for one that has no end (a still, a
    /// solid, text) or a time remap.
    pub duration: Time,
    /// Layer > Quality > Sampling > Bicubic (`false`: Bilinear, AE's default).
    pub bicubic: bool,
    /// Advanced 3D Extrusion Depth of a 3D text or shape layer, in layer
    /// pixels (0: flat): drawn as a solid ([`crate::model::extrude`]).
    pub extrusion: f64,
    /// Its bevel (Geometry Options), when extruded.
    pub bevel: Option<crate::model::extrude::Bevel>,
    /// 保留基础透明度: the layer only shows where the layers below are opaque.
    pub preserve_transparency: bool,
    /// Track matte (AE 23.0+ model: any layer of the same comp).
    pub track_matte: Option<TrackMatte>,
    /// Video switch (eye). A layer used as a matte usually has it off, but is
    /// still rendered as the matte.
    pub visible: bool,
    /// The comp time is within the layer's in/out range (and solo does not
    /// exclude it). An inactive layer draws nothing, also not as a matte.
    pub active: bool,
    /// Nothing of the layer can show in this frame: not active and visible,
    /// and neither a parent nor an active layer's track matte. The frame then
    /// depends only on the switches that could make it show
    /// ([`Dependency::INACTIVE`]), not on its content.
    pub inert: bool,
    /// Adjustment layer: not drawn itself; its effects apply to the layers
    /// below, mixed back by its own pixels' coverage (see `graph`).
    pub adjustment: bool,
    /// Masks, top first (applied to the source before effects, AE-CMP-038).
    /// The one a text layer runs along and those effects are limited to are
    /// here with mode None: they do not mask the layer (AE), effects still
    /// draw along them (Stroke's Path).
    pub masks: Vec<RenderMask>,
    /// Effects in stack order (applied through the effect registry).
    pub effects: Vec<RenderEffect>,
    /// The masks effects are limited to (Compositing Options > Masks), by
    /// effect prim: an effect's result shows inside its mask, the layer as it
    /// was before the effect outside. In [`Self::masks`] these masks have
    /// mode None (AE does not mask the layer with them).
    pub effect_masks: Vec<(PrimPath, RenderMask)>,
    /// Photoshop styles applied in composition space before the matte and blend.
    pub layer_styles: Option<RenderEffect>,
    /// 3D layer (AE-CMP-400): layer space → comp space as a 4×4 matrix (anchor,
    /// scale, X/Y/Z rotation, orientation, position, parents). The layer is a
    /// plane seen through [`RenderComp::camera`] and depth sorted with the
    /// adjacent 3D layers. `None` for 2D layers, which use `transform`.
    pub matrix_3d: Option<DMat4>,
    /// A camera's or light's world matrix (they draw nothing, so have no
    /// `matrix_3d`): a camera's aims at its point of interest. What effects
    /// that look at other layers see of them.
    pub world_3d: Option<DMat4>,
    /// Motion blur (AE-CMP-064): the layer's placement at each of the comp's
    /// sample times ([`RenderComp::motion_blur`]); empty when the layer is not
    /// blurred (its switch or the comp's is off).
    pub motion_samples: Arc<[LayerSample]>,
    /// What a blurred shape or text layer draws at those times, when its
    /// contents or animators change it while the shutter is open; else empty.
    pub content_samples: Arc<[LayerContent]>,
    /// Material Options of 3D layers (data only for now).
    pub material: Material,
    /// AE's Continuously Rasterize switch (`collapse_transformation`): vector
    /// footage is drawn at the layer's composition transform instead of at
    /// its own size and then transformed. Shape and text layers always are.
    pub continuous: bool,
    /// Pre-comp layers of the same comp that this layer's effects read
    /// otherwise than they show themselves: the read layer's comp with this
    /// layer's Essential Properties over its own ([`bae_anim::ReadPrecomp`]).
    pub read_precomps: Vec<(PrimPath, Arc<RenderComp>)>,
    /// Its one effect is a transition, and what the layer shows is the picture
    /// that goes (`crate::sequence`).
    pub transition: Option<Arc<RenderTransition>>,
}

/// What a transition gets besides the picture that goes.
#[derive(Clone, Debug)]
pub struct RenderTransition {
    pub at: crate::effect::TransitionAt,
    /// The picture that comes, as large as the comp.
    pub comes: Option<Arc<RenderComp>>,
}

fn is_channel_mask(stage: &bae_model::Stage, mask: &RenderMask) -> bool {
    let view = stage.prim(&mask.path);
    view.is_some_and(|v| v.value("psd:channel_mask") == Some(&Value::Bool(true)))
}

impl RenderLayer {
    /// Its Quality switch is at Draft (or Wireframe).
    pub fn draft(&self) -> bool {
        self.quality != bae_anim::LayerQuality::Best
    }

    pub(crate) fn resolve_photoshop_group(
        &mut self,
        stage: &bae_model::Stage,
        assets: &crate::assets::AssetFiles,
    ) {
        let LayerContent::Comp(nested) = &mut self.content else {
            return;
        };
        let Some(index) = self.masks.iter().position(|m| {
            stage
                .prim(&m.path)
                .is_some_and(|p| p.value("psd:channel_mask") == Some(&Value::Bool(true)))
        }) else {
            return;
        };
        let mask = self.masks.remove(index);
        if mask.mode == MaskMode::None {
            return;
        }
        let Some(view) = stage.prim(&mask.path) else {
            return;
        };
        let Some(mut selection) = bae_model::psd::LayerImage::from_asset(&view) else {
            return;
        };
        let Some(Value::Vec2(origin)) = view.value("psd:origin") else {
            return;
        };
        let size = [nested.width, nested.height];
        selection.mask = bae_model::psd::PixelMask::Group {
            origin: origin.map(|v| v as i32),
            size,
            inverted: mask.inverted ^ (mask.mode == MaskMode::Subtract),
            density: (mask.opacity.clamp(0., 1.) * 65535.).round() as u16,
        };
        let footage = FootageRef {
            asset: mask.path.clone(),
            name: mask.path.name().to_owned(),
            file: assets.file(&view).ok().flatten(),
            size: Some(size),
            source_time: Time::ZERO,
            sequence: None,
            alphabetical: false,
            range: None,
            file_revision: bae_model::asset::file_revision(&view),
            psd_layer: Some(selection),
            blend: None,
            pass: None,
            proxy_of: None,
            color: Default::default(),
        };
        let mut stencil = Self::new(mask.path, LayerContent::Footage(footage));
        stencil.blend_mode = BlendMode::StencilAlpha;
        let nested = Arc::make_mut(nested);
        for layer in &mut nested.layers {
            if let Some(matte) = &mut layer.track_matte {
                matte.layer += 1;
            }
        }
        nested.layers.insert(0, stencil);
    }
    /// A Photoshop pixel mask samples the source channel. Timeline mask controls
    /// edit that channel without tracing soft edges into a polygon.
    pub fn resolve_photoshop_mask(&mut self, stage: &bae_model::Stage) {
        if let LayerContent::Custom(c) = &self.content
            && let Some(photo) = c.data.downcast_ref::<PhotoRef>()
            && let Some(mask) = self.channel_mask(stage)
        {
            let mut h = FxHasher::default();
            (c.hash, mask).hash(&mut h);
            let photo = PhotoRef {
                mask,
                ..photo.clone()
            };
            self.content = LayerContent::Custom(CustomContent {
                hash: h.finish(),
                data: Arc::new(photo),
                ..c.clone()
            });
            self.masks.retain(|m| !is_channel_mask(stage, m));
            return;
        }
        let LayerContent::Footage(f) = &mut self.content else {
            return;
        };
        if f.psd_layer.is_none() {
            return;
        }
        if !stage
            .prim(&self.path)
            .is_some_and(|p| p.value("psd:separate_vectors") == Some(&Value::Bool(true)))
            && let Ok(folder) = f.asset.child("masks")
        {
            for path in stage.children(&folder) {
                let Some(mask) = stage.prim(&path) else {
                    continue;
                };
                let Some(Value::Bezier(shape)) = mask.value("path") else {
                    continue;
                };
                self.masks.push(RenderMask {
                    path: path.clone(),
                    shape: BezierPath::clone(shape),
                    mode: mask
                        .value("mode")
                        .and_then(Value::as_str)
                        .and_then(MaskMode::from_token)
                        .unwrap_or_default(),
                    inverted: mask
                        .value("inverted")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    opacity: 1.,
                    feather: [0.; 2],
                    expansion: 0.,
                    linear_falloff: false,
                    motion: Vec::new(),
                });
            }
        }
        let Some(mask) = self.channel_mask(stage) else {
            return;
        };
        if let LayerContent::Footage(f) = &mut self.content
            && let Some(sel) = &mut f.psd_layer
        {
            sel.mask = mask;
        }
        self.masks.retain(|m| !is_channel_mask(stage, m));
    }

    /// The mask of its source that is among its own masks. `None`: it is as the source says.
    fn channel_mask(&self, stage: &bae_model::Stage) -> Option<bae_model::psd::PixelMask> {
        use bae_model::psd::PixelMask;
        let view = stage.prim(&self.path)?;
        if view.value("psd:separate_mask") != Some(&Value::Bool(true)) {
            return None;
        }
        let mut masks = self.masks.iter().rev();
        let mask = masks.find(|m| is_channel_mask(stage, m) && m.mode != MaskMode::None);
        Some(mask.map_or(PixelMask::Disabled, |m| PixelMask::Channel {
            inverted: m.inverted ^ (m.mode == MaskMode::Subtract),
            density: (m.opacity.clamp(0., 1.) * 65535.).round() as u16,
        }))
    }

    /// A visible, active, Normal layer with identity transform and full opacity.
    pub fn new(path: PrimPath, content: LayerContent) -> Self {
        Self {
            path,
            pace: bae_anim::Pace::Unknown,
            time: Time::ZERO,
            start_time: Time::ZERO,
            time_scale: 1.0,
            in_point: Time::ZERO,
            out_point: Time::MAX,
            content,
            transform: DAffine2::IDENTITY,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            quality: bae_anim::LayerQuality::Best,
            pixel_aspect: 1.0,
            duration: Time::ZERO,
            bicubic: false,
            extrusion: 0.0,
            bevel: None,
            preserve_transparency: false,
            track_matte: None,
            visible: true,
            active: true,
            inert: false,
            adjustment: false,
            masks: Vec::new(),
            effects: Vec::new(),
            effect_masks: Vec::new(),
            layer_styles: None,
            matrix_3d: None,
            world_3d: None,
            motion_samples: Arc::new([]),
            content_samples: Arc::new([]),
            material: Material::default(),
            continuous: false,
            read_precomps: Vec::new(),
            transition: None,
        }
    }

    /// Hash of the layer's own pixels in layer space (content, masks, effects),
    /// independent of transform, opacity and blending.
    pub fn content_hash(&self) -> u64 {
        let mut h = FxHasher::default();
        self.hash_content(&mut h, None);
        h.finish()
    }

    pub(crate) fn hash_content(&self, h: &mut impl Hasher, effects: Option<&crate::EffectLibrary>) {
        self.in_point.hash(h);
        self.content.hash_into(h, effects);
        self.masks.len().hash(h);
        for m in &self.masks {
            m.hash_into(h);
        }
        if let Some(styles) = &self.layer_styles {
            styles.hash_into(h);
        }
        self.effects.len().hash(h);
        for e in &self.effects {
            e.hash_into(h);
            // A plug-in's picture of an effect BAE has too is another one.
            let effect = effects.and_then(|all| all.get(&e.effect));
            if let Some(plugin) = effect.and_then(|e| e.def().plugin.as_ref()) {
                plugin.id.hash(h);
                plugin.version.hash(h);
            }
            if let Some(variant) = effect.map(|e| e.variant()).filter(|v| *v != 0) {
                variant.hash(h);
            }
        }
        for (effect, mask) in &self.effect_masks {
            effect.hash(h);
            mask.hash_into(h);
        }
        for (layer, nested) in &self.read_precomps {
            layer.hash(h);
            nested.hash_content(h, effects);
        }
        if let Some(t) = &self.transition {
            (t.at.progress.to_bits(), t.at.step.to_bits(), t.at.sides).hash(h);
            if let Some(comes) = &t.comes {
                comes.hash_content(h, effects);
            }
        }
    }

    pub(crate) fn hash_composite(
        &self,
        h: &mut impl Hasher,
        effects: Option<&crate::EffectLibrary>,
    ) {
        self.path.hash(h);
        self.hash_content(h, effects);
        for v in self.transform.to_cols_array() {
            v.to_bits().hash(h);
        }
        self.opacity.to_bits().hash(h);
        self.blend_mode.hash(h);
        self.quality.hash(h);
        self.pixel_aspect.to_bits().hash(h);
        self.duration.hash(h);
        self.bicubic.hash(h);
        // Collapse Transformations / Continuously Rasterize changes how it draws.
        self.continuous.hash(h);
        self.extrusion.to_bits().hash(h);
        if let Some(b) = &self.bevel {
            (b.style, b.inward).hash(h);
            [b.depth, b.hole_scale].map(f64::to_bits).hash(h);
        }
        self.preserve_transparency.hash(h);
        self.track_matte.hash(h);
        self.visible.hash(h);
        self.active.hash(h);
        self.adjustment.hash(h);
        if let Some(m) = &self.matrix_3d {
            hash_mat4(m, h);
            self.material.hash_into(h);
        }
        self.content_samples.len().hash(h);
        for content in self.content_samples.iter() {
            content.hash_into(h, effects);
        }
        self.motion_samples.len().hash(h);
        for s in self.motion_samples.iter() {
            for v in s.transform.to_cols_array() {
                v.to_bits().hash(h);
            }
            if let Some(m) = &s.matrix_3d {
                hash_mat4(m, h);
            }
        }
    }
}

fn hash_mat4(m: &DMat4, h: &mut impl Hasher) {
    for v in m.to_cols_array() {
        v.to_bits().hash(h);
    }
}

pub(crate) fn hash_light(l: &Light, h: &mut impl Hasher) {
    (l.kind, l.falloff, l.casts_shadows, l.scope_below).hash(h);
    if let Some(e) = &l.environment {
        e.layer.hash(h);
        e.background.map(|b| b.map(f32::to_bits)).hash(h);
    }
    hash_mat4(&l.world, h);
    l.point_of_interest.to_array().map(f64::to_bits).hash(h);
    l.color.map(f32::to_bits).hash(h);
    [
        l.intensity,
        l.cone_angle,
        l.cone_feather,
        l.radius,
        l.falloff_distance,
        l.shadow_darkness,
        l.shadow_diffusion,
    ]
    .map(f32::to_bits)
    .hash(h);
}

pub(crate) fn hash_camera(c: &Option<Camera>, h: &mut impl Hasher) {
    c.is_some().hash(h);
    if let Some(c) = c {
        hash_mat4(&c.world, h);
        c.zoom.to_bits().hash(h);
        if let crate::camera::Projection::Orthographic { scale } = c.projection {
            scale.to_bits().hash(h);
        }
        // Depth of field changes the pixels of 3D layers.
        c.depth_of_field.hash(h);
        if c.depth_of_field {
            let i = &c.iris;
            for v in [
                c.focus_distance,
                c.aperture,
                c.blur_level,
                i.rotation,
                i.roundness,
                i.aspect_ratio,
                i.diffraction_fringe,
                i.highlight_gain,
                i.highlight_threshold,
                i.highlight_saturation,
            ] {
                v.to_bits().hash(h);
            }
            i.shape.hash(h);
        }
    }
}

/// A layer's track matte.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TrackMatte {
    /// Index of the matte layer in [`RenderComp::layers`].
    pub layer: usize,
    /// Alpha / luma, normal / inverted.
    pub mode: TrackMatteMode,
}

/// What a layer draws, in layer space (origin top-left, pixels).
#[derive(Clone, Debug, Default)]
pub enum LayerContent {
    /// Nothing (null, camera, light, audio, or a layer without a source).
    #[default]
    None,
    /// A solid colour rectangle `[0, width) × [0, height)`.
    Solid {
        /// Straight RGBA in the working space.
        color: [f32; 4],
        /// Width in pixels.
        width: u32,
        /// Height in pixels.
        height: u32,
    },
    /// A still image or a frame of a footage item.
    Footage(FootageRef),
    /// A nested composition, already evaluated at the mapped time.
    Comp(Arc<RenderComp>),
    /// Content drawn by a registered [`crate::source::SourceProvider`] (shapes and
    /// text from 05, plugin generators …).
    Custom(CustomContent),
    /// A 3D model (glTF / GLB / OBJ, [`crate::model`]), drawn through the
    /// camera with a depth buffer.
    Model(ModelRef),
    /// A parametric mesh (AE 26's 3D shapes, [`crate::model::shapes`]), drawn
    /// like a model.
    Mesh(Box<bae_anim::MeshState>),
}

/// A 3D model layer's source.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ModelRef {
    /// The `Asset` prim.
    pub asset: PrimPath,
    /// The resolved file (`None` when missing: colour bars are drawn).
    pub file: Option<crate::model::ModelFile>,
    /// The clip of the file the layer plays.
    pub playing: Option<Playing>,
}

/// A clip of a model file at the layer's time.
#[derive(Clone, Debug)]
pub struct Playing {
    pub clip: String,
    /// Into the clip, in seconds.
    pub seconds: f64,
    /// Starts over at its end; otherwise its last picture stays.
    pub repeats: bool,
}

impl Playing {
    /// The model's pose; `None` when it has no such clip.
    pub fn pose(
        &self,
        motion: &crate::model::motion::Motion,
    ) -> Option<crate::model::motion::Pose> {
        let index = motion.chosen(&self.clip)?;
        let long = f64::from(motion.clips[index].seconds);
        let at = if self.repeats && long > 0.0 {
            self.seconds.rem_euclid(long)
        } else {
            self.seconds.clamp(0.0, long)
        };
        Some(motion.pose(Some(index), at as f32))
    }

    fn bits(&self) -> (&str, u64, bool) {
        (&self.clip, self.seconds.to_bits(), self.repeats)
    }
}

impl PartialEq for Playing {
    fn eq(&self, other: &Self) -> bool {
        self.bits() == other.bits()
    }
}

impl Eq for Playing {}

impl std::hash::Hash for Playing {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.bits().hash(state);
    }
}

/// Provider ID of vector footage: Illustrator and PDF files imported as
/// footage (their first artboard, drawn as vectors at any scale).
pub const VECTOR_FOOTAGE_PROVIDER: &str = "bae.vector-footage";

/// What [`VECTOR_FOOTAGE_PROVIDER`] draws (`CustomContent::data`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct VectorFootageRef {
    /// The `Asset` prim.
    pub asset: PrimPath,
    /// The resolved file (`None` when missing; draws nothing).
    pub file: Option<PathBuf>,
    /// How its colors enter the buffers.
    pub color: Arc<FootageColor>,
    /// `asset` is a drawing of the project, or a part of one, and there is no file.
    pub drawing: Option<crate::DrawingRef>,
}

/// Provider ID of photo documents of the project and their layers
/// ([`bae_model::document::photo`]): pixels, as large as they are.
pub const PHOTO_PROVIDER: &str = "bae.photo";

/// What [`PHOTO_PROVIDER`] draws (`CustomContent::data`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PhotoRef {
    /// The document; its `source` is what of it is shown.
    pub of: crate::DrawingRef,
    pub take: bae_model::document::Take,
    /// Where the corner of who shows it is in the document, and how large that is.
    pub origin: [i32; 2],
    pub size: [u32; 2],
    /// Of a layer: its mask as who shows it has it.
    pub mask: bae_model::psd::PixelMask,
    /// How its colors enter the buffers.
    pub color: Arc<FootageColor>,
}

impl LayerContent {
    /// Whether it is drawn anew at every size: shapes, texts, not pixels.
    pub(crate) fn has_outlines(&self) -> bool {
        matches!(self, LayerContent::Custom(c) if c.provider != PHOTO_PROVIDER)
    }

    /// Size of the content in layer pixels, when known without decoding.
    pub fn known_size(&self) -> Option<[u32; 2]> {
        match self {
            LayerContent::None => None,
            LayerContent::Solid { width, height, .. } => Some([*width, *height]),
            LayerContent::Footage(f) => f.size,
            LayerContent::Comp(c) => Some([c.width, c.height]),
            LayerContent::Custom(c) => c.size,
            LayerContent::Model(_) | LayerContent::Mesh(_) => None,
        }
    }

    fn hash_into(&self, h: &mut impl Hasher, effects: Option<&crate::EffectLibrary>) {
        std::mem::discriminant(self).hash(h);
        match self {
            LayerContent::None => {}
            LayerContent::Solid {
                color,
                width,
                height,
            } => {
                color.map(f32::to_bits).hash(h);
                width.hash(h);
                height.hash(h);
            }
            LayerContent::Footage(f) => {
                f.asset.hash(h);
                f.file.hash(h);
                f.source_time.hash(h);
                f.sequence.hash(h);
                f.range.hash(h);
                f.psd_layer.hash(h);
                f.file_revision.hash(h);
                f.blend.hash(h);
                // (Else a frame is the same in every pass.)
                if f.blend.is_some() {
                    f.pass.hash(h);
                }
                f.color.hash(h);
                if f.proxy_of.is_some() {
                    f.size.hash(h);
                }
            }
            LayerContent::Comp(c) => c.hash_content(h, effects),
            LayerContent::Custom(c) => {
                c.provider.hash(h);
                c.prim.hash(h);
                c.hash.hash(h);
            }
            LayerContent::Model(m) => m.hash(h),
            LayerContent::Mesh(m) => crate::model::shapes::hash_shape(m, h),
        }
    }
}

/// An item's name: its `name` attribute, else its prim name.
pub fn item_name(view: &bae_model::PrimView<'_>) -> String {
    match view.value("name") {
        Some(bae_model::Value::String(s)) if !s.is_empty() => s.clone(),
        _ => view.name().to_owned(),
    }
}

/// The name of the item at `path` (its prim name when it does not exist).
pub fn item_name_of(stage: &bae_model::Stage, path: &PrimPath) -> String {
    stage
        .prim(path)
        .map_or_else(|| path.name().to_owned(), |v| item_name(&v))
}

/// A footage frame (image file, image sequence or video frame).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FootageRef {
    /// The `Asset` prim.
    pub asset: PrimPath,
    /// The item's name (AE writes it on the colour bars drawn when the file
    /// is missing or cannot be read).
    pub name: String,
    /// The resolved file (`None` when missing; renders nothing and warns).
    pub file: Option<PathBuf>,
    /// Pixel size if the evaluator knows it (from asset metadata); otherwise the
    /// renderer reads it from the file.
    pub size: Option<[u32; 2]>,
    /// Time inside the footage (after time remapping / stretch).
    pub source_time: Time,
    /// Image sequences: the frame rate of the sequence (its numbered files are
    /// frames from `file` on); `None` opens `file` alone (a still or a movie).
    pub sequence: Option<FrameRate>,
    /// Sequence uses actual filenames sorted alphabetically.
    pub alphabetical: bool,
    /// The first and the last frame number of the sequence that are used
    /// ([`bae_model::asset::sequence_range`]).
    pub range: Option<(i64, i64)>,
    pub file_revision: i64,
    pub psd_layer: Option<bae_model::psd::LayerImage>,
    /// Frame blending, when the comp and layer switches are on.
    pub blend: Option<FrameBlend>,
    /// Footage that plays more than once: `source_time` is a time in one pass.
    pub pass: Option<InPass>,
    /// The footage item or comp this proxy stands in for (AE File ▸ Set
    /// Proxy): `file` is the proxy, drawn at `size`, the item's own size,
    /// whatever the proxy's resolution.
    pub proxy_of: Option<PrimPath>,
    /// How its pixels enter the buffers.
    pub color: Arc<FootageColor>,
}

/// How footage pixels are converted into the buffers: AE's Interpret Footage
/// ▸ Color against the project's working space (decoded to linear light
/// with Linearize Working Space). Unmanaged projects take the numbers as
/// they are, but for those of linear light (EXR, float TIFF), which they
/// encode.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FootageColor {
    /// The item's interpretation (its `color_space` override and Interpret
    /// As Linear Light).
    pub interpretation: bae_color::Interpretation,
    /// The project's colour settings.
    pub working: bae_color::WorkingSpace,
    /// Interpret Footage ▸ Alpha: the item's alpha over the file's own tag
    /// (`None`: the file's).
    pub alpha: Option<FootageAlpha>,
    /// Interpret Footage ▸ Invert Alpha.
    pub invert_alpha: bool,
    /// Interpret Footage ▸ Premultiplied – Matted With Color: the matte
    /// (16-bit straight RGB) when it is not black.
    pub matte: Option<[u16; 3]>,
    /// Nothing is clipped in projects of 8 and 16 bits either: the picture of
    /// an environment light (AE 26.2.1).
    pub whole: bool,
    /// The colours under its transparent pixels are wanted
    /// ([`crate::Effect::takes_hidden_colors`]): its pictures are not multiplied with
    /// their alpha.
    pub hidden: bool,
}

/// Interpret Footage ▸ Alpha (AE): ignore it, straight (unmatted), or
/// premultiplied.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FootageAlpha {
    Ignore,
    Straight,
    Premultiplied,
}

impl FootageColor {
    /// The footage item `asset` of `stage`'s project.
    pub fn of(stage: &bae_model::Stage, asset: &PrimPath) -> Arc<Self> {
        let view = stage.prim(asset);
        let text = |attr: &str| {
            view.as_ref()
                .and_then(|v| v.value(attr).and_then(Value::as_str).map(str::to_owned))
        };
        let mut space = text("color_space").unwrap_or_default();
        let mut linear_light = match text("linear_light").as_deref() {
            Some("off") => bae_color::LinearLight::Off,
            Some("on") => bae_color::LinearLight::On,
            _ => bae_color::LinearLight::On32Bpc,
        };
        let alpha = match text("alpha_mode").as_deref() {
            Some("ignore") => Some(FootageAlpha::Ignore),
            Some("straight") => Some(FootageAlpha::Straight),
            Some("premultiplied") => Some(FootageAlpha::Premultiplied),
            _ => None,
        };
        let invert_alpha = view
            .as_ref()
            .and_then(|v| v.value("invert_alpha").and_then(Value::as_bool))
            == Some(true);
        let matte = match view.as_ref().and_then(|v| v.value("premultiply_color")) {
            Some(Value::Color([r, g, b, _])) if alpha == Some(FootageAlpha::Premultiplied) => {
                Some([r, g, b].map(|v| (v.clamp(0.0, 1.0) * 65535.0).round() as u16))
                    .filter(|rgb| *rgb != [0; 3])
            }
            _ => None,
        };
        let working = project_working_space(stage);
        // Of the project's configuration each file has a space, light or not.
        if let Some(config) = &working.ocio {
            let file = view
                .as_ref()
                .and_then(bae_model::asset::AssetFile::from_prim);
            let file = file.as_ref().map_or("", |f| f.original.as_str());
            space = match working.is_managed() {
                true => bae_color::ocio::id_of_file(config, &space, file),
                false => String::new(),
            };
            linear_light = bae_color::LinearLight::Off;
        }
        Arc::new(FootageColor {
            interpretation: bae_color::Interpretation::from_footage_attr(&space)
                .with_linear_light(linear_light),
            working,
            alpha,
            invert_alpha,
            matte,
            whole: false,
            hidden: false,
        })
    }

    /// How the colors of a drawing (Illustrator, PDF) enter the buffers: they
    /// are sRGB, as After Effects takes them. `None`: as they are.
    pub fn of_drawing(&self) -> Option<bae_color::ColorTransform> {
        let to = bae_color::interpret::input_transform(
            &bae_color::interpret::SourceTags::srgb(),
            &self.interpretation,
            &self.working,
            bae_color::interpret::Samples::Whole,
            bae_color::ae_working_space,
        );
        to.ok().filter(|to| !to.is_identity())
    }
}

/// Frame blending of a footage layer (AE-CMP-065): the source frames one comp
/// frame covers are mixed with AE's Frame Mix weights.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FrameBlend {
    /// The source time one comp frame spans (playback speed × frame duration).
    pub span: Time,
    /// Pixel Motion (optical flow) was asked for. It renders as Frame Mix with a
    /// warning for now; a flow pass would replace the mix with a warp of the two
    /// nearest frames (the same flow as the Pixel Motion Blur effect).
    pub pixel_motion: bool,
}

/// The pass of a footage item that plays more than once (Interpret Footage's
/// "Loop") a frame is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InPass {
    /// Frames of a pass.
    pub frames: i64,
    pub first: bool,
    pub last: bool,
}

impl InPass {
    /// That of the footage item `item` at item time `time`.
    pub fn of(item: &bae_model::PrimView<'_>, time: Time) -> Option<Self> {
        let passes = bae_model::asset::Passes::of(item)?;
        let (pass, _) = passes.at(time);
        Some(InPass {
            frames: passes.frames()?,
            first: pass == 0,
            last: pass + 1 == passes.count(),
        })
    }

    /// The frame of the file for frame `frame` of the pass: past a seam one of
    /// the pass before or after, past the item's ends the frame there.
    pub fn frame(self, frame: i64) -> i64 {
        let outside = if frame < 0 { self.first } else { self.last };
        if outside {
            frame.clamp(0, self.frames - 1)
        } else {
            frame.rem_euclid(self.frames)
        }
    }
}

/// Content drawn by a [`crate::source::SourceProvider`].
#[derive(Clone)]
pub struct CustomContent {
    /// Provider ID, e.g. `bae.vector` or `com.example.particles`.
    pub provider: String,
    /// The prim the content comes from (usually the layer).
    pub prim: PrimPath,
    /// Layer-space size if known up front.
    pub size: Option<[u32; 2]>,
    /// Hash of every input that affects the pixels (the provider's cache key).
    pub hash: u64,
    /// Provider-specific evaluated data.
    pub data: Arc<dyn Any + Send + Sync>,
}

impl fmt::Debug for CustomContent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CustomContent")
            .field("provider", &self.provider)
            .field("prim", &self.prim)
            .field("size", &self.size)
            .field("hash", &self.hash)
            .finish_non_exhaustive()
    }
}

/// An evaluated mask (rendered by [`crate::mask`]).
#[derive(Clone, Debug, PartialEq)]
pub struct RenderMask {
    /// The `Mask` prim.
    pub path: PrimPath,
    /// Mask path in layer pixels.
    pub shape: BezierPath,
    /// Combination with the masks above.
    pub mode: MaskMode,
    /// 反转
    pub inverted: bool,
    /// Mask opacity `[0, 1]`.
    pub opacity: f32,
    /// Feather radius (x, y) in pixels.
    pub feather: [f32; 2],
    /// Expansion in pixels (negative contracts).
    pub expansion: f32,
    /// Feather Falloff Linear (AE-CMP-042); `false`: Smooth, AE's default. Only
    /// variable-width feather points use it (checked in AE 26.2.1).
    pub linear_falloff: bool,
    /// The path at each motion-blur sample time (Layer > Mask > Motion Blur,
    /// AE-CMP-046): the coverage is their average. Empty: the path at the
    /// frame time.
    pub motion: Vec<BezierPath>,
}

impl RenderMask {
    pub(crate) fn hash_into(&self, h: &mut impl Hasher) {
        self.path.hash(h);
        hash_bezier(&self.shape, h);
        self.mode.hash(h);
        self.inverted.hash(h);
        self.opacity.to_bits().hash(h);
        self.feather.map(f32::to_bits).hash(h);
        self.expansion.to_bits().hash(h);
        self.linear_falloff.hash(h);
        self.motion.len().hash(h);
        for p in &self.motion {
            hash_bezier(p, h);
        }
    }
}

/// An evaluated effect instance.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderEffect {
    /// The `Effect` prim.
    pub path: PrimPath,
    /// Effect ID (the AE match name for AE effects, e.g. `ADBE Gaussian Blur 2`).
    pub effect: String,
    /// Effect switch (fx).
    pub enabled: bool,
    /// Parameter values at this time by parameter ID (`param:0001` → 1, the AE
    /// parameter matchName suffix; see `bae_model::effect`).
    pub params: Vec<(u32, Value)>,
}

impl RenderEffect {
    /// The value of parameter `id`.
    pub fn param(&self, id: u32) -> Option<&Value> {
        self.params.iter().find(|(n, _)| *n == id).map(|(_, v)| v)
    }

    pub(crate) fn hash_into(&self, h: &mut impl Hasher) {
        self.path.hash(h);
        self.effect.hash(h);
        self.enabled.hash(h);
        for (id, value) in &self.params {
            id.hash(h);
            hash_value(value, h);
        }
    }
}

/// Hashes a [`Value`] (floats by bit pattern).
pub fn hash_value(value: &Value, h: &mut impl Hasher) {
    std::mem::discriminant(value).hash(h);
    match value {
        Value::Float(v) => v.to_bits().hash(h),
        Value::Int(v) => v.hash(h),
        Value::Bool(v) => v.hash(h),
        Value::String(v) | Value::Enum(v) => v.hash(h),
        Value::Vec2(v) => v.map(f64::to_bits).hash(h),
        Value::Vec3(v) => v.map(f64::to_bits).hash(h),
        Value::Color(v) => v.map(f64::to_bits).hash(h),
        Value::Bezier(b) => hash_bezier(b, h),
        Value::Tiles(t) => t.places().flatten().for_each(|t| (t.at, t.content).hash(h)),
        Value::Outline(o) => {
            for contour in &o.contours {
                contour.closed.hash(h);
                contour.anchors.len().hash(h);
                for a in &contour.anchors {
                    [a.at, a.into, a.out].map(|p| p.map(f64::to_bits)).hash(h);
                }
            }
        }
        Value::AssetRef(p) | Value::PrimRef(p) => p.hash(h),
        Value::Bytes(b) => b.hash(h),
        Value::FloatList(l) => {
            l.len().hash(h);
            for v in l {
                v.to_bits().hash(h);
            }
        }
        Value::Time(t) => t.hash(h),
        Value::FrameRate(r) => r.hash(h),
        // Rare and large: hash the canonical JSON.
        Value::TextDocument(doc) => serde_json::to_vec(doc).unwrap().hash(h),
    }
}

fn hash_bezier(b: &BezierPath, h: &mut impl Hasher) {
    b.closed.hash(h);
    for list in [&b.vertices, &b.in_tangents, &b.out_tangents] {
        list.len().hash(h);
        for p in list.iter() {
            p.map(f64::to_bits).hash(h);
        }
    }
    b.feather.len().hash(h);
    for f in &b.feather {
        f.segment.hash(h);
        [f.t, f.radius, f.tension, f.corner_angle]
            .map(f64::to_bits)
            .hash(h);
        f.hold.hash(h);
        f.inner.hash(h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PrimPath {
        PrimPath::new(s).unwrap()
    }

    /// Interpret Footage ▸ Alpha and Invert Alpha reach the footage's
    /// conversion (they changed nothing before).
    #[test]
    fn footage_takes_the_items_alpha_interpretation() {
        let mut stage = bae_model::Stage::new();
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let item = p("/clip");
        stage
            .transact(&author, "setup", |tx| {
                tx.apply(bae_model::Op::CreatePrim {
                    path: item.clone(),
                    specifier: Default::default(),
                    prim_type: Some(bae_model::PrimType::ASSET),
                    index: None,
                })?;
                for (attr, value) in [
                    ("alpha_mode", Value::Enum("premultiplied".into())),
                    ("invert_alpha", Value::Bool(true)),
                    ("premultiply_color", Value::Color([1.0, 0.0, 0.0, 1.0])),
                ] {
                    tx.apply(bae_model::Op::SetValue {
                        path: item.clone(),
                        attr: attr.into(),
                        value: Some(value),
                    })?;
                }
                Ok::<_, bae_model::ModelError>(())
            })
            .unwrap();
        let color = FootageColor::of(&stage, &item);
        assert_eq!(color.alpha, Some(FootageAlpha::Premultiplied));
        assert!(color.invert_alpha);
        assert_eq!(color.matte, Some([65535, 0, 0]));
        let plain = FootageColor::of(&stage, &p("/none"));
        assert_eq!((plain.alpha, plain.invert_alpha), (None, false));
    }

    fn solid(path: &str, color: [f32; 4]) -> RenderLayer {
        RenderLayer::new(
            p(path),
            LayerContent::Solid {
                color,
                width: 100,
                height: 100,
            },
        )
    }

    #[test]
    fn hashes_track_relevant_changes() {
        let mut comp = RenderComp::new(p("/comps/main"), 1920, 1080);
        comp.layers
            .push(solid("/comps/main/layers/a", [1.0, 0.0, 0.0, 1.0]));
        let base = comp.content_hash();
        let content = comp.layers[0].content_hash();

        comp.background = [1.0; 4];
        assert_eq!(
            comp.content_hash(),
            base,
            "background is not part of the composite"
        );

        comp.layers[0].opacity = 0.5;
        assert_ne!(comp.content_hash(), base);
        assert_eq!(
            comp.layers[0].content_hash(),
            content,
            "opacity is not layer content"
        );

        comp.layers[0].content = LayerContent::Solid {
            color: [0.0, 1.0, 0.0, 1.0],
            width: 100,
            height: 100,
        };
        assert_ne!(comp.layers[0].content_hash(), content);
    }

    #[test]
    fn dependencies_cover_nested_comps_and_footage() {
        let mut inner = RenderComp::new(p("/comps/inner"), 100, 100);
        inner.time = Time::from_flicks(5);
        let mut comp = RenderComp::new(p("/comps/main"), 1920, 1080);
        comp.time = Time::from_flicks(10);
        comp.layers.push(RenderLayer::new(
            p("/comps/main/layers/pre"),
            LayerContent::Comp(Arc::new(inner)),
        ));
        comp.layers.push(RenderLayer::new(
            p("/comps/main/layers/img"),
            LayerContent::Footage(FootageRef {
                asset: p("/assets/img"),
                name: "img".into(),
                file: None,
                size: None,
                source_time: Time::ZERO,
                sequence: None,
                alphabetical: false,
                range: None,
                psd_layer: None,
                file_revision: 0,
                blend: None,
                pass: None,
                proxy_of: None,
                color: Default::default(),
            }),
        ));
        let deps = comp.dependencies();
        assert!(deps.contains(&Dependency {
            path: p("/comps/main"),
            time: Time::from_flicks(10)
        }));
        assert!(deps.contains(&Dependency {
            path: p("/comps/inner"),
            time: Time::from_flicks(5)
        }));
        assert!(deps.contains(&Dependency {
            path: p("/assets/img"),
            time: Time::ZERO
        }));
        // main, its two layers, inner, and the footage asset.
        assert_eq!(deps.len(), 5);
    }
}
