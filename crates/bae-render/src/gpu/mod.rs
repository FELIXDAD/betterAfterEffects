//! GPU resources of the compositor: pipelines, bind group layouts, the per-draw
//! record shared with `composite.wgsl`, the mask passes (`mask.wgsl`) and the
//! 8-bit output pass.

use bae_gpu::wgpu;
use bytemuck::{Pod, Zeroable};
use glam::{DAffine2, DMat3, DVec2};
use std::sync::Arc;

use parking_lot::Mutex;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::three_d::Homography;

use crate::blend::{BlendMode, MaskMode};

/// Coverage accumulation buffers of masks (R: path winding, G: expansion outline).
pub(crate) const MASK_ACCUM_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
/// Mask coverage and combined mask images.
pub(crate) const MASK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;

use crate::packed::wgsl;

/// Shader flags (must match `composite.wgsl`).
pub(crate) mod flags {
    pub const TEXTURE: u32 = 1;
    pub const STRAIGHT: u32 = 2;
    pub const MATTE: u32 = 4;
    pub const DST: u32 = 8;
    pub const PRESERVE: u32 = 16;
    pub const CLAMP: u32 = 32;
    pub const OPAQUE: u32 = 64;
    pub const MASK: u32 = 128;
    /// `fwd`/`inv` are full 3×3 homographies (3D layers).
    pub const PROJECTIVE: u32 = 256;
    /// Motion blur: average the samples `extra.y .. extra.y + extra.z`.
    pub const MOTION: u32 = 512;
    /// Lit by the comp's lights: lighting record at vec4 `extra.w`.
    pub const LIT: u32 = 1024;
    /// Motion blur: a lighting record per sample.
    pub const LIT_SAMPLES: u32 = 2048;
    pub const DRAFT: u32 = 4096;
    pub const WIREFRAME: u32 = 8192;
    /// 3D plane over 3D models: the matte slot holds the models' camera
    /// depth, `occlusion` the plane's.
    pub const OCCLUDE: u32 = 16384;
    /// Magnified texture sampling with AE's bicubic (Keys, a = −0.75).
    pub const BICUBIC: u32 = 32768;
    pub const AREA: u32 = 65536;
    /// Draft quality: nor has the mask soft edges.
    pub const HARD_MASK: u32 = 131_072;
}

/// Which fragment entry point a composite pipeline uses: plain draws never pay
/// for the lighting or motion-blur code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Variant {
    /// `fs_main`.
    Plain,
    /// Ordinary textured 2D draws on Metal.
    #[cfg(target_os = "macos")]
    AffineImage,
    /// Those drawn whole, no smaller than their image: most of them.
    #[cfg(target_os = "macos")]
    WholeImage,
    /// The two for one layer in a draw, its [`OneImage`] set before.
    #[cfg(target_os = "macos")]
    OneAffineImage,
    #[cfg(target_os = "macos")]
    OneWholeImage,
    /// Affine image shutter samples that all use bilinear filtering.
    #[cfg(target_os = "macos")]
    MotionImage,
    /// `fs_lit`: 3D layers lit by the comp's lights.
    Lit,
    /// `fs_tinted`: those whose light is one factor ([`crate::light::is_factor`]).
    Tinted,
    /// `fs_motion`: motion-blurred layers (lit or not).
    Motion,
    /// `fs_hiding`: a mask that leaves the colours it hides ([`crate::graph::MaskRef::hides`]).
    Hiding,
}

/// Most layer-space clip half-planes per draw (3D intersections).
pub(crate) const MAX_CLIPS: usize = crate::three_d::MAX_CLIPS;

/// One draw (layer op), laid out like `struct Draw` in `composite.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub(crate) struct DrawData {
    pub fwd_x: [f32; 4],
    pub fwd_y: [f32; 4],
    pub inv_x: [f32; 4],
    pub inv_y: [f32; 4],
    pub rect: [f32; 4],
    pub quad: [f32; 4],
    pub color: [f32; 4],
    pub src: [f32; 4],
    pub matte: [f32; 4],
    pub target: [f32; 4],
    pub mode: [u32; 4],
    /// Input texel `u` → mask region texel: `u · xy + zw`.
    pub mask_uv: [f32; 4],
    /// Mask value `a + b · sample` (x, y); z: the blend gamma of Blend Colors
    /// Using 1.0 Gamma (0: blend the stored values).
    pub mask_val: [f32; 4],
    /// The mask's region in its atlas page (origin x, y and size in texels).
    pub mask_clip: [f32; 4],
    /// Forward homography w row (input texel → target texel) and, in `w`, the
    /// near-plane weight below which geometry is clipped.
    pub fwd_w: [f32; 4],
    /// Inverse homography w row.
    pub inv_w: [f32; 4],
    /// Half-planes `a·u + b·v + c ≥ 0` in input texels (`extra.x` of them).
    pub clips: [[f32; 4]; MAX_CLIPS],
    /// Clip count, first motion sample, sample count, lighting record offset.
    pub extra: [u32; 4],
    /// The plane's camera depth `a·x + b·y + c` at target texel (x, y); w: 1
    /// perspective (it is `1 / depth`), 2 orthographic.
    pub occlusion: [f32; 4],
    /// The first texel of the mask's window (x, y): `mask_uv` gives texels
    /// of the whole mask, its region holds the window.
    pub mask_window: [f32; 4],
}

/// What the fragments of a layer in a draw of its own read of its
/// [`DrawData`], laid out like `struct OneImage` in `metal_image.wgsl`.
#[cfg(target_os = "macos")]
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct OneImage {
    rect: [f32; 4],
    sampling: [f32; 4],
    mode: [u32; 4],
    opacity: f32,
    straight: u32,
    levels: f32,
    gamma: f32,
    origin: [f32; 2],
    at: [f32; 2],
}

#[cfg(target_os = "macos")]
impl OneImage {
    pub fn of(draw: &DrawData) -> Self {
        Self {
            rect: draw.rect,
            sampling: draw.src,
            mode: draw.mode,
            opacity: draw.target[2],
            straight: u32::from(draw.mode[1] & flags::STRAIGHT != 0),
            levels: draw.target[3],
            gamma: draw.mask_val[2],
            origin: [draw.fwd_x[3], draw.fwd_y[3]],
            at: [draw.color[0], draw.color[1]],
        }
    }
}

/// One motion-blur sample of a draw: target texel → input texel homography,
/// laid out like `struct Sample` in `composite.wgsl`. `inv_w.w` is
/// `1 / near` for 3D samples (pixels closer than the near plane are empty),
/// 0 otherwise.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub(crate) struct SampleData {
    pub inv_x: [f32; 4],
    pub inv_y: [f32; 4],
    pub inv_w: [f32; 4],
}

impl SampleData {
    /// The sample record for `to_target` (input texels → target texels): a 3D
    /// placement clipped at `near`, or (`near = None`) an affine one.
    pub fn new(to_target: &Homography, near: Option<f64>) -> Option<SampleData> {
        let affine = match near {
            Some(_) => None,
            None => Some(to_target.as_affine()?),
        };
        let inv = to_target.inverse()?;
        let r = |i: usize| inv.0.row(i).as_vec3().extend(0.0).to_array();
        let inv_w = match (near, affine) {
            (Some(n), _) => {
                let mut w = r(2);
                w[3] = (1.0 / n) as f32;
                w
            }
            (None, Some(a)) => {
                // Perpendicular edge scales, as in `DrawData::geometry`.
                let det = a.matrix2.determinant().abs();
                let kx = det / a.matrix2.y_axis.length();
                let ky = det / a.matrix2.x_axis.length();
                [kx as f32, ky as f32, 1.0, 0.0]
            }
            (None, None) => return None,
        };
        Some(SampleData {
            inv_x: r(0),
            inv_y: r(1),
            inv_w,
        })
    }
}

