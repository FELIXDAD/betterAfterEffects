// Iris Wipe, as AE 26.2.1 (docs/spec/ae/_parts/effects--fx-c.md): the area of a
// polygon in each pixel, that softened, and the picture without it.
struct Iris {
    src: vec4<i32>,
    mask: vec4<i32>,
    out: vec4<i32>,
    center: vec2<f32>,
    // Closer to the centre than x a pixel is all inside, beyond y all outside.
    sure: vec2<f32>,
    count: u32,
    store: u32,
    // Around the polygon, from the centre: two corners each.
    corners: array<vec4<f32>, 16>,
}

@group(0) @binding(0) var<uniform> u: Iris;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var mask: texture_2d<f32>;
@group(0) @binding(3) var dst: texture_storage_2d<WORKING_FORMAT, write>;

fn corner(i: u32) -> vec2<f32> {
    let two = u.corners[i / 2u];
    return select(two.xy, two.zw, (i & 1u) == 1u);
}

// The integral of clamp(t, 0, 1) from 0 to x.
fn ramp(x: f32) -> f32 {
    return select(0.5 * x * max(x, 0.0), x - 0.5, x > 1.0);
}

// How much of the pixel at 0 to 1 is right of the line from a to b, between
// their heights; negative upwards.
fn right_of(a: vec2<f32>, b: vec2<f32>) -> f32 {
    let from_y = clamp(a.y, 0.0, 1.0);
    let to_y = clamp(b.y, 0.0, 1.0);
    if from_y == to_y { return 0.0; }
    let slope = (b.x - a.x) / (b.y - a.y);
    let from_x = 1.0 - (a.x + (from_y - a.y) * slope);
    let to_x = 1.0 - (a.x + (to_y - a.y) * slope);
    var mean = clamp(0.5 * (from_x + to_x), 0.0, 1.0);
    if min(from_x, to_x) < 1.0 && max(from_x, to_x) > 0.0 && abs(to_x - from_x) > 1e-3 {
        mean = (ramp(to_x) - ramp(from_x)) / (to_x - from_x);
    }
    return (to_y - from_y) * mean;
}

fn inside(p: vec2<i32>) -> f32 {
    let at = vec2<f32>(p) - u.center;
    let far = length(at + 0.5);
    if far + 0.71 < u.sure.x { return 1.0; }
    if far - 0.71 > u.sure.y { return 0.0; }
    var area = 0.0;
    var before = corner(u.count - 1u) - at;
    for (var i = 0u; i < u.count; i++) {
        let next = corner(i) - at;
        area += right_of(before, next);
        before = next;
    }
    return clamp(abs(area), 0.0, 1.0);
}

fn wiped(p: vec2<i32>, gone: f32) -> vec4<f32> {
    if any(p < u.src.xy) || any(p >= u.src.zw) { return vec4<f32>(0.0); }
    return textureLoad(src, p - u.src.xy, 0) * (1.0 - gone);
}

fn at(id: vec3<u32>) -> vec2<i32> {
    return u.out.xy + vec2<i32>(id.xy);
}

fn put(p: vec2<i32>, v: vec4<f32>) {
    if all(p < u.out.zw) { textureStore(dst, p - u.out.xy, v); }
}

@compute @workgroup_size(8, 8)
fn hard(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = at(id);
    put(p, fx_stored(wiped(p, inside(p)), u.store));
}

@compute @workgroup_size(8, 8)
fn shape(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = at(id);
    put(p, vec4<f32>(0.0, 0.0, 0.0, inside(p)));
}

@compute @workgroup_size(8, 8)
fn wipe(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = at(id);
    // (Outside it nothing is gone.)
    let on = all(p >= u.mask.xy) && all(p < u.mask.zw);
    var gone = 0.0;
    if on { gone = textureLoad(mask, p - u.mask.xy, 0).a; }
    put(p, fx_stored(wiped(p, gone), u.store));
}
