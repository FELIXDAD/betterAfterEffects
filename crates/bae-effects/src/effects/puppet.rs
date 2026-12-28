//! AE's Puppet (`ADBE FreePin3`), the effect the Puppet tools create: a
//! triangle mesh over the layer that follows its pins
//! ([`bae_anim::puppet`]), each output pixel reading the layer where its
//! triangle rested. Pixels outside the mesh are transparent, as in AE.
//!
//! The pins are the effect's `PuppetPin` prims, packed into parameter 0 by the
//! comp conversion ([`bae_render::puppet`]). AE keeps Density and Expansion
//! per mesh (Mesh 1); here they are effect parameters.
//!
//! A project from AE brings its meshes along ([`MESHES`]) and deforms as
//! there for as long as the pins, Density and Expansion stay what they were
//! made for. Otherwise the mesh covers where the layer is opaque (AE's
//! auto-traced shapes): the first render without a traced outline reads the
//! layer's alpha back once, asynchronously and at mesh precision
//! ([`take_trace`]); the viewer stores it in Auto-traced Shapes
//! (`puppet.set_mesh`, AE's Create Puppet Mesh), and from then on the mesh is
//! built from it, the same in every render. Separate parts get separate
//! meshes; a part with no pin stays still. Until the outline is stored the
//! mesh is a grid over the layer's bounds.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::{Duration, Instant};

pub use bae_anim::puppet::{Mask, grid, mesh_of, reach, traced};
use bae_anim::puppet::{Rig, TRACE_CELLS, legacy_mesh_of_ae, made_for, rig_of_ae};
use bae_gpu::{BufferInit as _, wgpu};
use bae_model::{EffectDef, ParamKind, PrimPath, Value};
use bae_render::puppet::{self, Pin, PinKind};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};
use glam::DVec2;
use rustc_hash::FxHasher;

use super::image_grid;
use crate::gpu::{self, Binding, Kernel, KernelKey, KernelSource, Resource, UniformWriter};
use crate::{Builtin, EffectTarget, TargetEffect, catalog::DefBuilder, params::Params};

/// The effect's matchName.
pub const MATCH_NAME: &str = puppet::PUPPET_EFFECT;
/// Parameter: Puppet Engine (1 Legacy, 2 Advanced).
pub const ENGINE: u32 = 1;
/// Parameter: Mesh Rotation Refinement (1–20).
pub const REFINEMENT: u32 = 2;
/// Parameter: On Transparent.
pub const ON_TRANSPARENT: u32 = 3;
/// Parameter: the mesh's Expansion (pixels past the layer's bounds).
pub const EXPANSION: u32 = 4;
/// Parameter: the mesh's Density (35 triangles per unit).
pub const DENSITY: u32 = 5;
/// Parameter: Auto-traced Shapes, the layer's traced alpha ([`Mask::to_value`]).
pub const OUTLINES: u32 = 6;
/// Parameter: the meshes a project from AE has ([`rig_of_ae`]).
pub const MESHES: u32 = 7;

const LABEL: &str = "bae.effects.puppet";
const UNIFORM_SIZE: u32 = 64;
/// Tile side for binning triangles (render-grid pixels).
const TILE: u32 = 16;

pub(crate) fn puppet_effect() -> Builtin {
    let def = DefBuilder::new(MATCH_NAME, "Puppet", "Distort")
        .popup(
            ENGINE,
            "Puppet Engine",
            "人偶引擎",
            2,
            &["Legacy", "Advanced"],
        )
        .ae_match_name("ADBE FreePin3 Puppet Engine")
        .static_param()
        .slider(
            REFINEMENT,
            "Mesh Rotation Refinement",
            "网格旋转调整",
            20.0,
            [1.0, 20.0],
            [1.0, 20.0],
            0,
            "",
        )
        .ae_match_name("ADBE FreePin3 Auto Rotate Pins")
        .checkbox(ON_TRANSPARENT, "On Transparent", "在透明背景上", false)
        .ae_match_name("ADBE FreePin3 On Transparent")
        .static_param()
        .slider(
            EXPANSION,
            "Expansion",
            "扩展",
            3.0,
            [0.0, 100.0],
            [0.0, 100.0],
            0,
            "pixels",
        )
        .static_param();
    // AE has these two in the mesh, not among the effect's controls: the
    // Timeline and the tools show them.
    let mut def = def;
    def.hide_last();
    let def = def
        .slider(
            DENSITY,
            "Density",
            "密度",
            10.0,
            [1.0, 100.0],
            [1.0, 100.0],
            0,
            "",
        )
        .static_param();
    let mut def = def;
    def.hide_last();
    def.push(
        OUTLINES,
        "Auto-traced Shapes",
        "自动追踪形状",
        // BAE's numbers, or the bytes a project from AE has.
        ParamKind::ArbitraryData,
        Some(Value::FloatList(Vec::new())),
    );
    let mut def = def.ae_match_name("ADBE FreePin3 Outlines").static_param();
    def.hide_last();
    def.push(
        MESHES,
        "Mesh",
        "网格",
        ParamKind::ArbitraryData,
        Some(Value::Bytes(Vec::new().into())),
    );
    let mut def = def.ae_match_name("ADBE FreePin3 Mesh").static_param();
    def.hide_last();
    let (def, names) = def.build();
    crate::rust_builtin(
        (
            Arc::new(Puppet {
                def,
                posed: Mutex::default(),
                meshes: Mutex::default(),
            }),
            names,
        ),
        "puppet",
        "操控",
        &["puppet", "操控", "人偶"],
    )
}