impl DrawData {
    /// Fills the geometry from `transform` (input texels → target texels), the
    /// content rectangle in input texels and the target size. `None` when the
    /// transform is degenerate.
    pub fn geometry(transform: &DAffine2, rect: [f64; 4], target: [u32; 2]) -> Option<DrawData> {
        let det = transform.matrix2.determinant();
        if !det.is_finite() || det.abs() < 1e-12 {
            return None;
        }
        let inv = transform.inverse();
        let row = |a: &DAffine2| {
            let (m, t) = (a.matrix2, a.translation);
            (
                [m.x_axis.x as f32, m.y_axis.x as f32, t.x as f32, 0.0],
                [m.x_axis.y as f32, m.y_axis.y as f32, t.y as f32, 0.0],
            )
        };
        let (fwd_x, fwd_y) = row(transform);
        let (inv_x, inv_y) = row(&inv);
        // Perpendicular distance scale: target pixels per input texel across the
        // edges x = const (|det| / |y axis|) and y = const (|det| / |x axis|).
        let kx = det.abs() / transform.matrix2.y_axis.length();
        let ky = det.abs() / transform.matrix2.x_axis.length();
        // Quad margin: the edge ramp reaches half a footprint (max of one target
        // pixel and one input texel) beyond the edge; one full footprint is safe.
        let (mx, my) = ((1.0 / kx).max(1.0), (1.0 / ky).max(1.0));
        Some(DrawData {
            fwd_x,
            fwd_y,
            inv_x,
            inv_y,
            rect: rect.map(|v| v as f32),
            quad: [
                (rect[0] - mx) as f32,
                (rect[1] - my) as f32,
                (rect[2] + mx) as f32,
                (rect[3] + my) as f32,
            ],
            src: [0.0, 0.0, kx as f32, ky as f32],
            target: [target[0] as f32, target[1] as f32, 1.0, 0.0],
            fwd_w: [0.0, 0.0, 1.0, 0.0],
            inv_w: [0.0, 0.0, 1.0, 0.0],
            ..DrawData::default()
        })
    }

    /// The target texels in which something can show of a picture as it is kept
    /// ([`crate::GpuImage::kept`]): all of them where that is not simple to say.
    pub fn around_kept(&self) -> crate::geom::IRect {
        let everywhere = crate::geom::IRect::new(0, 0, i32::MAX, i32::MAX);
        let moves = flags::PROJECTIVE | flags::MOTION;
        let clears = self.mode[0] == BlendMode::StencilAlpha.index()
            || self.mode[0] == BlendMode::StencilLuma.index();
        if self.mode[1] & moves != 0 || clears {
            return everywhere;
        }
        let [x0, y0, x1, y1] = self.color.map(f64::from);
        let side = |row: &[f32; 4]| {
            let [a, b, c] = [row[0], row[1], row[2]].map(f64::from);
            let mid = a * (x0 + x1) / 2.0 + b * (y0 + y1) / 2.0 + c;
            // As far as the filters read, in texels of the image or of the target.
            let half = a.abs() * ((x1 - x0) / 2.0 + 3.0) + b.abs() * ((y1 - y0) / 2.0 + 3.0);
            let ends = [mid - half - 2.0, mid + half + 2.0];
            ends.map(|v| v.clamp(0.0, 1e9))
        };
        let ([left, right], [top, bottom]) = (side(&self.fwd_x), side(&self.fwd_y));
        crate::geom::IRect::new(
            left.floor() as i32,
            top.floor() as i32,
            right.ceil() as i32,
            bottom.ceil() as i32,
        )
    }

    /// Whether the draw mixes texels of its image: they are not the target's pixels.
    pub fn mixes_texels(&self) -> bool {
        let off = |[x, y, at, _]: [f32; 4], axis| {
            // (A thousandth of a pixel off is a quarter of a level.)
            [x, y] != axis || (at - at.round()).abs() >= 1e-3
        };
        self.mode[1] & (flags::PROJECTIVE | flags::MOTION) != 0
            || off(self.fwd_x, [1.0, 0.0])
            || off(self.fwd_y, [0.0, 1.0])
    }

    /// Whether an affine draw no smaller than its image shows nothing outside
    /// `bounds` (target texels) on the sides where they are not `canvas`'s
    /// own: its edge ramp reaches half an input texel out of the content.
    #[cfg(target_os = "macos")]
    pub fn stays_within(&self, bounds: &crate::geom::IRect, canvas: &crate::geom::IRect) -> bool {
        let reach = |row: &[f32; 4]| {
            let [a, b, c] = [row[0], row[1], row[2]].map(f64::from);
            let [x0, y0, x1, y1] = self.rect.map(f64::from);
            // (A little more than half a texel: `u` is interpolated.)
            let half = 0.51;
            let mid = a * (x0 + x1) / 2.0 + b * (y0 + y1) / 2.0 + c;
            let r = a.abs() * ((x1 - x0) / 2.0 + half) + b.abs() * ((y1 - y0) / 2.0 + half);
            (mid - r, mid + r)
        };
        // The centre of the first texel outside a side: half a texel out.
        let side = |low: f64, high: f64, b: [i32; 2], c: [i32; 2]| {
            (b[0] == c[0] || low >= f64::from(b[0]) - 0.5)
                && (b[1] == c[1] || high <= f64::from(b[1]) + 0.5)
        };
        let (x, y) = (reach(&self.fwd_x), reach(&self.fwd_y));
        bounds.intersect(canvas) == *bounds
            && side(x.0, x.1, [bounds.x0, bounds.x1], [canvas.x0, canvas.x1])
            && side(y.0, y.1, [bounds.y0, bounds.y1], [canvas.y0, canvas.y1])
    }

    /// Geometry of a projective draw: `h` maps input texels to homogeneous
    /// target texels with `w` = camera depth; geometry closer than `near` is
    /// clipped. `None` when degenerate.
    pub fn projective(
        h: &Homography,
        rect: [f64; 4],
        target: [u32; 2],
        near: f64,
    ) -> Option<DrawData> {
        if !h.is_invertible() {
            return None;
        }
        let inv = h.inverse()?;
        let row = |m: &DMat3, i: usize| m.row(i).as_vec3().extend(0.0).to_array();
        // Quad margin: one target pixel beyond the edges where the layer is
        // smallest on screen (at least one input texel), from the local scales
        // at the corners in front of the camera.
        let corners = [
            DVec2::new(rect[0], rect[1]),
            DVec2::new(rect[2], rect[1]),
            DVec2::new(rect[2], rect[3]),
            DVec2::new(rect[0], rect[3]),
        ];
        let mut k = DVec2::splat(f64::INFINITY);
        for c in corners {
            if h.w(c) >= near {
                k = k.min(h.axis_scales_at(c));
            }
        }
        let limit = (rect[2] - rect[0]).max(rect[3] - rect[1]).max(1.0);
        let margin = |k: f64| {
            if k.is_finite() && k > 0.0 {
                (1.0 / k).clamp(1.0, limit)
            } else {
                1.0
            }
        };
        let (mx, my) = (margin(k.x), margin(k.y));
        let mut fwd_w = row(&h.0, 2);
        fwd_w[3] = near as f32;
        Some(DrawData {
            fwd_x: row(&h.0, 0),
            fwd_y: row(&h.0, 1),
            inv_x: row(&inv.0, 0),
            inv_y: row(&inv.0, 1),
            rect: rect.map(|v| v as f32),
            quad: [
                (rect[0] - mx) as f32,
                (rect[1] - my) as f32,
                (rect[2] + mx) as f32,
                (rect[3] + my) as f32,
            ],
            target: [target[0] as f32, target[1] as f32, 1.0, 0.0],
            mode: [0, flags::PROJECTIVE, 0, 0],
            fwd_w,
            inv_w: row(&inv.0, 2),
            ..DrawData::default()
        })
    }

    /// Geometry of a motion-blurred draw: the quad covers `bounds` (target
    /// texels) directly; the samples map each pixel back into the input.
    pub fn motion(bounds: [f64; 4], rect: [f64; 4], target: [u32; 2]) -> DrawData {
        DrawData {
            fwd_x: [1.0, 0.0, 0.0, 0.0],
            fwd_y: [0.0, 1.0, 0.0, 0.0],
            fwd_w: [0.0, 0.0, 1.0, 0.0],
            inv_x: [1.0, 0.0, 0.0, 0.0],
            inv_y: [0.0, 1.0, 0.0, 0.0],
            inv_w: [0.0, 0.0, 1.0, 0.0],
            rect: rect.map(|v| v as f32),
            quad: bounds.map(|v| v as f32),
            target: [target[0] as f32, target[1] as f32, 1.0, 0.0],
            mode: [0, flags::MOTION, 0, 0],
            ..DrawData::default()
        }
    }

    /// Adds layer-space clip half-planes given in input texels.
    pub fn set_clips(&mut self, clips: &[[f64; 4]]) {
        let n = clips.len().min(MAX_CLIPS);
        for (dst, c) in self.clips.iter_mut().zip(&clips[..n]) {
            *dst = c.map(|v| v as f32);
        }
        self.extra[0] = n as u32;
    }
}

/// How a draw's output is combined with the target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum BlendKind {
    /// Premultiplied source-over.
    Normal,
    /// Colour `src + dst`, alpha source-over (Add without clamping).
    Add,
    /// Colour `src + dst − src·dst`, alpha source-over.
    Screen,
    /// Colour and alpha `src + dst`: Alpha Add of draws that make up 1 at most.
    Sum,
    /// The shader computes the result from a backdrop copy.
    Replace,
    /// The shader computes the result from the target's own pixel: `Replace`
    /// on GPUs that blend in tile memory ([`Pipelines::reads_in_place`]).
    InPlace,
}

