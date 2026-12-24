// Drop Shadow of a picture that is opaque all over: nothing is blurred, the
// shadow of a rectangle is one curve across times one down.
struct Shadow {
    // The output's corner in the picture's texels, and in the shadow's from
    // where the picture starts.
    picture: vec2<i32>, falls: vec2<i32>,
    size: vec2<i32>, origin: vec2<i32>,
    // Its colour, and its opacity.
    color: vec4<f32>,
    // Pixels from one of `sums` to the next, whether the shadow is drawn
    // alone, how it is stored.
    stride: f32, only: u32, how: u32,
    // How much of the blur is up to a pixel, from its middle on.
    sums: array<vec4<f32>, 64>,
}
@group(0) @binding(0) var<uniform> u: Shadow;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<WORKING_FORMAT, write>;

fn sum(i: i32) -> f32 { return u.sums[u32(i) >> 2u][u32(i) & 3u]; }

fn half_sum(far: i32) -> f32 {
    let at = min(f32(far) / u.stride, 255.0);
    let i = i32(at);
    return mix(sum(i), sum(min(i + 1, 255)), at - f32(i));
}

// The blur is the same both ways from its middle.
fn sum_to(d: i32) -> f32 {
    if d < 0 { return 1.0 - half_sum(-1 - d); }
    return half_sum(d);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(dst)) { return; }
    let p = vec2<i32>(id.xy) + u.picture;
    if u.only == 0u && all(p >= vec2<i32>(0)) && all(p < u.size) {
        textureStore(dst, id.xy, fx_stored(textureLoad(src, p + u.origin, 0), u.how));
        return;
    }
    let q = vec2<i32>(id.xy) + u.falls;
    let across = sum_to(q.x) - sum_to(q.x - u.size.x);
    let down = sum_to(q.y) - sum_to(q.y - u.size.y);
    let k = across * down * u.color.a;
    textureStore(dst, id.xy, fx_stored(vec4<f32>(u.color.rgb * k, k), u.how));
}