pub(crate) fn options_zh(id: u32) -> Option<&'static [&'static str]> {
    match id {
        ENGINE => Some(&["旧版", "高级"]),
        _ => None,
    }
}

/// A layer's alpha being read back for its outline.
enum Trace {
    /// Copied to `buffer` (cells of `step` pixels from `origin`) at `since`;
    /// `state` follows its mapping.
    Pending {
        bounds: IRect,
        device: wgpu::Device,
        buffer: wgpu::Buffer,
        origin: DVec2,
        step: f64,
        cols: usize,
        rows: usize,
        since: Instant,
        state: Arc<AtomicU8>,
    },
    /// Read back, waiting for [`take_trace`].
    Ready { bounds: IRect, outlines: Value },
    /// Taken: not read again for these bounds.
    Taken { bounds: IRect },
}

const COPIED: u8 = 0;
const MAPPING: u8 = 1;
const MAPPED: u8 = 2;
const FAILED: u8 = 3;

/// Outlines being traced, per Puppet effect.
static TRACES: LazyLock<Mutex<HashMap<PrimPath, Trace>>> = LazyLock::new(Mutex::default);

/// Moves a pending read-back along without waiting: maps it once its frame
/// is surely submitted, polls, reads it once mapped. `true` when it must
/// start again (failed or lost).
fn advance(trace: &mut Trace) -> bool {
    let Trace::Pending {
        bounds,
        device,
        buffer,
        origin,
        step,
        cols,
        rows,
        since,
        state,
    } = trace
    else {
        return false;
    };
    if state.load(Ordering::Acquire) == COPIED {
        if since.elapsed() < TRACE_SETTLE {
            return false;
        }
        state.store(MAPPING, Ordering::Release);
        let done = state.clone();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            done.store(if r.is_ok() { MAPPED } else { FAILED }, Ordering::Release);
        });
    }
    if state.load(Ordering::Acquire) == MAPPING {
        let _ = device.poll(wgpu::PollType::Poll);
    }
    match state.load(Ordering::Acquire) {
        MAPPING => since.elapsed() > Duration::from_secs(10),
        MAPPED => {
            let alpha: Option<Vec<f32>> = buffer.slice(..).get_mapped_range().ok().map(|d| {
                d.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| f32::from_le_bytes(*c))
                    .collect()
            });
            buffer.unmap();
            let Some(alpha) = alpha else {
                return true;
            };
            let mask = Mask::from_alpha(*origin, *step, *cols, *rows, &alpha);
            *trace = Trace::Ready {
                bounds: *bounds,
                outlines: mask.to_value(),
            };
            false
        }
        FAILED => true,
        _ => false,
    }
}

/// Whether an outline is still being read back (the viewer keeps drawing
/// until it lands).
pub fn tracing() -> bool {
    TRACES
        .lock()
        .unwrap()
        .values()
        .any(|t| matches!(t, Trace::Pending { .. }))
}

/// The outline traced for the Puppet effect `effect` since it was last
/// taken: the value for Auto-traced Shapes (the viewer stores it, asking
/// every frame, which also moves the read-back along).
pub fn take_trace(effect: &PrimPath) -> Option<Value> {
    let mut traces = TRACES.lock().unwrap();
    if let Some(t) = traces.get_mut(effect)
        && advance(t)
    {
        traces.remove(effect);
    }
    let bounds = match traces.get(effect) {
        Some(Trace::Ready { bounds, .. }) => *bounds,
        _ => return None,
    };
    match traces.insert(effect.clone(), Trace::Taken { bounds }) {
        Some(Trace::Ready { outlines, .. }) => Some(outlines),
        _ => None,
    }
}

/// Rigs made lately, the last used one last: one takes milliseconds, and the
/// renderer and the viewer's Show Mesh want the same ones. (As many as a scene
/// of several characters has, or it would make them all again every frame.)
static RIGS: LazyLock<Mutex<Vec<KeptRig>>> = LazyLock::new(Mutex::default);
const RIGS_KEPT: usize = 128;

struct KeptRig {
    /// What it was made of, but for the two values below.
    of: u64,
    outlines: Option<Value>,
    meshes: Option<Value>,
    rig: Arc<Rig>,
}

