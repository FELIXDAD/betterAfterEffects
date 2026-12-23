//! Colour conversions of whole images: footage into the buffers' colour
//! space (AE Interpret Footage ▸ Color with the project's working space,
//! decoded to linear light with Linearize Working Space) before a frame is
//! drawn, blended or mixed, and exported frames into the output's space. A
//! `bae-color` transform applied in one full-image pass, which also clips
//! footage to 0–1 in a project of 8 or 16 bits per channel.
//!
//! Pipelines depend on the transform's structure, the target format, whether
//! colour is premultiplied and whether it is clipped. The warm-up compiles the
//! usual ones; one the UI thread meets first is compiled in the background and
//! the frame is drawn without the footage until it is ready.

use std::sync::Arc;

use bae_color::{ColorTransform, GpuSnippet};
use bae_gpu::wgpu;
use bae_gpu::wgpu::util::DeviceExt;
use parking_lot::Mutex;
use rustc_hash::FxHashMap;

use crate::source::{GpuImage, ImageAlpha};

const PREFIX: &str = "ic";

/// Transform structure, target format, premultiplied colour, clipped to 0–1.
type Key = (u64, wgpu::TextureFormat, bool, bool);

struct Compiled {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

/// A transform ready to apply: its snippet, uniform and LUTs.
pub(crate) struct Prepared {
    snippet: GpuSnippet,
    uniform: wgpu::Buffer,
    luts: Vec<wgpu::TextureView>,
    clips: bool,
}

impl Prepared {
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue, t: &ColorTransform) -> Self {
        let snippet = t.to_wgsl(PREFIX);
        Prepared {
            uniform: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("bae-render.input-color"),
                contents: &snippet.params_bytes(),
                usage: wgpu::BufferUsages::UNIFORM,
            }),
            luts: crate::display_color::lut_views(device, queue, &snippet),
            snippet,
            clips: false,
        }
    }

    /// Clips the converted straight colour, and the alpha, to 0–1.
    #[cfg(any(feature = "media", test))]
    pub(crate) fn clipped(mut self, clips: bool) -> Self {
        self.clips = clips;
        self
    }
}

/// The input colour pipelines of a device (`None`: being compiled).
#[derive(Default)]
pub(crate) struct ColorPasses {
    compiled: Mutex<FxHashMap<Key, Option<Arc<Compiled>>>>,
}

fn source(snippet: &GpuSnippet, (_, format, premul, clips): Key) -> String {
    let mut s = String::from(
        "@group(0) @binding(0) var t_in: texture_2d<f32>;\n\
         @vertex\n\
         fn vs_full(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {\n\
         \x20   let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));\n\
         \x20   return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);\n\
         }\n",
    );
    s.push_str(&snippet.wgsl);
    s.push_str(&format!(
        "\n@group(0) @binding(1) var<uniform> ic_params: {};\n",
        snippet.params_type()
    ));
    let (luts, names) = crate::display_color::lut_declarations(snippet, 0, 2);
    s.push_str(&luts);
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let apply = if premul {
        snippet.call("c", "ic_params", &names, true)
    } else {
        format!(
            "vec4<f32>({}, c.a)",
            snippet.call("c.rgb", "ic_params", &names, false)
        )
    };
    // The brightest pixels of an EXR are the largest half floats: a matrix that
    // makes them brighter would make them infinite.
    let end = if clips && premul {
        // Straight colour within 0–1: at most the alpha it is multiplied with.
        "vec4<f32>(clamp(o.rgb, vec3<f32>(0.0), vec3<f32>(max(o.a, 0.0))) / max(o.a, 1.0), \
         clamp(o.a, 0.0, 1.0))"
    } else if clips {
        "clamp(o, vec4<f32>(0.0), vec4<f32>(1.0))"
    } else if format == wgpu::TextureFormat::Rgba16Float {
        "clamp(o, vec4<f32>(-65504.0), vec4<f32>(65504.0))"
    } else {
        "o"
    };
    s.push_str(&format!(
        "@fragment\nfn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {{\n\
         \x20   let c = textureLoad(t_in, vec2<i32>(floor(pos.xy)), 0);\n\
         \x20   let o = {apply};\n\
         \x20   return {end};\n}}\n"
    ));
    s
}

fn compile(device: &wgpu::Device, snippet: &GpuSnippet, key: Key) -> Compiled {
    let format = key.1;
    let mut entries = vec![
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
    ];
    entries.extend(crate::display_color::lut_layout_entries(snippet, 2));
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("bae-render.input-color"),
        entries: &entries,
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("bae-render.input-color"),
        source: wgpu::ShaderSource::Wgsl(source(snippet, key).into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("bae-render.input-color"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bae-render.input-color"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_full"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    });
    Compiled { layout, pipeline }
}