impl BlendKind {
    /// The fixed-function kind for `mode`, or `Replace` when the shader must read
    /// the backdrop.
    pub fn for_mode(mode: BlendMode, clamp: bool, preserve: bool, blendable: bool) -> BlendKind {
        if preserve || !blendable {
            return BlendKind::Replace;
        }
        match mode {
            BlendMode::Normal => BlendKind::Normal,
            BlendMode::Add if !clamp => BlendKind::Add,
            BlendMode::Screen => BlendKind::Screen,
            _ => BlendKind::Replace,
        }
    }

    fn state(self) -> Option<wgpu::BlendState> {
        use wgpu::{BlendComponent as C, BlendFactor as F, BlendOperation as O};
        let over = C {
            src_factor: F::One,
            dst_factor: F::OneMinusSrcAlpha,
            operation: O::Add,
        };
        let color = match self {
            BlendKind::Normal => over,
            BlendKind::Add => C {
                src_factor: F::One,
                dst_factor: F::One,
                operation: O::Add,
            },
            BlendKind::Screen => C {
                src_factor: F::OneMinusDst,
                dst_factor: F::One,
                operation: O::Add,
            },
            BlendKind::Sum => {
                let sum = C {
                    src_factor: F::One,
                    dst_factor: F::One,
                    operation: O::Add,
                };
                return Some(wgpu::BlendState {
                    color: sum,
                    alpha: sum,
                });
            }
            BlendKind::Replace | BlendKind::InPlace => return None,
        };
        Some(wgpu::BlendState { color, alpha: over })
    }
}

/// The layouts of the composite pipelines.
#[derive(Clone)]
struct CompositeLayouts {
    /// The draw records and the textures of a draw.
    draws: wgpu::PipelineLayout,
    /// The same and a [`OneImage`].
    #[cfg(target_os = "macos")]
    one_image: wgpu::PipelineLayout,
}

/// How the GPU filters textures.
#[derive(Clone, Copy)]
struct Filtering {
    /// [`bae_gpu::GpuContext::loads_edge_texels`].
    load_edge_texels: bool,
    /// What it mixes of half floats is one, too.
    mixes_to_half: bool,
}

/// Compiled pipelines and shared objects.
pub(crate) struct Pipelines {
    module: wgpu::ShaderModule,
    /// `module` for [`BlendKind::InPlace`], where the GPU can.
    in_place: Option<wgpu::ShaderModule>,
    filtering: Filtering,
    layouts: CompositeLayouts,
    pub draws_layout: wgpu::BindGroupLayout,
    pub textures_layout: wgpu::BindGroupLayout,
    area: Option<wgpu::ComputePipeline>,
    composite: FxHashMap<CompositeKey, wgpu::RenderPipeline>,
    pub sampler: wgpu::Sampler,
    pub dummy: wgpu::TextureView,
    pub empty_textures: wgpu::BindGroup,
    pub output_layout: wgpu::BindGroupLayout,
    /// The output conversion into `Rgba8Unorm`.
    pub output: wgpu::RenderPipeline,
    output_module: wgpu::ShaderModule,
    output_pipeline_layout: wgpu::PipelineLayout,
    /// Output conversions into other formats (export), created on first use.
    outputs: FxHashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    /// Texture bind groups by the views they bind, with the frame they were
    /// last used in: layer images that persist across frames (remembered
    /// vector sources, cached pre-comps) rebind without a new bind group every
    /// frame. Dropped two frames after their last use ([`Self::end_frame`]).
    bind_groups: FxHashMap<TextureKey, (wgpu::BindGroup, u64)>,
    frame: u64,
    /// Which renderer it is: what one leaves in the shared pipelines for its
    /// next frame is not in time for another's.
    pub(crate) owner: u64,
    /// Wait for the pipelines of one blend mode, as a final render does: with
    /// the others for the first frames, two renders would not be the same.
    waits: bool,
    /// Those of one mode that this frame draws without, even if they are
    /// compiled before it ends: what is alike in a frame has the same bits.
    without: FxHashSet<CompositeKey>,
    /// The device's shared compiled state (`None` only in the shared base).
    shared: Option<Arc<Shared>>,
}

/// Target format, blend kind, fragment variant, the mode of a pipeline that
/// reads the backdrop and blends in one ([`Variant::has_modes`]), and whether it
/// draws pictures as they are kept ([`crate::GpuImage::kept`]).
type CompositeKey = (
    wgpu::TextureFormat,
    BlendKind,
    Variant,
    Option<BlendMode>,
    bool,
);

/// The composite pipelines for one blend mode ([`Shared::of_mode`]).
#[derive(Default)]
struct Modes {
    /// `None`: not compiled yet.
    made: FxHashMap<CompositeKey, Option<wgpu::RenderPipeline>>,
    queue: std::collections::VecDeque<CompositeKey>,
    /// A thread works off the queue.
    working: bool,
}

/// When the pipelines for one blend mode are used. What they draw differs in the
/// last bit here and there: compilers join the arithmetic around the branches
/// that are gone.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum ModePipelines {
    /// Once they are compiled, which begins the first time.
    Compiled,
    #[cfg_attr(not(test), allow(dead_code))]
    Never,
    /// Compiled where they are needed.
    #[cfg_attr(not(test), allow(dead_code))]
    Always,
}

#[cfg(test)]
thread_local! {
    /// Tests compare them with the pipelines for any mode.
    pub(crate) static MODE_PIPELINES: std::cell::Cell<ModePipelines> =
        const { std::cell::Cell::new(ModePipelines::Compiled) };
    /// How often there is none when one is asked for, before it is compiled.
    pub(crate) static MODE_PIPELINES_LATE: std::cell::Cell<u32> =
        const { std::cell::Cell::new(0) };
    /// Each time a pipeline was asked for draws of one mode, and whether it got the
    /// one for that mode alone.
    pub(crate) static MODES_DRAWN: std::cell::RefCell<Vec<(CompositeKey, bool)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn mode_pipelines() -> ModePipelines {
    #[cfg(test)]
    {
        if let Some(late) = MODE_PIPELINES_LATE.get().checked_sub(1) {
            MODE_PIPELINES_LATE.set(late);
            return ModePipelines::Never;
        }
        MODE_PIPELINES.with(std::cell::Cell::get)
    }
    #[cfg(not(test))]
    {
        ModePipelines::Compiled
    }
}

/// Pipelines some frames need beside those that draw layers into composites
/// ([`Shared::composite`]): compiled all together, before the frame is
/// recorded ([`Pipelines::prepare`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part {
    /// Layers' masks.
    Masks,
    /// Adjustment layers.
    Mix(wgpu::TextureFormat),
    /// Depth of field.
    Dof(wgpu::TextureFormat),
    /// 3D models: opaque, see-through and their shadows.
    Models(wgpu::TextureFormat),
    ModelsSeeThrough(wgpu::TextureFormat),
    ModelShadows,
    ModelPoses,
    /// Lit layers' shadow maps.
    ShadowMap,
    /// Images drawn at less than half their size.
    Area,
}

impl Part {
    /// Calls `f` for what `graph` needs in the working format `format` (a part
    /// can come more than once).
    fn of_graph(
        graph: &crate::graph::RenderGraph,
        format: wgpu::TextureFormat,
        mut f: impl FnMut(Part),
    ) {
        use crate::graph::NodeKind;
        for node in &graph.nodes {
            match &node.kind {
                NodeKind::Composite(c) if !c.ops.is_empty() => f(Part::Area),
                NodeKind::Composite(_)
                | NodeKind::Fill(_)
                | NodeKind::Source(_)
                | NodeKind::Effect(_) => {}
                NodeKind::Mask(_) => f(Part::Masks),
                NodeKind::Mix(_) => f(Part::Mix(format)),
                NodeKind::DepthBlur(_) => f(Part::Dof(format)),
                NodeKind::Sky(_) => f(Part::Models(format)),
                NodeKind::Mesh(m) => {
                    f(Part::Models(format));
                    if crate::exec::mesh::maybe_see_through(m) {
                        f(Part::ModelsSeeThrough(format));
                    }
                    if crate::exec::mesh::may_have_shadows(m) {
                        f(Part::ModelShadows);
                    }
                    if m.models.iter().any(|m| m.model.pose.is_some()) {
                        f(Part::ModelPoses);
                    }
                }
                NodeKind::ShadowMap(m) => {
                    f(Part::ShadowMap);
                    if !m.lighting.models.is_empty() {
                        f(Part::Models(format));
                        f(Part::ModelShadows);
                    }
                }
            }
        }
    }
}

