//! Smear (`ADBE SCHMEAR`) and Reshape (`ADBE RESHAPE`): what is inside one mask goes to
//! another place or shape and pulls what is around it along, up to a boundary mask.

use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use bae_gpu::wgpu;
use bae_model::{EffectDef, ParamKind, Value};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError, RenderMask,
    effect::MaskSelect,
};
use glam::DVec2;
use wgpu::util::DeviceExt;

use crate::effects::image_grid;
use crate::gpu::UniformWriter;
use crate::params::Params;
use crate::{Builtin, EffectTarget, TargetEffect, catalog::DefBuilder, gpu, rust_builtin};

mod solve;

use solve::{Held, Outline};

const LABEL: &str = "bae.effects.elastic";
/// Of the uniform struct in `draw.wgsl`.
const UNIFORM: u64 = 80;
/// The mesh's cells across and down, at most.
const MESH: u32 = 512;
/// Fields kept: a layer's stays while its masks and controls do.
const KEPT: usize = 8;

const ELASTICITY: &[&str] = &[
    "Stiff",
    "Less Stiff",
    "Below Normal",
    "Normal",
    "Absolutely Normal",
    "Above Average",
    "Loose",
    "Liquid",
    "Super Fluid",
];
const ELASTICITY_ZH: &[&str] = &[
    "生硬",
    "不那么生硬",
    "标准以下",
    "正常",
    "绝对正常",
    "平均以上",
    "松散",
    "液体",
    "超级流体",
];
const METHOD: &[&str] = &["Discrete", "Linear", "Smooth"];
const METHOD_ZH: &[&str] = &["分离", "线性", "平滑"];

pub(super) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    pipeline(rt, format).map(|_| ())
}

fn masks(mut b: DefBuilder, names: &[(u32, &str, &str)]) -> DefBuilder {
    for (id, name, zh) in names {
        b.push(*id, name, zh, ParamKind::Path, None);
        b = b.static_param();
    }
    b
}

fn percent(b: DefBuilder, id: u32) -> DefBuilder {
    let (valid, slider) = ([0.0, 100.0], [0.0, 100.0]);
    b.slider(id, "Percent", "百分比", 0.0, valid, slider, 1, "percent")
}

pub(super) fn smear() -> Builtin {
    let b = DefBuilder::new("ADBE SCHMEAR", "Smear", "Distort");
    let mut b = masks(
        b,
        &[
            (1, "Source Mask", "源蒙版"),
            (2, "Boundary Mask", "边界蒙版"),
        ],
    );
    let place = Some(Value::Vec2([0.55, 0.5]));
    b.push(3, "Mask Offset", "蒙版位移", ParamKind::Point, place);
    b.relative_last();
    b.push(
        4,
        "Mask Rotation",
        "蒙版旋转",
        ParamKind::Angle,
        Some(Value::Float(0.0)),
    );
    let b = b.slider(
        5,
        "Mask Scale",
        "蒙版缩放",
        1.0,
        [0.100006, 2.0],
        [0.1, 2.0],
        3,
        "none",
    );
    let b = percent(b, 6)
        .popup(7, "Elasticity", "弹性", 1, ELASTICITY)
        .popup(8, "Interpolation Method", "计算密度", 2, METHOD);
    entry(b, "smear", "漩涡条纹", [7, 8])
}

pub(super) fn reshape() -> Builtin {
    let b = DefBuilder::new("ADBE RESHAPE", "Reshape", "Distort");
    let b = masks(
        b,
        &[
            (1, "Source Mask", "源蒙版"),
            (2, "Destination Mask", "目标蒙版"),
            (3, "Boundary Mask", "边界蒙版"),
        ],
    );
    let mut b = percent(b, 4).popup(5, "Elasticity", "弹性", 1, ELASTICITY);
    b.push(
        6,
        "Correspondence Points",
        "对应点",
        ParamKind::ArbitraryData,
        None,
    );
    let b = b.popup(9, "Interpolation Method", "计算密度", 1, METHOD);
    entry(b, "reshape", "改变形状", [5, 9])
}

