//! The render graph: what to draw, in which order, and which pixels are needed.
//!
//! [`build`] turns a [`RenderComp`] plus a [`RenderRequest`] into a DAG of
//! [`Node`]s, children before parents (so `nodes` is already a valid execution
//! order). Node kinds follow AE's per-layer pipeline:
//!
//! ```text
//! layer content (solid / Source / nested Composite)
//!   → masks (Mask) → effects (Effect …) ───────────┐
//!                                                  ├→ LayerOp in the parent Composite:
//! track matte layer → matte Composite ─────────────┘   transform · opacity · matte · blend
//! ```
//! Shape and text layers move the transform (including shutter samples and
//! camera projection) before effects. Their outer draw has identity placement.
//!
//! Adjustment layers: the layers below are composited into a backdrop, the
//! backdrop runs through the adjustment layer's effects, and a [`MixNode`]
//! blends the result back by the adjustment layer's own coverage (its pixels'
//! alpha with masks, track matte and opacity). Layers above draw on top.
//!
//! Masks: a [`MaskNode`] computes the layer's combined mask in layer space. Without
//! effects the layer op samples it while drawing (no extra pass over the layer);
//! with effects a one-op layer-space Composite applies it before the first effect.
//! The masks' support (where the result can be non-zero) shrinks the layer's
//! bounds, so a small mask on a large layer draws only its own area.
//!
//! **ROI negotiation.** Every node has a `rect`: the part of its output that is
//! actually needed. The root composite needs the request ROI; a layer op needs the
//! part of the layer that lands inside its composite's rect (its destination
//! bounds); the inverse transform of that region is the layer content's ROI; each
//! effect maps its output ROI to the input ROI it needs ([`Effect::input_roi`]);
//! nested comps render only the requested part. Layers whose bounds miss the ROI
//! are culled, and so are layers whose (non-inverted) matte is empty.
//!
//! **Spaces and units.** Every node lives in a *space* (a comp's pixel space or a
//! layer's pixel space) measured in full-resolution pixels. Its output texels are
//! `pixel_scale` space pixels wide (2 at half resolution), so `rect` is in units of
//! texels of that space. Layer-op transforms stay in full-resolution pixels; the
//! executor combines them with the actual images' scale and placement.
//!
//! **3D layers and motion blur.** The stack is split into 3D groups
//! ([`crate::three_d::segments`], AE-CMP-406); the layers of a group are drawn
//! in the camera's depth order, cut at intersections
//! ([`crate::three_d::draw_order`]). A 3D layer's op carries its homography
//! through the camera ([`LayerOp::projection`]); bounds and ROI come from the
//! part of the layer in front of the near plane that lands in the canvas. A
//! motion-blurred layer's op carries its placement at every sample
//! ([`LayerOp::motion`]; 2D layers get AE's adaptive count): its bounds are the
//! union over the shutter, its content is rendered once.
//!
//! **Cache keys.** Each node carries `key`, a hash of (prim, time, every parameter
//! that affects its pixels, rect, scale) – the `(Prim, time, parameter hash)` key
//! of ARCHITECTURE §5. Identical subgraphs within a frame are shared.

mod cover;
pub use cover::{Layers, ShownSoon, Upcoming};
pub mod layer_styles;
mod model_samples;
mod under;

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use bae_model::effect::layer_stage_id;
use bae_model::{PrimPath, Time, Value};
use glam::{DAffine2, DMat4, DVec2};
use rustc_hash::{FxHashMap, FxHashSet, FxHasher};

use crate::blend::{BlendMode, TrackMatteMode};
use crate::camera::NEAR;
use crate::effect::{
    Colors, Effect, EffectLibrary, EffectParams, LayerDependency, LayerDetail, LayerStage,
    MaskSelect,
};
use crate::error::RenderError;
use crate::frame_blend;
use crate::geom::{IRect, Rect, is_invertible, scale_affine};
use crate::input::{
    CustomContent, FootageRef, LayerContent, RenderComp, RenderEffect, RenderLayer, RenderMask,
};
use crate::light::Lighting;
use crate::mask::MaskStack;
pub use crate::mask::{Expansion, MaskEdge, MaskNode, MaskRaster};
use crate::request::RenderRequest;
use crate::source::{Ink, LayerSource, SourceRequest};
pub use crate::three_d::Homography;
use crate::three_d::{Plate, Segment, draw_order, points_bounds};

/// Maximum nesting of comps (and of mattes of mattes).
pub const MAX_DEPTH: usize = 64;

/// Index of a node in [`RenderGraph::nodes`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u32);

impl NodeId {
    /// As an index.
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// A built render graph.
#[derive(Debug)]
pub struct RenderGraph {
    /// The time of the rendered comp.
    pub time: Time,
    /// Project depth for blend functions with depth-specific arithmetic.
    pub depth: crate::request::BitDepth,
    /// Blend Colors Using 1.0 Gamma on encoded buffers: layers blend in linear
    /// light, straight colour raised to this power and the result back
    /// ([`bae_color::WorkingSpace::blend_gamma`]).
    pub blend_gamma: Option<f32>,
    /// Nodes in execution order (inputs before their consumers).
    pub nodes: Vec<Node>,
    /// The node producing the requested frame.
    pub output: NodeId,
    /// Missing footage, effects and other rendering warnings for logs and the UI.
    pub warnings: Vec<String>,
    /// An effect reads another time of the comp: the frame depends on more than
    /// its own evaluated comp (not frame-cached).
    pub time_dependent: bool,
    /// An effect recognises what it reads by its content key
    /// ([`Effect::traces_inputs`]).
    pub traced: bool,
    /// A layer source was still warming up and is missing (not frame-cached).
    pub incomplete: bool,
    /// Once this was drawn a picture says where it has anything ([`Ink::Later`]), and the
    /// same frame is planned otherwise, with other keys.
    pub later: bool,
    /// The top-level layer each node was planned for, by node index (`None`:
    /// the comp itself). Per-layer render times add up their nodes.
    pub owners: Vec<Option<PrimPath>>,
    /// Sources of layers that are hidden, but not for long
    /// ([`CompFrames::shown_soon`]): decoded, and not drawn unless another
    /// node reads them.
    pub ready: Vec<NodeId>,
    /// What the effect nodes would cover that are cut to what shows of them: their pictures
    /// are parts of the same ones.
    pub(crate) uncut: FxHashMap<NodeId, IRect>,
}

impl RenderGraph {
    /// The frame with nothing in it, incomplete: what it draws with is still
    /// being compiled.
    pub(crate) fn waiting(mut self) -> Self {
        let output = self.nodes.swap_remove(self.output.index());
        let owner = self.owners.get(self.output.index()).cloned().flatten();
        let (prim, time) = match &output.kind {
            NodeKind::Composite(c) => (c.prim.clone(), c.time),
            _ => (PrimPath::root(), Time::ZERO),
        };
        self.nodes = vec![Node {
            kind: NodeKind::Composite(CompositeNode {
                prim,
                time,
                ops: Vec::new(),
                clamp: false,
            }),
            cacheable: false,
            ..output
        }];
        self.owners = vec![owner];
        self.output = NodeId(0);
        self.incomplete = true;
        self
    }

    /// The node with id `id`.
    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.index()]
    }

    /// The output node.
    pub fn output_node(&self) -> &Node {
        self.node(self.output)
    }

    /// How many times each node's output is read (inputs, mattes, effect inputs).
    pub fn use_counts(&self) -> Vec<u32> {
        let mut counts = vec![0u32; self.nodes.len()];
        for node in &self.nodes {
            node.kind.for_each_input(|id| counts[id.index()] += 1);
        }
        counts
    }

    /// Texels of the pictures the effects make.
    pub fn effect_texels(&self) -> u64 {
        let effects = (self.nodes.iter()).filter(|n| matches!(n.kind, NodeKind::Effect(_)));
        effects.map(|n| n.rect.area()).sum()
    }

    /// Number of layer draws over all composites.
    pub fn draw_count(&self) -> usize {
        self.nodes
            .iter()
            .map(|n| match &n.kind {
                NodeKind::Composite(c) => c.ops.len(),
                _ => 0,
            })
            .sum()
    }
}

/// One node of the graph.
#[derive(Debug)]
pub struct Node {
    /// What the node does.
    pub kind: NodeKind,
    /// Needed output region, in texels of the node's space (see module docs).
    pub rect: IRect,
    /// Space pixels per output texel.
    pub pixel_scale: f64,
    /// Cache key.
    pub key: u64,
    /// Whether the result is worth keeping across frames (nested comps, effects).
    pub cacheable: bool,
}

/// Node kinds.
#[derive(Debug)]
pub enum NodeKind {
    /// Layers composited onto transparent black: a comp, a nested comp or a matte.
    Composite(CompositeNode),
    /// A solid colour rectangle rendered into an image (only when an effect or
    /// mask needs the solid as an image; plain solids are drawn directly).
    Fill(FillNode),
    /// Pixels from a [`LayerSource`] (footage, shapes, text, generators).
    Source(SourceNode),
    /// An effect applied to its input.
    Effect(Box<EffectNode>),
    /// A layer's masks combined into one coverage image (layer space).
    Mask(MaskNode),
    /// An adjustment layer's result mixed into its backdrop.
    Mix(MixNode),
    /// A 3D layer drawn alone, blurred by the camera's depth of field.
    DepthBlur(DepthBlurNode),
    /// A 3D model layer drawn through the camera with a depth buffer.
    Mesh(Box<MeshNode>),
    /// An environment light's picture behind the layers, through the camera.
    Sky(Box<SkyNode>),
    /// A lit 3D layer's shadows in its own space.
    ShadowMap(ShadowMapNode),
}

/// The 3D model layers of a 3D group (AE's Advanced 3D models,
/// [`crate::model`]) drawn through the camera into one depth buffer (they
/// intersect each other) and lit by the comp's lights, premultiplied, in the
/// composite's space (`exec/mesh.rs`). The pass also keeps each pixel's
/// camera depth for the planes drawn over the models ([`Occlusion`]).
#[derive(Debug)]
pub struct MeshNode {
    /// Use hardware four-sample coverage on the camera pass.
    pub msaa: bool,
    pub models: Vec<MeshModel>,
    /// The 3D planes of the group that cast shadows on the models (drawn
    /// into the light maps).
    pub planes: Vec<PlaneCaster>,
    pub camera: crate::camera::Camera,
    /// The comp's size in pixels.
    pub comp_size: [u32; 2],
    /// A linear working space (the shading is not display-encoded).
    pub linear: bool,
}

/// A 3D plane casting shadows on models: opaque where its pixels are.
#[derive(Clone, Debug)]
pub struct PlaneCaster {
    /// Layer pixels → comp space.
    pub matrix: DMat4,
    /// The drawn rectangle in layer pixels.
    pub rect: Rect,
    /// Its pixels (alpha decides); `None`: a solid, opaque everywhere.
    pub image: Option<NodeId>,
}

/// One model layer of a [`MeshNode`].
#[derive(Debug)]
pub struct MeshModel {
    /// The layer (diagnostics).
    pub layer: PrimPath,
    pub model: crate::model::Shown,
    pub material: crate::light::Material,
    /// Model space → comp space.
    pub matrix: DMat4,
    /// The lights that reach the layer.
    pub lights: Arc<[crate::light::Light]>,
    /// The layer's opacity.
    pub opacity: f32,
    /// An environment light with a picture (diffuse light and reflections).
    pub environment: Option<EnvironmentInput>,
    /// Material Options: it casts shadows on the models (and itself).
    pub casts_shadows: bool,
    /// Material Options: the models' shadows fall on it.
    pub accepts_shadows: bool,
}

/// Draw complementary pieces of a plane before and after the model.
/// This keeps antialiased and translucent pixels premultiplied exactly once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Occlusion {
    pub behind: bool,
    /// The models' pass (it keeps each pixel's camera depth).
    pub mesh: NodeId,
    /// The plane's camera depth on screen ([`plane_depth`]).
    pub depth: [f64; 3],
    pub orthographic: bool,
}

/// An environment light's picture as a node input (`exec/env.rs`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnvironmentInput {
    /// The source layer's pixels (equirectangular).
    pub input: NodeId,
    /// Width of the map's largest level, in texels.
    pub width: u32,
    /// Comp directions → picture directions (the light's rotation undone).
    pub rotation: DMat4,
    /// Colour × intensity.
    pub tint: [f32; 3],
}

/// AE's Background Visible of an environment light: its picture drawn
/// behind the layers through the camera, premultiplied (`exec/env.rs`).
#[derive(Debug)]
pub struct SkyNode {
    /// The comp (diagnostics).
    pub comp: PrimPath,
    pub environment: EnvironmentInput,
    pub camera: crate::camera::Camera,
    /// The comp's size in pixels.
    pub comp_size: [u32; 2],
    /// Background Opacity, 0–1.
    pub opacity: f32,
    /// Background Blur, 0–1.
    pub blur: f32,
    /// A linear working space (the picture is not display-encoded).
    pub linear: bool,
}

/// How much of each shadow-casting light reaches every point of a lit 3D
/// layer past the layer's shadow casters, in the layer's own pixels (AE's
/// shadow maps): drawn when the layer, its lights or casters change and kept
/// across frames; the layer's draws sample it (`exec/shadowmap.rs`).
#[derive(Debug)]
pub struct ShadowMapNode {
    /// The layer (diagnostics).
    pub layer: PrimPath,
    /// The layer's lighting with its casters.
    pub lighting: Arc<crate::light::Lighting>,
    /// Output texels the layer covers: when they outnumber a map slot's
    /// texels, testing the casters per output pixel costs more than the map.
    pub screen_texels: u64,
    /// Per slot, the key of its contents (the layer, its casters and that
    /// light): a slot whose light did not change is copied, not drawn.
    pub slot_keys: Vec<u64>,
}

/// Depth of field of one 3D layer (AE's camera Depth of Field): the layer
/// drawn alone, blurred per pixel by the distance of its plane from the
/// camera's focus plane (`exec/dof.rs`). All lengths in space pixels.
#[derive(Debug)]
pub struct DepthBlurNode {
    /// The layer (diagnostics).
    pub layer: PrimPath,
    /// The layer drawn alone onto transparent black.
    pub input: NodeId,
    /// `1 / depth` of the layer's plane at space pixel `(x, y)`:
    /// `a·x + b·y + c` (camera-space depth).
    pub inv_depth: [f64; 3],
    /// Camera depth of the plane in focus.
    pub focus: f64,
    /// The blur's diameter far away: at depth `z` it is
    /// `coc · |1 − focus / z|`.
    pub coc: f64,
    /// Largest blur radius over the layer.
    pub max_radius: f64,
    /// The blur's iris and highlights.
    pub iris: bae_anim::Iris,
}

/// `base + (over − base) · coverage.alpha`, per pixel (all three in the
/// node's space; pixels outside an input's rect read as transparent).
#[derive(Debug)]
pub struct MixNode {
    /// The layer (diagnostics).
    pub layer: PrimPath,
    /// The backdrop: the layers below the adjustment layer.
    pub base: NodeId,
    /// The backdrop after the adjustment layer's effects.
    pub over: NodeId,
    /// The image whose alpha `over` gets, its colours as they are.
    pub alpha: Option<NodeId>,
    pub coverage: MixCoverage,
}

/// An effect mask / adjustment layer, or a constant exposure weight.
#[derive(Clone, Copy, Debug)]
pub enum MixCoverage {
    Alpha(NodeId),
    Weight(f32),
}

impl NodeKind {
    /// Calls `f` for every node this one reads.
    pub fn for_each_input(&self, mut f: impl FnMut(NodeId)) {
        match self {
            NodeKind::Composite(c) => {
                for op in &c.ops {
                    op.for_each_input(&mut f);
                }
            }
            NodeKind::Effect(e) => {
                f(e.input);
                e.before().into_iter().for_each(&mut f);
                for (_, node) in &e.layers {
                    f(*node);
                }
                for (_, node) in &e.masks {
                    f(*node);
                }
            }
            NodeKind::Mix(m) => {
                f(m.base);
                f(m.over);
                m.alpha.into_iter().for_each(&mut f);
                if let MixCoverage::Alpha(id) = m.coverage {
                    f(id);
                }
            }
            NodeKind::DepthBlur(d) => f(d.input),
            NodeKind::Mesh(m) => {
                for e in m.models.iter().filter_map(|m| m.environment.as_ref()) {
                    f(e.input);
                }
                for id in m.planes.iter().filter_map(|p| p.image) {
                    f(id);
                }
            }
            NodeKind::Sky(s) => f(s.environment.input),
            NodeKind::ShadowMap(m) => m.lighting.caster_images().for_each(f),
            NodeKind::Fill(_) | NodeKind::Source(_) | NodeKind::Mask(_) => {}
        }
    }

    /// Short name for logs.
    pub fn name(&self) -> &'static str {
        match self {
            NodeKind::Composite(_) => "composite",
            NodeKind::Fill(_) => "fill",
            NodeKind::Source(_) => "source",
            NodeKind::Effect(_) => "effect",
            NodeKind::Mask(_) => "mask",
            NodeKind::Mix(_) => "mix",
            NodeKind::DepthBlur(_) => "depth of field",
            NodeKind::Mesh(_) => "3d model",
            NodeKind::Sky(_) => "environment background",
            NodeKind::ShadowMap(_) => "shadow map",
        }
    }
}

/// Composites `ops` (bottom layer first) onto transparent black.
#[derive(Debug)]
pub struct CompositeNode {
    /// The comp (or, for a matte composite, the matte layer).
    pub prim: PrimPath,
    /// Comp time.
    pub time: Time,
    /// Layer draws in order (bottom first).
    pub ops: Vec<LayerOp>,
    /// Clamp to `[0, 1]` after each blend (8/16-bpc semantics).
    pub clamp: bool,
}

/// One layer drawn into a composite: transform, opacity, matte and blend fused
/// into a single GPU draw.
#[derive(Clone, Debug)]
pub struct LayerOp {
    /// The layer.
    pub layer: PrimPath,
    /// What is drawn.
    pub input: OpInput,
    /// Input space pixels → composite space pixels (full resolution).
    pub transform: DAffine2,
    /// Opacity `[0, 1]`.
    pub opacity: f32,
    /// Layer blend mode.
    pub blend: BlendMode,
    /// Stable per-layer dissolve seed, mixed with the comp frame for Dancing Dissolve.
    pub dissolve_seed: u32,
    /// Sampling quality of the source layer.
    pub quality: bae_anim::LayerQuality,
    /// Layer > Quality > Sampling > Bicubic (AE's Keys cubic, a = −0.75) when
    /// the layer is magnified at Best quality; `false`: bilinear.
    pub bicubic: bool,
    /// Only draw where the backdrop has alpha.
    pub preserve_transparency: bool,
    /// Track matte image (composite space, same units as the composite).
    pub matte: Option<MatteRef>,
    /// Mask image (input's layer space).
    pub mask: Option<MaskRef>,
    /// At Draft quality the mask's edges have no soft pixels either: none of
    /// its masks is feathered or see-through.
    pub hard_mask: bool,
    /// Destination region in composite texels (clipped to the composite rect).
    pub bounds: IRect,
    /// The layer's content bounds in input-space pixels (anti-aliased edges).
    pub content: Rect,
    /// 3D layers: input space pixels → composite space pixels as a homography
    /// through the camera (`transform` then only approximates it).
    pub projection: Option<Homography>,
    /// Motion blur: input space pixels → composite space pixels at every
    /// sample; the draw averages the layer over them.
    pub motion: Option<Arc<[Homography]>>,
    /// Pieces of 3D layers cut at intersections: half-planes `a·x + b·y + c ≥ 0`
    /// in input space pixels, and how far coverage reaches past each
    /// ([`crate::three_d::Fragment::clips`]).
    pub clips: Vec<[f64; 4]>,
    /// 3D layers lit by the comp's lights (AE-CMP-436).
    pub lighting: Option<Arc<Lighting>>,
    /// 3D planes over 3D models: cut where they pass behind them.
    pub occlusion: Option<Occlusion>,
}

impl LayerOp {
    /// Calls `f` for every node the draw reads.
    pub(crate) fn for_each_input(&self, f: &mut impl FnMut(NodeId)) {
        if let OpInput::Image(id) = self.input {
            f(id);
        }
        if let Some(m) = &self.matte {
            f(m.node);
        }
        if let Some(m) = &self.mask {
            f(m.node);
        }
        if let Some(o) = &self.occlusion {
            f(o.mesh);
        }
        // Lit layers read their shadow map and the pictures of the layers
        // that cast shadows on them.
        if let Some(lighting) = &self.lighting {
            lighting.shadow_map.into_iter().for_each(&mut *f);
            lighting.caster_images().for_each(f);
        }
    }

    fn canvas(layer: PrimPath, input: NodeId, bounds: IRect, scale: f64) -> Self {
        Self {
            layer,
            input: OpInput::Image(input),
            transform: DAffine2::IDENTITY,
            opacity: 1.0,
            blend: BlendMode::Normal,
            dissolve_seed: 0,
            quality: bae_anim::LayerQuality::Best,
            bicubic: false,
            preserve_transparency: false,
            matte: None,
            mask: None,
            hard_mask: false,
            bounds,
            content: Rect::new(
                f64::from(bounds.x0) * scale,
                f64::from(bounds.y0) * scale,
                f64::from(bounds.x1) * scale,
                f64::from(bounds.y1) * scale,
            ),
            projection: None,
            motion: None,
            clips: Vec::new(),
            lighting: None,
            occlusion: None,
        }
    }
}

impl LayerOp {
    /// Hashes everything the draw's pixels are made of, and nothing else;
    /// `key`: the key of a node it reads. `None` when such a key is missing,
    /// or the draw is cut by 3D models or in their shadow.
    pub(crate) fn hash_draw(
        &self,
        key: impl Fn(NodeId) -> Option<u64>,
        h: &mut impl Hasher,
    ) -> Option<()> {
        if self.occlusion.is_some() {
            return None;
        }
        if let Some(lighting) = &self.lighting {
            lighting.hash_into(&key, h)?;
        }
        match &self.input {
            OpInput::Solid { color, rect } => {
                color.map(f32::to_bits).hash(h);
                rect_bits(rect).hash(h);
            }
            OpInput::Image(id) => key(*id)?.hash(h),
        }
        self.transform.to_cols_array().map(f64::to_bits).hash(h);
        self.opacity.to_bits().hash(h);
        self.blend.hash(h);
        self.dissolve_seed.hash(h);
        self.quality.hash(h);
        self.bicubic.hash(h);
        self.preserve_transparency.hash(h);
        if let Some(matte) = &self.matte {
            key(matte.node)?.hash(h);
            matte.mode.hash(h);
        }
        if let Some(mask) = &self.mask {
            key(mask.node)?.hash(h);
            mask.value.map(f32::to_bits).hash(h);
            mask.hides.hash(h);
            self.hard_mask.hash(h);
        }
        self.bounds.hash(h);
        rect_bits(&self.content).hash(h);
        if let Some(p) = &self.projection {
            p.0.to_cols_array().map(f64::to_bits).hash(h);
        }
        if let Some(samples) = &self.motion {
            for s in samples.iter() {
                s.0.to_cols_array().map(f64::to_bits).hash(h);
            }
        }
        for clip in &self.clips {
            clip.map(f64::to_bits).hash(h);
        }
        Some(())
    }
}

/// The pixels of a layer op.
#[derive(Clone, Debug)]
pub enum OpInput {
    /// A solid rectangle drawn analytically (no texture).
    Solid {
        /// Straight RGBA.
        color: [f32; 4],
        /// Rectangle in layer pixels.
        rect: Rect,
    },
    /// The output image of another node.
    Image(NodeId),
}

/// A track matte input.
#[derive(Clone, Copy, Debug)]
pub struct MatteRef {
    /// The matte composite.
    pub node: NodeId,
    /// How the matte is read.
    pub mode: TrackMatteMode,
}

/// A layer's mask input.
#[derive(Clone, Copy, Debug)]
pub struct MaskRef {
    /// The [`MaskNode`].
    pub node: NodeId,
    /// The draw multiplies alpha by `value[0] + value[1] · sample`.
    pub value: [f32; 2],
    /// Where nothing is left of the picture its colours stay, under an alpha of 0
    /// ([`crate::EffectParams::hidden_colors`]).
    pub hides: bool,
}

/// A solid rendered into an image.
#[derive(Debug)]
pub struct FillNode {
    /// Straight RGBA.
    pub color: [f32; 4],
    /// Rectangle in layer pixels.
    pub rect: Rect,
}

/// A layer source invocation.
pub struct SourceNode {
    /// The layer.
    pub layer: PrimPath,
    /// The source.
    pub source: Arc<dyn LayerSource>,
    /// What to produce.
    pub request: SourceRequest,
}

impl std::fmt::Debug for SourceNode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SourceNode")
            .field("layer", &self.layer)
            .field("request", &self.request)
            .finish_non_exhaustive()
    }
}

/// An effect invocation.
pub struct EffectNode {
    /// The layer.
    pub layer: PrimPath,
    /// The implementation.
    pub effect: Arc<dyn Effect>,
    /// Evaluated parameters.
    pub instance: RenderEffect,
    /// Hash of all that shapes its pixels but the images it reads and which part of its
    /// picture they are.
    pub(crate) settings: u64,
    /// Composition scene when requested.
    pub scene: Option<Box<crate::effect::EffectScene>>,
    /// The comp's layers when requested ([`Effect::uses_comp_layers`]).
    pub comp_layers: Option<Arc<[crate::effect::SceneLayer]>>,
    /// The comp's settings, with its layers.
    pub comp_facts: Option<Arc<crate::effect::CompFacts>>,
    /// Frame context for [`EffectParams`] (time, scale, bounds, rate, shutter …).
    pub frame: EffectFrame,
    /// Input node.
    pub input: NodeId,
    /// Layer images the effect reads ([`Effect::layer_dependencies`]).
    pub layers: Vec<(LayerDependency, NodeId)>,
    pub(crate) aligned_layer_roi: bool,
    /// Mask coverage images it reads ([`Effect::mask_dependencies`]).
    pub masks: Vec<(MaskSelect, NodeId)>,
    /// Raw mask paths and historical parameters, for effects that read them.
    pub(crate) samples: Option<Box<EffectSamples>>,
    /// [`EffectParams::pictures`].
    pub(crate) pictures: usize,
    /// It is a part of an effect that draws in parts.
    pub(crate) part: Option<NodePart>,
}

/// Which part of an effect a node draws ([`Effect::layers_at_once`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct NodePart {
    pub index: usize,
    pub last: bool,
    /// The node of the part before.
    pub before: Option<NodeId>,
}

pub(crate) struct EffectSamples {
    pub parameter_samples: Vec<crate::effect::ParameterSample>,
    pub parameter_keys: Arc<[crate::effect::ParameterKeys]>,
    pub document: u64,
    pub tracks: Vec<(u32, Arc<crate::effect::ScalarTrack>)>,
    pub paths: Vec<RenderMask>,
    pub history: Vec<(Time, RenderEffect)>,
    pub history_at: Vec<crate::effect::AtTime>,
    pub moments: Vec<crate::effect::Moment>,
    /// [`EffectParams::masks_move`].
    pub masks_move: bool,
    pub ahead: Vec<Time>,
    /// How many of the node's layers, the last ones, it only starts coming
    /// frames with ([`Effect::starts_ahead`]).
    pub starts: usize,
}

impl EffectNode {
    /// The part before this one.
    pub(crate) fn before(&self) -> Option<NodeId> {
        self.part.and_then(|part| part.before)
    }

    /// The nodes its pixels are made from: [`NodeKind::for_each_input`] without
    /// what it starts coming frames with.
    pub(crate) fn for_each_pixel_input(&self, mut f: impl FnMut(NodeId)) {
        let starts = self.samples.as_ref().map_or(0, |s| s.starts);
        f(self.input);
        self.before().into_iter().for_each(&mut f);
        for (_, node) in &self.layers[..self.layers.len() - starts] {
            f(*node);
        }
        for (_, node) in &self.masks {
            f(*node);
        }
    }
}

/// The frame context of an effect call, stored per effect node (everything in
/// [`EffectParams`] except the instance).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectFrame {
    /// Layer time.
    pub time: Time,
    /// Comp time.
    pub comp_time: Time,
    /// Composition time corresponding to zero on the layer clock.
    pub layer_start_time: Time,
    /// Comp time when the layer first becomes active.
    pub layer_in: Time,
    /// Comp time after the layer's last active frame (its out point).
    pub layer_out: Time,
    /// The layer is an adjustment layer.
    pub layer_adjustment: bool,
    /// See [`crate::EffectParams::layer_draft`].
    pub layer_draft: bool,
    /// See [`crate::EffectParams::layer_pixel_aspect`].
    pub layer_pixel_aspect: f64,
    /// See [`crate::EffectParams::layer_duration`].
    pub layer_duration: Time,
    /// The layer is 3D.
    pub layer_3d: bool,
    /// The effect that gets a solid's one colour all over, the hash of its path: the
    /// first, without masks.
    pub first_of_solid: Option<u64>,
    /// See [`crate::EffectParams::input_opaque`]. (The pixels are the same.)
    pub input_opaque: bool,
    /// See [`crate::EffectParams::input_all`]. (Its bounds are in the key with it.)
    pub input_all: Option<IRect>,
    /// See [`crate::EffectParams::transition`].
    pub transition: Option<crate::effect::TransitionAt>,
    /// See [`crate::EffectParams::hidden_colors`]. (They are in the key of its input.)
    pub hidden_colors: bool,
    /// See [`crate::EffectParams::input_rect`]. (In the key of its input.)
    pub input_rect: Option<IRect>,
    /// What the layer holds.
    pub layer_kind: crate::effect::LayerKind,
    /// The comp's background colour.
    pub comp_background: [f32; 4],
    /// [`EffectParams::asked`].
    pub asked: Option<IRect>,
    /// What that is at another time, where it is not the same.
    pub asked_then: Option<AskedThen>,
    /// Comp-time seconds per layer-time second.
    pub layer_time_scale: f64,
    /// Resolution scale.
    pub scale: f64,
    /// Layer content bounds (layer pixels, full resolution, before effects).
    pub layer_bounds: IRect,
    /// Comp frame rate.
    pub frame_rate: bae_model::FrameRate,
    /// One comp frame (time-stretched layers are not rescaled yet).
    pub time_step: Time,
    /// Linearized blending.
    pub linear: bool,
    /// [`crate::EffectParams::gamma_22`].
    pub gamma_22: bool,
    /// [`crate::EffectParams::ocio`].
    pub ocio: Option<&'static bae_color::OcioProject>,
    /// Preview or final.
    pub purpose: crate::request::RenderPurpose,
    /// 32-bpc float semantics (no clamping between effects).
    pub float: bool,
    /// How the effect before wrote the input.
    pub input: crate::Store,
    /// The result is whole numbers ([`crate::EffectParams::whole`]).
    pub whole: bool,
    /// A 16-bpc integer render.
    pub sixteen_bpc: bool,
    /// Shutter angle and phase (degrees).
    pub shutter: [f64; 2],
    /// The layer is motion blurred: its switch and the comp's are on.
    pub motion_blur: bool,
}

/// `layer`'s pixels to comp pixels: its 3D matrix (a camera's or light's world),
/// or its 2D transform.
fn layer_world(layer: &RenderLayer) -> DMat4 {
    layer.matrix_3d.or(layer.world_3d).unwrap_or_else(|| {
        let m = layer.transform;
        DMat4::from_cols(
            m.matrix2.x_axis.extend(0.).extend(0.),
            m.matrix2.y_axis.extend(0.).extend(0.),
            glam::DVec4::Z,
            m.translation.extend(0.).extend(1.),
        )
    })
}

/// `comp`'s layers as effects that look them up see them, top first.
pub fn scene_layers(
    comp: &RenderComp,
    frames: Option<&dyn CompFrames>,
    detail: LayerDetail,
) -> Vec<crate::effect::SceneLayer> {
    let mut layers: Vec<_> = comp
        .layers
        .iter()
        .map(|l| crate::effect::SceneLayer {
            path: l.path.clone(),
            start_time: l.start_time,
            in_point: l.in_point,
            out_point: l.out_point,
            time_scale: l.time_scale,
            adjustment: l.adjustment,
            three_d: l.matrix_3d.is_some(),
            kind: crate::effect::LayerKind::of(&l.content),
            world: layer_world(l),
            effects: l
                .effects
                .iter()
                .map(|e| (e.path.clone(), e.effect.clone()))
                .collect(),
            properties: Vec::new(),
            ae_id: None,
            blend_mode: l.blend_mode,
            preserve_transparency: l.preserve_transparency,
            track_matte: l
                .track_matte
                .as_ref()
                .map(|m| (comp.layers[m.layer].path.clone(), m.mode)),
            visible: l.visible,
            active: l.active,
            facts: None,
            curves: None,
            comp_sound: None,
            tree: None,
            text_outlines: None,
            nested: None,
            given: None,
        })
        .collect();
    if let Some(frames) = frames {
        if detail == LayerDetail::Effects {
            for (l, layer) in layers.iter_mut().zip(&comp.layers) {
                let given = layer.effects.iter().map(|e| crate::effect::GivenEffect {
                    effect: e.clone(),
                    keys: frames.parameter_keys(&e.path, &[]),
                });
                l.given = (!layer.effects.is_empty()).then(|| given.collect());
            }
        }
        for l in &mut layers {
            l.properties = frames.layer_properties(&l.path, comp.time);
            l.ae_id = frames.ae_id(&l.path);
            if detail >= LayerDetail::Facts {
                l.facts = layer_facts(frames, &l.path);
            }
            if detail >= LayerDetail::Keys {
                l.curves = layer_curves(frames, &l.path);
            }
            if detail >= LayerDetail::Trees {
                l.tree = frames.layer_tree(&l.path, comp.time).map(Arc::new);
            }
        }
    }
    layers
}

/// [`CompFrames::layer_facts`], read once in a state of the document: they do
/// not change from frame to frame.
fn layer_facts(
    frames: &dyn CompFrames,
    layer: &PrimPath,
) -> Option<Arc<crate::effect::LayerFacts>> {
    thread_local! {
        static KEPT: Kept<crate::effect::LayerFacts> = Default::default();
    }
    // (A file that is still looked for is there later, in the same state.)
    let sound = |f: &crate::effect::LayerFacts| f.source.as_ref()?.sound.clone();
    let settled = |f: &crate::effect::LayerFacts| sound(f).is_none_or(|s| s.file.is_some());
    KEPT.with(|kept| once(kept, frames, layer, || frames.layer_facts(layer), settled))
}

/// [`CompFrames::layer_curves`], as [`layer_facts`].
fn layer_curves(
    frames: &dyn CompFrames,
    layer: &PrimPath,
) -> Option<Arc<crate::effect::LayerCurves>> {
    thread_local! {
        static KEPT: Kept<crate::effect::LayerCurves> = Default::default();
    }
    KEPT.with(|kept| once(kept, frames, layer, || frames.layer_curves(layer), |_| true))
}

/// [`CompFrames::comp_sound`], read again when an edit may change it.
pub(crate) fn comp_sound(
    frames: &dyn CompFrames,
    layer: &PrimPath,
) -> Option<Arc<crate::effect::CompSound>> {
    type Known = FxHashMap<PrimPath, Arc<crate::effect::CompSound>>;
    thread_local! {
        static KNOWN: std::cell::RefCell<Known> = Default::default();
    }
    KNOWN.with_borrow_mut(|known| {
        let new = frames.comp_sound(layer, known.get(layer));
        match &new {
            Some(sound) => known.insert(layer.clone(), sound.clone()),
            None => known.remove(layer),
        };
        // (Of projects that are closed.)
        if known.len() > 256 {
            known.clear();
        }
        new
    })
}

/// What was read of layers in a state of the document.
type Kept<T> = std::cell::RefCell<(u64, FxHashMap<PrimPath, Option<Arc<T>>>)>;

/// What `read` says of `layer`, read once in a state of the document unless it is not
/// `settled`.
fn once<T>(
    kept: &Kept<T>,
    frames: &dyn CompFrames,
    layer: &PrimPath,
    read: impl Fn() -> Option<T>,
    settled: impl Fn(&T) -> bool,
) -> Option<Arc<T>> {
    let read = || read().map(Arc::new);
    let document = frames.document();
    if document == 0 {
        return read();
    }
    let mut kept = kept.borrow_mut();
    if kept.0 != document {
        *kept = (document, FxHashMap::default());
    }
    if let Some(kept) = kept.1.get(layer) {
        return kept.clone();
    }
    let new = read();
    if new.as_ref().is_none_or(|n| settled(n)) {
        kept.1.insert(layer.clone(), new.clone());
    }
    new
}

/// The masks of `layer` an effect reads raw ([`Effect::path_dependencies`]).
fn effect_paths(
    effect: &dyn Effect,
    params: &EffectParams<'_>,
    comp: &RenderComp,
    layer: &RenderLayer,
) -> Vec<RenderMask> {
    let mut paths = match effect.path_dependencies(params) {
        Some(MaskSelect::All) => layer.masks.clone(),
        Some(MaskSelect::One(path)) => layer
            .masks
            .iter()
            .filter(|mask| mask.path == path)
            .cloned()
            .collect(),
        None => return Vec::new(),
    };
    place_effect_masks(comp, layer, &mut paths);
    paths
}

