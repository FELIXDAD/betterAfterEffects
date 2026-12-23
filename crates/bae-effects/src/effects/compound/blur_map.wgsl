struct Level {
    rect: vec4i,
    // Its cells per pixel of the layer.
    scale: vec2f,
    at: i32,
    padding: i32,
}

struct CompoundBlur {
    map_image: FxImage,
    source: FxImage,
    roi: vec4i,
    layer: vec4i,
    radius: f32,
    deepest: u32,
    placement: u32,
    invert: u32,
    is_float: u32,
    levels: array<Level, 12>,
}

@group(0) @binding(0) var<uniform> u: CompoundBlur;
@group(0) @binding(1) var map_tex: texture_2d<f32>;
@group(0) @binding(2) var source_tex: texture_2d<f32>;
@group(0) @binding(3) var odd_levels: texture_2d<f32>;
@group(0) @binding(4) var even_levels: texture_2d<f32>;
@group(0) @binding(5) var output_tex: texture_storage_2d<WORKING_FORMAT, write>;

fn cell(tex: texture_2d<f32>, level: Level, c: vec2i) -> vec4f {
    if any(c < level.rect.xy) || any(c >= level.rect.zw) { return vec4f(0.0); }
    return textureLoad(tex, c - level.rect.xy + vec2i(0, level.at), 0);
}

fn between(tex: texture_2d<f32>, level: Level, px: vec2f) -> vec4f {
    let c = (px - vec2f(u.layer.xy)) * level.scale - 0.5;
    let q = vec2i(floor(c));
    let f = fract(c);
    return mix(
        mix(cell(tex, level, q), cell(tex, level, q + vec2i(1, 0)), f.x),
        mix(cell(tex, level, q + vec2i(0, 1)), cell(tex, level, q + 1), f.x),
        f.y);
}

fn map_luma(px: vec2f) -> f32 {
    let image = u.map_image;
    let size = vec2f(image.size) / image.scale;
    let bounds = vec2f(u.layer.zw - u.layer.xy);
    let local = px - vec2f(u.layer.xy);
    let p = select(local - floor((bounds - size) * 0.5), local * size / bounds, u.placement == 3u);
    // Stretch blends against transparent black at the edge of the map.
    return saturate(fx_luma(fx_bilinear(map_tex, image, image.origin + p, false).rgb));
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let p = u.roi.xy + vec2i(id.xy);
    if any(p >= u.roi.zw) { return; }
    let px = vec2f(p) + 0.5;
    let luma = map_luma(px);
    let radius = select(luma, 1.0 - luma, u.invert != 0u) * u.radius;
    // Radius 1 is the first half, 3 the second, 7 the third.
    let depth = min(select(log2(1.0 + radius), radius, radius <= 1.0), f32(u.deepest));
    let upper = min(u32(depth), u.deepest - 1u);
    let weight = depth - f32(upper);
    let upper_is_odd = (upper & 1u) == 1u;
    let odd = select(upper + 1u, upper, upper_is_odd);
    let even = select(upper, upper + 1u, upper_is_odd);
    let share = select(1.0 - weight, weight, upper_is_odd);
    var c = vec4f(0.0);
    if share < 1.0 { c = (1.0 - share) * between(odd_levels, u.levels[odd], px); }
    if share > 0.0 {
        if even == 0u {
            c += share * fx_sample(source_tex, u.source, px, false);
        } else {
            c += share * between(even_levels, u.levels[even], px);
        }
    }
    textureStore(output_tex, id.xy, select(saturate(c), c, u.is_float != 0u));
}