impl ColorPasses {
    /// Compiles the pipelines of `transform` for `formats` unless they exist
    /// (the warm-up).
    pub(crate) fn warm(
        &self,
        device: &wgpu::Device,
        transform: &ColorTransform,
        formats: &[wgpu::TextureFormat],
    ) {
        let snippet = transform.to_wgsl(PREFIX);
        for &format in formats {
            // Projects of 32 bits per channel are not clipped.
            let clips = format != wgpu::TextureFormat::Rgba32Float;
            if transform.is_identity() && !clips {
                continue;
            }
            for premul in [true, false] {
                let key = (snippet.key, format, premul, clips);
                if matches!(self.compiled.lock().get(&key), Some(Some(_))) {
                    continue;
                }
                let compiled = Arc::new(compile(device, &snippet, key));
                self.compiled.lock().insert(key, Some(compiled));
            }
        }
    }

    fn compiled_now(&self, device: &wgpu::Device, snippet: &GpuSnippet, key: Key) -> Arc<Compiled> {
        if let Some(Some(c)) = self.compiled.lock().get(&key) {
            return c.clone();
        }
        let compiled = Arc::new(compile(device, snippet, key));
        self.compiled.lock().insert(key, Some(compiled.clone()));
        compiled
    }

    /// The pipeline for `key`; on the UI thread one not compiled yet is
    /// compiled in the background ([`crate::error::RenderError::WarmingUp`]
    /// meanwhile).
    // Only footage decoding (`media`) converts within a frame; without it a
    // dependent built with `default-features = false` warned it unused.
    #[cfg(any(feature = "media", test))]
    fn pipeline(
        self: &Arc<Self>,
        device: &wgpu::Device,
        snippet: &GpuSnippet,
        key: Key,
    ) -> Result<Arc<Compiled>, crate::error::RenderError> {
        if !crate::is_interactive_thread() {
            return Ok(self.compiled_now(device, snippet, key));
        }
        let mut all = self.compiled.lock();
        match all.get(&key) {
            Some(Some(c)) => return Ok(c.clone()),
            Some(None) => return Err(crate::warming_up("a colour conversion pipeline")),
            None => {}
        }
        all.insert(key, None);
        let (me, device, snippet) = (self.clone(), device.clone(), snippet.clone());
        let spawned = std::thread::Builder::new()
            .name("bae-input-color".into())
            .spawn(move || {
                let compiled = Arc::new(compile(&device, &snippet, key));
                me.compiled.lock().insert(key, Some(compiled));
                bae_gpu::warm_up::request_redraw();
            });
        if spawned.is_err() {
            all.remove(&key);
        }
        Err(crate::warming_up("a colour conversion pipeline"))
    }

    /// `image` through `prepared`'s transform, in the working format.
    #[cfg(any(feature = "media", test))]
    pub(crate) fn convert(
        self: &Arc<Self>,
        ctx: &mut crate::source::EncodeContext<'_>,
        image: &GpuImage,
        prepared: &Prepared,
    ) -> Result<GpuImage, crate::error::RenderError> {
        let premul = image.alpha != ImageAlpha::Straight;
        let key = (prepared.snippet.key, ctx.format, premul, prepared.clips);
        let compiled = self.pipeline(ctx.gpu.device(), &prepared.snippet, key)?;
        let mut out = ctx.allocate_drawn(image.rect, image.pixel_scale, ctx.format)?;
        out.alpha = image.alpha;
        out.channels = image.channels.clone();
        draw(
            ctx.gpu.device(),
            ctx.encoder(),
            &compiled,
            prepared,
            &image.view,
            &out,
        );
        Ok(out)
    }

    /// `image` through `prepared`'s transform into `out` (its texels and
    /// format), compiling the pipeline now if needed (exports).
    pub(crate) fn convert_into(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        image: &GpuImage,
        out: &GpuImage,
        prepared: &Prepared,
    ) {
        let premul = image.alpha != ImageAlpha::Straight;
        let format = out.texture.format();
        let key = (prepared.snippet.key, format, premul, prepared.clips);
        let compiled = self.compiled_now(device, &prepared.snippet, key);
        draw(device, encoder, &compiled, prepared, &image.view, out);
    }
}

fn draw(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    compiled: &Compiled,
    prepared: &Prepared,
    input: &wgpu::TextureView,
    out: &GpuImage,
) {
    let mut entries = vec![
        wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(input),
        },
        wgpu::BindGroupEntry {
            binding: 1,
            resource: prepared.uniform.as_entire_binding(),
        },
    ];
    for (i, view) in prepared.luts.iter().enumerate() {
        entries.push(wgpu::BindGroupEntry {
            binding: 2 + i as u32,
            resource: wgpu::BindingResource::TextureView(view),
        });
    }
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("bae-render.input-color"),
        layout: &compiled.layout,
        entries: &entries,
    });
    let [w, h] = out.texel_size();
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("bae-render.input-color"),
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
    pass.set_viewport(0.0, 0.0, w as f32, h as f32, 0.0, 1.0);
    pass.set_scissor_rect(0, 0, w, h);
    pass.set_pipeline(&compiled.pipeline);
    pass.set_bind_group(0, &group, &[]);
    pass.draw(0..3, 0..1);
}