/// [`ENGINE`]'s first choice.
const LEGACY: f64 = 1.0;

/// The mesh of a Puppet effect bound to `pins`. `parameter`: the effect's.
pub fn rig<'a>(
    pins: &[Pin],
    bounds: IRect,
    parameter: impl Fn(u32) -> Option<&'a Value>,
    density: f64,
    expansion: f64,
) -> Arc<Rig> {
    let (outlines, meshes) = (parameter(OUTLINES), parameter(MESHES));
    let legacy = parameter(ENGINE).and_then(Value::as_f64) == Some(LEGACY);
    let mut h = FxHasher::default();
    [bounds.x0, bounds.y0, bounds.x1, bounds.y1].hash(&mut h);
    [density, expansion].map(f64::to_bits).hash(&mut h);
    legacy.hash(&mut h);
    for pin in pins {
        pin.kind.deforms().hash(&mut h);
        pin.rest.to_array().map(f64::to_bits).hash(&mut h);
        if legacy && pin.kind == PinKind::Starch {
            let [x, y] = pin.position.to_array();
            [x, y, pin.amount, pin.extent]
                .map(f64::to_bits)
                .hash(&mut h);
        }
    }
    let of = h.finish();
    let same =
        |k: &KeptRig| k.of == of && k.outlines.as_ref() == outlines && k.meshes.as_ref() == meshes;
    if let Some(kept) = last_used(&mut RIGS.lock().unwrap(), same) {
        return kept.rig.clone();
    }
    // AE's, unless Density or Expansion are not what it made them for.
    let ae = match meshes {
        Some(Value::Bytes(m)) if made_for(m).is_none_or(|made| made == [density, expansion]) => {
            Some((m, f64::from(bounds.width().max(bounds.height()))))
        }
        _ => None,
    };
    let new = || mesh_of(outlines, corners(bounds), reach(expansion, legacy), density);
    let rig = Arc::new(if legacy {
        let mesh = ae.and_then(|(m, side)| legacy_mesh_of_ae(m, side));
        Rig::legacy(&mesh.unwrap_or_else(new), pins)
    } else {
        ae.and_then(|(m, side)| rig_of_ae(m, pins, side))
            .unwrap_or_else(|| Rig::new(new(), pins))
    });
    let kept = KeptRig {
        of,
        outlines: outlines.cloned(),
        meshes: meshes.cloned(),
        rig: rig.clone(),
    };
    keep(&mut RIGS.lock().unwrap(), kept, RIGS_KEPT);
    rig
}

/// The one of `kept` that `is` it, now the last.
fn last_used<T>(kept: &mut [T], is: impl Fn(&T) -> bool) -> Option<&T> {
    let at = kept.iter().rposition(is)?;
    kept[at..].rotate_left(1);
    kept.last()
}

/// Puts `new` last, at most `most` of them.
fn keep<T>(kept: &mut Vec<T>, new: T, most: usize) {
    if kept.len() >= most {
        kept.remove(0);
    }
    kept.push(new);
}

fn corners(bounds: IRect) -> [DVec2; 2] {
    [[bounds.x0, bounds.y0], [bounds.x1, bounds.y1]].map(|[x, y]| DVec2::new(x.into(), y.into()))
}

/// The mesh at one frame.
struct Posed {
    rig: Arc<Rig>,
    pins: Vec<Pin>,
    refinement: f64,
    /// Where its vertices are.
    to: Vec<DVec2>,
    /// The triangles from the back to the front.
    order: Arc<[u32]>,
    /// The corners of what it covers at rest and now.
    rests: [DVec2; 2],
    covers: [DVec2; 2],
}

/// A posed mesh on the GPU, for one region of one grid.
struct Uploaded {
    posed: Arc<Posed>,
    /// [`gpu::runtime`]'s.
    on: Weak<gpu::Runtime>,
    roi: IRect,
    grid: f64,
    tris: wgpu::Buffer,
    bins: wgpu::Buffer,
}

struct Puppet {
    def: EffectDef,
    /// Meshes posed lately, the last used one last. A frame asks for each several times (its
    /// bounds, the region it reads, its picture, all again for a track matte), the effects of
    /// a comp in turn.
    posed: Mutex<Vec<Arc<Posed>>>,
    /// Those drawn lately, in the same order.
    meshes: Mutex<Vec<Uploaded>>,
}

/// So many stay: the effects of the frames being prepared at the same time, some 10 KB each.
const POSED_KEPT: usize = 256;
/// And of these, about 100 KB each.
const UPLOADED_KEPT: usize = 32;

