//! Text on the CPU backend (`vello_cpu` with skrifa outlines), used on software
//! adapters such as WARP. Runs on every adapter; on hardware adapters the result
//! is compared with Vello's.

use std::sync::Arc;

use bae_gpu::{GpuContext, wgpu};
use bae_model::TextDocument;
use bae_render::{LayerSource, testing};
use bae_text::render::TextSource;
use bae_text::{FontSystem, layout_text};
use bae_vector::render::{VectorBackend, VelloRenderer};

fn gpu() -> Option<Arc<GpuContext>> {
    bae_gpu::testing::shared_context()
}

fn source(vertical: bool) -> Option<TextSource> {
    let mut fonts = FontSystem::new();
    let doc = {
        let mut doc = TextDocument::new("Hi 中文", "Arial", 48.0);
        if vertical {
            doc.line_orientation = bae_model::LineOrientation::Vertical;
        }
        doc.style.fill_color = [1., 0., 0., 1.];
        doc.style.stroke_color = Some([1.; 4]);
        doc.style.stroke_width = 4.;
        doc.style.faux_bold = true;
        doc.style.faux_italic = true;
        doc
    };
    let layout = layout_text(&mut fonts, &doc);
    if layout.is_empty() {
        eprintln!("skipping: no fonts");
        return None;
    }
    Some(TextSource::new(Arc::new(layout)))
}

fn premultiplied(
    gpu: &Arc<GpuContext>,
    renderer: &VelloRenderer,
    source: &TextSource,
) -> Vec<[f32; 4]> {
    let image = source
        .render_with(renderer, gpu, source.bounds(), 1.0)
        .expect("render");
    let texels = testing::read_pixels(gpu, &image).expect("readback");
    match renderer.backend() {
        VectorBackend::Gpu => texels
            .into_iter()
            .map(|[r, g, b, a]| [r * a, g * a, b * a, a])
            .collect(),
        VectorBackend::Cpu => texels,
    }
}

#[test]
fn cpu_backend_draws_text() {
    let Some(gpu) = gpu() else { return };
    let Some(source) = source(false) else { return };
    let cpu = VelloRenderer::with_backend(&gpu, VectorBackend::Cpu).unwrap();
    let px = premultiplied(&gpu, &cpu, &source);
    let opaque = px.iter().filter(|p| p[3] > 0.99).count();
    assert!(
        opaque * 10 > px.len(),
        "{opaque} of {} texels opaque",
        px.len()
    );
    // Fill (red) over stroke (white): both visible.
    let close = |p: &[f32; 4], q: [f32; 4]| p.iter().zip(q).all(|(a, b)| (a - b).abs() < 0.02);
    assert!(px.iter().any(|p| close(p, [1.0, 0.0, 0.0, 1.0])));
    assert!(px.iter().any(|p| close(p, [1.0, 1.0, 1.0, 1.0])));
}

#[test]
fn cpu_text_matches_vello_on_hardware_adapters() {
    let Some(gpu) = gpu() else { return };
    if gpu.adapter_info().device_type == wgpu::DeviceType::Cpu {
        eprintln!("skipping the Vello comparison on a software adapter");
        return;
    }
    for vertical in [false, true] {
        let Some(source) = source(vertical) else {
            return;
        };
        let cpu = premultiplied(
            &gpu,
            &VelloRenderer::with_backend(&gpu, VectorBackend::Cpu).unwrap(),
            &source,
        );
        let vello = premultiplied(
            &gpu,
            &VelloRenderer::with_backend(&gpu, VectorBackend::Gpu).unwrap(),
            &source,
        );
        let coverage = |px: &[[f32; 4]]| px.iter().map(|p| p[3]).sum::<f32>();
        let (c, v) = (coverage(&cpu), coverage(&vello));
        assert!((c - v).abs() / v < 0.03, "coverage cpu {c} vs vello {v}");
        let mean = cpu
            .iter()
            .zip(&vello)
            .map(|(a, b)| (0..4).map(|k| (a[k] - b[k]).abs()).fold(0.0, f32::max))
            .sum::<f32>()
            / cpu.len() as f32;
        assert!(mean < 0.03, "mean difference {mean}");
    }
}

