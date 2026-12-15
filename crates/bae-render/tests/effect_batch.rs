//! Effects that render many instances at once (`Effect::render_batch`) into
//! parts of one texture (`EncodeContext::allocate_many`): composites draw the
//! parts where they are, every other reader gets an image of its own.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bae_gpu::{GpuContext, wgpu};
use bae_model::{EffectDef, PrimPath, Value};
use bae_render::{
    BatchJob, Effect, EffectParams, EncodeContext, GpuImage, IRect, LayerContent, OutputAlpha,
    RenderComp, RenderEffect, RenderError, RenderLayer, RenderRequest, Renderer,
};
use glam::{DAffine2, DVec2};

fn gpu() -> Option<Arc<GpuContext>> {
    bae_gpu::testing::shared_context()
}

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

fn def(match_name: &str) -> EffectDef {
    EffectDef {
        match_name: match_name.into(),
        name: match_name.into(),
        category: String::new(),
        plugin: None,
        params: Vec::new(),
        thread_safe: true,
        gpu: true,
    }
}

/// Fills its output with opaque gray (param 1); batches, counting batches and
/// the parts it handed out.
struct Gray {
    def: EffectDef,
    batches: AtomicUsize,
    parts: AtomicUsize,
}

/// Writes opaque `gray` over all of `image` with an ordered copy.
fn fill(ctx: &mut EncodeContext<'_>, image: &GpuImage, gray: f32) {
    let [w, h] = image.texel_size();
    let texel: Vec<u8> = match image.texture.format() {
        wgpu::TextureFormat::Rgba32Float => [gray, gray, gray, 1.0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect(),
        // Rgba16Float: the grays used here are exact halves.
        _ => {
            let half = |v: f32| -> u16 {
                match v {
                    1.0 => 0x3c00,
                    0.5 => 0x3800,
                    0.25 => 0x3400,
                    _ => 0,
                }
            };
            [half(gray), half(gray), half(gray), half(1.0)]
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect()
        }
    };
    let row = (w as usize * texel.len()).div_ceil(256) * 256;
    let mut data = vec![0u8; row * h as usize];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let at = y * row + x * texel.len();
            data[at..at + texel.len()].copy_from_slice(&texel);
        }
    }
    let buffer = ctx.gpu.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("test.gray"),
        size: data.len() as u64,
        usage: wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: true,
    });
    buffer
        .slice(..)
        .get_mapped_range_mut()
        .unwrap()
        .copy_from_slice(&data);
    buffer.unmap();
    ctx.encoder.copy_buffer_to_texture(
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row as u32),
                rows_per_image: None,
            },
        },
        wgpu::TexelCopyTextureInfo {
            texture: &image.texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: image.origin[0],
                y: image.origin[1],
                z: 0,
            },
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
}

impl Effect for Gray {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn batches(&self) -> bool {
        true
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        _output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let out = ctx.allocate(input.rect, input.pixel_scale)?;
        fill(ctx, &out, params.float(1).unwrap_or(0.0) as f32);
        Ok(out)
    }

    fn render_batch(
        &self,
        ctx: &mut EncodeContext<'_>,
        jobs: &[BatchJob<'_>],
    ) -> Result<Vec<GpuImage>, RenderError> {
        self.batches.fetch_add(1, Ordering::Relaxed);
        let regions: Vec<_> = jobs
            .iter()
            .map(|j| (j.input.rect, j.input.pixel_scale))
            .collect();
        let outs = ctx.allocate_many(&regions)?;
        for (job, out) in jobs.iter().zip(&outs) {
            fill(ctx, out, job.params.float(1).unwrap_or(0.0) as f32);
            if out.origin != [0, 0] {
                self.parts.fetch_add(1, Ordering::Relaxed);
            }
        }
        Ok(outs)
    }
}

/// Hands its input on unchanged (a reader that is not a composite).
struct Pass(EffectDef);

impl Effect for Pass {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn render(
        &self,
        _ctx: &mut EncodeContext<'_>,
        _params: &EffectParams<'_>,
        input: &GpuImage,
        _output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        assert_eq!(input.origin, [0, 0], "effects read whole images");
        Ok(input.clone())
    }
}

fn layer(name: &str, x: f64, gray: f64, pass: bool) -> RenderLayer {
    let mut l = RenderLayer::new(
        p(&format!("/comps/main/layers/{name}")),
        LayerContent::Solid {
            color: [1.0, 0.0, 0.0, 1.0],
            width: 16,
            height: 32,
        },
    );
    l.transform = DAffine2::from_translation(DVec2::new(x, 0.0));
    l.effects.push(RenderEffect {
        path: p(&format!("/comps/main/layers/{name}/effects/gray")),
        effect: "test.gray".into(),
        enabled: true,
        params: vec![(1, Value::Float(gray))],
    });
    if pass {
        l.effects.push(RenderEffect {
            path: p(&format!("/comps/main/layers/{name}/effects/pass")),
            effect: "test.pass".into(),
            enabled: true,
            params: Vec::new(),
        });
    }
    l
}

#[test]
fn batched_effects_draw_from_parts_of_one_texture() {
    let Some(gpu) = gpu() else { return };
    let gray = Arc::new(Gray {
        def: def("test.gray"),
        batches: AtomicUsize::new(0),
        parts: AtomicUsize::new(0),
    });
    let mut r = Renderer::new(gpu);
    r.effects_mut().register(gray.clone());
    r.effects_mut().register(Arc::new(Pass(def("test.pass"))));
    let mut comp = RenderComp::new(p("/comps/main"), 48, 32);
    comp.layers = vec![
        layer("a", 0.0, 1.0, false),
        layer("b", 16.0, 0.5, true),
        layer("c", 32.0, 0.25, false),
    ];
    let frame = r.render_frame(&comp, &RenderRequest::full()).unwrap();
    let img = r.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
    let px = |x: u32| {
        let i = ((16 * img.width + x) * 4) as usize;
        [
            img.data[i],
            img.data[i + 1],
            img.data[i + 2],
            img.data[i + 3],
        ]
    };
    assert_eq!(
        gray.batches.load(Ordering::Relaxed),
        1,
        "one batch of three"
    );
    assert!(
        gray.parts.load(Ordering::Relaxed) >= 2,
        "outputs share a texture"
    );
    for (x, want) in [(8, 255u8), (24, 128), (40, 64)] {
        let got = px(x);
        assert!(
            got[..3].iter().all(|&v| v.abs_diff(want) <= 1) && got[3] == 255,
            "x {x}: {got:?}, want {want}"
        );
    }
}
