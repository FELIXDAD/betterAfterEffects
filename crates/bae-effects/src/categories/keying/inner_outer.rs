//! Inner/Outer Key (`ADBE ATG Extract`): keeps what one mask path holds, drops what is
//! outside another, and finds the edge between the two.

use std::hash::{Hash, Hasher};
use std::sync::{Arc, Weak};

use bae_gpu::{GpuContext, wgpu};
use bae_model::{EffectDef, ParamKind, Value};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError, RenderMask,
    effect::MaskSelect,
};
use glam::DVec2;
use parking_lot::Mutex;
use wgpu::util::DeviceExt;

use crate::effects::image_grid;
use crate::gpu::{self, Binding, Kernel, KernelKey, KernelSource, Resource, UniformWriter};
use crate::params::Params;
use crate::{Builtin, EffectTarget, TargetEffect, catalog::DefBuilder, drawn, rust_builtin};

mod field;
mod nearest;

use field::{Area, BLUR, Field, Outline, Stroke, Strokes};

/// Paths beside the first one, of the foreground and of the background.
const MORE: u32 = 9;
/// Clean-up strokes of each side.
const CLEANUPS: u32 = 8;

fn path(mut b: DefBuilder, id: u32, name: &str, zh: &str) -> DefBuilder {
    b.push(id, name, zh, ParamKind::Path, None);
    b.static_param()
}

fn paths(
    b: DefBuilder,
    first: u32,
    names: [&str; 2],
    group: [&str; 2],
    more: [&str; 2],
) -> DefBuilder {
    let mut b = path(b, first, names[0], names[1]);
    b.push(first + 1, group[0], group[1], ParamKind::GroupStart, None);
    for i in 0..MORE {
        let [name, zh] = more.map(|n| format!("{n} {}", i + 2));
        b = path(b, first + 2 + i, &name, &zh);
    }
    b.push(first + 2 + MORE, "", "", ParamKind::GroupEnd, None);
    b
}

fn cleanups(mut b: DefBuilder, first: u32, group: [&str; 2]) -> DefBuilder {
    b.push(first, group[0], group[1], ParamKind::GroupStart, None);
    for i in 0..CLEANUPS {
        let id = first + 1 + 5 * i;
        let [name, zh] = ["Cleanup", "清理"].map(|n| format!("{n} {}", i + 1));
        b.push(id, &name, &zh, ParamKind::GroupStart, None);
        b = path(b, id + 1, "Path", "路径")
            .slider(
                id + 2,
                "Brush Radius",
                "画笔半径",
                5.0,
                [1.0, 1000.0],
                [1.0, 50.0],
                1,
                "none",
            )
            .slider(
                id + 3,
                "Brush Pressure",
                "画笔压力",
                0.5,
                [0.0, 1.0],
                [0.0, 1.0],
                1,
                "fraction",
            );
        b.push(id + 4, "", "", ParamKind::GroupEnd, None);
    }
    b.push(first + 1 + 5 * CLEANUPS, "", "", ParamKind::GroupEnd, None);
    b
}

