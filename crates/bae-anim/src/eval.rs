//! Comp evaluation: compile a comp once (resolve opinions, decode keyframes into
//! [`Curve`]s, resolve parents and mattes), then sample it at any time.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use bae_model::{
    AttrSpec, BezierPath, FrameRate, LayerKind, PrimPath, PrimType, PrimView, SoloGroup, Stage,
    StageEvent, Time, Value,
};
use glam::{DMat4, DVec3, DVec4};
use rustc_hash::{FxHashMap, FxHashSet};

use rquickjs::Ctx;

use crate::curve::Curve;
use crate::effect_params::Share;
use crate::error::EvalError;
use crate::evaluated::{
    AssetInfo, Attrs, CameraState, EvaluatedComp, EvaluatedEffect, EvaluatedLayer, EvaluatedMask,
    EvaluatedPrim, FrameBlending, LayerSource, LayerSwitches, LightFalloff, LightState, LightType,
    OuterLayer, Pace, ReadPrecomp, TrackMatte, shared_name,
};
use crate::expr;
use crate::schema::{
    self, asset, camera as cam, comp as c, effect as fx, layer as l, light as li, mask as mk,
    transform as tr,
};
use crate::time::{LayerTiming, MotionBlur, frame_rate_from_value, nested_comp_time};
use crate::transform::{AutoOrientRotation, Transform, look_along, look_along_in_comp};

mod sequence;

/// An animatable attribute, compiled.
#[derive(Clone, Debug)]
pub(crate) enum Prop {
    Static(Value),
    Curve(Box<Curve>),
    /// An enabled expression on top of a static value or keyframes.
    Expr(Box<ExprProp>),
}

/// An attribute with an expression: the pre-expression value and the source, plus the
/// attribute's identity (memo key, error reports).
#[derive(Clone, Debug)]
pub(crate) struct ExprProp {
    /// As the expression sees it ([`ExprProp::share`]).
    pub base: Prop,
    pub source: Arc<str>,
    pub prim: PrimPath,
    pub attr: Arc<str>,
    /// What the result is brought into: Opacity's range, as after
    /// interpolation, or the effect parameter's ([`Prop::within`]).
    pub range: Option<(f64, f64)>,
    /// A slider of percentages: `base` and the result are those.
    pub share: Option<Share>,
    /// The source compiled for the Rust fast path, when it is one of its shapes.
    pub fast: Option<crate::expr::fast::Fast>,
    /// Random seed state after `prim` and `attr` (see `expr::seed_prefix`).
    pub seed: u32,
    /// Its value at every time, once an evaluation found it reads nothing
    /// changing with time.
    pub settled: Settled,
}

/// [`ExprProp::settled`], for the comp's [`CompiledComp::epoch`] it was
/// found in (a comp compiled again has another), behind its own lock:
/// threads evaluating different properties never wait for each other.
#[derive(Debug, Default)]
pub(crate) struct Settled(std::sync::RwLock<Option<SettledValue>>);

#[derive(Debug)]
struct SettledValue {
    epoch: u64,
    value: Value,
    // None means first evaluated by an untraced caller. Some(empty) is a
    // complete trace of a constant with no project inputs.
    reads: Option<Arc<[crate::ExprRead]>>,
}

impl Clone for Settled {
    fn clone(&self) -> Self {
        Settled::default()
    }
}

impl Settled {
    pub(crate) fn get(
        &self,
        epoch: u64,
        replay: impl FnOnce(Option<&Arc<[crate::ExprRead]>>) -> bool,
    ) -> Option<Value> {
        let cached = self.0.read().unwrap();
        let cached = cached.as_ref()?;
        (cached.epoch == epoch && replay(cached.reads.as_ref())).then(|| cached.value.clone())
    }

    fn is_set(&self, epoch: u64) -> bool {
        let value = self.0.read().unwrap();
        value.as_ref().is_some_and(|v| v.epoch == epoch)
    }

    pub(crate) fn set(&self, epoch: u64, value: Value, reads: Option<Arc<[crate::ExprRead]>>) {
        *self.0.write().unwrap() = Some(SettledValue {
            epoch,
            value,
            reads,
        });
    }
}

/// [`CompiledComp::epoch`]s, never repeated.
static EPOCHS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn next_epoch() -> u64 {
    EPOCHS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Whether properties have the same value at every time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Steady {
    Yes,
    /// If the expressions among them turn out to give one value ([`Settled`]).
    Settles,
    No,
}

impl Steady {
    fn of(each: impl FnOnce(&mut dyn FnMut(&Prop))) -> Self {
        let mut steady = Steady::Yes;
        each(&mut |p| {
            steady = steady.max(match p {
                Prop::Static(_) => Steady::Yes,
                Prop::Curve(c) if c.keys().nth(1).is_none() => Steady::Yes,
                Prop::Curve(_) => Steady::No,
                Prop::Expr(_) => Steady::Settles,
            });
        });
        steady
    }

    /// Now that they were evaluated, for a comp compiled as `epoch` (`None`: without
    /// expressions).
    fn holds(self, epoch: Option<u64>, each: impl FnOnce(&mut dyn FnMut(&Prop))) -> bool {
        match (self, epoch) {
            (Steady::Yes, _) => true,
            (Steady::Settles, Some(epoch)) => {
                let mut settled = true;
                each(&mut |p| {
                    if let Prop::Expr(e) = p {
                        settled = settled && e.settled.is_set(epoch);
                    }
                });
                settled
            }
            _ => false,
        }
    }
}

impl ExprProp {
    /// What the property's value is for what the expression sees or gives.
    fn value(&self, shown: Value) -> Value {
        match self.share {
            Some(share) => share.value(shown),
            None => shown,
        }
    }

    /// It may read other properties (JavaScript, or a compiled expression
    /// reading other layers), so it is warmed up before a comp's pass.
    pub(crate) fn chains(&self) -> bool {
        self.fast
            .as_ref()
            .is_none_or(crate::expr::fast::Fast::reads_others)
    }
}

/// Where and when a property is sampled.
#[derive(Clone, Copy)]
pub(crate) struct Cx<'a, 'js> {
    /// Comp id in the expression scope (0 when there is none).
    pub comp: usize,
    /// Layer index in the comp.
    pub layer: usize,
    /// Comp time.
    pub ct: Time,
    /// Layer time (the keyframes' time base).
    pub lt: Time,
    /// The JavaScript context when expressions run; `None` evaluates every
    /// expression's pre-expression value.
    pub js: Option<&'a Ctx<'js>>,
}

impl Cx<'_, '_> {
    /// The same layer at another layer time.
    pub(crate) fn at_layer_time(&self, lt: Time, timing: &LayerTiming) -> Self {
        Cx {
            lt,
            ct: timing.comp_time(lt),
            ..*self
        }
    }
}

impl Prop {
    /// Compile the winning opinion of `attr` on `view`, falling back to the schema
    /// default of `prim_type`, then to `fallback`.
    fn read(
        view: &PrimView<'_>,
        prim_type: Option<&PrimType>,
        attr: &str,
        fallback: Value,
    ) -> Prop {
        match spec_of(view, attr) {
            Some(spec) => Prop::from_spec(&spec, view, attr)
                .unwrap_or_else(|| Prop::Static(default_of(prim_type, attr).unwrap_or(fallback))),
            None => Prop::Static(default_of(prim_type, attr).unwrap_or(fallback)),
        }
    }

    /// `spec` as `attr` of `view`: its keyframes and expression within the
    /// attribute's range ([`crate::value_range`]).
    fn from_spec(spec: &AttrSpec, view: &PrimView<'_>, attr: &str) -> Option<Prop> {
        let base = match Curve::new(&spec.keyframes, schema::curve_kind(attr, spec)) {
            Some(curve) => Some(Prop::Curve(Box::new(curve))),
            None => spec.value.clone().map(Prop::Static),
        }
        .or_else(|| default_of(view.prim_type(), attr).map(Prop::Static));
        let prop = match &spec.expression {
            Some(e) if e.enabled && !e.source.trim().is_empty() => Prop::Expr(Box::new(ExprProp {
                base: base.unwrap_or(Prop::Static(Value::Float(0.0))),
                source: e.source.as_str().into(),
                prim: view.path().clone(),
                attr: attr.into(),
                range: None,
                share: None,
                fast: crate::expr::fast::Fast::compile(&e.source),
                seed: crate::expr::seed_prefix(view.path().as_str(), attr),
                settled: Settled::default(),
            })),
            _ => base?,
        };
        Some(prop.counting(view, attr).within(view, attr))
    }

    /// With the keyframes of an effect's whole-number slider passing through the
    /// numbers ([`Curve::counting`]).
    fn counting(self, view: &PrimView<'_>, attr: &str) -> Prop {
        match self {
            Prop::Curve(curve) if crate::effect_params::counts(view, attr) => {
                Prop::Curve(Box::new(curve.counting()))
            }
            Prop::Expr(mut e) => {
                e.base = e.base.counting(view, attr);
                Prop::Expr(e)
            }
            other => other,
        }
    }

    /// With an expression on a slider of percentages working in those.
    fn shared(self, share: Option<Share>) -> Prop {
        match (self, share) {
            (Prop::Expr(mut e), Some(share)) => {
                e.base = match e.base {
                    Prop::Static(v) => Prop::Static(share.shown(v)),
                    Prop::Curve(curve) => Prop::Curve(Box::new(curve.shown(share))),
                    base => base,
                };
                e.range = Some((0.0, 100.0));
                e.share = Some(share);
                Prop::Expr(e)
            }
            (prop, _) => prop,
        }
    }

    /// With what the keyframes and the expression give brought into the
    /// attribute's range (AE 26.2.1).
    fn within(self, view: &PrimView<'_>, attr: &str) -> Prop {
        if matches!(self, Prop::Static(_)) {
            return self;
        }
        match crate::effect_params::value_range(view, attr) {
            Some(range) => self.clamped(range),
            None => self,
        }
    }

    fn clamped(self, (min, max): (f64, f64)) -> Prop {
        match self {
            Prop::Curve(curve) => Prop::Curve(Box::new(curve.with_clamp(min, max))),
            Prop::Expr(mut e) => {
                e.base = e.base.clamped((min, max));
                e.range = Some((min, max));
                Prop::Expr(e)
            }
            prop => prop,
        }
    }

    /// Value at `cx` (expressions applied when `cx.js` is set).
    pub(crate) fn sample(&self, cx: &Cx<'_, '_>) -> Value {
        match self {
            Prop::Static(v) => v.clone(),
            Prop::Curve(c) => c.sample(cx.lt),
            Prop::Expr(e) => e.value(match cx.js {
                Some(ctx) => crate::expr::evaluate(ctx, cx, e),
                None => e.base.sample(cx),
            }),
        }
    }

    /// Value before expressions.
    pub(crate) fn sample_pre(&self, cx: &Cx<'_, '_>) -> Value {
        match self {
            Prop::Expr(e) => e.value(e.base.sample(cx)),
            other => other.sample(cx),
        }
    }

    /// The keys; with an expression, as it sees them.
    pub(crate) fn curve(&self) -> Option<&Curve> {
        match self {
            Prop::Curve(c) => Some(c),
            Prop::Expr(e) => e.base.curve(),
            Prop::Static(_) => None,
        }
    }

    fn f64(&self, cx: &Cx<'_, '_>) -> f64 {
        num(&self.sample(cx))
    }

    /// A switch: a checkbox, or an expression's number.
    fn on(&self, cx: &Cx<'_, '_>) -> bool {
        match self.sample(cx) {
            Value::Bool(on) => on,
            other => num(&other) != 0.0,
        }
    }

    fn vec3(&self, cx: &Cx<'_, '_>) -> DVec3 {
        vec3(&self.sample(cx))
    }
}

fn default_of(prim_type: Option<&PrimType>, attr: &str) -> Option<Value> {
    schema::default_value(prim_type?, attr)
}

/// An Expression Selector's Amount as its three components (one number in
/// projects from before the 3D Amount).
fn amount3(v: &Value) -> Option<[f64; 3]> {
    match v {
        Value::Vec3(a) => Some(*a),
        v => v.as_f64().map(|a| [a; 3]),
    }
}

pub(crate) fn num(v: &Value) -> f64 {
    match v {
        Value::Float(x) => *x,
        Value::Int(x) => *x as f64,
        Value::Bool(b) => f64::from(u8::from(*b)),
        Value::Time(t) => t.as_seconds(),
        Value::Vec2(x) => x[0],
        Value::Vec3(x) => x[0],
        _ => 0.0,
    }
}

fn vec3(v: &Value) -> DVec3 {
    match v {
        Value::Vec3(x) => DVec3::from_array(*x),
        Value::Vec2(x) => DVec3::new(x[0], x[1], 0.0),
        Value::Float(x) => DVec3::new(*x, 0.0, 0.0),
        Value::Int(x) => DVec3::new(*x as f64, 0.0, 0.0),
        _ => DVec3::ZERO,
    }
}

/// Static (non-animatable) setting: the winning opinion's value or the schema default.
/// A value shown before it is committed (a live drag in a panel): `prim`'s
/// `attr` evaluated as `spec`, without changing the stage
/// ([`Evaluator::set_overrides`]).
#[derive(Clone, Debug, PartialEq)]
pub struct AttrOverride {
    pub prim: PrimPath,
    pub attr: String,
    pub spec: AttrSpec,
}

thread_local! {
    /// The overrides of the evaluator compiling on this thread.
    static OVERRIDES: RefCell<Arc<[AttrOverride]>> = RefCell::new(Arc::from([]));
}

/// Runs `f` with `overrides` in effect for [`spec_of`].
fn with_overrides<R>(overrides: &Arc<[AttrOverride]>, f: impl FnOnce() -> R) -> R {
    if overrides.is_empty() {
        return f();
    }
    let previous = OVERRIDES.with(|o| std::mem::replace(&mut *o.borrow_mut(), overrides.clone()));
    let r = f();
    OVERRIDES.with(|o| *o.borrow_mut() = previous);
    r
}

/// Whether something is dragged in what `layer` draws, and in where it is and how strongly
/// it shows: that is another with every step.
fn dragged(layer: &PrimPath) -> (bool, bool) {
    OVERRIDES.with(|o| {
        let o = o.borrow();
        let of = o.iter().filter(|o| layer.is_prefix_of(&o.prim));
        of.fold((false, false), |(draws, lies), o| {
            match o.prim == *layer && o.attr.starts_with("transform:") {
                true => (draws, true),
                false => (true, lies),
            }
        })
    })
}

/// `view`'s spec of `attr`, or the override in effect for it.
fn spec_of<'a>(view: &PrimView<'a>, attr: &str) -> Option<Cow<'a, AttrSpec>> {
    let found = OVERRIDES.with(|o| {
        o.borrow()
            .iter()
            .find(|x| x.attr == attr && x.prim == *view.path())
            .map(|x| x.spec.clone())
    });
    match found {
        Some(spec) => Some(Cow::Owned(spec)),
        None => view.attr(attr).map(Cow::Borrowed),
    }
}

/// Attributes of `path` overridden although they may have no opinion yet.
fn override_names(path: &PrimPath) -> Vec<String> {
    OVERRIDES.with(|o| {
        o.borrow()
            .iter()
            .filter(|x| x.prim == *path)
            .map(|x| x.attr.clone())
            .collect()
    })
}

fn setting(view: &PrimView<'_>, prim_type: &PrimType, attr: &str) -> Option<Value> {
    view.value(attr)
        .cloned()
        .or_else(|| schema::default_value(prim_type, attr))
}