fn next_owner() -> u64 {
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Compositor state compiled once per device and shared by every renderer on
/// it (the preview, the render queue, …): the shader modules, layouts and
/// pipelines. The app's warm-up compiles the common pipelines in advance
/// ([`CompositorWarmUp`]); a pipeline the UI thread needs before that is
/// compiled in the background and the frame is incomplete meanwhile.
pub(crate) struct Shared {
    device: wgpu::Device,
    outputs: Mutex<FxHashMap<wgpu::TextureFormat, wgpu::RenderPipeline>>,
    base: Pipelines,
    /// `None`: being compiled in the background.
    composite: Mutex<FxHashMap<CompositeKey, Option<wgpu::RenderPipeline>>>,
    modes: Mutex<Modes>,
    /// Whether blend modes get pipelines of their own ([`Self::uses_modes`]).
    uses_modes: bool,
    pub masks: Arc<Mutex<Option<MaskPipelines>>>,
    pub mix: Arc<Mutex<Option<crate::exec::adjust::MixPipelines>>>,
    pub dof: Arc<Mutex<Option<crate::exec::dof::DofPipelines>>>,
    pub display_color: Arc<crate::display_color::DisplayColorPipelines>,
    pub input_color: Arc<crate::color_pass::ColorPasses>,
    pub bars: Arc<crate::bars::BarPasses>,
    pub mesh: Arc<Mutex<Option<crate::exec::mesh::MeshPipelines>>>,
    pub shadow_map: Arc<Mutex<Option<crate::exec::shadowmap::ShadowMapPipeline>>>,
    area: Mutex<Option<wgpu::ComputePipeline>>,
    /// The parts compiled (`true`) or being compiled for a frame (`false`).
    parts: Mutex<FxHashMap<Part, bool>>,
    /// One of `parts` is done.
    part_done: parking_lot::Condvar,
}

static SHARED: Mutex<Vec<(std::sync::Weak<bae_gpu::GpuContext>, Arc<Shared>)>> =
    Mutex::new(Vec::new());

impl Shared {
    /// The shared state of `gpu` (built on first use).
    pub fn get(gpu: &Arc<bae_gpu::GpuContext>) -> Arc<Shared> {
        let mut all = SHARED.lock();
        all.retain(|(g, _)| g.strong_count() > 0);
        if let Some((_, s)) = all
            .iter()
            .find(|(g, _)| std::ptr::eq(g.as_ptr(), Arc::as_ptr(gpu)))
        {
            return s.clone();
        }
        let shared = Arc::new(Shared {
            device: gpu.device().clone(),
            outputs: Default::default(),
            base: Pipelines::build(gpu),
            composite: Mutex::new(FxHashMap::default()),
            modes: Mutex::default(),
            uses_modes: Self::uses_modes(gpu),
            masks: Arc::new(Mutex::new(None)),
            mix: Arc::new(Mutex::new(None)),
            dof: Arc::new(Mutex::new(None)),
            display_color: Default::default(),
            input_color: Default::default(),
            bars: Default::default(),
            mesh: Arc::new(Mutex::new(None)),
            shadow_map: Arc::new(Mutex::new(None)),
            area: Mutex::new(None),
            parts: Default::default(),
            part_done: Default::default(),
        });
        all.push((Arc::downgrade(gpu), shared.clone()));
        shared
    }

    /// A renderer's view of the shared state.
    fn fork(self: &Arc<Self>) -> Pipelines {
        let b = &self.base;
        Pipelines {
            module: b.module.clone(),
            in_place: b.in_place.clone(),
            filtering: b.filtering,
            layouts: b.layouts.clone(),
            draws_layout: b.draws_layout.clone(),
            textures_layout: b.textures_layout.clone(),
            area: None,
            composite: FxHashMap::default(),
            sampler: b.sampler.clone(),
            dummy: b.dummy.clone(),
            empty_textures: b.empty_textures.clone(),
            output_layout: b.output_layout.clone(),
            output: b.output.clone(),
            output_module: b.output_module.clone(),
            output_pipeline_layout: b.output_pipeline_layout.clone(),
            outputs: FxHashMap::default(),
            bind_groups: FxHashMap::default(),
            frame: 0,
            owner: next_owner(),
            waits: false,
            without: Default::default(),
            shared: Some(self.clone()),
        }
    }

    /// The composite pipeline for `key`; on an interactive thread `None`
    /// while it compiles in the background (a redraw is requested when done).
    fn composite(self: &Arc<Self>, key: CompositeKey) -> Option<wgpu::RenderPipeline> {
        let interactive = crate::is_interactive_thread();
        match self.composite.lock().get(&key) {
            Some(Some(p)) => return Some(p.clone()),
            Some(None) if interactive => return None,
            _ => {}
        }
        if interactive {
            self.composite.lock().insert(key, None);
            let shared = self.clone();
            let spawned = std::thread::Builder::new()
                .name("bae-render-compile".into())
                .spawn(move || {
                    let p = shared.create(key);
                    shared.composite.lock().insert(key, Some(p));
                    bae_gpu::warm_up::request_redraw();
                });
            if spawned.is_ok() {
                return None;
            }
        }
        let p = self.create(key);
        self.composite.lock().insert(key, Some(p.clone()));
        Some(p)
    }

    /// Only on Metal, the one they were timed on.
    pub(crate) fn uses_modes(gpu: &bae_gpu::GpuContext) -> bool {
        gpu.adapter_info().backend == wgpu::Backend::Metal
    }

    /// The pipeline of one blend mode: twice as fast as the one for any. `None`
    /// until a thread of low priority has compiled it, which begins now: the
    /// other does meanwhile. If the caller `waits`, it compiles it itself.
    fn of_mode(self: &Arc<Self>, key: CompositeKey, waits: bool) -> Option<wgpu::RenderPipeline> {
        match mode_pipelines() {
            ModePipelines::Compiled if self.uses_modes => {}
            ModePipelines::Compiled | ModePipelines::Never => return None,
            ModePipelines::Always => return Some(self.create(key)),
        }
        let mut modes = self.modes.lock();
        let known = modes.made.get(&key).cloned();
        if let Some(Some(made)) = known {
            return Some(made);
        }
        if waits && !crate::is_interactive_thread() {
            drop(modes);
            return Some(self.make_mode(key));
        }
        if known.is_some() {
            return None;
        }
        modes.made.insert(key, None);
        modes.queue.push_back(key);
        if !std::mem::replace(&mut modes.working, true) {
            let shared = self.clone();
            let spawned = std::thread::Builder::new()
                .name("bae-render-modes".into())
                .spawn(move || {
                    bae_gpu::warm_up::lower_priority();
                    loop {
                        let mut modes = shared.modes.lock();
                        let Some(key) = modes.queue.pop_front() else {
                            modes.working = false;
                            return;
                        };
                        drop(modes);
                        shared.make_mode(key);
                    }
                });
            if let Err(e) = spawned {
                tracing::warn!("pipeline compile thread: {e}");
                modes.working = false;
            }
        }
        None
    }

    fn make_mode(&self, key: CompositeKey) -> wgpu::RenderPipeline {
        let started = std::time::Instant::now();
        let pipeline = self.create(key);
        self.modes.lock().made.insert(key, Some(pipeline.clone()));
        tracing::debug!(
            "compositor: {key:?} compiled in {:.1} ms",
            started.elapsed().as_secs_f64() * 1e3
        );
        pipeline
    }

    /// Compiles the pipelines of the blend modes used most, but those that need
    /// none (Normal, Screen: the GPU blends them).
    fn warm_modes(&self, formats: &[(wgpu::TextureFormat, bool)]) {
        let kind = self.base.shaded();
        #[cfg(target_os = "macos")]
        let images = Variant::IMAGES
            .into_iter()
            .filter(|_| kind == BlendKind::InPlace);
        #[cfg(not(target_os = "macos"))]
        let images = std::iter::empty();
        let variants: Vec<Variant> = images.chain([Variant::Plain]).collect();
        for &(format, _) in formats {
            for mode in [
                BlendMode::Multiply,
                BlendMode::Add,
                BlendMode::Overlay,
                BlendMode::SoftLight,
            ] {
                for &variant in &variants {
                    let key = (format, kind, variant, Some(mode), false);
                    // One a frame asked for is in the queue.
                    if !self.modes.lock().made.contains_key(&key) {
                        bae_gpu::warm_up::give_way();
                        self.make_mode(key);
                    }
                }
            }
        }
    }

    fn create(&self, key: CompositeKey) -> wgpu::RenderPipeline {
        let module = match &self.base.in_place {
            Some(module) if key.1 == BlendKind::InPlace => module,
            _ => &self.base.module,
        };
        let base = &self.base;
        composite_pipeline(&self.device, module, &base.layouts, key, base.filtering)
    }

    /// Compiles the composite pipeline `key` unless it exists.
    fn warm_one(&self, key: CompositeKey) {
        if matches!(self.composite.lock().get(&key), Some(Some(_))) {
            return;
        }
        let p = self.create(key);
        self.composite.lock().insert(key, Some(p));
    }

    /// Whether `part` is compiled. On an interactive thread it compiles in the
    /// background when it is not (a redraw is requested when done); other
    /// threads compile it here, or wait for the thread that does.
    fn part(self: &Arc<Self>, part: Part) -> bool {
        let interactive = crate::is_interactive_thread();
        {
            let mut parts = self.parts.lock();
            loop {
                match parts.get(&part) {
                    Some(true) => return true,
                    Some(false) if interactive => return false,
                    Some(false) => self.part_done.wait(&mut parts),
                    None => break,
                }
            }
            parts.insert(part, false);
        }
        // Forgotten should it panic: nobody waits for it for ever.
        struct Making(Arc<Shared>, Part, bool);
        impl Drop for Making {
            fn drop(&mut self) {
                let mut parts = self.0.parts.lock();
                if self.2 {
                    parts.insert(self.1, true);
                } else {
                    parts.remove(&self.1);
                }
                drop(parts);
                self.0.part_done.notify_all();
            }
        }
        let mut making = Making(self.clone(), part, false);
        let mut make = move || {
            making.0.make(part);
            making.2 = true;
        };
        if !interactive {
            make();
            return true;
        }
        let spawned = std::thread::Builder::new()
            .name("bae-render-compile".into())
            .spawn(move || {
                make();
                drop(make);
                bae_gpu::warm_up::request_redraw();
            });
        if let Err(e) = spawned {
            tracing::warn!("pipeline compile thread: {e}");
        }
        false
    }

    /// Compiles `part`, holding none of the locks renderers draw under.
    fn make(&self, part: Part) {
        use crate::exec::{adjust::MixPipelines, dof::DofPipelines, mesh};
        fn put<T>(slot: &Mutex<Option<T>>, make: impl FnOnce() -> T) {
            if slot.lock().is_none() {
                let made = make();
                slot.lock().get_or_insert(made);
            }
        }
        let device = &self.device;
        let started = std::time::Instant::now();
        match part {
            Part::Masks => put(&self.masks, || {
                let mut masks = MaskPipelines::new(device);
                masks.warm(device);
                masks
            }),
            Part::ShadowMap => put(&self.shadow_map, || {
                crate::exec::shadowmap::ShadowMapPipeline::new(device)
            }),
            Part::Area => put(&self.area, || area_pipeline(device)),
            Part::Mix(format) => {
                let held = self.mix.lock().clone();
                let mut mix = held.unwrap_or_else(|| MixPipelines::new(device));
                mix.warm(device, format);
                match &mut *self.mix.lock() {
                    Some(m) => m.adopt(mix),
                    slot => *slot = Some(mix),
                }
            }
            Part::Dof(format) => {
                let held = self.dof.lock().clone();
                let mut dof = held.unwrap_or_else(|| DofPipelines::new(device));
                dof.warm(device, format);
                match &mut *self.dof.lock() {
                    Some(d) => d.adopt(dof),
                    slot => *slot = Some(dof),
                }
            }
            Part::Models(format) => {
                mesh::MeshPipelines::compile(&self.mesh, device, mesh::Need::Opaque(format));
            }
            Part::ModelsSeeThrough(format) => {
                mesh::MeshPipelines::compile(&self.mesh, device, mesh::Need::SeeThrough(format));
            }
            Part::ModelShadows => {
                mesh::MeshPipelines::compile(&self.mesh, device, mesh::Need::Shadows);
            }
            Part::ModelPoses => {
                mesh::MeshPipelines::compile(&self.mesh, device, mesh::Need::Poses);
            }
        }
        tracing::debug!(
            "compositor: {part:?} compiled in {:.1} ms",
            started.elapsed().as_secs_f64() * 1e3
        );
    }

    /// Compiles the composite pipelines of `formats` (with whether the format
    /// blends in fixed function), the mask passes and the adjustment mixes.
    pub fn warm(&self, formats: &[(wgpu::TextureFormat, bool)]) {
        let shaded = self.base.shaded();
        // Those the GPU blends, if it does in this format.
        let kinds = |blendable: bool| {
            let all = [BlendKind::Normal, BlendKind::Add, BlendKind::Screen, shaded];
            all.into_iter().skip(if blendable { 0 } else { 3 })
        };
        for &(format, blendable) in formats {
            #[cfg(target_os = "macos")]
            if blendable {
                for variant in Variant::IMAGES {
                    for kept in [false, true] {
                        self.warm_one((format, BlendKind::Normal, variant, None, kept));
                        if shaded == BlendKind::InPlace {
                            self.warm_one((format, shaded, variant, None, kept));
                        }
                    }
                    self.warm_one((format, BlendKind::Screen, variant, None, false));
                }
                let moving = Variant::MotionImage;
                self.warm_one((format, BlendKind::Normal, moving, None, false));
            }
            for kind in kinds(blendable) {
                for variant in [
                    Variant::Plain,
                    Variant::Lit,
                    Variant::Tinted,
                    Variant::Motion,
                ] {
                    self.warm_one((format, kind, variant, None, false));
                }
                self.warm_one((format, kind, Variant::Plain, None, true));
            }
        }
        let mut parts = vec![Part::Area, Part::Masks];
        for &(format, _) in formats {
            parts.extend([Part::Mix(format), Part::Models(format)]);
        }
        parts.extend([Part::ModelShadows, Part::ShadowMap]);
        for &(format, _) in formats {
            parts.extend([Part::Dof(format), Part::ModelsSeeThrough(format)]);
        }
        for part in parts {
            // Not marked meanwhile: a frame that needs it does not wait for
            // this thread of low priority, it compiles its own.
            if !self.parts.lock().contains_key(&part) {
                self.make(part);
                self.parts.lock().insert(part, true);
                self.part_done.notify_all();
            }
        }
        // Pictures as they are kept, blurred by their motion or lit. FXC takes 3 seconds
        // for each: all of them have to be in a release package (`bae --bake-fxc`).
        #[cfg(windows)]
        for &(format, blendable) in formats {
            for kind in kinds(blendable) {
                for variant in [Variant::Motion, Variant::Tinted, Variant::Lit] {
                    self.warm_one((format, kind, variant, None, true));
                }
            }
        }
        // Viewer display colour management for the usual working spaces.
        for t in crate::display_color::common_transforms() {
            self.display_color
                .warm(&self.device, &self.base.output_layout, &t);
        }
        // Footage into linearized working spaces.
        let formats: Vec<_> = formats.iter().map(|&(f, _)| f).collect();
        for t in crate::color_pass::common_transforms() {
            self.input_color.warm(&self.device, &t, &formats);
        }
        self.bars.warm(&self.device, &formats);
    }
}

/// Compiles the compositor's pipelines during the app's warm-up: first only
/// what plain text and shape layers need ([`CompositorWarmUp::Basic`], right
/// after the vector renderer, so a layer created early shows at once), the
/// other formats, blend kinds, variants, mask passes and mixes later
/// ([`CompositorWarmUp::Full`], before the effects).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompositorWarmUp {
    /// RGBA16F, normal blending, no lighting or motion blur.
    Basic,
    /// Everything else a frame may have to wait for.
    Full,
    /// Those that only draw faster: the usual blend modes'.
    Modes,
}