pub(super) fn builtin() -> Builtin {
    let b = DefBuilder::new("ADBE ATG Extract", "Inner/Outer Key", "Keying");
    let b = paths(
        b,
        1,
        ["Foreground (Inside)", "前景（内部）"],
        ["Additional Foreground", "其他前景"],
        ["Foreground", "前景"],
    );
    let b = paths(
        b,
        13,
        ["Background (Outside)", "背景（外部）"],
        ["Additional Background", "其他背景"],
        ["Background", "背景"],
    );
    let b = b.slider(
        25,
        "Single Mask Highlight Radius",
        "单个蒙版高光半径",
        5.0,
        [1.0, 1000.0],
        [1.0, 25.0],
        0,
        "none",
    );
    let b = cleanups(b, 26, ["Cleanup Foreground", "清理前景"]);
    let b = cleanups(b, 68, ["Cleanup Background", "清理背景"]);
    let (def, names) = b
        .slider(
            110,
            "Edge Thin",
            "薄化边缘",
            0.0,
            [-100.0, 100.0],
            [0.0, 5.0],
            1,
            "none",
        )
        .slider(
            111,
            "Edge Feather",
            "羽化边缘",
            0.0,
            [0.0, 100.0],
            [0.0, 10.0],
            1,
            "none",
        )
        .slider(
            112,
            "Edge Threshold",
            "边缘阈值",
            0.0,
            [0.0, 1.0],
            [0.0, 1.0],
            1,
            "pixels",
        )
        .checkbox(113, "Invert Extraction", "反转提取", false)
        .slider(
            114,
            "Blend with Original",
            "与原始图像混合",
            0.0,
            [0.0, 1.0],
            [0.0, 1.0],
            1,
            "fraction",
        )
        .build();
    rust_builtin(
        (Arc::new(InnerOuter::new(def)), names),
        "inner-outer-key",
        "内部/外部键",
        &["抠像", "matte", "hair"],
    )
}

const LABEL: &str = "bae.effects.inner-outer-key";
/// Of the uniform struct in `key.wgsl`.
const UNIFORM: usize = 192;
/// What of the paths stays on the GPU for the next frame, at most: the last, and others
/// while they are no more bytes than this.
const KEPT: usize = 96 << 20;
/// Flags in `key.wgsl`.
const BACKGROUND: u32 = 1;
const INVERTED: u32 = 2;
const LEAST: u32 = 4;
const HAS_ALPHA: u32 = 8;
const HAS_STROKES: u32 = 16;
/// The alpha on its way, and the colours: what is nearly the same on both sides tells
/// nothing, so these are not rounded.
const ALPHA: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
const COLOURS: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
const PASSES: [(&str, Option<wgpu::TextureFormat>); 6] = [
    ("gather", Some(COLOURS)),
    ("settle", Some(COLOURS)),
    ("matte", Some(ALPHA)),
    ("thin", Some(ALPHA)),
    ("feather", Some(ALPHA)),
    ("finish", None),
];

fn kernel(
    rt: &gpu::Runtime,
    entry: &'static str,
    format: wgpu::TextureFormat,
) -> Result<Arc<Kernel>, RenderError> {
    let key = KernelKey {
        owner: Arc::from(LABEL),
        entry: Arc::from(entry),
        variant: gpu::format_key(format),
    };
    rt.kernel(&key, || {
        let wgsl = [
            image_grid::CHANNEL_MATH,
            crate::common::STORED,
            bae_gpu::wgsl!("../../shaders/image_grid.wgsl"),
            bae_gpu::wgsl!("inner_outer/key.wgsl"),
        ]
        .concat()
        .replace("WORKING_FORMAT", crate::blur::format_name(format)?);
        Ok(KernelSource {
            label: LABEL,
            wgsl,
            entry,
            bindings: vec![
                (0, Binding::Uniform(UNIFORM as u32)),
                (1, Binding::Texture),
                (2, Binding::Texture),
                (3, Binding::Texture),
                (4, Binding::Texture),
                (5, Binding::UintTextureArray),
                (6, Binding::Texture),
                (7, Binding::Storage(format)),
            ],
            workgroup: [8, 8, 1],
        })
    })
}

pub(super) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    for (entry, own) in PASSES {
        kernel(rt, entry, own.unwrap_or(format))?;
    }
    nearest::prewarm(rt)
}

/// What the paths alone give, on one GPU.
struct Made {
    gpu: Weak<GpuContext>,
    bytes: usize,
    places: (IRect, wgpu::TextureView),
    strokes: Option<(IRect, wgpu::TextureView)>,
}

type Work = (Option<nearest::Work>, u32);