impl Puppet {
    /// The mesh and where its vertices go at this frame; `None` without pins.
    fn solve(&self, p: &EffectParams<'_>) -> Option<Arc<Posed>> {
        let pins = p.effect.param(puppet::PINS_PARAM).map(puppet::unpack)?;
        if pins.is_empty() || p.layer_bounds.is_empty() {
            return None;
        }
        let v = Params::new(&self.def, p);
        let rig = rig(
            &pins,
            p.layer_bounds,
            |id| v.value(id),
            v.f(DENSITY),
            v.f(EXPANSION).max(0.0),
        );
        let refinement = v.f(REFINEMENT);
        let same = |k: &Arc<Posed>| {
            Arc::ptr_eq(&k.rig, &rig) && (&k.pins, k.refinement) == (&pins, refinement)
        };
        let mut kept = self.posed.lock().unwrap();
        if let Some(posed) = last_used(&mut kept, same) {
            return Some(posed.clone());
        }
        // Overlap pins stand still for the most part, and only they change the order.
        fn lifts(pins: &[Pin]) -> impl Iterator<Item = &Pin> {
            pins.iter().filter(|p| p.lifts())
        }
        let order = (kept.iter().rev())
            .find(|k| Arc::ptr_eq(&k.rig, &rig) && lifts(&k.pins).eq(lifts(&pins)))
            .map(|k| k.order.clone());
        // (Others are looked for meanwhile: frames are prepared several at a time.)
        drop(kept);
        let to = rig.pose(&pins, refinement);
        let posed = Arc::new(Posed {
            order: order.unwrap_or_else(|| rig.drawing_order(&pins)),
            rests: corners_of(&rig.mesh.rest),
            covers: corners_of(&to),
            to,
            pins,
            refinement,
            rig,
        });
        keep(&mut self.posed.lock().unwrap(), posed.clone(), POSED_KEPT);
        Some(posed)
    }

    /// `posed` for the shader: its triangles (render-grid pixels) from the front to the back,
    /// and for each tile of `roi` the ones over it.
    fn upload(
        &self,
        rt: &Arc<gpu::Runtime>,
        posed: &Arc<Posed>,
        roi: IRect,
        grid: f64,
    ) -> Result<[wgpu::Buffer; 2], RenderError> {
        let mut kept = self.meshes.lock().unwrap();
        let same = |k: &Uploaded| {
            Arc::ptr_eq(&k.posed, posed)
                && std::ptr::eq(k.on.as_ptr(), Arc::as_ptr(rt))
                && (k.roi, k.grid) == (roi, grid)
        };
        if let Some(k) = last_used(&mut kept, same) {
            return Ok([k.tris.clone(), k.bins.clone()]);
        }
        let [tris, bins] = tiled(posed, roi, grid);
        let buffer = |data: &[u8]| -> Result<_, RenderError> {
            if data.len() as u64 > rt.device.limits().max_storage_buffer_binding_size {
                return Err(RenderError::Other(
                    "puppet mesh exceeds the GPU buffer limit".into(),
                ));
            }
            Ok(rt.device.buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(LABEL),
                contents: data,
                usage: wgpu::BufferUsages::STORAGE,
            }))
        };
        let new = Uploaded {
            posed: posed.clone(),
            on: Arc::downgrade(rt),
            roi,
            grid,
            tris: buffer(&tris)?,
            bins: buffer(&bins)?,
        };
        let buffers = [new.tris.clone(), new.bins.clone()];
        kept.retain(|k| k.on.strong_count() > 0);
        keep(&mut kept, new, UPLOADED_KEPT);
        Ok(buffers)
    }
}

/// The two buffers of the shader (`tris`, `bins`).
fn tiled(posed: &Posed, roi: IRect, grid: f64) -> [Vec<u8>; 2] {
    let mesh = &posed.rig.mesh;
    let [columns, rows] = tiles(roi);
    let origin = DVec2::new(f64::from(roi.x0), f64::from(roi.y0));
    let mut data: Vec<u8> = Vec::with_capacity(mesh.tris.len() * 48);
    let mut over = Vec::with_capacity(mesh.tris.len());
    // First each tile's start and count, then the triangles over them.
    let mut bins = vec![0u32; (columns * rows) as usize * 2];
    let at_tile = |x: i32, y: i32| (y as u32 * columns + x as u32) as usize;
    // From the front to the back: a tile's first triangle over a pixel is
    // the one to see.
    for t in posed.order.iter().rev() {
        let t = mesh.tris[*t as usize];
        let at = t.map(|v| posed.to[v as usize] / grid);
        let from = t.map(|v| mesh.rest[v as usize] / grid);
        for k in 0..3 {
            for v in [at[k].x, at[k].y, from[k].x, from[k].y] {
                data.extend((v as f32).to_le_bytes());
            }
        }
        let [lo, hi] = corners_of(&at);
        let tile = f64::from(TILE);
        let lo = ((lo - origin - 1.0) / tile)
            .floor()
            .as_ivec2()
            .max(glam::IVec2::ZERO);
        let hi = ((hi - origin + 1.0) / tile)
            .floor()
            .as_ivec2()
            .min(glam::IVec2::new(columns as i32 - 1, rows as i32 - 1));
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                bins[2 * at_tile(x, y) + 1] += 1;
            }
        }
        over.push([lo, hi]);
    }
    let mut end = bins.len() as u32;
    for tile in bins.as_chunks_mut::<2>().0 {
        // (Its start moves along as it is filled, below.)
        tile[0] = end;
        end += tile[1];
    }
    bins.resize(end as usize, 0);
    for (index, [lo, hi]) in over.into_iter().enumerate() {
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                let start = &mut bins[2 * at_tile(x, y)];
                let next = *start as usize;
                *start += 1;
                bins[next] = index as u32;
            }
        }
    }
    let heads = (columns * rows) as usize * 2;
    for tile in bins[..heads].as_chunks_mut::<2>().0 {
        tile[0] -= tile[1];
    }
    [data, bins.into_iter().flat_map(u32::to_le_bytes).collect()]
}

