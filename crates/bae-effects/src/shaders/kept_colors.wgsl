// The input, with the colours of another image under its transparent pixels.

@group(0) @binding(0) var<uniform> u: Params;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var colors: texture_2d<f32>;
@group(0) @binding(3) var dst: texture_storage_2d<WORKING_FORMAT, write>;

struct Params {
    size: vec2<i32>,
    // From a texel of the input to that of `colors`, and how many it has.
    offset: vec2<i32>,
    colors_size: vec2<i32>,
    // 1: all colours there are, opaque, for effects that change them where they are hidden.
    opaque: i32,
    unused: i32,
}

// The alpha that carries a colour through a premultiplied image: far less than
// an 8-bit step, and colours keep 11 bits in half floats.
const TRACE: f32 = 1.0 / 8192.0;

@compute @workgroup_size(8, 8, 1)
fn with_colors(@builtin(global_invocation_id) id: vec3<u32>) {
    let t = vec2<i32>(id.xy);
    if (any(t >= u.size)) {
        return;
    }
    var c = textureLoad(src, t, 0);
    let at = t + u.offset;
    if (c.a < TRACE && all(at >= vec2<i32>(0)) && all(at < u.colors_size)) {
        let k = textureLoad(colors, at, 0);
        if (k.a > 0.0) {
            c = vec4<f32>(k.rgb / k.a, 1.0) * TRACE;
        }
    }
    if (u.opaque != 0 && c.a > 0.0) {
        c = vec4<f32>(c.rgb / c.a, 1.0);
    }
    textureStore(dst, t, c);
}