struct InnerOuter {
    def: EffectDef,
    /// The last ones, the newest at the end. (`None`: the paths tell nothing.)
    kept: Mutex<Vec<(u64, Option<Arc<Made>>)>>,
    /// What new ones are worked out in, and for how many frames none was.
    work: Mutex<Work>,
}
/// So many frames after the paths have come to rest that is given back.
const AT_REST: u32 = 100;

/// The paths of the controls, and the brushes.
struct Asked<'a> {
    inside: Vec<&'a RenderMask>,
    outside: Vec<&'a RenderMask>,
    /// (Path, radius, pressure, whether of the background.)
    strokes: Vec<(&'a RenderMask, f64, f64, bool)>,
    /// Of the edge along the paths, which are on one side only.
    radius: Option<f64>,
}

impl InnerOuter {
    fn new(def: EffectDef) -> Self {
        Self {
            def,
            kept: Mutex::default(),
            work: Mutex::default(),
        }
    }

    fn asked<'a>(&self, p: &EffectParams<'a>) -> Asked<'a> {
        let v = Params::new(&self.def, p);
        let mask = |id| match p.value(id)? {
            Value::PrimRef(path) => p.mask_paths.iter().find(|m| m.path == *path),
            _ => None,
        };
        let side = |first: u32| {
            let more = first + 2..first + 2 + MORE;
            std::iter::once(first)
                .chain(more)
                .filter_map(mask)
                .collect::<Vec<_>>()
        };
        let (inside, outside) = (side(1), side(13));
        let same = inside
            .iter()
            .map(|m| &m.path)
            .eq(outside.iter().map(|m| &m.path));
        let one = same || inside.is_empty() || outside.is_empty();
        let strokes = [(26, false), (68, true)]
            .into_iter()
            .flat_map(|(first, background)| {
                (0..CLEANUPS).map(move |i| (first + 1 + 5 * i, background))
            });
        let strokes = strokes.filter_map(|(id, background)| {
            let pressure = v.f(id + 3).clamp(0.0, 1.0);
            let radius = v.f(id + 2).max(1.0) * p.scale;
            (pressure > 0.0).then_some((mask(id + 1)?, radius, pressure, background))
        });
        Asked {
            strokes: strokes.collect(),
            radius: one.then(|| v.f(25) * p.scale),
            inside,
            outside,
        }
    }

    /// What `asked` gives for the pixels of `layer`; `None` if that is nothing.
    fn made(
        &self,
        gpu: &Arc<GpuContext>,
        asked: &Asked<'_>,
        layer: IRect,
        scale: f64,
    ) -> Result<Option<Arc<Made>>, RenderError> {
        if asked.inside.is_empty() && asked.outside.is_empty() {
            return Ok(None);
        }
        let key = asked.key(layer, scale);
        let same = |made: &Option<Arc<Made>>| {
            made.as_ref()
                .is_none_or(|m| m.gpu.ptr_eq(&Arc::downgrade(gpu)))
        };
        let mut kept = self.kept.lock();
        if let Some(at) = kept.iter().position(|(k, made)| *k == key && same(made)) {
            let found = kept.remove(at);
            kept.push(found.clone());
            drop(kept);
            let mut work = self.work.lock();
            work.1 += 1;
            if work.1 > AT_REST {
                *work = Default::default();
            }
            return Ok(found.1);
        }
        drop(kept);
        let made = make(gpu, asked, layer, scale, &self.work)?.map(Arc::new);
        let mut kept = self.kept.lock();
        kept.push((key, made.clone()));
        let bytes = |made: &Option<Arc<Made>>| made.as_ref().map_or(0, |m| m.bytes);
        while kept.len() > 1
            && (kept.len() > 32 || kept.iter().map(|(_, m)| bytes(m)).sum::<usize>() > KEPT)
        {
            kept.remove(0);
        }
        Ok(made)
    }
}