/// How many tiles `roi` has across and down.
fn tiles(roi: IRect) -> [u32; 2] {
    roi.size().map(|v| v.div_ceil(TILE))
}

/// The smallest and the largest coordinates of `points`.
fn corners_of(points: &[DVec2]) -> [DVec2; 2] {
    let none = [DVec2::INFINITY, DVec2::NEG_INFINITY];
    (points.iter()).fold(none, |[lo, hi], p| [lo.min(*p), hi.max(*p)])
}

/// What lies between two `corners` at `scale`, rounded out.
fn bounds([lo, hi]: [DVec2; 2], scale: f64) -> IRect {
    if !lo.is_finite() {
        return IRect::default();
    }
    // Far beyond any picture, within what whole numbers hold.
    let [lo, hi] = [lo, hi].map(|p| (p * scale).clamp(DVec2::splat(-1e9), DVec2::splat(1e9)));
    IRect::new(
        lo.x.floor() as i32,
        lo.y.floor() as i32,
        hi.x.ceil() as i32 + 1,
        hi.y.ceil() as i32 + 1,
    )
}

impl Effect for Puppet {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn output_bounds(&self, p: &EffectParams<'_>, input: IRect) -> IRect {
        match self.solve(p) {
            Some(posed) => bounds(posed.covers, p.scale),
            None => input,
        }
    }

    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        match self.solve(p) {
            Some(posed) => bounds(posed.rests, p.scale),
            None => roi,
        }
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(ctx, p, input, roi)
    }
}

impl TargetEffect for Puppet {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let Some(posed) = self.solve(p) else {
            return Ok(input.clone());
        };
        if roi.is_empty() {
            return Ok(input.clone());
        }
        if outlined(Params::new(&self.def, p).value(OUTLINES)) {
            // Undone, it is traced anew.
            TRACES.lock().unwrap().remove(&p.effect.path);
        } else {
            trace(target, p, input)?;
        }
        let grid = image_grid::grid_scale(p, input);
        let rt = gpu::runtime(target.gpu());
        let pipeline = kernel(&rt, target.format())?;
        let [tris, bins] = self.upload(&rt, &posed, roi, grid)?;
        let out = target.allocate(image_grid::pixel_rect(roi, grid), grid)?;
        let mut u = UniformWriter::with_size(UNIFORM_SIZE as usize);
        image_grid::image_coords(&mut u, 0, input, grid);
        u.i32s(32, &image_grid::rect4(roi))
            .u32(48, tiles(roi)[0])
            .u32(52, posed.rig.mesh.tris.len() as u32)
            .u32(56, p.store() as u32);
        let offset = gpu::push_uniform(&rt, &u);
        let group = rt.bind_group(
            &pipeline,
            &[
                Resource::Uniform,
                Resource::View(&input.view),
                Resource::View(&out.view),
                Resource::Buffer(&tris),
                Resource::Buffer(&bins),
            ],
        );
        let pass = target.compute_pass();
        gpu::dispatch(pass, &pipeline, &group, &[offset], roi.size());
        Ok(out)
    }
}

/// Whether a layer's outline is known.
fn outlined(outlines: Option<&Value>) -> bool {
    match outlines {
        Some(Value::FloatList(f)) => !f.is_empty(),
        Some(Value::Bytes(b)) => !b.is_empty(),
        _ => false,
    }
}

/// Time between recording the copy and mapping it (the frame is submitted).
const TRACE_SETTLE: Duration = Duration::from_millis(50);