fn vector_placement(comp: &RenderComp, layer: &RenderLayer) -> Homography {
    if let Some(world) = layer.matrix_3d {
        let size = DVec2::new(comp.width.into(), comp.height.into());
        Homography(comp.view_camera().plane_homography(&world, size))
    } else {
        Homography::from_affine(&layer.transform)
    }
}

/// Paths exposed to an effect use the same full-resolution coordinates as
/// its points. Project the control points too, then restore relative handles.
pub fn place_effect_masks(comp: &RenderComp, layer: &RenderLayer, masks: &mut [RenderMask]) {
    if masks.is_empty() || !comp_space_effects(layer) {
        return;
    }
    project_masks(&vector_placement(comp, layer), masks.iter_mut());
}

/// Moves `masks` by `map`, a layer's pixels to where it is seen.
pub(crate) fn project_masks<'a>(map: &Homography, masks: impl Iterator<Item = &'a mut RenderMask>) {
    for mask in masks {
        let center = mask.shape.vertices.first().copied().unwrap_or_default();
        let scale = map.axis_scales_at(center.into());
        if scale.is_finite() {
            mask.expansion *= scale.x as f32;
            mask.feather[0] *= scale.x as f32;
            mask.feather[1] *= scale.y as f32;
        }
        for path in std::iter::once(&mut mask.shape).chain(&mut mask.motion) {
            for (i, vertex) in path.vertices.iter_mut().enumerate() {
                let point = DVec2::from(*vertex);
                let Some(placed) = map.map(point) else {
                    continue;
                };
                for handles in [&mut path.in_tangents, &mut path.out_tangents] {
                    if let Some(t) = handles.get_mut(i) {
                        *t = (map.map(point + DVec2::from(*t)).unwrap_or(placed) - placed)
                            .to_array();
                    }
                }
                *vertex = placed.to_array();
            }
        }
    }
}

fn hash_scene_layers(layers: &[crate::effect::SceneLayer], h: &mut FxHasher) {
    for l in layers {
        l.path.hash(h);
        (l.start_time, l.in_point, l.out_point).hash(h);
        l.time_scale.to_bits().hash(h);
        (l.adjustment, l.three_d, l.kind).hash(h);
        l.world.to_cols_array().map(f64::to_bits).hash(h);
        l.effects.hash(h);
        for p in &l.properties {
            (p.attr, p.animated).hash(h);
            crate::input::hash_value(&p.value, h);
            if let Some(e) = &p.expression {
                e.source.hash(h);
                if let Some(v) = &e.value {
                    crate::input::hash_value(v, h);
                }
            }
        }
        l.ae_id.hash(h);
        (l.blend_mode, l.preserve_transparency, l.visible, l.active).hash(h);
        l.track_matte.hash(h);
        if let Some(f) = &l.facts {
            f.hash_into(h);
        }
        l.curves.as_ref().map(|c| c.hash).hash(h);
        l.comp_sound.as_ref().map(|c| c.content).hash(h);
        for g in l.given.iter().flat_map(|g| g.iter()) {
            g.effect.hash_into(h);
            g.keys.iter().for_each(|k| k.hash_into(h));
        }
        if let Some(paths) = &l.text_outlines {
            for p in paths.iter() {
                p.closed.hash(h);
                for v in p
                    .vertices
                    .iter()
                    .chain(&p.in_tangents)
                    .chain(&p.out_tangents)
                {
                    v.map(f64::to_bits).hash(h);
                }
            }
        }
        if let Some(t) = &l.tree {
            t.hash_into(h);
        }
        if let Some(nested) = &l.nested {
            nested.hash_into(h);
            hash_scene_layers(&nested.layers, h);
        }
    }
}

impl EffectFrame {
    /// Hashes everything an effect sees of the frame; the time itself only
    /// when `timed` (the effect varies with time on its own).
    pub(crate) fn hash_into(&self, timed: bool, h: &mut impl Hasher) {
        if timed {
            (self.time, self.comp_time).hash(h);
        }
        (self.layer_start_time, self.layer_in, self.layer_out).hash(h);
        (
            self.layer_adjustment,
            self.layer_draft,
            self.layer_pixel_aspect.to_bits(),
            self.layer_duration,
            self.layer_3d,
            self.layer_kind,
            self.comp_background.map(f32::to_bits),
            self.layer_time_scale.to_bits(),
            self.scale.to_bits(),
            self.layer_bounds,
        )
            .hash(h);
        (
            self.frame_rate,
            self.time_step,
            (self.linear, self.gamma_22, self.ocio),
            self.purpose,
            (self.float, self.input, self.whole),
            self.sixteen_bpc,
            self.shutter.map(f64::to_bits),
            self.motion_blur,
            (self.transition).map(|t| (t.progress.to_bits(), t.step.to_bits(), t.sides)),
        )
            .hash(h);
    }

    /// This frame for each of a layer's `effects`: what reaches the next one
    /// in 8 and 16 bpc ([`Effect::range`]). `software`: the project does
    /// without GPU acceleration. `limited`: whether an effect is mixed with
    /// its input, which After Effects does in whole numbers.
    fn along(
        self,
        effects: &[(Arc<dyn Effect>, RenderEffect)],
        software: bool,
        limited: impl Fn(&PrimPath) -> bool,
    ) -> Vec<Self> {
        // A layer's own picture is of whole numbers in After Effects.
        let mut input = crate::Store::of(self.float, true, self.sixteen_bpc);
        (0..effects.len())
            .map(|i| {
                let range = |i: usize| match effects.get(i) {
                    Some((effect, at)) if !software && !limited(&at.path) => effect.range(),
                    _ => Default::default(),
                };
                let (this, next) = (range(i), range(i + 1));
                let float = self.float || (this.gives && next.takes);
                let whole = !self.float && !(this.gpu && next.gpu);
                let output = crate::Store::of(float, whole, self.sixteen_bpc);
                Self {
                    float,
                    input: std::mem::replace(&mut input, output),
                    whole,
                    ..self
                }
            })
            .collect()
    }

    /// Map a layer sample time to the corresponding composition time.
    pub fn comp_at(&self, local: Time) -> Time {
        self.layer_start_time
            + Time::from_flicks((local.flicks() as f64 * self.layer_time_scale).round() as i64)
    }

    /// The parameters of `instance` in this frame.
    pub fn params<'a>(&self, instance: &'a RenderEffect) -> EffectParams<'a> {
        EffectParams {
            time: self.time,
            comp_time: self.comp_time,
            layer_in: self.layer_in,
            layer_out: self.layer_out,
            layer_adjustment: self.layer_adjustment,
            asked: self.asked,
            layer_draft: self.layer_draft,
            layer_pixel_aspect: self.layer_pixel_aspect,
            layer_duration: self.layer_duration,
            layer_3d: self.layer_3d,
            layer_solid: self.first_of_solid == Some(hash_of(&instance.path)),
            input_opaque: self.input_opaque,
            input_all: self.input_all,
            transition: self.transition,
            hidden_colors: self.hidden_colors,
            input_rect: self.input_rect,
            layer_kind: self.layer_kind,
            comp_background: self.comp_background,
            layer_time_scale: self.layer_time_scale,
            scale: self.scale,
            layer_bounds: self.layer_bounds,
            frame_rate: self.frame_rate,
            time_step: self.time_step,
            linear: self.linear,
            gamma_22: self.gamma_22,
            ocio: self.ocio,
            purpose: self.purpose,
            float: self.float,
            input: self.input,
            whole: self.whole,
            sixteen_bpc: self.sixteen_bpc,
            shutter_angle: self.shutter[0],
            shutter_phase: self.shutter[1],
            motion_blur: self.motion_blur,
            ..EffectParams::new(instance)
        }
    }
}

impl std::fmt::Debug for EffectNode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EffectNode")
            .field("layer", &self.layer)
            .field("effect", &self.instance.effect)
            .field("input", &self.input)
            .finish_non_exhaustive()
    }
}

/// Resolves footage and custom content into layer sources while building.
pub trait SourceResolver {
    /// The source of a footage frame; `Ok(None)` when the file is missing.
    fn footage(
        &mut self,
        footage: &FootageRef,
    ) -> Result<Option<Arc<dyn LayerSource>>, RenderError>;

    /// The source of custom content.
    fn custom(&mut self, content: &CustomContent) -> Result<Arc<dyn LayerSource>, RenderError>;

    /// The filled outlines of custom content (3D extrusion); `None` when its
    /// provider has none.
    fn outlines(&mut self, _content: &CustomContent) -> Option<Arc<crate::source::Outlines>> {
        None
    }

    /// The contours of custom content as bezier paths ([`crate::source::SourceProvider::paths`]).
    fn paths(&mut self, _content: &CustomContent) -> Option<Arc<[bae_model::BezierPath]>> {
        None
    }

    /// Custom content drawn as several 3D planes (Per-character 3D); `None`
    /// when its provider draws it as one.
    fn planes(&mut self, _content: &CustomContent) -> Option<Arc<[crate::source::ContentPlane]>> {
        None
    }

    /// What a layer draws at several times as pictures that only move
    /// ([`crate::source::SourceProvider::moving`]).
    fn moving(&mut self, _contents: &[CustomContent]) -> Option<Vec<crate::MovingContent>> {
        None
    }

    /// Whether the picture of `layer`, made of `content` and seen through `shown`, was the
    /// same in the frame before, and what shows of it moves: drawn whole, it is kept from
    /// then on. A matter of speed alone.
    fn is_still(&mut self, _layer: &PrimPath, _content: u64, _shown: IRect) -> bool {
        false
    }
}

/// A resolver without footage or providers (solids and nested comps only).
#[derive(Debug, Default)]
pub struct NoSources;

impl SourceResolver for NoSources {
    fn footage(&mut self, _: &FootageRef) -> Result<Option<Arc<dyn LayerSource>>, RenderError> {
        Ok(None)
    }

    fn custom(&mut self, content: &CustomContent) -> Result<Arc<dyn LayerSource>, RenderError> {
        Err(RenderError::MissingProvider(content.provider.clone()))
    }
}

/// The comp evaluated at other times, for effects that read other frames
/// ([`LayerDependency::time`]); `crate::eval::EvaluatorFrames` evaluates the stage.
pub trait CompFrames {
    /// The keyframes of an effect's animated controls `ids` (all when
    /// empty), for [`Effect::parameter_keys`].
    fn parameter_keys(
        &self,
        _effect: &PrimPath,
        _ids: &[u32],
    ) -> Vec<crate::effect::ParameterKeys> {
        Vec::new()
    }

    /// The document state the comp is evaluated from (`Stage::revision`;
    /// 0 when not known).
    fn document(&self) -> u64 {
        0
    }

    /// What AE's comp queries say of `comp`, for effects that look at the
    /// comp ([`Effect::uses_comp_layers`]).
    fn comp_facts(&self, _comp: &PrimPath) -> Option<crate::effect::CompFacts> {
        None
    }

    /// The AE id of `layer` (`Layer.id`), when it has one.
    fn ae_id(&self, _layer: &PrimPath) -> Option<u32> {
        None
    }

    /// Layer `layer`'s name, switches and source, for effects that read
    /// the comp's layers ([`Effect::uses_comp_layers`]).
    fn layer_facts(&self, _layer: &PrimPath) -> Option<crate::effect::LayerFacts> {
        None
    }

    /// The keyframes of `layer`'s own properties and its markers, for effects that ask
    /// for them ([`LayerDetail::Keys`]).
    fn layer_curves(&self, _layer: &PrimPath) -> Option<crate::effect::LayerCurves> {
        None
    }

    /// What the comp `layer` shows sounds like ([`Effect::listens`]); `known` when that is
    /// still right.
    fn comp_sound(
        &self,
        _layer: &PrimPath,
        _known: Option<&Arc<crate::effect::CompSound>>,
    ) -> Option<Arc<crate::effect::CompSound>> {
        None
    }

    /// What property `attr` of `layer` is at comp time `time`, after its expression.
    fn expressed(&mut self, _layer: &PrimPath, _attr: &str, _time: Time) -> Option<Value> {
        None
    }

    /// Layer `layer`'s prims and properties at comp time `time`, for
    /// effects that walk them ([`LayerDetail::Trees`]).
    fn layer_tree(&self, _layer: &PrimPath, _time: Time) -> Option<crate::effect::TreeNode> {
        None
    }

    /// The properties of `layer` at comp time `time`, for effects that read
    /// layers' properties ([`Effect::uses_comp_layers`]).
    fn layer_properties(
        &self,
        _layer: &PrimPath,
        _time: Time,
    ) -> Vec<crate::effect::LayerProperty> {
        Vec::new()
    }

    /// Whether a sampled control may vary with time.
    fn animated_controls(&self, _effect: &PrimPath, _ids: &[u32]) -> bool {
        true
    }

    /// Whether anything of a mask may vary with time.
    fn moves(&self, _mask: &PrimPath) -> bool {
        true
    }

    /// Sample only the selected controls at the requested layer times.
    fn parameters_at(
        &mut self,
        _effect: &RenderEffect,
        _ids: &[u32],
        _frame: &EffectFrame,
        _times: &[Time],
    ) -> Vec<crate::effect::ParameterSample> {
        Vec::new()
    }

    /// Random-access integral of an animated scalar control in layer time.
    fn scalar_track(
        &mut self,
        _effect: &PrimPath,
        _id: u32,
        _frame: &EffectFrame,
    ) -> Option<Arc<crate::effect::ScalarTrack>> {
        None
    }

    /// `comp` evaluated at comp time `time` (`None`: not available).
    fn comp_at(&mut self, comp: &PrimPath, time: Time) -> Result<Option<RenderComp>, RenderError>;

    /// [`Self::comp_at`] for an effect of `layer` that reads its own layer: it goes on
    /// before its in point and after its out point, as its source does (AE 26.2.1).
    fn comp_beyond(
        &mut self,
        comp: &PrimPath,
        time: Time,
        layer: &PrimPath,
    ) -> Result<Option<RenderComp>, RenderError> {
        let _ = layer;
        self.comp_at(comp, time)
    }

    /// Times of the rendered comp that come next, in order (export, RAM
    /// preview): effects of its layers may start on them now
    /// ([`EffectParams::ahead`]).
    fn next_times(&self) -> &[Time] {
        &[]
    }

    /// The layers that playback shows within the next second, as `look` finds
    /// them in the rendered comp at other times: their videos go on being
    /// decoded while another layer hides them. `None`: nothing plays.
    fn shown_soon(&mut self, look: &mut dyn FnMut(&RenderComp) -> Layers) -> Option<ShownSoon> {
        let _ = look;
        None
    }

    /// Evaluated parameters of one effect at a comp time.
    fn effect_at(
        &mut self,
        comp: &PrimPath,
        layer: &PrimPath,
        effect: &PrimPath,
        time: Time,
    ) -> Result<Option<RenderEffect>, RenderError> {
        Ok(self.comp_at(comp, time)?.and_then(|comp| {
            comp.layers
                .into_iter()
                .find(|l| l.path == *layer)?
                .effects
                .into_iter()
                .find(|fx| fx.path == *effect)
        }))
    }
}

/// Builds the graph for `comp` under `request`.
pub fn build(
    comp: &RenderComp,
    request: &RenderRequest,
    sources: &mut dyn SourceResolver,
    effects: &EffectLibrary,
) -> Result<RenderGraph, RenderError> {
    build_with(comp, request, sources, effects, None)
}

/// [`build`] with other frames of the comp available to effects.
pub fn build_with(
    comp: &RenderComp,
    request: &RenderRequest,
    sources: &mut dyn SourceResolver,
    effects: &EffectLibrary,
    frames: Option<&mut dyn CompFrames>,
) -> Result<RenderGraph, RenderError> {
    if comp.width == 0 || comp.height == 0 {
        return Err(RenderError::InvalidSize {
            path: comp.path.clone(),
            width: comp.width,
            height: comp.height,
        });
    }
    let scale = f64::from(request.resolution.factor());
    let [w, h] = request.resolution.scaled_size(comp.width, comp.height);
    let domain = IRect::from_size(w, h);
    let rect = match request.roi {
        Some(roi) => units(&roi.to_rect(), scale).intersect(&domain),
        None => domain,
    };
    let mut builder = Builder::new(comp, request, sources, effects, frames);
    builder.ahead = builder
        .frames
        .as_ref()
        .map(|f| (comp.path.clone(), comp.time, f.next_times().to_vec()))
        .filter(|(_, _, next)| !next.is_empty());
    let output = builder.composite(comp, rect, scale, 0, false)?;
    Ok(builder.finish(request, output))
}

/// The largest image of a layer drawn in comp space for `sampleImage`.
const MAX_SAMPLED_SIDE: i32 = 8192;

/// Whether `sampleImage` sees `layer` in the comp's space, transformed, and
/// not in its own (AE 26.2): the layers AE rasterizes after their transform,
/// i.e. text, shapes and, with Collapse Transformations or Continuously
/// Rasterize on, pre-comps and vector footage.
fn sampled_in_comp(layer: &RenderLayer) -> bool {
    match &layer.content {
        LayerContent::Custom(c) => match c.provider.as_str() {
            crate::anim::TEXT_PROVIDER | crate::anim::SHAPE_PROVIDER => true,
            crate::input::VECTOR_FOOTAGE_PROVIDER => layer.continuous,
            _ => false,
        },
        LayerContent::Comp(_) => layer.continuous,
        _ => false,
    }
}

/// `comp` drawing only `path`, as `sampleImage` sees it: hidden or not, without
/// its opacity, blending, matte, styles and motion blur; its `source` alone, or
/// with masks and effects.
fn alone(comp: &RenderComp, path: &PrimPath, source: bool) -> RenderComp {
    let mut out = comp.clone();
    out.motion_blur = None;
    for layer in &mut out.layers {
        layer.visible = layer.path == *path;
        if !layer.visible {
            continue;
        }
        layer.active = true;
        layer.inert = false;
        layer.adjustment = false;
        layer.opacity = 1.0;
        layer.blend_mode = BlendMode::Normal;
        layer.preserve_transparency = false;
        layer.track_matte = None;
        layer.layer_styles = None;
        layer.motion_samples = Arc::new([]);
        layer.content_samples = Arc::new([]);
        if source {
            layer.masks.clear();
            layer.effects.clear();
            layer.effect_masks.clear();
        }
    }
    out
}

/// Whether the picture of `from`, one of `layers`, with its effects takes `to` with its
/// effects: it is that layer, or an effect of it is set to one that does.
fn reads(layers: &[RenderLayer], from: &PrimPath, to: &PrimPath) -> bool {
    let (mut found, mut next) = (vec![from], 0);
    while let Some(&path) = found.get(next) {
        if path == to {
            return true;
        }
        next += 1;
        let Some(layer) = layers.iter().find(|l| l.path == *path) else {
            continue;
        };
        for effect in layer.effects.iter().filter(|e| e.enabled) {
            for (id, value) in &effect.params {
                let menu = layer_stage_id(*id);
                if let Value::PrimRef(read) = value
                    && effect.param(menu).and_then(Value::as_f64) == Some(3.0)
                    && !found.contains(&read)
                {
                    found.push(read);
                }
            }
        }
    }
    false
}

/// `comp` with layer `path` as an effect that is set to it reads it: on, without its
/// effects, and of its `source` without its masks.
fn as_read(comp: &RenderComp, path: &PrimPath, source: bool) -> RenderComp {
    let mut out = comp.clone();
    for layer in out.layers.iter_mut().filter(|l| l.path == *path) {
        layer.active = true;
        layer.visible = true;
        layer.effects.clear();
        layer.effect_masks.clear();
        if source {
            layer.masks.clear();
        }
    }
    out
}

/// A graph whose output is `region` (layer texels at `request`'s resolution) of
/// one layer of `comp` in its layer space, as an effect layer input reads it
/// (`dep`: which layer, at which comp time, how far through masks and effects),
/// drawn into a working texture of its own (readable back). `None` when the
/// layer has no pixels.
pub fn build_layer_image(
    comp: &RenderComp,
    request: &RenderRequest,
    sources: &mut dyn SourceResolver,
    effects: &EffectLibrary,
    frames: Option<&mut dyn CompFrames>,
    dep: &LayerDependency,
    region: IRect,
) -> Result<Option<RenderGraph>, RenderError> {
    let scale = f64::from(request.resolution.factor());
    let mut builder = Builder::new(comp, request, sources, effects, frames);
    let Some((layer, _)) = builder.layer_input(comp, dep, None, None, scale, 0)? else {
        return Ok(None);
    };
    Ok(layer_image(builder, request, dep, layer, Some(region)))
}

/// [`build_layer_image`] as `sampleImage` expressions read a layer: `region`
/// (`None`: all of the layer) is in the layer's space, in the comp's for the
/// layers [`sampled_in_comp`].
pub fn build_sampled_image(
    comp: &RenderComp,
    request: &RenderRequest,
    sources: &mut dyn SourceResolver,
    effects: &EffectLibrary,
    mut frames: Option<&mut dyn CompFrames>,
    dep: &LayerDependency,
    region: Option<IRect>,
) -> Result<Option<RenderGraph>, RenderError> {
    let scale = f64::from(request.resolution.factor());
    let placed = comp
        .layers
        .iter()
        .find(|l| l.path == dep.layer && sampled_in_comp(l));
    let frames_of_own = frames.as_mut().map(|f| &mut **f as &mut dyn CompFrames);
    let mut builder = Builder::new(comp, request, &mut *sources, effects, frames_of_own);
    let Some((layer, _)) = builder.layer_input(comp, dep, None, None, scale, 0)? else {
        return Ok(None);
    };
    if let Some(placed) = placed {
        let mut own = builder.nodes[layer.index()].rect.to_rect();
        // With effects, text and shapes are placed in the comp already, on a
        // canvas of its size: where they are without them, and where their
        // effects draw.
        let mut drawn = None;
        if comp_space_effects(placed)
            && dep.stage != LayerStage::Source
            && !placed.effects.is_empty()
        {
            drawn = Some(own);
            let source = LayerDependency {
                stage: LayerStage::Source,
                ..dep.clone()
            };
            let Some((source, _)) = builder.layer_input(comp, &source, None, None, scale, 0)?
            else {
                return Ok(None);
            };
            own = builder.nodes[source.index()].rect.to_rect();
        }
        drop(builder);
        let mut bounds = if placed.matrix_3d.is_some() {
            // Through the camera: as far around the comp as it is large.
            let (w, h) = (f64::from(comp.width), f64::from(comp.height));
            Rect::new(-w, -h, 2.0 * w, 2.0 * h)
        } else {
            own.transformed_bounds(&placed.transform)
        };
        if let Some(drawn) = drawn {
            // As far beyond the layer as beyond the canvas (a shadow, a blur).
            let canvas = comp.rect();
            bounds = Rect::new(
                (bounds.x0 + (drawn.x0 - canvas.x0).min(0.0)).min(drawn.x0),
                (bounds.y0 + (drawn.y0 - canvas.y0).min(0.0)).min(drawn.y0),
                (bounds.x1 + (drawn.x1 - canvas.x1).max(0.0)).max(drawn.x1),
                (bounds.y1 + (drawn.y1 - canvas.y1).max(0.0)).max(drawn.y1),
            );
        }
        if placed.continuous {
            // A collapsed pre-comp's layers also show outside its frame.
            let frame = comp.rect();
            bounds = Rect::new(
                bounds.x0.min(frame.x0),
                bounds.y0.min(frame.y0),
                bounds.x1.max(frame.x1),
                bounds.y1.max(frame.y1),
            );
        }
        let limit = {
            let (x, y) = (comp.width as i32 / 2, comp.height as i32 / 2);
            let half = MAX_SAMPLED_SIDE / 2;
            IRect {
                x0: x - half,
                y0: y - half,
                x1: x + half,
                y1: y + half,
            }
        };
        let bounds = units(&bounds, 1.0).intersect(&limit);
        let rect = region.map_or(bounds, |r| r.intersect(&bounds));
        if rect.is_empty() {
            return Ok(None);
        }
        let alone = alone(comp, &dep.layer, dep.stage == LayerStage::Source);
        let mut builder = Builder::new(&alone, request, sources, effects, frames);
        builder.gentle = false;
        let output = builder.composite(&alone, rect, 1.0, 0, false)?;
        return Ok(Some(builder.finish(request, output)));
    }
    Ok(layer_image(builder, request, dep, layer, region))
}

/// The graph drawing `region` (`None`: all) of the layer image `layer`.
fn layer_image(
    mut builder: Builder<'_, '_>,
    request: &RenderRequest,
    dep: &LayerDependency,
    layer: NodeId,
    region: Option<IRect>,
) -> Option<RenderGraph> {
    let scale = f64::from(request.resolution.factor());
    let node = &builder.nodes[layer.index()];
    let content = node.rect.to_rect();
    // Outside the layer's pixels samples are transparent (AE): only the part
    // of the region over them is drawn, however large the sampled area.
    let region = region.map_or(node.rect, |r| r.intersect(&node.rect));
    if region.is_empty() {
        return None;
    }
    let mut h = FxHasher::default();
    (
        "layer image",
        node.key,
        region,
        scale.to_bits(),
        builder.clamp,
    )
        .hash(&mut h);
    let output = builder.push(Node {
        kind: NodeKind::Composite(CompositeNode {
            prim: dep.layer.clone(),
            time: dep.time,
            ops: vec![LayerOp {
                layer: dep.layer.clone(),
                input: OpInput::Image(layer),
                transform: DAffine2::IDENTITY,
                opacity: 1.0,
                blend: BlendMode::Normal,
                dissolve_seed: 0,
                quality: bae_anim::LayerQuality::Best,
                bicubic: false,
                preserve_transparency: false,
                matte: None,
                mask: None,
                hard_mask: false,
                bounds: region,
                content: Rect::new(
                    content.x0 * scale,
                    content.y0 * scale,
                    content.x1 * scale,
                    content.y1 * scale,
                ),
                projection: None,
                motion: None,
                clips: Vec::new(),
                lighting: None,
                occlusion: None,
            }],
            clamp: builder.clamp,
        }),
        rect: region,
        pixel_scale: scale,
        key: h.finish(),
        cacheable: false,
    });
    Some(builder.finish(request, output))
}

/// A 3D model layer's model space (centred, a largest side of 1) → comp
/// space: AE draws a model unit as [`crate::model::UNIT_PIXELS`] pixels with
/// the model's origin at the layer's origin, placed by the layer's transform.
fn model_matrix(layer: &RenderLayer, model: &crate::model::Model) -> DMat4 {
    let place = layer.matrix_3d.unwrap_or_else(|| {
        let t = layer.transform;
        DMat4::from_cols(
            glam::DVec4::new(t.matrix2.x_axis.x, t.matrix2.x_axis.y, 0.0, 0.0),
            glam::DVec4::new(t.matrix2.y_axis.x, t.matrix2.y_axis.y, 0.0, 0.0),
            glam::DVec4::new(0.0, 0.0, 1.0, 0.0),
            glam::DVec4::new(t.translation.x, t.translation.y, 0.0, 1.0),
        )
    });
    place * model.layer_matrix()
}

/// Largest depth-of-field blur radius (space pixels): AE's Fast Rectangle
/// grows to 1000 pixels.
const MAX_DOF_RADIUS: f64 = 500.0 * std::f64::consts::SQRT_2;

/// How far past the frame a layer out of focus is drawn for its blur at the
/// frame's edges (space pixels).
const MAX_DOF_MARGIN: f64 = 256.0;

/// The blur's diameter far away ([`DepthBlurNode::coc`]) and the iris drawn,
/// measured in AE 26.2.1 (AE-CMP-421): a thin lens whose focal length is a
/// tenth of the camera's Zoom at Blur Level 100, focused at Focus Distance.
/// Closer than its focal length nothing is in focus.
fn lens(camera: &crate::camera::Camera) -> (f64, bae_anim::Iris) {
    let focal = camera.zoom * camera.blur_level / 1000.0;
    let past = camera.focus_distance - focal;
    let coc = if past > 0.0 {
        camera.aperture * focal / past
    } else {
        // Far past the largest blur, and finite in the shader: times 0 in
        // focus it is 0.
        1e9
    };
    let mut iris = camera.iris;
    if iris.shape >= 3 {
        return (coc, iris);
    }
    // Fast Rectangle: an upright square as wide as a polygon's circle.
    iris.shape = 4;
    iris.rotation = 45.0;
    iris.roundness = 0.0;
    iris.aspect_ratio = 1.0;
    (coc * std::f64::consts::SQRT_2, iris)
}

/// How out of focus a 3D layer is: its plane and the camera's lens
/// ([`DepthBlurNode`]'s fields).
struct Defocus {
    inv_depth: [f64; 3],
    focus: f64,
    coc: f64,
    iris: bae_anim::Iris,
}

impl Defocus {
    /// Of layer `index` of `comp`; `None` when the camera has no depth of
    /// field or the layer is drawn without one.
    fn of(comp: &RenderComp, index: usize) -> Option<Self> {
        let camera = comp.view_camera();
        let layer = &comp.layers[index];
        let matrix = layer.matrix_3d?;
        if matches!(
            layer.content,
            LayerContent::Model(_) | LayerContent::Mesh(_)
        ) || !camera.depth_of_field
            || camera.projection != crate::camera::Projection::Perspective
            || camera.focus_distance <= 0.0
            || camera.aperture <= 0.0
            || camera.blur_level <= 0.0
        {
            return None;
        }
        let (coc, iris) = lens(&camera);
        // The plane's homography has the camera depth as w, so 1 / depth is
        // affine on screen (composite pixels are comp pixels).
        let size = DVec2::new(f64::from(comp.width), f64::from(comp.height));
        let inv = camera.plane_homography(&matrix, size).inverse();
        Some(Self {
            inv_depth: [inv.x_axis.z, inv.y_axis.z, inv.z_axis.z],
            focus: camera.focus_distance,
            coc,
            iris,
        })
    }

    /// The largest blur radius over `area` (space pixels): at a corner.
    fn radius(&self, area: &IRect, scale: f64) -> f64 {
        let [a, b, c] = self.inv_depth;
        let at = |(x, y): (i32, i32)| {
            let inv_z = a * f64::from(x) * scale + b * f64::from(y) * scale + c;
            if inv_z <= 0.0 || 1.0 / inv_z <= crate::camera::NEAR {
                return MAX_DOF_RADIUS;
            }
            let off = (1.0 - self.focus * inv_z).abs();
            if off < 1e-9 {
                0.0
            } else {
                0.5 * self.coc * off
            }
        };
        let (left, right) = ((area.x0, area.y0), (area.x1, area.y1));
        let corners = [left, (right.0, left.1), (left.0, right.1), right];
        let largest = corners.into_iter().map(at).fold(0.0, f64::max);
        largest.min(MAX_DOF_RADIUS)
    }

    /// `canvas` and what lies so near to it that the blur brings it in.
    fn seen(&self, canvas: IRect, scale: f64) -> IRect {
        let radius = self.radius(&canvas, scale);
        if radius < 0.5 * scale {
            return canvas;
        }
        canvas.inflate((radius.min(MAX_DOF_MARGIN) / scale).ceil() as i32 + 1)
    }
}

/// Camera depth over a plane (layer pixels → comp space `matrix`) on
/// screen: `1 / z = a·x + b·y + c` at comp pixel (x, y) through a
/// perspective camera, `z = a·x + b·y + c` through an orthographic one
/// (`true`). `None` when the camera sees the plane edge-on.
pub(crate) fn plane_depth(
    camera: &crate::camera::Camera,
    matrix: &DMat4,
    size: DVec2,
) -> Option<([f64; 3], bool)> {
    let to_camera = camera.view() * *matrix;
    let n = to_camera
        .x_axis
        .truncate()
        .cross(to_camera.y_axis.truncate());
    let d = n.dot(to_camera.w_axis.truncate());
    let (cx, cy) = (size.x / 2.0, size.y / 2.0);
    match camera.projection {
        crate::camera::Projection::Perspective => {
            let f = camera.zoom;
            (d.abs() > 1e-9 && f > 0.0).then(|| {
                (
                    [
                        n.x / (f * d),
                        n.y / (f * d),
                        (n.z - n.x * cx / f - n.y * cy / f) / d,
                    ],
                    false,
                )
            })
        }
        crate::camera::Projection::Orthographic { scale: s } => {
            (n.z.abs() > 1e-9 && s > 0.0).then(|| {
                (
                    [
                        -n.x / (s * n.z),
                        -n.y / (s * n.z),
                        (d + n.x * cx / s + n.y * cy / s) / n.z,
                    ],
                    true,
                )
            })
        }
    }
}

/// Layer pixels to a pixel of the raster AE draws `layer`'s masks on, at most:
/// the layer's own, or the comp's for what is drawn anew at every size
/// ([`Builder::mask`]). (Seen from a camera it may be any size: a guess.)
fn mask_unit(layer: &RenderLayer, scale: f64) -> f64 {
    let anew = matches!(layer.content, LayerContent::Custom(_)) || collapses(layer);
    if !anew {
        return scale;
    }
    let m = layer.transform.matrix2;
    let least = m.x_axis.length().min(m.y_axis.length());
    let flat = layer.matrix_3d.is_none();
    scale
        * if flat {
            (1.0 / least.max(1e-3)).max(1.0)
        } else {
            4.0
        }
}

/// Whether the pre-comp layer `layer` has no frame: a 2D pre-comp with
/// Collapse Transformations on shows its layers wherever they fall in this
/// comp, also outside its size, with or without a track matte (AE).
fn collapses(layer: &RenderLayer) -> bool {
    layer.continuous && layer.matrix_3d.is_none()
}

/// The part of the plane of a layer that [`collapses`] this comp shows
/// (`canvas`, mapped into it at every motion sample), in its own pixels.
/// Collapsed pre-comps inside it get that region in turn.
fn seen(layer: &RenderLayer, canvas: IRect, scale: f64) -> Option<Rect> {
    let drawn = canvas.to_rect().transformed_bounds(&scale_affine(scale));
    std::iter::once(&layer.transform)
        .chain(layer.motion_samples.iter().map(|s| &s.transform))
        .filter(|t| is_invertible(t))
        .fold(None, |r, t| {
            Some(rect_union(r, drawn.transformed_bounds(&t.inverse())))
        })
}

/// What AE 26.2.1 asks a plug-in for on a 3D layer, however it stands: the layer, a
/// tenth of it on each side, and 2400 pixels.
fn asked_for_in_3d(layer: &Rect, scale: f64) -> IRect {
    let (x, y) = (
        0.1 * (layer.x1 - layer.x0) + 2400.0,
        0.1 * (layer.y1 - layer.y0) + 2400.0,
    );
    let [x0, y0, x1, y1] =
        [layer.x0 - x, layer.y0 - y, layer.x1 + x, layer.y1 + y].map(|v| (v / scale) as i32);
    IRect::new(x0, y0, x1, y1)
}

/// How many times the comp's pixels the ink of a shape or text may have for a plug-in to
/// get all of it.
const MOST_INK: f64 = 4.0;

fn larger_than(rect: &IRect, comp: &IRect, times: f64) -> bool {
    let area = |r: &IRect| f64::from(r.width()) * f64::from(r.height());
    area(rect) > times * area(comp)
}

/// What a plug-in will be asked for at another time ([`crate::effect::AtTime::asked`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AskedThen {
    /// What of the comp is drawn.
    canvas: IRect,
    /// How much of the comp around it is asked for, in the layer's pixels
    /// ([`asked_for`]); `None`: the layer's pixels are the comp's.
    beyond: Option<f64>,
    /// Its layer is a matte: of which one, where that is known.
    cut: Option<Option<Cut>>,
}

impl AskedThen {
    fn of(&self, comp: &RenderComp, layer: &RenderLayer, scale: f64) -> Option<IRect> {
        match self.beyond {
            Some(beyond) => asked_for(comp, &layer.transform, self.canvas, scale, beyond),
            None => Some(self.canvas),
        }
    }

    /// For `layer` in `comp` at another time; `None` where nobody knows.
    fn at(self, comp: &RenderComp, layer: &RenderLayer, scale: f64) -> Option<IRect> {
        let canvas = match self.cut {
            Some(cut) => cut?.at(comp, scale)?,
            None => self.canvas,
        };
        AskedThen { canvas, ..self }.of(comp, layer, scale)
    }
}

/// How a layer is drawn ([`Builder::plan_layer`]), to plan it for another time.
#[derive(Clone)]
struct Drawing {
    layer: PrimPath,
    canvas: IRect,
    visiting: Vec<usize>,
    pass: LayerPass,
    /// [`AskedThen::cut`].
    cut: Option<Option<Cut>>,
}

/// A layer with a matte: only as much of that is drawn as the layer covers, which follows
/// its transform.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cut {
    index: usize,
    /// What it draws, in its own pixels.
    content: Rect,
    drawn: IRect,
    /// What of the comp is drawn.
    canvas: IRect,
    motion_blur: bool,
}

