// AE's Color Key and Luma Key (keys.rs): what stays of each pixel, and the
// picture times that.
struct Key {
    src: vec4<i32>,
    stays: vec4<i32>,
    out: vec4<i32>,
    // The key colour, in steps.
    color: vec3<u32>,
    // How many steps each channel has.
    steps: u32,
    // Counted from `above` on and below `below`, it is gone: both at once, or
    // either.
    above: u32,
    below: u32,
    both: u32,
    luma: u32,
    store: u32,
}

@group(0) @binding(0) var<uniform> u: Key;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var stays_tex: texture_2d<f32>;
@group(0) @binding(3) var dst: texture_storage_2d<WORKING_FORMAT, write>;

fn picture(p: vec2<i32>) -> vec4<f32> {
    if any(p < u.src.xy) || any(p >= u.src.zw) { return vec4<f32>(0.0); }
    return textureLoad(src, p - u.src.xy, 0);
}

fn key(c: vec4<f32>) -> f32 {
    let rgb = select(vec3<f32>(0.0), c.rgb * 255.0 / max(c.a, 1e-6), c.a > 0.0);
    // Footage of 8 bits comes in half floats, up to 0.12 off.
    let whole = round(rgb);
    let level = select(rgb, whole, abs(rgb - whole) < vec3<f32>(0.13)) / 255.0;
    let v = vec3<u32>(round(clamp(level, vec3<f32>(0.0), vec3<f32>(1.0)) * f32(u.steps)));
    let off = max(v, u.color) - min(v, u.color);
    let count = select(dot(off, off), dot(v, vec3<u32>(30u, 59u, 11u)), u.luma != 0u);
    let over = count >= u.above;
    let under = count < u.below;
    return select(1.0, 0.0, select(over || under, over && under, u.both != 0u));
}

fn at(id: vec3<u32>) -> vec2<i32> {
    return u.out.xy + vec2<i32>(id.xy);
}

fn put(p: vec2<i32>, v: vec4<f32>) {
    if all(p < u.out.zw) { textureStore(dst, p - u.out.xy, v); }
}

fn stays(p: vec2<i32>) -> vec4<f32> {
    return textureLoad(stays_tex, p - u.stays.xy, 0);
}

// The picture, keyed.
@compute @workgroup_size(8, 8)
fn keyed(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = at(id);
    let c = picture(p);
    put(p, fx_stored(c * key(c), u.store));
}

// What stays, as alpha.
@compute @workgroup_size(8, 8)
fn matte(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = at(id);
    put(p, vec4<f32>(0.0, 0.0, 0.0, key(picture(p))));
}

// The same as a grey over an opaque layer: a blur then has with the alpha how
// much of it is on the layer.
@compute @workgroup_size(8, 8)
fn grey(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = at(id);
    put(p, vec4<f32>(vec3<f32>(stays(p).a), 1.0));
}

@compute @workgroup_size(8, 8)
fn by_alpha(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = at(id);
    put(p, fx_stored(picture(p) * stays(p).a, u.store));
}

@compute @workgroup_size(8, 8)
fn by_grey(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = at(id);
    let s = stays(p);
    put(p, fx_stored(picture(p) * clamp(s.r / max(s.a, 1e-6), 0.0, 1.0), u.store));
}
