// So much of the one picture, so much of the other, and the rest a colour. Both are as large as
// the frame and transparent where they are not; places are pixels of the frame.

struct Mix {
    // x0, y0, width, height.
    dst: vec4<i32>,
    goes: vec4<i32>,
    comes: vec4<i32>,
    // Where the first pixel of each is in its texture.
    origins: vec4<u32>,
    // Their alpha: 0 premultiplied, 1 straight, 2 opaque (xy); how the result is written
    // (`Store`, z); whether light is mixed, not its numbers (w).
    modes: vec4<u32>,
    // How much of the one and of the other (xy), and by how much they say where there is
    // anything for the colour to be on (zw).
    parts: vec4<f32>,
    // How much of it there is in w.
    color: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: Mix;
@group(0) @binding(1) var tex_goes: texture_2d<f32>;
@group(0) @binding(2) var tex_comes: texture_2d<f32>;
@group(0) @binding(3) var out: texture_storage_2d<WORKING_FORMAT, write>;

const VIDEO: f32 = 2.4;

// Premultiplied, of light where that is mixed.
fn taken(c: vec4<f32>, mode: u32) -> vec4<f32> {
    let a = select(c.a, 1.0, mode == 2u);
    if u.modes.w == 0u {
        return vec4(select(c.rgb, c.rgb * a, mode == 1u), a);
    }
    if a <= 0.0 { return vec4(0.0); }
    let straight = select(c.rgb, c.rgb / a, mode == 0u);
    return vec4(pow(max(straight, vec3(0.0)), vec3(VIDEO)) * a, a);
}

fn goes(p: vec2<i32>) -> vec4<f32> {
    let q = p - u.goes.xy;
    if any(q < vec2(0)) || any(q >= u.goes.zw) { return vec4(0.0); }
    return taken(textureLoad(tex_goes, vec2<u32>(q) + u.origins.xy, 0), u.modes.x);
}

fn comes(p: vec2<i32>) -> vec4<f32> {
    let q = p - u.comes.xy;
    if any(q < vec2(0)) || any(q >= u.comes.zw) { return vec4(0.0); }
    return taken(textureLoad(tex_comes, vec2<u32>(q) + u.origins.zw, 0), u.modes.y);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(vec2<i32>(id.xy) >= u.dst.zw) { return; }
    let p = vec2<i32>(id.xy) + u.dst.xy;
    let a = goes(p);
    let b = comes(p);
    let there = (u.parts.z * a.a + u.parts.w * b.a) * u.color.w;
    var c = u.parts.x * a + u.parts.y * b + vec4(u.color.rgb, 1.0) * there;
    // (Two that are added can be more than whole.)
    c.a = min(c.a, 1.0);
    if u.modes.w != 0u && c.a > 0.0 {
        c = vec4(pow(c.rgb / c.a, vec3(1.0 / VIDEO)) * c.a, c.a);
    }
    textureStore(out, id.xy, fx_stored(c, u.modes.z));
}