/// Moves the outline trace of `p`'s effect along, never waiting on the GPU:
/// records the alpha read-back (a pass summing the layer's alpha into cells,
/// copied to a mappable buffer), maps it a frame later, reads it once mapped.
fn trace(
    target: &mut dyn EffectTarget,
    p: &EffectParams<'_>,
    input: &GpuImage,
) -> Result<(), RenderError> {
    let effect = &p.effect.path;
    let bounds = p.layer_bounds;
    let rt = gpu::runtime(target.gpu());
    let mut traces = TRACES.lock().unwrap();
    let same = |t: &Trace| match t {
        Trace::Pending { bounds: b, .. }
        | Trace::Ready { bounds: b, .. }
        | Trace::Taken { bounds: b } => *b == bounds,
    };
    if let Some(t) = traces.get_mut(effect)
        && same(t)
        && (!matches!(t, Trace::Pending { .. }) || !advance(t))
    {
        return Ok(());
    }
    // Start: the layer's alpha in cells of `step` layer pixels.
    let size = DVec2::new(f64::from(bounds.width()), f64::from(bounds.height()));
    let step = (size.max_element() / TRACE_CELLS).max(1.0);
    let (cols, rows) = (
        (size.x / step).ceil().max(1.0) as usize,
        (size.y / step).ceil().max(1.0) as usize,
    );
    let origin = DVec2::new(f64::from(bounds.x0), f64::from(bounds.y0));
    let grid = image_grid::grid_scale(p, input);
    let bytes = (cols * rows * 4) as u64;
    let cells = rt.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(TRACE_LABEL),
        size: bytes,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let buffer = rt.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(TRACE_LABEL),
        size: bytes,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let pipeline = trace_kernel(&rt, target.format())?;
    let mut u = UniformWriter::with_size(TRACE_UNIFORM_SIZE as usize);
    image_grid::image_coords(&mut u, 0, input, grid);
    u.f32(32, (origin.x / grid) as f32)
        .f32(36, (origin.y / grid) as f32)
        .f32(40, (step / grid) as f32)
        .u32(44, ((step / grid).ceil() as u32).clamp(1, 16))
        .u32(48, cols as u32)
        .u32(52, rows as u32);
    let offset = gpu::push_uniform(&rt, &u);
    let group = rt.bind_group(
        &pipeline,
        &[
            Resource::Uniform,
            Resource::View(&input.view),
            Resource::Buffer(&cells),
        ],
    );
    {
        let mut pass = target
            .encoder()
            .begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some(TRACE_LABEL),
                timestamp_writes: None,
            });
        gpu::dispatch(
            &mut pass,
            &pipeline,
            &group,
            &[offset],
            [cols as u32, rows as u32],
        );
    }
    target
        .encoder()
        .copy_buffer_to_buffer(&cells, 0, &buffer, 0, bytes);
    traces.insert(
        effect.clone(),
        Trace::Pending {
            bounds,
            device: rt.device.clone(),
            buffer,
            origin,
            step,
            cols,
            rows,
            since: Instant::now(),
            state: Arc::new(AtomicU8::new(COPIED)),
        },
    );
    Ok(())
}

const TRACE_LABEL: &str = "bae.effects.puppet.trace";
const TRACE_UNIFORM_SIZE: u32 = 64;

fn trace_kernel(
    rt: &gpu::Runtime,
    format: wgpu::TextureFormat,
) -> Result<Arc<Kernel>, RenderError> {
    rt.kernel(
        &KernelKey {
            owner: TRACE_LABEL.into(),
            entry: "main".into(),
            variant: gpu::format_key(format),
        },
        || {
            Ok(KernelSource {
                label: TRACE_LABEL,
                wgsl: [
                    image_grid::CHANNEL_MATH,
                    crate::common::STORED,
                    crate::wgsl!("../shaders/image_grid.wgsl"),
                    crate::wgsl!("puppet_trace.wgsl"),
                ]
                .concat(),
                entry: "main",
                bindings: vec![
                    (0, Binding::Uniform(TRACE_UNIFORM_SIZE)),
                    (1, Binding::Texture),
                    (2, Binding::ReadWriteBuffer),
                ],
                workgroup: [8, 8, 1],
            })
        },
    )
}

/// Compile the kernels ahead of first use (the effects' background warm-up).
pub(crate) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    kernel(rt, format)?;
    trace_kernel(rt, format).map(|_| ())
}

