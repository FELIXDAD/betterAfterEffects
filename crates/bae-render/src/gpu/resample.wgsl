// Output Module Resize (export.rs `Resampler`): one axis of a separable
// resample of a premultiplied working image. High quality is AE's bicubic
// (Keys a = -0.75, as layer sampling), widened when shrinking so every source
// pixel counts; Low is bilinear.

struct Params {
    // Source content size (texels).
    src: vec2<i32>,
    // 0: horizontal, 1: vertical.
    axis: u32,
    // 1: bicubic, 0: bilinear.
    high: u32,
    // Source texels per output texel along the axis.
    scale: f32,
    pad0: f32,
    pad1: f32,
    pad2: f32,
}

@group(0) @binding(0) var t_in: texture_2d<f32>;
@group(0) @binding(1) var<uniform> params: Params;

@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn keys_weight(x: f32) -> f32 {
    let a = -0.75;
    let t = abs(x);
    if t < 1.0 {
        return ((a + 2.0) * t - (a + 3.0)) * t * t + 1.0;
    }
    if t < 2.0 {
        return ((a * t - 5.0 * a) * t + 8.0 * a) * t - 4.0 * a;
    }
    return 0.0;
}

fn weight(x: f32) -> f32 {
    if params.high == 1u {
        return keys_weight(x);
    }
    return max(1.0 - abs(x), 0.0);
}

@fragment
fn fs_resample(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let o = vec2<i32>(floor(pos.xy));
    let along = select(pos.x, pos.y, params.axis == 1u);
    let len = select(params.src.x, params.src.y, params.axis == 1u);
    // Output texel centre in source texels.
    let centre = along * params.scale;
    // Shrinking widens the filter (High); Low samples like bilinear.
    var widen = 1.0;
    if params.high == 1u {
        widen = max(params.scale, 1.0);
    }
    let support = select(1.0, 2.0, params.high == 1u) * widen;
    let first = i32(floor(centre - support));
    let last = i32(ceil(centre + support));
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    for (var i = first; i <= last; i++) {
        let w = weight((f32(i) + 0.5 - centre) / widen);
        if w == 0.0 {
            continue;
        }
        let at = clamp(i, 0, len - 1);
        var p = vec2<i32>(at, o.y);
        if params.axis == 1u {
            p = vec2<i32>(o.x, at);
        }
        sum += w * textureLoad(t_in, p, 0);
        total += w;
    }
    if total == 0.0 {
        return vec4<f32>(0.0);
    }
    return sum / total;
}
