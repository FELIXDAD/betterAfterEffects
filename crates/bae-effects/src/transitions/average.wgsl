// The colour a picture is on the whole, in light: what is in its middle counts for more.

struct Average {
    src: vec4<i32>,
    // Where its first pixel is in its texture (xy), its alpha (z).
    origin: vec4<u32>,
    // x0, y0, width, height of the frame.
    frame: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: Average;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var out: texture_storage_2d<WORKING_FORMAT, write>;

const SIDE: i32 = 48;
const ALL_OF_IT: f32 = 0.62;

@compute @workgroup_size(1, 1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy > vec2(0u)) { return; }
    var sum = vec4(0.0);
    for (var y = 0; y < SIDE; y++) {
        for (var x = 0; x < SIDE; x++) {
            let part = (vec2(f32(x), f32(y)) + 0.5) / f32(SIDE);
            let q = vec2<i32>(u.frame.xy + part * u.frame.zw) - u.src.xy;
            if any(q < vec2(0)) || any(q >= u.src.zw) { continue; }
            var c = textureLoad(tex, vec2<u32>(q) + u.origin.xy, 0);
            if u.origin.z == 2u { c.a = 1.0; }
            if c.a <= 0.0 { continue; }
            if u.origin.z == 0u { c = vec4(c.rgb / c.a, c.a); }
            // The middle third either way.
            let middle = all(abs(part - 0.5) < vec2(1.0 / 6.0));
            let w = ALL_OF_IT + select(0.0, 9.0 * (1.0 - ALL_OF_IT), middle);
            sum += vec4(pow(max(c.rgb, vec3(0.0)), vec3(2.4)) * c.a, c.a) * w;
        }
    }
    textureStore(out, vec2(0), vec4(sum.rgb / max(sum.a, 1e-6), 1.0));
}