fn setting_bool(view: &PrimView<'_>, prim_type: &PrimType, attr: &str) -> bool {
    setting(view, prim_type, attr)
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

fn setting_str(view: &PrimView<'_>, prim_type: &PrimType, attr: &str) -> Option<String> {
    setting(view, prim_type, attr).and_then(|v| v.as_str().map(str::to_owned))
}

fn setting_time(view: &PrimView<'_>, prim_type: &PrimType, attr: &str) -> Option<Time> {
    match setting(view, prim_type, attr)? {
        Value::Time(t) => Some(t),
        Value::Int(f) => Some(Time(f)),
        Value::Float(s) => Some(Time::from_seconds(s)),
        _ => None,
    }
}

/// A comp's width and height.
pub(crate) fn comp_size(comp: &PrimView<'_>) -> (u32, u32) {
    let int = |attr, default| {
        setting_f64(comp, &PrimType::COMP, attr)
            .unwrap_or(default)
            .max(0.0) as u32
    };
    (int(c::WIDTH, 1920.0), int(c::HEIGHT, 1080.0))
}

fn setting_f64(view: &PrimView<'_>, prim_type: &PrimType, attr: &str) -> Option<f64> {
    setting(view, prim_type, attr).and_then(|v| v.as_f64())
}

fn setting_ref(view: &PrimView<'_>, attr: &str) -> Option<PrimPath> {
    view.value(attr).and_then(|v| v.as_prim_ref()).cloned()
}

// ---------------------------------------------------------------------------
// Compiled comp
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub(crate) struct CompiledComp {
    pub(crate) path: PrimPath,
    /// Display name (`name` attribute, falling back to the prim name).
    pub(crate) name: String,
    /// Some property of some layer has an enabled expression.
    pub(crate) has_expressions: bool,
    /// Some of them may read other properties ([`ExprProp::chains`]), so
    /// they are warmed up before the pass (see `expr::warm_up`).
    pub(crate) has_js_expressions: bool,
    /// Layer indices by name ([`CompiledComp::layer_named`]).
    pub(crate) layer_names: std::sync::OnceLock<rustc_hash::FxHashMap<Arc<str>, usize>>,
    /// Its compilation: settled expression values of another are not its
    /// own ([`ExprProp::settled`]).
    pub(crate) epoch: u64,
    /// The revision of the stage it was compiled of, and the last one it is known to be right for.
    compiled_at: u64,
    right_at: AtomicU64,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixel_aspect: f64,
    pub(crate) frame_rate: FrameRate,
    pub(crate) display_start: Time,
    pub(crate) drop_frame: bool,
    pub(crate) duration: Time,
    pub(crate) bg_color: [f64; 4],
    pub(crate) motion_blur: MotionBlur,
    pub(crate) frame_blending: bool,
    pub(crate) advanced_3d: bool,
    /// The default camera it keeps ([`crate::kept_camera()`]).
    pub(crate) default_camera: Option<CameraState>,
    /// Those that did not change are the next compilation's, too.
    pub(crate) layers: Vec<Arc<CompiledLayer>>,
    /// When they are there and what their time is then, where the layers do not
    /// say it themselves: a sequence's clips.
    timings: Vec<LayerTiming>,
    /// Where each layer is in `layers`.
    places: Arc<Places>,
    /// Comp markers, by time (expressions' `thisComp.marker`).
    pub(crate) markers: Arc<[CompiledMarker]>,
    /// Prims whose changes invalidate this compiled comp (the comp and its sources).
    deps: Deps,
}

type Places = FxHashMap<PrimPath, usize>;

fn places(paths: &[PrimPath]) -> Places {
    paths.iter().cloned().zip(0..).collect()
}

/// The prims something is compiled from.
#[derive(Clone, Debug, Default)]
struct Deps {
    of: FxHashSet<PrimPath>,
    /// Everything they are in.
    above: FxHashSet<PrimPath>,
}

impl Deps {
    fn add(&mut self, path: PrimPath) {
        for above in path.ancestors() {
            if !self.above.insert(above) {
                break;
            }
        }
        self.of.insert(path);
    }

    /// [`StageEvent::touches`] of any of them, for one change. Nothing is
    /// compiled from the number scripts know a prim by, which each of the
    /// layers somebody pastes gets at the end.
    fn touched_by(&self, change: &bae_model::Change) -> bool {
        use bae_model::Change;
        if matches!(change, Change::AttrChanged { attr, .. } if attr == bae_model::AE_ID) {
            return false;
        }
        let below = |p: &PrimPath| p.self_and_ancestors().any(|a| self.of.contains(a));
        let near = |p: &PrimPath| below(p) || self.above.contains(p);
        match change {
            Change::PrimMoved { from, to } => near(from) || near(to),
            Change::PrimRemoved { path } | Change::Resynced { path } => near(path),
            other => below(other.path()),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Position {
    Combined(Prop),
    Separate(Box<[Prop; 3]>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum AutoOrient {
    Off,
    AlongPath,
    /// Cameras/lights: towards the point of interest; 3D AV layers: towards camera.
    Towards,
}

#[derive(Clone, Debug)]
pub(crate) struct CompiledTransform {
    pub(crate) anchor: Prop,
    pub(crate) position: Position,
    pub(crate) scale: Prop,
    pub(crate) orientation: Prop,
    pub(crate) rotation_x: Prop,
    pub(crate) rotation_y: Prop,
    pub(crate) rotation: Prop,
    pub(crate) opacity: Prop,
    pub(crate) point_of_interest: Prop,
}

#[derive(Clone, Debug)]
pub(crate) enum CompiledSource {
    None,
    Asset(PrimPath, AssetInfo),
    Comp {
        path: PrimPath,
        rate: FrameRate,
        preserve: bool,
        /// The comp's width and height.
        size: (u32, u32),
    },
}

/// AE transforms layers in square pixels: a layer's matrix in pixels of
/// aspect `parent` (the comp's, or its parent layer's) is its square-pixel
/// matrix between those and its own pixels of aspect `own`. A layer whose
/// pixels are wider than the comp's is squeezed about its anchor point, and
/// one turned out of the comp's plane turns as it looks.
#[derive(Clone, Copy)]
pub(crate) struct SquarePixels {
    parent: f64,
    own: f64,
}

impl SquarePixels {
    /// Of what a comp of `pixel_aspect` has itself.
    pub(crate) fn of_comp(pixel_aspect: f64) -> Self {
        SquarePixels {
            parent: pixel_aspect,
            own: pixel_aspect,
        }
    }

    /// `local`, built from `tf` as if every pixel were square, in pixels
    /// (cameras and lights have no anchor point: `camera`).
    pub(crate) fn matrix(self, tf: &Transform, local: DMat4, camera: bool) -> DMat4 {
        if self.parent == 1.0 && self.own == 1.0 {
            return local;
        }
        let shape = |aspect: f64| DMat4::from_scale(DVec3::new(aspect, 1.0, 1.0));
        let p = tf.position;
        let a = if camera { DVec3::ZERO } else { tf.anchor_point };
        DMat4::from_translation(p)
            * shape(1.0 / self.parent)
            * DMat4::from_translation(-p)
            * local
            * DMat4::from_translation(a)
            * shape(self.own)
            * DMat4::from_translation(-a)
    }

    /// A direction in the parent's pixels, in square pixels.
    pub(crate) fn dir(self, d: DVec3) -> DVec3 {
        DVec3::new(d.x * self.parent, d.y, d.z)
    }
}

/// What is cut off a picture.
#[derive(Clone, Debug)]
struct Crop {
    /// The left, top, right and bottom, percent.
    sides: [Prop; 4],
    /// Of the picture.
    size: (u32, u32),
}

#[derive(Clone, Debug)]
pub(crate) struct CompiledMask {
    pub(crate) path: PrimPath,
    pub(crate) name: String,
    pub(crate) mode: String,
    pub(crate) inverted: bool,
    pub(crate) shape: Prop,
    pub(crate) feather: Prop,
    pub(crate) opacity: Prop,
    pub(crate) expansion: Prop,
    pub(crate) linear_falloff: bool,
    pub(crate) motion_blur: crate::evaluated::MaskMotionBlur,
}

#[derive(Clone, Debug)]
pub(crate) struct CompiledEffect {
    pub(crate) path: PrimPath,
    pub(crate) name: String,
    pub(crate) match_name: String,
    pub(crate) enabled: bool,
    pub(crate) params: Vec<(String, Prop)>,
    /// What expressions call them ([`crate::expr::ParamNames`]).
    pub(crate) names: crate::expr::ParamNames,
    /// Its sliders of percentages, by `param:<id>`.
    pub(crate) shares: Vec<(String, Share)>,
    /// The evaluated parameters when none animates: every frame shares them
    /// (1000 layers' effects used to rebuild every parameter map each frame).
    pub(crate) fixed_params: Option<Arc<BTreeMap<String, Value>>>,
    /// Child prims (the Paint effect's strokes).
    pub(crate) children: Vec<Arc<CompiledPrim>>,
    /// [`bae_model::effect::MASK_ATTR`].
    pub(crate) mask: Option<PrimPath>,
    /// What the tokens among `params` stand for stays in memory with them.
    pub(crate) _recorded: Option<Arc<crate::camera_points::Recorded>>,
}

#[derive(Debug)]
pub(crate) struct CompiledPrim {
    pub(crate) path: PrimPath,
    pub(crate) prim_type: Option<PrimType>,
    pub(crate) attrs: Vec<(Arc<str>, Prop)>,
    pub(crate) children: Vec<Arc<CompiledPrim>>,
    /// Its evaluated form when nothing in it animates: every frame shares it
    /// (1000 shape layers used to rebuild every fill and path each frame).
    pub(crate) fixed: Option<EvaluatedPrim>,
    /// An Expression Selector's Amount expression: run once per text unit
    /// (`textIndex`, `textTotal`, `selectorValue`), not as a property.
    pub(crate) selector_expr: Option<Box<ExprProp>>,
}

/// A comp or layer marker as expressions read it (AE's MarkerKey). Times are
/// in the owner's time base (comp time / layer time).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CompiledMarker {
    pub(crate) time: Time,
    pub(crate) duration: Time,
    pub(crate) comment: Arc<str>,
    pub(crate) chapter: Arc<str>,
    pub(crate) url: Arc<str>,
    pub(crate) frame_target: Arc<str>,
    pub(crate) cue_point_name: Arc<str>,
    pub(crate) protected_region: bool,
}

/// The markers of a comp or layer (`<owner>/markers/*`), by time.
fn compile_markers(stage: &Stage, owner: &PrimPath) -> Arc<[CompiledMarker]> {
    let Ok(folder) = owner.child("markers") else {
        return Arc::new([]);
    };
    let mut out: Vec<CompiledMarker> = stage
        .children(&folder)
        .into_iter()
        .filter_map(|p| {
            let v = stage.prim(&p)?;
            if v.prim_type() != Some(&PrimType::MARKER) {
                return None;
            }
            let text = |a: &str| Arc::from(v.value(a).and_then(|s| s.as_str()).unwrap_or_default());
            let time = |a: &str| v.value(a).and_then(|t| t.as_time()).unwrap_or(Time::ZERO);
            Some(CompiledMarker {
                time: time("time"),
                duration: time("duration"),
                comment: text("comment"),
                chapter: text("chapter"),
                url: text("url"),
                frame_target: text("frame_target"),
                cue_point_name: text("cue_point_name"),
                protected_region: v
                    .value("protected_region")
                    .and_then(|b| b.as_bool())
                    .unwrap_or(false),
            })
        })
        .collect();
    out.sort_by_key(|m| m.time);
    out.into()
}

/// A text layer's Path Options (AE: Text > Path Options), compiled.
#[derive(Clone, Debug)]
pub(crate) struct CompiledTextPath {
    pub(crate) mask: PrimPath,
    pub(crate) reverse: Prop,
    pub(crate) perpendicular: Prop,
    pub(crate) force_alignment: Prop,
    pub(crate) first_margin: Prop,
    pub(crate) last_margin: Prop,
}

#[derive(Clone, Debug)]
pub(crate) struct CompiledCamera {
    pub(crate) zoom: Prop,
    pub(crate) depth_of_field: Prop,
    pub(crate) focus_distance: Prop,
    pub(crate) aperture: Prop,
    pub(crate) blur_level: Prop,
    pub(crate) iris_shape: Prop,
    pub(crate) iris_rotation: Prop,
    pub(crate) iris_roundness: Prop,
    pub(crate) iris_aspect_ratio: Prop,
    pub(crate) iris_diffraction_fringe: Prop,
    pub(crate) highlight_gain: Prop,
    pub(crate) highlight_threshold: Prop,
    pub(crate) highlight_saturation: Prop,
}

impl CompiledCamera {
    /// Every animatable option.
    fn props(&self) -> [&Prop; 13] {
        [
            &self.zoom,
            &self.depth_of_field,
            &self.focus_distance,
            &self.aperture,
            &self.blur_level,
            &self.iris_shape,
            &self.iris_rotation,
            &self.iris_roundness,
            &self.iris_aspect_ratio,
            &self.iris_diffraction_fringe,
            &self.highlight_gain,
            &self.highlight_threshold,
            &self.highlight_saturation,
        ]
    }
}

#[derive(Clone, Debug)]
pub(crate) struct CompiledLight {
    pub(crate) light_type: LightType,
    pub(crate) intensity: Prop,
    pub(crate) color: Prop,
    pub(crate) cone_angle: Prop,
    pub(crate) cone_feather: Prop,
    pub(crate) falloff: Prop,
    pub(crate) radius: Prop,
    pub(crate) falloff_distance: Prop,
    pub(crate) casts_shadows: bool,
    pub(crate) shadow_darkness: Prop,
    pub(crate) shadow_diffusion: Prop,
    /// Environment light source layer (resolved with the comp's layers).
    pub(crate) source: Option<usize>,
    pub(crate) background_visible: bool,
    pub(crate) background_opacity: Prop,
    pub(crate) background_blur: Prop,
}

#[derive(Clone, Debug)]
pub(crate) struct CompiledLayer {
    pub(crate) path: PrimPath,
    /// It names a parent, light source or matte that is no other layer of the
    /// comp: one that comes may be it.
    unresolved: bool,
    /// Some property has an enabled expression, and one of them may read
    /// others ([`CompiledLayer::reads_others`]).
    expressions: (bool, bool),
    /// What it draws, and where and how strongly it is drawn.
    steady: (Steady, Steady),
    /// Shared with every frame's evaluated layer (no per-frame copies).
    pub(crate) name: Arc<str>,
    pub(crate) kind: LayerKind,
    pub(crate) timing: LayerTiming,
    pub(crate) switches: LayerSwitches,
    pub(crate) source: CompiledSource,
    /// The aspect ratio of the source's pixels (footage, solids, pre-comps);
    /// layers without a source have the comp's.
    pub(crate) pixel_aspect: Option<f64>,
    pub(crate) time_remap: Option<Prop>,
    /// Where Time Remap stops ([`assumed_end`]).
    pub(crate) source_end: Option<Time>,
    /// Audio Levels (dB, left/right) of layers that can carry audio.
    pub(crate) audio_levels: Option<Prop>,
    pub(crate) parent: Option<usize>,
    pub(crate) blend_mode: Arc<str>,
    pub(crate) track_matte: TrackMatte,
    pub(crate) track_matte_layer: Option<usize>,
    pub(crate) auto_orient: AutoOrient,
    pub(crate) transform: CompiledTransform,
    pub(crate) masks: Vec<CompiledMask>,
    /// [`EvaluatedLayer::masks_last`].
    masks_last: bool,
    crop: Option<Box<Crop>>,
    /// What its scale is multiplied by.
    fit: f64,
    pub(crate) effects: Vec<CompiledEffect>,
    layer_styles: Option<CompiledEffect>,
    /// Layer markers, by layer time (expressions' `thisLayer.marker`).
    pub(crate) markers: Arc<[CompiledMarker]>,
    /// Motion trackers with their points, for expressions (`motionTracker`).
    pub(crate) trackers: Vec<Arc<CompiledPrim>>,
    pub(crate) contents: Vec<Arc<CompiledPrim>>,
    /// `contents` evaluated, when nothing in them animates.
    pub(crate) fixed_contents: Option<Arc<[EvaluatedPrim]>>,
    pub(crate) text: Option<Prop>,
    pub(crate) text_animators: Vec<Arc<CompiledPrim>>,
    /// `text_animators` evaluated, when nothing in them animates.
    pub(crate) fixed_animators: Option<Arc<[EvaluatedPrim]>>,
    /// Some animator has a Wiggly or Expression Selector: the animators are
    /// finished per frame by [`finish_selectors`].
    pub(crate) live_selectors: bool,
    pub(crate) text_path: Option<CompiledTextPath>,
    pub(crate) text_fill_and_stroke: bae_model::FillAndStroke,
    pub(crate) text_character_blend: Option<Arc<str>>,
    pub(crate) text_anchor_grouping: bae_model::AnchorGrouping,
    /// Grouping Alignment of a text layer.
    pub(crate) text_alignment: Option<Prop>,
    pub(crate) camera: Option<CompiledCamera>,
    pub(crate) light: Option<CompiledLight>,
    /// Material Options and the camera / light switches expressions read
    /// (`castsShadows`, `acceptsLights`, `depthOfField` …).
    pub(crate) options: Vec<(&'static str, Prop)>,
    /// A pre-comp layer's Essential Properties of its own
    /// (`essential:<property>`, [`bae_model::essential`]), for expressions
    /// (`masterProperty`).
    pub(crate) essential: Vec<(String, Prop)>,
    /// What its comp publishes, in list order (a pre-comp layer).
    pub(crate) published: Vec<Published>,
}

/// A pre-comp layer an evaluation of a comp is for, its time and the comp it
/// shows: that comp, or for a layer further out one around it.
type Around<'l> = (&'l PrimPath, Time, &'l PrimPath);

/// The layers an evaluation of `comp` is for: those of `instance` show it,
/// `outer` are further out.
fn around<'l>(
    comp: &'l PrimPath,
    instance: &[(&'l PrimPath, Time)],
    outer: &'l [OuterLayer],
) -> Vec<Around<'l>> {
    let own = instance.iter().map(|&(l, t)| (l, t, comp));
    own.chain(outer.iter().map(|o| (&o.layer, o.time, &o.shows)))
        .collect()
}

/// The value a pre-comp layer gives a property ([`Evaluator::given`]).
struct Given<'l> {
    prop: bae_model::essential::Property,
    layer: &'l PrimPath,
    /// The layer's time.
    time: Time,
    spec: AttrSpec,
}

/// One property a pre-comp layer's comp publishes ([`bae_model::essential`]).
#[derive(Clone, Debug)]
pub(crate) struct Published {
    /// Its name in the list.
    pub(crate) name: String,
    /// The layer's attribute overriding it.
    pub(crate) attr: String,
    /// The property in the comp.
    pub(crate) target: PrimPath,
    pub(crate) target_attr: String,
}

fn layer_kind(token: &str) -> LayerKind {
    match token {
        "shape" => LayerKind::Shape,
        "text" => LayerKind::Text,
        "solid" => LayerKind::Solid,
        "footage" => LayerKind::Footage,
        "null" => LayerKind::Null,
        "camera" => LayerKind::Camera,
        "light" => LayerKind::Light,
        "adjustment" => LayerKind::Adjustment,
        "pre_comp" => LayerKind::PreComp,
        "audio" => LayerKind::Audio,
        "mesh" => LayerKind::Mesh,
        _ => LayerKind::Solid,
    }
}

/// AE 26's default Emission Color of a 3D shape's material.
const EMISSION: [f64; 4] = [
    0.996_078_431_372_55,
    0.996_078_431_372_55,
    0.996_078_431_372_55,
    1.0,
];

/// Layers of a comp, top first: the children of its `layers` folder that are `Layer`s.
fn comp_layers(stage: &Stage, comp: &PrimPath) -> Vec<PrimPath> {
    match comp.child(c::LAYERS) {
        Ok(folder) => stage.children_of_type(&folder, &PrimType::LAYER),
        Err(_) => Vec::new(),
    }
}

/// Timing of a layer prim (used by `evaluate_attribute` without compiling the comp).
/// Shared layer source-time mapping and active interval for picture and sound.
pub fn layer_timing(view: &PrimView<'_>, comp_duration: Time) -> LayerTiming {
    let t = &PrimType::LAYER;
    let timing = LayerTiming {
        start_time: setting_time(view, t, l::START_TIME).unwrap_or(Time::ZERO),
        stretch: setting_f64(view, t, l::STRETCH).unwrap_or(100.0),
        in_point: setting_time(view, t, l::IN_POINT).unwrap_or(Time::ZERO),
        out_point: setting_time(view, t, l::OUT_POINT).unwrap_or(comp_duration),
    };
    match shown_end(view) {
        Some(end) if !setting_bool(view, t, l::TIME_REMAP_ENABLED) => timing.ending_at(end),
        _ => timing,
    }
}

/// Where layer `layer` ends at the latest without Time Remap: with the comp it
/// shows, or where [`assumed_end`] says. One of a comp that was made shorter
/// keeps its in and out points and has them again when the comp is as long
/// as that (AE 26.2.1).
pub fn shown_end(layer: &PrimView<'_>) -> Option<Time> {
    let source = layer.value(l::SOURCE)?.as_prim_ref()?;
    let item = layer.stage().prim(source)?;
    match item.is_a(&PrimType::COMP) {
        true => Some(comp_duration(&item)).filter(|end| *end > Time::ZERO),
        false => bae_model::asset::interpreted_end(&item),
    }
}

/// Where the source of `layer` ends, if it is footage whose interpretation (an
/// assumed frame rate, a loop) may have made it shorter than what its layers
/// show of it: they keep that for when it is longer again
/// ([`bae_model::asset::interpreted_end`]).
pub fn assumed_end(layer: &PrimView<'_>) -> Option<Time> {
    let source = layer.value(l::SOURCE)?.as_prim_ref()?;
    let item = layer.stage().prim(source)?;
    bae_model::asset::interpreted_end(&item)
}

/// Where the source of `layer` ends: how long its comp or footage is.
pub(crate) fn source_end(layer: &PrimView<'_>) -> Option<Time> {
    let source = layer.value(l::SOURCE)?.as_prim_ref()?;
    let item = layer.stage().prim(source)?;
    let end = if item.is_a(&PrimType::COMP) {
        comp_duration(&item)
    } else {
        bae_model::asset::item_duration(&item)?
    };
    (end > Time::ZERO).then_some(end)
}

fn comp_duration(view: &PrimView<'_>) -> Time {
    setting_time(view, &PrimType::COMP, c::DURATION).unwrap_or(Time::from_seconds(10.0))
}

fn compile_comp(stage: &Stage, path: &PrimPath) -> Result<CompiledComp, EvalError> {
    let mut comp = compile_settings(stage, path)?;
    let paths = comp_layers(stage, path);
    comp.places = Arc::new(places(&paths));
    comp.layers.reserve(paths.len());
    for path in &paths {
        let layer = compile_layer_at(stage, path, &comp.places, comp.duration, None)?;
        comp.layers.push(layer);
    }
    comp.deps = comp_deps(path, &comp.layers);
    (comp.has_expressions, comp.has_js_expressions) = expression_flags(&comp.layers);
    comp.markers = compile_markers(stage, path);
    Ok(comp)
}

/// The comp at `path` without its layers and markers.
fn compile_settings(stage: &Stage, path: &PrimPath) -> Result<CompiledComp, EvalError> {
    let view = stage
        .prim(path)
        .ok_or_else(|| EvalError::NoSuchPrim(path.clone()))?;
    if !view.is_a(&PrimType::COMP) {
        return Err(EvalError::NotAComp(path.clone()));
    }
    let ct = &PrimType::COMP;
    let int = |attr: &str, d: f64| setting_f64(&view, ct, attr).unwrap_or(d);
    let duration = comp_duration(&view);
    let frame_rate = setting(&view, ct, c::FRAME_RATE)
        .and_then(|v| match v {
            Value::FrameRate(r) => Some(r),
            other => frame_rate_from_value(&other),
        })
        .unwrap_or(FrameRate::FPS_30);
    let bg_color = match setting(&view, ct, c::BG_COLOR) {
        Some(Value::Color(c)) => c,
        _ => [0.0, 0.0, 0.0, 1.0],
    };
    let motion_blur = MotionBlur {
        enabled: setting_bool(&view, ct, c::MOTION_BLUR),
        shutter_angle: int(c::SHUTTER_ANGLE, 180.0),
        shutter_phase: int(c::SHUTTER_PHASE, -90.0),
        samples: int(c::MOTION_BLUR_SAMPLES, 16.0).max(1.0) as u32,
        adaptive_limit: int(c::MOTION_BLUR_ADAPTIVE_LIMIT, 128.0).clamp(16.0, 256.0) as u32,
    };

    let (width, height) = comp_size(&view);
    Ok(CompiledComp {
        name: view
            .value(schema::layer::NAME)
            .and_then(Value::as_str)
            .unwrap_or(view.name())
            .to_owned(),
        has_expressions: false,
        has_js_expressions: false,
        layer_names: Default::default(),
        epoch: next_epoch(),
        compiled_at: stage.revision(),
        right_at: stage.revision().into(),
        path: path.clone(),
        places: Default::default(),
        width,
        height,
        pixel_aspect: int(c::PIXEL_ASPECT, 1.0),
        frame_rate,
        display_start: setting_time(&view, ct, "display_start_time").unwrap_or(Time::ZERO),
        drop_frame: view
            .value("drop_frame")
            .and_then(Value::as_bool)
            .unwrap_or_else(|| {
                let fps = frame_rate.as_f64();
                (fps - 29.97).abs() < 0.01 || (fps - 59.94).abs() < 0.01
            }),
        duration,
        bg_color,
        motion_blur,
        frame_blending: setting_bool(&view, ct, c::FRAME_BLENDING),
        advanced_3d: setting_str(&view, ct, "renderer").as_deref() == Some("advanced_3d"),
        default_camera: crate::kept_camera(&view),
        markers: Arc::new([]),
        layers: Vec::new(),
        timings: Vec::new(),
        deps: Deps::default(),
    })
}

/// Layer `path` of a comp whose layers are at `places` (top first), with its
/// parent, light source and track matte resolved to layer indices. `before`: what is known of it.
fn compile_layer_at(
    stage: &Stage,
    path: &PrimPath,
    places: &Places,
    duration: Time,
    before: Option<Before<'_>>,
) -> Result<Arc<CompiledLayer>, EvalError> {
    let mut unresolved = false;
    let mut index_of = |p: &PrimPath| {
        let found = places.get(p).copied().filter(|_| p != path);
        unresolved |= found.is_none();
        found
    };
    let lv = stage
        .prim(path)
        .ok_or_else(|| EvalError::NoSuchPrim(path.clone()))?;
    let mut layer = compile_layer(stage, &lv, duration, before);
    // AE's Cinema 4D renderer shows an environment layer only in
    // reflections, which BAE does not draw: it is not seen.
    if setting_bool(&lv, &PrimType::LAYER, l::ENVIRONMENT_LAYER)
        && path
            .parent()
            .and_then(|layers| layers.parent())
            .and_then(|c| stage.prim(&c))
            .and_then(|c| setting_str(&c, &PrimType::COMP, "renderer"))
            .as_deref()
            == Some("cinema_4d")
    {
        layer.switches.enabled = false;
    }
    layer.parent = setting_ref(&lv, l::PARENT).and_then(|p| index_of(&p));
    if let Some(light) = &mut layer.light {
        light.source = setting_ref(&lv, li::SOURCE).and_then(|p| index_of(&p));
    }
    // AE 2023+ track mattes: a layer of the comp is the matte. Without one
    // the type (which AE keeps after the matte is removed) does nothing.
    if layer.track_matte != TrackMatte::None {
        layer.track_matte_layer = setting_ref(&lv, l::TRACK_MATTE_LAYER).and_then(|p| index_of(&p));
        if layer.track_matte_layer.is_none() {
            layer.track_matte = TrackMatte::None;
        }
    }
    layer.unresolved = unresolved;
    settle(&mut layer);
    Ok(Arc::new(layer))
}

/// What goes by all a compiled layer has.
fn settle(layer: &mut CompiledLayer) {
    let any = layer.has_expressions();
    layer.expressions = (any, any && layer.reads_others());
    let (draws, lies) = dragged(&layer.path);
    // (Paint strokes come and go by themselves.)
    let alive = layer.live_selectors || layer.effects.iter().any(|e| !e.children.is_empty());
    layer.steady = (
        match draws || alive {
            true => Steady::No,
            false => Steady::of(|f| layer.for_each_content(f)),
        },
        match lies {
            true => Steady::No,
            false => Steady::of(|f| layer.for_each_place(f)),
        },
    );
}

/// What invalidates a compiled comp: the comp, and its layers' source items
/// (their settings, such as solid color, size and footage interpretation,
/// are compiled into the layers).
fn comp_deps(comp: &PrimPath, layers: &[Arc<CompiledLayer>]) -> Deps {
    let mut deps = Deps::default();
    deps.add(comp.clone());
    for layer in layers {
        let (CompiledSource::Comp { path, .. } | CompiledSource::Asset(path, _)) = &layer.source
        else {
            continue;
        };
        // (Of a drawing only the artboards are compiled in: nothing is compiled again while
        // somebody draws.)
        if let CompiledSource::Asset(_, info) = &layer.source
            && let Some(drawing) = &info.drawing
        {
            deps.above.extend(path.ancestors().chain([path.clone()]));
            if let Ok(boards) = drawing.child(bae_model::document::BOARDS) {
                deps.add(boards);
            }
        } else if !deps.of.contains(path) {
            deps.add(path.clone());
        }
    }
    deps
}

/// (some layer has an enabled expression, some of them may read others).
fn expression_flags(layers: &[Arc<CompiledLayer>]) -> (bool, bool) {
    let flags = || layers.iter().map(|l| l.expressions);
    (flags().any(|f| f.0), flags().any(|f| f.1))
}

/// A prim of a layer that changed: what it says, or (`true`) it came, went, moved or is another
/// one now, with all that is in it.
type Dirty = (PrimPath, bool);

/// The contents a layer was compiled to, and what changed in it since. All else of them is used
/// again: a drawing of a thousand groups is one layer, and a point moved in one of them, or one
/// more, is not to cost what the drawing does.
struct Before<'d> {
    contents: Vec<Arc<CompiledPrim>>,
    changed: Changed<'d>,
}

#[derive(Default)]
struct Changed<'d> {
    /// The prims that changed, and all they are in.
    holds: FxHashSet<&'d str>,
    /// Those of which nothing is as it was.
    whole: FxHashSet<&'d str>,
}

impl<'d> Before<'d> {
    fn new(layer: &CompiledLayer, dirty: &[&'d Dirty]) -> Self {
        let mut changed = Changed::default();
        for (path, whole) in dirty {
            changed.holds.extend(path.self_and_ancestors());
            if *whole {
                changed.whole.insert(path.as_str());
            }
        }
        Before {
            contents: layer.contents.clone(),
            changed,
        }
    }
}

/// `comp` with the layers compiled again from `stage` in which something of `dirty` is, the
/// others kept, wherever they are in the comp now: layers that come (somebody else's
/// paste, by the piece) cost what they are, not what the comp is. `None` when
/// a layer fails to compile: the caller compiles the whole comp.
fn recompile_layers(stage: &Stage, comp: &CompiledComp, dirty: &[Dirty]) -> Option<CompiledComp> {
    let folder = comp.path.child(c::LAYERS).ok()?;
    let mut in_layers: FxHashMap<PrimPath, Vec<&Dirty>> = FxHashMap::default();
    for prim in dirty {
        let layer = prim.0.child_of_holding(&folder)?;
        in_layers.entry(layer).or_default().push(prim);
    }
    let dirty = in_layers;
    let paths = comp_layers(stage, &comp.path);
    let mut now = comp.places.clone();
    let mut layers;
    if paths.iter().eq(comp.layers.iter().map(|l| &l.path)) {
        layers = comp.layers.clone();
        for (path, changed) in &dirty {
            if let Some(&i) = now.get(path) {
                let before = Before::new(&layers[i], changed);
                layers[i] =
                    compile_layer_at(stage, path, &now, comp.duration, Some(before)).ok()?;
            }
        }
    } else {
        let was = &comp.places;
        now = Arc::new(places(&paths));
        // Where each of the old ones is now.
        let moves = comp.layers.iter().map(|l| now.get(&l.path).copied());
        let moves: Vec<Option<usize>> = moves.collect();
        let grown = paths.iter().any(|p| !was.contains_key(p));
        layers = Vec::with_capacity(paths.len());
        for path in &paths {
            let known = was.get(path).map(|&from| &comp.layers[from]);
            let changed = dirty.get(path);
            let kept = known
                .filter(|l| changed.is_none() && !(grown && l.unresolved))
                .and_then(|l| moved(l.clone(), &moves));
            layers.push(match kept {
                Some(layer) => layer,
                None => {
                    let before = known.zip(changed).map(|(l, c)| Before::new(l, c));
                    compile_layer_at(stage, path, &now, comp.duration, before).ok()?
                }
            });
        }
    }
    let (has_expressions, has_js_expressions) = expression_flags(&layers);
    Some(CompiledComp {
        path: comp.path.clone(),
        name: comp.name.clone(),
        has_expressions,
        has_js_expressions,
        // A recompiled layer may have a new name, and settled values may read it.
        layer_names: Default::default(),
        epoch: next_epoch(),
        compiled_at: stage.revision(),
        right_at: stage.revision().into(),
        deps: comp_deps(&comp.path, &layers),
        layers,
        places: now,
        markers: comp.markers.clone(),
        timings: Vec::new(),
        ..*comp
    })
}

/// `layer` in a comp whose layers are at `now`; `None` when one it refers to
/// is gone.
fn moved(mut layer: Arc<CompiledLayer>, now: &[Option<usize>]) -> Option<Arc<CompiledLayer>> {
    let source = layer.light.as_ref().and_then(|l| l.source);
    let refers = [layer.parent, layer.track_matte_layer, source];
    if refers.iter().flatten().all(|i| now[*i] == Some(*i)) {
        return Some(layer);
    }
    let layer_of = |index: Option<usize>| match index {
        Some(i) => now[i].map(Some),
        None => Some(None),
    };
    let [parent, matte, source] = refers.map(layer_of);
    let changed = Arc::make_mut(&mut layer);
    (changed.parent, changed.track_matte_layer) = (parent?, matte?);
    if let Some(light) = &mut changed.light {
        light.source = source?;
    }
    Some(layer)
}

/// The layers of `comp` that `changes` changed, came, went or moved; `None` when they changed
/// something else of it.
fn layers_to_compile(comp: &CompiledComp, changes: &[bae_model::Change]) -> Option<Vec<PrimPath>> {
    let folder = comp.path.child(c::LAYERS).ok()?;
    let mut out: Vec<PrimPath> = Vec::new();
    for (path, _) in prims_to_compile(comp, changes)? {
        let layer = path.child_of_holding(&folder)?;
        if out.last() != Some(&layer) {
            out.push(layer);
        }
    }
    Some(out)
}

/// What `changes` changed in the layers of `comp`, for [`recompile_layers`]; `None` when they
/// changed something else of it.
fn prims_to_compile(comp: &CompiledComp, changes: &[bae_model::Change]) -> Option<Vec<Dirty>> {
    use bae_model::Change;
    let folder = comp.path.child(c::LAYERS).ok()?;
    let mut out: Vec<Dirty> = Vec::new();
    for change in changes {
        if !comp.deps.touched_by(change) {
            continue;
        }
        let from = match change {
            Change::PrimMoved { from, .. } => Some(from),
            _ => None,
        };
        let whole = !matches!(change, Change::AttrChanged { .. });
        for path in from.into_iter().chain([change.path()]) {
            path.child_of_holding(&folder)?;
            if out
                .last()
                .is_none_or(|(last, w)| last != path || *w != whole)
            {
                out.push((path.clone(), whole));
            }
        }
    }
    Some(out)
}

fn compile_layer(
    stage: &Stage,
    v: &PrimView<'_>,
    comp_duration: Time,
    before: Option<Before<'_>>,
) -> CompiledLayer {
    let lt = &PrimType::LAYER;
    let ty = Some(lt);
    let kind = layer_kind(setting_str(v, lt, l::KIND).as_deref().unwrap_or("solid"));
    let three_d = setting_bool(v, lt, l::THREE_D);
    let switches = LayerSwitches {
        quality: crate::LayerQuality::from_token(setting_str(v, lt, "quality").as_deref()),
        bicubic: setting_str(v, lt, "sampling").as_deref() == Some("bicubic"),
        enabled: setting(v, lt, l::ENABLED)
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        effects: setting(v, lt, l::EFFECTS_ENABLED)
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        solo: setting_bool(v, lt, l::SOLO),
        shy: setting_bool(v, lt, l::SHY),
        guide: setting_bool(v, lt, l::GUIDE),
        adjustment: setting_bool(v, lt, l::ADJUSTMENT_LAYER) || kind == LayerKind::Adjustment,
        three_d: three_d || matches!(kind, LayerKind::Camera | LayerKind::Light | LayerKind::Mesh),
        per_char_3d: three_d && kind == LayerKind::Text && setting_bool(v, lt, "text:per_char_3d"),
        motion_blur: setting_bool(v, lt, l::MOTION_BLUR),
        collapse_transformation: setting_bool(v, lt, l::COLLAPSE_TRANSFORMATION),
        preserve_transparency: setting_bool(v, lt, l::PRESERVE_TRANSPARENCY),
        frame_blending: match setting_str(v, lt, l::FRAME_BLENDING).as_deref() {
            Some("frame_mix") => FrameBlending::FrameMix,
            Some("pixel_motion") => FrameBlending::PixelMotion,
            _ => FrameBlending::Off,
        },
    };

    // A pre-comp layer can show other media in it (Essential Properties).
    let shown = spec_of(v, l::SOURCE).and_then(|s| s.value.as_ref()?.as_prim_ref().cloned());
    // (A footage item by itself is its own clip.)
    let shown = shown.or_else(|| v.is_a(&PrimType::ASSET).then(|| v.path().clone()));
    let source = match shown.clone() {
        Some(p) => match stage.prim(&p) {
            Some(sv) if sv.is_a(&PrimType::COMP) || sv.is_a(&PrimType::SEQUENCE) => {
                let of = match sv.is_a(&PrimType::COMP) {
                    true => &PrimType::COMP,
                    false => &PrimType::SEQUENCE,
                };
                CompiledSource::Comp {
                    rate: setting(&sv, of, c::FRAME_RATE)
                        .and_then(|v| match v {
                            Value::FrameRate(r) => Some(r),
                            other => frame_rate_from_value(&other),
                        })
                        .unwrap_or(FrameRate::FPS_30),
                    // (A sequence's clips are on its frames.)
                    preserve: of == &PrimType::SEQUENCE
                        || setting_bool(&sv, of, c::PRESERVE_FRAME_RATE),
                    size: comp_size(&sv),
                    path: p,
                }
            }
            Some(av) => {
                let board = setting_ref(v, bae_model::document::BOARD);
                let info = match bae_model::document::shown(stage, &p, board.as_ref()) {
                    Some(shown) => drawing_info(shown),
                    None => asset_info(&av),
                };
                CompiledSource::Asset(p, info)
            }
            None => CompiledSource::Asset(
                p,
                AssetInfo {
                    kind: "missing".into(),
                    width: 0,
                    height: 0,
                    pixel_aspect: 1.0,
                    frame_rate: None,
                    duration: None,
                    solid_color: None,
                    has_video: true,
                    has_audio: false,
                    data: None,
                    drawing: None,
                },
            ),
        },
        None => CompiledSource::None,
    };
    // Other media may be of another kind than the layer's own.
    let kind = match &source {
        _ if shown == setting_ref(v, l::SOURCE) => kind,
        CompiledSource::None => kind,
        CompiledSource::Comp { .. } => LayerKind::PreComp,
        CompiledSource::Asset(_, info) if info.solid_color.is_some() => LayerKind::Solid,
        CompiledSource::Asset(..) => LayerKind::Footage,
    };
    let pixel_aspect = match &source {
        CompiledSource::Asset(_, info) => Some(info.pixel_aspect),
        CompiledSource::Comp { path, .. } => Some(
            stage
                .prim(path)
                .and_then(|sv| setting_f64(&sv, &PrimType::COMP, c::PIXEL_ASPECT))
                .unwrap_or(1.0),
        ),
        // Text and shapes are drawn in square pixels whatever the comp's; a
        // null or another layer without a source has the comp's (AE 26.2.1).
        CompiledSource::None if matches!(kind, LayerKind::Text | LayerKind::Shape) => Some(1.0),
        CompiledSource::None => None,
    };
    let time_remap = setting_bool(v, lt, l::TIME_REMAP_ENABLED)
        .then(|| spec_of(v, l::TIME_REMAP).and_then(|s| Prop::from_spec(&s, v, l::TIME_REMAP)))
        .flatten();
    let audio_levels = matches!(
        kind,
        LayerKind::Audio | LayerKind::Footage | LayerKind::PreComp
    )
    .then(|| Prop::read(v, ty, l::AUDIO_LEVELS, Value::Vec2([0.0; 2])));

    let said = |attr: &str| v.value(attr).and_then(Value::as_str);
    // A light that shines all round does not turn, nor what is parented to it.
    let turns =
        kind != LayerKind::Light || matches!(said(li::TYPE), None | Some("spot" | "parallel"));
    let auto_orient = match bae_model::schema::auto_orient(said) {
        "along_path" => AutoOrient::AlongPath,
        "towards_point_of_interest" if turns => AutoOrient::Towards,
        _ => AutoOrient::Off,
    };

    let p = |attr: &str, fallback: Value| Prop::read(v, ty, attr, fallback);
    let position = if setting_bool(v, lt, tr::SEPARATE_DIMENSIONS) {
        Position::Separate(Box::new([
            p(tr::POSITION_X, Value::Float(0.0)),
            p(tr::POSITION_Y, Value::Float(0.0)),
            p(tr::POSITION_Z, Value::Float(0.0)),
        ]))
    } else {
        Position::Combined(p(tr::POSITION, Value::Vec3([0.0; 3])))
    };
    let transform = CompiledTransform {
        anchor: p(tr::ANCHOR_POINT, Value::Vec3([0.0; 3])),
        position,
        scale: p(tr::SCALE, Value::Vec3([100.0; 3])),
        orientation: p(tr::ORIENTATION, Value::Vec3([0.0; 3])),
        rotation_x: p(tr::ROTATION_X, Value::Float(0.0)),
        rotation_y: p(tr::ROTATION_Y, Value::Float(0.0)),
        rotation: p(tr::ROTATION, Value::Float(0.0)),
        opacity: p(tr::OPACITY, Value::Float(100.0)),
        point_of_interest: p(tr::POINT_OF_INTEREST, Value::Vec3([0.0; 3])),
    };

    let camera = (kind == LayerKind::Camera).then(|| CompiledCamera {
        zoom: p(cam::ZOOM, Value::Float(1777.8)),
        depth_of_field: p(cam::DEPTH_OF_FIELD, Value::Bool(false)),
        focus_distance: p(cam::FOCUS_DISTANCE, Value::Float(1777.8)),
        aperture: p(cam::APERTURE, Value::Float(25.3)),
        blur_level: p(cam::BLUR_LEVEL, Value::Float(100.0)),
        iris_shape: p(cam::IRIS_SHAPE, Value::Int(1)),
        iris_rotation: p(cam::IRIS_ROTATION, Value::Float(0.0)),
        iris_roundness: p(cam::IRIS_ROUNDNESS, Value::Float(0.0)),
        iris_aspect_ratio: p(cam::IRIS_ASPECT_RATIO, Value::Float(1.0)),
        iris_diffraction_fringe: p(cam::IRIS_DIFFRACTION_FRINGE, Value::Float(0.0)),
        highlight_gain: p(cam::HIGHLIGHT_GAIN, Value::Float(0.0)),
        highlight_threshold: p(cam::HIGHLIGHT_THRESHOLD, Value::Float(1.0)),
        highlight_saturation: p(cam::HIGHLIGHT_SATURATION, Value::Float(0.0)),
    });
    let mut options: Vec<(&'static str, Prop)> = [
        ("material:casts_shadows", Value::Int(0)),
        ("material:accepts_shadows", Value::Int(1)),
        ("material:accepts_lights", Value::Bool(true)),
        ("material:ambient", Value::Float(100.0)),
        ("material:diffuse", Value::Float(50.0)),
        ("material:specular_intensity", Value::Float(50.0)),
        ("material:specular_shininess", Value::Float(5.0)),
        ("material:metal", Value::Float(100.0)),
        ("material:light_transmission", Value::Float(0.0)),
        ("material:shadow_color", Value::Color([0.0, 0.0, 0.0, 1.0])),
        ("material:appears_in_reflections", Value::Int(1)),
        ("material:reflection_intensity", Value::Float(0.0)),
        ("material:reflection_sharpness", Value::Float(100.0)),
        ("material:reflection_rolloff", Value::Float(0.0)),
        ("material:transparency", Value::Float(0.0)),
        ("material:transparency_rolloff", Value::Float(0.0)),
        ("material:index_of_refraction", Value::Float(1.0)),
    ]
    .into_iter()
    .map(|(a, d)| (a, p(a, d)))
    .collect();
    if matches!(kind, LayerKind::Text | LayerKind::Shape) {
        for (a, d) in [
            ("geometry:bevel_style", Value::Int(1)),
            ("geometry:bevel_direction", Value::Int(1)),
            ("geometry:bevel_depth", Value::Float(2.0)),
            ("geometry:hole_bevel_depth", Value::Float(100.0)),
            ("geometry:extrusion_depth", Value::Float(0.0)),
        ] {
            options.push((a, p(a, d)));
        }
    }
    if kind == LayerKind::Mesh {
        for (a, d) in [
            ("mesh:shape", Value::Enum("cube".into())),
            ("mesh:width", Value::Float(200.0)),
            ("mesh:height", Value::Float(200.0)),
            ("mesh:depth", Value::Float(200.0)),
            ("mesh:length", Value::Float(200.0)),
            ("mesh:radius", Value::Float(100.0)),
            ("mesh:sides", Value::Float(48.0)),
            ("mesh:ring_radius", Value::Float(100.0)),
            ("mesh:pipe_radius", Value::Float(20.0)),
            ("mesh:ring_sides", Value::Float(48.0)),
            ("mesh:pipe_sides", Value::Float(48.0)),
            ("mesh:top_radius", Value::Float(0.0)),
            ("mesh:bottom_radius", Value::Float(100.0)),
            ("mesh:slice_start", Value::Float(0.0)),
            ("mesh:slice_end", Value::Float(360.0)),
            ("mesh:invert_slice", Value::Bool(false)),
            ("mesh:smoothing_angle", Value::Float(40.0)),
            ("mesh:slice_caps", Value::Bool(true)),
            ("mesh:caps", Value::Bool(true)),
            ("mesh:bevel_radius", Value::Float(0.0)),
            ("mesh:bevel_sides", Value::Float(20.0)),
            ("mesh:bevel_top_radius", Value::Float(0.0)),
            ("mesh:bevel_top_sides", Value::Float(20.0)),
            ("mesh:bevel_bottom_radius", Value::Float(0.0)),
            ("mesh:bevel_bottom_sides", Value::Float(20.0)),
            ("mesh:corner_radius", Value::Float(1.0)),
            ("mesh:corner_sides", Value::Float(20.0)),
            ("mesh:top_cap", Value::Bool(true)),
            ("mesh:bottom_cap", Value::Bool(true)),
            ("mesh:base_color", Value::Color([0.8, 0.8, 0.8, 1.0])),
            ("mesh:roughness", Value::Float(30.0)),
            ("mesh:metallic", Value::Float(30.0)),
            ("mesh:emission_color", Value::Color(EMISSION)),
            ("mesh:emission_intensity", Value::Float(0.0)),
        ] {
            options.push((a, p(a, d)));
        }
    }
    if kind == LayerKind::Light {
        options.push((li::CASTS_SHADOWS, p(li::CASTS_SHADOWS, Value::Bool(false))));
    }
    let light = (kind == LayerKind::Light).then(|| CompiledLight {
        light_type: match setting_str(v, lt, li::TYPE).as_deref() {
            Some("parallel") => LightType::Parallel,
            Some("point") => LightType::Point,
            Some("ambient") => LightType::Ambient,
            Some("environment") => LightType::Environment,
            _ => LightType::Spot,
        },
        intensity: p(li::INTENSITY, Value::Float(100.0)),
        color: p(li::COLOR, Value::Color([1.0; 4])),
        cone_angle: p(li::CONE_ANGLE, Value::Float(90.0)),
        cone_feather: p(li::CONE_FEATHER, Value::Float(50.0)),
        falloff: p(li::FALLOFF, Value::Enum("none".into())),
        radius: p(li::RADIUS, Value::Float(500.0)),
        falloff_distance: p(li::FALLOFF_DISTANCE, Value::Float(500.0)),
        casts_shadows: setting_bool(v, lt, li::CASTS_SHADOWS),
        shadow_darkness: p(li::SHADOW_DARKNESS, Value::Float(100.0)),
        shadow_diffusion: p(li::SHADOW_DIFFUSION, Value::Float(0.0)),
        source: None,
        background_visible: setting_bool(v, lt, li::BACKGROUND_VISIBLE),
        background_opacity: p(li::BACKGROUND_OPACITY, Value::Float(100.0)),
        background_blur: p(li::BACKGROUND_BLUR, Value::Float(0.0)),
    });

    let lpath = v.path().clone();
    let child_prims = |folder: &str| -> Vec<PrimPath> {
        lpath
            .child(folder)
            .map(|f| stage.children(&f))
            .unwrap_or_default()
    };
    let masks = child_prims(l::MASKS)
        .into_iter()
        .filter_map(|mp| {
            let mv = stage.prim(&mp)?;
            if !mv.is_a(&PrimType::MASK) {
                return None;
            }
            let mt = &PrimType::MASK;
            let mty = Some(mt);
            Some(CompiledMask {
                name: mv
                    .value(schema::effect::NAME)
                    .and_then(Value::as_str)
                    .unwrap_or(mv.name())
                    .to_owned(),
                mode: setting_str(&mv, mt, mk::MODE).unwrap_or_else(|| "add".into()),
                inverted: setting_bool(&mv, mt, mk::INVERTED),
                shape: Prop::read(
                    &mv,
                    mty,
                    mk::PATH,
                    Value::Bezier(BezierPath::default().into()),
                ),
                feather: Prop::read(&mv, mty, mk::FEATHER, Value::Vec2([0.0; 2])),
                opacity: Prop::read(&mv, mty, mk::OPACITY, Value::Float(100.0)),
                expansion: Prop::read(&mv, mty, mk::EXPANSION, Value::Float(0.0)),
                linear_falloff: setting_str(&mv, mt, "feather_falloff").as_deref()
                    == Some("linear"),
                motion_blur: match setting_str(&mv, mt, "motion_blur").as_deref() {
                    Some("on") => crate::evaluated::MaskMotionBlur::On,
                    Some("off") => crate::evaluated::MaskMotionBlur::Off,
                    _ => crate::evaluated::MaskMotionBlur::SameAsLayer,
                },
                path: mp,
            })
        })
        .collect();
    let compile_effect = |ep: PrimPath| {
        let ev = stage.prim(&ep)?;
        if !ev.is_a(&PrimType::EFFECT) {
            return None;
        }
        crate::effect_params::meet_effect(&ev);
        let et = &PrimType::EFFECT;
        let mut names: Vec<String> = ev.attr_names().into_iter().map(str::to_owned).collect();
        for n in override_names(&ep) {
            if !names.contains(&n) {
                names.push(n);
            }
        }
        let match_name = setting_str(&ev, et, fx::MATCH_NAME).unwrap_or_default();
        let shares: Vec<(String, Share)> = crate::effect_params::effect_params()
            .map_or_else(Vec::new, |defs| defs.shares(&match_name))
            .into_iter()
            .map(|(id, range)| (bae_model::effect::param_attr(id), Share::new(range)))
            .collect();
        let share = |name: &str| Some(shares.iter().find(|(attr, _)| attr == name)?.1);
        let mut params: Vec<(String, Prop)> = names
            .iter()
            .filter_map(|name| {
                let id = name.strip_prefix(fx::PARAM_PREFIX)?;
                let spec = spec_of(&ev, name)?;
                let prop = Prop::from_spec(&spec, &ev, name)?;
                Some((id.to_owned(), prop.shared(share(name))))
            })
            .collect();
        // What the 3D Camera Tracker shows is worked out from what it measured.
        let recorded = crate::camera_points::recorded(&ev);
        if let Some(recorded) = &recorded {
            let shown = crate::camera_points::display_param();
            let spec = crate::camera_points::keyframes(recorded);
            params.retain(|(id, _)| *id != shown);
            let attr = format!("{}{shown}", fx::PARAM_PREFIX);
            params.extend(Prop::from_spec(&spec, &ev, &attr).map(|p| (shown, p)));
        }
        // A parameter left at its default is not stored: it reads as the
        // default (`effect("Gain")("Slider")` on a new Slider Control is 0).
        if let Some(defs) = crate::effect_params::effect_params() {
            for (id, value) in defs.defaults(&match_name) {
                let id = format!("{id:04}");
                if !params.iter().any(|(i, _)| *i == id) {
                    params.push((id, Prop::Static(value)));
                }
            }
            if let Some(state) = ev.value(bae_model::effect::STATE_ATTR)
                && defs.is_plugin(&match_name)
            {
                params.push((
                    bae_model::effect::STATE_PARAM.to_string(),
                    Prop::Static(state.clone()),
                ));
            }
        }
        let fixed_params = params
            .iter()
            .map(|(id, p)| match p {
                Prop::Static(v) => Some((id.clone(), v.clone())),
                _ => None,
            })
            .collect::<Option<BTreeMap<_, _>>>()
            .map(Arc::new);
        Some(CompiledEffect {
            fixed_params,
            names: Default::default(),
            shares,
            name: ev
                .value(fx::NAME)
                .and_then(Value::as_str)
                .unwrap_or(ev.name())
                .to_owned(),
            match_name,
            enabled: setting(&ev, et, fx::ENABLED)
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            mask: setting_ref(&ev, bae_model::effect::MASK_ATTR),
            params,
            children: stage
                .children(&ep)
                .into_iter()
                .filter_map(|cp| compile_generic(stage, &cp, 0, None))
                .collect(),
            _recorded: recorded,
            path: ep,
        })
    };
    let effects = child_prims(l::EFFECTS)
        .into_iter()
        .filter_map(&compile_effect)
        .collect();
    let layer_styles =
        bae_model::layer_styles::effective_styles(stage, v.path()).and_then(compile_effect);
    let trackers = child_prims(l::TRACKERS)
        .into_iter()
        .filter_map(|cp| compile_generic(stage, &cp, 0, None))
        .collect();
    let folder = lpath.child(l::CONTENTS).ok();
    let known = before.filter(|b| {
        let mut above = folder.iter().flat_map(PrimPath::self_and_ancestors);
        !above.any(|p| b.changed.whole.contains(p))
    });
    let (known, changed) = known.map(|b| (b.contents, b.changed)).unzip();
    let contents = compile_prims(
        stage,
        child_prims(l::CONTENTS),
        0,
        known.as_deref().zip(changed.as_ref()),
    );
    let text = (kind == LayerKind::Text)
        .then(|| spec_of(v, l::TEXT_SOURCE).and_then(|s| Prop::from_spec(&s, v, l::TEXT_SOURCE)))
        .flatten();
    let mut text_animators: Vec<Arc<CompiledPrim>> = child_prims(l::ANIMATORS)
        .into_iter()
        .filter_map(|cp| compile_generic(stage, &cp, 0, None))
        .collect();
    let live_selectors = prepare_selectors(&mut text_animators);
    let text_path = (kind == LayerKind::Text)
        .then(|| setting_ref(v, l::TEXT_PATH))
        .flatten()
        .map(|mask| CompiledTextPath {
            mask,
            reverse: p(l::TEXT_REVERSE_PATH, Value::Bool(false)),
            perpendicular: p(l::TEXT_PERPENDICULAR_TO_PATH, Value::Bool(true)),
            force_alignment: p(l::TEXT_FORCE_ALIGNMENT, Value::Bool(false)),
            first_margin: p(l::TEXT_FIRST_MARGIN, Value::Float(0.0)),
            last_margin: p(l::TEXT_LAST_MARGIN, Value::Float(0.0)),
        });

    let published = match &source {
        CompiledSource::Comp { path, .. } => bae_model::essential::properties(stage, path)
            .into_iter()
            .map(|p| Published {
                attr: p.override_attr(),
                name: p.name,
                target: p.target,
                target_attr: p.attr,
            })
            .collect(),
        _ => Vec::new(),
    };
    CompiledLayer {
        name: v
            .value(l::NAME)
            .and_then(|n| n.as_str())
            .unwrap_or(v.name())
            .into(),
        kind,
        timing: layer_timing(v, comp_duration),
        switches,
        source,
        pixel_aspect,
        source_end: time_remap.as_ref().and_then(|_| assumed_end(v)),
        time_remap,
        audio_levels,
        parent: None,
        blend_mode: setting_str(v, lt, l::BLEND_MODE)
            .unwrap_or_else(|| "normal".into())
            .into(),
        track_matte: TrackMatte::from_token(
            setting_str(v, lt, l::TRACK_MATTE)
                .as_deref()
                .unwrap_or("none"),
        ),
        track_matte_layer: None,
        auto_orient,
        transform,
        masks,
        masks_last: false,
        crop: None,
        fit: 1.0,
        effects,
        layer_styles,
        markers: compile_markers(stage, v.path()),
        trackers,
        fixed_contents: fixed_list(&contents),
        contents,
        text,
        fixed_animators: fixed_list(&text_animators),
        text_animators,
        live_selectors,
        text_path,
        text_anchor_grouping: bae_model::AnchorGrouping::from_token(
            setting_str(v, lt, l::TEXT_ANCHOR_GROUPING)
                .as_deref()
                .unwrap_or_default(),
        ),
        text_alignment: spec_of(v, l::TEXT_GROUPING_ALIGNMENT)
            .filter(|_| kind == LayerKind::Text)
            .and_then(|s| Prop::from_spec(&s, v, l::TEXT_GROUPING_ALIGNMENT)),
        text_fill_and_stroke: bae_model::FillAndStroke::from_token(
            setting_str(v, lt, l::TEXT_FILL_AND_STROKE)
                .as_deref()
                .unwrap_or_default(),
        ),
        text_character_blend: setting_str(v, lt, l::TEXT_CHARACTER_BLEND)
            .filter(|mode| kind == LayerKind::Text && mode != "normal")
            .map(Into::into),
        camera,
        options,
        essential: v
            .attr_names()
            .into_iter()
            .filter(|n| n.starts_with(bae_model::essential::OVERRIDE_PREFIX))
            .filter_map(|n| {
                let spec = spec_of(v, n)?;
                Some((n.to_owned(), Prop::from_spec(&spec, v, n)?))
            })
            .collect(),
        published,
        light,
        path: lpath,
        unresolved: false,
        expressions: (false, false),
        steady: (Steady::No, Steady::No),
    }
}

/// The `Project` prims and the footage items of a stage.
type ProjectPrims = (Arc<[PrimPath]>, Arc<[PrimPath]>);

/// [`project_info`], and what it is of.
#[derive(Debug)]
struct Project {
    info: Arc<expr::ProjectInfo>,
    of: ProjectPrims,
    prims: FxHashSet<PrimPath>,
}

impl Project {
    fn new(stage: &Stage, of: ProjectPrims) -> Self {
        Self {
            info: Arc::new(project_info(stage, &of)),
            prims: of.0.iter().chain(of.1.iter()).cloned().collect(),
            of,
        }
    }

    fn is_of(&self, of: &ProjectPrims) -> bool {
        Arc::ptr_eq(&self.of.0, &of.0) && Arc::ptr_eq(&self.of.1, &of.1)
    }

    fn touched_by(&self, change: &bae_model::Change) -> bool {
        let mut at = change.path().self_and_ancestors();
        at.any(|a| self.prims.contains(a))
    }
}

/// The project's settings and footage items (`of`), as expressions read them.
fn project_info(stage: &Stage, of: &ProjectPrims) -> expr::ProjectInfo {
    let mut info = expr::ProjectInfo {
        bit_depth: 8,
        ..Default::default()
    };
    for p in of.0.iter() {
        let Some(v) = stage.prim(p) else { continue };
        info.path = Some(p.clone());
        let pt = &PrimType::PROJECT;
        info.bit_depth = setting_str(&v, pt, "bit_depth")
            .and_then(|d| d.parse().ok())
            .unwrap_or(16);
        info.display_frames = setting_str(&v, pt, "time_display").as_deref() == Some("frames");
        info.linear_blending = setting_bool(&v, pt, "blend_colors_using_gamma_1");
        info.extendscript =
            setting_str(&v, pt, "expression_engine").as_deref() == Some("extendscript");
    }
    for p in of.1.iter() {
        let Some(v) = stage.prim(p) else { continue };
        let name = v
            .value(schema::layer::NAME)
            .and_then(Value::as_str)
            .unwrap_or(v.name())
            .to_owned();
        info.assets.push((name, p.clone(), asset_info(&v)));
    }
    info
}

fn asset_info(av: &PrimView<'_>) -> AssetInfo {
    let at = &PrimType::ASSET;
    let kind = setting_str(av, at, asset::KIND).unwrap_or_else(|| "footage".into());
    let dim = |attr: &str| setting_f64(av, at, attr).unwrap_or(0.0).max(0.0) as u32;
    AssetInfo {
        width: dim(asset::WIDTH),
        height: dim(asset::HEIGHT),
        pixel_aspect: setting_f64(av, at, asset::PIXEL_ASPECT).unwrap_or(1.0),
        frame_rate: setting(av, at, asset::FRAME_RATE).and_then(|v| match v {
            Value::FrameRate(r) => Some(r),
            other => frame_rate_from_value(&other),
        }),
        duration: bae_model::asset::item_duration(av)
            .or_else(|| setting_time(av, at, asset::DURATION)),
        solid_color: (kind == "solid").then(|| match setting(av, at, asset::SOLID_COLOR) {
            Some(Value::Color(c)) => c,
            _ => [0.5, 0.5, 0.5, 1.0],
        }),
        has_video: kind == "solid" || setting_bool(av, at, asset::HAS_VIDEO),
        has_audio: kind != "solid" && setting_bool(av, at, asset::HAS_AUDIO),
        data: (kind == "data")
            .then(|| {
                let text: std::sync::Arc<str> = av.value(bae_model::data::SOURCE)?.as_str()?.into();
                let source = bae_model::data::of_asset(av)?;
                Some(crate::evaluated::DataRef { text, source })
            })
            .flatten(),
        drawing: None,
        kind,
    }
}

/// A still as large as the artboard that is shown, drawn as vector footage is.
fn drawing_info(shown: bae_model::document::Shown) -> AssetInfo {
    let [width, height] = shown.size.map(|v| v.ceil().max(0.0) as u32);
    AssetInfo {
        kind: "vector".into(),
        width,
        height,
        pixel_aspect: 1.0,
        frame_rate: None,
        duration: None,
        solid_color: None,
        has_video: true,
        has_audio: false,
        data: None,
        drawing: Some(shown.drawing),
    }
}

/// The settings of what wiggles that hold each keyframe's value until the
/// next one, whatever its interpolation (measured in AE 26.2.1 on the Wiggly
/// Selector and Wiggle Paths; the phases and amounts move).
fn holds(attr: &str) -> bool {
    matches!(
        attr,
        "wiggles_per_second"
            | "correlation"
            | "wiggle_paths:frequency"
            | "wiggle_paths:correlation"
            | "wiggle_transform:frequency"
            | "wiggle_transform:correlation"
    )
}

/// Shape contents (and any other prim tree under a layer): every attribute compiled,
/// children recursively (prim folders such as a group's `contents` are flattened in).
/// `before`: what it was compiled to, and what changed since.
fn compile_generic(
    stage: &Stage,
    path: &PrimPath,
    depth: usize,
    before: Option<(&Arc<CompiledPrim>, &Changed<'_>)>,
) -> Option<Arc<CompiledPrim>> {
    if depth > 64 {
        return None;
    }
    let before = match before {
        Some((prim, changed)) if !changed.holds.contains(path.as_str()) => {
            return Some(prim.clone());
        }
        other => other.filter(|(_, changed)| !changed.whole.contains(path.as_str())),
    };
    let v = stage.prim(path)?;
    let prim_type = v.prim_type().cloned();
    let mut names: Vec<&str> = v.attr_names();
    if let Some(t) = &prim_type
        && t != &PrimType::TEXT_ANIMATOR
    {
        // Animator properties are optional: only authored ones affect the text.
        // Animatable schema attributes without an opinion still get their default, so
        // consumers see a complete set; a selector has all of its properties (AE:
        // expressions read its menus and seed too).
        for d in bae_model::schema::attr_defs(t) {
            if (d.animatable || *t == PrimType::TEXT_SELECTOR) && !names.contains(&d.name) {
                names.push(d.name);
            }
        }
    }
    let attrs = names
        .into_iter()
        .filter_map(|name| {
            let prop = match spec_of(&v, name) {
                Some(spec) => Prop::from_spec(&spec, &v, name)?,
                None => Prop::Static(default_of(prim_type.as_ref(), name)?),
            };
            let prop = match prop {
                Prop::Curve(c) if holds(name) => Prop::Curve(Box::new(c.held())),
                prop => prop,
            };
            Some((shared_name(name), prop))
        })
        .collect();
    let known = before.map(|(prim, changed)| (prim.children.as_slice(), changed));
    let children = compile_prims(stage, stage.children(path), depth + 1, known);
    let mut prim = CompiledPrim {
        path: path.clone(),
        prim_type,
        attrs,
        children,
        fixed: None,
        selector_expr: None,
    };
    prim.fixed = prim.fixed_form();
    Some(Arc::new(prim))
}

/// The prims at `paths` ([`compile_generic`]).
fn compile_prims(
    stage: &Stage,
    paths: Vec<PrimPath>,
    depth: usize,
    before: Option<(&[Arc<CompiledPrim>], &Changed<'_>)>,
) -> Vec<Arc<CompiledPrim>> {
    let (known, changed) = before.unzip();
    let known = known.unwrap_or_default();
    // The same ones, as while something in one of thousands is dragged.
    if let Some(changed) = changed
        && known.iter().map(|p| &p.path).eq(&paths)
    {
        let prims = known.iter().zip(&paths);
        return prims
            .filter_map(|(prim, path)| match changed.holds.contains(path.as_str()) {
                true => compile_generic(stage, path, depth, Some((prim, changed))),
                false => Some(prim.clone()),
            })
            .collect();
    }
    let known: FxHashMap<&PrimPath, &Arc<CompiledPrim>> =
        known.iter().map(|p| (&p.path, p)).collect();
    paths
        .iter()
        .filter_map(|p| compile_generic(stage, p, depth, known.get(p).copied().zip(changed)))
        .collect()
}

/// `prims` evaluated, shared as is when none of them animates.
pub(crate) fn sample_prims(
    prims: &[Arc<CompiledPrim>],
    fixed: Option<&Arc<[EvaluatedPrim]>>,
    cx: &Cx<'_, '_>,
) -> Arc<[EvaluatedPrim]> {
    match fixed {
        Some(f) => f.clone(),
        None => prims.iter().map(|p| sample_generic(p, cx)).collect(),
    }
}

/// Marks the animators with Wiggly or Expression Selectors as changing every
/// frame and takes the Expression Selectors' Amount expressions out of their
/// properties. Whether there are any.
fn prepare_selectors(animators: &mut [Arc<CompiledPrim>]) -> bool {
    let mut any = false;
    // (They were compiled just now: nobody else has them.)
    for animator in animators.iter_mut().filter_map(Arc::get_mut) {
        let mut live = false;
        for s in animator.children.iter_mut().filter_map(Arc::get_mut) {
            let kind = s.attrs.iter().find_map(|(n, p)| match (&**n, p) {
                ("selector_type", Prop::Static(Value::Enum(k))) => Some(k.clone()),
                _ => None,
            });
            match kind.as_deref() {
                Some("wiggly") => live = true,
                Some("expression") => {
                    live = true;
                    // `amount` carries it in projects from before the 3D Amount.
                    let expression = |s: &CompiledPrim, attr: &str| {
                        s.attrs
                            .iter()
                            .position(|(n, p)| **n == *attr && matches!(p, Prop::Expr(_)))
                    };
                    if let Some(i) =
                        expression(s, "expression_amount").or_else(|| expression(s, "amount"))
                        && let (name, Prop::Expr(e)) = s.attrs.remove(i)
                    {
                        // Other expressions read the value without the expression (AE).
                        s.attrs.insert(i, (name, e.base.clone()));
                        s.selector_expr = Some(e);
                    }
                }
                _ => continue,
            }
            s.fixed = None;
        }
        if live {
            animator.fixed = None;
            any = true;
        }
    }
    any
}

/// The sampled `animators` with their Wiggly Selectors' `time` (seconds) and
/// their Expression Selectors' `values` (three per unit, in [-1, 1]): the
/// expression run for each unit with `textIndex`, `textTotal` and
/// `selectorValue` (the selectors above it, 0–100).
fn finish_selectors(
    compiled: &[Arc<CompiledPrim>],
    animators: &[EvaluatedPrim],
    cx: &Cx<'_, '_>,
    text: &str,
) -> Arc<[EvaluatedPrim]> {
    use crate::text_select as ts;
    animators
        .iter()
        .zip(compiled)
        .enumerate()
        .map(|(index, (animator, compiled))| {
            let mut selectors: Vec<EvaluatedPrim> = Vec::new();
            for (s, c) in animator.children.iter().zip(&compiled.children) {
                let mut s = s.clone();
                match ts::selector_type(&s) {
                    "wiggly" => {
                        let now = Value::Float(cx.lt.as_seconds());
                        s.attrs.insert("time", now);
                    }
                    "expression" => {
                        let count = ts::unit_count(text, ts::based_on(&s));
                        let mut values = Vec::with_capacity(count * 3);
                        // The selectors above this one, as AE hands them in.
                        let above: Vec<(&str, Vec<[f64; 3]>)> = selectors
                            .iter()
                            .enumerate()
                            .filter_map(|(selector, a)| {
                                let place = ts::Place {
                                    animator: index,
                                    selector,
                                };
                                Some((ts::mode(a), ts::unit_values(a, place, count)?))
                            })
                            .collect();
                        for i in 0..count {
                            let v = above
                                .iter()
                                .fold(None, |v, (mode, sv)| Some(ts::combine(mode, v, sv[i])))
                                .unwrap_or([1.0; 3]);
                            let value = match (&c.selector_expr, cx.js) {
                                (Some(e), Some(ctx)) => crate::expr::evaluate_selector(
                                    ctx,
                                    cx,
                                    e,
                                    i,
                                    count,
                                    v.map(|x| x * 100.0),
                                ),
                                (Some(e), None) => amount3(&e.base.sample(cx)),
                                (None, _) => s
                                    .get("expression_amount")
                                    .and_then(amount3)
                                    .or_else(|| s.f64("amount").map(|a| [a; 3])),
                            }
                            .unwrap_or([100.0; 3]);
                            values.extend(value.map(|x| (x / 100.0).clamp(-1.0, 1.0)));
                        }
                        s.attrs.insert("values", Value::FloatList(values));
                    }
                    _ => {}
                }
                selectors.push(s);
            }
            EvaluatedPrim {
                path: animator.path.clone(),
                prim_type: animator.prim_type.clone(),
                attrs: animator.attrs.clone(),
                children: selectors.into(),
            }
        })
        .collect()
}

/// The evaluated form of `prims` when none of them animates.
fn fixed_list(prims: &[Arc<CompiledPrim>]) -> Option<Arc<[EvaluatedPrim]>> {
    prims
        .iter()
        .map(|p| p.fixed.clone())
        .collect::<Option<Vec<_>>>()
        .map(Into::into)
}

// ---------------------------------------------------------------------------
// Sampling
// ---------------------------------------------------------------------------

impl CompiledComp {
    /// Whether nothing of it has changed on `stage` since it was compiled, as far as that is known.
    fn right_for(&self, stage: &Stage) -> bool {
        let (now, at) = (stage.revision(), self.right_at.load(Ordering::Relaxed));
        if now == at || now == self.compiled_at {
            return true;
        }
        let right = stage.holds_since(at, |change| self.deps.touched_by(change));
        if right {
            self.right_at.store(now, Ordering::Relaxed);
        }
        right
    }

    /// The first layer named `name` (AE's `thisComp.layer(name)`), from an
    /// index built on the first lookup.
    pub(crate) fn layer_named(&self, name: &str) -> Option<usize> {
        self.layer_names
            .get_or_init(|| {
                let mut names = rustc_hash::FxHashMap::default();
                for (i, l) in self.layers.iter().enumerate() {
                    names.entry(l.name.clone()).or_insert(i);
                }
                names
            })
            .get(name)
            .copied()
    }
}

/// For each layer of a compiled comp the one of an earlier evaluation at the
/// same time, if it is still what sampling it again would give
/// ([`Evaluator::evaluate_comp_shared`]).
pub(crate) type Reuse = Vec<Option<EvaluatedLayer>>;

impl CompiledComp {
    /// When layer `i` is there.
    fn timing(&self, i: usize) -> &LayerTiming {
        self.timings.get(i).unwrap_or(&self.layers[i].timing)
    }

    /// Evaluates the comp at `time`; `frame`: the time that says which layers
    /// are on, another one for a shutter sample. With `reuse`, the layers it does not
    /// sample again are taken as they are, except what depends on other
    /// layers (visibility under solo, matrices, camera and light state),
    /// which is worked out for every layer as without it.
    pub(crate) fn evaluate(
        &self,
        time: Time,
        frame: Time,
        comp_id: usize,
        js: Option<&Ctx<'_>>,
        reuse: Option<Reuse>,
    ) -> EvaluatedComp {
        let n = self.layers.len();
        let mut kept = reuse.unwrap_or_default();
        kept.resize_with(n, || None);
        let sampled: Vec<bool> = kept.iter().map(Option::is_none).collect();
        // The kinds of layers one is soloed among.
        let mut soloed: Vec<SoloGroup> = Vec::new();
        for l in &self.layers {
            let group = l.kind.solo_group();
            if l.switches.solo && l.switches.enabled && !soloed.contains(&group) {
                soloed.push(group);
            }
        }
        let shown = |l: &CompiledLayer, active: bool| {
            let solo = l.switches.solo || !soloed.contains(&l.kind.solo_group());
            l.switches.enabled && active && solo
        };

        // Expressions: memoise them first so long chains stay shallow (see
        // warm_up). Fast-path ones read only their own property: no chains.
        if js.is_some() && self.has_js_expressions {
            let mut props: Vec<(usize, &ExprProp)> = Vec::new();
            for (i, l) in self.layers.iter().enumerate() {
                l.for_each_expr(|e| {
                    if e.chains() {
                        props.push((i, e));
                    }
                });
            }
            let cx_of = |i: usize| Cx {
                comp: comp_id,
                layer: i,
                ct: time,
                lt: self.timing(i).layer_time(time),
                js,
            };
            expr::warm_up(
                props.len(),
                |k| {
                    let (i, e) = props[k];
                    expr::evaluate(js.expect("js"), &cx_of(i), e);
                },
                |k| {
                    let (i, e) = props[k];
                    expr::memoize_pre(&cx_of(i), e);
                },
            );
        }

        // Pass 1: everything that does not depend on other layers.
        let mut out: Vec<EvaluatedLayer> = self
            .layers
            .iter()
            .enumerate()
            .map(|(i, layer)| {
                if let Some(mut l) = kept[i].take() {
                    // (Others may have come above it.)
                    l.index = i;
                    l.parent = layer.parent;
                    l.track_matte = layer.track_matte;
                    l.track_matte_layer = layer.track_matte_layer;
                    // As sampled: the later passes work the rest out again.
                    l.visible = shown(layer, l.active);
                    l.transform.auto_orient = AutoOrientRotation::None;
                    l.local_matrix = DMat4::IDENTITY;
                    l.world_matrix = DMat4::IDENTITY;
                    l.flat_matrix = DMat4::IDENTITY;
                    l.camera = None;
                    l.light = None;
                    l.material = None;
                    l.geometry = None;
                    l.mesh = None;
                    return l;
                }
                let timing = self.timing(i);
                let lt = timing.layer_time(time);
                let cx = Cx {
                    comp: comp_id,
                    layer: i,
                    ct: time,
                    lt,
                    js,
                };
                let active = timing.is_active(frame);
                let visible = shown(layer, active);
                let tf = sample_transform(layer, &cx);
                EvaluatedLayer {
                    pace: Pace::Unknown,
                    stays: None,
                    path: layer.path.clone(),
                    name: layer.name.clone(),
                    kind: layer.kind,
                    index: i,
                    timing: *timing,
                    layer_time: lt,
                    active,
                    visible,
                    switches: layer.switches,
                    source: sample_source(layer, &cx),
                    motion_blur_times: if self.motion_blur.enabled && layer.switches.motion_blur {
                        self.motion_blur.sample_times(
                            time,
                            self.frame_rate,
                            self.motion_blur.samples,
                        )
                    } else {
                        Vec::new()
                    },
                    // The comp switches decide in the renderer: nested, the
                    // comps and pre-comp layers above count (AE).
                    frame_blend_span: (layer.switches.frame_blending != FrameBlending::Off
                        && matches!(layer.source, CompiledSource::Asset(..)))
                    .then(|| source_span(layer, &cx, self.frame_rate.frame_duration())),
                    parent: layer.parent,
                    opacity: (tf.opacity / 100.0).clamp(0.0, 1.0),
                    local_matrix: DMat4::IDENTITY,
                    world_matrix: DMat4::IDENTITY,
                    flat_matrix: DMat4::IDENTITY,
                    transform: tf,
                    blend_mode: layer.blend_mode.clone(),
                    track_matte: layer.track_matte,
                    track_matte_layer: layer.track_matte_layer,
                    masks: layer.masks_at(&cx),
                    masks_last: layer.masks_last,
                    transition: None,
                    effects: layer
                        .effects
                        .iter()
                        .map(|e| sample_effect(e, &cx))
                        .collect(),
                    layer_styles: layer.layer_styles.as_ref().map(|e| sample_effect(e, &cx)),
                    contents: sample_prims(&layer.contents, layer.fixed_contents.as_ref(), &cx),
                    text: layer.text.as_ref().and_then(|p| match p.sample(&cx) {
                        Value::TextDocument(doc) => Some(doc),
                        _ => None,
                    }),
                    text_animators: sample_prims(
                        &layer.text_animators,
                        layer.fixed_animators.as_ref(),
                        &cx,
                    ),
                    text_path: layer.text_path_at(&cx),
                    text_fill_and_stroke: layer.text_fill_and_stroke,
                    text_character_blend: layer.text_character_blend.clone(),
                    text_anchor: layer.text_anchor_at(&cx),
                    camera: None,
                    light: None,
                    material: None,
                    geometry: None,
                    mesh: None,
                    depends_on: Vec::new(),
                    read_precomps: Vec::new(),
                }
            })
            .collect();

        // Wiggly and Expression Selectors: the time, and the expression's
        // value for every text unit.
        for (i, layer) in self.layers.iter().enumerate() {
            if layer.live_selectors && sampled[i] {
                let cx = Cx {
                    comp: comp_id,
                    layer: i,
                    ct: time,
                    lt: self.timing(i).layer_time(time),
                    js,
                };
                let text = out[i].text.as_ref().map(|d| d.text.clone());
                out[i].text_animators = finish_selectors(
                    &layer.text_animators,
                    &out[i].text_animators,
                    &cx,
                    text.as_deref().unwrap_or(""),
                );
            }
        }

        // Pass 2: matrices. Cameras and lights first (orient-towards-camera needs the
        // active camera), then everything else.
        let mut world: Vec<Option<DMat4>> = vec![None; n];
        let camera = out
            .iter()
            .position(|l| l.kind == LayerKind::Camera && l.visible);
        let is_cam_or_light =
            |i: &usize| matches!(self.layers[*i].kind, LayerKind::Camera | LayerKind::Light);
        let order: Vec<usize> = (0..n)
            .filter(is_cam_or_light)
            .chain((0..n).filter(|i| !is_cam_or_light(i)))
            .collect();
        let mut visiting = Vec::new();
        for i in order {
            self.world_matrix(i, &mut out, &mut world, camera, &mut visiting, comp_id, js);
        }
        // Camera / light state needs the final world matrices.
        for (i, layer) in self.layers.iter().enumerate() {
            let cx = Cx {
                comp: comp_id,
                layer: i,
                ct: time,
                lt: out[i].layer_time,
                js,
            };
            let wm = out[i].world_matrix;
            let poi = layer.transform.point_of_interest.vec3(&cx);
            if out[i].switches.three_d {
                let opt = |attr: &str| {
                    layer
                        .options
                        .iter()
                        .find(|(n, _)| *n == attr)
                        .map(|(_, p)| p.sample(&cx))
                };
                let percent = |attr: &str, default: f64| {
                    opt(attr).and_then(|v| v.as_f64()).unwrap_or(default)
                };
                // Older projects stored the shadow switches as booleans.
                let mode = |attr: &str, default: u8| match opt(attr) {
                    Some(Value::Bool(on)) => u8::from(on),
                    Some(v) => v
                        .as_f64()
                        .map_or(default, |n| n.round().clamp(0.0, 2.0) as u8),
                    None => default,
                };
                out[i].material = Some(crate::evaluated::MaterialState {
                    casts_shadows: mode("material:casts_shadows", 0),
                    light_transmission: percent("material:light_transmission", 0.0),
                    accepts_shadows: mode("material:accepts_shadows", 1),
                    accepts_lights: opt("material:accepts_lights")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true),
                    ambient: percent("material:ambient", 100.0),
                    diffuse: percent("material:diffuse", 50.0),
                    specular_intensity: percent("material:specular_intensity", 50.0),
                    specular_shininess: percent("material:specular_shininess", 5.0),
                    metal: percent("material:metal", 100.0),
                    shadow_color: match opt("material:shadow_color") {
                        Some(Value::Color(c)) => c,
                        _ => [0.0, 0.0, 0.0, 1.0],
                    },
                    appears_in_reflections: mode("material:appears_in_reflections", 1),
                    reflection_intensity: percent("material:reflection_intensity", 0.0),
                    reflection_sharpness: percent("material:reflection_sharpness", 100.0),
                    reflection_rolloff: percent("material:reflection_rolloff", 0.0),
                    transparency: percent("material:transparency", 0.0),
                    transparency_rolloff: percent("material:transparency_rolloff", 0.0),
                    index_of_refraction: percent("material:index_of_refraction", 1.0),
                });
                if matches!(layer.kind, LayerKind::Text | LayerKind::Shape) {
                    let int = |attr: &str, default: u8| {
                        opt(attr)
                            .and_then(|v| v.as_f64())
                            .map_or(default, |n| n.round().clamp(0.0, 255.0) as u8)
                    };
                    out[i].geometry = Some(crate::evaluated::GeometryState {
                        bevel_style: int("geometry:bevel_style", 1),
                        bevel_direction: int("geometry:bevel_direction", 1),
                        bevel_depth: percent("geometry:bevel_depth", 2.0),
                        hole_bevel_depth: percent("geometry:hole_bevel_depth", 100.0),
                        extrusion_depth: percent("geometry:extrusion_depth", 0.0).max(0.0),
                    });
                }
                if layer.kind == LayerKind::Mesh {
                    let num = |attr: &str, default: f64| percent(attr, default).max(0.0);
                    let on = |attr: &str| opt(attr).and_then(|v| v.as_bool()).unwrap_or(true);
                    out[i].mesh = Some(crate::evaluated::MeshState {
                        shape: opt("mesh:shape")
                            .and_then(|v| v.as_str().map(str::to_owned))
                            .unwrap_or_else(|| "cube".to_owned()),
                        width: num("mesh:width", 200.0),
                        height: num("mesh:height", 200.0),
                        depth: num("mesh:depth", 200.0),
                        length: num("mesh:length", 200.0),
                        radius: num("mesh:radius", 100.0),
                        sides: num("mesh:sides", 48.0),
                        ring_radius: num("mesh:ring_radius", 100.0),
                        pipe_radius: num("mesh:pipe_radius", 20.0),
                        ring_sides: num("mesh:ring_sides", 48.0),
                        pipe_sides: num("mesh:pipe_sides", 48.0),
                        top_radius: num("mesh:top_radius", 0.0),
                        bottom_radius: num("mesh:bottom_radius", 100.0),
                        top_cap: on("mesh:top_cap"),
                        bottom_cap: on("mesh:bottom_cap"),
                        slice_start: percent("mesh:slice_start", 0.0),
                        slice_end: percent("mesh:slice_end", 360.0),
                        invert_slice: opt("mesh:invert_slice")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false),
                        smoothing_angle: num("mesh:smoothing_angle", 40.0),
                        slice_caps: on("mesh:slice_caps"),
                        caps: on("mesh:caps"),
                        bevel_radius: num("mesh:bevel_radius", 0.0),
                        bevel_sides: num("mesh:bevel_sides", 20.0),
                        bevel_top_radius: num("mesh:bevel_top_radius", 0.0),
                        bevel_top_sides: num("mesh:bevel_top_sides", 20.0),
                        bevel_bottom_radius: num("mesh:bevel_bottom_radius", 0.0),
                        bevel_bottom_sides: num("mesh:bevel_bottom_sides", 20.0),
                        corner_radius: num("mesh:corner_radius", 1.0),
                        corner_sides: num("mesh:corner_sides", 20.0),
                        base_color: match opt("mesh:base_color") {
                            Some(Value::Color(c)) => c,
                            _ => [0.8, 0.8, 0.8, 1.0],
                        },
                        roughness: num("mesh:roughness", 30.0),
                        metallic: num("mesh:metallic", 30.0),
                        emission_color: match opt("mesh:emission_color") {
                            Some(Value::Color(c)) => c,
                            _ => EMISSION,
                        },
                        emission_intensity: num("mesh:emission_intensity", 0.0),
                    });
                }
            }
            if let Some(cm) = &layer.camera {
                out[i].camera = Some(CameraState {
                    two_node: layer.auto_orient == AutoOrient::Towards,
                    zoom: cm.zoom.f64(&cx),
                    depth_of_field: cm.depth_of_field.on(&cx),
                    focus_distance: cm.focus_distance.f64(&cx),
                    aperture: cm.aperture.f64(&cx),
                    blur_level: cm.blur_level.f64(&cx),
                    iris: crate::evaluated::Iris {
                        shape: cm.iris_shape.f64(&cx).round().clamp(1.0, 10.0) as u32,
                        rotation: cm.iris_rotation.f64(&cx),
                        roundness: cm.iris_roundness.f64(&cx),
                        aspect_ratio: cm.iris_aspect_ratio.f64(&cx),
                        diffraction_fringe: cm.iris_diffraction_fringe.f64(&cx),
                        highlight_gain: cm.highlight_gain.f64(&cx),
                        highlight_threshold: cm.highlight_threshold.f64(&cx),
                        highlight_saturation: cm.highlight_saturation.f64(&cx),
                    },
                    point_of_interest: poi,
                    world_matrix: wm,
                });
            }
            if let Some(lg) = &layer.light {
                out[i].light = Some(LightState {
                    light_type: lg.light_type,
                    intensity: lg.intensity.f64(&cx),
                    color: match lg.color.sample(&cx) {
                        Value::Color(c) => c,
                        _ => [1.0; 4],
                    },
                    cone_angle: lg.cone_angle.f64(&cx),
                    cone_feather: lg.cone_feather.f64(&cx),
                    falloff: match lg.falloff.sample(&cx).as_str() {
                        Some("smooth") => LightFalloff::Smooth,
                        Some("inverse_square_clamped") => LightFalloff::InverseSquareClamped,
                        _ => LightFalloff::None,
                    },
                    radius: lg.radius.f64(&cx),
                    falloff_distance: lg.falloff_distance.f64(&cx),
                    casts_shadows: lg.casts_shadows,
                    shadow_darkness: lg.shadow_darkness.f64(&cx),
                    shadow_diffusion: lg.shadow_diffusion.f64(&cx),
                    point_of_interest: poi,
                    world_matrix: wm,
                    source: lg.source,
                    background_visible: lg.background_visible,
                    background_opacity: lg.background_opacity.f64(&cx),
                    background_blur: lg.background_blur.f64(&cx),
                });
            }
        }

        // Their expressions were evaluated by now (or an evaluation before, which said so).
        let epoch = js.map(|_| self.epoch);
        let mut all_stay = true;
        for (l, layer) in out.iter_mut().zip(&self.layers) {
            let (draws, lies) = l.stays.unwrap_or_else(|| {
                let (draws, lies) = layer.steady;
                (
                    draws.holds(epoch, |f| layer.for_each_content(f)),
                    lies.holds(epoch, |f| layer.for_each_place(f)),
                )
            });
            l.stays = Some((draws, lies));
            l.pace = layer.pace(draws);
            let t = &layer.timing;
            let always = t.in_point.min(t.out_point) <= Time::ZERO
                && t.in_point.max(t.out_point) >= self.duration;
            all_stay = all_stay && always && lies;
        }
        EvaluatedComp {
            pace: match all_stay {
                true => Pace::Still,
                false => Pace::Unknown,
            },
            path: self.path.clone(),
            time,
            width: self.width,
            height: self.height,
            pixel_aspect: self.pixel_aspect,
            frame_rate: self.frame_rate,
            duration: self.duration,
            bg_color: self.bg_color,
            motion_blur: self.motion_blur,
            frame_blending: self.frame_blending,
            advanced_3d: self.advanced_3d,
            layers: out,
            camera,
            default_camera: self.default_camera,
            errors: Vec::new(),
            outer: Vec::new(),
            unseen: false,
        }
    }

    /// How layer `i`'s pixels and those of the space its position is in (the
    /// comp's, or its parent's) are shaped.
    fn square_pixels(&self, i: usize) -> SquarePixels {
        let own = |i: usize| self.layers[i].pixel_aspect.unwrap_or(self.pixel_aspect);
        SquarePixels {
            parent: self.layers[i].parent.map_or(self.pixel_aspect, own),
            own: own(i),
        }
    }

    /// Orient Towards Camera (AE-ANI-021): layer `i`'s front, local -z, faces the
    /// camera at `eye`, upright in the comp, however its parent turns.
    fn towards_camera(
        &self,
        i: usize,
        position: DVec3,
        parent: Option<DMat4>,
        eye: DVec3,
    ) -> AutoOrientRotation {
        let Some(parent) = parent else {
            return look_along(self.square_pixels(i).dir(position - eye));
        };
        let away = parent.transform_point3(position) - eye;
        let square = DVec3::new(self.pixel_aspect, 1.0, 1.0);
        look_along_in_comp(away * square, parent)
    }

    /// World matrix of layer `i` (memoised in `world`; parent cycles are cut). A parent can
    /// have a parent, and so on through thousands of layers (`chain`: room to list them):
    /// the farthest one comes first, nothing here calls itself.
    #[allow(clippy::too_many_arguments)]
    fn world_matrix(
        &self,
        i: usize,
        out: &mut [EvaluatedLayer],
        world: &mut [Option<DMat4>],
        camera: Option<usize>,
        chain: &mut Vec<usize>,
        comp_id: usize,
        js: Option<&Ctx<'_>>,
    ) -> DMat4 {
        if let Some(m) = world[i] {
            return m;
        }
        chain.clear();
        chain.push(i);
        let mut above = self.layers[i].parent;
        while let Some(p) = above.filter(|&p| world[p].is_none()) {
            if chain.contains(&p) {
                above = None;
                break;
            }
            chain.push(p);
            above = self.layers[p].parent;
        }
        let mut m = above.and_then(|p| world[p]);
        while let Some(i) = chain.pop() {
            m = Some(self.placed_in(i, m, out, world, camera, comp_id, js));
        }
        m.expect("the layer itself is in the chain")
    }

    /// World matrix of layer `i` in its parent, which is at `parent_world`.
    #[allow(clippy::too_many_arguments)]
    fn placed_in(
        &self,
        i: usize,
        parent_world: Option<DMat4>,
        out: &mut [EvaluatedLayer],
        world: &mut [Option<DMat4>],
        camera: Option<usize>,
        comp_id: usize,
        js: Option<&Ctx<'_>>,
    ) -> DMat4 {
        let layer = &self.layers[i];
        let cx = Cx {
            comp: comp_id,
            layer: i,
            ct: out[i].timing.comp_time(out[i].layer_time),
            lt: out[i].layer_time,
            js,
        };
        let three_d = out[i].switches.three_d;
        let mut tf = out[i].transform;
        let square = self.square_pixels(i);
        tf.auto_orient = match (layer.auto_orient, layer.kind) {
            (AutoOrient::Off, _) => AutoOrientRotation::None,
            (AutoOrient::AlongPath, _) => along_path(layer, &cx, three_d, self.tick()),
            (AutoOrient::Towards, LayerKind::Camera | LayerKind::Light) => {
                look_along(square.dir(layer.transform.point_of_interest.vec3(&cx) - tf.position))
            }
            (AutoOrient::Towards, _) if three_d => {
                let default = || self.default_camera().0;
                let eye = camera.and_then(|c| world[c]).unwrap_or_else(default);
                self.towards_camera(i, tf.position, parent_world, eye.w_axis.truncate())
            }
            _ => AutoOrientRotation::None,
        };
        let camera = matches!(layer.kind, LayerKind::Camera | LayerKind::Light);
        let local = square.matrix(
            &tf,
            if camera {
                tf.camera_matrix()
            } else {
                tf.matrix(three_d)
            },
            camera,
        );
        // A 2D layer sees every ancestor as a 2D transform (position xy, Z rotation,
        // scale xy, anchor xy), 3D ones included: orientation, X/Y rotation and z
        // are ignored (measured in AE 26; AE-ANI-016 guessed an orthographic flatten).
        let own = if three_d || camera {
            square.matrix(&tf, tf.matrix(false), false)
        } else {
            local
        };
        let flat = match (layer.parent, parent_world) {
            (Some(p), Some(_)) => out[p].flat_matrix * own,
            _ => own,
        };
        let m = match parent_world {
            Some(p) if three_d => p * local,
            Some(_) => flat,
            None => local,
        };
        out[i].transform = tf;
        out[i].local_matrix = local;
        // (What is parented to it follows the sheared one.)
        out[i].world_matrix = match self.advanced_3d && three_d && !camera {
            true => unsheared(m),
            false => m,
        };
        out[i].flat_matrix = flat;
        world[i] = Some(m);
        m
    }
}

/// `m` as the Advanced 3D renderer places a layer (AE 26.2.1): one turned under a
/// parent of uneven Scale is not sheared. Its x axis stays, y keeps what is across
/// x, and z what is across both.
fn unsheared(m: DMat4) -> DMat4 {
    let [x, y, z] = [m.x_axis, m.y_axis, m.z_axis].map(DVec4::truncate);
    let across = |v: DVec3, axis: DVec3| match axis.try_normalize() {
        Some(axis) => v - axis * v.dot(axis),
        None => v,
    };
    let y = across(y, x);
    let z = across(across(z, x), y);
    DMat4::from_cols(m.x_axis, y.extend(0.0), z.extend(0.0), m.w_axis)
}

fn sample_transform(layer: &CompiledLayer, cx: &Cx<'_, '_>) -> Transform {
    let t = &layer.transform;
    let three_d = layer.switches.three_d;
    let mut position = match &t.position {
        Position::Combined(p) => p.vec3(cx),
        Position::Separate(xyz) => DVec3::new(xyz[0].f64(cx), xyz[1].f64(cx), xyz[2].f64(cx)),
    };
    let mut anchor = t.anchor.vec3(cx);
    let mut scale = match t.scale.sample(cx) {
        Value::Vec2([x, y]) => DVec3::new(x, y, 100.0),
        other => vec3(&other),
    };
    if layer.fit != 1.0 {
        (scale.x, scale.y) = (scale.x * layer.fit, scale.y * layer.fit);
    }
    if !three_d {
        position.z = 0.0;
        anchor.z = 0.0;
    }
    Transform {
        anchor_point: anchor,
        position,
        scale,
        orientation: if three_d {
            t.orientation.vec3(cx)
        } else {
            DVec3::ZERO
        },
        rotation: DVec3::new(
            if three_d { t.rotation_x.f64(cx) } else { 0.0 },
            if three_d { t.rotation_y.f64(cx) } else { 0.0 },
            t.rotation.f64(cx),
        ),
        opacity: t.opacity.f64(cx),
        auto_orient: AutoOrientRotation::None,
    }
}

/// Orient Along Path (AE-ANI-019/020): direction of travel of Position at `lt`.
fn along_path(
    layer: &CompiledLayer,
    cx: &Cx<'_, '_>,
    three_d: bool,
    tick: Time,
) -> AutoOrientRotation {
    let d = position_direction(layer, cx, tick);
    let Some(d) = d else {
        return AutoOrientRotation::None;
    };
    if !three_d {
        if d.x == 0.0 && d.y == 0.0 {
            return AutoOrientRotation::None;
        }
        return AutoOrientRotation::Angle(d.y.atan2(d.x).to_degrees());
    }
    // 3D layers, cameras and lights alike: local +z along the path, no roll
    // (measured in AE 26 for AV layers).
    look_along(d)
}

/// Direction of motion of a layer's position, as AE computes it: a forward difference
/// over one step of its 1/1024-frame time grid (`tick`, comp time) from the quantized
/// time, kept inside the keyframe range so the first/last segments keep their tangent.
/// A position with an expression goes by what that gives, keyframes or not (AE 26.2.1).
fn position_direction(layer: &CompiledLayer, cx: &Cx<'_, '_>, tick: Time) -> Option<DVec3> {
    let written = match &layer.transform.position {
        Position::Combined(p) => matches!(p, Prop::Expr(_)),
        Position::Separate(xyz) => xyz.iter().any(|p| matches!(p, Prop::Expr(_))),
    };
    let range = match &layer.transform.position {
        _ if written => (Time(i64::MIN / 4), Time(i64::MAX / 4)),
        Position::Combined(p) => p.curve()?.time_range(),
        Position::Separate(xyz) => {
            let ranges: Vec<(Time, Time)> = xyz
                .iter()
                .filter_map(|p| p.curve().map(Curve::time_range))
                .collect();
            if ranges.is_empty() {
                return None;
            }
            (
                ranges.iter().map(|r| r.0).min().expect("non-empty"),
                ranges.iter().map(|r| r.1).max().expect("non-empty"),
            )
        }
    };
    if range.0 >= range.1 {
        return None;
    }
    let q = Time((cx.ct.0 as f64 / tick.0 as f64).round() as i64 * tick.0);
    let (mut a, mut b) = (
        layer.timing.layer_time(q),
        layer.timing.layer_time(q + tick),
    );
    if a > b {
        std::mem::swap(&mut a, &mut b);
    }
    let h = b - a;
    if h.0 <= 0 || range.1 - range.0 < h {
        return None;
    }
    if a < range.0 {
        (a, b) = (range.0, range.0 + h);
    } else if b > range.1 {
        (a, b) = (range.1 - h, range.1);
    }
    let pos = |t: Time| {
        let cx = cx.at_layer_time(t, &layer.timing);
        match &layer.transform.position {
            Position::Combined(p) => p.vec3(&cx),
            Position::Separate(xyz) => {
                DVec3::new(xyz[0].f64(&cx), xyz[1].f64(&cx), xyz[2].f64(&cx))
            }
        }
    };
    let d = pos(b) - pos(a);
    (d.length_squared() > 0.0).then_some(d)
}

/// The source time one comp frame `frame` spans around now: the time remap's
/// change over the frame centred here, or the frame scaled by the stretch.
fn source_span(layer: &CompiledLayer, cx: &Cx<'_, '_>, frame: Time) -> Time {
    let Some(p) = &layer.time_remap else {
        let stretch = layer.timing.stretch.abs().max(1.0);
        return Time((frame.0 as f64 * 100.0 / stretch).round() as i64);
    };
    let at = |ct: Time| {
        remapped(
            layer,
            p,
            &cx.at_layer_time(layer.timing.layer_time(ct), &layer.timing),
        )
    };
    let half = Time(frame.0 / 2);
    Time((at(cx.ct + half) - at(cx.ct - half)).0.abs())
}

/// The source time Time Remap gives.
fn remapped(layer: &CompiledLayer, remap: &Prop, cx: &Cx<'_, '_>) -> Time {
    let time = match remap.sample(cx) {
        Value::Time(t) => t,
        other => Time::from_seconds(num(&other)),
    };
    layer.source_end.map_or(time, |end| time.min(end))
}

fn sample_source(layer: &CompiledLayer, cx: &Cx<'_, '_>) -> LayerSource {
    let source_time = match &layer.time_remap {
        Some(p) => remapped(layer, p, cx),
        None => cx.lt,
    };
    match &layer.source {
        CompiledSource::None => LayerSource::None,
        CompiledSource::Asset(a, info) => LayerSource::Asset {
            asset: a.clone(),
            time: source_time,
            info: info.clone(),
        },
        CompiledSource::Comp {
            path,
            rate,
            preserve,
            ..
        } => LayerSource::Comp {
            comp: path.clone(),
            time: nested_comp_time(source_time, *rate, *preserve),
            nested: None,
        },
    }
}

fn sample_mask(m: &CompiledMask, cx: &Cx<'_, '_>) -> EvaluatedMask {
    EvaluatedMask {
        path: m.path.clone(),
        mode: m.mode.clone(),
        inverted: m.inverted,
        shape: match m.shape.sample(cx) {
            Value::Bezier(b) => Arc::unwrap_or_clone(b),
            _ => BezierPath::default(),
        },
        feather: match m.feather.sample(cx) {
            Value::Vec2(f) => f,
            Value::Float(f) => [f, f],
            _ => [0.0; 2],
        },
        opacity: (m.opacity.f64(cx) / 100.0).clamp(0.0, 1.0),
        expansion: m.expansion.f64(cx),
        linear_falloff: m.linear_falloff,
        motion_blur: m.motion_blur,
    }
}

impl CompiledLayer {
    fn masks_at(&self, cx: &Cx<'_, '_>) -> Vec<EvaluatedMask> {
        let mut out: Vec<_> = self.masks.iter().map(|m| sample_mask(m, cx)).collect();
        if let Some(crop) = &self.crop {
            let [left, top, right, bottom] = [0, 1, 2, 3].map(|i| crop.sides[i].f64(cx) / 100.0);
            let (w, h) = (f64::from(crop.size.0), f64::from(crop.size.1));
            let (x1, y1) = (left * w, top * h);
            let (x2, y2) = (((1.0 - right) * w).max(x1), ((1.0 - bottom) * h).max(y1));
            out.push(EvaluatedMask {
                path: self.path.clone(),
                mode: if out.is_empty() { "add" } else { "intersect" }.into(),
                inverted: false,
                shape: BezierPath {
                    vertices: vec![[x1, y1], [x2, y1], [x2, y2], [x1, y2]],
                    in_tangents: vec![[0.0; 2]; 4],
                    out_tangents: vec![[0.0; 2]; 4],
                    closed: true,
                    feather: Vec::new(),
                },
                feather: [0.0; 2],
                opacity: 1.0,
                expansion: 0.0,
                linear_falloff: false,
                motion_blur: Default::default(),
            });
        }
        out
    }
}

fn sample_effect(e: &CompiledEffect, cx: &Cx<'_, '_>) -> EvaluatedEffect {
    let params = match &e.fixed_params {
        Some(fixed) => fixed.clone(),
        None => Arc::new(
            e.params
                .iter()
                .map(|(id, p)| (id.clone(), p.sample(cx)))
                .collect(),
        ),
    };
    EvaluatedEffect {
        path: e.path.clone(),
        match_name: e.match_name.clone(),
        enabled: e.enabled,
        params,
        children: e.children.iter().map(|c| sample_generic(c, cx)).collect(),
        mask: e.mask.clone(),
    }
}

fn sample_generic(p: &CompiledPrim, cx: &Cx<'_, '_>) -> EvaluatedPrim {
    if let Some(fixed) = &p.fixed {
        return fixed.clone();
    }
    EvaluatedPrim {
        path: p.path.clone(),
        prim_type: p.prim_type.clone(),
        attrs: Attrs::new(
            p.attrs
                .iter()
                .map(|(n, v)| (n.clone(), v.sample(cx)))
                .collect(),
        ),
        children: p.children.iter().map(|c| sample_generic(c, cx)).collect(),
    }
}

// ---------------------------------------------------------------------------
// Public entry points
// ---------------------------------------------------------------------------

/// A pre-comp compiled for pre-comp layers ([`Evaluator::instance`]).
#[derive(Debug)]
struct Instance {
    compiled: Arc<CompiledComp>,
    /// The comp's dependencies, the layers and the comp's list.
    deps: Deps,
    /// Values taken at the layers' times (a time-remapped layer's keyed
    /// values, expressions): those times.
    held: Option<Vec<Time>>,
}

/// So many comps can be in each other, the outermost counted: one further in is not
/// evaluated (deeper nesting in practice means a reference loop through several comps).
pub const MAX_NESTING: usize = 64;

/// The comps the evaluators of this process have compiled: the viewer, playback on its threads, a
/// drag and the panels all look at the same comp, and each would compile it again and keep its
/// own. A copy of a stage has the revision of it, so what is right for one is for the other.
static SHARED: Mutex<BTreeMap<PrimPath, Vec<Weak<CompiledComp>>>> = Mutex::new(BTreeMap::new());

/// `comp` as another evaluator compiled it, if nothing of it has changed since.
fn shared_comp(stage: &Stage, comp: &PrimPath) -> Option<Arc<CompiledComp>> {
    // (Nobody waits while the changes are looked at.)
    let known: Vec<Arc<CompiledComp>> = {
        let shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
        let versions = shared.get(comp)?.iter().rev();
        versions.filter_map(Weak::upgrade).collect()
    };
    known.into_iter().find(|c| c.right_for(stage))
}

/// Has the other evaluators use `comp`; the one to use, which is another's when that compiled it
/// in the meantime. One with expressions is each one's own: what an expression settled on
/// ([`ExprProp::settled`]) can come from other comps, which can be others for them.
fn share_comp(stage: &Stage, comp: Arc<CompiledComp>) -> Arc<CompiledComp> {
    if comp.has_expressions {
        return comp;
    }
    // (The stage notes its changes from the first time it is asked for them.)
    let _ = stage.changes_since(stage.revision());
    let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    if !shared.contains_key(&comp.path) && shared.len().is_power_of_two() {
        shared.retain(|_, versions| versions.iter().any(|c| c.strong_count() > 0));
    }
    let versions = shared.entry(comp.path.clone()).or_default();
    versions.retain(|c| c.strong_count() > 0);
    let mut others = versions.iter().filter_map(Weak::upgrade);
    if let Some(other) = others.find(|c| c.compiled_at == comp.compiled_at) {
        return other;
    }
    versions.push(Arc::downgrade(&comp));
    comp
}

/// Evaluates comps and attributes, caching compiled comps between calls.
///
/// Keep one per thread (or per render job) and call [`Evaluator::invalidate`] with
/// every [`StageEvent`]; compiled comps that the event may affect are dropped and
/// recompiled on next use. The free functions [`crate::evaluate_comp`] and
/// [`crate::evaluate_attribute`] use a throwaway evaluator.
#[derive(Debug, Default)]
pub struct Evaluator {
    /// Only populated during evaluate_comp_traced. Unlike shared evaluations
    /// this pass actually visits every expression on the requested frame.
    frame_reads: Option<crate::FrameReads>,
    comps: HashMap<PrimPath, Arc<CompiledComp>>,
    /// Compiled comps of which only some layers changed since (what
    /// changed in them): on next use only that is compiled again.
    stale: HashMap<PrimPath, (Arc<CompiledComp>, Vec<Dirty>)>,
    /// Project settings and items for expressions (`colorDepth`, `footage()`);
    /// rebuilt after an edit of one, and when there are others.
    project: Option<Project>,
    /// Layer pixels for `sampleImage`, filled by the renderer that shares it.
    samples: Option<Arc<crate::ImageSamples>>,
    /// Values shown before they are committed ([`Evaluator::set_overrides`]).
    overrides: Arc<[AttrOverride]>,
    /// Pre-comps compiled for pre-comp layers that give some of their
    /// essential properties other values (keyed by comp and layers), with
    /// what they depend on (the comp's dependencies and the layers) and,
    /// for values taken at the layers' times, those times.
    instances: HashMap<(PrimPath, Vec<PrimPath>), Instance>,
    /// The comps [`Evaluator::evaluate_comp_shared`] evaluated last (at most
    /// [`KEPT_EVALUATIONS`], the latest last): switching between a few comps
    /// does not evaluate each of them again.
    last: Vec<Last>,
    /// Sequences laid out.
    sequences: HashMap<PrimPath, sequence::Laid>,
    /// [`Evaluator::set_only_seen`].
    only_seen: Option<OnlySeen>,
    /// [`Evaluator::set_seen_too`].
    seen_too: Vec<PrimPath>,
}

/// What a frame leaves out ([`Evaluator::set_only_seen`]): the pre-comps nobody sees in it, and
/// that nothing in it uses. Their layers, however many, cost as little as if they were deleted.
#[derive(Clone, Copy, Debug)]
pub struct OnlySeen {
    /// What only another layer's solo hides counts as hidden.
    pub solo: bool,
    /// Whether an effect of this match name may look at layers that none of its parameters
    /// names: then nothing of its comp is left out.
    pub looks_around: fn(&str) -> bool,
    /// How many effects that is said of. It is found out while they are used: a frame kept from
    /// when there were fewer is not used again.
    pub known: fn() -> usize,
}

/// Evaluations [`Evaluator::evaluate_comp_shared`] keeps, one per comp.
const KEPT_EVALUATIONS: usize = 4;

/// An evaluation [`Evaluator::evaluate_comp_shared`] keeps, and what changed
/// since.
#[derive(Debug)]
struct Last {
    comp: PrimPath,
    time: Time,
    out: Arc<EvaluatedComp>,
    /// The comp's layers edits changed since, with those that came, went or
    /// moved; `None` when they changed anything else of it (settings, a
    /// source item).
    dirty: Option<Vec<PrimPath>>,
    /// Some edit happened since, here or elsewhere: what expressions reading
    /// other layers or comps give, and pre-comps, may have changed.
    edited: bool,
    /// `sampleImage` was still waiting for pixels after it.
    waiting: bool,
    /// [`OnlySeen::known`] before it.
    known: Option<usize>,
}

impl Evaluator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Serves `sampleImage` from `samples` (without one it reads transparent
    /// black). The evaluator clears it whenever the project changes.
    pub fn set_image_samples(&mut self, samples: Option<Arc<crate::ImageSamples>>) {
        self.samples = samples;
        self.last.clear();
    }

    /// From now on pre-comps nobody sees are not evaluated: [`EvaluatedComp::unseen`]. For
    /// whoever draws the frame, or shows what is in it; `None` (as it is without a word)
    /// evaluates everything, for whoever wants to know of hidden layers, too.
    pub fn set_only_seen(&mut self, only: Option<OnlySeen>) {
        let solo = |only: &Option<OnlySeen>| only.map(|o| o.solo);
        if solo(&self.only_seen) != solo(&only) {
            self.last.clear();
        }
        self.only_seen = only;
    }

    /// `layers` count as seen, hidden or not: somebody asks for what is in them.
    pub fn set_seen_too(&mut self, layers: Vec<PrimPath>) {
        if self.seen_too != layers {
            self.seen_too = layers;
            self.last.clear();
        }
    }

    /// Which layers of `out`, whose pre-comps are not evaluated yet, are pre-comps to leave
    /// out; empty: none. Everything the layers that show use is followed: mattes, what effects
    /// name, the pictures of lights, what `sampleImage` reads. (Parents give their place and
    /// expressions read values: neither needs the picture.)
    fn unseen(&self, out: &EvaluatedComp) -> Vec<bool> {
        let Some(only) = self.only_seen else {
            return Vec::new();
        };
        let is_comp = |l: &EvaluatedLayer| matches!(l.source, LayerSource::Comp { .. });
        let shows = |l: &EvaluatedLayer| {
            l.visible
                || !only.solo && l.active && l.switches.enabled
                || self.seen_too.contains(&l.path)
        };
        if out.layers.iter().all(|l| !is_comp(l) || shows(l)) {
            return Vec::new();
        }
        let sampled = |l: &EvaluatedLayer| self.samples.as_ref().is_some_and(|s| s.reads(&l.path));
        let mut used: Vec<bool> = (out.layers.iter())
            .map(|l| shows(l) || sampled(l))
            .collect();
        let mut next: Vec<usize> = (0..used.len()).filter(|i| used[*i]).collect();
        let mut places = None;
        while let Some(i) = next.pop() {
            let layer = &out.layers[i];
            let light = layer.light.as_ref().and_then(|l| l.source);
            let mut uses: Vec<usize> = layer.track_matte_layer.into_iter().chain(light).collect();
            // (One that is off, too: a render may switch them all on.)
            for effect in layer.effects.iter().chain(&layer.layer_styles) {
                if (only.looks_around)(&effect.match_name) {
                    return Vec::new();
                }
                for named in effect.params.values().filter_map(Value::as_prim_ref) {
                    let places = places.get_or_insert_with(|| {
                        let at = out.layers.iter().enumerate();
                        at.map(|(i, l)| (&l.path, i)).collect::<FxHashMap<_, _>>()
                    });
                    uses.extend(places.get(named));
                }
            }
            for j in uses {
                if !std::mem::replace(&mut used[j], true) {
                    next.push(j);
                }
            }
        }
        let layers = out.layers.iter().zip(used);
        layers.map(|(l, used)| is_comp(l) && !used).collect()
    }

    /// The cache set by [`Evaluator::set_image_samples`].
    pub fn image_samples(&self) -> Option<&Arc<crate::ImageSamples>> {
        self.samples.as_ref()
    }

    /// Evaluates as if these attributes had these specs, without changing the
    /// stage: what a value drag shows before it is committed (each frame of the
    /// drag passes the values it has reached; an empty list ends it). Only the
    /// compiled comps holding the overridden prims are rebuilt.
    pub fn set_overrides(&mut self, overrides: Vec<AttrOverride>) {
        if *self.overrides == overrides[..] {
            return;
        }
        let changes: Vec<bae_model::Change> = self
            .overrides
            .iter()
            .chain(&overrides)
            .map(|o| bae_model::Change::AttrChanged {
                path: o.prim.clone(),
                attr: o.attr.clone(),
                range: bae_model::TimeRange::ALL,
            })
            .collect();
        self.mark_stale(&changes);
        self.overrides = overrides.into();
    }

    /// Moves the compiled comps `changes` touch to [`Self::stale`] (when they
    /// stay inside some of their layers) or drops them.
    fn mark_stale(&mut self, changes: &[bae_model::Change]) {
        for laid in self.sequences.values_mut() {
            laid.changed();
        }
        for last in &mut self.last {
            last.edited = true;
            let compiled = self
                .comps
                .get(&last.comp)
                .or_else(|| self.stale.get(&last.comp).map(|(c, _)| c));
            match (
                compiled.and_then(|c| layers_to_compile(c, changes)),
                &mut last.dirty,
            ) {
                (Some(more), Some(dirty)) => {
                    let known: FxHashSet<PrimPath> = dirty.iter().cloned().collect();
                    dirty.extend(more.into_iter().filter(|l| !known.contains(l)));
                }
                _ => last.dirty = None,
            }
        }
        self.instances
            .retain(|_, i| !changes.iter().any(|c| i.deps.touched_by(c)));
        let touched: Vec<PrimPath> = self
            .comps
            .iter()
            .filter(|(_, c)| changes.iter().any(|ch| c.deps.touched_by(ch)))
            .map(|(p, _)| p.clone())
            .collect();
        let mut stale = Vec::with_capacity(touched.len());
        for path in touched {
            let c = self.comps.remove(&path).expect("listed");
            if let Some(dirty) = prims_to_compile(&c, changes) {
                stale.push((path, (c, dirty)));
            }
        }
        self.stale
            .retain(|_, (c, dirty)| match prims_to_compile(c, changes) {
                Some(more) => {
                    dirty.extend(more);
                    // Kept to what it says, however long nobody looks: of very many prims
                    // only which layers they are in.
                    let many = c.layers.len().max(512);
                    if dirty.len() > 2 * many {
                        dirty.sort_unstable();
                        dirty.dedup();
                        if dirty.len() > many {
                            let folder = c.path.child(c::LAYERS).ok();
                            let layer = |p: &PrimPath| p.child_of_holding(folder.as_ref()?);
                            *dirty = dirty
                                .iter()
                                .filter_map(|(p, _)| Some((layer(p)?, true)))
                                .collect();
                            dirty.dedup();
                        }
                    }
                    true
                }
                None => false,
            });
        self.stale.extend(stale);
    }

    /// Evaluate `comp` at comp time `time`.
    pub fn evaluate_comp(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        time: Time,
    ) -> Result<EvaluatedComp, EvalError> {
        self.evaluate_nested(stage, comp, time, &mut Vec::new(), &[], &[])
    }

    /// Like [`Self::evaluate_comp`], with `layer` as if it were seen: somebody asks for what is
    /// in it, once ([`Self::set_only_seen`]).
    pub fn evaluate_comp_seeing(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        time: Time,
        layer: &PrimPath,
    ) -> Result<EvaluatedComp, EvalError> {
        self.seen_too.push(layer.clone());
        let out = self.evaluate_comp(stage, comp, time);
        self.seen_too.pop();
        out
    }

    /// Like [Self::evaluate_comp], with the inputs actually read this frame.
    /// A conditional can take a different branch at the very next time.
    pub fn evaluate_comp_traced(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        time: Time,
    ) -> Result<(EvaluatedComp, crate::FrameReads), EvalError> {
        self.frame_reads = Some(crate::FrameReads::default());
        let result = self.evaluate_comp(stage, comp, time);
        let reads = self.frame_reads.take().expect("trace installed");
        result.map(|out| (out, reads))
    }

    /// [`Self::evaluate_local`] at `time`, a shutter sample of the frame at
    /// `frame`: things are where they are at the sample, and the cameras, lights
    /// and layers are on that are at the frame, also where one starts or ends
    /// within the shutter (AE 26.2.1). Appended to the frame's expression trace
    /// `reads`; its time and overrides belong to this instance of the nested
    /// composition (`instance`, as [`Self::evaluate_local`] has it, and the
    /// frame's [`EvaluatedComp::outer`]).
    pub fn evaluate_shutter(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        (time, frame): (Time, Time),
        instance: &[(&PrimPath, Time)],
        outer: &[OuterLayer],
        reads: Option<&mut crate::FrameReads>,
    ) -> Result<EvaluatedComp, EvalError> {
        let instance = around(comp, instance, outer);
        let Some(reads) = reads else {
            return self.evaluate_layers(stage, comp, (time, frame), &instance);
        };
        self.frame_reads = Some(std::mem::take(reads));
        let result = self.evaluate_layers(stage, comp, (time, frame), &instance);
        *reads = self.frame_reads.take().expect("trace installed");
        result
    }

    /// Evaluate this composition's layers, cameras, lights and masks at
    /// `time`. Expressions and instance overrides still apply. The
    /// renderer samples the child layers' motion in their own compositions,
    /// so a pre-comp source here carries its mapped time and no nested frame.
    /// `instance`: the pre-comp layers showing `comp` with their layer times,
    /// whose Essential Properties override the comp's values, a later layer's
    /// over an earlier one's (the layer showing it; an effect's layer reading
    /// it, [`ReadPrecomp`]).
    pub fn evaluate_local(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        time: Time,
        instance: &[(&PrimPath, Time)],
    ) -> Result<EvaluatedComp, EvalError> {
        self.evaluate_layers(stage, comp, (time, time), &around(comp, instance, &[]))
    }

    fn evaluate_layers(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        (time, frame): (Time, Time),
        instance: &[Around<'_>],
    ) -> Result<EvaluatedComp, EvalError> {
        if sequence::is_laid_out(stage, comp) {
            return self.sequence_layers(stage, comp, time);
        }
        let compiled = if instance.is_empty() {
            self.compiled(stage, comp)?
        } else {
            self.instance(stage, comp, instance)?
        };
        let begin = self.frame_reads.as_ref().map_or(0, |r| r.samples.len());
        let out = self.evaluate_compiled(stage, &compiled, (time, frame), None);
        let traced = self.frame_reads.is_some() && !instance.is_empty();
        let given = if traced {
            self.given(stage, comp, instance)
        } else {
            Vec::new()
        };
        if !instance.is_empty()
            && let Some(frame) = &mut self.frame_reads
        {
            // An override's curve lives on its outer layer. Without time
            // remapping its keys are in the inner comp's time. With a
            // remap the outer layer holds its own sample for this instance.
            for Given {
                prop,
                layer,
                time: t,
                ..
            } in given
            {
                let attr = prop.override_attr();
                let Some(view) = stage.prim(layer).filter(|v| v.attr(&attr).is_some()) else {
                    continue;
                };
                let fixed = view.value("time_remap_enabled").and_then(Value::as_bool) == Some(true);
                frame.sample_layer(layer, if fixed { t } else { time });
                let end = frame.samples.len();
                for i in begin..end {
                    let read = &frame.samples[i].0;
                    if read.prim == prop.target
                        && matches!(&read.kind, crate::ReadKind::Attr(a) if a == &prop.attr)
                    {
                        let local = if fixed { Some(t) } else { read.time };
                        frame
                            .samples
                            .push((crate::ExprRead::attr(layer.clone(), &attr, None), local));
                    }
                }
            }
        }
        Ok(out)
    }

    /// Evaluate `comp` and, recursively, the pre-comps its layers show (each at its
    /// mapped time). `stack` holds the comps being evaluated, to cut cycles.
    /// `instance`: the pre-comp layers whose Essential Properties override
    /// the comp's values ([`Evaluator::evaluate_local`]); `outer`:
    /// [`EvaluatedComp::outer`].
    fn evaluate_nested(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        time: Time,
        stack: &mut Vec<PrimPath>,
        instance: &[(&PrimPath, Time)],
        outer: &[OuterLayer],
    ) -> Result<EvaluatedComp, EvalError> {
        let instance = around(comp, instance, outer);
        let mut out = self.evaluate_layers(stage, comp, (time, time), &instance)?;
        // (AE lets a comp publish a property of a comp further in.)
        let further = instance.iter().filter(|(layer, _, shown)| {
            let view = stage.prim(layer);
            bae_model::essential::properties(stage, shown)
                .iter()
                .any(|p| {
                    !shown.is_prefix_of(&p.target)
                        && self
                            .own_spec(view.as_ref(), layer, &p.override_attr())
                            .is_some()
                })
        });
        let further = further.map(|&(layer, time, shows)| OuterLayer {
            layer: layer.clone(),
            time,
            shows: shows.clone(),
        });
        let further: Vec<_> = further.collect();
        out.outer = outer.to_vec();
        self.evaluate_precomps(stage, comp, &mut out, stack, &further);
        Ok(out)
    }

    /// [`Evaluator::evaluate_comp`], for a caller that asks for the same comp
    /// again and again (a viewer, frame after frame): unless an edit came in
    /// between, the same time gives the same evaluation without evaluating
    /// again. After edits that only changed some of its layers, only those are
    /// sampled again, with the layers whose expressions may read other layers
    /// or comps; the pre-comps its layers show are evaluated again. Either way
    /// the result is what [`Evaluator::evaluate_comp`] gives.
    pub fn evaluate_comp_shared(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        time: Time,
    ) -> Result<Arc<EvaluatedComp>, EvalError> {
        if sequence::is_laid_out(stage, comp) {
            return self.evaluate_comp(stage, comp, time).map(Arc::new);
        }
        let known = self.only_seen.map(|only| (only.known)());
        let last = self
            .last
            .iter()
            .position(|l| l.comp == *comp)
            .map(|i| self.last.remove(i))
            .filter(|l| l.time == time);
        if let Some(l) = last.as_ref()
            && !l.edited
            && !l.waiting
            && l.known == known
            && l.dirty.as_ref().is_some_and(Vec::is_empty)
        {
            let out = l.out.clone();
            self.last.extend(last);
            return Ok(out);
        }
        let compiled = self.compiled(stage, comp)?;
        // Expression errors are reported per evaluation: with any, every
        // layer is sampled again.
        let reuse = last
            .and_then(|l| Some((l.dirty?, l.out)))
            .filter(|(_, out)| out.errors.is_empty())
            .map(|(dirty, out)| {
                let dirty: rustc_hash::FxHashSet<&PrimPath> = dirty.iter().collect();
                let mut reuse: Reuse = Vec::new();
                reuse.resize_with(compiled.layers.len(), || None);
                // Where it is now, if it can be taken as it is.
                let place = |l: &EvaluatedLayer| {
                    let i = *compiled.places.get(&l.path)?;
                    let layer = &compiled.layers[i];
                    let (any, reads_others) = layer.expressions;
                    // (Any expression, or a wiggle, may go by its number.)
                    let numbered = any || layer.live_selectors;
                    let again = reads_others || numbered && l.index != i;
                    (!again && !dirty.contains(&l.path)).then_some(i)
                };
                match Arc::try_unwrap(out) {
                    Ok(out) => {
                        for l in out.layers {
                            if let Some(i) = place(&l) {
                                reuse[i] = Some(l);
                            }
                        }
                    }
                    Err(out) => {
                        for l in &out.layers {
                            if let Some(i) = place(l) {
                                reuse[i] = Some(l.clone());
                            }
                        }
                    }
                }
                reuse
            });
        let mut out = self.evaluate_compiled(stage, &compiled, (time, time), reuse);
        self.evaluate_precomps(stage, comp, &mut out, &mut Vec::new(), &[]);
        let out = Arc::new(out);
        if self.last.len() == KEPT_EVALUATIONS {
            self.last.remove(0);
        }
        self.last.push(Last {
            comp: comp.clone(),
            time,
            out: out.clone(),
            dirty: Some(Vec::new()),
            edited: false,
            waiting: self.samples.as_ref().is_some_and(|s| s.is_waiting()),
            known,
        });
        Ok(out)
    }

    /// `compiled` at `time`, with its expressions when it has any.
    fn evaluate_compiled(
        &mut self,
        stage: &Stage,
        compiled: &Arc<CompiledComp>,
        (time, frame): (Time, Time),
        reuse: Option<Reuse>,
    ) -> EvaluatedComp {
        if compiled.has_expressions {
            self.evaluate_with_expressions(stage, compiled, (time, frame), reuse)
        } else {
            compiled.evaluate(time, frame, 0, None, reuse)
        }
    }

    /// Evaluates the pre-comps the layers of `out` (an evaluation of `comp`)
    /// show, recursively. `stack` holds the comps being evaluated, to cut
    /// cycles; `outer`, the pre-comp layers around `comp` that give a property
    /// of a comp further in a value, the outermost last.
    fn evaluate_precomps(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        out: &mut EvaluatedComp,
        stack: &mut Vec<PrimPath>,
        outer: &[OuterLayer],
    ) {
        stack.push(comp.clone());
        let unseen = self.unseen(out);
        let unseen = |i: usize| unseen.get(i) == Some(&true);
        for (i, layer) in out.layers.iter_mut().enumerate() {
            let (path, layer_time) = (layer.path.clone(), layer.layer_time);
            if let LayerSource::Comp { comp, time, nested } = &mut layer.source
                && !stack.contains(comp)
                && stack.len() < MAX_NESTING
            {
                if unseen(i) {
                    *nested = compile_settings(stage, comp).ok().map(|comp| {
                        let mut empty = comp.evaluate(*time, *time, 0, None, None);
                        empty.unseen = true;
                        Box::new(empty)
                    });
                    continue;
                }
                *nested = self
                    .evaluate_nested(stage, comp, *time, stack, &[(&path, layer_time)], outer)
                    .ok()
                    .map(Box::new);
                layer.pace = match (layer.pace, nested.as_ref().map(|n| n.pace)) {
                    (_, Some(Pace::Playing)) => Pace::Playing,
                    (Pace::Still, None | Some(Pace::Still)) => Pace::Still,
                    _ => Pace::Unknown,
                };
            }
        }
        // (Until now it is only said of its layers' places.)
        let mut layers = out.layers.iter();
        if layers.any(|l| l.pace == Pace::Playing && l.active && l.visible) {
            out.pace = Pace::Playing;
        } else if !(out.layers.iter().enumerate()).all(|(i, l)| unseen(i) || l.pace == Pace::Still)
        {
            out.pace = Pace::Unknown;
        }
        self.evaluate_read_precomps(stage, out, stack, outer);
        stack.pop();
    }

    /// Fills each layer's [`EvaluatedLayer::read_precomps`]: the pre-comp
    /// layers of `out` its effects read that show the comp it shows itself,
    /// when it gives some of the comp's Essential Properties values of its
    /// own (AE renders them with the read layer's values and the reading
    /// layer's over them; otherwise as the read layer shows itself).
    fn evaluate_read_precomps(
        &mut self,
        stage: &Stage,
        out: &mut EvaluatedComp,
        stack: &mut Vec<PrimPath>,
        outer: &[OuterLayer],
    ) {
        let mut wanted: Vec<(usize, PrimPath, PrimPath, Time, Time)> = Vec::new();
        for (i, layer) in out.layers.iter().enumerate() {
            let LayerSource::Comp { comp, nested, .. } = &layer.source else {
                continue;
            };
            if !layer.switches.effects || nested.as_ref().is_some_and(|n| n.unseen) {
                continue;
            }
            let from = wanted.len();
            for value in layer
                .effects
                .iter()
                .filter(|e| e.enabled)
                .flat_map(|e| e.params.values())
            {
                let Value::PrimRef(read) = value else {
                    continue;
                };
                if *read == layer.path || wanted[from..].iter().any(|(_, r, ..)| r == read) {
                    continue;
                }
                let Some(other) = out.layers.iter().find(|l| l.path == *read) else {
                    continue;
                };
                if let LayerSource::Comp {
                    comp: shown, time, ..
                } = &other.source
                    && shown == comp
                    && !stack.contains(comp)
                    && stack.len() < MAX_NESTING
                {
                    wanted.push((i, read.clone(), comp.clone(), *time, other.layer_time));
                }
            }
            if wanted.len() > from && !self.overrides_any(stage, &layer.path, comp) {
                wanted.truncate(from);
            }
        }
        for layer in &mut out.layers {
            layer.read_precomps.clear();
        }
        for (i, read, comp, time, read_time) in wanted {
            let (by, by_time) = (out.layers[i].path.clone(), out.layers[i].layer_time);
            let instance = [(&read, read_time), (&by, by_time)];
            let nested = self.evaluate_nested(stage, &comp, time, stack, &instance, outer);
            if let Ok(nested) = nested {
                out.layers[i].read_precomps.push(ReadPrecomp {
                    layer: read,
                    nested: Box::new(nested),
                });
            }
        }
    }

    /// `layer` gives some of `comp`'s Essential Properties values of its own
    /// (or one is being dragged).
    fn overrides_any(&self, stage: &Stage, layer: &PrimPath, comp: &PrimPath) -> bool {
        let view = stage.prim(layer);
        bae_model::essential::properties(stage, comp)
            .iter()
            .any(|p| {
                self.own_spec(view.as_ref(), layer, &p.override_attr())
                    .is_some()
            })
    }

    /// The value `layer` gives Essential Property `attr` of the comp it shows:
    /// a value being dragged, else its own.
    fn own_spec(
        &self,
        view: Option<&PrimView<'_>>,
        layer: &PrimPath,
        attr: &str,
    ) -> Option<AttrSpec> {
        self.overrides
            .iter()
            .find(|o| o.prim == *layer && o.attr == attr)
            .map(|o| o.spec.clone())
            .or_else(|| view.and_then(|v| v.attr(attr)).cloned())
    }

    /// The values pre-comp `layers` give properties in `comp`. A later layer's
    /// goes over an earlier one's: an effect's layer reading another layer's
    /// pre-comp ([`ReadPrecomp`]), a layer further out (AE 26.2.1).
    fn given<'l>(&self, stage: &Stage, comp: &PrimPath, layers: &[Around<'l>]) -> Vec<Given<'l>> {
        let mut out = Vec::<Given<'l>>::new();
        for &(layer, time, shown) in layers.iter().rev() {
            let view = stage.prim(layer);
            for prop in bae_model::essential::properties(stage, shown) {
                let set = |g: &Given<'_>| g.prop.target == prop.target && g.prop.attr == prop.attr;
                if comp.is_prefix_of(&prop.target)
                    && !out.iter().any(set)
                    && let Some(spec) = self.own_spec(view.as_ref(), layer, &prop.override_attr())
                {
                    out.push(Given {
                        prop,
                        layer,
                        time,
                        spec,
                    });
                }
            }
        }
        out
    }

    /// `comp` as pre-comp layers show it: compiled again with the layers'
    /// Essential Properties in place of the properties they publish
    /// ([`Evaluator::given`]), or the shared compiled comp when they override
    /// nothing. Their keys are in the layer's time,
    /// which is the pre-comp's time unless the layer remaps time: then the
    /// values hold at the layer's time (AE samples them at the layer's
    /// time), compiled again when it changes.
    fn instance(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        layers: &[Around<'_>],
    ) -> Result<Arc<CompiledComp>, EvalError> {
        let key = (
            comp.clone(),
            layers
                .iter()
                .map(|(l, ..)| (*l).clone())
                .collect::<Vec<_>>(),
        );
        let times: Vec<Time> = layers.iter().map(|(_, t, _)| *t).collect();
        if let Some(i) = self.instances.get(&key)
            && !(self.frame_reads.is_some() && i.held.is_some())
            && i.held.as_ref().is_none_or(|t| *t == times)
        {
            return Ok(i.compiled.clone());
        }
        let mut overrides: Vec<AttrOverride> = self.overrides.iter().cloned().collect();
        let mut any = false;
        let mut held = false;
        // An expression on an Essential Property runs where the pre-comp layer
        // is (`thisComp` is the layer's comp, AE): its value at this time.
        let mut outer = Vec::new();
        for Given {
            prop: p,
            layer,
            time: layer_time,
            mut spec,
        } in self.given(stage, comp, layers)
        {
            let attr = p.override_attr();
            let view = stage.prim(layer);
            let remapped = view
                .as_ref()
                .and_then(|v| v.value("time_remap_enabled"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if spec
                .expression
                .as_ref()
                .is_some_and(|e| e.enabled && !e.source.trim().is_empty())
            {
                let value = self.outer_value(stage, layer, &attr, layer_time);
                spec.expression = None;
                if let Some(value) = value {
                    spec.value = Some(value);
                    spec.keyframes.clear();
                }
                held = true;
                outer.extend(layer.parent().and_then(|layers| layers.parent()));
            }
            // Keys are in the pre-comp layer's time, the pre-comp's: the
            // property they drive samples its own layer's time.
            if !remapped
                && !spec.keyframes.is_empty()
                && let Some(timing) = enclosing_layer(stage, &p.target).and_then(|(l, c)| {
                    Some(layer_timing(
                        &stage.prim(&l)?,
                        comp_duration(&stage.prim(&c)?),
                    ))
                })
                && (timing.start_time != Time::ZERO || timing.stretch != 100.0)
            {
                spec.keyframes = std::mem::take(&mut spec.keyframes)
                    .into_iter()
                    .map(|(t, k)| (timing.layer_time(t), k))
                    .collect();
            }
            if remapped && spec.is_animated() {
                // The value at the layer's time, whatever pre-comp time shows.
                let kind = crate::schema::curve_kind(&p.attr, &spec);
                if let Some(curve) = Curve::new(&spec.keyframes, kind) {
                    spec.value = Some(curve.sample(layer_time));
                    spec.keyframes.clear();
                    held = true;
                }
            }
            overrides.retain(|o| !(o.prim == p.target && o.attr == p.attr));
            overrides.push(AttrOverride {
                prim: p.target,
                attr: p.attr,
                spec,
            });
            any = true;
        }
        if !any {
            return self.compiled(stage, comp);
        }
        let overrides: Arc<[AttrOverride]> = overrides.into();
        let c = Arc::new(with_overrides(&overrides, || compile_comp(stage, comp))?);
        let mut deps = c.deps.clone();
        // What those expressions read: anything in the layers' comp.
        let lists = (layers.iter()).filter_map(|(.., shown)| bae_model::essential::folder(shown));
        for path in key.1.iter().cloned().chain(lists).chain(outer) {
            deps.add(path);
        }
        self.instances.insert(
            key,
            Instance {
                compiled: c.clone(),
                deps,
                held: held.then_some(times),
            },
        );
        Ok(c)
    }

    /// The value at `layer_time` of the expression on `layer`'s Essential
    /// Property `attr`, run in the layer's comp; `None` when it does not run.
    fn outer_value(
        &mut self,
        stage: &Stage,
        layer: &PrimPath,
        attr: &str,
        layer_time: Time,
    ) -> Option<Value> {
        let view = stage.prim(layer)?;
        let comp = layer.parent()?.parent()?;
        let duration = stage
            .prim(&comp)
            .map_or(Time::from_seconds(10.0), |c| comp_duration(&c));
        let time = layer_timing(&view, duration).comp_time(layer_time);
        if self.frame_reads.is_none() {
            return self.evaluate_attribute(stage, layer, attr, time).ok();
        }
        let (value, reads) = self
            .evaluate_attribute_traced(stage, layer, attr, time)
            .ok()?;
        if let Some(frame) = &mut self.frame_reads {
            frame.evaluated = true;
            for read in reads {
                frame.record(stage, read);
            }
        }
        Some(value)
    }

    fn compiled(&mut self, stage: &Stage, comp: &PrimPath) -> Result<Arc<CompiledComp>, EvalError> {
        // (What a step did so far is not in the stage's revision; nor is what changes in projects
        // attached to it.)
        let shares = self.overrides.is_empty()
            && !stage.in_step()
            && stage.attached_projects().next().is_none();
        if let Some(c) = self.comps.get(comp) {
            if shares {
                // For one that comes later with a copy of the stage as it is now.
                c.right_for(stage);
            }
            return Ok(c.clone());
        }
        // Only some layers changed: compile those again, keep the others.
        let stale = self.stale.remove(comp);
        if shares && let Some(c) = shared_comp(stage, comp) {
            self.comps.insert(comp.clone(), c.clone());
            return Ok(c);
        }
        let again = stale.and_then(|(old, dirty)| {
            with_overrides(&self.overrides, || recompile_layers(stage, &old, &dirty))
        });
        let mut c = Arc::new(match again {
            Some(c) => c,
            None => with_overrides(&self.overrides, || compile_comp(stage, comp))?,
        });
        if shares {
            c = share_comp(stage, c);
        }
        self.comps.insert(comp.clone(), c.clone());
        Ok(c)
    }

    /// Every comp of the stage, compiled (the scope expressions run in).
    fn all_comps(&mut self, stage: &Stage) -> Vec<Arc<CompiledComp>> {
        stage
            .prims_of(&PrimType::COMP)
            .iter()
            .filter_map(|p| self.compiled(stage, p).ok())
            .collect()
    }

    fn expression_scope(
        &mut self,
        stage: &Stage,
        compiled: &Arc<CompiledComp>,
    ) -> (expr::Scope, usize) {
        let mut comps = self.all_comps(stage);
        let id = match comps.iter().position(|c| Arc::ptr_eq(c, compiled)) {
            Some(i) => i,
            None => {
                comps.push(compiled.clone());
                comps.len() - 1
            }
        };
        let of = (
            stage.prims_of(&PrimType::PROJECT),
            stage.prims_of(&PrimType::ASSET),
        );
        let project = match self.project.take().filter(|p| p.is_of(&of)) {
            Some(project) => project,
            None => Project::new(stage, of),
        };
        let project = self.project.insert(project).info.clone();
        let scope = expr::Scope::new(comps)
            .with_project(project)
            .with_samples(self.samples.clone());
        (scope, id)
    }

    fn evaluate_with_expressions(
        &mut self,
        stage: &Stage,
        compiled: &Arc<CompiledComp>,
        (time, frame): (Time, Time),
        reuse: Option<Reuse>,
    ) -> EvaluatedComp {
        let (scope, id) = self.expression_scope(stage, compiled);
        let scope = if self.frame_reads.is_some() {
            scope.traced()
        } else {
            scope
        };
        let (mut out, result) = expr::with_scope(scope, || {
            expr::with_js(|ctx| compiled.evaluate(time, frame, id, Some(ctx), reuse))
        });
        if let Some(r) = result {
            if let Some(frame) = &mut self.frame_reads {
                frame.evaluated = true;
                frame.unknown |= r.untracked || !r.errors.is_empty();
                for read in r.reads {
                    frame.record(stage, read);
                }
            }
            out.errors.extend(
                r.errors
                    .into_iter()
                    .filter(|(c, _)| *c == id)
                    .map(|(_, e)| e),
            );
            for ((c1, l1), (c2, l2)) in r.deps {
                if c1 != id {
                    continue;
                }
                let path = r.comps[c2].layers[l2].path.clone();
                let deps = &mut out.layers[l1].depends_on;
                if !deps.contains(&path) {
                    deps.push(path);
                }
            }
        }
        out
    }

    /// Evaluate one attribute of any prim at `time`.
    ///
    /// `time` is the time of the comp containing the prim: for a layer and the prims
    /// below it (masks, effects, contents) it is converted to layer time first, exactly
    /// as [`Evaluator::evaluate_comp`] does. Missing opinions fall back to the schema
    /// default; [`EvalError::NoValue`] when there is neither.
    pub fn evaluate_attribute(
        &mut self,
        stage: &Stage,
        prim: &PrimPath,
        attr: &str,
        time: Time,
    ) -> Result<Value, EvalError> {
        self.attribute(stage, prim, attr, time, false)
            .map(|(v, _)| v)
    }

    /// [`Evaluator::evaluate_attribute`] and what the value was read from: the
    /// attribute itself at `time` and, for an expression, every value it read
    /// (properties of this and other layers at the comp times read, layer
    /// transforms, settings), through nested expressions too; sorted, without
    /// duplicates. A value derived from it stays valid across an edit when no
    /// read is [`crate::ExprRead::touched_by`] the edit's changes
    /// ([`crate::reads_touched`]).
    pub fn evaluate_attribute_traced(
        &mut self,
        stage: &Stage,
        prim: &PrimPath,
        attr: &str,
        time: Time,
    ) -> Result<(Value, Vec<crate::ExprRead>), EvalError> {
        self.attribute(stage, prim, attr, time, true)
    }

    fn attribute(
        &mut self,
        stage: &Stage,
        prim: &PrimPath,
        attr: &str,
        time: Time,
        trace: bool,
    ) -> Result<(Value, Vec<crate::ExprRead>), EvalError> {
        let own = || crate::ExprRead::attr(prim.clone(), attr, Some(time));
        let view = stage
            .prim(prim)
            .ok_or_else(|| EvalError::NoSuchPrim(prim.clone()))?;
        let local = match enclosing_layer(stage, prim) {
            Some((layer, comp)) => {
                let lv = stage.prim(&layer).expect("enclosing layer exists");
                let duration = stage
                    .prim(&comp)
                    .map_or(Time::from_seconds(10.0), |cv| comp_duration(&cv));
                layer_timing(&lv, duration).layer_time(time)
            }
            None => time,
        };
        let prim_type = view.prim_type();
        let prop = match with_overrides(&self.overrides, || spec_of(&view, attr)) {
            Some(spec) => Prop::from_spec(&spec, &view, attr)
                .map(|prop| prop.shared(crate::effect_params::share(&view, attr))),
            None => None,
        }
        .or_else(|| default_of(prim_type, attr).map(Prop::Static))
        .ok_or_else(|| EvalError::NoValue {
            prim: prim.clone(),
            attr: attr.to_owned(),
        })?;
        if let (Prop::Expr(_), Some((layer, comp))) = (&prop, enclosing_layer(stage, prim)) {
            let (v, mut reads) = self.evaluate_expression_attribute(
                stage, &comp, &layer, prim, attr, time, &prop, trace,
            );
            if trace {
                let own = own();
                if let Err(i) = reads.binary_search(&own) {
                    reads.insert(i, own);
                }
            }
            return Ok((v, reads));
        }
        let cx = Cx {
            comp: 0,
            layer: 0,
            ct: time,
            lt: local,
            js: None,
        };
        let reads = if trace { vec![own()] } else { Vec::new() };
        Ok((prop.sample(&cx), reads))
    }

    /// The error `attr`'s enabled expression on `prim` gives at comp time
    /// `time`, as AE words it; `None` when it evaluates, or there is no
    /// expression. Runs whatever the layer's switches and in and out points
    /// (AE checks an expression on a hidden layer the same).
    pub fn expression_error(
        &mut self,
        stage: &Stage,
        prim: &PrimPath,
        attr: &str,
        time: Time,
    ) -> Option<String> {
        let view = stage.prim(prim)?;
        let spec = spec_of(&view, attr)?;
        spec.expression.as_ref().filter(|e| e.enabled)?;
        let (layer, comp) = enclosing_layer(stage, prim)?;
        let prop =
            Prop::from_spec(&spec, &view, attr)?.shared(crate::effect_params::share(&view, attr));
        let (_, result) =
            self.run_expression_attribute(stage, &comp, &layer, prim, attr, time, &prop, false);
        result?
            .errors
            .into_iter()
            .map(|(_, e)| e)
            .find(|e| e.prim == *prim && e.attr == attr)
            .map(|e| e.message)
    }

    /// `evaluate_attribute` for an attribute with an expression: runs it in the scope of
    /// its comp, like `evaluate_comp` would.
    #[allow(clippy::too_many_arguments)]
    fn evaluate_expression_attribute(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        layer: &PrimPath,
        prim: &PrimPath,
        attr: &str,
        time: Time,
        fallback: &Prop,
        trace: bool,
    ) -> (Value, Vec<crate::ExprRead>) {
        let (v, result) =
            self.run_expression_attribute(stage, comp, layer, prim, attr, time, fallback, trace);
        if let Some(frame) = &mut self.frame_reads {
            frame.unknown |= result
                .as_ref()
                .is_none_or(|r| r.untracked || !r.errors.is_empty());
        }
        (v, result.map(|r| r.reads).unwrap_or_default())
    }

    /// [`Self::evaluate_expression_attribute`] with what the scope reported.
    #[allow(clippy::too_many_arguments)]
    fn run_expression_attribute(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        layer: &PrimPath,
        prim: &PrimPath,
        attr: &str,
        time: Time,
        fallback: &Prop,
        trace: bool,
    ) -> (Value, Option<expr::ScopeResult>) {
        let Ok(compiled) = self.compiled(stage, comp) else {
            let v = fallback.sample(&Cx {
                comp: 0,
                layer: 0,
                ct: time,
                lt: time,
                js: None,
            });
            return (v, None);
        };
        let index = compiled.layers.iter().position(|l| &l.path == layer);
        let (scope, id) = self.expression_scope(stage, &compiled);
        let scope = if trace { scope.traced() } else { scope };
        let (v, result) = expr::with_scope(scope, || {
            expr::with_js(|ctx| {
                let (li, lt) = match index {
                    Some(i) => (i, compiled.layers[i].timing.layer_time(time)),
                    None => (0, time),
                };
                let prop = index
                    .and_then(|i| compiled.layers[i].find_prop(prim.as_str(), attr))
                    .unwrap_or(fallback);
                prop.sample(&Cx {
                    comp: id,
                    layer: li,
                    ct: time,
                    lt,
                    js: Some(ctx),
                })
            })
        });
        (v, result)
    }

    /// Drop compiled comps that `event` may have changed.
    pub fn invalidate(&mut self, event: &StageEvent) {
        self.mark_stale(&event.changes);
        // (Items that came or went are noticed by the stage's list of them.)
        let project = self.project.take();
        self.project = project.filter(|p| !event.changes.iter().any(|c| p.touched_by(c)));
        if let Some(s) = &self.samples {
            s.clear();
        }
    }

    /// Drop every compiled comp.
    pub fn clear(&mut self) {
        self.comps.clear();
        self.stale.clear();
        self.last.clear();
        self.instances.clear();
        self.sequences.clear();
        self.project = None;
        if let Some(s) = &self.samples {
            s.clear();
        }
    }
}

/// The nearest ancestor-or-self `Layer` of `prim` and its comp
/// (`<comp>/layers/<layer>`).
fn enclosing_layer(stage: &Stage, prim: &PrimPath) -> Option<(PrimPath, PrimPath)> {
    let mut cur = Some(prim.clone());
    while let Some(p) = cur {
        if stage.prim(&p).is_some_and(|v| v.is_a(&PrimType::LAYER)) {
            let comp = p.parent()?.parent()?;
            return Some((p, comp));
        }
        cur = p.parent();
    }
    None
}

impl crate::FrameReads {
    fn record(&mut self, stage: &Stage, read: crate::ExprRead) {
        let local = read.time.map(|t| {
            enclosing_layer(stage, &read.prim)
                .and_then(|(p, _)| stage.prim(&p))
                .map_or(t, |layer| layer_timing(&layer, Time::MAX).layer_time(t))
        });
        self.samples.push((read, local));
    }
}

// ---------------------------------------------------------------------------
// Property lookup and transforms for expressions
// ---------------------------------------------------------------------------

impl CompiledPrim {
    fn walk<'a>(&'a self, visit: &mut dyn FnMut(&'a Prop)) {
        // (Mostly it is one of thousands that never change.)
        if self.fixed.is_some() {
            return;
        }
        self.attrs.iter().for_each(|(_, v)| visit(v));
        for c in &self.children {
            c.walk(visit);
        }
    }

    /// The prim at `path` (this one or one below it).
    pub(crate) fn find_prim(&self, path: &str) -> Option<&CompiledPrim> {
        if self.path.as_str() == path {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find_prim(path))
    }

    /// A static string attribute (`name`, `operator`).
    pub(crate) fn static_str(&self, attr: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(n, _)| **n == *attr)
            .and_then(|(_, p)| match p {
                Prop::Static(Value::String(s) | Value::Enum(s)) => Some(s.as_str()),
                _ => None,
            })
    }

    fn find(&self, prim: &str, attr: &str) -> Option<&Prop> {
        if self.path.as_str() == prim {
            let mut attrs = self.attrs.iter();
            return attrs.find(|(n, _)| **n == *attr).map(|(_, p)| p);
        }
        self.children.iter().find_map(|c| c.find(prim, attr))
    }

    /// An Expression Selector's Amount expression here or below (they always
    /// run in JavaScript).
    fn has_selector_expressions(&self) -> bool {
        let mut below = self.children.iter();
        self.selector_expr.is_some()
            || self.fixed.is_none() && below.any(|p| p.has_selector_expressions())
    }

    /// What it evaluates to at any time, if nothing in it animates.
    fn fixed_form(&self) -> Option<EvaluatedPrim> {
        let attrs = self
            .attrs
            .iter()
            .map(|(n, p)| match p {
                Prop::Static(v) => Some((n.clone(), v.clone())),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        Some(EvaluatedPrim {
            path: self.path.clone(),
            prim_type: self.prim_type.clone(),
            attrs: Attrs::new(attrs),
            children: fixed_list(&self.children)?,
        })
    }
}

impl CompiledLayer {
    /// How an expression sees property `attr` of `prim`, if as a share.
    pub(crate) fn share(&self, prim: &str, attr: &str) -> Option<Share> {
        let shares = || self.effects.iter().filter(|e| !e.shares.is_empty());
        let effect = shares().find(|e| e.path.as_str() == prim)?;
        Some(effect.shares.iter().find(|(a, _)| a == attr)?.1)
    }

    /// The compiled property `attr` of `prim` (this layer or a prim below it).
    pub(crate) fn find_prop(&self, prim: &str, attr: &str) -> Option<&Prop> {
        if self.path.as_str() == prim {
            let t = &self.transform;
            return match attr {
                tr::ANCHOR_POINT => Some(&t.anchor),
                tr::POSITION => match &t.position {
                    Position::Combined(p) => Some(p),
                    Position::Separate(_) => None,
                },
                tr::POSITION_X | tr::POSITION_Y | tr::POSITION_Z => match &t.position {
                    Position::Separate(xyz) => Some(
                        &xyz[match attr {
                            tr::POSITION_X => 0,
                            tr::POSITION_Y => 1,
                            _ => 2,
                        }],
                    ),
                    Position::Combined(_) => None,
                },
                tr::SCALE => Some(&t.scale),
                tr::ORIENTATION => Some(&t.orientation),
                tr::ROTATION_X => Some(&t.rotation_x),
                tr::ROTATION_Y => Some(&t.rotation_y),
                tr::ROTATION => Some(&t.rotation),
                tr::OPACITY => Some(&t.opacity),
                tr::POINT_OF_INTEREST => Some(&t.point_of_interest),
                l::TIME_REMAP => self.time_remap.as_ref(),
                l::AUDIO_LEVELS => self.audio_levels.as_ref(),
                l::TEXT_SOURCE => self.text.as_ref(),
                l::TEXT_REVERSE_PATH => self.text_path.as_ref().map(|t| &t.reverse),
                l::TEXT_PERPENDICULAR_TO_PATH => self.text_path.as_ref().map(|t| &t.perpendicular),
                l::TEXT_FORCE_ALIGNMENT => self.text_path.as_ref().map(|t| &t.force_alignment),
                l::TEXT_FIRST_MARGIN => self.text_path.as_ref().map(|t| &t.first_margin),
                l::TEXT_GROUPING_ALIGNMENT => self.text_alignment.as_ref(),
                l::TEXT_LAST_MARGIN => self.text_path.as_ref().map(|t| &t.last_margin),
                cam::ZOOM => self.camera.as_ref().map(|c| &c.zoom),
                cam::DEPTH_OF_FIELD => self.camera.as_ref().map(|c| &c.depth_of_field),
                cam::FOCUS_DISTANCE => self.camera.as_ref().map(|c| &c.focus_distance),
                cam::APERTURE => self.camera.as_ref().map(|c| &c.aperture),
                cam::BLUR_LEVEL => self.camera.as_ref().map(|c| &c.blur_level),
                cam::IRIS_SHAPE => self.camera.as_ref().map(|c| &c.iris_shape),
                cam::IRIS_ROTATION => self.camera.as_ref().map(|c| &c.iris_rotation),
                cam::IRIS_ROUNDNESS => self.camera.as_ref().map(|c| &c.iris_roundness),
                cam::IRIS_ASPECT_RATIO => self.camera.as_ref().map(|c| &c.iris_aspect_ratio),
                cam::IRIS_DIFFRACTION_FRINGE => {
                    self.camera.as_ref().map(|c| &c.iris_diffraction_fringe)
                }
                cam::HIGHLIGHT_GAIN => self.camera.as_ref().map(|c| &c.highlight_gain),
                cam::HIGHLIGHT_THRESHOLD => self.camera.as_ref().map(|c| &c.highlight_threshold),
                cam::HIGHLIGHT_SATURATION => self.camera.as_ref().map(|c| &c.highlight_saturation),
                li::INTENSITY => self.light.as_ref().map(|c| &c.intensity),
                li::COLOR => self.light.as_ref().map(|c| &c.color),
                li::CONE_ANGLE => self.light.as_ref().map(|c| &c.cone_angle),
                li::CONE_FEATHER => self.light.as_ref().map(|c| &c.cone_feather),
                li::FALLOFF => self.light.as_ref().map(|c| &c.falloff),
                li::RADIUS => self.light.as_ref().map(|c| &c.radius),
                li::FALLOFF_DISTANCE => self.light.as_ref().map(|c| &c.falloff_distance),
                li::SHADOW_DARKNESS => self.light.as_ref().map(|c| &c.shadow_darkness),
                li::SHADOW_DIFFUSION => self.light.as_ref().map(|c| &c.shadow_diffusion),
                li::BACKGROUND_OPACITY => self.light.as_ref().map(|c| &c.background_opacity),
                li::BACKGROUND_BLUR => self.light.as_ref().map(|c| &c.background_blur),
                _ => self
                    .options
                    .iter()
                    .find(|(n, _)| *n == attr)
                    .map(|(_, p)| p)
                    .or_else(|| {
                        self.essential
                            .iter()
                            .find(|(n, _)| **n == *attr)
                            .map(|(_, p)| p)
                    }),
            };
        }
        if let Some(m) = self.masks.iter().find(|m| m.path.as_str() == prim) {
            return match attr {
                mk::PATH => Some(&m.shape),
                mk::FEATHER => Some(&m.feather),
                mk::OPACITY => Some(&m.opacity),
                mk::EXPANSION => Some(&m.expansion),
                _ => None,
            };
        }
        if let Some(e) = self
            .effects
            .iter()
            .chain(&self.layer_styles)
            .find(|e| e.path.as_str() == prim)
        {
            let id = attr.strip_prefix(fx::PARAM_PREFIX)?;
            return e.params.iter().find(|(i, _)| i == id).map(|(_, p)| p);
        }
        self.contents
            .iter()
            .chain(&self.text_animators)
            .chain(&self.trackers)
            .chain(self.effects.iter().flat_map(|e| &e.children))
            .find_map(|c| c.find(prim, attr))
    }

    /// Every property of this layer (and the prims below it) that has an expression.
    /// Some expression of the layer may read other properties
    /// ([`ExprProp::chains`]).
    fn chains(&self) -> bool {
        let mut chains = false;
        self.for_each_expr(|e| chains |= e.chains());
        chains
    }

    /// Some expression of the layer may read other layers, comps or the
    /// project ([`ExprProp::chains`], Expression Selectors): what it gives
    /// can change with edits elsewhere.
    fn reads_others(&self) -> bool {
        self.chains()
            || self
                .text_animators
                .iter()
                .any(|p| p.has_selector_expressions())
    }

    /// [`Pace`] of what it draws itself, but for the comp it shows. `stays`: its properties
    /// are the same at every time.
    fn pace(&self, stays: bool) -> Pace {
        if let CompiledSource::Asset(_, info) = &self.source
            && info.duration.is_some()
        {
            return match info.has_video && self.time_remap.is_none() {
                true => Pace::Playing,
                false => Pace::Unknown,
            };
        }
        match stays {
            true => Pace::Still,
            false => Pace::Unknown,
        }
    }

    /// Calls `f` with every property expression of the layer, without
    /// collecting them (each frame visits them all).
    pub(crate) fn for_each_expr<'a>(&'a self, mut f: impl FnMut(&'a ExprProp)) {
        let mut visit = |p: &'a Prop| {
            if let Prop::Expr(e) = p {
                f(e);
            }
        };
        self.for_each_place(&mut visit);
        self.for_each_content(&mut visit);
        self.time_remap.iter().for_each(&mut visit);
        for c in &self.trackers {
            c.walk(&mut visit);
        }
    }

    /// The properties of what it draws.
    fn for_each_content<'a>(&'a self, visit: &mut dyn FnMut(&'a Prop)) {
        self.text.iter().for_each(&mut *visit);
        for m in &self.masks {
            for p in [&m.shape, &m.feather, &m.opacity, &m.expansion] {
                visit(p);
            }
        }
        for e in self.effects.iter().chain(&self.layer_styles) {
            e.params.iter().for_each(|(_, p)| visit(p));
        }
        let below = self.contents.iter().chain(&self.text_animators);
        // Paint strokes and Puppet pins are below their effect.
        let of_effects = self.effects.iter().flat_map(|e| &e.children);
        for c in below.chain(of_effects) {
            c.walk(visit);
        }
        if let Some(t) = &self.text_path {
            for p in [
                &t.reverse,
                &t.perpendicular,
                &t.force_alignment,
                &t.first_margin,
                &t.last_margin,
            ] {
                visit(p);
            }
        }
        self.text_alignment.iter().for_each(&mut *visit);
    }

    /// The properties of where it is and how strongly it shows, of a camera and of a light.
    fn for_each_place<'a>(&'a self, visit: &mut dyn FnMut(&'a Prop)) {
        let t = &self.transform;
        match &t.position {
            Position::Combined(p) => visit(p),
            Position::Separate(xyz) => xyz.iter().for_each(&mut *visit),
        }
        for p in [
            &t.anchor,
            &t.scale,
            &t.orientation,
            &t.rotation_x,
            &t.rotation_y,
            &t.rotation,
            &t.opacity,
            &t.point_of_interest,
        ] {
            visit(p);
        }
        if let Some(c) = &self.camera {
            c.props().into_iter().for_each(&mut *visit);
        }
        self.options.iter().for_each(|(_, p)| visit(p));
        if let Some(l) = &self.light {
            for p in [
                &l.intensity,
                &l.color,
                &l.cone_angle,
                &l.cone_feather,
                &l.falloff,
                &l.radius,
                &l.falloff_distance,
                &l.shadow_darkness,
                &l.shadow_diffusion,
                &l.background_opacity,
                &l.background_blur,
            ] {
                visit(p);
            }
        }
    }

    /// Whether anything of the layer has an expression: a comp without any is
    /// evaluated without the expression engine.
    fn has_expressions(&self) -> bool {
        let mut any = false;
        self.for_each_expr(|_| any = true);
        let below = self.contents.iter().chain(&self.text_animators);
        any || below
            .chain(&self.trackers)
            .any(|p| p.has_selector_expressions())
    }

    /// Text layers: the animators at `cx`, their selectors' values for `text`
    /// included.
    pub(crate) fn evaluated_animators(&self, cx: &Cx<'_, '_>, text: &str) -> Arc<[EvaluatedPrim]> {
        let animators = sample_prims(&self.text_animators, self.fixed_animators.as_ref(), cx);
        if self.live_selectors {
            finish_selectors(&self.text_animators, &animators, cx, text)
        } else {
            animators
        }
    }

    /// Text layers: what the animators turn characters around at `cx`.
    pub(crate) fn text_anchor_at(&self, cx: &Cx<'_, '_>) -> crate::TextAnchor {
        crate::TextAnchor {
            grouping: self.text_anchor_grouping,
            alignment: match self.text_alignment.as_ref().map(|p| p.sample(cx)) {
                Some(Value::Vec2(v)) => v,
                _ => [0.0; 2],
            },
        }
    }

    /// Text layers: Path Options at `cx`, with a mask chosen.
    pub(crate) fn text_path_at(&self, cx: &Cx<'_, '_>) -> Option<crate::TextPathOptions> {
        self.text_path.as_ref().map(|t| crate::TextPathOptions {
            mask: t.mask.clone(),
            reverse: t.reverse.on(cx),
            perpendicular: t.perpendicular.on(cx),
            force_alignment: t.force_alignment.on(cx),
            first_margin: t.first_margin.sample(cx).as_f64().unwrap_or(0.0),
            last_margin: t.last_margin.sample(cx).as_f64().unwrap_or(0.0),
        })
    }

    /// The path of the layer's mask at `path`.
    pub(crate) fn mask_shape(
        &self,
        path: &PrimPath,
        cx: &Cx<'_, '_>,
    ) -> Option<bae_model::BezierPath> {
        let mask = self.masks.iter().find(|m| m.path == *path)?;
        Some(sample_mask(mask, cx).shape)
    }

    /// The size of the layer's source (footage, solid or pre-comp), else of
    /// its `comp`: `width` / `height` in expressions.
    pub(crate) fn source_size(&self, comp: &CompiledComp) -> (u32, u32) {
        match &self.source {
            CompiledSource::Asset(_, info) => (info.width, info.height),
            CompiledSource::Comp { size, .. } => *size,
            CompiledSource::None => (comp.width, comp.height),
        }
    }

    /// AE's `hasVideo` / `hasAudio`: what the layer's source carries (a pre-comp
    /// has audio when a layer inside it does). `comp_of` finds nested comps.
    pub(crate) fn has_video_audio(
        &self,
        comp_of: &dyn Fn(&PrimPath) -> Option<Arc<CompiledComp>>,
        depth: usize,
    ) -> (bool, bool) {
        match (&self.source, self.kind) {
            (_, LayerKind::Camera | LayerKind::Light) => (false, false),
            (_, LayerKind::Audio) => (false, true),
            (CompiledSource::Asset(_, info), _) => (info.has_video, info.has_audio),
            (CompiledSource::Comp { path, .. }, _) => {
                let audio = depth < 64
                    && comp_of(path).is_some_and(|c| {
                        c.layers
                            .iter()
                            .any(|l| l.has_video_audio(comp_of, depth + 1).1)
                    });
                (true, audio)
            }
            (CompiledSource::None, _) => (true, false),
        }
    }

    pub(crate) fn source_comp(&self) -> Option<&PrimPath> {
        match &self.source {
            CompiledSource::Comp { path, .. } => Some(path),
            _ => None,
        }
    }
}

impl CompiledComp {
    /// One step of AE's evaluation time grid: 1/1024 of a frame (measured in AE 26).
    pub(crate) fn tick(&self) -> Time {
        Time(((self.frame_rate.frame_duration().0 as f64) / 1024.0).round() as i64)
    }

    /// The default camera (camera space → comp space) and its zoom: the one it
    /// keeps, else AE's own for its size.
    fn default_camera(&self) -> (DMat4, f64) {
        match &self.default_camera {
            Some(kept) => (kept.world_matrix, kept.zoom),
            None => crate::default_camera(self.width, self.height, self.pixel_aspect),
        }
    }

    /// View matrix (comp space → camera space, camera looking along +z) and zoom of the
    /// active camera at comp time `ct`: the topmost enabled camera layer that is active,
    /// else the comp's default camera.
    pub(crate) fn camera_at(&self, ct: Time, comp_id: usize, js: Option<&Ctx<'_>>) -> (DMat4, f64) {
        let cam = self.layers.iter().position(|l| {
            l.kind == LayerKind::Camera && l.switches.enabled && l.timing.is_active(ct)
        });
        match cam {
            Some(i) => {
                let layer = &self.layers[i];
                crate::expr::note_read(|| {
                    crate::reads::ExprRead::prim(
                        layer.path.clone(),
                        crate::reads::ReadKind::Prim,
                        Some(ct),
                    )
                });
                let cx = Cx {
                    comp: comp_id,
                    layer: i,
                    ct,
                    lt: layer.timing.layer_time(ct),
                    js,
                };
                let zoom = layer.camera.as_ref().map_or(1777.8, |c| c.zoom.f64(&cx));
                (self.world_at(i, ct, comp_id, js).inverse(), zoom)
            }
            None => {
                let (world, zoom) = self.default_camera();
                (world.inverse(), zoom)
            }
        }
    }

    /// Layer `i`'s world matrix (layer space → comp space) at comp time `ct`, for
    /// expression space transforms.
    pub(crate) fn world_at(
        &self,
        i: usize,
        ct: Time,
        comp_id: usize,
        js: Option<&Ctx<'_>>,
    ) -> DMat4 {
        // The layer, its parent, the parent of that and so on (thousands, maybe), each with its
        // transform; and whether it counts as a 2D one, as an ancestor of a 2D layer.
        let mut chain = Vec::new();
        let (mut next, mut flat) = (Some(i), false);
        while let Some(i) = next {
            let layer = &self.layers[i];
            crate::expr::note_read(|| {
                let kind = crate::reads::ReadKind::Prim;
                crate::reads::ExprRead::prim(layer.path.clone(), kind, Some(ct))
            });
            let cx = Cx {
                comp: comp_id,
                layer: i,
                ct,
                lt: layer.timing.layer_time(ct),
                js,
            };
            chain.push((i, flat, sample_transform(layer, &cx)));
            flat |= !layer.switches.three_d;
            next = (layer.parent).filter(|p| chain.iter().all(|(on, ..)| on != p));
        }
        let mut world = None;
        while let Some((i, flat, mut tf)) = chain.pop() {
            let layer = &self.layers[i];
            let cx = Cx {
                comp: comp_id,
                layer: i,
                ct,
                lt: layer.timing.layer_time(ct),
                js,
            };
            let three_d = layer.switches.three_d;
            let square = self.square_pixels(i);
            // On the way to the camera itself, when it is parented to this.
            let to_camera = || {
                let below = chain.iter().map(|(on, ..)| *on).chain([i]);
                below
                    .into_iter()
                    .any(|on| self.layers[on].kind == LayerKind::Camera)
            };
            tf.auto_orient = match (layer.auto_orient, layer.kind) {
                (AutoOrient::AlongPath, _) => along_path(layer, &cx, three_d, self.tick()),
                (AutoOrient::Towards, LayerKind::Camera | LayerKind::Light) => look_along(
                    square.dir(layer.transform.point_of_interest.vec3(&cx) - tf.position),
                ),
                (AutoOrient::Towards, _) if three_d && !flat && !to_camera() => {
                    let eye = self.camera_at(ct, comp_id, js).0.inverse().w_axis;
                    self.towards_camera(i, tf.position, world, eye.truncate())
                }
                _ => AutoOrientRotation::None,
            };
            let camera = !flat && matches!(layer.kind, LayerKind::Camera | LayerKind::Light);
            let local = match layer.kind {
                _ if flat => tf.matrix(false),
                _ if camera => tf.camera_matrix(),
                _ => tf.matrix(three_d),
            };
            let local = square.matrix(&tf, local, camera);
            world = Some(world.map_or(local, |p: DMat4| p * local));
        }
        world.expect("the layer itself is in the chain")
    }
}

#[cfg(test)]
mod sharing {
    use super::*;
    use bae_model::{AuthorId, Op};

    fn set(stage: &mut Stage, path: &str, attr: &str, spec: bae_model::AttrSpec) -> StageEvent {
        let author = AuthorId::new("user:test").unwrap();
        let op = Op::SetAttr {
            path: PrimPath::new(path).unwrap(),
            attr: attr.into(),
            spec: Some(spec),
        };
        let done = stage.transact(&author, "set", |tx| tx.apply(op));
        done.map_err(|e: bae_model::ModelError| e).unwrap().1
    }

    /// One compilation for all; after an edit of one layer the others are still the same ones.
    /// Not with an expression, nor with what only one of them shows.
    #[test]
    fn a_comp_is_compiled_once_for_all() {
        let mut stage = Stage::new();
        let author = AuthorId::new("user:test").unwrap();
        let made = stage.transact(&author, "build", |tx| {
            for (path, kind) in [
                ("/c", PrimType::COMP),
                ("/c/layers", PrimType::FOLDER),
                ("/c/layers/a", PrimType::LAYER),
                ("/c/layers/b", PrimType::LAYER),
                ("/other", PrimType::FOLDER),
            ] {
                tx.apply(Op::CreatePrim {
                    path: PrimPath::new(path)?,
                    specifier: Default::default(),
                    prim_type: Some(kind),
                    index: None,
                })?;
            }
            Ok::<_, bae_model::ModelError>(())
        });
        made.unwrap();
        let comp = PrimPath::new("/c").unwrap();
        let mut all: [Evaluator; 3] = Default::default();
        let mut compiled = |stage: &Stage, event: Option<&StageEvent>| {
            let of = all.iter_mut().map(|e| {
                event.into_iter().for_each(|event| e.invalidate(event));
                e.compiled(stage, &comp).unwrap()
            });
            of.collect::<Vec<_>>()
        };
        let same = |c: &[Arc<CompiledComp>]| c.iter().all(|x| Arc::ptr_eq(x, &c[0]));
        let first = compiled(&stage, None);
        assert!(same(&first));
        let value = |v: f64| bae_model::AttrSpec::with_value(Value::Float(v));
        let event = set(&mut stage, "/c/layers/a", "transform:rotation", value(5.0));
        let second = compiled(&stage, Some(&event));
        assert!(same(&second) && !Arc::ptr_eq(&first[0], &second[0]));
        let layer = |c: &CompiledComp, name: &str| {
            c.layers
                .iter()
                .find(|l| l.path.name() == name)
                .unwrap()
                .clone()
        };
        assert!(Arc::ptr_eq(&layer(&first[0], "b"), &layer(&second[0], "b")));
        assert!(!Arc::ptr_eq(
            &layer(&first[0], "a"),
            &layer(&second[0], "a")
        ));
        // One that comes later uses it, too, after an edit of something else.
        set(&mut stage, "/other", "comment", value(1.0));
        let mut late = Evaluator::new();
        assert!(Arc::ptr_eq(
            &second[0],
            &late.compiled(&stage, &comp).unwrap()
        ));
        // Playback has a copy of the stage as it is by now.
        let of_copy = Evaluator::new().compiled(&stage.reading_copy(), &comp);
        assert!(Arc::ptr_eq(&second[0], &of_copy.unwrap()));
        // What a step does before it is done is nobody else's, and may be taken back.
        let undone = stage.transact(&author, "fails", |tx| {
            tx.apply(Op::SetAttr {
                path: PrimPath::new("/c/layers/a")?,
                attr: "transform:rotation".into(),
                spec: Some(value(7.0)),
            })?;
            let within = Evaluator::new().compiled(tx.stage(), &comp).unwrap();
            assert!(!Arc::ptr_eq(&second[0], &within));
            let copy = Evaluator::new().compiled(&tx.stage().reading_copy(), &comp);
            assert!(!Arc::ptr_eq(&second[0], &copy.unwrap()));
            Err::<(), _>(bae_model::ModelError::RootNotEditable)
        });
        assert!(undone.is_err());
        let after = Evaluator::new().compiled(&stage, &comp).unwrap();
        assert!(Arc::ptr_eq(&second[0], &after));
        late.set_overrides(vec![AttrOverride {
            prim: PrimPath::new("/c/layers/a").unwrap(),
            attr: "transform:rotation".into(),
            spec: value(9.0),
        }]);
        assert!(!Arc::ptr_eq(
            &second[0],
            &late.compiled(&stage, &comp).unwrap()
        ));
        let expression = bae_model::AttrSpec {
            expression: Some(bae_model::Expression::new("value + 1")),
            ..value(5.0)
        };
        let event = set(&mut stage, "/c/layers/b", "transform:rotation", expression);
        assert!(!same(&compiled(&stage, Some(&event))));
    }
}
