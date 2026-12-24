//! Caustics: a layer seen through water whose waves another layer makes, with the sky and a
//! light in them, and the light that they gather below.
use crate::effects::image_grid::{self, CHANNEL_MATH};
use crate::effects::layer_input;
use crate::gpu::{self, Binding, Kernel, KernelKey, KernelSource, Resource, UniformWriter};
use crate::params::Params;
use crate::{EffectTarget, common};
use bae_gpu::wgpu;
use bae_model::Value;
use bae_render::effect::{LayerDependency, LayerStage};
use bae_render::source::ImageAlpha;
use bae_render::{EffectParams, GpuImage, IRect, RenderError};
use std::sync::Arc;

const LABEL: &str = "bae.effects.caustics";
/// `Caustics` and `Water` in the shaders.
const BYTES: u32 = 368;
const WATER_BYTES: u32 = 96;
const HEIGHTS: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
/// How far the sky moves in a slope with Convergence 1, in the layer's pixels.
const SKY: f64 = 30.;
/// The blur's deviation where the water is this high with Blur 1, in the layer's pixels.
const BLURS: f64 = 15.;
/// How often the floor is blurred at most, each time half as much.
const LEVELS: usize = 4;

pub(super) fn dependency(
    p: &EffectParams<'_>,
    id: u32,
    default_self: bool,
) -> Option<LayerDependency> {
    let mut dep = layer_input::dependency(p, id, default_self)?;
    if id == 10 && p.value(crate::catalog::layer_stage_id(10)).is_none() {
        dep.stage = LayerStage::EffectsAndMasks;
    }
    Some(dep)
}

fn water(rt: &gpu::Runtime, entry: &'static str) -> Result<Arc<Kernel>, RenderError> {
    let key = KernelKey {
        owner: Arc::from(LABEL),
        entry: Arc::from(entry),
        variant: 0,
    };
    rt.kernel(&key, || {
        let source = [
            CHANNEL_MATH,
            common::STORED,
            bae_gpu::wgsl!("../../../shaders/image_grid.wgsl"),
            bae_gpu::wgsl!("caustics_water.wgsl"),
        ];
        Ok(KernelSource {
            label: "bae.effects.caustics_water",
            wgsl: source.concat(),
            entry,
            bindings: vec![
                (0, Binding::Uniform(WATER_BYTES)),
                (1, Binding::Texture),
                (2, Binding::Storage(HEIGHTS)),
            ],
            workgroup: [8, 8, 1],
        })
    })
}

fn kernel(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<Arc<Kernel>, RenderError> {
    let source = bae_gpu::wgsl!("caustics.wgsl");
    image_grid::kernel_with_inputs(rt, format, LABEL, source, BYTES, 7)
}

pub(super) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    water(rt, "across")?;
    water(rt, "down")?;
    kernel(rt, format).map(|_| ())
}

/// How high `map` makes the water on `zone`, smoothed; `high` for white.
fn heights(
    target: &mut dyn EffectTarget,
    map: &GpuImage,
    grid: f64,
    [layer, zone]: [IRect; 2],
    high: f64,
    smoothing: f64,
) -> Result<GpuImage, RenderError> {
    let rt = gpu::runtime(target.gpu());
    let reach = (1.5 * smoothing).floor() as i32;
    let more = IRect::new(zone.x0, zone.y0 - reach, zone.x1, zone.y1 + reach).intersect(&layer);
    let deviation = (0.5 * smoothing).max(1e-3);
    let mut pass = |entry, source: &GpuImage, from: IRect, to: IRect| {
        let kernel = water(&rt, entry)?;
        let out = target.allocate_format(to, 1., HEIGHTS)?;
        let mut u = UniformWriter::with_size(WATER_BYTES as usize);
        image_grid::image_coords(&mut u, 0, source, grid);
        for (i, rect) in [layer, from, to].into_iter().enumerate() {
            u.i32s(32 + 16 * i, &image_grid::rect4(rect));
        }
        u.f32(80, high as f32)
            .i32(84, reach)
            .f32(88, (0.5 / (deviation * deviation)) as f32);
        let resources = [
            Resource::Uniform,
            Resource::View(&source.view),
            Resource::View(&out.view),
        ];
        let group = rt.bind_group(&kernel, &resources);
        let offset = gpu::push_uniform(&rt, &u);
        let mut pass = target.encoder().begin_compute_pass(&Default::default());
        gpu::dispatch(&mut pass, &kernel, &group, &[offset], to.size());
        Ok::<_, RenderError>(out)
    };
    let rows = pass("across", map, map.rect, more)?;
    pass("down", &rows, more, zone)
}