impl Asked<'_> {
    /// Stands for all a [`Made`] depends on.
    fn key(&self, layer: IRect, scale: f64) -> u64 {
        let mut h = rustc_hash::FxHasher::default();
        let mut path = |mask: &RenderMask| {
            let shape = &mask.shape;
            shape.closed.hash(&mut h);
            for list in [&shape.vertices, &shape.in_tangents, &shape.out_tangents] {
                list.len().hash(&mut h);
                list.iter().for_each(|p| p.map(f64::to_bits).hash(&mut h));
            }
        };
        self.inside.iter().for_each(|m| path(m));
        self.outside.iter().for_each(|m| path(m));
        self.strokes.iter().for_each(|(m, ..)| path(m));
        for (_, radius, pressure, background) in &self.strokes {
            (radius.to_bits(), pressure.to_bits(), background).hash(&mut h);
        }
        (self.inside.len(), self.outside.len()).hash(&mut h);
        self.radius.map(f64::to_bits).hash(&mut h);
        (image_grid::rect4(layer), scale.to_bits()).hash(&mut h);
        h.finish()
    }
}

fn make(
    gpu: &Arc<GpuContext>,
    asked: &Asked<'_>,
    layer: IRect,
    scale: f64,
    work: &Mutex<Work>,
) -> Result<Option<Made>, RenderError> {
    let size = layer.size().map(|v| v as usize);
    let to = (scale, DVec2::new(layer.x0.into(), layer.y0.into()));
    let outline = |mask: &RenderMask| Outline::new(&mask.shape, to);
    let side = |masks: &[&RenderMask]| masks.iter().filter_map(|m| outline(m)).collect::<Vec<_>>();
    let Some(field) = Field::new(
        size,
        &side(&asked.inside),
        &side(&asked.outside),
        asked.radius,
    ) else {
        return Ok(None);
    };
    let places = {
        let mut work = work.lock();
        work.1 = 0;
        nearest::places(gpu, &field, &mut work.0)?
    };
    let strokes: Vec<_> = (asked.strokes.iter())
        .filter_map(|&(mask, radius, pressure, background)| {
            let path = outline(mask)?;
            Some(Stroke {
                path,
                radius,
                pressure,
                background,
            })
        })
        .collect();
    let strokes = Strokes::new(size, &strokes);
    let rt = gpu::runtime(gpu);
    let texture = |area: Area, format, bytes: &[u8]| {
        rt.device.create_texture_with_data(
            &rt.queue,
            &wgpu::TextureDescriptor {
                label: Some(LABEL),
                size: wgpu::Extent3d {
                    width: area.size[0] as u32,
                    height: area.size[1] as u32,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            bytes,
        )
    };
    let seen = |area: Area, texture: &wgpu::Texture, dimension| {
        let [x, y] = [0, 1].map(|i| area.min[i] as i32);
        let [w, h] = [0, 1].map(|i| area.size[i] as i32);
        let at = IRect::new(
            layer.x0 + x,
            layer.y0 + y,
            layer.x0 + x + w,
            layer.y0 + y + h,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(dimension),
            ..Default::default()
        });
        (at, view)
    };
    let sums = strokes.map(|s| {
        let mut bytes = vec![0; s.sums.len() * 8];
        for (bytes, sums) in bytes.as_chunks_mut::<8>().0.iter_mut().zip(&s.sums) {
            let [fore, back] = sums.map(|v| u64::from(v.to_bits()));
            *bytes = (fore | back << 32).to_le_bytes();
        }
        (s.area, bytes)
    });
    let places = places.unwrap_or_else(|| {
        let format = wgpu::TextureFormat::Rgba16Uint;
        texture(field.area, format, &field.places())
    });
    let [w, h] = field.area.size;
    Ok(Some(Made {
        gpu: Arc::downgrade(gpu),
        bytes: w * h * 8 + sums.as_ref().map_or(0, |(_, sums)| sums.len()),
        places: seen(field.area, &places, wgpu::TextureViewDimension::D2Array),
        strokes: sums.map(|(area, sums)| {
            let sums = texture(area, wgpu::TextureFormat::Rg32Float, &sums);
            seen(area, &sums, wgpu::TextureViewDimension::D2)
        }),
    }))
}

impl Effect for InnerOuter {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn path_dependencies(&self, _: &EffectParams<'_>) -> Option<MaskSelect> {
        Some(MaskSelect::All)
    }

    /// (An uncertain pixel's colours can come from anywhere.)
    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        if roi.is_empty() {
            roi
        } else {
            roi.union(&image_grid::layer_rect(p))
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

/// The pictures a pass reads: the foreground's colours or the alpha before, the
/// background's, the alpha.
#[derive(Clone, Copy, Default)]
struct Reads<'a> {
    a: Option<&'a GpuImage>,
    b: Option<&'a GpuImage>,
    c: Option<&'a GpuImage>,
}

/// What a pass does besides.
#[derive(Clone, Copy, Default)]
struct How {
    step: [i32; 2],
    share: f32,
    threshold: f32,
    blend: f32,
    flags: u32,
}

struct Passes<'a> {
    input: &'a GpuImage,
    grid: f64,
    layer: IRect,
    made: &'a Made,
    store: [u32; 2],
}

impl Passes<'_> {
    fn run(
        &self,
        target: &mut dyn EffectTarget,
        entry: &'static str,
        roi: IRect,
        reads: Reads<'_>,
        how: How,
    ) -> Result<GpuImage, RenderError> {
        let rt = gpu::runtime(target.gpu());
        let own = PASSES
            .iter()
            .find(|(name, _)| *name == entry)
            .and_then(|p| p.1);
        let format = own.unwrap_or(target.format());
        let kernel = kernel(&rt, entry, format)?;
        let rect = image_grid::pixel_rect(roi, self.grid);
        let out = drawn::output_format(target, &kernel, rect, self.grid, format)?;
        let corner = |image: Option<&GpuImage>| {
            let at = image.map_or(IRect::default(), |i| {
                image_grid::pixel_rect(i.rect, 1.0 / self.grid)
            });
            [at.x0, at.y0]
        };
        let (places, places_view) = &self.made.places;
        let strokes = self.made.strokes.as_ref();
        let flags = how.flags | if strokes.is_some() { HAS_STROKES } else { 0 };
        let mut u = UniformWriter::with_size(UNIFORM);
        image_grid::image_coords(&mut u, 0, self.input, self.grid);
        u.i32s(32, &image_grid::rect4(roi))
            .i32s(48, &image_grid::rect4(self.layer))
            .i32s(64, &image_grid::rect4(*places))
            .i32s(
                80,
                &image_grid::rect4(strokes.map_or(IRect::default(), |s| s.0)),
            )
            .i32s(96, &corner(reads.a))
            .i32s(104, &corner(reads.b))
            .i32s(112, &corner(reads.c))
            .i32s(120, &how.step)
            .f32s(128, &[how.share, how.threshold, how.blend])
            .u32(140, flags)
            .u32(144, self.store[usize::from(own.is_none())]);
        let offset = gpu::push_uniform(&rt, &u);
        let none = &self.input.view;
        let or_none = |image: Option<&GpuImage>| image.map_or(none, |i| &i.view).clone();
        let [a, b, c] = [reads.a, reads.b, reads.c].map(or_none);
        let resources = [
            Resource::Uniform,
            Resource::View(none),
            Resource::View(&a),
            Resource::View(&b),
            Resource::View(&c),
            Resource::View(places_view),
            Resource::View(strokes.map_or(none, |s| &s.1)),
            Resource::View(&out.view),
        ];
        drawn::run(target, &kernel, &resources, offset, &out, roi.size());
        Ok(out)
    }
}