impl CompositorWarmUp {
    /// The working formats, with whether they blend in fixed function.
    fn formats(gpu: &bae_gpu::GpuContext) -> Vec<(wgpu::TextureFormat, bool)> {
        let float32 = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
        let mut formats = vec![(wgpu::TextureFormat::Rgba16Float, true)];
        if gpu.features().contains(float32) {
            formats.push((wgpu::TextureFormat::Rgba32Float, true));
        }
        formats
    }
}

impl bae_gpu::WarmUp for CompositorWarmUp {
    fn name(&self) -> &str {
        match self {
            CompositorWarmUp::Basic => "compositor (text and shapes)",
            CompositorWarmUp::Full => "compositor",
            CompositorWarmUp::Modes => "compositor (blend modes)",
        }
    }

    fn priority(&self) -> u8 {
        match self {
            CompositorWarmUp::Basic => 2,
            CompositorWarmUp::Full => 10,
            CompositorWarmUp::Modes => 15,
        }
    }

    fn waits(&self) -> bool {
        *self == CompositorWarmUp::Modes
    }

    fn run(&self, gpu: &Arc<bae_gpu::GpuContext>) -> Result<(), String> {
        let shared = Shared::get(gpu);
        if *self == CompositorWarmUp::Basic {
            shared.warm_one((
                wgpu::TextureFormat::Rgba16Float,
                BlendKind::Normal,
                Variant::Plain,
                None,
                false,
            ));
            #[cfg(target_os = "macos")]
            for variant in Variant::IMAGES {
                shared.warm_one((
                    wgpu::TextureFormat::Rgba16Float,
                    BlendKind::Normal,
                    variant,
                    None,
                    false,
                ));
            }
            return Ok(());
        }
        if *self == CompositorWarmUp::Modes {
            if shared.uses_modes {
                shared.warm_modes(&Self::formats(gpu));
            }
            return Ok(());
        }
        #[cfg(target_os = "macos")]
        {
            let mut pipelines = shared.fork();
            for format in [
                wgpu::TextureFormat::Bgra8Unorm,
                wgpu::TextureFormat::Rgba16Float,
            ] {
                pipelines.output_for(gpu.device(), format);
            }
        }
        shared.warm(&Self::formats(gpu));
        Ok(())
    }
}