fn entry(b: DefBuilder, id: &'static str, zh: &'static str, menus: [u32; 2]) -> Builtin {
    let (def, labels) = b.build();
    let mut item = rust_builtin(
        (Arc::new(Elastic::new(def, id == "smear")), labels),
        id,
        zh,
        &["变形"],
    );
    let texts = |all: &[&str]| all.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    item.info.param_options_zh = vec![
        (menus[0], texts(ELASTICITY_ZH)),
        (menus[1], texts(METHOD_ZH)),
    ];
    item
}

/// Where the nodes of the lattice go, at 100 per cent.
struct Field {
    cells: u32,
    moves: Vec<[f32; 2]>,
}

struct Elastic {
    def: EffectDef,
    smear: bool,
    /// The last ones, by what they were made from.
    kept: Mutex<Vec<(u64, Arc<Field>)>>,
}

/// How far of the way, and how loose.
struct Controls {
    percent: f64,
    elasticity: i64,
}

impl Elastic {
    fn new(def: EffectDef, smear: bool) -> Self {
        Self {
            def,
            smear,
            kept: Mutex::default(),
        }
    }

    fn controls(&self, p: &EffectParams<'_>) -> Controls {
        let v = Params::new(&self.def, p);
        let [percent, elasticity] = if self.smear { [6, 7] } else { [4, 5] };
        Controls {
            percent: v.f(percent) / 100.0,
            elasticity: v.popup(elasticity),
        }
    }

    /// `None` where it moves nothing.
    fn field(&self, p: &EffectParams<'_>) -> Option<Arc<Field>> {
        let controls = self.controls(p);
        if controls.percent == 0.0 || p.layer_bounds.is_empty() {
            return None;
        }
        let mask = |id| match p.value(id)? {
            Value::PrimRef(path) => p.mask_paths.iter().find(|m| m.path == *path),
            _ => None,
        };
        let v = Params::new(&self.def, p);
        let size = p.layer_bounds.size().map(f64::from);
        let source = mask(1)?;
        let (to, boundary, numbers) = if self.smear {
            let place = self.def.param(3)?;
            let origin = [p.layer_bounds.x0, p.layer_bounds.y0].map(|v| f64::from(v) * p.scale);
            let place = v.render_point(place, origin, size.map(|s| s * p.scale))?;
            let [x, y] = place.map(|v| v / p.scale);
            // (After Effects does nothing without a boundary.)
            (None, Some(mask(2)?), [x, y, v.f(4), v.f(5)])
        } else {
            (Some(mask(2)?), mask(3), [0.0; 4])
        };
        let cells = match controls.elasticity {
            ..=3 => 32,
            4..=6 => 64,
            _ => 128,
        };
        let key = key(
            &[Some(source), to, boundary],
            &numbers,
            p.layer_bounds,
            cells,
        );
        if let Some((_, field)) = self.kept.lock().unwrap().iter().find(|(k, _)| *k == key) {
            return Some(field.clone());
        }
        let outline = |mask: &RenderMask| Outline::new(&mask.shape, p.layer_bounds);
        let source = outline(source)?;
        let held = match to {
            Some(to) => Held::Outline {
                from: source,
                to: outline(to)?,
            },
            None => Held::Inside {
                source,
                offset: DVec2::new(
                    numbers[0] - f64::from(p.layer_bounds.x0),
                    numbers[1] - f64::from(p.layer_bounds.y0),
                ),
                rotation: numbers[2],
                scale: numbers[3],
            },
        };
        let boundary = boundary.and_then(outline);
        if self.smear && boundary.is_none() {
            return None;
        }
        let field = Arc::new(Field {
            cells,
            moves: solve::moves(size.into(), cells as usize, &held, boundary.as_ref()),
        });
        let mut kept = self.kept.lock().unwrap();
        if kept.len() >= KEPT {
            kept.remove(0);
        }
        kept.push((key, field.clone()));
        Some(field)
    }
}

/// Stands for all a [`Field`] depends on.
fn key(masks: &[Option<&RenderMask>; 3], numbers: &[f64; 4], layer: IRect, cells: u32) -> u64 {
    let mut h = rustc_hash::FxHasher::default();
    for mask in masks {
        let Some(mask) = mask else {
            0_u8.hash(&mut h);
            continue;
        };
        let shape = &mask.shape;
        for list in [&shape.vertices, &shape.in_tangents, &shape.out_tangents] {
            list.len().hash(&mut h);
            for p in list {
                p.map(f64::to_bits).hash(&mut h);
            }
        }
    }
    numbers.map(f64::to_bits).hash(&mut h);
    (layer.x0, layer.y0, layer.x1, layer.y1, cells).hash(&mut h);
    h.finish()
}