impl Cut {
    /// What it covers in `comp` at another time, if only its transform changes.
    fn at(&self, comp: &RenderComp, scale: f64) -> Option<IRect> {
        let layer = comp.layers.get(self.index)?;
        let samples: &[_] = match self.motion_blur {
            true => &layer.motion_samples,
            false => &[],
        };
        let placed = placement(comp, layer, samples, &self.content, scale);
        Some(placed_bounds(&placed, self.drawn, self.canvas, scale)?.0)
    }
}

/// What AE asks for around a comp is at least this wide (64 × 40: 6 and 5 pixels).
const LEAST_BEYOND: f64 = 5.0;

/// What AE 26.2.1 asks a plug-in for: the comp and `beyond` of its size around it, in
/// the pixels of a layer drawn at `transform`; a pixel more unless the layer lies as the
/// comp. The same whatever of it the layer covers. (`canvas`: what of the comp is drawn.)
fn asked_for(
    comp: &RenderComp,
    transform: &DAffine2,
    canvas: IRect,
    scale: f64,
    beyond: f64,
) -> Option<IRect> {
    let to_units = scale_affine(1.0 / scale) * *transform * scale_affine(scale);
    if !is_invertible(&to_units) {
        return None;
    }
    let [w, h] = [comp.width, comp.height].map(|n| f64::from(n) / scale);
    let [x, y] = [w, h].map(|n| (beyond * n).max(LEAST_BEYOND));
    let c = canvas.to_rect();
    let asked = Rect::new(
        c.x0 - x,
        c.y0 - y,
        c.x1.min(w.max(c.x0)) + x,
        c.y1.min(h.max(c.y0)) + y,
    );
    if to_units == DAffine2::IDENTITY {
        // Whole pixels, the fractions left out.
        let [x0, y0, x1, y1] = [asked.x0, asked.y0, asked.x1, asked.y1].map(|v| v as i32);
        return Some(IRect::new(x0, y0, x1, y1));
    }
    Some(
        asked
            .transformed_bounds(&to_units.inverse())
            .round_out()
            .inflate(1),
    )
}

/// `masks` moved to composition pixels by `transform`, for a layer drawn at
/// its transform ([`LayerSource::placed`]); `None` when they cannot be:
/// feathered (a feather turned with the layer has no form here), varying in
/// width or sampled for motion blur, or expanded under a scale that is not
/// the same in every direction.
fn placed_masks(masks: &[RenderMask], transform: &DAffine2) -> Option<Vec<RenderMask>> {
    let m = transform.matrix2;
    let (sx, sy) = (m.x_axis.length(), m.y_axis.length());
    let uniform =
        (sx - sy).abs() <= 1e-9 * sx.max(sy) && m.x_axis.dot(m.y_axis).abs() <= 1e-9 * sx * sy;
    masks
        .iter()
        .map(|mask| {
            let sharp = mask.feather == [0.0, 0.0]
                && mask.shape.feather.is_empty()
                && mask.motion.is_empty()
                && (mask.expansion == 0.0 || uniform);
            sharp.then(|| {
                let point = |p: &[f64; 2]| transform.transform_point2(DVec2::from(*p)).to_array();
                let vector = |v: &[f64; 2]| transform.transform_vector2(DVec2::from(*v)).to_array();
                let mut placed = mask.clone();
                placed.shape.vertices = mask.shape.vertices.iter().map(point).collect();
                placed.shape.in_tangents = mask.shape.in_tangents.iter().map(vector).collect();
                placed.shape.out_tangents = mask.shape.out_tangents.iter().map(vector).collect();
                placed.expansion = (f64::from(mask.expansion) * sx) as f32;
                placed
            })
        })
        .collect()
}

/// Converts a rectangle in space pixels to texel units at `pixel_scale`.
pub fn units(rect: &Rect, pixel_scale: f64) -> IRect {
    Rect::new(
        rect.x0 / pixel_scale,
        rect.y0 / pixel_scale,
        rect.x1 / pixel_scale,
        rect.y1 / pixel_scale,
    )
    .round_out()
}

struct Builder<'a, 'f> {
    sources: &'a mut dyn SourceResolver,
    effects: &'a EffectLibrary,
    /// Linearize Working Space: buffers hold linear light.
    linear: bool,
    /// [`crate::EffectParams::gamma_22`].
    gamma_22: bool,
    /// [`crate::EffectParams::ocio`].
    ocio: Option<&'static bae_color::OcioProject>,
    blend_gamma: Option<f32>,
    purpose: crate::request::RenderPurpose,
    /// [`RenderRequest::whole_layers`].
    whole_layers: bool,
    /// Only a part of the frame is asked for ([`RenderRequest::roi`]).
    tile: bool,
    /// The layers planned now are drawn whole, whatever of them shows.
    entire: bool,
    /// While planning a comp whose image is as large as what its layers say they draw
    /// ([`Self::composite_drawn`]), by which effects on it go.
    measured: bool,
    /// What the layers planned since would cover if they were drawn whole: how large the
    /// picture of them is does not depend on what shows of them.
    reach: IRect,
    /// Nothing that is made of the layers planned now shows more than they differ by
    /// themselves ([`Effect::is_gentle`]): one that is read between its texels may be cut.
    gentle: bool,
    /// Where the pictures of comps have anything at all.
    drawn: FxHashMap<NodeId, IRect>,
    clamp: bool,
    sixteen_bpc: bool,
    /// [`RenderComp::software`].
    software: bool,
    float_output: bool,
    nodes: Vec<Node>,
    dedup: FxHashMap<u64, NodeId>,
    /// Sources' textures that several layers may draw with ([`LayerSource::shared_as`]).
    shared: FxHashMap<u64, NodeId>,
    /// Footage with a layer whose first effect wants the colours under its transparent
    /// pixels: every layer draws with the pictures that have them, or there would be two of
    /// each.
    hiding: FxHashSet<PrimPath>,
    warnings: Vec<String>,
    /// While planning an adjustment layer's coverage: that layer's effects
    /// apply to the backdrop, not to its own pixels.
    skip_effects_of: Option<PrimPath>,
    native_motion_blur: bool,
    /// Other frames of the comp (effects reading other times).
    frames: Option<&'f mut dyn CompFrames>,
    /// Comps at the other times effects read, the last used one last ([`Self::then`]).
    others: Vec<(OtherComp, Option<Arc<RenderComp>>)>,
    /// The rendered comp.
    root: *const RenderComp,
    /// What [`Self::composited`] planned.
    composites: FxHashMap<Composited, (NodeId, Told, Option<Arc<RenderComp>>)>,
    /// Layers whose effects are being planned (cycle detection of layer inputs).
    resolving: Vec<PrimPath>,
    time_dependent: bool,
    traced: bool,
    incomplete: bool,
    /// [`RenderGraph::later`].
    later: bool,
    /// The top-level layer being planned (owner of the nodes pushed now).
    owner: Option<PrimPath>,
    owners: Vec<Option<PrimPath>>,
    /// Effect controls sampled at other times, by instance and times: the
    /// bounds pass and the effect node ask for the same samples.
    sampled: FxHashMap<(PrimPath, Vec<Time>), Vec<crate::effect::ParameterSample>>,
    /// Keyframes of effects that read them, by effect prim.
    keyed: FxHashMap<PrimPath, Arc<[crate::effect::ParameterKeys]>>,
    /// Comp settings for effects that look at the comp, by comp prim.
    comps: FxHashMap<PrimPath, Option<Arc<crate::effect::CompFacts>>>,
    /// Layer tables with properties, by comp prim and time.
    /// Scene tables by comp, time and how much they say.
    tables: FxHashMap<(PrimPath, Time, LayerDetail), Arc<[crate::effect::SceneLayer]>>,
    /// [`hash_scene_layers`] of these, by where they are.
    table_hashes: FxHashMap<*const crate::effect::SceneLayer, u64>,
    /// The same with what comps sound like.
    heard: FxHashMap<(PrimPath, Time, LayerDetail), Arc<[crate::effect::SceneLayer]>>,
    /// Of the rendered comp.
    time: Time,
    /// The rendered comp at its time, and its times rendered next
    /// ([`CompFrames::next_times`]).
    ahead: Option<(PrimPath, Time, Vec<Time>)>,
    /// [`CompFrames::shown_soon`], asked for with the first hidden layer.
    soon: Option<Option<ShownSoon>>,
    /// The layer the matte planned next is for.
    cut: Option<Cut>,
    /// How the layer is drawn whose effects are planned.
    drawing: Option<Drawing>,
    /// Plan up to this effect only: what it gets.
    until: Option<(PrimPath, Option<NodeId>)>,
    /// [`RenderGraph::ready`].
    ready: Vec<NodeId>,
    /// [`RenderGraph::uncut`].
    uncut: FxHashMap<NodeId, IRect>,
    /// Pre-comps with an alpha of 1 all over ([`Self::drawn_opaque`]).
    opaque_comps: FxHashSet<NodeId>,
}

/// A comp, the time, and the layer that goes on outside its in and out points
/// ([`CompFrames::comp_beyond`]).
type OtherComp = (PrimPath, Time, Option<PrimPath>);

/// So many comps at other times are kept while a frame is planned. (An Echo reads the time of
/// each echo once.)
const OTHERS_KEPT: usize = 32;

/// A composite, and all that makes it another one ([`Builder::composited`]).
#[derive(PartialEq, Eq, Hash)]
struct Composited {
    /// Where the comp is: it stays there as long as this.
    comp: *const RenderComp,
    first_layer: usize,
    rect: IRect,
    scale: u64,
    depth: usize,
    cacheable: bool,
    gentle: bool,
    native_motion_blur: bool,
    skip_effects_of: Option<PrimPath>,
    resolving: Vec<PrimPath>,
}

/// What planning notes on the way ([`RenderGraph`]).
#[derive(Clone, Copy, Default)]
struct Told {
    time_dependent: bool,
    traced: bool,
    incomplete: bool,
    later: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum LayerPass {
    Composite,
    BeforeStyles,
    VectorInput,
    /// The layer's own pixels, whole and in its own space: what its shadow
    /// is cut from.
    Shadow,
}

/// What blocks the light of a 3D layer that casts shadows.
struct Caster {
    layer: usize,
    input: OpInput,
    /// In the layer's own pixels.
    rect: Rect,
    opacity: f32,
}

/// `layer` with nothing of what comes after it is drawn. (A matte may be hidden.)
fn plain(layer: &RenderLayer) -> RenderLayer {
    RenderLayer {
        visible: true,
        active: true,
        opacity: 1.0,
        blend_mode: BlendMode::Normal,
        preserve_transparency: false,
        track_matte: None,
        effects: Vec::new(),
        effect_masks: Vec::new(),
        layer_styles: None,
        ..layer.clone()
    }
}

/// `layer` as the one of its planes that `part` is.
fn plane(layer: &RenderLayer, part: &crate::source::ContentPlane) -> RenderLayer {
    let samples = layer.motion_samples.iter();
    RenderLayer {
        content: LayerContent::Custom(part.content.clone()),
        matrix_3d: layer.matrix_3d.map(|m| m * part.matrix),
        motion_samples: samples
            .map(|s| crate::motion::LayerSample {
                transform: s.transform,
                matrix_3d: s.matrix_3d.map(|m| m * part.matrix),
            })
            .collect(),
        ..layer.clone()
    }
}

/// The footage in `comp` and the comps in it whose hidden colours an effect wants: the first
/// of a layer, which gets its pictures as they are.
fn hiding(comp: &RenderComp, effects: &EffectLibrary) -> FxHashSet<PrimPath> {
    fn look(comp: &RenderComp, effects: &EffectLibrary, found: &mut FxHashSet<PrimPath>) {
        for layer in &comp.layers {
            match &layer.content {
                LayerContent::Comp(nested) => look(nested, effects, found),
                LayerContent::Footage(footage) => {
                    let of = |e: &RenderEffect| effects.get(&e.effect);
                    let mut all = layer.effects.iter().filter(|e| e.enabled).filter_map(of);
                    let first = all.find(|effect| effect.renders_pixels());
                    if first.is_some_and(|effect| effect.takes_hidden_colors()) {
                        found.insert(footage.asset.clone());
                    }
                }
                _ => {}
            }
        }
    }
    let mut found = FxHashSet::default();
    look(comp, effects, &mut found);
    found
}

/// `footage`, with its hidden colours where it is one of `hiding`.
fn with_hidden<'a>(
    footage: &'a crate::input::FootageRef,
    hiding: &FxHashSet<PrimPath>,
) -> std::borrow::Cow<'a, crate::input::FootageRef> {
    if !hiding.contains(&footage.asset) {
        return std::borrow::Cow::Borrowed(footage);
    }
    let color = crate::FootageColor {
        hidden: true,
        ..(*footage.color).clone()
    };
    std::borrow::Cow::Owned(crate::input::FootageRef {
        color: Arc::new(color),
        ..footage.clone()
    })
}

/// Whether a layer's effect input includes its placement in the composition.
/// A collapsed pre-comp with effects is already placed (`crate::collapse`).
pub fn comp_space_effects(layer: &RenderLayer) -> bool {
    let vector = matches!(&layer.content, LayerContent::Custom(c)
        if c.provider == crate::input::VECTOR_FOOTAGE_PROVIDER);
    let kind = crate::effect::LayerKind::of(&layer.content);
    bae_model::effect::effects_in_comp_space(kind.as_str(), vector && layer.continuous)
}

/// The content of a layer, planned: its bounds (in layer texel units) and how
/// to produce it.
enum Content {
    Solid {
        color: [f32; 4],
        rect: Rect,
    },
    Fill {
        color: [f32; 4],
        rect: Rect,
    },
    Source(Arc<dyn LayerSource>, Time),
    /// Drawn with its own transform and masks before the first effect.
    VectorSurface,
    /// Frame blending: source frames (start times) and their weights.
    Mix(Arc<dyn LayerSource>, Vec<(Time, f32)>),
    Comp(Arc<RenderComp>),
}

impl<'a, 'f> Builder<'a, 'f> {
    fn new(
        comp: &RenderComp,
        request: &RenderRequest,
        sources: &'a mut dyn SourceResolver,
        effects: &'a EffectLibrary,
        frames: Option<&'f mut dyn CompFrames>,
    ) -> Self {
        Self {
            sources,
            effects,
            linear: comp.working_space.blend_space() == bae_color::BlendSpace::LinearBuffers,
            gamma_22: comp.working_space.effects_at_gamma_22(),
            ocio: comp.working_space.ocio_project(),
            blend_gamma: comp.working_space.blend_gamma().map(|g| g as f32),
            purpose: request.purpose,
            whole_layers: request.whole_layers,
            tile: request.roi.is_some(),
            entire: false,
            measured: false,
            reach: IRect::EMPTY,
            gentle: true,
            drawn: FxHashMap::default(),
            clamp: request.depth.clamps(),
            sixteen_bpc: request.depth == crate::BitDepth::Bpc16,
            software: comp.software,
            float_output: request.depth == crate::BitDepth::Float32
                || request.format == crate::WorkFormat::Rgba32Float,
            nodes: Vec::new(),
            dedup: FxHashMap::default(),
            shared: FxHashMap::default(),
            hiding: hiding(comp, effects),
            warnings: Vec::new(),
            skip_effects_of: None,
            native_motion_blur: true,
            frames,
            others: Vec::new(),
            root: comp,
            composites: FxHashMap::default(),
            resolving: Vec::new(),
            sampled: FxHashMap::default(),
            keyed: FxHashMap::default(),
            comps: FxHashMap::default(),
            tables: FxHashMap::default(),
            table_hashes: FxHashMap::default(),
            heard: FxHashMap::default(),
            time_dependent: false,
            traced: false,
            incomplete: false,
            later: false,
            owner: None,
            owners: Vec::new(),
            time: comp.time,
            ahead: None,
            soon: None,
            cut: None,
            drawing: None,
            until: None,
            ready: Vec::new(),
            uncut: FxHashMap::default(),
            opaque_comps: FxHashSet::default(),
        }
    }

    fn finish(self, request: &RenderRequest, output: NodeId) -> RenderGraph {
        RenderGraph {
            time: self.time,
            depth: request.depth,
            blend_gamma: self.blend_gamma,
            nodes: self.nodes,
            output,
            warnings: self.warnings,
            time_dependent: self.time_dependent,
            traced: self.traced,
            incomplete: self.incomplete,
            later: self.later,
            owners: self.owners,
            ready: self.ready,
            uncut: self.uncut,
        }
    }
}

impl Builder<'_, '_> {
    fn push(&mut self, mut node: Node) -> NodeId {
        if !self.native_motion_blur {
            node.key = hash_of(&("without native motion blur", node.key));
        }
        if let Some(&id) = self.dedup.get(&node.key) {
            return id;
        }
        let id = NodeId(self.nodes.len() as u32);
        self.dedup.insert(node.key, id);
        self.nodes.push(node);
        self.owners.push(self.owner.clone());
        id
    }

    /// Runs `plan` with the top-level layer `index` of `comp` as the owner of
    /// the nodes it pushes (nested layers keep the outer owner).
    fn owned<T>(
        &mut self,
        comp: &RenderComp,
        index: usize,
        depth: usize,
        plan: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let top = depth == 0 && self.owner.is_none();
        if top {
            self.owner = Some(comp.layers[index].path.clone());
        }
        let out = plan(self);
        if top {
            self.owner = None;
        }
        out
    }

    /// `comp` with each plain 3D layer whose content its provider draws as
    /// several planes (Per-character 3D text) replaced by one layer per plane,
    /// in place; layers above `first_layer` stay where they are. `None` when
    /// nothing splits. The planes of layers with effects, a track matte or layer
    /// styles and of mattes are drawn into one picture first
    /// ([`Self::parts_in_the_comp`]), and so are those that change in the shutter's time.
    #[inline(never)]
    fn split_planes(&mut self, comp: &RenderComp, first_layer: usize) -> Option<RenderComp> {
        let mattes: Vec<usize> = comp
            .layers
            .iter()
            .filter_map(|l| l.track_matte.as_ref().map(|m| m.layer))
            .collect();
        let mut planes: Vec<(usize, Arc<[crate::source::ContentPlane]>)> = Vec::new();
        for (index, layer) in comp.layers.iter().enumerate().skip(first_layer) {
            if layer.track_matte.is_some()
                || layer.layer_styles.is_some()
                || layer.effects.iter().any(|e| e.enabled)
                || mattes.contains(&index)
                || self.changes(layer)
            {
                continue;
            }
            if let Some(p) = self.planes(layer) {
                planes.push((index, p));
            }
        }
        if planes.is_empty() {
            return None;
        }
        let mut out = comp.clone();
        let mut layers = Vec::with_capacity(comp.layers.len());
        let mut moved = vec![0; comp.layers.len()];
        let mut split = planes.into_iter().peekable();
        for (index, layer) in comp.layers.iter().enumerate() {
            moved[index] = layers.len();
            let Some((_, parts)) = split.next_if(|(i, _)| *i == index) else {
                layers.push(layer.clone());
                continue;
            };
            layers.extend(parts.iter().map(|part| plane(layer, part)));
        }
        for l in &mut layers {
            if let Some(m) = &mut l.track_matte {
                m.layer = moved[m.layer];
            }
        }
        out.layers = layers;
        Some(out)
    }

    /// The planes the content of `layer` is drawn as: the characters of Per-character 3D text.
    /// Masked and extruded layers stay one flat plane.
    fn planes(&mut self, layer: &RenderLayer) -> Option<Arc<[crate::source::ContentPlane]>> {
        let LayerContent::Custom(content) = &layer.content else {
            return None;
        };
        let masked = |m: &RenderMask| m.mode != crate::blend::MaskMode::None;
        if layer.matrix_3d.is_none()
            || layer.adjustment
            || layer.extrusion > 0.0
            || layer.masks.iter().any(masked)
        {
            return None;
        }
        self.sources.planes(content).filter(|p| !p.is_empty())
    }

    /// Whether what blurred shape or text layer `layer` draws changes while the shutter is
    /// open: it is drawn as it is at each of its times first ([`Self::exposures`]).
    fn changes(&self, layer: &RenderLayer) -> bool {
        self.native_motion_blur
            && !layer.content_samples.is_empty()
            && !layer.adjustment
            && layer.extrusion <= 0.0
    }

    /// `layer` alone as it is at each of the shutter's times, each with its part of the
    /// light ([`Self::changes`]).
    fn exposures(comp: &RenderComp, layer: &RenderLayer) -> Vec<RenderLayer> {
        let (contents, places) = (&layer.content_samples, &layer.motion_samples);
        let n = contents.len().max(places.len());
        let camera = comp.view_camera();
        let one = |k: usize| {
            let place = places.get(k * places.len() / n);
            let mut out = RenderLayer {
                content: contents[k * contents.len() / n].clone(),
                content_samples: Arc::default(),
                motion_samples: Arc::default(),
                transform: place.map_or(layer.transform, |s| s.transform),
                matrix_3d: place.and_then(|s| s.matrix_3d).or(layer.matrix_3d),
                opacity: 1.0 / n as f32,
                blend_mode: BlendMode::AlphaAdd,
                ..plain(layer)
            };
            if out.material.casts_shadows == crate::light::ShadowMode::On {
                out.material.casts_shadows = crate::light::ShadowMode::Off;
            }
            // The camera moves as well: seen by the frame's as by its own.
            let cameras = comp
                .motion_blur
                .as_ref()
                .filter(|mb| !mb.cameras.is_empty());
            if let (Some(m), Some(mb)) = (&mut out.matrix_3d, cameras) {
                let own = comp.sample_camera(k * mb.cameras.len() / n);
                if own != camera {
                    let zoom = own.zoom / camera.zoom.max(1e-6);
                    let scale = DMat4::from_scale(glam::DVec3::new(zoom, zoom, 1.0));
                    *m = camera.world * scale * own.view() * *m;
                }
            }
            out
        };
        (0..n).map(one).collect()
    }

    /// What `layer`, that changes while the shutter is open, is blurred from: its characters
    /// where they only move, each at as many places as a layer that goes as far has and
    /// otherwise as the shutter opens (AE 26.2.1); else [`Self::exposures`], as shapes in AE.
    fn while_open(&mut self, comp: &RenderComp, layer: &RenderLayer) -> Vec<RenderLayer> {
        let characters = self.characters(layer);
        characters.unwrap_or_else(|| Self::exposures(comp, layer))
    }

    /// The characters of 2D text layer `layer` as layers of their own, top first.
    fn characters(&mut self, layer: &RenderLayer) -> Option<Vec<RenderLayer>> {
        let masks = |m: &RenderMask| m.mode != crate::blend::MaskMode::None && m.shape.closed;
        // (Its masks stay where they are.)
        if layer.matrix_3d.is_some() || layer.masks.iter().any(masks) {
            return None;
        }
        let contents = layer.content_samples.iter().map(|c| match c {
            LayerContent::Custom(c) => Some(c.clone()),
            _ => None,
        });
        let parts = self
            .sources
            .moving(&contents.collect::<Option<Vec<_>>>()?)?;
        let one = |part: crate::MovingContent| {
            let (n, own) = (part.places.len(), &layer.motion_samples);
            let place = |(k, place): (usize, &DAffine2)| {
                let layer = own
                    .get(k * own.len() / n)
                    .map_or(layer.transform, |s| s.transform);
                crate::motion::LayerSample {
                    transform: layer * *place,
                    matrix_3d: None,
                }
            };
            let samples: Vec<_> = part.places.iter().enumerate().map(place).collect();
            RenderLayer {
                content: LayerContent::Custom(part.content),
                content_samples: Arc::default(),
                transform: samples[n / 2].transform,
                motion_samples: samples.into(),
                character: true,
                opacity: part.opacity,
                ..plain(layer)
            }
        };
        Some(parts.into_iter().rev().map(one).collect())
    }

    /// The planes of `layer` alone, or what it draws at each of the shutter's times, seen as
    /// in `comp`: what its effects, matte and layer styles get (AE runs them on the
    /// characters where they are in the composition).
    fn parts_in_the_comp(&mut self, comp: &RenderComp, layer: &RenderLayer) -> Option<RenderComp> {
        let parts: Vec<RenderLayer> = if self.changes(layer) {
            self.while_open(comp, layer)
        } else {
            let planes = self.planes(layer)?;
            let plain = plain(layer);
            planes.iter().map(|part| plane(&plain, part)).collect()
        };
        let mut alone = comp.clone();
        // The pictures of environment lights light the planes, too, and are not seen.
        for light in &mut alone.lights {
            if let Some(env) = &mut light.environment {
                env.background = None;
                env.layer = env.layer.saturating_add(parts.len());
            }
        }
        for l in &mut alone.layers {
            (l.visible, l.active) = (false, false);
            if let Some(matte) = &mut l.track_matte {
                matte.layer += parts.len();
            }
        }
        alone.layers.splice(0..0, parts);
        Some(alone)
    }

    fn warn(&mut self, message: String) {
        if !self.warnings.contains(&message) {
            self.warnings.push(message);
        }
    }

    fn composite(
        &mut self,
        comp: &RenderComp,
        rect: IRect,
        scale: f64,
        depth: usize,
        cacheable: bool,
    ) -> Result<NodeId, RenderError> {
        self.composite_from(comp, 0, rect, scale, depth, cacheable, false)
    }

    /// [`Self::composite`] with an image no larger than what the layers draw
    /// within `rect`, and that rectangle.
    fn composite_drawn(
        &mut self,
        comp: &RenderComp,
        rect: IRect,
        scale: f64,
        depth: usize,
    ) -> Result<(NodeId, IRect), RenderError> {
        let node = self.composite_from(comp, 0, rect, scale, depth, true, true)?;
        Ok((node, self.nodes[node.index()].rect))
    }

    #[allow(clippy::too_many_arguments)]
    fn composite_from(
        &mut self,
        comp: &RenderComp,
        first_layer: usize,
        rect: IRect,
        scale: f64,
        depth: usize,
        cacheable: bool,
        drawn_only: bool,
    ) -> Result<NodeId, RenderError> {
        let (entire, reach, measured) = (self.entire, self.reach, self.measured);
        (self.entire, self.reach, self.measured) = (false, IRect::EMPTY, drawn_only);
        let node =
            self.plan_composite(comp, first_layer, rect, scale, depth, cacheable, drawn_only);
        (self.entire, self.reach, self.measured) = (entire, reach, measured);
        node
    }

    /// [`Self::composite_from`] of a comp that others in this frame may want as well, planned
    /// once for all of them: without that a stack of adjustment layers whose effects read
    /// another time plans what is below them twice as often for each layer more. `kept`: the
    /// comp, where nothing else is sure to hold it.
    #[allow(clippy::too_many_arguments)]
    fn composited(
        &mut self,
        comp: &RenderComp,
        kept: Option<&Arc<RenderComp>>,
        first_layer: usize,
        rect: IRect,
        scale: f64,
        depth: usize,
        cacheable: bool,
    ) -> Result<NodeId, RenderError> {
        let stays = |b: &Self| {
            let other = |(_, c): &(OtherComp, Option<Arc<RenderComp>>)| {
                c.as_deref().is_some_and(|c| std::ptr::eq(c, comp))
            };
            kept.is_some_and(|k| std::ptr::eq(&**k, comp))
                || std::ptr::eq(b.root, comp)
                || b.others.iter().any(other)
        };
        // (What is planned up to an effect, or for a matte, ends elsewhere.)
        if !stays(self) || self.until.is_some() || self.cut.is_some() {
            return self.composite_from(comp, first_layer, rect, scale, depth, cacheable, false);
        }
        let of = Composited {
            comp,
            first_layer,
            rect,
            scale: scale.to_bits(),
            depth,
            cacheable,
            gentle: self.gentle,
            native_motion_blur: self.native_motion_blur,
            skip_effects_of: self.skip_effects_of.clone(),
            resolving: self.resolving.clone(),
        };
        let before = self.told();
        let (node, told) = match self.composites.get(&of) {
            Some((node, told, _)) => (*node, *told),
            None => {
                self.tell(Told::default());
                let node =
                    self.composite_from(comp, first_layer, rect, scale, depth, cacheable, false);
                let told = self.told();
                // (Planning it may have let the comp go.)
                if let Ok(node) = node
                    && stays(self)
                {
                    self.composites.insert(of, (node, told, kept.cloned()));
                }
                (node.inspect_err(|_| self.tell(before))?, told)
            }
        };
        self.tell(Told {
            time_dependent: before.time_dependent | told.time_dependent,
            traced: before.traced | told.traced,
            incomplete: before.incomplete | told.incomplete,
            later: before.later | told.later,
        });
        Ok(node)
    }

    fn told(&self) -> Told {
        Told {
            time_dependent: self.time_dependent,
            traced: self.traced,
            incomplete: self.incomplete,
            later: self.later,
        }
    }

    fn tell(&mut self, told: Told) {
        self.time_dependent = told.time_dependent;
        self.traced = told.traced;
        self.incomplete = told.incomplete;
        self.later = told.later;
    }

    /// `plan` with [`Self::gentle`] set to `gentle`, unless it is off.
    fn gently<T>(&mut self, gentle: bool, plan: impl FnOnce(&mut Self) -> T) -> T {
        let before = self.gentle;
        self.gentle &= gentle;
        let planned = plan(self);
        self.gentle = before;
        planned
    }

    #[allow(clippy::too_many_arguments)]
    fn plan_composite(
        &mut self,
        comp: &RenderComp,
        first_layer: usize,
        rect: IRect,
        scale: f64,
        depth: usize,
        cacheable: bool,
        drawn_only: bool,
    ) -> Result<NodeId, RenderError> {
        if depth > MAX_DEPTH {
            return Err(RenderError::Cycle {
                path: comp.path.clone(),
                max: MAX_DEPTH,
            });
        }
        // Per-character 3D text: its characters are planes of the 3D group.
        let split = self.split_planes(comp, first_layer).map(Box::new);
        let comp = split.as_deref().unwrap_or(comp);
        let mut ops = Vec::new();
        let region = self.adjusted_region(comp, first_layer, rect, scale);
        // Under an adjustment layer whose effects tell hairs apart.
        let split_hairs = comp.layers[first_layer..].iter().position(|l| {
            let known =
                |e: &RenderEffect| self.effects.get(&e.effect).is_none_or(|e| e.is_gentle());
            l.adjustment && l.visible && l.active && !l.effects.iter().all(known)
        });
        let split_hairs = split_hairs.map(|i| i + first_layer);
        let gentle = |index: usize| split_hairs.is_none_or(|top| index <= top);
        let cover = self.cover(comp, first_layer, region, scale);
        if cover.all.is_none()
            && let Some(sky) = self.sky_op(comp, region, scale, depth)?
        {
            ops.push(sky);
        }
        if !region.is_empty() {
            // AE draws from the bottom of the stack (highest index) to the top;
            // contiguous 3D layers form groups drawn in depth order.
            for segment in crate::three_d::segments(&comp.layers[first_layer..]) {
                let (drawn, planned) = (ops.len(), self.nodes.len());
                let (group, one);
                let (grouped, indices): (bool, &[usize]) = match segment {
                    Segment::Group(indices) => {
                        group = Vec::from_iter(indices.iter().map(|i| i + first_layer));
                        (true, &group)
                    }
                    Segment::Layer(index) => {
                        one = [index + first_layer];
                        (false, &one)
                    }
                };
                if indices.iter().any(|&index| cover.hidden[index]) {
                    self.keep_ready(comp, indices, region, scale, depth);
                    continue;
                }
                let clear = indices.iter().all(|i| gentle(*i));
                if grouped {
                    self.gently(clear, |b| {
                        b.expose_group(comp, indices, region, scale, depth, &mut ops)
                    })?;
                } else if comp.layers[indices[0]].adjustment {
                    let opaque = self.drawn_opaque(comp, cover.all, &ops, region, scale);
                    ops = self.adjustment(comp, indices[0], region, scale, depth, ops, opaque)?;
                } else {
                    self.gently(clear, |b| {
                        b.plan_flat(comp, indices[0], region, scale, depth, &mut ops)
                    })?;
                }
                // Now that it is known where they draw.
                let hidden =
                    |op: &LayerOp| !op.blend.is_stencil() && cover.hides(indices[0], &op.bounds);
                let new = drawn.min(ops.len());
                if ops[new..].iter().any(hidden) {
                    let shown = ops.split_off(new).into_iter().filter(|op| !hidden(op));
                    ops.extend(shown);
                    self.ready_from(planned);
                }
            }
        }
        let opaque = depth > 0 && self.drawn_opaque(comp, cover.all, &ops, region, scale);
        let from = (first_layer, depth);
        Ok(self.composite_node(comp, from, ops, opaque, rect, scale, cacheable, drawn_only))
    }

    /// The node that draws `ops`, what the layers of `comp` from `first_layer` on are
    /// (`from`: that one, and how deep the comp is nested).
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn composite_node(
        &mut self,
        comp: &RenderComp,
        (first_layer, depth): (usize, usize),
        ops: Vec<LayerOp>,
        opaque: bool,
        mut rect: IRect,
        scale: f64,
        cacheable: bool,
        drawn_only: bool,
    ) -> NodeId {
        // Nothing outside: each op's bounds include its soft edge.
        let drawn = ops.iter().fold(IRect::EMPTY, |r, op| r.union(&op.bounds));
        let drawn = drawn.intersect(&rect);
        if drawn_only {
            rect = drawn.union(&self.reach.intersect(&rect));
        }
        let mut h = FxHasher::default();
        "composite".hash(&mut h);
        first_layer.hash(&mut h);
        if depth == 0 {
            // The frame's own comp is the only root: its key only has to be
            // unique in this graph, so the whole comp is not hashed per frame
            // (1000 layers: ~6 % of render+submit). Nested comps hash their
            // content so identical pre-comp instances share one node.
            comp.path.hash(&mut h);
            comp.time.hash(&mut h);
        } else {
            comp.hash_content(&mut h, Some(self.effects));
        }
        rect.hash(&mut h);
        scale.to_bits().hash(&mut h);
        self.clamp.hash(&mut h);
        let node = self.push(Node {
            kind: NodeKind::Composite(CompositeNode {
                prim: comp.path.clone(),
                time: comp.time,
                ops,
                clamp: self.clamp,
            }),
            rect,
            pixel_scale: scale,
            key: h.finish(),
            cacheable,
        });
        self.drawn.insert(node, drawn);
        if opaque {
            self.opaque_comps.insert(node);
        }
        node
    }

    /// Plans the 2D layer `index` of `comp`, no adjustment layer, over `ops`.
    fn plan_flat(
        &mut self,
        comp: &RenderComp,
        index: usize,
        region: IRect,
        scale: f64,
        depth: usize,
        ops: &mut Vec<LayerOp>,
    ) -> Result<(), RenderError> {
        let layer = &comp.layers[index];
        let mut visiting = vec![index];
        if let Some(styles) = &layer.layer_styles
            && styles.enabled
            && let Some(effect) = self.effects.get(&styles.effect).cloned()
        {
            return self.owned(comp, index, depth, |b| {
                b.styled_layer(
                    comp,
                    index,
                    region,
                    scale,
                    depth,
                    &mut visiting,
                    effect,
                    styles,
                    ops,
                )
            });
        }
        if let Some(op) = self.layer_op(comp, index, region, scale, depth, &mut visiting)? {
            ops.push(op);
        } else if layer.blend_mode.is_stencil() && !matches!(layer.content, LayerContent::None) {
            // A stencil with no coverage clears the accumulated layers.
            ops.clear();
        }
        Ok(())
    }