/// The views of a texture bind group (src, matte, dst, mask, shadow).
type TextureKey = [Option<wgpu::TextureView>; 5];

impl Variant {
    /// Whether it has pipelines for one blend mode: the usual layers.
    pub(crate) fn has_modes(self) -> bool {
        #[cfg(target_os = "macos")]
        if Self::IMAGES.contains(&self) {
            return true;
        }
        self == Self::Plain
    }
}

#[cfg(target_os = "macos")]
impl Variant {
    /// The images' variants, in the order they are compiled.
    const IMAGES: [Self; 4] = [
        Self::OneWholeImage,
        Self::WholeImage,
        Self::OneAffineImage,
        Self::AffineImage,
    ];

    /// Whether draws of the same texture go in one call.
    pub(crate) fn batches_images(self) -> bool {
        matches!(self, Self::AffineImage | Self::WholeImage)
    }

    /// What draws one layer of these.
    pub(crate) fn of_one(self) -> Self {
        match self {
            Self::AffineImage => Self::OneAffineImage,
            Self::WholeImage => Self::OneWholeImage,
            other => other,
        }
    }

    fn is_one_image(self) -> bool {
        matches!(self, Self::OneAffineImage | Self::OneWholeImage)
    }
}

impl Pipelines {
    /// The renderer's pipelines: a view of the device's shared state.
    pub fn new(gpu: &Arc<bae_gpu::GpuContext>) -> Self {
        Shared::get(gpu).fork()
    }

    /// The shared base: shader modules, layouts and the RGBA8 output.
    fn build(gpu: &bae_gpu::GpuContext) -> Self {
        let device = gpu.device();
        let parts = [
            wgsl!("composite.wgsl"),
            wgsl!("shadow.wgsl"),
            wgsl!("surface.wgsl"),
        ];
        let composite = parts.concat();
        #[cfg(target_os = "macos")]
        let composite = [composite.as_str(), wgsl!("metal_image.wgsl").text()].concat();
        let in_place = blends_in_tiles(gpu).then(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("bae-render.composite in place"),
                source: wgpu::ShaderSource::Wgsl(in_place(&composite).into()),
            })
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bae-render.composite"),
            source: wgpu::ShaderSource::Wgsl(composite.into()),
        });
        let storage = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        // Draw records, motion-blur samples and lighting records.
        let draws_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bae-render.draws"),
            entries: &[storage(0), storage(1), storage(2)],
        });
        let tex = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let textures_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bae-render.textures"),
            entries: &[
                tex(0),
                tex(1),
                tex(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                tex(4),
                tex(5),
                wgpu::BindGroupLayoutEntry {
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    ..tex(6)
                },
            ],
        });
        let layout = |immediate_size| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("bae-render.composite"),
                bind_group_layouts: &[Some(&draws_layout), Some(&textures_layout)],
                immediate_size,
            })
        };
        let layouts = CompositeLayouts {
            draws: layout(0),
            #[cfg(target_os = "macos")]
            one_image: layout(std::mem::size_of::<OneImage>() as u32),
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bae-render.linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let dummy = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("bae-render.dummy"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default());
        let empty_textures = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bae-render.empty"),
            layout: &textures_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&dummy),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&dummy),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&dummy),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&dummy),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&dummy),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(&dummy),
                },
            ],
        });

        let output_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bae-render.output"),
            source: wgpu::ShaderSource::Wgsl(
                [wgsl!("output.wgsl").text(), crate::display_color::IDENTITY]
                    .concat()
                    .into(),
            ),
        });
        let output_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bae-render.output"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let output_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("bae-render.output"),
                bind_group_layouts: &[Some(&output_layout)],
                immediate_size: 0,
            });
        let output = output_pipeline(
            device,
            &output_module,
            &output_pipeline_layout,
            wgpu::TextureFormat::Rgba8Unorm,
        );

        Self {
            module,
            in_place,
            filtering: Filtering {
                load_edge_texels: gpu.loads_edge_texels(),
                mixes_to_half: gpu.adapter_info().backend == wgpu::Backend::Metal,
            },
            layouts,
            draws_layout,
            textures_layout,
            area: None,
            composite: FxHashMap::default(),
            sampler,
            dummy,
            empty_textures,
            output_layout,
            output,
            output_module,
            output_pipeline_layout,
            outputs: Default::default(),
            bind_groups: FxHashMap::default(),
            frame: 0,
            owner: next_owner(),
            waits: false,
            without: Default::default(),
            shared: None,
        }
    }

    /// Whether layers that blend with what is below them read it from the
    /// target as they draw ([`BlendKind::InPlace`]): no copy of it, and no
    /// new pass for each.
    pub fn reads_in_place(&self) -> bool {
        self.in_place.is_some()
    }

    /// How layers blend that the GPU's own blending has no word for.
    fn shaded(&self) -> BlendKind {
        if self.reads_in_place() {
            BlendKind::InPlace
        } else {
            BlendKind::Replace
        }
    }

    /// Lets go of the textures it keeps for the next frames.
    pub fn forget_textures(&mut self) {
        self.bind_groups.clear();
    }

    /// Lets go of the textures of `views`, which no other frame draws with.
    // (A view is hashed and compared by what it is, not by what is in it.)
    #[allow(clippy::mutable_key_type)]
    pub fn forget_views(&mut self, views: &mut Vec<wgpu::TextureView>) {
        if !views.is_empty() {
            let gone: FxHashSet<_> = views.drain(..).collect();
            let reads = |key: &TextureKey| key.iter().flatten().any(|view| gone.contains(view));
            self.bind_groups.retain(|key, _| !reads(key));
        }
    }

    /// Ends a frame: forgets bind groups unused in the last two frames (they
    /// hold their textures).
    pub fn end_frame(&mut self) {
        self.frame += 1;
        let frame = self.frame;
        self.bind_groups.retain(|_, (_, used)| frame - *used <= 2);
    }

    /// The shared mask pipelines (created on first use).
    pub fn masks(&self) -> Arc<Mutex<Option<MaskPipelines>>> {
        self.shared
            .as_ref()
            .map(|s| s.masks.clone())
            .unwrap_or_default()
    }

    /// The shared adjustment-layer mix pipelines (created on first use).
    pub fn mix(&self) -> Arc<Mutex<Option<crate::exec::adjust::MixPipelines>>> {
        self.shared
            .as_ref()
            .map(|s| s.mix.clone())
            .unwrap_or_default()
    }

    /// The shared 3D model pipelines and uploaded models (created on first use).
    pub fn mesh(&self) -> Arc<Mutex<Option<crate::exec::mesh::MeshPipelines>>> {
        self.shared
            .as_ref()
            .map(|s| s.mesh.clone())
            .unwrap_or_default()
    }

    /// The shared depth-of-field pipelines (created on first use).
    /// The shared display colour pipelines.
    pub(crate) fn display_color(&self) -> Arc<crate::display_color::DisplayColorPipelines> {
        self.shared
            .as_ref()
            .map(|s| s.display_color.clone())
            .unwrap_or_default()
    }

    pub fn dof(&self) -> Arc<Mutex<Option<crate::exec::dof::DofPipelines>>> {
        self.shared
            .as_ref()
            .map(|s| s.dof.clone())
            .unwrap_or_default()
    }

    /// The shared shadow-map pipeline (created on first use).
    pub fn shadow_map(&self) -> Arc<Mutex<Option<crate::exec::shadowmap::ShadowMapPipeline>>> {
        self.shared
            .as_ref()
            .map(|s| s.shadow_map.clone())
            .unwrap_or_default()
    }

    /// The output conversion pipeline rendering into `format`.
    pub fn output_for(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
    ) -> &wgpu::RenderPipeline {
        if format == wgpu::TextureFormat::Rgba8Unorm {
            return &self.output;
        }
        let build = || {
            output_pipeline(
                device,
                &self.output_module,
                &self.output_pipeline_layout,
                format,
            )
        };
        self.outputs
            .entry(format)
            .or_insert_with(|| match &self.shared {
                Some(shared) => shared
                    .outputs
                    .lock()
                    .entry(format)
                    .or_insert_with(build)
                    .clone(),
                None => build(),
            })
    }

    /// The composite pipeline for a target format, blend kind and fragment
    /// variant, from the device's shared pipelines: the one for the draws' blend
    /// `mode`, if they have one mode and it is compiled. `None` on an
    /// interactive thread while the one for any is still being compiled (the
    /// frame is incomplete). `kept`: the draws' images are pictures as they are
    /// kept.
    pub fn composite(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        kind: BlendKind,
        variant: Variant,
        mode: Option<BlendMode>,
        kept: bool,
    ) -> Option<&wgpu::RenderPipeline> {
        let key = (format, kind, variant, mode, kept);
        if mode.is_some()
            && !self.composite.contains_key(&key)
            && !self.without.contains(&key)
            && let Some(shared) = &self.shared
        {
            match shared.of_mode(key, self.waits) {
                Some(p) => drop(self.composite.insert(key, p)),
                None => drop(self.without.insert(key)),
            }
        }
        let key = if mode.is_some() && self.composite.contains_key(&key) {
            key
        } else {
            (format, kind, variant, None, kept)
        };
        #[cfg(test)]
        if mode.is_some() {
            let asked = (format, kind, variant, mode, kept);
            MODES_DRAWN.with_borrow_mut(|drawn| drawn.push((asked, key.3.is_some())));
        }
        if !self.composite.contains_key(&key) {
            let pipeline = match &self.shared {
                Some(shared) => shared.composite(key)?,
                None => {
                    composite_pipeline(device, &self.module, &self.layouts, key, self.filtering)
                }
            };
            self.composite.insert(key, pipeline);
        }
        self.composite.get(&key)
    }

    /// A frame begins; one that `waits` has every pipeline of one mode.
    pub(crate) fn begin_frame(&mut self, waits: bool) {
        self.waits = waits;
        self.without.clear();
    }

    /// Makes ready what `graph` needs beside the composite pipelines. `false`
    /// on an interactive thread while something compiles in the background:
    /// recording the graph would compile it right there.
    pub(crate) fn prepare(
        &self,
        graph: &crate::graph::RenderGraph,
        format: wgpu::TextureFormat,
    ) -> bool {
        let Some(shared) = &self.shared else {
            return true;
        };
        let mut ready = true;
        let mut asked = Vec::new();
        Part::of_graph(graph, format, |part| {
            if !asked.contains(&part) {
                asked.push(part);
                // Every one: they compile side by side.
                ready &= shared.part(part);
            }
        });
        ready
    }

    pub fn area_pipeline(&mut self, device: &wgpu::Device) -> &wgpu::ComputePipeline {
        self.area.get_or_insert_with(|| match &self.shared {
            Some(shared) => shared
                .area
                .lock()
                .get_or_insert_with(|| area_pipeline(device))
                .clone(),
            None => area_pipeline(device),
        })
    }

    /// A texture bind group (unused slots get the dummy texture; `shadow` is
    /// the shadow atlas of lit layers).
    #[allow(clippy::too_many_arguments)]
    pub fn textures(
        &mut self,
        device: &wgpu::Device,
        src: Option<&wgpu::TextureView>,
        matte: Option<&wgpu::TextureView>,
        dst: Option<&wgpu::TextureView>,
        mask: Option<&wgpu::TextureView>,
        shadow: Option<&wgpu::TextureView>,
        area: Option<&wgpu::TextureView>,
    ) -> wgpu::BindGroup {
        let key: TextureKey = [src, matte, dst, mask, shadow].map(|v| v.cloned());
        // A reduction belongs to just this draw. Do not retain its texture.
        if area.is_some() {
            return self.create_textures(device, src, matte, dst, mask, shadow, area);
        }
        let frame = self.frame;
        if let Some((group, used)) = self.bind_groups.get_mut(&key) {
            *used = frame;
            return group.clone();
        }
        let group = self.create_textures(device, src, matte, dst, mask, shadow, area);
        self.bind_groups.insert(key, (group.clone(), frame));
        group
    }

    #[allow(clippy::too_many_arguments)]
    fn create_textures(
        &self,
        device: &wgpu::Device,
        src: Option<&wgpu::TextureView>,
        matte: Option<&wgpu::TextureView>,
        dst: Option<&wgpu::TextureView>,
        mask: Option<&wgpu::TextureView>,
        shadow: Option<&wgpu::TextureView>,
        area: Option<&wgpu::TextureView>,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bae-render.textures"),
            layout: &self.textures_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(src.unwrap_or(&self.dummy)),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(matte.unwrap_or(&self.dummy)),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(dst.unwrap_or(&self.dummy)),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(mask.unwrap_or(&self.dummy)),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(shadow.unwrap_or(&self.dummy)),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(area.unwrap_or(&self.dummy)),
                },
            ],
        })
    }
}

