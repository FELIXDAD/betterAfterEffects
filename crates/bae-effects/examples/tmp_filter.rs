//! Temporary (not committed): hardware bilinear lookups against texel reads.
use bae_gpu::{GpuContext, GpuContextDescriptor, wgpu};
use wgpu::util::DeviceExt;
const N: u32 = 64;
const COUNT: u32 = 1 << 20;
const WGSL: &str = "
@group(0) @binding(0) var t: texture_2d<f32>;
@group(0) @binding(1) var s: sampler;
@group(0) @binding(2) var<storage, read_write> out: array<atomic<u32>>;
fn rnd(i: u32) -> u32 { var x = i * 747796405u + 2891336453u; x = ((x >> ((x >> 28u) + 4u)) ^ x) * 277803737u; return (x >> 22u) ^ x; }
fn manual(q: vec2f, f: vec2f) -> vec4f {
    let i = vec2i(floor(q - 0.5));
    let j = min(i + 1, vec2i(63));
    return mix(mix(textureLoad(t, i, 0), textureLoad(t, vec2i(j.x, i.y), 0), f.x),
               mix(textureLoad(t, vec2i(i.x, j.y), 0), textureLoad(t, j, 0), f.x), f.y);
}
fn sums(q: vec2f, f: vec2f) -> vec4f {
    let i = vec2i(floor(q - 0.5));
    let j = min(i + 1, vec2i(63));
    return textureLoad(t, i, 0) * ((1.0 - f.x) * (1.0 - f.y)) + textureLoad(t, vec2i(j.x, i.y), 0) * (f.x * (1.0 - f.y))
         + textureLoad(t, vec2i(i.x, j.y), 0) * ((1.0 - f.x) * f.y) + textureLoad(t, j, 0) * (f.x * f.y);
}
fn note(k: u32, a: vec4f, b: vec4f) {
    let d = max(max(abs(a.x - b.x), abs(a.y - b.y)), max(abs(a.z - b.z), abs(a.w - b.w)));
    if any(a != b) { atomicAdd(&out[3u * k], 1u); }
    if any(pack2x16float(a.xy) != pack2x16float(b.xy)) || any(pack2x16float(a.zw) != pack2x16float(b.zw)) { atomicAdd(&out[3u * k + 1u], 1u); }
    atomicMax(&out[3u * k + 2u], bitcast<u32>(d));
}
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let n = id.x + id.y * 65535u * 64u;
    let r = vec2f(f32(rnd(2u * n)), f32(rnd(2u * n + 1u))) / 4294967296.0;
    // Within the last texel's centre: along an edge every other time.
    var q = 0.5 + r * 63.0;
    if (n & 1u) == 1u { q.x = 63.5; }
    let a = textureSampleLevel(t, s, q / 64.0, 0.0);
    let f = fract(q - 0.5);
    note(0u, a, manual(q, f));
    note(1u, a, manual(q, round(f * 256.0) / 256.0));
    note(2u, a, manual(q, floor(f * 256.0) / 256.0));
    note(3u, a, sums(q, round(f * 256.0) / 256.0));
    note(4u, a, sums(q, floor(f * 256.0) / 256.0));
    note(5u, a, manual(q, floor(f * 256.0 + 0.5) / 256.0));
    note(6u, a, sums(q, f));
}
";
fn main() {
    let gpu = GpuContext::new_headless(GpuContextDescriptor { validation: false, panic_on_uncaptured_error: true, ..Default::default() }).unwrap();
    let (device, queue) = (gpu.device(), gpu.queue());
    println!("{} {:?}", gpu.adapter_info().name, gpu.adapter_info().backend);
    for (format, wide) in [(wgpu::TextureFormat::Rgba16Float, false), (wgpu::TextureFormat::Rgba32Float, true)] {
        let mut x = 1u32;
        let mut data = Vec::new();
        for _ in 0..N * N * 4 {
            x ^= x << 13; x ^= x >> 17; x ^= x << 5;
            let v = (x >> 8) as f32 / 16777216.0;
            // Exact in half floats.
            let v = half::f16::from_f32(v);
            if wide { data.extend(v.to_f32().to_le_bytes()) } else { data.extend(v.to_bits().to_le_bytes()) }
        }
        let texture = device.create_texture_with_data(queue, &wgpu::TextureDescriptor {
            label: None, size: wgpu::Extent3d { width: N, height: N, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1,
            dimension: wgpu::TextureDimension::D2, format, usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST, view_formats: &[],
        }, wgpu::util::TextureDataOrder::LayerMajor, &data);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(WGSL.into()) });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::COMPUTE, ty, count: None };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[
            entry(0, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }),
            entry(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            entry(2, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: false }, has_dynamic_offset: false, min_binding_size: None }),
        ] });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: None, layout: Some(&pl), module: &module, entry_point: Some("main"), compilation_options: Default::default(), cache: None });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let out = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: &[0; 96], usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC });
        let read = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 96, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &layout, entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&texture.create_view(&Default::default())) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
            wgpu::BindGroupEntry { binding: 2, resource: out.as_entire_binding() },
        ] });
        let mut e = device.create_command_encoder(&Default::default());
        { let mut p = e.begin_compute_pass(&Default::default()); p.set_pipeline(&pipeline); p.set_bind_group(0, &group, &[]); p.dispatch_workgroups(COUNT / 64, 1, 1); }
        e.copy_buffer_to_buffer(&out, 0, &read, 0, 96);
        queue.submit([e.finish()]);
        read.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
        gpu.wait_idle().unwrap();
        let bytes = read.slice(..).get_mapped_range().unwrap().to_vec();
        let v: Vec<u32> = bytes.chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
        for (k, name) in ["mix exact", "mix round/256", "mix floor/256", "sum round/256", "sum floor/256", "mix floor(+.5)/256", "sum exact"].iter().enumerate() {
            println!("{format:?} {name}: {} of {COUNT} differ, {} as half floats, at most {:.7}", v[3 * k], v[3 * k + 1], f32::from_bits(v[3 * k + 2]));
        }
    }
}
