//! Card Dance: the picture in cards, each moved, turned and sized by what two maps have at
//! its middle, seen in space.
use super::Scene;
use super::solid::{COLOR, DEPTH};
use crate::EffectTarget;
use crate::effects::apc_space;
use crate::gpu::{self, Binding, Kernel, KernelKey, KernelSource, Resource, UniformWriter};
use bae_gpu::wgpu;
use bae_render::{GpuImage, IRect, RenderError, Store};
use glam::DVec2;
use std::sync::{Arc, Mutex, OnceLock};

const LABEL: &str = "bae.effects.cards";
/// `Dance` in `cards.wgsl`.
const BYTES: usize = 352;
const PLACES: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
const NUMBER: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
/// Texels of a card.
const TEXELS: u32 = 6;

/// What draws the cards' numbers, and the depth of the last picture's size.
#[derive(Default)]
pub(super) struct Cards {
    made: OnceLock<Result<Drawn, String>>,
    depth: Mutex<Option<wgpu::Texture>>,
}

struct Drawn {
    layout: wgpu::BindGroupLayout,
    /// The nearest card, and the one behind it.
    pipelines: [wgpu::RenderPipeline; 2],
}

fn kernel(rt: &gpu::Runtime, entry: &'static str) -> Result<Arc<Kernel>, RenderError> {
    let key = KernelKey {
        owner: Arc::from("bae.effects/cards"),
        entry: Arc::from(entry),
        variant: 0,
    };
    rt.kernel(&key, || {
        let texture = |binding| (binding, Binding::Texture);
        let mut bindings = vec![(0, Binding::Uniform(BYTES as u32))];
        match entry {
            "place" => {
                bindings.extend([3, 4].map(texture));
                bindings.push((5, Binding::Storage(PLACES)));
            }
            _ => {
                bindings.extend([1, 2, 6, 7, 8].map(texture));
                bindings.push((9, Binding::Storage(COLOR)));
            }
        }
        Ok(KernelSource {
            label: LABEL,
            wgsl: bae_gpu::wgsl!("cards.wgsl").into(),
            entry,
            bindings,
            workgroup: [8, 8, 1],
        })
    })
}

pub(super) fn prewarm(rt: &gpu::Runtime, cards: &Cards) -> Result<(), RenderError> {
    kernel(rt, "place")?;
    kernel(rt, "paint")?;
    cards.drawn(&rt.device).map(|_| ())
}

impl Cards {
    fn drawn(&self, device: &wgpu::Device) -> Result<&Drawn, RenderError> {
        let made = self.made.get_or_init(|| pipelines(device));
        (made.as_ref()).map_err(|e| RenderError::Other(e.clone()))
    }

    /// `kept`: the last one is used again. (Not between two submissions: another frame
    /// may be drawn there.)
    fn depth(&self, device: &wgpu::Device, like: &wgpu::Texture, kept: bool) -> wgpu::TextureView {
        let new = || super::solid::new_depth(device, like);
        if !kept {
            return new().create_view(&Default::default());
        }
        let mut last = self.depth.lock().unwrap();
        if last.as_ref().is_none_or(|t| t.size() != like.size()) {
            *last = Some(new());
        }
        last.as_ref().unwrap().create_view(&Default::default())
    }
}