    /// Plans the 3D group `indices` (bottom first) of `comp` into `ops`: every
    /// layer seen through the camera, drawn back to front in depth order and cut
    /// where layers intersect (AE-CMP-404/405). Coplanar layers keep the stacking
    /// order.
    #[inline(never)]
    fn group_3d(
        &mut self,
        comp: &RenderComp,
        indices: &[usize],
        canvas: IRect,
        scale: f64,
        depth: usize,
        ops: &mut Vec<LayerOp>,
    ) -> Result<(), RenderError> {
        let mut planned: Vec<(usize, LayerOp)> = Vec::with_capacity(indices.len());
        for &index in indices {
            let layer = &comp.layers[index];
            let mut visiting = vec![index];
            let defocus = Defocus::of(comp, index);
            let seen = defocus.as_ref().map_or(canvas, |d| d.seen(canvas, scale));
            // (Out of focus it is drawn on its own first.)
            let before = std::mem::replace(&mut self.entire, defocus.is_some());
            let op = self.layer_op(comp, index, seen, scale, depth, &mut visiting);
            self.entire = before;
            match op? {
                Some(op) => planned.push((index, op)),
                None if layer.blend_mode.is_stencil()
                    && !matches!(layer.content, LayerContent::None) =>
                {
                    ops.clear();
                    planned.clear();
                }
                None => {}
            }
        }
        // Ops drawn by a model pass (models, extruded text and shapes).
        let solids: rustc_hash::FxHashSet<usize> = planned
            .iter()
            .filter(|(_, op)| self.is_mesh_op(op))
            .map(|(index, _)| *index)
            .collect();
        let casters = self.shadow_casters(comp, indices, &planned, scale, depth)?;
        attach_shadows(comp, &mut planned, &casters);
        self.attach_model_shadows(comp, &mut planned, &solids);
        // The planes casting shadows on models (Only casters too).
        let plane_casters: Vec<PlaneCaster> = casters
            .iter()
            .filter_map(|c| {
                Some(PlaneCaster {
                    matrix: comp.layers[c.layer].matrix_3d?,
                    rect: c.rect,
                    image: match c.input {
                        OpInput::Image(id) => Some(id),
                        OpInput::Solid { .. } => None,
                    },
                })
            })
            .collect();
        // Casts Shadows: Only: a caster that is not drawn itself.
        planned.retain(|(index, _)| {
            comp.layers[*index].material.casts_shadows != crate::light::ShadowMode::Only
        });
        for (index, op) in &mut planned {
            self.shadow_map(comp, *index, op, depth);
        }
        // 3D models share a depth-buffered pass. Intersecting planes use
        // its resolved depth to place their front and rear pieces.
        let mut models = self.merge_models(comp, &mut planned, &solids);
        if let Some((op, _)) = &mut models
            && let OpInput::Image(id) = op.input
            && !plane_casters.is_empty()
        {
            // The models read the planes' pixels: their pass moves after
            // them (the emptied node is not run).
            let keys: Vec<u64> = plane_casters
                .iter()
                .map(|p| p.image.map_or(0, |i| self.nodes[i.index()].key))
                .collect();
            let old = &mut self.nodes[id.index()];
            let (rect, pixel_scale, key) = (old.rect, old.pixel_scale, hash_of(&(old.key, keys)));
            if let NodeKind::Mesh(mesh) = &mut old.kind {
                let moved = MeshNode {
                    msaa: mesh.msaa,
                    models: std::mem::take(&mut mesh.models),
                    planes: plane_casters,
                    camera: mesh.camera,
                    comp_size: mesh.comp_size,
                    linear: mesh.linear,
                };
                let node = self.push(Node {
                    kind: NodeKind::Mesh(Box::new(moved)),
                    rect,
                    pixel_scale,
                    key,
                    cacheable: false,
                });
                op.input = OpInput::Image(node);
            }
        }
        let drawn = Self::depth_order_3d(comp, planned);
        // Splitting the plane avoids multiplying model coverage twice when
        // the plane shows through glass or the silhouette covers part of a pixel.
        let Some((models, nearest)) = models else {
            for (index, op) in drawn {
                ops.push(self.depth_of_field(comp, index, op, canvas, scale, depth));
            }
            return Ok(());
        };
        let mut front = Vec::with_capacity(drawn.len());
        for (index, op) in drawn {
            let mut op = self.depth_of_field(comp, index, op, canvas, scale, depth);
            self.occlude(comp, index, &mut op, &models, nearest, scale);
            if let Some(o) = op.occlusion {
                let mut rear = op.clone();
                rear.bounds = op.bounds.intersect(&models.bounds);
                rear.occlusion = Some(Occlusion { behind: true, ..o });
                ops.push(rear);
            }
            front.push(op);
        }
        ops.push(models);
        ops.extend(front);
        Ok(())
    }

    /// The planes of a 3D group that cast shadows, with the pixels that
    /// block the light. A layer drawn whole lends the image it is drawn from;
    /// one the frame cuts off (or leaves out) is drawn once more in full, as
    /// its shadow can fall inside the frame. Models cast through their own
    /// pass ([`Self::attach_model_shadows`]).
    fn shadow_casters(
        &mut self,
        comp: &RenderComp,
        indices: &[usize],
        planned: &[(usize, LayerOp)],
        scale: f64,
        depth: usize,
    ) -> Result<Vec<Caster>, RenderError> {
        let mut out = Vec::new();
        if !comp.lights.iter().any(|l| l.casts_shadows) {
            return Ok(out);
        }
        for &index in indices {
            let layer = &comp.layers[index];
            if layer.material.casts_shadows == crate::light::ShadowMode::Off
                || layer.opacity <= 0.0
                || layer.matrix_3d.is_none()
                || layer.extrusion > 0.0
                || matches!(
                    layer.content,
                    LayerContent::Model(_) | LayerContent::Mesh(_) | LayerContent::None
                )
            {
                continue;
            }
            let drawn = planned
                .iter()
                .find(|(i, _)| *i == index)
                .and_then(|(_, op)| self.shadow_drawing(layer, op))
                .filter(|op| self.draws_whole(op))
                .cloned();
            let op = match drawn {
                Some(op) => op,
                None => {
                    let planned = self.owned(comp, index, depth, |b| {
                        let (canvas, pass) = (EVERYWHERE, LayerPass::Shadow);
                        b.plan_layer(comp, index, canvas, scale, depth, &mut vec![index], pass)
                    })?;
                    match planned {
                        Some(op) => op,
                        None => continue,
                    }
                }
            };
            let input = match op.mask {
                None => op.input,
                Some(mask) => {
                    let at = match op.input {
                        OpInput::Image(id) => id,
                        OpInput::Solid { .. } => mask.node,
                    };
                    let Node {
                        rect, pixel_scale, ..
                    } = self.nodes[at.index()];
                    self.masked(layer, op.input, mask, rect, pixel_scale, op.content)
                }
            };
            out.push(Caster {
                layer: index,
                input,
                rect: op.content,
                opacity: layer.opacity.clamp(0.0, 1.0),
            });
        }
        Ok(out)
    }

    /// The draw a layer's shadow is cut from, still in the layer's own
    /// pixels. A shape or text with effects throws the shadow it has without
    /// them (measured in AE 26.2.1): look below the effects, which run on its
    /// projected picture, for the drawing they start from.
    fn shadow_drawing<'a>(&'a self, layer: &RenderLayer, op: &'a LayerOp) -> Option<&'a LayerOp> {
        if !comp_space_effects(layer) {
            return Some(op);
        }
        let OpInput::Image(mut id) = op.input else {
            return Some(op);
        };
        let mut filtered = false;
        loop {
            id = match &self.nodes[id.index()].kind {
                NodeKind::Effect(e) => e.input,
                NodeKind::Mix(m) => m.base,
                NodeKind::Composite(c) if filtered => return c.ops.first(),
                _ => return (!filtered).then_some(op),
            };
            filtered = true;
        }
    }

    /// Whether the image `op` draws covers all of its content.
    fn draws_whole(&self, op: &LayerOp) -> bool {
        match op.input {
            OpInput::Solid { .. } => op.mask.is_none_or(|m| self.covers(m.node, &op.content)),
            OpInput::Image(id) => self.covers(id, &op.content),
        }
    }

    fn covers(&self, id: NodeId, content: &Rect) -> bool {
        let node = &self.nodes[id.index()];
        let all = units(content, node.pixel_scale);
        node.rect.intersect(&all) == all
    }

    /// 3D models with Casts Shadows on throw shadows on the lit layers of
    /// their 3D group that accept shadows (drawn into the layers' shadow
    /// maps, `exec/mesh.rs`).
    fn attach_model_shadows(
        &self,
        comp: &RenderComp,
        planned: &mut [(usize, LayerOp)],
        solids: &rustc_hash::FxHashSet<usize>,
    ) {
        use crate::light::{ModelCaster, ShadowMode};
        let models: Arc<[ModelCaster]> = planned
            .iter()
            .filter(|(index, _)| {
                solids.contains(index)
                    && comp.layers[*index].material.casts_shadows != ShadowMode::Off
            })
            .filter_map(|(index, op)| match op.input {
                OpInput::Image(id) => match &self.nodes[id.index()].kind {
                    NodeKind::Mesh(m) => {
                        m.models
                            .first()
                            .filter(|m| m.opacity > 0.0)
                            .map(|m| ModelCaster {
                                model: m.model.clone(),
                                matrix: m.matrix,
                                opacity: m.opacity,
                                metal: m.material.metal,
                                shadow_color: comp.layers[*index].material.shadow_color,
                            })
                    }
                    _ => None,
                },
                OpInput::Solid { .. } => None,
            })
            .collect();
        if models.is_empty() {
            return;
        }
        for (index, op) in planned.iter_mut() {
            let layer = &comp.layers[*index];
            let Some(lighting) = &op.lighting else {
                continue;
            };
            if solids.contains(index)
                || layer.material.accepts_shadows == ShadowMode::Off
                || !lighting.lights.iter().any(|l| l.casts_shadows)
            {
                continue;
            }
            op.lighting = Some(Arc::new(crate::light::Lighting {
                models: models.clone(),
                ..(**lighting).clone()
            }));
        }
    }

    /// Whether `op` draws a model pass ([`MeshNode`]).
    fn is_mesh_op(&self, op: &LayerOp) -> bool {
        matches!(op.input, OpInput::Image(id) if matches!(self.nodes[id.index()].kind, NodeKind::Mesh(_)))
    }

    /// Takes the model layers out of `planned` and joins them into one
    /// [`MeshNode`] (one depth buffer). Returns its op and the camera depth
    /// of the models' nearest corner.
    fn merge_models(
        &mut self,
        comp: &RenderComp,
        planned: &mut Vec<(usize, LayerOp)>,
        solids: &rustc_hash::FxHashSet<usize>,
    ) -> Option<(LayerOp, f64)> {
        let is_model = |i: &usize| solids.contains(i);
        let mut found: Vec<LayerOp> = Vec::new();
        planned.retain(|(index, op)| {
            let model = is_model(index);
            if model {
                found.push(op.clone());
            }
            !model
        });
        let mut ids = found.iter().filter_map(|op| match op.input {
            OpInput::Image(id) => Some(id),
            OpInput::Solid { .. } => None,
        });
        let first = ids.next()?;
        let mut op = found[0].clone();
        let mut rect = self.nodes[first.index()].rect;
        let mut keys = vec![self.nodes[first.index()].key];
        let mut more = Vec::new();
        for id in ids {
            let node = &mut self.nodes[id.index()];
            rect = rect.union(&node.rect);
            keys.push(node.key);
            if let NodeKind::Mesh(m) = &mut node.kind {
                more.append(&mut m.models);
            }
        }
        let camera = comp.view_camera();
        let view = camera.view();
        let node = &mut self.nodes[first.index()];
        node.rect = rect;
        node.key = hash_of(&("3d models", keys));
        let NodeKind::Mesh(mesh) = &mut node.kind else {
            return None;
        };
        mesh.models.append(&mut more);
        let nearest = mesh
            .models
            .iter()
            .flat_map(|m| m.model.corners(&m.matrix))
            .map(|c| view.transform_point3(c).z)
            .fold(f64::MAX, f64::min);
        if found.len() > 1 {
            // Joined models draw with Normal (each keeps its opacity).
            op.blend = BlendMode::Normal;
            op.preserve_transparency = false;
        }
        let scale = node.pixel_scale;
        op.bounds = rect;
        op.content = Rect::new(
            f64::from(rect.x0) * scale,
            f64::from(rect.y0) * scale,
            f64::from(rect.x1) * scale,
            f64::from(rect.y1) * scale,
        );
        Some((op, nearest))
    }

    /// Cuts the 3D plane `op` (layer `index`) where it passes behind the
    /// models drawn by `models` ([`Occlusion`]). Planes in front of every
    /// model, or with a track matte, are left alone.
    fn occlude(
        &self,
        comp: &RenderComp,
        index: usize,
        op: &mut LayerOp,
        models: &LayerOp,
        nearest: f64,
        scale: f64,
    ) {
        let overlap = op.bounds.intersect(&models.bounds);
        let (OpInput::Image(mesh), None, false) = (&models.input, &op.matte, overlap.is_empty())
        else {
            return;
        };
        let Some(matrix) = comp.layers[index].matrix_3d else {
            return;
        };
        let camera = comp.view_camera();
        let size = DVec2::new(f64::from(comp.width), f64::from(comp.height));
        let Some((plane, orthographic)) = plane_depth(&camera, &matrix, size) else {
            return;
        };
        let farthest = [
            (overlap.x0, overlap.y0),
            (overlap.x1, overlap.y0),
            (overlap.x0, overlap.y1),
            (overlap.x1, overlap.y1),
        ]
        .into_iter()
        .map(|(x, y)| {
            let v = plane[0] * f64::from(x) * scale + plane[1] * f64::from(y) * scale + plane[2];
            match (orthographic, v > 0.0) {
                (true, _) => v,
                (false, true) => 1.0 / v,
                (false, false) => f64::MAX,
            }
        })
        .fold(f64::MIN, f64::max);
        if farthest < nearest {
            return;
        }
        op.occlusion = Some(Occlusion {
            behind: false,
            mesh: *mesh,
            depth: plane,
            orthographic,
        });
    }

    /// The ops of a 3D group back to front, cut where layers intersect.
    fn depth_order_3d(comp: &RenderComp, planned: Vec<(usize, LayerOp)>) -> Vec<(usize, LayerOp)> {
        if planned.len() <= 1 {
            return planned;
        }
        let camera = comp.view_camera();
        // A vector with effects has already been projected. Sort its original
        // plane in 3D, but cut the filtered image in composition pixels.
        let to_plane = |i: usize| {
            let (index, op) = &planned[i];
            let layer = &comp.layers[*index];
            (op.projection.is_none() && comp_space_effects(layer))
                .then(|| vector_placement(comp, layer))
                .and_then(|map| map.inverse())
        };
        let (plates, bounds): (Vec<Plate>, Vec<IRect>) = (planned.iter().enumerate())
            .map(|(i, (index, op))| {
                let rect = op.content;
                let plate = Plate {
                    matrix: comp.layers[*index].matrix_3d.unwrap_or_default(),
                    rect: to_plane(i).map_or(rect, |map| map.image_bounds(&rect.corners())),
                };
                (plate, op.bounds)
            })
            .unzip();
        let order = draw_order(&plates, &bounds, camera.eye(), camera.direction());
        let clips = |fragment: &crate::three_d::Fragment| {
            let mut clips = fragment.clips.clone();
            if !clips.is_empty()
                && let Some(map) = to_plane(fragment.item)
            {
                for [a, b, c, _] in &mut clips {
                    let line = map.0.transpose() * glam::DVec3::new(*a, *b, *c);
                    let length = line.truncate().length();
                    if length > 0. {
                        [*a, *b, *c] = (line / length).to_array();
                    }
                }
            }
            clips
        };
        let clips: Vec<_> = order.iter().map(clips).collect();
        let mut pieces = vec![0; planned.len()];
        order.iter().for_each(|f| pieces[f.item] += 1);
        let mut planned: Vec<_> = planned.into_iter().map(Some).collect();
        let mut drawn = Vec::with_capacity(order.len());
        for (fragment, clips) in order.iter().zip(clips) {
            let left = &mut pieces[fragment.item];
            *left -= 1;
            let of = &mut planned[fragment.item];
            let whole = if *left == 0 { of.take() } else { of.clone() };
            let (index, op) = whole.expect("as many as there are pieces");
            drawn.push((index, LayerOp { clips, ..op }));
        }
        drawn
    }

    /// Gives a lit layer with shadow casters its receiver-space shadow map
    /// ([`ShadowMapNode`]). Motion-blurred layers (lit per sample) and
    /// textures whose pixels are turned relative to the layer keep testing
    /// the casters per pixel.
    fn shadow_map(&mut self, comp: &RenderComp, index: usize, op: &mut LayerOp, depth: usize) {
        let Some(lighting) = &op.lighting else {
            return;
        };
        if (lighting.casters.is_empty() && lighting.models.is_empty())
            || !lighting.samples.is_empty()
            || lighting.shadow_slots().is_empty()
        {
            return;
        }
        let mut h = FxHasher::default();
        "shadow map".hash(&mut h);
        lighting.hash_shadows(|id| Some(self.nodes[id.index()].key), &mut h);
        for m in lighting.models.iter() {
            m.model.key().hash(&mut h);
            m.matrix.to_cols_array().map(f64::to_bits).hash(&mut h);
            m.shadow_color.map(f32::to_bits).hash(&mut h);
            m.opacity.to_bits().hash(&mut h);
            m.metal.to_bits().hash(&mut h);
        }
        let base = h.finish();
        let slot_keys: Vec<u64> = lighting
            .shadow_slots()
            .into_iter()
            .map(|li| {
                let mut h = FxHasher::default();
                base.hash(&mut h);
                crate::input::hash_light(&lighting.lights[li], &mut h);
                h.finish()
            })
            .collect();
        let key = hash_of(&(base, &slot_keys));
        let (_, [w, ht]) = lighting.shadow_map_size();
        let slots = slot_keys.len() as i32;
        let node = self.owned(comp, index, depth, |b| {
            b.push(Node {
                kind: NodeKind::ShadowMap(ShadowMapNode {
                    layer: op.layer.clone(),
                    lighting: lighting.clone(),
                    screen_texels: u64::from(op.bounds.width()) * u64::from(op.bounds.height()),
                    slot_keys,
                }),
                rect: IRect::new(0, 0, w as i32 * slots, ht as i32),
                pixel_scale: 1.0,
                key,
                cacheable: true,
            })
        });
        op.lighting = Some(Arc::new(crate::light::Lighting {
            shadow_map: Some(node),
            ..(**lighting).clone()
        }));
    }

    /// Depth of field (AE's camera Depth of Field): a 3D layer away from the
    /// focus plane is drawn alone onto transparent black, blurred by the
    /// distance of its plane from the focus plane ([`DepthBlurNode`]), and the
    /// result drawn in its place with its blend mode.
    fn depth_of_field(
        &mut self,
        comp: &RenderComp,
        index: usize,
        op: LayerOp,
        canvas: IRect,
        scale: f64,
        depth: usize,
    ) -> LayerOp {
        let mut op = op;
        let defocus = Defocus::of(comp, index)
            .filter(|_| !op.blend.is_stencil() && !op.preserve_transparency);
        let radius = defocus.as_ref().map(|d| d.radius(&op.bounds, scale));
        // Under half a texel everywhere: sharp.
        let blurred = defocus.zip(radius).filter(|(_, r)| *r >= 0.5 * scale);
        let Some((defocus, max_radius)) = blurred else {
            op.bounds = op.bounds.intersect(&canvas);
            return op;
        };
        let grow = (max_radius / scale).ceil() as i32 + 1;
        let rect = op.bounds.inflate(grow);
        let rect = rect.intersect(&defocus.seen(canvas, scale));
        let bounds = rect.intersect(&canvas);
        if bounds.is_empty() {
            op.bounds = bounds;
            return op;
        }
        let Defocus {
            inv_depth,
            focus,
            coc,
            iris,
        } = defocus;
        let blend = op.blend;
        let dissolve_seed = op.dissolve_seed;
        let layer = op.layer.clone();
        let key = hash_of(&(
            "depth of field",
            &comp.path,
            &layer,
            op.clips
                .iter()
                .map(|c| c.map(f64::to_bits))
                .collect::<Vec<_>>(),
            rect,
            scale.to_bits(),
            self.nodes.len(),
        ));
        let clamp = self.clamp;
        let blurred = self.owned(comp, index, depth, |b| {
            let mut alone = op;
            alone.blend = BlendMode::Normal;
            let input = b.push(Node {
                kind: NodeKind::Composite(CompositeNode {
                    prim: comp.path.clone(),
                    time: comp.time,
                    ops: vec![alone],
                    clamp,
                }),
                rect,
                pixel_scale: scale,
                key,
                cacheable: false,
            });
            b.push(Node {
                kind: NodeKind::DepthBlur(DepthBlurNode {
                    layer: layer.clone(),
                    input,
                    inv_depth,
                    focus,
                    coc,
                    max_radius,
                    iris,
                }),
                rect,
                pixel_scale: scale,
                key: hash_of(&("depth blur", key)),
                cacheable: false,
            })
        });
        LayerOp {
            layer,
            input: OpInput::Image(blurred),
            transform: DAffine2::IDENTITY,
            opacity: 1.0,
            blend,
            dissolve_seed,
            quality: bae_anim::LayerQuality::Best,
            bicubic: false,
            preserve_transparency: false,
            matte: None,
            mask: None,
            hard_mask: false,
            bounds,
            content: Rect::new(
                f64::from(rect.x0) * scale,
                f64::from(rect.y0) * scale,
                f64::from(rect.x1) * scale,
                f64::from(rect.y1) * scale,
            ),
            projection: None,
            motion: None,
            clips: Vec::new(),
            lighting: None,
            occlusion: None,
        }
    }

    /// Plans layer `index` of `comp` drawn into a composite covering `canvas`.
    /// `None` when nothing of it is visible there.
    fn layer_op(
        &mut self,
        comp: &RenderComp,
        index: usize,
        canvas: IRect,
        scale: f64,
        depth: usize,
        visiting: &mut Vec<usize>,
    ) -> Result<Option<LayerOp>, RenderError> {
        self.owned(comp, index, depth, |b| {
            let layer = &comp.layers[index];
            if let Some(styles) = &layer.layer_styles
                && styles.enabled
                && let Some(effect) = b.effects.get(&styles.effect).cloned()
            {
                let mut isolated = Vec::new();
                b.styled_layer(
                    comp,
                    index,
                    canvas,
                    scale,
                    depth,
                    visiting,
                    effect,
                    styles,
                    &mut isolated,
                )?;
                return Ok(isolated.pop());
            }
            b.plan_layer(
                comp,
                index,
                canvas,
                scale,
                depth,
                visiting,
                LayerPass::Composite,
            )
        })
    }

    /// A 3D model layer: its model drawn through the comp's camera
    /// ([`MeshNode`]), the image drawn in the layer's place. The frame is
    /// incomplete while the model loads.
    #[inline(never)]
    fn plan_model(
        &mut self,
        comp: &RenderComp,
        index: usize,
        model: &crate::input::ModelRef,
        canvas: IRect,
        scale: f64,
        depth: usize,
    ) -> Result<Option<LayerOp>, RenderError> {
        let layer = &comp.layers[index];
        if layer.opacity <= 0.0 {
            return Ok(None);
        }
        let Some(file) = &model.file else {
            return Ok(None);
        };
        let mesh = match crate::model::get_file(file, !crate::is_interactive_thread()) {
            crate::model::State::Ready(mesh) => mesh,
            crate::model::State::Loading => {
                self.incomplete = true;
                return Ok(None);
            }
            crate::model::State::Failed(e) => {
                self.warn(format!("{}: {e}", layer.path));
                return Ok(None);
            }
        };
        let matrix = model_matrix(layer, &mesh);
        let pose = mesh.motion.as_ref().zip(model.playing.as_ref());
        let pose = pose.and_then(|(motion, playing)| playing.pose(motion));
        let shown = crate::model::Shown {
            pose: pose.map(Arc::new),
            model: mesh,
        };
        self.plan_mesh(
            comp,
            index,
            shown,
            matrix,
            layer.opacity,
            canvas,
            scale,
            depth,
        )
    }

    /// A 3D solid (a model, or an extruded text or shape layer; `matrix`:
    /// its space → comp space) drawn through the comp's camera
    /// ([`MeshNode`]) in the layer's place.
    #[allow(clippy::too_many_arguments)]
    fn plan_mesh(
        &mut self,
        comp: &RenderComp,
        index: usize,
        mesh: crate::model::Shown,
        matrix: DMat4,
        opacity: f32,
        canvas: IRect,
        scale: f64,
        depth: usize,
    ) -> Result<Option<LayerOp>, RenderError> {
        let layer = &comp.layers[index];
        if opacity <= 0.0 {
            return Ok(None);
        }
        let camera = comp.view_camera();
        // Where the model's box lands on screen (all of the canvas when a
        // corner is behind the camera).
        let size = DVec2::new(f64::from(comp.width), f64::from(comp.height));
        let mut lo = DVec2::splat(f64::MAX);
        let mut hi = DVec2::splat(f64::MIN);
        let mut everywhere = false;
        for c in mesh.corners(&matrix) {
            match camera.project(c, size) {
                Some(p) => {
                    lo = lo.min(p);
                    hi = hi.max(p);
                }
                None => everywhere = true,
            }
        }
        let rect = if everywhere {
            canvas
        } else {
            units(
                &Rect::new(lo.x - 2.0, lo.y - 2.0, hi.x + 2.0, hi.y + 2.0),
                scale,
            )
            .intersect(&canvas)
        };
        if rect.is_empty() {
            return Ok(None);
        }
        let lights: Arc<[_]> = comp
            .lights
            .iter()
            .filter(|l| l.scope_below.is_none_or(|light| index > light))
            .copied()
            .collect();
        let key = hash_of(&(
            "3d model",
            &layer.path,
            mesh.key(),
            matrix.to_cols_array().map(f64::to_bits),
            comp.view_camera().world.to_cols_array().map(f64::to_bits),
            comp.view_camera().zoom.to_bits(),
            lights.len(),
            rect,
            scale.to_bits(),
            self.nodes.len(),
        ));
        let environment = match lights.iter().find(|l| l.environment.is_some()) {
            Some(light) => self.environment_input(comp, light, depth)?,
            None => None,
        };
        let key = hash_of(&(key, environment.map(|e| self.nodes[e.input.index()].key)));
        let linear = self.linear;
        let node = self.push(Node {
            kind: NodeKind::Mesh(Box::new(MeshNode {
                msaa: self.mesh_aa(scale) && !self.float_output,
                models: vec![MeshModel {
                    layer: layer.path.clone(),
                    model: mesh,
                    material: layer.material,
                    matrix,
                    lights,
                    opacity: opacity.clamp(0.0, 1.0),
                    environment,
                    casts_shadows: layer.material.casts_shadows != crate::light::ShadowMode::Off,
                    accepts_shadows: layer.material.accepts_shadows
                        != crate::light::ShadowMode::Off,
                }],
                planes: Vec::new(),
                camera,
                comp_size: [comp.width, comp.height],
                linear,
            })),
            rect,
            pixel_scale: scale,
            key,
            cacheable: false,
        });
        Ok(Some(LayerOp {
            layer: layer.path.clone(),
            input: OpInput::Image(node),
            transform: DAffine2::IDENTITY,
            opacity: 1.0,
            blend: layer.blend_mode,
            dissolve_seed: layer.blend_mode.dissolve_seed(layer.path.as_str(), comp),
            // Best in final renders; previews follow the layer's switch.
            quality: layer.quality,
            bicubic: layer.bicubic,
            preserve_transparency: layer.preserve_transparency,
            matte: None,
            mask: None,
            hard_mask: false,
            bounds: rect,
            content: Rect::new(
                f64::from(rect.x0) * scale,
                f64::from(rect.y0) * scale,
                f64::from(rect.x1) * scale,
                f64::from(rect.y1) * scale,
            ),
            projection: None,
            motion: None,
            clips: Vec::new(),
            lighting: None,
            occlusion: None,
        }))
    }

    /// The picture of environment light `light` (AE's Source) as a node
    /// input: what its source layer shows, without the layer's masks, effects
    /// and opacity (AE 26.2.1). The map is
    /// 512 texels wide for lighting, 2048 when it also shows as the
    /// background (never more than the layer has).
    fn environment_input(
        &mut self,
        comp: &RenderComp,
        light: &crate::light::Light,
        depth: usize,
    ) -> Result<Option<EnvironmentInput>, RenderError> {
        let Some(env) = light.environment else {
            return Ok(None);
        };
        let Some(layer) = comp.layers.get(env.layer) else {
            return Ok(None);
        };
        let source_width = layer
            .content
            .known_size()
            .map_or(comp.width, |s| s[0])
            .max(1);
        let cap = if env.background.is_some() { 2048 } else { 512 };
        let width = source_width.next_power_of_two().clamp(16, cap);
        // About two layer texels per map texel (level 0 takes four taps).
        let scale = (f64::from(source_width) / f64::from(width * 2)).max(1.0);
        // It lights with all it has above white in every colour depth.
        let mut whole = None;
        if let LayerContent::Footage(footage) = &layer.content {
            let mut footage = footage.clone();
            Arc::make_mut(&mut footage.color).whole = true;
            whole = Some(RenderLayer {
                content: LayerContent::Footage(footage),
                ..layer.clone()
            });
        }
        let layer = whole.as_ref().unwrap_or(layer);
        let Some(input) = self.layer_image(comp, layer, LayerStage::Source, scale, depth)? else {
            return Ok(None);
        };
        let k = light.intensity / 100.0;
        Ok(Some(EnvironmentInput {
            input,
            width,
            rotation: crate::exec::env::rotation(&light.world),
            tint: light.color.map(|c| c * k),
        }))
    }

    /// AE's Background Visible: the first environment light that shows its
    /// picture draws it under every layer of the comp.
    #[inline(never)]
    fn sky_op(
        &mut self,
        comp: &RenderComp,
        canvas: IRect,
        scale: f64,
        depth: usize,
    ) -> Result<Option<LayerOp>, RenderError> {
        let Some((light, [opacity, blur])) = comp
            .lights
            .iter()
            .find_map(|l| Some((l, l.environment?.background?)))
        else {
            return Ok(None);
        };
        if opacity <= 0.0 || canvas.is_empty() {
            return Ok(None);
        }
        let Some(environment) = self.environment_input(comp, light, depth)? else {
            return Ok(None);
        };
        let camera = comp.view_camera();
        let key = hash_of(&(
            "sky",
            &comp.path,
            self.nodes[environment.input.index()].key,
            environment.rotation.to_cols_array().map(f64::to_bits),
            camera.world.to_cols_array().map(f64::to_bits),
            camera.zoom.to_bits(),
            [opacity, blur].map(f32::to_bits),
            canvas,
            scale.to_bits(),
        ));
        let linear = self.linear;
        let node = self.push(Node {
            kind: NodeKind::Sky(Box::new(SkyNode {
                comp: comp.path.clone(),
                environment,
                camera,
                comp_size: [comp.width, comp.height],
                opacity,
                blur,
                linear,
            })),
            rect: canvas,
            pixel_scale: scale,
            key,
            cacheable: false,
        });
        Ok(Some(LayerOp {
            layer: comp.path.clone(),
            input: OpInput::Image(node),
            transform: DAffine2::IDENTITY,
            opacity: 1.0,
            blend: BlendMode::Normal,
            dissolve_seed: 0,
            quality: bae_anim::LayerQuality::Best,
            bicubic: false,
            preserve_transparency: false,
            matte: None,
            mask: None,
            hard_mask: false,
            bounds: canvas,
            content: Rect::new(
                f64::from(canvas.x0) * scale,
                f64::from(canvas.y0) * scale,
                f64::from(canvas.x1) * scale,
                f64::from(canvas.y1) * scale,
            ),
            projection: None,
            motion: None,
            clips: Vec::new(),
            lighting: None,
            occlusion: None,
        }))
    }

    /// Make the input of the first effect, including masks, sampled motion
    /// and camera projection. Keep opacity, the matte, blending and styles on
    /// the final draw. An empty draw still supplies a transparent canvas:
    /// another time of the layer (Echo), or a generator, can have pixels.
    fn vector_input(
        &mut self,
        comp: &RenderComp,
        index: usize,
        roi: IRect,
        scale: f64,
        depth: usize,
    ) -> Result<NodeId, RenderError> {
        let layer = &comp.layers[index];
        if let Some(parts) = self.parts_in_the_comp(comp, layer) {
            return self.composite(&parts, roi, scale, depth + 1, true);
        }
        let mut op = self.plan_layer(
            comp,
            index,
            roi,
            scale,
            depth,
            &mut Vec::new(),
            LayerPass::VectorInput,
        )?;
        let mut h = FxHasher::default();
        ("vector effect input", roi, scale.to_bits(), self.clamp).hash(&mut h);
        if let Some(op) = &mut op {
            op.opacity = 1.;
            op.blend = BlendMode::Normal;
            op.dissolve_seed = 0;
            op.preserve_transparency = false;
            // Only the draw: the layer's opacity, its effects and the other
            // layers of the comp can change without a new input.
            let whole = op.hash_draw(|id| Some(self.nodes[id.index()].key), &mut h);
            debug_assert!(whole.is_some(), "drawn before models and shadows");
        }
        Ok(self.push(Node {
            kind: NodeKind::Composite(CompositeNode {
                prim: layer.path.clone(),
                time: comp.time,
                ops: op.into_iter().collect(),
                clamp: self.clamp,
            }),
            rect: roi,
            pixel_scale: scale,
            key: h.finish(),
            // The layer cache reuses the placed composite and skips all
            // its inputs when the final effect or the whole frame hits.
            cacheable: true,
        }))
    }

