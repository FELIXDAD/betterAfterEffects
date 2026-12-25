// Caustics (AE 26.2.1): a floor seen through waves, the sky and a light in them, and the
// light that they gather on the floor. Lengths are in pixels of the picture; heights are up.
struct Caustics {
    // The floor, the sky, and the floor blurred, each half as much as the one before.
    floor: FxImage,
    sky: FxImage,
    soft: array<FxImage, 4>,
    roi: vec4i,
    layer: vec4i,
    // What `heights` covers.
    zone: vec4i,
    // Whether there are waves; how deep the water is; what part of a slope's angle light turns
    // by; Caustics Strength.
    water: vec4f,
    // Scaling, repeat mode, 1: stretched to fit; the blur's deviation for every pixel of height.
    below: vec4f,
    // The same of the sky, and how much there is of it.
    above: vec4f,
    // How far the sky moves; the deviation of the most blurred floor, how many there are; how
    // the result is stored.
    more: vec4f,
    color: vec4f,
    // Where the light is, 1: there, over the still water; 0: far away in that direction. Its colour, and the ambient.
    light: vec4f,
    light_color: vec4f,
    // How much is scattered and mirrored, and how sharply.
    material: vec4f,
}
@group(0) @binding(0) var<uniform> u: Caustics;
@group(0) @binding(1) var floor_tex: texture_2d<f32>;
@group(0) @binding(2) var heights: texture_2d<f32>;
@group(0) @binding(3) var sky_tex: texture_2d<f32>;
@group(0) @binding(4) var soft_a: texture_2d<f32>;
@group(0) @binding(5) var soft_b: texture_2d<f32>;
@group(0) @binding(6) var soft_c: texture_2d<f32>;
@group(0) @binding(7) var soft_d: texture_2d<f32>;
@group(0) @binding(8) var out_tex: texture_storage_2d<WORKING_FORMAT, write>;

fn high(q: vec2i) -> f32 {
    let inside = clamp(q, u.layer.xy, u.layer.zw - 1);
    let at = clamp(inside, u.zone.xy, u.zone.zw - 1) - u.zone.xy;
    return textureLoad(heights, at, 0).r;
}
// How steep the water is towards the next pixel right and down, and how high.
fn slope(q: vec2i) -> vec3f {
    if u.water.x == 0.0 { return vec3f(0.0); }
    // (The last row and column are as steep as those before them.)
    let near = min(q, u.layer.zw - 2);
    let across = high(vec2i(near.x + 1, q.y)) - high(vec2i(near.x, q.y));
    let down = high(vec2i(q.x, near.y + 1)) - high(vec2i(q.x, near.y));
    return vec3f(across, down, high(q));
}
// Where on the floor is what is seen in a pixel.
fn seen(q: vec2i, s: vec3f) -> vec2f {
    let at = vec2f(q) + 0.5;
    let steep = length(s.xy);
    if steep == 0.0 { return at; }
    return at - s.xy / steep * (u.water.y + s.z) * tan(atan(steep) * u.water.z);
}
// Where in a layer `p` is that is larger or smaller, and goes on beyond its edges.
fn place(p: vec2f, image: FxImage, how: vec4f) -> vec2f {
    let size = max(vec2f(1.0), vec2f(u.layer.zw - u.layer.xy));
    let own = vec2f(image.size) / image.scale;
    let zoom = select(how.x, select(0.001, -0.001, how.x < 0.0), abs(how.x) < 0.001);
    var uv = (p - vec2f(u.layer.xy) - size * 0.5) / select(own, size, how.z == 1.0) / zoom + 0.5;
    if how.y == 1.0 { return image.origin + uv * own; }
    if how.y == 2.0 { uv = fract(uv); }
    if how.y == 3.0 { uv = 1.0 - abs(fract(uv * 0.5) * 2.0 - 1.0); }
    // (No further than the middle of the last pixel, whose neighbour is clear.)
    let edge = 0.5 / image.scale;
    return image.origin + clamp(uv * own, vec2f(edge), own - edge);
}
fn soft(level: i32, p: vec2f) -> vec4f {
    switch level {
        case 0: { return fx_bilinear(soft_a, u.soft[0], place(p, u.soft[0], u.below), false); }
        case 1: { return fx_bilinear(soft_b, u.soft[1], place(p, u.soft[1], u.below), false); }
        case 2: { return fx_bilinear(soft_c, u.soft[2], place(p, u.soft[2], u.below), false); }
        default: { return fx_bilinear(soft_d, u.soft[3], place(p, u.soft[3], u.below), false); }
    }
}
fn bottom(p: vec2f, height: f32) -> vec4f {
    let sharp = fx_bilinear(floor_tex, u.floor, place(p, u.floor, u.below), false);
    let wide = u.below.w * height;
    let levels = i32(u.more.z);
    if levels == 0 || wide <= 0.0 { return sharp; }
    let level = max(log2(u.more.y / wide), 0.0);
    let first = i32(level);
    if first >= levels { return sharp; }
    let part = level - f32(first);
    if first + 1 == levels { return mix(soft(first, p), sharp, part); }
    return mix(soft(first, p), soft(first + 1, p), part);
}
fn most(c: vec3f) -> f32 { return max(c.r, max(c.g, c.b)); }

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let q = u.roi.xy + vec2i(id.xy);
    if any(q >= u.roi.zw) { return; }
    let p = vec2f(q) + 0.5;
    let s = slope(q);
    let at = seen(q, s);
    var c = bottom(at, s.z);
    if u.water.w > 0.0 && u.water.x != 0.0 {
        // The further apart two pixels are on the floor, the more light there is on it.
        let next = clamp(q + 1, u.layer.xy, u.layer.zw - 1);
        let away = seen(next, slope(next)) + vec2f(q + 1 - next) - at;
        let light = pow(max(0.5 * dot(away, away), 1e-9), u.water.w);
        c = vec4f(min(c.rgb * light, vec3f(max(c.a, 1.0))), c.a);
    }
    // The light on the surface, and what it and the sky are mirrored like from right above.
    let up = normalize(vec3f(-s.xy, 1.0));
    let light = normalize(u.light.xyz - select(vec3f(0.0), vec3f(p, s.z), u.light.w == 1.0));
    let toward = dot(up, light);
    let back = max(2.0 * toward * up.z - light.z, 0.0);
    let sharp = u.material.z;
    var shine = (1.0 + 0.02 * sharp) * u.material.y;
    if sharp > 0.0 { shine *= pow(max(back, 1e-6), sharp); }
    var mirrored = u.light_color.rgb * shine;
    if u.above.w > 0.0 {
        let r = 2.0 * s.xy / (1.0 + dot(s.xy, s.xy));
        let from_there = p + u.more.x * r / max(1.0 + r.y, 1e-3);
        mirrored += fx_bilinear(sky_tex, u.sky, place(from_there, u.sky, u.above), false).rgb * u.above.w;
    }
    let lit = u.color.rgb * (u.light_color.w + u.material.x * u.light_color.rgb * max(toward, 0.0));
    let covers = saturate(max(u.color.a, most(mirrored)));
    let surface = min(lit * u.color.a + mirrored, vec3f(covers));
    let out = vec4f(c.rgb * (1.0 - covers) + surface, c.a * (1.0 - covers) + covers);
    textureStore(out_tex, vec2i(id.xy), fx_stored(out, u32(u.more.w)));
}