/// How a mask pass writes its target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum MaskBlend {
    /// Overwrite (resolve and blur passes).
    Replace,
    /// Merge into the accumulator with a mask mode (AE-CMP-038).
    Mode(MaskMode),
}

impl MaskBlend {
    fn state(self) -> Option<wgpu::BlendState> {
        use wgpu::{BlendComponent as C, BlendFactor as F, BlendOperation as O};
        let c = |src_factor, dst_factor, operation| C {
            src_factor,
            dst_factor,
            operation,
        };
        let component = match self {
            // (|acc − m|, which no blending does: the shader reads what it is
            // from, and overwrites it.)
            MaskBlend::Replace | MaskBlend::Mode(MaskMode::None | MaskMode::Difference) => {
                return None;
            }
            // acc + m − acc·m
            MaskBlend::Mode(MaskMode::Add) => c(F::One, F::OneMinusSrc, O::Add),
            // acc · (1 − m)
            MaskBlend::Mode(MaskMode::Subtract) => c(F::Zero, F::OneMinusSrc, O::Add),
            // acc · m
            MaskBlend::Mode(MaskMode::Intersect) => c(F::Zero, F::Src, O::Add),
            MaskBlend::Mode(MaskMode::Lighten) => c(F::One, F::One, O::Max),
            MaskBlend::Mode(MaskMode::Darken) => c(F::One, F::One, O::Min),
        };
        Some(wgpu::BlendState {
            color: component,
            alpha: component,
        })
    }
}

/// One mask edge, laid out like `struct Edge` in `mask.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub(crate) struct EdgeData {
    /// Ends in region texels.
    pub p0: [f32; 2],
    pub p1: [f32; 2],
    /// The region's origin in its page.
    pub origin: [f32; 2],
    /// The page size.
    pub size: [f32; 2],
    pub xmax: f32,
    pub chan: u32,
    /// Winding contribution (1; 1/N for variable-width feather contours).
    pub weight: f32,
    pub _pad: f32,
}

/// One full-screen mask pass, laid out like `struct Pass` in `mask.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub(crate) struct MaskPassData {
    /// Target region texel → source region texel: `t · xy + zw`.
    pub map: [f32; 4],
    /// The target region's origin in its page (x, y).
    pub origin: [f32; 4],
    /// First texel of the target's window (x, y) and of the source's (z, w):
    /// regions hold windows of whole rasters, computed in their texels.
    pub window: [f32; 4],
    pub blur: [f32; 4],
    pub value: [f32; 4],
    pub mode: [u32; 4],
    pub src_rect: [f32; 4],
}

/// Pipelines of `mask.wgsl`.
pub(crate) struct MaskPipelines {
    module: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    pub layout: wgpu::BindGroupLayout,
    pub sampler: wgpu::Sampler,
    pub edges: wgpu::RenderPipeline,
    passes: FxHashMap<MaskBlend, wgpu::RenderPipeline>,
}

impl MaskPipelines {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bae-render.mask"),
            source: wgpu::ShaderSource::Wgsl(wgsl!("mask.wgsl").into()),
        });
        let storage = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bae-render.mask"),
            entries: &[
                storage(0),
                storage(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bae-render.mask"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bae-render.mask"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let additive = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let edges = mask_pipeline(
            device,
            &module,
            &pipeline_layout,
            ("vs_edge", "fs_edge"),
            MASK_ACCUM_FORMAT,
            Some(wgpu::BlendState {
                color: additive,
                alpha: additive,
            }),
        );
        Self {
            module,
            pipeline_layout,
            layout,
            sampler,
            edges,
            passes: FxHashMap::default(),
        }
    }

    /// Compiles every pass (the warm-up).
    fn warm(&mut self, device: &wgpu::Device) {
        use crate::blend::MaskMode;
        for blend in [
            MaskBlend::Replace,
            MaskBlend::Mode(MaskMode::Add),
            MaskBlend::Mode(MaskMode::Subtract),
            MaskBlend::Mode(MaskMode::Intersect),
            MaskBlend::Mode(MaskMode::Lighten),
            MaskBlend::Mode(MaskMode::Darken),
        ] {
            self.pass(device, blend);
        }
    }

    /// The full-screen pass writing `MASK_FORMAT` with `blend`.
    pub fn pass(&mut self, device: &wgpu::Device, blend: MaskBlend) -> &wgpu::RenderPipeline {
        let (module, layout) = (&self.module, &self.pipeline_layout);
        self.passes.entry(blend).or_insert_with(|| {
            mask_pipeline(
                device,
                module,
                layout,
                ("vs_full", "fs_pass"),
                MASK_FORMAT,
                blend.state(),
            )
        })
    }
}