/// The passes that find the least or the most within `reach` pixels along an axis: how far
/// each looks, and how much of it counts. (A part of a pixel is a part of the way to one
/// more.)
fn thinning(reach: f64) -> Vec<(i32, f32)> {
    let whole = reach.floor() as i32;
    let mut out = Vec::new();
    let mut found = 0;
    while found < whole {
        let step = (found * 2 + 1).min(whole - found);
        found += step;
        out.push((step, 1.0));
    }
    let part = reach.fract();
    if part > 1e-6 {
        out.push((1, part as f32));
    }
    out
}

impl TargetEffect for InnerOuter {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let v = Params::new(&self.def, p);
        let blend = v.f(114).clamp(0.0, 1.0);
        let layer = image_grid::layer_rect(p);
        let made = (!roi.is_empty() && !layer.is_empty() && blend < 1.0)
            .then(|| self.made(target.gpu(), &self.asked(p), layer, p.scale))
            .transpose()?
            .flatten();
        let Some(made) = made else {
            return Ok(input.clone());
        };
        let passes = Passes {
            input,
            grid: image_grid::grid_scale(p, input),
            layer,
            made: &made,
            store: [p.step() as u32, p.store() as u32],
        };
        let thin = v.f(110).clamp(-100.0, 100.0) * p.scale;
        let feather = v.f(111).clamp(0.0, 100.0) * p.scale;
        let threshold = v.f(112).clamp(0.0, 1.0) as f32;
        let inverted = if v.b(113) { INVERTED } else { 0 };
        let reach = thin.abs().ceil() as i32 + feather.ceil() as i32;
        let work = roi.inflate(reach).intersect(&layer);