impl Effect for Elastic {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn path_dependencies(&self, _: &EffectParams<'_>) -> Option<MaskSelect> {
        Some(MaskSelect::All)
    }

    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        roi.union(&image_grid::layer_rect(p))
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

impl TargetEffect for Elastic {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let Some(field) = self.field(p).filter(|_| !roi.is_empty()) else {
            return Ok(input.clone());
        };
        let rt = gpu::runtime(target.gpu());
        let pipeline = pipeline(&rt, target.format())?;
        let grid = image_grid::grid_scale(p, input);
        let layer = [
            p.layer_bounds.x0,
            p.layer_bounds.y0,
            p.layer_bounds.x1,
            p.layer_bounds.y1,
        ]
        .map(|v| (f64::from(v) * p.scale) as f32);
        // Pieces of about four pixels: the lattice's cells are smooth.
        let across = layer[2] - layer[0];
        let mesh = (across.max(layer[3] - layer[1]) / 4.0) as u32;
        let mesh = mesh.next_power_of_two().clamp(field.cells, MESH);
        let out = target.allocate(image_grid::pixel_rect(roi, grid), grid)?;
        let mut u = UniformWriter::with_size(UNIFORM as usize);
        image_grid::image_coords(&mut u, 0, input, grid);
        let [x0, y0, x1, y1] = image_grid::rect4(roi).map(|v| v as f32);
        u.f32s(32, &[x0, y0, x1 - x0, y1 - y0])
            .f32s(48, &[layer[0], layer[1], across, layer[3] - layer[1]])
            .f32(64, (p.scale * self.controls(p).percent) as f32)
            .u32(68, field.cells)
            .u32(72, mesh)
            .u32(76, p.store() as u32);
        let side = field.cells + 1;
        let moves: Vec<u8> = (field.moves.iter().flatten())
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let nodes = rt.device.create_texture_with_data(
            &rt.queue,
            &wgpu::TextureDescriptor {
                label: Some(LABEL),
                size: wgpu::Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rg32Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &moves,
        );
        let nodes = nodes.create_view(&Default::default());
        let view = wgpu::BindingResource::TextureView;
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let group = rt.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(LABEL),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                entry(0, rt.uniform_binding(UNIFORM)),
                entry(1, view(&input.view)),
                entry(2, view(&nodes)),
            ],
        });
        let offset = rt.uniform(&u.bytes);
        let mut pass = (target.encoder()).begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(LABEL),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &out.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let [width, height] = roi.size().map(|v| v as f32);
        pass.set_viewport(0., 0., width, height, 0., 1.);
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[offset]);
        pass.draw(0..2 * (mesh + 1), 0..mesh + 1);
        Ok(out)
    }
}

/// The one pipeline, by the format it draws into.
fn pipeline(
    rt: &gpu::Runtime,
    format: wgpu::TextureFormat,
) -> Result<wgpu::RenderPipeline, RenderError> {
    let mut made = rt.elastic.lock();
    if let Some((_, pipeline)) = made.iter().find(|(f, _)| *f == format) {
        return Ok(pipeline.clone());
    }
    let device = &rt.device;
    let invalid = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let failed = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let wgsl = [
        image_grid::CHANNEL_MATH,
        crate::common::STORED,
        bae_gpu::wgsl!("../../shaders/image_grid.wgsl"),
        bae_gpu::wgsl!("elastic/draw.wgsl"),
    ]
    .concat();
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(LABEL),
        source: wgpu::ShaderSource::Wgsl(wgsl.into()),
    });
    let texture = |binding, visibility| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    };
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(LABEL),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: std::num::NonZeroU64::new(UNIFORM),
                },
                count: None,
            },
            texture(1, wgpu::ShaderStages::FRAGMENT),
            texture(2, wgpu::ShaderStages::VERTEX),
        ],
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(LABEL),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let new = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(LABEL),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fragment"),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    let failed = pollster::block_on(failed.pop());
    if let Some(err) = pollster::block_on(invalid.pop()).or(failed) {
        return Err(RenderError::Other(format!("{LABEL}: {err}")));
    }
    made.push((format, new.clone()));
    Ok(new)
}