pub(super) fn render(
    target: &mut dyn EffectTarget,
    v: Params<'_>,
    input: &GpuImage,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    let map = |target: &mut dyn EffectTarget, id, default_self| {
        dependency(v.p, id, default_self).and_then(|dep| target.effect_layer(&dep).cloned())
    };
    let floor = map(target, 2, true).unwrap_or_else(|| input.clone());
    let surface = map(target, 10, false);
    let sky = map(target, 70, false).filter(|_| v.f(80) > 0.);

    // Everything is in pixels of the picture, `scale` of which are one of the layer's.
    let grid = image_grid::grid_scale(v.p, input);
    let layer = match v.p.layer_bounds.is_empty() {
        true => image_grid::pixel_rect(input.rect, 1. / grid),
        false => image_grid::layer_rect(v.p),
    };
    let scale = v.p.scale;
    let width = f64::from(layer.width().max(1));
    let high = 0.5 * v.f(12) * width;
    let rt = gpu::runtime(target.gpu());

    // (Of the pixels beside those that are drawn too.)
    let zone = IRect::new(roi.x0 - 1, roi.y0 - 1, roi.x1 + 2, roi.y1 + 2).intersect(&layer);
    let water = match &surface {
        Some(map) if !zone.is_empty() && high > 0. => {
            let smoothing = v.f(28).clamp(1., 10.) * scale;
            Some(heights(target, map, grid, [layer, zone], high, smoothing)?)
        }
        _ => None,
    };

    // The higher the water, the more blurred what is below.
    let widest = v.f(84) * high / BLURS;
    let mut soft = Vec::new();
    if water.is_some() {
        let levels = (0..LEVELS).map(|i| widest / f64::from(1 << i));
        for deviation in levels.take_while(|d| *d > 0.4) {
            soft.push(common::blurred(target, &floor, 2. * deviation * grid)?);
        }
    }

    let out = target.allocate(image_grid::pixel_rect(roi, grid), grid)?;
    let mut u = UniformWriter::with_size(BYTES as usize);
    image_grid::image_coords(&mut u, 0, &floor, grid);
    image_grid::image_coords(&mut u, 32, sky.as_ref().unwrap_or(input), grid);
    let blurred = |i: usize| soft.get(i).unwrap_or(&floor);
    for i in 0..LEVELS {
        image_grid::image_coords(&mut u, 64 + 32 * i, blurred(i), grid);
    }
    for (i, rect) in [roi, layer, zone].into_iter().enumerate() {
        u.i32s(192 + 16 * i, &image_grid::rect4(rect));
    }
    let put = |u: &mut UniformWriter, at: usize, values: [f64; 4]| {
        u.f32s(at, &values.map(|v| v as f32));
    };
    let has = f64::from(u8::from(water.is_some()));
    let bends = 1. - 1. / v.f(16).max(1.);
    put(&mut u, 240, [has, v.f(14) * width, bends, v.f(82)]);
    let how = |first: u32| {
        let stretched = f64::from(u8::from(v.popup(first + 4) == 2));
        [v.f(first), v.popup(first + 2) as f64, stretched]
    };
    let [zoom, repeat, stretched] = how(4);
    // (What a pixel of height blurs is the same however large the picture is drawn.)
    put(&mut u, 256, [zoom, repeat, stretched, v.f(84) / BLURS]);
    let [zoom, repeat, stretched] = how(72);
    let much = if sky.is_some() { v.f(80) } else { 0. };
    put(&mut u, 272, [zoom, repeat, stretched, much]);
    let store = v.p.store() as u32;
    let reach = SKY * v.f(78) * scale;
    put(
        &mut u,
        288,
        [reach, widest, soft.len() as f64, f64::from(store)],
    );
    let color = |id| match v.value(id) {
        Some(Value::Color([r, g, b, _])) => [*r, *g, *b],
        _ => [1.; 3],
    };
    let [r, g, b] = color(20);
    put(&mut u, 304, [r, g, b, v.f(22).clamp(0., 1.)]);

    let mut intensity = v.f(30);
    let mut tint = color(32);
    let origin = [layer.x0, layer.y0].map(f64::from);
    let size = layer.size().map(f64::from);
    let at = (v.def.param(34))
        .and_then(|param| v.render_point(param, origin, size))
        .unwrap_or([origin[0] + 0.5 * size[0], origin[1] + 0.5 * size[1]]);
    let scene =
        v.p.scene
            .and_then(|scene| Some((scene, scene.layer_light?)));
    let light = match (v.popup(38), scene) {
        (3, Some((scene, light))) => {
            let there = light.position();
            let on = scene.placement.inverse().transform_point2(there.truncate());
            intensity = f64::from(light.intensity) * 0.01;
            tint = light.color.map(f64::from);
            [on.x * scale, on.y * scale, there.z.abs() * scale, 1.]
        }
        // A light at a point is as high as the highest wave, with Light Height 1.
        (1 | 3, _) => [at[0], at[1], v.f(36) * high, 1.],
        // One far away shines from there on the layer's middle, and is as high as it is wide.
        _ => {
            let middle = [0, 1].map(|i| origin[i] + 0.5 * size[i]);
            [at[0] - middle[0], at[1] - middle[1], v.f(36) * width, 0.]
        }
    };
    put(
        &mut u,
        320,
        [light[0], light[1], light[2].max(1e-3), light[3]],
    );
    let [r, g, b] = tint.map(|c| c * intensity);
    put(&mut u, 336, [r, g, b, v.f(40)]);
    put(&mut u, 352, [v.f(42), v.f(44), v.f(46), 0.]);

    let kernel = kernel(&rt, target.format())?;
    let views = [
        &floor.view,
        water.as_ref().map_or(&input.view, |w| &w.view),
        sky.as_ref().map_or(&input.view, |s| &s.view),
        &blurred(0).view,
        &blurred(1).view,
        &blurred(2).view,
        &blurred(3).view,
        &out.view,
    ];
    let mut resources = vec![Resource::Uniform];
    resources.extend(views.map(Resource::View));
    let group = rt.bind_group(&kernel, &resources);
    let offset = gpu::push_uniform(&rt, &u);
    let mut pass = target.encoder().begin_compute_pass(&Default::default());
    gpu::dispatch(&mut pass, &kernel, &group, &[offset], roi.size());
    drop(pass);
    Ok(out)
}