fn area_pipeline(device: &wgpu::Device) -> wgpu::ComputePipeline {
    crate::compiling("the reduction of large images");
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("bae-render.area"),
        layout: None,
        module: &device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bae-render.area"),
            source: wgpu::ShaderSource::Wgsl(wgsl!("area.wgsl").into()),
        }),
        entry_point: Some("cs_area"),
        compilation_options: Default::default(),
        cache: None,
    })
}

fn mask_pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    (vs, fs): (&str, &str),
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    crate::compiling("masks");
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bae-render.mask"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(vs),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fs),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// A full-screen pass converting a working buffer into `format` (`output.wgsl`).
pub(crate) fn output_pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bae-render.output"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_full"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("fs_out"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Whether fragments can read the pixel they draw over: Apple's GPUs keep it in
/// tile memory. (Not the virtual one of CI machines.)
fn blends_in_tiles(gpu: &bae_gpu::GpuContext) -> bool {
    let info = gpu.adapter_info();
    info.backend == wgpu::Backend::Metal
        && info.name.starts_with("Apple ")
        && !info.name.contains("Paravirtual")
}

/// `composite.wgsl` reading the target's own pixel instead of `t_dst`, a copy
/// of it. WGSL has no word for that pixel: our wgpu-hal gives it to a fragment
/// input at location 15 (`vendor/wgpu-hal/BAE-PATCH.md`).
fn in_place(composite: &str) -> String {
    let changes = [
        (
            "@interpolate(flat) draw: u32,",
            "@interpolate(flat) draw: u32,\n\
             @location(15) @interpolate(flat) under: vec4<f32>,",
        ),
        (
            "(in: VsOut) -> @location(0) vec4<f32> {",
            "(in: VsOut) -> @location(0) vec4<f32> { under = in.under;",
        ),
        (
            "(in: TintedVertex) -> @location(0) vec4<f32> {",
            "(in: TintedVertex) -> @location(0) vec4<f32> { under = in.under;",
        ),
        #[cfg(target_os = "macos")]
        (
            "(in: ImageVertex) -> @location(0) vec4<f32> {",
            "(in: ImageVertex) -> @location(0) vec4<f32> { under = in.under;",
        ),
        ("textureLoad(t_dst, vec2<i32>(floor(p)), 0)", "under"),
    ];
    let mut wgsl = format!("var<private> under: vec4<f32>;\n{composite}");
    for (from, to) in changes {
        let from = bae_gpu::wgsl_text::minify_text(from);
        let from = from.trim_end();
        assert!(wgsl.contains(from), "composite.wgsl has no `{from}`");
        wgsl = wgsl.replace(from, to);
    }
    wgsl
}

/// A composite pipeline (`composite.wgsl`).
fn composite_pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layouts: &CompositeLayouts,
    (format, kind, variant, mode, kept): CompositeKey,
    filtering: Filtering,
) -> wgpu::RenderPipeline {
    let (vertex, fragment) = match variant {
        Variant::Plain => ("vs_main", "fs_main"),
        Variant::Lit => ("vs_main", "fs_lit"),
        Variant::Tinted => ("vs_tinted", "fs_tinted"),
        Variant::Motion => ("vs_main", "fs_motion"),
        Variant::Hiding => ("vs_main", "fs_hiding"),
        #[cfg(target_os = "macos")]
        Variant::AffineImage | Variant::WholeImage if kind == BlendKind::InPlace => {
            ("vs_image", "fs_image_mode")
        }
        #[cfg(target_os = "macos")]
        Variant::AffineImage | Variant::WholeImage => ("vs_image", "fs_image"),
        #[cfg(target_os = "macos")]
        Variant::OneAffineImage | Variant::OneWholeImage if kind == BlendKind::InPlace => {
            ("vs_image", "fs_one_image_mode")
        }
        #[cfg(target_os = "macos")]
        Variant::OneAffineImage | Variant::OneWholeImage => ("vs_image", "fs_one_image"),
        #[cfg(target_os = "macos")]
        Variant::MotionImage => ("vs_main", "fs_motion_image"),
    };
    #[cfg(target_os = "macos")]
    let layout = if variant.is_one_image() {
        &layouts.one_image
    } else {
        &layouts.draws
    };
    #[cfg(not(target_os = "macos"))]
    let layout = &layouts.draws;
    let constants = [
        ("LOAD_EDGE_TEXELS", f64::from(filtering.load_edge_texels)),
        ("MIXES_TO_HALF", f64::from(filtering.mixes_to_half)),
        ("MODE", mode.map_or(255.0, |m| f64::from(m.index()))),
        ("KEPT", f64::from(kept)),
        #[cfg(target_os = "macos")]
        ("CLIPPED", f64::from(variant == Variant::AffineImage)),
        #[cfg(target_os = "macos")]
        (
            "SHRUNK",
            f64::from(!matches!(
                variant,
                Variant::WholeImage | Variant::OneWholeImage
            )),
        ),
    ];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bae-render.composite"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(vertex),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fragment),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: &constants,
                ..Default::default()
            },
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: kind.state(),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod part_tests;

#[cfg(test)]
mod tests {
    use glam::DVec2;

    use super::*;

    #[test]
    fn draw_record_matches_wgsl_layout() {
        // 23 vec4s: the WGSL struct stride.
        assert_eq!(std::mem::size_of::<DrawData>(), 368);
        assert_eq!(std::mem::size_of::<SampleData>(), 48);
        // 3 vec4s, 4 scalars and two vec2s: `struct OneImage` in metal_image.wgsl.
        #[cfg(target_os = "macos")]
        assert_eq!(std::mem::size_of::<OneImage>(), 80);
        // 4 vec2s and 4 scalars: `struct Edge` in mask.wgsl.
        assert_eq!(std::mem::size_of::<EdgeData>(), 48);
        assert_eq!(std::mem::size_of::<MaskPassData>(), 112);
    }

    #[test]
    fn shaders_ship_without_comments() {
        let composite = wgsl!("composite.wgsl").text();
        assert!(!composite.contains("//") && composite.contains("fn fs_main"));
        assert!(composite.len() < include_str!("composite.wgsl").len() * 3 / 4);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_layer_is_whole_with_its_soft_edge() {
        use crate::geom::IRect;
        let canvas = IRect::from_size(100, 100);
        let whole = |scale: f64, at: f64, [from, to]: [i32; 2]| {
            let place = DAffine2::from_scale_angle_translation(
                DVec2::splat(scale),
                0.0,
                DVec2::new(at, 50.0),
            );
            // (The texture is larger than the picture.)
            let draw = DrawData::geometry(&place, [0.0, 0.0, 10.0, 10.0], [128, 128]).unwrap();
            draw.stays_within(&IRect::new(from, 40, to, 100), &canvas)
        };
        assert!(whole(1.0, 20.5, [19, 32]));
        assert!(!whole(1.0, 20.5, [22, 32]));
        assert!(!whole(1.0, 20.5, [19, 30]));
        // Two texels of soft edge at 400 %.
        assert!(whole(4.0, 20.0, [18, 62]));
        assert!(!whole(4.0, 20.0, [19, 62]));
        // Out of the picture on the left; on the right, where the texture goes on.
        assert!(whole(1.0, -5.0, [0, 7]));
        assert!(whole(1.0, 95.0, [94, 100]));
        assert!(!whole(1.0, 95.0, [94, 107]));
    }

    #[test]
    fn geometry_margins_follow_scale() {
        let t = DAffine2::from_scale(DVec2::new(2.0, 0.5));
        let d = DrawData::geometry(&t, [0.0, 0.0, 10.0, 10.0], [100, 100]).unwrap();
        // Margin = max(1 target pixel, 1 input texel): 1 texel along x (magnified),
        // 2 texels (= 1 target pixel) along y.
        assert_eq!(d.quad, [-1.0, -2.0, 11.0, 12.0]);
        assert_eq!(&d.src[2..], &[2.0, 0.5]);
        assert!(DrawData::geometry(&DAffine2::from_scale(DVec2::ZERO), [0.0; 4], [1, 1]).is_none());
    }
}