    /// Where `layer`, a shape or text with effects, can have pixels on the
    /// composition-sized surface they run on. `told`: an effect is told so and has no
    /// room around them, as in AE.
    fn surface_ink(
        &mut self,
        comp: &RenderComp,
        layer: &RenderLayer,
        motion_samples: &[crate::LayerSample],
        scale: f64,
        told: bool,
        masked: bool,
    ) -> Result<IRect, RenderError> {
        let surface = units(&comp.rect(), scale);
        // An extruded one is drawn as a solid.
        if layer.extrusion > 0.0 {
            return Ok(surface);
        }
        // The characters of Per-character 3D text can be anywhere, also around the comp: a
        // blur brings those in.
        if self.planes(layer).is_some() {
            let around = surface.width().max(surface.height()) as i32 / 4;
            return Ok(if told {
                surface
            } else {
                surface.inflate(around)
            });
        }
        if self.changes(layer) {
            let mut ink = IRect::EMPTY;
            for part in self.while_open(comp, layer) {
                let samples = part.motion_samples.clone();
                let one = self.surface_ink(comp, &part, &samples, scale, told, masked)?;
                ink = match (ink.is_empty(), one.is_empty()) {
                    (true, _) => one,
                    (_, true) => ink,
                    _ => ink.union(&one),
                };
            }
            return Ok(ink);
        }
        let Some(Content::Source(source, _)) = self.plan_content(layer, false)? else {
            return Ok(surface);
        };
        if told && layer.matrix_3d.is_some() {
            // (AE 26.2.1 gives all the comp shows of a 3D one.)
            return Ok(surface);
        }
        let rect = source.bounds().to_rect();
        let support = MaskStack::new(&layer.masks)
            .filter(|_| masked)
            .and_then(|masks| masks.support(mask_unit(layer, scale)));
        let visible = match support {
            Some(support) => crate::mask::intersect(&rect, &support),
            None => rect,
        };
        if visible.is_empty() {
            return Ok(IRect::EMPTY);
        }
        if told {
            let ink_at = |at: &DAffine2| {
                let ink = source.effect_box(at.to_cols_array());
                support.map_or(ink, |support| {
                    crate::mask::intersect(&ink, &support.transformed_bounds(at))
                })
            };
            let ink = match motion_samples {
                [] => ink_at(&layer.transform),
                // A pixel around where it moves in the shutter's time.
                [first, rest @ ..] => (rest.iter())
                    .fold(ink_at(&first.transform), |ink, sample| {
                        rect_union(Some(ink), ink_at(&sample.transform))
                    })
                    .round_out()
                    .inflate(scale.ceil() as i32)
                    .to_rect(),
            };
            // What reaches out of the comp too.
            let ink = units(&ink, scale);
            return Ok(if larger_than(&ink, &surface, MOST_INK) {
                ink.intersect(&surface)
            } else {
                ink
            });
        }
        let placement = placement(comp, layer, motion_samples, &rect, scale);
        Ok(
            placed_bounds(&placement, units(&visible, scale), surface, scale)
                .map_or(IRect::EMPTY, |(bounds, ..)| bounds),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn plan_layer(
        &mut self,
        comp: &RenderComp,
        index: usize,
        canvas: IRect,
        scale: f64,
        depth: usize,
        visiting: &mut Vec<usize>,
        pass: LayerPass,
    ) -> Result<Option<LayerOp>, RenderError> {
        let layer = &comp.layers[index];
        let cut = self.cut.take();
        // (Planned for a matte, the layers it is for come first.)
        let is_matte = visiting.first().is_some_and(|first| *first != index);
        let cut = is_matte.then_some(cut);
        if let LayerContent::Model(model) = &layer.content {
            return self.plan_model(comp, index, model, canvas, scale, depth);
        }
        // AE 26's parametric 3D shapes: a generated solid in the layer's space.
        if let (LayerContent::Mesh(shape), Some(matrix)) = (&layer.content, layer.matrix_3d) {
            if layer.opacity <= 0.0 {
                return Ok(None);
            }
            return match crate::model::shapes::cached(shape) {
                Some(mesh) => self.plan_mesh(
                    comp,
                    index,
                    mesh.into(),
                    matrix,
                    layer.opacity,
                    canvas,
                    scale,
                    depth,
                ),
                None => Ok(None),
            };
        }
        if pass != LayerPass::VectorInput && layer.opacity <= 0. {
            return Ok(None);
        }
        let vector = comp_space_effects(layer);
        let effects = if pass == LayerPass::VectorInput
            || (pass == LayerPass::Shadow && vector)
            || layer.effects.is_empty()
        {
            Vec::new()
        } else {
            self.plan_effects(layer)
        };
        // Advanced 3D: an extruded text or shape layer is a solid.
        if layer.extrusion > 0.0
            && (!vector || effects.is_empty())
            && let (LayerContent::Custom(content), Some(matrix)) = (&layer.content, layer.matrix_3d)
        {
            let depth_px = layer.extrusion;
            let bevel = layer.bevel;
            let key = hash_of(&(
                content.hash,
                &content.provider,
                depth_px.to_bits(),
                bevel.map(|b| (b.style, b.inward, b.depth.to_bits(), b.hole_scale.to_bits())),
            ));
            let outlines = self.sources.outlines(content);
            if let Some(mesh) = outlines.and_then(|o| {
                crate::model::extrude::cached(key, || {
                    crate::model::extrude::extrude(&o, depth_px, bevel)
                })
            }) {
                // The mesh pass bakes opacity into its texture. An effect
                // input gets a fully opaque draw, like a flat vector.
                let opacity = if pass == LayerPass::VectorInput {
                    1.
                } else {
                    layer.opacity
                };
                return self.plan_mesh(
                    comp,
                    index,
                    mesh.into(),
                    matrix,
                    opacity,
                    canvas,
                    scale,
                    depth,
                );
            }
        }
        let motion_samples = if self.native_motion_blur {
            &layer.motion_samples[..]
        } else {
            &[]
        };
        let flat = layer.matrix_3d.is_none() && motion_samples.is_empty();
        // All shape and text effects run in the composition grid. A stack of
        // local filters can omit the transparent margins and sample the vector
        // atlas directly. Other stacks need the canvas, like a same-size precomp.
        let footage = layer.continuous
            && matches!(&layer.content, LayerContent::Custom(c)
            if c.provider == crate::input::VECTOR_FOOTAGE_PROVIDER);
        let compact = (vector || footage)
            && flat
            && layer.extrusion <= 0.
            && effects.iter().all(|(fx, instance)| {
                fx.filters_transformed_vectors(instance) && (!vector || !fx.uses_comp_layers())
            });
        // (Without effects its planes were layers of their own, but for a matte or styles.)
        // What moves in it while the shutter is open is blurred the same way.
        let composed = pass == LayerPass::Composite
            && vector
            && (self.planes(layer).is_some() || self.changes(layer));
        let surface = vector && (composed || !effects.is_empty()) && !compact;
        if !surface && flat && !is_invertible(&layer.transform) {
            return Ok(None);
        }
        let Some(content) = self.plan_content(layer, surface)? else {
            return Ok(None);
        };
        // A collapsed pre-comp has no frame of its own: planned first, its
        // image then covers what its layers draw, not all this comp shows of
        // its surroundings (at 40 % of a turned 4K comp 700 MB).
        let mut collapsed = None;
        let source_rect = match &content {
            Content::VectorSurface => comp.rect(),
            Content::Source(src, _) if compact && !effects.is_empty() => {
                src.effect_box(DAffine2::IDENTITY.to_cols_array())
            }
            Content::Solid { rect, .. } | Content::Fill { rect, .. } => *rect,
            Content::Source(src, _) | Content::Mix(src, _) => src.bounds().to_rect(),
            Content::Comp(c) if collapses(layer) => {
                let seen = seen(layer, canvas, scale).unwrap_or(c.rect());
                let region = if effects.is_empty() {
                    // And what filtering reads next to it.
                    units(&seen, scale).inflate(2)
                } else {
                    units(&rect_union(Some(c.rect()), seen), scale)
                };
                let gentle = effects.iter().all(|(e, _)| e.is_gentle());
                let (node, drawn) =
                    self.gently(gentle, |b| b.composite_drawn(c, region, scale, depth + 1))?;
                let drawn = drawn.to_rect().transformed_bounds(&scale_affine(scale));
                if effects.is_empty() {
                    if layer.masks.is_empty() {
                        collapsed = Some(node);
                    }
                    drawn
                } else {
                    // Effects see its own size too, drawn or not.
                    rect_union(Some(c.rect()), drawn)
                }
            }
            Content::Comp(c) => c.rect(),
        };
        // That box where the layer is placed (not simply the box, turned).
        let placed_box = match &content {
            Content::Source(src, _) if compact && !effects.is_empty() => {
                Some(src.effect_box(layer.transform.to_cols_array()))
            }
            _ => None,
        };
        // A pre-comp's effects see its own size as the layer's, collapsed or not.
        let own_frame = match &content {
            Content::Comp(c) => Some(c.rect()),
            _ => None,
        };
        let placed_masks = compact
            .then(|| placed_masks(&layer.masks, &layer.transform))
            .flatten();
        let placed_source = if compact
            && placed_masks.is_some()
            && layer.quality == bae_anim::LayerQuality::Best
            && let Content::Source(source, _) = &content
        {
            let placed =
                placed_box.unwrap_or_else(|| source_rect.transformed_bounds(&layer.transform));
            let bounds = units(&placed, scale)
                .to_rect()
                .transformed_bounds(&scale_affine(scale))
                .round_out();
            source.placed(layer.transform.to_cols_array(), bounds)
        } else {
            None
        };
        let vector_transform = (placed_source.is_some()
            || (compact && !effects.is_empty() && layer.transform != DAffine2::IDENTITY))
            .then_some(layer.transform);
        let content_rect = if let Some(source) = &placed_source {
            source.bounds().to_rect()
        } else {
            vector_transform.map_or(source_rect, |t| {
                placed_box.unwrap_or_else(|| source_rect.transformed_bounds(&t))
            })
        };
        let placement = if surface || vector_transform.is_some() {
            Placement::Affine(DAffine2::IDENTITY)
        } else if pass == LayerPass::Shadow {
            // In the layer's space, as large as it stands in the scene.
            let m = layer.matrix_3d.unwrap_or_default();
            let size = m.x_axis.length().max(m.y_axis.length());
            let Rect { x0, y0, x1, y1 } = content_rect;
            let area = (x1 - x0) * (y1 - y0);
            let most = scale * (SHADOW_TEXELS / area.max(1.0)).sqrt();
            Placement::Affine(scale_affine(size.min(most)))
        } else {
            placement(comp, layer, motion_samples, &content_rect, scale)
        };
        if let Placement::General {
            frame,
            motion: None,
            ..
        } = &placement
            && !frame.is_invertible()
        {
            // Seen exactly edge-on.
            return Ok(None);
        }
        let beyond = (effects.iter().map(|(e, _)| e.beyond_seen())).fold(0.0, f64::max);
        let on_the_comp = surface || vector || compact;
        let asks = beyond > 0.0 && pass == LayerPass::Composite;
        let asked_then = (asks && (on_the_comp || layer.matrix_3d.is_none())).then(|| {
            let beyond = (!on_the_comp).then_some(beyond);
            AskedThen {
                canvas,
                beyond,
                cut,
            }
        });
        let asked = match asked_then {
            Some(asked) => asked.of(comp, layer, scale),
            None => asks.then(|| asked_for_in_3d(&content_rect, scale)),
        };
        // Effects: bounds forward in the filter input grid.
        let frame = EffectFrame {
            time: layer.time,
            comp_time: comp.time,
            layer_start_time: layer.start_time,
            layer_time_scale: layer.time_scale,
            layer_in: layer.in_point,
            layer_out: layer.out_point,
            layer_adjustment: layer.adjustment,
            asked,
            asked_then,
            layer_draft: layer.draft(),
            layer_pixel_aspect: layer.pixel_aspect,
            layer_duration: layer.duration,
            layer_3d: layer.matrix_3d.is_some(),
            first_of_solid: effects
                .first()
                .filter(|_| {
                    matches!(layer.content, LayerContent::Solid { .. })
                        && layer.masks.is_empty()
                        && !layer.adjustment
                })
                .map(|(_, first)| hash_of(&first.path)),
            input_opaque: false,
            input_all: None,
            transition: layer.transition.as_ref().map(|t| t.at),
            hidden_colors: false,
            input_rect: None,
            layer_kind: crate::effect::LayerKind::of(&layer.content),
            comp_background: comp.background,
            scale: 1.0 / scale,
            // The implicit Transform anchor/position is the composition centre
            // on continuous vectors, even when only a small ink ROI is needed.
            layer_bounds: if vector || compact {
                comp.rect()
            } else {
                own_frame.unwrap_or(source_rect)
            }
            .round_out(),
            frame_rate: comp.frame_rate,
            time_step: comp.frame_rate.frame_duration(),
            linear: self.linear,
            gamma_22: self.gamma_22,
            ocio: self.ocio,
            purpose: self.purpose,
            float: !self.clamp,
            input: crate::Store::Cut,
            whole: false,
            sixteen_bpc: self.sixteen_bpc,
            shutter: comp.shutter,
            motion_blur: !layer.motion_samples.is_empty(),
        };
        if source_rect.is_empty() {
            return Ok(None);
        }
        let masks = if surface {
            None
        } else {
            MaskStack::new(&layer.masks)
        };
        let support = (masks.as_ref()).and_then(|m| m.support(mask_unit(layer, scale)));
        // Masks only remove pixels: where they can leave any.
        let left = match support {
            Some(support) => crate::mask::intersect(&source_rect, &support),
            None => source_rect,
        };
        if left.is_empty() {
            return Ok(None);
        }
        let mut kept = KeptColors::new(&effects, &frame);
        let bounds_of = |rect: Rect, whole: bool| match (vector_transform, placed_box) {
            (Some(_), Some(placed)) if whole => placed,
            (Some(t), placed) => {
                let rect = rect.transformed_bounds(&t);
                placed.map_or(rect, |p| crate::mask::intersect(&rect, &p))
            }
            (None, _) => rect,
        };
        // Whether an effect draws outside what the masks leave, on all of the layer.
        let outside = |(effect, instance): &(Arc<dyn Effect>, RenderEffect)| {
            effect.repeats_edges(instance) || effect.draws_beyond_masks()
        };
        // What each effect gets and gives. That is where a shape or text on a surface has
        // pixels, or where masks can leave any, up to the first effect that has to see all
        // of the layer (`uncropped`: the bounds without that).
        let repeats = effects.iter().any(|(e, i)| e.repeats_edges(i));
        let whole = kept.last.is_some();
        let mut uncropped = units(&bounds_of(source_rect, repeats || whole), scale);
        // (All get that where one brings back what the masks removed, or where one that
        // stays within them, but does not say that it draws the same from a part, comes
        // before one that does not.)
        let part = units(&left, scale);
        // (But for one that draws only where masks leave something.)
        let within_ink = |(e, i): &(Arc<dyn Effect>, RenderEffect)| {
            e.draws_within(&frame.params(i), part).is_some()
        };
        let reveals = |(e, i): &(Arc<dyn Effect>, RenderEffect)| {
            e.transparency(&frame.params(i)).reveals.is_some()
        };
        let around = kept.last.filter(|&last| {
            let mut all = effects[..=last].iter().filter(|e| reveals(e));
            !surface && all.all(within_ink)
        });
        // The masks go on what that one and those before it make of the whole layer, where
        // all of them change the colours alone, the hidden ones as those that show.
        // (A median of the alpha too draws around the mask, and rounds its corners.)
        let same_alpha = |(e, i): &(Arc<dyn Effect>, RenderEffect)| {
            let p = frame.params(i);
            e.transparency(&p).colors == Colors::PerPixel
                && e.draws_within(&p, part).is_none_or(|to| to == part)
        };
        let masked_later = masks.is_some()
            && vector_transform.is_none()
            && placed_masks.is_none()
            && layer.effect_masks.is_empty();
        let masked_after = around.filter(|&last| {
            support.is_some() && masked_later && effects[..=last].iter().all(same_alpha)
        });
        // They go on right before a plug-in that takes the colours they hide, in the picture
        // it gets (AE 26.2.1 has them too after effects that change the colours alone).
        let hidden_for = (effects.iter())
            .position(|(e, _)| e.takes_hidden_colors())
            .filter(|&at| {
                let before = &effects[..at];
                masked_later && kept.last.is_none() && before.iter().all(same_alpha)
            });
        let masked_after = match hidden_for {
            Some(at) => at.checked_sub(1),
            None => masked_after,
        };
        let whole = whole && around.is_none()
            || support.is_some() && {
                let last = effects.iter().rposition(outside).unwrap_or(0);
                effects[..last].iter().any(|e| {
                    let told = || e.0.ink_output(&frame.params(&e.1), part).is_some();
                    !outside(e) && !told()
                })
            };
        let told = effects.first().is_some_and(|(e, _)| e.gets_only_ink());
        // An AE plug-in that asks for the colours under transparent pixels gets what the
        // layer has without its masks, those drawn on it.
        let under = |e: &Arc<dyn Effect>| e.gets_only_ink() && e.draws_beyond_masks();
        let ink = match support {
            _ if surface => {
                let masked = !effects.first().is_some_and(|(e, _)| under(e));
                self.surface_ink(comp, layer, motion_samples, scale, told, masked)?
            }
            Some(_) if !whole => units(&bounds_of(left, false), scale).intersect(&uncropped),
            _ => uncropped,
        };
        // (With a transparent texel around, for one that repeats its input's edges.)
        let mut rim = repeats && !told;
        let mut bounds_chain = vec![match rim && !ink.is_empty() {
            true => ink.inflate(1).intersect(&uncropped),
            false => ink,
        }];
        let mut input_all = Vec::with_capacity(effects.len());
        for (effect, instance) in &effects {
            input_all.push(uncropped);
            let table = effect
                .uses_comp_layers()
                .then(|| self.scene_for(comp, effect.as_ref()));
            let (keys, document) = self.effect_keys(&**effect, instance);
            let facts = self.comp_facts(&**effect, &comp.path);
            let params = EffectParams {
                comp_layers: table.as_deref().unwrap_or(&[]),
                comp_table: table.as_ref(),
                parameter_keys: &keys,
                document,
                comp: facts.as_deref(),
                input_all: Some(uncropped),
                ..frame.params(instance)
            };
            let paths = effect_paths(&**effect, &params, comp, layer);
            let params = EffectParams {
                mask_paths: &paths,
                ..params
            };
            // Transform's motion blur reaches wherever its shutter samples go.
            let samples = self.parameter_samples(&**effect, instance, &frame, &params);
            let params = EffectParams {
                parameter_samples: &samples,
                ..params
            };
            let input = bounds_chain.last_mut().expect("starts with the content");
            // One that stays within the masks: it is another picture from all of the layer.
            let within = support.is_some()
                && !effect.repeats_edges(instance)
                && !effect.draws_beyond_masks();
            let under = support.is_some() && under(effect);
            let alone = effect.gets_only_ink() && !under
                || within && effect.ink_output(&params, *input).is_none();
            let from_ink = if *input == uncropped || under {
                None
            } else if alone || within {
                // (Without any pixels: a plug-in that makes its own picture still does.)
                (!input.is_empty()).then(|| effect.output_bounds(&params, *input))
            } else if effect.uses_comp_layers() {
                None
            } else {
                let in_room = || effect.ink_in_room(&params, *input, uncropped);
                // (See `cut_effects` for 32 bits.)
                let in_room = || (rim && self.clamp).then(in_room).flatten();
                effect.ink_output(&params, *input).or_else(in_room)
            };
            rim &= !effect.gets_only_ink();
            let output = match from_ink {
                // Not asked twice what it covers.
                Some(bounds) if alone => uncropped.union(&bounds),
                _ => effect.output_bounds(&params, uncropped),
            };
            let drawn = match from_ink {
                Some(_) if input.is_empty() => IRect::EMPTY,
                Some(bounds) => bounds.intersect(&output),
                None => {
                    let ink = (*input != uncropped && !alone).then_some(*input);
                    *input = uncropped;
                    let within = ink.and_then(|ink| effect.draws_within(&params, ink));
                    within.map_or(output, |within| within.intersect(&output))
                }
            };
            uncropped = output;
            bounds_chain.push(drawn);
        }
        // (Those before it hand on the colours around that.)
        if let Some(last) = around.or(hidden_for) {
            bounds_chain[..=last].copy_from_slice(&input_all[..=last]);
        }
        let layer_bounds = *bounds_chain.last().unwrap_or(&IRect::EMPTY);
        let content_px = if effects.is_empty() {
            content_rect
        } else {
            let r = layer_bounds.to_rect();
            Rect::new(r.x0 * scale, r.y0 * scale, r.x1 * scale, r.y1 * scale)
        };
        if layer_bounds.is_empty() {
            return Ok(None);
        }
        if pass == LayerPass::Shadow {
            // Nothing crops it to the frame: a large layer is drawn coarser.
            let coarser = bounds_chain
                .iter()
                .map(|b| {
                    let (w, h) = (f64::from(b.width()), f64::from(b.height()));
                    (w.max(h) / MAX_SOURCE_SIDE).max((w * h / SHADOW_TEXELS).sqrt())
                })
                .fold(1.0, f64::max)
                .ceil();
            if coarser > 1.0 {
                let scale = scale * coarser;
                return self.plan_layer(comp, index, canvas, scale, depth, visiting, pass);
            }
        }
        let Some((bounds, general_roi, magnification)) =
            placed_bounds(&placement, layer_bounds, canvas, scale)
        else {
            return Ok(None);
        };
        if bounds.is_empty() {
            return Ok(None);
        }

        let matte = match layer.track_matte.filter(|_| pass == LayerPass::Composite) {
            None => None,
            Some(tm) => {
                self.cut = (!surface && vector_transform.is_none()).then_some(Cut {
                    index,
                    content: content_rect,
                    drawn: layer_bounds,
                    canvas,
                    motion_blur: self.native_motion_blur,
                });
                let matte = self.matte(comp, tm.layer, bounds, scale, depth, visiting);
                self.cut = None;
                match matte? {
                    Some(node) => Some(MatteRef {
                        node,
                        mode: tm.mode,
                    }),
                    // An empty matte hides the layer, an empty inverted matte keeps all of it.
                    None if tm.mode.is_inverted() => None,
                    None => return Ok(None),
                }
            }
        };

        let detail = magnification;
        // Nothing of it shows outside its matte.
        let mut shown = match matte.and_then(|m| self.shows_through(m)) {
            Some(through) => bounds.intersect(&through),
            None => bounds,
        };
        self.reach = self.reach.union(&bounds);
        if shown.is_empty() {
            return Ok(None);
        }

        // Content ROI: the destination bounds mapped back into layer units, +1
        // texel for the bilinear footprint, then backwards through the effects.
        let mut roi = match (general_roi, &placement) {
            (Some(roi), _) => roi,
            (None, Placement::Affine(t)) => {
                let to_units = scale_affine(1.0 / scale) * *t * scale_affine(scale);
                // (Around a comp-sized surface there is nothing.)
                let around = if on_the_comp { 0.0 } else { beyond };
                let [x, y] = [comp.width, comp.height].map(|n| around * f64::from(n) / scale);
                let seen = bounds.to_rect();
                // (AE: no texel more where the layer lies as the comp.)
                let as_comp = beyond > 0.0 && to_units == DAffine2::IDENTITY;
                Rect::new(seen.x0 - x, seen.y0 - y, seen.x1 + x, seen.y1 + y)
                    .transformed_bounds(&to_units.inverse())
                    .round_out()
                    // (Bicubic reads two texels to each side.)
                    .inflate(i32::from(!as_comp) + i32::from(layer.bicubic))
                    .intersect(&layer_bounds)
            }
            (None, Placement::General { .. }) => unreachable!("general placements plan their ROI"),
        };
        if roi.is_empty() {
            return Ok(None);
        }
        let at_whole = match &placement {
            Placement::Affine(t) => whole_texels(t, scale),
            Placement::General { .. } => None,
        };
        // (A layer that is moved or scaled is read between its texels, which rounds by
        // where its picture starts: too coarse for 32 bits.)
        let between = self.clamp && self.gentle && detail >= LEAST_DETAIL;
        // (Nor are the parts of some effects the same to the last bit.)
        let exact = at_whole.is_some() && in_parts(&effects) != Some(false);
        // What never changes and moves across the edge of the frame is drawn up to the next
        // lines of a coarse grid: that is the same for many frames, and kept. (On the frame
        // goes no more of it than before.)
        let mut content_px = content_px;
        if roi != layer_bounds
            && (exact || between)
            && !on_the_comp
            && !self.whole_layers
            && !self.tile
            && self.stays(layer, &effects, &frame)
        {
            let px = roi.to_rect().transformed_bounds(&scale_affine(scale));
            content_px = crate::mask::intersect(&content_px, &px);
            let quarter = f64::from(comp.width.max(comp.height)) / scale / 256.0;
            roi = on_grid(roi, 64 * quarter.ceil().max(1.0) as i32).intersect(&layer_bounds);
        }
        let mut rois = vec![roi; effects.len() + 1];
        for (i, (effect, instance)) in effects.iter().enumerate().rev() {
            let table = effect
                .uses_comp_layers()
                .then(|| self.scene_for(comp, effect.as_ref()));
            let (keys, document) = self.effect_keys(&**effect, instance);
            let facts = self.comp_facts(&**effect, &comp.path);
            let params = EffectParams {
                comp_layers: table.as_deref().unwrap_or(&[]),
                comp_table: table.as_ref(),
                parameter_keys: &keys,
                document,
                comp: facts.as_deref(),
                input_all: Some(input_all[i]),
                ..frame.params(instance)
            };
            let paths = effect_paths(&**effect, &params, comp, layer);
            let params = EffectParams {
                mask_paths: &paths,
                ..params
            };
            if effect.full_surface() {
                roi = bounds_chain[i + 1];
                rois[i + 1] = roi;
            }
            roi = effect.required_input(&params, roi, bounds_chain[i]);
            rois[i] = roi;
        }
        let has_effects = !effects.is_empty();
        let roi_px = Rect::new(
            f64::from(roi.x0) * scale,
            f64::from(roi.y0) * scale,
            f64::from(roi.x1) * scale,
            f64::from(roi.y1) * scale,
        )
        .round_out();
        // Texels per layer pixel the content should be rendered at.
        let density = match &placement {
            // Without Continuously Rasterize, AE rasterizes vector footage at
            // its own size, like any footage, and transforms the pixels.
            _ if matches!(&layer.content, LayerContent::Custom(c)
                if c.provider == crate::input::VECTOR_FOOTAGE_PROVIDER)
                && !layer.continuous =>
            {
                1.0 / scale
            }
            Placement::Affine(t) => source_density(t, scale, roi_px),
            Placement::General { .. } => clamp_density(magnification / scale, scale, roi_px),
        };
        let placed_stack = placed_source
            .as_ref()
            .and(placed_masks.as_deref())
            .and_then(MaskStack::new);
        let mask = if placed_source.is_some() {
            // In composition pixels, like the placed raster.
            placed_stack.as_ref().map(|stack| {
                self.mask(layer, stack, roi, scale, has_effects, content_rect, density)
            })
        } else {
            masks
                .as_ref()
                .filter(|_| vector_transform.is_none())
                .map(|stack| {
                    let roi = masked_after.map_or(roi, |last| rois[last + 1]);
                    self.mask(layer, stack, roi, scale, has_effects, content_rect, density)
                })
        };

        let nested = matches!(content, Content::Comp(_)) && collapsed.is_none();
        let nested_input = nested;
        // (One that starts or ends inside a texel leaves it partly transparent.)
        let whole = |size: f64| size % scale == 0.0;
        let masked_first = mask.is_some() && masked_after.is_none();
        let bare = has_effects && !masked_first && layer.effect_masks.is_empty();
        let mut opaque = bare
            && match (&content, &layer.content) {
                (Content::Source(s, _), LayerContent::Footage(f)) => {
                    f.proxy_of.is_none()
                        && s.size().iter().all(|&s| whole(f64::from(s)))
                        && s.opaque()
                }
                (Content::Fill { color, rect }, _) => {
                    color[3] >= 1.0 && [rect.x0, rect.y0, rect.x1, rect.y1].into_iter().all(whole)
                }
                _ => false,
            };
        // Where a picture with transparent margins has anything, once it is decoded. (An
        // export does not go by what was decoded before: in 16 bits a blur has a last bit
        // even where it does not get to.)
        let known = self.purpose != crate::RenderPurpose::Final;
        let picture = match &content {
            Content::Source(source, time)
                if known
                    && !on_the_comp
                    && placed_source.is_none()
                    && !self.whole_layers
                    && !self.entire =>
            {
                let request = SourceRequest {
                    roi: roi_px,
                    scale: density,
                    time: *time,
                };
                match source.ink(&request) {
                    Ink::Within(r) => Some(units(&r.to_rect(), scale)),
                    ink => {
                        self.later |= ink == Ink::Later;
                        None
                    }
                }
            }
            _ => None,
        };
        let mut input = match content {
            Content::Solid { color, rect } => OpInput::Solid { color, rect },
            // The masked layer-space composite draws the solid itself.
            Content::Fill { color, rect } if masked_first => OpInput::Solid { color, rect },
            Content::Fill { color, rect } => OpInput::Image(self.fill(color, rect, roi, scale)),
            Content::VectorSurface => {
                OpInput::Image(self.vector_input(comp, index, roi, scale, depth)?)
            }
            Content::Source(_, time) if let Some(source) = placed_source => {
                // The glyphs already cover the final texels. Filtering a second
                // time here would spread their antialiasing into the shadow.
                OpInput::Image(self.source_node(
                    layer,
                    &source,
                    time,
                    roi,
                    roi_px,
                    1. / scale,
                    scale,
                ))
            }
            Content::Source(source, time) if let Some(transform) = vector_transform => {
                let source_roi = roi_px
                    .to_rect()
                    .transformed_bounds(&transform.inverse())
                    .round_out()
                    .inflate(scale.ceil() as i32)
                    .intersect(&source_rect.round_out());
                let texel_roi = units(&source_roi.to_rect(), scale);
                let density = source_density(&transform, scale, source_roi);
                let node =
                    self.source_node(layer, &source, time, texel_roi, source_roi, density, scale);
                let mask = masks.as_ref().map(|stack| {
                    self.mask(layer, stack, texel_roi, scale, false, source_rect, density)
                });
                self.isolated_input(
                    layer,
                    OpInput::Image(node),
                    mask,
                    transform,
                    roi,
                    scale,
                    source_rect,
                )
            }
            Content::Source(source, time) => {
                OpInput::Image(self.source_node(layer, &source, time, roi, roi_px, density, scale))
            }
            Content::Mix(source, frames) => {
                OpInput::Image(
                    self.mix(layer, &frames, roi, scale, content_rect, |b, time| {
                        b.source_node(layer, &source, time, roi, roi_px, density, scale)
                    }),
                )
            }
            Content::Comp(nested) => OpInput::Image(match collapsed {
                Some(node) => node,
                None => {
                    // (Between texels one of comps in comps is cut, not each: what they
                    // differ by would add up.)
                    let whole = matches!(&placement, Placement::Affine(t) if whole_texels(t, scale).is_some());
                    let gentle = whole && effects.iter().all(|(e, _)| e.is_gentle());
                    self.gently(gentle, |b| {
                        b.composited(&nested, Some(&nested), 0, roi, scale, depth + 1, true)
                    })?
                }
            }),
        };
        opaque |= bare && matches!(input, OpInput::Image(n) if self.opaque_comps.contains(&n));
        // Where a nested comp has nothing drawn, neither have most effects.
        let ink = match &input {
            OpInput::Image(node) if nested && !self.whole_layers && !self.entire => {
                self.drawn.get(node).copied()
            }
            _ => picture,
        };
        let ink = ink.map(|ink| ink.inflate(1).intersect(&bounds_chain[0]));
        let whole = rois.clone();
        let ink = if exact || between {
            // (In an export a frame does not depend on which one was drawn before, to the
            // last bit. Where a part is not the same it would: only what is another picture
            // in every frame, of which nothing is ever found again, is cut there.)
            let fixed = !exact && self.purpose == crate::RenderPurpose::Final;
            let all = shown == bounds
                || match fixed {
                    true => layer.pace != bae_anim::Pace::Playing,
                    false => self.is_still(layer, &effects, &frame, scale, shown, |h, e| {
                        layer.hash_content(h, Some(e));
                        // (On a surface as large as the comp it is drawn where it lies.)
                        let placed = on_the_comp.then(|| layer.transform.to_cols_array());
                        placed.map(|t| t.map(f64::to_bits)).hash(h);
                    }),
                };
            let needed = match (&placement, at_whole) {
                _ if all => layer_bounds,
                (_, Some([x, y])) => {
                    IRect::new(shown.x0 - x, shown.y0 - y, shown.x1 - x, shown.y1 - y)
                }
                (Placement::Affine(t), None) => {
                    let to_units = scale_affine(1.0 / scale) * *t * scale_affine(scale);
                    let seen = shown.to_rect().transformed_bounds(&to_units.inverse());
                    seen.round_out().inflate(1 + i32::from(layer.bicubic))
                }
                (general, None) => placed_bounds(general, layer_bounds, shown, scale)
                    .and_then(|(_, seen, _)| seen)
                    .unwrap_or(layer_bounds),
            };
            // Where it ends is then where its picture does: that has to be flat, and its
            // own.
            let ends = pass == LayerPass::Composite && layer.matrix_3d.is_none();
            let of = ink.filter(|_| ends || !has_effects);
            let inputs = [&bounds_chain[..effects.len()], &input_all[..]];
            let (ink, picture) =
                self.cut_effects(comp, layer, &effects, &frame, inputs, needed, of, &mut rois);
            if let Some(p) = picture {
                let px = p.to_rect().transformed_bounds(&scale_affine(scale));
                content_px = crate::mask::intersect(&content_px, &px);
            }
            ink
        } else {
            ink.filter(|_| !has_effects)
        };
        if let Some(ink) = ink {
            let placed = placed_bounds(&placement, ink, canvas, scale);
            shown = match placed {
                Some((placed, ..)) if !ink.is_empty() => placed.intersect(&shown),
                _ => IRect::EMPTY,
            };
            if shown.is_empty() {
                return Ok(None);
            }
        }
        let mut op_mask = mask;
        // Of a comp also what is transparent in it.
        let under = match (&layer.content, &input, kept.last) {
            (LayerContent::Comp(nested), OpInput::Image(id), Some(last)) if nested_input => {
                let (effect, instance) = &effects[last];
                let reveals = effect.transparency(&frame.params(instance)).reveals;
                match reveals {
                    Some(put_back) => {
                        let nested = nested.clone();
                        self.with_colors_under(
                            &nested, 0, layer, put_back, frame, *id, depth, true,
                        )?
                    }
                    None => None,
                }
            }
            _ => None,
        };
        kept.masked(masked_first || under.is_some());
        kept.colors = under;
        if let Some(mut m) = mask.filter(|_| masked_first)
            && has_effects
        {
            m.hides = hidden_for == Some(0);
            if kept.left > 0 && kept.colors.is_none() {
                kept.colors = Some(match input {
                    OpInput::Image(id) => id,
                    OpInput::Solid { color, rect } => self.fill(color, rect, roi, scale),
                });
            }
            input = self.masked(layer, input, m, roi, scale, content_rect);
            op_mask = None;
        }
        self.resolving.push(layer.path.clone());
        let outer = self.drawing.replace(Drawing {
            layer: layer.path.clone(),
            canvas,
            visiting: visiting.clone(),
            pass,
            cut,
        });
        let frames = frame.along(&effects, self.software, |e| {
            layer.effect_masks.iter().any(|(on, _)| on == e)
        });
        for (i, (effect, instance)) in effects.into_iter().enumerate() {
            let OpInput::Image(input_id) = input else {
                unreachable!("solids with effects are planned as fills")
            };
            if let Some((until, gets)) = &mut self.until
                && *until == instance.path
            {
                *gets = Some(input_id);
                self.resolving.pop();
                self.drawing = outer;
                return Ok(None);
            }
            let frame = EffectFrame {
                input_opaque: opaque,
                input_all: Some(input_all[i]),
                hidden_colors: mask.is_some() && hidden_for == Some(i),
                ..frames[i]
            };
            opaque = opaque && self.still_opaque(&*effect, &instance, &frame, input_id);
            let node = self.next_effect(
                &mut kept,
                comp,
                layer,
                effect,
                instance,
                frame,
                input_id,
                rois[i + 1],
                scale,
                depth,
            );
            input = OpInput::Image(match node {
                Ok(node) => self.cut_from(node, whole[i + 1]),
                Err(e) => {
                    self.resolving.pop();
                    self.drawing = outer;
                    return Err(e);
                }
            });
            if masked_after == Some(i)
                && let Some(mut m) = mask
            {
                m.hides = hidden_for == Some(i + 1);
                input = self.masked(layer, input, m, rois[i + 1], scale, content_rect);
                (op_mask, opaque) = (None, false);
            }
        }
        self.resolving.pop();
        self.drawing = outer;

        // 3D layers that accept lights, reached by a light (AE-CMP-436): a
        // light with its Adjustment Layer switch on lights only the layers
        // below it (AE-CMP-435), and a layer no light reaches stays unlit
        // (measured in AE 26.2.1).
        let lighting = layer
            .matrix_3d
            .filter(|_| !surface && pass != LayerPass::Shadow && layer.material.accepts_lights)
            .and_then(|matrix| {
                let lights: Arc<[_]> = comp
                    .lights
                    .iter()
                    .filter(|l| l.scope_below.is_none_or(|light| index > light))
                    .copied()
                    .collect();
                let lit = !lights.is_empty() || layer.material.advanced;
                lit.then(|| {
                    let camera = comp.view_camera();
                    // Motion blur: the layer, its lights and the eye at every
                    // sample.
                    let samples: Arc<[_]> = match &comp.motion_blur {
                        Some(mb) if mb.lights.len() == motion_samples.len() => motion_samples
                            .iter()
                            .zip(&mb.lights)
                            .enumerate()
                            .filter_map(|(k, (s, sample_lights))| {
                                Some(crate::light::LightingSample {
                                    matrix: s.matrix_3d?,
                                    lights: sample_lights
                                        .iter()
                                        .filter(|l| l.scope_below.is_none_or(|light| index > light))
                                        .copied()
                                        .collect(),
                                    eye: comp.sample_camera(k).eye(),
                                })
                            })
                            .collect(),
                        _ => Arc::new([]),
                    };
                    Arc::new(Lighting {
                        matrix,
                        material: layer.material,
                        lights,
                        eye: camera.eye(),
                        world_per_pixel: camera.world_per_pixel(),
                        casters: Arc::new([]),
                        samples,
                        rect: content_rect,
                        shadow_map: None,
                        models: Arc::new([]),
                        linear: self.linear,
                    })
                })
            });
        let (transform, projection, motion) = match placement {
            Placement::Affine(t) => (t, None, None),
            Placement::General {
                frame,
                motion,
                three_d,
            } => (
                layer.transform,
                three_d.then_some(frame),
                motion.map(Arc::from),
            ),
        };
        Ok(Some(LayerOp {
            layer: layer.path.clone(),
            input,
            transform,
            opacity: layer.opacity.clamp(0.0, 1.0),
            blend: layer.blend_mode,
            dissolve_seed: layer.blend_mode.dissolve_seed(layer.path.as_str(), comp),
            quality: layer.quality,
            bicubic: layer.bicubic,
            preserve_transparency: layer.preserve_transparency,
            matte,
            mask: op_mask,
            hard_mask: layer.quality == bae_anim::LayerQuality::Draft
                && layer.masks.iter().all(|m| {
                    m.mode == crate::blend::MaskMode::None
                        || (m.feather == [0.0; 2] && m.opacity >= 1.0)
                }),
            bounds: shown,
            content: content_px,
            projection,
            motion,
            clips: Vec::new(),
            lighting,
            occlusion: None,
        }))
    }

    /// Plans the mask node of `layer` for its content ROI `roi` (layer texels at
    /// `scale`). With effects the mask is computed at the effects' resolution;
    /// otherwise as AE draws it (26.2.1, measured): on the layer's own pixels,
    /// moved and scaled with them, and on the comp's pixels for what is drawn
    /// anew at every size (vectors, a collapsed pre-comp).
    #[allow(clippy::too_many_arguments)]
    fn mask(
        &mut self,
        layer: &RenderLayer,
        stack: &MaskStack<'_>,
        roi: IRect,
        scale: f64,
        has_effects: bool,
        content: Rect,
        density: f64,
    ) -> MaskRef {
        let roi_px = Rect::new(
            f64::from(roi.x0) * scale,
            f64::from(roi.y0) * scale,
            f64::from(roi.x1) * scale,
            f64::from(roi.y1) * scale,
        )
        .round_out();
        let vector = matches!(layer.content, LayerContent::Custom(_));
        // Whole texels per layer pixel (or layer pixels per texel), so mask
        // texel edges fall on the layer's pixel grid.
        let on_grid = |density: f64| {
            if density >= 1.0 {
                1.0 / (density - 1e-6).ceil()
            } else {
                (1.0 / density + 1e-6).floor().max(1.0)
            }
        };
        let (ps, unit) = if has_effects {
            (scale, scale)
        } else if vector || collapses(layer) {
            // (In steps, so that a mask stays the same while its layer's scale
            // moves a little.)
            (on_grid(density), on_grid(density))
        } else {
            // Of the resolution shown. A layer scaled down shows the average of
            // its pixels, below half its size of squares of them: one to two
            // texels across a pixel, so that a small layer costs little.
            let shown = density * scale;
            let texel = if shown < 0.5 {
                (0.5 / shown - 1e-6).log2().ceil().exp2()
            } else {
                1.0
            };
            (scale * texel, scale)
        };
        // The masks of a layer the view cuts off are planned for the whole
        // layer and drawn only where it shows ([`MaskStack::plan`]): the
        // texels it shows are the ones it would show whole, and they stay the
        // same (kept from frame to frame) while the cut moves.
        let margin = (2.0 * ps).ceil() as i32;
        let region = roi_px.inflate(margin);
        let full = roi_px.union(&content.round_out()).inflate(margin);
        let full = crate::mask::on_texels(full, ps);
        let mut h = FxHasher::default();
        "mask".hash(&mut h);
        unit.to_bits().hash(&mut h);
        layer.path.hash(&mut h);
        stack.hash_into(&mut h);
        (region, full).hash(&mut h);
        ps.to_bits().hash(&mut h);
        let key = h.finish();
        let value = stack.output_value();
        if let Some(&node) = self.dedup.get(&key) {
            return MaskRef {
                node,
                value,
                hides: false,
            };
        }
        let node = stack.plan(&layer.path, full, region, ps, unit);
        let pixel_scale = node.pixel_scale;
        let rect = units(&node.rect.to_rect(), pixel_scale);
        let node = self.push(Node {
            kind: NodeKind::Mask(node),
            rect,
            pixel_scale,
            key,
            cacheable: true,
        });
        MaskRef {
            node,
            value,
            hides: false,
        }
    }

    /// `input` with `mask` applied, as a layer-space image covering `roi` (the
    /// input of the layer's first effect).
    /// The source's pixels at `time` over `roi_px` at `density` texels per
    /// layer pixel.
    #[allow(clippy::too_many_arguments)]
    fn source_node(
        &mut self,
        layer: &RenderLayer,
        source: &Arc<dyn LayerSource>,
        time: Time,
        roi: IRect,
        roi_px: IRect,
        density: f64,
        scale: f64,
    ) -> NodeId {
        let mut h = FxHasher::default();
        "source".hash(&mut h);
        layer.path.hash(&mut h);
        source.content_hash(time).hash(&mut h);
        roi.hash(&mut h);
        density.to_bits().hash(&mut h);
        // Small sources are asked for whole: the request then stays the same
        // while the layer turns or slides off screen, so a vector source can
        // reuse the image it rasterized (the compositor uses only what it needs).
        let bounds = source.bounds();
        let texels = f64::from(bounds.width()) * f64::from(bounds.height()) * density * density;
        let side = f64::from(bounds.width().max(bounds.height())) * density;
        let request =
            if !bounds.is_empty() && texels <= WHOLE_SOURCE_TEXELS && side <= MAX_SOURCE_SIDE {
                bounds
            } else {
                roi_px
            };
        let request = SourceRequest {
            roi: request,
            scale: density,
            time,
        };
        let shared = source.shared_as(&request);
        let shared = shared.map(|of| hash_of(&(of, scale.to_bits(), self.native_motion_blur)));
        if let Some(&id) = shared.and_then(|of| self.shared.get(&of)) {
            // All of it from now on: what a layer needs of it would change with every
            // other that moves, and with it the keys of what is drawn with it.
            let node = &mut self.nodes[id.index()];
            node.rect = units(&bounds.to_rect(), scale);
            if let NodeKind::Source(s) = &mut node.kind {
                s.request.roi = bounds;
            }
            return id;
        }
        let id = self.push(Node {
            kind: NodeKind::Source(SourceNode {
                layer: layer.path.clone(),
                source: source.clone(),
                request,
            }),
            rect: roi,
            pixel_scale: scale,
            key: h.finish(),
            cacheable: false,
        });
        self.shared.extend(shared.map(|of| (of, id)));
        id
    }

    /// The whole source at `time` as an effect input (`roi` in units of `scale`).
    fn effect_source(
        &mut self,
        layer: &RenderLayer,
        source: &Arc<dyn LayerSource>,
        time: Time,
        roi: IRect,
        scale: f64,
    ) -> NodeId {
        let bounds = source.bounds();
        self.push(Node {
            rect: roi,
            kind: NodeKind::Source(SourceNode {
                layer: layer.path.clone(),
                request: SourceRequest {
                    roi: bounds,
                    scale: 1.0 / scale,
                    time,
                },
                source: source.clone(),
            }),
            pixel_scale: scale,
            key: hash_of(&(
                "effect source",
                &layer.path,
                source.content_hash(time),
                bounds,
                scale.to_bits(),
            )),
            cacheable: false,
        })
    }

    /// Frame blending: the frames `node` makes for each time in `frames`, summed
    /// with their weights (Alpha Add of premultiplied pixels, exact while the
    /// weights sum to 1).
    fn mix(
        &mut self,
        layer: &RenderLayer,
        frames: &[(Time, f32)],
        roi: IRect,
        scale: f64,
        content: Rect,
        mut node: impl FnMut(&mut Self, Time) -> NodeId,
    ) -> NodeId {
        let mut h = FxHasher::default();
        "mix".hash(&mut h);
        let mut ops = Vec::with_capacity(frames.len());
        for &(time, weight) in frames {
            let id = node(self, time);
            self.nodes[id.index()].key.hash(&mut h);
            weight.to_bits().hash(&mut h);
            ops.push(LayerOp {
                layer: layer.path.clone(),
                input: OpInput::Image(id),
                transform: DAffine2::IDENTITY,
                opacity: weight,
                blend: BlendMode::AlphaAdd,
                dissolve_seed: 0,
                quality: bae_anim::LayerQuality::Best,
                bicubic: false,
                preserve_transparency: false,
                matte: None,
                mask: None,
                hard_mask: false,
                bounds: roi,
                content,
                projection: None,
                motion: None,
                clips: Vec::new(),
                lighting: None,
                occlusion: None,
            });
        }
        roi.hash(&mut h);
        scale.to_bits().hash(&mut h);
        self.clamp.hash(&mut h);
        self.push(Node {
            kind: NodeKind::Composite(CompositeNode {
                prim: layer.path.clone(),
                time: layer.time,
                ops,
                clamp: self.clamp,
            }),
            rect: roi,
            pixel_scale: scale,
            key: h.finish(),
            cacheable: false,
        })
    }

    fn masked(
        &mut self,
        layer: &RenderLayer,
        input: OpInput,
        mask: MaskRef,
        roi: IRect,
        scale: f64,
        content: Rect,
    ) -> OpInput {
        self.isolated_input(
            layer,
            input,
            Some(mask),
            DAffine2::IDENTITY,
            roi,
            scale,
            content,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn isolated_input(
        &mut self,
        layer: &RenderLayer,
        input: OpInput,
        mask: Option<MaskRef>,
        transform: DAffine2,
        roi: IRect,
        scale: f64,
        content: Rect,
    ) -> OpInput {
        let mut h = FxHasher::default();
        "isolated layer input".hash(&mut h);
        transform.to_cols_array().map(f64::to_bits).hash(&mut h);
        rect_bits(&content).hash(&mut h);
        layer.quality.hash(&mut h);
        layer.bicubic.hash(&mut h);
        match &input {
            OpInput::Image(id) => self.nodes[id.index()].key.hash(&mut h),
            OpInput::Solid { color, rect } => {
                color.map(f32::to_bits).hash(&mut h);
                rect_bits(rect).hash(&mut h);
            }
        }
        if let Some(mask) = mask {
            self.nodes[mask.node.index()].key.hash(&mut h);
            mask.value.map(f32::to_bits).hash(&mut h);
            mask.hides.hash(&mut h);
        }
        roi.hash(&mut h);
        scale.to_bits().hash(&mut h);
        self.clamp.hash(&mut h);
        let op = LayerOp {
            layer: layer.path.clone(),
            input,
            transform,
            opacity: 1.0,
            blend: BlendMode::Normal,
            dissolve_seed: 0,
            quality: if transform == DAffine2::IDENTITY {
                bae_anim::LayerQuality::Best
            } else {
                layer.quality
            },
            bicubic: transform != DAffine2::IDENTITY && layer.bicubic,
            preserve_transparency: false,
            matte: None,
            mask,
            hard_mask: false,
            bounds: roi,
            content,
            projection: None,
            motion: None,
            clips: Vec::new(),
            lighting: None,
            occlusion: None,
        };
        OpInput::Image(self.push(Node {
            kind: NodeKind::Composite(CompositeNode {
                prim: layer.path.clone(),
                time: layer.time,
                ops: vec![op],
                clamp: self.clamp,
            }),
            rect: roi,
            pixel_scale: scale,
            key: h.finish(),
            cacheable: false,
        }))
    }

    /// The matte composite for matte layer `index`, covering at most `needed`.
    fn matte(
        &mut self,
        comp: &RenderComp,
        index: usize,
        needed: IRect,
        scale: f64,
        depth: usize,
        visiting: &mut Vec<usize>,
    ) -> Result<Option<NodeId>, RenderError> {
        let Some(matte_layer) = comp.layers.get(index) else {
            self.warn(format!(
                "{}: track matte layer {index} does not exist",
                comp.path
            ));
            return Ok(None);
        };
        if visiting.contains(&index) || visiting.len() > MAX_DEPTH {
            self.warn(format!("{}: track matte cycle", matte_layer.path));
            return Ok(None);
        }
        // An inactive matte layer (outside its in/out points) contributes nothing;
        // its video switch does not matter.
        if !matte_layer.active {
            return Ok(None);
        }
        visiting.push(index);
        let before = std::mem::replace(&mut self.reach, IRect::EMPTY);
        // (What the matte differs by adds to what the layer does.)
        let op = self.gently(false, |b| {
            b.layer_op(comp, index, needed, scale, depth, visiting)
        });
        let reach = std::mem::replace(&mut self.reach, before);
        visiting.pop();
        let mut op = op?;
        if op.is_none() && reach.is_empty() {
            return Ok(None);
        }
        if let Some(op) = &mut op {
            // The matte is the matte layer's own pixels (with its opacity, effects and
            // matte); its blend mode does not apply.
            op.blend = BlendMode::Normal;
            op.preserve_transparency = false;
        }
        let drawn = op.as_ref().map_or(IRect::EMPTY, |op| op.bounds);
        let rect = drawn.union(&reach.intersect(&needed));
        let mut h = FxHasher::default();
        "matte".hash(&mut h);
        matte_layer.path.hash(&mut h);
        matte_layer.content_hash().hash(&mut h);
        for v in matte_layer.transform.to_cols_array() {
            v.to_bits().hash(&mut h);
        }
        matte_layer.opacity.to_bits().hash(&mut h);
        matte_layer.track_matte.hash(&mut h);
        if let Some(m) = &matte_layer.matrix_3d {
            m.to_cols_array().map(f64::to_bits).hash(&mut h);
        }
        matte_layer.motion_samples.len().hash(&mut h);
        rect.hash(&mut h);
        scale.to_bits().hash(&mut h);
        let node = self.push(Node {
            kind: NodeKind::Composite(CompositeNode {
                prim: matte_layer.path.clone(),
                time: comp.time,
                ops: op.into_iter().collect(),
                clamp: self.clamp,
            }),
            rect,
            pixel_scale: scale,
            key: h.finish(),
            cacheable: false,
        });
        self.drawn.insert(node, drawn);
        Ok(Some(node))
    }

    /// Cuts what the effects of `layer` have to cover (`rois`, the last effect's last) to
    /// what is `needed` of the last one's picture and, where the first one's is known to
    /// have nothing outside `ink`, to where theirs have anything. Only where a part of
    /// their pictures is the same to the last bit as that part of the whole
    /// ([`Effect::same_in_parts`]). `inputs`: what each can get, `alls`: what that would be
    /// if it was not cropped to where it has anything. Returns where the last one's picture
    /// has anything and, if it is no larger than that now, where it ends.
    #[allow(clippy::too_many_arguments)]
    fn cut_effects(
        &mut self,
        comp: &RenderComp,
        layer: &RenderLayer,
        effects: &[(Arc<dyn Effect>, RenderEffect)],
        frame: &EffectFrame,
        [inputs, alls]: [&[IRect]; 2],
        needed: IRect,
        ink: Option<IRect>,
        rois: &mut [IRect],
    ) -> (Option<IRect>, Option<IRect>) {
        if effects.is_empty() {
            return (ink, None);
        }
        if in_parts(effects).is_none() {
            return (None, None);
        }
        let mut told = Vec::with_capacity(effects.len());
        for (effect, instance) in effects {
            let (keys, document) = self.effect_keys(&**effect, instance);
            let paths = {
                let params = EffectParams {
                    parameter_keys: &keys,
                    document,
                    ..frame.params(instance)
                };
                effect_paths(&**effect, &params, comp, layer)
            };
            told.push((keys, document, paths));
        }
        let params = |i: usize| EffectParams {
            parameter_keys: &told[i].0,
            document: told[i].1,
            mask_paths: &told[i].2,
            input_all: Some(alls[i]),
            ..frame.params(&effects[i].1)
        };
        let (mut ink, mut ends) = (ink, None);
        let mut input = rois[0];
        for (i, (effect, _)) in effects.iter().enumerate() {
            let Some(from) = ink else { break };
            // (Not at 32 bits: rounded otherwise near black, two such blurs would differ by
            // three in a hundred thousand.)
            let in_room = || effect.ink_in_room(&params(i), from, alls[i]);
            ink = (effect.ink_output(&params(i), from))
                .or_else(|| self.clamp.then(in_room).flatten());
            if ink.is_none() {
                // It goes by where its input ends (one that repeats its edges, one that
                // wraps around), or by what is around: that is not cut then.
                rois[i] = input;
                ink = effect.draws_within(&params(i), from);
            }
            input = rois[i + 1];
            if let Some(to) = &mut ink {
                let all = rois[i + 1];
                *to = to.intersect(&all);
                // (Of nothing a corner, for an effect after it that draws all the same.)
                let some = match to.is_empty() {
                    true => IRect::new(all.x0, all.y0, all.x0 + 1, all.y0 + 1),
                    false => to.inflate(1),
                };
                rois[i + 1] = on_grid(some, 64).intersect(&all);
                ends = Some(rois[i + 1]);
            }
        }
        let mut needed = needed;
        for (i, (effect, _)) in effects.iter().enumerate().rev() {
            needed = needed.intersect(&rois[i + 1]);
            if needed.is_empty() {
                break;
            }
            rois[i + 1] = needed;
            if i > 0 {
                needed = effect.required_input(&params(i), needed, inputs[i]);
            }
        }
        (ink, ends.filter(|_| ink.is_some()))
    }

    /// Whether the picture `layer` has after `effects` is worth keeping and never changes:
    /// nothing in it does ([`RenderLayer::pace`]), and no effect goes by the time itself or
    /// looks at other layers.
    #[inline(never)]
    fn stays(
        &self,
        layer: &RenderLayer,
        effects: &[(Arc<dyn Effect>, RenderEffect)],
        frame: &EffectFrame,
    ) -> bool {
        // (Beside a mask's edge a millionth is left, by where it begins to be drawn: too
        // much where 32 bits go on with it.)
        if layer.pace != bae_anim::Pace::Still
            || !self.clamp && !layer.masks.is_empty()
            || effects.is_empty() && !matches!(layer.content, LayerContent::Comp(_))
            || in_parts(effects).is_none()
        {
            return false;
        }
        let still = |(e, i): &(Arc<dyn Effect>, _)| {
            let params = frame.params(i);
            !e.varies_with_time(&params) && e.layer_dependencies(&params).is_empty()
        };
        effects.iter().all(still)
            && match &layer.content {
                LayerContent::Comp(c) => !layer.continuous && !self.varies(c),
                _ => true,
            }
    }

    /// Whether an effect in `comp` goes by the time itself.
    fn varies(&self, comp: &RenderComp) -> bool {
        comp.layers.iter().any(|l| {
            let by_itself = |e: &RenderEffect| {
                let effect = self.effects.get(&e.effect).filter(|_| e.enabled);
                effect.is_some_and(|effect| effect.varies_with_time(&EffectParams::new(e)))
            };
            l.effects.iter().any(by_itself)
                || matches!(&l.content, LayerContent::Comp(c) if self.varies(c))
        })
    }

    /// Whether the picture `layer` has after `effects`, which is made of `content`, stays
    /// the same while what shows of it moves ([`SourceResolver::is_still`]).
    fn is_still(
        &mut self,
        layer: &RenderLayer,
        effects: &[(Arc<dyn Effect>, RenderEffect)],
        frame: &EffectFrame,
        scale: f64,
        shown: IRect,
        content: impl FnOnce(&mut FxHasher, &EffectLibrary),
    ) -> bool {
        if effects.is_empty() {
            return false;
        }
        let mut h = FxHasher::default();
        content(&mut h, self.effects);
        scale.to_bits().hash(&mut h);
        let varies = |(e, i): &(Arc<dyn Effect>, _)| e.varies_with_time(&frame.params(i));
        if effects.iter().any(varies) {
            frame.comp_time.hash(&mut h);
        }
        self.sources.is_still(&layer.path, h.finish(), shown)
    }

    /// Effect node `node`, which would cover `whole` if it were not cut.
    fn cut_from(&mut self, node: NodeId, whole: IRect) -> NodeId {
        if self.nodes[node.index()].rect != whole {
            self.uncut.insert(node, whole);
        }
        node
    }

    /// Where a layer behind matte `m` can show at all; `None`: anywhere.
    fn shows_through(&self, m: MatteRef) -> Option<IRect> {
        let cut = !self.whole_layers && !self.entire && !m.mode.is_inverted();
        cut.then(|| self.drawn.get(&m.node).copied()).flatten()
    }

    // ---- Adjustment layers ---------------------------------------------------

    /// Adjustment layer `index` of `comp` applied to the layers below it
    /// (`below`, drawn into a composite covering `canvas`). Returns the ops
    /// that replace `below`: one draw of the adjusted backdrop.
    ///
    /// The effects see the backdrop in comp space (AE renders adjustment
    /// effects on the comp-sized composite below; outside the comp it is
    /// transparent). Without enabled effects the layer changes nothing.
    /// `opaque`: all of the canvas has an alpha of 1 in `below`.
    #[allow(clippy::too_many_arguments)]
    fn adjustment(
        &mut self,
        comp: &RenderComp,
        index: usize,
        canvas: IRect,
        scale: f64,
        depth: usize,
        below: Vec<LayerOp>,
        opaque: bool,
    ) -> Result<Vec<LayerOp>, RenderError> {
        self.owned(comp, index, depth, |b| {
            b.plan_adjustment(comp, index, canvas, scale, depth, below, opaque)
        })
    }

    /// `rect` and as much around it as the effects of the adjustment layers
    /// read for its pixels: the layers below them are drawn that far.
    #[inline(never)]
    fn adjusted_region(
        &mut self,
        comp: &RenderComp,
        first_layer: usize,
        rect: IRect,
        scale: f64,
    ) -> IRect {
        let domain = units(&comp.rect(), scale);
        let mut region = rect;
        // From the top of the stack down.
        for layer in &comp.layers[first_layer..] {
            if region.is_empty() || region.union(&domain) == region {
                break;
            }
            if !(layer.adjustment && layer.visible && layer.active) || layer.opacity <= 0.0 {
                continue;
            }
            let effects = self.plan_effects(layer);
            let (_, regions, _) = self.adjustment_regions(comp, layer, &effects, region, scale);
            region = region.union(&regions[0].intersect(&domain));
        }
        region
    }

    /// Where adjustment layer `layer` and its masks are, in the units of `domain`, the comp.
    fn adjusted_box(&mut self, layer: &RenderLayer, domain: IRect, scale: f64) -> IRect {
        if layer.matrix_3d.is_some() || !layer.motion_samples.is_empty() {
            return domain;
        }
        // (Without its effects a layer nobody sees is none.)
        let skipped = self.skip_effects_of.replace(layer.path.clone());
        let content = self.plan_content(layer, false);
        self.skip_effects_of = skipped;
        let rect = match content {
            Ok(Some(Content::Solid { rect, .. } | Content::Fill { rect, .. })) => rect,
            Ok(Some(Content::Source(source, _) | Content::Mix(source, _))) => {
                source.bounds().to_rect()
            }
            Ok(Some(Content::Comp(inner))) => inner.rect(),
            _ => return domain,
        };
        let masks = MaskStack::new(&layer.masks);
        let rect = match masks.and_then(|m| m.support(mask_unit(layer, scale))) {
            Some(support) => crate::mask::intersect(&rect, &support),
            None => rect,
        };
        let placed = rect.transformed_bounds(&layer.transform);
        units(&placed, scale).intersect(&domain)
    }

    /// What each effect of adjustment layer `layer` has to cover for the pixels
    /// of `canvas`: `[i]` is the input of effect `i`, the last one `canvas`. And all that
    /// effect `i` sees where that is less than the comp
    /// ([`Effect::sees_only_what_it_draws`]).
    fn adjustment_regions(
        &mut self,
        comp: &RenderComp,
        layer: &RenderLayer,
        effects: &[(Arc<dyn Effect>, RenderEffect)],
        canvas: IRect,
        scale: f64,
    ) -> (EffectFrame, Vec<IRect>, Vec<Option<IRect>>) {
        let comp_px = comp.rect();
        let domain = units(&comp_px, scale);
        let frame = EffectFrame {
            time: layer.time,
            comp_time: comp.time,
            layer_start_time: layer.start_time,
            layer_time_scale: layer.time_scale,
            layer_in: layer.in_point,
            layer_out: layer.out_point,
            layer_adjustment: layer.adjustment,
            asked: Some(canvas.intersect(&domain)),
            asked_then: None,
            layer_draft: layer.draft(),
            layer_pixel_aspect: layer.pixel_aspect,
            layer_duration: layer.duration,
            layer_3d: layer.matrix_3d.is_some(),
            first_of_solid: None,
            input_opaque: false,
            input_all: None,
            transition: layer.transition.as_ref().map(|t| t.at),
            hidden_colors: false,
            input_rect: None,
            layer_kind: crate::effect::LayerKind::of(&layer.content),
            comp_background: comp.background,
            scale: 1.0 / scale,
            layer_bounds: comp_px.round_out(),
            frame_rate: comp.frame_rate,
            time_step: comp.frame_rate.frame_duration(),
            linear: self.linear,
            gamma_22: self.gamma_22,
            ocio: self.ocio,
            purpose: self.purpose,
            float: !self.clamp,
            input: crate::Store::Cut,
            whole: false,
            sixteen_bpc: self.sixteen_bpc,
            shutter: comp.shutter,
            motion_blur: !layer.motion_samples.is_empty(),
        };
        // Needed regions, backwards from the canvas through the effects.
        let mut rois = vec![canvas; effects.len() + 1];
        let only = |i: usize| effects[i].0.sees_only_what_it_draws(&effects[i].1);
        let mut asked = match (0..effects.len()).any(only) {
            true => self.adjusted_box(layer, domain, scale),
            false => domain,
        };
        let mut sees = vec![None; effects.len()];
        for i in (0..effects.len()).rev() {
            let effect = &effects[i].0;
            sees[i] = only(i).then_some(asked);
            let all = sees[i].unwrap_or(domain);
            let table = effect
                .uses_comp_layers()
                .then(|| self.scene_for(comp, effect.as_ref()));
            let (keys, document) = self.effect_keys(&*effects[i].0, &effects[i].1);
            let facts = self.comp_facts(&*effects[i].0, &comp.path);
            let params = EffectParams {
                comp_layers: table.as_deref().unwrap_or(&[]),
                comp_table: table.as_ref(),
                parameter_keys: &keys,
                document,
                comp: facts.as_deref(),
                input_all: Some(all),
                ..frame.params(&effects[i].1)
            };
            let paths = effect_paths(&*effects[i].0, &params, comp, layer);
            let params = EffectParams {
                mask_paths: &paths,
                ..params
            };
            if effects[i].0.full_surface() {
                rois[i + 1] = domain;
            }
            rois[i] = effects[i].0.required_input(&params, rois[i + 1], all);
            if sees[i].is_none() && asked != domain {
                asked = effects[i].0.required_input(&params, asked, domain);
            }
        }
        (frame, rois, sees)
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn plan_adjustment(
        &mut self,
        comp: &RenderComp,
        index: usize,
        canvas: IRect,
        scale: f64,
        depth: usize,
        below: Vec<LayerOp>,
        opaque: bool,
    ) -> Result<Vec<LayerOp>, RenderError> {
        let layer = &comp.layers[index];
        let effects = self.plan_effects(layer);
        if effects.is_empty() || canvas.is_empty() || layer.opacity <= 0.0 {
            return Ok(below);
        }
        // Stencils and silhouettes do nothing on an adjustment layer; one that dissolves is
        // there or not in each pixel (AE 26.2.1).
        let (mode, dissolves) = match layer.blend_mode {
            BlendMode::StencilAlpha
            | BlendMode::StencilLuma
            | BlendMode::SilhouetteAlpha
            | BlendMode::SilhouetteLuma => return Ok(below),
            BlendMode::Dissolve | BlendMode::DancingDissolve => (BlendMode::Normal, true),
            mode => (mode, false),
        };
        // Coverage: the layer's own pixels through its transform, masks,
        // matte and opacity, without its effects.
        self.skip_effects_of = Some(layer.path.clone());
        let mut visiting = vec![index];
        let coverage = self.layer_op(comp, index, canvas, scale, depth, &mut visiting);
        self.skip_effects_of = None;
        let coverage = match coverage? {
            // No pixels of its own (no source): the whole comp.
            None if matches!(layer.content, LayerContent::None) => None,
            // Its pixels miss the canvas: nothing to adjust here.
            None => return Ok(below),
            Some(op) if covers(&op, canvas, scale) => None,
            Some(mut op) => {
                if !dissolves {
                    op.blend = BlendMode::Normal;
                }
                op.preserve_transparency = false;
                Some(op)
            }
        };

        let domain = units(&comp.rect(), scale);
        let (frame, mut rois, sees) = self.adjustment_regions(comp, layer, &effects, canvas, scale);
        let whole = rois.clone();
        let mut base_rect = rois[0].union(&canvas).intersect(&domain);
        let allowed = in_parts(&effects).is_some_and(|exact| {
            let preview = self.purpose != crate::RenderPurpose::Final;
            exact || self.clamp && self.gentle && preview
        });
        // Only where it covers anything is what its effects make of the backdrop seen, and
        // where that has nothing, neither have most effects.
        if !self.whole_layers {
            let shown = match &coverage {
                Some(op) => op.bounds.intersect(&canvas),
                None => canvas,
            };
            if shown.is_empty() {
                return Ok(below);
            }
            if allowed {
                let all = coverage.is_none()
                    || self.is_still(layer, &effects, &frame, scale, shown, |h, effects| {
                        for below in &comp.layers[index + 1..] {
                            below.hash_composite(h, Some(effects));
                        }
                        layer.effects.iter().for_each(|e| e.hash_into(h));
                    });
                let needed = if all { canvas } else { shown };
                let drawn = (below.iter()).fold(IRect::EMPTY, |r, op| r.union(&op.bounds));
                let drawn = drawn.inflate(1).intersect(&domain);
                let less = !self.entire && !self.measured && !drawn.is_empty();
                let ink = less.then_some(drawn);
                let inputs: Vec<IRect> = sees.iter().map(|s| s.unwrap_or(domain)).collect();
                let inputs = [&inputs[..]; 2];
                let (ink, _) = self.cut_effects(
                    comp, layer, &effects, &frame, inputs, needed, ink, &mut rois,
                );
                let some = on_grid(drawn, 64).intersect(&base_rect);
                if ink.is_some() && !some.is_empty() {
                    base_rect = some;
                }
            }
        }
        // What it makes, and what it leaves as it was.
        let made = rois[effects.len()].intersect(&canvas);
        let left = match &coverage {
            _ if self.measured => canvas,
            Some(_) => made.union(&base_rect.intersect(&canvas)),
            None => made,
        };
        if left.is_empty() {
            return Ok(Vec::new());
        }

        let mut h = FxHasher::default();
        "adjustment base".hash(&mut h);
        comp.hash_content(&mut h, Some(self.effects));
        index.hash(&mut h);
        base_rect.hash(&mut h);
        scale.to_bits().hash(&mut h);
        self.clamp.hash(&mut h);
        let base = self.push(Node {
            kind: NodeKind::Composite(CompositeNode {
                prim: comp.path.clone(),
                time: comp.time,
                ops: below,
                clamp: self.clamp,
            }),
            rect: base_rect,
            pixel_scale: scale,
            key: h.finish(),
            cacheable: false,
        });
        let mut over = base;
        let mut opaque = opaque && layer.effect_masks.is_empty() && canvas.contains(&base_rect);
        let mut kept = KeptColors::new(&effects, &frame);
        if let Some(last) = kept.last.filter(|_| !opaque)
            && let Some(put_back) = {
                let (effect, instance) = &effects[last];
                effect.transparency(&frame.params(instance)).reveals
            }
        {
            kept.colors =
                self.with_colors_under(comp, index + 1, layer, put_back, frame, base, depth, true)?;
            kept.masked(kept.colors.is_some());
        }
        let frames = frame.along(&effects, self.software, |e| {
            layer.effect_masks.iter().any(|(on, _)| on == e)
        });
        for (i, (effect, instance)) in effects.into_iter().enumerate() {
            if let Some(all) = sees[i] {
                over = self.cut_out(layer, over, all, scale);
                opaque = opaque && all == domain;
            }
            let frame = EffectFrame {
                input_opaque: opaque,
                input_all: Some(sees[i].unwrap_or(domain)),
                ..frames[i]
            };
            opaque = opaque && self.still_opaque(&*effect, &instance, &frame, over);
            over = self.next_effect(
                &mut kept,
                comp,
                layer,
                effect,
                instance,
                frame,
                over,
                rois[i + 1],
                scale,
                depth,
            )?;
            self.cut_from(over, whole[i + 1]);
        }
        // In another mode than Normal: what it makes of the backdrop, over the backdrop, where
        // it has something itself (AE 26.2.1).
        let mut alpha = None;
        if mode != BlendMode::Normal {
            alpha = (!opaque).then_some(over);
            over = self.blended(layer, [base, over], mode, left, scale);
        }
        let coverage = match coverage {
            None if alpha.is_none() => None,
            None => Some(MixCoverage::Weight(1.0)),
            Some(op) => {
                let mut h = FxHasher::default();
                "adjustment coverage".hash(&mut h);
                comp.hash_content(&mut h, Some(self.effects));
                index.hash(&mut h);
                left.hash(&mut h);
                scale.to_bits().hash(&mut h);
                Some(MixCoverage::Alpha(self.push(Node {
                    kind: NodeKind::Composite(CompositeNode {
                        prim: layer.path.clone(),
                        time: comp.time,
                        ops: vec![op],
                        clamp: self.clamp,
                    }),
                    rect: left,
                    pixel_scale: scale,
                    key: h.finish(),
                    cacheable: false,
                })))
            }
        };
        let out = match coverage {
            None => over,
            Some(coverage) => {
                let of = |id: NodeId| self.nodes[id.index()].key;
                let cover = match coverage {
                    MixCoverage::Alpha(id) => Some(of(id)),
                    MixCoverage::Weight(_) => None,
                };
                let key = (
                    "adjustment mix",
                    of(base),
                    of(over),
                    alpha.map(of),
                    cover,
                    left,
                );
                let key = hash_of(&key);
                self.push(Node {
                    kind: NodeKind::Mix(MixNode {
                        layer: layer.path.clone(),
                        base,
                        over,
                        alpha,
                        coverage,
                    }),
                    rect: left,
                    pixel_scale: scale,
                    key,
                    cacheable: false,
                })
            }
        };
        Ok(vec![LayerOp::canvas(layer.path.clone(), out, left, scale)])
    }

    /// `over` over `base` in `mode`, as an image of `rect`.
    fn blended(
        &mut self,
        layer: &RenderLayer,
        [base, over]: [NodeId; 2],
        mode: BlendMode,
        rect: IRect,
        scale: f64,
    ) -> NodeId {
        let draw = |id: NodeId, blend| {
            let bounds = self.nodes[id.index()].rect.intersect(&rect);
            let op = LayerOp::canvas(layer.path.clone(), id, bounds, scale);
            LayerOp { blend, ..op }
        };
        let ops = vec![draw(base, BlendMode::Normal), draw(over, mode)];
        let key = |id: NodeId| self.nodes[id.index()].key;
        let key = hash_of(&("adjustment blend", key(base), key(over), mode, rect));
        self.push(Node {
            kind: NodeKind::Composite(CompositeNode {
                prim: layer.path.clone(),
                time: layer.time,
                ops,
                clamp: self.clamp,
            }),
            rect,
            pixel_scale: scale,
            key,
            cacheable: false,
        })
    }

    /// What of `image` is in `rect`, as an image of its own.
    fn cut_out(&mut self, layer: &RenderLayer, image: NodeId, rect: IRect, scale: f64) -> NodeId {
        let node = &self.nodes[image.index()];
        let rect = node.rect.intersect(&rect);
        if rect == node.rect || rect.is_empty() {
            return image;
        }
        let key = hash_of(&("cut out", node.key, rect));
        let op = LayerOp::canvas(layer.path.clone(), image, rect, scale);
        self.push(Node {
            kind: NodeKind::Composite(CompositeNode {
                prim: layer.path.clone(),
                time: layer.time,
                ops: vec![op],
                clamp: self.clamp,
            }),
            rect,
            pixel_scale: scale,
            key,
            cacheable: false,
        })
    }

    /// A solid as an image of `roi`.
    fn fill(&mut self, color: [f32; 4], rect: Rect, roi: IRect, scale: f64) -> NodeId {
        let key = hash_of(&(
            "fill",
            color.map(f32::to_bits),
            rect_bits(&rect),
            roi,
            scale.to_bits(),
        ));
        self.push(Node {
            kind: NodeKind::Fill(FillNode { color, rect }),
            rect: roi,
            pixel_scale: scale,
            key,
            cacheable: false,
        })
    }

    /// The frame of the effects of `layer`, whose content has `layer_bounds`.
    fn effect_frame(
        &self,
        comp: &RenderComp,
        layer: &RenderLayer,
        layer_bounds: IRect,
        scale: f64,
    ) -> EffectFrame {
        EffectFrame {
            time: layer.time,
            comp_time: comp.time,
            layer_start_time: layer.start_time,
            layer_time_scale: layer.time_scale,
            layer_in: layer.in_point,
            layer_out: layer.out_point,
            layer_adjustment: layer.adjustment,
            asked: None,
            asked_then: None,
            layer_draft: layer.draft(),
            layer_pixel_aspect: layer.pixel_aspect,
            layer_duration: layer.duration,
            layer_3d: layer.matrix_3d.is_some(),
            first_of_solid: None,
            input_opaque: false,
            input_all: None,
            transition: layer.transition.as_ref().map(|t| t.at),
            hidden_colors: false,
            input_rect: None,
            layer_kind: crate::effect::LayerKind::of(&layer.content),
            comp_background: comp.background,
            scale: 1.0 / scale,
            layer_bounds,
            frame_rate: comp.frame_rate,
            time_step: comp.frame_rate.frame_duration(),
            linear: self.linear,
            gamma_22: self.gamma_22,
            ocio: self.ocio,
            purpose: self.purpose,
            float: !self.clamp,
            input: crate::Store::Cut,
            whole: false,
            sixteen_bpc: self.sixteen_bpc,
            shutter: comp.shutter,
            motion_blur: !layer.motion_samples.is_empty(),
        }
    }

    /// Whether all that `effect` makes of `input`, which is opaque all over, is too.
    fn still_opaque(
        &self,
        effect: &dyn Effect,
        instance: &RenderEffect,
        frame: &EffectFrame,
        input: NodeId,
    ) -> bool {
        let rect = self.nodes[input.index()].rect;
        effect.keeps_opaque(instance) && effect.output_bounds(&frame.params(instance), rect) == rect
    }

    /// [`Self::effect_node`] of the next effect of a layer, whose input has the
    /// colours an effect before it made transparent if it reveals them.
    #[allow(clippy::too_many_arguments)]
    fn next_effect(
        &mut self,
        kept: &mut KeptColors,
        comp: &RenderComp,
        layer: &RenderLayer,
        effect: Arc<dyn Effect>,
        instance: RenderEffect,
        frame: EffectFrame,
        input: NodeId,
        rect: IRect,
        scale: f64,
        depth: usize,
    ) -> Result<NodeId, RenderError> {
        if kept.left == 0 {
            return self.effect_node(
                comp, layer, effect, instance, frame, input, rect, scale, depth,
            );
        }
        kept.left -= 1;
        let transparency = effect.transparency(&frame.params(&instance));
        let seen = match (transparency.reveals, kept.colors) {
            (Some(put_back), Some(colors)) => {
                self.with_colors(layer, put_back, frame, input, colors, scale, false)
            }
            _ => input,
        };
        let mut apply = |on| {
            self.effect_node(
                comp,
                layer,
                effect.clone(),
                instance.clone(),
                frame,
                on,
                rect,
                scale,
                depth,
            )
        };
        let node = apply(seen)?;
        kept.colors = match (transparency.colors, kept.colors) {
            _ if kept.left == 0 => None,
            (Colors::Kept, colors) => Some(colors.unwrap_or(input)),
            (Colors::PerPixel, Some(colors)) => Some(apply(colors)?),
            _ => None,
        };
        Ok(node)
    }

    /// `input` with the colours of `colors` where it is transparent; `opaque`: all colours
    /// there are, and no alpha (what goes on to effects that change them: 8 bits round the
    /// trace of alpha away that carries them otherwise).
    #[allow(clippy::too_many_arguments)]
    fn with_colors(
        &mut self,
        layer: &RenderLayer,
        put_back: Arc<dyn Effect>,
        frame: EffectFrame,
        input: NodeId,
        colors: NodeId,
        scale: f64,
        opaque: bool,
    ) -> NodeId {
        let rect = self.nodes[input.index()].rect;
        let whole = self.uncut.get(&input).copied().unwrap_or(rect);
        let settings = hash_of(&("kept colours", whole, scale.to_bits(), opaque));
        let node = |id: NodeId| self.nodes[id.index()].key;
        let key = hash_of(&(settings, rect, node(input), node(colors)));
        let instance = RenderEffect {
            path: layer.path.clone(),
            effect: put_back.def().match_name.clone(),
            enabled: true,
            params: opaque
                .then_some((1, Value::Bool(true)))
                .into_iter()
                .collect(),
        };
        let node = self.push(Node {
            kind: NodeKind::Effect(Box::new(EffectNode {
                settings,
                aligned_layer_roi: false,
                layer: layer.path.clone(),
                effect: put_back,
                instance,
                scene: None,
                comp_layers: None,
                comp_facts: None,
                frame,
                input,
                layers: vec![(
                    LayerDependency::source(layer.path.clone(), layer.time),
                    colors,
                )],
                masks: Vec::new(),
                samples: None,
                pictures: usize::MAX,
                part: None,
            })),
            rect,
            pixel_scale: scale,
            key,
            cacheable: false,
        });
        self.cut_from(node, whole)
    }

    /// One effect of `layer` applied to `input`, covering `rect`, with the
    /// layer and mask images it reads planned before it.
    #[allow(clippy::too_many_arguments)]
    fn effect_node(
        &mut self,
        comp: &RenderComp,
        layer: &RenderLayer,
        effect: Arc<dyn Effect>,
        instance: RenderEffect,
        frame: EffectFrame,
        input: NodeId,
        rect: IRect,
        scale: f64,
        depth: usize,
    ) -> Result<NodeId, RenderError> {
        let mut h = FxHasher::default();
        "effect".hash(&mut h);
        let planned = &self.nodes[input.index()];
        let frame = EffectFrame {
            input_rect: (planned.pixel_scale == scale).then_some(planned.rect),
            ..frame
        };
        let (parameter_keys, document) = self.effect_keys(&*effect, &instance);
        instance.path.hash(&mut h);
        crate::input::hash_value(&Value::String(instance.effect.clone()), &mut h);
        for (id, value) in &instance.params {
            id.hash(&mut h);
            crate::input::hash_value(value, &mut h);
        }
        frame.layer_bounds.hash(&mut h);
        // Where all of the layer is asked for the effect makes the same picture
        // wherever the layer goes.
        if let Some(asked) = frame.asked
            && !asked.contains(&units(&frame.layer_bounds.to_rect(), scale))
        {
            asked.hash(&mut h);
        }
        // Only the rendered comp's own effects at its time see the times
        // that come next (not those of other times or nested comps).
        let ahead = match &self.ahead {
            Some((path, time, next)) if *path == comp.path && *time == comp.time => next.clone(),
            _ => Vec::new(),
        };
        for keys in parameter_keys.iter() {
            keys.hash_into(&mut h);
        }
        let params = EffectParams {
            ahead: &ahead,
            parameter_keys: &parameter_keys,
            document,
            ..frame.params(&instance)
        };
        self.traced |= effect.traces_inputs();
        let comp_layers = effect
            .uses_comp_layers()
            .then(|| self.scene_for(comp, effect.as_ref()));
        if let Some(table) = &comp_layers {
            self.table_hash(table).hash(&mut h);
        }
        let comp_facts = self.comp_facts(&*effect, &comp.path);
        if let Some(facts) = &comp_facts {
            facts.hash_into(&mut h);
        }
        let params = EffectParams {
            comp_layers: comp_layers.as_deref().unwrap_or(&[]),
            comp_table: comp_layers.as_ref(),
            comp: comp_facts.as_deref(),
            ..params
        };
        let scene = effect.uses_scene(&params).then(|| {
            let world = layer_world(layer);
            let projection = comp
                .view_camera()
                .plane_homography(&world, DVec2::new(comp.width.into(), comp.height.into()));
            let light = comp.lights.first().map(|light| {
                let local = world
                    .inverse()
                    .transform_point3(light.position())
                    .to_array();
                let color = light.color.map(|v| v * light.intensity * 0.01);
                (local, color)
            });
            projection.to_cols_array().map(f64::to_bits).hash(&mut h);
            if let Some((position, color)) = light {
                position.map(f64::to_bits).hash(&mut h);
                color.map(f32::to_bits).hash(&mut h);
            }
            let in_scope = |light: &&crate::light::Light| {
                light.scope_below.is_none_or(|index| {
                    comp.layers
                        .iter()
                        .skip(index + 1)
                        .any(|l| l.path == layer.path)
                })
            };
            let layer_light = comp.lights.iter().find(in_scope).copied();
            let lights: Vec<_> = if effect.scene_lights(&params) {
                comp.lights.iter().filter(in_scope).copied().collect()
            } else {
                Vec::new()
            };
            for light in &lights {
                crate::input::hash_light(light, &mut h);
            }
            world.to_cols_array().map(f64::to_bits).hash(&mut h);
            [comp.width, comp.height].hash(&mut h);
            for v in layer.transform.to_cols_array() {
                v.to_bits().hash(&mut h);
            }
            crate::input::hash_camera(&comp.camera, &mut h);
            crate::input::hash_camera(&comp.default_camera, &mut h);
            if let Some(light) = &layer_light {
                crate::input::hash_light(light, &mut h);
            }
            Box::new(crate::effect::EffectScene {
                projection,
                light,
                camera: comp.camera,
                default_camera: comp.default_camera,
                size: [comp.width, comp.height],
                placement: layer.transform,
                layer_light,
                world,
                lights,
            })
        });
        let mut tracks = Vec::new();
        let mut parameter_samples = Vec::new();
        if let Some(frames) = self.frames.as_mut() {
            for &id in effect.integrated_parameters() {
                if let Some(track) = frames.scalar_track(&instance.path, id, &frame) {
                    (id, track.fingerprint()).hash(&mut h);
                    tracks.push((id, track));
                }
            }
            let params = EffectParams {
                tracks: &tracks,
                ..params
            };
            parameter_samples = self.parameter_samples(&*effect, &instance, &frame, &params);
            for sample in &parameter_samples {
                sample.time.hash(&mut h);
                for (id, value) in &sample.values {
                    id.hash(&mut h);
                    crate::input::hash_value(value, &mut h);
                }
            }
            self.time_dependent |= !parameter_samples.is_empty() || !tracks.is_empty();
        }
        let params = EffectParams {
            parameter_samples: &parameter_samples,
            tracks: &tracks,
            ..params
        };
        let paths = effect_paths(&*effect, &params, comp, layer);
        let params = EffectParams {
            mask_paths: &paths,
            ..params
        };
        let mut layers = Vec::new();
        let pictures = self.pictures(frame.layer_bounds, scale);
        let with_scene = EffectParams {
            scene: scene.as_deref(),
            pictures,
            ..params
        };
        let dependencies = effect.layer_dependencies(&with_scene);
        // Effects may vary with time on their own (noise evolution, wiggle);
        // the others render the same picture at every time their parameters
        // and input stay the same (one cached image for all those frames).
        // (A plug-in is asked, which has to be told all of this.)
        let (varies, own) = effect.kept_by(&with_scene);
        frame.hash_into(varies, &mut h);
        own.hash(&mut h);
        let region = (dependencies.len() == 1 && effect.accepts_aligned_layer_roi())
            .then_some((frame.layer_bounds, rect));
        let mut aligned_layer_roi = false;
        let at_once = effect
            .layers_at_once(&with_scene)
            .filter(|n| (1..dependencies.len()).contains(n));
        let parts = at_once.map_or(0, |n| (dependencies.len() - 1) / n);
        let mut part = None;
        for (number, dep) in dependencies.into_iter().enumerate() {
            // The pictures of a part are planned right before it, and given back after.
            if let Some(n) = at_once
                && number > 0
                && number % n == 0
            {
                let this = NodePart {
                    index: number / n - 1,
                    last: false,
                    before: part,
                };
                let settings = hash_of(&("part", h.clone().finish(), this.index));
                let mut key = FxHasher::default();
                (settings, rect).hash(&mut key);
                let node = |id: NodeId| self.nodes[id.index()].key;
                let read = layers.iter().map(|(_, id): &(_, NodeId)| *id);
                for id in [input].into_iter().chain(part).chain(read) {
                    node(id).hash(&mut key);
                }
                part = Some(self.push(Node {
                    kind: NodeKind::Effect(Box::new(EffectNode {
                        settings,
                        scene: None,
                        comp_layers: None,
                        comp_facts: None,
                        layer: layer.path.clone(),
                        effect: effect.clone(),
                        instance: instance.clone(),
                        frame,
                        input,
                        layers: std::mem::take(&mut layers),
                        aligned_layer_roi: false,
                        masks: Vec::new(),
                        samples: None,
                        pictures,
                        part: Some(this),
                    })),
                    rect,
                    pixel_scale: scale,
                    key: key.finish(),
                    cacheable: false,
                }));
            }
            if let Some((mut node, cropped)) =
                self.layer_input(comp, &dep, Some(&layer.path), region, scale, depth)?
            {
                if let Some(put_back) = effect.sees_colors_under()
                    && dep.stage == LayerStage::Source
                    && dep.time == comp.time
                    && let Some(LayerContent::Comp(nested)) =
                        (comp.layers.iter().find(|l| l.path == dep.layer)).map(|l| &l.content)
                {
                    let nested = nested.clone();
                    let seen = self.with_colors_under(
                        &nested, 0, layer, put_back, frame, node, depth, false,
                    )?;
                    seen.is_some().hash(&mut h);
                    node = seen.unwrap_or(node);
                }
                aligned_layer_roi = cropped;
                cropped.hash(&mut h);
                dep.hash(&mut h);
                layers.push((dep, node));
            }
        }
        let comes = layer.transition.as_ref().and_then(|t| t.comes.clone());
        if let Some(comes) = comes.filter(|_| effect.is_transition()) {
            let all = units(&comes.rect(), scale);
            let node = self.gently(false, |b| b.composite(&comes, all, scale, depth + 1, true))?;
            let dep = LayerDependency::comes();
            dep.hash(&mut h);
            layers.push((dep, node));
        }
        let mut masks = Vec::new();
        for select in effect.mask_dependencies(&params) {
            if let Some(node) = self.mask_input(comp, layer, &select, frame.layer_bounds, scale) {
                select.hash(&mut h);
                masks.push((select, node));
            }
        }
        for mask in &paths {
            mask.hash_into(&mut h);
        }
        let mut history = Vec::new();
        // With a scene, the comp at each time too.
        let mut history_at = Vec::new();
        let asks_of_layers =
            effect.uses_comp_layers() && effect.layer_detail() >= LayerDetail::Facts;
        let starts = effect.starts_ahead(&with_scene);
        let read = layers.len();
        let mut next = Vec::new();
        let depends = self.time_dependent;
        for (time, dep) in starts {
            let node = match self.input_then(comp, layer, &instance.path, time, scale, depth)? {
                Some(node) => node,
                None => self
                    .layer_input(comp, &dep, Some(&layer.path), None, scale, depth)?
                    .map(|(node, _)| node),
            };
            if let Some(node) = node {
                layers.push((dep, node));
                next.push(time);
            }
        }
        // (Those are other pictures.)
        self.time_dependent = depends;
        let samples = effect.parameter_sample_times(&params).into_iter();
        let samples = samples.map(|t| (t, true));
        for (time, counts) in samples.chain(next.into_iter().map(|t| (t, false))) {
            let (sample, at) = if time == comp.time {
                let at = scene.as_ref().map(|s| crate::effect::AtTime {
                    world: s.world,
                    asked: frame.asked,
                    layers: None,
                    masks: Vec::new(),
                });
                (Some(instance.clone()), at)
            } else {
                self.time_dependent |= counts;
                match self.frames.as_mut() {
                    Some(_) if scene.is_some() => match self.then(&comp.path, time, None)? {
                        Some(then) => {
                            // (What a frame reads of other times is not told of the layers.)
                            let tells = asks_of_layers && !counts;
                            let layers = tells.then(|| self.scene_for(&then, &*effect));
                            let find = then.layers.iter().find(|l| l.path == layer.path);
                            let on = |l: &RenderLayer| {
                                let mut effects = l.effects.iter();
                                effects.find(|fx| fx.path == instance.path).cloned()
                            };
                            let at = find.map(|l| crate::effect::AtTime {
                                world: layer_world(l),
                                asked: match frame.asked_then {
                                    Some(asked) => asked.at(&then, l, scale),
                                    None => frame.asked,
                                },
                                layers,
                                masks: match counts {
                                    true => Vec::new(),
                                    false => effect_paths(&*effect, &params, &then, l),
                                },
                            });
                            (find.and_then(on), at)
                        }
                        None => (None, None),
                    },
                    Some(frames) => (
                        frames.effect_at(&comp.path, &layer.path, &instance.path, time)?,
                        None,
                    ),
                    None => (None, None),
                }
            };
            if let Some(sample) = sample {
                if counts {
                    time.hash(&mut h);
                    sample.hash_into(&mut h);
                }
                history.push((time, sample));
                if let Some(at) = at {
                    if counts {
                        at.world.to_cols_array().map(f64::to_bits).hash(&mut h);
                    }
                    history_at.push(at);
                }
            }
        }
        let moments = self.moments(comp, layer, &*effect, &params, &mut h)?;
        let masks_move = !paths.is_empty()
            && effect.uses_comp_layers()
            && (self.frames.as_ref()).is_some_and(|f| paths.iter().any(|m| f.moves(&m.path)));
        let samples = (!paths.is_empty()
            || !history.is_empty()
            || !moments.is_empty()
            || !parameter_samples.is_empty()
            || !tracks.is_empty()
            || !ahead.is_empty()
            || !parameter_keys.is_empty()
            || document != 0)
            .then(|| {
                Box::new(EffectSamples {
                    paths,
                    history,
                    history_at,
                    moments,
                    masks_move,
                    parameter_samples,
                    parameter_keys,
                    document,
                    tracks,
                    ahead,
                    starts: layers.len() - read,
                })
            });
        let limit = layer
            .effect_masks
            .iter()
            .find(|(effect, _)| *effect == instance.path)
            .map(|(_, mask)| RenderMask {
                mode: crate::blend::MaskMode::Add,
                ..mask.clone()
            });
        let settings = h.finish();
        rect.hash(&mut h);
        let read = layers[..read].iter().map(|(_, n)| n);
        for id in [input]
            .iter()
            .chain(&part)
            .chain(read)
            .chain(masks.iter().map(|(_, n)| n))
        {
            self.nodes[id.index()].key.hash(&mut h);
        }
        let node = self.push(Node {
            kind: NodeKind::Effect(Box::new(EffectNode {
                settings,
                scene,
                comp_layers,
                comp_facts,
                layer: layer.path.clone(),
                effect,
                instance,
                frame,
                input,
                layers,
                aligned_layer_roi,
                masks,
                samples,
                pictures,
                part: at_once.map(|_| NodePart {
                    index: parts,
                    last: true,
                    before: part,
                }),
            })),
            rect,
            pixel_scale: scale,
            key: h.finish(),
            cacheable: true,
        });
        // Compositing Options > Masks: the effect's result inside the mask,
        // its input outside (AE 26.2.1, tests/aep t30).
        let Some(mut limit) = limit else {
            return Ok(node);
        };
        let Some(coverage) = self.coverage(
            comp,
            layer,
            std::slice::from_mut(&mut limit),
            frame.layer_bounds,
            scale,
        ) else {
            return Ok(node);
        };
        let base_rect = self.nodes[input.index()].rect;
        let mix_rect = IRect::new(
            rect.x0.min(base_rect.x0),
            rect.y0.min(base_rect.y0),
            rect.x1.max(base_rect.x1),
            rect.y1.max(base_rect.y1),
        );
        let key = hash_of(&(
            "effect mask mix",
            self.nodes[input.index()].key,
            self.nodes[node.index()].key,
            self.nodes[coverage.index()].key,
            mix_rect,
        ));
        Ok(self.push(Node {
            kind: NodeKind::Mix(MixNode {
                layer: layer.path.clone(),
                base: input,
                over: node,
                alpha: None,
                coverage: MixCoverage::Alpha(coverage),
            }),
            rect: mix_rect,
            pixel_scale: scale,
            key,
            cacheable: false,
        }))
    }

    /// How many pictures of a layer an effect may ask for at once: they show
    /// all of it ([`Self::layer_image`]), also when only a tile is drawn.
    fn pictures(&self, layer_bounds: IRect, scale: f64) -> usize {
        let all = units(&layer_bounds.to_rect(), scale);
        let texel = if self.float_output { 16 } else { 8 };
        crate::effect::pictures_that_fit(u64::from(all.width()) * u64::from(all.height()) * texel)
    }

    /// What `effect` of `layer`, whose effects are planned, will get at `time`, planned as
    /// it will be then: in as many pixels, and as much of the layer. (`None`: it is drawn
    /// in some other way than [`Self::plan_layer`]'s.)
    fn input_then(
        &mut self,
        comp: &RenderComp,
        layer: &RenderLayer,
        effect: &PrimPath,
        time: Time,
        scale: f64,
        depth: usize,
    ) -> Result<Option<Option<NodeId>>, RenderError> {
        let Some(drawing) = self.drawing.clone().filter(|d| d.layer == layer.path) else {
            return Ok(None);
        };
        if self.frames.is_none() {
            return Ok(None);
        }
        let Some(then) = self.then(&comp.path, time, None)? else {
            return Ok(Some(None));
        };
        let index = then.layers.iter().position(|l| l.path == layer.path);
        let shows = |l: &RenderLayer| l.active && (l.visible || drawing.cut.is_some());
        let Some(index) = index.filter(|i| shows(&then.layers[*i])) else {
            return Ok(Some(None));
        };
        let canvas = match drawing.cut {
            Some(cut) => cut.and_then(|cut| cut.at(&then, scale)),
            None => Some(drawing.canvas),
        };
        let Some(canvas) = canvas else {
            return Ok(Some(None));
        };
        let mut visiting = drawing.visiting;
        let outer = self.until.replace((effect.clone(), None));
        // (Where the layer is then makes the picture of this time's no larger. What else
        // planning changes on the way it puts back itself.)
        let reach = self.reach;
        let planned = self.plan_layer(
            &then,
            index,
            canvas,
            scale,
            depth,
            &mut visiting,
            drawing.pass,
        );
        let until = std::mem::replace(&mut self.until, outer);
        self.reach = reach;
        planned?;
        Ok(Some(until.and_then(|(_, gets)| gets)))
    }

    /// The comp `path` at `time`, which many effects of a frame may read: evaluated once.
    /// `beyond`: with this layer going on outside its in and out points.
    fn then(
        &mut self,
        path: &PrimPath,
        time: Time,
        beyond: Option<&PrimPath>,
    ) -> Result<Option<Arc<RenderComp>>, RenderError> {
        let Some(frames) = self.frames.as_mut() else {
            return Ok(None);
        };
        let same =
            |(of, _): &(OtherComp, _)| of.1 == time && of.0 == *path && of.2.as_ref() == beyond;
        if let Some(at) = self.others.iter().rposition(same) {
            self.others[at..].rotate_left(1);
            return Ok(self.others.last().and_then(|(_, comp)| comp.clone()));
        }
        let comp = match beyond {
            Some(layer) => frames.comp_beyond(path, time, layer)?,
            None => frames.comp_at(path, time)?,
        };
        let comp = comp.map(Arc::new);
        if self.others.len() == OTHERS_KEPT {
            let (_, gone) = self.others.remove(0);
            // (Another comp may come to be where it was.)
            if let Some(gone) = gone {
                (self.composites).retain(|of, _| !std::ptr::eq(of.comp, &*gone));
            }
        }
        let of = (path.clone(), time, beyond.cloned());
        self.others.push((of, comp.clone()));
        Ok(comp)
    }

    /// `comp` at the time of `dep`, as an effect that reads that layer has it: its own layer
    /// goes on outside its in and out points.
    fn comp_for(
        &mut self,
        dep: &LayerDependency,
        comp: &RenderComp,
    ) -> Result<Option<Arc<RenderComp>>, RenderError> {
        let time = dep.time;
        let own = matches!(dep.stage, LayerStage::BeforeEffect { .. });
        if !own {
            return self.then(&comp.path, time, None);
        }
        // Within them it is as in the whole comp. That is taken where it is there already, and
        // for an adjustment layer, which is all that is below it.
        let layer = comp.layers.iter().find(|l| l.path == dep.layer);
        let within = layer.is_some_and(|l| l.in_point <= time && time < l.out_point);
        let whole = |(of, _): &(OtherComp, _)| of.1 == time && of.0 == comp.path && of.2.is_none();
        if within && (layer.is_some_and(|l| l.adjustment) || self.others.iter().any(whole)) {
            let then = self.then(&comp.path, time, None)?;
            let shows = |then: &Arc<RenderComp>| {
                let mut layers = then.layers.iter();
                layers.any(|l| l.path == dep.layer && l.active)
            };
            if then.as_ref().is_some_and(shows) {
                return Ok(then);
            }
        }
        self.then(&comp.path, time, Some(&dep.layer))
    }

    /// The image `dep` asks for: the layer at that comp time (another frame
    /// through [`CompFrames`]), at the requested stage, in its layer space.
    /// `by`: the layer whose effect reads it, which may see a pre-comp layer
    /// with its own Essential Properties ([`RenderLayer::read_precomps`]).
    fn layer_input(
        &mut self,
        comp: &RenderComp,
        dep: &LayerDependency,
        by: Option<&PrimPath>,
        region: Option<(IRect, IRect)>,
        scale: f64,
        depth: usize,
    ) -> Result<Option<(NodeId, bool)>, RenderError> {
        self.gently(false, |b| {
            b.plan_layer_input(comp, dep, by, region, scale, depth)
        })
    }

    /// `comp` again, with what is in its layer `layer`, which was left out ([`RenderLayer::unseen`]).
    fn with_unseen(
        &mut self,
        comp: &RenderComp,
        layer: &PrimPath,
    ) -> Result<Option<RenderComp>, RenderError> {
        match self.frames.as_mut() {
            Some(frames) => frames.comp_beyond(&comp.path, comp.time, layer),
            None => Ok(None),
        }
    }

    fn plan_layer_input(
        &mut self,
        comp: &RenderComp,
        dep: &LayerDependency,
        by: Option<&PrimPath>,
        region: Option<(IRect, IRect)>,
        scale: f64,
        depth: usize,
    ) -> Result<Option<(NodeId, bool)>, RenderError> {
        let (other, beyond);
        let at = if dep.time == comp.time {
            // An effect reads a layer before its in point and after its out point too: its
            // source goes on there (AE 26.2.1).
            let over = by.is_some() && {
                let mut layers = comp.layers.iter();
                layers.any(|l| l.path == dep.layer && !l.active)
            };
            let found = match over {
                true => self.then(&comp.path, dep.time, Some(&dep.layer))?,
                false => None,
            };
            match found {
                Some(found) => {
                    beyond = found;
                    &beyond
                }
                None => comp,
            }
        } else {
            let found = self.comp_for(dep, comp)?;
            let Some(found) = found else {
                self.warn(format!(
                    "{}: other frames are not available here",
                    dep.layer
                ));
                return Ok(None);
            };
            self.time_dependent = true;
            other = found;
            &other
        };
        // Left out as nobody sees it, and here is somebody who does (an AE plug-in that asked
        // for it by its number).
        let whole;
        let at = match at.layers.iter().any(|l| l.unseen && l.path == dep.layer) {
            true => {
                whole = self.with_unseen(at, &dep.layer)?;
                whole.as_ref().unwrap_or(at)
            }
            false => at,
        };
        let Some(mut layer) = at.layers.iter().find(|l| l.path == dep.layer) else {
            return Ok(None);
        };
        let read;
        if let LayerContent::Comp(_) = &layer.content
            && let Some(nested) = by
                .and_then(|by| at.layers.iter().find(|l| l.path == *by))
                .and_then(|by| by.read_precomps.iter().find(|(l, _)| *l == dep.layer))
                .map(|(_, nested)| nested.clone())
        {
            read = RenderLayer {
                content: LayerContent::Comp(nested),
                ..layer.clone()
            };
            layer = &read;
        }
        let null;
        if by.is_some()
            && let Some(content) = &layer.read_as
        {
            null = RenderLayer {
                content: (**content).clone(),
                ..layer.clone()
            };
            layer = &null;
        }
        // An adjustment layer set to itself is what is below it, whatever the menu says
        // (AE 26.2.1).
        let below = by == Some(&dep.layer)
            && layer.adjustment
            && matches!(
                dep.stage,
                LayerStage::Source | LayerStage::Masks | LayerStage::EffectsAndMasks
            );
        // Resolve Essential Properties first. A matching crop then shares the
        // ordinary precomp node, even when a different layer requested it.
        if let Some((bounds, roi)) = region
            && !below
            && dep.stage == LayerStage::Source
            && let LayerContent::Comp(nested) = &layer.content
            && scale == 1.0
            && bounds == units(&nested.rect(), scale)
            && bounds != roi
            && bounds.contains(&roi)
            && !roi.is_empty()
        {
            let id = self.composited(nested, Some(nested), 0, roi, scale, depth + 1, true)?;
            return Ok(Some((id, true)));
        }
        // (An adjustment layer is what is below it, while it is there.)
        let there = layer.in_point <= at.time && at.time < layer.out_point;
        if matches!(dep.stage, LayerStage::BeforeEffect { .. })
            && (!layer.active || layer.adjustment && !there)
        {
            return Ok(None);
        }
        let mut stage = dep.stage.clone();
        if below {
            let Some(first) = layer.effects.first() else {
                return Ok(None);
            };
            stage = LayerStage::BeforeEffect {
                effect: first.path.clone(),
                native_motion_blur: true,
            };
        } else if stage == LayerStage::EffectsAndMasks && by.is_some() && layer.adjustment {
            // Its effects are for what is below it (AE 26.2.1).
            stage = LayerStage::Masks;
        }
        let whole = matches!(stage, LayerStage::EffectsAndMasks | LayerStage::Rendered);
        // The effect's own layer, or one that reads that back with its effects, comes
        // without effects, from whichever of them the loop is looked at (AE 26.2.1).
        let looped = stage == LayerStage::EffectsAndMasks
            && by.is_some_and(|by| reads(&at.layers, &dep.layer, by));
        if whole && (looped || self.resolving.contains(&dep.layer)) {
            self.warn(format!(
                "{}: circular layer reference, using the layer with its masks",
                dep.layer
            ));
            stage = LayerStage::Masks;
        }
        let native = self.native_motion_blur;
        self.native_motion_blur &= !matches!(
            stage,
            LayerStage::BeforeEffect {
                native_motion_blur: false,
                ..
            }
        );
        // An effect gets text and shapes where they are in the comp, also without
        // masks and effects, and before and after their time (AE 26.2.1).
        let source = stage == LayerStage::Source;
        let bare = match stage {
            LayerStage::Source | LayerStage::Masks => true,
            LayerStage::EffectsAndMasks => layer.effects.is_empty(),
            LayerStage::Rendered | LayerStage::BeforeEffect { .. } => false,
        };
        let placed;
        let at = if by.is_some() && bare && comp_space_effects(layer) {
            stage = LayerStage::Rendered;
            placed = as_read(at, &dep.layer, source);
            &placed
        } else {
            at
        };
        let layer = match at.layers.iter().find(|l| l.path == dep.layer) {
            Some(own) if stage == LayerStage::Rendered => own,
            _ => layer,
        };
        let result = self.layer_image(at, layer, stage, scale, depth);
        self.native_motion_blur = native;
        Ok(result?.map(|id| (id, false)))
    }

    /// `layer`'s pixels in its layer space at `stage` (its source, with masks,
    /// with masks and effects); `None` when it has none.
    fn layer_image(
        &mut self,
        comp: &RenderComp,
        layer: &RenderLayer,
        stage: LayerStage,
        scale: f64,
        depth: usize,
    ) -> Result<Option<NodeId>, RenderError> {
        let backdrop = layer.adjustment && matches!(stage, LayerStage::BeforeEffect { .. });
        // The evaluated layer in this comp already includes its parent's
        // transform at the requested time. Source-only checkouts stay local.
        let vector = !backdrop
            && comp_space_effects(layer)
            && (matches!(
                stage,
                LayerStage::BeforeEffect { .. } | LayerStage::Rendered
            ) || (stage == LayerStage::EffectsAndMasks && !layer.effects.is_empty()));
        let (content_rect, mut node) = if backdrop {
            let index = comp
                .layers
                .iter()
                .position(|l| l.path == layer.path)
                .expect("layer of comp");
            let rect = comp.rect();
            (
                rect,
                self.composited(
                    comp,
                    None,
                    index + 1,
                    units(&rect, scale),
                    scale,
                    depth + 1,
                    false,
                )?,
            )
        } else {
            let Some(content) = self.plan_content(layer, vector)? else {
                return Ok(None);
            };
            let content_rect = match &content {
                Content::VectorSurface => comp.rect(),
                Content::Solid { rect, .. } | Content::Fill { rect, .. } => *rect,
                Content::Source(src, _) | Content::Mix(src, _) => src.bounds().to_rect(),
                Content::Comp(c) => c.rect(),
            };
            let roi = units(&content_rect, scale);
            let node = match content {
                Content::VectorSurface => {
                    let index = comp
                        .layers
                        .iter()
                        .position(|l| l.path == layer.path)
                        .expect("layer of comp");
                    self.vector_input(comp, index, roi, scale, depth)?
                }
                Content::Solid { color, rect } | Content::Fill { color, rect } => self.push(Node {
                    kind: NodeKind::Fill(FillNode { color, rect }),
                    rect: roi,
                    pixel_scale: scale,
                    key: hash_of(&(
                        "fill",
                        color.map(f32::to_bits),
                        rect_bits(&rect),
                        roi,
                        scale.to_bits(),
                    )),
                    cacheable: false,
                }),
                Content::Source(source, time) => {
                    self.effect_source(layer, &source, time, roi, scale)
                }
                Content::Mix(source, frames) => {
                    self.mix(layer, &frames, roi, scale, content_rect, |b, time| {
                        b.effect_source(layer, &source, time, roi, scale)
                    })
                }
                Content::Comp(nested) => {
                    self.composited(&nested, Some(&nested), 0, roi, scale, depth + 1, true)?
                }
            };
            (content_rect, node)
        };
        let roi = units(&content_rect, scale);
        if !backdrop
            && !vector
            && stage != LayerStage::Source
            && let Some(stack) = MaskStack::new(&layer.masks)
        {
            let mask = self.mask(layer, &stack, roi, scale, true, content_rect, 1.0 / scale);
            if let OpInput::Image(id) =
                self.masked(layer, OpInput::Image(node), mask, roi, scale, content_rect)
            {
                node = id;
            }
        }
        let effect_count = match stage {
            LayerStage::EffectsAndMasks | LayerStage::Rendered => layer.effects.len(),
            LayerStage::BeforeEffect { effect: path, .. } => layer
                .effects
                .iter()
                .position(|e| e.path == path)
                .unwrap_or(0),
            _ => 0,
        };
        if effect_count != 0 {
            let effects = self.plan_effect_prefix(layer, effect_count);
            let frame = self.effect_frame(comp, layer, content_rect.round_out(), scale);
            let mut rect = roi;
            self.resolving.push(layer.path.clone());
            let mut kept = KeptColors::new(&effects, &frame);
            let frames = frame.along(&effects, self.software, |e| {
                layer.effect_masks.iter().any(|(on, _)| on == e)
            });
            for ((effect, instance), frame) in effects.into_iter().zip(frames) {
                let table = effect
                    .uses_comp_layers()
                    .then(|| self.scene_for(comp, effect.as_ref()));
                let (keys, document) = self.effect_keys(&*effect, &instance);
                let facts = self.comp_facts(&*effect, &comp.path);
                let params = EffectParams {
                    comp_layers: table.as_deref().unwrap_or(&[]),
                    comp_table: table.as_ref(),
                    parameter_keys: &keys,
                    document,
                    comp: facts.as_deref(),
                    ..frame.params(&instance)
                };
                let paths = effect_paths(&*effect, &params, comp, layer);
                let params = EffectParams {
                    mask_paths: &paths,
                    ..params
                };
                rect = effect.output_bounds(&params, rect);
                let next = self.next_effect(
                    &mut kept, comp, layer, effect, instance, frame, node, rect, scale, depth,
                );
                match next {
                    Ok(next) => node = next,
                    Err(e) => {
                        self.resolving.pop();
                        return Err(e);
                    }
                }
            }
            self.resolving.pop();
        }
        Ok(Some(node))
    }

    /// The coverage of `select` masks of `layer` as a layer-space image
    /// (alpha), over its content bounds `bounds` (full-resolution pixels).
    fn mask_input(
        &mut self,
        comp: &RenderComp,
        layer: &RenderLayer,
        select: &MaskSelect,
        bounds: IRect,
        scale: f64,
    ) -> Option<NodeId> {
        let mut picked: Vec<RenderMask> = match select {
            MaskSelect::All => layer.masks.clone(),
            MaskSelect::One(path) => layer
                .masks
                .iter()
                .filter(|m| m.path == *path)
                .map(|m| RenderMask {
                    mode: crate::blend::MaskMode::Add,
                    ..m.clone()
                })
                .collect(),
        };
        self.coverage(comp, layer, &mut picked, bounds, scale)
    }

    /// The coverage of the selected masks as an effect-space image (alpha)
    /// over `bounds` (full-resolution pixels); `None` when they cover it all.
    fn coverage(
        &mut self,
        comp: &RenderComp,
        layer: &RenderLayer,
        picked: &mut [RenderMask],
        bounds: IRect,
        scale: f64,
    ) -> Option<NodeId> {
        let roi = units(&bounds.to_rect(), scale);
        let mut transform = DAffine2::IDENTITY;
        let placed;
        let masks = if comp_space_effects(layer) && layer.matrix_3d.is_none() {
            if let Some(paths) = placed_masks(picked, &layer.transform) {
                placed = paths;
                &placed[..]
            } else {
                // A rotated feather or non-uniform expansion has to be
                // rasterized in the layer's axes before it is placed.
                if !is_invertible(&layer.transform) {
                    return None;
                }
                transform = layer.transform;
                &picked[..]
            }
        } else {
            place_effect_masks(comp, layer, picked);
            &picked[..]
        };
        let stack = MaskStack::new(masks)?;
        let local = transform != DAffine2::IDENTITY;
        let content = if local {
            bounds.to_rect().transformed_bounds(&transform.inverse())
        } else {
            bounds.to_rect()
        };
        let density = source_density(&transform, scale, content.round_out());
        let mask = self.mask(
            layer,
            &stack,
            units(&content, scale),
            scale,
            !local,
            content,
            density,
        );
        let white = OpInput::Solid {
            color: [1.0; 4],
            rect: content,
        };
        match self.isolated_input(layer, white, Some(mask), transform, roi, scale, content) {
            OpInput::Image(id) => Some(id),
            OpInput::Solid { .. } => None,
        }
    }

    fn plan_content(
        &mut self,
        layer: &RenderLayer,
        vector_surface: bool,
    ) -> Result<Option<Content>, RenderError> {
        if vector_surface {
            // The inner draw resolves the provider once the effect ROI is known.
            return Ok(Some(Content::VectorSurface));
        }
        // Colour bars for an unreadable file name this layer.
        let _layer = crate::footage::drawing_layer(&layer.path);
        Ok(match &layer.content {
            LayerContent::None | LayerContent::Model(_) | LayerContent::Mesh(_) => None,
            LayerContent::Solid {
                color,
                width,
                height,
            } => {
                let has_effects = self.skip_effects_of.as_ref() != Some(&layer.path)
                    && layer.effects.iter().any(|e| {
                        e.enabled
                            && self
                                .effects
                                .get(&e.effect)
                                .is_some_and(|fx| fx.renders_pixels())
                    });
                if *width == 0 || *height == 0 || (color[3] <= 0.0 && !has_effects) {
                    return Ok(None);
                }
                let rect = Rect::from_size(f64::from(*width), f64::from(*height));
                Some(if has_effects {
                    Content::Fill {
                        color: *color,
                        rect,
                    }
                } else {
                    Content::Solid {
                        color: *color,
                        rect,
                    }
                })
            }
            LayerContent::Footage(footage) => {
                match match self.sources.footage(&with_hidden(footage, &self.hiding)) {
                    // The bars' name waits for the fonts: drawn again when ready.
                    Err(error) if error.is_warming_up() => {
                        self.incomplete = true;
                        return Ok(None);
                    }
                    result => result?,
                }
                .map(|source| {
                    // A proxy is drawn at the item's size.
                    match footage.size.filter(|_| footage.proxy_of.is_some()) {
                        Some(size) => std::sync::Arc::new(crate::source::ScaledSource {
                            inner: source,
                            size,
                        })
                            as std::sync::Arc<dyn crate::source::LayerSource>,
                        None => source,
                    }
                }) {
                    Some(source) => Some(match (footage.blend, source.frame_rate()) {
                        (Some(blend), Some(rate)) => {
                            if blend.pixel_motion {
                                if let Some(interpolator) = self.effects.frame_interpolator() {
                                    let time = footage.source_time;
                                    let source = frame_blend::pixel_motion(
                                        source,
                                        interpolator,
                                        &layer.path,
                                        time,
                                        rate,
                                    );
                                    return Ok(Some(Content::Source(source, time)));
                                }
                                self.warn(format!(
                                "{}: Pixel Motion frame blending is not available yet; Frame Mix is used",
                                layer.path
                            ));
                            }
                            let frames = frame_blend::weights(
                                footage.source_time,
                                blend.span,
                                rate,
                                footage.pass,
                            );
                            match frames.as_slice() {
                                [(time, _)] => Content::Source(source, *time),
                                _ => Content::Mix(source, frames),
                            }
                        }
                        _ => Content::Source(source, footage.source_time),
                    }),
                    None => {
                        self.warn(format!(
                            "{}: footage {} is missing",
                            layer.path,
                            footage.file.as_deref().map_or_else(
                                || footage.asset.to_string(),
                                |p| p.display().to_string()
                            )
                        ));
                        None
                    }
                }
            }
            LayerContent::Comp(nested) => {
                if nested.width == 0 || nested.height == 0 {
                    return Ok(None);
                }
                Some(Content::Comp(nested.clone()))
            }
            LayerContent::Custom(custom) => match self.sources.custom(custom) {
                Ok(source) => {
                    self.incomplete |= source.unfinished();
                    Some(Content::Source(source, layer.time))
                }
                // Drawn again when it is ready (the frame is not kept).
                Err(error) if error.is_warming_up() => {
                    self.incomplete = true;
                    None
                }
                Err(error) => {
                    self.warn(format!("{}: {error}", layer.path));
                    None
                }
            },
        })
    }

    /// The comp at the times the effect asks for ([`Effect::scene_times`]).
    fn moments(
        &mut self,
        comp: &RenderComp,
        layer: &RenderLayer,
        effect: &dyn Effect,
        params: &EffectParams<'_>,
        h: &mut FxHasher,
    ) -> Result<Vec<crate::effect::Moment>, RenderError> {
        if !effect.uses_comp_layers() {
            return Ok(Vec::new());
        }
        let mut moments = Vec::new();
        for time in effect.scene_times(params) {
            let Some(frames) = self.frames.as_mut() else {
                break;
            };
            self.time_dependent = true;
            let Some(then) = frames.comp_at(&comp.path, time)? else {
                continue;
            };
            let own = then.layers.iter().find(|l| l.path == layer.path);
            let masks = own.map_or(Vec::new(), |l| effect_paths(effect, params, &then, l));
            let layers = self.scene_for(&then, effect);
            time.hash(h);
            hash_scene_layers(&layers, h);
            masks.iter().for_each(|m| m.hash_into(h));
            moments.push(crate::effect::Moment {
                time,
                layers,
                masks,
            });
        }
        Ok(moments)
    }

    /// An effect's own animated controls at the times it asks for
    /// ([`Effect::parameter_times`]).
    fn parameter_samples(
        &mut self,
        effect: &dyn Effect,
        instance: &RenderEffect,
        frame: &EffectFrame,
        params: &EffectParams<'_>,
    ) -> Vec<crate::effect::ParameterSample> {
        let Some(frames) = self.frames.as_mut() else {
            return Vec::new();
        };
        if !frames.animated_controls(&instance.path, effect.parameter_ids()) {
            return Vec::new();
        }
        let times = effect.parameter_times(params);
        if times.is_empty() {
            return Vec::new();
        }
        let key = (instance.path.clone(), times);
        if let Some(samples) = self.sampled.get(&key) {
            return samples.clone();
        }
        let samples = frames.parameters_at(instance, effect.parameter_ids(), frame, &key.1);
        self.sampled.insert(key, samples.clone());
        samples
    }

    /// An effect's controls' keyframes and the document state, when it
    /// reads them ([`Effect::parameter_keys`]).
    fn effect_keys(
        &mut self,
        effect: &dyn Effect,
        instance: &RenderEffect,
    ) -> (Arc<[crate::effect::ParameterKeys]>, u64) {
        let Some(frames) = self.frames.as_ref().filter(|_| effect.parameter_keys()) else {
            return (Arc::from([]), 0);
        };
        let document = frames.document();
        if let Some(keys) = self.keyed.get(&instance.path) {
            return (keys.clone(), document);
        }
        let keys: Arc<[_]> = frames
            .parameter_keys(&instance.path, effect.parameter_ids())
            .into();
        self.keyed.insert(instance.path.clone(), keys.clone());
        (keys, document)
    }

    /// [`Self::scene_table`] with as much as `effect` reads of it.
    fn scene_for(
        &mut self,
        comp: &RenderComp,
        effect: &dyn Effect,
    ) -> Arc<[crate::effect::SceneLayer]> {
        let detail = effect.layer_detail();
        let table = self.scene_table(comp, detail);
        let shows_comp = |l: &crate::effect::SceneLayer| {
            let source = l.facts.as_ref().and_then(|f| f.source.as_ref());
            source.is_some_and(|s| s.kind == "comp")
        };
        if !effect.listens() || !table.iter().any(shows_comp) {
            return table;
        }
        let key = (comp.path.clone(), comp.time, detail);
        if let Some(table) = self.heard.get(&key) {
            return table.clone();
        }
        let mut layers = table.to_vec();
        if let Some(frames) = self.frames.as_deref() {
            for l in layers.iter_mut().filter(|l| shows_comp(l)) {
                l.comp_sound = comp_sound(frames, &l.path);
            }
        }
        let table: Arc<[_]> = layers.into();
        self.heard.insert(key, table.clone());
        table
    }

    /// What `table`, one of [`Self::scene_for`], says as a number: every effect that looks at
    /// the comp asks for it. (The tables stay as long as the numbers.)
    fn table_hash(&mut self, table: &Arc<[crate::effect::SceneLayer]>) -> u64 {
        *(self.table_hashes.entry(table.as_ptr())).or_insert_with(|| {
            let mut h = FxHasher::default();
            hash_scene_layers(table, &mut h);
            h.finish()
        })
    }

    /// `comp`'s layers with their properties, for effects that read them.
    fn scene_table(
        &mut self,
        comp: &RenderComp,
        detail: LayerDetail,
    ) -> Arc<[crate::effect::SceneLayer]> {
        let key = (comp.path.clone(), comp.time, detail);
        if let Some(table) = self.tables.get(&key) {
            return table.clone();
        }
        let mut layers = scene_layers(comp, self.frames.as_deref(), detail);
        if detail >= LayerDetail::Keys
            && let Some(frames) = self.frames.as_deref_mut()
        {
            for l in &mut layers {
                for p in &mut l.properties {
                    if let Some(e) = &mut p.expression {
                        e.value = frames.expressed(&l.path, p.attr, comp.time);
                    }
                }
            }
        }
        if detail >= LayerDetail::Trees {
            for (l, layer) in layers.iter_mut().zip(&comp.layers) {
                if let crate::input::LayerContent::Custom(c) = &layer.content
                    && c.provider == crate::anim::TEXT_PROVIDER
                {
                    l.text_outlines = self.sources.paths(c);
                }
                let whole = match layer.unseen {
                    true => self.with_unseen(comp, &layer.path).ok().flatten(),
                    false => None,
                };
                let layer = whole
                    .as_ref()
                    .and_then(|comp| comp.layers.iter().find(|l| l.path == layer.path))
                    .unwrap_or(layer);
                if let crate::input::LayerContent::Comp(inner) = &layer.content {
                    let facts = self.frames.as_ref().and_then(|f| f.comp_facts(&inner.path));
                    l.nested = facts.map(|comp| {
                        Arc::new(crate::effect::NestedScene {
                            comp: Arc::new(comp),
                            time: inner.time,
                            layers: self.scene_table(inner, detail),
                        })
                    });
                }
            }
        }
        let table: Arc<[_]> = layers.into();
        self.tables.insert(key, table.clone());
        table
    }

    /// The settings of `comp` for an effect that looks at the comp
    /// ([`Effect::uses_comp_layers`]).
    fn comp_facts(
        &mut self,
        effect: &dyn Effect,
        comp: &PrimPath,
    ) -> Option<Arc<crate::effect::CompFacts>> {
        if !effect.uses_comp_layers() {
            return None;
        }
        if let Some(facts) = self.comps.get(comp) {
            return facts.clone();
        }
        let facts = self.frames.as_ref()?.comp_facts(comp).map(Arc::new);
        self.comps.insert(comp.clone(), facts.clone());
        facts
    }

    fn plan_effects(&mut self, layer: &RenderLayer) -> Vec<(Arc<dyn Effect>, RenderEffect)> {
        self.plan_effect_prefix(layer, layer.effects.len())
    }

    fn plan_effect_prefix(
        &mut self,
        layer: &RenderLayer,
        count: usize,
    ) -> Vec<(Arc<dyn Effect>, RenderEffect)> {
        let mut out = Vec::new();
        if self.skip_effects_of.as_ref() == Some(&layer.path) {
            return out;
        }
        if layer.transition.is_some() {
            // One BAE does not have is a dissolve.
            let instance = layer.effects.iter().take(count);
            out.extend(instance.filter_map(|e| {
                let own = self.effects.transition(&e.effect);
                let effect = own.or_else(|| self.effects.transition(DISSOLVE))?;
                Some((effect.clone(), e.clone()))
            }));
            return out;
        }
        for instance in layer.effects.iter().take(count).filter(|e| e.enabled) {
            match self.effects.get(&instance.effect) {
                Some(effect) if effect.renders_pixels() => {
                    let frames = self.frames.as_ref();
                    let mut keys = |ids: &[u32]| match frames {
                        Some(f) if f.animated_controls(&instance.path, ids) => {
                            f.parameter_keys(&instance.path, ids)
                        }
                        _ => Vec::new(),
                    };
                    let alias = effect.resolve_alias_by_keys(instance, &mut keys);
                    out.push(alias.unwrap_or_else(|| (effect.clone(), instance.clone())));
                }
                Some(_) => {}
                // AE draws nothing for a pseudo effect (controls defined in XML).
                None if bae_model::effect::is_pseudo(&instance.effect)
                    || bae_model::effect::left_out(&instance.effect).is_some() => {}
                None => self.warn(format!(
                    "{}: effect `{}` is not available, skipped",
                    layer.path, instance.effect
                )),
            }
        }
        out
    }
}

/// What a transition BAE does not have looks like: Premiere's plainest.
const DISSOLVE: &str = "ADBE Cross Dissolve New";

/// The colours of a layer under what its masks and effects made transparent, as
/// far as an effect after them reveals them ([`crate::effect::Transparency`]).
struct KeptColors {
    /// The last effect that reveals some.
    last: Option<usize>,
    /// An effect before it leaves some under transparent pixels.
    hidden: bool,
    /// How many effects there are up to it: after that, and in nearly every
    /// layer from the start, there is nothing to keep.
    left: usize,
    /// The image that has them, where it is not the effects' own.
    colors: Option<NodeId>,
}

impl KeptColors {
    fn new(effects: &[(Arc<dyn Effect>, RenderEffect)], frame: &EffectFrame) -> Self {
        let of = |(effect, instance): &(Arc<dyn Effect>, RenderEffect)| {
            effect.transparency(&frame.params(instance))
        };
        let last = effects.iter().rposition(|e| of(e).reveals.is_some());
        let before = &effects[..last.unwrap_or(0)];
        let mut kept = Self {
            last,
            hidden: before.iter().any(|e| of(e).colors == Colors::Kept),
            left: 0,
            colors: None,
        };
        kept.masked(false);
        kept
    }

    /// Whether masks have left some under transparent pixels too.
    fn masked(&mut self, masked: bool) {
        let last = self.last.filter(|_| masked || self.hidden);
        self.left = last.map_or(0, |last| last + 1);
    }
}

/// Whether `op` (an adjustment layer's coverage draw) is fully opaque over all
/// of `canvas` (composite texels at `scale`): an opaque solid, no mask or
/// matte, full opacity, and an axis-aligned transform whose image of the solid
/// contains the canvas. The mix is skipped then.
fn covers(op: &LayerOp, canvas: IRect, scale: f64) -> bool {
    let OpInput::Solid { color, rect } = &op.input else {
        return false;
    };
    if color[3] < 1.0
        || op.opacity < 1.0
        || op.mask.is_some()
        || op.matte.is_some()
        || op.projection.is_some()
        || op.motion.is_some()
        || op.lighting.is_some()
        || !op.clips.is_empty()
    {
        return false;
    }
    let t = op.transform;
    if t.matrix2.x_axis.y.abs() > 1e-9 || t.matrix2.y_axis.x.abs() > 1e-9 {
        return false;
    }
    let image = rect.transformed_bounds(&t);
    let need = canvas.to_rect();
    image.x0 <= need.x0 * scale
        && image.y0 <= need.y0 * scale
        && image.x1 >= need.x1 * scale
        && image.y1 >= need.y1 * scale
}

/// The least of its size a layer may be shown at for its effects to be cut: smaller ones
/// are averaged over cells of many texels.
const LEAST_DETAIL: f64 = 1.0 / 16.0;

/// Whether each of `effects` draws a part of its picture as in the whole one: to the last
/// bit (`true`, [`Effect::same_in_parts`]), or but for rounding that nothing after it makes
/// jump (`false`, [`Effect::near_in_parts`]).
fn in_parts(effects: &[(Arc<dyn Effect>, RenderEffect)]) -> Option<bool> {
    let mut exact = true;
    for (e, _) in effects {
        let whole = e.uses_comp_layers() || e.full_surface();
        if whole || !exact && !e.is_smooth() {
            return None;
        }
        if !e.same_in_parts() {
            if !e.near_in_parts() {
                return None;
            }
            exact = false;
        }
    }
    Some(exact)
}

/// `rect` out to the next lines `cell` texels apart, 64 or a multiple of that: effects that
/// go through smaller copies have the same cells then as in the whole picture, and a
/// picture that grows and shrinks a little from frame to frame keeps its size.
fn on_grid(rect: IRect, cell: i32) -> IRect {
    let (down, up) = (
        |v: i32| v.div_euclid(cell) * cell,
        |v: i32| -(-v).div_euclid(cell) * cell,
    );
    IRect::new(down(rect.x0), down(rect.y0), up(rect.x1), up(rect.y1))
}

/// How many texels `transform` moves by, when it moves by whole ones and does nothing
/// else: each texel of a picture is then one of what it is drawn on.
fn whole_texels(transform: &DAffine2, scale: f64) -> Option<[i32; 2]> {
    let by = (transform.translation / scale).round();
    (transform.matrix2 == glam::DMat2::IDENTITY && transform.translation == by * scale)
        .then_some([by.x as i32, by.y as i32])
}

/// Texels per layer pixel a source should deliver: the layer's magnification on
/// screen (resolution × scale through the transform and parents), so vector and
/// text layers rasterize at their final size like AE's continuous rasterization.
/// Clamped to [1/64, 16] and to the GPU texture limit for `roi`.
pub fn source_density(transform: &DAffine2, resolution_scale: f64, roi: IRect) -> f64 {
    let to_texels = scale_affine(1.0 / resolution_scale) * *transform;
    clamp_density(
        crate::geom::axis_scales(&to_texels).max_element(),
        resolution_scale,
        roi,
    )
}

/// Sources up to this many texels are rendered whole (see the source node).
const WHOLE_SOURCE_TEXELS: f64 = 2048.0 * 2048.0;
const MAX_SOURCE_SIDE: f64 = 8192.0;
/// A canvas that crops nothing.
const EVERYWHERE: IRect = IRect::new(-1 << 29, -1 << 29, 1 << 29, 1 << 29);
/// The most texels a layer that casts a shadow is drawn at for it.
const SHADOW_TEXELS: f64 = 4096.0 * 4096.0;

/// `density` (texels per layer pixel) made usable: finite, within [1/64, 16]
/// and within the GPU texture limit for `roi` (layer pixels). Snapped to
/// 1/4096 so a layer that only turns asks for the same density every frame
/// (and its source can reuse the image it rendered).
fn clamp_density(mut density: f64, resolution_scale: f64, roi: IRect) -> f64 {
    if !density.is_finite() || density <= 0.0 {
        density = 1.0 / resolution_scale;
    }
    density = ((density * 4096.0).round() / 4096.0).clamp(1.0 / 64.0, 16.0);
    let largest = f64::from(roi.width().max(roi.height()).max(1));
    density.min(MAX_SOURCE_SIDE / largest)
}

/// How a layer lands in its composite (comp pixels).
enum Placement {
    /// One affine map: 2D layers, and 3D layers facing the camera squarely.
    Affine(DAffine2),
    /// Through the camera (`three_d`) and/or at several motion-blur samples.
    General {
        /// The placement at the frame time.
        frame: Homography,
        /// The placements at the shutter samples (the draw averages them).
        motion: Option<Vec<Homography>>,
        /// Seen through the camera: clipped at the near plane.
        three_d: bool,
    },
}

/// The placement of `layer` (content `content`, layer pixels) in `comp` at
/// resolution `scale`: through the camera for 3D layers, and at every
/// motion-blur sample unless the layer does not move during the shutter.
fn placement(
    comp: &RenderComp,
    layer: &RenderLayer,
    samples: &[crate::LayerSample],
    content: &Rect,
    scale: f64,
) -> Placement {
    let size = DVec2::new(f64::from(comp.width), f64::from(comp.height));
    if let Some(m) = layer.matrix_3d {
        let frame = Homography(comp.view_camera().plane_homography(&m, size));
        let motion = (!samples.is_empty())
            .then(|| {
                samples
                    .iter()
                    .enumerate()
                    .map(|(k, s)| {
                        let m = s.matrix_3d.unwrap_or(m);
                        Homography(comp.sample_camera(k).plane_homography(&m, size))
                    })
                    .collect::<Vec<_>>()
            })
            .filter(|hs| !all_equal(hs));
        // A plane facing the camera squarely projects affinely: draw it like a
        // 2D layer (pixel-identical to 2D at z = 0 through the default camera).
        if motion.is_none()
            && frame.0.row(2).z >= NEAR
            && let Some(a) = frame.as_affine()
        {
            return Placement::Affine(a);
        }
        return Placement::General {
            frame,
            motion,
            three_d: true,
        };
    }
    if samples.len() > 1 && !crate::motion::is_static(samples) {
        let transforms: Vec<DAffine2> = samples.iter().map(|s| s.transform).collect();
        let limit = comp.motion_blur.as_ref().map_or(128, |m| m.adaptive_limit);
        let dense = match layer.character {
            true => crate::motion::character_samples(&transforms, content, limit, scale),
            false => crate::motion::adaptive_samples(&transforms, content, limit, scale),
        };
        if let [once] = dense.as_slice() {
            return Placement::Affine(*once);
        }
        return Placement::General {
            frame: Homography::from_affine(&layer.transform),
            motion: Some(dense.iter().map(Homography::from_affine).collect()),
            three_d: false,
        };
    }
    Placement::Affine(layer.transform)
}

/// Where a layer covering `layer_bounds` (layer texels) lands on `canvas`, in
/// composite texels grown by the edge ramp: one target texel, or one layer
/// texel when the layer is magnified. Also the layer texels seen there, for a
/// general placement, and the magnification. `None`: out of sight.
fn placed_bounds(
    placement: &Placement,
    layer_bounds: IRect,
    canvas: IRect,
    scale: f64,
) -> Option<(IRect, Option<IRect>, f64)> {
    match placement {
        Placement::Affine(t) => {
            let to_units = scale_affine(1.0 / scale) * *t * scale_affine(scale);
            let magnification = crate::geom::axis_scales(&to_units).max_element();
            let margin = 1 + (magnification.min(1e4) / 2.0).ceil() as i32;
            let bounds = layer_bounds
                .to_rect()
                .transformed_bounds(&to_units)
                .round_out()
                .inflate(margin)
                .intersect(&canvas);
            Some((bounds, None, magnification))
        }
        Placement::General {
            frame,
            motion,
            three_d,
        } => {
            // The part of the layer in front of the camera that lands in
            // the canvas, over every placement.
            let near = if *three_d { NEAR } else { 0.0 };
            let maps = motion.as_deref().unwrap_or(std::slice::from_ref(frame));
            let (lb, cr) = (layer_bounds.to_rect(), canvas.to_rect());
            // A pixel at the canvas's edge reads what lies under all of it.
            let around = canvas.inflate(1).to_rect();
            let (mut dst, mut src, mut mag) = (None::<Rect>, None::<Rect>, 0.0f64);
            for h in maps {
                let hu = h
                    .followed_by(&scale_affine(1.0 / scale))
                    .preceded_by(&scale_affine(scale));
                let poly = hu.visible(&lb, &cr, near);
                if poly.len() < 3 {
                    continue;
                }
                dst = Some(rect_union(dst, hu.image_bounds(&poly)));
                let read = hu.visible(&lb, &around, near);
                src = Some(rect_union(src, points_bounds(&read)));
                mag = mag.max(hu.max_scale(&poly));
            }
            let (Some(dst), Some(src)) = (dst, src) else {
                return None;
            };
            let margin = 1 + (mag.min(1e4) / 2.0).ceil() as i32;
            Some((
                dst.round_out().inflate(margin).intersect(&canvas),
                Some(src.round_out().inflate(1).intersect(&layer_bounds)),
                mag,
            ))
        }
    }
}

/// Shadows inside one 3D group (AE-CMP-437): every lit layer that accepts
/// shadows gets the other layers of the group that cast shadows, when one of
/// its lights casts shadows.
fn attach_shadows(comp: &RenderComp, planned: &mut [(usize, LayerOp)], casters: &[Caster]) {
    use crate::light::{CasterPixels, ShadowCaster, ShadowMode};
    let casters: Vec<(usize, ShadowCaster)> = casters
        .iter()
        .filter_map(|c| {
            let material = &comp.layers[c.layer].material;
            Some((
                c.layer,
                ShadowCaster {
                    matrix: comp.layers[c.layer].matrix_3d?,
                    rect: c.rect,
                    opacity: c.opacity,
                    transmission: material.light_transmission,
                    pixels: match &c.input {
                        OpInput::Solid { color, .. } => CasterPixels::Solid(*color),
                        OpInput::Image(id) => CasterPixels::Image(*id),
                    },
                    shadow_color: material.shadow_color,
                    footprints: Arc::new([]),
                },
            ))
        })
        .collect();
    if casters.is_empty() {
        return;
    }
    for (index, op) in planned.iter_mut() {
        let Some(lighting) = &op.lighting else {
            continue;
        };
        if comp.layers[*index].material.accepts_shadows == ShadowMode::Off
            || !lighting.lights.iter().any(|l| l.casts_shadows)
        {
            continue;
        }
        let receiver = lighting.matrix;
        let rect = op.content;
        // Per light, where each caster's shadow can land: casters that miss
        // the receiver for every light are dropped, the rest are skipped by
        // the shader outside their footprint.
        let mine: Arc<[ShadowCaster]> = casters
            .iter()
            .filter(|(i, _)| i != index)
            .filter_map(|(_, c)| {
                let footprints: Arc<[Rect]> = lighting
                    .lights
                    .iter()
                    .map(|l| {
                        if !l.casts_shadows {
                            return Rect::new(1.0, 1.0, 0.0, 0.0);
                        }
                        match shadow_footprint(&receiver, c, l) {
                            None => Rect::new(1.0, 1.0, 0.0, 0.0),
                            Some(None) => Rect::new(f64::MIN, f64::MIN, f64::MAX, f64::MAX),
                            Some(Some(b))
                                if b.x1 <= rect.x0
                                    || b.x0 >= rect.x1
                                    || b.y1 <= rect.y0
                                    || b.y0 >= rect.y1 =>
                            {
                                Rect::new(1.0, 1.0, 0.0, 0.0)
                            }
                            Some(Some(b)) => b,
                        }
                    })
                    .collect();
                footprints
                    .iter()
                    .any(|f| !f.is_empty())
                    .then(|| ShadowCaster {
                        footprints,
                        ..c.clone()
                    })
            })
            .collect();
        if mine.is_empty() {
            continue;
        }
        op.lighting = Some(Arc::new(Lighting {
            casters: mine,
            ..(**lighting).clone()
        }));
    }
}

/// Where `caster` can throw a shadow of `light` on the receiver plane
/// `receiver`, in receiver layer pixels with the softest edge included
/// (conservative): `None` nowhere (behind the receiver as seen from the
/// light), `Some(None)` anywhere (a corner's shadow is unbounded).
fn shadow_footprint(
    receiver: &glam::DMat4,
    caster: &crate::light::ShadowCaster,
    light: &crate::light::Light,
) -> Option<Option<Rect>> {
    use crate::light::LightKind;
    use glam::DVec3;
    let Some(n) = receiver
        .x_axis
        .truncate()
        .cross(receiver.y_axis.truncate())
        .try_normalize()
    else {
        return Some(None);
    };
    let d = -n.dot(receiver.w_axis.truncate());
    let side = |p: DVec3| n.dot(p) + d;
    let light_side = match light.kind {
        LightKind::Parallel => -n.dot(light.direction()),
        _ => side(light.position()),
    };
    if light_side.abs() < 1e-9 {
        return Some(None);
    }
    // The caster grown by its softest shadow edge (diffusion plus the
    // shader's minimum softness), in its own pixels.
    let caster_px = caster.matrix.x_axis.truncate().length().max(1e-12);
    let grow = (f64::from(light.shadow_diffusion) + 8.0) / caster_px;
    let r = caster.rect;
    let grown = Rect::new(r.x0 - grow, r.y0 - grow, r.x1 + grow, r.y1 + grow);
    let corners = grown
        .corners()
        .map(|c| caster.matrix.transform_point3(c.extend(0.0)));
    // Only the part on the light's side of the receiver plane casts onto it
    // (a point on the plane shadows itself).
    let ahead = |p: DVec3| side(p) * light_side.signum();
    let mut poly: Vec<DVec3> = Vec::with_capacity(8);
    for i in 0..4 {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        let (sa, sb) = (ahead(a), ahead(b));
        if sa > 0.0 {
            poly.push(a);
        }
        if (sa > 0.0) != (sb > 0.0) {
            poly.push(a + (b - a) * (sa / (sa - sb)));
        }
    }
    if poly.is_empty() {
        // Behind the receiver (or in its plane) as seen from the light.
        return None;
    }
    let mut shadows = Vec::with_capacity(poly.len());
    for v in poly {
        let sv = side(v);
        let p = match light.kind {
            LightKind::Parallel => {
                let dir = light.direction();
                v - dir * (sv / n.dot(dir))
            }
            _ => {
                let lp = light.position();
                // At or past the light's own plane: the shadow is unbounded.
                if sv.abs() >= 0.999 * light_side.abs() {
                    return Some(None);
                }
                lp + (v - lp) * (light_side / (light_side - sv))
            }
        };
        shadows.push(p);
    }
    let to_layer = receiver.inverse();
    let pts: Vec<glam::DVec2> = shadows
        .iter()
        .map(|p| to_layer.transform_point3(*p).truncate())
        .collect();
    let b = crate::three_d::points_bounds(&pts);
    // Anti-aliasing margin.
    let pad = 2.0;
    Some(Some(Rect::new(
        b.x0 - pad,
        b.y0 - pad,
        b.x1 + pad,
        b.y1 + pad,
    )))
}

/// Whether every homography of `hs` is the same map.
fn all_equal(hs: &[Homography]) -> bool {
    let Some(first) = hs.first() else {
        return true;
    };
    let norm = first
        .0
        .to_cols_array()
        .iter()
        .fold(0.0f64, |a, v| a.max(v.abs()));
    hs.iter()
        .all(|h| h.0.abs_diff_eq(first.0, 1e-12 * norm.max(1.0)))
}

fn rect_union(a: Option<Rect>, b: Rect) -> Rect {
    match a {
        None => b,
        Some(a) => Rect::new(
            a.x0.min(b.x0),
            a.y0.min(b.y0),
            a.x1.max(b.x1),
            a.y1.max(b.y1),
        ),
    }
}

fn rect_bits(r: &Rect) -> [u64; 4] {
    [
        r.x0.to_bits(),
        r.y0.to_bits(),
        r.x1.to_bits(),
        r.y1.to_bits(),
    ]
}

pub(crate) fn hash_of(value: &impl Hash) -> u64 {
    let mut h = FxHasher::default();
    value.hash(&mut h);
    h.finish()
}

#[cfg(test)]
mod tests {
    use glam::DVec2;

    use super::*;
    use crate::input::{RenderLayer, TrackMatte};
    use crate::request::Resolution;

    fn p(s: &str) -> PrimPath {
        PrimPath::new(s).unwrap()
    }

    fn solid(name: &str, w: u32, h: u32, color: [f32; 4], pos: (f64, f64)) -> RenderLayer {
        let mut l = RenderLayer::new(
            p(&format!("/comps/main/layers/{name}")),
            LayerContent::Solid {
                color,
                width: w,
                height: h,
            },
        );
        l.transform = DAffine2::from_translation(DVec2::new(pos.0, pos.1));
        l
    }

    fn build_default(comp: &RenderComp, request: &RenderRequest) -> RenderGraph {
        build(comp, request, &mut NoSources, &EffectLibrary::new()).unwrap()
    }

    #[test]
    fn culls_layers_outside_the_roi_and_orders_bottom_first() {
        let mut comp = RenderComp::new(p("/comps/main"), 1000, 1000);
        comp.layers
            .push(solid("top", 100, 100, [1.0, 0.0, 0.0, 1.0], (0.0, 0.0)));
        comp.layers
            .push(solid("far", 100, 100, [0.0, 1.0, 0.0, 1.0], (800.0, 800.0)));
        comp.layers.push(solid(
            "bottom",
            1000,
            1000,
            [0.0, 0.0, 1.0, 1.0],
            (0.0, 0.0),
        ));
        let g = build_default(&comp, &RenderRequest::full());
        let NodeKind::Composite(c) = &g.output_node().kind else {
            panic!()
        };
        let names: Vec<_> = c.ops.iter().map(|o| o.layer.name().to_owned()).collect();
        assert_eq!(names, ["bottom", "far", "top"]);
        assert_eq!(c.ops[2].bounds, IRect::new(0, 0, 102, 102));

        let roi = RenderRequest {
            roi: Some(IRect::new(0, 0, 200, 200)),
            ..RenderRequest::full()
        };
        let g = build_default(&comp, &roi);
        assert_eq!(g.output_node().rect, IRect::new(0, 0, 200, 200));
        let NodeKind::Composite(c) = &g.output_node().kind else {
            panic!()
        };
        assert_eq!(c.ops.len(), 2, "the far layer is culled");
    }

    #[test]
    fn half_resolution_scales_rects() {
        let mut comp = RenderComp::new(p("/comps/main"), 1920, 1080);
        comp.layers
            .push(solid("a", 200, 100, [1.0; 4], (100.0, 100.0)));
        let req = RenderRequest {
            resolution: Resolution::Half,
            ..RenderRequest::full()
        };
        let g = build_default(&comp, &req);
        assert_eq!(g.output_node().rect, IRect::new(0, 0, 960, 540));
        assert_eq!(g.output_node().pixel_scale, 2.0);
        let NodeKind::Composite(c) = &g.output_node().kind else {
            panic!()
        };
        assert_eq!(c.ops[0].bounds, IRect::new(48, 48, 152, 102));
    }

    #[test]
    fn nested_comp_gets_inverse_mapped_roi() {
        let mut inner = RenderComp::new(p("/comps/inner"), 1000, 1000);
        inner
            .layers
            .push(solid("i", 1000, 1000, [1.0; 4], (0.0, 0.0)));
        let mut comp = RenderComp::new(p("/comps/main"), 500, 500);
        let mut pre = RenderLayer::new(
            p("/comps/main/layers/pre"),
            LayerContent::Comp(Arc::new(inner)),
        );
        // Inner comp placed at (-250, -250): only its [250, 750) square is visible.
        pre.transform = DAffine2::from_translation(DVec2::new(-250.0, -250.0));
        comp.layers.push(pre);
        let g = build_default(&comp, &RenderRequest::full());
        assert_eq!(g.nodes.len(), 2);
        let inner_node = &g.nodes[0];
        assert!(matches!(inner_node.kind, NodeKind::Composite(_)));
        assert!(inner_node.cacheable);
        assert_eq!(inner_node.rect, IRect::new(249, 249, 751, 751));
        assert_eq!(g.use_counts(), vec![1, 0]);
    }

    #[test]
    fn track_matte_plans_and_culls() {
        let mut comp = RenderComp::new(p("/comps/main"), 1000, 1000);
        // Layer 0 is the matte (eye off), layer 1 uses it.
        let mut matte = solid("matte", 100, 100, [1.0; 4], (0.0, 0.0));
        matte.visible = false;
        comp.layers.push(matte);
        let mut fill = solid("fill", 1000, 1000, [1.0, 0.0, 0.0, 1.0], (0.0, 0.0));
        fill.track_matte = Some(TrackMatte {
            layer: 0,
            mode: TrackMatteMode::Alpha,
        });
        comp.layers.push(fill);
        let g = build_default(&comp, &RenderRequest::full());
        let NodeKind::Composite(c) = &g.output_node().kind else {
            panic!()
        };
        assert_eq!(c.ops.len(), 1, "the matte layer itself is hidden");
        let m = c.ops[0].matte.expect("matte");
        assert_eq!(g.node(m.node).rect, IRect::new(0, 0, 102, 102));

        // Matte outside the frame: the matted layer disappears (alpha) …
        comp.layers[0].transform = DAffine2::from_translation(DVec2::new(5000.0, 0.0));
        let g = build_default(&comp, &RenderRequest::full());
        assert_eq!(g.draw_count(), 0);
        // … or is fully visible without a matte (inverted).
        comp.layers[1].track_matte = Some(TrackMatte {
            layer: 0,
            mode: TrackMatteMode::AlphaInverted,
        });
        let g = build_default(&comp, &RenderRequest::full());
        assert_eq!(g.draw_count(), 1);
        let NodeKind::Composite(c) = &g.output_node().kind else {
            panic!()
        };
        assert!(c.ops[0].matte.is_none());

        // Cycles are detected, not followed.
        comp.layers[0].track_matte = Some(TrackMatte {
            layer: 1,
            mode: TrackMatteMode::Alpha,
        });
        comp.layers[0].transform = DAffine2::IDENTITY;
        comp.layers[1].track_matte = Some(TrackMatte {
            layer: 0,
            mode: TrackMatteMode::Alpha,
        });
        let g = build_default(&comp, &RenderRequest::full());
        assert!(g.warnings.iter().any(|w| w.contains("cycle")));
    }

    #[test]
    fn source_density_follows_magnification() {
        let roi = IRect::new(0, 0, 100, 100);
        let t = DAffine2::from_scale(DVec2::new(4.0, 2.0));
        assert_eq!(source_density(&t, 1.0, roi), 4.0);
        assert_eq!(source_density(&t, 2.0, roi), 2.0, "half resolution");
        let r = DAffine2::from_angle(0.7) * DAffine2::from_scale(DVec2::splat(0.5));
        assert!((source_density(&r, 1.0, roi) - 0.5).abs() < 1e-12);
        assert_eq!(
            source_density(&DAffine2::from_scale(DVec2::splat(100.0)), 1.0, roi),
            16.0
        );
        assert_eq!(
            source_density(
                &DAffine2::from_scale(DVec2::splat(8.0)),
                1.0,
                IRect::new(0, 0, 4096, 10)
            ),
            2.0,
            "texture limit"
        );
    }

    #[test]
    fn hard_mix_reaches_compositor() {
        let mut comp = RenderComp::new(p("/comps/main"), 100, 100);
        let mut l = solid("a", 10, 10, [1.0; 4], (0.0, 0.0));
        l.blend_mode = BlendMode::HardMix;
        comp.layers.push(l);
        let g = build_default(&comp, &RenderRequest::full());
        let NodeKind::Composite(c) = &g.output_node().kind else {
            panic!()
        };
        assert_eq!(c.ops[0].blend, BlendMode::HardMix);
        assert!(g.warnings.is_empty());
    }

    #[test]
    fn keys_are_stable_and_parameter_sensitive() {
        // A nested comp's node key follows its content (identical pre-comp
        // instances share a node); the root's only has to be stable.
        let mut inner = RenderComp::new(p("/comps/inner"), 50, 50);
        inner.layers.push(solid("a", 10, 10, [1.0; 4], (0.0, 0.0)));
        let nested_key = |inner: &RenderComp| {
            let mut comp = RenderComp::new(p("/comps/main"), 100, 100);
            comp.layers.push(RenderLayer::new(
                p("/comps/main/layers/pre"),
                LayerContent::Comp(Arc::new(inner.clone())),
            ));
            let g = build_default(&comp, &RenderRequest::full());
            let nested = g
                .nodes
                .iter()
                .find(|n| matches!(&n.kind, NodeKind::Composite(c) if c.prim == inner.path))
                .map(|n| n.key);
            (g.output_node().key, nested.expect("nested composite"))
        };
        let (root1, k1) = nested_key(&inner);
        let (root2, k2) = nested_key(&inner);
        assert_eq!((root1, k1), (root2, k2));
        inner.layers[0].opacity = 0.5;
        let (_, k3) = nested_key(&inner);
        assert_ne!(k1, k3);
    }
}
