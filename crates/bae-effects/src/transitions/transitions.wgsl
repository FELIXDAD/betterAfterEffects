// Two pictures and how far it is from the one to the other. Both are as large as the frame
// and transparent where they are not; places are pixels of the frame.

struct Transition {
    // x0, y0, width, height.
    dst: vec4<i32>,
    goes: vec4<i32>,
    comes: vec4<i32>,
    // Where the first pixel of each is in its texture.
    origins: vec4<u32>,
    // Their alpha: 0 premultiplied, 1 straight, 2 opaque (xy); how the result is written
    // (`Store`, z).
    modes: vec4<u32>,
    // How far (x).
    at: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: Transition;
@group(0) @binding(1) var tex_goes: texture_2d<f32>;
@group(0) @binding(2) var tex_comes: texture_2d<f32>;
@group(0) @binding(3) var out: texture_storage_2d<WORKING_FORMAT, write>;

fn premultiplied(c: vec4<f32>, mode: u32) -> vec4<f32> {
    if mode == 2u { return vec4(c.rgb, 1.0); }
    if mode == 1u { return vec4(c.rgb * c.a, c.a); }
    return c;
}

fn goes(p: vec2<i32>) -> vec4<f32> {
    let q = p - u.goes.xy;
    if any(q < vec2(0)) || any(q >= u.goes.zw) { return vec4(0.0); }
    return premultiplied(textureLoad(tex_goes, vec2<u32>(q) + u.origins.xy, 0), u.modes.x);
}

fn comes(p: vec2<i32>) -> vec4<f32> {
    let q = p - u.comes.xy;
    if any(q < vec2(0)) || any(q >= u.comes.zw) { return vec4(0.0); }
    return premultiplied(textureLoad(tex_comes, vec2<u32>(q) + u.origins.zw, 0), u.modes.y);
}

// Evenly from the one to the other.
@compute @workgroup_size(8, 8)
fn dissolve(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(vec2<i32>(id.xy) >= u.dst.zw) { return; }
    let p = vec2<i32>(id.xy) + u.dst.xy;
    textureStore(out, id.xy, fx_stored(mix(goes(p), comes(p), u.at.x), u.modes.z));
}