#[test]
fn character_opacity_composites_fill_and_stroke_together() {
    let Some(gpu) = gpu() else { return };
    let mut doc = TextDocument::new("H", "ArialMT", 48.0);
    doc.style.stroke_color = Some([1., 0., 0., 1.]);
    doc.style.stroke_width = 5.;
    let mut layout = layout_text(&mut FontSystem::new(), &doc);
    let group = bae_anim::EvaluatedPrim {
        path: bae_model::PrimPath::new("/animator").unwrap(),
        prim_type: Some(bae_model::PrimType::TEXT_ANIMATOR),
        attrs: [("animator:opacity", bae_model::Value::Float(50.))]
            .into_iter()
            .collect(),
        children: Vec::new().into(),
    };
    bae_text::animator::apply_animators(&mut layout, &[group], Default::default());
    let source = TextSource::new(Arc::new(layout));
    for backend in [VectorBackend::Cpu, VectorBackend::Gpu] {
        if backend == VectorBackend::Gpu && gpu.adapter_info().device_type == wgpu::DeviceType::Cpu
        {
            continue;
        }
        let renderer = VelloRenderer::with_backend(&gpu, backend).unwrap();
        let peak = premultiplied(&gpu, &renderer, &source)
            .iter()
            .map(|p| p[3])
            .fold(0.0, f32::max);
        assert!((peak - 0.5).abs() < 0.01, "{backend:?}: peak alpha {peak}");
    }
}

/// A stroke wider than the hole of an o fills it (AE 26.2.1): the middle row
/// of the picture has no gap.
#[test]
fn a_wide_stroke_leaves_no_hole_in_a_letter() {
    let Some(gpu) = gpu() else { return };
    let mut doc = TextDocument::new("o", "ArialMT", 48.0);
    doc.style.fill_color[3] = 0.0;
    doc.style.stroke_color = Some([1., 0., 0., 1.]);
    doc.style.stroke_width = 30.;
    let source = TextSource::new(Arc::new(layout_text(&mut FontSystem::new(), &doc)));
    let bounds = source.bounds();
    for backend in [VectorBackend::Cpu, VectorBackend::Gpu] {
        if backend == VectorBackend::Gpu && gpu.adapter_info().device_type == wgpu::DeviceType::Cpu
        {
            continue;
        }
        let renderer = VelloRenderer::with_backend(&gpu, backend).unwrap();
        let pixels = premultiplied(&gpu, &renderer, &source);
        let (w, h) = (bounds.width() as usize, bounds.height() as usize);
        // The ink is 57 px wide, in the middle of the bounds.
        let row = &pixels[h / 2 * w..(h / 2 + 1) * w];
        let from = row.iter().position(|p| p[3] > 0.99).unwrap();
        let to = row.iter().rposition(|p| p[3] > 0.99).unwrap();
        let inside = &row[from..=to];
        assert!(inside.len() > 48, "{backend:?}: {from} to {to}");
        assert!(
            inside.iter().all(|p| p[3] > 0.99),
            "{backend:?}: {:?}",
            inside.iter().map(|p| p[3]).collect::<Vec<_>>()
        );
    }
}

/// More Options > Fill & Stroke: with overlapping characters, every fill
/// over every stroke shows more fill than character by character, every
/// stroke over every fill less; a transparent fill (AE's applyFill off)
/// draws none.
#[test]
fn fill_and_stroke_order_and_no_fill() {
    let Some(gpu) = gpu() else { return };
    let mut doc = TextDocument::new("HH", "ArialMT", 60.0);
    doc.style.fill_color = [1., 0., 0., 1.];
    doc.style.stroke_color = Some([0., 0., 1., 1.]);
    doc.style.stroke_width = 10.;
    doc.style.tracking = -300.;
    let mut fonts = FontSystem::new();
    let mut layout = |doc: &TextDocument, order| {
        let mut l = layout_text(&mut fonts, doc);
        l.fill_and_stroke = order;
        TextSource::new(Arc::new(l))
    };
    use bae_model::FillAndStroke::*;
    let sources = [
        layout(&doc, PerCharacter),
        layout(&doc, AllFillsOverAllStrokes),
        layout(&doc, AllStrokesOverAllFills),
        {
            let mut none = doc.clone();
            none.style.fill_color[3] = 0.;
            layout(&none, PerCharacter)
        },
    ];
    for backend in [VectorBackend::Cpu, VectorBackend::Gpu] {
        if backend == VectorBackend::Gpu && gpu.adapter_info().device_type == wgpu::DeviceType::Cpu
        {
            continue;
        }
        let renderer = VelloRenderer::with_backend(&gpu, backend).unwrap();
        let count = |s: &TextSource, channel: usize| {
            premultiplied(&gpu, &renderer, s)
                .iter()
                .filter(|p| p[channel] > 0.8)
                .count()
        };
        let red: Vec<usize> = sources.iter().map(|s| count(s, 0)).collect();
        assert!(red[1] > red[0] && red[0] > red[2], "{backend:?}: {red:?}");
        assert_eq!(red[3], 0, "{backend:?}: no fill");
        assert!(count(&sources[3], 2) > 0, "{backend:?}: the stroke stays");
    }
}