        // Both sides' colours where the edge is.
        let edge = made.places.0.intersect(&work);
        let mut sides = [None, None];
        if !edge.is_empty() {
            for (side, flags) in sides.iter_mut().zip([0, BACKGROUND]) {
                let rows = IRect::new(edge.x0, edge.y0 - BLUR, edge.x1, edge.y1 + BLUR);
                let how = How {
                    flags,
                    ..Default::default()
                };
                let across = passes.run(
                    target,
                    "gather",
                    rows.intersect(&made.places.0),
                    Reads::default(),
                    how,
                )?;
                let reads = Reads {
                    a: Some(&across),
                    ..Default::default()
                };
                *side = Some(passes.run(target, "settle", edge, reads, how)?);
            }
        }
        let colours = Reads {
            a: sides[0].as_ref(),
            b: sides[1].as_ref(),
            c: None,
        };

        // The alpha beforehand, if one pixel's needs others'.
        let mut alpha = None;
        if (thin != 0.0 || feather > 0.0) && !work.is_empty() {
            let steps = thinning(thin.abs());
            let last = if steps.is_empty() { threshold } else { 0.0 };
            let how = How {
                threshold: last,
                flags: inverted,
                ..Default::default()
            };
            let mut a = passes.run(target, "matte", work, colours, how)?;
            for (axis, step) in [[0, 1], [1, 0]].into_iter().enumerate() {
                for (i, &(far, share)) in steps.iter().enumerate() {
                    let last = axis == 1 && i + 1 == steps.len();
                    let how = How {
                        step: step.map(|v| v * far),
                        share,
                        threshold: if last { threshold } else { 0.0 },
                        flags: if thin > 0.0 { LEAST } else { 0 },
                        ..Default::default()
                    };
                    let reads = Reads {
                        a: Some(&a),
                        ..Default::default()
                    };
                    a = passes.run(target, "thin", work, reads, how)?;
                }
            }
            for step in [[1, 0], [0, 1]].into_iter().filter(|_| feather > 0.0) {
                let how = How {
                    step,
                    share: feather as f32,
                    ..Default::default()
                };
                let reads = Reads {
                    a: Some(&a),
                    ..Default::default()
                };
                a = passes.run(target, "feather", work, reads, how)?;
            }
            alpha = Some(a);
        }
        let how = How {
            threshold,
            blend: blend as f32,
            flags: inverted | if alpha.is_some() { HAS_ALPHA } else { 0 },
            ..Default::default()
        };
        let reads = Reads {
            c: alpha.as_ref(),
            ..colours
        };
        passes.run(target, "finish", roi, reads, how)
    }
}