/// `maps`: the two gradients and the picture of the back.
pub(super) fn render(
    target: &mut dyn EffectTarget,
    scene: &Scene<'_>,
    input: &GpuImage,
    maps: &[Option<GpuImage>],
    roi: IRect,
    cards: &Cards,
) -> Result<GpuImage, RenderError> {
    let rt = gpu::runtime(target.gpu());
    let p = scene.p;
    let scale = p.p.scale;
    let size = DVec2::from_array(scene.size.map(f64::from));
    let [columns, rows] = scene.cards();
    let map = |i: usize| maps.get(i).and_then(Option::as_ref);
    let point = |id| scene.point(id);
    let mut u = UniformWriter::with_size(BYTES);
    let corner = |at: i32, i: usize| f64::from(at) / scale - f64::from(scene.origin[i]);
    let in_texture = |i: usize, at: i32| f64::from(scene.origin[i]) * scale - f64::from(at);
    let numbers = [
        corner(roi.x0, 0) - size.x * 0.5,
        corner(roi.y0, 1) - size.y * 0.5,
        f64::from(roi.width()) / scale,
        f64::from(roi.height()) / scale,
        in_texture(0, input.rect.x0),
        in_texture(1, input.rect.y0),
        input.rect.width().into(),
        input.rect.height().into(),
    ];
    u.f32s(0, &numbers.map(|v| v as f32));
    // (All zeros: nothing is seen.)
    if let Some(lens) = apc_space::lens(p, 66, size, 1., point) {
        for (i, row) in lens.space(size).into_iter().enumerate() {
            u.f32s(32 + 16 * i, &row.as_vec4().to_array());
        }
        let eye = lens.eye - (size * 0.5).extend(0.);
        u.f32s(80, &eye.as_vec3().to_array());
    }
    let light = apc_space::light(p, 94, size, 1., point);
    u.f32(92, f32::from(map(2).is_some()))
        .f32s(96, &light.at.as_vec3().to_array())
        .f32(108, f32::from(light.distant))
        .f32s(112, &light.color)
        .f32(124, light.ambient as f32)
        .f32s(
            128,
            &[light.diffuse, light.specular, light.sharpness, scale].map(|v| v as f32),
        )
        .f32s(144, &scene.size)
        .u32(152, columns)
        .u32(156, rows)
        .u32(160, p.popup(14) as u32)
        .u32(164, p.popup(16) as u32);
    let area = |rect: IRect| [rect.width() as f32, rect.height() as f32];
    let whole = p.p.store() == Store::Whole8;
    for i in 0..2 {
        if let Some(map) = map(i) {
            u.f32s(304 + 16 * i, &area(map.rect))
                .f32(312 + 16 * i, (1. / map.pixel_scale) as f32)
                .f32(316 + 16 * i, if whole { 255. } else { 0. });
        }
    }
    u.f32s(336, &area(map(2).unwrap_or(input).rect))
        .f32s(344, &area(roi));
    for (i, first) in [18, 24, 30, 36, 42, 48, 54, 60].into_iter().enumerate() {
        let part = [
            p.popup(first) as f32,
            p.f(first + 2) as f32,
            p.f(first + 4) as f32,
        ];
        u.f32s(176 + 16 * i, &part);
    }

    let grid = IRect::new(0, 0, (columns * TEXELS) as i32, rows as i32);
    let places = target.allocate_format(grid, input.pixel_scale, PLACES)?;
    let kernels = [kernel(&rt, "place")?, kernel(&rt, "paint")?];
    let group = rt.bind_group(
        &kernels[0],
        &[
            Resource::Uniform,
            Resource::View(&map(0).unwrap_or(input).view),
            Resource::View(&map(1).unwrap_or(input).view),
            Resource::View(&places.view),
        ],
    );
    let offset = rt.uniform(&u.bytes);
    let mut pass = target.encoder().begin_compute_pass(&Default::default());
    gpu::dispatch(&mut pass, &kernels[0], &group, &[offset], [columns, rows]);
    drop(pass);

    let back = map(2).unwrap_or(input);
    let first = target.allocate_drawn(roi, input.pixel_scale, NUMBER)?;
    let second = target.allocate_drawn(roi, input.pixel_scale, NUMBER)?;
    let drawn = cards.drawn(&rt.device)?;
    // As the sprites: no submission takes a slow GPU so long that Windows resets it.
    let count = columns * rows;
    let largest = [60, 54].map(|id| (p.f(id + 2).abs() + p.f(id + 4).abs()).max(1.));
    let pixels = size.x * size.y * scale * scale / f64::from(count) * largest[0] * largest[1];
    let most = f64::from(roi.width()) * f64::from(roi.height());
    let at_once = (1. / (1. / 1_048_576. + pixels.min(most) / 600e6)).ceil() as u32;
    let pace = bae_gpu::Pace::default();
    let mut submitted = false;
    for (which, out) in [&first, &second].into_iter().enumerate() {
        let depth = cards.depth(&rt.device, &out.texture, at_once >= count);
        let views = [&input.view, &back.view, &places.view, &first.view];
        // (The first pass writes that one and reads another in its place.)
        let views = match which {
            0 => [views[0], views[1], views[2], &places.view],
            _ => views,
        };
        let group = rt.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(LABEL),
            layout: &drawn.layout,
            entries: &std::array::from_fn::<_, 5, _>(|i| wgpu::BindGroupEntry {
                binding: [0, 1, 2, 6, 7][i],
                resource: match i {
                    0 => rt.uniform_binding(BYTES as u64),
                    _ => wgpu::BindingResource::TextureView(views[i - 1]),
                },
            }),
        });
        for from in (0..count).step_by(at_once as usize) {
            if at_once < count && submitted {
                target.flush_part(&pace)?;
            }
            submitted = true;
            // Again in every submission: other frames use the uniforms' ring, too.
            let offset = rt.uniform(&u.bytes);
            let begins = from == 0;
            let mut pass = target
                .encoder()
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(LABEL),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &out.view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: match begins {
                                true => wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                false => wgpu::LoadOp::Load,
                            },
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &depth,
                        depth_ops: Some(wgpu::Operations {
                            load: match begins {
                                true => wgpu::LoadOp::Clear(0.),
                                false => wgpu::LoadOp::Load,
                            },
                            store: match from + at_once.min(count) >= count {
                                true => wgpu::StoreOp::Discard,
                                false => wgpu::StoreOp::Store,
                            },
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
            // (The texture may be larger than the picture.)
            let [width, height] = area(roi);
            pass.set_viewport(0., 0., width, height, 0., 1.);
            pass.set_pipeline(&drawn.pipelines[which]);
            pass.set_bind_group(0, &group, &[offset]);
            pass.draw(0..4, from..from.saturating_add(at_once).min(count));
        }
    }

    let out = target.allocate_format(roi, input.pixel_scale, COLOR)?;
    let group = rt.bind_group(
        &kernels[1],
        &[
            Resource::Uniform,
            Resource::View(&input.view),
            Resource::View(&back.view),
            Resource::View(&places.view),
            Resource::View(&first.view),
            Resource::View(&second.view),
            Resource::View(&out.view),
        ],
    );
    let offset = rt.uniform(&u.bytes);
    let mut pass = target.encoder().begin_compute_pass(&Default::default());
    let size = [roi.width() as u32, roi.height() as u32];
    gpu::dispatch(&mut pass, &kernels[1], &group, &[offset], size);
    drop(pass);
    Ok(out)
}

fn pipelines(device: &wgpu::Device) -> Result<Drawn, String> {
    let invalid = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let failed = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(LABEL),
        source: wgpu::ShaderSource::Wgsl(bae_gpu::wgsl!("cards.wgsl").into()),
    });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(LABEL),
        entries: &[0, 1, 2, 6, 7].map(|binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: match binding {
                0 => wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: std::num::NonZeroU64::new(BYTES as u64),
                },
                _ => wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            },
            count: None,
        }),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(LABEL),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipelines = ["nearest", "next"].map(|entry| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(LABEL),
            layout: Some(&pipeline_layout),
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
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: &[Some(NUMBER.into())],
            }),
            multiview_mask: None,
            cache: None,
        })
    });
    let failed = pollster::block_on(failed.pop());
    match pollster::block_on(invalid.pop()).or(failed) {
        Some(e) => Err(format!("{LABEL}: {e}")),
        None => Ok(Drawn { layout, pipelines }),
    }
}