/// The input transforms the warm-up compiles: EXR and float TIFF into a
/// project without a working space and into sRGB, the ones that are only
/// clipped, sRGB and Rec. 709 (BT.1886) footage into linearized sRGB and
/// Rec. 709 working spaces.
pub(crate) fn common_transforms() -> Vec<ColorTransform> {
    use bae_color::interpret::{self, Samples};
    use bae_color::{Interpretation, SourceTags, WorkingSpace, builtin};
    let input = |tags: &SourceTags, working: &WorkingSpace, samples| {
        let auto = Interpretation::auto();
        interpret::input_transform(tags, &auto, working, samples, bae_color::ae_working_space).ok()
    };
    let floats = [
        WorkingSpace::unmanaged(),
        WorkingSpace::managed(builtin::SRGB),
    ];
    // An image without colour tags is sRGB.
    let floats = floats.map(|working| input(&SourceTags::srgb(), &working, Samples::Linear));
    let tags = [
        SourceTags::srgb(),
        SourceTags {
            primaries: Some(bae_color::Chromaticities::REC709),
            transfer: Some(bae_color::TransferFunction::Gamma(2.4)),
        },
    ];
    let managed = [builtin::SRGB, builtin::REC709]
        .into_iter()
        .flat_map(|space| {
            let working = WorkingSpace::managed(space).linearized(true);
            tags.each_ref().map(|t| input(t, &working, Samples::Whole))
        });
    floats
        .into_iter()
        .chain(managed)
        .flatten()
        .filter(|t| !t.is_identity())
        .chain([ColorTransform::identity()])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{IRect, testing};
    use bae_color::{Affine, ColorOp};

    #[test]
    fn the_brightest_pixels_of_a_file_stay_finite() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let brighter = ColorTransform::from_ops([ColorOp::Matrix(Affine {
            m: [[1.5, 0.0, 0.0], [0.0, 1.5, 0.0], [0.0, 0.0, 1.5]],
            offset: [0.0; 3],
        })]);
        let pixels = [[65504.0, -65504.0, 1.0, 1.0], [0.5; 4]];
        let image = testing::upload(&gpu, IRect::from_size(2, 1), 1.0, &pixels).unwrap();
        let prepared = Prepared::new(gpu.device(), gpu.queue(), &brighter);
        let passes = Arc::new(ColorPasses::default());
        let out = testing::with_encode_context(&gpu, |ctx| passes.convert(ctx, &image, &prepared));
        assert_eq!(
            testing::read_pixels(&gpu, &out.unwrap()).unwrap(),
            [[65504.0, -65504.0, 1.5, 1.0], [0.75, 0.75, 0.75, 0.5]]
        );
    }

    /// The UI thread draws a frame without the footage whose conversion is not
    /// compiled yet: none of the usual ones for an EXR file may be.
    #[test]
    fn an_exr_is_in_the_first_frame_of_a_project() {
        use bae_color::interpret::{Samples, input_transform};
        use bae_color::{Interpretation, LinearLight, SourceTags, WorkingSpace, builtin};
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let (device, queue) = (gpu.device(), gpu.queue());
        let passes = Arc::new(ColorPasses::default());
        for t in common_transforms() {
            passes.warm(device, &t, &[wgpu::TextureFormat::Rgba16Float]);
        }
        let srgb = WorkingSpace::managed(builtin::SRGB);
        let image = testing::upload(&gpu, IRect::from_size(1, 1), 1.0, &[[4.0; 4]]).unwrap();
        for working in [
            WorkingSpace::unmanaged(),
            srgb.clone(),
            srgb.linearized(true),
        ] {
            for light in [LinearLight::On32Bpc, LinearLight::Off] {
                let how = Interpretation::auto().with_linear_light(light);
                let (tags, of) = (SourceTags::srgb(), bae_color::ae_working_space);
                let t = input_transform(&tags, &how, &working, Samples::Linear, of).unwrap();
                let prepared = Prepared::new(device, queue, &t).clipped(true);
                let out = testing::with_encode_context(&gpu, |ctx| {
                    crate::set_interactive_thread(true);
                    let out = passes.convert(ctx, &image, &prepared);
                    crate::set_interactive_thread(false);
                    out
                });
                let out = out.unwrap_or_else(|e| panic!("{working:?}, {light:?}: {e}"));
                // 1 but for the curve's rounding.
                let px = testing::read_pixels(&gpu, &out).unwrap()[0];
                assert!(px.iter().all(|v| (0.99..=1.0).contains(v)), "{px:?}");
            }
        }
    }
}