fn kernel(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<Arc<Kernel>, RenderError> {
    rt.kernel(
        &KernelKey {
            owner: LABEL.into(),
            entry: "main".into(),
            variant: gpu::format_key(format),
        },
        || {
            Ok(KernelSource {
                label: LABEL,
                wgsl: [
                    image_grid::CHANNEL_MATH,
                    crate::common::STORED,
                    crate::wgsl!("../shaders/image_grid.wgsl"),
                    crate::wgsl!("puppet.wgsl"),
                ]
                .concat()
                .replace("WORKING_FORMAT", crate::blur::format_name(format)?),
                entry: "main",
                bindings: vec![
                    (0, Binding::Uniform(UNIFORM_SIZE)),
                    (1, Binding::Texture),
                    (2, Binding::Storage(format)),
                    (3, Binding::ReadBuffer),
                    (4, Binding::ReadBuffer),
                ],
                workgroup: [8, 8, 1],
            })
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_anim::puppet::Mesh;
    use bae_render::RenderEffect;

    fn pin(kind: PinKind, rest: DVec2, position: DVec2) -> Pin {
        Pin {
            kind,
            rest,
            position,
            scale: 100.0,
            rotation: 0.0,
            amount: 0.3,
            extent: 15.0,
            in_front: 0.0,
        }
    }

    /// The mesh with `pins` on it and where they take it.
    struct Moved {
        rest: Vec<DVec2>,
        to: Vec<DVec2>,
    }

    fn deform(mesh: &Mesh, pins: &[Pin], refinement: usize) -> Moved {
        let rig = Rig::new(mesh.clone(), pins);
        let to = rig.pose(pins, refinement as f64);
        Moved {
            rest: rig.mesh.rest,
            to,
        }
    }

    fn nearest(rest: &[DVec2], p: DVec2) -> usize {
        let far = |i: usize| rest[i].distance_squared(p);
        (0..rest.len())
            .min_by(|a, b| far(*a).total_cmp(&far(*b)))
            .unwrap()
    }

    impl Moved {
        /// The vertex closest to `p` at rest: where it rests and where it is.
        fn at(&self, x: f64, y: f64) -> (DVec2, DVec2) {
            let i = nearest(&self.rest, DVec2::new(x, y));
            (self.rest[i], self.to[i])
        }
    }

    /// Puppet Engine picks the algorithm: a Starch pin holds its point in the
    /// Advanced one, not in the Legacy one.
    #[test]
    fn the_engine_is_the_one_chosen() {
        let at = |x: f64, y: f64| DVec2::new(x, y);
        let pins = [
            pin(PinKind::Position, at(20.0, 20.0), at(20.0, 50.0)),
            pin(PinKind::Starch, at(80.0, 20.0), at(80.0, 20.0)),
        ];
        let bounds = IRect::new(0, 0, 100, 40);
        for (engine, by) in [(1.0, at(0.0, 30.0)), (2.0, DVec2::ZERO)] {
            let engine = Value::Float(engine);
            let rig = rig(
                &pins,
                bounds,
                |id| (id == ENGINE).then_some(&engine),
                10.0,
                3.0,
            );
            let v = nearest(&rig.mesh.rest, at(80.0, 20.0));
            let moved = rig.pose(&pins, 20.0)[v] - rig.mesh.rest[v];
            assert!(moved.distance(by) < 1e-6, "engine {engine:?}: {moved}");
        }
    }

    #[test]
    fn a_bend_pin_turns_the_mesh_around_it() {
        let mesh = grid(DVec2::ZERO, DVec2::new(100.0, 20.0), 10.0);
        let centre = mesh.rest[nearest(&mesh.rest, DVec2::new(50.0, 10.0))];
        let mut bend = pin(PinKind::Bend, centre, centre);
        bend.rotation = 90.0;
        let turned = deform(&mesh, &[bend], 20);
        // Clockwise on screen: the right end swings down below the pin.
        let (_, end) = turned.at(100.0, 10.0);
        let want = centre + DVec2::new(0.0, 100.0 - centre.x);
        assert!(end.distance(want) < 12.0, "{end} vs {want}");
        // Scale 50 %: the ends come in.
        let mut small = pin(PinKind::Advanced, centre, centre);
        small.scale = 50.0;
        let shrunk = deform(&mesh, &[small], 20);
        let (_, end) = shrunk.at(100.0, 10.0);
        assert!(end.x < 90.0 && end.x > centre.x, "{end}");
    }

    #[test]
    fn one_pin_moves_the_mesh_and_two_pins_stretch_it_rigidly() {
        let mesh = grid(DVec2::ZERO, DVec2::new(100.0, 40.0), 10.0);
        assert!(mesh.tris.len() >= 300, "{}", mesh.tris.len());
        // An Overlap pin pulls nothing: unchanged.
        let still = deform(&mesh, &[pin(PinKind::Overlap, DVec2::ZERO, DVec2::ONE)], 5);
        assert_eq!(still.to, mesh.rest);
        // One pin: a translation.
        let one = [pin(
            PinKind::Position,
            DVec2::new(50.0, 20.0),
            DVec2::new(60.0, 25.0),
        )];
        let moved = deform(&mesh, &one, 5);
        let d = moved.to[0] - moved.rest[0];
        assert!((d - DVec2::new(10.0, 5.0)).length() < 1.0, "{d}");
        // Two pins turned a quarter round about the left one: the far end
        // follows and the middle stays between them (rigid, not squashed).
        let left = DVec2::new(
            mesh.rest[nearest(&mesh.rest, DVec2::new(0.0, 20.0))].x,
            20.0,
        );
        let right = DVec2::new(100.0, 20.0);
        let pins = [
            pin(PinKind::Position, left, left),
            pin(
                PinKind::Position,
                right,
                left + DVec2::new(0.0, 100.0 - left.x),
            ),
        ];
        let turned = deform(&mesh, &pins, 20);
        let (_, m) = turned.at(50.0, 20.0);
        assert!(
            (m.x - left.x).abs() < 8.0,
            "middle near the turned axis: {m}"
        );
        assert!(m.y > 35.0 && m.y < 85.0, "middle between the pins: {m}");
    }

    fn instance(name: &str, pins: &[Pin]) -> RenderEffect {
        RenderEffect {
            path: PrimPath::new(&format!("/comps/a/layers/{name}/effects/Puppet")).unwrap(),
            enabled: true,
            effect: MATCH_NAME.into(),
            params: vec![(puppet::PINS_PARAM, puppet::pack(pins))],
        }
    }

    fn puppet() -> Puppet {
        Puppet {
            def: puppet_effect().effect().def().clone(),
            posed: Mutex::default(),
            meshes: Mutex::default(),
        }
    }

    fn layer_of(width: i32, instance: &RenderEffect) -> EffectParams<'_> {
        EffectParams {
            layer_bounds: IRect::new(0, 0, width, 40),
            ..EffectParams::new(instance)
        }
    }

    /// The effects of a frame are asked in turn, each several times: every one is posed once,
    /// and again only where its pins moved. What Overlap pins do is worked out once, too.
    #[test]
    fn effects_in_turn_are_posed_once_each() {
        let puppet = puppet();
        let at = |x: f64, y: f64| DVec2::new(x, y);
        let mut over = pin(PinKind::Overlap, at(50.0, 20.0), at(50.0, 20.0));
        over.in_front = 10.0;
        let pins = |to: f64| {
            [
                pin(PinKind::Position, at(20.0, 20.0), at(20.0, to)),
                pin(PinKind::Position, at(80.0, 20.0), at(80.0, 20.0)),
                over,
            ]
        };
        let frame = |to: f64| -> Vec<Arc<Posed>> {
            let effects: Vec<_> = (0..20)
                .map(|i| instance(&format!("l{i}"), &pins(to)))
                .collect();
            let ask = || {
                let layers = effects.iter().enumerate();
                let asked = layers.map(|(i, e)| puppet.solve(&layer_of(100 + i as i32, e)));
                asked.collect::<Option<Vec<_>>>().unwrap()
            };
            let first = ask();
            for (a, b) in first.iter().zip(ask()) {
                assert!(Arc::ptr_eq(a, &b), "posed again in the same frame");
            }
            first
        };
        let (still, moved) = (frame(20.0), frame(35.0));
        for (a, b) in still.iter().zip(&moved) {
            assert!(!Arc::ptr_eq(a, b) && Arc::ptr_eq(&a.rig, &b.rig));
            assert!(Arc::ptr_eq(&a.order, &b.order), "sorted again");
        }
        assert!(puppet.posed.lock().unwrap().len() <= POSED_KEPT);
    }

    /// Each tile has the triangles over it, from the front to the back.
    #[test]
    fn tiles_hold_the_triangles_over_them() {
        let puppet = puppet();
        let at = |x: f64, y: f64| DVec2::new(x, y);
        let pins = [
            pin(PinKind::Position, at(20.0, 20.0), at(15.0, 45.0)),
            pin(PinKind::Position, at(80.0, 20.0), at(110.0, 10.0)),
        ];
        let instance = instance("one", &pins);
        let posed = puppet.solve(&layer_of(100, &instance)).unwrap();
        // Part of it, from inside a tile, at half resolution.
        let (roi, grid) = (IRect::new(3, -5, 45, 30), 2.0);
        let [data, bins] = tiled(&posed, roi, grid);
        let number = |b: &[u8], i: usize| u32::from_le_bytes(b[4 * i..][..4].try_into().unwrap());
        let place = |i: usize| f64::from(f32::from_bits(number(&data, i)));
        let count = posed.order.len();
        assert_eq!(data.len(), count * 48);
        let mut total = 0;
        for tile in 0..3 * 3 {
            let from = at((tile % 3) as f64, (tile / 3) as f64) * 16.0 + at(3.0, -5.0);
            let over = |t: &usize| {
                let c = [0, 4, 8].map(|k| at(place(12 * t + k), place(12 * t + k + 1)));
                let [lo, hi] = corners_of(&c);
                (hi + 1.0).cmpge(from).all() && (lo - 1.0).cmplt(from + 16.0).all()
            };
            let want: Vec<u32> = (0..count).filter(over).map(|t| t as u32).collect();
            let [start, n] = [0, 1].map(|k| number(&bins, 2 * tile + k) as usize);
            let has: Vec<u32> = (start..start + n).map(|i| number(&bins, i)).collect();
            assert_eq!(has, want, "tile {tile}");
            total += n;
        }
        assert_eq!(bins.len(), (3 * 3 * 2 + total) * 4);
    }
}
